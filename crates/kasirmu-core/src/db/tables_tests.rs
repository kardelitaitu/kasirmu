use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn dummy_table(id: &str) -> Table {
    Table {
        id: id.into(),
        name: format!("Table {id}"),
        capacity: 4,
        pos_x: 10.0,
        pos_y: 20.0,
        shape: "circle".into(),
        width: 10.0,
        height: 10.0,
        status: "available".into(),
        active_sale_id: None,
        section: "Main".into(),
        active: true,
        sort_order: 0,
        created_at: String::default(),
        updated_at: String::default(),
    }
}

#[test]
fn create_and_get_table() {
    let conn = fresh();
    let s = store(&conn);
    let t = s.create_table(&dummy_table("t1")).unwrap();
    assert_eq!(t.name, "Table t1");
    assert_eq!(t.status, "available");
    let fetched = s.get_table("t1").unwrap().unwrap();
    assert_eq!(fetched.id, "t1");
}

#[test]
fn list_tables_empty() {
    let conn = fresh();
    let s = store(&conn);
    assert!(s.list_tables(None).unwrap().is_empty());
}

#[test]
fn list_tables_filters_section() {
    let conn = fresh();
    let s = store(&conn);
    let mut a = dummy_table("a");
    a.section = "Patio".into();
    let mut b = dummy_table("b");
    b.section = "Main".into();
    s.create_table(&a).unwrap();
    s.create_table(&b).unwrap();
    let patio = s.list_tables(Some("Patio")).unwrap();
    assert_eq!(patio.len(), 1);
    assert_eq!(patio[0].id, "a");
}

#[test]
fn update_table_mutates() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.name = "Original".into();
    s.create_table(&t).unwrap();
    t.name = "Updated".into();
    let updated = s.update_table(&t).unwrap();
    assert_eq!(updated.name, "Updated");
}

#[test]
fn delete_table_removes() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    s.delete_table("t1").unwrap();
    assert!(s.get_table("t1").unwrap().is_none());
}

#[test]
fn delete_table_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.delete_table("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn update_table_status_works() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    // Plain status transitions (not `occupied`) work without a sale link.
    let t = s.update_table_status("t1", "cleaning").unwrap();
    assert_eq!(t.status, "cleaning");
    let t = s.update_table_status("t1", "available").unwrap();
    assert_eq!(t.status, "available");
}

// ── TBL-01: occupied requires an active sale ──────────────────

#[test]
fn occupy_without_sale_rejected() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let err = s.update_table_status("t1", "occupied").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, message } if field == "status" && message.contains("active sale"))
    );
    // The status must be untouched after the rejection.
    let t = s.get_table("t1").unwrap().unwrap();
    assert_eq!(t.status, "available");
}

#[test]
fn occupy_with_active_sale_allowed() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    let t = s.assign_table_order("t1", &sale.id).unwrap();
    assert_eq!(t.status, "occupied");
    // Re-asserting occupied on an already-occupied table stays valid.
    let again = s.update_table_status("t1", "occupied").unwrap();
    assert_eq!(again.status, "occupied");
    assert_eq!(again.active_sale_id, Some(sale.id.clone()));
}

#[test]
fn occupy_missing_table_returns_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.update_table_status("nope", "occupied").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

// ── TBL-04: delete lifecycle protection ───────────────────────

#[test]
fn delete_occupied_table_rejected() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.assign_table_order("t1", &sale.id).unwrap();
    let err = s.delete_table("t1").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, message } if field == "status" && message.contains("deactivate"))
    );
    assert!(s.get_table("t1").unwrap().is_some());
}

