//! One PG sync tick's phases, extracted from [`super::PgSyncDaemon`]'s
//! `run_tick` orchestrator (RS-R1000 complexity, and the per-file
//! production line budget). The orchestrator in `pg_daemon.rs` owns
//! the phase order; everything here is one phase or one settings
//! read, with the behaviour — phase order, error precedence, anchor
//! handling, log messages — exactly as the inline tick had it.

use std::sync::Arc;

use tokio::sync::RwLock;

use kasirmu_core::db::Store;
use kasirmu_core::offline::OfflineQueueItem;
use kasirmu_core::settings::Settings;

use crate::SyncError;
use crate::daemon::{SettingsChangedSink, SyncIdleReason};
use crate::pg_transport::PgTransport;
use crate::queue::SyncQueue;

use super::{
    DbConnection, PENDING_COUNT_UNKNOWN, PgDaemonStatus, TickRebuild, anchor_moved,
    apply_pulled_page, apply_push_outcomes, rebuild_failure_restore, rebuild_tick_summary,
    recover_pg_snapshot,
};

/// PG connection settings for one tick, read from the settings table
/// when PG sync is enabled. `None` (in [`TickRead`]) is the deliberate
/// disabled state; an enabled install with an incomplete target is a
/// read error instead, never a `None` here.
pub(super) struct PgTickConfig {
    host: String,
    port: u16,
    dbname: String,
    user: String,
    password: String,
    tenant_id: String,
    require_tls: bool,
    sync_terminal_id: Option<String>,
}

/// Everything one tick's blocking read phase captured: the PG config
/// (when enabled), the pending push list, the durable pull anchor, the
/// idle reason for a deliberate-off cycle, and the read failure when
/// the phase could not complete. On a read failure every other field
/// is its empty value, so the tick attempts no transport and reports
/// `read_error` as the cycle's error.
pub(super) struct TickRead {
    pub(super) pg_config: Option<PgTickConfig>,
    pub(super) pending: Vec<OfflineQueueItem>,
    pub(super) pull_since: Option<String>,
    pub(super) pull_cursor: Option<String>,
    pub(super) idle_reason: Option<SyncIdleReason>,
    pub(super) read_error: Option<String>,
}

impl TickRead {
    /// The read phase failed: nothing was captured, no transport is
    /// attempted, and `msg` becomes the cycle's `last_error`.
    fn failed(msg: String) -> Self {
        Self {
            pg_config: None,
            pending: Vec::new(),
            pull_since: None,
            pull_cursor: None,
            idle_reason: None,
            read_error: Some(msg),
        }
    }
}

/// Outcome of applying one pulled page in the blocking phase: the
/// anchor pagination continues from, whether the page carried a
/// `stock.movement` (the tick-end summary rebuild flag), whether an
/// operator rewind was seen mid-page, and the anchor-persist failure
/// when the page applied but its anchor could not be written.
struct PgPageOutcome {
    new_since: String,
    carried_movements: bool,
    rewound: bool,
    anchor_error: Option<String>,
}

/// The values one tick writes into [`PgDaemonStatus`] at its end.
pub(super) struct TickStatusUpdate {
    pub(super) pushed: usize,
    pub(super) pulled: usize,
    pub(super) pending_count: i64,
    pub(super) dead_letter_count: i64,
    pub(super) sync_error: Option<String>,
    pub(super) read_error: Option<String>,
    pub(super) idle_reason: Option<SyncIdleReason>,
}

/// Phase 1 of a tick: read PG settings + pending items + the durable
/// pull anchor from the local DB in a blocking task. A read failure or
/// a panic becomes [`TickRead::failed`] — reported as the cycle's read
/// error so `last_error` shows a failed read rather than a clean,
/// idle-looking tick.
pub(super) async fn read_tick(db: &DbConnection) -> TickRead {
    let db_clone = db.clone();
    match tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        read_tick_config(&conn)
    })
    .await
    {
        Ok(Ok(read)) => read,
        // The queue read failed inside the blocking closure. Report it as
        // the cycle's read error so `last_error` shows a failed read rather
        // than a clean, idle-looking tick.
        Ok(Err(msg)) => {
            tracing::error!(error = %msg, "pg sync daemon read phase failed");
            TickRead::failed(msg)
        }
        Err(join_err) => {
            let msg = format!("pg sync config read panicked: {join_err}");
            tracing::error!(error = %msg, "pg sync daemon read phase failed");
            TickRead::failed(msg)
        }
    }
}

