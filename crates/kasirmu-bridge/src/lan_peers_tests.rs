//! Tests for the LAN peer enrolment doors: session + `settings:edit`
//! gating, approve/reject over the global settings, and the expiry
//! window enforced at the door.

use super::*;
use crate::testing::TestBridge;

fn key_hex(byte: u8) -> String {
    hex::encode([byte; 32])
}

async fn seed_pending(tb: &TestBridge, peers: &[PendingLanPeer]) {
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    kasirmu_core::Settings::set(
        &conn,
        PENDING_PEERS_SETTING,
        &serialize_pending_peers(peers),
    )
    .unwrap();
}

async fn read_setting(tb: &TestBridge, key: &str) -> Option<String> {
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    kasirmu_core::Settings::get(&conn, key).unwrap()
}

fn pending(byte: u8, first_seen: i64) -> PendingLanPeer {
    PendingLanPeer {
        key: key_hex(byte),
        first_seen,
        last_seen: first_seen,
        addr: "192.168.1.40:51000".into(),
    }
}

#[tokio::test]
async fn doors_refuse_dead_sessions_and_sessions_without_settings_edit() {
    let tb = TestBridge::new();
    seed_pending(&tb, &[pending(1, now_secs())]).await;
    let ctx = tb.ctx();

    assert!(
        list_pending_lan_peers_scoped(&ctx, "bogus-token")
            .await
            .is_err()
    );
    assert!(
        approve_lan_peer_scoped(&ctx, "bogus-token", LanPeerKeyArgs { key: key_hex(1) })
            .await
            .is_err()
    );
    assert!(
        reject_lan_peer_scoped(&ctx, "bogus-token", LanPeerKeyArgs { key: key_hex(1) })
            .await
            .is_err()
    );

    // A live session without settings:edit is denied on every door,
    // and the pending entry survives untouched.
    let weak = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    for result in [
        list_pending_lan_peers_scoped(&ctx, &weak).await.map(|_| ()),
        approve_lan_peer_scoped(&ctx, &weak, LanPeerKeyArgs { key: key_hex(1) })
            .await
            .map(|_| ()),
        reject_lan_peer_scoped(&ctx, &weak, LanPeerKeyArgs { key: key_hex(1) })
            .await
            .map(|_| ()),
    ] {
        let err = result.expect_err("settings:read must not manage LAN peers");
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "expected a permission denial, got {err:?}"
        );
    }
    let raw = read_setting(&tb, PENDING_PEERS_SETTING).await.unwrap();
    assert_eq!(parse_pending_peers(Some(&raw)).unwrap().len(), 1);
    assert!(
        read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
            .await
            .is_none(),
        "a denied approve must not write the pin list"
    );
}

#[tokio::test]
async fn list_prunes_expired_and_already_pinned_rows() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    seed_pending(
        &tb,
        &[
            pending(
                2,
                now - kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS - 60,
            ),
            pending(3, now - 60),
            pending(4, now - 30),
        ],
    )
    .await;
    {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(
            &conn,
            kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
            &format!("[\"{}\"]", key_hex(4)),
        )
        .unwrap();
    }

    let listed = list_pending_lan_peers_scoped(&tb.ctx(), &token)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1, "expired and pinned rows are not pending");
    assert_eq!(listed[0].key, key_hex(3));
    // The pruning is persisted, not just filtered for display.
    let raw = read_setting(&tb, PENDING_PEERS_SETTING).await.unwrap();
    let stored = parse_pending_peers(Some(&raw)).unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].key, key_hex(3));
}

#[tokio::test]
async fn approve_moves_the_key_into_the_pinned_setting() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(&tb, &[pending(5, now_secs()), pending(6, now_secs())]).await;

    let remaining = approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(5) })
        .await
        .unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].key, key_hex(6));

    let pinned_raw = read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
        .await
        .expect("approve writes the pin list");
    let pinned = kasirmu_lan::PskV2Config::parse_pinned_peers(Some(&pinned_raw)).unwrap();
    assert_eq!(pinned, vec![[5u8; 32]]);
    let pending_raw = read_setting(&tb, PENDING_PEERS_SETTING).await.unwrap();
    assert_eq!(parse_pending_peers(Some(&pending_raw)).unwrap().len(), 1);
}

#[tokio::test]
async fn approve_after_expiry_is_refused_at_the_door() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(
        &tb,
        &[pending(
            7,
            now_secs() - kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS - 1,
        )],
    )
    .await;

    let err = approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(7) })
        .await
        .expect_err("an expired enrolment must not be approvable");
    assert!(format!("{err:?}").contains("expired"), "got {err:?}");
    assert!(
        read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
            .await
            .is_none(),
        "nothing was pinned"
    );
    let raw = read_setting(&tb, PENDING_PEERS_SETTING).await.unwrap();
    assert!(
        parse_pending_peers(Some(&raw)).unwrap().is_empty(),
        "the expired entry was pruned and the pruning persisted"
    );
}

#[tokio::test]
async fn reject_drops_the_entry_and_unknown_keys_refuse() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(&tb, &[pending(8, now_secs())]).await;

    let remaining = reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(8) })
        .await
        .unwrap();
    assert!(remaining.is_empty());
    assert!(
        reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(8) })
            .await
            .is_err(),
        "rejecting an absent key refuses"
    );
    assert!(
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(9) })
            .await
            .is_err(),
        "approving a key nobody saw refuses"
    );
    assert!(
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: "zz".into() })
            .await
            .is_err(),
        "a malformed key refuses"
    );
}

#[tokio::test]
async fn malformed_pending_setting_refuses_without_overwriting() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, PENDING_PEERS_SETTING, "[{\"key\":\"zz\"}]").unwrap();
    }
    assert!(
        list_pending_lan_peers_scoped(&tb.ctx(), &token)
            .await
            .is_err(),
        "a malformed pending list must refuse, not read as empty"
    );
    assert_eq!(
        read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref(),
        Some("[{\"key\":\"zz\"}]"),
        "the malformed value is left for the operator, not overwritten"
    );
}