#[test]
fn delete_reserved_table_rejected() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    s.update_table_status("t1", "reserved").unwrap();
    let err = s.delete_table("t1").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn delete_table_with_active_sale_link_rejected() {
    let conn = fresh();
    let s = store(&conn);
    // Build "not occupied or reserved, but still linked to an active sale" —
    // the state `delete_table` must refuse. This used to be reached by
    // assigning a sale and then resetting the status to `available`, because
    // `update_table_status` cleared the status and left the link; that
    // constructor is now refused (TBL-STATUS-LEAVES-STALE-SALE-LINK-01), so the
    // torn row is written directly. It is still a shape a legacy or imported
    // database can hold, which is what the delete guard is for.
    s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.assign_table_order("t1", &sale.id).unwrap();
    conn.execute("UPDATE tables SET status = 'available' WHERE id = 't1'", [])
        .unwrap();
    let linked = s.get_table("t1").unwrap().unwrap();
    assert_eq!(linked.status, "available");
    assert_eq!(linked.active_sale_id, Some(sale.id.clone()));
    let err = s.delete_table("t1").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

#[test]
fn delete_free_table_still_allowed() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    s.update_table_status("t1", "cleaning").unwrap();
    s.delete_table("t1").unwrap();
    assert!(s.get_table("t1").unwrap().is_none());
}

// ── TBL-08: geometry validation ───────────────────────────────

#[test]
fn create_table_nan_geometry_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.pos_x = f64::NAN;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "pos_x"));
}

#[test]
fn create_table_negative_geometry_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.pos_y = -5.0;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "pos_y"));
}

#[test]
fn create_table_out_of_bounds_geometry_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.width = 120.0;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "width"));
}

#[test]
fn create_table_tiny_geometry_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.height = 1.0;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "width"));
}

#[test]
fn create_table_zero_geometry_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.width = 0.0;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));
}

#[test]
fn update_table_geometry_validated() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    s.create_table(&t).unwrap();
    t.width = 150.0;
    let err = s.update_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "width"));
    t.width = 10.0;
    t.height = 0.0;
    let err = s.update_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }));
}

#[test]
fn assign_and_release() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    // Create a sale to link.
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    let t = s.assign_table_order("t1", &sale.id).unwrap();
    assert_eq!(t.status, "occupied");
    assert_eq!(t.active_sale_id, Some(sale.id.clone()));
    let released = s.release_table("t1").unwrap();
    assert_eq!(released.status, "cleaning");
    assert!(released.active_sale_id.is_none());
}

#[test]
fn list_sections_returns_distinct() {
    let conn = fresh();
    let s = store(&conn);
    let mut a = dummy_table("a");
    a.section = "Patio".into();
    let mut b = dummy_table("b");
    b.section = "Patio".into();
    let mut c = dummy_table("c");
    c.section = "Bar".into();
    s.create_table(&a).unwrap();
    s.create_table(&b).unwrap();
    s.create_table(&c).unwrap();
    let sections = s.list_sections().unwrap();
    assert_eq!(sections.len(), 2);
    assert!(sections.contains(&"Bar".to_string()));
    assert!(sections.contains(&"Patio".to_string()));
}

#[test]
fn get_table_not_found() {
    let conn = fresh();
    let s = store(&conn);
    assert!(s.get_table("nope").unwrap().is_none());
}

// ── Additional edge-case tests ─────────────────────────────────

#[test]
fn update_table_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.update_table(&dummy_table("nonexistent")).unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "table"));
}

#[test]
fn update_table_status_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.update_table_status("nope", "occupied").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn assign_table_order_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.assign_table_order("nope", "sale-1").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn release_table_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.release_table("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn create_table_with_empty_id_generates_uuid() {
    let conn = fresh();
    let s = store(&conn);
    let t = s.create_table(&dummy_table("")).unwrap();
    assert_ne!(t.id, "");
    assert_ne!(t.id, "");
}

#[test]
fn list_tables_ordered_by_sort_order_name() {
    let conn = fresh();
    let s = store(&conn);
    let mut a = dummy_table("a");
    a.name = "Z Table".into();
    a.sort_order = 2;
    let mut b = dummy_table("b");
    b.name = "A Table".into();
    b.sort_order = 1;
    let mut c = dummy_table("c");
    c.name = "B Table".into();
    c.sort_order = 1;
    s.create_table(&a).unwrap();
    s.create_table(&b).unwrap();
    s.create_table(&c).unwrap();

    let tables = s.list_tables(None).unwrap();
    assert_eq!(tables.len(), 3);
    // ORDER BY sort_order, name: b (1,A), c (1,B), a (2,Z)
    assert_eq!(tables[0].id, "b");
    assert_eq!(tables[1].id, "c");
    assert_eq!(tables[2].id, "a");
}

