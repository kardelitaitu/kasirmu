//! The ledger-stamp seam: how a stored `created_at` spelling becomes
//! an instant, and how two tables' ledger candidates combine.
//!
//! The licence anti-rollback floor is the maximum ledger instant
//! across `sales` and `audit_log`, but `created_at` is free text and
//! more than one spelling reaches those tables: local producers write
//! `...T...Z`, a synced/imported row can carry a numeric offset
//! (`2026-12-28T10:00:00+07:00` is 03:00Z, yet sorts after
//! `2026-12-28T05:00:00.000Z`), and the SQLite `CURRENT_TIMESTAMP`
//! shape is `YYYY-MM-DD HH:MM:SS` (UTC, sorting below every
//! `T`-spelled stamp on its day). Ranking those spellings as strings
//! understates the floor by hours, so the parsing and the candidate
//! choice live here, pure and shared; the SQL that finds each
//! table's candidate stays with the caller.

/// One table's ledger candidate: its parsed instant (`None` when the
/// table's string maximum does not parse) and the raw spelling.
pub type LedgerCandidate = (Option<chrono::DateTime<chrono::Utc>>, String);

/// Parse a ledger spelling to its instant: RFC3339 (any offset), the
/// SQLite space spelling, or a bare date (both UTC) — the spellings
/// `stamp_is_newer` in kasirmu-core's `db/locations.rs` accepts.
///
/// The field date must be spelled at canonical width
/// (`YYYY-MM-DD`). The space/bare parsers otherwise accept
/// single-digit fields (`2026-9-05 03:04:05`), and such a spelling
/// sorts after later canonical stamps (`2026-9-...` above
/// `2026-12-...`) while yielding no window threshold — as a
/// table's string maximum it silently understated the floor by
/// months. Refusing it keeps the garbage semantics: it surfaces
/// raw and callers fail closed.
pub fn parse_ledger_stamp(raw: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    if !has_canonical_field_date(raw) {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Some(dt.with_timezone(&chrono::Utc));
    }
    chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S%.f")
        .ok()
        .map(|naive| naive.and_utc())
        .or_else(|| {
            chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d")
                .ok()
                .map(|date| date.and_hms_opt(0, 0, 0).expect("midnight").and_utc())
        })
}

/// Whether `raw` starts with a zero-padded `YYYY-MM-DD` field
/// date — the prefix `ledger_window_threshold` reads and the
/// window scan's string ordering relies on.
fn has_canonical_field_date(raw: &str) -> bool {
    let b = raw.as_bytes();
    b.len() >= 10
        && b[..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b"-"[0]
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[7] == b"-"[0]
        && b[8..10].iter().all(|c| c.is_ascii_digit())
}

/// Render a ledger instant canonically without ever understating
/// it: millisecond shape for millisecond-aligned instants (the
/// shape producers write), wider fractional digits when the
/// instant carries sub-millisecond precision a `Millis` render
/// would truncate away.
fn render_ledger_instant(instant: chrono::DateTime<chrono::Utc>) -> String {
    if instant.timestamp_subsec_nanos() % 1_000_000 == 0 {
        instant.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    } else {
        instant.to_rfc3339_opts(chrono::SecondsFormat::AutoSi, true)
    }
}

/// The earliest field date that can still hold a table's instant
/// maximum, given its string maximum: parseable spellings start with
/// their field date, and a field is at most 14h ahead of / 12h
/// behind its instant, so rows field-dated more than three days
/// before the string maximum's date are over 36h earlier than its
/// instant. `None` when the string maximum has no field date.
pub fn ledger_window_threshold(string_max: &str) -> Option<String> {
    let field_date = string_max
        .get(..10)
        .and_then(|date| chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())?;
    Some(
        (field_date - chrono::Duration::days(3))
            .format("%Y-%m-%d")
            .to_string(),
    )
}

/// Combine two tables' candidates into the ledger maximum, rendered
/// as canonical RFC3339 UTC. `None` only when both tables are empty.
///
/// An unparseable candidate keeps the outcome a string comparison
/// produced: it surfaces raw (so callers fail closed) exactly when it
/// was the string maximum, and a parseable candidate from the other
/// table wins otherwise. Garbage never raises the floor, and it is
/// not silently forgiven either.
pub fn choose_ledger_max(a: Option<LedgerCandidate>, b: Option<LedgerCandidate>) -> Option<String> {
    let render = |candidate: LedgerCandidate| match candidate {
        (Some(instant), _) => render_ledger_instant(instant),
        (None, raw) => raw,
    };
    match (a, b) {
        (None, None) => None,
        (Some(candidate), None) | (None, Some(candidate)) => Some(render(candidate)),
        (Some(a), Some(b)) => Some(match (a.0, b.0) {
            (Some(x), Some(y)) => render_ledger_instant(x.max(y)),
            (None, Some(_)) if a.1 <= b.1 => render(b),
            (Some(_), None) if b.1 <= a.1 => render(a),
            _ => render(if a.1 > b.1 { a } else { b }),
        }),
    }
}

#[cfg(test)]
#[path = "ledger_stamp_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "ledger_stamp_proptests.rs"]
mod proptests;
