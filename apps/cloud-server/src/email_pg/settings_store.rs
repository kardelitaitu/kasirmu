//! Scoped `settings`-table access for the Postgres email loop.
//!
//! Raw KV get/set on the `settings` table, the `{key}:{tenant}` suffix
//! scoping with bare-key fallback, and the typed loaders the queue worker
//! uses: SMTP config (password decrypted at rest), report schedule, store
//! name. Split from `email_pg.rs` on 13-09-26; behaviour unchanged.

use chrono::{SecondsFormat, Utc};
use deadpool_postgres::Pool;

use kasirmu_core::export::email_report::{SMTP_CONFIG_SETTINGS_KEY, SmtpConfig};
use kasirmu_core::export::email_sender::{DELIVERY_KEY_PREFIX, delivery_key};
use kasirmu_core::export::{REPORT_SCHEDULE_SETTINGS_KEY, ReportScheduleConfig};
// ── Settings helpers ───────────────────────────────────────────────

/// Read a raw `settings` value (None when absent).
pub async fn get_setting_pg(pool: &Pool, key: &str) -> Result<Option<String>, String> {
    let client = pool.get().await.map_err(|e| e.to_string())?;
    let row = client
        .query_opt("SELECT value FROM settings WHERE key = $1", &[&key])
        .await
        .map_err(|e| format!("DB error: {e}"))?;
    Ok(row.map(|r| r.get(0)))
}

/// Upsert a `settings` value.
pub async fn set_setting_pg(pool: &Pool, key: &str, value: &str) -> Result<(), String> {
    let client = pool.get().await.map_err(|e| e.to_string())?;
    client
        .execute(
            "INSERT INTO settings (key, value, updated_at)
             VALUES ($1, $2, to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"'))
             ON CONFLICT (key) DO UPDATE
               SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at",
            &[&key, &value],
        )
        .await
        .map_err(|e| format!("DB error: {e}"))?;
    Ok(())
}

/// Scoped settings key — suffix form (`{base}:{tenant}`), a plain PK
/// lookup that leaves the legacy bare keys untouched.
pub fn scoped_key(base: &str, tenant: &str) -> String {
    format!("{base}:{tenant}")
}

/// Read a scoped settings value with bare-key fallback: `{key}:{tenant}`
/// first, then the legacy bare `{key}` (canonical for `default`, so
/// existing deployments keep working byte-identically).
pub async fn get_setting_scoped_pg(
    pool: &Pool,
    key: &str,
    tenant: &str,
) -> Result<Option<String>, String> {
    if let Some(v) = get_setting_pg(pool, &scoped_key(key, tenant)).await? {
        return Ok(Some(v));
    }
    get_setting_pg(pool, key).await
}

/// Upsert a scoped settings value (writes `{key}:{tenant}`).
pub async fn set_setting_scoped_pg(
    pool: &Pool,
    key: &str,
    value: &str,
    tenant: &str,
) -> Result<(), String> {
    set_setting_pg(pool, &scoped_key(key, tenant), value).await
}

/// Load the tenant's SMTP config from the settings table (scoped key with
/// bare-key fallback), decrypting the password transparently (mirrors
/// `kasirmu_core`'s `Store::get_smtp_config`).
pub async fn get_smtp_config_pg(pool: &Pool, tenant: &str) -> Result<Option<SmtpConfig>, String> {
    let raw = match get_setting_scoped_pg(pool, SMTP_CONFIG_SETTINGS_KEY, tenant).await? {
        Some(v) => v,
        None => return Ok(None),
    };
    let mut config: SmtpConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to deserialize SMTP config: {e}"))?;
    if let Some(ref pwd) = config.password
        && !pwd.is_empty()
    {
        // F-029: fails closed — legacy plaintext passes through inside
        // decrypt_smtp_at_rest, tampered ciphertext surfaces as an error.
        config.password = Some(
            kasirmu_core::crypto::decrypt_smtp_at_rest(pwd)
                .map_err(|e| format!("stored SMTP password failed authentication: {e}"))?,
        );
    }
    Ok(Some(config))
}

/// Load the tenant's report schedule configuration from the settings table
/// (scoped key with bare-key fallback).
pub async fn get_report_schedule_pg(
    pool: &Pool,
    tenant: &str,
) -> Result<Option<ReportScheduleConfig>, String> {
    let raw = match get_setting_scoped_pg(pool, REPORT_SCHEDULE_SETTINGS_KEY, tenant).await? {
        Some(v) => v,
        None => return Ok(None),
    };
    let config: ReportScheduleConfig = serde_json::from_str(&raw)
        .map_err(|e| format!("failed to deserialize report schedule: {e}"))?;
    Ok(Some(config))
}

/// Read the tenant's store name from settings (scoped key with bare-key
/// fallback), falling back to a default.
pub async fn get_store_name_pg(pool: &Pool, tenant: &str) -> Result<String, String> {
    Ok(get_setting_scoped_pg(pool, "store.name", tenant)
        .await?
        .unwrap_or_else(|| "kasir.mu Store".to_string()))
}

// ── Per-recipient delivery ledger ──────────────────────────────────
//
// Cloud mirror of the desktop ledger in
// `kasirmu_core::export::email_sender` (e34133a5f). The period claim in
// `sent_reports` plus `last_report_sent_at` are all-or-nothing: a
// partial SMTP failure (recipient 1 accepted, recipient 2 refused) or
// a failure recording the timestamp releases the claim, and the next
// poll re-sent the report to recipients who already had it. One
// settings row per (tenant, period, recipient), written immediately
// after that recipient's send succeeds, closes the hole: a re-poll
// filters to the undelivered remainder, and an empty remainder only
// records the timestamp.
//
// Record-AFTER-send, deliberately, same as desktop: a crash between
// SMTP accept and the ledger write can duplicate that one recipient
// (at-least-once, unavoidable without SMTP idempotency);
// record-before would lose the report. The surviving period claim
// still skips a crashed attempt entirely, so that window only opens
// on a definitive failure that releases the claim.
//
// Keys are the desktop key (`report_delivery:<period>:<sha256 of the
// trimmed, lowercased recipient>`, built by core's `delivery_key` so
// the shape cannot drift) with this loop's `{key}:{tenant}` suffix.
// Lookups use the exact scoped key — never the bare-key fallback,
// which would let one tenant's delivery suppress another's report.

/// Ledger settings key for one recipient of one tenant in one period.
#[must_use]
pub fn delivery_ledger_key_pg(tenant: &str, period: &str, recipient: &str) -> String {
    scoped_key(&delivery_key(period, recipient), tenant)
}

/// Whether `recipient` already received `tenant`'s report for `period`.
///
/// # Errors
///
/// Returns `Err` if the settings lookup fails. Callers must treat an
/// error as "unknown", not "undelivered": sending on a failed lookup
/// would reintroduce the duplicate this ledger exists to stop.
pub async fn recipient_delivered_pg(
    pool: &Pool,
    tenant: &str,
    period: &str,
    recipient: &str,
) -> Result<bool, String> {
    Ok(
        get_setting_pg(pool, &delivery_ledger_key_pg(tenant, period, recipient))
            .await?
            .is_some(),
    )
}

/// Record that `recipient` received `tenant`'s report for `period`.
///
/// Call immediately after the SMTP server accepts that recipient's
/// message, before attempting the next recipient. Idempotent.
///
/// # Errors
///
/// Returns `Err` if the settings write fails. The caller should stop
/// sending further recipients: continuing would deliver reports the
/// ledger cannot prove were delivered.
pub async fn record_recipient_delivered_pg(
    pool: &Pool,
    tenant: &str,
    period: &str,
    recipient: &str,
) -> Result<(), String> {
    let now = Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true);
    set_setting_pg(
        pool,
        &delivery_ledger_key_pg(tenant, period, recipient),
        &now,
    )
    .await
}

