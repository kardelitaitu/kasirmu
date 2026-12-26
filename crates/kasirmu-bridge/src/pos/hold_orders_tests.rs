//! Slice 28c tests for the held-cart / open-bill doors.
//!
//! Mounted at the foot of `hold_orders.rs` with `#[cfg(test)] #[path]`,
//! so `use super::*` resolves the five doors and DTOs directly. The
//! behavioural gate cases (workspace vertical, ghost ids, plain-hold
//! round-trips) live in `pos_tests.rs`; this file pins the fault arms
//! the slice27 measurement left uncovered in `hold_orders.rs` — the
//! `opening store db` and `store db lock` refusals every door carries,
//! the `tabs:changed` emit on the two mutating doors, and the
//! repository-fault posture — plus the permission and argument
//! refusals that must persist nothing.

use super::*;

use std::sync::{Arc, Mutex};

use crate::testing::TestBridge;

fn s28c_hold_args(bill_type: &str) -> HoldCartArgs {
    HoldCartArgs {
        label: "Table 5".into(),
        cart_data: r#"{"lines":[]}"#.into(),
        item_count: 1,
        total_minor: 500,
        currency: "USD".into(),
        bill_type: bill_type.into(),
        customer_name: None,
        deduction_location_id: None,
    }
}

/// Clone the session behind `from_token` onto `new_token` with the
/// given workspace type and store id, keeping the same user/role so
/// the permission gate is satisfied exactly as the original token
/// satisfies it.
fn s28c_clone_session(
    bridge: &TestBridge,
    from_token: &str,
    new_token: &str,
    type_key: &str,
    store_id: &str,
) {
    let mut session = bridge
        .sessions()
        .read()
        .unwrap()
        .get(from_token)
        .cloned()
        .expect("the source token resolves to a session");
    session.type_key = type_key.into();
    session.store_id = store_id.into();
    bridge
        .sessions()
        .write()
        .unwrap()
        .insert(new_token.into(), session);
}

/// A bridge whose token grants exactly SALES_PROCESS, plus a cloned
/// Restaurant POS session over the same store (`store-pin`, the store
/// `token_granting` binds). The restaurant session is the one that
/// passes every workspace gate, so a fault sweep over it reaches the
/// store open/lock on all five doors instead of stopping at a gate.
async fn s28c_sales_bridge() -> (TestBridge, String, String) {
    let bridge = TestBridge::new();
    let sales = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    s28c_clone_session(
        &bridge,
        &sales,
        "tok-restaurant",
        kasirmu_core::workspace_type::RESTAURANT_POS,
        "store-pin",
    );
    (bridge, sales, "tok-restaurant".into())
}

/// Every held-cart door, normalised to `Result<(), BridgeError>` so
/// one fault posture can be asserted across all of them. `id` is a
/// real held cart where the caller held one; under a fault that
/// precedes the row load it is never reached.
async fn s28c_all_hold_doors(
    bridge: &TestBridge,
    token: &str,
    id: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "hold_cart",
            hold_cart_scoped(&ctx, token, s28c_hold_args(BILL_TYPE_OPEN_BILL))
                .await
                .map(|_| ()),
        ),
        (
            "list_held_carts",
            list_held_carts_scoped(&ctx, token).await.map(|_| ()),
        ),
        (
            "list_open_bills",
            list_open_bills_scoped(&ctx, token).await.map(|_| ()),
        ),
        (
            "get_held_cart",
            get_held_cart_scoped(&ctx, token, id.into())
                .await
                .map(|_| ()),
        ),
        (
            "delete_held_cart",
            delete_held_cart_scoped(&ctx, token, id.into()).await,
        ),
    ]
}

