//! Image push scheduler (spec 0046b §3.6).
//!
//! Background daemon that drains the local `image_push_queue` to the cloud
//! server's `POST /api/v1/images:batch` endpoint.  Wakes on jittered
//! intervals (60–300 s), peeks up to 16 ready hashes, reads the transcoded
//! WebP files from the app cache, builds length-prefixed binary frames, and
//! POSTs the batch.  Per-hash outcomes (`stored` / `duplicate` / `rejected`)
//! are applied via `Store::mark_push_attempt` — success removes the queue
//! row, failure bumps the attempt counter with AWS full-jitter backoff, and
//! dead-lettering at 8 attempts.

use std::path::PathBuf;
use std::sync::Arc;

use kasirmu_core::Store;
use kasirmu_core::sync_client::SyncConfig;
use tokio::sync::Mutex;

/// ── Configuration (tunable — tweak at the top) ─────────────────────────
///
/// All push-scheduler knobs are collected here.  They ship with sensible
/// defaults for single-region fleets (≤100 devices, ≤50k images/tenant).
/// Override any via the corresponding `OZ_IMG_*` env var at container
/// launch.
///
/// | Accessor | Default | Env var | Purpose |
/// |---|---|---|---|
/// | `batch_max_images()` | 16 | `OZ_IMG_PUSH_BATCH` | Max images per POST |
/// | `batch_max_bytes()` | 512 KB | — | Max payload per POST |
/// | `jitter_min()` | 60 s | `OZ_IMG_PUSH_JITTER_MIN` | Min wake interval |
/// | `jitter_max()` | 300 s | `OZ_IMG_PUSH_JITTER_MAX` | Max wake interval |
fn batch_max_images() -> usize {
    // Bounded: 0 peeks an empty batch every cycle (LIMIT 0) and the
    // queue silently never drains; an unbounded value peeks the whole
    // queue into the missing-set request, and past i64 the peek itself
    // refuses every cycle. The 512 KB byte cap bounds a POST to at
    // most ~1024 half-KB frames, so a larger peek can never be sent.
    env_knob("OZ_IMG_PUSH_BATCH", 16, 1, 1024) as usize
}
fn batch_max_bytes() -> usize {
    512 * 1024
}
fn jitter_min() -> u64 {
    // Bounded: 0/0 is a busy loop hammering the server, and a typo'd
    // millisecond value (300000) sleeps the scheduler for days. The
    // spec cadence is 60..300 s; an hour is generous override room.
    env_knob("OZ_IMG_PUSH_JITTER_MIN", 60, 1, 3600)
}
fn jitter_max() -> u64 {
    env_knob("OZ_IMG_PUSH_JITTER_MAX", 300, 1, 3600)
}

/// Read a bounded knob from the environment. An absent, unparseable,
/// or out-of-range value falls back to `default` — the same treatment
/// an unparseable value always had — with a warning when a present
/// value was rejected, so a misconfiguration is visible in the log
/// instead of silently stalling or busy-looping the scheduler.
fn env_knob(name: &str, default: u64, min: u64, max: u64) -> u64 {
    let raw = std::env::var(name).ok();
    let value = parse_bounded_knob(raw.as_deref(), default, min, max);
    if let Some(raw) = raw.as_deref()
        && raw.trim().parse::<u64>() != Ok(value)
    {
        tracing::warn!(
            knob = name,
            value = raw,
            default,
            min,
            max,
            "image push: ignoring out-of-range knob value, using default"
        );
    }
    value
}

/// Pure half of [`env_knob`], split out so the bounds are testable
/// without mutating process environment (which would race parallel
/// tests reading the same knobs).
fn parse_bounded_knob(raw: Option<&str>, default: u64, min: u64, max: u64) -> u64 {
    match raw.and_then(|v| v.trim().parse::<u64>().ok()) {
        Some(v) if (min..=max).contains(&v) => v,
        _ => default,
    }
}

// ── HTTP client ───────────────────────────────────────────────────────

