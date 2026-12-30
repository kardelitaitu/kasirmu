//! Property-based tests for the ledger-stamp seam.
//!
//! The unit tests sample the spellings; these pin the invariants the
//! anti-rollback floor rests on, for every spelling the parser
//! accepts:
//! - an accepted spelling starts with its canonical `YYYY-MM-DD`
//!   field date, so `ledger_window_threshold` can always bound the
//!   window scan (a single-digit field sorts after later canonical
//!   stamps yet yields no threshold, understating the floor);
//! - the window is sound: a row whose instant beats the string
//!   maximum is never below the threshold string;
//! - `choose_ledger_max` is commutative and renders the winning
//!   instant exactly, never truncating it below the true maximum.
//!
//! Wired from `ledger_stamp.rs` via
//! `#[cfg(test)] #[path = "ledger_stamp_proptests.rs"] mod proptests;`.

use super::*;
use proptest::prelude::*;

/// The shape `ledger_window_threshold` relies on: ten bytes of
/// zero-padded field date at the head of the spelling.
fn has_canonical_date_prefix(raw: &str) -> bool {
    let b = raw.as_bytes();
    b.len() >= 10
        && b[..4].iter().all(|c| c.is_ascii_digit())
        && b[4] == b"-"[0]
        && b[5..7].iter().all(|c| c.is_ascii_digit())
        && b[7] == b"-"[0]
        && b[8..10].iter().all(|c| c.is_ascii_digit())
}

/// One generated spelling plus the instant it denotes and its field
/// date. `padded` forces every field to canonical width; otherwise
/// each field independently may drop its zero padding, the shape
/// free-text `created_at` producers can emit.
fn spelling_strategy(
    padded: bool,
) -> impl Strategy<Value = (String, chrono::DateTime<chrono::Utc>, chrono::NaiveDate)> {
    (
        0_i32..=9999,
        1_u32..=12,
        1_u32..=28,
        0_u32..=23,
        0_u32..=59,
        0_u32..=59,
        // kind: 0 bare date, 1 space, 2 T..Z, 3 T..offset, 4 space..offset
        0_u8..=4,
        -1439_i32..=1439,
        any::<[bool; 4]>(),
    )
        .prop_map(
            move |(year, month, day, hour, minute, second, kind, offset_min, pads)| {
                let pad = |i: usize| padded || pads[i];
                let y = if pad(0) {
                    format!("{year:04}")
                } else {
                    format!("{year}")
                };
                let mo = if pad(1) {
                    format!("{month:02}")
                } else {
                    format!("{month}")
                };
                let d = if pad(2) {
                    format!("{day:02}")
                } else {
                    format!("{day}")
                };
                let h = if pad(3) {
                    format!("{hour:02}")
                } else {
                    format!("{hour}")
                };
                let date = format!("{y}-{mo}-{d}");
                let time = format!("{h}:{minute:02}:{second:02}");
                let offset = format!(
                    "{}{:02}:{:02}",
                    if offset_min < 0 { "-" } else { "+" },
                    offset_min.abs() / 60,
                    offset_min.abs() % 60
                );
                let (raw, offset_applies) = match kind {
                    0 => (date, false),
                    1 => (format!("{date} {time}"), false),
                    2 => (format!("{date}T{time}Z"), false),
                    3 => (format!("{date}T{time}{offset}"), true),
                    _ => (format!("{date} {time}{offset}"), true),
                };
                let field_date =
                    chrono::NaiveDate::from_ymd_opt(year, month, day).expect("day <= 28");
                let naive = if kind == 0 {
                    field_date.and_hms_opt(0, 0, 0).expect("midnight")
                } else {
                    field_date
                        .and_hms_opt(hour, minute, second)
                        .expect("valid time")
                };
                let shift = if offset_applies {
                    chrono::Duration::minutes(i64::from(offset_min))
                } else {
                    chrono::Duration::zero()
                };
                (raw, (naive - shift).and_utc(), field_date)
            },
        )
}

/// Render one canonical spelling of `field_date` at the given
/// wall time, kind and offset, with the instant it denotes.
fn canonical_spelling(
    field_date: chrono::NaiveDate,
    hour: u32,
    minute: u32,
    second: u32,
    kind: u8,
    offset_min: i32,
) -> (String, chrono::DateTime<chrono::Utc>) {
    let date = field_date.format("%Y-%m-%d").to_string();
    let time = format!("{hour:02}:{minute:02}:{second:02}");
    let offset = format!(
        "{}{:02}:{:02}",
        if offset_min < 0 { "-" } else { "+" },
        offset_min.abs() / 60,
        offset_min.abs() % 60
    );
    let (raw, offset_applies) = match kind {
        0 => (date, false),
        1 => (format!("{date} {time}"), false),
        2 => (format!("{date}T{time}Z"), false),
        3 => (format!("{date}T{time}{offset}"), true),
        _ => (format!("{date} {time}{offset}"), true),
    };
    let naive = if kind == 0 {
        field_date.and_hms_opt(0, 0, 0).expect("midnight")
    } else {
        field_date
            .and_hms_opt(hour, minute, second)
            .expect("valid time")
    };
    let shift = if offset_applies {
        chrono::Duration::minutes(i64::from(offset_min))
    } else {
        chrono::Duration::zero()
    };
    (raw, (naive - shift).and_utc())
}

