//! Business-date resolution in a location's IANA timezone.
//!
//! ADR #48 (Decision 3) defines `as_of` for tax and exchange-rate lookups as
//! a business date (YYYY-MM-DD) resolved in the *location's* IANA zone, not a raw
//! UTC instant. Indonesia launches on three IANA zones - Asia/Jakarta (+07, WIB),
//! Asia/Makassar (+08, WITA) and Asia/Jayapura (+09, WIT) - that have never
//! observed DST, so a fixed-offset lookup is correct and needs no `chrono-tz`
//! dependency. An unknown or empty zone name falls back to UTC, matching the
//! existing `resolve_now_in_timezone` precedent in `export::email_sender`.

use chrono::{DateTime, FixedOffset, Utc};

/// The `locations.timezone` values [`offset_for_zone`] actually maps: its
/// match arms other than the `_` fallback. A name outside this list resolves
/// to UTC *through that fallback arm*, so a caller that must tell "this is
/// UTC" from "this could not be resolved" asks here instead of comparing
/// offsets.
///
/// Kept in step with the arms of [`offset_for_zone`] — the two state the same
/// decision, twice, because that function's body is contract-frozen.
const KNOWN_ZONES: &[&str] = &[
    "utc",
    "gmt",
    "asia/jakarta",
    "asia/pontianak",
    "asia/bangkok",
    "asia/ho_chi_minh",
    "asia/makassar",
    "asia/singapore",
    "asia/kuala_lumpur",
    "asia/manila",
    "asia/brunei",
    "asia/shanghai",
    "asia/taipei",
    "asia/hong_kong",
    "asia/tokyo",
    "asia/seoul",
    "asia/jayapura",
    "asia/kolkata",
    "australia/sydney",
    "australia/auckland",
    "europe/london",
    "europe/lisbon",
    "europe/berlin",
    "europe/paris",
    "europe/rome",
    "europe/madrid",
    "europe/amsterdam",
    "europe/moscow",
    "america/new_york",
    "america/toronto",
    "america/chicago",
    "america/denver",
    "america/los_angeles",
    "america/vancouver",
];

/// Whether `tz_name` is a value [`offset_for_zone`] resolves rather than
/// falls back on. Case-insensitive, compared exactly as [`offset_for_zone`]
/// compares it; an unrecognised *or empty* name is `false`.
pub fn is_known_zone(tz_name: &str) -> bool {
    KNOWN_ZONES.contains(&tz_name.to_ascii_lowercase().as_str())
}

/// Resolve the fixed UTC offset for a stored IANA zone name.
///
/// Returns UTC for the empty string, `utc`/`gmt`, or any unrecognised name.
/// Indonesia's three launch zones carry stable offsets (no DST), so a constant
/// lookup is sufficient; future zones extend this match.
pub fn offset_for_zone(tz_name: &str) -> FixedOffset {
    match tz_name.to_ascii_lowercase().as_str() {
        // London/Lisbon sit in this arm rather than a second `east_opt(0)`
        // arm of their own (`match_same_arms`): they resolve at their
        // STANDARD offset under the DST approximation below, and that
        // standard offset is 00:00 — the same value, reached deliberately,
        // not the unknown-zone fallback at the bottom of the match.
        "" | "utc" | "gmt" | "europe/london" | "europe/lisbon" => {
            // SAFETY: 00:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(0).unwrap()
        }
        "asia/jakarta" | "asia/pontianak" | "asia/bangkok" | "asia/ho_chi_minh" => {
            // SAFETY: +07:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(7 * 3600).unwrap()
        }
        "asia/makassar" | "asia/singapore" | "asia/kuala_lumpur" | "asia/manila"
        | "asia/brunei" | "asia/shanghai" | "asia/taipei" | "asia/hong_kong" => {
            // SAFETY: +08:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(8 * 3600).unwrap()
        }
        "asia/jayapura" | "asia/tokyo" | "asia/seoul" => {
            // SAFETY: +09:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(9 * 3600).unwrap()
        }
        "asia/kolkata" => {
            // SAFETY: +05:30 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(5 * 3600 + 30 * 60).unwrap()
        }
        // DST zones below are resolved at their STANDARD offset (or their
        // permanent summer offset where the zone is DST-permanent), the same
        // approximation the scheduler used before it shared this table. A
        // DST-correct resolution needs `chrono-tz` (an owner decision, see
        // `REPORT-SCHEDULE-ZONE-FALLBACK-01`).
        "australia/sydney" => {
            // SAFETY: +10:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(10 * 3600).unwrap()
        }
        "australia/auckland" => {
            // SAFETY: +12:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(12 * 3600).unwrap()
        }
        "europe/berlin" | "europe/paris" | "europe/rome" | "europe/madrid" | "europe/amsterdam" => {
            // SAFETY: +01:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(3600).unwrap()
        }
        "europe/moscow" => {
            // SAFETY: +03:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(3 * 3600).unwrap()
        }
        "america/new_york" | "america/toronto" => {
            // SAFETY: -05:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(-5 * 3600).unwrap()
        }
        "america/chicago" => {
            // SAFETY: -06:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(-6 * 3600).unwrap()
        }
        "america/denver" => {
            // SAFETY: -07:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(-7 * 3600).unwrap()
        }
        "america/los_angeles" | "america/vancouver" => {
            // SAFETY: -08:00 is a compile-time constant inside chrono's +/-23:59:59 range.
            FixedOffset::east_opt(-8 * 3600).unwrap()
        }
        _ => {
            // Unknown zone: fall back to UTC rather than inventing an offset. A
            // corrupt or missing `locations.timezone` must never resolve a money
            // question to the wrong day.
            // SAFETY: 00:00 is a compile-time constant inside chrono's +/-23:59:59
            // range, so east_opt(0) is always Some.
            FixedOffset::east_opt(0).unwrap()
        }
    }
}

