//! Tests for LAN uplink event construction (`lan_uplink.rs`).
//!
//! The contract these pin: the exact wire frame a tablet-originated KDS
//! status transition publishes to the desktop and peer tablets. The
//! receiving side demuxes on the `type` tag and applies by
//! `kds_order_id`, so a wrong tag, a swapped id, or a frame published for
//! a status that must stay silent is a board divergence no local test
//! would otherwise see — the send itself is a no-op without a LAN handle.

use super::*;

fn order(status: &str) -> KdsOrder {
    KdsOrder {
        id: "kds-1".to_string(),
        sale_id: "sale-1".to_string(),
        store_id: Some("store-1".to_string()),
        target_instance_id: None,
        status: status.to_string(),
        items_summary: "2x Soup".to_string(),
        item_count: 2,
        display_number: Some(42),
        ticket_prefix: String::default(),
        received_at: "2026-12-30T05:00:00Z".to_string(),
        started_at: Some("2026-12-30T05:01:00Z".to_string()),
        ready_at: Some("2026-12-30T05:05:00Z".to_string()),
        served_at: None,
        prep_time_seconds: 300,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

fn frame(status: &str) -> serde_json::Value {
    let json = kds_status_uplink(
        &order(status),
        Some("tablet-7".to_string()),
        "2026-12-30T05:05:01Z".to_string(),
    )
    .unwrap_or_else(|| panic!("status {status} must publish an uplink frame"));
    serde_json::from_str(&json).expect("uplink frame is valid JSON")
}

/// A ready transition publishes `kds.order_ready` carrying the ticket's
/// identity, display number and ready stamp, the bumping terminal, and
/// empty stations (broadcast: tablet tickets are untargeted).
#[test]
fn ready_publishes_order_ready_frame() {
    let v = frame("ready");
    assert_eq!(v["type"], "kds.order_ready");
    assert_eq!(v["kds_order_id"], "kds-1");
    assert_eq!(v["sale_id"], "sale-1");
    assert_eq!(v["stations"], serde_json::json!([]));
    assert_eq!(v["display_number"], 42);
    assert_eq!(v["ready_at"], "2026-12-30T05:05:00.000Z");
    assert_eq!(v["bumped_by"], "tablet-7");
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
}

/// A ticket with no display number or ready stamp still publishes, with
/// those fields (and an unprovisioned bumper) null rather than invented — peers render what the row
/// holds.
#[test]
fn ready_without_display_number_or_stamp_publishes_nulls() {
    let mut o = order("ready");
    o.display_number = None;
    o.ready_at = None;
    let json = kds_status_uplink(&o, None, "2026-12-30T05:05:01Z".into()).expect("ready publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["display_number"], serde_json::Value::Null);
    assert_eq!(v["ready_at"], serde_json::Value::Null);
    assert_eq!(v["bumped_by"], serde_json::Value::Null);
}

/// A move back to `preparing` or `pending` publishes
/// `kds.order_recalled` for the whole ticket (no line, no reason), with
/// the recall-to status verbatim so peers revert to the same state.
#[test]
fn recall_publishes_order_recalled_frame() {
    for status in ["preparing", "pending"] {
        let v = frame(status);
        assert_eq!(v["type"], "kds.order_recalled", "status {status}");
        assert_eq!(v["kds_order_id"], "kds-1");
        assert_eq!(v["sale_id"], "sale-1");
        assert_eq!(v["line_item_id"], serde_json::Value::Null);
        assert_eq!(v["stations"], serde_json::json!([]));
        assert_eq!(v["recall_to"], status);
        assert_eq!(v["reason"], serde_json::Value::Null);
        assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
    }
}

/// Served and cancelled tickets publish nothing (they leave peer boards
/// via discovery), and an unrecognised or case-variant status must not
/// be guessed into a frame either.
#[test]
fn other_statuses_publish_nothing() {
    for status in ["served", "cancelled", "Ready", " ready", ""] {
        assert!(
            kds_status_uplink(
                &order(status),
                Some("tablet-7".into()),
                "2026-12-30T05:05:01Z".into()
            )
            .is_none(),
            "status {status:?} must publish no uplink frame"
        );
    }
}

fn table() -> Table {
    Table {
        id: "table-1".to_string(),
        name: "Table 7".to_string(),
        capacity: 4,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "circle".to_string(),
        width: 10.0,
        height: 10.0,
        status: "occupied".to_string(),
        active_sale_id: Some("sale-42".to_string()),
        section: "Main".to_string(),
        active: true,
        sort_order: 3,
        created_at: "2026-12-30T04:00:00Z".to_string(),
        updated_at: "2026-12-30T05:00:00Z".to_string(),
    }
}

/// A committed status change publishes `table.status_changed` carrying
/// the whole row peers substitute into their floor plan, stamped with
/// the transition instant.
#[test]
fn table_status_publishes_status_changed_frame() {
    let json = table_status_uplink(&table(), "2026-12-30T05:05:01Z".to_string())
        .expect("status change publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["type"], "table.status_changed");
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
    assert_eq!(v["table"]["id"], "table-1");
    assert_eq!(v["table"]["name"], "Table 7");
    assert_eq!(v["table"]["status"], "occupied");
    assert_eq!(v["table"]["active_sale_id"], "sale-42");
    assert_eq!(v["table"]["section"], "Main");
    assert_eq!(v["table"]["capacity"], 4);
}

/// A legacy row holding padded identities publishes them trimmed:
/// peers apply the frame by exact `table.id` lookup and store
/// `active_sale_id` verbatim, so the padded spellings matched no peer
/// row -- or wedged the peer row to a sale no peer holds -- while the
/// local transition answered Ok.
#[test]
fn table_status_normalises_padded_carried_identities() {
    let mut t = table();
    t.id = "  table-1\n".to_string();
    t.active_sale_id = Some("\tsale-42 ".to_string());
    let json = table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string())
        .expect("padded identities still publish, trimmed");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["table"]["id"], "table-1");
    assert_eq!(v["table"]["active_sale_id"], "sale-42");
}

/// A blank or garbled carried identity names no row or sale a peer
/// holds, so nothing publishes -- the same refusal as the KDS frames.
/// An occupied row whose sale link is blank/garbled must not publish
/// either: peers store the link verbatim, wedging their row to a
/// phantom sale, and publishing it as absent would hand peers an
/// occupied row with no sale, which core refuses locally.
#[test]
fn table_status_with_blank_or_garbled_identity_publishes_nothing() {
    for id in ["", "   ", "table-\u{7}1"] {
        let mut t = table();
        t.id = id.to_string();
        assert!(
            table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string()).is_none(),
            "table id {id:?} must publish nothing"
        );
    }
    for sale in ["", "   ", "sale-\u{7}42"] {
        let mut t = table();
        t.active_sale_id = Some(sale.to_string());
        assert!(
            table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string()).is_none(),
            "active_sale_id {sale:?} must publish nothing"
        );
    }
}

