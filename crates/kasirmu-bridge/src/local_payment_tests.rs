//! Tests for the local payment method commands (slice 6).
//!
//! Relocated from `apps/desktop-client/src/commands/local_payment_tests.rs`, since renamed to desktop-tauri
//! (Wave F); the tauri `flow_state`/`mock_app` pair becomes `TestBridge`
//! with an isolated store-db manager over a unique temp directory.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::migrations;
use kasirmu_core::regional::ConfigScope;
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;

/// Seed roles + the owner user (full permissions) into the global DB.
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

/// Unique store-db directory per test, under `target/test-scratch`.
///
/// The mechanical twin of the desktop `flow_state`'s
/// `tempfile::tempdir().unwrap().keep()`. It used to be
/// `std::env::temp_dir()`, which on this project's Windows machines resolves to
/// the MACHINE-level `C:\WINDOWS\TEMP` -- a directory an ordinary user can
/// create in but not delete from, so a stale entry made the create itself fail
/// with `os error 5` and read as a product bug. `scratch_dir` gives the
/// same per-call uniqueness (a UUID suffix replaces the pid/nanos/counter)
/// under a writable, gitignored root.
fn unique_store_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-local-payment");
    (scratch.path().to_path_buf(), scratch)
}

/// `TestBridge` with a fresh migrated global DB and an isolated store-db
/// manager over a unique directory - the bridge twin of the desktop
/// `flow_state` + `mock_app` pair.
fn flow_bridge(conn: rusqlite::Connection) -> TestBridge {
    let (dir, scratch) = unique_store_dir();
    TestBridge::new().with_conn(conn).with_db_manager_scratch(
        TestBridge::seed_store_manager(StoreDatabaseManager::new(dir, migrations::ALL)),
        scratch,
    )
}

fn owner_session(tb: &TestBridge, token: &str) {
    tb.sessions().write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn set_then_get_round_trips_the_rail_surface() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = flow_bridge(conn);
    owner_session(&tb, "owner-tok");

    let effective = set_local_payment_methods_scoped(
        &tb.ctx(),
        "default",
        vec![LocalPaymentRailArgs {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "owner-tok",
    )
    .await
    .unwrap();

    assert_eq!(effective.len(), 1);
    assert_eq!(effective[0].rail_code, "qris");
    assert_eq!(effective[0].scope, ConfigScope::Location);

    // A plain read (slice-6 read command) must agree with the write's
    // read-back.
    let again = get_local_payment_methods_scoped(&tb.ctx(), "default", "owner-tok")
        .await
        .unwrap();
    assert_eq!(again, effective);
}

#[tokio::test]
async fn write_rejects_credential_shaped_parameters_as_validation() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = flow_bridge(conn);
    owner_session(&tb, "owner-tok");

    let result = set_local_payment_methods_scoped(
        &tb.ctx(),
        "default",
        vec![LocalPaymentRailArgs {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: r#"{"gateway_credential": "x"}"#.into(),
        }],
        "owner-tok",
    )
    .await;

    match result {
        Err(BridgeError::Core { sub_kind, .. }) => {
            assert!(
                matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation),
                "{sub_kind:?}"
            );
        }
        other => panic!("expected typed Validation rejection, got: {other:?}"),
    }
}

#[tokio::test]
async fn read_answers_empty_for_a_location_with_no_market_rows() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = flow_bridge(conn);
    owner_session(&tb, "owner-tok");

    let rails = get_local_payment_methods_scoped(&tb.ctx(), "default", "owner-tok")
        .await
        .unwrap();
    assert!(rails.is_empty());
}

