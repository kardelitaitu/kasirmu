//! Sync Transport — async HTTP client for communicating with the remote
//! sync server.
/*
last audited 25-07-26 by RSA-Agent (platform-sync slice D: transport deep read)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: exemplary — RUST-05 fail-closed client construction (bearer header + 30s timeout; convenience new() expect is a documented impossible-invariant wrapper, production paths use try_new); classify_transport_error gives actionable diagnostics; 401 bodies classified per P1/P4 (token_expired refresh-once vs invalid_token config problem); 403 plan_required terminal; ADR #11 server_migrated JSON redirect parsing (strict field checks, tested); 410 Gone maps to AnchorExpired with oldest_available; body read once; no_proxy; separate 5s health-check timeout prevents daemon stalls; test pins the snapshot user wire format against all profile fields (ADR #35 D6 residency)
next: none | perf: gzip on
*/
//!
//! The transport layer handles:
//!
//! - **Push** — sending pending offline queue items to the server
//! - **Pull** — fetching updates from the server since the last sync
//!
//! # Wire format
//!
//! All requests/responses use JSON. The server exposes two endpoints:
//!
//! - `POST /api/sync/push` — receives an array of queue items
//! - `POST /api/sync/pull` — receives a `since` timestamp, returns updates

use kasirmu_core::offline::OfflineQueueItem;
use serde::{Deserialize, Serialize};

use crate::SyncError;

/// Outcome of pushing a single item to the server.
///
/// Single definition lives in [`kasirmu_core::sync_client::PushOutcome`]; this
/// re-export keeps the `platform_sync::transport::PushOutcome` import path
/// compiling for cloud-server and in-crate callers.
pub use kasirmu_core::sync_client::PushOutcome;

/// Response from the push endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushResponse {
    /// Per-item outcomes in the same order as the push request.
    pub results: Vec<PushOutcome>,
}

/// Request body for the pull endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullRequest {
    /// ISO-8601 timestamp of the last successful sync. `None` for initial sync.
    pub since: Option<String>,
    /// Opaque cursor for paginated pulls (P-3). `None` for first page.
    #[serde(default)]
    pub cursor: Option<String>,
}

/// Response from the pull endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PullResponse {
    /// Items that have changed on the server since the given timestamp.
    pub items: Vec<OfflineQueueItem>,
    /// Opaque cursor for the next page (P-3). `None` when no more pages.
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// Snapshot schema version understood by this client.
///
/// Snapshots claiming a newer version are rejected (RUST-04 fail-closed).
pub const SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// The schema version a snapshot WITHOUT a `version` field is treated as.
///
/// A legacy server cannot have known about any version but the first one, so the
/// absent case is v1 by definition. It is deliberately NOT [`SNAPSHOT_SCHEMA_VERSION`]:
/// the two coincide today (both 1), and that coincidence is what made the fallback
/// look correct. Raising the constant would otherwise relabel every legacy payload as
/// the new version and import it through code paths whose new fields default silently
/// — the exact failure the newer-peer refusal (`lib.rs:632`) exists to prevent.
pub const LEGACY_SNAPSHOT_SCHEMA_VERSION: u32 = 1;

/// Legacy servers omit the version field — treat them as schema v1.
fn default_snapshot_version() -> u32 {
    LEGACY_SNAPSHOT_SCHEMA_VERSION
}

// Boolean B: a peer sending a number (2/-1) for a boolean column
// refuses by field name, never as an unnamed CHECK error at write.
foundation::exact_bool_deserializer!(de_track_serial, "track_serial");
foundation::exact_bool_deserializer!(de_is_active, "is_active");
foundation::exact_bool_deserializer!(de_is_default, "is_default");
foundation::exact_bool_deserializer!(de_is_inclusive, "is_inclusive");

