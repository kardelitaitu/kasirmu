//! Shared email scheduling & sending logic — used by both desktop-client
//! and cloud-server.
/*
last audited (date unknown) by DSH-Agent
crate: kasirmu-core (email_sender) | status: SAFE | lint: CLEAN
findings: COR-34 FIXED (date unknown) — build_smtp_transport now refuses credentialed plaintext SMTP (fail-closed: use_tls=false + port!=465 + creds present → error instead of leaking credentials via builder_dangerous). Timezone resolver is a ~20-zone fixed-offset table with no DST (europe/london ≈ UTC, documented); unknown tz falls back to UTC with a warn (COR-21 family); 2-minute send window + same-date dedup means an app closed at send time skips the day (INFO).
next: none | perf: N/A
*/
//!
//! ## Responsibilities
//!
//! * **Cadence + timezone-aware scheduling** — `should_send_scheduled()`
//!   respects the configured cadence ("daily"/"weekly"/"monthly"),
//!   timezone, and deduplicates via a `last_report_sent_at` setting.
//! * **Report-type filtering** — `filter_analytics_bundle()` zeros out
//!   sections that aren't in the user's checked report_types list.
//! * **Shared SMTP transport** — `build_smtp_transport()` is the single
//!   implementation used by cloud-server, desktop-client commands, and
//!   the desktop background scheduler.
//! * **Send pipeline** — `generate_filtered_report_email()` loads config,
//!   checks schedule, generates + filters + sends in one call.
//!
//! ## Settings keys used
//!
//! | Key | Purpose |
//! |-----|---------|
//! | `last_report_sent_at` | ISO-8601 timestamp of last successful send |
//! | `smtp_config` | SMTP server parameters (JSON) |
//! | `report_schedule` | Schedule config (JSON) |

use chrono::{Datelike, NaiveTime, Timelike, Utc};
use tracing::{info, warn};

use super::email_report::{ReportEmailBuilder, SmtpConfig};
use super::{AnalyticsBundle, ExportConfig, ReportScheduleConfig};
use crate::db::Store;
use crate::error::CoreError;

/// Settings key for deduplication tracking.
pub const LAST_SENT_KEY: &str = "last_report_sent_at";

// ── Shared SMTP transport builder ────────────────────────────────────

/// Build an async SMTP transport from the configuration.
///
/// Uses STARTTLS via [`lettre::AsyncSmtpTransport::relay`] when
/// `use_tls` is enabled or port is 465. Falls back to plaintext
/// via `builder_dangerous` otherwise.
///
/// # Errors
///
/// Returns a human-readable error string if the relay hostname is
/// invalid or the TLS handshake setup fails.
pub fn build_smtp_transport(
    config: &SmtpConfig,
) -> Result<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>, String> {
    use lettre::transport::smtp::authentication::Credentials;

    let creds = match (&config.username, &config.password) {
        (Some(u), Some(p)) if !u.is_empty() && !p.is_empty() => {
            Some(Credentials::new(u.clone(), p.clone()))
        }
        _ => None,
    };

    if config.use_tls || config.port == 465 {
        let relay = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::relay(&config.host)
            .map_err(|e| format!("Failed to build TLS SMTP transport to {}: {e}", config.host))?;
        let relay = if let Some(c) = creds {
            relay.credentials(c)
        } else {
            relay
        };
        Ok(relay.port(config.port).build())
    } else {
        // COR-34: refuse credentialed plaintext SMTP. A plaintext transport
        // would carry the SMTP username/password across the network
        // unencrypted — a real credential leak. If the admin configured
        // credentials, they must enable TLS (use_tls) or use the implicit-TLS
        // port 465. Only unauthenticated plaintext (a local unauthenticated
        // relay) is permitted, matching lettre's `builder_dangerous` intent.
        if creds.is_some() {
            return Err(
                "plaintext SMTP cannot be used with credentials — set use_tls=true or \
                 use the implicit-TLS port 465 (COR-34)"
                    .into(),
            );
        }
        let builder =
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(&config.host)
                .port(config.port);
        Ok(builder.build())
    }
}

