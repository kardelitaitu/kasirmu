use super::*;

#[test]
fn quantities_reject_negative_values() {
    assert!(validate_quantity("counted_qty", -1).is_err());
    assert!(validate_quantity("counted_qty", 0).is_ok());
}

#[test]
fn difference_is_checked() {
    assert_eq!(difference(Some(8), 10).unwrap(), -2);
    assert_eq!(difference(None, 10).unwrap(), 0);
    assert!(difference(Some(i64::MAX), i64::MIN).is_err());
}

#[test]
fn create_args_ignore_no_actor_field() {
    let args: CreateStockCountArgs =
        serde_json::from_str(r#"{"countType":"full","notes":"cycle","countedBy":"forged"}"#)
            .unwrap();
    assert_eq!(args.count_type, "full");
    assert_eq!(args.notes, "cycle");
}

// ── The doors themselves (round 11) ──────────────────────────────────
//
// The cases above pin the two local seams; the ten doors had never run, so a
// delegation could be broken (wrong argument order, dropped permission check,
// stale DTO shape) with every test still green. These drive them through a mock
// app against a seeded store, and pin the one place this shell deliberately
// disagrees with the bridge: a no-op draft -> draft transition is refused here.

use kasirmu_core::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const SHIM_TOKEN: &str = "tok-counts-shim";
const VIEWER_TOKEN: &str = "tok-counts-viewer";
const SHIM_SKU: &str = "COUNT-SHIM-1";
/// A second product, because a count holds at most one line per SKU.
const SHIM_SKU_2: &str = "COUNT-SHIM-2";

fn counts_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let dir = tempdir();
    let conn = migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-counts', 'counts', 'hash', 'Counts', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions, created_at, updated_at)
         VALUES ('role-counts-viewer', 'Counts Viewer', '[\"reports:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-counts-viewer', 'counts-viewer', 'hash', 'Viewer', 'role-counts-viewer', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let mut state = crate::state::AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
    {
        let store_db = state.db_manager.open_store("default").unwrap();
        let db = store_db.lock().unwrap();
        kasirmu_core::migrations::seed_provisioned_baseline(&db);
        db.execute(
            "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency)
             VALUES ('p-counts', ?1, 'Counted Widget', 1000, 'IDR'),
                    ('p-counts-2', 'COUNT-SHIM-2', 'Exact Widget', 1000, 'IDR')",
            [SHIM_SKU],
        )
        .unwrap();
        // complete refuses a duplicate counted line per SKU, so a fixture
        // that wants two discrepancies needs a second product.
        db.execute(
            "INSERT OR IGNORE INTO products (id, sku, name, price_minor, currency)
             VALUES ('p-counts-2', ?1, 'Second Widget', 500, 'IDR')",
            [SHIM_SKU_2],
        )
        .unwrap();
    }
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (SHIM_TOKEN, "user-counts", "role-owner"),
            (VIEWER_TOKEN, "user-counts-viewer", "role-counts-viewer"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "terminal-1".to_string(),
                    "default".to_string(),
                    "default-store-pos".to_string(),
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

fn counts_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} failed: {error:?}"),
    }
}

fn count_args(kind: &str) -> CreateStockCountArgs {
    CreateStockCountArgs {
        count_type: kind.into(),
        notes: format!("Shim {kind} count"),
    }
}

fn line_args(count_id: &str, expected_qty: i64) -> AddCountLineArgs {
    AddCountLineArgs {
        count_id: count_id.into(),
        sku: SHIM_SKU.into(),
        product_name: "Counted Widget".into(),
        expected_qty,
    }
}

fn line_args_for(
    count_id: &str,
    sku: &str,
    product_name: &str,
    expected_qty: i64,
) -> AddCountLineArgs {
    AddCountLineArgs {
        count_id: count_id.into(),
        sku: sku.into(),
        product_name: product_name.into(),
        expected_qty,
    }
}