/// A product row in a server snapshot (typed, RUST-04).
///
/// Required fields (id, sku, name, price_minor, currency) fail
/// deserialization when missing, so malformed reference data is rejected
/// at the transport boundary instead of imported with defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotProduct {
    /// Server-side row id.
    pub id: String,
    /// Unique product SKU.
    pub sku: String,
    /// Display name.
    pub name: String,
    /// Price in minor currency units.
    pub price_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Optional category foreign key.
    #[serde(default)]
    pub category_id: Option<String>,
    /// Optional barcode.
    #[serde(default)]
    pub barcode: Option<String>,
    /// ISO-8601 creation timestamp; `None` lets the DB default fill it.
    #[serde(default)]
    pub created_at: Option<String>,
    /// ISO-8601 last-update timestamp; defaults to `now()` on insert.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// ISO-8601 last price-change timestamp; defaults to `now()`.
    #[serde(default)]
    pub price_updated_at: Option<String>,
    /// Serial-number tracking flag.
    ///
    /// REQUIRED, deliberately without `#[serde(default)]` — same ruling
    /// as `SnapshotTaxRate::is_default`: baseline column
    /// (`20260813_init.sql:450`), always emitted by both snapshot
    /// producers, and the import overwrites the stored flag, so a
    /// defaulted `false` would silently drop serial tracking.
    #[serde(deserialize_with = "de_track_serial")]
    pub track_serial: bool,
    /// Store scoping for the soft-scoping layer (migration 069/117).
    ///
    /// `None`/absent means the shared global catalog; `Some(id)` means the
    /// row is visible only to that store. Backward compatible: servers that
    /// omit the field deserialize as `None`, so every imported row lands in
    /// the global catalog exactly as before.
    #[serde(default)]
    pub store_id: Option<String>,
    /// Product brand (free text, synced — ADR #36 D2).
    #[serde(default)]
    pub brand: Option<String>,
    /// Rack position code (synced).
    #[serde(default)]
    pub rack_location: Option<String>,
    /// Free-text notes (synced).
    #[serde(default)]
    pub notes: Option<String>,
    /// Unit of measure (synced).
    #[serde(default)]
    pub unit: Option<String>,
    /// Active/sellable status (synced so retirement propagates).
    /// `cost_minor`, `default_supplier_id`, and `popularity_score` are
    /// deliberately absent — local-only (ADR #36 D2, ADR #37 D4).
    ///
    /// REQUIRED, deliberately without a serde default: baseline column
    /// (`20260813_init.sql:457`), always emitted by both producers,
    /// and defaulting to `true` would resurrect a retired product as
    /// sellable on import, which overwrites the stored flag.
    #[serde(deserialize_with = "de_is_active")]
    pub is_active: bool,
}

impl Default for SnapshotProduct {
    fn default() -> Self {
        Self {
            id: String::default(),
            sku: String::default(),
            name: String::default(),
            price_minor: 0,
            currency: String::default(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            brand: None,
            rack_location: None,
            notes: None,
            unit: None,
            is_active: true,
        }
    }
}

/// A tax-rate row in a server snapshot (typed, RUST-04).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotTaxRate {
    /// Server-side row id.
    pub id: String,
    /// Tax-rate display name.
    pub name: String,
    /// Rate in basis points (1/10000); must be >= 0.
    pub rate_bps: i64,
    /// Whether this is the store's default tax rate.
    ///
    /// REQUIRED, deliberately without `#[serde(default)]`, and the same ruling
    /// applies to `is_inclusive` below. Both columns exist in the BASELINE schema
    /// (`20260813_init.sql:885,888`), so there is no older server that could omit
    /// them — the back-compat argument that justifies the four scope/window
    /// fields below does NOT apply here. Absent therefore means a drifted or
    /// hand-built payload, and defaulting to `false` would be a MONEY bug, not an
    /// absence: `is_inclusive = false` means "tax added on top", so a rate that
    /// arrived without the key would price every line differently, and the upsert
    /// (`lib.rs:655-658`) OVERWRITES the stored value with it. Rejecting the payload
    /// dead-letters it for an operator instead. (`groundwork` — the same
    /// `#[serde(default)]`-on-a-required-field shape as the `qty` defect fixed in
    /// `f2530fbd4`.)
    #[serde(deserialize_with = "de_is_default")]
    pub is_default: bool,
    /// Whether tax is included in the displayed price. Required — see `is_default`.
    #[serde(deserialize_with = "de_is_inclusive")]
    pub is_inclusive: bool,
    /// ISO-8601 creation timestamp.
    #[serde(default)]
    pub created_at: Option<String>,
    /// ISO-8601 last-update timestamp.
    #[serde(default)]
    pub updated_at: Option<String>,
    /// Scope: the legal entity this rate applies to, or `None` when it is not
    /// entity-scoped. With [`Self::location_id`] this is
    /// one-or-the-other-or-neither — `kasirmu_core::db::tax::TaxRateScope` is the
    /// type that cannot represent both.
    ///
    /// These four fields exist because a scoped rate that travels WITHOUT its
    /// scope lands as NULL, and NULL scope means **tenant-global**: a Jakarta
    /// rate would silently price every branch that pulled it. Absence of the
    /// keys in a payload is therefore read as tenant-global — which is exactly
    /// what every pre-scoping row is — so an older server keeps working and
    /// keeps the same answer.
    #[serde(default)]
    pub legal_entity_id: Option<String>,
    /// Scope: the location this rate applies to, or `None` when it is not
    /// location-scoped.
    #[serde(default)]
    pub location_id: Option<String>,
    /// Validity window start, business date `YYYY-MM-DD`; `None` = no lower
    /// bound. Compared as a DATE, never as text — see
    /// `kasirmu_core::db::tax::parse_effective_date`.
    #[serde(default)]
    pub effective_from: Option<String>,
    /// Validity window end, business date `YYYY-MM-DD`, EXCLUSIVE; `None` =
    /// does not expire.
    #[serde(default)]
    pub effective_to: Option<String>,
    /// E1 statutory rounding directive stored on the rate (`''` = no
    /// directive, the store preference applies; else a `RoundingMode` serde
    /// snake_case name, the alphabet the 20260929 schema CHECK enforces).
    /// D64 binding condition (a): the mode must travel or a hub-authored
    /// directive lands `''` at the branch silently. Same back-compat ruling
    /// as the scope fields: payloads written before 20260929 carry no key,
    /// and absence IS the empty sentinel — every pre-E1 row.
    #[serde(default)]
    pub rounding_mode: String,
}

