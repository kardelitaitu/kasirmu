//! The sync timestamp seam: one parse, one canonical rendering, one
//! bound, shared by every door that stores or compares a peer stamp.
//!
//! Stamps travel as TEXT and are compared as text in SQL (the pull
//! cursor `(created_at, id)`, the location monotonic guard, the
//! settings origin stamp), so text order must BE time order. That
//! only holds for one spelling: UTC, millisecond precision, `Z`.
//! An offset spelling (`2026-01-02T07:00:00+07:00`) or a
//! second-precision one (`...:00Z`, which sorts ABOVE `...:00.500Z`
//! because `Z` > `.`) misorders against the canonical shape, so a
//! stamp is never stored or compared in the spelling it arrived in:
//! it is parsed to an instant and re-rendered here, or refused.
//!
//! Bounds are the other half. A far-future stamp wins every
//! last-write-wins / monotonic comparison it enters, forever, and
//! pins retention (a row dated 9999 is never pruned); a pre-2000
//! stamp is no producer this system has ever had — it is a broken
//! clock or corruption, and ordering against it is meaningless.
//! Both refuse rather than clamp at the doors that judge an item:
//! clamping would invent an instant the producer never claimed and
//! could still win against legitimate writes. (The cloud delivery
//! restamp is the one deliberate exception: the envelope stamp is
//! relay metadata there, so it clamps/replaces instead of refusing
//! the sale it carries.)

use chrono::{DateTime, SecondsFormat, TimeZone, Utc};

/// Oldest stamp any sync door believes: 2000-01-01T00:00:00Z. No
/// producer predates it; anything older is a broken clock.
pub const STAMP_FLOOR_SECS: i64 = 946_684_800;

/// How far ahead of the receiving clock a peer stamp may be believed
/// by default: 24 hours, the tolerance the settings LWW applier has
/// always used. Doors with a tighter contract (the pull anchor,
/// whose stamps the server itself clamped) pass their own bound to
/// [`bounded_stamp_at`].
pub const MAX_FUTURE_SKEW_SECS: i64 = 24 * 60 * 60;

/// Why a stamp cannot be believed. Every variant is a verdict on the
/// item carrying it, never a store failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StampFault {
    /// Not an RFC 3339 timestamp at all.
    Unparseable,
    /// Parses, but predates [`STAMP_FLOOR_SECS`].
    BeforeFloor,
    /// Parses, but is further ahead of the receiver than tolerated.
    AfterCeiling,
    /// `created_at` postdates `updated_at` in one stamp set.
    CreatedAfterUpdated,
}

impl std::fmt::Display for StampFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unparseable => f.write_str("is not an RFC 3339 timestamp"),
            Self::BeforeFloor => f.write_str("predates the 2000-01-01 stamp floor"),
            Self::AfterCeiling => f.write_str("is beyond the future clock-skew tolerance"),
            Self::CreatedAfterUpdated => f.write_str("is after updated_at"),
        }
    }
}

impl std::error::Error for StampFault {}

/// Parse a wire stamp to its instant. `None` for anything that is
/// not RFC 3339 — padded, naive, and garbage spellings included:
/// a stamp is never trimmed or guessed into a different instant.
pub fn parse_stamp(stamp: &str) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(stamp)
        .ok()
        .map(|ts| ts.with_timezone(&Utc))
}

/// Render an instant in the one shape stored stamps are compared
/// in: UTC, millisecond precision, `Z` — the shape SQLite's
/// `strftime('%Y-%m-%dT%H:%M:%fZ')` writes.
pub fn render_stamp(ts: DateTime<Utc>) -> String {
    ts.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Canonicalize a wire stamp, or `None` if it does not parse.
pub fn normalize_stamp(stamp: &str) -> Option<String> {
    parse_stamp(stamp).map(render_stamp)
}

/// The floor instant, for comparisons that need it as a value.
pub fn stamp_floor() -> DateTime<Utc> {
    // INVARIANT: 946_684_800 is 2000-01-01T00:00:00Z, always valid.
    Utc.timestamp_opt(STAMP_FLOOR_SECS, 0)
        .single()
        .expect("stamp floor is a valid instant")
}

/// Canonicalize a stamp AND bound it against `now`: refuse garbage,
/// pre-floor, and further-future-than-`max_future_secs` stamps.
/// Returns the canonical spelling to store/compare.
pub fn bounded_stamp_at(
    stamp: &str,
    now: DateTime<Utc>,
    max_future_secs: i64,
) -> Result<String, StampFault> {
    let ts = parse_stamp(stamp).ok_or(StampFault::Unparseable)?;
    if ts < stamp_floor() {
        return Err(StampFault::BeforeFloor);
    }
    if ts > now + chrono::Duration::seconds(max_future_secs) {
        return Err(StampFault::AfterCeiling);
    }
    Ok(render_stamp(ts))
}

/// [`bounded_stamp_at`] against this clock, with the default
/// [`MAX_FUTURE_SKEW_SECS`] tolerance.
pub fn bounded_stamp(stamp: &str) -> Result<String, StampFault> {
    bounded_stamp_at(stamp, Utc::now(), MAX_FUTURE_SKEW_SECS)
}

/// [`bounded_stamp`] for an optional stamp: absent stays absent
/// (legacy rows legitimately carry none), present must bound.
pub fn bounded_optional_stamp(stamp: Option<&str>) -> Result<Option<String>, StampFault> {
    stamp.map(bounded_stamp).transpose()
}

/// Bound a whole row's stamp set at once: every present stamp
/// bounds (blank is the schema-default legacy spelling of absent),
/// and `created_at` must not postdate `updated_at`. Returns the
/// offending field with its fault. Snapshot importers on both
/// sides of the wire share this so the twins cannot drift.
pub fn bounded_stamps<'a>(stamps: &[(&'a str, Option<&str>)]) -> Result<(), (&'a str, StampFault)> {
    let mut created = None;
    let mut updated = None;
    for (field, stamp) in stamps {
        let Some(stamp) = stamp.filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let canonical = bounded_stamp(stamp).map_err(|fault| (*field, fault))?;
        match *field {
            "created_at" => created = Some(canonical),
            "updated_at" => updated = Some(canonical),
            _ => {}
        }
    }
    if let (Some(created), Some(updated)) = (&created, &updated)
        && created > updated
    {
        return Err(("created_at", StampFault::CreatedAfterUpdated));
    }
    Ok(())
}

