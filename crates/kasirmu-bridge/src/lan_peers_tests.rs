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

// ── slice28 lane D: uncovered door arms ─────────────────────────────

async fn s28d_audit_targets(tb: &TestBridge) -> Vec<(String, String)> {
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    let mut stmt = conn
        .prepare(
            "SELECT action, target_id FROM audit_log \
             WHERE action LIKE 'lan.peer.%' ORDER BY created_at, rowid",
        )
        .unwrap();
    stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

async fn s28d_seed_pinned_raw(tb: &TestBridge, raw: &str) {
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    kasirmu_core::Settings::set(&conn, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING, raw)
        .unwrap();
}

/// A clean list is oldest-first with every DTO field carried through,
/// and a read that prunes nothing does not rewrite the stored value.
#[tokio::test]
async fn s28d_list_sorts_oldest_first_and_does_not_rewrite_when_nothing_pruned() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    let raw = format!(
        "[ {{ \"key\": \"{}\", \"first_seen\": {}, \"last_seen\": {}, \"addr\": \"10.0.0.9:1\" }}, \
           {{ \"key\": \"{}\", \"first_seen\": {}, \"last_seen\": {}, \"addr\": \"10.0.0.8:2\" }} ]",
        key_hex(31),
        now - 10,
        now - 5,
        key_hex(32),
        now - 100,
        now - 50,
    );
    {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, PENDING_PEERS_SETTING, &raw).unwrap();
    }

    let listed = list_pending_lan_peers_scoped(&tb.ctx(), &token)
        .await
        .unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].key, key_hex(32), "oldest first sighting first");
    assert_eq!(listed[0].first_seen, now - 100);
    assert_eq!(listed[0].last_seen, now - 50);
    assert_eq!(listed[0].addr, "10.0.0.8:2");
    assert_eq!(listed[1].key, key_hex(31));
    assert_eq!(listed[1].first_seen, now - 10);
    assert_eq!(listed[1].last_seen, now - 5);
    assert_eq!(listed[1].addr, "10.0.0.9:1");
    assert_eq!(
        read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref(),
        Some(raw.as_str()),
        "nothing pruned, so the stored value must not be rewritten"
    );
}

/// A malformed PINNED list refuses every door (not just a malformed
/// pending list) and neither setting is overwritten.
#[tokio::test]
async fn s28d_malformed_pinned_setting_refuses_every_door_without_overwriting() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(&tb, &[pending(33, now_secs())]).await;
    s28d_seed_pinned_raw(&tb, "[\"zz\"]").await;
    let pending_before = read_setting(&tb, PENDING_PEERS_SETTING).await;

    for result in [
        list_pending_lan_peers_scoped(&tb.ctx(), &token)
            .await
            .map(|_| ()),
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(33) })
            .await
            .map(|_| ()),
        reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(33) })
            .await
            .map(|_| ()),
    ] {
        let err = result.expect_err("a malformed pin list must refuse the door");
        assert!(
            matches!(&err, BridgeError::Invalid(message)
                if message.contains(kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)),
            "the refusal must name the pinned setting, got {err:?}"
        );
    }
    assert_eq!(
        read_setting(&tb, PENDING_PEERS_SETTING).await,
        pending_before
    );
    assert_eq!(
        read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
            .await
            .as_deref(),
        Some("[\"zz\"]"),
        "the malformed pin list is evidence; it must not be overwritten"
    );
    assert!(s28d_audit_targets(&tb).await.is_empty());
}

/// Approving an already-pinned key is idempotent: the stale pending
/// row drops, the pin is canonicalised to lowercase exactly once, a
/// second approve still succeeds, and no security event is written
/// for a decision that installed nothing new.
#[tokio::test]
async fn s28d_approve_already_pinned_is_idempotent_and_writes_no_event() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    seed_pending(&tb, &[pending(34, now), pending(35, now)]).await;
    s28d_seed_pinned_raw(&tb, &format!("[\"{}\"]", key_hex(34).to_uppercase())).await;

    for attempt in 0..2 {
        let remaining =
            approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(34) })
                .await
                .unwrap_or_else(|e| {
                    panic!("already-pinned approve #{attempt} must succeed: {e:?}")
                });
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].key, key_hex(35));
    }
    let pinned_raw = read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
        .await
        .unwrap();
    assert_eq!(
        pinned_raw,
        format!("[\"{}\"]", key_hex(34)),
        "one canonical lowercase pin, never a duplicate"
    );
    assert!(
        s28d_audit_targets(&tb).await.is_empty(),
        "an idempotent re-approve installs nothing and must not audit as a new approval"
    );
}