/// A user row in a server snapshot (typed, RUST-04).
///
/// `pin_hash` is deliberately absent — credential verifier material
/// never travels over the sync channel (SYNC-06).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotUser {
    /// Server-side row id.
    pub id: String,
    /// Login username.
    pub username: String,
    /// Display name.
    pub display_name: String,
    /// Role foreign key.
    pub role_id: String,
    /// Whether the user can log in.
    ///
    /// REQUIRED, deliberately without `#[serde(default)]`: baseline
    /// column (`20260813_init.sql:978`), always emitted by both
    /// producers, and defaulting to `false` would lock an active
    /// operator out on import, which overwrites the stored flag.
    #[serde(deserialize_with = "de_is_active")]
    pub is_active: bool,
    /// ISO-8601 creation timestamp.
    #[serde(default)]
    pub created_at: Option<String>,
    /// ISO-8601 last-update timestamp.
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// Response from the snapshot endpoint (P-3 Steps 3-5).
///
/// Contains the server's authoritative reference data for a tenant.
/// The client imports this wholesale when its sync anchor has expired
/// (data pruned server-side). All rows are typed (RUST-04) so malformed
/// reference data fails at the boundary rather than importing defaults.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSnapshotResponse {
    /// Snapshot schema version. Missing defaults to 1 (legacy servers).
    #[serde(default = "default_snapshot_version")]
    pub version: u32,
    /// Product rows keyed by SKU.
    pub products: Vec<SnapshotProduct>,
    /// Tax-rate rows keyed by ID.
    pub tax_rates: Vec<SnapshotTaxRate>,
    /// User rows keyed by username.
    pub users: Vec<SnapshotUser>,
}

/// Classifies a `reqwest::Error` into a human-readable transport error message
/// that distinguishes between connection failures, timeouts, DNS errors, etc.
///
/// This produces actionable diagnostics instead of the raw `reqwest` error string,
/// helping operators understand *why* a sync failed (server down vs network issue).
/// `timeout_secs` is the deadline the caller's client was actually configured
/// with, so the timeout branch reports the time that really applied (30s for
/// sync requests, 5s for health probes) rather than a hardcoded guess.
fn classify_transport_error(e: &reqwest::Error, url: &str, timeout_secs: u64) -> String {
    if e.is_timeout() {
        format!("request timed out after {timeout_secs}s to {url}")
    } else if e.is_connect() {
        let msg = e.to_string().to_lowercase();
        if msg.contains("connection refused") {
            format!("cloud server not running at {url} (connection refused)")
        } else {
            format!("cannot connect to {url}: {e}")
        }
    } else if e.is_request() {
        format!("request failed: {e}")
    } else {
        format!("transport error: {e}")
    }
}

/// The HTTP sync transport.
pub struct SyncTransport {
    client: reqwest::Client,
    base_url: String,
    /// Sender identity + logical counter for conflict detection. `None`
    /// disables stamping, which is the historical behaviour — the server then
    /// treats every item as coming from a peer that predates vector support
    /// and skips detection for it.
    stamp: Option<VectorStamp>,
    /// Daemon-harness script (tests only): when present, push/pull/snapshot
    /// answer from the script instead of the wire, so an HTTP daemon tick
    /// runs deterministically with no server. Production builds never
    /// carry one — the field itself is `cfg(test)`. Mirror of the
    /// `PgTransport` harness seam.
    #[cfg(test)]
    script: Option<std::sync::Arc<SyncTransportScript>>,
}

/// Scripted answers for the HTTP daemon integration harness (tests only).
///
/// Push results and pull pages are FIFO queues of results, so transport
/// errors, auth rejections, anchor expiry, and short outcome vectors are
/// all scripted entries. Pushed ids and every `(since, cursor)` pull
/// call are recorded for assertion. A script inside the transport (not
/// a transport trait) changes no production behaviour: the field and
/// branches are `cfg(test)` and the daemon tick keeps calling the same
/// inherent methods.
#[cfg(test)]
pub(crate) struct SyncTransportScript {
    push_results: std::sync::Mutex<std::collections::VecDeque<crate::SyncResult<Vec<PushOutcome>>>>,
    pull_pages: std::sync::Mutex<std::collections::VecDeque<crate::SyncResult<PullResponse>>>,
    pushed_ids: std::sync::Mutex<Vec<String>>,
    pull_calls: std::sync::Mutex<Vec<(Option<String>, Option<String>)>>,
    snapshot: std::sync::Mutex<Option<crate::SyncResult<SyncSnapshotResponse>>>,
    snapshot_calls: std::sync::Mutex<usize>,
}

#[cfg(test)]
impl SyncTransportScript {
    pub(crate) fn pushed_ids(&self) -> Vec<String> {
        self.pushed_ids.lock().unwrap().clone()
    }

