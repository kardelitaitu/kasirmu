//! Unit tests for the stock-count command bodies (Wave-C test relocation:
//! moved out of `apps/desktop-client/src/commands/inventory_counts_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `inventory_counts.rs` with `#[cfg(test)] #[path]`,
//! so `use super::*` resolves the DTOs, args and scoped operations directly.
//! The desktop file exercised the same behaviour through `AppState` + a Tauri
//! mock app; here the scoped calls go straight to the bridge fns over a
//! `TestBridge` context (the crate's `testing` harness) with sessions seeded
//! through its shared session map and store products seeded through the
//! harness's per-instance store directory (no tempdir handle). Error
//! assertions are the 1:1 `AppError` -> `BridgeError` rename.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

// ── Existing tests (preserved) ────────────────────────────────────

#[test]
fn create_args_reject_legacy_actor_field() {
    let args: CreateStockCountArgs =
        serde_json::from_str(r#"{"countType":"full","notes":"cycle","countedBy":"forged"}"#)
            .unwrap();
    assert_eq!(args.count_type, "full");
    assert_eq!(args.notes, "cycle");
}

#[test]
fn complete_args_use_camel_case() {
    let args: CompleteStockCountArgs = serde_json::from_str(r#"{"countId":"count-1"}"#).unwrap();
    assert_eq!(args.count_id, "count-1");
}

#[test]
fn quantity_validation_rejects_negative_values() {
    assert!(validate_quantity("counted_qty", -1).is_err());
    assert!(validate_quantity("counted_qty", 0).is_ok());
}

// ── Helpers ───────────────────────────────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn seed_staff(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn scoped_bridge(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

fn make_count_args(count_type: &str) -> CreateStockCountArgs {
    CreateStockCountArgs {
        count_type: count_type.into(),
        notes: format!("Test count: {count_type}"),
    }
}

fn create_product_in_store(bridge: &TestBridge, sku: &str, name: &str) {
    let store_db = bridge.ctx().db_manager.open_store("s1").unwrap();
    let db = store_db.lock().unwrap();
    let s = Store::new(&db);
    s.create_product(
        sku,
        name,
        kasirmu_core::Money {
            minor_units: 1000,
            currency: "USD".parse().unwrap(),
        },
        None,
        None,
        10,
        None,
    )
    .unwrap();
}

// ── Session validation ────────────────────────────────────────────

#[tokio::test]
async fn scoped_list_stock_counts_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = list_stock_counts_scoped(&bridge.ctx(), "bad-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_stock_count_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = get_stock_count_scoped(&bridge.ctx(), "bad-token", "count-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Permission matrix: owner (has INVENTORY_COUNT) ────────────────

#[tokio::test]
async fn owner_can_create_stock_count() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full")).await;
    assert!(result.is_ok(), "owner should create a stock count");
    let c = result.unwrap();
    assert_eq!(c.status, "draft");
    assert_eq!(c.count_type, "full");
}

#[tokio::test]
async fn owner_can_get_stock_count_by_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("cyclic"))
        .await
        .unwrap();
    let fetched = get_stock_count_scoped(&bridge.ctx(), "tok", &created.id).await;
    assert!(fetched.is_ok());
    assert!(fetched.unwrap().is_some());
}

#[tokio::test]
async fn owner_can_list_stock_counts() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();
    create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("cyclic"))
        .await
        .unwrap();

    let counts = list_stock_counts_scoped(&bridge.ctx(), "tok")
        .await
        .unwrap();
    assert_eq!(counts.len(), 2);
}

#[tokio::test]
async fn owner_can_add_count_line() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    create_product_in_store(&bridge, "WG-001", "Widget");

    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    let args = AddCountLineArgs {
        count_id: count.id.clone(),
        sku: "WG-001".into(),
        product_name: "Widget".into(),
        expected_qty: 10,
    };
    let result = add_count_line_scoped(&bridge.ctx(), "tok", args).await;
    assert!(result.is_ok(), "owner should add a count line");
}