#[tokio::test]
async fn the_count_doors_create_read_list_and_edit_lines() {
    let (app, _dir) = counts_state();
    let state = app.state::<crate::state::AppState>();
    let token = SHIM_TOKEN.to_string();

    let created = counts_ok(
        "create_stock_count_scoped",
        create_stock_count_scoped(token.clone(), count_args("full"), state.clone()).await,
    );
    assert_eq!(created.status, "draft");
    assert_eq!(created.count_type, "full");
    assert_eq!(created.notes, "Shim full count");

    let fetched = counts_ok(
        "get_stock_count_scoped",
        get_stock_count_scoped(token.clone(), created.id.clone(), state.clone()).await,
    );
    assert_eq!(fetched.expect("the count just created").id, created.id);

    let ghost = counts_ok(
        "get_stock_count_scoped ghost",
        get_stock_count_scoped(token.clone(), "ghost-count".into(), state.clone()).await,
    );
    assert!(ghost.is_none());

    counts_ok(
        "create second",
        create_stock_count_scoped(token.clone(), count_args("cyclic"), state.clone()).await,
    );
    let listed = counts_ok(
        "list_stock_counts_scoped",
        list_stock_counts_scoped(token.clone(), state.clone()).await,
    );
    assert_eq!(listed.len(), 2);

    let line = counts_ok(
        "add_count_line_scoped",
        add_count_line_scoped(token.clone(), line_args(&created.id, 10), state.clone()).await,
    );
    assert_eq!(line.expected_qty, 10);
    assert_eq!(line.counted_qty, None);
    assert_eq!(line.difference, 0);

    counts_ok(
        "update_count_line_scoped",
        update_count_line_scoped(
            token.clone(),
            UpdateCountLineArgs {
                line_id: line.id.clone(),
                counted_qty: Some(7),
                notes: "seven on the shelf".into(),
            },
            state.clone(),
        )
        .await,
    );

    let lines = counts_ok(
        "get_count_lines_scoped",
        get_count_lines_scoped(token.clone(), created.id.clone(), state.clone()).await,
    );
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].counted_qty, Some(7));
    assert_eq!(lines[0].difference, -3);
    assert_eq!(lines[0].notes, "seven on the shelf");

    counts_ok(
        "remove_count_line_scoped",
        remove_count_line_scoped(
            token,
            RemoveCountLineArgs { line_id: line.id },
            state.clone(),
        )
        .await,
    );
    let emptied = counts_ok(
        "get_count_lines_scoped emptied",
        get_count_lines_scoped(SHIM_TOKEN.into(), created.id.clone(), state.clone()).await,
    );
    assert!(emptied.is_empty());
}

#[tokio::test]
async fn the_local_status_door_refuses_a_no_op_draft_transition() {
    let (app, _dir) = counts_state();
    let state = app.state::<crate::state::AppState>();
    let token = SHIM_TOKEN.to_string();

    let count = counts_ok(
        "create",
        create_stock_count_scoped(token.clone(), count_args("spot"), state.clone()).await,
    );

    // The shell's set is four pairs; the bridge's twin also allows draft -> draft.
    let no_op = update_stock_count_status_scoped(
        token.clone(),
        count.id.clone(),
        "draft".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(&no_op, Err(AppError::Invalid(message)) if message.contains("invalid stock count status transition")),
        "a no-op draft transition must be refused, got {no_op:?}"
    );

    let bad_name = update_stock_count_status_scoped(
        token.clone(),
        count.id.clone(),
        "archived".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(&bad_name, Err(AppError::Invalid(message)) if message.contains("invalid status: archived")),
        "an unknown status must name itself, got {bad_name:?}"
    );

    counts_ok(
        "draft -> in_progress",
        update_stock_count_status_scoped(
            token.clone(),
            count.id.clone(),
            "in_progress".into(),
            state.clone(),
        )
        .await,
    );
    let reopened = counts_ok(
        "reread",
        get_stock_count_scoped(token.clone(), count.id.clone(), state.clone()).await,
    )
    .expect("the count still exists");
    assert_eq!(reopened.status, "in_progress");
    assert!(reopened.updated_at >= count.updated_at);

    counts_ok(
        "in_progress -> in_progress",
        update_stock_count_status_scoped(
            token.clone(),
            count.id.clone(),
            "in_progress".into(),
            state.clone(),
        )
        .await,
    );

    let ghost = update_stock_count_status_scoped(
        token.clone(),
        "ghost-count".into(),
        "cancelled".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(&ghost, Err(AppError::Invalid(message)) if message.contains("stock count not found")),
        "an unknown id must be named, got {ghost:?}"
    );

    counts_ok(
        "in_progress -> cancelled",
        update_stock_count_status_scoped(token, count.id, "cancelled".into(), state.clone()).await,
    );
}

#[tokio::test]
async fn updating_a_completed_count_is_refused_as_no_longer_editable() {
    let (app, _dir) = counts_state().await;
    let state = app.state::<crate::state::AppState>();
    let token = SHIM_TOKEN.to_string();
    let count = counts_ok(
        "create",
        create_stock_count_scoped(token.clone(), count_args("spot"), state.clone()).await,
    );
    counts_ok(
        "complete",
        complete_stock_count_scoped(
            token.clone(),
            CompleteStockCountArgs {
                count_id: count.id.clone(),
            },
            state.clone(),
        )
        .await,
    );
    let result =
        update_stock_count_status_scoped(token, count.id, "in_progress".into(), state).await;
    assert!(
        matches!(&result, Err(AppError::Invalid(message)) if message.contains("no longer editable")),
        "completed counts must refuse edits, got {result:?}"
    );
}