/// The blocking half of [`read_tick`]: every settings/queue/anchor read
/// one tick needs, in the order their failures must surface.
fn read_tick_config(conn: &rusqlite::Connection) -> Result<TickRead, String> {
    let store = Store::new(conn);

    // An unreadable enabled flag is NOT a deliberate OFF:
    // `.unwrap_or(false)` reported the explicit PgSyncDisabled
    // idle state for a settings-table failure, clean and
    // error-free while the backlog grew. Propagate like every
    // other settings read below (and like the HTTP lane's
    // sync_enabled read).
    let enabled = Settings::is_pg_sync_enabled(conn)
        .map_err(|e| format!("could not read pg_sync.enabled: {e}"))?;
    // A queue read that failed must NOT collapse into an empty push
    // list: `pending.is_empty()` gates the whole push phase below, so
    // a failed read would skip the push and report a clean cycle while
    // the durable backlog kept growing — indistinguishable from a
    // healthy idle terminal. Propagate so it reaches `read_error`.
    let pending = store
        .list_pending_offline_for_push_bounded(crate::daemon::DEFAULT_MAX_OUTBOX_BATCH_ITEMS)
        .map_err(|e| {
            format!("could not read the offline queue; refusing to report an empty push list: {e}")
        })?;
    // SYNC-01 parity: the durable pull anchor (since + composite
    // cursor) survives restarts and advances only after a page
    // applied — never re-derive it from the local queue's synced
    // timestamps (pulled remote items do not move those).
    //
    // An unreadable anchor must NOT default to `(None, None)`: that
    // is the SAME state an operator rewind requests, so a read
    // failure would silently force a full re-pull of the entire
    // history every cycle. Propagate it to `read_error` instead.
    let pull_state = store.get_sync_pull_state().map_err(|e| {
        format!("could not read the durable pull anchor; refusing to replay all history: {e}")
    })?;

    // Build the transport whenever PG sync is ENABLED — not only
    // when there are pending items — so a pull-only terminal (a
    // pure consumer of another terminal's rows on a shared remote
    // PG) still pulls every cycle. Previously the pull phase was
    // unreachable on push-idle cycles, which would have starved
    // relay terminals of remote updates.
    let pg_config = if enabled {
        Some(read_pg_config(conn, &pending)?)
    } else {
        None
    };

    // Disabled is the one deliberate idle state; enabled
    // with an incomplete target already returned `Err`
    // above, so it can never reach here as an idle cycle.
    let idle_reason = if enabled {
        None
    } else {
        Some(SyncIdleReason::PgSyncDisabled)
    };
    Ok(TickRead {
        pg_config,
        pending,
        pull_since: pull_state.since,
        pull_cursor: pull_state.cursor,
        idle_reason,
        read_error: None,
    })
}

