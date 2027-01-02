use super::*;
use kasirmu_core::migrations;
use kasirmu_test_support::tempdir;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

#[test]
fn list_terminals_empty_db() {
    let conn = fresh_conn();
    let terminals = run_list_terminals(&conn).unwrap();
    assert!(terminals.is_empty());
}

#[test]
fn a_failed_terminal_code_read_refuses_instead_of_listing_blanks() {
    // `run_list_terminals` enriched each DTO with its Base62 code through
    // `get_terminal_code(..).unwrap_or(None)`, and the single `get_terminal_scoped`
    // did the same. A read failure therefore produced `code: None` --
    // byte-identical to a terminal that was never assigned one -- across the whole
    // listing. Same defect the bridge twin carried (`kasirmu-bridge/src/terminals.rs`
    // before ab1e84700); this copy is the tablet's.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Front Counter", "host-01");
    store.create_terminal(&t).unwrap();

    // Happy path first: the mapper must be reachable and the seed sane.
    let before = run_list_terminals(&conn).unwrap();
    assert_eq!(before.len(), 1);

    // `terminals.index_id` is what `get_terminal_code` reads; `list_terminals`
    // does not select it, so the loop still runs. SQLite refuses `DROP COLUMN`
    // while an index covers the column, so the index goes first.
    conn.execute_batch(
        "DROP INDEX idx_terminals_tenant_index_id; \
         ALTER TABLE terminals DROP COLUMN index_id;",
    )
    .expect("dropping index_id and the index over it");

    let err =
        run_list_terminals(&conn).expect_err("a failed code read must not become a blank code");
    assert!(
        matches!(err, AppError::Core { .. }),
        "expected the read failure to surface, got {err:?}"
    );
}

#[test]
fn list_terminals_with_seeded_data() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t1 = Terminal::new("Front Counter", "host-01");
    store.create_terminal(&t1).unwrap();
    let t2 = Terminal::new("Drive-Thru", "host-02");
    store.create_terminal(&t2).unwrap();

    let terminals = run_list_terminals(&conn).unwrap();
    assert_eq!(terminals.len(), 2);
    // Ordered by name: Drive-Thru, Front Counter
    assert_eq!(terminals[0].name, "Drive-Thru");
    assert_eq!(terminals[1].name, "Front Counter");
}

#[test]
fn register_and_get_terminal() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Back Office", "host-03")
        .with_secret("s3cr3t")
        .with_metadata(r#"{"os":"windows"}"#);
    store.create_terminal(&t).unwrap();

    let loaded = store.get_terminal(&t.id).unwrap().unwrap();
    assert_eq!(loaded.name, "Back Office");
    assert_eq!(loaded.device_id, "host-03");
    assert_eq!(loaded.terminal_secret, Some("s3cr3t".into()));
    assert!(loaded.is_active);
}

#[test]
fn get_terminal_by_device_id() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Counter", "host-04");
    store.create_terminal(&t).unwrap();

    let loaded = store.get_terminal_by_device_id("host-04").unwrap().unwrap();
    assert_eq!(loaded.id, t.id);
    assert_eq!(loaded.name, "Counter");
}

#[test]
fn get_terminal_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = store.get_terminal("nonexistent").unwrap();
    assert!(t.is_none());
}

#[test]
fn update_terminal_fields() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Old Name", "host-05");
    store.create_terminal(&t).unwrap();

    let mut updated = t.clone();
    updated.name = "New Name".into();
    store.update_terminal(&updated).unwrap();

    let loaded = store.get_terminal(&t.id).unwrap().unwrap();
    assert_eq!(loaded.name, "New Name");
}

#[test]
fn update_terminal_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Ghost", "ghost");
    let err = store.update_terminal(&t).unwrap_err();
    assert!(matches!(err, kasirmu_core::CoreError::NotFound { .. }));
}

#[test]
fn ping_terminal_updates_timestamp() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Counter", "host-06");
    store.create_terminal(&t).unwrap();

    // Initially last_seen_at is None.
    assert!(
        store
            .get_terminal(&t.id)
            .unwrap()
            .unwrap()
            .last_seen_at
            .is_none()
    );

    store.ping_terminal(&t.id).unwrap();
    let loaded = store.get_terminal(&t.id).unwrap().unwrap();
    assert!(
        loaded.last_seen_at.is_some(),
        "ping should set last_seen_at"
    );
}

#[test]
fn ping_terminal_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let err = store.ping_terminal("nope").unwrap_err();
    assert!(matches!(err, kasirmu_core::CoreError::NotFound { .. }));
}

// ── Terminal Feature Override tests ────────────────────────────

#[test]
fn list_terminal_overrides_empty() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    let overrides = store.list_terminal_overrides(&t.id).unwrap();
    assert_eq!(overrides, []);
}

#[test]
fn list_terminal_overrides_with_data() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    store
        .set_terminal_override(&t.id, "card-payment", false)
        .unwrap();
    store
        .set_terminal_override(&t.id, "receipt-printing", true)
        .unwrap();

    let overrides = store.list_terminal_overrides(&t.id).unwrap();
    assert_eq!(overrides.len(), 2);
    // Ordered by feature ASC.
    assert_eq!(overrides[0].feature, "card-payment");
    assert!(!overrides[0].enabled);
    assert_eq!(overrides[1].feature, "receipt-printing");
    assert!(overrides[1].enabled);
    assert_eq!(overrides[0].terminal_id, t.id);
    assert_eq!(overrides[1].terminal_id, t.id);
}

#[test]
fn list_terminal_overrides_scoped_by_terminal() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t1 = Terminal::new("Term-1", "host-1");
    let t2 = Terminal::new("Term-2", "host-2");
    store.create_terminal(&t1).unwrap();
    store.create_terminal(&t2).unwrap();

    store
        .set_terminal_override(&t1.id, "card-payment", true)
        .unwrap();
    store
        .set_terminal_override(&t2.id, "card-payment", false)
        .unwrap();

    let t1_overrides = store.list_terminal_overrides(&t1.id).unwrap();
    assert_eq!(t1_overrides.len(), 1);
    assert!(t1_overrides[0].enabled);

    let t2_overrides = store.list_terminal_overrides(&t2.id).unwrap();
    assert_eq!(t2_overrides.len(), 1);
    assert!(!t2_overrides[0].enabled);
}

#[test]
fn set_terminal_override_insert() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    store
        .set_terminal_override(&t.id, "cash-payment", false)
        .unwrap();

    let o = store
        .get_terminal_override(&t.id, "cash-payment")
        .unwrap()
        .unwrap();
    assert_eq!(o.feature, "cash-payment");
    assert!(!o.enabled);
    assert_eq!(o.terminal_id, t.id);
    assert_ne!(o.created_at, "");
    assert_ne!(o.updated_at, "");
}