#[tokio::test]
async fn completing_a_count_freezes_it_and_returns_the_adjustments() {
    let (app, _dir) = counts_state();
    let state = app.state::<crate::state::AppState>();
    let token = SHIM_TOKEN.to_string();

    let count = counts_ok(
        "create",
        create_stock_count_scoped(token.clone(), count_args("full"), state.clone()).await,
    );
    let short = counts_ok(
        "add line",
        add_count_line_scoped(token.clone(), line_args(&count.id, 10), state.clone()).await,
    );
    counts_ok(
        "count the line",
        update_count_line_scoped(
            token.clone(),
            UpdateCountLineArgs {
                line_id: short.id.clone(),
                counted_qty: Some(4),
                notes: "six missing".into(),
            },
            state.clone(),
        )
        .await,
    );
    // The exact line counts a DIFFERENT sku: two counted lines for one sku
    // are refused at completion (each states the product total).
    let exact = counts_ok(
        "add exact line",
        add_count_line_scoped(
            token.clone(),
            line_args_for(&count.id, SHIM_SKU_2, "Second Widget", 2),
            state.clone(),
        )
        .await,
    );
    counts_ok(
        "count exact line",
        update_count_line_scoped(
            token.clone(),
            UpdateCountLineArgs {
                line_id: exact.id,
                counted_qty: Some(2),
                notes: String::default(),
            },
            state.clone(),
        )
        .await,
    );

    let adjustments = counts_ok(
        "complete_stock_count_scoped",
        complete_stock_count_scoped(
            token.clone(),
            CompleteStockCountArgs {
                count_id: count.id.clone(),
            },
            state.clone(),
        )
        .await,
    );
    assert!(!adjustments.is_empty(), "a short line must adjust stock");

    let completed = counts_ok(
        "reread completed",
        get_stock_count_scoped(token.clone(), count.id.clone(), state.clone()).await,
    )
    .expect("the completed count still exists");
    assert_eq!(completed.status, "completed");

    let late = add_count_line_scoped(token.clone(), line_args(&count.id, 1), state.clone()).await;
    assert!(
        matches!(&late, Err(AppError::Invalid(message)) if message.contains("no longer editable")),
        "a completed count must refuse new lines, got {late:?}"
    );

    let ledger = counts_ok(
        "list_stock_adjustments_scoped",
        list_stock_adjustments_scoped(token, state.clone()).await,
    );
    assert!(!ledger.is_empty());
}

#[tokio::test]
async fn every_count_door_refuses_a_session_without_the_grant() {
    let (app, _dir) = counts_state();
    let state = app.state::<crate::state::AppState>();
    let viewer = VIEWER_TOKEN.to_string();

    let no_create =
        create_stock_count_scoped(viewer.clone(), count_args("full"), state.clone()).await;
    assert!(
        matches!(no_create, Err(AppError::PermissionDenied(_))),
        "create must refuse a viewer"
    );
    let no_list = list_stock_counts_scoped(viewer.clone(), state.clone()).await;
    assert!(
        matches!(no_list, Err(AppError::PermissionDenied(_))),
        "list must refuse a viewer"
    );
    let no_get = get_stock_count_scoped(viewer.clone(), "count-1".into(), state.clone()).await;
    assert!(
        matches!(no_get, Err(AppError::PermissionDenied(_))),
        "get must refuse a viewer"
    );
    let no_lines = get_count_lines_scoped(viewer.clone(), "count-1".into(), state.clone()).await;
    assert!(
        matches!(no_lines, Err(AppError::PermissionDenied(_))),
        "lines must refuse a viewer"
    );
    let no_add =
        add_count_line_scoped(viewer.clone(), line_args("count-1", 1), state.clone()).await;
    assert!(
        matches!(no_add, Err(AppError::PermissionDenied(_))),
        "add must refuse a viewer"
    );
    let no_ledger = list_stock_adjustments_scoped(viewer, state.clone()).await;
    assert!(
        matches!(no_ledger, Err(AppError::PermissionDenied(_))),
        "adjustments must refuse a viewer"
    );

    let invalid = list_stock_counts_scoped("not-a-session".into(), state.clone()).await;
    assert!(matches!(invalid, Err(AppError::InvalidSession)));
}
