//! The one time-verdict seam: whether an instant is live, inside a
//! window, or fresh, with the boundary rule named instead of implied
//! by whichever comparison operator a door happened to spell.
//!
//! The bug family this closes: expiry verdicts had diverged per
//! consumer in the one place a reader cannot see from the call site —
//! the boundary instant itself. A picker ticket was still valid AT
//! its expiry second (`expiry_ts < now_ts` refuses), while a memo, a
//! session and a licence were already expired AT theirs
//! (`now >= expires_at`, `now < expires_at` is the live arm), the
//! promotions SQL window was start-inclusive and end-exclusive
//! (`starts_at <= now AND ends_at > now`), and the LAN enrolment
//! window treated a future-dated stamp as expired rather than fresh.
//! None of those choices is wrong on its own; what was wrong is that
//! each lived as a bare `<` / `<=` / `>=` in its door, so copying a
//! verdict from one door to another silently moved the boundary by
//! one tick, and no census could tell a deliberate inclusive expiry
//! from an accidental one.
//!
//! So the verdicts live here, pure and shared, and the boundary is
//! an argument ([`Boundary`]) the caller must spell: migrating a
//! door preserves its exact semantics by naming the boundary it
//! already had, and changing a boundary becomes a visible one-word
//! diff at the call site instead of an operator flip inside a
//! compound condition. The clock stays the caller's: every verdict
//! takes `now` as a value, because what an unreadable clock means
//! (refuse the mint, expire the session, skip the window) is a
//! decision only the door can make.
//!
//! `scripts/verify/verify-time-verdicts.py` is the census that keeps
//! this singular: a production fn that hand-rolls an ordering
//! comparison against expiry/deadline/window vocabulary (or the SQL
//! spelling of one) instead of calling this seam is recorded in
//! `scripts/time-verdicts-baseline.json`, shrink-only.

/// Whether the boundary instant itself is still live.
///
/// The two spellings already in the tree, named: a picker ticket is
/// [`Boundary::Inclusive`] (valid through its expiry second), a
/// memo/session/licence expiry is [`Boundary::Exclusive`] (expired
/// at the expiry instant, the RFC 7519 `exp` reading).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Boundary {
    /// Live strictly before the boundary: `now == deadline` is
    /// already expired / already after the window.
    Exclusive,
    /// Live through the boundary: `now == deadline` is still live,
    /// expiry starts one tick later.
    Inclusive,
}

/// The verdict on a single deadline at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeadlineVerdict {
    /// `now` is on the live side of the deadline.
    Live,
    /// `now` has reached (exclusive) or passed (inclusive) it.
    Expired,
}

impl DeadlineVerdict {
    /// Whether the deadline still admits `now`.
    pub fn is_live(self) -> bool {
        self == Self::Live
    }

    /// Whether the deadline no longer admits `now`.
    pub fn is_expired(self) -> bool {
        self == Self::Expired
    }
}

/// Judge `now` against `deadline` under an explicit `boundary`.
///
/// Generic over the instant representation the door already holds —
/// unix seconds (`i64`), `DateTime<Utc>`, a monotonic `Instant` — so
/// adopting the seam never forces a conversion (and the rounding a
/// conversion could smuggle in) at the door.
pub fn deadline_verdict<T: Ord>(now: T, deadline: T, boundary: Boundary) -> DeadlineVerdict {
    let live = match boundary {
        Boundary::Exclusive => now < deadline,
        Boundary::Inclusive => now <= deadline,
    };
    if live {
        DeadlineVerdict::Live
    } else {
        DeadlineVerdict::Expired
    }
}

/// Where `now` sits relative to a `[starts_at, ends_at]` window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowVerdict {
    /// `now` is before the window opens.
    Before,
    /// `now` is inside the window.
    Inside,
    /// `now` is past the window's end.
    After,
}

impl WindowVerdict {
    /// Whether `now` is inside the window.
    pub fn is_inside(self) -> bool {
        self == Self::Inside
    }
}

/// Judge `now` against a window that opens at `starts_at`
/// (inclusive — the promotions-SQL reading: a window is live from
/// its first instant) and closes at `ends_at` under `end_boundary`.
///
/// A degenerate window never admits anyone by accident: an empty
/// exclusive window (`starts_at == ends_at`) is `After` at that
/// instant, an inverted one (`ends_at < starts_at`) is never
/// `Inside`, and only a single-instant inclusive window admits its
/// one instant. A door that must distinguish "not yet" from "no
/// longer" (a promotion that has not started vs one that ended)
/// gets that from the variant, not from re-deriving it with two
/// comparisons that can disagree about the boundary.
pub fn window_verdict<T: Ord>(
    now: T,
    starts_at: T,
    ends_at: T,
    end_boundary: Boundary,
) -> WindowVerdict {
    // After is judged first so an inverted window (ends before it
    // starts) can never read Inside for an instant between the two.
    let after = match end_boundary {
        Boundary::Exclusive => now >= ends_at,
        Boundary::Inclusive => now > ends_at,
    };
    if after {
        return WindowVerdict::After;
    }
    if now < starts_at {
        return WindowVerdict::Before;
    }
    WindowVerdict::Inside
}

/// The verdict on a stamp's age at `now`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FreshnessVerdict {
    /// The stamp is within its allowed age.
    Fresh,
    /// The stamp is at or past its allowed age.
    Stale,
    /// The stamp is dated after `now`: the clock stepped back, or
    /// the stamp was hand-edited. Never fresh — reading it as fresh
    /// would keep it admissible until a full window after that
    /// future date (the LAN enrolment rule).
    FromFuture,
}

impl FreshnessVerdict {
    /// Whether the stamp is fresh enough to act on.
    pub fn is_fresh(self) -> bool {
        self == Self::Fresh
    }
}

/// The age of a stamp in seconds, or `None` when it is dated after
/// `now`. Saturating: a stamp at `i64::MIN` judged at `i64::MAX`
/// reports `i64::MAX`, never a wrapped negative age that would read
/// as fresh.
pub fn age_secs(now_secs: i64, stamped_at_secs: i64) -> Option<i64> {
    if stamped_at_secs > now_secs {
        return None;
    }
    Some(now_secs.saturating_sub(stamped_at_secs))
}

/// Judge a stamp's freshness: fresh while its age is strictly below
/// `max_age_secs` (the window is `[stamped_at, stamped_at +
/// max_age)`, so a stamp exactly `max_age_secs` old is stale), a
/// future stamp is [`FreshnessVerdict::FromFuture`], and a
/// non-positive allowance admits nothing — every real stamp is
/// already at or past it.
pub fn freshness_verdict(
    now_secs: i64,
    stamped_at_secs: i64,
    max_age_secs: i64,
) -> FreshnessVerdict {
    match age_secs(now_secs, stamped_at_secs) {
        None => FreshnessVerdict::FromFuture,
        Some(age) if age < max_age_secs => FreshnessVerdict::Fresh,
        Some(_) => FreshnessVerdict::Stale,
    }
}

#[cfg(test)]
#[path = "time_verdict_tests.rs"]
mod tests;
