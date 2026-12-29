use super::*;
use crate::state::AppState;
use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager;

/// The entity id migration 20260908 seeds for the 'default' tenant — the
/// table's FK to legal_entities refuses any other value on a fresh db.
const SEEDED_ENTITY: &str = "default:default-legal-entity";

fn seed_roles(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // A custom role holding only sales:view — the fiscal reads need
    // settings:read, so this role must be refused on every fiscal read and
    // allowed on the two sale-gated doors.
    // The global db's roles table carries (id, name, description, permissions);
    // the permissions column holds the JSON array as TEXT.
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited sales view', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn flow_state(conn: rusqlite::Connection) -> AppState {
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    let path = temp_dir.keep();
    state.db_manager = StoreDatabaseManager::new(path, migrations::ALL);
    for id in ["default", "store-a"] {
        if let Ok(store_conn) = state.db_manager.open_store(id) {
            let db = store_conn.lock().unwrap();
            kasirmu_core::migrations::seed_provisioned_baseline(&db);
        }
    }
    state
}

fn mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn session(state: &AppState, token: &str, user: &str, role: &str) {
    state.session_store.write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            user.into(),
            role.into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

fn upsert_args(reset: &str, padding: i64) -> UpsertDocumentNumberSequenceArgs {
    UpsertDocumentNumberSequenceArgs {
        legal_entity_id: SEEDED_ENTITY.into(),
        document_kind: "invoice".into(),
        prefix: "INV/".into(),
        reset_period: reset.into(),
        padding,
    }
}

#[tokio::test]
async fn upsert_then_every_read_door_reports_the_series() {
    let conn = migrations::fresh_db();
    seed_roles(&conn);
    let state = flow_state(conn);
    session(&state, "owner-tok", "user-owner", "role-owner");
    let app = mock_app(state);

    upsert_document_number_sequence_scoped(
        "owner-tok".into(),
        upsert_args("yearly", 4),
        app.state(),
    )
    .await
    .unwrap();

    let one = get_document_number_sequence_scoped(
        "owner-tok".into(),
        SEEDED_ENTITY.into(),
        "invoice".into(),
        app.state(),
    )
    .await
    .unwrap()
    .expect("a configured series must read back");
    assert_eq!(one.prefix, "INV/");
    assert_eq!(one.current_value, 0, "upsert never touches the counter");
    assert_eq!(one.reset_period, "yearly");
    assert_eq!(one.padding, 4);

    let all = list_document_number_sequences_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    assert_eq!(all, vec![one.clone()]);

    let for_entity = list_document_number_sequences_for_entity_scoped(
        "owner-tok".into(),
        SEEDED_ENTITY.into(),
        app.state(),
    )
    .await
    .unwrap();
    assert_eq!(for_entity, vec![one]);

    let unconfigured = get_document_number_sequence_scoped(
        "owner-tok".into(),
        SEEDED_ENTITY.into(),
        "receipt".into(),
        app.state(),
    )
    .await
    .unwrap();
    assert!(unconfigured.is_none(), "an unconfigured kind reads None");
}

#[tokio::test]
async fn reconfiguration_keeps_the_live_counter_and_rejects_bad_input() {
    let conn = migrations::fresh_db();
    seed_roles(&conn);
    let state = flow_state(conn);
    session(&state, "owner-tok", "user-owner", "role-owner");
    let app = mock_app(state);

    upsert_document_number_sequence_scoped(
        "owner-tok".into(),
        upsert_args("never", 4),
        app.state(),
    )
    .await
    .unwrap();

    // Move the counter the way a real statutory series advances.
    {
        let conn = app
            .state::<AppState>()
            .db_manager
            .open_store("default")
            .unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE document_number_sequences SET current_value = 41 WHERE legal_entity_id = ?1",
            [SEEDED_ENTITY],
        )
        .unwrap();
    }

    upsert_document_number_sequence_scoped(
        "owner-tok".into(),
        upsert_args("monthly", 2),
        app.state(),
    )
    .await
    .unwrap();

    let seq = get_document_number_sequence_scoped(
        "owner-tok".into(),
        SEEDED_ENTITY.into(),
        "invoice".into(),
        app.state(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        seq.current_value, 41,
        "reconfiguration must not gap a series"
    );
    assert_eq!(seq.reset_period, "monthly");
    assert_eq!(seq.padding, 2);

    let bad_reset = upsert_document_number_sequence_scoped(
        "owner-tok".into(),
        upsert_args("weekly", 4),
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&bad_reset, AppError::Core { message, .. } if message.contains("reset_period")),
        "got: {bad_reset:?}"
    );

    let bad_padding = upsert_document_number_sequence_scoped(
        "owner-tok".into(),
        upsert_args("never", -1),
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(bad_padding, AppError::Core { .. }),
        "got: {bad_padding:?}"
    );
}