/// Refusals still prune expired rows and persist that pruning: the
/// pin-cap refusal and a malformed key both leave the stored list
/// holding only live entries, as the module contract promises
/// (pruned on every read/write).
#[tokio::test]
async fn s28d_refusals_prune_expired_rows_and_persist_the_pruning() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    let expired = || {
        pending(
            36,
            now - kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS - 1,
        )
    };
    let live = || pending(37, now);

    // Pin list at its cap: approving the live key refuses as full.
    let pinned: Vec<String> = (0..256).map(|i| format!("{i:064x}")).collect();
    s28d_seed_pinned_raw(&tb, &serde_json::to_string(&pinned).unwrap()).await;
    seed_pending(&tb, &[expired(), live()]).await;
    let err = approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(37) })
        .await
        .expect_err("a full pin list must refuse a new pin");
    assert!(format!("{err:?}").contains("full"), "got {err:?}");
    let stored =
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref()).unwrap();
    assert_eq!(
        stored.iter().map(|p| p.key.clone()).collect::<Vec<_>>(),
        vec![key_hex(37)],
        "the cap refusal must still prune and persist the expired row"
    );
    let pinned_raw = read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
        .await
        .unwrap();
    assert_eq!(
        kasirmu_lan::PskV2Config::parse_pinned_peers(Some(&pinned_raw))
            .unwrap()
            .len(),
        256,
        "the refused approve must not grow or shrink the pin list"
    );

    // A malformed key on either decision door prunes the same way.
    seed_pending(&tb, &[expired(), live()]).await;
    assert!(
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: "zz".into() })
            .await
            .is_err()
    );
    let stored =
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref()).unwrap();
    assert_eq!(stored.len(), 1, "malformed approve must prune expired rows");
    assert_eq!(stored[0].key, key_hex(37));

    seed_pending(&tb, &[expired(), live()]).await;
    assert!(
        reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: "zz".into() })
            .await
            .is_err()
    );
    let stored =
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref()).unwrap();
    assert_eq!(stored.len(), 1, "malformed reject must prune expired rows");
    assert_eq!(stored[0].key, key_hex(37));
    assert!(s28d_audit_targets(&tb).await.is_empty());
}

/// Rejecting an expired entry is a successful removal (unlike
/// approve), and other expired rows are pruned with it.
#[tokio::test]
async fn s28d_reject_expired_entry_succeeds_and_prunes_other_expired() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    let ttl = kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS;
    seed_pending(
        &tb,
        &[
            pending(38, now - ttl - 10),
            pending(39, now - ttl - 20),
            pending(40, now),
        ],
    )
    .await;

    let remaining = reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(38) })
        .await
        .expect("rejecting an expired entry is a removal, not a refusal");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].key, key_hex(40));
    let stored =
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref()).unwrap();
    assert_eq!(stored.len(), 1);
    // Audit rows fork on the profile (see the approve/reject audit test
    // above): a confirmed Free row carries no audit retention, so the
    // recorder skips the event in release and only the debug promotion
    // lets it land.
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(
            s28d_audit_targets(&tb).await,
            vec![("lan.peer.rejected".to_string(), key_hex(38))]
        );
    } else {
        assert!(s28d_audit_targets(&tb).await.is_empty());
    }
}

/// The doors accept a padded uppercase key (enrolment normalises
/// it), so the security event must name the canonical key that was
/// actually pinned/rejected — not the caller's padded spelling.
#[tokio::test]
async fn s28d_padded_uppercase_keys_record_canonical_audit_target() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    seed_pending(&tb, &[pending(41, now), pending(42, now)]).await;

    approve_lan_peer_scoped(
        &tb.ctx(),
        &token,
        LanPeerKeyArgs {
            key: format!("  {}  ", key_hex(41).to_uppercase()),
        },
    )
    .await
    .unwrap();
    reject_lan_peer_scoped(
        &tb.ctx(),
        &token,
        LanPeerKeyArgs {
            key: format!("\t{}\n", key_hex(42).to_uppercase()),
        },
    )
    .await
    .unwrap();

    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(
            s28d_audit_targets(&tb).await,
            vec![
                ("lan.peer.approved".to_string(), key_hex(41)),
                ("lan.peer.rejected".to_string(), key_hex(42)),
            ],
            "audit targets must be the canonical keys, matching the pin list"
        );
    } else {
        // Release: the Free row's missing audit retention skips both
        // events (profile fork documented above); the pin list itself
        // was still canonicalised by the doors.
        assert!(s28d_audit_targets(&tb).await.is_empty());
    }
}