/// Read the PG connection settings for an enabled tick. Every read
/// propagates: a settings-table failure is not an unset value, and
/// collapsing one into an empty/default field would present a blank
/// connection target, a guessed port, an empty credential, a TLS
/// downgrade, or a cross-tenant scope to PostgreSQL as if the operator
/// had configured it. `Ok(None)` stays the ONE legitimate absence for
/// the string fields and becomes the empty string the transport
/// expects for "not configured".
fn read_pg_config(
    conn: &rusqlite::Connection,
    pending: &[OfflineQueueItem],
) -> Result<PgTickConfig, String> {
    // These three carried `.unwrap_or_default().unwrap_or_default()`,
    // which collapses BOTH the `Result` error and the `None` into
    // `""` -- the same shape the password fix below documents: a
    // read failure is not an unset value, and an empty host/db/user
    // is presented to PostgreSQL as a blank connection target rather
    // than as the integrity failure it is. `Ok(None)` stays the ONE
    // legitimate absence and still becomes an empty string, because
    // that is what the transport expects for "not configured".
    //
    // Propagated with `?` like the two reads above, into the same
    // `read_error` channel.
    let host = Settings::get_pg_sync_host(conn)
        .map_err(|e| format!("could not read pg_sync.host: {e}"))?
        .unwrap_or_default()
        .trim()
        .to_owned();
    let port_raw = Settings::get_pg_sync_port(conn)
        .map_err(|e| format!("could not read pg_sync.port: {e}"))?;
    let port = parse_pg_port(port_raw.as_deref())?;
    let dbname = Settings::get_pg_sync_dbname(conn)
        .map_err(|e| format!("could not read pg_sync.dbname: {e}"))?
        .unwrap_or_default()
        .trim()
        .to_owned();
    let user = Settings::get_pg_sync_user(conn)
        .map_err(|e| format!("could not read pg_sync.user: {e}"))?
        .unwrap_or_default()
        .trim()
        .to_owned();
    // A decrypt failure is NOT "no password set". The typed
    // getter fails closed on a value with ciphertext shape that
    // decrypts under no derivation; collapsing that into an
    // EMPTY password presented an integrity failure to
    // PostgreSQL as a blank credential -- which a
    // trust-authenticated or passwordless role would accept,
    // syncing under an identity the operator never proved.
    // Propagated like every neighbouring read: the cycle
    // refuses by name and attempts no transport. `Ok(None)`
    // stays the one legitimate absence (no password set).
    let password = Settings::get_pg_sync_password(conn)
        .map_err(|e| format!("could not read pg_sync.password: {e}"))?
        .unwrap_or_default();
    // TLS enforcement: when pg_sync.require_tls is set, the
    // transport refuses plaintext connections (fail-closed
    // for cloud PostgreSQL). Defaults to plaintext to match
    // the historical NoTls transport.
    // Propagates for the same reason as the reads above, and with a
    // sharper consequence: `.unwrap_or(false)` turned a read FAILURE
    // into "TLS not required", i.e. it silently DOWNGRADED the
    // transport to plaintext -- the opposite of the fail-closed
    // intent this setting exists for.
    let require_tls = Settings::get_pg_sync_require_tls(conn)
        .map_err(|e| format!("could not read pg_sync.require_tls: {e}"))?;
    let tenant_id = resolve_pg_tenant(conn, pending)?;
    // C3 S5: this install's own identity, read here in the
    // existing blocking config phase (alongside the tenant
    // read above) rather than as a query on the pull path.
    // The pull then excludes rows this terminal pushed, so a
    // terminal is never handed back its own work — the
    // server-side half of the self-origin gate, which matters
    // because the daemons apply against this global database
    // while checkout wrote a per-store one.
    //
    // `None` is the UNPAIRED INSTALL: no filter, every tenant
    // row returned, exactly today's behaviour. A lookup error
    // also degrades to None here — the filter is defence in
    // depth behind the per-effect receipt, so a failed read
    // must not stop the daemon from syncing at all.
    let sync_terminal_id = Settings::get_sync_terminal_id(conn)
        .ok()
        .flatten()
        .filter(|s| !s.is_empty());

    validate_pg_target(&host, &dbname, &user)?;
    Ok(PgTickConfig {
        host,
        port,
        dbname,
        user,
        password,
        tenant_id,
        require_tls,
        sync_terminal_id,
    })
}

/// The stored `pg_sync.port`, or its literal default. The port keeps
/// its literal default, which is what an absent or cleared setting
/// already means. A PRESENT value that is not a usable port is a
/// different fact: it used to reach the transport construction as
/// `parse().unwrap_or(5432)`, silently connecting to 5432 -- possibly
/// a different PostgreSQL than the operator configured -- and
/// reporting whatever that target answered as this sync's outcome.
/// The bridge producer validates 1-65535 (trimmed) and stores trimmed,
/// so an unusable stored value is legacy/corrupt/direct-written;
/// refuse it naming the setting, like the missing-target refusal.
/// Trimming here mirrors the producer's validator, so a padded legacy
/// value still means the port it names.
fn parse_pg_port(port_raw: Option<&str>) -> Result<u16, String> {
    match port_raw.map(str::trim) {
        None | Some("") => Ok(5432),
        Some(raw) => match raw.parse::<u16>() {
            Ok(parsed) if parsed > 0 => Ok(parsed),
            _ => Err(format!(
                "pg_sync.port {raw:?} is not a usable port (1-65535); refusing to connect to a guessed target"
            )),
        },
    }
}

/// The tenant the transport scopes every query to, so a shared
/// multi-tenant database never leaks another tenant's rows to this
/// terminal. Falls back to the local queue's tenant when the license
/// setting is absent (pre-license installs).
///
/// Propagated, not defaulted: `.unwrap_or_default()` here turned a
/// read failure into "no tenant", which fell through the `or_else`
/// to the local queue's tenant and then to `"default"`. On a
/// shared multi-tenant remote that is a cross-tenant read, which
/// is exactly what the scoping passed to the transport prevents.
/// Trimmed, not just non-empty (HTTP-lane parity): a
/// whitespace-only licence tenant would scope the
/// transport and the pull guard to a blank tenant, so
/// real rows mismatch into quarantine while the anchor
/// advances. It falls through like the empty value; a
/// padded value means the tenant it names.
fn resolve_pg_tenant(
    conn: &rusqlite::Connection,
    pending: &[OfflineQueueItem],
) -> Result<String, String> {
    Ok(Settings::get(conn, "license.tenant_id")
        .map_err(|e| format!("could not read license.tenant_id: {e}"))?
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            pending
                .first()
                .map(|i| i.tenant_id.trim().to_owned())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "default".into()))
}