fn instant_strategy() -> impl Strategy<Value = chrono::DateTime<chrono::Utc>> {
    (0_i64..=4_102_444_800, 0_u32..1_000_000_000)
        .prop_map(|(secs, nanos)| chrono::DateTime::from_timestamp(secs, nanos).expect("in range"))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Accepted implies canonical-headed, and a threshold exists:
    /// the window proof in `ledger_window_threshold` starts from
    /// "parseable spellings start with their field date".
    #[test]
    fn accepted_spellings_start_with_their_field_date(
        (raw, _instant, _field_date) in spelling_strategy(false),
    ) {
        if parse_ledger_stamp(&raw).is_some() {
            prop_assert!(
                has_canonical_date_prefix(&raw),
                "accepted non-canonical spelling {raw:?}"
            );
            prop_assert!(
                ledger_window_threshold(&raw).is_some(),
                "accepted spelling {raw:?} yields no window threshold"
            );
        }
    }

    /// Every canonical spelling parses to exactly the instant it
    /// denotes, whatever offset it carries.
    #[test]
    fn canonical_spellings_parse_to_their_instant(
        (raw, instant, _field_date) in spelling_strategy(true),
    ) {
        prop_assert_eq!(parse_ledger_stamp(&raw), Some(instant), "spelling {:?}", raw);
    }

    /// The combined floor is order-independent and exact: parsing
    /// the rendered result gives back the later instant, sub-ms
    /// digits included, never a truncation below it.
    #[test]
    fn choose_ledger_max_is_commutative_and_exact(
        a in instant_strategy(),
        b in instant_strategy(),
    ) {
        let cand_a = (Some(a), a.to_rfc3339());
        let cand_b = (Some(b), b.to_rfc3339());
        let ab = choose_ledger_max(Some(cand_a.clone()), Some(cand_b.clone()));
        let ba = choose_ledger_max(Some(cand_b), Some(cand_a));
        prop_assert_eq!(&ab, &ba);
        let rendered = ab.expect("two candidates");
        prop_assert_eq!(
            parse_ledger_stamp(&rendered),
            Some(a.max(b)),
            "rendered floor {:?} understates the maximum",
            rendered
        );
    }

    /// Garbage candidates keep the string outcome in either order,
    /// and a parseable result never understates the parseable
    /// candidate it beat.
    #[test]
    fn choose_ledger_max_garbage_semantics_commute(
        instant in instant_strategy(),
        garbage in prop_oneof![
            Just("zzzz-not-a-timestamp"),
            Just("0000-junk"),
            Just("2026-13-99T99:99:99Z"),
            Just(""),
        ],
    ) {
        let parseable = (Some(instant), instant.to_rfc3339());
        let garbage = (None, garbage.to_string());
        let ab = choose_ledger_max(Some(parseable.clone()), Some(garbage.clone()));
        let ba = choose_ledger_max(Some(garbage), Some(parseable));
        prop_assert_eq!(&ab, &ba);
        if let Some(rendered) = ab {
            if let Some(parsed) = parse_ledger_stamp(&rendered) {
                prop_assert_eq!(parsed, instant);
            }
        }
    }
}

/// Window soundness, exhaustively over the boundary grid: against
/// a canonical string maximum, any canonical row beating it by
/// instant is inside the window the caller scans
/// (`created_at >= threshold`). Offsets run to the widest the
/// parser accepts, field dates straddle the three-day threshold,
/// and times sit on the day edges where the proof is tightest.
#[test]
fn window_never_excludes_a_later_instant() {
    let s_date = chrono::NaiveDate::from_ymd_opt(2026, 12, 28).expect("date");
    let offsets = [-1439, -840, -720, -420, 0, 420, 720, 840, 1439];
    let times = [(0, 0, 0), (23, 59, 59)];
    let mut antecedent_hits = 0_u32;
    for s_kind in 0..=4_u8 {
        for s_offset in offsets {
            for (sh, sm, ss) in times {
                let (s_raw, s_instant) = canonical_spelling(s_date, sh, sm, ss, s_kind, s_offset);
                let threshold = ledger_window_threshold(&s_raw).expect("canonical maximum");
                for delta in -5_i64..=1 {
                    let t_date = s_date + chrono::Duration::days(delta);
                    for t_kind in 0..=4_u8 {
                        for t_offset in offsets {
                            for (th, tm, ts) in times {
                                let (t_raw, t_instant) =
                                    canonical_spelling(t_date, th, tm, ts, t_kind, t_offset);
                                if t_raw <= s_raw && t_instant > s_instant {
                                    antecedent_hits += 1;
                                    assert!(
                                        t_raw >= threshold,
                                        "row {t_raw:?} ({t_instant}) beats maximum                                          {s_raw:?} ({s_instant}) but is below                                          threshold {threshold:?}"
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        antecedent_hits > 0,
        "boundary grid never sampled a later instant below the string maximum"
    );
}