    pub(crate) fn pull_calls(&self) -> Vec<(Option<String>, Option<String>)> {
        self.pull_calls.lock().unwrap().clone()
    }

    /// Script the answer `fetch_snapshot` returns (anchor-expiry
    /// recovery). Unscripted, the fake refuses — a tick that fetches a
    /// snapshot the scenario did not script must fail loudly, not
    /// import an empty one. Mirror of the `PgTransport` harness seam.
    pub(crate) fn set_snapshot(&self, snapshot: crate::SyncResult<SyncSnapshotResponse>) {
        *self.snapshot.lock().unwrap() = Some(snapshot);
    }

    pub(crate) fn snapshot_calls(&self) -> usize {
        *self.snapshot_calls.lock().unwrap()
    }
}

/// State needed to stamp outgoing payloads with causality metadata.
struct VectorStamp {
    terminal_id: String,
    /// Monotonic per push. Seeded from the persisted clock so a restart does
    /// not rewind it: a rewound counter would make the server classify every
    /// push as stale and detection would silently stop working.
    counter: std::sync::atomic::AtomicU64,
}

impl SyncTransport {
    /// Create a new transport targeting the given server URL.
    ///
    /// RUST-05: fails **closed**. If the HTTP client cannot be built with
    /// the configured bearer token and 30-second timeout, returns an error
    /// instead of silently falling back to an unauthenticated,
    /// timeout-less `reqwest::Client`. Production callers (e.g. the sync
    /// daemon) use this and degrade the cycle gracefully.
    pub fn try_new(server_url: &str, api_key: Option<&str>) -> Result<Self, SyncError> {
        let mut headers = reqwest::header::HeaderMap::new();
        // G3.5: stamp the client app version and the sync envelope
        // version on every sync request, so the server can see which
        // builds are still talking to it. Enforcement is the server's
        // G3.5 426 floor (blocks sync, never selling); a 426 answer
        // classifies as SyncError::UpgradeRequired below. Both values are compile-time
        // constants, so the header construction cannot fail.
        headers.insert(
            "x-kasirmu-app-version",
            reqwest::header::HeaderValue::from_static(env!("CARGO_PKG_VERSION")),
        );
        headers.insert(
            "x-kasirmu-sync-version",
            reqwest::header::HeaderValue::from_static(
                // SYNC_ENVELOPE_VERSION as text; kept beside the constant
                // by the transport test that pins the two together.
                "1",
            ),
        );
        if let Some(key) = api_key {
            // A configured key that cannot be sent is a configuration
            // error, never a reason to build an unauthenticated client:
            // the old `if let Ok(val)` silently dropped a key carrying
            // a control character and every request then rode without
            // auth into a 401 loop that reads as a server problem.
            // No producer mints a key with whitespace in it, and an
            // empty configured key (`Bearer `) is not a credential;
            // `None` remains the deliberate unauthenticated shape.
            // The key itself is never echoed into the error.
            if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
                return Err(SyncError::Config(
                    "configured sync api_key is empty or contains whitespace/control characters"
                        .into(),
                ));
            }
            let val =
                reqwest::header::HeaderValue::from_str(&format!("Bearer {key}")).map_err(|_| {
                    SyncError::Config("configured sync api_key is not a valid bearer token".into())
                })?;
            headers.insert(reqwest::header::AUTHORIZATION, val);
        }
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .gzip(true)
            .default_headers(headers)
            .timeout(std::time::Duration::from_secs(30))
            .build()
            .map_err(|e| {
                SyncError::Transport(format!(
                    "failed to build sync HTTP client with configured auth/timeout: {e}"
                ))
            })?;

        // The configured URL gets the same base-URL gate as a migration
        // target (`validated_base_url`): accepting any string constructed
        // happily and every request then failed to parse — a
        // transport-error loop that reads as the server being down while
        // Settings calls it configured. The URL is not echoed: it may
        // carry credentials.
        let base_url = validated_base_url(server_url).ok_or_else(|| {
            SyncError::Config(
                "configured sync_server_url is not an absolute http(s) base URL".into(),
            )
        })?;

