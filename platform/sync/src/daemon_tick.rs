//! Sync daemon tick pipeline — one full sync cycle, split out of
//! `daemon.rs` to keep files small (F-018).
//!
//! Key functions:
//! - `run_tick` — read → push → apply → pull phases; never holds the
//!   `!Send` `Store` across `.await` points (each DB phase runs inside
//!   `spawn_blocking`).
//!
//! Invariants: RUST-05 fail-closed transport on both phases; SYNC-01
//! durable pull anchor advances only after the whole page and the
//! ADR #6 stock_summary rebuild succeed; SYNC-09 mid-pull operator-rewind
//! detection; ADR #11 migration redirects update the local URL; per-phase
//! join panics surface in daemon status.

use super::*;
use crate::transport::SyncTransport;
use crate::{SyncError, import_snapshot};
use kasirmu_core::offline::OfflineQueueItem;

/// Run a single sync tick: read → send → apply.
///
/// `settings_sink` is invoked after the pull phase applies a remote
/// `settings.update` (SYNC-10) so the change is reactive in this
/// terminal's UI even though it was made elsewhere.
/// Persist the transport's current stamped counter, when stamping is on.
///
/// Best-effort (a failed write costs one restart's worth of detection,
/// never the pushed data), and called after EVERY push attempt — success
/// or failure. `SyncTransport::push_items` burns one counter per queued item
/// BEFORE the HTTP call, so on a rejected push the in-memory counter has
/// already moved past the persisted one; writing it back only on success
/// would let the surviving counter range be re-emitted, and a restart would
/// resume from a value the server has already seen (detection then silently
/// stops for this terminal).
async fn persist_stamped_counter(db: &DbConnection, transport: &SyncTransport) {
    let Some(counter) = transport.last_stamped_counter() else {
        return;
    };
    let db_clone = db.clone();
    let value = counter.to_string();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        kasirmu_core::Store::new(&conn).set_setting(crate::crdt::CLOCK_KEY, &value)
    })
    .await;
}

/// Read this terminal's stamping seed: its configured id (when present) and
/// the persisted logical clock.
///
/// Both push sites use this to decide whether to stamp: a terminal without an
/// identity does not stamp, and its counter is meaningless. Reading the pair
/// together keeps the two sites from drifting apart.
///
/// Returns `None` when stamping cannot be seeded SAFELY — either no terminal id,
/// or the clock row exists but could not be read or parsed. The second case is
/// not the same as an absent clock: `parse_counter` documents at length that a
/// value which does not parse is an error rather than a `0`, because a fresh
/// counter orders this terminal's next push in the past, the server classifies
/// it `Stale`, and detection silently stops for this terminal — the exact
/// outcome the caller's own doc warns about. `SettingsClockStore::load_counter`
/// already returns `Err` here; this is the daemon's half of that one rule.
pub(crate) async fn read_stamping_seed(db: &DbConnection) -> Option<(String, u64)> {
    let db_clone = db.clone();
    let read = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        // `Ok(None)` = a normal 'no stamping' (no terminal identity). `Err` = the
        // clock exists but cannot be read safely. The caller degrades both to
        // unstamped, but only the second is an error worth logging.
        let Some(terminal) = kasirmu_core::settings::Settings::get_sync_terminal_id(&conn)
            .ok()
            .flatten()
        else {
            return Ok(None);
        };
        // Absent clock -> `0` is correct and documented (`ClockStore::load_counter`
        // says '0 if never written'). A present-but-unreadable or present-but-corrupt
        // clock must NOT collapse to `0`; it propagates as an error so the caller
        // degrades to unstamped instead of emitting a rewound counter.
        let counter = match kasirmu_core::Store::new(&conn).get_setting(crate::crdt::CLOCK_KEY) {
            Ok(Some(raw)) => crate::crdt::parse_counter(&raw).map_err(|e| e.to_string())?,
            Ok(None) => 0,
            Err(e) => return Err(e.to_string()),
        };
        Ok(Some((terminal, counter)))
    })
    .await;
    match read {
        Ok(Ok(seed)) => seed,
        Ok(Err(e)) => {
            tracing::error!(
                error = %e,
                "sync: the persisted clock could not be read or parsed; pushing WITHOUT vector stamps this cycle rather than rewinding the counter, which would make the server classify every push as stale"
            );
            None
        }
        Err(e) => {
            tracing::error!(
                error = %e,
                "sync: the clock read panicked; pushing WITHOUT vector stamps this cycle"
            );
            None
        }
    }
}

/// Turn vector stamping on for `transport` when this terminal has an identity.
///
/// Seeding from the persisted clock is what stops a restart from rewinding the
/// counter, and a rewound counter makes the server classify every push as
/// stale — detection then quietly stops for this terminal.
async fn with_stamping_seed(db: &DbConnection, transport: SyncTransport) -> SyncTransport {
    match read_stamping_seed(db).await {
        Some((terminal_id, counter)) => transport.with_vector_stamping(&terminal_id, counter),
        // No terminal identity, or a clock that could not be read safely: leave the
        // transport unstamped. The server treats an unstamped item as coming from a
        // peer that predates vector support and skips detection for it — a defined
        // degradation — whereas a rewound counter would mis-classify pushes as stale.
        None => transport,
    }
}
/// The outcome of pushing every batch of one cycle's push phase.
///
/// Counts are CUMULATIVE across the batches that actually ran, never derived
/// from the pending vector: `pushed` is the number of outcomes the server
/// returned and the apply phase consumed, so a batch that failed on the wire
/// contributes nothing and nothing is counted twice.
struct PushRunOutcome {
    /// Sum of outcomes over all batches that completed.
    pushed: usize,
    /// The FIRST failure, kept typed so the caller can still react to the
    /// variant (ADR #11 redirect, ADR sync-auth-hardening P1/P4 refresh) rather
    /// than pattern-matching on message text. Later failures are only logged —
    /// a repeat is rarely the new information.
    error: Option<SyncError>,
    /// Index of the batch whose REQUEST failed (transport-level), when one did.
    /// The auth-refresh retry resumes at this batch: earlier batches are
    /// already committed and counted, so re-sending them would re-upload
    /// acknowledged items and make `pushed` count them twice.
    failed_at: Option<usize>,
}