#[tokio::test]
async fn owner_can_get_count_lines() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    create_product_in_store(&bridge, "WG-001", "Widget");

    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count.id.clone(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 10,
        },
    )
    .await
    .unwrap();

    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count.id).await;
    assert!(lines.is_ok());
    assert_eq!(lines.unwrap().len(), 1);
}

#[tokio::test]
async fn owner_can_update_count_line() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    create_product_in_store(&bridge, "WG-001", "Widget");

    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    let line = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count.id.clone(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 10,
        },
    )
    .await
    .unwrap();

    let result = update_count_line_scoped(
        &bridge.ctx(),
        "tok",
        UpdateCountLineArgs {
            line_id: line.id.clone(),
            counted_qty: Some(8),
            notes: "2 missing".into(),
        },
    )
    .await;
    assert!(result.is_ok(), "owner should update a count line");
}

#[tokio::test]
async fn owner_can_remove_count_line() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    create_product_in_store(&bridge, "WG-001", "Widget");

    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    let line = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count.id.clone(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 10,
        },
    )
    .await
    .unwrap();

    let result = remove_count_line_scoped(
        &bridge.ctx(),
        "tok",
        RemoveCountLineArgs { line_id: line.id },
    )
    .await;
    assert!(result.is_ok(), "owner should remove a count line");

    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count.id)
        .await
        .unwrap();
    assert!(lines.is_empty(), "removed line should not exist");
}

#[tokio::test]
async fn owner_can_complete_stock_count() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    let result = complete_stock_count_scoped(
        &bridge.ctx(),
        "tok",
        CompleteStockCountArgs {
            count_id: count.id.clone(),
        },
    )
    .await;
    assert!(result.is_ok(), "owner should complete a stock count");

    let completed = get_stock_count_scoped(&bridge.ctx(), "tok", &count.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed.status, "completed");
}

#[tokio::test]
async fn owner_can_list_stock_adjustments() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    // No adjustments yet — should return empty list.
    let result = list_stock_adjustments_scoped(&bridge.ctx(), "tok").await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_empty());
}

// ── Permission matrix: staff (no INVENTORY_COUNT) ─────────────────

#[tokio::test]
async fn staff_denied_create_stock_count() {
    let conn = crate::testing::temp_conn();
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full")).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_add_count_line() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: "nonexistent".into(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 10,
        },
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_complete_stock_count() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");

    let result = complete_stock_count_scoped(
        &bridge.ctx(),
        "tok",
        CompleteStockCountArgs {
            count_id: "nonexistent".into(),
        },
    )
    .await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── Edge cases ────────────────────────────────────────────────────

#[tokio::test]
async fn list_stock_counts_empty_when_none() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let counts = list_stock_counts_scoped(&bridge.ctx(), "tok")
        .await
        .unwrap();
    assert!(counts.is_empty());
}

#[tokio::test]
async fn get_stock_count_returns_none_for_unknown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result = get_stock_count_scoped(&bridge.ctx(), "tok", "nonexistent-id").await;
    assert!(result.is_ok());
    assert!(result.unwrap().is_none());
}

#[tokio::test]
async fn create_stock_count_validates_count_type() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    let result =
        create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("invalid_type")).await;
    assert!(result.is_err(), "invalid count type should be rejected");
}

// ── validate_product: the two rejection branches ────────────────────