/// When the settings write itself fails, no door claims success, no
/// partial pin lands, and no security event records a decision that
/// was not persisted.
#[tokio::test]
async fn s28d_settings_write_failure_refuses_without_audit_or_partial_pin() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    async fn block_writes(tb: &TestBridge) {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER s28d_block_settings_insert BEFORE INSERT ON settings \
             BEGIN SELECT RAISE(ABORT, 's28d write block'); END; \
             CREATE TRIGGER s28d_block_settings_update BEFORE UPDATE ON settings \
             BEGIN SELECT RAISE(ABORT, 's28d write block'); END;",
        )
        .unwrap();
    }
    async fn unblock_writes(tb: &TestBridge) {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "DROP TRIGGER s28d_block_settings_insert; \
             DROP TRIGGER s28d_block_settings_update;",
        )
        .unwrap();
    }

    // List whose pruning cannot persist refuses instead of showing a
    // list that is not what is stored.
    seed_pending(
        &tb,
        &[
            pending(
                43,
                now - kasirmu_lan::enrolment::PENDING_LAN_PEER_TTL_SECS - 1,
            ),
            pending(44, now),
        ],
    )
    .await;
    block_writes(&tb).await;
    assert!(
        list_pending_lan_peers_scoped(&tb.ctx(), &token)
            .await
            .is_err(),
        "an unpersistable pruning must refuse, not report a phantom list"
    );
    unblock_writes(&tb).await;
    assert_eq!(
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref())
            .unwrap()
            .len(),
        2,
        "the failed write left the stored list untouched"
    );

    // Approve whose batch cannot persist pins nothing and audits nothing.
    seed_pending(&tb, &[pending(44, now)]).await;
    block_writes(&tb).await;
    assert!(
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(44) })
            .await
            .is_err()
    );
    unblock_writes(&tb).await;
    assert!(
        read_setting(&tb, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING)
            .await
            .is_none(),
        "no partial pin may land when the batch fails"
    );
    assert_eq!(
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref())
            .unwrap()
            .len(),
        1,
        "the pending row survives a failed approve"
    );

    // Reject whose persist fails likewise keeps the row.
    block_writes(&tb).await;
    assert!(
        reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(44) })
            .await
            .is_err()
    );
    unblock_writes(&tb).await;
    assert_eq!(
        parse_pending_peers(read_setting(&tb, PENDING_PEERS_SETTING).await.as_deref())
            .unwrap()
            .len(),
        1
    );
    assert!(
        s28d_audit_targets(&tb).await.is_empty(),
        "no decision was persisted, so no security event may claim one"
    );
}

/// A broken settings table refuses as a fault on every door, never
/// as an empty pending list an operator could act on.
#[tokio::test]
async fn s28d_broken_settings_table_refuses_instead_of_reading_empty() {
    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    seed_pending(&tb, &[pending(45, now_secs())]).await;
    {
        let ctx = tb.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch("DROP TABLE settings;").unwrap();
    }
    for result in [
        list_pending_lan_peers_scoped(&tb.ctx(), &token)
            .await
            .map(|_| ()),
        approve_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(45) })
            .await
            .map(|_| ()),
        reject_lan_peer_scoped(&tb.ctx(), &token, LanPeerKeyArgs { key: key_hex(45) })
            .await
            .map(|_| ()),
    ] {
        let err = result.expect_err("a broken settings table must refuse");
        assert!(
            !matches!(
                err,
                BridgeError::PermissionDenied(_) | BridgeError::InvalidSession
            ),
            "a storage fault is not an auth verdict, got {err:?}"
        );
    }
}

// ── Slice 33b: LAN peer fault doors ─────────────────────────────────