/// Push one cycle's backlog as a sequence of independently-committed batches.
///
/// Each batch is one HTTP request capped at [`crate::MAX_BATCH_BYTES`] of
/// serialised JSON, which is what keeps the body under the transport's 30 s
/// ceiling as a backlog grows (O-H19). This is the SQLite daemon's use of the
/// batching facility [`crate::build_batches`] already had; before it, the daemon POSTed
/// the entire pending vector in a single request, so a large enough queue
/// could never drain — the request timed out, the cycle failed, the queue grew.
///
/// # Partial failure is the whole point
///
/// Batches commit INDEPENDENTLY, matching [`crate::SyncEngine::run_sync_cycle`]:
/// a failure at batch N does not roll back batches 1..N-1. Those items were
/// accepted by the server and are marked synced before this function moves on,
/// which is the only behaviour that can shrink a backlog — the all-or-nothing
/// alternative would re-push acknowledged items forever. Once a batch fails the
/// remaining ones are NOT attempted (the same shape as the single-request case,
/// where one failure ended the push phase): a transport failure is expected to
/// persist, and re-connecting for every remaining batch of a backed-up queue
/// burns the 30 s ceiling once per batch inside one tick.
///
/// The failure's identity is preserved for the caller — an `AuthExpired`,
/// `ServerMigrated` or `PlanRequired` from the first failing batch is
/// returned as-is in `error`, so the caller's refresh/redirect/prompt handling
/// is unchanged. `push_items` burns one logical-clock counter per item BEFORE
/// the HTTP call, so the persisted clock is written after every attempt,
/// success or failure (see [`persist_stamped_counter`]).
///
/// # Outcomes are applied exactly once per item
///
/// Batch N is applied before batch N+1 is sent, and `build_batches` partitions
/// the item vector (every item appears in exactly one batch), so every item gets
/// exactly one outcome applied — no double-count, no drop. An empty `batches`
/// list issues zero requests.
async fn push_batches(
    db: &DbConnection,
    transport: &SyncTransport,
    batches: Vec<Vec<OfflineQueueItem>>,
) -> PushRunOutcome {
    let mut run = PushRunOutcome {
        pushed: 0,
        error: None,
        failed_at: None,
    };
    let total_batches = batches.len();
    for (idx, batch) in batches.into_iter().enumerate() {
        let batch_items = batch.len();
        match transport.push_items(&batch).await {
            Ok(results) => {
                // Counted only after the apply phase ran, and only from the
                // server's own answer: a short results vector leaves trailing
                // items queued and is reported by `apply_push_results`, so
                // counting `batch_items` here would over-report.
                run.pushed += results.len();
                // Persist after EVERY attempt: even a push whose apply phase
                // fails has burnt its counters (see `persist_stamped_counter`).
                persist_stamped_counter(db, transport).await;
                // SYNC-02: carry the FULL local items (not just ids) so a
                // conflict is resolved by the shared ADR #21 service.
                if let Some(apply_err) = apply_push_results(db, batch, results).await
                    && run.error.is_none()
                {
                    run.error = Some(SyncError::Replication(apply_err));
                }
            }
            Err(e) => {
                // The burnt counters must still be written back or the range
                // can be re-emitted (RUST-05 / counter contract).
                persist_stamped_counter(db, transport).await;
                tracing::error!(
                    batch = idx + 1,
                    total_batches,
                    items = batch_items,
                    error = %e,
                    "sync daemon: push batch failed — earlier batches stay committed, later batches are deferred to the next cycle"
                );
                if run.error.is_none() {
                    run.error = Some(e);
                }
                run.failed_at = Some(idx);
                break;
            }
        }
    }
    run
}

/// ADR sync-auth-hardening P1/P4: refresh the persisted API key and retry
/// the push exactly once after an `AuthExpired` rejection.
///
/// `batches` are the batches that had NOT completed (the caller resumes at the
/// failed index), so acknowledged items are never re-uploaded or double-counted.
///
/// `batches` must already be split (see [`push_batches`]). Returns
/// `(pushed, error)`: `pushed` counts the outcomes accepted by the retry's
/// batches, and `error` is `Some` when the retry path failed at all — refresh
/// failure, transport construction, a rejected push, or the apply phase.
async fn push_retry_after_auth_refresh(
    db: &DbConnection,
    cfg: &SyncConfig,
    batches: Vec<Vec<OfflineQueueItem>>,
) -> (usize, Option<String>) {
    tracing::warn!("push rejected (401) — refreshing API key and retrying once");
    if !refresh_persisted_api_key(db, &cfg.server_url).await {
        return (
            0,
            Some("push rejected (401) and token refresh failed".into()),
        );
    }
    let (retry_cfg, _, _) = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            read_config_and_pending(&conn)
        })
        .await
        .unwrap_or(Ok((None, Vec::new(), None)))
        .unwrap_or((None, Vec::new(), None))
    };
    let Some(retry_cfg) = retry_cfg else {
        return (
            0,
            Some("push rejected (401) and refreshed key is not usable".into()),
        );
    };
    let Ok(transport) = SyncTransport::try_new(&retry_cfg.server_url, retry_cfg.api_key.as_deref())
    else {
        return (
            0,
            Some("push rejected (401) and refreshed key is not usable".into()),
        );
    };
    let transport = with_stamping_seed(db, transport).await;

    let run = push_batches(db, &transport, batches).await;
    (run.pushed, run.error.map(|e| e.to_string()))
}

/// Registrable domain of a host, approximated as its last two labels
/// (`license.kasir.mu` -> `kasir.mu`). IP literals and single-label
/// hosts (`localhost`) are their own domain, so they only ever match
/// themselves. The approximation errs toward refusal: a public-suffix
/// family like `*.my.id` groups wider than reality, never narrower
/// than the exact host, and cross-domain moves are refused either way.
fn registrable_domain(host: &str) -> String {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::IpAddr>().is_ok() || !host.contains('.') {
        return host;
    }
    let labels: Vec<&str> = host.rsplit('.').take(2).collect();
    format!("{}.{}", labels[1], labels[0])
}

fn is_loopback_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Whether a migration from `old_url` to `new_url` may be persisted.
/// There is no operator-confirmation mechanism, so the only moves a
/// server response may make on its own are same-registrable-domain
/// moves that do not downgrade transport security: https targets, or
/// http only when both ends are loopback (local development). A
/// cross-domain or plain-http target is exactly the shape that would
/// capture the bearer key and the terminal-secret refresh, so it is
/// refused and the configured server is kept.
fn migration_refusal(old_url: &str, new_url: &str) -> Option<&'static str> {
    let Ok(old) = reqwest::Url::parse(old_url) else {
        return Some("current server URL does not parse");
    };
    let Ok(new) = reqwest::Url::parse(new_url) else {
        return Some("migration target does not parse");
    };
    let (Some(old_host), Some(new_host)) = (old.host_str(), new.host_str()) else {
        return Some("migration target has no host");
    };
    if registrable_domain(old_host) != registrable_domain(new_host) {
        return Some("cross-domain migration requires operator confirmation");
    }
    let loopback_pair = is_loopback_host(old_host) && is_loopback_host(new_host);
    if new.scheme() != "https" && !loopback_pair {
        return Some("migration target is not https");
    }
    if old.scheme() == "https" && new.scheme() != "https" {
        return Some("https-to-http downgrade");
    }
    None
}

/// ADR #11: persist a server-migration redirect so the next cycle connects to
/// the new server. Best-effort (a failure just keeps the old URL for one more
/// cycle). The move is validated against the CURRENT configured URL
/// ([`migration_refusal`]) and audit-logged either way — accepted moves
/// at info with both URLs, refusals at warn with the reason — because
/// this write decides where the bearer key and terminal secret go next.
async fn persist_migration_url(db: &DbConnection, new_url: &str) {
    // Belt to `parse_server_migrated`'s braces: no caller may overwrite the
    // configured server with a blank target, which would disable sync silently.
    if new_url.trim().is_empty() {
        tracing::warn!("ignoring a blank migration URL — the configured server is kept");
        return;
    }
    let current = {
        let db = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db.blocking_lock();
            Settings::get_sync_server_url(&conn).ok().flatten()
        })
        .await
        .unwrap_or(None)
    };
    let Some(current) = current else {
        tracing::warn!(
            new_url = %new_url,
            "migration redirect refused: no configured server URL to migrate from"
        );
        return;
    };
    if let Some(reason) = migration_refusal(&current, new_url) {
        tracing::warn!(
            old_url = %current,
            new_url = %new_url,
            reason,
            "migration redirect refused — the configured server is kept"
        );
        return;
    }
    let db = db.clone();
    let url = new_url.to_owned();
    let _ = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        let store = Store::new(&conn);
        let _ = Settings::set_sync_server_url(store.conn(), &url);
    })
    .await;
    tracing::info!(
        old_url = %current,
        new_url = %new_url,
        "server migrated — local config updated"
    );
}

