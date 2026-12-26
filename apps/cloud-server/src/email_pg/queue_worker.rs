//! Queue worker for the Postgres scheduled-report email loop.
//!
//! Owns the background loop (`start_report_sender_loop_pg`), the per-tenant
//! cycle with its session-advisory-lock guard, tenant enumeration, and the
//! `sent_reports` at-most-once period claim. Scoped settings access lives in
//! `super::settings_store`; report generation in `super::analytics`.
//! Split from the monolithic `email_pg.rs` on 13-09-26; behaviour unchanged.

use std::time::Duration;

use chrono::{Datelike, SecondsFormat, Utc};
use deadpool_postgres::Pool;
use tracing::{error, info, warn};

use kasirmu_core::export::ReportScheduleConfig;
use kasirmu_core::export::email_sender::{
    LAST_SENT_KEY, resolve_now_in_timezone, should_send_scheduled_with_last_sent,
};

use crate::email::{build_email_transport, send_email_with_transport};

use super::analytics::generate_filtered_report_email_pg;
#[cfg(test)]
use super::settings_store::delivery_ledger_key_pg;
use super::settings_store::{
    get_report_schedule_pg, get_setting_scoped_pg, get_smtp_config_pg, get_store_name_pg,
    prune_stale_deliveries_pg, recipient_delivered_pg, record_recipient_delivered_pg,
    set_setting_scoped_pg,
};
// ── Background scheduled send loop (Postgres) ──────────────────────

/// Start the background task that polls every 60s and sends scheduled
/// report emails on the Postgres branch.
pub fn start_report_sender_loop_pg(pool: Pool) {
    tokio::spawn(async move {
        // Poll every 5 min instead of 60s — reports are hourly, so 60s
        // polling wastes CPU on idle loops. Saves ~0.001 core.
        info!("Report sender background loop started (Postgres, poll interval: 300s)");
        loop {
            tokio::time::sleep(Duration::from_secs(300)).await;

            if let Err(e) = try_send_scheduled_pg(&pool).await {
                error!("Report sender loop error (Postgres): {e}");
            }
        }
    });
}

/// Try to send the scheduled reports for every active tenant — the Postgres
/// mirror of `crate::email::try_send_scheduled` walked per tenant. Each
/// cycle: enumerate tenants, then for each one read its scoped settings,
/// check the schedule (cadence + timezone + dedup via the shared scheduler),
/// generate its tenant-filtered report, send, and record the send timestamp.
/// Per-tenant errors are logged and the cycle continues; only a DB-level
/// failure (e.g. enumeration) aborts the cycle.
async fn try_send_scheduled_pg(pool: &Pool) -> Result<(), String> {
    for tenant in active_tenants_pg(pool).await? {
        if let Err(e) = try_send_scheduled_for_tenant_pg(pool, &tenant).await {
            error!("Report sender error for tenant {tenant}: {e}");
        }
    }
    Ok(())
}

/// Try to send one tenant's scheduled report, serialized across instances
/// by a session advisory lock keyed on the tenant id.
///
/// `pg_try_advisory_lock` returns `false` when another instance is already
/// inside this tenant's cycle, so a second instance skips the tenant
/// entirely — two instances can never both send the same tenant's report.
/// The lock lives on its own dedicated connection for the whole cycle
/// (every helper below uses independent pooled connections, so a
/// transaction-scoped lock would not guard them).
///
/// # Lock lifecycle
///
/// The advisory lock is session-level, and the connection comes from the
/// pool. If the unlock failed or the inner cycle panicked, the lock would
/// leak onto the recycled connection, permanently blocking that tenant's
/// future sends. The guard handles this:
///
/// 1. On success → explicit `release()` unlocks the lock and returns the
///    connection to the pool normally.
/// 2. On error → `release()` still unlocks (runs after inner), then the
///    error is propagated — the lock is clean.
/// 3. On panic → `Drop` runs, which calls `AdvisoryLockGuard::take()` to
///    **detach** the connection from the pool. When the detached wrapper
///    drops, the underlying socket is closed, the session ends, and the
///    advisory lock dies with it — no leak.
pub async fn try_send_scheduled_for_tenant_pg(pool: &Pool, tenant: &str) -> Result<(), String> {
    let mut guard = AdvisoryLockGuard::acquire(pool, tenant).await?;
    if !guard.acquired {
        return Ok(());
    }
    let result = try_send_scheduled_tenant_inner_pg(pool, tenant).await;
    // `release` unlocks on success OR error — the guard's Drop only runs
    // if release is NOT called (panic or early return before this line).
    guard.release().await;
    result
}