#[test]
fn list_tables_excludes_inactive() {
    let conn = fresh();
    let s = store(&conn);
    let mut active = dummy_table("active");
    active.active = true;
    let mut inactive = dummy_table("inactive");
    inactive.active = false;
    s.create_table(&active).unwrap();
    s.create_table(&inactive).unwrap();

    let tables = s.list_tables(None).unwrap();
    assert_eq!(tables.len(), 1);
    assert_eq!(tables[0].id, "active");
}

#[test]
fn list_sections_excludes_empty() {
    let conn = fresh();
    let s = store(&conn);
    let mut a = dummy_table("a");
    a.section = "Main".into();
    let mut b = dummy_table("b");
    b.section = String::default();
    s.create_table(&a).unwrap();
    s.create_table(&b).unwrap();

    let sections = s.list_sections().unwrap();
    assert_eq!(sections.len(), 1);
    assert_eq!(sections[0], "Main");
}

// ── Validation tests ────────────────────────────────────────

#[test]
fn create_table_empty_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.name = String::default();
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_table_whitespace_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.name = "   ".into();
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_table_negative_capacity_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    t.capacity = -1;
    let err = s.create_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "capacity"));
}

#[test]
fn update_table_empty_name_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    s.create_table(&t).unwrap();
    t.name = String::default();
    let err = s.update_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn update_table_negative_capacity_rejected() {
    let conn = fresh();
    let s = store(&conn);
    let mut t = dummy_table("t1");
    s.create_table(&t).unwrap();
    t.capacity = -5;
    let err = s.update_table(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "capacity"));
}

#[test]
fn update_table_status_invalid_rejected() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let err = s.update_table_status("t1", "invalid_status").unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "status"));
}

// ── C18 P1.12: the write and its read-back share the caller's transaction ──

/// A rolled-back caller leaves the table exactly as it was. A version that
/// committed its own UPDATE would leave it `occupied` and fail here.
#[test]
fn assign_table_order_joins_a_caller_transaction() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("tbl-rb")).unwrap();

    // `active_sale_id` carries a real FK to `sales(id)`, so the sale must exist
    // (a fake id trips the constraint, as the neighbouring test notes).
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn).assign_table_order("tbl-rb", &sale.id).unwrap();
    let inside: String = tx
        .query_row("SELECT status FROM tables WHERE id = 'tbl-rb'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        inside, "occupied",
        "visible inside the caller's transaction"
    );
    tx.rollback().unwrap();

    let after: String = conn
        .query_row("SELECT status FROM tables WHERE id = 'tbl-rb'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        after, "available",
        "a rolled-back caller must not occupy the table"
    );
}

/// Same for the release half.
#[test]
fn release_table_joins_a_caller_transaction() {
    let conn = fresh();
    let s = store(&conn);
    // Seat through the assign door: a table can no longer be created
    // already occupied (TBL-01), so the fixture takes the real path.
    s.create_table(&dummy_table("tbl-rb2")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.assign_table_order("tbl-rb2", &sale.id).unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn).release_table("tbl-rb2").unwrap();
    tx.rollback().unwrap();

    let after: String = conn
        .query_row("SELECT status FROM tables WHERE id = 'tbl-rb2'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        after, "occupied",
        "a rolled-back caller must not release the table"
    );
}

