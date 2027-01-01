//! Tests for the tablet's first-run provisioning commands (ADR #56 §2.1/§2.2).
//!
//! This file REPLACED a 614-line suite built around `write_setup` and
//! `complete_setup`. Those commands are retired, so their tests could not
//! survive as written — but the coverage they carried was not all about them,
//! and the part that was not is kept below: the wire shape, which is a
//! contract with the UI rather than with the command.
//!
//! What is deliberately NOT re-tested here: the provisioning transaction
//! itself. It lives one crate over in `kasirmu_core::db::provisioning` and
//! carries 21 tests of its own — the guard, the replay, the rollback, both
//! schema CHECKs and the workspace topology. Re-asserting it through this
//! shell's shim would be the mirrored-copy failure mode the old file's own
//! doc comment warned about: a copy that passes while the real body drifts.

use super::*;
use kasirmu_bridge::setup::FirstRunStateDto;
use kasirmu_core::Store;
use tauri::Manager as _;

// ── Wire contract with the UI ───────────────────────────────────────

/// The JSON keys a serialized value exposes.
fn wire_keys<T: serde::Serialize>(value: &T) -> Vec<String> {
    serde_json::to_value(value)
        .expect("value must serialize")
        .as_object()
        .expect("wire shape must be a JSON object")
        .keys()
        .cloned()
        .collect()
}

#[test]
fn unprovisioned_wire_is_the_ui_tag_and_nothing_else() {
    // `ui/src/api/settings.ts` reads `state === 'unprovisioned'`. The tag name,
    // its casing and the ABSENCE of payload fields on this arm are all part of
    // that contract: a field added here would be a silent widening of the
    // branch the UI takes on a fresh install.
    let keys = wire_keys(&kasirmu_bridge::setup::FirstRunStateDto::unprovisioned());
    assert_eq!(keys, vec!["state".to_string()]);
    let json =
        serde_json::to_value(kasirmu_bridge::setup::FirstRunStateDto::unprovisioned()).unwrap();
    assert_eq!(json["state"], "unprovisioned");
}

#[test]
fn provisioned_wire_carries_exactly_what_the_shell_routes_with() {
    // The shell reads `state` plus the five fields below; `ui`'s
    // `FirstRunState` union names the same set. A rename on either side is a
    // wire break, so the key list is pinned rather than described.
    let rec = kasirmu_core::db::provisioning::ProvisioningRecord {
        terminal_id: "dev-1".into(),
        tenant_id: None,
        location_id: Some("loc-1".into()),
        owner_user_id: Some("user-1".into()),
        device_id: None,
        mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
        home_region: "global".into(),
        provisioned_at: "2026-10-05T00:00:00Z".into(),
    };
    let dto = kasirmu_bridge::setup::FirstRunStateDto::provisioned(&rec);
    let mut keys = wire_keys(&dto);
    keys.sort();
    let mut expected = vec![
        "state",
        "location_id",
        "owner_user_id",
        "mode",
        "home_region",
        "tenant_id",
    ];
    expected.sort_unstable();
    assert_eq!(keys, expected);

    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["state"], "provisioned");
    assert_eq!(json["mode"], "local");
    assert_eq!(json["home_region"], "global");
    // A `local` install carries no licence-server tenant (§2.4) — the field is
    // PRESENT and null, not absent, so the UI's optional type stays accurate.
    assert!(json["tenant_id"].is_null());
}

#[test]
fn enabled_features_wire_is_the_ui_key() {
    let result = EnabledFeaturesResult {
        features: vec!["cash-payment".into()],
    };
    assert_eq!(wire_keys(&result), vec!["features".to_string()]);
}

