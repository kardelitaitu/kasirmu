//! Receipt hierarchy code: index-id Base62 formatting, code assembly and
//! store-local date resolution.
//!
//! Pure computation only — slot allocation and sequence claiming (the SQL
//! halves) stay in `kasirmu_core::db::receipt_code`, which re-exports this
//! surface so existing paths resolve unchanged.

use chrono::{DateTime, FixedOffset};

use crate::ValidationError;

/// Largest index id the 4-digit Base62 field can express: 62^4 - 1 = 14,776,335.
pub const INDEX_ID_MAX: i64 = 14_776_335;

/// Display sentinel for "no entity" — a kiosk sale has no staff.
pub const INDEX_ID_NONE: i64 = 0x00;

/// The per-tenant axis an index id belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityIndexKind {
    /// `locations.index_id`.
    Location,
    /// `terminals.index_id`.
    Terminal,
    /// `users.index_id`.
    User,
}

impl EntityIndexKind {
    /// The value stored in `entity_kind`, CHECK-constrained by the schema.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Location => "location",
            Self::Terminal => "terminal",
            Self::User => "user",
        }
    }
}

/// Base62 character table: 0–9 (0..9), a–z (10..35), A–Z (36..61).
pub const BASE62_ALPHABET: &[u8; 62] =
    b"0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ";

/// Format an index id as a dynamic-width Base62 string (minimum 2 characters).
///
/// - `value <= 0`: `"00"` (the [`INDEX_ID_NONE`] sentinel)
/// - `1..=3843` (< 62^2): padded to 2 characters (`01`–`ZZ`)
/// - `3844..=238327` (< 62^3): 3 characters (`100`–`ZZZ`)
/// - `238328..=14776335` (< 62^4): 4 characters (`1000`–`ZZZZ`)
///
/// The ceiling digit is `Z`, not `z`: the alphabet orders `a`–`z` (10..35)
/// before `A`–`Z` (36..61), so lowercase `zzzz` parses to 8,478,225.
#[must_use]
pub fn format_base62_index(value: i64) -> String {
    // `try_from` rather than `as`: the guard this replaces proved the cast
    // lossless, but only to a reader — `cast_sign_loss` (pedantic, crate
    // root) cannot see it, and the conversion states the proof in code.
    let Some(mut n) = u64::try_from(value).ok().filter(|&n| n > 0) else {
        return "00".to_string();
    };
    let mut digits = Vec::new();
    while n > 0 {
        let rem = (n % 62) as usize;
        digits.push(BASE62_ALPHABET[rem] as char);
        n /= 62;
    }
    digits.reverse();
    if digits.len() < 2 {
        format!("0{}", digits.into_iter().collect::<String>())
    } else {
        digits.into_iter().collect()
    }
}

/// Parse a Base62 index string back into its numeric index id.
///
/// Returns `None` if the string contains invalid characters, is empty,
/// or exceeds [`INDEX_ID_MAX`].
#[must_use]
pub fn parse_base62_index(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut acc: u64 = 0;
    for &b in s.as_bytes() {
        let val = match b {
            b'0'..=b'9' => u64::from(b - b'0'),
            b'a'..=b'z' => u64::from(b - b'a' + 10),
            b'A'..=b'Z' => u64::from(b - b'A' + 36),
            _ => return None,
        };
        acc = acc.checked_mul(62)?.checked_add(val)?;
    }
    let signed = i64::try_from(acc).ok()?;
    if signed > INDEX_ID_MAX {
        return None;
    }
    Some(signed)
}

/// Legacy alias for [`format_base62_index`].
#[must_use]
pub fn index_hex(value: i64) -> String {
    format_base62_index(value)
}

/// Smallest sequence the 6-digit tail can express — the first receipt of a
/// fiscal year.
pub const SEQUENCE_MIN: i64 = 1;

/// Largest sequence the 6-digit tail can express. The series is continuous
/// per terminal per fiscal year, so this is the per-terminal annual ceiling
/// (999,999 ≈ 2,739/day). Per §4.6 the claim refuses rather than wraps.
pub const SEQUENCE_MAX: i64 = 999_999;

