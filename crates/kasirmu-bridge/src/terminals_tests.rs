//! Unit tests for the terminal command bodies (Wave-F test relocation:
//! moved out of `apps/desktop-client/src/commands/terminals_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `terminals.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the bridge command bodies, the DTOs and the
//! module's `Store`/`Terminal` imports exactly as the desktop sibling
//! module did. The desktop `AppState::for_test` / `scoped_state` harness
//! (which built `AppState::for_test_with_conn`, swapped in a
//! `tempfile::tempdir()`-backed `StoreDatabaseManager` and seeded a
//! session) maps 1:1 onto the crate's headless `TestBridge`; the harness's
//! own unique store directory replaces `tempfile`, which is not a
//! dev-dependency of this crate. Global-DB seeding happens on the
//! connection BEFORE `with_conn` (no global-db accessor exists), and every
//! `AppError` arm maps 1:1 onto its `BridgeError` twin with the message
//! texts unchanged. Nothing observed was fixed or improved: the terminals
//! global-vs-store DB asymmetry (roles/users gated against the GLOBAL
//! identity db while terminal rows are read and written in the per-store
//! db) is preserved exactly as extracted.

use super::*;
use crate::testing::{TestBridge, temp_conn};
use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_loads};

use kasirmu_core::session::SessionContext;
use kasirmu_security::Keyring;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    temp_conn()
}

// ── Device-binding HMAC: constant-time verification ──────────────────

/// A forged binding signature must be refused, and a genuine one accepted.
///
/// `verify_binding` used to re-sign and compare the two hex strings, which
/// short-circuits on the first differing byte. The verdict is not internal —
/// it surfaces to the operator as `DeviceBindingDto::signature_valid` — so a
/// caller who can read that flag gets a byte-at-a-time oracle for free. The
/// pair below is the behavioural contract: it fails if the comparison ever
/// becomes "sign and `==`" again in the direction that matters (a near-miss
/// forgery must NOT be accepted).
#[test]
fn verify_binding_accepts_the_real_signature_and_refuses_a_forgery() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    let signature = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap();

    assert!(
        verify_binding(&keyring, "term-1", "store-a", "ws-a-1", &signature).unwrap(),
        "the signature we just minted must verify"
    );

    // Every byte position of a near-miss forgery: the LAST character differs,
    // then the FIRST — the two ends the short-circuit treated most and least
    // cheaply. All must be refused.
    for pos in [0usize, 1, signature.len() / 2, signature.len() - 1] {
        let mut forged = signature.clone().into_bytes();
        forged[pos] = if forged[pos] == b'0' { b'1' } else { b'0' };
        let forged = String::from_utf8(forged).unwrap();
        assert_ne!(forged, signature);
        assert!(
            !verify_binding(&keyring, "term-1", "store-a", "ws-a-1", &forged).unwrap(),
            "a forgery differing at byte {pos} must be refused"
        );
    }

    // A signature for a DIFFERENT binding must not verify against this one.
    let other = sign_binding(&keyring, "term-1", "store-b", "ws-b-1").unwrap();
    assert!(
        !verify_binding(&keyring, "term-1", "store-a", "ws-a-1", &other).unwrap(),
        "a signature bound to another store/instance must be refused"
    );

    // Malformed input is a refusal, never an error and never an accept.
    assert!(!verify_binding(&keyring, "term-1", "store-a", "ws-a-1", "not-hex").unwrap());
    assert!(!verify_binding(&keyring, "term-1", "store-a", "ws-a-1", "").unwrap());
}

/// With no secret in the keyring, nothing can verify — and the check must not
/// CREATE one. `verify_binding` is called from the diagnostic DTO builder, so a
/// read that minted a secret would make a probe mutate the device.
#[test]
fn verify_binding_refuses_when_no_secret_exists_and_stores_nothing() {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    assert!(!verify_binding(&keyring, "term-1", "store-a", "ws-a-1", "00").unwrap());
    assert_eq!(
        keyring.get_secret(DEVICE_BINDING_KEYRING_NAME).unwrap(),
        None,
        "verification must not mint the secret it failed to find"
    );
}

/// The device-binding verifier must compare in CONSTANT TIME.
///
/// A SOURCE pin, not a behavioural one, and that is the whole point: the
/// naive `expected == signature` this replaced was not a *logic* bug — it
/// accepted and rejected exactly the same inputs, so no black-box test can
/// tell the two apart. What it leaked was TIME: string equality returns at
/// the first differing byte, so a forger learns how many leading characters
/// were already right. The pair in
/// `verify_binding_accepts_the_real_signature_and_refuses_a_forgery` passes
/// against BOTH implementations — verified by running it that way — so it
/// guards the contract while this guards the property.
///
/// `Mac::verify_slice` is the answer already carrying the sibling site
/// (`workspaces::verify_binding_hmac`, whose doc records the same repair).
/// Written as a source scan because a timing oracle is not observable from a
/// unit test.
#[test]
fn verify_binding_compares_in_constant_time() {
    let src = include_str!("terminals.rs");
    let start = src
        .find("fn verify_binding(")
        .expect("verify_binding must exist");
    let body = &src[start..];
    let end = body.find("\n}").expect("verify_binding must have a body");
    let body = &body[..end];

    // A FLOOR, load-bearing here rather than decorative: the two expects above
    // prove the MARKER was found, not that the extracted region is the function.
    // A body sliced short - an earlier `\n}` closing a nested block, a reordered
    // signature - satisfies both while containing none of the code under test, and
    // every assertion below would then pass by inspecting nothing. Same failure
    // mode the sibling scans in `pos_tests.rs` and `data_tests.rs` now guard too.
    assert!(
        body.len() > 200,
        "extracted only {} bytes for verify_binding, which cannot be the whole function - the scan is reading a region that no longer holds it",
        body.len()
    );
    assert!(
        body.contains("keyring"),
        "the extracted region does not look like the verifier body: {body}"
    );

    assert!(
        body.contains("verify_slice"),
        "verify_binding must use Mac::verify_slice (constant-time); a string
         comparison short-circuits and leaks the mismatch position: {body}"
    );
    for bad in ["== signature", "signature ==", "== hex::encode"] {
        assert!(
            !body.contains(bad),
            "verify_binding has a short-circuiting comparison ({bad}): {body}"
        );
    }
}

#[test]
fn terminals_scoped_rejects_invalid_token() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let result = ctx.resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[test]
fn list_terminals_empty_db() {
    let conn = fresh_conn();
    let terminals = run_list_terminals(&conn).unwrap();
    assert!(terminals.is_empty());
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
    assert_eq!(terminals[0].name, "Drive-Thru");
    assert_eq!(terminals[1].name, "Front Counter");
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
    assert_eq!(json["isActive"].as_bool(), Some(false));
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
    assert!(d.contains('N'));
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
    assert!(d.contains('x'));
}

#[test]
fn update_terminal_result_serialize() {
    let result = UpdateTerminalResult { id: "t-up".into() };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["id"], "t-up");
}

// ── Scoped command integration tests ─────────────────────────────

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