/// A count line naming a SKU the store does not have is REFUSED.
///
/// WHY THIS EXISTS. `validate_product` (`inventory_counts.rs:248`) is reached from
/// `add_count_line_scoped`, and every existing test for that command seeds the product
/// first and passes the SAME sku (WG-001) -- so both of this function's refusal branches
/// were unexercised. MEASURED: replacing the whole body with `Ok(())` left all 20 tests
/// in this file GREEN. A count line could then reference a product the store does not
/// have, and the difference it carries would be one no inventory report could reconcile
/// against.
#[tokio::test]
async fn add_count_line_rejects_a_sku_the_store_does_not_have() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    // Deliberately NO create_product_in_store: the sku below is unknown.
    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    let result = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count.id.clone(),
            sku: "NOT-IN-STORE".into(),
            product_name: "Ghost".into(),
            expected_qty: 10,
        },
    )
    .await;

    match result {
        Err(BridgeError::Invalid(msg)) => assert!(
            msg.contains("NOT-IN-STORE") && msg.contains("was not found"),
            "the refusal must name the sku it could not find, so an operator can tell a \
             typo from a missing product; got: {msg}"
        ),
        other => panic!("an unknown sku must be refused, got {other:?}"),
    }

    // And nothing was persisted: a refused line must not leave a row behind.
    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count.id)
        .await
        .unwrap();
    assert!(
        lines.is_empty(),
        "the refused line was still written: {lines:?}"
    );
}

/// A blank or whitespace-only SKU is refused BEFORE the store is consulted.
///
/// The trim is what matters: a whitespace-only value is not empty under `is_empty`, so a
/// check that skipped the trim would fall through to the query and report "was not found"
/// -- a different and more confusing message than "must not be empty".
#[tokio::test]
async fn add_count_line_rejects_a_blank_sku() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();

    for blank in ["", "   ", "\t"] {
        let result = add_count_line_scoped(
            &bridge.ctx(),
            "tok",
            AddCountLineArgs {
                count_id: count.id.clone(),
                sku: blank.into(),
                product_name: "Ghost".into(),
                expected_qty: 10,
            },
        )
        .await;
        match result {
            Err(BridgeError::Invalid(msg)) => assert!(
                msg.contains("sku must not be empty"),
                "a blank sku must be refused as EMPTY, not as missing; got: {msg}"
            ),
            other => panic!("sku {blank:?} must be refused, got {other:?}"),
        }
    }
}

// ── Slice 13b: refusal doors ──────────────────────────────────────
//
// The tests above prove the happy paths, two invalid-session doors and
// three staff-denied doors. The block below pins the remaining doors of
// every scoped command: session resolution, the exact
// `inventory:count` gate, quantity validation order, unknown /
// non-editable counts and lines, status transitions, and the
// adjustment a completion actually writes.

fn owner_bridge() -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1")
}

fn staff_bridge() -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_staff(&conn);
    scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1")
}

fn expect_invalid<T: std::fmt::Debug>(result: Result<T, BridgeError>, needle: &str) {
    match result {
        Err(BridgeError::Invalid(msg)) => assert!(
            msg.contains(needle),
            "refusal must mention {needle:?}; got: {msg}"
        ),
        other => panic!("expected Invalid({needle:?}), got {other:?}"),
    }
}

fn expect_denied<T: std::fmt::Debug>(result: Result<T, BridgeError>) {
    match result {
        Err(BridgeError::PermissionDenied(msg)) => assert!(
            msg.contains("inventory:count"),
            "the gate must name the exact permission it enforces; got: {msg}"
        ),
        other => panic!("expected PermissionDenied(inventory:count), got {other:?}"),
    }
}

/// Owner bridge with one product, one draft count and one line on it.
/// Returns (bridge, count_id, line_id); expected_qty is 10, uncounted.
async fn bridge_with_line() -> (TestBridge, String, String) {
    let bridge = owner_bridge();
    create_product_in_store(&bridge, "WG-001", "Widget");
    let count = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
        .await
        .unwrap();
    let line = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count.id.clone(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 10,
        },
    )
    .await
    .unwrap();
    (bridge, count.id, line.id)
}

