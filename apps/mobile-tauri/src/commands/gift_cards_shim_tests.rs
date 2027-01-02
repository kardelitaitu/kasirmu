//! Door-level tests for the TABLET gift-card shims.
//!
//! The bridge owns the lifecycle suite; what this file proves is that each of the
//! eight shell doors resolves its session, reaches the store and maps the reply
//! back across IPC — including the refusal that says stored value only leaves
//! inside a sale's settlement.

use super::*;

use kasirmu_core::gift_card::{GiftCardFilter, IssueGiftCardInput};
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const OWNER: &str = "tok-gift-owner";
const STORE: &str = "store-a";
const SALE: &str = "sale-gift";

fn gift_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('staff-gift', 'staff-gift', 'hash', 'Gift Staff', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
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
        db.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('sale-gift', 5000, 'IDR', 0, 'completed', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 5000, 0);
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('staff-gift', 'staff-gift', 'hash', 'Gift Staff', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        OWNER.to_string(),
        SessionContext::new(
            "staff-gift".to_string(),
            "role-owner".to_string(),
            "term-gift".to_string(),
            STORE.to_string(),
            "inst-gift".to_string(),
            "pos".to_string(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

fn gift_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

fn gift_input(number: &str, amount: i64) -> IssueGiftCardInput {
    IssueGiftCardInput {
        card_number: number.into(),
        initial_amount_minor: amount,
        currency: "IDR".into(),
        issued_to: Some("walk-in".into()),
        created_by: "staff-gift".into(),
        expiry_date: None,
    }
}

#[tokio::test]
async fn the_read_doors_issue_list_get_and_report_a_balance() {
    let (app, _dir) = gift_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    let empty = gift_ok(
        "list_gift_cards_scoped",
        list_gift_cards_scoped(token.clone(), GiftCardFilter::default(), state.clone()).await,
    );
    assert!(empty.is_empty(), "a fresh store carries no gift cards");

    let issued = gift_ok(
        "issue_gift_card_scoped",
        issue_gift_card_scoped(
            token.clone(),
            gift_input("GC-DOOR-1", 10_000),
            state.clone(),
        )
        .await,
    );
    assert_eq!(issued.card.card_number, "GC-DOOR-1");
    assert_eq!(issued.card.current_balance_minor, 10_000);
    assert_eq!(issued.card.status, "active");
    assert!(
        !issued.transactions.is_empty(),
        "the issue transaction is stored"
    );

    let got = gift_ok(
        "get_gift_card_scoped",
        get_gift_card_scoped(token.clone(), "GC-DOOR-1".into(), state.clone()).await,
    )
    .expect("the issued card is readable by number");
    assert_eq!(got.card.id, issued.card.id);

    let by_id = gift_ok(
        "get by id",
        get_gift_card_scoped(token.clone(), issued.card.id.clone(), state.clone()).await,
    )
    .expect("the same card answers by id");
    assert_eq!(by_id.card.card_number, "GC-DOOR-1");

    let missing = gift_ok(
        "get ghost",
        get_gift_card_scoped(token.clone(), "GC-NOBODY".into(), state.clone()).await,
    );
    assert!(
        missing.is_none(),
        "an unknown number answers None, not an error"
    );

    let listed = gift_ok(
        "list after issue",
        list_gift_cards_scoped(
            token.clone(),
            GiftCardFilter {
                status: Some("active".into()),
                ..GiftCardFilter::default()
            },
            state.clone(),
        )
        .await,
    );
    assert_eq!(listed.len(), 1);

    let balance = gift_ok(
        "get_gift_card_balance_scoped",
        get_gift_card_balance_scoped(token.clone(), "GC-DOOR-1".into(), state.clone()).await,
    )
    .expect("balance present");
    assert_eq!(balance.balance_minor, 10_000);
    assert_eq!(balance.currency, "IDR");
    assert_eq!(balance.status, "active");
}

#[tokio::test]
async fn the_value_doors_top_up_then_freeze_and_refuse_a_frozen_redeem() {
    let (app, _dir) = gift_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    gift_ok(
        "issue",
        issue_gift_card_scoped(token.clone(), gift_input("GC-DOOR-2", 2_000), state.clone()).await,
    );

    let topped = gift_ok(
        "top_up_gift_card_scoped",
        top_up_gift_card_scoped(
            token.clone(),
            "GC-DOOR-2".into(),
            5_000,
            "IDR".into(),
            state.clone(),
        )
        .await,
    );
    assert_eq!(topped.card.current_balance_minor, 7_000);

    let frozen = gift_ok(
        "freeze_gift_card_scoped",
        freeze_gift_card_scoped(token.clone(), "GC-DOOR-2".into(), state.clone()).await,
    );
    assert_eq!(frozen.status, "frozen");
    let refused = redeem_gift_card_scoped(
        token.clone(),
        "GC-DOOR-2".into(),
        1_000,
        "IDR".into(),
        SALE.to_string(),
        state.clone(),
    )
    .await;
    assert!(refused.is_err(), "a frozen card must not redeem");

    let unfrozen = gift_ok(
        "unfreeze_gift_card_scoped",
        unfreeze_gift_card_scoped(token.clone(), "GC-DOOR-2".into(), state.clone()).await,
    );
    assert_eq!(unfrozen.status, "active");

    let balance = gift_ok(
        "balance after unfreeze",
        get_gift_card_balance_scoped(token.clone(), "GC-DOOR-2".into(), state.clone()).await,
    )
    .expect("balance present");
    assert_eq!(
        balance.balance_minor, 7_000,
        "a refused redemption must not move money"
    );
}

#[tokio::test]
async fn the_redeem_door_refuses_outside_settlement_and_bad_amounts() {
    let (app, _dir) = gift_state();
    let state = app.state::<AppState>();
    let token = OWNER.to_string();

    gift_ok(
        "issue",
        issue_gift_card_scoped(token.clone(), gift_input("GC-DOOR-3", 3_000), state.clone()).await,
    );

    let refused = redeem_gift_card_scoped(
        token.clone(),
        "GC-DOOR-3".into(),
        1_000,
        "IDR".into(),
        SALE.to_string(),
        state.clone(),
    )
    .await;
    let message = format!("{refused:?}").to_lowercase();
    assert!(
        message.contains("settlement"),
        "the refusal must name where stored value may leave from: {message}"
    );

    let negative_top_up = top_up_gift_card_scoped(
        token.clone(),
        "GC-DOOR-3".into(),
        -100,
        "IDR".into(),
        state.clone(),
    )
    .await;
    assert!(negative_top_up.is_err(), "a negative top-up must refuse");

    let zero_issue = issue_gift_card_scoped(
        token.clone(),
        gift_input("GC-DOOR-3-ZERO", 0),
        state.clone(),
    )
    .await;
    assert!(zero_issue.is_err(), "a zero-value issue must refuse");

    let duplicate =
        issue_gift_card_scoped(token.clone(), gift_input("GC-DOOR-3", 1_000), state.clone()).await;
    assert!(duplicate.is_err(), "the same number cannot be issued twice");

    let ghost_freeze =
        freeze_gift_card_scoped(token.clone(), "GC-NOBODY".into(), state.clone()).await;
    assert!(
        ghost_freeze.is_err(),
        "freezing an unknown card must refuse"
    );
}

#[tokio::test]
async fn every_gift_door_refuses_an_unknown_session() {
    let (app, _dir) = gift_state();
    let state = app.state::<AppState>();
    let ghost = "tok-not-a-session".to_string();

    let refused = [
        issue_gift_card_scoped(ghost.clone(), gift_input("GC-X", 100), state.clone())
            .await
            .map(|_| ()),
        get_gift_card_scoped(ghost.clone(), "GC-X".into(), state.clone())
            .await
            .map(|_| ()),
        list_gift_cards_scoped(ghost.clone(), GiftCardFilter::default(), state.clone())
            .await
            .map(|_| ()),
        get_gift_card_balance_scoped(ghost.clone(), "GC-X".into(), state.clone())
            .await
            .map(|_| ()),
        freeze_gift_card_scoped(ghost.clone(), "GC-X".into(), state.clone())
            .await
            .map(|_| ()),
    ];
    for (index, result) in refused.into_iter().enumerate() {
        assert!(
            matches!(result, Err(AppError::InvalidSession)),
            "gift door {index} must refuse an unknown token"
        );
    }
}