/// Refuse an enabled install whose connection target is incomplete.
///
/// The three target fields are trimmed by the caller, as the
/// bridge producer trims before storing: a whitespace-only
/// stored value is therefore the empty/missing field it
/// names, not a blank connection target whose connect
/// failure names no setting, and a padded legacy value
/// still means the target it names.
///
/// An ENABLED install with an incomplete target must not
/// collapse into "disabled": `None` for the config makes the tick a
/// clean idle cycle (last_error None, nothing attempted), so
/// an operator sees sync "on" while nothing ever syncs.
/// Report the missing fields instead.
fn validate_pg_target(host: &str, dbname: &str, user: &str) -> Result<(), String> {
    let mut missing = Vec::new();
    if host.is_empty() {
        missing.push("pg_sync.host");
    }
    if dbname.is_empty() {
        missing.push("pg_sync.dbname");
    }
    if user.is_empty() {
        missing.push("pg_sync.user");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "pg sync is enabled but {} is not configured; refusing to report a clean idle cycle",
            missing.join(" / ")
        ))
    }
}

/// Build the tick's transport from its config, returning it with the
/// tenant the pull is scoped to (`None` on an unpaired install).
///
/// A construction failure is NOT "sync disabled": `.ok()` used to swallow
/// it, so an enabled install with an unusable target skipped every cycle
/// and reported a clean tick (last_error None) while its backlog grew.
/// Propagate it into the cycle's error, the way the read failures do.
pub(super) fn build_pg_transport(
    pg_config: Option<&PgTickConfig>,
    sync_error: &mut Option<String>,
) -> (Option<PgTransport>, Option<String>) {
    let Some(config) = pg_config else {
        return (None, None);
    };
    // Already validated in the read phase: no parse, no guessed
    // 5432 fallback at construction time.
    let pull_tenant = Some(config.tenant_id.clone());
    match PgTransport::new_with_tls(
        &config.host,
        config.port,
        &config.dbname,
        &config.user,
        &config.password,
        &config.tenant_id,
        config.require_tls,
    ) {
        // An unpaired install carries None → the pull stays unfiltered.
        Ok(transport) => (
            Some(transport.with_terminal_id(config.sync_terminal_id.clone())),
            pull_tenant,
        ),
        Err(e) => {
            *sync_error = Some(format!("pg sync transport construction failed: {e}"));
            (None, pull_tenant)
        }
    }
}

/// Phase 3 of a tick: push pending items and apply their outcomes to
/// the local DB. Returns how many outcomes the transport reported —
/// counted even when applying them failed, exactly as the status has
/// always reported it. Failures land in `sync_error` with the same
/// precedence the inline phase had: an apply write failure keeps an
/// earlier error, while a transport failure or an apply panic
/// replaces it.
pub(super) async fn push_pg_pending(
    db: &DbConnection,
    transport: &PgTransport,
    pending: Vec<OfflineQueueItem>,
    sync_error: &mut Option<String>,
) -> usize {
    if pending.is_empty() {
        return 0;
    }
    match transport.push_items(&pending).await {
        Ok(results) => {
            let pushed = results.len();
            // Apply push results to local DB (blocking)
            let db_clone = db.clone();
            let outcome = tokio::task::spawn_blocking(move || {
                let conn = db_clone.blocking_lock();
                let store = Store::new(&conn);
                let queue = SyncQueue::new();
                apply_push_outcomes(&queue, &store, &pending, &results)
            })
            .await;

            match outcome {
                // An apply write failure is the cycle's
                // error, not a log line behind a clean
                // status (HTTP-lane parity).
                Ok(Some(msg)) => {
                    if sync_error.is_none() {
                        *sync_error = Some(msg);
                    }
                }
                Ok(None) => {}
                Err(e) => {
                    *sync_error = Some(format!("apply push phase: {e}"));
                }
            }
            pushed
        }
        Err(e) => {
            *sync_error = Some(e.to_string());
            0
        }
    }
}