fn seed_staff(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// Headless twin of the desktop `scoped_state` helper: the caller's
/// connection becomes the GLOBAL identity db, the harness supplies the
/// isolated store-db manager (its own unique directory) and the session is
/// seeded into `sessions()`. Same five parameters, same order.
fn scoped_bridge(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    tb
}

// ── Session validation ────────────────────────────────────────────

#[tokio::test]
async fn scoped_list_terminals_rejects_invalid_token() {
    let conn = temp_conn();
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = list_terminals_scoped(&ctx, "bad-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_get_terminal_rejects_invalid_token() {
    let conn = temp_conn();
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = get_terminal_scoped(&ctx, "bad-token", "any-id".into()).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_register_terminal_rejects_invalid_token() {
    let conn = temp_conn();
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = register_terminal_scoped(
        &ctx,
        "bad-token",
        RegisterTerminalArgs {
            name: "POS-1".into(),
            device_id: "dev-1".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Owner CRUD ────────────────────────────────────────────────────

#[tokio::test]
async fn owner_can_list_terminals_empty() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let terminals = list_terminals_scoped(&ctx, "tok").await.unwrap();
    assert!(terminals.is_empty());
}

#[tokio::test]
async fn owner_can_register_terminal() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = register_terminal_scoped(
        &ctx,
        "tok",
        RegisterTerminalArgs {
            name: "POS-1".into(),
            device_id: "dev-001".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the owner permission is what answers
    // below in both and the is_ok assert runs in both. This arm is reached only
    // when the row exists but does not verify - then the refusal is the
    // signature gate one step earlier, not a failure of the owner permission
    // this fixture is about, so the is_ok assert below is not the same answer.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, result, "free").await;
        return;
    }
    assert!(result.is_ok(), "owner should register a terminal");
    let registered = result.unwrap();
    assert_ne!(registered.id, "");
}

#[tokio::test]
async fn owner_can_get_terminal_by_id() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let registered = register_terminal_scoped(
        &ctx,
        "tok",
        RegisterTerminalArgs {
            name: "POS-1".into(),
            device_id: "dev-001".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the terminal is registered below in both
    // and the get-by-id half runs in both. This arm is reached only when the row
    // exists but does not verify - then no terminal was ever registered and the
    // fetch below has no id to look up.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&tb, registered, "free").await;
        return;
    }
    let registered = registered.unwrap();

    let fetched = get_terminal_scoped(&ctx, "tok", registered.id.clone()).await;
    assert!(fetched.is_ok());
    assert!(fetched.unwrap().is_some());
}

#[tokio::test]
async fn get_terminal_returns_none_for_unknown() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = get_terminal_scoped(&ctx, "tok", "nonexistent".into())
        .await
        .unwrap();
    assert!(result.is_none());
}

#[tokio::test]
async fn owner_can_list_terminal_overrides() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    // Need a terminal_id — use an empty string to test the endpoint exists.
    let result = list_terminal_overrides_scoped(&ctx, "tok", "any-terminal".into()).await;
    assert!(result.is_ok());
    assert_eq!(result.unwrap(), []);
}

#[tokio::test]
async fn owner_can_list_terminal_profiles() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let result = list_terminal_profiles_scoped(&ctx, "tok").await;
    assert!(result.is_ok());
}

// ── Staff permission tests ────────────────────────────────────────

#[tokio::test]
async fn staff_denied_list_terminals() {
    let conn = temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let tb = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");
    let ctx = tb.ctx();

    let result = list_terminals_scoped(&ctx, "tok").await;
    // F-017: terminal state requires terminals:read — staff is denied
    // (Manager/Admin presets grant the key; checkout-only staff does not).
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_denied_register_terminal() {
    let conn = temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let tb = scoped_bridge(conn, "tok", "user-staff", "role-staff", "s1");
    let ctx = tb.ctx();

    let result = register_terminal_scoped(
        &ctx,
        "tok",
        RegisterTerminalArgs {
            name: "POS-1".into(),
            device_id: "dev-001".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    // Staff does NOT have TERMINALS_REGISTER — only Manager/Admin do.
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── Device binding ownership: boot reads the GLOBAL identity DB ──────

/// An in-memory keyring pre-seeded with a fixed secret, so a signature minted
/// with one can be verified with another seeded the same way.
fn seeded_keyring() -> kasirmu_security::InMemoryKeyring {
    let keyring = kasirmu_security::InMemoryKeyring::new();
    keyring
        .set_secret(DEVICE_BINDING_KEYRING_NAME, "test-binding-secret")
        .unwrap();
    keyring
}

/// A saved device binding must land where `resolve_boot_store` reads it: the
/// GLOBAL identity DB row chosen by `get_terminal_by_device_id`. The bridge
/// binding commands used `ctx.resolve_store` (the per-store db), so a binding
/// the operator saved was written where the boot resolver never looks — it
/// silently booted into the primary store while Settings reported the binding
/// as set. Mobile already wrote the global db, and boot (which has no session)
/// can only read the global db, so the write side was the outlier.
#[tokio::test]
async fn device_binding_is_written_to_the_global_db_boot_reads() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");

    // A terminal as Settings → Terminals registers it: in the session's STORE db.
    // The store db carries its own `locations` row (the FK target for any
    // binding written there), matching a real store whose profile exists.
    let source = {
        let store_conn = tb.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('default', 'Default', '', '', 'USD', 'UTC', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        let terminal = Terminal::new("POS-1", "dev-001");
        Store::new(&db).create_terminal(&terminal).unwrap();
        drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        terminal
    };

    set_test_binding_keyring(Box::new(seeded_keyring()));

    let ctx = tb.ctx();
    set_device_binding_scoped(
        &ctx,
        "tok",
        SetDeviceBindingArgs {
            terminal_id: source.id.clone(),
            bound_store_id: "default".into(),
            bound_instance_id: "inst-1".into(),
        },
    )
    .await
    .expect("owner may bind a terminal");

    // RED (pre-fix): the binding sat in the store db, so the global row the
    // boot resolver picks did not even exist. GREEN: it carries the binding.
    let global = ctx.lock_global().await;
    let store = Store::new(&global);
    let boot_row = store
        .get_terminal_by_device_id("dev-001")
        .unwrap()
        .expect("the device's global terminal row must exist after binding");
    let (bound_store, bound_instance, signature) = store
        .get_terminal_binding(&boot_row.id)
        .unwrap()
        .expect("the global row must carry the binding boot reads");
    assert_eq!(bound_store, "default");
    assert_eq!(bound_instance, "inst-1");
    assert!(
        verify_binding(
            &seeded_keyring(),
            &boot_row.id,
            "default",
            "inst-1",
            &signature
        )
        .unwrap(),
        "the signature must be minted over the GLOBAL row id the boot verifier hashes"
    );
}

/// The legitimate round-trip survives the ownership fix: binding, reading it
/// back through `get_device_binding_scoped`, and clearing all agree on the one
/// global row — and the read-back signature still verifies.
#[tokio::test]
async fn device_binding_round_trips_and_clears_on_the_global_row() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let source = {
        let store_conn = tb.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('default', 'Default', '', '', 'USD', 'UTC', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        let terminal = Terminal::new("POS-2", "dev-002");
        Store::new(&db).create_terminal(&terminal).unwrap();
        drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        terminal
    };
    let ctx = tb.ctx();

    set_test_binding_keyring(Box::new(seeded_keyring()));
    set_device_binding_scoped(
        &ctx,
        "tok",
        SetDeviceBindingArgs {
            terminal_id: source.id.clone(),
            bound_store_id: "default".into(),
            bound_instance_id: "inst-1".into(),
        },
    )
    .await
    .expect("owner may bind a terminal");

    set_test_binding_keyring(Box::new(seeded_keyring()));
    let bound = get_device_binding_scoped(&ctx, "tok", source.id.clone())
        .await
        .expect("binding read-back");
    assert!(bound.bounded);
    assert_eq!(bound.bound_store_id.as_deref(), Some("default"));
    assert_eq!(bound.bound_instance_id.as_deref(), Some("inst-1"));
    assert!(
        bound.signature_valid,
        "the round-tripped binding must still verify against the same secret"
    );

    clear_device_binding_scoped(&ctx, "tok", source.id.clone())
        .await
        .expect("owner may clear a binding");
    let cleared = get_device_binding_scoped(&ctx, "tok", source.id.clone())
        .await
        .expect("read-back after clear");
    assert!(!cleared.bounded, "a cleared binding must read as unbound");
}

// ── Bridge write → bridge boot round-trip ─────────────────────────────

use crate::workspaces::resolve_boot_store;

/// A bridge whose GLOBAL db has the owner plus the `s1` location the mirrored
/// terminal's FK needs, and whose store db `s1` holds a device terminal and the
/// workspace instance a binding points at. Returns the bridge and that terminal.
fn bindable_device() -> (TestBridge, Terminal) {
    let conn = temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('s1', 'Store 1', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let terminal = {
        let store_conn = tb.db_manager().open_store("s1").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('s1', 'Store 1', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        let store = Store::new(&db);
        let terminal = Terminal::new("POS-1", "dev-001");
        store.create_terminal(&terminal).unwrap();
        store
            .create_workspace_instance("ws-a-1", "store-pos", "s1", "POS", "", None)
            .unwrap();
        drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        terminal
    };
    (tb, terminal)
}

/// End to end on the desktop path: the row `set_device_binding_scoped` writes
/// is the row `resolve_boot_store` reads. The two ownership fixes (bridge
/// 9993d57c3, mobile 7533b58f7) each only proved one half; this drives BOTH real
/// bridge surfaces with one in-memory keyring and asserts the device actually
/// boots into the bound store/instance instead of falling back to primary.
#[tokio::test]
async fn bridge_device_binding_round_trips_through_boot_resolution() {
    let (tb, source) = bindable_device();
    let ctx = tb.ctx();

    set_test_binding_keyring(Box::new(seeded_keyring()));
    set_device_binding_scoped(
        &ctx,
        "tok",
        SetDeviceBindingArgs {
            terminal_id: source.id.clone(),
            bound_store_id: "s1".into(),
            bound_instance_id: "ws-a-1".into(),
        },
    )
    .await
    .expect("owner may bind a terminal");

    set_test_binding_keyring(Box::new(seeded_keyring()));
    let resolution = resolve_boot_store(&ctx, Some("dev-001".into()))
        .await
        .expect("a valid binding must resolve");
    assert!(
        resolution.is_bound,
        "the binding written must be the binding honored: {resolution:?}"
    );
    assert_eq!(resolution.store_id, "s1");
    assert_eq!(resolution.instance_id.as_deref(), Some("ws-a-1"));
}

/// A binding signed with one secret must NOT boot bound under another — the
/// tamper/wrong-key refusal is what makes the round-trip meaningful. It falls
/// back to the primary store instead.
#[tokio::test]
async fn bridge_device_binding_with_another_keyring_falls_back_to_primary() {
    let (tb, source) = bindable_device();
    let ctx = tb.ctx();

    set_test_binding_keyring(Box::new(seeded_keyring()));
    set_device_binding_scoped(
        &ctx,
        "tok",
        SetDeviceBindingArgs {
            terminal_id: source.id.clone(),
            bound_store_id: "s1".into(),
            bound_instance_id: "ws-a-1".into(),
        },
    )
    .await
    .expect("owner may bind a terminal");

    let other = kasirmu_security::InMemoryKeyring::new();
    other
        .set_secret(DEVICE_BINDING_KEYRING_NAME, "another-secret")
        .unwrap();
    set_test_binding_keyring(Box::new(other));

    let resolution = resolve_boot_store(&ctx, Some("dev-001".into()))
        .await
        .expect("resolution must not error on a wrong-key binding");
    assert!(
        !resolution.is_bound,
        "a wrong-key signature must not boot bound: {resolution:?}"
    );
    assert_eq!(resolution.store_id, "default");
}

// ── BR-C2: an unreadable keyring is not a forged signature ────────────

/// A keyring whose every operation fails, standing in for a platform credential
/// store that is locked, unavailable or otherwise unreadable.
struct UnreadableKeyring;

impl Keyring for UnreadableKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store locked".into(),
        ))
    }
}

/// A binding whose secret cannot be READ must surface as an error, not as
/// `signature_valid: false`.
///
/// The two are different facts and they prompt opposite actions: `false` says
/// "this binding is forged, re-bind or clear it", while an unreadable keyring
/// says "this machine's credential store is unavailable" — and re-binding is
/// exactly the wrong repair for the second. `verify_binding` already draws the
/// line (`Ok(false)` for every signature it can judge, `Err` only when the
/// store cannot be read); the DTO builder used to erase it with
/// `unwrap_or(false)`.
#[test]
fn binding_dto_surfaces_an_unreadable_keyring_instead_of_a_false_verdict() {
    set_test_binding_keyring(Box::new(UnreadableKeyring));
    let err = build_device_binding_dto(
        "term-1",
        Some(("store-a".to_string(), "ws-a-1".to_string(), "00".repeat(32))),
    )
    .expect_err("an unreadable keyring must be an error, not a false verdict");
    match err {
        BridgeError::Internal(message) => assert!(
            message.contains("keyring"),
            "the error must name the credential store: {message}"
        ),
        other => panic!("expected an Internal error, got {other:?}"),
    }
}

/// The unbound case never consults the keyring, so it must keep answering
/// `false` even when the credential store is unreadable — otherwise a terminal
/// with no binding would report an error where the honest answer is \"nothing is
/// bound\".
#[test]
fn binding_dto_answers_unbound_without_reading_the_keyring() {
    set_test_binding_keyring(Box::new(UnreadableKeyring));
    let dto = build_device_binding_dto("term-1", None).expect("unbound needs no keyring");
    assert!(!dto.bounded);
    assert!(!dto.signature_valid);
    assert_eq!(dto.bound_store_id, None);
}

// ── Slice 5: register/update/delete/profile/override/binding refusals ──

fn slice5_register_args(name: &str, device_id: &str) -> RegisterTerminalArgs {
    RegisterTerminalArgs {
        name: name.into(),
        device_id: device_id.into(),
        terminal_secret: None,
        metadata: None,
    }
}

fn slice5_update_args(id: &str, name: Option<&str>) -> UpdateTerminalArgs {
    UpdateTerminalArgs {
        id: id.into(),
        name: name.map(str::to_owned),
        device_id: None,
        terminal_secret: None,
        is_active: None,
        metadata: None,
    }
}

#[tokio::test]
async fn slice5_read_only_token_refuses_every_terminal_write() {
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();

    // Read controls.
    assert!(list_terminals_scoped(&ctx, &read).await.unwrap().is_empty());
    assert!(
        get_terminal_scoped(&ctx, &read, "term-ghost".into())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        get_terminal_profile_scoped(&ctx, &read, "term-ghost".into())
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        list_terminal_profiles_scoped(&ctx, &read)
            .await
            .unwrap()
            .is_empty()
    );
    // Unknown ping / binding reads refuse; blank ids are Invalid.
    assert!(
        ping_terminal_scoped(&ctx, &read, "term-ghost".into())
            .await
            .is_err()
    );
    assert!(
        get_device_binding_scoped(&ctx, &read, "term-ghost".into())
            .await
            .is_err()
    );
    for blank in [
        get_terminal_scoped(&ctx, &read, " ".into())
            .await
            .map(|_| ()),
        ping_terminal_scoped(&ctx, &read, "".into()).await,
        list_terminal_overrides_scoped(&ctx, &read, " ".into())
            .await
            .map(|_| ()),
        get_terminal_profile_scoped(&ctx, &read, "".into())
            .await
            .map(|_| ()),
        get_device_binding_scoped(&ctx, &read, " ".into())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(blank, Err(BridgeError::Invalid(_))),
            "blank terminal id must be Invalid: {blank:?}"
        );
    }

    for denied in [
        register_terminal_scoped(&ctx, &read, slice5_register_args("POS-5", "dev-s5"))
            .await
            .map(|_| ()),
        update_terminal_scoped(&ctx, &read, slice5_update_args("term-1", Some("X")))
            .await
            .map(|_| ()),
        delete_terminal_scoped(&ctx, &read, "term-1".into()).await,
        set_terminal_override_scoped(&ctx, &read, "term-1".into(), "kds".into(), true).await,
        delete_terminal_override_scoped(&ctx, &read, "term-1".into(), "kds".into()).await,
        set_terminal_profile_scoped(
            &ctx,
            &read,
            SetTerminalProfileArgs {
                terminal_id: "term-1".into(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
        )
        .await,
        delete_terminal_profile_scoped(&ctx, &read, "term-1".into()).await,
        set_device_binding_scoped(
            &ctx,
            &read,
            SetDeviceBindingArgs {
                terminal_id: "term-1".into(),
                bound_store_id: "default".into(),
                bound_instance_id: "ws-1".into(),
            },
        )
        .await,
        clear_device_binding_scoped(&ctx, &read, "term-1".into()).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "terminals:read must not write terminals: {denied:?}"
        );
    }
    assert!(list_terminals_scoped(&ctx, &read).await.unwrap().is_empty());
}

#[tokio::test]
async fn slice5_terminal_writes_refuse_unknown_invalid_and_duplicate() {
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();

    // Blank register fields are Invalid even before the session gate.
    for blank in [
        register_terminal_scoped(&ctx, &register, slice5_register_args(" ", "dev-s5"))
            .await
            .map(|_| ()),
        register_terminal_scoped(&ctx, &register, slice5_register_args("POS-5", ""))
            .await
            .map(|_| ()),
    ] {
        assert!(matches!(blank, Err(BridgeError::Invalid(_))), "{blank:?}");
    }

    // Control register, then duplicate device / second terminal refuse
    // (Free quota and the device_id uniqueness both guard this door) and
    // the count stays at one.
    let created =
        register_terminal_scoped(&ctx, &register, slice5_register_args("POS-5", "dev-s5"))
            .await
            .unwrap();
    assert!(
        register_terminal_scoped(&ctx, &register, slice5_register_args("POS-5b", "dev-s5"))
            .await
            .is_err(),
        "re-registering the same device must refuse"
    );
    assert_eq!(list_terminals_scoped(&ctx, &read).await.unwrap().len(), 1);
    let term_id = created.id;

    // Update: unknown and blank-name refuse, rename control lands.
    assert!(
        update_terminal_scoped(&ctx, &edit, slice5_update_args("term-ghost", Some("X")))
            .await
            .is_err()
    );
    assert!(matches!(
        update_terminal_scoped(&ctx, &edit, slice5_update_args(&term_id, Some("  "))).await,
        Err(BridgeError::Invalid(_))
    ));
    update_terminal_scoped(&ctx, &edit, slice5_update_args(&term_id, Some("POS-Five")))
        .await
        .unwrap();
    assert_eq!(
        get_terminal_scoped(&ctx, &read, term_id.clone())
            .await
            .unwrap()
            .unwrap()
            .name,
        "POS-Five"
    );
    // Ping control on the real terminal.
    ping_terminal_scoped(&ctx, &read, term_id.clone())
        .await
        .unwrap();

    // Overrides: unknown terminal / blank feature refuse; set+delete round
    // trip; deleting a missing override refuses.
    assert!(
        set_terminal_override_scoped(&ctx, &edit, "term-ghost".into(), "kds".into(), true)
            .await
            .is_err()
    );
    assert!(matches!(
        set_terminal_override_scoped(&ctx, &edit, term_id.clone(), " ".into(), true).await,
        Err(BridgeError::Invalid(_))
    ));
    set_terminal_override_scoped(&ctx, &edit, term_id.clone(), "kds".into(), true)
        .await
        .unwrap();
    assert_eq!(
        list_terminal_overrides_scoped(&ctx, &read, term_id.clone())
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        delete_terminal_override_scoped(&ctx, &edit, term_id.clone(), "nope".into())
            .await
            .is_err()
    );
    delete_terminal_override_scoped(&ctx, &edit, term_id.clone(), "kds".into())
        .await
        .unwrap();
    assert!(
        delete_terminal_override_scoped(&ctx, &edit, term_id.clone(), "kds".into())
            .await
            .is_err()
    );

    // Profiles: unknown terminal and unknown profile type refuse; valid
    // set/delete round trip; second delete refuses.
    let profile = |terminal_id: &str, profile_type: &str| SetTerminalProfileArgs {
        terminal_id: terminal_id.into(),
        profile_type: profile_type.into(),
        locked_screen: None,
    };
    assert!(
        set_terminal_profile_scoped(&ctx, &edit, profile("term-ghost", "counter_pos"))
            .await
            .is_err()
    );
    assert!(
        set_terminal_profile_scoped(&ctx, &edit, profile(&term_id, "banana"))
            .await
            .is_err()
    );
    assert!(matches!(
        set_terminal_profile_scoped(&ctx, &edit, profile(&term_id, " ")).await,
        Err(BridgeError::Invalid(_))
    ));
    set_terminal_profile_scoped(&ctx, &edit, profile(&term_id, "counter_pos"))
        .await
        .unwrap();
    assert_eq!(
        get_terminal_profile_scoped(&ctx, &read, term_id.clone())
            .await
            .unwrap()
            .unwrap()
            .profile_type,
        "counter_pos"
    );
    delete_terminal_profile_scoped(&ctx, &edit, term_id.clone())
        .await
        .unwrap();
    assert!(
        delete_terminal_profile_scoped(&ctx, &edit, term_id.clone())
            .await
            .is_err()
    );

    // Binding: unknown terminal, blank fields and an unknown bound store
    // all refuse; clearing an unknown terminal refuses.
    let binding = |terminal_id: &str, store: &str, instance: &str| SetDeviceBindingArgs {
        terminal_id: terminal_id.into(),
        bound_store_id: store.into(),
        bound_instance_id: instance.into(),
    };
    assert!(
        set_device_binding_scoped(&ctx, &edit, binding("term-ghost", "default", "ws-1"))
            .await
            .is_err()
    );
    assert!(matches!(
        set_device_binding_scoped(&ctx, &edit, binding(&term_id, " ", "ws-1")).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        set_device_binding_scoped(&ctx, &edit, binding(&term_id, "default", "")).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(
        set_device_binding_scoped(&ctx, &edit, binding(&term_id, "no-such-store", "ws-1"))
            .await
            .is_err(),
        "binding to a nonexistent store must refuse"
    );
    assert!(
        clear_device_binding_scoped(&ctx, &edit, "term-ghost".into())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn slice5_delete_terminal_refuses_unknown_and_blank() {
    let tb = TestBridge::new();
    let delete = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_DELETE)
        .await;
    let ctx = tb.ctx();

    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-DEL", "dev-del");
        Store::new(&db).create_terminal(&terminal).unwrap();
        terminal
    };

    assert!(matches!(
        delete_terminal_scoped(&ctx, &delete, " ".into()).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(
        delete_terminal_scoped(&ctx, &delete, "term-ghost".into())
            .await
            .is_err()
    );
    // Control: real delete lands once, then refuses.
    delete_terminal_scoped(&ctx, &delete, terminal.id.clone())
        .await
        .unwrap();
    assert!(
        delete_terminal_scoped(&ctx, &delete, terminal.id)
            .await
            .is_err()
    );
}

// ── term15: identity fields, unbound binding, keyring refusals ──────

struct Term15WriteFailKeyring;

impl Keyring for Term15WriteFailKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, kasirmu_security::SecurityError> {
        Ok(None)
    }
    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), kasirmu_security::SecurityError> {
        Err(kasirmu_security::SecurityError::KeyUnavailable(
            "credential store read-only".into(),
        ))
    }
    fn delete_secret(&self, _name: &str) -> Result<bool, kasirmu_security::SecurityError> {
        Ok(false)
    }
}

#[test]
fn term15_sign_binding_refuses_unreadable_and_unwritable_keyring() {
    // A locked credential store is an Internal refusal, never a signature
    // minted under an ephemeral secret the verifier could not reproduce.
    let err = sign_binding(&UnreadableKeyring, "term-1", "store-a", "ws-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("keyring read failed")),
        "{err:?}"
    );
    let err = sign_binding(&Term15WriteFailKeyring, "term-1", "store-a", "ws-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("keyring write failed")),
        "{err:?}"
    );
    // Verify against an unreadable store likewise refuses (not Ok(false)).
    let err = verify_binding(&UnreadableKeyring, "term-1", "store-a", "ws-1", "00").unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
}

#[tokio::test]
async fn term15_register_and_update_carry_every_identity_field() {
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();

    let created = register_terminal_scoped(
        &ctx,
        &register,
        RegisterTerminalArgs {
            name: "POS-15".into(),
            device_id: "dev-15".into(),
            terminal_secret: Some("secret-15".into()),
            metadata: Some("{\"lane\":15}".into()),
        },
    )
    .await
    .unwrap();
    let dto = get_terminal_scoped(&ctx, &read, created.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.device_id, "dev-15");
    assert_eq!(dto.metadata.as_deref(), Some("{\"lane\":15}"));
    assert!(dto.is_active);

    // Blank device_id on update refuses and writes nothing.
    let blank = update_terminal_scoped(
        &ctx,
        &edit,
        UpdateTerminalArgs {
            id: created.id.clone(),
            name: Some("Should Not Land".into()),
            device_id: Some("  ".into()),
            terminal_secret: None,
            is_active: None,
            metadata: None,
        },
    )
    .await;
    assert!(matches!(blank, Err(BridgeError::Invalid(_))), "{blank:?}");
    let dto = get_terminal_scoped(&ctx, &read, created.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-15", "a refused update must not rename");
    assert_eq!(dto.device_id, "dev-15");

    // Full-field update lands: new device identity, deactivated, new meta.
    update_terminal_scoped(
        &ctx,
        &edit,
        UpdateTerminalArgs {
            id: created.id.clone(),
            name: Some("POS-15B".into()),
            device_id: Some("dev-15b".into()),
            terminal_secret: Some("secret-15b".into()),
            is_active: Some(false),
            metadata: Some("{\"lane\":16}".into()),
        },
    )
    .await
    .unwrap();
    let dto = get_terminal_scoped(&ctx, &read, created.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-15B");
    assert_eq!(dto.device_id, "dev-15b");
    assert!(!dto.is_active);
    assert_eq!(dto.metadata.as_deref(), Some("{\"lane\":16}"));
    assert_eq!(list_terminals_scoped(&ctx, &read).await.unwrap().len(), 1);

    // Profile with a locked screen lists and reads back verbatim.
    set_terminal_profile_scoped(
        &ctx,
        &edit,
        SetTerminalProfileArgs {
            terminal_id: created.id.clone(),
            profile_type: "counter_pos".into(),
            locked_screen: Some("pos".into()),
        },
    )
    .await
    .unwrap();
    let profiles = list_terminal_profiles_scoped(&ctx, &read).await.unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].terminal_id, created.id);
    assert_eq!(profiles[0].locked_screen.as_deref(), Some("pos"));

    // Override toggles off in place rather than duplicating the row.
    set_terminal_override_scoped(&ctx, &edit, created.id.clone(), "kds".into(), true)
        .await
        .unwrap();
    set_terminal_override_scoped(&ctx, &edit, created.id.clone(), "kds".into(), false)
        .await
        .unwrap();
    let overrides = list_terminal_overrides_scoped(&ctx, &read, created.id)
        .await
        .unwrap();
    assert_eq!(overrides.len(), 1);
    assert!(!overrides[0].enabled);
}

#[tokio::test]
async fn term15_unbound_terminal_reads_unbound_and_clear_is_a_no_op() {
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let ctx = tb.ctx();
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-UNBOUND", "dev-unbound-15");
        Store::new(&db).create_terminal(&terminal).unwrap();
        terminal
    };

    // No global row exists for this device: the read is unbound, and
    // clearing must succeed without inventing a global row.
    let dto = get_device_binding_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    assert!(!dto.bounded);
    assert_eq!(dto.bound_store_id, None);
    assert_eq!(dto.bound_instance_id, None);
    assert!(!dto.signature_valid);
    clear_device_binding_scoped(&ctx, &edit, terminal.id.clone())
        .await
        .unwrap();
    let dto = get_device_binding_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    assert!(!dto.bounded);
    {
        let global = ctx.lock_global().await;
        assert!(
            Store::new(&global)
                .get_terminal_by_device_id("dev-unbound-15")
                .unwrap()
                .is_none(),
            "clearing an unbound terminal must not mirror it into global"
        );
    }

    // Blank binding identity fields refuse before any write.
    for args in [
        SetDeviceBindingArgs {
            terminal_id: " ".into(),
            bound_store_id: "default".into(),
            bound_instance_id: "ws-1".into(),
        },
        SetDeviceBindingArgs {
            terminal_id: terminal.id.clone(),
            bound_store_id: "default".into(),
            bound_instance_id: " ".into(),
        },
    ] {
        let err = set_device_binding_scoped(&ctx, &edit, args).await;
        assert!(matches!(err, Err(BridgeError::Invalid(_))), "{err:?}");
    }
    let err = clear_device_binding_scoped(&ctx, &edit, "".into()).await;
    assert!(matches!(err, Err(BridgeError::Invalid(_))), "{err:?}");
}

#[test]
fn term15_dto_wire_shapes_use_camel_case() {
    let args: RegisterTerminalArgs = serde_json::from_str(
        r#"{"name":"POS","deviceId":"dev-1","terminalSecret":"s","metadata":"m"}"#,
    )
    .unwrap();
    assert_eq!(args.device_id, "dev-1");
    assert_eq!(args.terminal_secret.as_deref(), Some("s"));
    let dto = DeviceBindingDto {
        bounded: true,
        bound_store_id: Some("store-a".into()),
        bound_instance_id: Some("ws-1".into()),
        signature_valid: true,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["boundStoreId"], "store-a");
    assert_eq!(json["boundInstanceId"], "ws-1");
    assert_eq!(json["signatureValid"], true);
    let profile = TerminalProfileDto::from(TerminalProfile {
        terminal_id: "term-1".into(),
        profile_type: "counter_pos".into(),
        locked_screen: None,
        updated_at: "2026-07-31T00:00:00.000Z".into(),
    });
    assert_eq!(profile.terminal_id, "term-1");
    assert!(profile.locked_screen.is_none());
}

// ── Slice 20a: terminal gate order, ghost kinds, binding failures ──
//
// Slice 5 pinned read-only and unknown/invalid refusals; this slice
// pins which refusal wins when two apply (dead token vs blank id,
// in both directions), the typed Core sub-kind behind each ghost
// refusal, and the binding doors' keyring-failure state. Refusals
// assert variant/sub-kind plus the row that must be untouched.

fn s20a_assert_core_kind<T: std::fmt::Debug>(
    result: Result<T, BridgeError>,
    kind: kasirmu_core::CoreErrorKind,
    what: &str,
) {
    match result {
        Err(BridgeError::Core { sub_kind, .. }) => assert!(
            matches!(sub_kind, k if std::mem::discriminant(&k) == std::mem::discriminant(&kind)),
            "{what}: wrong Core sub-kind {sub_kind:?}, want {kind:?}"
        ),
        other => panic!("{what}: expected Core {kind:?}, got {other:?}"),
    }
}

#[tokio::test]
async fn s20a_terminal_read_doors_dead_token_beats_blank_id() {
    // Read doors resolve the session first: a dead token is
    // InvalidSession even when the id is also blank, so an
    // unauthenticated caller learns nothing about argument shape.
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    for denied in [
        list_terminals_scoped(&ctx, "never-issued")
            .await
            .map(|_| ()),
        get_terminal_scoped(&ctx, "never-issued", "".into())
            .await
            .map(|_| ()),
        ping_terminal_scoped(&ctx, "never-issued", " ".into()).await,
        list_terminal_overrides_scoped(&ctx, "never-issued", "".into())
            .await
            .map(|_| ()),
        list_terminal_profiles_scoped(&ctx, "never-issued")
            .await
            .map(|_| ()),
        get_terminal_profile_scoped(&ctx, "never-issued", " ".into())
            .await
            .map(|_| ()),
        get_device_binding_scoped(&ctx, "never-issued", "".into())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::InvalidSession)),
            "a dead token must answer InvalidSession first: {denied:?}"
        );
    }
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    assert!(
        list_terminals_scoped(&ctx, &read).await.unwrap().is_empty(),
        "the refused reads created nothing"
    );
}

#[tokio::test]
async fn s20a_terminal_write_doors_blank_beats_dead_token() {
    // Write doors validate their arguments first (the H-3 shape):
    // a blank field is Invalid even with a dead token, and no write
    // lands behind the refusal.
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    for denied in [
        register_terminal_scoped(&ctx, "never-issued", slice5_register_args(" ", "dev-1"))
            .await
            .map(|_| ()),
        update_terminal_scoped(&ctx, "never-issued", slice5_update_args("", Some("X")))
            .await
            .map(|_| ()),
        delete_terminal_scoped(&ctx, "never-issued", " ".into()).await,
        set_terminal_override_scoped(&ctx, "never-issued", "term-1".into(), "".into(), true).await,
        delete_terminal_override_scoped(&ctx, "never-issued", " ".into(), "kds".into()).await,
        set_terminal_profile_scoped(
            &ctx,
            "never-issued",
            SetTerminalProfileArgs {
                terminal_id: "term-1".into(),
                profile_type: " ".into(),
                locked_screen: None,
            },
        )
        .await,
        delete_terminal_profile_scoped(&ctx, "never-issued", "".into()).await,
        set_device_binding_scoped(
            &ctx,
            "never-issued",
            SetDeviceBindingArgs {
                terminal_id: "term-1".into(),
                bound_store_id: " ".into(),
                bound_instance_id: "ws-1".into(),
            },
        )
        .await,
        clear_device_binding_scoped(&ctx, "never-issued", " ".into()).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::Invalid(_))),
            "a blank write field must answer Invalid first: {denied:?}"
        );
    }
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    assert!(
        list_terminals_scoped(&ctx, &read).await.unwrap().is_empty(),
        "the refused writes created nothing"
    );
}