/// RAII guard for a session-level advisory lock on a pooled connection.
/// On `Drop` (including panic unwinding), the connection is detached from
/// the pool and closed — the session ends, and the advisory lock dies
/// with it. This prevents a classic PG pooled-connection footgun: a
/// leaked lock on a recycled connection would block that tenant forever.
pub struct AdvisoryLockGuard {
    /// `None` after `release()` or `take()` — prevents double-free.
    pub conn: Option<deadpool_postgres::Client>,
    /// `false` when `pg_try_advisory_lock` returned false (lock not held).
    pub acquired: bool,
    /// Tenant identifier for the unlock query.
    tenant: String,
}

impl AdvisoryLockGuard {
    /// Acquire the advisory lock. Returns `Ok(guard)` with `acquired`
    /// set to `false` when another instance holds the lock.
    pub async fn acquire(pool: &Pool, tenant: &str) -> Result<Self, String> {
        let conn = pool.get().await.map_err(|e| e.to_string())?;
        let acquired: bool = conn
            .query_one("SELECT pg_try_advisory_lock(hashtext($1))", &[&tenant])
            .await
            .map_err(|e| format!("DB error: {e}"))?
            .get(0);
        Ok(Self {
            conn: Some(conn),
            acquired,
            tenant: tenant.to_owned(),
        })
    }

    /// Release the advisory lock. Always called on the success OR error
    /// path (after `inner`) — the guard's `Drop` is only for the panic
    /// case.
    pub async fn release(&mut self) {
        let Some(conn) = self.conn.take() else {
            return; // already released or taken
        };
        // `pg_advisory_unlock` with the same key as the lock.
        // If the unlock fails (dead connection, transient error), the
        // connection must NOT return to the pool still holding the lock.
        // Detach it instead — the session (and the lock) dies with the
        // closed socket.
        match conn
            .execute("SELECT pg_advisory_unlock(hashtext($1))", &[&self.tenant])
            .await
        {
            Ok(_) => { /* returned to pool normally — no lock held */ }
            Err(_) => {
                // Unlock failed — cannot trust the connection's lock state.
                let _ = deadpool_postgres::Client::take(conn);
            }
        }
    }
}

