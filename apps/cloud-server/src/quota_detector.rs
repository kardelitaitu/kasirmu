//! Server-side quota effect detection for the cloud sync server (ADR #57 §2.4, Option A).
//!
//! Evaluates observed products and staff record counts directly against
//! the tenant's tier caps (`kasirmu_core::SubscriptionTier`). A tampered client
//! may bypass its local quota enforcement, but cannot alter the reality of
//! data synced to the cloud server.
//!
//! Key types:
//! - [`QuotaDimensionKind`]: the quota dimension being evaluated (Products, Staff).
//! - [`TenantQuotaViolation`]: an observed over-quota finding for a tenant.
//! - [`QuotaAlertState`]: thread-safe cooldown manager preventing duplicate alerts.
//!
//! Invariants:
//! - Non-destructive: violations flag and notify the operator; NEVER auto-terminate
//!   an account or lock out a POS till (ADR #57 §2.4 response policy).
//! - Cooldown: 7 days minimum between repeat alerts for the same tenant and condition.
//! - Fail-safe logging: unconfigured SMTP logs at WARN without recording cooldown.
//! - A read that could not run is never reported as a clean result: the tier
//!   lookup, the enumeration, the per-axis counts and the whole scan all return
//!   `Err` / `Result` rather than an empty list, a `0` count or the Free default,
//!   because those are the HEALTHY answer and a detector that has gone blind
//!   must not look like a detector that saw nothing.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use kasirmu_core::subscription::SubscriptionTier;
use rusqlite::params;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use crate::config::CloudServerConfig;
use crate::email::send_email;

/// Condition identifier for product quota alert state.
pub const CONDITION_PRODUCTS_OVER_QUOTA: &str = "products_over_quota";
/// Condition identifier for staff quota alert state.
pub const CONDITION_STAFF_OVER_QUOTA: &str = "staff_over_quota";
/// Condition identifier for locations quota alert state.
pub const CONDITION_LOCATIONS_OVER_QUOTA: &str = "locations_over_quota";

/// Default alert cooldown period: 7 days, matching the license-server integrity alert window.
pub const ALERT_COOLDOWN: Duration = Duration::from_secs(7 * 24 * 3600);

/// The quota dimension being evaluated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaDimensionKind {
    /// Product records in the catalog.
    Products,
    /// Active staff user accounts (excluding owner).
    Staff,
    /// Physical store locations.
    Locations,
}

impl QuotaDimensionKind {
    /// Machine-readable condition key used for cooldown deduplication.
    pub fn condition_key(&self) -> &'static str {
        match self {
            Self::Products => CONDITION_PRODUCTS_OVER_QUOTA,
            Self::Staff => CONDITION_STAFF_OVER_QUOTA,
            Self::Locations => CONDITION_LOCATIONS_OVER_QUOTA,
        }
    }

    /// Human-readable label for alert notifications.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Products => "products",
            Self::Staff => "staff members",
            Self::Locations => "locations",
        }
    }
}

/// An observed quota violation finding for a tenant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TenantQuotaViolation {
    /// Target tenant identifier.
    pub tenant_id: String,
    /// The tenant's resolved subscription tier.
    pub tier: SubscriptionTier,
    /// The dimension on which quota was exceeded.
    pub dimension: QuotaDimensionKind,
    /// The observed record count in the server database.
    pub observed_count: i64,
    /// The numeric maximum allowed by the tier.
    pub allowed_cap: i64,
}

/// Per-tenant map of condition key to the instant of the last recorded alert.
type TenantConditionAlerts = HashMap<Arc<str>, Instant>;

/// Alert cooldown table: tenant id mapped to its condition-key cooldown entries.
type AlertCooldownMap = HashMap<Arc<str>, TenantConditionAlerts>;

/// Thread-safe in-memory cooldown state tracker.
/// Key is `(tenant_id, condition_key)` partitioned into nested maps with `Arc<str>` keys.
#[derive(Clone, Default)]
pub struct QuotaAlertState {
    last_alerts: Arc<Mutex<AlertCooldownMap>>,
}