/// No sale link is legitimate for a free table and publishes as
/// absent -- the identity gate must not refuse the unlinked row.
#[test]
fn table_status_without_sale_link_publishes_absent_link() {
    let mut t = table();
    t.status = "available".to_string();
    t.active_sale_id = None;
    let json = table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string())
        .expect("unlinked table still publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["table"]["status"], "available");
    assert_eq!(v["table"]["active_sale_id"], serde_json::Value::Null);
}

/// The (status, sale link) pair is the state peers store: core's
/// remote apply writes both verbatim and judges only that the status
/// is in the floor-plan vocabulary, so an occupied row with no sale
/// wedged the peer floor plan occupied-yet-unopenable, and a free
/// status carrying a sale link wedged it free-yet-owned (shown
/// available, refused by assign as held and by delete as linked).
/// Core's own doors never mint either shape (TBL-01: occupied is
/// reached only through assign, which links the sale; leaving
/// occupied with a link is refused, freeing is release's job), and
/// an unknown status is refused by every core table door, so none
/// of them may leave this producer. Refuse whole, like the blank
/// link above: publishing the pair as absent/available would invent
/// a transition that never committed. The consistent pairs --
/// occupied with its sale, and each free status without one --
/// still publish.
#[test]
fn table_status_with_unknown_or_inconsistent_pair_publishes_nothing() {
    for (status, sale) in [
        ("occupied", None),
        ("available", Some("sale-42")),
        ("reserved", Some("sale-42")),
        ("cleaning", Some("sale-42")),
        ("seated", None),
        (" occupied", Some("sale-42")),
        ("", None),
    ] {
        let mut t = table();
        t.status = status.to_string();
        t.active_sale_id = sale.map(str::to_string);
        assert!(
            table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string()).is_none(),
            "status {status:?} with sale link {sale:?} must publish nothing"
        );
    }
    for status in ["available", "reserved", "cleaning"] {
        let mut t = table();
        t.status = status.to_string();
        t.active_sale_id = None;
        assert!(
            table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string()).is_some(),
            "free status {status:?} without a sale link still publishes"
        );
    }
}