#[test]
fn set_terminal_override_update_existing() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    store
        .set_terminal_override(&t.id, "card-payment", false)
        .unwrap();
    store
        .set_terminal_override(&t.id, "card-payment", true)
        .unwrap();

    let o = store
        .get_terminal_override(&t.id, "card-payment")
        .unwrap()
        .unwrap();
    assert!(o.enabled);
}

#[test]
fn delete_terminal_override_removes_row() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    store
        .set_terminal_override(&t.id, "card-payment", false)
        .unwrap();
    store
        .delete_terminal_override(&t.id, "card-payment")
        .unwrap();

    let o = store.get_terminal_override(&t.id, "card-payment").unwrap();
    assert!(o.is_none());
}

#[test]
fn set_terminal_override_nonexistent_terminal_fails() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    // No terminal created. Since `f06dccff3` the refusal is named up front
    // (`CoreError::Validation { field: "terminal_id" }`) instead of surfacing the raw
    // FOREIGN KEY failure — this test was the tablet's last copy of the old shape.
    let err = store
        .set_terminal_override("no-such-terminal", "card-payment", true)
        .unwrap_err();
    match err {
        kasirmu_core::CoreError::Validation { field, message } => {
            assert_eq!(field, "terminal_id");
            assert!(
                message.contains("no-such-terminal"),
                "the refusal must name the id: {message}"
            );
        }
        other => panic!("expected a named Validation refusal, got {other:?}"),
    }
}

#[test]
fn delete_terminal_override_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Test", "host-override");
    store.create_terminal(&t).unwrap();

    let err = store
        .delete_terminal_override(&t.id, "nonexistent")
        .unwrap_err();
    assert!(
        matches!(err, kasirmu_core::CoreError::NotFound { entity, .. } if entity == "terminal_feature_override")
    );
}

// ── Store::delete_terminal ───────────────────────────────────────
// These cases reach the `kasirmu_core` store method, not a command fn: the unscoped
// `delete_terminal` command this banner used to name was retired on 2026-09-16 (T7-4) and all 37
// cases passed unchanged before and after, which is the proof that none of them ever called it.

#[test]
fn delete_terminal_removes_row() {
    let conn = fresh_conn();
    let store = Store::new(&conn);

    let t = Terminal::new("Temp", "host-07");
    store.create_terminal(&t).unwrap();
    store.delete_terminal(&t.id).unwrap();

    let loaded = store.get_terminal(&t.id).unwrap();
    assert!(loaded.is_none());
}

#[test]
fn delete_terminal_not_found() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let err = store.delete_terminal("nope").unwrap_err();
    assert!(matches!(err, kasirmu_core::CoreError::NotFound { .. }));
}

// -- DTO struct tests --

#[test]
fn terminal_dto_debug() {
    let dto = TerminalDto {
        id: "t1".into(),
        code: None,
        name: "Front Counter".into(),
        device_id: "host-01".into(),
        is_active: true,
        last_seen_at: None,
        metadata: None,
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Front Counter"));
}

#[test]
fn terminal_dto_serialize() {
    let dto = TerminalDto {
        id: "t2".into(),
        code: Some("02".into()),
        name: "Drive-Thru".into(),
        device_id: "host-02".into(),
        is_active: false,
        last_seen_at: Some("2025-06-01".into()),
        metadata: Some(r#"{"os":"linux"}"#.into()),
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Drive-Thru");
    assert_eq!(json["code"], "02");
    assert_eq!(json["isActive"], false);
}

#[test]
fn register_terminal_args_deserialize() {
    let json = r##"{"name":"POS-1","deviceId":"host-03"}"##;
    let args: RegisterTerminalArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "POS-1");
    assert_eq!(args.terminal_secret, None);
}

#[test]
fn register_terminal_args_debug() {
    let args = RegisterTerminalArgs {
        name: "N".into(),
        device_id: "D".into(),
        terminal_secret: None,
        metadata: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("N"));
}

#[test]
fn register_terminal_result_serialize() {
    let result = RegisterTerminalResult { id: "t99".into() };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "t99");
}

#[test]
fn register_terminal_result_debug() {
    let result = RegisterTerminalResult { id: "t42".into() };
    let d = format!("{result:?}");
    assert!(d.contains("t42"));
}

#[test]
fn update_terminal_args_deserialize_minimal() {
    let json = r##"{"id":"t1"}"##;
    let args: UpdateTerminalArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "t1");
    assert_eq!(args.name, None);
    assert_eq!(args.is_active, None);
}

#[test]
fn update_terminal_args_debug() {
    let args = UpdateTerminalArgs {
        id: "x".into(),
        name: None,
        device_id: None,
        terminal_secret: None,
        is_active: None,
        metadata: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("x"));
}

#[test]
fn update_terminal_result_serialize() {
    let result = UpdateTerminalResult { id: "t-up".into() };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "t-up");
}

// ── Device binding (parity with desktop client) ─────────────────────

struct FailingBindingKeyring {
    fail_on_write: bool,
}

impl kasirmu_security::Keyring for FailingBindingKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        if self.fail_on_write {
            Ok(None)
        } else {
            Err(kasirmu_security::SecurityError::KeyUnavailable(
                "injected read failure".into(),
            ))
        }
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "injected write failure".into(),
        ))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Ok(false)
    }
}

#[test]
fn sign_binding_surfaces_keyring_read_failure() {
    let keyring = FailingBindingKeyring {
        fail_on_write: false,
    };

    let err = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap_err();

    assert!(
        matches!(err, AppError::Internal(message) if message == "keyring read failed: key unavailable: injected read failure")
    );
}

#[test]
fn sign_binding_surfaces_keyring_write_failure_when_secret_is_absent() {
    let keyring = FailingBindingKeyring {
        fail_on_write: true,
    };

    let err = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap_err();

    assert!(
        matches!(err, AppError::Internal(message) if message == "keyring write failed: key unavailable: injected write failure")
    );
}

#[test]
fn sign_binding_roundtrip_matches() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    let sig = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap();
    assert_ne!(sig, "");
    assert_eq!(
        sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap(),
        sig,
        "signing the same payload with the same keyring must be stable"
    );
}

#[test]
fn sign_binding_different_secret_differs() {
    let signer = kasirmu_security::InMemoryKeyring::new();
    let other = kasirmu_security::InMemoryKeyring::new();
    let sig = sign_binding(&signer, "term-1", "store-a", "ws-a-1").unwrap();
    assert_ne!(
        sign_binding(&other, "term-1", "store-a", "ws-a-1").unwrap(),
        sig,
        "a signature from a different keyring secret must not match"
    );
}