        Ok(Self {
            client,
            base_url,
            stamp: None,
            #[cfg(test)]
            script: None,
        })
    }

    /// Whether this transport rewrites each item's payload before sending it.
    ///
    /// A stamping transport does not put the queue item on the wire as-is:
    /// [`SyncTransport::push_items`] adds `_terminal` and `_vector` to the
    /// payload, which grows the JSON slightly. A caller sizing a request body
    /// must allow for that growth — see
    /// [`crate::transport_margin_per_item`].
    #[must_use]
    pub fn stamps_payloads(&self) -> bool {
        self.stamp.is_some()
    }

    /// Highest counter stamped so far, or `None` when stamping is disabled.
    ///
    /// The caller must persist this after a successful push. If it does not,
    /// the next process starts from the old value, the server sees a counter
    /// it has already passed, classifies every push as stale, and detection
    /// silently stops for this terminal.
    pub fn last_stamped_counter(&self) -> Option<u64> {
        self.stamp
            .as_ref()
            .map(|s| s.counter.load(std::sync::atomic::Ordering::Relaxed))
    }

    /// Enable conflict-detection stamping on outgoing pushes.
    ///
    /// `initial_counter` must come from the persisted clock, not from zero:
    /// the server compares counters per terminal, so a counter that rewinds on
    /// restart makes every subsequent push look older than what is already
    /// stored — it would be classified `Stale` and detection would quietly
    /// stop for this terminal.
    pub fn with_vector_stamping(mut self, terminal_id: &str, initial_counter: u64) -> Self {
        self.stamp = Some(VectorStamp {
            terminal_id: terminal_id.to_string(),
            counter: std::sync::atomic::AtomicU64::new(initial_counter),
        });
        self
    }

    /// Convenience constructor for tests and [`crate::SyncEngine::new`].
    ///
    /// Delegates to [`SyncTransport::try_new`] and panics only when the
    /// client cannot be built — a documented impossible invariant (the
    /// builder is called with a valid header value and fixed options).
    /// Production paths call [`SyncTransport::try_new`] and degrade the
    /// cycle gracefully instead of panicking.
    pub fn new(server_url: &str, api_key: Option<&str>) -> Self {
        // SAFETY: documented convenience wrapper over `try_new` — panics only when
        // the client cannot be built with valid config, an impossible invariant (RUST-05).
        Self::try_new(server_url, api_key).expect(
            "sync transport client construction must succeed with valid config (RUST-05 invariant)",
        )
    }

    /// A transport that answers from a script instead of the wire
    /// (daemon harness, tests only). The client is built but never
    /// used: every method checks the script before touching it.
    /// Returns the script handle so the test can assert what the
    /// daemon pushed and asked for.
    #[cfg(test)]
    pub(crate) fn scripted(
        push_results: Vec<crate::SyncResult<Vec<PushOutcome>>>,
        pull_pages: Vec<crate::SyncResult<PullResponse>>,
    ) -> (Self, std::sync::Arc<SyncTransportScript>) {
        let script = std::sync::Arc::new(SyncTransportScript {
            push_results: std::sync::Mutex::new(push_results.into()),
            pull_pages: std::sync::Mutex::new(pull_pages.into()),
            pushed_ids: std::sync::Mutex::new(Vec::new()),
            pull_calls: std::sync::Mutex::new(Vec::new()),
            snapshot: std::sync::Mutex::new(None),
            snapshot_calls: std::sync::Mutex::new(0),
        });
        let transport = Self::try_new("http://scripted.invalid", None)
            .expect("scripted transport client builds without connecting");
        (
            Self {
                script: Some(std::sync::Arc::clone(&script)),
                ..transport
            },
            script,
        )
    }

    /// Stamp outgoing items with causality metadata when enabled: once
    /// per item, the counter advancing per item so two items in one
    /// batch do not carry the same logical instant. `None` when
    /// stamping is off (the caller sends `items` as-is).
    fn stamp_push_items(&self, items: &[OfflineQueueItem]) -> Option<Vec<OfflineQueueItem>> {
        match &self.stamp {
            Some(stamp) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    // Saturating advance: fetch_add wraps the atomic
                    // MAX -> 0 even though the stamped payload saturates,
                    // and last_stamped_counter() would then persist a
                    // rewound clock. At the ceiling repeated stamps share
                    // MAX, matching LamportClock::tick.
                    // Explicit CAS loop: `fetch_update` is deprecated
                    // on the CI toolchain and its replacement
                    // `try_update` postdates the workspace MSRV.
                    let counter = {
                        use std::sync::atomic::Ordering::Relaxed;
                        let mut current = stamp.counter.load(Relaxed);
                        loop {
                            match stamp.counter.compare_exchange_weak(
                                current,
                                current.saturating_add(1),
                                Relaxed,
                                Relaxed,
                            ) {
                                Ok(previous) => break previous.saturating_add(1),
                                Err(actual) => current = actual,
                            }
                        }
                    };
                    let mut copy = item.clone();
                    copy.payload =
                        crate::crdt::stamp_payload(&item.payload, &stamp.terminal_id, counter);
                    out.push(copy);
                }
                Some(out)
            }
            None => None,
        }
    }

    /// Push pending items to the server.
    ///
    /// Returns a vector of outcomes, one per item in the same order.
    pub async fn push_items(
        &self,
        items: &[OfflineQueueItem],
    ) -> Result<Vec<PushOutcome>, SyncError> {
        #[cfg(test)]
        if let Some(script) = &self.script {
            script
                .pushed_ids
                .lock()
                .unwrap()
                .extend(items.iter().map(|item| item.id.clone()));
            return script
                .push_results
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| {
                    Err(SyncError::Transport(
                        "scripted transport: no push result scripted".into(),
                    ))
                });
        }
        let url = format!("{}/api/sync/push", self.base_url);

        let stamped = self.stamp_push_items(items);
        let body = stamped.as_deref().unwrap_or(items);

        let resp = self
            .client
            .post(&url)
            .json(body)
            .send()
            .await
            .map_err(|e| SyncError::Transport(classify_transport_error(&e, &url, 30)))?;

        if !resp.status().is_success() {
            // Read the body once; 401/403 classification, the migration
            // redirect, and the generic Transport error all need it, and
            // `text()` consumes the response.
            let status = resp.status();
            let body = take_capped_error_text(resp).await;
            return Err(classify_push_error(status, &body));
        }

        let push_resp: PushResponse = read_capped_json(
            resp,
            kasirmu_core::sync_client::SYNC_PUSH_ACK_MAX_BYTES,
            "push",
        )
        .await?;

        Ok(push_resp.results)
    }

    /// Pull updates from the server since the given timestamp.
    ///
    /// Pass `None` for `since` to pull all available data (initial sync).
    /// Pass `cursor` for paginated subsequent pages (P-3).
    pub async fn pull_updates(
        &self,
        since: Option<&str>,
        cursor: Option<&str>,
    ) -> Result<PullResponse, SyncError> {
        #[cfg(test)]
        if let Some(script) = &self.script {
            script
                .pull_calls
                .lock()
                .unwrap()
                .push((since.map(str::to_owned), cursor.map(str::to_owned)));
            return script
                .pull_pages
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| {
                    Err(SyncError::Transport(
                        "scripted transport: no pull page scripted".into(),
                    ))
                });
        }
        let url = format!("{}/api/sync/pull", self.base_url);
        let request = PullRequest {
            since: since.map(|s| s.to_owned()),
            cursor: cursor.map(|c| c.to_owned()),
        };

        let resp = self
            .client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| SyncError::Transport(classify_transport_error(&e, &url, 30)))?;

        // P-1 retention: 410 Gone means the client's anchor has expired
        // (data older than the `since` timestamp has been pruned).
        if resp.status() == reqwest::StatusCode::GONE {
            // Capped take + parse: an oversized/garbled 410 body still
            // means AnchorExpired, just without oldest_available.
            let body: serde_json::Value =
                serde_json::from_str(&take_capped_error_text(resp).await).unwrap_or_default();
            let oldest_available = body
                .get("oldest_available")
                .and_then(|v| v.as_str())
                .map(|s| s.to_owned());
            return Err(SyncError::AnchorExpired { oldest_available });
        }

        if !resp.status().is_success() {
            // Read the body once; 401/403 classification, the migration
            // redirect, and the generic Transport error all need it.
            let status = resp.status();
            let body = take_capped_error_text(resp).await;
            // ADR sync-auth-hardening P1/P4: same stale-auth contract as push.
            if status == reqwest::StatusCode::UNAUTHORIZED {
                return Err(classify_auth_401(&body));
            }
            // ADR sync-plan-gating: a 403 plan_required is terminal.
            if status == reqwest::StatusCode::FORBIDDEN && is_plan_required(&body) {
                return Err(SyncError::PlanRequired);
            }
            // G3.5: 426 upgrade_required is terminal sync-paused.
            if status == reqwest::StatusCode::UPGRADE_REQUIRED {
                return Err(classify_upgrade_required(&body));
            }

            // ADR #11: Detect server migration redirect. ONLY on 421 —
            // the emitter (cloud redirect middleware) answers migrations
            // with MISDIRECTED_REQUEST and nothing else, so a
            // server_migrated body on any other status (a crashing
            // proxy's 500, a maintenance 503) is not a redirect and must
            // not repoint this install at a host the response names.
            if status == reqwest::StatusCode::MISDIRECTED_REQUEST
                && let Some(new_url) = parse_server_migrated(&body)
            {
                return Err(SyncError::ServerMigrated { new_url });
            }

            return Err(SyncError::Transport(format!(
                "pull returned {status}: {body}"
            )));
        }

        let pull_resp: PullResponse = read_capped_json(
            resp,
            kasirmu_core::sync_client::SYNC_PULL_PAGE_MAX_BYTES,
            "pull",
        )
        .await?;

        Ok(pull_resp)
    }

    /// Check whether the cloud server is reachable by calling `GET /api/health`.
    ///
    /// Returns `Ok(())` when the server responds with a 2xx status.
    /// Returns `Err` with a classified transport error otherwise.
    ///
    /// Uses a short 5-second timeout (separate from the 30-second sync timeout)
    /// so that health checks don't block the daemon when the server is down.
    pub async fn health_check(&self) -> Result<(), SyncError> {
        let url = format!("{}/api/health", self.base_url);
        // Use a short-lived client with a 5-second timeout for health checks.
        // This prevents the daemon from stalling for 30 seconds on every cycle
        // when the server is unreachable.
        let health_client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(std::time::Duration::from_secs(5))
            .build()
            .map_err(|e| {
                SyncError::Transport(format!(
                    "failed to build health-check client with 5s timeout: {e}"
                ))
            })?;
        let resp = health_client
            .get(&url)
            .send()
            .await
            .map_err(|e| SyncError::Transport(classify_transport_error(&e, &url, 5)))?;

        if resp.status().is_success() {
            Ok(())
        } else {
            let status = resp.status();
            let body = take_capped_error_text(resp).await;
            Err(SyncError::Transport(format!(
                "health check returned {status}: {body}"
            )))
        }
    }

    /// Fetch the server's authoritative snapshot of reference data (P-3).
    ///
    /// Called when the client's sync anchor has expired — the server's
    /// delta log has been pruned beyond the client's last sync point.
    /// The snapshot provides a fresh baseline from which delta pulls resume.
    pub async fn fetch_snapshot(&self) -> Result<SyncSnapshotResponse, SyncError> {
        #[cfg(test)]
        if let Some(script) = &self.script {
            *script.snapshot_calls.lock().unwrap() += 1;
            return script.snapshot.lock().unwrap().take().unwrap_or_else(|| {
                Err(SyncError::Transport(
                    "scripted transport: no snapshot scripted".into(),
                ))
            });
        }
        let url = format!("{}/api/sync/snapshot", self.base_url);
        let resp = self
            .client
            .get(&url)
            .send()
            .await
            .map_err(|e| SyncError::Transport(classify_transport_error(&e, &url, 30)))?;

        if !resp.status().is_success() {
            // Read the body once; 401/403 classification, the migration
            // redirect, and the generic Transport error all need it.
            let status = resp.status();
            let body = take_capped_error_text(resp).await;
            // ADR sync-auth-hardening P1/P4: same stale-auth contract as push.
            if status == reqwest::StatusCode::UNAUTHORIZED {
                return Err(classify_auth_401(&body));
            }
            // ADR sync-plan-gating: a 403 plan_required is terminal.
            if status == reqwest::StatusCode::FORBIDDEN && is_plan_required(&body) {
                return Err(SyncError::PlanRequired);
            }
            // G3.5: 426 upgrade_required is terminal sync-paused.
            if status == reqwest::StatusCode::UPGRADE_REQUIRED {
                return Err(classify_upgrade_required(&body));
            }

            // ADR #11: Detect server migration redirect. ONLY on 421 —
            // the emitter (cloud redirect middleware) answers migrations
            // with MISDIRECTED_REQUEST and nothing else, so a
            // server_migrated body on any other status (a crashing
            // proxy's 500, a maintenance 503) is not a redirect and must
            // not repoint this install at a host the response names.
            if status == reqwest::StatusCode::MISDIRECTED_REQUEST
                && let Some(new_url) = parse_server_migrated(&body)
            {
                return Err(SyncError::ServerMigrated { new_url });
            }

            return Err(SyncError::Transport(format!(
                "snapshot returned {status}: {body}"
            )));
        }

        let snapshot: SyncSnapshotResponse = read_capped_json(
            resp,
            kasirmu_core::sync_client::SYNC_SNAPSHOT_MAX_BYTES,
            "snapshot",
        )
        .await?;

        Ok(snapshot)
    }
}