/// Phase 4 of a tick: pull remote updates and apply them locally,
/// then run the tick's one summary rebuild. Returns how many items
/// the pull delivered.
///
/// SYNC-01 parity: the `since` anchor + composite `(created_at,
/// id)` cursor come from the durable `sync_pull_state` row, each
/// item applies atomically with the idempotency ledger, and the
/// anchor advances only after the page applied — so a replaying
/// remote queue can never re-apply a mutation, and a poison item
/// dead-letters instead of erroring forever. Pages loop while the
/// remote returns a next cursor (P-3 pagination). The pull runs on
/// every enabled cycle, independent of whether anything was
/// pending to push.
pub(super) async fn pull_pg_updates(
    db: &DbConnection,
    transport: &PgTransport,
    settings_sink: &SettingsChangedSink,
    pull_since: Option<String>,
    pull_cursor: Option<String>,
    pull_tenant: Option<String>,
    sync_error: &mut Option<String>,
) -> usize {
    let mut pulled = 0usize;
    // The anchor this tick CAPTURED, kept apart from the loop's
    // advancing copy: if the tick-end summary rebuild fails, the
    // durable anchor must go back to THIS pair so the next tick
    // re-pulls the movement pages and retries the rebuild.
    // Restoring the loop's advanced copy would be a no-op write
    // that strands the stale summary (harness-pinned).
    let tick_start_since = pull_since.clone();
    let tick_start_cursor = pull_cursor.clone();
    let mut pull_since = pull_since;
    let mut pull_cursor = pull_cursor;
    // O-H18: tick-scoped, not page-scoped. The ADR #6 summary rebuild
    // is an aggregate over the ENTIRE delta ledger, so running it per
    // page (as this loop used to) cost O(pages × all movements) for
    // one tick's backlog. Instead each applied page reports whether it
    // carried a `stock.movement`, this flag OR-folds those reports,
    // and the rebuild runs at most ONCE after the loop — when every
    // page of the tick has landed, exactly as correctness requires.
    //
    // Deliberately survives an error/early `break` below: the
    // movements that DID apply are still in the ledger and still
    // missing from `stock_summary`, so the rebuild after the loop runs
    // over a partial tick too — partial correctness beats none. Where
    // the loop broke on a retryable item the anchor was retained, so
    // the next tick re-pulls that page at no extra cost; where it broke
    // on a transport error the page did not apply at all, so there is
    // nothing outstanding. A FAILED rebuild is the one case that must
    // block forward progress, and it does: see after the loop, which
    // puts the anchor back.
    let mut tick_carried_movements = false;
    // SYNC-09: whether a mid-pull operator rewind was seen this tick. A rewound
    // tick never restores the in-memory anchor on a rebuild failure (that would
    // clobber the rewind) — see rebuild_failure_restore.
    let mut rewound_mid_pull = false;
    // Every cursor this tick has stood on, seeded with the
    // durable resume point: a `next_cursor` naming any of
    // them again is a cycle, not progress (engine parity,
    // see `crate::cursor_revisited`).
    let mut seen_cursors: std::collections::HashSet<String> = pull_cursor.iter().cloned().collect();
    loop {
        match transport
            .pull_updates(pull_since.as_deref(), pull_cursor.as_deref())
            .await
        {
            Ok(pull_resp) => {
                pulled += pull_resp.items.len();
                let next_cursor = pull_resp.next_cursor;
                if pull_resp.items.is_empty() {
                    // HTTP-lane parity: an empty page carrying a
                    // next_cursor can never advance the anchor
                    // (the producer only emits a cursor when a
                    // full page overflowed), so breaking clean
                    // re-pulls the same empty page every cycle —
                    // a silent pull livelock. Surface it; the
                    // anchor is retained either way.
                    if next_cursor.is_some() && sync_error.is_none() {
                        *sync_error = Some(
                            "empty pull page carried a next_cursor; refusing to report a clean cycle while the pull anchor cannot advance"
                                .into(),
                        );
                    }
                    break;
                }
                // Position check against the cursor this
                // page was fetched from: a
                // regressing-but-unseen next cursor is a
                // stall no revisit can name (engine/HTTP
                // parity, see `crate::cursor_stalled`).
                let non_advancing_cursor =
                    crate::cursor_stalled(pull_cursor.as_deref(), next_cursor.as_deref());
                // Cloned, not moved: the tick-end summary rebuild below
                // restores this value if it fails, so the loop must
                // still own the anchor after handing it to the closure.
                // The closure likewise needs its own copy of the next
                // cursor to persist it with the anchor; the outer loop
                // re-owns the original for the next pull iteration.
                let outcome = apply_pg_pull_page_blocking(
                    db,
                    pull_resp.items,
                    pull_since.clone(),
                    pull_cursor.clone(),
                    next_cursor.clone(),
                    // SYNC-APPLY-IGNORES-ITEM-TENANT-01: the tenant this page was
                    // requested for, carried into the blocking apply so the applier
                    // can refuse a row claiming another one.
                    pull_tenant.clone(),
                    settings_sink.clone(),
                )
                .await;
                match outcome {
                    Ok(Some(page)) => {
                        tick_carried_movements |= page.carried_movements;
                        rewound_mid_pull |= page.rewound;
                        if sync_error.is_none() {
                            *sync_error = page.anchor_error;
                        }
                        pull_since = Some(page.new_since);
                        pull_cursor = next_cursor;
                        if pull_cursor.is_none() {
                            break;
                        }
                        // Same forward-progress guard as the engine:
                        // a cursor this tick already stood on —
                        // the one just sent, or an earlier one in
                        // a longer A -> B -> A cycle — or any
                        // cursor at or behind the one just sent,
                        // would re-fetch applied pages for ever
                        // in one tick.
                        if crate::cursor_revisited(&mut seen_cursors, pull_cursor.as_deref())
                            || non_advancing_cursor
                        {
                            tracing::error!(
                                cursor = ?pull_cursor,
                                "pg sync daemon: server returned a non-advancing cursor — stopping the pull instead of re-fetching the same page forever"
                            );
                            // HTTP-daemon parity: stopping alone
                            // reported a clean cycle while every
                            // later tick re-pulled this page and
                            // rows beyond it never arrived. The
                            // page applied and its anchor/cursor
                            // persisted above; an earlier anchor
                            // error keeps precedence.
                            if sync_error.is_none() {
                                *sync_error = Some(
                                    "pull page returned a non-advancing cursor; refusing to report a clean cycle while the pull cannot advance"
                                        .into(),
                                );
                            }
                            break;
                        }
                    }
                    // Retryable failure — retain anchor, stop paginating.
                    Ok(None) => break,
                    Err(e) => {
                        if sync_error.is_none() {
                            *sync_error = Some(format!("apply pull phase: {e}"));
                        }
                        break;
                    }
                }
            }
            Err(SyncError::AnchorExpired { oldest_available }) => {
                recover_pg_anchor_expired(db, transport, oldest_available, sync_error).await;
                break;
            }
            Err(e) => {
                if sync_error.is_none() {
                    *sync_error = Some(format!("pull phase: {e}"));
                }
                break;
            }
        }
    }

    rebuild_after_pg_pull(
        db,
        tick_carried_movements,
        rewound_mid_pull,
        tick_start_since.as_deref(),
        tick_start_cursor.as_deref(),
        sync_error,
    )
    .await;
    pulled
}