/// The autocommit arm still persists and closes its own transaction.
#[test]
fn assign_table_order_still_commits_in_autocommit() {
    let conn = fresh();
    store(&conn).create_table(&dummy_table("tbl-auto")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    store(&conn).create_sale(&sale).unwrap();
    let t = store(&conn)
        .assign_table_order("tbl-auto", &sale.id)
        .unwrap();
    assert_eq!(t.status, "occupied");
    assert!(conn.is_autocommit(), "the owned transaction must be closed");
}
/// An ISO-8601 millisecond stamp `offset_secs` away from now, in the same shape
/// every table writer uses for `updated_at`.
fn stamp(offset_secs: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::seconds(offset_secs))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

#[test]
fn apply_remote_table_status_records_a_newer_transition() {
    let conn = fresh();
    let s = store(&conn);
    let created = s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    let occurred_at = stamp(60);
    let mut remote = created.clone();
    remote.status = "occupied".into();
    remote.active_sale_id = Some(sale.id.clone());
    let applied = s
        .apply_remote_table_status(&remote, &occurred_at)
        .unwrap()
        .expect("a newer transition applies");
    assert_eq!(applied.status, "occupied");
    assert_eq!(applied.active_sale_id.as_deref(), Some(sale.id.as_str()));
    assert_eq!(applied.updated_at, occurred_at);
    let reread = s.get_table("t1").unwrap().unwrap();
    assert_eq!(reread.status, "occupied");
    assert_eq!(reread.updated_at, occurred_at);
}

/// A peer with a broken clock — or a hostile one — must not be able to park a
/// table's freshness in the far future. The wire timestamp is otherwise stored
/// verbatim, and every later local or remote transition then loses the
/// `occurred_at > updated_at` comparison, freezing that table forever.
#[test]
fn apply_remote_table_status_does_not_let_a_future_stamp_freeze_the_table() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let mut remote = dummy_table("t1");
    remote.status = "occupied".into();

    let forged = "9999-01-01T00:00:00.000Z";
    let applied = s.apply_remote_table_status(&remote, forged).unwrap();
    assert!(
        applied.is_some(),
        "the transition itself is legitimate and must not be dropped"
    );
    let stored = s.get_table("t1").unwrap().unwrap();
    assert!(
        stored.updated_at.as_str() < "9999-01-01T00:00:00.000Z",
        "a wire timestamp must not be stored a century ahead, got {}",
        stored.updated_at
    );

    let mut later = stored.clone();
    later.status = "reserved".into();
    let follow_up = s
        .apply_remote_table_status(&later, &stamp(1))
        .unwrap()
        .expect("a legitimate later transition must still apply");
    assert_eq!(follow_up.status, "reserved");
}

/// The clamp must beat the stamp already on the row, not merely equal it.
///
/// MEASURED 2026-12-24 as a nextest `flaky` (two retries before it passed): the forged
/// stamp clamps to `now` at millisecond precision, and `create_table` had stored `now` in
/// the very same millisecond, so the freshness comparison answered `None` and this test's
/// `applied.is_some()` failed. The property asserted here is the fix's contract, and it is
/// clock-independent: the second clamp is asked to beat the first clamp's own output.
#[test]
fn a_clamped_remote_stamp_stays_strictly_ahead_of_the_stored_one() {
    // A floor two hours ahead of this device's clock FORCES the clamp to fire (the forged
    // stamp is clamped to "now", which is then behind the floor), so the assertion does not
    // depend on two clock reads landing in different milliseconds.
    let floor = (chrono::Utc::now() + chrono::Duration::hours(2))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let clamped = Store::bounded_remote_timestamp_at("9999-01-01T00:00:00.000Z", &floor);
    let clamped_at = chrono::DateTime::parse_from_rfc3339(&clamped).unwrap();
    let floor_at = chrono::DateTime::parse_from_rfc3339(&floor).unwrap();
    assert!(
        clamped_at > floor_at,
        "a clamped stamp must be strictly newer than the stored one, got {clamped} vs floor {floor}"
    );
}

/// The end-to-end shape of the same flake: the transition applies every time, not only
/// when the clock has ticked between the table's creation and the forged arrival.
#[test]
fn a_future_stamp_applies_every_time_even_within_one_millisecond() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let mut remote = dummy_table("t1");
    remote.status = "occupied".into();
    for attempt in 0..8 {
        let applied = s
            .apply_remote_table_status(&remote, "9999-01-01T00:00:00.000Z")
            .unwrap();
        assert!(
            applied.is_some(),
            "attempt {attempt} dropped a legitimate transition because the clamp tied the stored stamp"
        );
    }
}