/// Resolve a saved timezone STRING to an offset, accepting every spelling
/// either engine has ever written into `ReportScheduleConfig.timezone` or
/// `locations.timezone`.
///
/// `REPORT-SCHEDULE-ZONE-FALLBACK-01`: the scheduler carried its own hard-coded
/// table while the report parser used [`offset_for_zone`], so one saved value
/// could mean +07:00 to the bucketing query and +00:00 to the scheduler — the
/// same string producing two different days, and a monthly claim slot computed
/// against the wrong month. This is now the single resolver both call.
///
/// Accepted, in order: `±HH:MM` (the REP-03 shape), `UTC±N`/`GMT±N`, the
/// literal `UTC`/`GMT`/empty, and a known IANA name. Returns `None` for an
/// unrecognised name so the caller can warn instead of silently reading it as
/// UTC — the distinction `offset_for_zone`'s fallback arm cannot make.
pub fn resolve_offset(raw: &str) -> Option<FixedOffset> {
    let name = raw.trim();
    if name.is_empty() {
        return Some(offset_for_zone(name));
    }
    if let Some(fixed) = parse_hhmm(name) {
        return Some(fixed);
    }
    let lowered = name.to_ascii_lowercase();
    // Digits only, bounded like `parse_hhmm`: a bare `parse::<i32>` also
    // accepts a second sign (`UTC+-7` silently meant -07:00, `UTC--7`
    // +07:00), and an unbounded `n * 3600` overflows — panicking where
    // overflow checks are on and wrapping to a plausible offset where
    // they are off (`UTC+268435463` wrapped to exactly +07:00). A corrupt
    // spelling is unresolvable, so the caller warns instead of guessing.
    let whole_hours = |hours: &str| -> Option<i32> {
        if hours.is_empty() || !hours.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        hours.parse::<i32>().ok().filter(|n| *n <= 23)
    };
    if let Some(n) = lowered
        .strip_prefix("utc+")
        .or_else(|| lowered.strip_prefix("gmt+"))
        .and_then(whole_hours)
    {
        return FixedOffset::east_opt(n * 3600);
    }
    if let Some(n) = lowered
        .strip_prefix("utc-")
        .or_else(|| lowered.strip_prefix("gmt-"))
        .and_then(whole_hours)
    {
        return FixedOffset::east_opt(-n * 3600);
    }
    is_known_zone(name).then(|| offset_for_zone(name))
}

/// Parse a `±HH:MM` offset spelling to a [`FixedOffset`], or `None`.
fn parse_hhmm(raw: &str) -> Option<FixedOffset> {
    let b = raw.as_bytes();
    if b.len() != 6 || !matches!(b[0], b'+' | b'-') || b[3] != b':' {
        return None;
    }
    if !(b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[4].is_ascii_digit()
        && b[5].is_ascii_digit())
    {
        return None;
    }
    let hh = i32::from(b[1] - b'0') * 10 + i32::from(b[2] - b'0');
    let mm = i32::from(b[4] - b'0') * 10 + i32::from(b[5] - b'0');
    if hh > 23 || mm > 59 {
        return None;
    }
    let seconds = hh * 3600 + mm * 60;
    FixedOffset::east_opt(if b[0] == b'-' { -seconds } else { seconds })
}