/// A claim naming a table publishes `table.lock_acquired` keyed by
/// that table (the key peers match), with the tab as held cart, this
/// terminal as holder and label, and the default lease TTL — and the
/// returned key is the one the release must publish under.
#[test]
fn lease_claim_with_table_number_publishes_lock_acquired_frame() {
    let (key, frame) = table_lease_claim_uplink(
        "sale-42",
        Some("Table 7"),
        "tablet-7",
        "2026-12-30T05:05:01.000Z".to_string(),
    );
    assert_eq!(key, "Table 7");
    let v: serde_json::Value = serde_json::from_str(&frame.expect("claim publishes")).unwrap();
    assert_eq!(v["type"], "table.lock_acquired");
    assert_eq!(v["table_id"], "Table 7");
    assert_eq!(v["terminal_id"], "tablet-7");
    assert_eq!(v["terminal_label"], "tablet-7");
    assert_eq!(v["held_cart_id"], "sale-42");
    assert_eq!(
        v["lease_ttl_ms"],
        kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS
    );
    assert_eq!(v["acquired_at"], "2026-12-30T05:05:01.000Z");
}

/// Without a table number the claim keys on the tab itself, so the
/// release door's tab-only key still matches the peer lease.
#[test]
fn lease_claim_without_table_number_keys_on_tab() {
    let (key, frame) = table_lease_claim_uplink(
        "sale-42",
        None,
        "tablet-7",
        "2026-12-30T05:05:01.000Z".to_string(),
    );
    assert_eq!(key, "sale-42");
    let v: serde_json::Value = serde_json::from_str(&frame.expect("claim publishes")).unwrap();
    assert_eq!(v["type"], "table.lock_acquired");
    assert_eq!(v["table_id"], "sale-42");
    assert_eq!(v["held_cart_id"], "sale-42");
}