#[tokio::test]
async fn s20a_register_terminal_without_subscription_row_is_internal() {
    // Unlike create_session (which defaults an absent row to Free),
    // registering a terminal needs the row to judge quota against:
    // absent is an Internal fault, and no terminal is written.
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute("DELETE FROM tenant_subscription", [])
            .unwrap();
    }
    let err = register_terminal_scoped(&ctx, &register, slice5_register_args("POS-20", "dev-20"))
        .await
        .expect_err("no subscription row must not register a terminal");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");
    assert!(
        list_terminals_scoped(&ctx, &read).await.unwrap().is_empty(),
        "the refused registration wrote no terminal"
    );
}

#[tokio::test]
async fn s20a_register_second_distinct_device_hits_the_free_quota() {
    // Slice 5 re-registered the SAME device (quota and uniqueness
    // both guard that); a second DISTINCT device isolates the quota
    // arm: Free allows one register, and the refusal is the typed
    // SubscriptionLimitExceeded kind with the count still at one.
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();

    register_terminal_scoped(&ctx, &register, slice5_register_args("POS-A", "dev-a20"))
        .await
        .unwrap();
    s20a_assert_core_kind(
        register_terminal_scoped(&ctx, &register, slice5_register_args("POS-B", "dev-b20")).await,
        kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded,
        "second distinct device on Free",
    );
    let terminals = list_terminals_scoped(&ctx, &read).await.unwrap();
    assert_eq!(terminals.len(), 1, "the quota refusal wrote nothing");
    assert_eq!(terminals[0].device_id, "dev-a20");
}