/// Check whether a scheduled report should be sent now.
///
/// Reads `last_report_sent_at` from settings to prevent duplicate sends
/// within the same period. Respects the configured cadence and timezone.
///
/// # Cadence logic
///
/// | Cadence | Rule |
/// |---------|------|
/// | `daily` | Send every day at `send_at_time` |
/// | `weekly` | Send on Mondays at `send_at_time` |
/// | `monthly` | Send on the 1st at `send_at_time` |
///
/// # Deduplication
///
/// After a successful send the caller should call
/// [`record_sent_timestamp`] to persist the UTC instant under
/// `last_report_sent_at`. The stamp is a UTC instant while a cadence sends
/// in a store-local calendar period, so this function converts BOTH sides
/// into the schedule timezone and compares PERIODS: the store-local day for
/// `daily`, the ISO week for `weekly`, and the store-local year-month for
/// `monthly`.
///
/// SCHED-01: comparing the raw UTC date prefix of the stamp against the
/// store-local date re-sent every report whose store-local day differed
/// from the UTC day at send time (Asia/Jakarta before 07:00,
/// America/New_York after 19:00), once per scheduler poll inside the
/// two-minute window.
pub fn should_send_scheduled(
    store: &Store<'_>,
    schedule: &ReportScheduleConfig,
) -> Result<bool, CoreError> {
    let last_sent = store.get_setting(LAST_SENT_KEY)?;
    should_send_scheduled_with_last_sent(schedule, last_sent)
}

/// Store-free variant of [`should_send_scheduled`] — same cadence +
/// timezone + dedup logic, with the last-sent timestamp supplied by the
/// caller. Lets the cloud server's Postgres report loop reuse this logic
/// without a synchronous rusqlite `Store`.
pub fn should_send_scheduled_with_last_sent(
    schedule: &ReportScheduleConfig,
    last_sent: Option<String>,
) -> Result<bool, CoreError> {
    should_send_scheduled_at(schedule, last_sent, Utc::now())
}

/// Deterministic core of [`should_send_scheduled_with_last_sent`].
///
/// `now` is the UTC instant the schedule is evaluated at. Split out so a
/// test can pin the send window and the day boundary instead of racing the
/// wall clock.
fn should_send_scheduled_at(
    schedule: &ReportScheduleConfig,
    last_sent: Option<String>,
    now: chrono::DateTime<Utc>,
) -> Result<bool, CoreError> {
    // Parse send time (HH:MM)
    let send_time =
        NaiveTime::parse_from_str(&schedule.send_at_time, "%H:%M").unwrap_or_else(|_| {
            // If the stored time is malformed, default to 08:00
            // SAFETY: 08:00 is a compile-time constant, always a valid NaiveTime.
            NaiveTime::from_hms_opt(8, 0, 0).unwrap()
        });

    // Resolve current time in the configured timezone.
    // Fall back to UTC if the timezone name is unknown.
    let now_tz = resolve_time_in_timezone(&schedule.timezone, now);
    // SAFETY: chrono guarantees hour() in 0..24 and minute() in 0..60, so
    // from_hms_opt cannot fail here.
    let current_time = NaiveTime::from_hms_opt(now_tz.hour(), now_tz.minute(), 0).unwrap();

    // Check if it's the right time of day (within a 2-minute window, since
    // the scheduler polls every 60s).
    let diff_seconds = (i64::from(current_time.num_seconds_from_midnight())
        - i64::from(send_time.num_seconds_from_midnight()))
    .abs();
    if diff_seconds > 120 {
        return Ok(false);
    }

    // Check cadence
    let weekday = now_tz.weekday();
    let day_of_month = now_tz.day();

    // Check cadence: weekly → Mondays only, monthly → 1st only
    match schedule.cadence.as_str() {
        "weekly" if weekday != chrono::Weekday::Mon => return Ok(false),
        "monthly" if day_of_month != 1 => return Ok(false),
        _ => { /* daily — send every day */ }
    }

    // Deduplication: the last-sent stamp is stored as a UTC instant
    // (`record_sent_timestamp`), while a cadence sends in a store-local
    // calendar period. Compare the two AS PERIODS in the schedule timezone.
    //
    // SCHED-01: this used to compare the raw UTC date prefix of the stamp
    // with the store-local date. For any store whose local day differs from
    // the UTC day at send time (Asia/Jakarta before 07:00, America/New_York
    // after 19:00, ...) the stamp never matched, so the same report was sent
    // again on every poll inside the two-minute window - up to three copies.
    let local_period = schedule_period(schedule, now_tz);
    let Some(last_sent) = last_sent.filter(|value| !value.is_empty()) else {
        return Ok(true);
    };
    match chrono::DateTime::parse_from_rfc3339(&last_sent) {
        Ok(last) => {
            let last_period = schedule_period(schedule, last.with_timezone(now_tz.offset()));
            if last_period == local_period {
                info!("Report already sent for period {local_period}, skipping");
                return Ok(false);
            }
        }
        Err(_) => {
            // An unreadable stamp cannot prove the period was covered.
            // Send rather than stay silent: a missing report is worse than
            // one possible duplicate caused by a corrupt settings value.
            warn!("Unparseable {LAST_SENT_KEY} value {last_sent:?}; treating the report as unsent");
        }
    }

    Ok(true)
}