/// A release publishes `table.lock_released` under the claimed key
/// and holding terminal — the pair a peer tracker matches before
/// clearing the lease.
#[test]
fn lease_release_publishes_lock_released_frame() {
    let json = table_lease_release_uplink(
        "Table 7",
        "tablet-7",
        "2026-12-30T05:10:01.000Z".to_string(),
    )
    .expect("release publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["type"], "table.lock_released");
    assert_eq!(v["table_id"], "Table 7");
    assert_eq!(v["terminal_id"], "tablet-7");
    assert_eq!(v["released_at"], "2026-12-30T05:10:01.000Z");
}

/// Padded lease identities travel trimmed, and the returned key is the
/// trimmed key: peers key the lease by exact table/terminal match, so
/// a padded claim named a table no peer holds while the local door
/// answered Ok, and a release spelling the same identities padded
/// must normalise identically or it frees nothing. Without a table
/// number the trimmed tab is both key and held cart.
#[test]
fn lease_claim_normalises_padded_identities_and_release_matches() {
    let (key, frame) = table_lease_claim_uplink(
        "  sale-42 ",
        Some(" Table 7\n"),
        "\ttablet-7 ",
        "2026-12-30T05:05:01.000Z".to_string(),
    );
    assert_eq!(key, "Table 7");
    let v: serde_json::Value = serde_json::from_str(&frame.expect("claim publishes")).unwrap();
    assert_eq!(v["table_id"], "Table 7");
    assert_eq!(v["terminal_id"], "tablet-7");
    assert_eq!(v["terminal_label"], "tablet-7");
    assert_eq!(v["held_cart_id"], "sale-42");
    let json = table_lease_release_uplink(
        " Table 7 ",
        " tablet-7\n",
        "2026-12-30T05:10:01.000Z".to_string(),
    )
    .expect("release publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["table_id"], "Table 7");
    assert_eq!(v["terminal_id"], "tablet-7");
    let (key, frame) = table_lease_claim_uplink(
        " sale-42 ",
        None,
        "tablet-7",
        "2026-12-30T05:05:01.000Z".to_string(),
    );
    assert_eq!(key, "sale-42");
    let v: serde_json::Value = serde_json::from_str(&frame.expect("claim publishes")).unwrap();
    assert_eq!(v["table_id"], "sale-42");
    assert_eq!(v["held_cart_id"], "sale-42");
}

/// A present-but-blank or garbled table number names no table a peer
/// holds: nothing publishes, and the returned key must not fall back
/// to the tab -- that would claim (and later release) a lease keyed
/// on the wrong identity. The empty key is the refused sentinel the
/// release builder also refuses, so no frame ever carries it.
#[test]
fn lease_claim_present_blank_or_garbled_table_number_publishes_nothing() {
    for table_number in ["", "   ", "Table\u{7}7"] {
        let (key, frame) = table_lease_claim_uplink(
            "sale-42",
            Some(table_number),
            "tablet-7",
            "2026-12-30T05:05:01.000Z".to_string(),
        );
        assert!(
            frame.is_none(),
            "table_number {table_number:?} must publish nothing"
        );
        assert_eq!(
            key, "",
            "table_number {table_number:?} must not key on the tab"
        );
    }
}

/// A blank/garbled tab or terminal names no open bill or holder a
/// peer can match (the release door refuses the same tab spelling,
/// so such a claim could never be freed before its TTL): nothing
/// publishes, with the same refused empty key.
#[test]
fn lease_claim_blank_or_garbled_tab_or_terminal_publishes_nothing() {
    for (tab_id, terminal_id) in [
        ("", "tablet-7"),
        ("   ", "tablet-7"),
        ("sale-\u{7}42", "tablet-7"),
        ("sale-42", ""),
        ("sale-42", "   "),
        ("sale-42", "tablet-\u{7}7"),
    ] {
        let (key, frame) = table_lease_claim_uplink(
            tab_id,
            Some("Table 7"),
            terminal_id,
            "2026-12-30T05:05:01.000Z".to_string(),
        );
        assert!(
            frame.is_none(),
            "tab {tab_id:?} terminal {terminal_id:?} must publish nothing"
        );
        assert_eq!(key, "", "tab {tab_id:?} terminal {terminal_id:?}");
    }
}

/// The release builder refuses the same blank/garbled spellings the
/// claim refuses, including the refused empty key a claim returns:
/// publishing one would name a lease no peer holds while the local
/// door answers Ok.
#[test]
fn lease_release_blank_or_garbled_identity_publishes_nothing() {
    for (table_id, terminal_id) in [
        ("", "tablet-7"),
        ("   ", "tablet-7"),
        ("Table\u{7}7", "tablet-7"),
        ("Table 7", ""),
        ("Table 7", "   "),
        ("Table 7", "tablet-\u{7}7"),
    ] {
        assert!(
            table_lease_release_uplink(
                table_id,
                terminal_id,
                "2026-12-30T05:10:01.000Z".to_string(),
            )
            .is_none(),
            "table {table_id:?} terminal {terminal_id:?} must publish nothing"
        );
    }
}

/// The lease stamps get the required-stamp judgement every other
/// uplink builder applies: peers refuse an unbelievable
/// `acquired_at`/`released_at` whole, so a blank, padded, garbled,
/// pre-floor, or far-future stamp (a tablet clock reset before the
/// floor mints exactly that) publishes nothing while the local door
/// answers Ok -- and the claim returns the refused empty key, so the
/// matching release withholds too instead of freeing a lease no peer
/// ever took. A believable stamp publishes canonical, not an offset
/// spelling receivers compare as text on the wrong side.
#[test]
fn lease_claim_and_release_unbelievable_stamp_publish_nothing() {
    for stamp in [
        "",
        "   ",
        " 2026-12-30T05:05:01.000Z ",
        "not-a-stamp",
        "1999-12-31T23:59:59.000Z",
        "2999-01-01T00:00:00.000Z",
    ] {
        let (key, frame) =
            table_lease_claim_uplink("sale-42", Some("Table 7"), "tablet-7", stamp.to_string());
        assert!(
            frame.is_none(),
            "claim stamp {stamp:?} must publish nothing"
        );
        assert_eq!(key, "", "claim stamp {stamp:?} must return refused key");
        assert!(
            table_lease_release_uplink("Table 7", "tablet-7", stamp.to_string()).is_none(),
            "release stamp {stamp:?} must publish nothing"
        );
    }
    let (key, frame) = table_lease_claim_uplink(
        "sale-42",
        Some("Table 7"),
        "tablet-7",
        "2026-12-30T12:05:01.000+07:00".to_string(),
    );
    assert_eq!(key, "Table 7");
    let v: serde_json::Value = serde_json::from_str(&frame.expect("claim publishes")).unwrap();
    assert_eq!(v["acquired_at"], "2026-12-30T05:05:01.000Z");
    let json = table_lease_release_uplink(
        "Table 7",
        "tablet-7",
        "2026-12-30T12:10:01.000+07:00".to_string(),
    )
    .expect("release publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["released_at"], "2026-12-30T05:10:01.000Z");
}

fn line_item() -> kasirmu_core::KdsLineItem {
    kasirmu_core::KdsLineItem {
        id: "line-9".to_string(),
        kds_order_id: "kds-1".to_string(),
        sku: "SOUP".to_string(),
        display_name: "Soup".to_string(),
        qty: 2,
        course: None,
        modifiers: vec![],
        line_position: 0,
        item_status: "ready".to_string(),
        started_at: None,
        ready_at: Some("2026-12-30T05:05:00Z".to_string()),
        served_at: None,
        created_at: "2026-12-30T05:00:00Z".to_string(),
    }
}

/// A committed line bump publishes `kds.line_item_bumped` naming the
/// parent ticket, its sale, and the line itself (three distinct ids, so
/// a swap is caught), with empty stations (broadcast: tablet tickets
/// are untargeted), the new per-item status, and the bumping terminal.
#[test]
fn line_bump_publishes_line_item_bumped_frame() {
    let json = kds_line_bumped_uplink(
        &line_item(),
        Some("sale-1".to_string()),
        Some("tablet-7".to_string()),
        "2026-12-30T05:05:01Z".to_string(),
    )
    .expect("attributable line bump publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["type"], "kds.line_item_bumped");
    assert_eq!(v["kds_order_id"], "kds-1");
    assert_eq!(v["sale_id"], "sale-1");
    assert_eq!(v["line_item_id"], "line-9");
    assert_eq!(v["stations"], serde_json::json!([]));
    assert_eq!(v["to_status"], "ready");
    assert_eq!(v["bumped_by"], "tablet-7");
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
}

/// A bump whose parent ticket cannot be resolved (lookup missed or
/// failed, so no sale id) publishes nothing: peers must never receive
/// a bump they cannot attribute to a sale. The desktop producer skips
/// the publish in exactly this case; the tablet used to emit the frame
/// with an empty `sale_id`.
#[test]
fn line_bump_without_parent_sale_publishes_nothing() {
    assert!(
        kds_line_bumped_uplink(
            &line_item(),
            None,
            Some("tablet-7".to_string()),
            "2026-12-30T05:05:01Z".to_string(),
        )
        .is_none(),
        "unresolved parent must publish no uplink frame"
    );
}

/// A parent row carrying a blank sale id is the same unattributable
/// bump (core refuses blank sale ids at ticket creation, so a blank
/// here is corrupt), not a frame with a blank identity field.
#[test]
fn line_bump_with_blank_sale_id_publishes_nothing() {
    for sale_id in ["", "   ", "\t"] {
        assert!(
            kds_line_bumped_uplink(
                &line_item(),
                Some(sale_id.to_string()),
                Some("tablet-7".to_string()),
                "2026-12-30T05:05:01Z".to_string(),
            )
            .is_none(),
            "sale_id {sale_id:?} must publish no uplink frame"
        );
    }
}

/// A padded parent sale id is normalised before it travels, so the
/// frame names the sale peers hold rather than a padded spelling no
/// row exact-matches.
#[test]
fn line_bump_padded_sale_id_is_normalised() {
    let json = kds_line_bumped_uplink(
        &line_item(),
        Some("  sale-1  ".to_string()),
        Some("tablet-7".to_string()),
        "2026-12-30T05:05:01Z".to_string(),
    )
    .expect("padded sale id still attributes the bump");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["sale_id"], "sale-1");
}

/// An unprovisioned bumper does not block the bump: `bumped_by` is
/// audit display only, so the frame publishes with it null.
#[test]
fn line_bump_without_terminal_publishes_null_bumper() {
    let json = kds_line_bumped_uplink(
        &line_item(),
        Some("sale-1".to_string()),
        None,
        "2026-12-30T05:05:01Z".to_string(),
    )
    .expect("line bump publishes without a bumper");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["bumped_by"], serde_json::Value::Null);
    assert_eq!(v["sale_id"], "sale-1");
}

/// The bumper is the cached terminal identity, which can hold a
/// legacy provisioning row verbatim (padded, blank, or garbled):
/// peers bind the claimed bumper exactly, so a padded spelling must
/// travel trimmed and a blank/garbled one as absent — the same
/// normalisation the desktop producer and the table-lease doors
/// apply — while the ready frame itself still publishes.
#[test]
fn ready_bumper_is_normalised_terminal_identity() {
    for (cached, expected) in [
        ("  tablet-7  ", serde_json::json!("tablet-7")),
        ("", serde_json::Value::Null),
        ("   ", serde_json::Value::Null),
        ("tablet-7\u{7}", serde_json::Value::Null),
    ] {
        let json = kds_status_uplink(
            &order("ready"),
            Some(cached.to_string()),
            "2026-12-30T05:05:01Z".into(),
        )
        .expect("ready publishes regardless of bumper spelling");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["bumped_by"], expected, "cached {cached:?}");
    }
}

/// Same cached-identity rule on the line-bump frame: padded bumper
/// trimmed, blank/garbled absent, bump still publishes (the bumper
/// is audit attribution, never a gate on the bump).
#[test]
fn line_bump_bumper_is_normalised_terminal_identity() {
    for (cached, expected) in [
        ("  tablet-7  ", serde_json::json!("tablet-7")),
        ("", serde_json::Value::Null),
        ("   ", serde_json::Value::Null),
        ("tablet-7\u{7}", serde_json::Value::Null),
    ] {
        let json = kds_line_bumped_uplink(
            &line_item(),
            Some("sale-1".to_string()),
            Some(cached.to_string()),
            "2026-12-30T05:05:01Z".into(),
        )
        .expect("attributable line bump publishes regardless of bumper spelling");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["bumped_by"], expected, "cached {cached:?}");
    }
}

