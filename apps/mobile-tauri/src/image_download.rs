//! Tablet image download manager (spec 0046b §3.7).
//!
//! Background daemon that keeps the local image cache (`$APPCACHE/images/`)
//! in sync with the catalog.  The missing-hash set is computed at each cycle
//! from the product image assignments already applied to the local store
//! (referenced hashes minus files present on disk) — no polling of "what's
//! new".  Downloads are **primary-first** (slot-1 before slot 2..5),
//! per-hash `GET /api/v1/images/{hash16}` (immutable `Cache-Control` +
//! per-hash 404 granularity), at most `cycle_cap()` (default 40) images per
//! cycle with 2
//! in-flight GETs.  An LRU tracker evicts the least-recently-used files when
//! the cache exceeds the configured budget (default 256 MB).
//!
//! The cache is content-addressed, so nothing is trusted by name alone:
//! a referenced hash must match the 16-lowercase-hex grammar before it
//! reaches a URL or a filesystem path, a downloaded body is streamed
//! under a 48 KiB cap (the ingest hard-reject) and must be a WebP
//! declaring at most 512 px per side (the shared core dimension gate
//! the cloud upload doors apply) and hash to the referenced name
//! before it is cached, and a cached file that no longer verifies is
//! treated as missing and re-downloaded instead of being served
//! forever.

use std::collections::VecDeque;
use std::time::UNIX_EPOCH;

use kasirmu_core::sync_client::SyncConfig;

/// ── Configuration (tunable — tweak at the top) ─────────────────────────
///
/// All pull-scheduler knobs are collected here.  They ship with sensible
/// defaults for single-region fleets (≤100 devices, ≤50k images/tenant).
/// Override any via the corresponding `OZ_IMG_*` env var at container
/// launch.
///
/// | Accessor | Default | Env var | Purpose |
/// |---|---|---|---|
/// | `jitter_min()` | 60 s | `OZ_IMG_PULL_JITTER_MIN` | Min wake interval |
/// | `jitter_max()` | 300 s | `OZ_IMG_PULL_JITTER_MAX` | Max wake interval |
/// | `cycle_cap()` | 40 | `OZ_IMG_PULL_CYCLE_CAP` | Max images per cycle |
/// | `max_in_flight()` | 2 | `OZ_IMG_PULL_MAX_IN_FLIGHT` | Concurrent GETs |
/// | `default_budget_bytes()` | 256 MB | `OZ_IMG_PULL_BUDGET_BYTES` | LRU eviction budget |
#[allow(dead_code)]
pub(crate) fn jitter_min() -> u64 {
    // Bounded, mirroring the image-push knobs: 0/0 is a busy loop
    // hammering the server, and a typo'd millisecond value (300000)
    // sleeps the scheduler for days. Spec cadence is 60..300 s; an
    // hour is generous override room.
    env_knob("OZ_IMG_PULL_JITTER_MIN", 60, 1, 3600)
}
#[allow(dead_code)]
pub(crate) fn jitter_max() -> u64 {
    env_knob("OZ_IMG_PULL_JITTER_MAX", 300, 1, 3600)
}
fn cycle_cap() -> usize {
    // Bounded: 0 downloads nothing every cycle (the cache silently
    // never fills); an unbounded value queues the whole catalog into
    // one cycle.
    env_knob("OZ_IMG_PULL_CYCLE_CAP", 40, 1, 1024) as usize
}
fn max_in_flight() -> usize {
    // Bounded: 0 stalls the download semaphore forever; an unbounded
    // value opens that many concurrent GETs against the server.
    env_knob("OZ_IMG_PULL_MAX_IN_FLIGHT", 2, 1, 32) as usize
}
fn default_budget_bytes() -> u64 {
    // Bounded: 0 (or a sub-image budget) evicts the whole cache every
    // cycle, re-downloading it forever; 16 GiB is generous headroom
    // over the 256 MB default.
    env_knob(
        "OZ_IMG_PULL_BUDGET_BYTES",
        256 * 1024 * 1024,
        1024 * 1024,
        16 * 1024 * 1024 * 1024,
    )
}

/// Generate a uniform random delay in [min, max] seconds.
#[allow(dead_code)]
pub(crate) fn rand_jitter(min: u64, max: u64) -> std::time::Duration {
    use rand::RngExt;
    // A misconfigured MIN > MAX pair must not panic the scheduler
    // task (random_range on an empty range panics); swap, as image-push
    // does.
    let (lo, hi) = if min <= max { (min, max) } else { (max, min) };
    let secs: u64 = rand::rng().random_range(lo..=hi);
    std::time::Duration::from_secs(secs)
}

/// Read a bounded knob from the environment. An absent, unparseable,
/// or out-of-range value falls back to `default` — the same treatment
/// an unparseable value always had — with a warning when a present
/// value was rejected, so a misconfiguration is visible in the log
/// instead of silently stalling or busy-looping the scheduler.
/// Mirror of the image-push knob gate in platform-sync.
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
            "image download: ignoring out-of-range knob value, using default"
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

/// Decide whether an image-download cycle may run, and with which cache
/// directory. `None` means skip the cycle: the manager reads, writes and
/// evicts under `<cache_dir>/images/`, so a relative fallback would do
/// that under whatever directory the process was launched in. Mirrors
/// the desktop image-push gate (`resolve_image_push_cache_dir`).
#[allow(dead_code)] // called from setup_lan, which is cfg(not(test))
pub(crate) fn resolve_image_download_cache_dir<E: std::fmt::Display>(
    resolved: Option<Result<std::path::PathBuf, E>>,
) -> Option<std::path::PathBuf> {
    match resolved {
        Some(Ok(dir)) if dir.is_absolute() => Some(dir),
        Some(Ok(dir)) => {
            tracing::warn!(cache_dir = %dir.display(), "image download: app cache dir is not absolute; skipping cycle");
            None
        }
        Some(Err(e)) => {
            tracing::warn!(error = %e, "image download: no app cache dir; skipping cycle");
            None
        }
        None => {
            tracing::warn!("image download: no app handle; skipping cycle");
            None
        }
    }
}