/// The terminal quota tier is judged at STORE ledger time, not the
/// wall clock: a Plus row expired 7 days ago is inside its 14-day
/// grace on the wall clock (2 registers), but the store ledger 40
/// days ahead proves grace lapsed, so the Free cap (1) applies and
/// the second distinct device refuses.
///
/// The Plus stamp rides the seeded `BOOTSTRAP_FREE` sentinel, which
/// only a debug build accepts on a paid row
/// (`seeded_row_reaches_a_paid_tier`); no fixture can mint a
/// verifying paid signature. Release therefore never reaches the
/// quota gate: the signature gate ahead of it refuses the FIRST
/// device, and that precedence is what the release arm pins.
#[tokio::test]
async fn register_judges_terminal_quota_at_store_ledger_time() {
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    {
        let expiry = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE tenant_subscription SET tier_key = 'plus', status = 'active', \
                 expires_at = ?1 WHERE tenant_id = 'default'",
                rusqlite::params![expiry],
            )
            .unwrap();
    }
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let ledger_now = (chrono::Utc::now() + chrono::Duration::days(40)).to_rfc3339();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) \
             VALUES ('s-ledger', 'completed', 1000, 'USD', 1, ?1, ?1)",
            rusqlite::params![ledger_now],
        )
        .unwrap();
    }
    let first = register_terminal_scoped(
        &ctx,
        &register,
        slice5_register_args("POS-A", "dev-ledger-a"),
    )
    .await;
    if !crate::testing::seeded_row_reaches_a_paid_tier() {
        crate::testing::assert_refused_by_the_seeded_row(&tb, first, "plus").await;
        assert_eq!(
            list_terminals_scoped(&ctx, &read).await.unwrap().len(),
            0,
            "the signature refusal wrote nothing"
        );
        return;
    }
    first.unwrap();
    s20a_assert_core_kind(
        register_terminal_scoped(
            &ctx,
            &register,
            slice5_register_args("POS-B", "dev-ledger-b"),
        )
        .await,
        kasirmu_core::CoreErrorKind::SubscriptionLimitExceeded,
        "second distinct device after ledger-proven grace lapse",
    );
    assert_eq!(
        list_terminals_scoped(&ctx, &read).await.unwrap().len(),
        1,
        "the quota refusal wrote nothing"
    );
}

