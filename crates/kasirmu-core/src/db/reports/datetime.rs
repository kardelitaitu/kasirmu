//! REP-03 datetime contract shared by every date-bucketed report query.
//!
//! The store-timezone plumbing: [`parse_utc_offset`] resolves the value
//! `locations.timezone` holds — an explicit fixed offset (`'+HH:MM'` /
//! `'-HH:MM'`), the literal `'UTC'`, or an IANA zone name delegated to
//! [`crate::timezone::offset_for_zone`] — and [`Store::tz_modifier`] resolves
//! the primary store's offset for SQLite date modifiers. [`check_date_bound`]
//! rejects malformed range boundaries at the door. These are the two free
//! functions the sibling `analytics` / `popularity` modules import through
//! `db::reports`.
//!
//! C6 (23-09-26): IANA names used to be rejected here while every *writer* of
//! `locations.timezone` stores one (the setup wizard hardcodes `Asia/Jakarta`;
//! the bridge accepts only the three Indonesian zones plus `UTC`), so the read
//! path bucketed a WIB store's revenue in UTC. Resolution now goes through the
//! crate's single zone resolver — the same mapping the tax path uses — and the
//! remaining `'+00:00'` fallback is logged instead of silent.
//!
//! Split from `db/reports.rs` 13-09-26: pure module decomposition, no logic
//! edits. The C6 slice above is the first logic change since that split.

use crate::db::Store;

use crate::error::CoreError;
pub(crate) use foundation::timezone::parse_utc_offset;

/// Validate a report date boundary as a strict `YYYY-MM-DD` calendar-ish
/// string (REP-03). SQLite date functions silently return NULL for
/// garbage, which would make a mistyped boundary vanish rows without an
/// error — so malformed input is rejected at the door instead.
pub(crate) fn check_date_bound(field: &'static str, v: &str) -> Result<(), CoreError> {
    let bad = |msg: String| CoreError::Validation {
        field,
        message: msg,
    };
    let b = v.as_bytes();
    if b.len() != 10
        || b[4] != b'-'
        || b[7] != b'-'
        || ![0, 1, 2, 3, 5, 6, 8, 9]
            .iter()
            .all(|&i| b[i].is_ascii_digit())
    {
        return Err(bad(format!("expected YYYY-MM-DD, got {v:?}")));
    }
    // These two `parse()` calls CANNOT fail, and the empty message is therefore
    // unreachable rather than a swallowed detail — verified against the digit guard
    // above (`:101-104`), which requires positions 5,6 and 8,9 to be ASCII digits, so
    // `v[5..7]` and `v[8..10]` always parse. Malformed-but-digit input such as
    // `2026-99-99` passes the guard and is rejected by the RANGE check below WITH a
    // message, so no case reports empty. Keep the `String::default()` if this is
    // refactored: the alternative is a panic on a value the guard no longer covers.
    let month: u8 = v[5..7].parse().map_err(|_| bad(String::default()))?;
    let day: u8 = v[8..10].parse().map_err(|_| bad(String::default()))?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return Err(bad(format!("month must be 01-12 and day 01-31, got {v:?}")));
    }
    Ok(())
}

impl Store<'_> {
    /// Resolve the primary store's fixed UTC offset for SQLite date
    /// modifiers (REP-03). Shared by every date-bucketed query in the
    /// `db` module tree (analytics, popularity, sales, shifts) and, since
    /// REP-03 reached the reporting crate, by
    /// `kasirmu_reporting::menu_engineering::query_menu_engineering` (named in
    /// prose: rustdoc cannot resolve a path into a dependent crate from here) —
    /// which is why this is `pub` rather than `pub(crate)`: a report that
    /// buckets by `DATE(created_at, <offset>)` must resolve the SAME offset
    /// the rest of the suite uses, and re-deriving it would drift.
    ///
    /// Contract: `locations.timezone` holds `'+HH:MM'` / `'-HH:MM'` /
    /// `'UTC'` / an IANA zone name — the last resolved through
    /// `crate::timezone::offset_for_zone`, so reports and the tax path
    /// agree on the business day. A value that resolves to neither still
    /// falls back to UTC (the pre-REP-03 semantics) rather than guess, but
    /// the fallback is now logged: silently bucketing a day's revenue in the
    /// wrong zone is exactly the failure this warn exists to surface.
    ///
    /// The returned string is always `±HH:MM` — validated by
    /// `parse_utc_offset` on the way out — so embedding it in
    /// `format!`-built SQL cannot inject anything beyond a date modifier.
    ///
    /// Both crate-private helpers named above are in prose rather than linked:
    /// `rustdoc::private_intra_doc_links` (raised to an error by the
    /// `rust-doc` gate) refuses a link from this public item to a private one.
    pub fn tz_modifier(&self) -> String {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT timezone FROM locations WHERE is_primary = 1 LIMIT 1",
                [],
                |r| r.get(0),
            )
            .ok();
        if let Some(offset) = raw.as_deref().and_then(parse_utc_offset) {
            offset
        } else {
            tracing::warn!(
                timezone = raw.as_deref().unwrap_or("<no primary location>"),
                "unresolvable locations.timezone — report bucketing falls back to UTC (+00:00)"
            );
            "+00:00".into()
        }
    }
}

#[cfg(test)]
#[path = "datetime_tests.rs"]
mod tests;