/// The canonical spelling to store for an optional stamp: blank or
/// absent stays absent, present canonicalizes. Callers validate
/// with [`bounded_stamps`] first; an unparseable value here
/// degrades to absent rather than landing verbatim.
pub fn canonical_optional_stamp(stamp: Option<&str>) -> Option<String> {
    stamp
        .filter(|s| !s.trim().is_empty())
        .and_then(normalize_stamp)
}

/// Parsed bounds of a half-open window: `(starts_at, ends_at)`, each
/// absent when the stored window leaves that side open.
pub type HalfOpenWindow = (Option<DateTime<Utc>>, Option<DateTime<Utc>>);

/// Parse an optional half-open window `[starts_at, ends_at)` to its
/// instants. Either bound may be absent; a present bound must be
/// RFC 3339 and the window non-empty. On refusal the error is the
/// offending field name (`"starts_at"` / `"ends_at"`), so callers
/// can name it in their own validation error. Comparing the parsed
/// instants — never the stored text — is the point: offset spellings
/// and garbage sort lexicographically on the wrong side of `now`.
pub fn parse_half_open_window(
    starts_at: Option<&str>,
    ends_at: Option<&str>,
) -> Result<HalfOpenWindow, &'static str> {
    let parse = |field: &'static str, raw: Option<&str>| {
        raw.map(|raw| parse_stamp(raw).ok_or(field)).transpose()
    };
    let starts_at = parse("starts_at", starts_at)?;
    let ends_at = parse("ends_at", ends_at)?;
    if matches!((starts_at, ends_at), (Some(start), Some(end)) if start >= end) {
        return Err("ends_at");
    }
    Ok((starts_at, ends_at))
}

/// Whether a stored TEXT deadline is live at `now`, judged through
/// the time-verdict seam, for the doors whose deadline lives in a
/// database column the seam cannot run inside (memo expiry,
/// pending-sale expiry, API-key expiry). The stored spelling is
/// parsed to the instant it names — never text-compared, so an
/// offset spelling judges as its instant, not as the text it sorts
/// as. `None` (no deadline stamped) is live: every such door reads
/// an absent expiry as never-expire, and a door where absence means
/// something else filters NULL out before calling. An unparseable
/// stored deadline is NOT live, fail-closed: the former SQL text
/// comparisons let a garbage value sorting above `now` (say `zzz`)
/// read as live forever. The boundary stays the caller's to name.
pub fn stored_deadline_live(
    deadline: Option<&str>,
    now: DateTime<Utc>,
    boundary: crate::time_verdict::Boundary,
) -> bool {
    match deadline {
        None => true,
        Some(raw) => parse_stamp(raw).is_some_and(|instant| {
            crate::time_verdict::deadline_verdict(now, instant, boundary).is_live()
        }),
    }
}

/// The ids among owned `(id, stored deadline)` candidate rows whose deadline
/// is no longer live at `now` under `boundary` — the sweep/reaper
/// shape of [`stored_deadline_live`]: SQL fetches the candidates
/// (it cannot run the seam), this judges them, and the caller
/// transitions exactly these ids. Order is candidate order.
pub fn expired_stored_deadline_ids(
    candidates: impl IntoIterator<Item = (String, Option<String>)>,
    now: DateTime<Utc>,
    boundary: crate::time_verdict::Boundary,
) -> Vec<String> {
    candidates
        .into_iter()
        .filter(|(_, deadline)| !stored_deadline_live(deadline.as_deref(), now, boundary))
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
#[path = "timestamp_tests.rs"]
mod tests;