/// COR-31: the scheduler's HTTP client MUST be bounded.
///
/// It used to be a bare plain client, which has no timeout at
/// all. In a daemon that is worse than in a request path: a hung POST to
/// `/api/v1/images:batch` (or the `:missing` GET) never returns, `drain_once`
/// never completes, and the drain loop never reaches its next tick — the
/// image queue silently stops draining while the scheduler still reports
/// itself alive. The same warning is recorded in `platform/startup/src/rate_sync.rs`.
///
/// 10s connect / 30s total matches the convention for the other bounded
/// non-bulk JSON calls (`sync_client`, `whatsapp`, the payment drivers).
/// budget is generous rather than tight.
const HTTP_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
const HTTP_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Build the bounded client shared by the scheduler and its tests.
/// `no_proxy` + no redirects: the requests carry the sync bearer
/// token and image bytes to the configured origin only. `None` on
/// builder failure — the old plain-`Client::new()` fallback was
/// unbounded, proxy-honouring and redirect-following, so a broken
/// TLS stack silently downgraded every push; the scheduler now
/// skips its cycle instead (nothing is marked, the queue retries).
pub(crate) fn bounded_http_client() -> Option<reqwest::Client> {
    finish_http_client_build(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(HTTP_CONNECT_TIMEOUT)
            .timeout(HTTP_REQUEST_TIMEOUT)
            .build(),
    )
}

/// Map a client-builder result to the scheduler's client: success
/// keeps the bounded client, failure is `None` (push nothing).
/// Split out so the failure arm is testable without breaking TLS.
fn finish_http_client_build<E: std::fmt::Display>(
    built: Result<reqwest::Client, E>,
) -> Option<reqwest::Client> {
    built
        .map_err(|e| {
            tracing::error!(
                error = %e,
                "could not build bounded HTTP client for image push; pushes are unavailable"
            );
        })
        .ok()
}

/// Maximum bytes of one pushable image — the cloud upload cap
/// (`MAX_IMAGE_BYTES` in kasirmu-api). A larger cache file can never
/// be accepted, so it is refused here instead of uploaded to a
/// certain rejection every cycle.
const MAX_PUSH_IMAGE_BYTES: usize = 32 * 1024;