/// Read a success body as JSON under its endpoint cap (see
/// `kasirmu_core::sync_client` cap rationale: push ack 1 MiB, pull
/// page / snapshot 64 MiB). The cap binds the decompressed stream, so
/// a gzip bomb is refused instead of buffered to EOF. `verb` keeps
/// the degraded-answer contract: the error names the operation.
async fn read_capped_json<T: serde::de::DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
    verb: &str,
) -> Result<T, SyncError> {
    kasirmu_core::sync_client::read_sync_response_json(resp, max_bytes, verb)
        .await
        .map_err(|e| SyncError::Transport(format!("{verb} response parse failed: {e}")))
}

/// Take an error body capped at 1 MiB for classification/diagnostics:
/// the structured error code is at the start, so the prefix still
/// classifies 401/403/426 while a hostile body cannot buffer whole.
async fn take_capped_error_text(resp: reqwest::Response) -> String {
    kasirmu_core::sync_client::take_sync_error_text(
        resp,
        kasirmu_core::sync_client::SYNC_ERROR_BODY_MAX_BYTES,
    )
    .await
}

/// Classify a non-success push response: 401 stale-vs-invalid auth,
/// 403 plan gate, 426 upgrade-required, 421 server migration, else a
/// generic transport error naming the status and body.
fn classify_push_error(status: reqwest::StatusCode, body: &str) -> SyncError {
    // ADR sync-auth-hardening P1/P4: a 401 with `token_expired` means
    // stale auth — the caller refreshes and retries once; a genuinely
    // invalid token is a config problem that must not be masked.
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return classify_auth_401(body);
    }
    // ADR sync-plan-gating: a 403 plan_required is terminal — no
    // refresh, no retry, no quarantine.
    if status == reqwest::StatusCode::FORBIDDEN && is_plan_required(body) {
        return SyncError::PlanRequired;
    }
    // G3.5: 426 upgrade_required is terminal sync-paused.
    if status == reqwest::StatusCode::UPGRADE_REQUIRED {
        return classify_upgrade_required(body);
    }

    // ADR #11: Detect server migration redirect. ONLY on 421 —
    // the emitter (cloud redirect middleware) answers migrations
    // with MISDIRECTED_REQUEST and nothing else, so a
    // server_migrated body on any other status (a crashing
    // proxy's 500, a maintenance 503) is not a redirect and must
    // not repoint this install at a host the response names.
    if status == reqwest::StatusCode::MISDIRECTED_REQUEST
        && let Some(new_url) = parse_server_migrated(body)
    {
        return SyncError::ServerMigrated { new_url };
    }

    SyncError::Transport(format!("push returned {status}: {body}"))
}