impl Drop for AdvisoryLockGuard {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take()
            && self.acquired
        {
            // Lock was never released — detach so the session dies
            // and the advisory lock is released with it.
            let _ = deadpool_postgres::Client::take(conn);
        }
        // Not acquired → connection holds no lock → returns to pool normally.
    }
}
/// The un-serialized per-tenant send cycle: scoped settings → due check →
/// claim the period → tenant-filtered report → send → scoped last-sent
/// stamp. The `sent_reports` claim is what makes send at-most-once: it is
/// committed BEFORE the email is sent, so a crash between a successful
/// send and the last-sent stamp (or a racing second instance) is recovered
/// by the next cycle seeing the claim and skipping.
pub async fn try_send_scheduled_tenant_inner_pg(pool: &Pool, tenant: &str) -> Result<(), String> {
    // Scope 1: Read the tenant's SMTP + schedule config (scoped keys with
    // bare-key fallback), check the schedule.
    let smtp_config = match get_smtp_config_pg(pool, tenant).await? {
        Some(c) => c,
        None => return Ok(()),
    };

    let schedule = match get_report_schedule_pg(pool, tenant).await? {
        Some(s) if s.enabled => s,
        _ => return Ok(()),
    };

    let last_sent = get_setting_scoped_pg(pool, LAST_SENT_KEY, tenant).await?;
    let should_send = should_send_scheduled_with_last_sent(&schedule, last_sent)
        .map_err(|e| format!("Schedule check failed: {e}"))?;

    if !should_send {
        return Ok(());
    }

    // Scope 2: Validate/dedupe recipients and drop those the
    // per-recipient delivery ledger already covers for this period,
    // BEFORE claiming, generating, or sending. A previous attempt may
    // have delivered some recipients and then failed definitively
    // (partial SMTP failure, or the final timestamp record), releasing
    // its claim; the claim + sent-timestamp alone cannot express that,
    // so the ledger decides who still needs the report. Validating
    // every recipient up front also means an invalid later address can
    // no longer strand earlier deliveries behind a released claim.
    let period = period_for_schedule(&schedule, resolve_now_in_timezone(&schedule.timezone));
    let recipients = parse_recipients_pg(&schedule.recipients)?;
    if recipients.is_empty() {
        warn!(tenant, "no recipients configured, skipping scheduled send");
        return Ok(());
    }
    smtp_config
        .validate()
        .map_err(|e| format!("Invalid SMTP config: {e}"))?;
    smtp_config
        .from
        .trim()
        .parse::<lettre::message::Mailbox>()
        .map_err(|e| format!("Invalid from address: {e}"))?;
    // Housekeeping only: a prune failure must not block the report.
    if let Err(e) = prune_stale_deliveries_pg(pool, tenant, &period).await {
        warn!(tenant, "failed to prune stale delivery ledger rows: {e}");
    }
    let undelivered = filter_undelivered_pg(pool, tenant, &period, recipients).await?;
    if undelivered.is_empty() {
        // Everyone already has this period's report; only the final
        // timestamp record was lost. Close the period without SMTP —
        // even if a crashed attempt's claim still stands.
        let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
        set_setting_scoped_pg(pool, LAST_SENT_KEY, &now, tenant).await?;
        info!(
            tenant,
            period, "scheduled report already delivered to all recipients; recorded sent-timestamp"
        );
        return Ok(());
    }

    // Scope 3: Claim the scheduled slot BEFORE generating or sending. If a
    // previous attempt already claimed it — a crash after a successful
    // send but before the stamp, or another instance racing — skip, so a
    // report can never be sent twice for the same period. (A definitive
    // failure releases the claim below, and the ledger filter above is
    // what makes that retry send only to the undelivered remainder.)
    let report_id = uuid::Uuid::now_v7().to_string();
    if !claim_period_pg(pool, tenant, &period, &report_id).await? {
        info!(tenant, period, "report period already claimed; skipping");
        return Ok(());
    }

    // Scope 4: Generate, send to the undelivered remainder recording
    // each delivery in the ledger immediately after its send, stamp.
    // Any failure releases the claim so the period retries next cycle;
    // a claim that survives (success, or a crash anywhere after this
    // line) is exactly what prevents duplicates.
    let result: Result<usize, String> = async {
        let store_name = get_store_name_pg(pool, tenant).await?;
        let report =
            generate_filtered_report_email_pg(pool, &schedule, &store_name, tenant).await?;
        let pool_send = pool.clone();
        let tenant_send = tenant.to_owned();
        let period_send = period.clone();
        // Build the SMTP transport once for the whole remainder and
        // reuse it per recipient; the ledger still records each
        // delivery before the next recipient is attempted.
        let transport = std::sync::Arc::new(build_email_transport(&smtp_config)?);
        let smtp_send = smtp_config.clone();
        let report_send = report.clone();
        let pool_stamp = pool.clone();
        let tenant_stamp = tenant.to_owned();
        deliver_and_close_pg(
            undelivered,
            move |mailbox: lettre::message::Mailbox| {
                let transport = std::sync::Arc::clone(&transport);
                let smtp_config = smtp_send.clone();
                let report = report_send.clone();
                async move {
                    send_email_with_transport(
                        transport.as_ref(),
                        &smtp_config,
                        &report,
                        &[mailbox.email.to_string()],
                    )
                    .await
                }
            },
            move |email: String| {
                let pool = pool_send.clone();
                let tenant = tenant_send.clone();
                let period = period_send.clone();
                async move { record_recipient_delivered_pg(&pool, &tenant, &period, &email).await }
            },
            move || {
                let pool = pool_stamp.clone();
                let tenant = tenant_stamp.clone();
                async move {
                    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
                    set_setting_scoped_pg(&pool, LAST_SENT_KEY, &now, &tenant).await
                }
            },
        )
        .await
    }
    .await;

    match result {
        Ok(sent) => {
            info!(
                "Scheduled report sent to {sent} recipients (tenant: {tenant}, cadence: {}, types: {:?}, period: {period})",
                schedule.cadence, schedule.report_types,
            );
            Ok(())
        }
        Err(e) => {
            if let Err(release_err) = release_period_pg(pool, tenant, &period).await {
                error!(tenant, period, error = %release_err, "releasing failed-report claim errored");
            }
            Err(e)
        }
    }
}