/// Apply one pulled page and persist its anchor in a blocking task.
/// `Ok(None)` is the retryable-failure outcome: the durable anchor is
/// retained and pagination stops so the next cycle re-pulls the same
/// page. The page's ADR #6 report rides in [`PgPageOutcome`]; the
/// rebuild itself happens once, outside the pull loop (O-H18).
async fn apply_pg_pull_page_blocking(
    db: &DbConnection,
    items: Vec<OfflineQueueItem>,
    prev_since: Option<String>,
    prev_cursor: Option<String>,
    next_cursor: Option<String>,
    pull_tenant: Option<String>,
    settings_sink: SettingsChangedSink,
) -> Result<Option<PgPageOutcome>, tokio::task::JoinError> {
    let db_clone = db.clone();
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let (new_since, page_carried_movements) = apply_pulled_page(
            &store,
            &items,
            prev_since.as_deref(),
            pull_tenant.as_deref(),
            &settings_sink,
        )?;
        let (rewound, anchor_error) = persist_pg_pull_anchor(
            &store,
            &new_since,
            next_cursor.as_deref(),
            prev_since.as_deref(),
            prev_cursor.as_deref(),
        );
        Some(PgPageOutcome {
            new_since,
            carried_movements: page_carried_movements,
            rewound,
            anchor_error,
        })
    })
    .await
}

