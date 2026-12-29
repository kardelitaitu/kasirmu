use super::*;
use kasirmu_bridge::features::all_feature_metadata;
use kasirmu_core::db::Store;
use kasirmu_core::features::feature_key;
use kasirmu_core::migrations::{ALL, fresh_db};
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;
use tempfile::tempdir;

#[test]
fn feature_dto_debug_output() {
    let dto = FeatureDto {
        key: "cash-payment".into(),
        name: "Cash Payment",
        description: "Accept cash",
        group: "Payments",
        enabled: true,
        dependencies: vec![],
    };
    let debug = format!("{dto:?}");
    assert!(debug.contains("Cash Payment"));
}

#[test]
fn feature_dto_serialize_json() {
    let dto = FeatureDto {
        key: "card-payment".into(),
        name: "Card Payment",
        description: "Credit/debit",
        group: "Payments",
        enabled: false,
        dependencies: vec!["cash-payment".into()],
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["key"], "card-payment");
    assert_eq!(json["name"], "Card Payment");
    assert!(!json["enabled"].as_bool().unwrap());
    assert_eq!(json["dependencies"][0], "cash-payment");
}

#[test]
fn set_feature_args_deserialize() {
    let json = r#"{"key":"barcode-scanning","enabled":true}"#;
    let args: SetFeatureArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.key, "barcode-scanning");
    assert!(args.enabled);
}

#[test]
fn set_feature_args_debug() {
    let args = SetFeatureArgs {
        key: "tax-engine".into(),
        enabled: false,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("tax-engine"));
}

// ── SetFeaturesBulkArgs ──────────────────────────────────────

#[test]
fn set_features_bulk_args_deserialize() {
    let json = r#"{"keys": ["simple-retail", "cash-payment"], "enabled": true}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.keys.len(), 2);
    assert_eq!(args.keys[0], "simple-retail");
    assert_eq!(args.keys[1], "cash-payment");
    assert!(args.enabled);
}

#[test]
fn set_features_bulk_args_deserialize_disable() {
    let json = r#"{"keys": ["kitchen-display"], "enabled": false}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.keys.len(), 1);
    assert_eq!(args.keys[0], "kitchen-display");
    assert!(!args.enabled);
}

#[test]
fn set_features_bulk_args_empty_keys() {
    let json = r#"{"keys": [], "enabled": true}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert!(args.keys.is_empty());
    assert!(args.enabled);
}

#[test]
fn set_features_bulk_args_debug() {
    let args = SetFeaturesBulkArgs {
        keys: vec!["hardware".into()],
        enabled: false,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("hardware"));
    assert!(debug.contains("false"));
}

#[test]
fn set_feature_result_debug() {
    let result = SetFeatureResult {
        success: true,
        features: vec![],
        auto_enabled: vec![],
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("true"));
}

#[test]
fn list_all_features_result_serialize() {
    let result = ListAllFeaturesResult { features: vec![] };
    let json = serde_json::to_value(&result).unwrap();
    assert!(json["features"].as_array().unwrap().is_empty());
}

#[test]
fn all_feature_metadata_non_empty() {
    let meta = all_feature_metadata();
    assert!(!meta.is_empty());
}

#[test]
fn all_feature_metadata_no_duplicate_keys() {
    let meta = all_feature_metadata();
    let mut keys: Vec<String> = meta
        .iter()
        .map(|(f, _, _, _)| feature_key(*f).to_string())
        .collect();
    keys.sort();
    let len_before = keys.len();
    keys.dedup();
    assert_eq!(keys.len(), len_before, "duplicate feature keys found");
}

// ── the delegated door keeps its refusals (2026-12-23) ────────────────

fn seed_identity(conn: &rusqlite::Connection) {
    Store::new(conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                            created_at, updated_at)
         VALUES ('user-owner', 'user-owner', 'hash', 'user-owner', 'role-owner', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn owner_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = fresh_db();
    seed_identity(&conn);
    let temp = tempdir().unwrap();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp.path().to_path_buf(), ALL);
    state.session_store.write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-features".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, temp)
}