/// Recover from an expired pull anchor: fetch a full snapshot, import it, and
/// reset the pull state. Returns the error message to record in daemon status
/// (None when the snapshot was imported cleanly).
async fn recover_expired_anchor(
    db: &DbConnection,
    cfg: &SyncConfig,
    transport: &SyncTransport,
    oldest_available: Option<String>,
) -> Option<String> {
    tracing::warn!(
        oldest_available = ?oldest_available,
        "sync anchor expired — fetching snapshot to recover"
    );
    match transport.fetch_snapshot().await {
        Ok(snapshot) => finish_snapshot_recovery(db, snapshot, &oldest_available).await,
        Err(SyncError::AuthExpired) => {
            // The anchor and the stored key expired together (or the key was
            // revoked while the device sat offline). Without this branch the
            // 401 is only reported as a message and no key is ever minted, so
            // every tick repeats the same failure and the device wedges until
            // an operator intervenes. Refresh once, rebuild the transport from
            // the persisted key, and retry the snapshot in-tick — the import
            // has not started, so nothing can be double-applied.
            tracing::warn!(
                "snapshot recovery rejected (401) — refreshing API key and retrying once"
            );
            if !refresh_persisted_api_key(db, &cfg.server_url).await {
                return Some("snapshot recovery fetch failed: 401 and token refresh failed".into());
            }
            let key = {
                let db = db.clone();
                tokio::task::spawn_blocking(move || {
                    let conn = db.blocking_lock();
                    Settings::get_sync_api_key(&conn).ok().flatten()
                })
                .await
                .unwrap_or(None)
            };
            let retry = match SyncTransport::try_new(&cfg.server_url, key.as_deref()) {
                Ok(t) => t.fetch_snapshot().await,
                Err(e) => Err(SyncError::Transport(format!(
                    "snapshot retry transport: {e}"
                ))),
            };
            match retry {
                Ok(snapshot) => finish_snapshot_recovery(db, snapshot, &oldest_available).await,
                Err(e) => {
                    if let SyncError::ServerMigrated { new_url } = &e {
                        persist_migration_url(db, new_url).await;
                    }
                    Some(format!("snapshot recovery fetch failed: {e}"))
                }
            }
        }
        Err(e) => {
            if let SyncError::ServerMigrated { new_url } = &e {
                persist_migration_url(db, new_url).await;
            }
            Some(format!("snapshot recovery fetch failed: {e}"))
        }
    }
}

/// Import a snapshot and reset the pull state to the server's oldest retained
/// row. Shared by the first snapshot attempt and the post-refresh retry.
async fn finish_snapshot_recovery(
    db: &DbConnection,
    snapshot: crate::transport::SyncSnapshotResponse,
    oldest_available: &Option<String>,
) -> Option<String> {
    let db_clone = db.clone();
    let anchor = oldest_available.clone();
    let recovery = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let imported = import_snapshot(&store, &snapshot)?;
        store.set_sync_pull_state(anchor.as_deref(), None)?;
        Ok::<usize, SyncError>(imported)
    })
    .await;
    match recovery {
        Ok(Ok(imported)) => {
            tracing::info!(imported, "snapshot imported after daemon anchor expiry");
            None
        }
        Ok(Err(e)) => Some(format!("snapshot recovery failed: {e}")),
        Err(e) => Some(format!("snapshot recovery panicked: {e}")),
    }
}

/// Handle a non-anchor pull failure: persist a server-migration redirect and
/// refresh the API key on 401 so the next cycle pulls with fresh credentials.
/// No in-tick pull retry — the pull apply block is anchor/quarantine-sensitive,
/// so a retry would duplicate ~150 lines of application logic; recovery one
/// cycle later is automatic. Returns the error message to record in daemon
/// status.
async fn handle_pull_error(db: &DbConnection, cfg: &SyncConfig, e: SyncError) -> Option<String> {
    if let SyncError::ServerMigrated { new_url } = &e {
        persist_migration_url(db, new_url).await;
    }
    if let SyncError::AuthExpired = e {
        tracing::warn!("pull rejected (401) — refreshing API key for next cycle");
        if refresh_persisted_api_key(db, &cfg.server_url).await {
            Some("pull rejected (401); key refreshed — will retry next cycle".into())
        } else {
            Some("pull rejected (401) and token refresh failed".into())
        }
    } else {
        Some(format!("pull phase: {e}"))
    }
}

/// The transport one tick phase runs on: built from settings in
/// production, borrowed from the harness in tests. Derefs to the
/// transport so phase bodies are identical either way.
enum TickTransport<'a> {
    Owned(SyncTransport),
    Borrowed(&'a SyncTransport),
}

impl std::ops::Deref for TickTransport<'_> {
    type Target = SyncTransport;
    fn deref(&self) -> &SyncTransport {
        match self {
            TickTransport::Owned(t) => t,
            TickTransport::Borrowed(t) => t,
        }
    }
}

pub(super) async fn run_tick(
    db: &DbConnection,
    daemon_status: &Arc<RwLock<DaemonStatus>>,
    settings_sink: &SettingsChangedSink,
) {
    run_tick_with_transport_override(db, daemon_status, settings_sink, None).await
}