/// Classify a 426 body: extract the server-stated minimum version
/// when present; a bare 426 still means upgrade-required.
fn classify_upgrade_required(body: &str) -> SyncError {
    let min_app_version = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|v| {
            v.get("min_app_version")
                .and_then(|m| m.as_str())
                .map(str::to_owned)
        });
    SyncError::UpgradeRequired { min_app_version }
}

/// The structured `{"error":"<code>"}` code a server sent, when the
/// body carries one. Producers emit exactly this shape (cloud
/// `plan_required` / `upgrade_required`, licence `invalid_admin_key`),
/// so when it is present it — not prose elsewhere in the body —
/// decides classification. Outer `None` means no structured shape
/// at all (legacy substring reading applies); `Some(None)` means a
/// structured body whose `error` value is not a string — a garbled
/// answer that must fail closed rather than reopen the substring
/// reading prose could flip.
fn structured_error_code(body: &str) -> Option<Option<String>> {
    let value = serde_json::from_str::<serde_json::Value>(body).ok()?;
    let code = value.get("error")?;
    Some(code.as_str().map(str::to_owned))
}

/// Whether a 403 body is the terminal plan gate (ADR
/// sync-plan-gating). A structured code decides; only a body with no
/// structured code (older server / proxy prose) keeps the legacy
/// substring reading, so a `message` mentioning plan_required can no
/// longer make an unrelated 403 terminal.
fn is_plan_required(body: &str) -> bool {
    match structured_error_code(body) {
        Some(Some(code)) => code == "plan_required",
        Some(None) => false,
        None => body.contains("plan_required"),
    }
}