/// Persist a pulled page's anchor unless the durable anchor moved
/// while the page was in flight. Returns whether a rewind was seen
/// and the persist failure, if any.
///
/// SYNC-09: re-read the DURABLE pull state before advancing (parity
/// with the SQLite daemon). An operator rewind
/// (`requeue_remote_failure` sets since = NULL) can land while this
/// page was in flight; writing new_since blindly would clobber it and
/// the requeued item would never be re-fetched. Skip the write when
/// the durable (since, cursor) no longer matches what this tick
/// captured — full-state comparison, so a concurrent writer moving
/// the anchor can never be overwritten with our now-stale value. The
/// caller holds the same `blocking_lock()` for the read and the
/// (skipped) write, so nothing can interleave.
/// Fail-SAFE, not fail-blind: a failed re-read yields `(None, None)`,
/// which will not match the captured `(prev_since, prev_cursor)`
/// (unless both were already `None`, the first-sync case), so
/// `rewound` is true and we retain the anchor without advancing. The
/// worst case is a spurious 'rewind detected'; it can never overwrite
/// a live anchor with a stale one. Contrast the anchor READ at the
/// top of the tick, which must error.
fn persist_pg_pull_anchor(
    store: &Store<'_>,
    new_since: &str,
    next_cursor: Option<&str>,
    prev_since: Option<&str>,
    prev_cursor: Option<&str>,
) -> (bool, Option<String>) {
    let durable = store.get_sync_pull_state().unwrap_or_default();
    let rewound = anchor_moved(
        durable.since.as_deref(),
        durable.cursor.as_deref(),
        prev_since,
        prev_cursor,
    );
    let mut anchor_error = None;
    if rewound {
        tracing::warn!(
            "pg sync daemon: operator rewind detected mid-pull — retaining rewound anchor for full re-pull"
        );
        // Pagination may still continue in-memory: the
        // retained NULL anchor makes the NEXT tick a
        // full re-pull (ledger absorbs the replay).
    } else if let Err(e) = store.set_sync_pull_state(Some(new_since), next_cursor) {
        tracing::error!(
            error = %e,
            "pg sync daemon: failed to persist pull anchor"
        );
        // HTTP-lane parity (its anchor_error): a
        // failed anchor persist is the cycle's
        // error, not a log line behind a clean
        // status. The page already applied and
        // the ledger absorbs the re-pull, but the
        // durable anchor still points at the old
        // watermark, so a clean report would hide
        // a pull that can never make progress.
        anchor_error = Some(format!("persist pg pull anchor: {e}"));
    }
    (rewound, anchor_error)
}

/// Recover from an expired pull anchor through the transport's
/// snapshot: fetch it, import it, and move the durable anchor to the
/// server's oldest retained boundary (see [`recover_pg_snapshot`]).
/// Every failure lands in `sync_error` unless an earlier error already
/// claimed the cycle.
async fn recover_pg_anchor_expired(
    db: &DbConnection,
    transport: &PgTransport,
    oldest_available: Option<String>,
    sync_error: &mut Option<String>,
) {
    tracing::warn!(
        oldest_available = ?oldest_available,
        "pg sync anchor expired — fetching snapshot to recover"
    );
    match transport.fetch_snapshot().await {
        Ok(snapshot) => {
            let db_clone = db.clone();
            let anchor = oldest_available.clone();
            let recovery = tokio::task::spawn_blocking(move || {
                let conn = db_clone.blocking_lock();
                let store = Store::new(&conn);
                recover_pg_snapshot(&store, &snapshot, anchor.as_deref())
            })
            .await;
            match recovery {
                Ok(Ok(imported)) => {
                    tracing::info!(imported, "pg snapshot imported after anchor expiry");
                }
                Ok(Err(e)) => {
                    if sync_error.is_none() {
                        *sync_error = Some(format!("snapshot recovery failed: {e}"));
                    }
                }
                Err(e) => {
                    if sync_error.is_none() {
                        *sync_error = Some(format!("snapshot recovery panicked: {e}"));
                    }
                }
            }
        }
        Err(e) => {
            if sync_error.is_none() {
                *sync_error = Some(format!("snapshot recovery fetch failed: {e}"));
            }
        }
    }
}