/// `transport_override` is the harness seam: production passes `None`
/// and each phase builds its transport from settings exactly as
/// before; tests pass a scripted [`SyncTransport`] (see
/// `SyncTransport::scripted`) used for both phases, while the
/// config/read phase still runs for real against the seeded DB.
/// Mirror of the pg_daemon harness seam.
pub(super) async fn run_tick_with_transport_override(
    db: &DbConnection,
    daemon_status: &Arc<RwLock<DaemonStatus>>,
    settings_sink: &SettingsChangedSink,
    transport_override: Option<&SyncTransport>,
) {
    // Phase 1: Read config + pending items from DB (blocking)
    let db_clone = db.clone();
    let (config, pending, idle_reason, read_error) = match tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        read_config_and_pending(&conn)
    })
    .await
    {
        Ok(Ok((cfg, pending, idle))) => (cfg, pending, idle, None),
        // The queue read failed inside the blocking closure. This is NOT an
        // empty queue: report the read as the cycle's error so the operator
        // sees a failed read instead of a clean, idle-looking tick.
        Ok(Err(msg)) => {
            tracing::error!(error = %msg, "sync daemon read phase failed");
            (None, Vec::new(), None, Some(msg))
        }
        Err(join_err) => {
            let msg = format!("sync config read panicked: {join_err}");
            tracing::error!(error = %msg, "sync daemon read phase failed");
            (None, Vec::new(), None, Some(msg))
        }
    };

    // Phase 2: Do async sync if configured and there are pending items.
    // `pushed`/`pulled` start at 0 so every code path (including the
    // RUST-05 fail-closed transport skip) yields a defined value for the
    // daemon status below.
    let mut pushed = 0;
    let mut pulled = 0;
    let mut sync_error: Option<String> = None;

    if let Some(cfg) = &config {
        if !cfg.server_url.is_empty() && !pending.is_empty() {
            // RUST-05: fail closed — never sync through an
            // unauthenticated, timeout-less client. A construction
            // failure records the error and skips the push phase.
            let transport = match transport_override {
                Some(t) => Some(TickTransport::Borrowed(t)),
                None => match SyncTransport::try_new(&cfg.server_url, cfg.api_key.as_deref()) {
                    Ok(t) => Some(TickTransport::Owned(with_stamping_seed(db, t).await)),
                    Err(e) => {
                        pushed = 0;
                        sync_error = Some(format!("transport construction failed: {e}"));
                        tracing::error!(
                            error = %e,
                            "sync transport construction failed — skipping push (RUST-05 fail-closed)"
                        );
                        None
                    }
                },
            };
            if let Some(transport) = transport {
                let transport = &*transport;

                // O-H19: split the backlog into ≤ MAX_BATCH_BYTES requests and
                // push them in turn, instead of POSTing the whole queue in one
                // request — an unbounded body plus the transport's 30 s ceiling
                // makes a backed-up queue impossible to drain, and the failed
                // cycle grows it further. The SAME split is handed to the 401
                // retry below, so the retry path holds only a list of batches.
                // O-M34: `build_batches` now charges a conservative per-item
                // ESTIMATE, so it must be handed the budget left after the
                // transport's own additions — the stamp's payload regrowth when
                // this transport stamps, and the body's brackets/separators.
                let batches = crate::build_batches_with_margin(
                    &pending,
                    crate::push_batch_budget(),
                    crate::transport_margin_per_item(transport.stamps_payloads()),
                );

                // Phase 3: push + apply, batch by batch. `push_batches` applies
                // each batch's outcomes before sending the next (SYNC-02: the
                // FULL local items travel, so a conflict is resolved by the
                // shared ADR #21 conflict-application service — the same
                // strategy the immediate SyncEngine uses, never a blanket LWW)
                // and stops at the first failed batch, leaving earlier batches
                // committed and the rest queued for the next cycle.
                let run = push_batches(db, transport, batches.clone()).await;
                pushed = run.pushed;

                if let Some(e) = run.error {
                    tracing::error!(error = %e, "sync daemon push phase failed");
                    // ADR #11: If the server migrated, update the local URL so
                    // the next cycle connects to the new server.
                    if let SyncError::ServerMigrated { new_url } = &e {
                        persist_migration_url(db, new_url).await;
                    }
                    // ADR sync-auth-hardening P1/P4: stale auth — refresh the
                    // key once and retry the push (every batch) exactly once.
                    // An explicit `invalid_token` is a config problem and must
                    // not be masked by a refresh.
                    if let SyncError::AuthExpired = e {
                        // Resume at the batch whose request failed: the batches
                        // before it committed and were counted, so re-sending
                        // them would re-upload acknowledged items and add them
                        // to `pushed` a second time.
                        let resume_at = run.failed_at.unwrap_or(0);
                        let remaining: Vec<_> = batches.into_iter().skip(resume_at).collect();
                        let (retry_pushed, retry_err) =
                            push_retry_after_auth_refresh(db, cfg, remaining).await;
                        // Batches before the failing one are already committed
                        // and counted, so the retry ADDS to `pushed` — it never
                        // replaces it (that would drop acknowledged items).
                        pushed = pushed.saturating_add(retry_pushed);
                        if sync_error.is_none() {
                            sync_error = retry_err;
                        }
                    } else if sync_error.is_none() {
                        sync_error = Some(e.to_string());
                    }
                }
            }
        } else {
            pushed = 0;
        }

        // Phase 4: Pull remote updates and apply them locally.
        if !cfg.server_url.is_empty() {
            // SYNC-01: read the durable pull anchor + cursor so we only
            // fetch updates newer than the last successfully-applied page
            // (previously every cycle pulled the ENTIRE queue and re-applied
            // stock/sale mutations, silently corrupting inventory).
            //
            // An unreadable anchor must NOT default to `(None, None)`: that is
            // the SAME state an operator rewind requests, so a read failure
            // would silently force a full re-pull of the entire history every
            // cycle, with no error surfaced. Propagate it to `sync_error`
            // instead and skip the pull for this cycle.
            let pull_anchor = {
                let db_clone = db.clone();
                tokio::task::spawn_blocking(move || {
                    let conn = db_clone.blocking_lock();
                    let store = Store::new(&conn);
                    store.get_sync_pull_state().map(|st| (st.since, st.cursor))
                })
                .await
            };
            let (pull_since, pull_cursor, anchor_readable) = match pull_anchor {
                Ok(Ok(pair)) => (pair.0, pair.1, true),
                Ok(Err(e)) => {
                    let msg = format!(
                        "could not read the durable pull anchor; skipping the pull rather than replaying all history: {e}"
                    );
                    tracing::error!(error = %e, "sync pull anchor read failed");
                    if sync_error.is_none() {
                        sync_error = Some(msg);
                    }
                    (None, None, false)
                }
                Err(join_err) => {
                    let msg = format!("pull anchor read panicked: {join_err}");
                    tracing::error!(error = %msg, "sync pull anchor read failed");
                    if sync_error.is_none() {
                        sync_error = Some(msg);
                    }
                    (None, None, false)
                }
            };
            // `anchor_readable` tracks ONLY whether the anchor read succeeded.
            // It must not be derived from `sync_error`, which may already hold a
            // PUSH error (e.g. PlanRequired) that has nothing to do with the
            // anchor — conflating them would skip a perfectly good pull.

            // RUST-05: fail closed for the pull phase as well.
            let transport = match transport_override {
                Some(t) => Some(TickTransport::Borrowed(t)),
                None => match SyncTransport::try_new(&cfg.server_url, cfg.api_key.as_deref()) {
                    Ok(t) => Some(TickTransport::Owned(t)),
                    Err(e) => {
                        pulled = 0;
                        if sync_error.is_none() {
                            sync_error = Some(format!("transport construction failed: {e}"));
                        }
                        tracing::error!(
                            error = %e,
                            "sync transport construction failed — skipping pull (RUST-05 fail-closed)"
                        );
                        None
                    }
                },
            };
            if let Some(transport) = transport.filter(|_| anchor_readable) {
                let transport = &*transport;
                match transport
                    .pull_updates(pull_since.as_deref(), pull_cursor.as_deref())
                    .await
                {
                    Ok(pull_resp) => {
                        pulled = pull_resp.items.len();
                        if pull_resp.items.is_empty() && pull_resp.next_cursor.is_some() {
                            // A garbled page: the producer only emits a
                            // cursor when a full page overflowed, so an
                            // empty page carrying one can never advance
                            // the anchor. Skipping the apply block below
                            // re-pulled the same empty page every cycle
                            // and reported clean — a silent pull
                            // livelock. Surface it; anchor retained.
                            if sync_error.is_none() {
                                sync_error = Some(
                                    "empty pull page carried a next_cursor;                                      refusing to report a clean cycle while the pull anchor cannot advance"
                                        .into(),
                                );
                            }
                        }
                        if !pull_resp.items.is_empty() {
                            let db_clone = db.clone();
                            let items = pull_resp.items;
                            let next_cursor = pull_resp.next_cursor;
                            let prev_since = pull_since.clone();
                            let prev_cursor = pull_cursor.clone();
                            // O-M38: collect settings events in the blocking phase, then
                            // dispatch through settings_sink AFTER the DB connection lock drops.
                            let outcome = tokio::task::spawn_blocking(move || {
                                let mut settings_events = Vec::new();
                                let anchor_err = {
                                    let conn = db_clone.blocking_lock();
                                    let store = Store::new(&conn);
                                    // The tenant this install is licensed for, read from
                                    // the cache the licence ride-along writes. Absent (an
                                    // unpaired install, or a read failure) means no filter —
                                    // the same "nothing to compare against" arm the PG lane
                                    // uses, so a read failure cannot start refusing valid
                                    // pages.
                                    let expected_tenant = expected_tenant_for_pull(&store);
                                    apply_pulled_page(
                                        &store,
                                        &items,
                                        prev_since.as_deref(),
                                        prev_cursor.as_deref(),
                                        next_cursor.as_deref(),
                                        expected_tenant.as_deref(),
                                        &mut settings_events,
                                    )
                                };
                                (anchor_err, settings_events)
                            })
                            .await;

                            let (anchor_err, settings_events) = match outcome {
                                Ok((err, events)) => (err, events),
                                Err(e) => (Some(format!("apply pull phase: {e}")), Vec::new()),
                            };

                            // SYNC-01: propagate anchor-persistence failures into sync_error
                            if let Some(msg) = anchor_err
                                && sync_error.is_none()
                            {
                                sync_error = Some(msg);
                            }

                            // O-M38: Fire settings_sink AFTER releasing the blocking DB connection lock
                            // so Tauri IPC emits or UI listeners never stall SQLite operations.
                            for event in &settings_events {
                                settings_sink(event);
                            }
                        }
                    }
                    Err(SyncError::AnchorExpired { oldest_available }) => {
                        pulled = 0;
                        if sync_error.is_none() {
                            sync_error =
                                recover_expired_anchor(db, cfg, transport, oldest_available).await;
                        }
                    }
                    Err(e) => {
                        pulled = 0;
                        if sync_error.is_none() {
                            sync_error = handle_pull_error(db, cfg, e).await;
                        }
                    }
                }
            }
        } else {
            pulled = 0;
        }
    } else {
        pushed = 0;
        pulled = 0;
    }

    // Phase 5: licence ride-along (ADR #58 option C, "ride any authenticated
    // call"). Independent of the data sync above and deliberately so: it runs
    // whenever this terminal is *configured at all*, even when there is
    // nothing to push or pull, because a ban must reach an idle till too.
    //
    // Before this phase the only caller of `check_license_status` was the
    // Settings screen's poll (the license settings screen, armed on mount and torn
    // down on unmount), so a device that never opened Settings never learned
    // it had been revoked. This is that notice, on the daemon's cadence.
    //
    // Never touches `sync_error`: a licence-server outage must not be
    // reported as a sync failure, or it would drive the sync daemon's backoff
    // and eventually stop data replication over an unrelated service.
    run_license_ride_along(db).await;

    update_daemon_status(
        db,
        daemon_status,
        pushed,
        pulled,
        &sync_error,
        &read_error,
        idle_reason,
    )
    .await;
}