#[tokio::test]
async fn denies_staff_without_settings_edit() {
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite User', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let tb = flow_bridge(conn);
    tb.sessions().write().unwrap().insert(
        "lite-tok".into(),
        SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = set_local_payment_methods_scoped(
        &tb.ctx(),
        "default",
        vec![LocalPaymentRailArgs {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "lite-tok",
    )
    .await;

    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[test]
fn rail_args_accept_the_snake_case_wire_the_ui_sends() {
    // The regression this closes (2026-09-13): the DTO carried
    // `rename_all = "camelCase"` from slice 6, but the only caller —
    // the local-payment settings card's save handler — has always sent
    // snake_case (`rail_code`, `is_enabled`, verified back to c549f7e5ab).
    // Tauri does not case-fold, so the real save path failed with
    // `missing field 'railCode'` on every submission, on desktop AND
    // tablet. This test pins the exact wire payload the card builds.
    let json = r#"[{"rail_code":"qris","label":"QRIS","is_enabled":true,"parameters":"{}"}]"#;
    let rails: Vec<LocalPaymentRailArgs> = serde_json::from_str(json).unwrap();
    assert_eq!(rails[0].rail_code, "qris");
    assert!(rails[0].is_enabled);
    assert_eq!(rails[0].parameters, "{}");
}

#[test]
fn rail_args_still_accept_the_camelcase_alias() {
    // Back-compat for any caller that adopted the (never-wire-proven)
    // camelCase shape: the alias keeps it working rather than breaking
    // a second time in the opposite direction.
    let json = r#"[{"railCode":"va-bca","label":"BCA VA","isEnabled":false,"parameters":""}]"#;
    let rails: Vec<LocalPaymentRailArgs> = serde_json::from_str(json).unwrap();
    assert_eq!(rails[0].rail_code, "va-bca");
    assert!(!rails[0].is_enabled);
}

#[tokio::test]
async fn payment_gateway_bridge_roundtrip() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = flow_bridge(conn);
    owner_session(&tb, "owner-tok");

    let saved = set_payment_gateway_config_scoped(
        &tb.ctx(),
        SetPaymentGatewayArgs {
            gateway_name: "midtrans".into(),
            is_active: true,
            config_json: r#"{"serverKey":"secret-123"}"#.into(),
        },
        "owner-tok",
    )
    .await
    .unwrap();

    assert_eq!(saved.name, "midtrans");
    assert!(saved.is_active);
    assert_eq!(saved.config_json, r#"{"serverKey":"secret-123"}"#);

    let loaded = get_payment_gateway_config_scoped(&tb.ctx(), "midtrans", "owner-tok")
        .await
        .unwrap()
        .expect("found");
    assert_eq!(loaded.name, "midtrans");
    assert_eq!(loaded.config_json, r#"{"serverKey":"secret-123"}"#);

    let list = list_payment_gateways_scoped(&tb.ctx(), "owner-tok")
        .await
        .unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "midtrans");

    let deleted = delete_payment_gateway_scoped(&tb.ctx(), "midtrans", "owner-tok")
        .await
        .unwrap();
    assert!(deleted);

    let after_delete = get_payment_gateway_config_scoped(&tb.ctx(), "midtrans", "owner-tok")
        .await
        .unwrap();
    assert!(after_delete.is_none());
}

// ── Slice 33a: poisoned store lock at every local-payment door ────

/// A poisoned store-DB mutex is an Internal fault on all six doors,
/// never a panic, an empty rail/gateway list, or a fabricated write.
/// The control reads answer first, so the refusals are the poison,
/// not the session, the permission, or the resource gate (the
/// set-rails door clears its location-resource gate on the global DB
/// before it reaches the poisoned store lock).
#[tokio::test]
async fn s33a_poisoned_store_lock_refuses_every_local_payment_door() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let tb = flow_bridge(conn);
    owner_session(&tb, "owner-tok");
    let ctx = tb.ctx();

    // Control: the same session answers before the poison.
    assert!(
        get_local_payment_methods_scoped(&ctx, "default", "owner-tok")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        list_payment_gateways_scoped(&ctx, "owner-tok")
            .await
            .unwrap()
            .is_empty()
    );

    {
        let store_conn = tb.db_manager().open_store("default").unwrap();
        let clone = std::sync::Arc::clone(&store_conn);
        let poisoner = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("s33a deliberate store lock poison");
        });
        assert!(poisoner.join().is_err(), "the poisoner must panic");
        assert!(
            store_conn.lock().is_err(),
            "the store lock must be poisoned"
        );
    }

    let rails = get_local_payment_methods_scoped(&ctx, "default", "owner-tok").await;
    assert!(
        matches!(&rails, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "get rails must refuse a poisoned store lock: {rails:?}"
    );
    let set_rails = set_local_payment_methods_scoped(
        &ctx,
        "default",
        vec![LocalPaymentRailArgs {
            rail_code: "qris".into(),
            label: "QRIS".into(),
            is_enabled: true,
            parameters: "{}".into(),
        }],
        "owner-tok",
    )
    .await;
    assert!(
        matches!(&set_rails, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "set rails must refuse a poisoned store lock: {set_rails:?}"
    );
    let gateway = get_payment_gateway_config_scoped(&ctx, "midtrans", "owner-tok").await;
    assert!(
        matches!(&gateway, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "get gateway must refuse a poisoned store lock: {gateway:?}"
    );
    let gateways = list_payment_gateways_scoped(&ctx, "owner-tok").await;
    assert!(
        matches!(&gateways, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "list gateways must refuse a poisoned store lock: {gateways:?}"
    );
    let set_gateway = set_payment_gateway_config_scoped(
        &ctx,
        SetPaymentGatewayArgs {
            gateway_name: "midtrans".into(),
            is_active: true,
            config_json: "{}".into(),
        },
        "owner-tok",
    )
    .await;
    assert!(
        matches!(&set_gateway, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "set gateway must refuse a poisoned store lock: {set_gateway:?}"
    );
    let deleted = delete_payment_gateway_scoped(&ctx, "midtrans", "owner-tok").await;
    assert!(
        matches!(&deleted, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "delete gateway must refuse a poisoned store lock: {deleted:?}"
    );
}