/// The stamps come from three producers in three SHAPES (millis + `Z`, nanos + `+00:00`,
/// whole seconds), and a lexicographic comparison agrees with time only within one shape.
/// This pins the mixed-precision case: a whole-second stored row must not swallow a later
/// sub-second transition in the SAME second.
///
/// MEASURED as RED before the parse-based comparison: `"...06:00:00.500000000+00:00"` sorts
/// BEFORE `"...06:00:00Z"` as text (`'.' < 'Z'`), so the guard answered `None`.
#[test]
fn a_whole_second_stored_stamp_does_not_swallow_a_later_sub_second_transition() {
    let conn = fresh();
    let s = store(&conn);
    let _ = s.create_table(&dummy_table("t1")).unwrap();
    conn.execute(
        "UPDATE tables SET updated_at = '2026-12-24T06:00:00Z' WHERE id = 't1'",
        [],
    )
    .unwrap();
    let mut remote = dummy_table("t1");
    remote.status = "occupied".into();
    remote.updated_at = "2026-12-24T06:00:00.500000000+00:00".into();
    let applied = s
        .apply_remote_table_status(&remote, "2026-12-24T06:00:00.500000000+00:00")
        .unwrap();
    assert!(
        applied.is_some(),
        "a transition 500 ms into the stored second must apply"
    );
    assert_eq!(s.get_table("t1").unwrap().unwrap().status, "occupied");
}

/// The offset shape: `13:00:00+07:00` is the same instant as `06:00:00Z`, and it sorts
/// AFTER `06:00:01Z` as text. As an instant it is EARLIER, so the transition must be
/// refused -- a stale peer clock in a non-Z offset must not roll a newer local row back.
#[test]
fn a_stale_stamp_in_a_non_utc_offset_does_not_roll_the_row_back() {
    let conn = fresh();
    let s = store(&conn);
    let _ = s.create_table(&dummy_table("t1")).unwrap();
    conn.execute(
        "UPDATE tables SET updated_at = '2026-12-24T06:00:01Z' WHERE id = 't1'",
        [],
    )
    .unwrap();
    let mut remote = dummy_table("t1");
    remote.status = "occupied".into();
    remote.updated_at = "2026-12-24T13:00:00+07:00".into();
    let applied = s
        .apply_remote_table_status(&remote, "2026-12-24T13:00:00+07:00")
        .unwrap();
    assert!(
        applied.is_none(),
        "13:00+07:00 is 06:00Z, one second BEFORE the stored row"
    );
    assert_eq!(s.get_table("t1").unwrap().unwrap().status, "available");
}

/// A snapshot row is compared the same way: the discovered-tables path must not adopt an
/// older row just because its text sorts later.
#[test]
fn apply_discovered_tables_compares_instants_not_text() {
    let conn = fresh();
    let s = store(&conn);
    let _ = s.create_table(&dummy_table("t1")).unwrap();
    conn.execute(
        "UPDATE tables SET updated_at = '2026-12-24T06:00:01Z' WHERE id = 't1'",
        [],
    )
    .unwrap();
    let mut stale = dummy_table("t1");
    stale.name = "Stale by text".into();
    stale.updated_at = "2026-12-24T13:00:00+07:00".into();
    let applied = s.apply_discovered_tables(&[stale]).unwrap();
    assert_eq!(applied, 0, "the snapshot is one second older than the row");
    assert_eq!(s.get_table("t1").unwrap().unwrap().name, "Table t1");
}

#[test]
fn apply_remote_table_status_ignores_a_stale_or_replayed_transition() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let local = s.update_table_status("t1", "reserved").unwrap();
    let mut remote = local.clone();
    remote.status = "available".into();
    let earlier = stamp(-60);
    let stale = s.apply_remote_table_status(&remote, &earlier).unwrap();
    assert!(
        stale.is_none(),
        "a delayed LAN line must not roll the floor plan back"
    );
    let replay = s
        .apply_remote_table_status(&remote, &local.updated_at)
        .unwrap();
    assert!(replay.is_none(), "a replayed line must not be re-applied");
    let after = s.get_table("t1").unwrap().unwrap();
    assert_eq!(after.status, "reserved");
    assert_eq!(after.updated_at, local.updated_at);
}