/// The ticket and sale identities a status frame carries are matched
/// verbatim by every peer, so a legacy row holding padded spellings
/// must publish the trimmed identities peers hold — the same
/// normalisation the bumper and the line-bump sale already get —
/// instead of a frame that exact-matches nothing while the local
/// transition answers Ok.
#[test]
fn status_frame_carried_identities_are_normalised() {
    for status in ["ready", "preparing"] {
        let mut o = order(status);
        o.id = "  kds-1  ".to_string();
        o.sale_id = "  sale-1  ".to_string();
        let json = kds_status_uplink(&o, Some("tablet-7".into()), "2026-12-30T05:05:01Z".into())
            .expect("padded carried identities still publish");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["kds_order_id"], "kds-1", "status {status}");
        assert_eq!(v["sale_id"], "sale-1", "status {status}");
    }
}

/// A blank or garbled ticket/sale identity names no ticket a peer
/// holds: publish nothing rather than a frame carrying an identity
/// every peer refuses or exact-matches against a phantom blank row.
#[test]
fn status_frame_with_blank_or_garbled_carried_identity_publishes_nothing() {
    for (id, sale_id) in [
        ("", "sale-1"),
        ("   ", "sale-1"),
        ("kds-1\u{7}", "sale-1"),
        ("kds-1", ""),
        ("kds-1", "   "),
        ("kds-1", "sale-1\u{7}"),
    ] {
        let mut o = order("ready");
        o.id = id.to_string();
        o.sale_id = sale_id.to_string();
        assert!(
            kds_status_uplink(&o, Some("tablet-7".into()), "2026-12-30T05:05:01Z".into()).is_none(),
            "id {id:?} sale_id {sale_id:?} must publish no uplink frame"
        );
    }
}