// ── Content verification ───────────────────────────────────────────────

/// Largest image the cache will hold: the ingest pipeline's hard
/// reject (48 KiB). A body larger than this was never a transcoded
/// product image, whatever the server claims.
const MAX_IMAGE_BYTES: usize = 48 * 1024;

/// Strict hash16 grammar (16 lowercase hex chars) — the same rule the
/// server applies. A referenced hash comes from synced/imported rows,
/// so it is checked before it reaches a URL path or a filesystem path,
/// where `../` would escape the images directory.
fn is_valid_hash16(s: &str) -> bool {
    kasirmu_core::db::Hash16::is_valid(s)
}

/// First 16 hex chars of the SHA-256 digest — the content address.
fn sha256_hex16(bytes: &[u8]) -> String {
    use sha2::Digest;
    hex::encode(&sha2::Sha256::digest(bytes)[..8])
}

/// Whether `bytes` may be cached under `hash`: within the size cap,
/// a WebP whose declared canvas fits the 512 px ceiling, and hashing
/// to exactly that name.
///
/// The dimension gate mirrors the cloud upload doors through the
/// shared core parser (`kasirmu_core::webp::is_bounded_webp`),
/// fail-closed on malformed or animated headers. The tablet cannot
/// trust that every body it is offered passed the cloud door —
/// legacy stored bodies and a compromised or misconfigured server
/// are both in scope — and the tablet decoder is where a declared
/// 16383x16383 canvas would be allocated, so the bound is re-checked
/// here, before cache/write, even when the hash matches.
fn verified_image_bytes(hash: &str, bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= MAX_IMAGE_BYTES
        && kasirmu_core::webp::is_bounded_webp(bytes)
        && sha256_hex16(bytes) == hash
}