/// The business date (YYYY-MM-DD) at `instant` in the given IANA zone.
///
/// `instant` is the UTC source (typically `Utc::now()`); the location's IANA
/// zone is applied and the local calendar date is taken as `as_of`. Unknown
/// zones fall back to the UTC date so a corrupt or missing timezone never picks a
/// wrong day.
#[must_use]
pub fn business_date_in_zone(instant: DateTime<Utc>, tz_name: &str) -> String {
    instant
        .with_timezone(&offset_for_zone(tz_name))
        .format("%Y-%m-%d")
        .to_string()
}

/// Parse the REP-03 timezone contract into a SQLite date modifier.
///
/// Accepts, in order: a fixed UTC offset string (`'+HH:MM'` / `'-HH:MM'`),
/// the literal `'UTC'` (normalized to `'+00:00'`), or an IANA zone name
/// ([`is_known_zone`]) which resolves through
/// [`offset_for_zone`] to the `±HH:MM` shape.
///
/// Returns `None` for anything else — an unknown zone, an empty value, a
/// shape that is neither an offset nor a zone. `None` means *unresolvable*,
/// not *UTC*: a caller that wants to report the fallback must treat it as
/// such. A real UTC store returns `Some("+00:00")`.
///
/// The normalization to `'+00:00'` is deliberate: SQLite's `'UTC'`
/// *modifier* is not a no-op on bare values (in 3.45 `DATE('now','UTC')`
/// reinterprets the UTC `now` as local time and can shift a whole day;
/// 3.50 changed the behavior). A `±HH:MM` offset is pure arithmetic and
/// version-stable — which is why an IANA name is resolved to an offset here
/// rather than passed to SQLite as a zone name.
pub fn parse_utc_offset(raw: &str) -> Option<String> {
    if let Some(fixed) = parse_fixed_offset(raw) {
        return Some(fixed);
    }
    // Not an explicit offset: try the crate's IANA zone resolver, so reports
    // bucket on the same business day the tax path resolves (ADR #48).
    // `is_known_zone` is what keeps "this store is on UTC" distinguishable
    // from "this value could not be resolved": `offset_for_zone` answers
    // +00:00 for both, so the offset alone cannot tell the caller which one
    // it got — and only the second should warn.
    let zone = raw.trim();
    if is_known_zone(zone) {
        // `Display for FixedOffset` is `±HH:MM` (zero-padded, seconds omitted
        // at :00), the exact shape the fixed branch below produces and the
        // only thing the callers may embed in `format!`-built SQL.
        return Some(offset_for_zone(zone).to_string());
    }
    None
}

/// The literal-and-shape half of [`parse_utc_offset`], unchanged since
/// REP-03: `'UTC'` or a six-byte `±HH:MM` with in-range digits.
fn parse_fixed_offset(raw: &str) -> Option<String> {
    if raw == "UTC" {
        return Some("+00:00".into());
    }
    let b = raw.as_bytes();
    if b.len() != 6 || !matches!(b[0], b'+' | b'-') || b[3] != b':' {
        return None;
    }
    if !(b[1].is_ascii_digit()
        && b[2].is_ascii_digit()
        && b[4].is_ascii_digit()
        && b[5].is_ascii_digit())
    {
        return None;
    }
    let hh = (b[1] - b'0') * 10 + (b[2] - b'0');
    let mm = (b[4] - b'0') * 10 + (b[5] - b'0');
    if hh > 23 || mm > 59 {
        return None;
    }
    Some(raw.to_string())
}

/// `instant + days`, saturating at chrono's representable bounds
/// instead of overflowing.
///
/// The plain `instant + Duration::days(..)` panics on overflow
/// (LICENCE-GRACE-ADD-OVERFLOW-01: a grace deadline computed from a
/// max-adjacent licence expiry). Saturation is the honest answer
/// for a deadline: no representable `now` can pass
/// [`DateTime::<Utc>::MAX_UTC`], so a far-future expiry stays within
/// its window rather than wrapping into the past or bricking the
/// verdict. Negative `days` saturates at [`DateTime::<Utc>::MIN_UTC`]
/// symmetrically.
pub fn saturating_add_days(instant: DateTime<Utc>, days: i64) -> DateTime<Utc> {
    instant
        .checked_add_signed(chrono::Duration::days(days))
        .unwrap_or(if days >= 0 {
            DateTime::<Utc>::MAX_UTC
        } else {
            DateTime::<Utc>::MIN_UTC
        })
}

#[cfg(test)]
#[path = "timezone_tests.rs"]
mod tests;