#[test]
fn sign_binding_differs_for_wrong_payload() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    let sig = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap();
    assert_ne!(
        sign_binding(&keyring, "term-1", "store-a", "ws-a-2").unwrap(),
        sig,
        "signature for a different instance must not match"
    );
}

#[test]
fn run_set_device_binding_propagates_keyring_failure() {
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-keyring', 'Store', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let source = Terminal::new("Counter", "host-keyring");
    let args = SetDeviceBindingArgs {
        terminal_id: source.id.clone(),
        bound_store_id: "store-keyring".into(),
        bound_instance_id: "ws-keyring".into(),
    };

    let err = run_set_device_binding(
        &conn,
        &FailingBindingKeyring {
            fail_on_write: false,
        },
        &source,
        &args,
    )
    .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref message) if message == "keyring read failed: key unavailable: injected read failure"),
        "the binding wrapper must preserve the keyring read failure: {err:?}"
    );
}

#[test]
fn run_set_device_binding_propagates_keyring_write_failure() {
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-keyring-write', 'Store', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let source = Terminal::new("Counter", "host-keyring-write");
    let args = SetDeviceBindingArgs {
        terminal_id: source.id.clone(),
        bound_store_id: "store-keyring-write".into(),
        bound_instance_id: "ws-keyring-write".into(),
    };

    let err = run_set_device_binding(
        &conn,
        &FailingBindingKeyring {
            fail_on_write: true,
        },
        &source,
        &args,
    )
    .unwrap_err();
    assert!(
        matches!(err, AppError::Internal(ref message) if message == "keyring write failed: key unavailable: injected write failure"),
        "the binding wrapper must preserve the keyring write failure: {err:?}"
    );
}

#[test]
fn run_set_device_binding_writes_verifiable_binding() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Counter", "host-bind");
    store.create_terminal(&t).unwrap();

    // `bound_store_id` is FK-enforced against the global `locations`.
    let now = "2026-07-31T00:00:00.000Z";
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('store-a', 'Store A', '', '', 'USD', 'UTC', 0, ?1, ?1)",
        [now],
    )
    .unwrap();

    let keyring = kasirmu_security::InMemoryKeyring::new();
    run_set_device_binding(
        &conn,
        &keyring,
        &t,
        &SetDeviceBindingArgs {
            terminal_id: t.id.clone(),
            bound_store_id: "store-a".into(),
            bound_instance_id: "ws-a-1".into(),
        },
    )
    .unwrap();
    let (store_id, instance_id, sig) = store.get_terminal_binding(&t.id).unwrap().unwrap();
    assert_eq!(store_id, "store-a");
    assert_eq!(instance_id, "ws-a-1");
    assert_eq!(
        sign_binding(&keyring, &t.id, &store_id, &instance_id).unwrap(),
        sig,
        "persisted binding must match the same keyring's signature"
    );
}

/// A tablet binding a terminal registered through Settings → Terminals must
/// succeed and land on the GLOBAL row its own `resolve_boot_store` reads.
///
/// `set_device_binding_scoped` opened the global identity DB (correct) but
/// bound `args.terminal_id` directly. The UI passes a terminal from the STORE
/// db, so on a real tablet that id has no global row and the write failed with
/// `NotFound` — a device could never be bound. This drives the shared core the
/// way the command does: the source terminal exists only in the store db.
#[test]
fn run_set_device_binding_binds_the_global_row_the_boot_path_resolves() {
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('default', 'Default', '', '', 'USD', 'UTC', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    // As Settings → Terminals registers it: only in the store db, never global.
    let source = Terminal::new("POS-1", "dev-001");

    let keyring = kasirmu_security::InMemoryKeyring::new();
    let result = run_set_device_binding(
        &conn,
        &keyring,
        &source,
        &SetDeviceBindingArgs {
            terminal_id: source.id.clone(),
            bound_store_id: "default".into(),
            bound_instance_id: "inst-1".into(),
        },
    );
    // RED (pre-fix): the global db has no row with the store terminal id, so the
    // write failed `NotFound`. GREEN: the store terminal is mirrored and bound.
    assert!(
        result.is_ok(),
        "binding a store-registered terminal must succeed, got {result:?}"
    );

    let store = Store::new(&conn);
    let boot_row = store
        .get_terminal_by_device_id("dev-001")
        .unwrap()
        .expect("the device's global terminal row must exist after binding");
    assert_eq!(
        store
            .get_terminal_binding(&boot_row.id)
            .unwrap()
            .map(|(s, i, _)| (s, i)),
        Some(("default".to_owned(), "inst-1".to_owned())),
        "the binding must sit on the global row resolve_boot_store resolves"
    );
}

/// An unknown store terminal must stay `NotFound` — the same refusal the write
/// has always given — so the resolution fix cannot mask a genuinely absent
/// terminal as a silent success.
#[test]
fn store_registered_terminal_is_not_found_for_an_unknown_id() {
    let temp = tempdir();
    let state = AppState::for_test_with_db_manager(platform_core::StoreDatabaseManager::new(
        temp.path().to_path_buf(),
        migrations::ALL,
    ));
    let err = store_registered_terminal(&state, "s1", "no-such-terminal").unwrap_err();
    assert!(
        matches!(err, AppError::Core { .. }),
        "an unknown store terminal must stay NotFound, got {err:?}"
    );
}

#[test]
fn set_device_binding_args_deserialize() {
    let json = r##"{"terminalId":"t1","boundStoreId":"store-a","boundInstanceId":"ws-a-1"}"##;
    let args: SetDeviceBindingArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.terminal_id, "t1");
    assert_eq!(args.bound_store_id, "store-a");
    assert_eq!(args.bound_instance_id, "ws-a-1");
}

#[test]
fn set_device_binding_args_debug() {
    let args = SetDeviceBindingArgs {
        terminal_id: "t1".into(),
        bound_store_id: "store-a".into(),
        bound_instance_id: "ws-a-1".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("store-a"));
    assert!(d.contains("ws-a-1"));
}

// ── Scoped-command permission gates (F-017 parity) ────────────────────
//
// Added with `50b2fd14e`, which gave nine of this module's scoped commands the
// gate their `kasirmu_bridge::terminals` twins already enforced under a comment
// naming the work item. Nothing above reaches a scoped command: every case in
// this file drives `run_*` or the store helpers directly, which is precisely
// why four of the reads could resolve a session, bind it to a store, and then
// assume the caller may read — with this shell's own ledger recording each one
// as `resolves_session_names_no_permission` the whole time.
//
// What these cases can and cannot prove, stated because the difference matters
// here: they hold the PERMISSION half shut. They cannot hold the
// missing-argument half shut. Calling a command function from Rust never asks
// Tauri to resolve arguments, and `git grep -ln 'mock_ipc\|MockInvoke\|
// handle_invoke\|ipc::Command' -- apps/mobile-tauri apps/desktop-tauri
// ui/src` returns NO files: not one test in this repository crosses the IPC
// boundary. So the `user_id: String` that made five of these commands
// comment-citation: allow: vendored Tauri source, resolved in the cargo registry, not this tree
// unreachable on a real tablet — rejected by `tauri-2.11.3/src/ipc/command.rs:100` before their
// bodies ran, twice in this programme now, settings then terminals — is
// undetectable by any test that exists, and no test in this file will ever
// detect its return. See the argument-shape gate proposed in the plan file.