/// Whether the cached file at `path` still verifies for `hash`. The
/// read is bounded (`take(cap + 1)`) and the file must be a regular
/// file within the cap, so a poisoned oversize/FIFO/device entry is
/// refused without buffering it. `Ok(false)` is proven absent/corrupt;
/// `Err` is unreadable -- it proves nothing about the bytes, so the
/// caller must not delete the file as poisoned on its strength.
async fn cached_image_verifies(path: &std::path::Path, hash: &str) -> std::io::Result<bool> {
    use tokio::io::AsyncReadExt;
    // Metadata before open: opening a FIFO blocks until a writer
    // appears, so a non-regular entry must be refused without opening.
    let in_cap = |meta: &std::fs::Metadata| {
        meta.is_file() && meta.len() >= 1 && meta.len() <= MAX_IMAGE_BYTES as u64
    };
    match tokio::fs::metadata(path).await {
        Ok(meta) if in_cap(&meta) => {}
        Ok(_) => return Ok(false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    }
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if !in_cap(&file.metadata().await?) {
        return Ok(false);
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_IMAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .await?;
    Ok(verified_image_bytes(hash, &bytes))
}

/// Stream a response body under the size cap and verify it for `hash`.
/// At most `MAX_IMAGE_BYTES` is ever buffered: the chunk that would
/// cross the cap aborts the download instead of being accumulated, so
/// a hostile or broken server cannot make the tablet buffer an
/// unbounded body. `None` means retry next cycle.
async fn read_bounded_verified_body(mut resp: reqwest::Response, hash: &str) -> Option<Vec<u8>> {
    let mut body: Vec<u8> = Vec::new();
    loop {
        match resp.chunk().await {
            Ok(Some(chunk)) => {
                let Some(total) = body.len().checked_add(chunk.len()) else {
                    tracing::warn!(
                        hash,
                        "image download: body length overflow, retrying next cycle"
                    );
                    return None;
                };
                if total > MAX_IMAGE_BYTES {
                    tracing::warn!(
                        hash,
                        cap = MAX_IMAGE_BYTES,
                        "image download: body exceeds cap, retrying next cycle"
                    );
                    return None;
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(e) => {
                tracing::warn!(hash, error = %e, "image download: body read failed, retrying next cycle");
                return None;
            }
        }
    }
    if body.is_empty() {
        tracing::warn!(hash, "image download: empty body, retrying next cycle");
        return None;
    }
    if !verified_image_bytes(hash, &body) {
        tracing::warn!(
            hash,
            bytes = body.len(),
            "image download: body is not a bounded WebP hashing to the referenced name, retrying next cycle"
        );
        return None;
    }
    Some(body)
}

// ── LRU tracker ────────────────────────────────────────────────────────

/// Tracks the cached image files and their last-access order for LRU
/// eviction.  A file counts toward the budget by its on-disk size.
#[derive(Debug)]
pub struct LruTracker {
    /// In-memory LRU order (hash, size_bytes) — most-recently-used last.
    entries: VecDeque<(String, u64)>,
    /// Total bytes currently tracked.
    total_bytes: u64,
    /// Eviction budget in bytes.
    budget_bytes: u64,
}

#[allow(dead_code)]
impl LruTracker {
    /// Create an empty tracker with the given budget.
    pub fn new(budget_bytes: u64) -> Self {
        Self {
            entries: VecDeque::new(),
            total_bytes: 0,
            budget_bytes,
        }
    }

    /// The default 256 MB budget.
    pub fn with_default_budget() -> Self {
        Self::new(default_budget_bytes())
    }

    /// Record a cache hit / download: removes any prior entry and re-adds
    /// `(hash, size)` as most-recently-used.
    pub fn touch(&mut self, hash: &str, size_bytes: u64) {
        let mut prior_size = 0u64;
        self.entries.retain(|(h, size)| {
            if h == hash {
                prior_size = *size;
                false
            } else {
                true
            }
        });
        self.total_bytes = self
            .total_bytes
            .saturating_sub(prior_size)
            .saturating_add(size_bytes);
        self.entries.push_back((hash.to_owned(), size_bytes));
    }

    /// Remove a hash (e.g. file deleted externally). Returns the freed bytes.
    pub fn remove(&mut self, hash: &str) -> u64 {
        let mut freed = 0;
        self.entries.retain(|(h, size)| {
            if h == hash {
                freed = *size;
                false
            } else {
                true
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(freed);
        freed
    }

    /// Evict least-recently-used files until the total is within budget.
    /// Returns the `(hash, size)` pairs that should be deleted from
    /// disk; the size rides along so a failed delete can restore the
    /// entry exactly (see [`Self::restore_failed_evictions`]).
    pub fn evict(&mut self) -> Vec<(String, u64)> {
        self.evict_except(&std::collections::HashSet::new())
    }

    /// Like [`Self::evict`], but never evicts a protected hash: the
    /// least-recently-used unprotected entry is the victim instead.
    /// Stops when only protected entries remain, even if they alone
    /// exceed the budget -- the caller decides when protection ends
    /// (seed time protects referenced hashes until the present scan
    /// has refreshed their recency; the cycle-end eviction then
    /// enforces the budget without protection).
    pub fn evict_except(
        &mut self,
        protected: &std::collections::HashSet<&str>,
    ) -> Vec<(String, u64)> {
        let mut to_delete = Vec::new();
        while self.total_bytes > self.budget_bytes {
            let Some(index) = self
                .entries
                .iter()
                .position(|(hash, _)| !protected.contains(hash.as_str()))
            else {
                break;
            };
            // INVARIANT: index came from position() on this same entries
            // collection, with no mutation between the search and here.
            let (hash, size) = self.entries.remove(index).expect("index from position");
            self.total_bytes = self.total_bytes.saturating_sub(size);
            to_delete.push((hash, size));
        }
        to_delete
    }

    /// Put back eviction victims whose file could not be deleted.
    ///
    /// Eviction removes the entry before the caller unlinks the
    /// file; discarding a failed unlink left the bytes on disk
    /// outside the LRU -- uncounted and unevictable for the life of
    /// the process. Restoring at the front keeps the victim at its
    /// LRU rank (a failed delete must not promote it), so the next
    /// eviction retries it first. A hash tracked again in the
    /// meantime already counts its bytes and is not duplicated.
    pub fn restore_failed_evictions(&mut self, failed: Vec<(String, u64)>) {
        for (hash, size) in failed.into_iter().rev() {
            if self.entries.iter().any(|(h, _)| h == &hash) {
                continue;
            }
            self.total_bytes = self.total_bytes.saturating_add(size);
            self.entries.push_front((hash, size));
        }
    }

    /// Total bytes currently tracked.
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// The configured budget.
    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    /// Number of tracked entries.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the tracker holds no entries.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

// ── Download manager ───────────────────────────────────────────────────

/// The tablet download manager.
pub struct ImageDownloadManager {
    /// Base URL + auth resolved per cycle (config may change at runtime).
    /// `None` when the timed client could not be built: the manager then
    /// downloads nothing rather than falling back to an untimed default
    /// client (see [`build_image_client`]).
    client: Option<reqwest::Client>,
    /// LRU budget.
    lru: LruTracker,
    /// Whether the LRU has been seeded from disk yet.
    seeded: bool,
}

/// How long an image GET may spend establishing its TCP connection.
/// An unreachable host otherwise stalls inside `send()` — neither the
/// read timeout (which starts once a response exists) nor a body cap
/// bounds that wait. Mirrors the 10 s connect budget the sync and
/// payment clients already use.
const IMAGE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Per-read ceiling once a response exists: a server that drips or
/// stalls mid-body fails the download instead of holding an in-flight
/// slot for the whole cycle. Images are at most 48 KiB, so 15 s of
/// silence is never a healthy transfer.
const IMAGE_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Whole-request ceiling (connect through body). Unlike the APK
/// updater, whose payload is ~105 MB, an image here is capped at
/// 48 KiB, so a total budget cannot abort a healthy download — it
/// only bounds a silent or trickling server.
const IMAGE_TOTAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// Build the HTTP client used for image downloads.
///
/// Split out from the manager only so a test can hand it millisecond
/// budgets and prove the ceiling really fires against a silent
/// server; production always passes the constants above (the same
/// split as the updater's `build_download_client`).
///
/// Fail-closed: a builder failure (TLS/resolver init) yields `None` and
/// the manager downloads nothing. The previous `unwrap_or_default()`
/// fallback silently substituted `reqwest::Client::default()` — a client
/// with NO connect/read/total timeouts — so the one path where the
/// timed client could not be built was exactly the path that could
/// stall a download slot forever against a silent server.
fn build_image_client(
    connect_timeout: std::time::Duration,
    read_timeout: std::time::Duration,
    total_timeout: std::time::Duration,
) -> Option<reqwest::Client> {
    finish_client_build(
        reqwest::Client::builder()
            // The request carries the sync bearer token to a validated
            // base URL; nothing may re-aim it afterwards. No env/system
            // proxy (a proxy would receive the token in cleartext on an
            // http base — the sync transport sets `no_proxy` for the
            // same reason) and no redirects (reqwest's default follows
            // up to 10 hops to any target — private/LAN, cleartext
            // downgrade, attacker origin — making the tablet a confused
            // deputy; the image endpoint serves bytes directly and
            // server migration is a 421 JSON signal, never a 3xx, so a
            // redirect is a refusal that retries next cycle).
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .pool_max_idle_per_host(4)
            .connect_timeout(connect_timeout)
            .read_timeout(read_timeout)
            .timeout(total_timeout)
            .build(),
    )
}

/// Map a client-builder result to the manager's client: success keeps
/// the timed client, failure is `None` (download nothing), never an
/// untimed default. Split out so the failure arm is testable without
/// needing to make reqwest's builder actually fail.
fn finish_client_build<E: std::fmt::Display>(
    result: Result<reqwest::Client, E>,
) -> Option<reqwest::Client> {
    match result {
        Ok(client) => Some(client),
        Err(e) => {
            tracing::error!(
                error = %e,
                "image download: timed HTTP client failed to build; downloads disabled (no untimed fallback)"
            );
            None
        }
    }
}

/// Construction gates: canonical base URL + usable API key, or `None`
/// to skip the cycle. Mirrors the sync transport / image-push gate
/// (`validated_base_url` in platform-sync is crate-private, so the
/// rule is restated here): a configured server URL that is not an
/// absolute http(s) base URL — blank, garbage, non-http,
/// credential-bearing, query/fragment — must be refused before the
/// bearer token is sent to whatever the string names, and a key
/// carrying whitespace/control characters (blank included) is not a
/// credential. A padded/trailing-slash spelling of a real base URL
/// canonicalises. Neither value is ever logged: both may carry
/// credentials.
fn validated_download_config(config: &SyncConfig) -> Option<(String, String)> {
    let target = config.server_url.trim();
    let url = reqwest::Url::parse(target).ok()?;
    let is_base = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    if !is_base {
        tracing::warn!(
            "image download: configured sync_server_url is not an absolute http(s) base URL"
        );
        return None;
    }
    let token = match &config.api_key {
        Some(k) if !k.is_empty() && !k.chars().any(|c| c.is_whitespace() || c.is_control()) => {
            k.clone()
        }
        _ => {
            tracing::warn!("image download: no usable API key configured");
            return None;
        }
    };
    Some((target.trim_end_matches('/').to_owned(), token))
}

/// What one download cycle may run on: the optional sync config
/// (absent sits downloads out) plus the referenced image hashes
/// with their sizes; `None` sits the whole cycle out.
type CycleInputs = Option<(Option<SyncConfig>, Vec<(String, i32)>)>;

/// Judge the two phase-1 store reads: the inputs a cycle may run
/// on, or `None` to sit this cycle out entirely.
///
/// The two reads gate different work. Housekeeping (LRU seeding
/// and budget eviction) is local and needs only the referenced
/// set, so it may run whenever that read succeeded -- protecting
/// referenced hashes. Downloads additionally need a config, so
/// an absent config (sync disabled/unconfigured) or a failed
/// config read yields `None` config: housekeeping still runs,
/// downloads sit out. Only a failed referenced-images read
/// aborts everything: without the referenced set, eviction
/// cannot tell a still-referenced image from an orphan, and
/// reading the failure as an empty catalog (the old
/// `unwrap_or_default()`) would evict on that false proof.
/// Failures warn (every other failure in this module warns);
/// an empty catalog that was actually read stays empty.
/// Generic over the error types so the decision is testable
/// without breaking a real store, the
/// `resolve_image_download_cache_dir` split.
fn cycle_inputs<E1: std::fmt::Display, E2: std::fmt::Display>(
    config: Result<Option<SyncConfig>, E1>,
    referenced: Result<Vec<(String, i32)>, E2>,
) -> CycleInputs {
    let referenced = match referenced {
        Ok(referenced) => referenced,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "image download: referenced-images read failed, retrying next cycle"
            );
            return None;
        }
    };
    let config = match config {
        Ok(config) => config,
        Err(e) => {
            tracing::warn!(
                error = %e,
                "image download: sync config read failed, downloads retry next cycle"
            );
            None
        }
    };
    Some((config, referenced))
}

impl ImageDownloadManager {
    /// Create a new manager with the default 256 MB budget.
    pub fn new() -> Self {
        Self {
            client: build_image_client(
                IMAGE_CONNECT_TIMEOUT,
                IMAGE_READ_TIMEOUT,
                IMAGE_TOTAL_TIMEOUT,
            ),
            lru: LruTracker::with_default_budget(),
            seeded: false,
        }
    }

    /// One download cycle against the given store DB and cache dir.
    ///
    /// Phases (never holding the DB lock across the network):
    /// 1. Brief lock — resolve sync config + referenced hash set.
    /// 2. Async — compute missing (referenced minus present on disk),
    ///    download primaries first, up to `cycle_cap()` per cycle (default
    ///    40, tunable via `OZ_IMG_PULL_CYCLE_CAP`), 2 GETs in flight.
    /// 3. Brief lock — persist any hash-state (not required for v1; the
    ///    missing set is recomputed every cycle = self-healing).
    pub async fn run_cycle(
        &mut self,
        db: &tokio::sync::Mutex<rusqlite::Connection>,
        cache_dir: &std::path::Path,
    ) {
        // Phase 1: brief lock. No client gate here: housekeeping
        // below is local and must run even when downloads cannot
        // (no timed client, sync disabled, unreadable config).
        let inputs = {
            let guard = db.lock().await;
            let store = kasirmu_core::Store::new(&guard);
            // Collect all (hash, slot) assignments from product_images.
            cycle_inputs(
                SyncConfig::from_settings(&store),
                store.list_all_product_images(),
            )
        };

        let Some((config, referenced)) = inputs else {
            return;
        };

        // Referenced, grammar-valid hashes: the seed-time eviction
        // below protects them, and the present scan diffs against
        // them.
        let referenced_valid: std::collections::HashSet<&str> = referenced
            .iter()
            .map(|(hash, _)| hash.as_str())
            .filter(|hash| is_valid_hash16(hash))
            .collect();

        // Seed the LRU from disk on first cycle, before the download
        // gates below: seeding and its budget eviction are local
        // housekeeping that need neither a timed client, a present
        // or usable server config, nor a non-empty catalog. Gating
        // them behind any of those left an over-budget cache (and
        // crash-leftover temps) on disk forever on a tablet whose
        // images were all removed, whose stored config no longer
        // validates, or that never enables sync. Only a seed scan
        // that actually ran marks seeded: a failed scan is retried
        // next cycle instead of leaving pre-existing cache files
        // outside the LRU (uncounted, never evicted) for the
        // process's life.
        if !self.seeded {
            self.seeded = self.seed_lru(cache_dir, &referenced_valid);
        }

        // Download gates. When any is closed the cycle is
        // housekeeping-only: still enforce the budget against
        // tracked entries (a retained failed eviction must retry,
        // not wait for sync to be enabled), protecting referenced
        // hashes -- with downloads gated off, a referenced image
        // deleted here cannot be re-fetched, and no present scan
        // refreshed its recency.
        let download_config = if self.client.is_none() {
            tracing::warn!(
                "image download: no timed HTTP client; downloads disabled (fail-closed)"
            );
            None
        } else {
            config.as_ref().and_then(validated_download_config)
        };
        let Some((base_url, token)) = download_config else {
            self.evict_over_budget_except(cache_dir, &referenced_valid);
            return;
        };
        // No empty-catalog early return: with nothing referenced the
        // present scan finds nothing to refresh and the missing set
        // is empty, so the cycle reaches the cycle-end eviction in
        // `download_missing` and the budget bound still holds.

        let Some(present) = self.scan_present_images(cache_dir, &referenced_valid).await else {
            return;
        };
        let missing = Self::missing_images(&referenced, &present);

        // Download up to CYCLE_CAP, MAX_IN_FLIGHT at a time. Each task
        // fetches one hash and returns its bytes; the caller writes the file
        // atomically and updates the LRU (self-healing on failure — the
        // missing set is recomputed every cycle).
        self.download_missing(&missing, &base_url, &token, cache_dir)
            .await;

        // Phase 3: no persistence needed (missing set recomputed per cycle).
    }

    /// Scan the cache for referenced images whose bytes still verify.
    /// `None` aborts the cycle: a scan that cannot prove what is
    /// present must download and evict nothing (see below).
    async fn scan_present_images(
        &mut self,
        cache_dir: &std::path::Path,
        referenced_valid: &std::collections::HashSet<&str>,
    ) -> Option<std::collections::HashSet<String>> {
        // Phase 2: compute missing set (referenced minus present on disk).
        // O-M33: Scan the images directory once with read_dir into a HashSet and diff
        // in memory, rather than issuing N sequential try_exists stat syscalls.
        // Only referenced, grammar-valid hashes are candidates, and a
        // candidate file counts as present only if its bytes still
        // verify (size cap, bounded WebP header, content hash): a zero-byte,
        // truncated, oversize or otherwise poisoned file is deleted and
        // re-downloaded instead of being counted present forever.
        let images_dir = cache_dir.join("images");
        let mut present: std::collections::HashSet<String> = std::collections::HashSet::new();
        // A scan that cannot run proves nothing about what is
        // present -- only NotFound proves an empty cache (the seed
        // scan's rule, above). Reading any other failure as "nothing
        // present" made every referenced image look missing: the
        // cycle re-downloaded images it already held and reached the
        // unprotected cycle-end eviction without the hit-refresh
        // that protection relies on, evicting still-referenced
        // images ahead of newer unreferenced ones. Abort and retry
        // next cycle instead, downloading and evicting nothing; a
        // mid-scan entry error is the same partial proof.
        let mut dir = match tokio::fs::read_dir(&images_dir).await {
            Ok(dir) => Some(dir),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "image download: present scan failed, retrying next cycle"
                );
                return None;
            }
        };
        if let Some(dir) = dir.as_mut() {
            loop {
                let entry = match dir.next_entry().await {
                    Ok(Some(entry)) => entry,
                    Ok(None) => break,
                    Err(e) => {
                        tracing::warn!(
                            error = %e,
                            "image download: present scan failed mid-scan, retrying next cycle"
                        );
                        return None;
                    }
                };
                if !self
                    .handle_present_entry(entry, referenced_valid, &mut present)
                    .await
                {
                    return None;
                }
            }
        }
        Some(present)
    }

    /// Classify one cache entry during the present scan. Returns
    /// `false` when the entry is partial proof and the cycle must
    /// abort; `true` to keep scanning.
    async fn handle_present_entry(
        &mut self,
        entry: tokio::fs::DirEntry,
        referenced_valid: &std::collections::HashSet<&str>,
        present: &mut std::collections::HashSet<String>,
    ) -> bool {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            return true;
        };
        let Some(hash) = name.strip_suffix(".webp") else {
            return true;
        };
        if !referenced_valid.contains(hash) {
            return true;
        }
        // A per-entry error on a referenced hash is partial
        // proof, like a mid-scan failure: abort, don't skip.
        let ft = match entry.file_type().await {
            Ok(ft) => ft,
            Err(e) => {
                tracing::warn!(hash, error = %e, "image download: entry unreadable");
                return false;
            }
        };
        if !ft.is_file() {
            // A directory (or other non-regular entry)
            // squatting on a referenced content-addressed
            // name wedged the cache forever: it read as
            // missing, the image was downloaded, and the
            // atomic rename onto a directory failed every
            // cycle. Nothing legitimate lives there, so
            // retire it and let the download land.
            tracing::warn!(
                hash,
                "image download: non-regular entry squatting on referenced hash, retiring it"
            );
            if ft.is_dir() {
                let _ = tokio::fs::remove_dir_all(entry.path()).await;
            } else {
                let _ = tokio::fs::remove_file(entry.path()).await;
            }
            self.lru.remove(hash);
            return true;
        }
        match cached_image_verifies(&entry.path(), hash).await {
            Ok(true) => {
                present.insert(hash.to_owned());
                // A verified present file is a cache hit: refresh
                // its recency, or a frequently referenced image
                // keeps its seed-time rank and is evicted ahead
                // of newer entries nothing references.
                if let Ok(meta) = tokio::fs::metadata(entry.path()).await {
                    self.lru.touch(hash, meta.len());
                }
            }
            Ok(false) => {
                tracing::warn!(
                    hash,
                    "image download: cached file does not verify, re-downloading"
                );
                let _ = tokio::fs::remove_file(entry.path()).await;
                self.lru.remove(hash);
            }
            Err(e) => {
                // Unreadable is not corrupt; abort (see above).
                tracing::warn!(hash, error = %e, "image download: file unreadable");
                return false;
            }
        }
        true
    }

    /// Referenced images not verified present, de-duplicated and
    /// primary-first (stable sort by slot).
    fn missing_images(
        referenced: &[(String, i32)],
        present: &std::collections::HashSet<String>,
    ) -> Vec<(String, i32)> {
        let mut missing: Vec<(String, i32)> = Vec::new();
        let mut queued: std::collections::HashSet<&str> = std::collections::HashSet::new();
        for (hash, slot) in referenced {
            // Grammar first: an invalid hash never reaches a URL or a
            // filesystem path. De-duplicated so the same hash in
            // several slots is fetched once, not raced against itself.
            if !is_valid_hash16(hash) {
                tracing::warn!(
                    hash,
                    "image download: skipping hash outside the hash16 grammar"
                );
                continue;
            }
            if !present.contains(hash.as_str()) && queued.insert(hash.as_str()) {
                missing.push((hash.clone(), *slot));
            }
        }

        // Primary-first: stable sort by slot (slot 1 before 2..5), keeping
        // the assignment order within the same slot.
        missing.sort_by_key(|(_, slot)| *slot);
        missing
    }

    /// Download up to `cycle_cap()` missing images, `max_in_flight()` at a
    /// time. Each task fetches one hash and returns its bytes; the caller
    /// writes the file atomically and updates the LRU (self-healing on
    /// failure — the missing set is recomputed every cycle).
    async fn download_missing(
        &mut self,
        missing: &[(String, i32)],
        base_url: &str,
        token: &str,
        cache_dir: &std::path::Path,
    ) {
        // Fail-closed: no timed client, no downloads (see build_image_client).
        let Some(client) = self.client.clone() else {
            return;
        };
        let mut tasks = tokio::task::JoinSet::new();
        let mut downloaded = 0usize;
        let mut iter = missing.iter().take(cycle_cap()).peekable();
        while iter.peek().is_some() || !tasks.is_empty() {
            while tasks.len() < max_in_flight() {
                match iter.next() {
                    Some((hash, _slot)) => {
                        let url = format!("{base_url}/api/v1/images/{hash}");
                        let client = client.clone();
                        let bearer = token.to_owned();
                        let h = hash.clone();
                        tasks.spawn(async move {
                            let resp = client.get(&url).bearer_auth(&bearer).send().await;
                            match resp {
                                Ok(r) if r.status().is_success() => {
                                    // Streamed under the 48 KiB cap and
                                    // verified (bounded WebP + content hash)
                                    // before it can be cached. A failed,
                                    // empty, oversize or mismatched body
                                    // is NOT a successful image: caching
                                    // it under the referenced name would
                                    // serve wrong bytes forever, because
                                    // the missing set is "referenced minus
                                    // files present on disk". Retry next
                                    // cycle instead.
                                    let body = read_bounded_verified_body(r, &h).await;
                                    (h, body)
                                }
                                _ => (h, None), // 404/5xx/network → retry next cycle
                            }
                        });
                    }
                    None => break,
                }
            }
            if let Some(res) = tasks.join_next().await {
                match res {
                    Ok((hash, Some(bytes))) => {
                        // Defence in depth at the cache boundary: the
                        // download task already verified these bytes,
                        // and nothing unverified is written under a
                        // content-addressed name even if that changes.
                        if !is_valid_hash16(&hash) || !verified_image_bytes(&hash, &bytes) {
                            tracing::warn!(
                                hash,
                                "image download: refusing to cache unverified bytes"
                            );
                            continue;
                        }
                        let path = cache_dir.join("images").join(format!("{hash}.webp"));
                        if let Some(parent) = path.parent() {
                            let _ = tokio::fs::create_dir_all(parent).await;
                        }
                        // Atomic write (temp + rename).
                        let tmp = cache_dir.join("images").join(format!(".{hash}.dl-tmp"));
                        match tokio::fs::write(&tmp, &bytes).await {
                            Ok(()) => match tokio::fs::rename(&tmp, &path).await {
                                Ok(()) => {
                                    self.lru.touch(&hash, bytes.len() as u64);
                                    downloaded += 1;
                                }
                                Err(e) => {
                                    let _ = tokio::fs::remove_file(&tmp).await;
                                    tracing::warn!(hash, error = %e, "image download: rename failed");
                                }
                            },
                            Err(e) => {
                                let _ = tokio::fs::remove_file(&tmp).await;
                                tracing::warn!(hash, error = %e, "image download: write failed");
                            }
                        }
                    }
                    Ok((hash, None)) => {
                        tracing::warn!(hash, "image download: fetch failed, retrying next cycle");
                    }
                    Err(e) => {
                        tracing::warn!(error = %e, "image download: task join error");
                    }
                }
            }
        }
        let _ = downloaded;
        // Enforce the budget in the cycle that exceeded it. Eviction
        // used to run only at seed time (first cycle), so every
        // later download touched the LRU without anything ever
        // evicting again and the cache grew past its budget for the
        // life of the process.
        let mut failed_evictions = Vec::new();
        for (hash, size) in self.lru.evict() {
            match tokio::fs::remove_file(cache_dir.join("images").join(format!("{hash}.webp")))
                .await
            {
                Ok(()) => {}
                // Proven absent: the tracking may retire.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!(
                        hash,
                        error = %e,
                        "image download: eviction delete failed, keeping the entry tracked"
                    );
                    failed_evictions.push((hash, size));
                }
            }
        }
        self.lru.restore_failed_evictions(failed_evictions);
    }

    /// Seed the LRU from the on-disk cache (mtime-order = age estimate).
    ///
    /// `protected` names the hashes the catalog still references:
    /// seed-time eviction must never delete one. It runs before the
    /// present scan, so evicting by mtime alone deleted a referenced
    /// primary with an old mtime while a newer unreferenced file
    /// survived -- and with the server unreachable the tablet lost an
    /// image it already held. The cycle-end eviction (after the
    /// present scan refreshed referenced recency) enforces the
    /// budget without protection.
    ///
    /// Returns whether the scan proved the whole cache. A partial
    /// scan -- a mid-scan entry error, or a hash-named file whose
    /// metadata/mtime cannot be read -- applies nothing and
    /// returns `false` so the next cycle retries: seeding the
    /// readable subset as if it were the whole cache left the
    /// unscanned files uncounted and unevictable for the life of
    /// the process, and ran seed-time eviction on a partial set.
    /// Only entries proven foreign (non-hash names, non-regular
    /// files) or proven absent may be skipped in a complete scan.
    fn seed_lru(
        &mut self,
        cache_dir: &std::path::Path,
        protected: &std::collections::HashSet<&str>,
    ) -> bool {
        let img_dir = cache_dir.join("images");
        let entries = match std::fs::read_dir(&img_dir) {
            Ok(entries) => entries,
            // A missing images directory is a fresh install's empty
            // cache: the scan proved there is nothing to seed.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return true,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "image download: LRU seed scan failed, retrying next cycle"
                );
                return false;
            }
        };
        let Some(files) = scan_seed_entries(entries) else {
            // Apply nothing from a partial scan: no touches, no
            // seed-time eviction on a subset. Crash-leftover temps
            // retired during the scan stay retired -- proven by name
            // grammar alone, independent of scan completeness.
            return false;
        };
        self.apply_seed_lru(&img_dir, files, protected);
        true
    }

    /// Rank a complete seed scan into the LRU and enforce the budget.
    fn apply_seed_lru(
        &mut self,
        img_dir: &std::path::Path,
        mut files: Vec<(u128, String, u64)>,
        protected: &std::collections::HashSet<&str>,
    ) {
        // Oldest first (least-recently-used at the front).
        files.sort_by_key(|(mtime, _, _)| *mtime);
        for (_mtime, hash, size) in files {
            self.lru.touch(&hash, size);
        }
        // Evict anything already over budget, sparing referenced
        // hashes (see the `seed_lru` doc).
        let failed_evictions = delete_seed_evictions(img_dir, self.lru.evict_except(protected));
        self.lru.restore_failed_evictions(failed_evictions);
    }

    /// Evict tracked entries until within budget, sparing
    /// `protected` hashes. A victim whose delete fails (other
    /// than proven absent) stays tracked at its LRU rank so a
    /// later cycle retries it instead of its bytes leaving the
    /// budget accounting while the file stays on disk.
    fn evict_over_budget_except(
        &mut self,
        cache_dir: &std::path::Path,
        protected: &std::collections::HashSet<&str>,
    ) {
        let img_dir = cache_dir.join("images");
        let mut failed_evictions = Vec::new();
        for (hash, size) in self.lru.evict_except(protected) {
            match std::fs::remove_file(img_dir.join(format!("{hash}.webp"))) {
                Ok(()) => {}
                // Proven absent: the tracking may retire.
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    tracing::warn!(
                        hash = %hash,
                        error = %e,
                        "image download: eviction delete failed, keeping the entry tracked"
                    );
                    failed_evictions.push((hash, size));
                }
            }
        }
        self.lru.restore_failed_evictions(failed_evictions);
    }
}