/// The licence ride-along tick: ask the licence server for this tenant's
/// verdict and apply it locally (ADR #58 option C).
///
/// **Why "ride any authenticated call" is implemented here and not on the
/// sync snapshot.** The obvious carrier looks like the snapshot envelope, but
/// that response is built and cached by the CLOUD server
/// (`apps/cloud-server/src/sync_api.rs`), which serialises the bytes once and
/// serves them from a Redis-backed cache keyed by an ETag version. A licence
/// verdict placed there would be served stale for the cache's whole lifetime,
/// or would have to bust the ETag on every heartbeat and turn a bulk data
/// cache into a per-request recompute. The cloud server also holds no licence
/// knowledge at all — its only subscription references are Stripe *plan*
/// updates in `webhooks.rs` — so it cannot author the verdict regardless.
///
/// The licence server already answers exactly this question, and
/// `LicenseStatusResponse` already carries `status`, `device_revoked` and
/// `expires_at`. Nothing is added to the wire: this phase simply makes the
/// call the Settings screen was the only thing making.
///
/// **Fail-open, and silent on failure.** An unreachable licence server, a
/// missing api key, or an undecryptable one all return without touching any
/// local state — the cached verdict stands and the till keeps working (§2.4).
/// Failures are logged at debug/warn, never surfaced as sync errors, so an
/// outage on this endpoint cannot back off data replication.
///
/// **Sessions are swept when the tenant verdict is `revoked`.** The bridge
/// owns the session store, so this cannot call
/// `invalidate_all_sessions` directly; it records the verdict and lets the
/// session gate enforce it on the next `create_session` (§2.7's "enforcement
/// never depends on the local DB refusing to open"). §2.5's at-once sweep for
/// the already-open session happens on the paths that have the bridge in
/// scope — which is why the cache write is the load-bearing half here.
/// Default interval between Certificate Revocation List (CRL) network polls (O-M37).
/// Prevents downloading, verifying RSA signatures, and rewriting DB on every sync tick.
pub const DEFAULT_CRL_POLL_INTERVAL_SECS: i64 = 900; // 15 minutes

/// Determine if CRL should be polled based on last checked timestamp and TTL window (O-M37).
pub fn should_poll_crl(
    crl_checked_at: Option<&str>,
    now: chrono::DateTime<chrono::Utc>,
    ttl_secs: i64,
) -> bool {
    match crl_checked_at {
        Some(ts) => match chrono::DateTime::parse_from_rfc3339(ts) {
            Ok(dt) => {
                let age = now.signed_duration_since(dt.with_timezone(&chrono::Utc));
                // Due when older than the TTL — and when further in
                // the FUTURE than the TTL. A small negative age is
                // clock skew on a just-written stamp; a large one
                // means the stamp was written by a clock set ahead
                // (since corrected, or a future-dated backup), and
                // waiting for wall-clock to catch up would freeze
                // revocation checks for the whole skew. Polling
                // restamps with the corrected clock.
                age.num_seconds() >= ttl_secs || age.num_seconds() < -ttl_secs
            }
            Err(_) => true,
        },
        None => true,
    }
}

/// Where the licence ride-along gets its verdicts.
///
/// Injection, not environment: the real source resolves its origin
/// through `OZ_LICENSE_SERVER_URL` in the process environment, so a
/// test that pointed the ride-along at a mock by mutating env would
/// race every parallel test in the process. Production passes
/// [`RealLicenceSource`] (the same core HTTP calls as before, build
/// fingerprint `None` — see the ride-along body); tests pass a
/// script. The credential read, decrypt fallback, verdict cache
/// write, and CRL TTL gate run for real either way.
type LicenceStatusFuture<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = Result<
                    kasirmu_core::license_verification::LicenseStatusResponse,
                    kasirmu_core::CoreError,
                >,
            > + Send
            + 'a,
    >,
>;

type LicenceCrlFuture<'a> = std::pin::Pin<
    Box<
        dyn std::future::Future<
                Output = Result<
                    kasirmu_core::license_verification::CrlResponse,
                    kasirmu_core::CoreError,
                >,
            > + Send
            + 'a,
    >,
>;

pub(super) trait LicenceSource: Send + Sync {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        hardware_fingerprint: Option<&'a str>,
        hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a>;

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a>;

    /// Public key a changed CRL payload must verify against. The
    /// production source returns the embedded licence key, exactly
    /// as `verify_crl_signature` did; a scripted source may carry a
    /// test-only key so a fixture-signed CRL can pin the
    /// changed-payload path without real keys.
    fn crl_public_key_pem(&self) -> &str;
}

/// The production licence source: the core HTTP calls, unchanged.
struct RealLicenceSource;