#[test]
fn apply_remote_table_status_ignores_an_unknown_table() {
    let conn = fresh();
    let s = store(&conn);
    let mut remote = dummy_table("ghost");
    remote.status = "occupied".into();
    remote.active_sale_id = Some("sale-1".into());
    let applied = s.apply_remote_table_status(&remote, &stamp(60)).unwrap();
    assert!(
        applied.is_none(),
        "creation must travel with discovery, not with a status line"
    );
    assert!(s.get_table("ghost").unwrap().is_none());
}

#[test]
fn apply_remote_table_status_rejects_an_unknown_status() {
    let conn = fresh();
    let s = store(&conn);
    let created = s.create_table(&dummy_table("t1")).unwrap();
    let mut remote = created.clone();
    remote.status = "on_fire".into();
    let err = s
        .apply_remote_table_status(&remote, &stamp(60))
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "unexpected: {err:?}"
    );
    assert_eq!(s.get_table("t1").unwrap().unwrap().status, "available");
}

/// LAN-01 follow-up (1): a discovery snapshot older than a local edit must not
/// roll the floor plan back, while a newer snapshot is adopted and an unknown
/// table is created.
#[test]
fn apply_discovered_tables_creates_unknown_and_only_applies_newer_snapshots() {
    let conn = fresh();
    let s = store(&conn);
    let _ = s.create_table(&dummy_table("t1")).unwrap();
    let local = s.update_table_status("t1", "reserved").unwrap();

    // An older snapshot of t1 (stamped before the local edit) must lose.
    let mut stale = local.clone();
    stale.status = "available".into();
    stale.name = "Stale name".into();
    stale.updated_at = stamp(-60);
    let applied = s
        .apply_discovered_tables(&[stale, dummy_table("t2")])
        .unwrap();
    assert_eq!(applied, 1, "only the unknown table is created");
    let after = s.get_table("t1").unwrap().unwrap();
    assert_eq!(
        after.status, "reserved",
        "a stale snapshot must not roll the floor plan back"
    );
    assert_eq!(after.name, "Table t1");
    assert_eq!(s.get_table("t2").unwrap().unwrap().name, "Table t2");

    // A newer snapshot is adopted.
    let mut newer = local.clone();
    newer.status = "occupied".into();
    newer.updated_at = stamp(60);
    let applied = s.apply_discovered_tables(&[newer]).unwrap();
    assert_eq!(applied, 1);
    assert_eq!(s.get_table("t1").unwrap().unwrap().status, "occupied");
}

/// An UNSTAMPED snapshot may create a table it has never seen, but it must never
/// overwrite an existing row: it has no value the freshness guard can compare, and
/// treating it as "now" would let an older peer roll the local floor plan back.
///
/// Measured 2026-12-24 (RED before the guard): the local row's name came back
/// `"Unstamped wins"` with `updated_at = now`, i.e. the peer's guess overwrote a row
/// this terminal had written seconds earlier.
#[test]
fn an_unstamped_snapshot_creates_but_never_overwrites() {
    let conn = fresh();
    let s = store(&conn);
    let _ = s.create_table(&dummy_table("t1")).unwrap();
    // Age the local row by a minute: otherwise "now" can tie it in the same millisecond
    // and the test would pass without the guard (measured as a vacuous run 2026-12-24).
    conn.execute(
        "UPDATE tables SET updated_at = ?1 WHERE id = 't1'",
        rusqlite::params![stamp(-60)],
    )
    .unwrap();
    let local = s.get_table("t1").unwrap().unwrap();
    let mut unstamped = dummy_table("t1");
    unstamped.name = "Unstamped wins".into();
    unstamped.updated_at = String::default();
    let mut fresh_peer = dummy_table("t9");
    fresh_peer.updated_at = String::default();
    let applied = s.apply_discovered_tables(&[unstamped, fresh_peer]).unwrap();
    assert_eq!(applied, 1, "only the unknown table may be created");
    let after = s.get_table("t1").unwrap().unwrap();
    assert_eq!(
        after.name, local.name,
        "an unstamped snapshot must not overwrite a local row"
    );
    assert_eq!(after.updated_at, local.updated_at);
    assert_eq!(s.get_table("t9").unwrap().unwrap().name, "Table t9");
}

