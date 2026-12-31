//! Shared email scheduling & sending logic — used by both desktop-client
//! and cloud-server.
/*
findings: Timezone resolver is a ~20-zone fixed-offset table with no DST (europe/london ≈ UTC, documented); unknown tz falls back to UTC with a warn (COR-21 family); 2-minute send window + same-date dedup means an app closed at send time skips the day (INFO).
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
//! | `report_delivery:<period>:<sha256>` | Per-recipient delivery ledger |
//! | `smtp_config` | SMTP server parameters (JSON) |
//! | `report_schedule` | Schedule config (JSON) |

use chrono::{Datelike, NaiveTime, Timelike, Utc};
use tracing::{info, warn};

use crate::email_report::{ReportEmailBuilder, SmtpConfig};
use crate::{
    AnalyticsBundle, AnalyticsBundleSource, ExportConfig, ExportError, OffsetResolver,
    ReportScheduleConfig, SettingsStore,
};

/// Settings key for deduplication tracking.
pub const LAST_SENT_KEY: &str = "last_report_sent_at";

// ── Shared SMTP transport builder ────────────────────────────────────

/// How the SMTP transport secures the connection, decided by
/// [`smtp_tls_mode`] from the port and the `use_tls` flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmtpTlsMode {
    /// No TLS: the unauthenticated local-relay shape only.
    Plaintext,
    /// STARTTLS upgrade required before any credential or mail is
    /// sent (`use_tls` on a non-465 port, e.g. 587 submission).
    StartTls,
    /// Implicit TLS from the first byte (port 465, SMTPS).
    Implicit,
}

/// Decide the TLS mode for an SMTP config.
///
/// Port 465 is implicit TLS whatever `use_tls` says. `use_tls` on
/// any other port is STARTTLS — the documented meaning of the flag —
/// and must NOT be built with lettre `relay()`, which wraps the
/// connection in implicit TLS on whatever port it is then given:
/// a STARTTLS submission server (587) cannot answer an implicit-TLS
/// ClientHello, so every send failed at handshake. Neither flag nor
/// 465 is the plaintext local relay.
const fn smtp_tls_mode(port: u16, use_tls: bool) -> SmtpTlsMode {
    if port == 465 {
        SmtpTlsMode::Implicit
    } else if use_tls {
        SmtpTlsMode::StartTls
    } else {
        SmtpTlsMode::Plaintext
    }
}

/// Build an async SMTP transport from the configuration.
///
/// Port 465 uses implicit TLS, `use_tls` on any other port uses
/// required STARTTLS, and neither falls back to plaintext via
/// `builder_dangerous` (see [`smtp_tls_mode`]).
///
/// # Errors
///
/// Returns a human-readable error string if the host is blank or
/// carries whitespace/control characters, the port is 0, exactly one of username/password
/// is set, credentials are configured over plaintext (COR-34), the
/// relay hostname is invalid, or the TLS handshake setup fails.
pub fn build_smtp_transport(
    config: &SmtpConfig,
) -> Result<lettre::AsyncSmtpTransport<lettre::Tokio1Executor>, String> {
    use lettre::transport::smtp::authentication::Credentials;

    // Fail closed on a config that cannot possibly deliver, here at the
    // shared choke point: the cloud path validates via
    // `SmtpConfig::validate` first, but the desktop command and the
    // background scheduler reach this builder directly, and plaintext
    // `builder_dangerous` accepts a blank host, a whitespace-bearing
    // host, and port 0 without complaint — each then fails at send time
    // with an opaque connection error instead of naming the field.
    // Surrounding padding is trimmed (the copy-paste case `validate`
    // already lets through); whitespace INSIDE the host is a typo.
    let host = config.host.trim();
    if host.is_empty() {
        return Err("SMTP host must not be empty".into());
    }
    if host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err("SMTP host must not contain whitespace or control characters".into());
    }
    if config.port == 0 {
        return Err("SMTP port must be between 1 and 65535".into());
    }

    // Half a credential pair means authentication was configured and
    // half of it was lost; treating it as "no credentials" would
    // silently downgrade to unauthenticated sending (over plaintext,
    // the COR-34 shape with the guard bypassed). Both fields empty or
    // absent is the explicit unauthenticated relay and stays allowed.
    // Both halves are judged trimmed for blankness only (a padded
    // value is still a credential and is presented verbatim, spaces
    // included; a whitespace-only one is none) — the same reading
    // `smtp_password_configured` and the keep-on-blank merge give a
    // blank password, so the doors cannot disagree about whether a
    // credential exists.
    let username = config.username.as_deref().filter(|u| !u.trim().is_empty());
    let password = config.password.as_deref().filter(|p| !p.trim().is_empty());
    let creds = match (username, password) {
        (Some(u), Some(p)) => Some(Credentials::new(u.to_string(), p.to_string())),
        (None, None) => None,
        _ => {
            return Err(
                "SMTP credentials are incomplete — set both username and password, or neither"
                    .into(),
            );
        }
    };

    let tls_mode = smtp_tls_mode(config.port, config.use_tls);
    if tls_mode != SmtpTlsMode::Plaintext {
        // relay() is implicit TLS (Tls::Wrapper); starttls_relay() is
        // the required-STARTTLS upgrade. Picking relay() for a 587
        // submission config speaks TLS to a server expecting a
        // plaintext greeting first, and no mail ever leaves.
        let relay = if tls_mode == SmtpTlsMode::Implicit {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::relay(host)
        } else {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::starttls_relay(host)
        }
        .map_err(|e| format!("Failed to build TLS SMTP transport to {host}: {e}"))?;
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
        let builder = lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(host)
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
pub fn should_send_scheduled<S: SettingsStore>(
    store: &S,
    schedule: &ReportScheduleConfig,
    resolve_offset: OffsetResolver,
) -> Result<bool, S::Error> {
    let last_sent = store.get_setting(LAST_SENT_KEY)?;
    Ok(should_send_scheduled_with_last_sent(
        schedule,
        last_sent,
        resolve_offset,
    )?)
}

/// Store-free variant of [`should_send_scheduled`] — same cadence +
/// timezone + dedup logic, with the last-sent timestamp supplied by the
/// caller. Lets the cloud server's Postgres report loop reuse this logic
/// without a synchronous rusqlite `Store`.
pub fn should_send_scheduled_with_last_sent(
    schedule: &ReportScheduleConfig,
    last_sent: Option<String>,
    resolve_offset: OffsetResolver,
) -> Result<bool, ExportError> {
    should_send_scheduled_at(schedule, last_sent, Utc::now(), resolve_offset)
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
    resolve_offset: OffsetResolver,
) -> Result<bool, ExportError> {
    // Parse send time (HH:MM)
    let send_time =
        NaiveTime::parse_from_str(&schedule.send_at_time, "%H:%M").unwrap_or_else(|_| {
            // If the stored time is malformed, default to 08:00
            // SAFETY: 08:00 is a compile-time constant, always a valid NaiveTime.
            NaiveTime::from_hms_opt(8, 0, 0).unwrap()
        });

    // Resolve current time in the configured timezone.
    // Fall back to UTC if the timezone name is unknown.
    let now_tz = resolve_time_in_timezone(&schedule.timezone, now, resolve_offset);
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
pub fn record_sent_timestamp<S: SettingsStore>(store: &S) -> Result<(), S::Error> {
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    store.set_setting(LAST_SENT_KEY, &now)
}

// ── Per-recipient delivery ledger ────────────────────────────────────
//
// `last_report_sent_at` is all-or-nothing: it is recorded only after
// EVERY recipient is delivered. A partial SMTP failure (recipient 1
// accepted, recipient 2 refused) or a failure recording the timestamp
// itself therefore leaves the period looking unsent, and the next
// scheduler poll re-sends the report to recipients who already have it.
//
// The ledger closes that hole without a migration: one settings row per
// (period, recipient), written immediately after that recipient's send
// succeeds and before the next recipient is attempted. A re-poll
// filters the recipient list to those with no ledger row for the
// current period, so only the undelivered remainder is sent; when the
// remainder is empty the caller records the sent-timestamp and the
// period is closed.
//
// Ordering is record-AFTER-send, deliberately. A crash between the SMTP
// server accepting a message and the ledger write can duplicate that
// one recipient's report on the next poll — at-least-once, unavoidable
// without SMTP-level idempotency. Record-BEFORE-send would instead lose
// that recipient's report entirely on a crash, and a missing report is
// worse than one duplicate.
//
// The recipient address is PII, so the key carries its SHA-256 (of the
// trimmed, lowercased address) rather than the address itself. The
// period stays in the key in clear so stale rows can be pruned by
// prefix ([`prune_stale_deliveries`]).

/// Settings-key prefix for per-recipient delivery ledger rows.
pub const DELIVERY_KEY_PREFIX: &str = "report_delivery:";

/// The schedule period a delivery ledger row belongs to, evaluated now
/// in the schedule timezone — the same period [`should_send_scheduled`]
/// deduplicates on, so the ledger and the sent-timestamp always agree
/// about which period a send covers.
#[must_use]
pub fn delivery_period(schedule: &ReportScheduleConfig, resolve_offset: OffsetResolver) -> String {
    delivery_period_at(schedule, Utc::now(), resolve_offset)
}

/// Deterministic core of [`delivery_period`], split out for tests.
fn delivery_period_at(
    schedule: &ReportScheduleConfig,
    now: chrono::DateTime<Utc>,
    resolve_offset: OffsetResolver,
) -> String {
    schedule_period(
        schedule,
        resolve_time_in_timezone(&schedule.timezone, now, resolve_offset),
    )
}

/// Ledger key for one recipient in one period. The address is hashed,
/// never embedded: settings keys surface in exports and logs.
///
/// Public so the cloud Postgres loop builds byte-identical ledger rows
/// (tenant-scoped with its `{key}:{tenant}` suffix) instead of
/// re-implementing the hash and drifting from the desktop shape.
#[must_use]
pub fn delivery_key(period: &str, recipient: &str) -> String {
    use sha2::{Digest, Sha256};

    let normalized = recipient.trim().to_ascii_lowercase();
    let digest = Sha256::digest(normalized.as_bytes());
    format!("{DELIVERY_KEY_PREFIX}{period}:{}", hex::encode(digest))
}

/// Whether `recipient` already received the report for `period`.
///
/// # Errors
///
/// Returns the store's error if the settings lookup fails. Callers must
/// treat an error as "unknown", not "undelivered": sending on a failed
/// lookup would reintroduce the duplicate this ledger exists to stop.
pub fn recipient_delivered<S: SettingsStore>(
    store: &S,
    period: &str,
    recipient: &str,
) -> Result<bool, S::Error> {
    Ok(store
        .get_setting(&delivery_key(period, recipient))?
        .is_some())
}

/// Record that `recipient` received the report for `period`.
///
/// Call this immediately after the SMTP server accepts that
/// recipient's message, before attempting the next recipient — see the
/// ordering note above. Idempotent: recording twice writes the same
/// row.
///
/// # Errors
///
/// Returns the store's error if the settings write fails. The caller should
/// stop sending further recipients in that case: continuing would
/// deliver reports the ledger cannot prove were delivered.
pub fn record_recipient_delivered<S: SettingsStore>(
    store: &S,
    period: &str,
    recipient: &str,
) -> Result<(), S::Error> {
    let now = Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    store.set_setting(&delivery_key(period, recipient), &now)
}

/// Delete ledger rows for every period except `current_period`.
///
/// Opportunistic housekeeping, called when a poll evaluates the
/// current period: without it the ledger grows by one row per
/// recipient per period forever. Returns how many rows were deleted.
///
/// # Errors
///
/// Returns the store's error if the delete fails. Housekeeping failure
/// must not block a report send; callers log and continue.
pub fn prune_stale_deliveries<S: SettingsStore>(
    store: &S,
    current_period: &str,
) -> Result<usize, S::Error> {
    // Period strings are generated by `schedule_period` (digits, '-',
    // 'W'), so neither prefix can contain a LIKE wildcard of its own;
    // the production impl's SQL relies on that.
    store.delete_settings_with_prefix_except(
        DELIVERY_KEY_PREFIX,
        &format!("{DELIVERY_KEY_PREFIX}{current_period}:"),
    )
}

/// Filter an analytics bundle to only include the report types listed
/// in `report_types`. Unchecked types are replaced with empty vectors.
///
/// The email builder checks `is_empty()` before rendering each section,
/// so zeroing out unchecked sections is equivalent to filtering. Every
/// bundle section is cleared when unselected — including
/// `category_popularity`/`category_forecast`, which have no email
/// checkbox and are not rendered yet — so a filtered bundle never
/// carries unselected data into a future renderer or another consumer.
/// Naming either section in `report_types` keeps it, matching the
/// cloud selection vocabulary.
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
    if !has("category_popularity") {
        bundle.category_popularity.clear();
    }
    if !has("category_forecast") {
        bundle.category_forecast.clear();
    }
}

/// Load the analytics bundle for a schedule's lookback window.
///
/// This is the **database phase only** — the ten sequential aggregates in
/// `Store::export_analytics_bundle` (kasirmu-core), and nothing else. It is split out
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
/// Returns an internal error if any aggregate query fails.
pub fn load_analytics_bundle<S: AnalyticsBundleSource>(
    store: &S,
    schedule: &ReportScheduleConfig,
    store_name: &str,
) -> Result<AnalyticsBundle, S::Error> {
    let lookback_start = Utc::now()
        .checked_sub_signed(chrono::Duration::days(i64::from(schedule.lookback_days)))
        .unwrap_or_else(Utc::now)
        .format("%Y-%m-%d")
        .to_string();
    let end = Utc::now().format("%Y-%m-%d").to_string();

    Ok(store
        .export_analytics_bundle(
            ExportConfig {
                start_date: lookback_start,
                end_date: end,
                ..ExportConfig::default()
            },
            "",
            store_name,
        )
        .map_err(|e| ExportError::Internal(format!("Failed to export analytics: {e}")))?)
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
) -> crate::email_report::ReportEmail {
    filter_analytics_bundle(&mut bundle, &schedule.report_types);

    let lookback_start = Utc::now()
        .checked_sub_signed(chrono::Duration::days(i64::from(schedule.lookback_days)))
        .unwrap_or_else(Utc::now)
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
pub fn generate_filtered_report_email<S: AnalyticsBundleSource>(
    store: &S,
    schedule: &ReportScheduleConfig,
    store_name: &str,
) -> Result<crate::email_report::ReportEmail, S::Error> {
    let bundle = load_analytics_bundle(store, schedule, store_name)?;
    Ok(render_report_email(bundle, schedule, store_name))
}

/// Resolve the current date-time in the given IANA timezone name.
///
/// Falls back to UTC if the timezone name is unrecognised or parsing fails.
/// Resolve the current instant in a named IANA timezone (falling back to
/// UTC when the name is unknown).
pub fn resolve_now_in_timezone(
    tz_name: &str,
    resolve_offset: OffsetResolver,
) -> chrono::DateTime<chrono::FixedOffset> {
    resolve_time_in_timezone(tz_name, Utc::now(), resolve_offset)
}

/// Resolve a supplied instant in a named IANA timezone.
///
/// The deterministic half of [`resolve_now_in_timezone`], so the scheduler
/// tests can pin the instant they evaluate a schedule at.
fn resolve_time_in_timezone(
    tz_name: &str,
    now: chrono::DateTime<Utc>,
    resolve_offset: OffsetResolver,
) -> chrono::DateTime<chrono::FixedOffset> {
    // REPORT-SCHEDULE-ZONE-FALLBACK-01: this used to carry its own zone table,
    // so one saved string could mean +07:00 to the report bucketing query
    // (`db::reports::datetime::parse_utc_offset`, via kasirmu-core's `timezone`) and
    // +00:00 here. A +07 merchant ticking at their own midnight then computed
    // the PREVIOUS month and claimed a slot that had already shipped, silently:
    // the mismatch surfaced as a warn line, not as a refusal. Both engines now
    // resolve through the one core table (passed in as `resolve_offset`),
    // so every spelling either side accepts
    // means the same offset to both.
    if let Some(offset) = resolve_offset(tz_name) {
        now.with_timezone(&offset)
    } else {
        warn!("Unrecognised timezone '{tz_name}', falling back to UTC");
        now.into()
    }
}

#[cfg(test)]
#[path = "email_sender_tests.rs"]
mod tests;