/// Same carried-identity rule on the line bump: the (ticket, line)
/// pair peers scope the bump by travels trimmed, so a legacy padded
/// row still moves the line on peer boards.
#[test]
fn line_bump_carried_identities_are_normalised() {
    let mut item = line_item();
    item.id = "  line-9  ".to_string();
    item.kds_order_id = "  kds-1  ".to_string();
    let json = kds_line_bumped_uplink(
        &item,
        Some("sale-1".to_string()),
        Some("tablet-7".to_string()),
        "2026-12-30T05:05:01Z".to_string(),
    )
    .expect("padded carried identities still publish");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["kds_order_id"], "kds-1");
    assert_eq!(v["line_item_id"], "line-9");
}

/// A blank/garbled ticket or line identity, or a garbled sale
/// identity, is the same unattributable bump as a missing parent:
/// nothing publishes.
#[test]
fn line_bump_with_blank_or_garbled_carried_identity_publishes_nothing() {
    for (line_id, order_id, sale_id) in [
        ("", "kds-1", "sale-1"),
        ("line-9\u{7}", "kds-1", "sale-1"),
        ("line-9", "   ", "sale-1"),
        ("line-9", "kds-1\u{7}", "sale-1"),
        ("line-9", "kds-1", "sale-1\u{7}"),
    ] {
        let mut item = line_item();
        item.id = line_id.to_string();
        item.kds_order_id = order_id.to_string();
        assert!(
            kds_line_bumped_uplink(
                &item,
                Some(sale_id.to_string()),
                Some("tablet-7".to_string()),
                "2026-12-30T05:05:01Z".to_string(),
            )
            .is_none(),
            "line {line_id:?} order {order_id:?} sale {sale_id:?} must publish nothing"
        );
    }
}

/// The bump target is judged like the table status beside it: core's
/// line writer mints only the `KdsStatus` vocabulary and every peer's
/// receive door refuses anything else, so a row carrying an unknown,
/// blank, padded, or garbled `item_status` -- a legacy or
/// discovery-ingested row no door reconciled -- publishes nothing
/// rather than a frame every peer refuses while the local bump
/// answers Ok. Every vocabulary status still publishes verbatim,
/// including the same-state spellings the writer answers Ok for.
#[test]
fn line_bump_with_unknown_to_status_publishes_nothing() {
    for status in ["pending", "preparing", "ready", "served", "cancelled"] {
        let mut item = line_item();
        item.item_status = status.to_string();
        let json = kds_line_bumped_uplink(
            &item,
            Some("sale-1".to_string()),
            Some("tablet-7".to_string()),
            "2026-12-30T05:05:01Z".to_string(),
        )
        .unwrap_or_else(|| panic!("to_status {status} must publish an uplink frame"));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["to_status"], status);
    }
    for status in ["", "   ", " ready ", "READY", "done", "ready\u{7}"] {
        let mut item = line_item();
        item.item_status = status.to_string();
        assert!(
            kds_line_bumped_uplink(
                &item,
                Some("sale-1".to_string()),
                Some("tablet-7".to_string()),
                "2026-12-30T05:05:01Z".to_string(),
            )
            .is_none(),
            "to_status {status:?} must publish no uplink frame"
        );
    }
}

