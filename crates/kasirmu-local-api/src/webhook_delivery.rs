//! Delivery engine for local outbound webhooks (ADR-89 D4/D7).
//!
//! The daemon (desktop shell, next slice) calls [`drain_stores`]
//! on a poll tick with an immediate first drain on boot; this
//! module is everything below that seam. One drain of one store:
//!
//! 1. **Fan-out** materialises `webhook_deliveries` rows for
//!    captured events × registry endpoints bound to the store.
//!    Idempotent on the `(endpoint_id, event_id)` unique index; an
//!    endpoint's watermark is its creation time, so materialisation
//!    never backfills history (reconciliation is the cursor feed,
//!    D6). Events captured inside a recorded disabled interval
//!    (`webhook_disabled_intervals`, written by the registry seam
//!    every disable passes through) are materialised `cancelled`
//!    whenever fan-out next runs — disable, capture and re-enable
//!    inside one poll window backfill nothing — while events
//!    captured while active, fanned out or not, park as `pending`
//!    and resume inside their age window (D4).
//! 2. **Reclaim + age**: stale `delivering` leases return to
//!    `pending` (the attempt was counted at claim, so a
//!    killed-mid-send redelivers with the same event id), rows past
//!    the 7-day age cap dead-letter without another send, and rows
//!    whose endpoint was deleted cancel outright — deletion
//!    reaches in-flight work because no queued row carries the
//!    URL or secret (D4).
//! 3. **Claim** due rows oldest-first, at most one in flight per
//!    endpoint, bounded globally, leased. Attempts count at claim.
//! 4. **Send** concurrently with no database lock held across the
//!    network; the secret is decrypted at send time, so disable,
//!    delete and rotate reach retries already queued.
//! 5. **Record** each outcome immediately after its send: 2xx
//!    delivered, `410` disables the endpoint (audited), `429`/`503`
//!    honour `Retry-After` capped at 1 h, everything else retries
//!    on the D7 backoff (1 m, 5 m, 15 m, 1 h, then 6-hourly, with
//!    deterministic per-delivery jitter) until the age cap
//!    dead-letters it for manual [`requeue_delivery`].
//!
//! Licence lapse is the `paused` config seam (D9): fan-out still
//! materialises, nothing claims or sends, and delivery resumes
//! inside the age window on re-upgrade. Capture never pauses.

use std::collections::HashSet;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension};

use super::sender::{SendOutcome, SendRequest, Sender};
use crate::webhook_destination::{DestinationClass, validate_destination_shape};
use crate::webhook_doors::{ACTION_WEBHOOK_DISABLE, WebhookEndpointDto, write_webhook_audit};
use crate::webhooks::{self, WebhookEndpoint, WebhookError};

/// Age cap: a delivery dead-letters when its window (event
/// occurrence, or requeue time) is older than this (D7).
pub const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 3600);

/// `Retry-After` honoured up to this cap (D7).
pub const RETRY_AFTER_CAP: Duration = Duration::from_secs(3600);

/// Terminal rows (delivered, dead-lettered, cancelled) and their
/// then-unreferenced events prune after this retention. The
/// dead-letter arm is also the requeue window: inside it a dead
/// letter and its event are kept for manual requeue (D3/D7).
pub const TERMINAL_RETENTION: Duration = Duration::from_secs(30 * 24 * 3600);

/// Drain knobs the shell supplies per tick.
#[derive(Debug, Clone)]
pub struct DrainConfig {
    /// The desktop's own listener ports (loopback refusal, D5).
    pub own_ports: Vec<u16>,
    /// Global in-flight bound across endpoints.
    pub max_concurrent: usize,
    /// Claim lease; a send still running past it is reclaimable.
    pub lease: Duration,
    /// Licence-lapse pause (D9): materialise, never send.
    pub paused: bool,
}

impl Default for DrainConfig {
    fn default() -> Self {
        Self {
            own_ports: vec![3099],
            max_concurrent: 4,
            lease: Duration::from_secs(60),
            paused: false,
        }
    }
}

/// What one drain did, for the daemon log and tests.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct DrainReport {
    /// Delivery rows materialised by fan-out.
    pub materialised: usize,
    /// Rows claimed for an attempt.
    pub claimed: usize,
    /// Attempts answered 2xx.
    pub delivered: usize,
    /// Attempts that failed and remain retryable.
    pub failed: usize,
    /// Rows dead-lettered (age cap or `410`).
    pub dead_lettered: usize,
    /// Rows cancelled (endpoint deleted, or fanned out disabled).
    pub cancelled: usize,
}