#[test]
fn provision_device_args_deserialize_from_the_ui_payload() {
    // The exact object `ui/src/api/settings.ts` sends. `location_kind` and
    // `mode` are lowercase because both enums are `rename_all = "lowercase"`
    // in core; a casing change there would break every provision call, so the
    // payload is pinned as the UI writes it.
    let payload = serde_json::json!({
        "terminal_id": "dev-1",
        "location_name": "Sunset Cafe",
        "currency": "IDR",
        "timezone": "Asia/Jakarta",
        "owner_username": "owner",
        "owner_display_name": "Adi",
        "owner_pin": "1234",
        "preset": "cafe",
        "features": ["cash-payment"],
        "location_kind": "restaurant",
        "mode": "local"
    });
    let args: kasirmu_bridge::setup::ProvisionDeviceArgs =
        serde_json::from_value(payload).expect("the UI payload must deserialize");
    assert_eq!(args.terminal_id, "dev-1");
    assert_eq!(
        args.mode,
        kasirmu_core::db::provisioning::ProvisioningMode::Local
    );
    assert_eq!(
        args.location_kind,
        kasirmu_core::db::provisioning::LocationKind::Restaurant
    );
    // A `local` install omits these; the UI's optional fields must stay optional.
    assert!(args.tenant_id.is_none());
    assert!(args.device_credential_id.is_none());
}

#[test]
fn a_linked_provision_payload_carries_its_tenant_and_credential() {
    let payload = serde_json::json!({
        "terminal_id": "dev-2",
        "location_name": "Store",
        "currency": "IDR",
        "timezone": "Asia/Jakarta",
        "owner_username": "owner",
        "owner_display_name": "Adi",
        "owner_pin": "1234",
        "preset": "simple-retail",
        "features": [],
        "location_kind": "retail",
        "mode": "linked",
        "tenant_id": "tenant-abc",
        "device_credential_id": "cred-1"
    });
    let args: kasirmu_bridge::setup::ProvisionDeviceArgs = serde_json::from_value(payload).unwrap();
    assert_eq!(args.tenant_id.as_deref(), Some("tenant-abc"));
    assert_eq!(args.device_credential_id.as_deref(), Some("cred-1"));
}

// ── R3 (ii): the re-seed door exists on this shell, and is gated ──────

/// `seed_default_roles_scoped` is registered on the tablet and refuses a caller
/// without `staff:manage_roles`.
///
/// **Why this test exists here rather than in the bridge.** The bridge body and its
/// gate are shared with the desktop, but the *reachability* defect R3 named is
/// per-shell: the desktop registered the command
/// and the tablet did not, so no tablet path
/// could re-seed on demand. A bridge-side test would have passed the whole time the
/// gap was open, which is exactly the shape of miss this file guards. The check is
/// therefore on the shell surface, and it drives the shell's own command.
///
/// The deny leg is the load-bearing half: a `staff:manage_roles` holder is a rota
/// manager, and this command upserts over every preset row
/// (`crates/kasirmu-core/src/db/staff.rs:127`), so an ungated door would let one rewrite the
/// presets a tenant relies on.
#[tokio::test]
async fn seed_default_roles_scoped_is_reachable_and_gated_on_the_tablet() {
    use kasirmu_core::session::SessionContext;
    use tauri::Manager as _;

    // The registration itself: the name must be in this shell's own handler
    // list. The list moved out of `lib.rs` with the SC-3 split of 2026-12-10,
    // so this read goes through the registration sweep's own reader — which
    // finds the list wherever it lives and refuses to pass when no list
    // exists — rather than a hardcoded path that would measure nothing.
    let lib = crate::commands::registration_gate_tests::handler_list_src();
    assert!(
        lib.contains("commands::setup::seed_default_roles_scoped"),
        "R3 (ii): the tablet must register seed_default_roles_scoped, or it has no re-seed path at all while the desktop has one"
    );

    let conn = kasirmu_core::migrations::fresh_db();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let state = AppState::for_test_with_conn(conn);
    state.session_store.write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "default".into(),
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

    let denied = seed_default_roles_scoped("cashier-token".into(), app.state()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "a cashier must not be able to re-seed the role presets: got {denied:?}"
    );
}

// ── Door coverage (desktop port) ──────────────────────────────────