#[tokio::test]
async fn invalid_session_refused_by_every_scoped_door() {
    let bridge = owner_bridge();
    let ctx = bridge.ctx();
    let bad = "no-such-token";
    assert!(matches!(
        create_stock_count_scoped(&ctx, bad, make_count_args("full")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_count_lines_scoped(&ctx, bad, "count-1").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        add_count_line_scoped(
            &ctx,
            bad,
            AddCountLineArgs {
                count_id: "count-1".into(),
                sku: "WG-001".into(),
                product_name: "Widget".into(),
                expected_qty: 1,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_count_line_scoped(
            &ctx,
            bad,
            UpdateCountLineArgs {
                line_id: "line-1".into(),
                counted_qty: Some(1),
                notes: String::default(),
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        remove_count_line_scoped(
            &ctx,
            bad,
            RemoveCountLineArgs {
                line_id: "line-1".into()
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        complete_stock_count_scoped(
            &ctx,
            bad,
            CompleteStockCountArgs {
                count_id: "count-1".into()
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_stock_count_status_scoped(&ctx, bad, "count-1", "in_progress").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_stock_adjustments_scoped(&ctx, bad).await,
        Err(BridgeError::InvalidSession)
    ));
}

/// Quantity validation runs BEFORE session resolution in add/update, so
/// a negative quantity is refused as Invalid even with a dead token —
/// and a staff session cannot use the order to probe either door.
#[tokio::test]
async fn quantity_validation_precedes_session_and_gate() {
    let bridge = staff_bridge();
    expect_invalid(
        add_count_line_scoped(
            &bridge.ctx(),
            "no-such-token",
            AddCountLineArgs {
                count_id: "count-1".into(),
                sku: "WG-001".into(),
                product_name: "Widget".into(),
                expected_qty: -1,
            },
        )
        .await,
        "expected_qty must be non-negative",
    );
    expect_invalid(
        update_count_line_scoped(
            &bridge.ctx(),
            "tok",
            UpdateCountLineArgs {
                line_id: "line-1".into(),
                counted_qty: Some(i64::MIN),
                notes: String::default(),
            },
        )
        .await,
        "counted_qty must be non-negative",
    );
    // Boundary values of the pure validator itself.
    assert!(validate_quantity("expected_qty", i64::MAX).is_ok());
    expect_invalid(
        validate_quantity("expected_qty", -1),
        "expected_qty must be non-negative",
    );
}

/// Staff hold operational permissions but not `inventory:count`; every
/// scoped door must refuse them naming that exact permission, before
/// any existence check can leak whether a count or line exists.
#[tokio::test]
async fn staff_denied_at_every_scoped_door() {
    let bridge = staff_bridge();
    let ctx = bridge.ctx();
    expect_denied(get_stock_count_scoped(&ctx, "tok", "count-1").await);
    expect_denied(list_stock_counts_scoped(&ctx, "tok").await);
    expect_denied(get_count_lines_scoped(&ctx, "tok", "count-1").await);
    expect_denied(
        update_count_line_scoped(
            &ctx,
            "tok",
            UpdateCountLineArgs {
                line_id: "line-1".into(),
                counted_qty: Some(1),
                notes: String::default(),
            },
        )
        .await,
    );
    expect_denied(
        remove_count_line_scoped(
            &ctx,
            "tok",
            RemoveCountLineArgs {
                line_id: "line-1".into(),
            },
        )
        .await,
    );
    expect_denied(update_stock_count_status_scoped(&ctx, "tok", "count-1", "cancelled").await);
    expect_denied(list_stock_adjustments_scoped(&ctx, "tok").await);
}

#[tokio::test]
async fn create_rejects_unknown_and_mis_cased_count_types() {
    let bridge = owner_bridge();
    for bad in ["FULL", "Full", "", " full", "spot-check"] {
        expect_invalid(
            create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args(bad)).await,
            &format!("invalid count type: {bad}"),
        );
    }
    // The one type no earlier test creates, with DTO fields pinned.
    let spot = create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("spot"))
        .await
        .unwrap();
    assert_eq!(spot.count_type, "spot");
    assert_eq!(spot.status, "draft");
    assert_eq!(spot.counted_by.as_deref(), Some("user-owner"));
    assert_eq!(spot.notes, "Test count: spot");
    assert!(spot.completed_at.is_none());
    assert!(
        spot.count_number.starts_with("CNT-"),
        "count number must be generated, got {:?}",
        spot.count_number
    );
    assert!(!spot.created_at.is_empty() && !spot.updated_at.is_empty());
}

#[tokio::test]
async fn line_doors_refuse_unknown_count_and_unknown_line() {
    let (bridge, count_id, _line_id) = bridge_with_line().await;
    let ctx = bridge.ctx();
    expect_invalid(
        get_count_lines_scoped(&ctx, "tok", "no-such-count").await,
        "stock count not found",
    );
    expect_invalid(
        add_count_line_scoped(
            &ctx,
            "tok",
            AddCountLineArgs {
                count_id: "no-such-count".into(),
                sku: "WG-001".into(),
                product_name: "Widget".into(),
                expected_qty: 1,
            },
        )
        .await,
        "stock count not found",
    );
    expect_invalid(
        update_count_line_scoped(
            &ctx,
            "tok",
            UpdateCountLineArgs {
                line_id: "no-such-line".into(),
                counted_qty: Some(1),
                notes: String::default(),
            },
        )
        .await,
        "count line not found",
    );
    expect_invalid(
        remove_count_line_scoped(
            &ctx,
            "tok",
            RemoveCountLineArgs {
                line_id: "no-such-line".into(),
            },
        )
        .await,
        "count line not found",
    );
    expect_invalid(
        complete_stock_count_scoped(
            &ctx,
            "tok",
            CompleteStockCountArgs {
                count_id: "no-such-count".into(),
            },
        )
        .await,
        "stock count not found",
    );
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", "no-such-count", "in_progress").await,
        "stock count not found",
    );
    // None of the refusals disturbed the real count.
    let lines = get_count_lines_scoped(&ctx, "tok", &count_id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
}

/// A completed count is read-only for every mutating door, but its
/// lines stay readable; completing it again is refused, not a no-op.
#[tokio::test]
async fn completed_count_refuses_every_mutation_but_stays_readable() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    let ctx = bridge.ctx();
    complete_stock_count_scoped(
        &ctx,
        "tok",
        CompleteStockCountArgs {
            count_id: count_id.clone(),
        },
    )
    .await
    .unwrap();

    expect_invalid(
        add_count_line_scoped(
            &ctx,
            "tok",
            AddCountLineArgs {
                count_id: count_id.clone(),
                sku: "WG-001".into(),
                product_name: "Widget".into(),
                expected_qty: 1,
            },
        )
        .await,
        "stock count is no longer editable",
    );
    expect_invalid(
        update_count_line_scoped(
            &ctx,
            "tok",
            UpdateCountLineArgs {
                line_id: line_id.clone(),
                counted_qty: Some(3),
                notes: String::default(),
            },
        )
        .await,
        "stock count is no longer editable",
    );
    expect_invalid(
        remove_count_line_scoped(
            &ctx,
            "tok",
            RemoveCountLineArgs {
                line_id: line_id.clone(),
            },
        )
        .await,
        "stock count is no longer editable",
    );
    expect_invalid(
        complete_stock_count_scoped(
            &ctx,
            "tok",
            CompleteStockCountArgs {
                count_id: count_id.clone(),
            },
        )
        .await,
        "stock count is no longer editable",
    );
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", &count_id, "cancelled").await,
        "stock count is no longer editable",
    );
    // Editability is checked before the status string is even parsed.
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", &count_id, "bogus").await,
        "stock count is no longer editable",
    );

    let lines = get_count_lines_scoped(&ctx, "tok", &count_id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1, "completed lines remain readable");
    assert_eq!(lines[0].id, line_id);
}

/// A cancelled count is likewise frozen, and cannot be completed.
#[tokio::test]
async fn cancelled_count_refuses_mutation_and_completion() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    let ctx = bridge.ctx();
    update_stock_count_status_scoped(&ctx, "tok", &count_id, "cancelled")
        .await
        .unwrap();
    expect_invalid(
        complete_stock_count_scoped(
            &ctx,
            "tok",
            CompleteStockCountArgs {
                count_id: count_id.clone(),
            },
        )
        .await,
        "stock count is no longer editable",
    );
    expect_invalid(
        remove_count_line_scoped(&ctx, "tok", RemoveCountLineArgs { line_id }).await,
        "stock count is no longer editable",
    );
    let fetched = get_stock_count_scoped(&ctx, "tok", &count_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.status, "cancelled");
    assert!(fetched.completed_at.is_none());
}

#[tokio::test]
async fn status_transition_matrix() {
    let bridge = owner_bridge();
    let ctx = bridge.ctx();
    async fn mk(bridge: &TestBridge) -> String {
        create_stock_count_scoped(&bridge.ctx(), "tok", make_count_args("full"))
            .await
            .unwrap()
            .id
    }

    // Allowed: draft->draft, draft->in_progress, in_progress->in_progress,
    // in_progress->cancelled (draft->cancelled is covered above).
    let id = mk(&bridge).await;
    update_stock_count_status_scoped(&ctx, "tok", &id, "draft")
        .await
        .unwrap();
    update_stock_count_status_scoped(&ctx, "tok", &id, "in_progress")
        .await
        .unwrap();
    update_stock_count_status_scoped(&ctx, "tok", &id, "in_progress")
        .await
        .unwrap();
    // Refused: back to draft, or straight to completed (completion is
    // its own door because it writes adjustments).
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", &id, "draft").await,
        "invalid stock count status transition",
    );
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", &id, "completed").await,
        "invalid stock count status transition",
    );
    update_stock_count_status_scoped(&ctx, "tok", &id, "cancelled")
        .await
        .unwrap();

    let id = mk(&bridge).await;
    expect_invalid(
        update_stock_count_status_scoped(&ctx, "tok", &id, "completed").await,
        "invalid stock count status transition",
    );
    for bogus in ["", "COMPLETED", "in-progress", "done"] {
        expect_invalid(
            update_stock_count_status_scoped(&ctx, "tok", &id, bogus).await,
            &format!("invalid status: {bogus}"),
        );
    }
    // Refused transitions leave the count untouched.
    let fetched = get_stock_count_scoped(&ctx, "tok", &id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.status, "draft");
}

/// Update computes difference = counted - expected (either sign), and
/// clearing counted_qty resets both fields; notes ride along.
#[tokio::test]
async fn update_line_difference_and_clearing() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    let ctx = bridge.ctx();
    async fn read_line(bridge: &TestBridge, count_id: &str) -> StockCountLineDto {
        get_count_lines_scoped(&bridge.ctx(), "tok", count_id)
            .await
            .unwrap()
            .pop()
            .unwrap()
    }

    update_count_line_scoped(
        &ctx,
        "tok",
        UpdateCountLineArgs {
            line_id: line_id.clone(),
            counted_qty: Some(13),
            notes: "3 extra".into(),
        },
    )
    .await
    .unwrap();
    let line = read_line(&bridge, &count_id).await;
    assert_eq!(line.counted_qty, Some(13));
    assert_eq!(line.difference, 3);
    assert_eq!(line.expected_qty, 10);
    assert_eq!(line.notes, "3 extra");
    assert_eq!(line.sku, "WG-001");
    assert_eq!(line.product_name, "Widget");
    assert_eq!(line.count_id, count_id);

    update_count_line_scoped(
        &ctx,
        "tok",
        UpdateCountLineArgs {
            line_id: line_id.clone(),
            counted_qty: Some(0),
            notes: String::default(),
        },
    )
    .await
    .unwrap();
    let line = read_line(&bridge, &count_id).await;
    assert_eq!(line.counted_qty, Some(0));
    assert_eq!(line.difference, -10);

    update_count_line_scoped(
        &ctx,
        "tok",
        UpdateCountLineArgs {
            line_id,
            counted_qty: None,
            notes: "recount".into(),
        },
    )
    .await
    .unwrap();
    let line = read_line(&bridge, &count_id).await;
    assert_eq!(line.counted_qty, None);
    assert_eq!(line.difference, 0);
    assert_eq!(line.notes, "recount");
}