impl LicenceSource for RealLicenceSource {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        hardware_fingerprint: Option<&'a str>,
        hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a> {
        Box::pin(kasirmu_core::license_verification::check_license_status(
            api_key,
            machine_id,
            None,
            hardware_fingerprint,
            hardware_token,
        ))
    }

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a> {
        Box::pin(kasirmu_core::license_verification::fetch_license_crl(None))
    }

    fn crl_public_key_pem(&self) -> &str {
        kasirmu_core::license_verification::LICENSE_PUBLIC_KEY_PEM
    }
}

/// Scripted licence answers for the daemon harness (tests only).
/// Status and CRL answers are FIFO queues of results, so a revoked
/// verdict, an unreachable server, and a CRL poll are all scripted
/// entries; call counts are recorded for assertion. An unscripted
/// call refuses loudly rather than inventing a verdict.
#[cfg(test)]
pub(super) struct ScriptedLicenceSource {
    status_answers: std::sync::Mutex<
        std::collections::VecDeque<
            Result<
                kasirmu_core::license_verification::LicenseStatusResponse,
                kasirmu_core::CoreError,
            >,
        >,
    >,
    crl_answers: std::sync::Mutex<
        std::collections::VecDeque<
            Result<kasirmu_core::license_verification::CrlResponse, kasirmu_core::CoreError>,
        >,
    >,
    status_calls: std::sync::atomic::AtomicUsize,
    crl_calls: std::sync::atomic::AtomicUsize,
    /// `(api_key, machine_id)` each status call presented, so tests
    /// can pin WHICH credential the ride-along sent (decrypted vs
    /// legacy-plaintext fallback), not just that it called.
    status_credentials: std::sync::Mutex<Vec<(String, String)>>,
    crl_public_key_pem: String,
}

#[cfg(test)]
impl ScriptedLicenceSource {
    pub(super) fn new(
        status_answers: Vec<
            Result<
                kasirmu_core::license_verification::LicenseStatusResponse,
                kasirmu_core::CoreError,
            >,
        >,
        crl_answers: Vec<
            Result<kasirmu_core::license_verification::CrlResponse, kasirmu_core::CoreError>,
        >,
    ) -> Self {
        Self {
            status_answers: std::sync::Mutex::new(status_answers.into()),
            crl_answers: std::sync::Mutex::new(crl_answers.into()),
            status_calls: std::sync::atomic::AtomicUsize::new(0),
            crl_calls: std::sync::atomic::AtomicUsize::new(0),
            status_credentials: std::sync::Mutex::new(Vec::new()),
            crl_public_key_pem: kasirmu_core::license_verification::LICENSE_PUBLIC_KEY_PEM
                .to_owned(),
        }
    }

    /// Verify scripted CRL payloads against a test-only public key
    /// instead of the embedded licence key (fixture-signed CRLs).
    pub(super) fn with_crl_public_key_pem(mut self, pem: &str) -> Self {
        self.crl_public_key_pem = pem.to_owned();
        self
    }

    pub(super) fn status_calls(&self) -> usize {
        self.status_calls.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(super) fn status_credentials(&self) -> Vec<(String, String)> {
        self.status_credentials.lock().unwrap().clone()
    }

    pub(super) fn crl_calls(&self) -> usize {
        self.crl_calls.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[cfg(test)]
impl LicenceSource for ScriptedLicenceSource {
    fn status<'a>(
        &'a self,
        api_key: &'a str,
        machine_id: &'a str,
        _hardware_fingerprint: Option<&'a str>,
        _hardware_token: Option<&'a str>,
    ) -> LicenceStatusFuture<'a> {
        self.status_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.status_credentials
            .lock()
            .unwrap()
            .push((api_key.to_owned(), machine_id.to_owned()));
        let answer = self.status_answers.lock().unwrap().pop_front();
        Box::pin(async move {
            answer.unwrap_or_else(|| {
                Err(kasirmu_core::CoreError::Internal(
                    "scripted licence source: no status answer scripted".into(),
                ))
            })
        })
    }

    fn crl<'a>(&'a self) -> LicenceCrlFuture<'a> {
        self.crl_calls
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let answer = self.crl_answers.lock().unwrap().pop_front();
        Box::pin(async move {
            answer.unwrap_or_else(|| {
                Err(kasirmu_core::CoreError::Internal(
                    "scripted licence source: no CRL answer scripted".into(),
                ))
            })
        })
    }

    fn crl_public_key_pem(&self) -> &str {
        &self.crl_public_key_pem
    }
}

async fn run_license_ride_along(db: &DbConnection) {
    run_license_ride_along_with(db, &RealLicenceSource).await
}

async fn run_license_ride_along_with(db: &DbConnection, source: &dyn LicenceSource) {
    // Read the credentials this needs. The api key is stored encrypted
    // (machine-bound); a decrypt failure falls back to the legacy plaintext
    // form exactly as the bridge lane does, so a pre-encryption install is
    // not silently denied its revocation notice.
    let creds = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let api_key_enc = kasirmu_core::settings::Settings::get(&conn, "license.api_key")
                .ok()
                .flatten()
                .filter(|s| !s.is_empty())?;
            let machine_id = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::MACHINE_ID,
            )
            .ok()
            .flatten()
            .unwrap_or_default();
            let hardware_fingerprint = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::HARDWARE_FINGERPRINT,
            )
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
            let hardware_token = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::HARDWARE_TOKEN,
            )
            .ok()
            .flatten()
            .filter(|s| !s.is_empty());
            let crl_checked_at = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::CRL_CHECKED_AT,
            )
            .ok()
            .flatten();
            let cached_crl_json = kasirmu_core::settings::Settings::get(
                &conn,
                kasirmu_core::settings::keys::CRL_CACHE_JSON,
            )
            .ok()
            .flatten();
            Some((
                api_key_enc,
                machine_id,
                hardware_fingerprint,
                hardware_token,
                crl_checked_at,
                cached_crl_json,
            ))
        })
        .await
        .unwrap_or(None)
    };

    let Some((
        api_key_enc,
        machine_id,
        hardware_fingerprint,
        hardware_token,
        crl_checked_at,
        cached_crl_json,
    )) = creds
    else {
        // No licence activated on this terminal — nothing to ask about.
        // This is the common path for a free/local install, so it is debug.
        tracing::debug!("licence ride-along skipped: no stored api key");
        return;
    };

    let api_key = match kasirmu_core::crypto::decrypt_api_key(&api_key_enc, &machine_id) {
        Ok(k) => k,
        Err(e) => {
            tracing::debug!(
                "licence ride-along: api key decryption failed, treating as legacy plaintext: {e}"
            );
            api_key_enc
        }
    };

    // No build fingerprint is sent from here, deliberately: `platform-sync` is shared
    // with the desktop shell (which has no APK to fingerprint) and does not
    // depend on `kasirmu-hal`, where the Android reader lives. Passing `None`
    // omits the field, which the server classifies as `unknown` — never
    // `mismatch` (§2.2), so this path cannot refuse a renewal. The Android tablet
    // reports its build fingerprint through the bridge's licence-status lane
    // (`kasirmu_bridge::license::check_license_status`), which can reach it.
    let resp = match source
        .status(
            &api_key,
            &machine_id,
            hardware_fingerprint.as_deref(),
            hardware_token.as_deref(),
        )
        .await
    {
        Ok(r) => r,
        Err(e) => {
            // Fail open: keep the cached verdict and keep selling. Logged at
            // warn (not error) because an unreachable licence server is an
            // expected condition on an offline-first till, not a fault.
            tracing::warn!("licence ride-along: status check failed, keeping cached verdict: {e}");
            return;
        }
    };

    // Read the device verdict and tenant_id before the response is moved into
    // the blocking closure below — it is needed for the log line and CRL check.
    let device_revoked = resp.device_revoked || resp.hardware_verified == Some(false);
    let tenant_id = resp.tenant_id.clone();

    let tenant_revoked = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            kasirmu_core::license_verification::apply_license_verdict_to_cache(&conn, &resp)
        })
        .await
        .unwrap_or(false)
    };

    if tenant_revoked || device_revoked {
        tracing::warn!(
            tenant_revoked,
            device_revoked,
            "licence ride-along recorded a revocation verdict (ADR #58 §2.4a.2/§2.5)"
        );
    }

    // Poll the signed CRL to enforce instantaneous revocation (ADR #58 §2.1/§2.2, O-M37).
    // Gated by TTL cache so full CRL download, RSA signature verification,
    // and database writes do not fire on every short sync tick.
    if should_poll_crl(
        crl_checked_at.as_deref(),
        chrono::Utc::now(),
        DEFAULT_CRL_POLL_INTERVAL_SECS,
    ) {
        if let Ok(crl_resp) = source.crl().await {
            let is_unchanged = cached_crl_json
                .as_deref()
                .map(|cached| cached.trim() == crl_resp.payload.trim())
                .unwrap_or(false);

            if is_unchanged {
                let db_clone = db.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db_clone.blocking_lock();
                    let _ = kasirmu_core::settings::Settings::set(
                        &conn,
                        kasirmu_core::settings::keys::CRL_CHECKED_AT,
                        &chrono::Utc::now().to_rfc3339(),
                    );
                })
                .await;
            } else if let Ok(crl_payload) =
                kasirmu_core::license_verification::verify_crl_signature_with_pem(
                    &crl_resp.payload,
                    &crl_resp.signature,
                    source.crl_public_key_pem(),
                )
            {
                let db_clone = db.clone();
                let mid = machine_id.clone();
                let tid = tenant_id.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let conn = db_clone.blocking_lock();
                    kasirmu_core::license_verification::apply_crl_to_cache(
                        &conn,
                        &crl_payload,
                        Some(&tid),
                        None,
                        Some(&mid),
                    )
                })
                .await;
            }
        }
    } else {
        tracing::debug!("licence ride-along: skipping CRL poll, cache within TTL window");
    }
}