/// A snapshot with an empty `updated_at` is treated as "now", so it cannot
/// A malformed row rejects the whole batch, and the good rows it carried are not
/// applied until the batch is valid again.
#[test]
fn apply_discovered_tables_rejects_an_invalid_row_without_partial_apply() {
    let conn = fresh();
    let s = store(&conn);
    let mut good = dummy_table("t2");
    good.updated_at = stamp(60);
    let mut bad = dummy_table("t3");
    bad.status = "on_fire".into();
    bad.updated_at = stamp(60);
    let err = s.apply_discovered_tables(&[good.clone(), bad]).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "unexpected: {err:?}"
    );
    assert!(
        s.get_table("t2").unwrap().is_none(),
        "the batch must not partially apply when a row is invalid"
    );
    let applied = s.apply_discovered_tables(&[good]).unwrap();
    assert_eq!(applied, 1);
}

/// `TBL-ASSIGN-STEALS-OCCUPIED-TABLE-01`: the UPDATE set `status='occupied'`
/// and `active_sale_id` unconditionally, so seating a second party at a table
/// another sale already holds silently re-pointed the link. Sale A stayed open
/// with no table, sale B inherited A's table, and releasing it cleared B —
/// three tables' worth of confusion from one unguarded write, with no error
/// anywhere. A table already held by a DIFFERENT sale must be released first.
#[test]
fn assign_table_order_refuses_a_table_another_sale_holds() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let first = crate::Sale::from_cart(&cart).unwrap();
    let second = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&first).unwrap();
    s.create_sale(&second).unwrap();

    s.assign_table_order("t1", &first.id).unwrap();

    let err = s.assign_table_order("t1", &second.id).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "active_sale_id"),
        "seating a second sale at an occupied table must be refused, got {err:?}"
    );

    let table = s.get_table("t1").unwrap().unwrap();
    assert_eq!(table.status, "occupied");
    assert_eq!(
        table.active_sale_id.as_deref(),
        Some(first.id.as_str()),
        "the first sale must keep the table"
    );

    // Releasing frees it for the second sale — the documented way to move it.
    s.release_table("t1").unwrap();
    let table = s.assign_table_order("t1", &second.id).unwrap();
    assert_eq!(table.active_sale_id.as_deref(), Some(second.id.as_str()));
}

/// `TBL-STATUS-LEAVES-STALE-SALE-LINK-01`: TBL-01 forbids reaching `occupied`
/// without a sale, but nothing forbade LEAVING it. `update_table_status(id,
/// "available")` on a table an open sale holds cleared the status and kept
/// `active_sale_id`, producing a row that is simultaneously free and owned:
/// the floor plan showed it available, `delete_table` refused it as linked,
/// `assign_table_order` refused every other sale as held, and only
/// `release_table` could untangle it. Leaving `occupied` is what release
/// exists for, so the status verb must refuse it.
#[test]
fn update_table_status_refuses_to_free_a_table_an_open_sale_holds() {
    let conn = fresh();
    let s = store(&conn);
    s.create_table(&dummy_table("t1")).unwrap();
    let cart = crate::Cart::new("USD".parse().unwrap());
    let sale = crate::Sale::from_cart(&cart).unwrap();
    s.create_sale(&sale).unwrap();
    s.assign_table_order("t1", &sale.id).unwrap();

    for status in ["available", "cleaning", "reserved"] {
        let err = s.update_table_status("t1", status).unwrap_err();
        assert!(
            matches!(err, CoreError::Validation { field, .. } if field == "status"),
            "moving an occupied table to {status} must be refused, got {err:?}"
        );
    }

    let table = s.get_table("t1").unwrap().unwrap();
    assert_eq!(table.status, "occupied", "a refused change must not write");
    assert_eq!(table.active_sale_id.as_deref(), Some(sale.id.as_str()));

    // release_table is the door that clears both together.
    let released = s.release_table("t1").unwrap();
    assert_eq!(released.status, "cleaning");
    assert!(released.active_sale_id.is_none());
}