/// Calendar period a cadence sends in, evaluated in the schedule timezone.
///
/// Daily reports dedup by store-local day, weekly by ISO week (the schedule
/// only fires on Mondays), monthly by store-local year-month.
fn schedule_period(
    schedule: &ReportScheduleConfig,
    at: chrono::DateTime<chrono::FixedOffset>,
) -> String {
    match schedule.cadence.as_str() {
        "weekly" => {
            let week = at.iso_week();
            format!("{}-W{:02}", week.year(), week.week())
        }
        "monthly" => at.format("%Y-%m").to_string(),
        // "daily" and any unknown cadence, which the window check above
        // already treats as daily.
        _ => at.format("%Y-%m-%d").to_string(),
    }
}

/// Record a successful send timestamp to prevent duplicate sends.
pub fn record_sent_timestamp(store: &Store<'_>) -> Result<(), CoreError> {
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    store.set_setting(LAST_SENT_KEY, &now)
}

/// Filter an analytics bundle to only include the report types listed
/// in `report_types`. Unchecked types are replaced with empty vectors.
///
/// The email builder checks `is_empty()` before rendering each section,
/// so zeroing out unchecked sections is equivalent to filtering.
pub fn filter_analytics_bundle(bundle: &mut AnalyticsBundle, report_types: &[String]) {
    let has = |key: &str| report_types.iter().any(|r| r == key);

    if !has("daily_revenue") {
        bundle.daily_revenue.clear();
    }
    if !has("weekly_revenue") {
        bundle.weekly_revenue.clear();
    }
    if !has("monthly_revenue") {
        bundle.monthly_revenue.clear();
    }
    if !has("top_products") {
        bundle.top_products.clear();
    }
    if !has("hourly_heatmap") {
        bundle.hourly_heatmap.clear();
    }
    if !has("category_breakdown") {
        bundle.category_breakdown.clear();
    }
    if !has("low_stock_alerts") {
        bundle.low_stock_alerts.clear();
        bundle.active_stock_alerts.clear();
    }
}

/// Load the analytics bundle for a schedule's lookback window.
///
/// This is the **database phase only** — the ten sequential aggregates in
/// [`Store::export_analytics_bundle`], and nothing else. It is split out
/// from [`generate_filtered_report_email`] so a caller holding a shared
/// connection mutex (O-H23: the scheduled email report) can release the
/// lock before rendering, instead of holding it across HTML and text
/// generation as well as the queries.
///
/// Filtering by `schedule.report_types` is deliberately NOT applied here:
/// it only clears sections the builder would skip anyway, so it saves no
/// query and belongs with the render.
///
/// # Errors
///
/// Returns [`CoreError::Internal`] if any aggregate query fails.
pub fn load_analytics_bundle(
    store: &Store<'_>,
    schedule: &ReportScheduleConfig,
    store_name: &str,
) -> Result<AnalyticsBundle, CoreError> {
    let lookback_start = Utc::now()
        .checked_sub_signed(chrono::Duration::days(i64::from(schedule.lookback_days)))
        .unwrap_or(Utc::now())
        .format("%Y-%m-%d")
        .to_string();
    let end = Utc::now().format("%Y-%m-%d").to_string();

    store
        .export_analytics_bundle(
            ExportConfig {
                start_date: lookback_start,
                end_date: end,
                ..ExportConfig::default()
            },
            "",
            store_name,
        )
        .map_err(|e| CoreError::Internal(format!("Failed to export analytics: {e}")))
}

/// Filter and render an already-loaded bundle into a report email.
///
/// **Pure**: touches no database, so a caller may invoke it after
/// releasing whatever lock guarded [`load_analytics_bundle`].
///
/// The date label is recomputed from the schedule rather than carried on
/// the bundle; it is display text, not data, and recomputing it keeps this
/// function's signature free of the load phase's temporary values.
#[must_use]
pub fn render_report_email(
    mut bundle: AnalyticsBundle,
    schedule: &ReportScheduleConfig,
    store_name: &str,
) -> super::email_report::ReportEmail {
    filter_analytics_bundle(&mut bundle, &schedule.report_types);

    let lookback_start = Utc::now()
        .checked_sub_signed(chrono::Duration::days(i64::from(schedule.lookback_days)))
        .unwrap_or(Utc::now())
        .format("%Y-%m-%d")
        .to_string();
    let end = Utc::now().format("%Y-%m-%d").to_string();
    let date_label = format!("{lookback_start} to {end}");

    ReportEmailBuilder::build(&bundle, store_name, &date_label)
}