/// The command body moved into `kasirmu_bridge::features` on 2026-12-23; this
/// leg pins that the door still REFUSES a key the registry does not know rather
/// than reading it as a flag that can be switched off. An unknown key that
/// succeeds would be a silent no-op the UI could show as "saved".
#[tokio::test]
async fn set_feature_refuses_a_key_the_registry_does_not_know() {
    let (app, _temp) = owner_app();
    let err = set_feature(
        "owner-token".into(),
        SetFeatureArgs {
            key: "not-a-real-feature".into(),
            enabled: true,
        },
        app.state(),
    )
    .await
    .expect_err("an unknown feature key must be refused through the tablet door");
    let message = format!("{err:?}");
    assert!(
        message.contains("unknown feature key"),
        "the refusal must name the unknown key: got {message}"
    );
}

// ── session-only read verdict (2026-12-29 gate-debt audit) ───────────────
//
// `list_all_features_scoped` stays deliberately session-only, with
// `health::version_scoped` the last two rows of that class. The data is
// the compiled feature registry plus enabled flags: no tenant records, no
// credential values. Its unscoped twin `list_all_features` and
// `setup::get_enabled_features` must stay reachable pre-login (boot route
// gating in the app shells, the Feature Toggle ambient fallback), and
// `health::version` likewise (licence-activation and session-lock
// screens), so a permission gate on the scoped form alone would disclose
// nothing less while breaking the settings fan-out for low-privilege
// sessions. The writes beside it (`set_feature`, `set_features_bulk`)
// already require SETTINGS_EDIT in the bridge. What must hold is the
// session leg itself: a bogus token is refused at the tablet door, and a
// live session reads exactly what the ambient door reports.
#[tokio::test]
async fn list_all_features_scoped_refuses_bogus_and_agrees_for_live_session() {
    let (app, _temp) = owner_app();
    assert!(
        list_all_features_scoped("ghost-token".into(), app.state())
            .await
            .is_err(),
        "a bogus session token must not read the feature registry"
    );
    let scoped = list_all_features_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    let ambient = list_all_features(app.state()).await.unwrap();
    assert!(!scoped.features.is_empty());
    assert_eq!(scoped.features, ambient.features);
}

// ── Doors (desktop port) ──────────────────────────────────────────

fn doors_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let dir = tempdir().unwrap();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), ALL);
    for (token, user, role) in [
        ("owner-token", "user-owner", "role-owner"),
        ("lite-token", "user-lite", "role-lite"),
    ] {
        state.session_store.write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, dir)
}

#[tokio::test]
async fn feature_doors_toggle_and_gate() {
    let (app, _dir) = doors_app();
    let keys: Vec<String> = all_feature_metadata()
        .iter()
        .map(|(f, _, _, _)| feature_key(*f).to_string())
        .collect();
    // Module-BACKED features run kernel lifecycle on enable and refuse when
    // the module registry is empty in a unit fixture, so toggle two hardware
    // features that carry no module.
    let first = "barcode-scanning".to_string();
    let second = "receipt-printing".to_string();

    let enabled = set_feature(
        "owner-token".into(),
        SetFeatureArgs {
            key: first.clone(),
            enabled: true,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert!(enabled.success);
    assert!(enabled.features.iter().any(|f| f.key == first && f.enabled));

    let bulk = set_features_bulk(
        "owner-token".into(),
        SetFeaturesBulkArgs {
            keys: vec![first.clone(), second.clone()],
            enabled: false,
        },
        app.state(),
    )
    .await
    .unwrap();
    assert!(
        bulk.features
            .iter()
            .filter(|f| (f.key == first || f.key == second) && !f.enabled)
            .count()
            == 2
    );

    let unscoped = list_all_features(app.state()).await.unwrap();
    assert_eq!(
        unscoped.features.len(),
        keys.len(),
        "the registry is complete"
    );

    let denied = set_feature(
        "lite-token".into(),
        SetFeatureArgs {
            key: first,
            enabled: true,
        },
        app.state(),
    )
    .await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "{denied:?}"
    );
}