#[tokio::test]
async fn s28c_unsafe_store_id_is_internal_for_every_hold_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at the store open — never a file created outside
    // it, never an empty list or a missing cart, never a denial — on
    // all five doors. The restaurant session passes every workspace
    // gate first, so the fault each door reports is its own open arm.
    let (bridge, sales, _restaurant) = s28c_sales_bridge().await;
    s28c_clone_session(
        &bridge,
        &sales,
        "tok-unsafe",
        kasirmu_core::workspace_type::RESTAURANT_POS,
        "../s28c-hold-escape",
    );

    let doors = s28c_all_hold_doors(&bridge, "tok-unsafe", "ghost-id").await;
    assert_eq!(doors.len(), 5, "every held-cart door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28c_poisoned_store_lock_is_internal_for_every_hold_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission/session refusal and never a success
    // that silently dropped the hold or the delete.
    let (bridge, _sales, restaurant) = s28c_sales_bridge().await;
    let ctx = bridge.ctx();
    // Control: the same setup answers before the poison.
    let held = hold_cart_scoped(&ctx, &restaurant, s28c_hold_args(BILL_TYPE_OPEN_BILL))
        .await
        .unwrap();
    assert_eq!(
        list_open_bills_scoped(&ctx, &restaurant)
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        get_held_cart_scoped(&ctx, &restaurant, held.id.clone())
            .await
            .unwrap()
            .is_some()
    );

    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let doors = s28c_all_hold_doors(&bridge, &restaurant, &held.id).await;
    assert_eq!(doors.len(), 5, "every held-cart door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

/// Recording sink for the `tabs:changed` push.
#[derive(Default)]
struct S28cSink {
    events: Mutex<Vec<(&'static str, serde_json::Value)>>,
}

impl crate::ctx::EventSink for S28cSink {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.events.lock().unwrap().push((event, payload));
    }
}

#[tokio::test]
async fn s28c_only_the_mutating_hold_doors_emit_tabs_changed() {
    // The held-cart tab strip refreshes off `tabs:changed`: holding
    // and deleting must push it exactly once each, the read doors
    // must not push it at all, and a refused delete (ghost id) must
    // not push a refresh for a deletion that never happened.
    let sink = Arc::new(S28cSink::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    let sales = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let ctx = bridge.ctx();
    let events = |sink: &S28cSink| sink.events.lock().unwrap().clone();

    let held = hold_cart_scoped(&ctx, &sales, s28c_hold_args("hold"))
        .await
        .unwrap();
    assert_eq!(
        events(&sink),
        vec![("tabs:changed", serde_json::Value::Null)],
        "holding a cart pushes exactly one tabs:changed"
    );

    assert_eq!(list_held_carts_scoped(&ctx, &sales).await.unwrap().len(), 1);
    assert!(
        get_held_cart_scoped(&ctx, &sales, held.id.clone())
            .await
            .unwrap()
            .is_some()
    );
    assert_eq!(events(&sink).len(), 1, "read doors emit nothing");

    assert!(
        delete_held_cart_scoped(&ctx, &sales, "ghost-id".into())
            .await
            .is_err(),
        "deleting a ghost refuses"
    );
    assert_eq!(events(&sink).len(), 1, "a refused delete emits nothing");

    delete_held_cart_scoped(&ctx, &sales, held.id)
        .await
        .unwrap();
    assert_eq!(
        events(&sink),
        vec![
            ("tabs:changed", serde_json::Value::Null),
            ("tabs:changed", serde_json::Value::Null),
        ],
        "deleting the cart pushes the second tabs:changed"
    );
}

#[tokio::test]
async fn s28c_dropped_held_carts_table_faults_every_hold_door() {
    // A repository fault is a fault: no door may swallow a missing
    // table as an empty list, a missing cart, or a successful
    // hold/delete that never landed. The by-id doors are swept from
    // both verticals — the non-restaurant path reaches the table
    // through `refuse_cross_vertical_open_bill`, whose lookup error
    // must propagate rather than read as "no such row, proceed".
    let (bridge, sales, restaurant) = s28c_sales_bridge().await;
    let ctx = bridge.ctx();
    let held = hold_cart_scoped(&ctx, &restaurant, s28c_hold_args(BILL_TYPE_OPEN_BILL))
        .await
        .unwrap();

    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch("DROP TABLE held_carts;").unwrap();
    }

    let doors = s28c_all_hold_doors(&bridge, &restaurant, &held.id).await;
    assert_eq!(doors.len(), 5, "every held-cart door is swept");
    for (door, result) in doors {
        assert!(
            matches!(
                &result,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door} over a dropped held_carts table must fault as a core db error: {result:?}"
        );
    }
    for (door, result) in [
        (
            "get_held_cart (store-pos)",
            get_held_cart_scoped(&ctx, &sales, held.id.clone())
                .await
                .map(|_| ()),
        ),
        (
            "delete_held_cart (store-pos)",
            delete_held_cart_scoped(&ctx, &sales, held.id.clone()).await,
        ),
    ] {
        assert!(
            matches!(
                &result,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door} over a dropped held_carts table must fault, not read as missing: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28c_hold_doors_refuse_a_session_without_sales_process() {
    // Every door requires SALES_PROCESS, checked before the workspace
    // gate and the store: a settings-only session on the restaurant
    // terminal (so no workspace gate can explain the refusal) is
    // denied on all five, and the refused hold persists nothing.
    let bridge = TestBridge::new();
    let settings = bridge
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    s28c_clone_session(
        &bridge,
        &settings,
        "tok-settings-restaurant",
        kasirmu_core::workspace_type::RESTAURANT_POS,
        "store-pin",
    );

    let doors = s28c_all_hold_doors(&bridge, "tok-settings-restaurant", "ghost-id").await;
    assert_eq!(doors.len(), 5, "every held-cart door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::PermissionDenied(_))),
            "{door} without SALES_PROCESS must refuse PermissionDenied: {result:?}"
        );
    }

    let sales = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    assert!(
        list_held_carts_scoped(&bridge.ctx(), &sales)
            .await
            .unwrap()
            .is_empty(),
        "the refused hold persists nothing"
    );
}

#[tokio::test]
async fn s28c_hold_refuses_invalid_header_fields_and_persists_nothing() {
    // The bridge forwards the header fields unchanged and the store
    // validates them (HELD-CART-HEADER-01): a negative total, a
    // negative item count, or a non-ISO currency must refuse at this
    // door too, not park a queue entry the shop reads a wrong figure
    // from. "US1" is genuinely invalid — a three-letter code like
    // "XXX" parses and would prove nothing.
    let (bridge, sales, _restaurant) = s28c_sales_bridge().await;
    let ctx = bridge.ctx();

    let mut negative_total = s28c_hold_args("hold");
    negative_total.total_minor = -1;
    let mut negative_count = s28c_hold_args("hold");
    negative_count.item_count = -1;
    let mut bad_currency = s28c_hold_args("hold");
    bad_currency.currency = "US1".into();

    for (what, args) in [
        ("negative total", negative_total),
        ("negative item count", negative_count),
        ("non-ISO currency", bad_currency),
    ] {
        let err = hold_cart_scoped(&ctx, &sales, args)
            .await
            .expect_err("an invalid held-cart header must be refused");
        assert!(
            matches!(
                &err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    ..
                }
            ),
            "{what} must refuse as Validation, got {err:?}"
        );
    }
    assert!(
        list_held_carts_scoped(&ctx, &sales)
            .await
            .unwrap()
            .is_empty(),
        "no refused hold persists"
    );
}