/// Why a drain/ping/requeue could not run at all. Per-delivery
/// failures are outcomes, not errors.
#[derive(Debug)]
pub enum DeliveryError {
    /// Store/global database failure.
    Database(rusqlite::Error),
    /// Registry read failure (corrupt row fails closed).
    Registry(WebhookError),
    /// Endpoint unknown or bound to another store (no oracle).
    NotFound,
    /// Caller argument refused (e.g. pinging a disabled endpoint).
    Invalid(&'static str),
}

impl fmt::Display for DeliveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(e) => write!(f, "webhook delivery database error: {e}"),
            Self::Registry(e) => write!(f, "{e}"),
            Self::NotFound => write!(f, "webhook endpoint not found"),
            Self::Invalid(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for DeliveryError {}

impl From<rusqlite::Error> for DeliveryError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e)
    }
}

impl From<WebhookError> for DeliveryError {
    fn from(e: WebhookError) -> Self {
        match e {
            WebhookError::NotFound => Self::NotFound,
            other => Self::Registry(other),
        }
    }
}

fn fmt_ts(ts: DateTime<Utc>) -> String {
    ts.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// Format a scheduling deadline at the stored millisecond
/// precision, rounding up: plain `fmt_ts` truncates, so a
/// sub-millisecond `now + backoff` would be stored up to 1 ms
/// before the deadline it names and a retry could come due
/// before its backoff floor. Deadlines never round down.
fn fmt_deadline(ts: DateTime<Utc>) -> String {
    let sub_ms = ts.timestamp_subsec_nanos() % 1_000_000;
    if sub_ms == 0 {
        fmt_ts(ts)
    } else {
        fmt_ts(ts + chrono::Duration::nanoseconds(i64::from(1_000_000 - sub_ms)))
    }
}

fn parse_ts(raw: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Backoff after `attempts` failed attempts (D7): 1 m, 5 m, 15 m,
/// 1 h, then every 6 h, plus deterministic jitter of up to +10%
/// derived from the delivery id and attempt count, so endpoints
/// recovering together do not thunder and tests are exact.
#[must_use]
pub fn backoff_after(attempts: i64, delivery_id: &str) -> Duration {
    let base = match attempts {
        ..=1 => 60,
        2 => 300,
        3 => 900,
        4 => 3600,
        _ => 21600,
    };
    // FNV-1a over (delivery_id, attempts): stable across processes.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in delivery_id.bytes().chain(attempts.to_le_bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let jitter = hash % (base / 10 + 1);
    Duration::from_secs(base + jitter)
}

struct EventRow {
    id: String,
    event_type: String,
    endpoint_id: Option<String>,
    occurred_at: String,
}

struct Claimed {
    delivery_id: String,
    endpoint: WebhookEndpoint,
    event_id: String,
    event_type: String,
    body: String,
    attempts: i64,
    /// The lease stamped at claim time. Together with
    /// `attempts` this is the claim identity `record_outcome`
    /// compare-and-sets on: status alone cannot tell a stale
    /// worker's claim from a reclaimed-and-re-claimed row,
    /// which is `delivering` again under a new owner.
    lease_until: Option<String>,
    window_started_at: String,
}

/// Fan-out: materialise delivery rows for every endpoint bound to
/// `store_id`. Returns (materialised, cancelled-as-disabled).
fn fan_out(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    now: DateTime<Utc>,
) -> Result<(usize, usize), DeliveryError> {
    let endpoints = webhooks::list_on(global, store_id)?;
    if endpoints.is_empty() {
        return Ok((0, 0));
    }
    // Disabled windows per endpoint (D4): classification is by
    // the event's occurred_at, so the tick that first sees an
    // event need not be the tick that was current when it was
    // captured.
    let mut intervals: std::collections::HashMap<String, Vec<(String, Option<String>)>> =
        std::collections::HashMap::new();
    for interval in webhooks::disabled_intervals_on(global, store_id)? {
        intervals
            .entry(interval.endpoint_id)
            .or_default()
            .push((interval.from, interval.until));
    }
    // The store file is per-store by construction, so its events
    // are this store's events. Capture stamps them with the sale
    // row's store_id or, sale rows carrying none, the store
    // database's own primary location — which is the baseline
    // 'default' row (name/timezone copied onto it, id kept), not
    // the global location id the endpoint binds. Accept that
    // store-local stamp for the drained store or money events
    // silently never fan out while ping (stamped with the bound
    // id) works. An event stamped with a different real store id
    // stays foreign and is excluded.
    let mut stmt = store.prepare(
        "SELECT id, type, endpoint_id, occurred_at, body FROM webhook_events \
         WHERE store_id = ?1 OR store_id = 'default' \
         ORDER BY occurred_at ASC, id ASC",
    )?;
    let events: Vec<EventRow> = stmt
        .query_map([store_id], |row| {
            Ok(EventRow {
                id: row.get(0)?,
                event_type: row.get(1)?,
                endpoint_id: row.get(2)?,
                occurred_at: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    drop(stmt);
    let mut materialised = 0usize;
    let mut cancelled = 0usize;
    for endpoint in &endpoints {
        for event in &events {
            if event.occurred_at < endpoint.created_at {
                continue; // creation watermark: never backfill (D6)
            }
            let targeted = event.endpoint_id.as_deref() == Some(endpoint.id.as_str());
            if event.endpoint_id.is_some() && !targeted {
                continue; // ping for another endpoint
            }
            if !targeted && !endpoint.event_types.contains(&event.event_type) {
                continue;
            }
            let windows = intervals.get(&endpoint.id);
            let in_disabled_window = windows.is_some_and(|windows| {
                windows.iter().any(|(from, until)| {
                    event.occurred_at >= *from
                        && until
                            .as_ref()
                            .is_none_or(|until| event.occurred_at < *until)
                })
            });
            // Parked, not cancelled: captured while active and
            // the endpoint has since disabled (an open window
            // exists, and this event predates it or it would be
            // in the window). A disabled endpoint with no open
            // window was parked before the ledger existed; its
            // unrecorded window keeps the old fail-closed shape.
            let has_open_window =
                windows.is_some_and(|windows| windows.iter().any(|(_, until)| until.is_none()));
            let status = if in_disabled_window || (!endpoint.active && !has_open_window) {
                "cancelled"
            } else {
                "pending"
            };
            let inserted = store.execute(
                "INSERT INTO webhook_deliveries \
                 (id, endpoint_id, event_id, status, attempts, next_attempt_at, \
                  lease_until, last_error, window_started_at, delivered_at) \
                 VALUES (?1, ?2, ?3, ?4, 0, ?5, NULL, NULL, ?6, NULL) \
                 ON CONFLICT(endpoint_id, event_id) DO NOTHING",
                rusqlite::params![
                    uuid::Uuid::new_v4().to_string(),
                    endpoint.id,
                    event.id,
                    status,
                    fmt_ts(now),
                    event.occurred_at,
                ],
            )?;
            if inserted > 0 {
                materialised += 1;
                if status == "cancelled" {
                    cancelled += 1;
                }
            }
        }
    }
    Ok((materialised, cancelled))
}

/// Age-cap, reclaim and deleted-endpoint sweep before claiming.
/// Returns (dead_lettered, cancelled).
fn sweep(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    now: DateTime<Utc>,
) -> Result<(usize, usize), DeliveryError> {
    let endpoints = webhooks::list_on(global, store_id)?;
    let live: HashSet<&str> = endpoints.iter().map(|e| e.id.as_str()).collect();
    let mut stmt = store.prepare(
        "SELECT id, endpoint_id, status, lease_until, window_started_at \
         FROM webhook_deliveries WHERE status IN ('pending', 'delivering')",
    )?;
    let rows: Vec<(String, String, String, Option<String>, String)> = stmt
        .query_map([], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    drop(stmt);
    let mut dead = 0usize;
    let mut cancelled = 0usize;
    for (id, endpoint_id, status, lease_until, window) in rows {
        if !live.contains(endpoint_id.as_str()) {
            cancelled += store.execute(
                "UPDATE webhook_deliveries SET status='cancelled', lease_until=NULL, \
                 updated_at=?2 WHERE id=?1 AND status IN ('pending', 'delivering')",
                rusqlite::params![id, fmt_ts(now)],
            )?;
            continue;
        }
        // A window that cannot prove age -- unparseable, or
        // parseable but in the future -- would exempt the row from
        // the age cap forever (a failing endpoint retries 6-hourly
        // indefinitely, never dead-lettering). Restamp it to `now`
        // instead of dead-lettering on suspicion: the row keeps a
        // full window to deliver in, and the cap can fire after it.
        // The old value is in the WHERE so a concurrent writer's
        // fresher window is never clobbered.
        let parsed_window = parse_ts(&window);
        if parsed_window.is_none_or(|w| w > now) {
            store.execute(
                "UPDATE webhook_deliveries SET window_started_at=?2, updated_at=?2 \
                 WHERE id=?1 AND status IN ('pending', 'delivering') \
                   AND window_started_at=?3",
                rusqlite::params![id, fmt_ts(now), window],
            )?;
        }
        let aged = parsed_window.is_some_and(|w| {
            now.signed_duration_since(w) > chrono::Duration::from_std(MAX_AGE).unwrap_or_default()
        });
        if aged {
            let changed = store.execute(
                "UPDATE webhook_deliveries SET status='dead_letter', lease_until=NULL, \
                 last_error='age_cap', updated_at=?2 WHERE id=?1 \
                 AND status IN ('pending', 'delivering')",
                rusqlite::params![id, fmt_ts(now)],
            )?;
            if changed > 0 {
                bump_dead_letter(global, store_id, &endpoint_id, now)?;
            }
            dead += changed;
            continue;
        }
        if status == "delivering"
            && lease_until
                .as_deref()
                .and_then(parse_ts)
                .is_none_or(|lease| lease <= now)
        {
            // Stale claim: the attempt was counted at claim time;
            // redeliver with the same event id (at-least-once, D6).
            store.execute(
                "UPDATE webhook_deliveries SET status='pending', lease_until=NULL, \
                 next_attempt_at=?2, updated_at=?2 WHERE id=?1 AND status='delivering'",
                rusqlite::params![id, fmt_ts(now)],
            )?;
        }
    }
    Ok((dead, cancelled))
}

fn bump_dead_letter(
    global: &Connection,
    store_id: &str,
    endpoint_id: &str,
    now: DateTime<Utc>,
) -> Result<(), DeliveryError> {
    global.execute(
        "UPDATE webhook_endpoints_local \
         SET consecutive_dead_letters = consecutive_dead_letters + 1, \
             last_failure_at = ?3, updated_at = ?3 \
         WHERE id = ?1 AND store_id = ?2",
        rusqlite::params![endpoint_id, store_id, fmt_ts(now)],
    )?;
    Ok(())
}

/// Claim due rows: oldest-due first, one per endpoint, endpoints
/// with an unexpired in-flight claim excluded, global bound.
fn claim(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
    only_delivery: Option<&str>,
) -> Result<Vec<Claimed>, DeliveryError> {
    let endpoints = webhooks::list_on(global, store_id)?;
    let active: std::collections::HashMap<&str, &WebhookEndpoint> = endpoints
        .iter()
        .filter(|e| e.active)
        .map(|e| (e.id.as_str(), e))
        .collect();
    let mut busy: HashSet<String> = HashSet::new();
    {
        let mut stmt = store.prepare(
            "SELECT endpoint_id, lease_until FROM webhook_deliveries \
             WHERE status = 'delivering'",
        )?;
        let rows: Vec<(String, Option<String>)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        for (endpoint_id, lease) in rows {
            if lease.as_deref().and_then(parse_ts).is_some_and(|l| l > now) {
                busy.insert(endpoint_id);
            }
        }
    }
    let mut stmt = store.prepare(
        "SELECT d.id, d.endpoint_id, d.event_id, d.attempts, d.window_started_at, \
                e.type, e.body \
         FROM webhook_deliveries d JOIN webhook_events e ON e.id = d.event_id \
         WHERE d.status = 'pending' AND d.next_attempt_at <= ?1 \
         ORDER BY d.next_attempt_at ASC, e.occurred_at ASC, d.id ASC",
    )?;
    let candidates: Vec<(String, String, String, i64, String, String, String)> = stmt
        .query_map([fmt_ts(now)], |row| {
            Ok((
                row.get(0)?,
                row.get(1)?,
                row.get(2)?,
                row.get(3)?,
                row.get(4)?,
                row.get(5)?,
                row.get(6)?,
            ))
        })?
        .collect::<Result<_, _>>()?;
    drop(stmt);
    let mut claimed = Vec::new();
    for (delivery_id, endpoint_id, event_id, attempts, window, event_type, body) in candidates {
        if claimed.len() >= cfg.max_concurrent.max(1) {
            break;
        }
        if only_delivery.is_some_and(|only| delivery_id != only) {
            continue;
        }
        let Some(endpoint) = active.get(endpoint_id.as_str()) else {
            continue; // disabled/deleted: parked or swept, never sent
        };
        if busy.contains(&endpoint_id) {
            continue; // serial per endpoint
        }
        let lease_until = now + chrono::Duration::from_std(cfg.lease).unwrap_or_default();
        let lease_until = fmt_deadline(lease_until);
        let changed = store.execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=attempts+1, \
             lease_until=?2, updated_at=?3 WHERE id=?1 AND status='pending'",
            rusqlite::params![delivery_id, lease_until, fmt_ts(now)],
        )?;
        if changed == 0 {
            continue;
        }
        busy.insert(endpoint_id.clone());
        claimed.push(Claimed {
            delivery_id,
            endpoint: (*endpoint).clone(),
            event_id,
            event_type,
            body,
            attempts: attempts + 1,
            lease_until: Some(lease_until),
            window_started_at: window,
        });
    }
    Ok(claimed)
}

/// Record one attempt outcome. Returns (delivered, failed, dead).
fn record_outcome(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    claimed: &Claimed,
    outcome: &SendOutcome,
    now: DateTime<Utc>,
) -> Result<(usize, usize, usize), DeliveryError> {
    let endpoint_id = &claimed.endpoint.id;
    match outcome {
        SendOutcome::Delivered { .. } => {
            // CAS on the claim identity (attempts + lease): a
            // row another worker already finished (lease
            // reclaimed and redelivered), cancelled in flight,
            // or reclaimed and re-claimed under a new owner
            // keeps that verdict; this stale outcome must not
            // resurrect or overwrite it.
            let changed = store.execute(
                "UPDATE webhook_deliveries SET status='delivered', lease_until=NULL, \
                 last_error=NULL, delivered_at=?2, updated_at=?2 \
                 WHERE id=?1 AND status='delivering' \
                   AND attempts=?3 AND lease_until IS ?4",
                rusqlite::params![
                    claimed.delivery_id,
                    fmt_ts(now),
                    claimed.attempts,
                    claimed.lease_until
                ],
            )?;
            if changed == 0 {
                return Ok((0, 0, 0));
            }
            global.execute(
                "UPDATE webhook_endpoints_local SET last_success_at=?3, \
                 consecutive_dead_letters=0, updated_at=?3 \
                 WHERE id=?1 AND store_id=?2",
                rusqlite::params![endpoint_id, store_id, fmt_ts(now)],
            )?;
            Ok((1, 0, 0))
        }
        SendOutcome::HttpFailure { status: 410, .. } => {
            // The receiver has said the subscription is over (D7):
            // dead-letter this row, disable the endpoint, audit.
            let changed = store.execute(
                "UPDATE webhook_deliveries SET status='dead_letter', lease_until=NULL, \
                 last_error='http_410', updated_at=?2 \
                 WHERE id=?1 AND status='delivering' \
                   AND attempts=?3 AND lease_until IS ?4",
                rusqlite::params![
                    claimed.delivery_id,
                    fmt_ts(now),
                    claimed.attempts,
                    claimed.lease_until
                ],
            )?;
            if changed == 0 {
                return Ok((0, 0, 0));
            }
            bump_dead_letter(global, store_id, endpoint_id, now)?;
            if let Ok(endpoint) =
                webhooks::set_active_on(global, store_id, endpoint_id, false, Some("http_410"), now)
            {
                let dto = WebhookEndpointDto::from(endpoint);
                // Best-effort: stopping a gone endpoint must not wait
                // on a broken audit home (D8 disable discipline).
                let _ = write_webhook_audit(store, "system", ACTION_WEBHOOK_DISABLE, &dto);
            }
            Ok((0, 0, 1))
        }
        failure => {
            let code = failure.error_code().unwrap_or_else(|| "failed".to_string());
            let aged = parse_ts(&claimed.window_started_at).is_some_and(|w| {
                now.signed_duration_since(w)
                    > chrono::Duration::from_std(MAX_AGE).unwrap_or_default()
            });
            if aged {
                let changed = store.execute(
                    "UPDATE webhook_deliveries SET status='dead_letter', lease_until=NULL, \
                     last_error=?2, updated_at=?3 \
                     WHERE id=?1 AND status='delivering' \
                       AND attempts=?4 AND lease_until IS ?5",
                    rusqlite::params![
                        claimed.delivery_id,
                        code,
                        fmt_ts(now),
                        claimed.attempts,
                        claimed.lease_until
                    ],
                )?;
                if changed == 0 {
                    return Ok((0, 0, 0));
                }
                bump_dead_letter(global, store_id, endpoint_id, now)?;
                return Ok((0, 0, 1));
            }
            let mut delay = backoff_after(claimed.attempts, &claimed.delivery_id);
            if let SendOutcome::HttpFailure {
                status,
                retry_after: Some(hint),
            } = failure
                && (*status == 429 || *status == 503)
            {
                delay = delay.max((*hint).min(RETRY_AFTER_CAP));
            }
            let next = now + chrono::Duration::from_std(delay).unwrap_or_default();
            let changed = store.execute(
                "UPDATE webhook_deliveries SET status='pending', lease_until=NULL, \
                 last_error=?2, next_attempt_at=?3, updated_at=?4 \
                 WHERE id=?1 AND status='delivering' \
                   AND attempts=?5 AND lease_until IS ?6",
                rusqlite::params![
                    claimed.delivery_id,
                    code,
                    fmt_deadline(next),
                    fmt_ts(now),
                    claimed.attempts,
                    claimed.lease_until
                ],
            )?;
            if changed == 0 {
                return Ok((0, 0, 0));
            }
            global.execute(
                "UPDATE webhook_endpoints_local SET last_failure_at=?3, updated_at=?3 \
                 WHERE id=?1 AND store_id=?2",
                rusqlite::params![endpoint_id, store_id, fmt_ts(now)],
            )?;
            Ok((0, 1, 0))
        }
    }
}

fn prune(store: &Connection, now: DateTime<Utc>) -> Result<(), DeliveryError> {
    let cutoff = fmt_ts(now - chrono::Duration::from_std(TERMINAL_RETENTION).unwrap_or_default());
    // Terminal rows prune past the retention: delivered by its
    // delivery time, dead-lettered/cancelled by the transition
    // that parked them there (updated_at, stamped by every
    // dead-letter and cancel write; a requeue moves the row back
    // to pending, out of this delete entirely). Pending and
    // delivering rows never prune — a parked delivery resumes
    // inside its age window however long the endpoint was off,
    // and the sweep, not the prune, dead-letters it past 7 days.
    store.execute(
        "DELETE FROM webhook_deliveries \
         WHERE (status='delivered' AND delivered_at < ?1) \
            OR (status IN ('dead_letter', 'cancelled') AND updated_at < ?1)",
        [&cutoff],
    )?;
    // Events prune only when nothing references them: a pending
    // delivery, or a dead letter still inside its requeue window
    // (not yet past the retention above), keeps its event however
    // old the event itself is (D3).
    store.execute(
        "DELETE FROM webhook_events WHERE occurred_at < ?1 \
         AND id NOT IN (SELECT event_id FROM webhook_deliveries)",
        [&cutoff],
    )?;
    Ok(())
}

/// Send claimed rows concurrently; no DB lock is held across the
/// network (claims and outcomes are separate short writes).
#[allow(clippy::too_many_arguments)] // internal: both DBs + sender + cfg + claim set
async fn send_claimed<S: Sender + 'static>(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    claimed: Vec<Claimed>,
    now: DateTime<Utc>,
    report: &mut DrainReport,
) -> Result<Vec<(String, SendOutcome)>, DeliveryError> {
    let mut join = tokio::task::JoinSet::new();
    let mut outcomes: Vec<(String, SendOutcome)> = Vec::new();
    let mut by_id: std::collections::HashMap<String, Claimed> = std::collections::HashMap::new();
    for row in claimed {
        let secret = match webhooks::decrypt_secret_on(global, store_id, &row.endpoint.id) {
            Ok(secret) => secret,
            Err(_) => {
                // Tampered/unopenable secret: retryable refusal, a
                // rotation can heal it; never a fallback secret.
                let outcome = SendOutcome::Refused {
                    code: "secret_open_failed",
                };
                let (d, f, dead) = record_outcome(global, store, store_id, &row, &outcome, now)?;
                report.delivered += d;
                report.failed += f;
                report.dead_lettered += dead;
                outcomes.push((row.delivery_id.clone(), outcome));
                continue;
            }
        };
        let class = DestinationClass::parse(&row.endpoint.destination_class)
            .unwrap_or(DestinationClass::PublicHttps);
        let req = SendRequest {
            url: row.endpoint.url.clone(),
            class,
            own_ports: cfg.own_ports.clone(),
            event_type: row.event_type.clone(),
            event_id: row.event_id.clone(),
            delivery_id: row.delivery_id.clone(),
            store_id: row.endpoint.store_id.clone(),
            body: row.body.clone().into_bytes(),
            secret,
            now,
        };
        let sender = Arc::clone(sender);
        let delivery_id = row.delivery_id.clone();
        by_id.insert(row.delivery_id.clone(), row);
        join.spawn(async move {
            let outcome = sender.send(req).await;
            (delivery_id, outcome)
        });
    }
    while let Some(joined) = join.join_next().await {
        let (delivery_id, outcome) = match joined {
            Ok(pair) => pair,
            Err(_) => continue, // panicked send: lease reclaim retries it
        };
        if let Some(row) = by_id.remove(&delivery_id) {
            let (d, f, dead) = record_outcome(global, store, store_id, &row, &outcome, now)?;
            report.delivered += d;
            report.failed += f;
            report.dead_lettered += dead;
        }
        outcomes.push((delivery_id, outcome));
    }
    Ok(outcomes)
}

/// One drain tick for one store. See the module docs for the
/// five phases. `now` is injected so age/backoff/lease behaviour
/// is clock-tested without sleeping.
pub async fn drain_store<S: Sender + 'static>(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
) -> Result<DrainReport, DeliveryError> {
    let mut report = DrainReport::default();
    let (materialised, cancelled) = fan_out(global, store, store_id, now)?;
    report.materialised = materialised;
    report.cancelled += cancelled;
    let (dead, cancelled) = sweep(global, store, store_id, now)?;
    report.dead_lettered += dead;
    report.cancelled += cancelled;
    prune(store, now)?;
    if cfg.paused {
        return Ok(report);
    }
    let claimed = claim(global, store, store_id, cfg, now, None)?;
    report.claimed = claimed.len();
    send_claimed(
        global,
        store,
        store_id,
        sender,
        cfg,
        claimed,
        now,
        &mut report,
    )
    .await?;
    Ok(report)
}

/// Drain every registered store DB; a poisoned or unopenable store
/// errors its own entry and never blocks the others (D7).
pub async fn drain_stores<S: Sender + 'static>(
    global: &Connection,
    stores: Vec<(String, Connection)>,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
) -> Vec<(String, Result<DrainReport, DeliveryError>)> {
    let mut out = Vec::with_capacity(stores.len());
    for (store_id, store) in &stores {
        let result = drain_store(global, store, store_id, sender, cfg, now).await;
        out.push((store_id.clone(), result));
    }
    out
}

/// Manual requeue of a dead letter (D7): attempts reset, fresh
/// 7-day window from `now`, due immediately. `false` when the row
/// is unknown or not dead-lettered. Auditing the act is the door
/// layer's job (next slice).
pub fn requeue_delivery(
    store: &Connection,
    delivery_id: &str,
    now: DateTime<Utc>,
) -> Result<bool, DeliveryError> {
    let changed = store.execute(
        "UPDATE webhook_deliveries SET status='pending', attempts=0, \
         next_attempt_at=?2, window_started_at=?2, lease_until=NULL, \
         last_error=NULL, updated_at=?2 \
         WHERE id=?1 AND status='dead_letter'",
        rusqlite::params![delivery_id, fmt_ts(now)],
    )?;
    Ok(changed > 0)
}

/// Cancel every pending/parked delivery for an endpoint (D4
/// delete reach). The registry delete door gains the store-DB
/// handle in the daemon/UI slice; until then the drain sweep
/// cancels rows whose endpoint has vanished.
pub fn cancel_endpoint_deliveries(
    store: &Connection,
    endpoint_id: &str,
    now: DateTime<Utc>,
) -> Result<usize, DeliveryError> {
    let changed = store.execute(
        "UPDATE webhook_deliveries SET status='cancelled', lease_until=NULL, \
         updated_at=?2 WHERE endpoint_id=?1 AND status IN ('pending', 'delivering')",
        rusqlite::params![endpoint_id, fmt_ts(now)],
    )?;
    Ok(changed)
}

/// Result of a real ping delivery through the engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PingOutcome {
    /// The receiver answered 2xx.
    pub delivered: bool,
    /// Stable reason: `delivered`, an error code, `paused`, or
    /// `endpoint_busy`.
    pub reason: String,
    /// The ping event id.
    pub event_id: String,
    /// The delivery row, when one was materialised.
    pub delivery_id: Option<String>,
}

/// Create a `ping` event for one endpoint and deliver it through
/// the same claim/send/record path as money events (D2/D7),
/// replacing the validation-only ping at the service layer. The
/// IPC door gains the store handle in the daemon/UI slice.
pub async fn ping_endpoint<S: Sender + 'static>(
    global: &Connection,
    store: &Connection,
    store_id: &str,
    endpoint_id: &str,
    sender: &Arc<S>,
    cfg: &DrainConfig,
    now: DateTime<Utc>,
) -> Result<PingOutcome, DeliveryError> {
    let endpoint =
        webhooks::get_on(global, store_id, endpoint_id)?.ok_or(DeliveryError::NotFound)?;
    if !endpoint.active {
        return Err(DeliveryError::Invalid(
            "webhook endpoint is disabled; enable it before pinging",
        ));
    }
    let class = DestinationClass::parse(&endpoint.destination_class).ok_or(
        DeliveryError::Invalid("stored destination class is corrupt"),
    )?;
    validate_destination_shape(&endpoint.url, class, &cfg.own_ports)
        .map_err(|e| DeliveryError::Registry(WebhookError::InvalidDestination(e)))?;
    let event_id = format!("evt_{}", uuid::Uuid::now_v7());
    let body = serde_json::json!({
        "id": event_id,
        "type": "ping",
        "occurred_at": fmt_ts(now),
        "store_id": store_id,
        "entity_id": endpoint_id,
        "data": { "endpoint_id": endpoint_id },
    })
    .to_string();
    store.execute(
        "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
         VALUES (?1, 'ping', ?2, ?2, ?3, ?4, ?5)",
        rusqlite::params![event_id, endpoint_id, store_id, fmt_ts(now), body],
    )?;
    fan_out(global, store, store_id, now)?;
    let delivery_id: Option<String> = store
        .query_row(
            "SELECT id FROM webhook_deliveries WHERE event_id = ?1 AND endpoint_id = ?2",
            rusqlite::params![event_id, endpoint_id],
            |row| row.get(0),
        )
        .optional()?;
    if cfg.paused {
        return Ok(PingOutcome {
            delivered: false,
            reason: "paused".to_string(),
            event_id,
            delivery_id,
        });
    }
    let Some(delivery_id) = delivery_id else {
        return Ok(PingOutcome {
            delivered: false,
            reason: "not_materialised".to_string(),
            event_id,
            delivery_id: None,
        });
    };
    let claimed = claim(global, store, store_id, cfg, now, Some(&delivery_id))?;
    if claimed.is_empty() {
        return Ok(PingOutcome {
            delivered: false,
            reason: "endpoint_busy".to_string(),
            event_id,
            delivery_id: Some(delivery_id),
        });
    }
    let mut report = DrainReport::default();
    let outcomes = send_claimed(
        global,
        store,
        store_id,
        sender,
        cfg,
        claimed,
        now,
        &mut report,
    )
    .await?;
    let outcome = outcomes
        .into_iter()
        .next()
        .map(|(_, o)| o)
        .unwrap_or(SendOutcome::Transport { code: "no_attempt" });
    Ok(PingOutcome {
        delivered: matches!(outcome, SendOutcome::Delivered { .. }),
        reason: outcome
            .error_code()
            .unwrap_or_else(|| "delivered".to_string()),
        event_id,
        delivery_id: Some(delivery_id),
    })
}

#[cfg(test)]
#[path = "webhook_delivery_tests.rs"]
mod tests;