/// How one seed-scan entry is judged.
enum SeedEntry {
    /// Proven foreign (non-hash name, non-regular file), proven
    /// absent, or a retired crash-leftover temp: skip it without
    /// making the scan partial.
    Skip,
    /// A hash-named regular file: (mtime in epoch millis, hash, size).
    File(u128, String, u64),
    /// A hash-named file whose metadata/mtime cannot be read: the
    /// scan is partial and the next cycle must retry it.
    Incomplete,
}

/// Scan the seed directory entries into rankable files.
///
/// Returns `None` for a partial scan -- a mid-scan entry error, or
/// an unreadable hash-named file -- so the caller applies nothing
/// and retries next cycle (see the `seed_lru` doc). Crash-leftover
/// download temps are retired as they are met, complete scan or
/// not: their name grammar alone proves them.
fn scan_seed_entries(entries: std::fs::ReadDir) -> Option<Vec<(u128, String, u64)>> {
    let mut files: Vec<(u128, String, u64)> = Vec::new();
    let mut complete = true;
    for entry in entries {
        // `flatten()` dropped mid-scan entry errors silently:
        // the scan then seeded whatever it happened to see and
        // still reported complete.
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                tracing::warn!(
                    error = %e,
                    "image download: LRU seed scan failed mid-scan, retrying next cycle"
                );
                complete = false;
                continue;
            }
        };
        match classify_seed_entry(&entry) {
            SeedEntry::Skip => {}
            SeedEntry::File(mtime, name, size) => files.push((mtime, name, size)),
            SeedEntry::Incomplete => complete = false,
        }
    }
    complete.then_some(files)
}