/// Validate and de-duplicate the recipient list BEFORE any send.
///
/// The old loop parsed each recipient inside the send loop: an invalid
/// later address (or a mid-loop SMTP failure) left earlier recipients
/// delivered with the claim released, so the next poll re-sent the
/// report to them. Duplicates likewise received it twice per cycle.
/// Errors name the position, never the address — recipient emails are
/// PII and these strings land in logs.
pub fn parse_recipients_pg(to: &[String]) -> Result<Vec<lettre::message::Mailbox>, String> {
    let mut seen = std::collections::HashSet::new();
    let mut mailboxes = Vec::new();
    for (idx, recipient) in to.iter().enumerate() {
        let trimmed = recipient.trim();
        if trimmed.is_empty() {
            return Err(format!("Invalid recipient #{}: empty address", idx + 1));
        }
        let mailbox: lettre::message::Mailbox = trimmed
            .parse()
            .map_err(|e| format!("Invalid recipient #{}: {e}", idx + 1))?;
        // Dedupe on the canonical address, case-insensitively, so
        // "a@x", " a@x " and "A@x" collapse to one delivery.
        if seen.insert(mailbox.email.to_string().to_ascii_lowercase()) {
            mailboxes.push(mailbox);
        }
    }
    Ok(mailboxes)
}

/// Drop recipients the delivery ledger already covers for `period`,
/// asking `lookup` per recipient.
///
/// A lookup failure is an error, never "undelivered": guessing would
/// re-send the report to people who already have it.
pub async fn filter_undelivered_with<Lookup, LookupFut>(
    recipients: Vec<lettre::message::Mailbox>,
    mut lookup: Lookup,
) -> Result<Vec<lettre::message::Mailbox>, String>
where
    Lookup: FnMut(String) -> LookupFut,
    LookupFut: std::future::Future<Output = Result<bool, String>>,
{
    let mut undelivered = Vec::new();
    for mailbox in recipients {
        let delivered = lookup(mailbox.email.to_string())
            .await
            .map_err(|e| format!("Delivery ledger lookup: {e}"))?;
        if !delivered {
            undelivered.push(mailbox);
        }
    }
    Ok(undelivered)
}

/// [`filter_undelivered_with`] against the Postgres ledger rows.
async fn filter_undelivered_pg(
    pool: &Pool,
    tenant: &str,
    period: &str,
    recipients: Vec<lettre::message::Mailbox>,
) -> Result<Vec<lettre::message::Mailbox>, String> {
    let pool = pool.clone();
    let tenant = tenant.to_owned();
    let period = period.to_owned();
    filter_undelivered_with(recipients, move |email: String| {
        let pool = pool.clone();
        let tenant = tenant.clone();
        let period = period.clone();
        async move { recipient_delivered_pg(&pool, &tenant, &period, &email).await }
    })
    .await
}