/// Escape a literal for a `LIKE ... ESCAPE '\'` pattern. Tenant ids
/// are operator-chosen and may contain `_`/`%`, which must not act as
/// wildcards against other tenants' ledger rows.
fn escape_like(literal: &str) -> String {
    let mut escaped = String::with_capacity(literal.len());
    for ch in literal.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            escaped.push('\\');
        }
        escaped.push(ch);
    }
    escaped
}

/// Delete `tenant`'s ledger rows for every period except
/// `current_period`. Opportunistic housekeeping; failure must not
/// block a report send, so callers log and continue.
///
/// # Errors
///
/// Returns `Err` if the delete fails.
pub async fn prune_stale_deliveries_pg(
    pool: &Pool,
    tenant: &str,
    current_period: &str,
) -> Result<u64, String> {
    let client = pool.get().await.map_err(|e| e.to_string())?;
    // Period strings are generated by `period_for_schedule` (digits,
    // '-'), so only the tenant suffix needs LIKE escaping.
    let tenant_suffix = escape_like(tenant);
    client
        .execute(
            "DELETE FROM settings
             WHERE key LIKE $1 ESCAPE '\\'
               AND key NOT LIKE $2 ESCAPE '\\'",
            &[
                &format!("{DELIVERY_KEY_PREFIX}%:{tenant_suffix}"),
                &format!("{DELIVERY_KEY_PREFIX}{current_period}:%:{tenant_suffix}"),
            ],
        )
        .await
        .map_err(|e| format!("DB error: {e}"))
}