/// Generate a filtered report email for the scheduled period.
///
/// Loads the schedule's lookback window, exports analytics, filters by
/// report_types, and builds the email.
///
/// Kept as the one-call convenience path for callers that already own
/// their database exclusively. A caller sharing one connection with live
/// UI commands (the scheduled sender) should instead call
/// [`load_analytics_bundle`], drop its lock, then [`render_report_email`]
/// — see O-H23.
pub fn generate_filtered_report_email(
    store: &Store<'_>,
    schedule: &ReportScheduleConfig,
    store_name: &str,
) -> Result<super::email_report::ReportEmail, CoreError> {
    let bundle = load_analytics_bundle(store, schedule, store_name)?;
    Ok(render_report_email(bundle, schedule, store_name))
}

/// Resolve the current date-time in the given IANA timezone name.
///
/// Falls back to UTC if the timezone name is unrecognised or parsing fails.
/// Resolve the current instant in a named IANA timezone (falling back to
/// UTC when the name is unknown).
pub fn resolve_now_in_timezone(tz_name: &str) -> chrono::DateTime<chrono::FixedOffset> {
    resolve_time_in_timezone(tz_name, Utc::now())
}

/// Resolve a supplied instant in a named IANA timezone.
///
/// The deterministic half of [`resolve_now_in_timezone`], so the scheduler
/// tests can pin the instant they evaluate a schedule at.
fn resolve_time_in_timezone(
    tz_name: &str,
    now: chrono::DateTime<Utc>,
) -> chrono::DateTime<chrono::FixedOffset> {
    // Try well-known timezone abbreviations and IANA names.
    // For a full implementation, use the `chrono-tz` crate.
    // This function handles the most common cases.
    match tz_name.to_lowercase().as_str() {
        "utc" | "gmt" | "" => now.into(),
        // Common fixed offsets
        s if s.starts_with("utc+")
            || s.starts_with("utc-")
            || s.starts_with("gmt+")
            || s.starts_with("gmt-") =>
        {
            let offset_str = &s[3..];
            if let Ok(hours) = offset_str.parse::<i32>()
                && let Some(offset) = chrono::FixedOffset::east_opt(hours * 3600)
            {
                return now.with_timezone(&offset);
            }
            now.into()
        }
        // Common IANA timezones
        "asia/jakarta" | "asia/pontianak" => {
            // SAFETY: +07:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(7 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "asia/makassar" | "asia/singapore" | "asia/kuala_lumpur" | "asia/manila"
        | "asia/brunei" => {
            // SAFETY: +08:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "asia/tokyo" | "asia/seoul" => {
            // SAFETY: +09:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(9 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "asia/shanghai" | "asia/taipei" | "asia/hong_kong" => {
            // SAFETY: +08:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(8 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "australia/sydney" => {
            // SAFETY: +10:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(10 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "europe/london" | "europe/lisbon" => {
            // GMT/BST handled approximately as UTC (DST not tracked without chrono-tz)
            now.into()
        }
        "europe/berlin" | "europe/paris" | "europe/rome" | "europe/madrid" | "europe/amsterdam" => {
            // SAFETY: +01:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(3600).unwrap();
            now.with_timezone(&offset)
        }
        "europe/moscow" => {
            // SAFETY: +03:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(3 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "america/new_york" | "america/toronto" => {
            // SAFETY: -05:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(-5 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "america/chicago" => {
            // SAFETY: -06:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(-6 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "america/denver" => {
            // SAFETY: -07:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(-7 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        "america/los_angeles" | "america/vancouver" => {
            // SAFETY: -08:00 fixed offset is a compile-time constant within chrono's ±23:59:59 offset range.
            let offset = chrono::FixedOffset::east_opt(-8 * 3600).unwrap();
            now.with_timezone(&offset)
        }
        _ => {
            warn!("Unrecognised timezone '{tz_name}', falling back to UTC");
            now.into()
        }
    }
}

#[cfg(test)]
#[path = "email_sender_tests.rs"]
mod tests;