#[tokio::test]
async fn s20a_terminal_ghost_doors_carry_typed_kinds_and_preserve_the_row() {
    // Every ghost door answers its typed kind (NotFound for a
    // missing row, Validation for an override on a missing
    // terminal, Invalid for update's own lookup, None/empty for
    // the pure reads) and the one real terminal is untouched.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let delete = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_DELETE)
        .await;
    let ctx = tb.ctx();
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-REAL", "dev-real20");
        Store::new(&db).create_terminal(&terminal).unwrap();
        terminal
    };
    use kasirmu_core::CoreErrorKind as Kind;

    let err = update_terminal_scoped(&ctx, &edit, slice5_update_args("term-ghost", Some("X")))
        .await
        .expect_err("updating a ghost must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    s20a_assert_core_kind(
        ping_terminal_scoped(&ctx, &read, "term-ghost".into()).await,
        Kind::NotFound,
        "ping ghost",
    );
    s20a_assert_core_kind(
        set_terminal_override_scoped(&ctx, &edit, "term-ghost".into(), "kds".into(), true).await,
        Kind::Validation,
        "override on ghost",
    );
    s20a_assert_core_kind(
        delete_terminal_override_scoped(&ctx, &edit, "term-ghost".into(), "kds".into()).await,
        Kind::NotFound,
        "delete override on ghost",
    );
    s20a_assert_core_kind(
        set_terminal_profile_scoped(
            &ctx,
            &edit,
            SetTerminalProfileArgs {
                terminal_id: "term-ghost".into(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
        )
        .await,
        Kind::NotFound,
        "profile on ghost",
    );
    s20a_assert_core_kind(
        delete_terminal_profile_scoped(&ctx, &edit, "term-ghost".into()).await,
        Kind::NotFound,
        "delete profile on ghost",
    );
    s20a_assert_core_kind(
        delete_terminal_scoped(&ctx, &delete, "term-ghost".into()).await,
        Kind::NotFound,
        "delete ghost",
    );
    s20a_assert_core_kind(
        get_device_binding_scoped(&ctx, &read, "term-ghost".into()).await,
        Kind::NotFound,
        "binding read on ghost",
    );

    assert!(
        get_terminal_scoped(&ctx, &read, "term-ghost".into())
            .await
            .unwrap()
            .is_none(),
        "a ghost read is None, not an error"
    );
    assert!(
        list_terminal_overrides_scoped(&ctx, &read, "term-ghost".into())
            .await
            .unwrap()
            .is_empty(),
        "a ghost has no overrides"
    );
    assert!(
        get_terminal_profile_scoped(&ctx, &read, "term-ghost".into())
            .await
            .unwrap()
            .is_none(),
        "a ghost has no profile"
    );

    let dto = get_terminal_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-REAL", "ghost refusals touched no row");
    assert_eq!(dto.device_id, "dev-real20");
    assert_eq!(list_terminals_scoped(&ctx, &read).await.unwrap().len(), 1);
}

#[tokio::test]
async fn s20a_update_terminal_noop_and_empty_metadata_preserve_identity() {
    // An all-None update is a successful no-op, and an explicitly
    // empty metadata string is a value that lands (Some("")), not
    // a missing field — while name, device and active state carry
    // through both untouched.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let ctx = tb.ctx();
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-KEEP", "dev-keep20").with_metadata("{\"lane\":20}");
        Store::new(&db).create_terminal(&terminal).unwrap();
        terminal
    };

    update_terminal_scoped(
        &ctx,
        &edit,
        UpdateTerminalArgs {
            id: terminal.id.clone(),
            name: None,
            device_id: None,
            terminal_secret: None,
            is_active: None,
            metadata: None,
        },
    )
    .await
    .unwrap();
    let dto = get_terminal_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-KEEP");
    assert_eq!(dto.metadata.as_deref(), Some("{\"lane\":20}"));

    update_terminal_scoped(
        &ctx,
        &edit,
        UpdateTerminalArgs {
            id: terminal.id.clone(),
            name: None,
            device_id: None,
            terminal_secret: Some(String::default()),
            is_active: None,
            metadata: Some(String::default()),
        },
    )
    .await
    .unwrap();
    let dto = get_terminal_scoped(&ctx, &read, terminal.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-KEEP", "identity survives a metadata edit");
    assert_eq!(dto.device_id, "dev-keep20");
    assert!(dto.is_active);
    assert_eq!(
        dto.metadata.as_deref(),
        Some(""),
        "an explicitly empty metadata lands as a value"
    );
}

#[tokio::test]
async fn s20a_device_binding_scoped_unbound_invalid_and_unreadable() {
    // Through the scoped door: a global row with no binding reads
    // unbound; a binding whose signature is not even hex reads
    // bounded with signature_valid false (a verdict, not an error);
    // and an unreadable keyring over that same binding is Internal,
    // never a false verdict.
    let (tb, source) = bindable_device();
    let ctx = tb.ctx();
    let global_id = {
        let global = ctx.lock_global().await;
        let store = Store::new(&global);
        let row = Terminal::new("POS-GLOBAL", "dev-001");
        store.create_terminal(&row).unwrap();
        row.id
    };

    let dto = get_device_binding_scoped(&ctx, "tok", source.id.clone())
        .await
        .unwrap();
    assert!(!dto.bounded, "a global row without a binding is unbound");
    assert_eq!(dto.bound_store_id, None);

    {
        let global = ctx.lock_global().await;
        Store::new(&global)
            .update_terminal_binding(&global_id, "s1", "ws-a-1", "not-hex!")
            .unwrap();
    }
    set_test_binding_keyring(Box::new(seeded_keyring()));
    let dto = get_device_binding_scoped(&ctx, "tok", source.id.clone())
        .await
        .unwrap();
    assert!(dto.bounded);
    assert_eq!(dto.bound_store_id.as_deref(), Some("s1"));
    assert_eq!(dto.bound_instance_id.as_deref(), Some("ws-a-1"));
    assert!(
        !dto.signature_valid,
        "a non-hex signature is a false verdict, not an error"
    );

    set_test_binding_keyring(Box::new(UnreadableKeyring));
    let err = get_device_binding_scoped(&ctx, "tok", source.id)
        .await
        .expect_err("an unreadable keyring must not become a verdict");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");
}

#[tokio::test]
async fn s20a_set_device_binding_keyring_failure_writes_no_binding() {
    // Signing fails before the binding write: the refusal is
    // Internal and the global row carries no binding afterwards,
    // so boot cannot honour a binding that was never signed. The
    // same call with a readable keyring then lands.
    let (tb, source) = bindable_device();
    let ctx = tb.ctx();
    let args = |terminal_id: String| SetDeviceBindingArgs {
        terminal_id,
        bound_store_id: "s1".into(),
        bound_instance_id: "ws-a-1".into(),
    };

    set_test_binding_keyring(Box::new(UnreadableKeyring));
    let err = set_device_binding_scoped(&ctx, "tok", args(source.id.clone()))
        .await
        .expect_err("an unreadable keyring must not sign a binding");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");
    {
        let global = ctx.lock_global().await;
        let store = Store::new(&global);
        if let Some(row) = store.get_terminal_by_device_id("dev-001").unwrap() {
            assert!(
                store.get_terminal_binding(&row.id).unwrap().is_none(),
                "no binding may exist after a signing failure"
            );
        }
    }

    set_test_binding_keyring(Box::new(seeded_keyring()));
    set_device_binding_scoped(&ctx, "tok", args(source.id))
        .await
        .unwrap();
    let global = ctx.lock_global().await;
    let store = Store::new(&global);
    let row = store
        .get_terminal_by_device_id("dev-001")
        .unwrap()
        .expect("the global row exists after a successful bind");
    assert!(
        store.get_terminal_binding(&row.id).unwrap().is_some(),
        "the control bind lands once the keyring reads"
    );
}

#[test]
fn s20a_verify_binding_signature_spellings() {
    // Hex case is not part of the signature: the upper-case spelling
    // of a genuine signature verifies. Odd-length, truncated and
    // extended spellings are refusals (Ok(false)), never errors and
    // never accepts.
    let keyring = seeded_keyring();
    let signature = sign_binding(&keyring, "term-1", "store-a", "ws-a-1").unwrap();
    assert!(
        verify_binding(
            &keyring,
            "term-1",
            "store-a",
            "ws-a-1",
            &signature.to_uppercase()
        )
        .unwrap(),
        "hex case must not change the verdict"
    );
    for forged in [
        "abc".to_string(),
        signature[..signature.len() / 2].to_string(),
        format!("{signature}00"),
        "zz".repeat(32),
    ] {
        assert!(
            !verify_binding(&keyring, "term-1", "store-a", "ws-a-1", &forged).unwrap(),
            "spelling {forged:?} must not verify"
        );
    }
}

#[test]
fn s20a_run_list_terminals_enriches_codes_and_propagates_db_failure() {
    // The list read enriches each DTO with its Base62 code (distinct
    // per terminal), and a broken terminals table is a Core fault,
    // never an empty list that would hide every register.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store
        .create_terminal(&Terminal::new("Front", "host-20a"))
        .unwrap();
    store
        .create_terminal(&Terminal::new("Back", "host-20b"))
        .unwrap();
    let terminals = run_list_terminals(&conn).unwrap();
    assert_eq!(terminals.len(), 2);
    let codes: Vec<&str> = terminals
        .iter()
        .map(|t| t.code.as_deref().expect("every listed terminal has a code"))
        .collect();
    assert_ne!(codes[0], codes[1], "codes are per-terminal: {codes:?}");
    assert!(codes.iter().all(|c| !c.is_empty()));

    let conn = fresh_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE terminals;")
        .unwrap();
    s20a_assert_core_kind(
        run_list_terminals(&conn),
        kasirmu_core::CoreErrorKind::Db,
        "list over a broken terminals table",
    );
}

// ── s21d: store-open / lock / broken-table arms for every door ────────

/// Every scoped terminal door, driven with valid arguments and the
/// token each door's permission needs. Shared by the fault-posture
/// matrices below so a door added later joins all of them at once.
async fn s21d_all_terminal_doors(
    tb: &TestBridge,
    read: &str,
    register: &str,
    edit: &str,
    delete: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = tb.ctx();
    vec![
        ("list", list_terminals_scoped(&ctx, read).await.map(|_| ())),
        (
            "get",
            get_terminal_scoped(&ctx, read, "term-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "ping",
            ping_terminal_scoped(&ctx, read, "term-1".into()).await,
        ),
        (
            "list_overrides",
            list_terminal_overrides_scoped(&ctx, read, "term-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "list_profiles",
            list_terminal_profiles_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "get_profile",
            get_terminal_profile_scoped(&ctx, read, "term-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "get_binding",
            get_device_binding_scoped(&ctx, read, "term-1".into())
                .await
                .map(|_| ()),
        ),
        (
            "register",
            register_terminal_scoped(&ctx, register, slice5_register_args("POS-21", "dev-21"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_terminal_scoped(&ctx, edit, slice5_update_args("term-1", Some("POS-21")))
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_terminal_scoped(&ctx, delete, "term-1".into()).await,
        ),
        (
            "set_override",
            set_terminal_override_scoped(&ctx, edit, "term-1".into(), "kds".into(), true).await,
        ),
        (
            "delete_override",
            delete_terminal_override_scoped(&ctx, edit, "term-1".into(), "kds".into()).await,
        ),
        (
            "set_profile",
            set_terminal_profile_scoped(
                &ctx,
                edit,
                SetTerminalProfileArgs {
                    terminal_id: "term-1".into(),
                    profile_type: "counter_pos".into(),
                    locked_screen: None,
                },
            )
            .await,
        ),
        (
            "delete_profile",
            delete_terminal_profile_scoped(&ctx, edit, "term-1".into()).await,
        ),
        (
            "set_binding",
            set_device_binding_scoped(
                &ctx,
                edit,
                SetDeviceBindingArgs {
                    terminal_id: "term-1".into(),
                    bound_store_id: "default".into(),
                    bound_instance_id: "ws-1".into(),
                },
            )
            .await,
        ),
        (
            "clear_binding",
            clear_device_binding_scoped(&ctx, edit, "term-1".into()).await,
        ),
    ]
}

#[tokio::test]
async fn s21d_unsafe_store_id_is_internal_for_every_terminal_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at every door that opens the store — never a file
    // created outside it, never misreported as a denial.
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "../s21d-escape");
    for (door, result) in s21d_all_terminal_doors(&tb, "tok", "tok", "tok", "tok").await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s21d_poisoned_store_lock_is_internal_for_every_terminal_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission or session refusal, on every door.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let delete = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_DELETE)
        .await;
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());

    for (door, result) in s21d_all_terminal_doors(&tb, &read, &register, &edit, &delete).await {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s21d_broken_terminals_table_is_core_for_terminal_doors() {
    // With the terminals table gone, every door that reads or writes
    // it surfaces the Core Db fault instead of an empty list or a
    // phantom success; the profile/override reads that never touch
    // the table still answer honestly.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let delete = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_DELETE)
        .await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE terminals;")
            .unwrap();
    }
    for (door, result) in s21d_all_terminal_doors(&tb, &read, &register, &edit, &delete).await {
        match door {
            "list_overrides" | "list_profiles" | "get_profile" => {
                assert!(result.is_ok(), "{door} does not read terminals: {result:?}");
            }
            "delete_override" | "delete_profile" => {
                s20a_assert_core_kind(result, kasirmu_core::CoreErrorKind::NotFound, door);
            }
            _ => {
                s20a_assert_core_kind(result, kasirmu_core::CoreErrorKind::Db, door);
            }
        }
    }
}

#[tokio::test]
async fn s21d_broken_override_and_profile_tables_are_core() {
    // The satellite tables failing is likewise a Core Db fault on
    // their doors, with the terminal itself untouched.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let ctx = tb.ctx();
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-SAT", "dev-sat21");
        Store::new(&db).create_terminal(&terminal).unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE terminal_feature_overrides;
             DROP TABLE terminal_profiles;",
        )
        .unwrap();
        terminal
    };
    use kasirmu_core::CoreErrorKind as Kind;
    s20a_assert_core_kind(
        list_terminal_overrides_scoped(&ctx, &read, terminal.id.clone()).await,
        Kind::Db,
        "list overrides over a broken table",
    );
    s20a_assert_core_kind(
        set_terminal_override_scoped(&ctx, &edit, terminal.id.clone(), "kds".into(), true).await,
        Kind::Db,
        "set override over a broken table",
    );
    s20a_assert_core_kind(
        delete_terminal_override_scoped(&ctx, &edit, terminal.id.clone(), "kds".into()).await,
        Kind::Db,
        "delete override over a broken table",
    );
    s20a_assert_core_kind(
        list_terminal_profiles_scoped(&ctx, &read).await,
        Kind::Db,
        "list profiles over a broken table",
    );
    s20a_assert_core_kind(
        get_terminal_profile_scoped(&ctx, &read, terminal.id.clone()).await,
        Kind::Db,
        "get profile over a broken table",
    );
    s20a_assert_core_kind(
        set_terminal_profile_scoped(
            &ctx,
            &edit,
            SetTerminalProfileArgs {
                terminal_id: terminal.id.clone(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
        )
        .await,
        Kind::Db,
        "set profile over a broken table",
    );
    s20a_assert_core_kind(
        delete_terminal_profile_scoped(&ctx, &edit, terminal.id.clone()).await,
        Kind::Db,
        "delete profile over a broken table",
    );
    let dto = get_terminal_scoped(&ctx, &read, terminal.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-SAT", "the terminal row itself is untouched");
}

#[test]
fn s21d_terminal_code_enrichment_failure_is_core_not_codeless() {
    // The Base62 code enrichment failing must surface, not silently
    // list terminals without codes the receipt flow keys on.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let terminal = Terminal::new("Front", "host-21d");
    store.create_terminal(&terminal).unwrap();
    conn.execute_batch("ALTER TABLE terminals RENAME COLUMN index_id TO index_id_gone;")
        .unwrap();
    s20a_assert_core_kind(
        to_terminal_dto(&store, terminal).map_err(BridgeError::from),
        kasirmu_core::CoreErrorKind::Db,
        "dto enrichment over a broken code column",
    );
    s20a_assert_core_kind(
        run_list_terminals(&conn),
        kasirmu_core::CoreErrorKind::Db,
        "list enrichment over a broken code column",
    );
}

#[tokio::test]
async fn s21d_register_subscription_faults_refuse_before_any_write() {
    // The three subscription arms inside register: a rolled-back
    // clock, an unreadable subscription table and a tampered
    // signature each refuse with their typed kind and write nothing.
    use kasirmu_core::CoreErrorKind as Kind;

    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
                 VALUES ('sale-future', 'completed', 1000, 'USD', 1,
                         '2099-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
                [],
            )
            .unwrap();
    }
    s20a_assert_core_kind(
        register_terminal_scoped(
            &ctx,
            &register,
            slice5_register_args("POS-CLOCK", "dev-clock"),
        )
        .await,
        Kind::SystemClockTampered,
        "register under a rolled-back clock",
    );
    assert!(list_terminals_scoped(&ctx, &read).await.unwrap().is_empty());

    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch("DROP TABLE tenant_subscription;")
            .unwrap();
    }
    s20a_assert_core_kind(
        register_terminal_scoped(
            &ctx,
            &register,
            slice5_register_args("POS-NOSUB", "dev-nosub"),
        )
        .await,
        Kind::Db,
        "register over an unreadable subscription table",
    );

    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE tenant_subscription SET signature = 'TAMPERED' WHERE tenant_id = 'default'",
                [],
            )
            .unwrap();
    }
    let err = register_terminal_scoped(
        &ctx,
        &register,
        slice5_register_args("POS-TAMP", "dev-tamp"),
    )
    .await
    .expect_err("a tampered subscription signature must not register");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "tampered signature must answer its Core kind: {err:?}"
    );
    assert!(list_terminals_scoped(&ctx, &read).await.unwrap().is_empty());
}

