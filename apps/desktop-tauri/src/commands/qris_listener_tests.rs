//! Command-level tests for the three QRIS notification-listener wrappers.
//!
//! The bridge body is tested in crates/kasirmu-bridge/src/qris_listener_tests.rs;
//! these cases pin what the desktop shell adds: the desktop status shape (the
//! Android arm is unreachable in a desktop test run, so a swapped label would
//! otherwise only surface on a tablet), the SALES_PROCESS gate on all three
//! doors, and that a parsed push reaches the DTO unchanged on its way to the
//! event sink.
//!
//! All three doors are gated on the same permission, so the discriminator here
//! is role-owner ("*") against role-auditor (read-only), plus a ghost token.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

/// Fresh global identity DB with the two preset roles these cases separate.
fn state_with_users() -> (AppState, String, String) {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-auditor', 'auditor', 'hash', 'Auditor', 'role-auditor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    (
        AppState::for_test_with_conn(conn),
        "user-owner".into(),
        "user-auditor".into(),
    )
}

fn session_for(state: &AppState, user_id: &str) -> String {
    let token = format!("token-{user_id}");
    let mut sessions = state.session_store.write().unwrap();
    sessions.insert(
        token.clone(),
        SessionContext::new(
            user_id.into(),
            if user_id == "user-owner" {
                "role-owner".into()
            } else {
                "role-auditor".into()
            },
            format!("term-{user_id}"),
            "store-1".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    token
}

/// The desktop answer is "supported but off": the listener is an Android
/// feature, and claiming it on a desktop install would offer a control that
/// cannot do anything.
#[tokio::test]
async fn status_answers_the_desktop_shape_and_gates_on_sales_process() {
    let (state, owner, auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let owner_token = session_for(st.inner(), &owner);
    let auditor_token = session_for(st.inner(), &auditor);

    let status = get_qris_listener_status_scoped(owner_token, st.clone())
        .await
        .unwrap();
    assert_eq!(status.platform, "desktop");
    assert!(!status.is_supported, "a desktop install cannot listen");
    assert!(!status.is_enabled);
    assert!(!status.is_connected);

    let refused = get_qris_listener_status_scoped(auditor_token, st.clone()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "a read-only auditor lacks sales:process: {refused:?}"
    );

    let ghost = get_qris_listener_status_scoped("ghost".into(), st.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

/// Opening the OS settings screen is the only WRITE-ish door of the three:
/// it is still gated on sales:process (the feature's own grant), and on
/// desktop it is a deliberate no-op that reports success.
#[tokio::test]
async fn open_settings_is_a_gated_no_op_on_desktop() {
    let (state, owner, auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let owner_token = session_for(st.inner(), &owner);
    let auditor_token = session_for(st.inner(), &auditor);

    assert!(
        open_qris_listener_settings_scoped(owner_token, st.clone())
            .await
            .is_ok()
    );
    let refused = open_qris_listener_settings_scoped(auditor_token, st.clone()).await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
    let ghost = open_qris_listener_settings_scoped("ghost".into(), st.clone()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

/// A real-shaped BCA push parses into the DTO the UI consumes, including the
/// formatted rupiah string; a promo push is a silent None rather than an error.
#[tokio::test]
async fn simulate_parses_a_payment_and_ignores_a_promo() {
    let (state, owner, auditor) = state_with_users();
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    let st = app.state::<AppState>();
    let owner_token = session_for(st.inner(), &owner);
    let auditor_token = session_for(st.inner(), &auditor);

    let payment = simulate_qris_notification_scoped(
        owner_token.clone(),
        SimulateQrisNotificationArgs {
            package_name: None,
            title: Some("BCA mobile".into()),
            text: "QRIS Masuk: Rp 50.000 dari BUDI".into(),
            timestamp_ms: Some(1_700_000_000_000),
        },
        st.clone(),
    )
    .await
    .unwrap()
    .expect("an incoming payment parses");
    assert_eq!(payment.provider, "BCA");
    assert_eq!(payment.amount_minor, 50_000);
    assert!(payment.amount_formatted.contains("50.000"));
    assert_eq!(payment.package_name, "com.bca");
    assert_eq!(payment.timestamp_ms, 1_700_000_000_000);
    assert_eq!(payment.sender_name.as_deref(), Some("BUDI"));

    let promo = simulate_qris_notification_scoped(
        owner_token,
        SimulateQrisNotificationArgs {
            package_name: Some("com.bca".into()),
            title: None,
            text: "Promo cashback 50% hari ini!".into(),
            timestamp_ms: None,
        },
        st.clone(),
    )
    .await
    .unwrap();
    assert!(promo.is_none(), "a promo push is not a payment");

    let refused = simulate_qris_notification_scoped(
        auditor_token,
        SimulateQrisNotificationArgs {
            package_name: None,
            title: None,
            text: "QRIS Masuk: Rp 1.000 dari X".into(),
            timestamp_ms: None,
        },
        st.clone(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );
}