/// The pin-list serialiser fault maps to the approve door's
/// `Internal` shape, naming the operation — never to an `Invalid`
/// that would blame the operator's key for a server-side fault. The
/// production serialiser (a list of hex strings) cannot fail, so the
/// fault is supplied through the private seam.
#[test]
fn s33b_pinned_serialiser_fault_is_internal_and_named() {
    let pinned = vec![key_hex(51), key_hex(52)];
    assert_eq!(
        serialize_pinned_peers(&pinned).unwrap(),
        format!(r#"["{}","{}"]"#, key_hex(51), key_hex(52)),
        "the stored form is the plain JSON list the loader parses"
    );
    assert_eq!(serialize_pinned_peers(&[]).unwrap(), "[]");
    let refused =
        serialize_pinned_peers_with(&pinned, |_| Err::<String, _>("s33b serialiser exploded"));
    assert!(
        matches!(&refused, Err(BridgeError::Internal(m))
            if m == "serialising pin list: s33b serialiser exploded"),
        "a serialiser fault is Internal and named, got {refused:?}"
    );
}

/// Decisions are structured-logged with the acting user and the
/// CANONICAL peer key: an operator searching the log by the pinned
/// (lowercase) key must find the approval even when the door was
/// handed a padded uppercase spelling, and the already-pinned
/// idempotent arm must say so rather than read as a fresh install.
/// A thread-scoped capturing subscriber is also what makes the
/// tracing macros evaluate their fields at all.
#[tokio::test]
async fn s33b_decision_logs_carry_actor_and_canonical_peer_key() {
    type CapturedEvents = Vec<Vec<(String, String)>>;
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<CapturedEvents>>);
    impl tracing::Subscriber for Capture {
        fn enabled(&self, _m: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn event(&self, ev: &tracing::Event<'_>) {
            struct V(Vec<(String, String)>);
            impl tracing::field::Visit for V {
                fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                    self.0.push((f.name().to_string(), format!("{val:?}")));
                }
                fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                    self.0.push((f.name().to_string(), val.to_string()));
                }
            }
            let mut v = V(Vec::new());
            ev.record(&mut v);
            self.0.lock().unwrap().push(v.0);
        }
        fn new_span(&self, _s: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
        fn enter(&self, _i: &tracing::span::Id) {}
        fn exit(&self, _i: &tracing::span::Id) {}
    }

    let tb = TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let now = now_secs();
    seed_pending(&tb, &[pending(51, now), pending(52, now), pending(53, now)]).await;
    s28d_seed_pinned_raw(&tb, &format!(r#"["{}"]"#, key_hex(53))).await;
    let ctx = tb.ctx();
    let actor = ctx.resolve_session(&token).unwrap().user_id;

    let capture = Capture::default();
    {
        let _guard = tracing::subscriber::set_default(capture.clone());
        // Fresh approval, handed the padded uppercase spelling.
        approve_lan_peer_scoped(
            &ctx,
            &token,
            LanPeerKeyArgs {
                key: format!("  {}  ", key_hex(51).to_uppercase()),
            },
        )
        .await
        .unwrap();
        // Rejection, same spelling trap.
        reject_lan_peer_scoped(
            &ctx,
            &token,
            LanPeerKeyArgs {
                key: format!("\t{}\n", key_hex(52).to_uppercase()),
            },
        )
        .await
        .unwrap();
        // Idempotent re-approve of the already-pinned key.
        approve_lan_peer_scoped(&ctx, &token, LanPeerKeyArgs { key: key_hex(53) })
            .await
            .unwrap();
        // A refused approval of a key that is not pending.
        assert!(
            approve_lan_peer_scoped(
                &ctx,
                &token,
                LanPeerKeyArgs {
                    key: format!(" {} ", key_hex(54).to_uppercase()),
                },
            )
            .await
            .is_err()
        );
    }

    let events = capture.0.lock().unwrap().clone();
    let decisions: Vec<&Vec<(String, String)>> = events
        .iter()
        .filter(|fields| fields.iter().any(|(k, _)| k == "peer_key"))
        .collect();
    assert_eq!(
        decisions.len(),
        4,
        "one decision log per door call: {events:?}"
    );
    let field = |fields: &Vec<(String, String)>, name: &str| {
        fields
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    };
    for (index, fields) in decisions.iter().enumerate() {
        assert_eq!(
            field(fields, "actor").as_deref(),
            Some(actor.as_str()),
            "decision {index} names the acting user: {fields:?}"
        );
    }
    assert_eq!(
        field(decisions[0], "peer_key").as_deref(),
        Some(key_hex(51).as_str()),
        "the approval log carries the canonical key, not the padded input"
    );
    assert_eq!(
        field(decisions[0], "already_pinned").as_deref(),
        Some("false"),
        "a fresh install is not already-pinned"
    );
    assert_eq!(
        field(decisions[1], "peer_key").as_deref(),
        Some(key_hex(52).as_str()),
        "the rejection log carries the canonical key"
    );
    assert_eq!(
        field(decisions[2], "peer_key").as_deref(),
        Some(key_hex(53).as_str())
    );
    assert_eq!(
        field(decisions[2], "already_pinned").as_deref(),
        Some("true"),
        "the idempotent arm must say nothing new was installed"
    );
    assert_eq!(
        field(decisions[3], "peer_key").as_deref(),
        Some(key_hex(54).as_str()),
        "even a refusal logs the canonical key it refused"
    );
    assert!(
        field(decisions[3], "error").is_some_and(|e| !e.is_empty()),
        "the refusal log carries its error: {:?}",
        decisions[3]
    );
}
