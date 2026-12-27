use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

fn sample_txn() -> LoyaltyTransaction {
    LoyaltyTransaction {
        id: "txn-1".into(),
        account_id: "acct-1".into(),
        sale_id: Some("sale-1".into()),
        points: -100,
        txn_type: "redeem".into(),
        description: "Redeemed 100 points".into(),
        created_at: "2025-01-01T00:00:00.000Z".into(),
    }
}

#[test]
fn redeem_result_debug() {
    let result = RedeemResult {
        transaction: sample_txn(),
        discount_minor: 100,
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("redeem"));
    assert!(debug.contains("100"));
}

#[test]
fn redeem_result_serialize() {
    let result = RedeemResult {
        transaction: sample_txn(),
        discount_minor: 50,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["discount_minor"], 50);
    assert_eq!(json["transaction"]["txn_type"], "redeem");
    assert_eq!(json["transaction"]["points"], -100);
}

#[test]
fn redeem_result_zero_discount() {
    let result = RedeemResult {
        transaction: sample_txn(),
        discount_minor: 0,
    };
    assert_eq!(result.discount_minor, 0);
}

#[tokio::test]
async fn permission_check_uses_global_identity_db() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    // Narrow custom role: loyalty:view but NOT loyalty:manage — the new
    // role-staff preset grants both (0048 retirement sweep).
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited loyalty view', '[\"loyalty:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let state = TestBridge::new().with_conn(conn);

    assert!(
        require_loyalty_permission(&state.ctx(), "user-cashier", permissions::LOYALTY_VIEW)
            .await
            .is_ok()
    );
    assert!(matches!(
        require_loyalty_permission(&state.ctx(), "user-cashier", permissions::LOYALTY_MANAGE).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn permission_check_rejects_missing_user() {
    let conn = crate::testing::temp_conn();
    let state = TestBridge::new().with_conn(conn);

    assert!(matches!(
        require_loyalty_permission(&state.ctx(), "missing-user", permissions::LOYALTY_VIEW).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

#[tokio::test]
async fn scoped_command_rejects_invalid_session() {
    let state = TestBridge::new();

    let result = list_loyalty_accounts_scoped(&state.ctx(), "missing-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_command_denies_user_without_loyalty_permission() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-custom', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-cashier".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = list_loyalty_accounts_scoped(&state.ctx(), "cashier-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_command_reads_only_the_session_store() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    {
        let store_a_conn = state.db_manager().open_store("store-a").unwrap();
        let store_a_db = store_a_conn.lock().unwrap();
        store_a_db
            .execute(
                "INSERT INTO customers (id, name) VALUES ('customer-a', 'Store A Customer')",
                [],
            )
            .unwrap();
        Store::new(&store_a_db)
            .get_or_create_loyalty_account("customer-a")
            .unwrap();
    }

    let store_a_accounts = list_loyalty_accounts_scoped(&state.ctx(), "store-a-token")
        .await
        .unwrap();
    let store_b_accounts = list_loyalty_accounts_scoped(&state.ctx(), "store-b-token")
        .await
        .unwrap();
    assert_eq!(store_a_accounts.len(), 1);
    assert_eq!(store_a_accounts[0].account.customer_id, "customer-a");
    assert!(
        store_b_accounts.is_empty(),
        "store B must not see store A loyalty data"
    );
}

// ── Slice 9: scoped doors (refusal + earn/redeem) ─────────────────

fn slice9_seed_loyalty(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO customers (id, name) VALUES ('cust-9', 'Slice Nine'), ('someone-else', 'Other')",
        [],
    )
    .unwrap();
    for (id, total, status, cust) in [
        ("sale-9l", 100_000_i64, "completed", "cust-9"),
        ("sale-9p", 100_000, "pending", "cust-9"),
        ("sale-9o", 100_000, "completed", "someone-else"),
    ] {
        db.execute(
            "INSERT INTO sales (id, customer_id, total_minor, currency, line_count, status, payment_method, created_at, updated_at) \
             VALUES (?1, ?4, ?2, 'IDR', 1, ?3, 'cash', strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'))",
            rusqlite::params![id, total, status, cust],
        )
        .unwrap();
    }
}

#[tokio::test]
async fn slice9_loyalty_scoped_round_trip() {
    let bridge = TestBridge::new();
    slice9_seed_loyalty(&bridge);
    let view = bridge.token_granting(permissions::LOYALTY_VIEW).await;
    let earn = bridge.token_granting(permissions::LOYALTY_EARN).await;
    let redeem = bridge.token_granting(permissions::LOYALTY_REDEEM).await;
    let manage = bridge.token_granting(permissions::LOYALTY_MANAGE).await;
    let ctx = bridge.ctx();

    assert!(
        get_loyalty_account_scoped(&ctx, &view, "cust-9")
            .await
            .unwrap()
            .is_none()
    );
    let account = get_or_create_loyalty_account_scoped(&ctx, &view, "cust-9")
        .await
        .unwrap();
    assert_eq!(account.customer_id, "cust-9");
    assert!(
        get_loyalty_account_scoped(&ctx, &view, "cust-9")
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        get_loyalty_account_scoped(&ctx, &view, "ghost")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(
        list_loyalty_accounts_scoped(&ctx, &view)
            .await
            .unwrap()
            .len(),
        1
    );

    let tiers = list_loyalty_tiers_scoped(&ctx, &view).await.unwrap();
    assert!(!tiers.is_empty(), "seeded tier ladder");
    let mut tier = tiers[0].clone();
    tier.name = "Slice Nine Tier".into();
    let updated = update_loyalty_tier_scoped(&ctx, &manage, &tier)
        .await
        .unwrap();
    assert_eq!(updated.name, "Slice Nine Tier");

    assert_eq!(get_points_value_scoped(&ctx, &view, 0).await.unwrap(), 0);
    assert!(get_points_value_scoped(&ctx, &view, 100).await.unwrap() > 0);

    let earned = earn_loyalty_points_scoped(&ctx, &earn, "cust-9", "sale-9l", 100_000)
        .await
        .unwrap();
    assert!(earned.points > 0, "completed own sale earns");
    let balance = get_loyalty_account_scoped(&ctx, &view, "cust-9")
        .await
        .unwrap()
        .unwrap()
        .account
        .points;
    assert_eq!(balance, earned.points);
    let redeemed = redeem_loyalty_points_scoped(&ctx, &redeem, "cust-9", earned.points, "sale-9l")
        .await
        .unwrap();
    assert!(redeemed.discount_minor > 0);
    assert_eq!(redeemed.transaction.points, -earned.points);
}

#[tokio::test]
async fn slice9_loyalty_refusals() {
    let bridge = TestBridge::new();
    slice9_seed_loyalty(&bridge);
    let view = bridge.token_granting(permissions::LOYALTY_VIEW).await;
    let earn = bridge.token_granting(permissions::LOYALTY_EARN).await;
    let redeem = bridge.token_granting(permissions::LOYALTY_REDEEM).await;
    let manage = bridge.token_granting(permissions::LOYALTY_MANAGE).await;
    let ctx = bridge.ctx();
    get_or_create_loyalty_account_scoped(&ctx, &view, "cust-9")
        .await
        .unwrap();

    // Permission walls: view token cannot earn/redeem/manage.
    assert!(matches!(
        earn_loyalty_points_scoped(&ctx, &view, "cust-9", "sale-9l", 100_000).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        redeem_loyalty_points_scoped(&ctx, &view, "cust-9", 1, "sale-9l").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let tiers = list_loyalty_tiers_scoped(&ctx, &view).await.unwrap();
    assert!(matches!(
        update_loyalty_tier_scoped(&ctx, &view, &tiers[0]).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Invalid session on every door.
    assert!(matches!(
        get_loyalty_account_scoped(&ctx, "bogus", "cust-9").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        earn_loyalty_points_scoped(&ctx, "bogus", "cust-9", "sale-9l", 1).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_loyalty_tiers_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_points_value_scoped(&ctx, "bogus", 1).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_or_create_loyalty_account_scoped(&ctx, "bogus", "cust-9").await,
        Err(BridgeError::InvalidSession)
    ));

    // Earn refusals: ghost sale, pending sale, other customer's sale,
    // caller-inflated total (EAR-01), blank ids.
    assert!(
        earn_loyalty_points_scoped(&ctx, &earn, "cust-9", "ghost", 100_000)
            .await
            .is_err()
    );
    assert!(
        earn_loyalty_points_scoped(&ctx, &earn, "cust-9", "sale-9p", 100_000)
            .await
            .is_err()
    );
    assert!(
        earn_loyalty_points_scoped(&ctx, &earn, "cust-9", "sale-9o", 100_000)
            .await
            .is_err()
    );
    assert!(
        earn_loyalty_points_scoped(&ctx, &earn, "cust-9", "sale-9l", 999_999)
            .await
            .is_err()
    );
    assert!(
        earn_loyalty_points_scoped(&ctx, &earn, "", "sale-9l", 100_000)
            .await
            .is_err()
    );

    // Redeem refusals: non-positive, insufficient, ghost account/sale.
    assert!(
        redeem_loyalty_points_scoped(&ctx, &redeem, "cust-9", 0, "sale-9l")
            .await
            .is_err()
    );
    assert!(
        redeem_loyalty_points_scoped(&ctx, &redeem, "cust-9", -5, "sale-9l")
            .await
            .is_err()
    );
    assert!(
        redeem_loyalty_points_scoped(&ctx, &redeem, "cust-9", 10_000, "sale-9l")
            .await
            .is_err()
    );
    assert!(
        redeem_loyalty_points_scoped(&ctx, &redeem, "ghost", 1, "sale-9l")
            .await
            .is_err()
    );
    assert!(
        redeem_loyalty_points_scoped(&ctx, &redeem, "cust-9", 1, "ghost")
            .await
            .is_err()
    );

    // Points value + tier refusals.
    assert!(get_points_value_scoped(&ctx, &view, -1).await.is_err());
    assert_eq!(
        get_points_value_scoped(&ctx, &view, i64::MAX)
            .await
            .unwrap(),
        i64::MAX,
        "1:1 ratio, no overflow"
    );
    let mut ghost_tier = tiers[0].clone();
    ghost_tier.id = "ghost-tier".into();
    assert!(
        update_loyalty_tier_scoped(&ctx, &manage, &ghost_tier)
            .await
            .is_err()
    );
    let mut bad_tier = tiers[0].clone();
    bad_tier.name = "".into();
    assert!(
        update_loyalty_tier_scoped(&ctx, &manage, &bad_tier)
            .await
            .is_err()
    );
}

// ── Slice 30e: loyalty fault doors ──────────────────────────────────
//
// Slice 9 pinned gates and earn/redeem refusals, but no fault ever
// reached a loyalty door: the `store db lock` arm of all eight scoped
// doors and the query-error closing lines were unexercised. A fault
// swallowed as an empty account list (or a zero balance) would present
// a broken store as a store whose customers have no points; a fault
// misreported as a denial would send an operator to fix permissions
// when the database is broken.

fn s30e_poison_store_lock(bridge: &TestBridge, store_id: &str) {
    let conn = bridge.db_manager().open_store(store_id).unwrap();
    let clone = std::sync::Arc::clone(&conn);
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the store lock for the test");
    })
    .join();
    assert!(conn.lock().is_err(), "the store lock must be poisoned");
}

/// Every scoped loyalty door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all eight.
async fn s30e_all_loyalty_doors(
    bridge: &TestBridge,
    view: &str,
    earn: &str,
    redeem: &str,
    manage: &str,
    tier: &LoyaltyTier,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "get_account",
            get_loyalty_account_scoped(&ctx, view, "cust-9")
                .await
                .map(|_| ()),
        ),
        (
            "list_accounts",
            list_loyalty_accounts_scoped(&ctx, view).await.map(|_| ()),
        ),
        (
            "earn",
            earn_loyalty_points_scoped(&ctx, earn, "cust-9", "sale-9l", 100_000)
                .await
                .map(|_| ()),
        ),
        (
            "redeem",
            redeem_loyalty_points_scoped(&ctx, redeem, "cust-9", 1, "sale-9l")
                .await
                .map(|_| ()),
        ),
        (
            "list_tiers",
            list_loyalty_tiers_scoped(&ctx, view).await.map(|_| ()),
        ),
        (
            "update_tier",
            update_loyalty_tier_scoped(&ctx, manage, tier)
                .await
                .map(|_| ()),
        ),
        (
            "points_value",
            get_points_value_scoped(&ctx, view, 100).await.map(|_| ()),
        ),
        (
            "get_or_create",
            get_or_create_loyalty_account_scoped(&ctx, view, "cust-9")
                .await
                .map(|_| ()),
        ),
    ]
}

#[tokio::test]
async fn s30e_poisoned_store_lock_is_internal_for_every_loyalty_door() {
    let bridge = TestBridge::new();
    slice9_seed_loyalty(&bridge);
    let view = bridge.token_granting(permissions::LOYALTY_VIEW).await;
    let earn = bridge.token_granting(permissions::LOYALTY_EARN).await;
    let redeem = bridge.token_granting(permissions::LOYALTY_REDEEM).await;
    let manage = bridge.token_granting(permissions::LOYALTY_MANAGE).await;
    let tiers = list_loyalty_tiers_scoped(&bridge.ctx(), &view)
        .await
        .unwrap();
    // Control: the same setup answers before the poison.
    assert!(
        list_loyalty_accounts_scoped(&bridge.ctx(), &view)
            .await
            .is_ok()
    );
    s30e_poison_store_lock(&bridge, "store-pin");

    let doors = s30e_all_loyalty_doors(&bridge, &view, &earn, &redeem, &manage, &tiers[0]).await;
    assert_eq!(doors.len(), 8, "every scoped loyalty door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s30e_broken_store_tables_refuse_not_empty_for_loyalty_doors() {
    // With the loyalty tables gone, every store-reading door faults as
    // a Core (Db) error. `points_value` is the one pure conversion: it
    // reads no table, so it is excluded here and pinned by the poison
    // sweep above (its lock arm) instead.
    let bridge = TestBridge::new();
    slice9_seed_loyalty(&bridge);
    let view = bridge.token_granting(permissions::LOYALTY_VIEW).await;
    let earn = bridge.token_granting(permissions::LOYALTY_EARN).await;
    let redeem = bridge.token_granting(permissions::LOYALTY_REDEEM).await;
    let manage = bridge.token_granting(permissions::LOYALTY_MANAGE).await;
    let tiers = list_loyalty_tiers_scoped(&bridge.ctx(), &view)
        .await
        .unwrap();
    get_or_create_loyalty_account_scoped(&bridge.ctx(), &view, "cust-9")
        .await
        .unwrap();
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS loyalty_transactions;
             DROP TABLE IF EXISTS loyalty_accounts;
             DROP TABLE IF EXISTS loyalty_tiers;
             DROP TABLE IF EXISTS customers;
             DROP TABLE IF EXISTS sales;",
        )
        .unwrap();
    }
    let doors = s30e_all_loyalty_doors(&bridge, &view, &earn, &redeem, &manage, &tiers[0]).await;
    assert_eq!(doors.len(), 8, "every scoped loyalty door is swept");
    for (door, result) in doors {
        if door == "points_value" {
            assert!(
                result.is_ok(),
                "points_value is a pure conversion and reads no table: {result:?}"
            );
            continue;
        }
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store tables must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s30e_broken_identity_db_is_core_not_a_denial_at_the_loyalty_gate() {
    // The gate distinguishes "no grant" (PermissionDenied) from "the
    // identity DB cannot answer" (Core): collapsing the second into
    // the first would tell an operator to fix permissions when the
    // database is broken.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    let result =
        require_loyalty_permission(&bridge.ctx(), "user-x", permissions::LOYALTY_VIEW).await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "a broken identity DB must fault as Core, not deny: {result:?}"
    );
}

#[tokio::test]
async fn s30e_redeem_and_update_tier_refuse_invalid_session_and_cross_walls() {
    // Slice 9 pinned InvalidSession on five doors; redeem and
    // update-tier are the two it missed. The earn grant alone must
    // also not read accounts or tiers (the mirror of the view-token
    // write walls slice 9 pinned).
    let bridge = TestBridge::new();
    slice9_seed_loyalty(&bridge);
    let view = bridge.token_granting(permissions::LOYALTY_VIEW).await;
    let earn = bridge.token_granting(permissions::LOYALTY_EARN).await;
    let ctx = bridge.ctx();
    let tiers = list_loyalty_tiers_scoped(&ctx, &view).await.unwrap();

    assert!(matches!(
        redeem_loyalty_points_scoped(&ctx, "bogus", "cust-9", 1, "sale-9l").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        update_loyalty_tier_scoped(&ctx, "bogus", &tiers[0]).await,
        Err(BridgeError::InvalidSession)
    ));
    for (door, result) in [
        (
            "get_account",
            get_loyalty_account_scoped(&ctx, &earn, "cust-9")
                .await
                .map(|_| ()),
        ),
        (
            "list_accounts",
            list_loyalty_accounts_scoped(&ctx, &earn).await.map(|_| ()),
        ),
        (
            "list_tiers",
            list_loyalty_tiers_scoped(&ctx, &earn).await.map(|_| ()),
        ),
        (
            "points_value",
            get_points_value_scoped(&ctx, &earn, 100).await.map(|_| ()),
        ),
        (
            "get_or_create",
            get_or_create_loyalty_account_scoped(&ctx, &earn, "cust-9")
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(&result, Err(BridgeError::PermissionDenied(_))),
            "loyalty:earn must not pass the {door} view wall: {result:?}"
        );
    }
    // The refused get_or_create must not have created the account.
    assert!(
        get_loyalty_account_scoped(&ctx, &view, "cust-9")
            .await
            .unwrap()
            .is_none(),
        "a denied get_or_create must write nothing"
    );
}