/// Assemble the frozen receipt code.
///
/// Pure: it takes the already-resolved indices and the store-local date, so
/// it is trivially testable and the same code that freezes at checkout also
/// renders in a reprint six months later. The caller passes
/// [`INDEX_ID_NONE`] (0) for `staff_idx` when the sale has no staff
/// (`sales.user_id` is null — kiosk / system sale), so the code prints "00".
///
/// Format: `{loc_base62}-{term_base62}-{YYMMDD}-{staff_base62}-{seq:06}`
///
/// Length:
/// - 22 characters for standard operations (all indices < 3,844).
/// - 23–25 characters with 3-digit indices.
/// - 24–28 characters with 4-digit indices.
#[must_use]
pub fn assemble_receipt_code(
    loc_idx: i64,
    term_idx: i64,
    yymmdd: &str,
    staff_idx: i64,
    seq: i64,
) -> String {
    format!(
        "{}-{}-{}-{}-{:06}",
        format_base62_index(loc_idx),
        format_base62_index(term_idx),
        yymmdd,
        format_base62_index(staff_idx),
        seq
    )
}

/// Turn `UTC+7`, `UTC-08`, `GMT-5:30` (any letter case for the prefix) into the
/// `±HH:MM` shape [`crate::timezone::parse_utc_offset`] accepts.
///
/// Returns `None` for everything else — including a bare `UTC`/`GMT`, which the
/// shared resolver already reads as zero — so an unreadable value still reaches the
/// caller's UTC fallback (and its warning).
fn prefixed_offset_to_hhmm(raw: &str) -> Option<String> {
    // Case-insensitive on the PREFIX only: the doc above promises "any letter case",
    // and the four literal `strip_prefix` calls this replaced accepted exactly `UTC`,
    // `GMT`, `utc` and `gmt` — so `Utc+7` fell through to the UTC warn path. `get`
    // keeps the slice on a char boundary instead of indexing bytes.
    let prefix_len = 3;
    let head = raw.get(..prefix_len)?;
    if !(head.eq_ignore_ascii_case("UTC") || head.eq_ignore_ascii_case("GMT")) {
        return None;
    }
    let rest = &raw[prefix_len..];
    let (sign, body) = match rest.chars().next()? {
        '+' => ('+', &rest[1..]),
        '-' => ('-', &rest[1..]),
        _ => return None,
    };
    let (h, m) = match body.split_once(':') {
        Some((h, m)) => (h, m),
        None => (body, "00"),
    };
    if h.is_empty() || !h.chars().all(|c| c.is_ascii_digit()) || m.len() != 2 {
        return None;
    }
    if !m.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let hh: u32 = h.parse().ok()?;
    let mm: u32 = m.parse().ok()?;
    if hh > 23 || mm > 59 {
        return None;
    }
    Some(format!("{sign}{hh:02}:{mm:02}"))
}

/// Parse a stored `locations.timezone` value into a total offset in seconds, or
/// `None` when the value cannot be resolved at all.
///
/// MSL-29: this used to parse ONLY the numeric forms (`'+HH:MM'` / `'-HH:MM'` /
/// `'UTC'` / `'Z'`), so an IANA zone name — a value the model SUPPORTS and the
/// reports path resolves — fell to UTC here. A store set to `Asia/Jakarta` got
/// reports bucketed at +07 (`tz_modifier` -> `parse_utc_offset` ->
/// `offset_for_zone`) while its RECEIPT NUMBERS were dated at +00, and the date
/// feeds both the printed `yymmdd` and the `fiscal_year` that selects the
/// sequence: the receipt could land in the wrong fiscal year with no trace
/// (`receipt_code.rs` has zero `tracing::` calls, while `tz_modifier` warns on
/// its own fallback).
///
/// It now delegates to the same resolver `tz_modifier` uses, so the two paths
/// cannot disagree on one stored value. The shared helper returns a `±HH:MM`
/// string, which is also why an IANA name is resolved rather than passed on.
fn offset_seconds(tz: &str) -> Option<i64> {
    // `Z` is the one spelling `parse_fixed_offset` does not carry, and it means
    // UTC — the same answer, so normalise it before delegating.
    let raw = tz.trim();
    if raw.eq_ignore_ascii_case("Z") {
        return Some(0);
    }
    // The `UTC+7` / `GMT-5:30` shape is a spelling operators actually type and
    // `parse_utc_offset` rejects (it wants `±HH:MM` or a known zone), so before the
    // shared resolver answers `None` — which this module turns into a silent UTC
    // receipt date — normalise the prefix here. Receipts only: the reports path keeps
    // its stricter contract, and widening THIS resolver rather than the shared one
    // avoids changing what a report boundary accepts.
    let normalised = prefixed_offset_to_hhmm(raw);
    let raw = normalised.as_deref().unwrap_or(raw);
    let offset = crate::timezone::parse_utc_offset(raw)?;
    // `parse_utc_offset` is the single source of the `±HH:MM` shape, so this
    // split cannot see a third form; an unparsable result is unresolvable.
    let (sign, rest) = match offset.strip_prefix('+') {
        Some(r) => (1i64, r),
        None => (-1i64, offset.strip_prefix('-')?),
    };
    let (h, m) = rest.split_once(':')?;
    let h: i64 = h.parse().ok()?;
    let m: i64 = m.parse().ok()?;
    Some(sign * (h * 3600 + m * 60))
}

