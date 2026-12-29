//! Desktop LAN-peer shim tests — the three pin-enrolment doors.
//!
//! `lan_peers.rs` delegates to `kasirmu_bridge::lan_peers`, which carries
//! its own suite for the enrolment rules. Nothing on this shell called
//! any of the three commands, so the wiring each shim exists for — the
//! session token reaching the `settings:edit` gate, and the key argument
//! reaching approve/reject — was assumed rather than exercised. These
//! cases drive the REAL commands through a mock Tauri app against a
//! provisioned global db with two pending peers seeded in the same
//! settings row the LAN accept path writes.

use super::*;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const ADMIN_TOKEN: &str = "tok-lan-peers-admin";
const READER_TOKEN: &str = "tok-lan-peers-reader";
const PENDING_SETTING: &str = "lan_server.noise_v2.pending_peers";
const PINNED_SETTING: &str = "lan_server.noise_v2.pinned_peers";

fn key_hex(byte: &str) -> String {
    byte.repeat(32)
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

/// A provisioned global db holding two pending peers (oldest first), an
/// admin session with `settings:edit`, and a reader session holding only
/// `settings:read`.
fn lan_peers_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-lan-admin', 'LAN Admin', 'Manages LAN peers',
                   '["settings:edit"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-lan-reader', 'LAN Reader', 'Reads settings only',
                   '["settings:read"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-lan-admin', 'lan-admin', 'hash-not-a-real-pin', 'LAN Admin',
                   'role-lan-admin', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-lan-reader', 'lan-reader', 'hash-not-a-real-pin', 'LAN Reader',
                   'role-lan-reader', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let now = now_secs();
    let pending = format!(
        r#"[{{"key":"{}","first_seen":{},"last_seen":{},"addr":"192.168.1.40:51000"}},
            {{"key":"{}","first_seen":{},"last_seen":{},"addr":"192.168.1.41:51000"}}]"#,
        key_hex("aa"),
        now - 120,
        now - 60,
        key_hex("bb"),
        now - 60,
        now - 30,
    );
    kasirmu_core::Settings::set(&conn, PENDING_SETTING, &pending).unwrap();

    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (ADMIN_TOKEN, "user-lan-admin", "role-lan-admin"),
            (READER_TOKEN, "user-lan-reader", "role-lan-reader"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "terminal-1".to_string(),
                    "store-a".to_string(),
                    "ws-a-1".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

async fn read_setting(app: &tauri::App<tauri::test::MockRuntime>, key: &str) -> Option<String> {
    let state = app.state::<AppState>();
    let db = state.db.lock().await;
    kasirmu_core::Settings::get(&db, key).unwrap()
}

#[tokio::test]
async fn the_admin_lists_approves_and_rejects_through_the_desktop_doors() {
    let app = lan_peers_app();

    let listed = list_pending_lan_peers_scoped(ADMIN_TOKEN.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("admin must list pending peers: {e:?}"));
    let keys: Vec<&str> = listed.iter().map(|peer| peer.key.as_str()).collect();
    assert_eq!(
        keys,
        vec![key_hex("aa").as_str(), key_hex("bb").as_str()],
        "both seeded peers listed, oldest first sighting first"
    );

    // Approving pins exactly the named key and leaves the other pending.
    let remaining = approve_lan_peer_scoped(
        ADMIN_TOKEN.into(),
        LanPeerKeyArgs { key: key_hex("aa") },
        app.state(),
    )
    .await
    .unwrap_or_else(|e| panic!("admin must approve a pending peer: {e:?}"));
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].key, key_hex("bb"));
    let pinned = read_setting(&app, PINNED_SETTING)
        .await
        .expect("approve must write the pin list the LAN setup loads");
    assert!(
        pinned.contains(&key_hex("aa")),
        "the approved key is pinned: {pinned}"
    );
    assert!(
        !pinned.contains(&key_hex("bb")),
        "the still-pending key is not pinned: {pinned}"
    );

    // Rejecting drops the remaining entry and pins nothing more.
    let remaining = reject_lan_peer_scoped(
        ADMIN_TOKEN.into(),
        LanPeerKeyArgs { key: key_hex("bb") },
        app.state(),
    )
    .await
    .unwrap_or_else(|e| panic!("admin must reject a pending peer: {e:?}"));
    assert!(
        remaining.is_empty(),
        "rejected peer leaves the pending list"
    );
    let pinned = read_setting(&app, PINNED_SETTING).await.unwrap();
    assert!(
        !pinned.contains(&key_hex("bb")),
        "a rejected peer is never pinned: {pinned}"
    );
}

#[tokio::test]
async fn a_settings_reader_is_refused_on_every_door_and_changes_nothing() {
    let app = lan_peers_app();

    for (door, result) in [
        (
            "list_pending_lan_peers_scoped",
            list_pending_lan_peers_scoped(READER_TOKEN.into(), app.state())
                .await
                .map(|_| ()),
        ),
        (
            "approve_lan_peer_scoped",
            approve_lan_peer_scoped(
                READER_TOKEN.into(),
                LanPeerKeyArgs { key: key_hex("aa") },
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
        (
            "reject_lan_peer_scoped",
            reject_lan_peer_scoped(
                READER_TOKEN.into(),
                LanPeerKeyArgs { key: key_hex("aa") },
                app.state(),
            )
            .await
            .map(|_| ()),
        ),
    ] {
        let error = result.expect_err("settings:read must not manage LAN peers");
        let message = format!("{error:?}");
        assert!(
            message.contains("settings:edit"),
            "{door} refusal must name the permission it wanted: {message}"
        );
    }

    // The pending entries survive untouched and no pin was written.
    let pending = read_setting(&app, PENDING_SETTING).await.unwrap();
    assert!(pending.contains(&key_hex("aa")) && pending.contains(&key_hex("bb")));
    assert!(
        read_setting(&app, PINNED_SETTING).await.is_none(),
        "a refused approve must not write the pin list"
    );
}

#[tokio::test]
async fn dead_sessions_and_unknown_keys_are_refused_without_pinning() {
    let app = lan_peers_app();

    assert!(
        list_pending_lan_peers_scoped("bogus-token".into(), app.state())
            .await
            .is_err(),
        "a dead session must not list pending peers"
    );

    // A well-formed key that never enrolled cannot be approved into the
    // pin list — approval is a decision about a sighted device, not a
    // way to pin arbitrary keys.
    let refused = approve_lan_peer_scoped(
        ADMIN_TOKEN.into(),
        LanPeerKeyArgs { key: key_hex("cc") },
        app.state(),
    )
    .await;
    assert!(refused.is_err(), "an unenrolled key must not be pinned");
    assert!(
        read_setting(&app, PINNED_SETTING).await.is_none(),
        "the refused approve wrote no pin list"
    );
}