#[tokio::test]
async fn s21d_read_doors_deny_write_only_and_write_doors_deny_dead_token() {
    // Complements of the s20a ordering pins: an edit-only token is
    // denied every read door, and every write door with valid
    // arguments but a dead token answers InvalidSession.
    let tb = TestBridge::new();
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let ctx = tb.ctx();
    for denied in [
        list_terminals_scoped(&ctx, &edit).await.map(|_| ()),
        get_terminal_scoped(&ctx, &edit, "term-1".into())
            .await
            .map(|_| ()),
        ping_terminal_scoped(&ctx, &edit, "term-1".into()).await,
        list_terminal_overrides_scoped(&ctx, &edit, "term-1".into())
            .await
            .map(|_| ()),
        list_terminal_profiles_scoped(&ctx, &edit).await.map(|_| ()),
        get_terminal_profile_scoped(&ctx, &edit, "term-1".into())
            .await
            .map(|_| ()),
        get_device_binding_scoped(&ctx, &edit, "term-1".into())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "terminals:edit must not read terminals: {denied:?}"
        );
    }

    for denied in [
        register_terminal_scoped(
            &ctx,
            "never-issued",
            slice5_register_args("POS-21", "dev-21"),
        )
        .await
        .map(|_| ()),
        update_terminal_scoped(
            &ctx,
            "never-issued",
            slice5_update_args("term-1", Some("X")),
        )
        .await
        .map(|_| ()),
        delete_terminal_scoped(&ctx, "never-issued", "term-1".into()).await,
        set_terminal_override_scoped(&ctx, "never-issued", "term-1".into(), "kds".into(), true)
            .await,
        delete_terminal_override_scoped(&ctx, "never-issued", "term-1".into(), "kds".into()).await,
        set_terminal_profile_scoped(
            &ctx,
            "never-issued",
            SetTerminalProfileArgs {
                terminal_id: "term-1".into(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
        )
        .await,
        delete_terminal_profile_scoped(&ctx, "never-issued", "term-1".into()).await,
        set_device_binding_scoped(
            &ctx,
            "never-issued",
            SetDeviceBindingArgs {
                terminal_id: "term-1".into(),
                bound_store_id: "default".into(),
                bound_instance_id: "ws-1".into(),
            },
        )
        .await,
        clear_device_binding_scoped(&ctx, "never-issued", "term-1".into()).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::InvalidSession)),
            "a dead token with valid arguments must answer InvalidSession: {denied:?}"
        );
    }
}