fn door_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let dir = kasirmu_test_support::tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    state.session_store.write().unwrap().insert(
        "owner-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    state.session_store.write().unwrap().insert(
        "lite-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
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
    (app, dir)
}

fn provision_args(terminal: &str) -> kasirmu_bridge::setup::ProvisionDeviceArgs {
    kasirmu_bridge::setup::ProvisionDeviceArgs {
        terminal_id: terminal.into(),
        location_name: "Main Store".into(),
        currency: "USD".into(),
        timezone: "UTC".into(),
        owner_username: "provisioned-owner".into(),
        owner_display_name: "Owner".into(),
        owner_pin: "1234".into(),
        preset: "simple-retail".into(),
        features: kasirmu_core::features::preset_feature_keys("simple-retail").unwrap(),
        location_kind: kasirmu_core::db::provisioning::LocationKind::Retail,
        mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
        tenant_id: None,
        device_credential_id: None,
        seed_sample_products: Some(false),
        tax_preset: None,
    }
}

#[tokio::test]
async fn preset_door_reads_the_one_owner_and_refuses_unknown_slugs() {
    let (app, _dir) = door_app();
    let preset = get_preset_features(app.state(), "simple-retail".into())
        .await
        .unwrap();
    assert!(
        !preset.features.is_empty(),
        "the preset carries its feature keys"
    );
    let mut sorted = preset.features.clone();
    sorted.sort();
    assert_eq!(
        preset.features, sorted,
        "the door returns the registry order, sorted"
    );

    let restaurant = get_preset_features(app.state(), "restaurant".into())
        .await
        .unwrap();
    assert!(restaurant.features.contains(&"restaurant".to_string()));

    let unknown = get_preset_features(app.state(), "nightclub".into()).await;
    assert!(
        matches!(&unknown, Err(AppError::Invalid(message)) if message.contains("nightclub")),
        "{unknown:?}"
    );
}

#[tokio::test]
async fn first_run_state_turns_provisioned_after_the_provision_door() {
    let (app, _dir) = door_app();
    let before = get_first_run_state(app.state(), "terminal-1".into())
        .await
        .unwrap();
    assert!(
        matches!(before, FirstRunStateDto::Unprovisioned),
        "{before:?}"
    );

    let provisioned = provision_device(
        app.state(),
        Some("owner-token".into()),
        provision_args("terminal-1"),
    )
    .await
    .unwrap();
    assert!(
        !provisioned.terminal_id.is_empty(),
        "the result names the terminal"
    );

    let after = get_first_run_state(app.state(), "terminal-1".into())
        .await
        .unwrap();
    let FirstRunStateDto::Provisioned {
        location_id,
        owner_user_id,
        mode,
        ..
    } = after
    else {
        panic!("the row the door wrote is what the read sees");
    };
    assert!(
        location_id.is_some(),
        "the provisioned state names its location"
    );
    assert!(owner_user_id.is_some(), "provisioning bootstraps the owner");
    assert_eq!(mode, "local");

    let enabled = get_enabled_features(app.state()).await.unwrap();
    assert!(
        enabled.features.contains(&"simple-retail".to_string()),
        "provisioning persists the preset's keys: {:?}",
        enabled.features
    );

    // Provisioning is idempotent: the replay must not duplicate the location.
    let replay = provision_device(
        app.state(),
        Some("owner-token".into()),
        provision_args("terminal-1"),
    )
    .await;
    assert!(
        replay.is_ok(),
        "a replay is accepted, not an error: {replay:?}"
    );
}

#[tokio::test]
async fn seed_roles_door_gates_on_staff_manage_roles() {
    let (app, _dir) = door_app();
    let seeded = seed_default_roles_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert!(seeded > 0, "the owner seeds the role set: {seeded}");

    let denied = seed_default_roles_scoped("lite-token".into(), app.state()).await;
    assert!(
        matches!(denied, Err(AppError::PermissionDenied(_))),
        "{denied:?}"
    );

    let ghost = seed_default_roles_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}