impl QuotaAlertState {
    /// Create a new empty alert state tracker.
    pub fn new() -> Self {
        Self {
            last_alerts: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Check whether an alert for `(tenant_id, condition)` is currently suppressed by cooldown.
    ///
    /// O-M28: Uses borrowed `&str` lookups against `Arc<str>` keys with zero heap allocations.
    pub async fn is_suppressed(&self, tenant_id: &str, condition: &str, now: Instant) -> bool {
        let guard = self.last_alerts.lock().await;
        if let Some(conditions) = guard.get(tenant_id)
            && let Some(&last) = conditions.get(condition)
        {
            return now.saturating_duration_since(last) < ALERT_COOLDOWN;
        }
        false
    }

    /// Record that an alert was sent, starting the 7-day cooldown window.
    ///
    /// O-M28: Prunes expired cooldown entries on insertion so state does not grow
    /// unbounded with tenant churn.
    pub async fn record_alert(&self, tenant_id: &str, condition: &str, now: Instant) {
        let mut guard = self.last_alerts.lock().await;
        // Prune expired cooldowns across all tenants on insert
        guard.retain(|_, conditions| {
            conditions.retain(|_, &mut last| now.saturating_duration_since(last) < ALERT_COOLDOWN);
            !conditions.is_empty()
        });
        guard
            .entry(Arc::from(tenant_id))
            .or_default()
            .insert(Arc::from(condition), now);
    }

    /// Number of active tenant entries in the cooldown map (used for tests and metrics).
    #[cfg(test)]
    pub async fn active_tenant_count(&self) -> usize {
        self.last_alerts.lock().await.len()
    }
}

// ── SQLite Queries ───────────────────────────────────────────────────

/// Resolve a tenant's subscription tier on SQLite.
///
/// Priority:
/// 1. `tenant_subscription.tier_key`
/// 2. `tenant_plans.plan`
/// 3. No row in either table -> `Ok(SubscriptionTier::Free)`.
///
/// A read that could not RUN is `Err`, not Free. The old signature returned a
/// bare `SubscriptionTier` and collapsed both `query_row` failures into the
/// Free default, so a missing `tenant_subscription` table -- or a locked
/// database -- silently resolved a **paid** tenant as Free and reported it
/// against the Free caps (200 products / 1 staff / 1 location) instead of
/// `Err`. The whole detector's rule is that a failure must never look like a
/// healthy answer; "no row" and "the read failed" were the one place it still
/// did.
pub fn resolve_tenant_tier_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<SubscriptionTier, rusqlite::Error> {
    use rusqlite::OptionalExtension as _;

    let tier_key: Option<String> = conn
        .query_row(
            "SELECT tier_key FROM tenant_subscription WHERE tenant_id = ?1",
            params![tenant_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if let Some(tier_key) = tier_key {
        return Ok(SubscriptionTier::from_db(&tier_key));
    }

    let plan: Option<String> = conn
        .query_row(
            "SELECT plan FROM tenant_plans WHERE tenant_id = ?1",
            params![tenant_id],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    if let Some(plan) = plan {
        return Ok(SubscriptionTier::from_db(&plan));
    }

    Ok(SubscriptionTier::Free)
}

/// Count products for a tenant on SQLite.
///
/// Returns `Err` when the count could not be read. The caller's predicate is
/// `count > cap`, so a failed read collapsing to `0` reports the tenant as
/// COMPLIANT -- a missing table or locked database would silence this axis for
/// the tenant entirely. The PG sibling (`count_tenant_products_pg`) already
/// propagates, so this is the SQLite half of the same rule.
pub fn count_tenant_products_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT COUNT(*) FROM products WHERE tenant_id = ?1",
        params![tenant_id],
        |row| row.get::<_, i64>(0),
    )
}

/// Count active staff users (excluding owner) for a tenant on SQLite.
///
/// Returns `Err` when the count could not be read, for the same reason as
/// [`count_tenant_products_sqlite`]: `0` is the compliant answer.
pub fn count_tenant_staff_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT COUNT(*) FROM users WHERE tenant_id = ?1 AND is_active = 1 AND role_id != ?2",
        params![tenant_id, kasirmu_core::builtin_roles::OWNER],
        |row| row.get::<_, i64>(0),
    )
}

/// Count locations for a tenant on SQLite.
///
/// Returns `Err` when the count could not be read, for the same reason as
/// [`count_tenant_products_sqlite`]. Note this is the DEVICE path in the C36
/// sense: the cloud cannot see these rows, but the shared function is still
/// the one that must not answer `0` for a failed read.
pub fn count_tenant_locations_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<i64, rusqlite::Error> {
    conn.query_row(
        "SELECT COUNT(*) FROM locations WHERE tenant_id = ?1",
        params![tenant_id],
        |row| row.get::<_, i64>(0),
    )
}

/// Check quota violations for a single tenant on SQLite.
///
/// Returns `Err` when any count could not be read. A failure here used to be
/// invisible: each `count_tenant_*` collapsed to `0`, the predicate is
/// `0 > cap`, and the result was a tenant reported COMPLIANT because a read
/// failed. The PG sibling (`check_tenant_quota_pg`) propagates the same way, so
/// the two backends now agree on what a broken read means.
pub fn check_tenant_quota_sqlite(
    conn: &rusqlite::Connection,
    tenant_id: &str,
) -> Result<Vec<TenantQuotaViolation>, rusqlite::Error> {
    let tier = resolve_tenant_tier_sqlite(conn, tenant_id)?;
    let mut violations = Vec::new();

    // Check products axis
    if let Some(cap) = tier.max_products() {
        let count = count_tenant_products_sqlite(conn, tenant_id)?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Products,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    // Check staff axis
    if let Some(cap) = tier.max_staff_users() {
        let count = count_tenant_staff_sqlite(conn, tenant_id)?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Staff,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    // Check locations axis
    if let Some(cap) = tier.max_locations() {
        let count = count_tenant_locations_sqlite(conn, tenant_id)?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Locations,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    Ok(violations)
}

/// Enumerate distinct active tenants on SQLite.
///
/// Returns an `Err` when the enumeration itself could not run. The alternative --
/// returning an empty list -- is indistinguishable from a deployment with exactly
/// one tenant and no rows anywhere, so a broken scan would silently stop flagging
/// EVERY tenant, and a quota detector that reports nothing is indistinguishable from
/// one that found nothing.
pub fn enumerate_active_tenants_sqlite(
    conn: &rusqlite::Connection,
) -> Result<Vec<String>, rusqlite::Error> {
    let mut tenants = Vec::new();
    let query = "SELECT DISTINCT tenant_id FROM tenant_plans \
                 UNION SELECT DISTINCT tenant_id FROM products \
                 UNION SELECT DISTINCT tenant_id FROM users \
                 UNION SELECT DISTINCT tenant_id FROM locations";
    let mut stmt = conn.prepare(query)?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    for row in rows {
        let tenant_id = row?;
        if !tenant_id.trim().is_empty() {
            tenants.push(tenant_id);
        }
    }
    if !tenants.iter().any(|t| t == "default") {
        tenants.push("default".to_string());
    }
    tenants.sort();
    tenants.dedup();
    Ok(tenants)
}

/// Scan all active tenants on SQLite and return all quota violations.
///
/// Returns an `Err` when the scan could not be completed. See
/// [`enumerate_active_tenants_sqlite`] for why an empty list is not an acceptable
/// answer to a failed scan.
pub fn scan_all_tenants_quota_sqlite(
    conn: &rusqlite::Connection,
) -> Result<Vec<TenantQuotaViolation>, rusqlite::Error> {
    let tenants = enumerate_active_tenants_sqlite(conn)?;
    let mut all_violations = Vec::new();
    for tenant_id in &tenants {
        all_violations.extend(check_tenant_quota_sqlite(conn, tenant_id)?);
    }
    Ok(all_violations)
}

// ── PostgreSQL Queries ───────────────────────────────────────────────

/// Resolve a tenant's subscription tier on PostgreSQL.
///
/// The PG sibling of [`resolve_tenant_tier_sqlite`], with the same rule: no
/// row in either table resolves `Free`, and a query that failed returns `Err`
/// rather than silently resolving a paid tenant as Free. The two lookups are
/// now distinct statements rather than two `if let Ok(Some(row))` arms whose
/// failure was indistinguishable from "no row".
pub async fn resolve_tenant_tier_pg(
    client: &deadpool_postgres::Client,
    tenant_id: &str,
) -> Result<SubscriptionTier, String> {
    let row = client
        .query_opt(
            "SELECT tier_key FROM tenant_subscription WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    if let Some(row) = row {
        let tier_key: String = row.get(0);
        return Ok(SubscriptionTier::from_db(&tier_key));
    }

    let row = client
        .query_opt(
            "SELECT plan FROM tenant_plans WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    if let Some(row) = row {
        let plan: String = row.get(0);
        return Ok(SubscriptionTier::from_db(&plan));
    }

    Ok(SubscriptionTier::Free)
}

/// Count products for a tenant on PostgreSQL.
pub async fn count_tenant_products_pg(
    client: &deadpool_postgres::Client,
    tenant_id: &str,
) -> Result<i64, String> {
    let row = client
        .query_one(
            "SELECT COUNT(*) FROM products WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.get::<_, i64>(0))
}

/// Count active staff users (excluding owner) for a tenant on PostgreSQL.
pub async fn count_tenant_staff_pg(
    client: &deadpool_postgres::Client,
    tenant_id: &str,
) -> Result<i64, String> {
    let row = client
        .query_one(
            "SELECT COUNT(*) FROM users WHERE tenant_id = $1 AND is_active = 1 AND role_id != $2",
            &[&tenant_id, &kasirmu_core::builtin_roles::OWNER],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.get::<_, i64>(0))
}

/// Count locations for a tenant on PostgreSQL.
///
/// PIN (C36): this axis is STRUCTURALLY INERT — it can never fire. The query
/// is retained deliberately and unchanged; the fix is owner decision D10 (give
/// the cloud a locations write path, or stop counting an axis it cannot see).
///
/// The measured facts, not a guess:
///
/// - locations has NO writer into PostgreSQL anywhere in the repo. Every
///   literal `INSERT INTO locations` is a test fixture (quota_detector_tests.rs,
///   sync_api_tests.rs, sync_store_tests.rs, kasirmu-api pg_tests.rs). The
///   production writers — `Store::create_location_profile` in
///   crates/kasirmu-core/src/db/locations.rs, reached from the desktop/tablet
///   commands — all target the DEVICE's SQLite file.
/// - locations is absent from the PG copy surface: `DEFAULT_TABLES` in
///   apps/cloud-server/src/bin/migrate_sqlite_to_pg/main.rs:72-89 carries
///   products and users but not locations.
/// - the sync pipeline cannot carry it either: the action vocabulary
///   (platform/sync/src/queue.rs:449-462) has no location action, and the sync
///   store writes only offline_queue / sync_conflicts / sync_entity_vectors.
///
/// Therefore this query returns 0 for every tenant, forever.
///
/// The consequence: `SubscriptionTier::max_locations()` is Some(1) for
/// Free/OneTime/Plus, Some(2) for Pro, Some(5) for Premium
/// (crates/kasirmu-core/src/subscription.rs:151-157), and the axis fires on
/// `count > cap`. `0 > 1` is false, so the axis CAN NEVER FIRE — and it stays
/// inert even for an operator legitimately running 40 stores, because the cloud
/// cannot see them.
///
/// What makes this a finding rather than a footnote: products and users DO
/// reach PostgreSQL — via the copier's `DEFAULT_TABLES` and via
/// crates/kasirmu-api/src/pg/users.rs:78 and pg/products.rs:698
/// two axes are live and meaningful. locations is the only counted axis with no
/// PG writer and no copy entry.
///
/// Pinned by `test_locations_axis_is_structurally_inert`.
pub async fn count_tenant_locations_pg(
    client: &deadpool_postgres::Client,
    tenant_id: &str,
) -> Result<i64, String> {
    let row = client
        .query_one(
            "SELECT COUNT(*) FROM locations WHERE tenant_id = $1",
            &[&tenant_id],
        )
        .await
        .map_err(|e| e.to_string())?;
    Ok(row.get::<_, i64>(0))
}

/// Check quota violations for a single tenant on PostgreSQL.
pub async fn check_tenant_quota_pg(
    client: &deadpool_postgres::Client,
    tenant_id: &str,
) -> Result<Vec<TenantQuotaViolation>, String> {
    let tier = resolve_tenant_tier_pg(client, tenant_id).await?;
    let mut violations = Vec::new();

    // Check products axis
    if let Some(cap) = tier.max_products() {
        let count = count_tenant_products_pg(client, tenant_id).await?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Products,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    // Check staff axis
    if let Some(cap) = tier.max_staff_users() {
        let count = count_tenant_staff_pg(client, tenant_id).await?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Staff,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    // Check locations axis
    if let Some(cap) = tier.max_locations() {
        let count = count_tenant_locations_pg(client, tenant_id).await?;
        if count > cap {
            violations.push(TenantQuotaViolation {
                tenant_id: tenant_id.to_string(),
                tier: tier.clone(),
                dimension: QuotaDimensionKind::Locations,
                observed_count: count,
                allowed_cap: cap,
            });
        }
    }

    Ok(violations)
}

/// Scan all active tenants on PostgreSQL and return all quota violations.
///
/// Returns `Err` when ANY tenant's check could not run, mirroring the SQLite
/// sibling [`scan_all_tenants_quota_sqlite`] and the module invariant. The old
/// body `warn!`-logged the failing tenant and continued, so the scan answered
/// `Ok` with only the tenants whose reads happened to succeed — a database
/// fault that blinded one tenant was indistinguishable from that tenant being
/// compliant. The tenant id is kept in the error so the operator knows WHICH
/// read broke.
pub async fn scan_all_tenants_quota_pg(
    pool: &deadpool_postgres::Pool,
) -> Result<Vec<TenantQuotaViolation>, String> {
    let tenants = crate::email_pg::active_tenants_pg(pool).await?;
    let client = pool.get().await.map_err(|e| e.to_string())?;
    let mut all_violations = Vec::new();

    for tenant_id in &tenants {
        let violations = check_tenant_quota_pg(&client, tenant_id)
            .await
            .map_err(|e| format!("quota_detector (pg): tenant {tenant_id}: {e}"))?;
        all_violations.extend(violations);
    }

    Ok(all_violations)
}

// ── Alert Rendering & Dispatch ──────────────────────────────────────

/// Render the subject and body for a quota-effect alert.
pub fn render_quota_alert(v: &TenantQuotaViolation) -> (String, String) {
    let subject = format!(
        "kasir.mu: tenant has exceeded their tier cap for {}",
        v.dimension.label()
    );
    let body = format!(
        r#"Hi,

A tenant has more {dim_label} registered in cloud sync than their subscription tier permits.

  Tenant:   {tenant_id}
  Observed: {observed_count} active
  Allowed:  {allowed_cap}
  Tier:     {tier_name}

This is a SIGNAL, not proof of wrongdoing. A local quota gate normally prevents
this, so the usual innocent explanations are:

  1. A tier change that has not fully synced to the affected terminal.
  2. A restore from a backup taken on a larger plan.
  3. A support correction that raised or lowered a limit by hand.

The one explanation that is not innocent is a modified client that skipped the
gate, which is what this signal exists to catch. Nothing about this report can
tell those apart — only a person can.

What to check:

  - Whether the tenant recently changed tier or restored a backup.
  - Whether the records appear legitimate.
  - If it looks deliberate, review the tenant from the admin dashboard.

Nothing has been locked. This system deliberately never auto-terminates an
account; a false positive must not dark a shop.

--- The kasir.mu Security Team"#,
        dim_label = v.dimension.label(),
        tenant_id = v.tenant_id,
        observed_count = v.observed_count,
        allowed_cap = v.allowed_cap,
        tier_name = v.tier.name(),
    );
    (subject, body)
}

/// Process a single violation: evaluate cooldown, send email or log.
pub async fn process_violation(
    v: &TenantQuotaViolation,
    config: &CloudServerConfig,
    state: &QuotaAlertState,
    now: Instant,
) {
    let condition = v.dimension.condition_key();
    if state.is_suppressed(&v.tenant_id, condition, now).await {
        info!(
            tenant = %v.tenant_id,
            condition = %condition,
            "quota_detector: violation within 7-day cooldown window — skipping repeat alert"
        );
        return;
    }

    warn!(
        tenant = %v.tenant_id,
        tier = %v.tier.tier_key(),
        dimension = %v.dimension.label(),
        observed = v.observed_count,
        cap = v.allowed_cap,
        "quota_detector: OVER-QUOTA SIGNAL DETECTED"
    );

    let Some(smtp_config) = config.alert_smtp_config() else {
        warn!(
            tenant = %v.tenant_id,
            "quota_detector: OZ_SMTP_HOST not configured — quota alert logged only, cooldown not stamped"
        );
        return;
    };

    let (subject, body) = render_quota_alert(v);
    let escaped_body = body
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    let report_email = kasirmu_core::export::email_report::ReportEmail {
        subject,
        text_body: body.clone(),
        html_body: format!("<pre>{escaped_body}</pre>"),
    };

    // The operator address is PII: it is the send target only and
    // must not land in logs (f43aacc9d policy) — the log lines below
    // name the single recipient by position/count.
    match send_email(
        &smtp_config,
        &report_email,
        std::slice::from_ref(&config.admin_email),
    )
    .await
    {
        Ok(()) => {
            info!(
                tenant = %v.tenant_id,
                recipient_position = 1,
                recipient_count = 1,
                condition = %condition,
                "quota_detector: alert email delivered to operator"
            );
            state.record_alert(&v.tenant_id, condition, now).await;
        }
        Err(e) => {
            error!(
                tenant = %v.tenant_id,
                recipient_position = 1,
                recipient_count = 1,
                error = %e,
                "quota_detector: failed to deliver alert email — cooldown not stamped"
            );
        }
    }
}

// ── Background Scan Cycles ──────────────────────────────────────────

/// Execute one scan cycle for SQLite.
pub async fn run_quota_scan_cycle_sqlite(
    db: &Arc<Mutex<rusqlite::Connection>>,
    config: &CloudServerConfig,
    state: &QuotaAlertState,
) {
    let db = db.clone();
    let violations = match tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        scan_all_tenants_quota_sqlite(&conn)
    })
    .await
    {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            error!(error = %e, "quota_detector (sqlite): scan cycle failed");
            return;
        }
        Err(e) => {
            error!(error = %e, "quota_detector (sqlite): scan task failed to run");
            return;
        }
    };

    let now = Instant::now();
    for v in &violations {
        process_violation(v, config, state, now).await;
    }
}

/// Execute one scan cycle for PostgreSQL.
pub async fn run_quota_scan_cycle_pg(
    pool: &deadpool_postgres::Pool,
    config: &CloudServerConfig,
    state: &QuotaAlertState,
) {
    let violations = match scan_all_tenants_quota_pg(pool).await {
        Ok(v) => v,
        Err(e) => {
            error!(error = %e, "quota_detector (pg): scan cycle failed");
            return;
        }
    };

    let now = Instant::now();
    for v in &violations {
        process_violation(v, config, state, now).await;
    }
}

/// Start the background quota detection loop on SQLite.
/// Runs every 24 hours (with an initial run shortly after boot).
pub fn start_quota_detector_loop_sqlite(
    db: Arc<Mutex<rusqlite::Connection>>,
    config: CloudServerConfig,
) {
    let state = QuotaAlertState::new();
    tokio::spawn(async move {
        info!("quota_detector (sqlite): background loop started (interval = 24h)");
        // Initial run after 15 seconds to allow migrations and initial sync to settle
        tokio::time::sleep(Duration::from_secs(15)).await;
        run_quota_scan_cycle_sqlite(&db, &config, &state).await;

        let mut interval = tokio::time::interval(Duration::from_secs(86400));
        interval.tick().await; // consume initial tick

        loop {
            interval.tick().await;
            run_quota_scan_cycle_sqlite(&db, &config, &state).await;
        }
    });
}

/// Start the background quota detection loop on PostgreSQL.
/// Runs every 24 hours (with an initial run shortly after boot).
pub fn start_quota_detector_loop_pg(pool: deadpool_postgres::Pool, config: CloudServerConfig) {
    let state = QuotaAlertState::new();
    tokio::spawn(async move {
        info!("quota_detector (pg): background loop started (interval = 24h)");
        // Initial run after 15 seconds to allow migrations and initial sync to settle
        tokio::time::sleep(Duration::from_secs(15)).await;
        run_quota_scan_cycle_pg(&pool, &config, &state).await;

        let mut interval = tokio::time::interval(Duration::from_secs(86400));
        interval.tick().await; // consume initial tick

        loop {
            interval.tick().await;
            run_quota_scan_cycle_pg(&pool, &config, &state).await;
        }
    });
}

#[cfg(test)]
#[path = "quota_detector_tests.rs"]
mod tests;