/// Judge one seed-scan entry (see [`SeedEntry`]).
fn classify_seed_entry(entry: &std::fs::DirEntry) -> SeedEntry {
    let path = entry.path();
    // A crash between the temp write and the rename leaves
    // `.{hash}.dl-tmp` behind, and nothing else ever retired
    // it: the scans skip non-`.webp` names and the LRU never
    // counts it, so each abandoned hash leaked up to 48 KiB
    // outside the cache budget. Seeding runs before this
    // process's first download, so no live writer owns these;
    // retire exactly this module's temp grammar, nothing else.
    if entry
        .file_name()
        .to_str()
        .and_then(|name| name.strip_prefix('.'))
        .and_then(|name| name.strip_suffix(".dl-tmp"))
        .is_some_and(is_valid_hash16)
    {
        let _ = std::fs::remove_file(&path);
        return SeedEntry::Skip;
    }
    // Only content-addressed cache files enter the LRU: a
    // stray file under a foreign name must not be
    // tracked -- or later evicted -- as if it were an image.
    if path.extension().and_then(|e| e.to_str()) != Some("webp") {
        return SeedEntry::Skip;
    }
    let name = match path.file_stem().and_then(|s| s.to_str()) {
        Some(n) if is_valid_hash16(n) => n.to_owned(),
        _ => return SeedEntry::Skip,
    };
    // `symlink_metadata`, not `metadata`: the latter follows
    // links, so a hash-named symlink entered the LRU at its
    // target's size/mtime and eviction deleted real images
    // for bytes outside the cache. The present scan already
    // refuses links via `file_type`; judge the entry itself.
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) if m.is_file() => m,
        // Proven foreign (symlink, directory, FIFO): not a
        // cached image, and the present scan owns retiring
        // a squatter on a referenced name.
        Ok(_) => return SeedEntry::Skip,
        // Vanished between listing and stat: proven absent.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return SeedEntry::Skip,
        Err(e) => {
            tracing::warn!(
                hash = %name,
                error = %e,
                "image download: LRU seed entry unreadable, retrying next cycle"
            );
            return SeedEntry::Incomplete;
        }
    };
    // Never fabricate an mtime. `.unwrap_or(0)` stamped an
    // unreadable mtime as 1970 -- the OLDEST possible -- so
    // the sort put the file at the front of the
    // LRU and `evict()` discarded it first. For an entry
    // that was very likely just downloaded, that throws the
    // download away over a metadata read. But skipping it in
    // a scan that still marks seeded is the opposite error:
    // its bytes stay outside the LRU, never evicted, for
    // the life of the process. An unreadable mtime makes
    // the scan partial instead -- rank nothing, retry next
    // cycle.
    // A readable pre-epoch mtime proves the file oldest,
    // not unreadable: clamp to 0 and count it.
    let mtime = match meta.modified() {
        Ok(t) => t.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis()),
        Err(e) => {
            tracing::warn!(
                hash = %name,
                error = %e,
                "image download: LRU seed mtime unreadable, retrying next cycle"
            );
            return SeedEntry::Incomplete;
        }
    };
    SeedEntry::File(mtime, name, meta.len())
}

/// Delete seed-evicted files, returning the victims whose delete
/// failed so the caller can keep them tracked.
fn delete_seed_evictions(
    img_dir: &std::path::Path,
    evictions: Vec<(String, u64)>,
) -> Vec<(String, u64)> {
    let mut failed_evictions = Vec::new();
    for (hash, size) in evictions {
        match std::fs::remove_file(img_dir.join(format!("{hash}.webp"))) {
            Ok(()) => {}
            // Proven absent: the tracking may retire.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::warn!(
                    hash = %hash,
                    error = %e,
                    "image download: seed eviction delete failed, keeping the entry tracked"
                );
                failed_evictions.push((hash, size));
            }
        }
    }
    failed_evictions
}

#[cfg(test)]
#[path = "image_download_tests.rs"]
mod tests;