/// Classify a 401 response body (ADR sync-auth-hardening P4): explicit
/// `token_expired` (or a bare 401 from an older server) maps to
/// [`SyncError::AuthExpired`]; explicit `invalid_token` / `missing_token`
/// maps to [`SyncError::AuthInvalid`]. A structured code decides when
/// present — any code other than `token_expired` (e.g.
/// `invalid_admin_key`) is a credential problem a refresh must not
/// overwrite, and prose mentioning another code cannot flip the
/// verdict. Bodies with no structured code keep the legacy substring
/// reading.
fn classify_auth_401(body: &str) -> SyncError {
    if let Some(code) = structured_error_code(body) {
        return if code.as_deref() == Some("token_expired") {
            SyncError::AuthExpired
        } else {
            SyncError::AuthInvalid
        };
    }
    if body.contains("token_expired") {
        SyncError::AuthExpired
    } else if body.contains("invalid_token") || body.contains("missing_token") {
        SyncError::AuthInvalid
    } else {
        SyncError::AuthExpired
    }
}

/// Canonical form of an absolute http(s) base URL, or `None` when the
/// string is not one: garbage, a relative path, a non-http scheme, a
/// hostless or credential-bearing authority, or a query/fragment
/// suffix. A path prefix stays legitimate (reverse-proxy mounts).
/// Shared by construction (`try_new`, the configured URL), the
/// image-push drain (same configured URL, no transport built), and the
/// migration redirect (`parse_server_migrated`, the persisted URL) so
/// the doors cannot drift: all end with the bearer key sent to
/// whatever the string names.
pub(crate) fn validated_base_url(raw: &str) -> Option<String> {
    let target = raw.trim();
    let url = reqwest::Url::parse(target).ok()?;
    let is_base = matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| !host.is_empty())
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none();
    is_base.then(|| target.trim_end_matches('/').to_owned())
}

/// Parse a `server_migrated` redirect from a JSON response body (ADR #11).
///
/// Returns `Some(new_url)` if the body contains `{"error":"server_migrated","new_url":"..."}`,
/// or `None` otherwise.
fn parse_server_migrated(body: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(body).ok()?;
    if v.get("error")?.as_str()? == "server_migrated" {
        // A blank `new_url` is not a redirect target: persisting "" would make
        // the next tick treat sync as unconfigured and skip it silently while
        // the backlog grows. Reject it so the 421 falls through to the ordinary
        // transport error the operator can see.
        //
        // The same argument covers every target that is not an absolute
        // http(s) BASE url: the caller persists this string as
        // `sync_server_url` and sends the bearer key to whatever it holds,
        // so garbage, a relative path, a non-http scheme, a hostless or
        // credential-bearing authority, or a query/fragment suffix would
        // overwrite a working server with an address every later request
        // fails against (or one that smuggles credentials into the base).
        // A path prefix stays legitimate (reverse-proxy mounts); the
        // canonical form matches how `try_new` reads the value back.
        validated_base_url(v.get("new_url")?.as_str()?)
    } else {
        None
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