/// Completing a count whose counted quantity differs from live stock
/// writes exactly one adjustment, attributed to the session user, and
/// the adjustments list returns that same row. An uncounted line on a
/// second count produces no adjustment.
#[tokio::test]
async fn completion_writes_and_lists_the_adjustment() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    let ctx = bridge.ctx();
    update_count_line_scoped(
        &ctx,
        "tok",
        UpdateCountLineArgs {
            line_id,
            counted_qty: Some(8),
            notes: "2 missing".into(),
        },
    )
    .await
    .unwrap();

    let adjustments = complete_stock_count_scoped(
        &ctx,
        "tok",
        CompleteStockCountArgs {
            count_id: count_id.clone(),
        },
    )
    .await
    .unwrap();
    assert_eq!(adjustments.len(), 1, "one differing line, one adjustment");
    let adj = &adjustments[0];
    assert_eq!(adj.count_id.as_deref(), Some(count_id.as_str()));
    assert_eq!(adj.sku, "WG-001");
    assert_eq!(adj.product_name, "Widget");
    assert_eq!(adj.previous_qty, 10);
    assert_eq!(adj.adjusted_qty, 8);
    assert_eq!(adj.created_by.as_deref(), Some("user-owner"));
    assert!(
        adj.reason.contains("stock count CNT-") && adj.reason.contains("2 missing"),
        "reason must cite the count and the line note; got {:?}",
        adj.reason
    );
    assert!(!adj.id.is_empty() && !adj.created_at.is_empty());

    let listed = list_stock_adjustments_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, adj.id);
    assert_eq!(listed[0].adjusted_qty, 8);

    let completed = get_stock_count_scoped(&ctx, "tok", &count_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(completed.status, "completed");
    assert!(completed.completed_at.is_some());
}