#[tokio::test]
async fn s21d_blank_first_fields_are_invalid_before_the_session_gate() {
    // The s20a blank matrix drove the second field of two-field
    // doors; the first field refuses the same way, before the
    // session is even resolved.
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    for denied in [
        set_terminal_override_scoped(&ctx, "never-issued", " ".into(), "kds".into(), true).await,
        set_terminal_override_scoped(&ctx, "never-issued", " term-1".into(), "kds".into(), true)
            .await,
        delete_terminal_override_scoped(
            &ctx,
            "never-issued",
            "term-1".into(),
            "kds routing".into(),
        )
        .await,
        delete_terminal_override_scoped(&ctx, "never-issued", "term-1".into(), "".into()).await,
        set_terminal_profile_scoped(
            &ctx,
            "never-issued",
            SetTerminalProfileArgs {
                terminal_id: "".into(),
                profile_type: "counter_pos".into(),
                locked_screen: None,
            },
        )
        .await,
        set_device_binding_scoped(
            &ctx,
            "never-issued",
            SetDeviceBindingArgs {
                terminal_id: " ".into(),
                bound_store_id: "default".into(),
                bound_instance_id: "ws-1".into(),
            },
        )
        .await,
        set_device_binding_scoped(
            &ctx,
            "never-issued",
            SetDeviceBindingArgs {
                terminal_id: "term-1".into(),
                bound_store_id: "default".into(),
                bound_instance_id: " ".into(),
            },
        )
        .await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::Invalid(_))),
            "a blank first field must answer Invalid first: {denied:?}"
        );
    }
}

#[tokio::test]
async fn s21d_create_and_update_write_faults_preserve_state() {
    // A store write fault at create leaves no terminal; the same
    // fault at update leaves the row exactly as it was. Both answer
    // the Core Db kind, and both doors work once the fault clears.
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s21d_block_terminal_insert
             BEFORE INSERT ON terminals
             BEGIN SELECT RAISE(ABORT, 's21d insert fault'); END;",
        )
        .unwrap();
    }
    s20a_assert_core_kind(
        register_terminal_scoped(
            &ctx,
            &register,
            slice5_register_args("POS-FAULT", "dev-fault"),
        )
        .await,
        kasirmu_core::CoreErrorKind::Db,
        "register over a failing insert",
    );
    assert!(list_terminals_scoped(&ctx, &read).await.unwrap().is_empty());

    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TRIGGER s21d_block_terminal_insert;")
            .unwrap();
    }
    let created = register_terminal_scoped(
        &ctx,
        &register,
        slice5_register_args("POS-FAULT", "dev-fault"),
    )
    .await
    .expect("register lands once the fault clears");
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s21d_block_terminal_update
             BEFORE UPDATE ON terminals
             BEGIN SELECT RAISE(ABORT, 's21d update fault'); END;",
        )
        .unwrap();
    }
    s20a_assert_core_kind(
        update_terminal_scoped(
            &ctx,
            &edit,
            slice5_update_args(&created.id, Some("POS-NEW")),
        )
        .await,
        kasirmu_core::CoreErrorKind::Db,
        "update over a failing write",
    );
    let dto = get_terminal_scoped(&ctx, &read, created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(dto.name, "POS-FAULT", "the failed update changed nothing");
}

#[tokio::test]
async fn s21d_binding_write_fault_leaves_no_binding() {
    // Signing succeeds but the binding write faults: the refusal is
    // the Core Db kind and the global row carries no binding boot
    // could half-honour; the same bind lands once the fault clears.
    let (tb, source) = bindable_device();
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch(
                "CREATE TRIGGER s21d_block_binding_update
                 BEFORE UPDATE ON terminals
                 WHEN NEW.binding_signature IS NOT NULL
                 BEGIN SELECT RAISE(ABORT, 's21d binding fault'); END;",
            )
            .unwrap();
    }
    set_test_binding_keyring(Box::new(seeded_keyring()));
    s20a_assert_core_kind(
        set_device_binding_scoped(
            &ctx,
            "tok",
            SetDeviceBindingArgs {
                terminal_id: source.id.clone(),
                bound_store_id: "s1".into(),
                bound_instance_id: "ws-a-1".into(),
            },
        )
        .await,
        kasirmu_core::CoreErrorKind::Db,
        "bind over a failing binding write",
    );
    {
        let global = ctx.lock_global().await;
        let store = Store::new(&global);
        let row = store
            .get_terminal_by_device_id("dev-001")
            .unwrap()
            .expect("the mirrored global row exists");
        assert!(
            store.get_terminal_binding(&row.id).unwrap().is_none(),
            "no binding may survive the failed write"
        );
        global
            .execute_batch("DROP TRIGGER s21d_block_binding_update;")
            .unwrap();
    }
    set_test_binding_keyring(Box::new(seeded_keyring()));
    set_device_binding_scoped(
        &ctx,
        "tok",
        SetDeviceBindingArgs {
            terminal_id: source.id,
            bound_store_id: "s1".into(),
            bound_instance_id: "ws-a-1".into(),
        },
    )
    .await
    .expect("the bind lands once the fault clears");
}

#[test]
fn s21d_vanishing_global_row_is_not_found_not_a_panic() {
    // If the mirrored global row vanishes between the ensure and the
    // read-back, resolution answers the typed NotFound for the
    // source id instead of unwrapping a missing row.
    let conn = fresh_conn();
    conn.execute(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
         VALUES ('s1', 'Store 1', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "CREATE TRIGGER s21d_vanish_terminal
         AFTER INSERT ON terminals
         BEGIN DELETE FROM terminals WHERE id = NEW.id; END;",
    )
    .unwrap();
    let source = Terminal::new("POS-VANISH", "dev-vanish");
    s20a_assert_core_kind(
        resolve_global_terminal(&conn, &source, "s1"),
        kasirmu_core::CoreErrorKind::NotFound,
        "global row vanishing under resolution",
    );
}

#[test]
fn s21d_binding_keyring_default_posture_never_panics() {
    // Without a test override the binding commands reach the OS
    // keyring: a handle on hosts with one, an Internal refusal
    // naming the keyring on hosts without — never a panic and never
    // a silent in-memory substitute.
    match binding_keyring() {
        Ok(_keyring) => {}
        Err(BridgeError::Internal(msg)) => {
            assert!(msg.contains("keyring unavailable"), "{msg}");
        }
        Err(other) => panic!("unexpected binding keyring refusal: {other:?}"),
    }
}

#[tokio::test]
async fn s21d_profile_lock_override_disable_and_ping_round_trip() {
    // The populated read arms: a locked-screen profile lists and
    // reads back with its lock, a disabled override stays disabled,
    // ping stamps last-seen, and a blank device-id update refuses
    // without touching the row.
    let tb = TestBridge::new();
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let ctx = tb.ctx();
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let terminal = Terminal::new("POS-ROUND", "dev-round21");
        Store::new(&db).create_terminal(&terminal).unwrap();
        terminal
    };

    set_terminal_profile_scoped(
        &ctx,
        &edit,
        SetTerminalProfileArgs {
            terminal_id: terminal.id.clone(),
            profile_type: "counter_pos".into(),
            locked_screen: Some("kds".into()),
        },
    )
    .await
    .unwrap();
    let profiles = list_terminal_profiles_scoped(&ctx, &read).await.unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].terminal_id, terminal.id);
    assert_eq!(profiles[0].locked_screen.as_deref(), Some("kds"));
    let profile = get_terminal_profile_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(profile.profile_type, "counter_pos");
    assert_eq!(profile.locked_screen.as_deref(), Some("kds"));

    set_terminal_override_scoped(&ctx, &edit, terminal.id.clone(), "kds".into(), false)
        .await
        .unwrap();
    let overrides = list_terminal_overrides_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].feature, "kds");
    assert!(!overrides[0].enabled, "a disabled override stays disabled");

    ping_terminal_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    let dto = get_terminal_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap()
        .unwrap();
    assert!(dto.last_seen_at.is_some(), "ping stamps last-seen");

    let err = update_terminal_scoped(
        &ctx,
        &edit,
        UpdateTerminalArgs {
            id: terminal.id.clone(),
            name: None,
            device_id: Some("  ".into()),
            terminal_secret: None,
            is_active: None,
            metadata: None,
        },
    )
    .await
    .expect_err("a blank device id update must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    let dto = get_terminal_scoped(&ctx, &read, terminal.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        dto.device_id, "dev-round21",
        "the refused update kept the device"
    );
}

// ── Slice 34b: binding HMAC invariant + unavailable keyring ────────

