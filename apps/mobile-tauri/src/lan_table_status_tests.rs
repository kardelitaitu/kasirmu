//! Tests for table-status announcement decisions (`lan_table_status.rs`).
//!
//! The decision these pin: the tablet announces `tables:status-changed` /
//! `tabs:changed` only for a transition it actually applied. An unknown or
//! stale table, a failed apply, and a missing `AppState` must announce
//! nothing, exactly as a refused table lease or a foreign CRDT batch does.

use super::*;

/// A transition that applied is announced, with the applied row as payload.
#[test]
fn applied_transition_is_announced_with_its_row() {
    let outcome = TableStatusOutcome::<&str, String>::from_apply_result(Ok(Some("table-7")));
    assert!(matches!(outcome, TableStatusOutcome::Applied("table-7")));
    assert!(
        outcome.should_announce(),
        "an applied transition must be announced to the UI"
    );
    assert_eq!(outcome.into_announcement(), Some("table-7"));
}

/// An unknown or stale table applies nothing (`Ok(None)`), so it must not
/// be announced: the old code emitted a null payload plus `tabs:changed`
/// for a transition that never landed.
#[test]
fn unknown_or_stale_table_is_not_announced() {
    let outcome = TableStatusOutcome::<&str, String>::from_apply_result(Ok(None));
    assert!(matches!(outcome, TableStatusOutcome::NotApplied));
    assert!(
        !outcome.should_announce(),
        "a transition that applied nothing must not be announced"
    );
    assert_eq!(outcome.into_announcement(), None);
}

/// A failed apply stored nothing, so it must not be announced; the error
/// is preserved for logging.
#[test]
fn failed_apply_is_not_announced_and_preserves_error() {
    let outcome =
        TableStatusOutcome::<&str, String>::from_apply_result(Err("disk full".to_string()));
    match &outcome {
        TableStatusOutcome::ApplyFailed(e) => assert_eq!(e, "disk full"),
        _ => panic!("expected ApplyFailed"),
    }
    assert!(
        !outcome.should_announce(),
        "a transition that failed to apply must not be announced"
    );
    assert_eq!(outcome.into_announcement(), None);
}

/// A garbled stamp must never reach the store: core's freshness rule
/// falls back to text order for an unparseable stamp, so one sorting
/// after the stored stamp ("zzzz..." beats every RFC-3339 year)
/// applied, stored itself as `updated_at`, announced, and then beat
/// every later legitimate transition the same way -- the tablet floor
/// plan wedged on the garbled frame's status. Blank and padded
/// spellings are the same refusal: no producer mints a non-RFC-3339
/// stamp, and a stamp is never trimmed into a different instant.
/// A parseable stamp keeps core's rule whole (stale refusal and the
/// five-minute future clamp), so offset and far-future spellings
/// still pass this gate for core to judge.
#[test]
fn a_garbled_stamp_may_not_apply_or_announce() {
    for garbled in [
        "zzzz-not-a-stamp",
        "",
        "   ",
        " 2027-01-01T00:00:00.000Z",
        "2027-01-01T00:00:00.000Z ",
        "2027-01-01 00:00:00",
    ] {
        assert!(
            !table_status_stamp_may_apply(garbled),
            "garbled stamp {garbled:?} must be refused whole"
        );
    }
    for parseable in [
        "2027-01-01T00:00:00.000Z",
        "2027-01-01T07:00:00+07:00",
        "9999-01-01T00:00:00.000Z",
    ] {
        assert!(
            table_status_stamp_may_apply(parseable),
            "parseable stamp {parseable:?} is core's to judge (stale/clamp)"
        );
    }
}

/// A present-but-blank/padded/control `active_sale_id` must refuse
/// the whole transition: core stores the link verbatim (it judges
/// only status and freshness), so such a frame wedged the floor-plan
/// row to a sale no terminal holds -- occupied, yet unopenable --
/// and announced it. The uplink producer already refuses to publish
/// that shape (`table_status_uplink`), so no legitimate frame
/// carries it. An absent link (free table) and a canonical one
/// still apply, and the stamp gate rides along unchanged.
#[test]
fn a_garbled_active_sale_link_may_not_apply() {
    let stamp = "2027-01-01T00:00:00.000Z";
    for garbled in ["", "   ", " sale-1", "sale-1 ", "sale\u{7}1"] {
        assert!(
            !table_status_may_apply(Some(garbled), stamp),
            "garbled active_sale_id {garbled:?} must be refused whole"
        );
    }
    assert!(table_status_may_apply(None, stamp));
    assert!(table_status_may_apply(Some("sale-1"), stamp));
    assert!(
        !table_status_may_apply(Some("sale-1"), "zzzz-not-a-stamp"),
        "the stamp gate still refuses beside a clean sale link"
    );
}
