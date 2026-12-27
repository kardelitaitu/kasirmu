//! Tests for the LAN peer enrolment doors: session + `settings:edit`
//! gating, approve/reject over the global settings, and the expiry
//! window enforced at the door.

use super::*;
use crate::testing::{TestBridge, seeded_row_reaches_a_paid_tier};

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
    assert_eq!(remaining, []);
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

#[tokio::test]
async fn approve_and_reject_write_catalogued_security_events() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(&tb, &[pending(11, now_secs()), pending(12, now_secs())]).await;
    approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(11) })
        .await
        .unwrap();
    reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(12) })
        .await
        .unwrap();
    // The decisions themselves persist in both profiles: both entries
    // leave the pending list and only the approved key is pinned.
    let pending_raw = read_setting(&tb, PENDING_PEERS_SETTING).await.unwrap();
    assert!(parse_pending_peers(Some(&pending_raw)).unwrap().is_empty());
    let pinned_raw = read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
        .await
        .unwrap();
    assert!(pinned_raw.contains(&key_hex(11)), "approved key is pinned");
    assert!(!pinned_raw.contains(&key_hex(12)), "rejected key is not");

    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    // Pin the row the fork is about: the seeded Free row must exist, or
    // an empty audit table could be read as a profile difference when
    // the seed is simply missing.
    let seeded = kasirmu_core::subscription::TenantSubscription::load(&conn, "default")
        .expect("the tenant_subscription read must succeed")
        .expect("the seeded default row must exist");
    assert_eq!(seeded.tier.tier_key(), "free");

    let mut stmt = conn
        .prepare(
            "SELECT action, target_type, target_id, outcome FROM audit_log \
             WHERE action LIKE 'lan.peer.%' ORDER BY created_at, rowid",
        )
        .unwrap();
    let rows: Vec<(String, String, String, String)> = stmt
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    // Whether the events land forks on the profile, for the reason the
    // auth sibling pins (`staff_login_on_free_records_only_because_a_
    // debug_build_promotes_it`): a confirmed Free row carries no audit
    // retention, so the recorder skips it; only a debug build promotes
    // the row (`apply_debug_upgrade` is `cfg!(debug_assertions)`-gated)
    // and the events reach the table. Asserting the debug count in
    // release turned the release-profile CI job red; the release arm
    // pins the entitlement skip instead of weakening the gate.
    let store = kasirmu_core::db::Store::new(&conn);
    let (listed, _total, _more) = store
        .list_security_events(None, None, None, None, 10)
        .unwrap();
    let listed_lan = listed
        .iter()
        .filter(|e| e.action.starts_with("lan.peer."))
        .count();
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(
            rows,
            vec![
                (
                    "lan.peer.approved".to_string(),
                    "lan_peer".to_string(),
                    key_hex(11),
                    "success".to_string()
                ),
                (
                    "lan.peer.rejected".to_string(),
                    "lan_peer".to_string(),
                    key_hex(12),
                    "success".to_string()
                ),
            ]
        );
        // The rows are readable through the security-events allow-list.
        assert_eq!(listed_lan, 2, "lan.peer rows must be in SECURITY_ACTIONS");
    } else {
        assert!(
            rows.is_empty(),
            "a confirmed Free row carries no audit retention, so the \
             recorder skips both events in release: {rows:?}"
        );
        assert_eq!(listed_lan, 0);
    }
}
