//! Command-level tests for the loyalty doors.
//!
//! The bridge carries the bodies (and a suite); this file proves the eight
//! generated doors on the shell: session resolve, the loyalty:view / earn /
//! redeem / manage split, and the two store-side guards that make the earn door
//! honest (a completed sale belonging to the customer, at the sale's own total).

use super::*;

use kasirmu_core::permissions;

use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-loyalty-owner";
const VIEWER: &str = "tok-loyalty-viewer";
const CUSTOMER: &str = "cust-loyalty";
const SALE: &str = "sale-loyalty";
const STORE: &str = "store-a";

fn loyalty_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-loyalty-viewer', 'Loyalty Viewer', '[\"loyalty:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-loyalty-owner', 'loyalty-owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-loyalty-viewer', 'loyalty-viewer', 'hash', 'Viewer', 'role-loyalty-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let conn = state.db_manager.open_store(STORE).unwrap();
        let db = conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
        kasirmu_core::Store::new(&db).seed_default_roles().unwrap();
        db.execute_batch(&format!(
            "INSERT INTO customers (id, name) VALUES ('{CUSTOMER}', 'Ani');
             INSERT OR IGNORE INTO loyalty_tiers (id, name, min_points, points_per_unit, earn_multiplier_millionths, colour, sort_order)
                VALUES ('tier-bronze', 'Bronze', 0, 10, 1000000, '#b08d57', 0);
             INSERT INTO sales (id, status, total_minor, currency, line_count, customer_id, created_at, updated_at)
                VALUES ('{SALE}', 'completed', 100000, 'IDR', 1, '{CUSTOMER}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                       ('sale-loyalty-redeem', 'completed', 5000, 'IDR', 1, '{CUSTOMER}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                       ('sale-loyalty-overdraft', 'completed', 5000, 'IDR', 1, '{CUSTOMER}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                       ('sale-loyalty-negative', 'completed', 5000, 'IDR', 1, '{CUSTOMER}', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"
        ))
        .unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (OWNER, "user-loyalty-owner", "role-owner"),
            (VIEWER, "user-loyalty-viewer", "role-loyalty-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-loyalty".to_string(),
                    STORE.to_string(),
                    "inst-loyalty".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn loyalty_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

#[tokio::test]
async fn the_tier_doors_list_and_update_the_ladder() {
    let (app, _dir) = loyalty_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();

    let tiers = loyalty_ok(
        "list_loyalty_tiers_scoped",
        list_loyalty_tiers_scoped(owner.clone(), state.clone()).await,
    );
    // The provisioned baseline already seeds tier-bronze; the fixture's
    // INSERT OR IGNORE keeps whichever row is there and the case reads it back.
    let mut bronze = tiers
        .iter()
        .find(|t| t.id == "tier-bronze")
        .expect("the baseline seeds the bronze tier")
        .clone();
    bronze.name = "Bronze Plus".into();
    // A ladder must keep one tier at zero points, so the bronze row stays at 0
    // and the update moves only the presentation fields.
    bronze.colour = "#8a6a2f".into();

    let updated = loyalty_ok(
        "update_loyalty_tier_scoped",
        update_loyalty_tier_scoped(owner.clone(), bronze, state.clone()).await,
    );
    assert_eq!(updated.name, "Bronze Plus");
    assert_eq!(updated.min_points, 0);
    assert_eq!(updated.colour, "#8a6a2f");

    let reread = loyalty_ok(
        "reread tiers",
        list_loyalty_tiers_scoped(owner.clone(), state.clone()).await,
    );
    let bronze_again = reread
        .iter()
        .find(|t| t.id == "tier-bronze")
        .expect("bronze survives the update");
    assert_eq!(bronze_again.name, "Bronze Plus");

    let mut ghost = bronze_again.clone();
    ghost.id = "tier-ghost".into();
    let missing = update_loyalty_tier_scoped(owner, ghost, state.clone()).await;
    assert!(missing.is_err(), "a ghost tier must refuse: {missing:?}");
}

#[tokio::test]
async fn an_account_reads_creates_and_lists_through_the_session_store() {
    let (app, _dir) = loyalty_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();

    // Nothing exists for this customer yet.
    let before = loyalty_ok(
        "get_loyalty_account_scoped",
        get_loyalty_account_scoped(owner.clone(), CUSTOMER.into(), state.clone()).await,
    );
    assert!(before.is_none());

    let created = loyalty_ok(
        "get_or_create_loyalty_account_scoped",
        get_or_create_loyalty_account_scoped(owner.clone(), CUSTOMER.into(), state.clone()).await,
    );
    assert_eq!(created.customer_id, CUSTOMER);
    assert_eq!(created.points, 0);

    let account = loyalty_ok(
        "get after create",
        get_loyalty_account_scoped(owner.clone(), CUSTOMER.into(), state.clone()).await,
    )
    .expect("the account exists now");
    assert_eq!(account.account.id, created.id);

    let listed = loyalty_ok(
        "list_loyalty_accounts_scoped",
        list_loyalty_accounts_scoped(owner.clone(), state.clone()).await,
    );
    assert!(listed.iter().any(|a| a.account.id == created.id));

    let ghost_customer =
        get_or_create_loyalty_account_scoped(owner, "cust-not-in-the-db".into(), state.clone())
            .await;
    assert!(
        ghost_customer.is_err(),
        "an account needs a real customer row: {ghost_customer:?}"
    );
}

#[tokio::test]
async fn earning_is_bound_to_the_sale_row_and_redeeming_spends_the_balance() {
    let (app, _dir) = loyalty_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();

    // The earn door reads the sale: a total that disagrees with the row is refused.
    let forged = earn_loyalty_points_scoped(
        owner.clone(),
        CUSTOMER.into(),
        SALE.into(),
        999_999,
        state.clone(),
    )
    .await;
    assert!(
        forged.is_err(),
        "an earn total must match the sale row: {forged:?}"
    );

    let earned = loyalty_ok(
        "earn_loyalty_points_scoped",
        earn_loyalty_points_scoped(
            owner.clone(),
            CUSTOMER.into(),
            SALE.into(),
            100_000,
            state.clone(),
        )
        .await,
    );
    assert!(earned.points > 0, "a 1000-unit sale must earn: {earned:?}");
    assert_eq!(earned.txn_type, "earn");

    let replay = loyalty_ok(
        "replay earn",
        earn_loyalty_points_scoped(
            owner.clone(),
            CUSTOMER.into(),
            SALE.into(),
            100_000,
            state.clone(),
        )
        .await,
    );
    assert_eq!(
        replay.id, earned.id,
        "earning twice on one sale returns the original award"
    );

    let balance = loyalty_ok(
        "account after earn",
        get_loyalty_account_scoped(owner.clone(), CUSTOMER.into(), state.clone()).await,
    )
    .expect("account");
    assert_eq!(balance.account.points, earned.points);

    let redeemable = loyalty_ok(
        "get_points_value_scoped",
        get_points_value_scoped(owner.clone(), 10, state.clone()).await,
    );
    assert_eq!(redeemable, 10, "one point is one minor unit");

    let redeemed = loyalty_ok(
        "redeem_loyalty_points_scoped",
        redeem_loyalty_points_scoped(
            owner.clone(),
            CUSTOMER.into(),
            10,
            "sale-loyalty-redeem".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(redeemed.discount_minor, 10);
    let after = loyalty_ok(
        "account after redeem",
        get_loyalty_account_scoped(owner.clone(), CUSTOMER.into(), state.clone()).await,
    )
    .expect("account");
    assert_eq!(after.account.points, earned.points - 10);

    let overdraft = redeem_loyalty_points_scoped(
        owner.clone(),
        CUSTOMER.into(),
        earned.points + 1,
        "sale-loyalty-overdraft".into(),
        state.clone(),
    )
    .await;
    assert!(
        overdraft.is_err(),
        "redeeming past the balance must refuse: {overdraft:?}"
    );
    let negative = redeem_loyalty_points_scoped(
        owner.clone(),
        CUSTOMER.into(),
        -1,
        "sale-loyalty-negative".into(),
        state.clone(),
    )
    .await;
    assert!(negative.is_err(), "a negative redemption must refuse");
    let negative_value = get_points_value_scoped(owner, -1, state.clone()).await;
    assert!(negative_value.is_err(), "a negative value must refuse");
}

#[tokio::test]
async fn a_viewer_reads_and_every_write_door_refuses() {
    let (app, _dir) = loyalty_state();
    let state = app.state::<AppState>();
    let owner = OWNER.to_string();
    let viewer = VIEWER.to_string();

    // View-gated doors: reads, the account touch, and the points conversion.
    loyalty_ok(
        "viewer tiers",
        list_loyalty_tiers_scoped(viewer.clone(), state.clone()).await,
    );
    let account = loyalty_ok(
        "viewer create account",
        get_or_create_loyalty_account_scoped(viewer.clone(), CUSTOMER.into(), state.clone()).await,
    );
    assert_eq!(account.customer_id, CUSTOMER);
    loyalty_ok(
        "viewer points value",
        get_points_value_scoped(viewer.clone(), 5, state.clone()).await,
    );

    let mut tier = loyalty_ok(
        "tier row",
        list_loyalty_tiers_scoped(owner.clone(), state.clone()).await,
    )[0]
    .clone();
    tier.name = "Viewer Edit".into();

    // The bridge gate is its own door over the global identity db; the
    // shims no longer name it, so only a test can keep it honest.
    kasirmu_bridge::loyalty::require_loyalty_permission(
        &state.bridge_ctx(),
        "user-loyalty-owner",
        permissions::LOYALTY_VIEW,
    )
    .await
    .map_err(AppError::from)
    .expect("the owner holds every loyalty grant");
    let adapter_refusal = kasirmu_bridge::loyalty::require_loyalty_permission(
        &state.bridge_ctx(),
        "user-loyalty-viewer",
        permissions::LOYALTY_MANAGE,
    )
    .await
    .map_err(AppError::from);
    assert!(
        matches!(adapter_refusal, Err(AppError::PermissionDenied(_))),
        "the bridge gate must still refuse: {adapter_refusal:?}"
    );

    let refused = [
        earn_loyalty_points_scoped(
            viewer.clone(),
            CUSTOMER.into(),
            SALE.into(),
            100_000,
            state.clone(),
        )
        .await
        .map(|_| ()),
        redeem_loyalty_points_scoped(
            viewer.clone(),
            CUSTOMER.into(),
            1,
            "sale-viewer".into(),
            state.clone(),
        )
        .await
        .map(|_| ()),
        update_loyalty_tier_scoped(viewer.clone(), tier, state.clone())
            .await
            .map(|_| ()),
    ];
    for (index, result) in refused.into_iter().enumerate() {
        assert!(
            matches!(result, Err(AppError::PermissionDenied(_))),
            "write door {index} must refuse a loyalty:view viewer: {result:?}"
        );
    }
}