/// Send to each recipient in turn, recording every delivery before
/// the next recipient is attempted, then record the sent-timestamp.
///
/// This ordering is the dedup guarantee: record-after-send, per
/// recipient, immediately. A send failure aborts with the earlier
/// deliveries already recorded; a record failure also aborts, because
/// continuing would deliver reports the ledger cannot prove were
/// delivered. An empty remainder records only the timestamp and never
/// touches SMTP. Either way the next poll re-sends only to recipients
/// with no ledger row. (A crash between SMTP accept and the record
/// can still duplicate that one recipient on a definitive-failure
/// retry — at-least-once, documented on the ledger in
/// `super::settings_store`.)
///
/// Errors name the recipient position, never the address (PII).
/// Returns how many recipients this call sent to.
pub async fn deliver_and_close_pg<Send, SendFut, Record, RecordFut, Stamp, StampFut>(
    recipients: Vec<lettre::message::Mailbox>,
    mut send_one: Send,
    mut record_one: Record,
    mut record_timestamp: Stamp,
) -> Result<usize, String>
where
    Send: FnMut(lettre::message::Mailbox) -> SendFut,
    SendFut: std::future::Future<Output = Result<(), String>>,
    Record: FnMut(String) -> RecordFut,
    RecordFut: std::future::Future<Output = Result<(), String>>,
    Stamp: FnMut() -> StampFut,
    StampFut: std::future::Future<Output = Result<(), String>>,
{
    let mut sent = 0;
    for (idx, mailbox) in recipients.into_iter().enumerate() {
        let email = mailbox.email.to_string();
        send_one(mailbox)
            .await
            .map_err(|e| format!("SMTP send to recipient #{}: {e}", idx + 1))?;
        record_one(email)
            .await
            .map_err(|e| format!("Record delivery for recipient #{}: {e}", idx + 1))?;
        sent += 1;
        info!("Scheduled report sent to recipient #{}", idx + 1);
    }
    // Every recipient for the period is now delivered (this poll's
    // remainder plus any the ledger already held): close the period.
    // If this record fails, the next poll finds an empty remainder
    // and records it then, without re-sending to anyone.
    record_timestamp()
        .await
        .map_err(|e| format!("Record sent-timestamp: {e}"))?;
    Ok(sent)
}

/// Enumerate the tenants this loop must serve: the union of every
/// tenant-scoped table that can identify an active tenant, plus `default`
/// always (so a fresh deployment whose config lives in bare keys still
/// sends). `default` sorts first, the rest alphabetically, for
/// deterministic log output.
pub async fn active_tenants_pg(pool: &Pool) -> Result<Vec<String>, String> {
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;

    // Tenant discovery is a CROSS-tenant read: the loop must enumerate
    // every tenant before any single tenant is known. Post-RLS-cutover
    // (oz_app + FORCE RLS) a bare read sees zero rows — the email loop
    // would silently stop. Mirror the webhook pattern: if this session
    // user is a member of the dedicated BYPASSRLS discovery role, scope
    // the read to it (`SET LOCAL ROLE` auto-resets on commit so the
    // pooled connection never keeps the bypass). Pre-cutover the app
    // connects as the table owner, which is not a member and bypasses
    // RLS until FORCE — the unscoped read below is the owner's behaviour.
    let is_discovery_member: bool = tx
        .query_one(
            "SELECT EXISTS(
                SELECT 1 FROM pg_roles r
                JOIN pg_auth_members m ON m.roleid = r.oid
                WHERE r.rolname = 'oz_email_discovery'
                  AND m.member = (SELECT oid FROM pg_roles WHERE rolname = current_user)
             )",
            &[],
        )
        .await
        .map_err(|e| format!("DB error: {e}"))?
        .get(0);
    if is_discovery_member {
        tx.execute("SET LOCAL ROLE oz_email_discovery", &[])
            .await
            .map_err(|e| format!("DB error: {e}"))?;
    }

    let rows = tx
        .query(
            "SELECT tenant_id FROM tenant_plans
             UNION SELECT tenant_id FROM offline_queue
             UNION SELECT tenant_id FROM sync_terminals",
            &[],
        )
        .await
        .map_err(|e| format!("DB error: {e}"))?;
    let tenants: Vec<String> = rows.iter().map(|r| r.get::<_, String>(0)).collect();
    Ok(order_active_tenants(tenants))
}