use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

/// Seed the GLOBAL identity DB with the default roles, an owner, and a cashier
/// on `role-staff` — a role that holds no `terminals:*` grant.
fn seed_identity(conn: &rusqlite::Connection) {
    Store::new(conn).seed_default_roles().unwrap();
    for (id, role) in [("user-owner", "role-owner"), ("user-cashier", "role-staff")] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                                created_at, updated_at)
             VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z',
                     '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, role],
        )
        .unwrap();
    }
}

/// A Tauri test app with the given (token, user id) sessions, all bound to
/// store `store-terminals`. The tempdir travels with the app because it holds
/// the per-store databases the `StoreDatabaseManager` opens on demand.
fn terminals_app(
    sessions: &[(&str, &str)],
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_identity(&conn);
    let temp = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, user_id) in sessions {
        let role = if *user_id == "user-owner" {
            "role-owner"
        } else {
            "role-staff"
        };
        state.session_store.write().unwrap().insert(
            (*token).into(),
            SessionContext::new(
                (*user_id).into(),
                role.into(),
                "terminal-1".into(),
                "store-terminals".into(),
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
    (app, temp)
}

/// The four reads that were the F-017 gap: each must now refuse a cashier.
#[tokio::test]
async fn scoped_terminal_reads_deny_a_session_without_terminals_read() {
    let (app, _temp) = terminals_app(&[("cashier-token", "user-cashier")]);

    let listed = list_terminals_scoped("cashier-token".into(), app.state()).await;
    assert!(
        matches!(listed, Err(AppError::PermissionDenied(_))),
        "the terminal enumeration — device ids and metadata for every \
         terminal in the store — was readable without terminals:read"
    );
    assert!(matches!(
        get_terminal_scoped("cashier-token".into(), "t1".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        ping_terminal_scoped("cashier-token".into(), "t1".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_terminal_overrides_scoped("cashier-token".into(), "t1".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
}

/// The writes, whose gates sit on two different permissions. The shapes of the
/// calls are the shapes `ui/src/api/terminals.ts` sends: no `user_id` anywhere,
/// because the session supplies the actor now.
#[tokio::test]
async fn scoped_terminal_writes_deny_a_session_without_their_permission() {
    let (app, _temp) = terminals_app(&[("cashier-token", "user-cashier")]);

    assert!(matches!(
        delete_terminal_scoped("cashier-token".into(), "t1".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_terminal_override_scoped(
            "cashier-token".into(),
            "t1".into(),
            "kds".into(),
            true,
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_terminal_override_scoped(
            "cashier-token".into(),
            "t1".into(),
            "kds".into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_terminal_scoped(
            "cashier-token".into(),
            UpdateTerminalArgs {
                id: "t1".into(),
                name: Some("Renamed".into()),
                device_id: None,
                terminal_secret: None,
                is_active: None,
                metadata: None,
            },
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    // `register_terminal_scoped` is asserted separately below
    // (`register_terminal_scoped_auth_precedes_subscription`): its gate now
    // precedes the subscription load, so a cashier refusal proves the gate.
}

/// The other half: an owner session gets every one of these past the gate.
///
/// The assertion is deliberately "not a permission refusal" rather than
/// `Ok(..)`. These commands run against a store with no terminals in it, so the
/// bodies are free to answer NotFound, an empty list, or a validation refusal —
/// what is being pinned is that the call reached the body at all, which is the
/// half that the removed `user_id` parameters and the added gates both change.
#[tokio::test]
async fn scoped_terminal_writes_accept_an_owner_session() {
    let (app, _temp) = terminals_app(&[("owner-token", "user-owner")]);

    let listed = list_terminals_scoped("owner-token".into(), app.state())
        .await
        .expect("an owner may enumerate the store's terminals");
    assert!(listed.is_empty(), "fresh store should hold no terminals");

    for label in ["t-missing", "t-other"] {
        let denied = get_terminal_scoped("owner-token".into(), label.into(), app.state()).await;
        assert!(
            !matches!(denied, Err(AppError::PermissionDenied(_))),
            "{label}: the owner was refused by the gate rather than by the store"
        );
    }
    assert!(!matches!(
        ping_terminal_scoped("owner-token".into(), "t-missing".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        list_terminal_overrides_scoped("owner-token".into(), "t-missing".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        set_terminal_override_scoped(
            "owner-token".into(),
            "t-missing".into(),
            "kds".into(),
            true,
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        delete_terminal_override_scoped(
            "owner-token".into(),
            "t-missing".into(),
            "kds".into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        delete_terminal_scoped("owner-token".into(), "t-missing".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(!matches!(
        update_terminal_scoped(
            "owner-token".into(),
            UpdateTerminalArgs {
                id: "t-missing".into(),
                name: Some("Renamed".into()),
                device_id: None,
                terminal_secret: None,
                is_active: None,
                metadata: None,
            },
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

#[test]
fn run_set_device_binding_refuses_padded_identities() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let t = Terminal::new("Counter", "host-bind-padded");
    store.create_terminal(&t).unwrap();
    let keyring = kasirmu_security::InMemoryKeyring::new();
    for args in [
        SetDeviceBindingArgs {
            terminal_id: format!(" {}", t.id),
            bound_store_id: "store-a".into(),
            bound_instance_id: "ws-a-1".into(),
        },
        SetDeviceBindingArgs {
            terminal_id: t.id.clone(),
            bound_store_id: "store a".into(),
            bound_instance_id: "ws-a-1".into(),
        },
        SetDeviceBindingArgs {
            terminal_id: t.id.clone(),
            bound_store_id: "store-a".into(),
            bound_instance_id: "ws-a-1 ".into(),
        },
    ] {
        let err = run_set_device_binding(&conn, &keyring, &t, &args).unwrap_err();
        assert!(matches!(err, AppError::Invalid(_)), "{err:?}");
    }
    assert!(store.get_terminal_binding(&t.id).unwrap().is_none());
}

/// The write-time pair check behind `set_device_binding_scoped`: the named
/// instance must exist in the bound store's database AND belong to that
/// store. Boot (904d0a7d5) already falls back to primary for a foreign or
/// absent instance, so signing such a pair only persists a binding that can
/// never boot; refuse it here instead. A matching pair stays accepted.
#[test]
fn require_bound_instance_accepts_only_the_bound_stores_own_instance() {
    let temp = tempdir();
    let state = AppState::for_test_with_db_manager(platform_core::StoreDatabaseManager::new(
        temp.path().to_path_buf(),
        migrations::ALL,
    ));
    {
        let conn = state.db_manager.open_store("store-a").unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        for (id, name) in [("store-a", "Store A"), ("store-main", "Main")] {
            store
                .create_location_profile(&kasirmu_core::LocationProfile {
                    id: id.into(),
                    name: name.into(),
                    address: String::new(),
                    tax_id: String::new(),
                    currency: "USD".into(),
                    timezone: "UTC".into(),
                    is_primary: false,
                    created_at: "2026-07-01T10:00:00Z".into(),
                    updated_at: "2026-07-01T10:00:00Z".into(),
                })
                .unwrap();
        }
        store
            .create_workspace_instance("ws-a-1", "store-pos", "store-a", "POS", "", None)
            .unwrap();
        // Cross-store row living in store-a's file, as boot's fix describes.
        store
            .create_workspace_instance("ws-main-1", "store-pos", "store-main", "POS", "", None)
            .unwrap();
    }
    let args = |instance: &str| SetDeviceBindingArgs {
        terminal_id: "term-1".into(),
        bound_store_id: "store-a".into(),
        bound_instance_id: instance.into(),
    };
    require_bound_instance_in_bound_store(&state, &args("ws-a-1"))
        .expect("the bound store's own instance must be accepted");
    for instance in ["ws-main-1", "ws-absent"] {
        let err = require_bound_instance_in_bound_store(&state, &args(instance)).unwrap_err();
        assert!(
            matches!(err, AppError::Invalid(_)),
            "instance {instance} must refuse Invalid, got {err:?}"
        );
    }
}

// ── BRIDGE-7 slice C: register parity with the bridge ─────────────────
//
// The tablet's native copy of `register_terminal_scoped` diverged from
// `kasirmu_bridge::terminals::register_terminal_scoped` in two ways: the
// name was checked only with `validate_not_empty` (so a padded or
// control-bearing name registered on a tablet and refused on desktop),
// and the tenant subscription was loaded and verified BEFORE the session
// and permission gate, so an unauthenticated caller could trigger and
// distinguish subscription errors. These cases pin the bridge shape:
// strict identity first, then session, then `terminals:register`, then
// the subscription.

fn register_args(name: &str, device_id: &str) -> RegisterTerminalArgs {
    serde_json::from_value(serde_json::json!({
        "name": name,
        "deviceId": device_id,
    }))
    .expect("register args deserialize")
}

#[tokio::test]
async fn register_terminal_scoped_refuses_padded_or_control_identity() {
    let (app, _temp) = terminals_app(&[("owner-token", "user-owner")]);

    for (name, device_id, field) in [
        (" Front Counter", "host-padded-name", "name"),
        ("Front Counter ", "host-padded-name", "name"),
        ("Front\u{7}Counter", "host-control-name", "name"),
        ("   ", "host-blank-name", "name"),
        ("Front Counter", " host-padded-device", "device_id"),
        ("Front Counter", "host-control\u{1f}device", "device_id"),
        ("Front Counter", "", "device_id"),
    ] {
        let err = register_terminal_scoped(
            "owner-token".into(),
            register_args(name, device_id),
            app.state(),
        )
        .await
        .expect_err("a blank/padded/control identity must not register");
        assert!(
            matches!(&err, AppError::Invalid(msg) if msg.contains(field)),
            "{name:?}/{device_id:?}: expected Invalid naming {field}, got {err:?}"
        );
    }

    // Identity precedes the session gate (bridge order): a malformed field
    // answers Invalid even for a token that was never issued, rather than
    // leaking which of the two checks a caller failed first.
    let err = register_terminal_scoped(
        "never-issued".into(),
        register_args(" Front Counter", "host-padded-name"),
        app.state(),
    )
    .await
    .expect_err("padded name must refuse before the session gate");
    assert!(matches!(err, AppError::Invalid(_)), "{err:?}");
}

#[tokio::test]
async fn register_terminal_scoped_auth_precedes_subscription() {
    // No subscription is seeded in this fixture's global DB, so any call
    // that reaches the subscription load answers the subscription error.
    // That makes the fixture itself the invalid-subscription case: the
    // session and permission refusals must win over it.
    let (app, _temp) = terminals_app(&[
        ("owner-token", "user-owner"),
        ("cashier-token", "user-cashier"),
    ]);

    let unauthenticated = register_terminal_scoped(
        "never-issued".into(),
        register_args("Front Counter", "host-auth-order"),
        app.state(),
    )
    .await
    .expect_err("an unknown token must not register");
    assert!(
        matches!(unauthenticated, AppError::InvalidSession),
        "unauthenticated caller reached past the session gate: {unauthenticated:?}"
    );

    let unauthorized = register_terminal_scoped(
        "cashier-token".into(),
        register_args("Front Counter", "host-auth-order"),
        app.state(),
    )
    .await
    .expect_err("a cashier holds no terminals:register grant");
    assert!(
        matches!(unauthorized, AppError::PermissionDenied(_)),
        "unauthorized caller reached past the permission gate: {unauthorized:?}"
    );

    // The legitimate holder passes both gates and only then meets the
    // (absent) subscription — proving the refusals above are the gates,
    // not a fixture that refuses everyone the same way.
    let owner = register_terminal_scoped(
        "owner-token".into(),
        register_args("Front Counter", "host-auth-order"),
        app.state(),
    )
    .await
    .expect_err("no subscription is seeded, so the owner stops there");
    assert!(
        matches!(&owner, AppError::Internal(msg) if msg.contains("subscription")),
        "owner should reach the subscription load, got {owner:?}"
    );
}

#[tokio::test]
async fn register_terminal_scoped_owner_registers_legitimate_terminal() {
    let (app, _temp) = terminals_app(&[("owner-token", "user-owner")]);
    {
        let state = app.state::<AppState>();
        let global = state.db.lock().await;
        kasirmu_core::migrations::seed_provisioned_baseline(&global);
    }

    let registered = register_terminal_scoped(
        "owner-token".into(),
        register_args("Front Counter", "host-register-legit"),
        app.state(),
    )
    .await
    .expect("an owner with a valid subscription registers a terminal");

    let listed = list_terminals_scoped("owner-token".into(), app.state())
        .await
        .expect("owner lists the store terminals");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, registered.id);
    assert_eq!(listed[0].name, "Front Counter");
    assert_eq!(listed[0].device_id, "host-register-legit");
}
// ── the command doors (round 18) ────────────────────────────────────
//
// Everything above drives the extracted core helpers on a bare connection. The
// twelve #[tauri::command] doors - session resolve, the four TERMINALS_* gates,
// the store handoff, the device-binding mirror - had never run, so a gate
// regression or a swapped argument order would have left this file green.
mod doors {
    use super::super::*;

    use crate::error::AppError;
    use crate::state::AppState;
    use kasirmu_core::Store;
    use kasirmu_core::migrations;
    use kasirmu_core::session::SessionContext;
    use kasirmu_test_support::tempdir;
    use platform_core::StoreDatabaseManager;
    use tauri::Manager as _;

    const OWNER: &str = "tok-term-owner";
    const VIEWER: &str = "tok-term-viewer";
    const STORE: &str = "store-a";

    fn term_state() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
        let dir = tempdir();
        let conn = migrations::fresh_db();
        migrations::seed_provisioned_baseline(&conn);
        {
            let store = Store::new(&conn);
            store.seed_default_roles().unwrap();
            conn.execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-term-viewer', 'Terminal Viewer', '[\"terminals:read\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-term-owner', 'term-owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('user-term-viewer', 'term-viewer', 'hash', 'Viewer', 'role-term-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
        }
        let mut state = AppState::for_test_with_conn(conn);
        state.db_manager = StoreDatabaseManager::new(dir.path().to_path_buf(), migrations::ALL);
        {
            let conn = state.db_manager.open_store(STORE).unwrap();
            let db = conn.lock().unwrap();
            migrations::seed_provisioned_baseline(&db);
            Store::new(&db).seed_default_roles().unwrap();
        }
        {
            let mut sessions = state.session_store.write().unwrap();
            for (token, user, role) in [
                (OWNER, "user-term-owner", "role-owner"),
                (VIEWER, "user-term-viewer", "role-term-viewer"),
            ] {
                sessions.insert(
                    token.to_string(),
                    SessionContext::new(
                        user.to_string(),
                        role.to_string(),
                        "term-1".to_string(),
                        STORE.to_string(),
                        "inst-1".to_string(),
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

    fn term_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
        match result {
            Ok(value) => value,
            Err(error) => panic!("{door} failed: {error:?}"),
        }
    }

    fn register_args(name: &str, device_id: &str) -> RegisterTerminalArgs {
        RegisterTerminalArgs {
            name: name.into(),
            device_id: device_id.into(),
            terminal_secret: None,
            metadata: None,
        }
    }

    #[tokio::test]
    async fn the_read_doors_list_and_get_what_the_register_door_created() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        // Strict identity first: a padded name refuses before the gate.
        let padded = register_terminal_scoped(
            token.clone(),
            register_args(" Front Counter ", "dev-1"),
            state.clone(),
        )
        .await;
        assert!(padded.is_err(), "a padded name must refuse");

        let created = term_ok(
            "register_terminal_scoped",
            register_terminal_scoped(
                token.clone(),
                register_args("Front Counter", "dev-1"),
                state.clone(),
            )
            .await,
        );
        assert!(!created.id.is_empty());

        let listed = term_ok(
            "list_terminals_scoped",
            list_terminals_scoped(token.clone(), state.clone()).await,
        );
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "Front Counter");
        assert_eq!(listed[0].device_id, "dev-1");
        assert_eq!(listed[0].code.as_deref(), Some("01"));

        let one = term_ok(
            "get_terminal_scoped",
            get_terminal_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert_eq!(
            one.expect("the terminal just registered").device_id,
            "dev-1"
        );
        let ghost = term_ok(
            "get_terminal_scoped ghost",
            get_terminal_scoped(token.clone(), "ghost-term".into(), state.clone()).await,
        );
        assert!(ghost.is_none());
        let blank = get_terminal_scoped(token.clone(), "   ".into(), state.clone()).await;
        assert!(
            blank.is_err(),
            "a blank id must refuse before the store read"
        );
    }

    #[tokio::test]
    async fn the_write_doors_update_ping_and_delete_a_terminal() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let created = term_ok(
            "register",
            register_terminal_scoped(
                token.clone(),
                register_args("Back Counter", "dev-2"),
                state.clone(),
            )
            .await,
        );

        let updated = term_ok(
            "update_terminal_scoped",
            update_terminal_scoped(
                token.clone(),
                UpdateTerminalArgs {
                    id: created.id.clone(),
                    name: Some("Back Counter (new)".into()),
                    device_id: Some("dev-2b".into()),
                    terminal_secret: Some("secret-1".into()),
                    is_active: Some(false),
                    metadata: Some("{\"kiosk\":true}".into()),
                },
                state.clone(),
            )
            .await,
        );
        assert_eq!(updated.id, created.id);
        let reread = term_ok(
            "get after update",
            get_terminal_scoped(token.clone(), created.id.clone(), state.clone()).await,
        )
        .expect("the updated terminal");
        assert_eq!(reread.name, "Back Counter (new)");
        assert_eq!(reread.device_id, "dev-2b");
        assert!(!reread.is_active);

        term_ok(
            "ping_terminal_scoped",
            ping_terminal_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        let pinged = term_ok(
            "get after ping",
            get_terminal_scoped(token.clone(), created.id.clone(), state.clone()).await,
        )
        .expect("the pinged terminal");
        assert!(pinged.last_seen_at.is_some());

        let ghost_update = update_terminal_scoped(
            token.clone(),
            UpdateTerminalArgs {
                id: "ghost-term".into(),
                name: Some("Nope".into()),
                device_id: None,
                terminal_secret: None,
                is_active: None,
                metadata: None,
            },
            state.clone(),
        )
        .await;
        assert!(ghost_update.is_err(), "a ghost update must refuse");
        let ghost_ping =
            ping_terminal_scoped(token.clone(), "ghost-term".into(), state.clone()).await;
        assert!(ghost_ping.is_err(), "a ghost ping must refuse");

        term_ok(
            "delete_terminal_scoped",
            delete_terminal_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        let after = term_ok(
            "list after delete",
            list_terminals_scoped(token.clone(), state.clone()).await,
        );
        assert!(after.is_empty());
    }

    // Register refuses a blank/padded/control name at the door, before
    // the session gate; update checked the name with `validate_not_empty`
    // alone, after the gate and the store read, so a padded/control
    // rename answered with the session/permission result (or the core
    // store's validation error) instead of the door's Invalid naming the
    // field. The core store backstop kept the garbled spelling out of
    // the row; the door must refuse it the same way register does.
    #[tokio::test]
    async fn update_terminal_refuses_padded_or_control_name_at_the_door() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let created = term_ok(
            "register",
            register_terminal_scoped(
                OWNER.to_string(),
                register_args("Front Counter", "dev-update-name"),
                state.clone(),
            )
            .await,
        );
        let update_args = |name: &str| UpdateTerminalArgs {
            id: created.id.clone(),
            name: Some(name.into()),
            device_id: None,
            terminal_secret: None,
            is_active: None,
            metadata: None,
        };

        for name in [
            " Front Counter",
            "Front Counter ",
            "Front\u{7}Counter",
            "   ",
        ] {
            let err = update_terminal_scoped(OWNER.to_string(), update_args(name), state.clone())
                .await
                .expect_err("a blank/padded/control rename must refuse");
            assert!(
                matches!(&err, AppError::Invalid(msg) if msg.contains("name")),
                "{name:?}: expected Invalid naming name, got {err:?}"
            );
        }

        // Malformed fields precede the session gate, as at register: a
        // padded name answers Invalid even for a never-issued token.
        let err = update_terminal_scoped(
            "never-issued".into(),
            update_args(" Front Counter"),
            state.clone(),
        )
        .await
        .expect_err("padded name must refuse before the session gate");
        assert!(matches!(err, AppError::Invalid(_)), "{err:?}");

        // Nothing landed, and a legitimate rename (interior space kept)
        // still goes through.
        let reread = term_ok(
            "get after refused renames",
            get_terminal_scoped(OWNER.to_string(), created.id.clone(), state.clone()).await,
        )
        .expect("the registered terminal");
        assert_eq!(reread.name, "Front Counter");
        term_ok(
            "legitimate rename",
            update_terminal_scoped(
                OWNER.to_string(),
                update_args("Front Counter Two"),
                state.clone(),
            )
            .await,
        );
        let reread = term_ok(
            "get after legitimate rename",
            get_terminal_scoped(OWNER.to_string(), created.id.clone(), state.clone()).await,
        )
        .expect("the renamed terminal");
        assert_eq!(reread.name, "Front Counter Two");
    }

    #[tokio::test]
    async fn the_override_doors_round_trip_through_the_store() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let created = term_ok(
            "register",
            register_terminal_scoped(
                token.clone(),
                register_args("Kiosk", "dev-3"),
                state.clone(),
            )
            .await,
        );

        term_ok(
            "set override true",
            set_terminal_override_scoped(
                token.clone(),
                created.id.clone(),
                "loyalty".into(),
                true,
                state.clone(),
            )
            .await,
        );
        term_ok(
            "set override false",
            set_terminal_override_scoped(
                token.clone(),
                created.id.clone(),
                "loyalty".into(),
                false,
                state.clone(),
            )
            .await,
        );
        let listed = term_ok(
            "list_terminal_overrides_scoped",
            list_terminal_overrides_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].feature, "loyalty");
        assert!(!listed[0].enabled);

        term_ok(
            "delete override",
            delete_terminal_override_scoped(
                token.clone(),
                created.id.clone(),
                "loyalty".into(),
                state.clone(),
            )
            .await,
        );
        let empty = term_ok(
            "list after delete",
            list_terminal_overrides_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert!(empty.is_empty());

        let ghost_override = set_terminal_override_scoped(
            token.clone(),
            "ghost-term".into(),
            "loyalty".into(),
            true,
            state.clone(),
        )
        .await;
        assert!(
            ghost_override.is_err(),
            "an override on a ghost terminal must refuse"
        );
        let blank_feature = set_terminal_override_scoped(
            token.clone(),
            created.id.clone(),
            "  ".into(),
            true,
            state.clone(),
        )
        .await;
        assert!(blank_feature.is_err(), "a blank feature must refuse");
    }

    #[tokio::test]
    async fn a_viewer_reads_but_cannot_register_update_or_delete() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let owner = OWNER.to_string();
        let viewer = VIEWER.to_string();

        let created = term_ok(
            "register",
            register_terminal_scoped(
                owner.clone(),
                register_args("Office", "dev-4"),
                state.clone(),
            )
            .await,
        );

        // The read tier is what the viewer holds: listing, getting, pinging and
        // reading overrides all answer.
        term_ok(
            "viewer list",
            list_terminals_scoped(viewer.clone(), state.clone()).await,
        );
        term_ok(
            "viewer get",
            get_terminal_scoped(viewer.clone(), created.id.clone(), state.clone()).await,
        );
        term_ok(
            "viewer ping",
            ping_terminal_scoped(viewer.clone(), created.id.clone(), state.clone()).await,
        );
        term_ok(
            "viewer overrides",
            list_terminal_overrides_scoped(viewer.clone(), created.id.clone(), state.clone()).await,
        );

        let refused = [
            register_terminal_scoped(
                viewer.clone(),
                register_args("Sneaky", "dev-5"),
                state.clone(),
            )
            .await
            .map(|_| ()),
            update_terminal_scoped(
                viewer.clone(),
                UpdateTerminalArgs {
                    id: created.id.clone(),
                    name: Some("Sneaky".into()),
                    device_id: None,
                    terminal_secret: None,
                    is_active: None,
                    metadata: None,
                },
                state.clone(),
            )
            .await
            .map(|_| ()),
            delete_terminal_scoped(viewer.clone(), created.id.clone(), state.clone())
                .await
                .map(|_| ()),
            set_terminal_override_scoped(
                viewer.clone(),
                created.id.clone(),
                "loyalty".into(),
                true,
                state.clone(),
            )
            .await
            .map(|_| ()),
        ];
        for (index, result) in refused.into_iter().enumerate() {
            assert!(
                matches!(result, Err(AppError::PermissionDenied(_))),
                "write door {index} must refuse a terminals:read viewer"
            );
        }
    }

    #[tokio::test]
    async fn the_device_binding_doors_answer_for_an_unbound_and_a_ghost_terminal() {
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();

        let created = term_ok(
            "register",
            register_terminal_scoped(
                token.clone(),
                register_args("Bound Kiosk", "dev-6"),
                state.clone(),
            )
            .await,
        );

        let unbound = term_ok(
            "get_device_binding_scoped",
            get_device_binding_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );
        assert!(!unbound.bounded);
        assert!(unbound.bound_store_id.is_none());
        assert!(unbound.bound_instance_id.is_none());

        // Clearing an unbound terminal is a no-op, not a refusal.
        term_ok(
            "clear_device_binding_scoped",
            clear_device_binding_scoped(token.clone(), created.id.clone(), state.clone()).await,
        );

        // A ghost id has no store row to mirror, so the door refuses before the
        // global lock - which is also the arm a keyring-less host would take.
        let ghost = set_device_binding_scoped(
            token.clone(),
            SetDeviceBindingArgs {
                terminal_id: "ghost-term".into(),
                bound_store_id: "store-a".into(),
                bound_instance_id: "inst-1".into(),
            },
            state.clone(),
        )
        .await;
        assert!(ghost.is_err(), "binding a ghost terminal must refuse");

        let blank = set_device_binding_scoped(
            token.clone(),
            SetDeviceBindingArgs {
                terminal_id: created.id.clone(),
                bound_store_id: "   ".into(),
                bound_instance_id: "inst-1".into(),
            },
            state.clone(),
        )
        .await;
        assert!(blank.is_err(), "a blank store id must refuse");
    }

    #[tokio::test]
    async fn set_device_binding_refuses_out_of_scope_editor_before_terminal_read() {
        // The tablet door gated with the plain (non-scope-aware)
        // `require_permission_for_user` AFTER reading the named terminal
        // from the session store, while the bridge door the desktop
        // delegates to gates scope-aware on BOTH the session store and
        // the caller-supplied bound store (the signed binding steers
        // boot into that store) before any terminal read. So a scoped
        // editor could bind this device into a store outside their
        // assignment, and any session holder could probe terminal
        // existence ahead of the gate. A ghost terminal id is named on
        // purpose: the gate must answer `PermissionDenied` before the
        // terminal read can answer NotFound, and no keyring is reached.
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        {
            let db = state.db.lock().await;
            db.execute_batch(
                "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                    ('role-term-editor', 'Terminal Editor', '[\"terminals:edit\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                    ('user-term-editor-a', 'term-editor-a', 'hash', 'Editor A', 'role-term-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                    ('user-term-editor-b', 'term-editor-b', 'hash', 'Editor B', 'role-term-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
            )
            .unwrap();
            let store = Store::new(&db);
            // Editor A is in scope for the session store only; editor B
            // is scoped to a different branch entirely. Both genuinely
            // hold terminals:edit, so only scope can refuse them.
            for (user, branch) in [
                ("user-term-editor-a", STORE),
                ("user-term-editor-b", "store-elsewhere"),
            ] {
                store
                    .set_assignment(
                        user,
                        "role-term-editor",
                        &kasirmu_core::db::assignments::AssignmentSpec {
                            scope_mode: kasirmu_core::db::assignments::ScopeMode::Scoped,
                            branches_all: false,
                            branches: vec![branch.into()],
                            workspaces_all: true,
                            workspaces: vec![],
                            scope_type: kasirmu_core::db::assignments::ScopeType::Organization,
                            scope_id: None,
                        },
                    )
                    .unwrap();
            }
        }
        {
            let mut sessions = state.session_store.write().unwrap();
            for (token, user) in [
                ("tok-term-editor-a", "user-term-editor-a"),
                ("tok-term-editor-b", "user-term-editor-b"),
            ] {
                sessions.insert(
                    token.to_string(),
                    SessionContext::new(
                        user.to_string(),
                        "role-term-editor".to_string(),
                        "term-1".to_string(),
                        STORE.to_string(),
                        "inst-1".to_string(),
                        "store-pos".to_string(),
                        None,
                        0,
                    ),
                );
            }
        }

        // Bound store outside the assignment (editor A), session store
        // outside the assignment (editor B), and no edit permission at
        // all (viewer): every arm is refused at the gate, before the
        // ghost terminal read.
        for (token, bound_store_id) in [
            ("tok-term-editor-a", "store-b"),
            ("tok-term-editor-b", STORE),
            (VIEWER, STORE),
        ] {
            let result = set_device_binding_scoped(
                token.to_string(),
                SetDeviceBindingArgs {
                    terminal_id: "ghost-term".into(),
                    bound_store_id: bound_store_id.into(),
                    bound_instance_id: "inst-1".into(),
                },
                state.clone(),
            )
            .await;
            assert!(
                matches!(result, Err(AppError::PermissionDenied(_))),
                "{token} binding into {bound_store_id} must be refused at the gate, got {result:?}"
            );
        }
    }

    #[tokio::test]
    async fn set_device_binding_refuses_instance_of_another_store_without_persisting() {
        // Boot now refuses a signed pair whose instance belongs to another
        // store (904d0a7d5), but this write door gated only the bound STORE:
        // it would sign and persist exactly that mismatched pair, leaving a
        // binding boot can never honour. The store-a file seeded by
        // term_state carries the provisioned baseline, whose instances belong
        // to location 'default' -- naming one under bound store 'store-a' is
        // the mismatched pair. The write must refuse Invalid before signing,
        // and no binding may persist.
        let (app, _dir) = term_state();
        let state = app.state::<AppState>();
        let token = OWNER.to_string();
        let created = term_ok(
            "register",
            register_terminal_scoped(
                token.clone(),
                register_args("Bound Kiosk", "dev-bind-mismatch"),
                state.clone(),
            )
            .await,
        );
        {
            // The bound store is a known global location, as in production:
            // without this the write dies on the locations FK before the
            // instance question is ever reached.
            let db = state.db.lock().await;
            db.execute(
                "INSERT INTO locations (id, name, is_primary) VALUES (?1, 'Store A', 0)",
                [STORE],
            )
            .unwrap();
        }
        let result = set_device_binding_scoped(
            token.clone(),
            SetDeviceBindingArgs {
                terminal_id: created.id.clone(),
                bound_store_id: STORE.into(),
                bound_instance_id: "default-store-pos".into(),
            },
            state.clone(),
        )
        .await;
        assert!(
            matches!(result, Err(AppError::Invalid(_))),
            "an instance belonging to another store must refuse at write time, got {result:?}"
        );
        let binding = term_ok(
            "get_device_binding_scoped",
            get_device_binding_scoped(token, created.id.clone(), state.clone()).await,
        );
        assert!(
            !binding.bounded,
            "a refused mismatched binding must not persist, got {binding:?}"
        );
    }

    #[test]
    fn require_bound_instance_surfaces_a_store_database_failure() {
        let temp = tempdir();
        let state = AppState::for_test_with_db_manager(platform_core::StoreDatabaseManager::new(
            temp.path().to_path_buf(),
            migrations::ALL,
        ));
        let conn = state.db_manager.open_store("store-a").unwrap();
        {
            let db = conn.lock().unwrap();
            db.execute_batch("DROP TABLE workspace_instances").unwrap();
        }
        let args = SetDeviceBindingArgs {
            terminal_id: "term-1".into(),
            bound_store_id: "store-a".into(),
            bound_instance_id: "ws-missing".into(),
        };
        let err = require_bound_instance_in_bound_store(&state, &args).unwrap_err();
        assert!(
            matches!(err, AppError::Core { .. }),
            "expected database error, got {err:?}"
        );
    }
}