#[tokio::test]
async fn fiscal_schemes_read_is_scoped_and_answers_with_an_ordered_list() {
    let conn = migrations::fresh_db();
    seed_roles(&conn);
    let state = flow_state(conn);
    session(&state, "owner-tok", "user-owner", "role-owner");
    let app = mock_app(state);

    let schemes = list_fiscal_schemes_scoped("owner-tok".into(), app.state())
        .await
        .unwrap();
    let mut sorted = schemes.clone();
    sorted.sort_by(|a, b| {
        (a.legal_entity_id.as_str(), a.scheme_code.as_str())
            .cmp(&(b.legal_entity_id.as_str(), b.scheme_code.as_str()))
    });
    assert_eq!(schemes, sorted, "the door promises (entity, code) order");

    let unknown = list_fiscal_schemes_scoped("ghost-tok".into(), app.state()).await;
    assert!(
        matches!(unknown, Err(AppError::InvalidSession { .. })),
        "got: {unknown:?}"
    );
}

#[tokio::test]
async fn gates_refuse_the_lite_session_on_every_fiscal_read() {
    let conn = migrations::fresh_db();
    seed_roles(&conn);
    let state = flow_state(conn);
    session(&state, "lite-tok", "user-lite", "role-lite");
    let app = mock_app(state);

    let get = get_document_number_sequence_scoped(
        "lite-tok".into(),
        SEEDED_ENTITY.into(),
        "invoice".into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(get, Err(AppError::PermissionDenied(_))),
        "get: {get:?}"
    );

    let list = list_document_number_sequences_scoped("lite-tok".into(), app.state()).await;
    assert!(
        matches!(list, Err(AppError::PermissionDenied(_))),
        "list: {list:?}"
    );

    let for_entity = list_document_number_sequences_for_entity_scoped(
        "lite-tok".into(),
        SEEDED_ENTITY.into(),
        app.state(),
    )
    .await;
    assert!(
        matches!(for_entity, Err(AppError::PermissionDenied(_))),
        "for_entity: {for_entity:?}"
    );

    let schemes = list_fiscal_schemes_scoped("lite-tok".into(), app.state()).await;
    assert!(
        matches!(schemes, Err(AppError::PermissionDenied(_))),
        "schemes: {schemes:?}"
    );

    let upsert = upsert_document_number_sequence_scoped(
        "lite-tok".into(),
        upsert_args("never", 4),
        app.state(),
    )
    .await;
    assert!(
        matches!(upsert, Err(AppError::PermissionDenied(_))),
        "upsert: {upsert:?}"
    );

    let issue = issue_tax_invoice_scoped("lite-tok".into(), "sale-x".into(), app.state()).await;
    assert!(
        matches!(issue, Err(AppError::PermissionDenied(_))),
        "issue: {issue:?}"
    );

    // issue_tax_invoice needs sales:process, so the lite role is refused there
    // too. get_sale_statutory_number is the ONE door that answers for
    // sales:view — a number no sale carries reads None.
    let issued = issue_tax_invoice_scoped("lite-tok".into(), "sale-x".into(), app.state()).await;
    assert!(
        matches!(issued, Err(AppError::PermissionDenied(_))),
        "issue: {issued:?}"
    );

    let stamped = get_sale_statutory_number_scoped("lite-tok".into(), "sale-x".into(), app.state())
        .await
        .unwrap();
    assert!(stamped.is_none());
}
