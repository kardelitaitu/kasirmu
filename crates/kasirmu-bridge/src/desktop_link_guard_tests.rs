//! Pins for the shared pre-session device-link guard: a foreign tenant's
//! credential must not overwrite a bound install's sync credential, the
//! device secret must never cross IPC, and a proved first link records the
//! tenant binding later links are judged against.

use super::{link_store_refused, redact_terminal_secret, store_earned_credential};
use crate::error::BridgeError;
use kasirmu_core::Settings;
use kasirmu_core::desktop_link::TerminalCredential;
use kasirmu_core::settings::keys;

fn issued(terminal_id: &str) -> TerminalCredential {
    TerminalCredential {
        issued: true,
        terminal_id: Some(terminal_id.into()),
        device_secret: Some("sec-earned".into()),
        reason: None,
    }
}

#[test]
fn foreign_tenant_credential_is_refused_on_a_bound_install() {
    assert!(link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-b")
    ));
}

#[test]
fn unknown_incoming_tenant_is_refused_on_a_bound_install() {
    assert!(link_store_refused(Some("tenant-a"), true, true, None));
    assert!(link_store_refused(Some("tenant-a"), true, true, Some("  ")));
}

#[test]
fn same_tenant_relink_is_allowed() {
    assert!(!link_store_refused(
        Some("tenant-a"),
        true,
        true,
        Some("tenant-a")
    ));
}

#[test]
fn first_link_on_an_unbound_install_is_allowed() {
    assert!(!link_store_refused(None, false, false, Some("tenant-a")));
    assert!(!link_store_refused(None, true, false, Some("tenant-a")));
}

#[test]
fn unrecorded_binding_with_a_stored_credential_is_refused() {
    assert!(link_store_refused(None, true, true, Some("tenant-a")));
}

#[test]
fn device_secret_is_stripped_before_the_reply_crosses_ipc() {
    let mut terminal = Some(issued("term-1"));
    redact_terminal_secret(&mut terminal);
    let terminal = terminal.expect("terminal stays present");
    assert!(terminal.issued);
    assert_eq!(terminal.terminal_id.as_deref(), Some("term-1"));
    assert_eq!(terminal.device_secret, None);
    let mut none: Option<TerminalCredential> = None;
    redact_terminal_secret(&mut none);
    assert!(none.is_none());
}

#[tokio::test]
async fn first_link_stores_the_credential_and_records_the_binding() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    store_earned_credential(&ctx, Some("tenant-a"), Some(&issued("term-1")))
        .await
        .expect("first link stores");
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-1")
    );
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_TENANT_ID)
            .unwrap()
            .as_deref(),
        Some("tenant-a")
    );
}

#[tokio::test]
async fn foreign_link_on_a_bound_install_is_refused_and_stores_nothing() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let conn = ctx.lock_global().await;
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-a").unwrap();
    }
    let err = store_earned_credential(&ctx, Some("tenant-b"), Some(&issued("term-foreign")))
        .await
        .expect_err("foreign tenant refused");
    assert!(matches!(err, BridgeError::PermissionDenied(_)), "{err:?}");
    let conn = ctx.lock_global().await;
    assert_eq!(Settings::get_sync_terminal_id(&conn).unwrap(), None);
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_TENANT_ID)
            .unwrap()
            .as_deref(),
        Some("tenant-a")
    );
}

#[tokio::test]
async fn same_tenant_relink_replaces_the_credential() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    store_earned_credential(&ctx, Some("tenant-a"), Some(&issued("term-1")))
        .await
        .unwrap();
    store_earned_credential(&ctx, Some("tenant-a"), Some(&issued("term-2")))
        .await
        .expect("same-tenant re-link stores");
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-2")
    );
}

#[tokio::test]
async fn unrecorded_binding_with_users_and_a_credential_is_refused() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let conn = ctx.lock_global().await;
        kasirmu_core::db::Store::new(&conn)
            .seed_default_roles()
            .unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, \
             created_at, updated_at) VALUES ('user-1', 'owner', 'hash', 'Owner', \
             'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
        Settings::set(&conn, "sync_terminal_id", "term-existing").unwrap();
    }
    let err = store_earned_credential(&ctx, Some("tenant-a"), Some(&issued("term-new")))
        .await
        .expect_err("unprovable overwrite refused");
    assert!(matches!(err, BridgeError::PermissionDenied(_)), "{err:?}");
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap().as_deref(),
        Some("term-existing")
    );
}

#[tokio::test]
async fn a_link_that_earned_nothing_is_not_an_error() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    store_earned_credential(&ctx, Some("tenant-a"), None)
        .await
        .expect("no credential, no error");
    let unissued = TerminalCredential {
        issued: false,
        terminal_id: None,
        device_secret: None,
        reason: Some("sync service unreachable".into()),
    };
    store_earned_credential(&ctx, Some("tenant-a"), Some(&unissued))
        .await
        .expect("unissued credential, no error");
    let conn = ctx.lock_global().await;
    assert_eq!(Settings::get_sync_terminal_id(&conn).unwrap(), None);
    assert_eq!(Settings::get(&conn, keys::LICENSE_TENANT_ID).unwrap(), None);
}

// ── slice 36: remaining guard fault arms ───────────────────────────
//
// The slice-35 measurement left desktop_link_guard.rs with two
// counted uncovered lines: the binding-read error mapping and the
// storage-failure warning. Both are fail-closed / fail-soft doors
// whose posture must not drift: an unreadable binding refuses the
// store, while a credential that cannot be stored does not turn a
// completed link into a failed sign-in.

#[tokio::test]
async fn s36_unreadable_binding_refuses_the_credential_store() {
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch("DROP TABLE settings;").unwrap();
    }
    let err = store_earned_credential(&ctx, Some("tenant-a"), Some(&issued("term-1")))
        .await
        .expect_err("an unreadable binding must refuse the store");
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.contains("reading the device link binding")),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s36_unstorable_credential_does_not_fail_the_completed_link() {
    // `issued` without the secret half is a server contract
    // violation `store_linked_terminal` refuses. The guard logs and
    // swallows that storage failure: the account link itself
    // completed, the proved tenant binding is recorded, and no
    // half-credential is stored for sync to trip over.
    let bridge = crate::testing::TestBridge::new();
    let ctx = bridge.ctx();
    let broken = TerminalCredential {
        issued: true,
        terminal_id: Some("term-broken".into()),
        device_secret: None,
        reason: None,
    };
    store_earned_credential(&ctx, Some("tenant-a"), Some(&broken))
        .await
        .expect("a storage failure must not fail the completed link");
    let conn = ctx.lock_global().await;
    assert_eq!(Settings::get_sync_terminal_id(&conn).unwrap(), None);
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_TENANT_ID)
            .unwrap()
            .as_deref(),
        Some("tenant-a"),
        "the proved binding is still recorded"
    );
}