#[test]
fn s34b_binding_keyring_from_maps_unavailable_and_passes_built_through() {
    // A credential store that cannot be opened at all is an Internal
    // fault naming the keyring — on hosts WITH a keyring this arm is
    // otherwise unreachable, and a silent in-memory substitute would
    // mint signatures no later boot could verify.
    match binding_keyring_from(Err(kasirmu_security::SecurityError::KeyUnavailable(
        "no secret service".into(),
    ))) {
        Err(BridgeError::Internal(message)) => {
            assert_eq!(
                message,
                "keyring unavailable: key unavailable: no secret service"
            );
        }
        Err(other) => panic!("expected the unavailable Internal, got {other:?}"),
        Ok(_) => panic!("an unavailable keyring must not build"),
    }

    // A built keyring passes through untouched and really signs.
    let keyring = binding_keyring_from(Ok(
        Box::new(seeded_keyring()) as Box<dyn kasirmu_security::Keyring>
    ))
    .expect("a built keyring passes through");
    let signature = sign_binding(keyring.as_ref(), "term-1", "store-a", "ws-1").unwrap();
    assert!(verify_binding(keyring.as_ref(), "term-1", "store-a", "ws-1", &signature).unwrap());
}

#[test]
fn s34b_binding_hmac_accepts_any_nonblank_secret_length_and_refuses_blank() {
    // HMAC keys have no length limits among configured secrets: a
    // one-byte secret and a secret far past the block size both sign
    // and verify, and a signature minted under one never verifies
    // under the other. This pins the invariant the signer/verifier
    // now state instead of mapping an impossible init error.
    //
    // Blank is the one exception, by contract: the keyring refuses
    // empty/whitespace-only values because blank is unconfigured --
    // signing under it would run on empty, publicly-known key
    // material. The refusal must store nothing, so no blank entry
    // can later be read back as a configured binding secret.
    for blank in ["", "   ", "\t\n"] {
        let keyring = kasirmu_security::InMemoryKeyring::new();
        let err = keyring
            .set_secret(DEVICE_BINDING_KEYRING_NAME, blank)
            .expect_err("a blank binding secret must refuse");
        match err {
            kasirmu_security::SecurityError::KeyUnavailable(message) => {
                assert!(
                    message.contains("refusing to store a blank secret"),
                    "the refusal must name the blank-secret contract: {message}"
                );
                assert!(
                    message.contains(DEVICE_BINDING_KEYRING_NAME),
                    "the refusal must name the binding entry: {message}"
                );
            }
            other => panic!("expected the blank-secret KeyUnavailable, got {other:?}"),
        }
        assert_eq!(
            keyring.get_secret(DEVICE_BINDING_KEYRING_NAME).unwrap(),
            None,
            "a refused blank write must store nothing"
        );
    }

    let mut signatures = Vec::new();
    for secret in ["k".to_string(), "k".repeat(8192)] {
        let keyring = kasirmu_security::InMemoryKeyring::new();
        keyring
            .set_secret(DEVICE_BINDING_KEYRING_NAME, &secret)
            .unwrap();
        let signature = sign_binding(&keyring, "term-1", "store-a", "ws-1").unwrap();
        assert!(
            verify_binding(&keyring, "term-1", "store-a", "ws-1", &signature).unwrap(),
            "a {}-byte secret must verify its own signature",
            secret.len()
        );
        signatures.push((keyring, signature));
    }
    let (short_keyring, short_signature) = &signatures[0];
    let (long_keyring, long_signature) = &signatures[1];
    assert_ne!(short_signature, long_signature);
    assert!(!verify_binding(long_keyring, "term-1", "store-a", "ws-1", short_signature).unwrap());
    assert!(!verify_binding(short_keyring, "term-1", "store-a", "ws-1", long_signature).unwrap());
}

#[tokio::test]
async fn register_terminal_refuses_padded_or_control_fields() {
    // The register door keeps its H-3 shape: malformed fields answer
    // Invalid before the session gate (blank already did), and a padded
    // or control device_id/name never reaches the store, where it would
    // persist as a phantom beside the exact identity.
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    for (name, device) in [
        ("POS-9", " dev-9 "),
        ("POS-9", "dev\u{7}9"),
        (" POS-9 ", "dev-9"),
        ("POS\u{7}9", "dev-9"),
    ] {
        let denied =
            register_terminal_scoped(&ctx, &register, slice5_register_args(name, device)).await;
        assert!(
            matches!(denied, Err(BridgeError::Invalid(_))),
            "{name:?}/{device:?} must refuse Invalid: {denied:?}"
        );
    }
    // Precedence preserved: the same refusal beats a dead token.
    let denied = register_terminal_scoped(
        &ctx,
        "never-issued",
        slice5_register_args("POS-9", " dev-9 "),
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::Invalid(_))),
        "padded register field must answer Invalid first: {denied:?}"
    );
    assert!(
        list_terminals_scoped(&ctx, &read).await.unwrap().is_empty(),
        "the refused registrations created nothing"
    );
    // Control: the exact spelling registers.
    register_terminal_scoped(&ctx, &register, slice5_register_args("POS-9", "dev-9"))
        .await
        .unwrap();
    assert_eq!(list_terminals_scoped(&ctx, &read).await.unwrap().len(), 1);
}

#[tokio::test]
async fn terminal_write_doors_refuse_a_trashed_but_active_account() {
    // The terminal write gates check is_active only (authorize_with via
    // get_user, which never selects deleted_at), and resolve_session's
    // account revalidation is windowed and SKIPS a token's first
    // resolve. A trashed-but-active holder of terminals:register /
    // :edit / :delete whose session was minted before the trash could
    // therefore register, rename, rebind and delete terminals on first
    // use. Every terminal door must refuse directly (ping mutates
    // last-seen, so reads take the same live gate, pinned via list).
    let tb = TestBridge::new();
    let register = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_REGISTER)
        .await;
    let edit = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_EDIT)
        .await;
    let delete = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_DELETE)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::TERMINALS_READ)
        .await;
    let ctx = tb.ctx();
    // Binding targets must exist for the set-binding attempt to be a
    // real write pre-fix, not an FK refusal masking the gate.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
                 VALUES ('store-pin', 'Pin Store', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
                [],
            )
            .unwrap();
        Store::new(&global)
            .create_workspace_instance("ws-1", "store-pos", "store-pin", "POS", "", None)
            .unwrap();
        // Trash the holders BEFORE any of their tokens is resolved:
        // first resolve skips revalidation by design.
        let trashed = global
            .execute(
                "UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z'
                 WHERE id LIKE 'user-pin-terminals:%'",
                [],
            )
            .unwrap();
        assert_eq!(trashed, 4, "all four holders trashed, still active");
    }

    // Register first, while the store is empty: the Free quota (one
    // terminal) would otherwise refuse it for the wrong reason.
    let mut results = vec![(
        "register",
        register_terminal_scoped(&ctx, &register, slice5_register_args("POS-NEW", "dev-new"))
            .await
            .map(|_| ()),
    )];

    // Seed the row the remaining doors would mutate, with an override
    // and a profile for the delete doors to destroy pre-fix.
    let terminal = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at)
             VALUES ('store-pin', 'Pin Store', '', '', 'USD', 'UTC', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        let store = Store::new(&db);
        let terminal = Terminal::new("POS-LIVE", "dev-live");
        store.create_terminal(&terminal).unwrap();
        store
            .set_terminal_override(&terminal.id, "kds", true)
            .unwrap();
        store
            .set_terminal_profile(&terminal.id, "counter_pos", None)
            .unwrap();
        terminal
    };
    set_test_binding_keyring(Box::new(seeded_keyring()));
    results.extend([
        (
            "update",
            update_terminal_scoped(
                &ctx,
                &edit,
                slice5_update_args(&terminal.id, Some("POS-TRASHED")),
            )
            .await
            .map(|_| ()),
        ),
        (
            "set_override",
            set_terminal_override_scoped(&ctx, &edit, terminal.id.clone(), "kds".into(), false)
                .await,
        ),
        (
            "delete_override",
            delete_terminal_override_scoped(&ctx, &edit, terminal.id.clone(), "kds".into()).await,
        ),
        (
            "set_profile",
            set_terminal_profile_scoped(
                &ctx,
                &edit,
                SetTerminalProfileArgs {
                    terminal_id: terminal.id.clone(),
                    profile_type: "kds_kiosk".into(),
                    locked_screen: None,
                },
            )
            .await,
        ),
        (
            "delete_profile",
            delete_terminal_profile_scoped(&ctx, &edit, terminal.id.clone()).await,
        ),
        (
            "set_binding",
            set_device_binding_scoped(
                &ctx,
                &edit,
                SetDeviceBindingArgs {
                    terminal_id: terminal.id.clone(),
                    bound_store_id: "store-pin".into(),
                    bound_instance_id: "ws-1".into(),
                },
            )
            .await,
        ),
        (
            "clear_binding",
            clear_device_binding_scoped(&ctx, &edit, terminal.id.clone()).await,
        ),
        // Delete last: pre-fix it removes the row the doors above need.
        (
            "delete",
            delete_terminal_scoped(&ctx, &delete, terminal.id.clone()).await,
        ),
        ("list", list_terminals_scoped(&ctx, &read).await.map(|_| ())),
    ]);
    assert!(
        results
            .iter()
            .all(|(_, r)| matches!(r, Err(BridgeError::PermissionDenied(_)))),
        "every terminal door must refuse a trashed-but-active account: {results:?}"
    );

    // Nothing landed: one terminal, original name/override/profile, no
    // binding for boot to honour. Untrash only the reader to inspect.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL
                 WHERE id = 'user-pin-terminals:read'",
                [],
            )
            .unwrap();
    }
    let listed = list_terminals_scoped(&ctx, &read).await.unwrap();
    assert_eq!(listed.len(), 1, "the refused register created nothing");
    assert_eq!(listed[0].name, "POS-LIVE");
    let overrides = list_terminal_overrides_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    assert_eq!(overrides.len(), 1);
    assert!(
        overrides[0].enabled,
        "the refused override flip kept kds on"
    );
    let profile = get_terminal_profile_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap()
        .expect("the refused profile delete kept the profile");
    assert_eq!(profile.profile_type, "counter_pos");
    let binding = get_device_binding_scoped(&ctx, &read, terminal.id.clone())
        .await
        .unwrap();
    assert!(!binding.bounded, "the refused bind wrote no binding");

    // Control: untrashing the same accounts admits the doors, proving
    // the fixture, grants and sessions were otherwise live.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "UPDATE users SET deleted_at = NULL WHERE id LIKE 'user-pin-terminals:%'",
                [],
            )
            .unwrap();
    }
    update_terminal_scoped(
        &ctx,
        &edit,
        slice5_update_args(&terminal.id, Some("POS-BACK")),
    )
    .await
    .unwrap();
    delete_terminal_scoped(&ctx, &delete, terminal.id)
        .await
        .unwrap();
    register_terminal_scoped(&ctx, &register, slice5_register_args("POS-NEW", "dev-new"))
        .await
        .unwrap();
}