/// A count completed with no counted lines adjusts nothing: uncounted
/// means "no information", not "counted as expected".
#[tokio::test]
async fn completion_with_uncounted_line_writes_no_adjustment() {
    let (bridge, count_id, _line_id) = bridge_with_line().await;
    let adjustments =
        complete_stock_count_scoped(&bridge.ctx(), "tok", CompleteStockCountArgs { count_id })
            .await
            .unwrap();
    assert!(adjustments.is_empty());
    assert!(
        list_stock_adjustments_scoped(&bridge.ctx(), "tok")
            .await
            .unwrap()
            .is_empty()
    );
}

// ── Slice 29d: poisoned-lock doors and the difference overflow ─────

/// Every scoped door locks the same store connection; a poisoned lock
/// is a fault (Internal naming the lock) on all ten, never an empty
/// list, a missing count, or a silently skipped write a stock-taker
/// would read as "nothing to count".
#[tokio::test]
async fn s29d_poisoned_store_lock_is_internal_for_every_door() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    // Control: the same setup answers before the poison.
    assert_eq!(
        list_stock_counts_scoped(&bridge.ctx(), "tok")
            .await
            .unwrap()
            .len(),
        1
    );
    let store_conn = bridge.db_manager().open_store("s1").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let ctx = bridge.ctx();
    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "create",
            create_stock_count_scoped(&ctx, "tok", make_count_args("full"))
                .await
                .map(|_| ()),
        ),
        (
            "get",
            get_stock_count_scoped(&ctx, "tok", &count_id)
                .await
                .map(|_| ()),
        ),
        (
            "list",
            list_stock_counts_scoped(&ctx, "tok").await.map(|_| ()),
        ),
        (
            "get_lines",
            get_count_lines_scoped(&ctx, "tok", &count_id)
                .await
                .map(|_| ()),
        ),
        (
            "add_line",
            add_count_line_scoped(
                &ctx,
                "tok",
                AddCountLineArgs {
                    count_id: count_id.clone(),
                    sku: "WG-001".into(),
                    product_name: "Widget".into(),
                    expected_qty: 1,
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "update_line",
            update_count_line_scoped(
                &ctx,
                "tok",
                UpdateCountLineArgs {
                    line_id: line_id.clone(),
                    counted_qty: Some(1),
                    notes: String::default(),
                },
            )
            .await,
        ),
        (
            "remove_line",
            remove_count_line_scoped(&ctx, "tok", RemoveCountLineArgs { line_id }).await,
        ),
        (
            "complete",
            complete_stock_count_scoped(
                &ctx,
                "tok",
                CompleteStockCountArgs {
                    count_id: count_id.clone(),
                },
            )
            .await
            .map(|_| ()),
        ),
        (
            "update_status",
            update_stock_count_status_scoped(&ctx, "tok", &count_id, "in_progress").await,
        ),
        (
            "list_adjustments",
            list_stock_adjustments_scoped(&ctx, "tok").await.map(|_| ()),
        ),
    ];
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

/// A line whose stored expected quantity is negative (legacy or
/// hand-edited row the add door would never write) must not wrap the
/// difference: counted `i64::MAX` minus a negative expected overflows
/// and refuses as Invalid, leaving the line untouched, instead of
/// persisting a wrapped negative difference completion would apply
/// to live stock.
#[tokio::test]
async fn s29d_update_line_difference_overflow_refuses_and_preserves_line() {
    let (bridge, count_id, line_id) = bridge_with_line().await;
    {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        // The schema CHECK (expected_qty >= 0) makes this state
        // unreachable through any current write; ignore it to stand
        // in for a pre-CHECK legacy row, which is exactly the row
        // the checked subtraction exists for.
        db.execute_batch("PRAGMA ignore_check_constraints = ON")
            .unwrap();
        db.execute(
            "UPDATE stock_count_lines SET expected_qty = -1 WHERE id = ?1",
            rusqlite::params![line_id],
        )
        .unwrap();
    }
    expect_invalid(
        update_count_line_scoped(
            &bridge.ctx(),
            "tok",
            UpdateCountLineArgs {
                line_id: line_id.clone(),
                counted_qty: Some(i64::MAX),
                notes: "overflow".into(),
            },
        )
        .await,
        "counted_qty difference overflow",
    );
    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count_id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].counted_qty, None, "refusal must not write");
    assert_eq!(lines[0].difference, 0);
    // The door is not wedged: with the stored expected quantity
    // repaired, an in-range count still lands.
    {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "UPDATE stock_count_lines SET expected_qty = 10 WHERE id = ?1",
            rusqlite::params![line_id],
        )
        .unwrap();
    }
    update_count_line_scoped(
        &bridge.ctx(),
        "tok",
        UpdateCountLineArgs {
            line_id,
            counted_qty: Some(13),
            notes: String::default(),
        },
    )
    .await
    .unwrap();
    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count_id)
        .await
        .unwrap();
    assert_eq!(lines[0].difference, 3);
}

/// The product-existence query itself faulting (products table
/// gone) is a Core Db fault, never the Invalid "was not found" a
/// healthy lookup gives an unknown SKU: a stock-taker must be able
/// to tell a broken store database from a typo, and no line may be
/// written on the fault.
#[tokio::test]
async fn s35c_add_count_line_product_query_fault_is_core_not_not_found() {
    let (bridge, count_id, _line_id) = bridge_with_line().await;
    {
        let store_conn = bridge.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE products;")
            .unwrap();
    }
    let err = add_count_line_scoped(
        &bridge.ctx(),
        "tok",
        AddCountLineArgs {
            count_id: count_id.clone(),
            sku: "WG-001".into(),
            product_name: "Widget".into(),
            expected_qty: 1,
        },
    )
    .await
    .expect_err("a faulting product lookup must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
    let lines = get_count_lines_scoped(&bridge.ctx(), "tok", &count_id)
        .await
        .unwrap();
    assert_eq!(lines.len(), 1, "the faulted add wrote no line");
}