/// O-H18 / ADR #6: the ONE rebuild for a whole pull tick.
///
/// Why after the loop and why exactly once: every page that applied has
/// already committed its ledger row and advanced its anchor, and a
/// single `rebuild_stock_summary()` is an aggregate over the whole
/// ledger — so one call after the last page is equivalent to one
/// call after each page, minus the multiplicative cost. Nothing
/// between the pages can make an earlier rebuild necessary: the
/// apply path never reads `stock_summary`, and the pull loop is the only
/// writer during the phase.
///
/// The flag is the TICK's, not the last page's: a backlog whose
/// final page carries no movement, or a tick that broke out early on
/// an error after a movement page, still rebuilds. Skipping it there
/// would advance the anchor over a stale on-hand cache — the data
/// bug, not a missed optimisation.
///
/// FAILURE: the rebuild is attempted regardless of `sync_error`.
/// Movements applied before an error are real, so the summary is
/// rebuilt from whatever reached the ledger (partial correctness
/// beats none). If the rebuild FAILS, the durable anchor is restored
/// to the value the tick captured — the pages committed ledger rows
/// and advanced the anchor inside their own transactions, so the
/// anchor is the only thing left that can force a retry. Restoring
/// it to the start of the tick (not to the last good page) is
/// deliberate: it is the coarse, always-safe choice. The re-pull
/// costs at most one tick's pages and the idempotency ledger absorbs
/// the replay, so the next tick retries both the failed page(s) and
/// the derived-state rebuild — the same contract the per-page code
/// had ("a rebuild failure retains the anchor").
async fn rebuild_after_pg_pull(
    db: &DbConnection,
    tick_carried_movements: bool,
    rewound_mid_pull: bool,
    tick_start_since: Option<&str>,
    tick_start_cursor: Option<&str>,
    sync_error: &mut Option<String>,
) {
    let (restore_since, restore_cursor) =
        rebuild_failure_restore(rewound_mid_pull, tick_start_since, tick_start_cursor);
    if tick_carried_movements
        && let Some(failure) =
            rebuild_tick_summary(db, restore_since.as_deref(), restore_cursor.as_deref()).await
    {
        if rewound_mid_pull {
            tracing::warn!(
                "pg sync daemon: stock summary rebuild failed after an operator rewind — the rewind (NULL anchor) is retained; the next tick re-pulls everything"
            );
        }
        let msg = failure.message();
        match failure {
            TickRebuild::Restored => tracing::warn!(
                since = ?restore_since,
                cursor = ?restore_cursor,
                "pg sync daemon: stock summary rebuild failed — pull anchor restored so the next tick retries the rebuild"
            ),
            TickRebuild::RestoreFailed(_) => tracing::error!(
                error = msg,
                "pg sync daemon: stock summary rebuild failed AND the anchor restore failed; the next tick's summary rebuild must still run to heal the cache"
            ),
        }
        if sync_error.is_none() {
            *sync_error = Some(msg);
        }
    }
}

/// The pending queue depth for the tick-end status. A read that fails
/// reports [`PENDING_COUNT_UNKNOWN`] rather than 0: `pg_sync_status`
/// feeds the operator's "is my backlog draining?" indicator, so
/// answering 0 for a dropped table / poisoned lock / panicked worker
/// tells a broken terminal its queue is empty. The two failure points
/// are logged distinctly (the HTTP status path does the same for its
/// four).
pub(super) async fn read_pending_count(db: &DbConnection) -> i64 {
    let db_clone = db.clone();
    match tokio::task::spawn_blocking(move || {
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
                "pg sync status: could not read the offline queue depth; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "pg sync status: the queue-depth read panicked; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
    }
}

/// The dead-letter count for the tick-end status. Same sentinel logic
/// as [`read_pending_count`]: -1 means the read failed, not that
/// there are no dead letters. A manager badge that reads -1 as 0
/// would silently hide quarantined items from the operator on every
/// tick where the read fails.
pub(super) async fn read_dead_letter_count(db: &DbConnection) -> i64 {
    let db_clone = db.clone();
    match tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        store.count_dead_lettered_remote_failures()
    })
    .await
    {
        Ok(Ok(count)) => count,
        Ok(Err(e)) => {
            tracing::warn!(
                error = %e,
                "pg sync status: could not read dead-letter count; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
        Err(e) => {
            tracing::warn!(
                error = %e,
                "pg sync status: dead-letter count read panicked; reporting unknown"
            );
            PENDING_COUNT_UNKNOWN
        }
    }
}

/// Write one tick's outcome into the daemon status and log it.
pub(super) async fn finish_tick_status(
    daemon_status: &Arc<RwLock<PgDaemonStatus>>,
    update: TickStatusUpdate,
) {
    let mut s = daemon_status.write().await;
    s.last_sync_at = Some(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true));
    s.pending_count = update.pending_count;
    s.dead_letter_count = update.dead_letter_count;
    s.last_pushed = update.pushed;
    s.last_pulled = update.pulled;
    // If the read phase panicked, surface that error in the status.
    s.last_error = update.sync_error.clone().or(update.read_error);
    // Idle and error are mutually exclusive states: a cycle that
    // failed (or was refused) never also claims it idled by choice.
    s.idle_reason = if s.last_error.is_some() {
        None
    } else {
        update.idle_reason
    };

    if update.sync_error.is_some() {
        tracing::error!(error = ?update.sync_error, "pg sync cycle failed");
    } else {
        tracing::info!(
            pushed = update.pushed,
            pulled = update.pulled,
            "pg sync cycle completed"
        );
    }
}