/// Finalize a tick: read the pending count, write the daemon status, and log
/// the cycle outcome. Extracted from `run_tick` so the status bookkeeping is
/// independently testable.
async fn update_daemon_status(
    db: &DbConnection,
    daemon_status: &Arc<RwLock<DaemonStatus>>,
    pushed: usize,
    pulled: usize,
    sync_error: &Option<String>,
    read_error: &Option<String>,
    idle_reason: Option<SyncIdleReason>,
) {
    // Get pending count. A read that fails reports PENDING_COUNT_UNKNOWN
    // rather than 0: `sync_status` feeds the operator's "is my backlog
    // draining?" indicator, so answering 0 for a dropped table / poisoned
    // lock / panicked worker tells a broken terminal its queue is empty.
    // Same third state and same two logged failure points as the PG daemon.
    let db_clone = db.clone();
    let pending_count = match tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        store.pending_offline_count()
    })
    .await
    {
        Ok(Ok(count)) => count,
        Ok(Err(e)) => {
            tracing::warn!(
                error = %e,
                "sync status: could not read the offline queue depth; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "sync status: the queue-depth read panicked; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
    };

    // Update daemon status
    let mut s = daemon_status.write().await;
    s.last_sync_at = Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    s.pending_count = pending_count;
    s.last_pushed = pushed;
    s.last_pulled = pulled;
    // If the read phase panicked, surface that error in the status.
    s.last_error = sync_error.clone().or_else(|| read_error.clone());
    // Idle and error are mutually exclusive states: a cycle that
    // failed (or was refused) never also claims it idled by choice.
    s.idle_reason = if s.last_error.is_some() {
        None
    } else {
        idle_reason
    };

    if let Some(err) = sync_error {
        tracing::error!(error = ?err, "sync cycle failed");
    } else {
        tracing::info!(pushed, "sync cycle completed");
    }
}

/// Apply a pulled page atomically, rebuild the stock summary, and advance the
/// durable pull anchor (SYNC-01 / ADR #6 / SYNC-09).
///
/// This is the SQLite daemon's analogue of `pg_daemon::apply_pulled_page` —
/// the same item-application loop (with the SYNC-10 settings sink), extended
/// with the responsibilities that live only on the SQLite path:
///   - ADR #6: rebuild `stock_summary` after any `stock.movement` item
///   - SYNC-09: re-read the durable pull state before advancing so an
///     operator rewind mid-pull is never clobbered
///   - SYNC-01: persist the new (since, cursor) anchor only when the whole
///     page applied cleanly and no rewind intervened
///
/// Returns `Some(message)` when the page must be surfaced as an anchor /
/// quarantine error in daemon status (persist failure, dead-lettered item, or
/// stock rebuild failure); `None` when the page applied cleanly. The caller
/// runs this inside `spawn_blocking` (blocking DB work).
/// The tenant this install's PULL is scoped to, or `None` when nothing is known.
///
/// The chain is the one the PG lane uses (`pg_daemon.rs:363-367`): the cached licence
/// tenant first, then the tenant stamped on this install's own queued work. Without the
/// second step an install that has no licence row would compare against nothing and apply
/// whatever a page carried — the hole `SYNC-APPLY-IGNORES-ITEM-TENANT-01` names.
///
/// A read failure yields the next link rather than a refusal: the server already scopes
/// the pull, so this guard is defence in depth and must not stop a valid page.
fn expected_tenant_for_pull(store: &Store<'_>) -> Option<String> {
    // Trimmed, not just non-empty: a whitespace-only value is the empty
    // value one spelling over, and as an expected tenant it would
    // mismatch (and quarantine) every pulled row while the anchor
    // advanced past them. A padded value means the tenant it names.
    let licensed = store
        .conn()
        .query_row(
            "SELECT value FROM settings WHERE key = 'license.tenant_id'",
            [],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty());
    licensed.or_else(|| {
        store
            .list_pending_offline()
            .ok()
            .and_then(|items| items.into_iter().next().map(|i| i.tenant_id))
            .map(|t| t.trim().to_owned())
            .filter(|t| !t.is_empty())
    })
}

fn apply_pulled_page(
    store: &Store<'_>,
    page: &[OfflineQueueItem],
    prev_since: Option<&str>,
    prev_cursor: Option<&str>,
    next_cursor: Option<&str>,
    expected_tenant: Option<&str>,
    settings_events: &mut Vec<SettingsUpdated>,
) -> Option<String> {
    let queue = SyncQueue::new();
    let mut has_stock_movements = false;
    let mut all_applied = true;
    let mut quarantined_item = false;
    let mut retryable_failure = false;
    // SYNC-01: captured so anchor-persistence failures surface in the daemon
    // status (returned from this function) instead of being silently
    // swallowed by tracing only.
    let mut anchor_error: Option<String> = None;
    for item in page {
        // SYNC-APPLY-IGNORES-ITEM-TENANT-01 (HTTP lane): the pull is scoped to the
        // tenant this install is licensed for, so a row claiming a DIFFERENT tenant is
        // not what this terminal asked for — a server-side scoping bug or a tampered
        // page. It must not reach the applier: that path resolves products by bare SKU
        // and writes with the LOCAL tenant, so a foreign `stock.adjusted` would move
        // another tenant's stock in this catalog. Quarantined on the first attempt with
        // the mismatch named, because retrying cannot change what the row claims; the
        // page anchor still advances so the queue is not stalled behind it. `None` is an
        // install with no cached licence tenant — nothing to compare against.
        if let Some(expected) = expected_tenant
            && item.tenant_id != expected
        {
            let error = format!(
                "tenant mismatch: the pull is scoped to {expected:?} but this item claims {:?}",
                item.tenant_id
            );
            match store.record_remote_failure(&item.id, &item.action, &item.payload, &error, 1) {
                Ok(_) => {
                    quarantined_item = true;
                    tracing::error!(
                        item_id = %item.id,
                        action = %item.action,
                        claimed_tenant = %item.tenant_id,
                        expected_tenant = %expected,
                        "refused a remote item from another tenant; quarantined, page anchor advancing"
                    );
                }
                Err(e) => {
                    all_applied = false;
                    retryable_failure = true;
                    tracing::error!(item_id = %item.id, error = %e, "could not record a tenant-mismatched remote item");
                }
            }
            continue;
        }
        if item.action == "stock.movement" {
            has_stock_movements = true;
        }
        // SYNC-01: the domain mutation and its idempotency receipt commit
        // together. A crash before commit rolls back both, so replay is safe
        // rather than duplicating a committed stock mutation with a missing
        // receipt.
        match queue.apply_remote_atomic_full(store, item) {
            Ok(outcome) => {
                // SYNC-10: a settings change applied from a remote terminal is
                // collected into settings_events so it can be re-emitted as
                // `SettingsUpdated` after the blocking DB lock is released (O-M38).
                if let Some((key, terminal_id)) = outcome.settings_change {
                    let event = SettingsUpdated {
                        changed_keys: vec![key],
                        terminal_id,
                    };
                    settings_events.push(event);
                }
                if !outcome.applied
                    && store
                        .is_remote_failure_dead_lettered(&item.id)
                        .unwrap_or(false)
                {
                    quarantined_item = true;
                    tracing::error!(
                        item_id = %item.id,
                        action = %item.action,
                        "remote item remains quarantined; advancing page anchor"
                    );
                }
            }
            Err(e) => {
                let dead_lettered = store
                    .is_remote_failure_dead_lettered(&item.id)
                    .unwrap_or(false);
                if dead_lettered {
                    quarantined_item = true;
                    tracing::error!(
                        item_id = %item.id,
                        action = %item.action,
                        error = %e,
                        "remote item quarantined after repeated failures; advancing page anchor"
                    );
                } else {
                    all_applied = false;
                    retryable_failure = true;
                    tracing::error!(
                        item_id = %item.id,
                        action = %item.action,
                        error = %e,
                        "failed to atomically apply remote item; retaining page anchor for retry"
                    );
                }
            }
        }
    }
    // ADR #6: Rebuild the materialized stock_summary cache before advancing
    // the pull anchor. If the rebuild fails, the old anchor is retained so a
    // retry can restore the derived state as well.
    let summary_rebuilt = if has_stock_movements {
        match store.rebuild_stock_summary() {
            Ok(_) => true,
            Err(e) => {
                tracing::error!(
                    error = %e,
                    "failed to rebuild stock summary after sync pull"
                );
                anchor_error = Some(format!("rebuild stock summary after sync pull: {e}"));
                false
            }
        }
    } else {
        true
    };
    // SYNC-01: advance the pull anchor ONLY after the whole page and its
    // derived stock cache applied successfully. A crash mid-pull leaves the
    // old anchor so the ledger absorbs replay.
    if all_applied && !retryable_failure && summary_rebuilt {
        // SYNC-09: re-read the DURABLE pull state before advancing. An
        // operator rewind (`requeue_remote_failure` sets since = NULL to
        // force a full re-pull) can land while this page was in flight;
        // blindly writing new_since would clobber it and the requeued item
        // would never be re-fetched. Skip the advance when the durable
        // (since, cursor) no longer matches what this tick captured — a
        // full-state comparison, not just the Some→None rewind signature, so
        // a concurrent writer moving the anchor (forward or back) can never
        // be overwritten with our now-stale value. The re-read and the write
        // below share the same `blocking_lock()` hold, so no rewind can
        // interleave between them.
        // Fail-SAFE, not fail-blind: if this re-read fails, `durable` becomes
        // `(None, None)`, which will NOT match the captured `(prev_since,
        // prev_cursor)` (unless both were already `None`, i.e. first sync), so
        // `rewound` is true and we take the conservative branch below — retain
        // the anchor and do not advance. The worst case is a spurious 'rewind
        // detected' that leaves the old anchor in place, which only costs a
        // re-pull; it can never overwrite a live anchor with a stale one.
        // (The one exception is the genuine first-sync `(None, None)`, where
        // there is nothing to clobber.) Contrast the anchor READ at the top of
        // the tick, which must error — there a silent default would force a
        // full-history replay instead of refusing one.
        //
        // RE-VERIFIED (audit sweep of `platform/`): this default is conservative
        // because `(None, None)` cannot equal a captured pair unless both were
        // already `None` (there is then nothing to clobber), and the test compares
        // the WHOLE state rather than one field. Left as-is on purpose — this is a
        // documented fail-safe, not one of the fail-blind shapes the sweep seeks.
        let durable = store.get_sync_pull_state().unwrap_or_default();
        let rewound =
            durable.since.as_deref() != prev_since || durable.cursor.as_deref() != prev_cursor;
        if rewound {
            tracing::warn!(
                "operator rewind detected mid-pull — retaining rewound anchor for full re-pull"
            );
        } else {
            let new_since = monotonic_anchor(prev_since, page);
            if let Err(e) = store.set_sync_pull_state(new_since.as_deref(), next_cursor) {
                tracing::error!(
                    error = %e,
                    "failed to persist sync pull anchor"
                );
                anchor_error = Some(format!("persist sync pull anchor: {e}"));
            }
        }
    }
    // Keep quarantine visible in daemon status even though the page is
    // allowed to advance after the configured retry budget is exhausted.
    if quarantined_item && anchor_error.is_none() {
        anchor_error = Some("one or more remote items were dead-lettered".to_owned());
    }
    // Return the anchor-persistence/quarantine error so the caller surfaces
    // the recovery action in daemon status and logs.
    anchor_error
}

/// The durable pull anchor to persist after a successfully applied page.
///
/// MONOTONIC: the later of the captured anchor and the page's newest
/// `created_at` watermark. Taking the page max alone (`.or_else` on the
/// previous anchor) moves the anchor BACKWARDS whenever a page arrives whose
/// rows all predate it — a skewed stamp, a late delivery, or a page the
/// server handed back from before the captured position — and every later
/// cycle then re-fetches history from the older point. ISO-8601 timestamps are
/// fixed-format, so lexicographic ordering equals chronological ordering.
///
/// Shared with the PostgreSQL daemon (`pg_daemon::apply_pulled_page`) and
/// computed the same way as `SyncEngine`'s pull loop (`lib.rs`), so all three
/// paths advance the anchor by one rule.
pub(crate) fn monotonic_anchor(prev: Option<&str>, page: &[OfflineQueueItem]) -> Option<String> {
    let page_max = page.iter().map(|i| i.created_at.as_str()).max();
    std::cmp::max(prev, page_max).map(str::to_owned)
}

#[cfg(test)]
#[path = "daemon_tick_tests.rs"]
mod tests;