/// The ready frame's informational fields get the same believability
/// judgement every other KDS door applies: a non-positive
/// `display_number` (daily counter from 1, or `None` legacy) and a
/// blank, garbled, pre-floor, or far-future `ready_at` are shapes the
/// placed/discovered doors refuse as implausible, so the producer must
/// not emit them verbatim for a consumer to trust. Like a garbled
/// bumper, they publish as absent -- the transition itself still
/// reaches peers, who apply it by ticket identity. A believable stamp
/// publishes in the canonical spelling peers store and compare as
/// text, not an offset spelling that sorts on the wrong side.
#[test]
fn ready_frame_unbelievable_display_and_stamp_publish_as_absent() {
    for display_number in [Some(0), Some(-3)] {
        let mut o = order("ready");
        o.display_number = display_number;
        let json = kds_status_uplink(&o, None, "2026-12-30T05:05:01Z".into())
            .expect("ready transition still publishes");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            v["display_number"],
            serde_json::Value::Null,
            "display_number {display_number:?} must publish as absent"
        );
        assert_eq!(v["kds_order_id"], "kds-1");
    }
    for ready_at in [
        "",
        "   ",
        "not-a-stamp",
        "1999-12-31T23:59:59Z",
        "9999-01-01T00:00:00Z",
    ] {
        let mut o = order("ready");
        o.ready_at = Some(ready_at.to_string());
        let json = kds_status_uplink(&o, None, "2026-12-30T05:05:01Z".into())
            .expect("ready transition still publishes");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            v["ready_at"],
            serde_json::Value::Null,
            "ready_at {ready_at:?} must publish as absent"
        );
    }
    // 05:05 UTC spelled at +07:00: same instant, canonical on the wire.
    let mut o = order("ready");
    o.ready_at = Some("2026-12-30T12:05:00+07:00".to_string());
    let json = kds_status_uplink(&o, None, "2026-12-30T05:05:01Z".into())
        .expect("ready transition publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["ready_at"], "2026-12-30T05:05:00.000Z");
    assert_eq!(v["display_number"], 42);
}

/// The whole row rides the status frame, and its geometry is the one
/// carried field that can break the frame itself: JSON has no
/// non-finite number, so `serde_json` spells a NaN or infinite
/// `pos_x`/`pos_y`/`width`/`height` as `null`, and every peer's
/// `Table` deserialisation then refuses the frame whole -- the
/// transition never lands while the local door answered Ok. Core's
/// create/update/discovery doors refuse non-finite geometry
/// (TBL-08), but the status/assign/release doors carry a legacy
/// row's geometry through unjudged, so the producer withholds the
/// frame like the inconsistent pair above rather than inventing
/// geometry no edit committed. Finite geometry outside the
/// discovery bounds still publishes verbatim, as do a blank name
/// and a negative capacity: the status receivers judge only the
/// stamp and the (status, sale link) pair and core writes only
/// those fields, so those shapes are discovery's judgement, not
/// this frame's -- withholding them would lose a transition every
/// peer would have applied.
#[test]
fn table_status_with_non_finite_geometry_publishes_nothing() {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        for field in 0..4 {
            let mut t = table();
            match field {
                0 => t.pos_x = bad,
                1 => t.pos_y = bad,
                2 => t.width = bad,
                _ => t.height = bad,
            }
            assert!(
                table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string()).is_none(),
                "geometry field {field} = {bad} must publish nothing"
            );
        }
    }
    let mut t = table();
    t.pos_x = 150.0;
    t.pos_y = -5.0;
    t.width = 1.0;
    t.height = 0.0;
    t.capacity = -1;
    t.name = String::new();
    let json = table_status_uplink(&t, "2026-12-30T05:05:01Z".to_string())
        .expect("finite out-of-bounds geometry still publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["table"]["pos_x"], 150.0);
    assert_eq!(v["table"]["width"], 1.0);
    assert_eq!(v["table"]["capacity"], -1);
    assert_eq!(v["table"]["status"], "occupied");
}