/// First 16 hex chars of the SHA-256 of `data` (the content hash).
fn sha256_hex16(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(data)[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Read one queued image from the cache, applying the same gate the
/// cloud upload door applies.
///
/// The queue row is not trusted: a legacy or hand-edited row can carry
/// a traversal-shaped hash (interpolated into the cache path), and
/// the cache file can be a pre-dimension-gate oversize WebP or bytes
/// that do not hash to their name. All three are refused here —
/// hash16 grammar before any path is built, bounded read, declared
/// canvas within the ceiling, content hash verified — so the sync
/// writer can never upload what the cloud would reject (or read
/// outside the image cache). `None` marks the row failed toward
/// dead-letter, like a missing file.
async fn read_pushable_image(cache_dir: &std::path::Path, hash: &str) -> Option<Vec<u8>> {
    use tokio::io::AsyncReadExt;
    if !kasirmu_core::db::Hash16::is_valid(hash) {
        tracing::warn!("image push: queue hash outside hash16 grammar, refusing");
        return None;
    }
    let path = cache_dir.join("images").join(format!("{hash}.webp"));
    let file = tokio::fs::File::open(&path).await.ok()?;
    let mut bytes = Vec::new();
    file.take((MAX_PUSH_IMAGE_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .ok()?;
    if bytes.len() > MAX_PUSH_IMAGE_BYTES
        || !foundation::webp::is_bounded_webp(&bytes)
        || sha256_hex16(&bytes) != hash
    {
        tracing::warn!(
            hash,
            bytes = bytes.len(),
            "image push: cache file fails size/dimension/hash gate, refusing upload"
        );
        return None;
    }
    Some(bytes)
}

// ── Types ──────────────────────────────────────────────────────────────

/// The image push scheduler.
///
/// Holds a reference to the store DB, the app cache directory (where WebP
/// files live), and a shared `reqwest::Client` for HTTP calls.
pub struct ImagePushScheduler {
    db: Arc<Mutex<rusqlite::Connection>>,
    cache_dir: PathBuf,
    client: Option<reqwest::Client>,
}

/// Peek the next push batch, returning `None` when the read FAILED.
///
/// This existed inline as `store.peek_push_batch(..).unwrap_or_default()`, which
/// made a failed read indistinguishable from an empty queue: `pending` came back
/// empty, the file loop never ran, and the cycle ended having logged nothing (the
/// genuinely-empty case logs a `trace!`). Every other failure in this module logs
/// -- `warn!` when it degrades, `error!` when it is real -- so a broken read sat as
/// the one silent path, and the image queue would simply stop draining with no
/// operator signal.
///
/// It is a free function so the failure is OBSERVABLE: `drain_once` returns early
/// either way, so no assertion on the scheduler can tell the two apart, and there
/// is no tracing-capture harness in this crate to read the log. Returning `None`
/// makes the distinction testable without adding a dependency.
///
/// The batch is a data path, not a config read, so this takes the treatment
/// `read_config_and_pending` gives `list_pending_offline`: log loudly and skip THIS
/// cycle rather than pretend it was empty. The next tick retries and nothing is
/// marked, so no work is lost.
fn read_push_batch(store: &Store<'_>) -> Option<Vec<(String, i64, i32)>> {
    match store.peek_push_batch(batch_max_images()) {
        Ok(pending) => Some(pending),
        Err(e) => {
            tracing::error!(
                error = %e,
                "image push: could not read the push queue; skipping this cycle \
                 rather than treating it as empty"
            );
            None
        }
    }
}

impl ImagePushScheduler {
    /// Create a new scheduler.
    ///
    /// `db` is the store's SQLite connection (behind a tokio mutex).
    /// `cache_dir` is the Tauri app cache directory (the `images/` subdir
    /// holds the WebP files).
    pub fn new(db: Arc<Mutex<rusqlite::Connection>>, cache_dir: PathBuf) -> Self {
        Self {
            db,
            cache_dir,
            client: bounded_http_client(),
        }
    }

    /// Run the drain loop forever.  On each tick:
    ///
    /// 1. Resolve sync config (server URL + API key) from settings.
    /// 2. Peek up to 16 due hashes from `image_push_queue`.
    /// 3. Read the WebP files from the cache dir.
    /// 4. Build length-prefixed binary frames.
    /// 5. POST to `{server_url}/api/v1/images:batch`.
    /// 6. Apply per-hash outcomes via `Store::mark_push_attempt`.
    pub async fn run(&self) {
        tracing::info!("image push scheduler started");
        // Initial delay so the daemon doesn't hammer the server on boot.
        tokio::time::sleep(std::time::Duration::from_secs(jitter_min())).await;
        loop {
            self.drain_once().await;
            tokio::time::sleep(rand_jitter(jitter_min(), jitter_max())).await;
        }
    }

    /// Construction gates: canonical base URL + usable API key, or
    /// `None` to skip the cycle without burning a queue attempt.
    fn validated_config(mut config: SyncConfig) -> Option<(SyncConfig, String)> {
        // Mirror the transport's construction gate: a configured
        // server URL that is not an absolute http(s) base URL
        // (blank, garbage, non-http, credential-bearing,
        // query/fragment) can never be posted to, so presenting it
        // to reqwest each cycle only burns a queue attempt toward
        // dead-letter for a configuration problem. Skip the cycle
        // like the no-key case instead; a padded/trailing-slash
        // spelling of a real base URL canonicalises and drains.
        // The URL is never logged: it may carry credentials.
        match crate::transport::validated_base_url(&config.server_url) {
            Some(base_url) => config.server_url = base_url,
            None => {
                tracing::warn!(
                    "image push: configured sync_server_url is not an absolute http(s) base URL"
                );
                return None;
            }
        }

        // Mirror the transport's construction gate: a configured
        // key carrying whitespace/control characters (blank included)
        // is not a credential. Presenting it as a blank bearer fails
        // against the server and burns a queue attempt toward
        // dead-letter for a configuration problem; skip the cycle
        // like the no-key case instead. The key is never logged.
        let token = match &config.api_key {
            Some(k) if !k.is_empty() && !k.chars().any(|c| c.is_whitespace() || c.is_control()) => {
                k.clone()
            }
            _ => {
                tracing::warn!("image push: no usable API key configured");
                return None;
            }
        };

        Some((config, token))
    }

    /// Read batch files into length-prefixed frames (no DB lock held).
    async fn read_batch_frames(
        &self,
        ordered: &[(String, i64, i32)],
    ) -> (Vec<u8>, Vec<String>, Vec<String>) {
        // Phase 2: read files from the app cache (no DB lock held).
        let mut frames: Vec<u8> = Vec::with_capacity(batch_max_bytes().min(8192));
        let mut batch_hashes: Vec<String> = Vec::with_capacity(ordered.len());
        let mut total_bytes = 0usize;
        let mut missing_files: Vec<String> = Vec::new();

        for (hash, _size_bytes, _attempts) in ordered {
            match read_pushable_image(&self.cache_dir, hash).await {
                Some(bytes) => {
                    let frame_len = 4 + bytes.len(); // u32 length prefix + payload
                    if frame_len > batch_max_bytes() {
                        // Can never fit any batch: mark failed toward
                        // dead-letter instead of breaking, which stalled
                        // the whole queue behind it forever.
                        tracing::warn!(
                            hash,
                            frame_len,
                            "image push: file exceeds batch cap, marking failed"
                        );
                        missing_files.push(hash.clone());
                        continue;
                    }
                    if batch_hashes.len() >= batch_max_images()
                        || total_bytes + frame_len > batch_max_bytes()
                    {
                        break;
                    }
                    frames.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
                    frames.extend_from_slice(&bytes);
                    total_bytes += frame_len;
                    batch_hashes.push(hash.clone());
                }
                None => {
                    tracing::warn!(hash, "image push: missing or refused file, skipping");
                    missing_files.push(hash.clone());
                }
            }
        }

        (frames, batch_hashes, missing_files)
    }

    /// POST the batch; `None` after marking every hash failed.
    async fn post_batch(
        &self,
        client: &reqwest::Client,
        config: &SyncConfig,
        token: &str,
        frames: Vec<u8>,
        batch_hashes: &[String],
    ) -> Option<std::collections::HashMap<String, String>> {
        // Phase 3: POST the batch (no DB lock).
        // Trim like the missing-set fetch: a trailing slash on the
        // configured URL must not produce `//api/v1/images:batch`.
        let url = format!(
            "{}/api/v1/images:batch",
            config.server_url.trim_end_matches('/')
        );
        let resp = client
            .post(&url)
            .bearer_auth(token)
            .header("content-type", "application/octet-stream")
            .body(frames)
            .send()
            .await;

        let outcomes = match resp {
            Ok(r) if r.status().is_success() => {
                // Small-response cap: at most 1024 per-hash outcomes
                // cannot legitimately approach 1 MiB; an oversized
                // verdict is unknowable, so it retries like a garbled one.
                match kasirmu_core::sync_client::read_sync_response_json::<serde_json::Value>(
                    r,
                    kasirmu_core::sync_client::SYNC_SMALL_RESPONSE_MAX_BYTES,
                    "image batch",
                )
                .await
                {
                    Ok(json) => {
                        // Parse per-hash results from the batch response.
                        // Response shape: { results: [{ hash: "..."|null, status: "stored"|"duplicate"|"rejected" }] }
                        parse_batch_outcomes(&json)
                    }
                    Err(e) => {
                        tracing::error!(error = %e, "image push: failed to parse batch response");
                        self.mark_all_failed(batch_hashes).await;
                        return None;
                    }
                }
            }
            Ok(r) => {
                let status = r.status();
                let body = kasirmu_core::sync_client::take_sync_error_text(
                    r,
                    kasirmu_core::sync_client::SYNC_ERROR_BODY_MAX_BYTES,
                )
                .await;
                tracing::warn!(status = %status, body = %body, "image push: batch rejected");
                self.mark_all_failed(batch_hashes).await;
                return None;
            }
            Err(e) => {
                tracing::warn!(error = %e, "image push: network error");
                self.mark_all_failed(batch_hashes).await;
                return None;
            }
        };

        Some(outcomes)
    }

    /// One drain cycle: peek queue → read files → POST → process outcomes.
    async fn drain_once(&self) {
        // Phase 1: brief DB lock — read config + peek push batch.
        let (config, pending) = {
            let db = self.db.lock().await;
            let store = Store::new(&db);
            let config = SyncConfig::from_settings(&store).ok().flatten();
            // `read_push_batch` refuses on a failed read instead of returning an
            // empty batch; `None` here means the read FAILED, which is not the same
            // thing as a queue with nothing due.
            let Some(pending) = read_push_batch(&store) else {
                return;
            };
            (config, pending)
        };

        let Some(config) = config else {
            tracing::trace!("image push: sync not configured, skipping");
            return;
        };
        if pending.is_empty() {
            tracing::trace!("image push: queue empty");
            return;
        }

        let Some((config, token)) = Self::validated_config(config) else {
            return;
        };

        // Fail closed when the bounded client could not be built:
        // skip the cycle before any queue attempt is burned.
        let Some(client) = self.client.clone() else {
            tracing::error!("image push: HTTP client unavailable; skipping this cycle");
            return;
        };

        // Phase 1b: fetch the server-side `missing_hashes` nudge and
        // reorder pending hashes so the cloud's missing set is pushed
        // first (spec 0046b §3.6).  On failure we fall back to queue order.
        let missing_set = self
            .fetch_missing_set(&client, &config, &token, &pending)
            .await;
        let ordered = reorder_missing_first(&pending, missing_set.as_ref());

        let (frames, batch_hashes, missing_files) = self.read_batch_frames(&ordered).await;

        // O-M39: accumulate missing file failures and mark under a single lock hold
        if !missing_files.is_empty() {
            let db = self.db.lock().await;
            let store = Store::new(&db);
            for hash in &missing_files {
                let _ = store.mark_push_attempt(hash, false);
            }
        }

        if batch_hashes.is_empty() {
            return;
        }

        let Some(outcomes) = self
            .post_batch(&client, &config, &token, frames, &batch_hashes)
            .await
        else {
            return;
        };

        // Phase 4: apply per-hash outcomes (brief DB lock per hash).
        let db = self.db.lock().await;
        let store = Store::new(&db);
        for hash in &batch_hashes {
            let success = outcome_is_success(&outcomes, hash);
            // One `if let`, not `if !success { if let … }`: clippy's
            // `collapsible_if` only offers a let-chain, and this crate is
            // edition 2021, which does not have them.
            if let Some(status) = outcomes.get(hash).filter(|_| !success) {
                tracing::warn!(hash, status = %status, "image push: rejected");
            }
            if let Err(e) = store.mark_push_attempt(hash, success) {
                tracing::error!(hash, error = %e, "image push: mark_push_attempt failed");
            }
        }
    }

    /// Fetch the server-side `missing_hashes` nudge for the candidate hashes
    /// (`GET /api/v1/images:missing?hashes=...`).  Returns `None` on any
    /// error — the caller falls back to queue order, never blocks a push.
    async fn fetch_missing_set(
        &self,
        client: &reqwest::Client,
        config: &SyncConfig,
        token: &str,
        pending: &[(String, i64, i32)],
    ) -> Option<std::collections::HashSet<String>> {
        if pending.is_empty() {
            return Some(std::collections::HashSet::new());
        }
        let joined: Vec<String> = pending.iter().map(|(hash, _, _)| hash.clone()).collect();
        let url = format!(
            "{}/api/v1/images:missing?hashes={}",
            config.server_url.trim_end_matches('/'),
            joined.join(",")
        );
        let resp = match client.get(&url).bearer_auth(token).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => {
                tracing::warn!("image push: missing-set fetch failed, using queue order");
                return None;
            }
        };
        match kasirmu_core::sync_client::read_sync_response_json::<serde_json::Value>(
            resp,
            kasirmu_core::sync_client::SYNC_SMALL_RESPONSE_MAX_BYTES,
            "image missing-set",
        )
        .await
        {
            Ok(json) => {
                let set: std::collections::HashSet<String> = json["missing_hashes"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|v| v.as_str().map(str::to_owned))
                            .collect()
                    })
                    .unwrap_or_default();
                Some(set)
            }
            Err(e) => {
                tracing::warn!(error = %e, "image push: missing-set parse failed, using queue order");
                None
            }
        }
    }

    /// Mark all given hashes as failed (network error or server rejection).
    async fn mark_all_failed(&self, hashes: &[String]) {
        let db = self.db.lock().await;
        let store = Store::new(&db);
        for hash in hashes {
            if let Err(e) = store.mark_push_attempt(hash, false) {
                tracing::error!(hash, error = %e, "image push: mark_push_attempt (all-failed) error");
            }
        }
    }
}

/// Missing hashes first, queue order preserved within each group; no
/// missing set (fetch failed) keeps queue order. Pure decision extracted
/// from `drain_once` so the ordering is testable without HTTP.
fn reorder_missing_first(
    pending: &[(String, i64, i32)],
    missing: Option<&std::collections::HashSet<String>>,
) -> Vec<(String, i64, i32)> {
    let Some(missing) = missing else {
        return pending.to_vec();
    };
    let mut ordered = Vec::with_capacity(pending.len());
    ordered.extend(
        pending
            .iter()
            .filter(|item| missing.contains(&item.0))
            .cloned(),
    );
    ordered.extend(
        pending
            .iter()
            .filter(|item| !missing.contains(&item.0))
            .cloned(),
    );
    ordered
}

/// Parse per-hash results from the batch response
/// (`{ results: [{ hash, status }] }`). Both defaults fail CLOSED: an
/// unrecognised status maps to the retry branch via
/// [`outcome_is_success`], and a missing `hash` inserts under "" which no
/// real hash can match. A garbled or drifted response therefore cannot be
/// mistaken for a successful push — the image is retried, never silently
/// marked done.
///
/// A hash named twice is the same garble in duplicate form: last-wins
/// insertion let `rejected` then `stored` remove the queue row as a
/// success on a response that also said the opposite. Contradictory
/// verdicts (one success-class, one not) resolve to `rejected` in either
/// order; duplicates that agree — including the two success spellings,
/// `stored` and `duplicate`, which both mean the server holds the image —
/// keep their verdict.
fn parse_batch_outcomes(json: &serde_json::Value) -> std::collections::HashMap<String, String> {
    let mut map: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if let Some(results) = json["results"].as_array() {
        for item in results {
            let status = item["status"].as_str().unwrap_or("rejected");
            let hash = item["hash"].as_str().unwrap_or_default().to_owned();
            let success_class = |s: &str| matches!(s, "stored" | "duplicate");
            match map.get(&hash) {
                Some(existing) if success_class(existing.as_str()) != success_class(status) => {
                    map.insert(hash, "rejected".to_owned());
                }
                _ => {
                    map.insert(hash, status.to_owned());
                }
            }
        }
    }
    map
}

/// Success is only an explicit stored/duplicate for that exact hash.
fn outcome_is_success(outcomes: &std::collections::HashMap<String, String>, hash: &str) -> bool {
    matches!(
        outcomes.get(hash).map(|s| s.as_str()),
        Some("stored" | "duplicate")
    )
}

/// Generate a uniform random delay in [min, max] seconds.
fn rand_jitter(min: u64, max: u64) -> std::time::Duration {
    use rand::RngExt;
    // Clamp inverted bounds: random_range panics on an empty range, and a
    // misconfigured OZ_IMG_PUSH_JITTER_MIN/MAX pair must not kill the daemon.
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let secs: u64 = rand::rng().random_range(lo..=hi);
    std::time::Duration::from_secs(secs)
}

#[cfg(test)]
#[path = "image_push_tests.rs"]
mod tests;