/// Order the enumerated tenants for a cycle: empty ids dropped,
/// `default` always present and first (a fresh deployment whose config
/// lives in bare keys still sends), the rest alphabetical and deduped
/// for deterministic log output.
pub fn order_active_tenants(mut tenants: Vec<String>) -> Vec<String> {
    tenants.retain(|t| !t.is_empty());
    if !tenants.iter().any(|t| t == "default") {
        tenants.push("default".into());
    }
    tenants.sort_by(|a, b| {
        (a != "default")
            .cmp(&(b != "default"))
            .then_with(|| a.cmp(b))
    });
    tenants.dedup();
    tenants
}

// ── Send dedup (sent_reports) ─────────────────────────────────────

/// The dedup key for a scheduled slot — the calendar bucket the report
/// belongs to, derived from the cadence in the schedule's timezone so a
/// crash + retry (or a second instance) always computes the same key:
/// daily → `YYYY-MM-DD`, weekly → the Monday of the week (`YYYY-MM-DD`),
/// monthly → `YYYY-MM`.
pub fn period_for_schedule(
    schedule: &ReportScheduleConfig,
    now_tz: chrono::DateTime<chrono::FixedOffset>,
) -> String {
    match schedule.cadence.as_str() {
        "monthly" => now_tz.format("%Y-%m").to_string(),
        "weekly" => {
            // Monday-start week (same shape as the analytics weekly
            // grouping), so the claim key is stable within the week.
            let days_back = now_tz.weekday().num_days_from_monday() as i64;
            (now_tz - chrono::Duration::days(days_back))
                .format("%Y-%m-%d")
                .to_string()
        }
        _ => now_tz.format("%Y-%m-%d").to_string(),
    }
}

/// Claim the `(tenant, period)` slot before sending. Returns `true` when
/// this attempt is the first to claim it (proceed), `false` when it was
/// already claimed (skip — a crash-recovery restart or another instance
/// already sent / attempted it).
pub async fn claim_period_pg(
    pool: &Pool,
    tenant: &str,
    period: &str,
    report_id: &str,
) -> Result<bool, String> {
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .map_err(|e| e.to_string())?;
    let n = tx
        .execute(
            "INSERT INTO sent_reports (tenant_id, period, report_id)
             VALUES ($1, $2, $3)
             ON CONFLICT (tenant_id, period) DO NOTHING",
            &[&tenant, &period, &report_id],
        )
        .await
        .map_err(|e| format!("DB error: {e}"))?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(n > 0)
}

/// Release a claim because the send definitively failed, allowing the
/// period to retry on the next cycle. A send that actually succeeded but
/// whose SMTP response was lost is the unavoidable at-least-once boundary
/// of email delivery.
pub async fn release_period_pg(pool: &Pool, tenant: &str, period: &str) -> Result<(), String> {
    let mut client = pool.get().await.map_err(|e| e.to_string())?;
    let tx = client.transaction().await.map_err(|e| e.to_string())?;
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .map_err(|e| e.to_string())?;
    tx.execute(
        "DELETE FROM sent_reports WHERE tenant_id = $1 AND period = $2",
        &[&tenant, &period],
    )
    .await
    .map_err(|e| format!("DB error: {e}"))?;
    tx.commit().await.map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
#[path = "queue_worker_tests.rs"]
mod tests;