/// The line-bump builder judges `occurred_at` itself, like the
/// desktop line-bump builder: it is a required stamp with no absent
/// spelling, and reconnect consumers order replayed KDS events
/// against the snapshot `generated_at` as text, so a blank, padded,
/// garbled, pre-floor, or far-future stamp must publish nothing
/// rather than a frame discarded as already-applied or replayed on
/// the wrong side there while the local bump answers Ok. A
/// believable stamp publishes in the canonical spelling, not an
/// offset spelling that sorts on the wrong side. The caller minting
/// `Utc::now` first does not excuse the seam.
#[test]
fn line_bump_occurred_at_is_judged_in_the_builder() {
    let json = kds_line_bumped_uplink(
        &line_item(),
        Some("sale-1".to_string()),
        Some("tablet-7".to_string()),
        "2026-12-30T12:05:01+07:00".to_string(),
    )
    .expect("line bump with a believable stamp still publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
    for occurred_at in [
        "",
        "   ",
        "not-a-timestamp",
        " 2026-12-30T05:05:01Z ",
        "2026-12-30T05:05:01Z\u{7}",
        "1970-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    ] {
        assert!(
            kds_line_bumped_uplink(
                &line_item(),
                Some("sale-1".to_string()),
                Some("tablet-7".to_string()),
                occurred_at.to_string(),
            )
            .is_none(),
            "line bump occurred_at {occurred_at:?} must publish no frame"
        );
    }
}

/// The status builder judges `occurred_at` itself, like the desktop
/// status builder and the line-bump builder below: it is a required
/// stamp with no absent spelling on either arm. Desktop and mobile
/// recall receivers refuse an unbelievable stamp whole (and the
/// desktop defers its re-broadcast), and reconnect consumers order
/// replayed KDS events against the snapshot `generated_at` as text,
/// so a blank, padded, garbled, pre-floor, or far-future stamp must
/// publish nothing on the ready arm or the recall arm rather than a
/// frame every peer refuses -- or replays on the wrong side -- while
/// the local transition answers Ok. A believable stamp publishes in
/// the canonical spelling, not an offset spelling that sorts on the
/// wrong side. The caller minting `Utc::now` first does not excuse
/// the seam.
#[test]
fn status_occurred_at_is_judged_in_the_builder() {
    for status in ["ready", "preparing", "pending"] {
        let json = kds_status_uplink(
            &order(status),
            Some("tablet-7".to_string()),
            "2026-12-30T12:05:01+07:00".to_string(),
        )
        .unwrap_or_else(|| panic!("status {status} with a believable stamp still publishes"));
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(
            v["occurred_at"], "2026-12-30T05:05:01.000Z",
            "status {status}"
        );
        for occurred_at in [
            "",
            "   ",
            "not-a-timestamp",
            " 2026-12-30T05:05:01Z ",
            "2026-12-30T05:05:01Z\u{7}",
            "1970-01-01T00:00:00Z",
            "2999-01-01T00:00:00Z",
        ] {
            assert!(
                kds_status_uplink(
                    &order(status),
                    Some("tablet-7".to_string()),
                    occurred_at.to_string(),
                )
                .is_none(),
                "status {status} occurred_at {occurred_at:?} must publish no frame"
            );
        }
    }
}

/// The table-status builder judges `occurred_at` itself, like the
/// desktop table-status builder and the KDS builders above: it is a
/// required stamp with no absent spelling, and peers store it as the
/// row `updated_at` under a freshness rule, so a blank, padded,
/// garbled, pre-floor, or far-future stamp must publish nothing
/// rather than a frame gated peers refuse whole -- or an ungated
/// peer wedges on, beating every later legitimate transition --
/// while the local transition answers Ok. A believable stamp
/// publishes in the canonical spelling, not an offset spelling that
/// sorts on the wrong side. The caller minting `Utc::now` first
/// does not excuse the seam.
#[test]
fn table_status_occurred_at_is_judged_in_the_builder() {
    let json = table_status_uplink(&table(), "2026-12-30T12:05:01+07:00".to_string())
        .expect("table status with a believable stamp still publishes");
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(v["occurred_at"], "2026-12-30T05:05:01.000Z");
    for occurred_at in [
        "",
        "   ",
        "not-a-timestamp",
        " 2026-12-30T05:05:01Z ",
        "2026-12-30T05:05:01Z\u{7}",
        "1970-01-01T00:00:00Z",
        "2999-01-01T00:00:00Z",
    ] {
        assert!(
            table_status_uplink(&table(), occurred_at.to_string()).is_none(),
            "table status occurred_at {occurred_at:?} must publish no frame"
        );
    }
}