/// Resolve the store-local date for a receipt issued at `now_utc` by the
/// location whose `timezone` string is `location_timezone`.
///
/// Returns `(YYMMDD, YYYY)` — the issue date printed in the code and the
/// fiscal year the sequence belongs to. Per §4.4 the offset is the
/// *location's* own, not the primary store's, so a non-primary location's
/// day-end is honoured; a multi-offset chain no longer stamps two receipts
/// with the same number on the wrong midnight.
///
/// The conversion is done in Rust with `chrono` (a fixed offset, no tzdata),
/// so it does not depend on SQLite's timezone-modifier quirks and is fully
/// deterministic. An IANA zone name resolves through `crate::timezone` (C6,
/// 23-09-26) on the same path the report queries take, so the receipt's day and
/// a report's day agree; a value that resolves to neither falls back to UTC,
/// matching the documented contract.
pub fn resolve_receipt_date(
    now_utc: &str,
    location_timezone: &str,
) -> Result<(String, String), ValidationError> {
    let utc = DateTime::parse_from_rfc3339(now_utc).map_err(|e| ValidationError {
        field: "receipt_date",
        message: format!("invalid UTC timestamp '{now_utc}': {e}"),
    })?;
    // MSL-29 left the RESOLVABLE half of this path fixed (both paths agree for a
    // value `parse_utc_offset` carries) but the unresolvable half silent: a typo or
    // a spelling neither an offset nor a known zone (e.g. `UTC+7`) fell to UTC with
    // no trace, while `tz_modifier` warns on its own fallback. The receipt number's
    // date and its fiscal-year sequence both come from here, so warn loudly and
    // keep the UTC fallback — refusing the sale is a product decision, not ours.
    let secs = offset_seconds(location_timezone).unwrap_or_else(|| {
        tracing::warn!(
            timezone = location_timezone,
            "receipt date: locations.timezone is not an offset or a known zone; \
             dating this receipt in UTC (the report path warns separately)"
        );
        0
    });
    // `i32::try_from` rather than `as i32`: the `ok_or_else` below already
    // treats an out-of-range offset as a validation failure, so the narrowing
    // should BE that check rather than a silent wrap in front of it. With
    // `as`, an offset beyond `i32` would wrap to a plausible-looking value and
    // the error branch could never fire.
    let offset_i32 = i32::try_from(secs).map_err(|_| ValidationError {
        field: "receipt_date",
        message: format!("timezone offset out of range: {secs}s"),
    })?;
    let offset = FixedOffset::east_opt(offset_i32).ok_or_else(|| ValidationError {
        field: "receipt_date",
        message: format!("timezone offset out of range: {secs}s"),
    })?;
    let local = utc.with_timezone(&offset);
    Ok((
        local.format("%y%m%d").to_string(),
        local.format("%Y").to_string(),
    ))
}

#[cfg(test)]
#[path = "receipt_code_tests.rs"]
mod tests;
