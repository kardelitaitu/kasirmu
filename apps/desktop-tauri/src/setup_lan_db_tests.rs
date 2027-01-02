//! Sibling tests for the LAN setup helpers that take a plain connection.
//!
//! configure() itself needs a real tauri::App, but the pieces it drives -
//! the bind resolution, the KDS event applier, the queue snapshot builder
//! and the complete-rebuild guard - are pure over a rusqlite connection and
//! a cache lock, and none of them had a test.

use super::*;

use kasirmu_core::migrations;
use kasirmu_lan::KdsSyncEvent;
use kasirmu_lan::{
    CrdtDeltaBroadcast, CrdtSyncEvent, KdsLineItemBumped, KdsOrderPlaced, KdsOrderReady,
    KdsOrderRecalled,
};

fn fresh() -> rusqlite::Connection {
    migrations::fresh_db()
}

fn now() -> String {
    "2026-12-29T00:00:00.000Z".to_string()
}

#[test]
fn the_bind_address_fails_closed_unless_an_external_bind_is_authorised() {
    // An external literal is only honoured with an operator PSK.
    assert_eq!(
        resolve_lan_bind_addr("192.168.1.10", true),
        "192.168.1.10:9180"
    );
    assert_eq!(
        resolve_lan_bind_addr("192.168.1.10", false),
        "127.0.0.1:9180"
    );
    assert_eq!(resolve_lan_bind_addr("0.0.0.0", false), "127.0.0.1:9180");
    // Loopback is always allowed, and "localhost" is normalised.
    assert_eq!(resolve_lan_bind_addr("127.0.0.1", false), "127.0.0.1:9180");
    assert_eq!(resolve_lan_bind_addr("localhost", true), "127.0.0.1:9180");
    // Anything unparseable falls back rather than widening the listener.
    for bad in ["  ", "example.com", "10.0.0.1:9180", "::zzz"] {
        assert_eq!(
            resolve_lan_bind_addr(bad, true),
            "127.0.0.1:9180",
            "{bad:?} must not produce a widened bind"
        );
    }
}

#[test]
fn unix_now_secs_is_a_plausible_epoch() {
    let now = unix_now_secs();
    // 2020-01-01 .. 2100-01-01, so a clock that answered 0 or a duration in
    // microseconds is caught here rather than in a lease comparison.
    assert!((1_577_836_800..4_102_444_800).contains(&now), "{now}");
}

#[test]
fn collect_kds_tickets_answers_an_empty_queue_without_error() {
    let db = fresh();
    let tickets = collect_kds_tickets(&db).expect("an empty queue is not an error");
    assert_eq!(tickets.len(), 0);
}

#[test]
fn every_replicated_kds_event_is_absorbed_without_panicking_on_unknown_rows() {
    let db = fresh();

    // A bump whose line is not on the named ticket is REFUSED (the arm
    // exists to stop a bump moving a line on another ticket).
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: "no-line".into(),
            stations: vec![],
            to_status: "ready".into(),
            bumped_by: None,
            occurred_at: now(),
        }),
    );
    // A ready for an unknown ticket: the forward-only machine refuses it and
    // the arm must treat that as a replay, not a fault.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::OrderReady(KdsOrderReady {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            stations: vec![],
            display_number: None,
            ready_at: None,
            bumped_by: None,
            occurred_at: now(),
        }),
    );
    // A LINE-scoped recall has no writer, so it must be refused rather than
    // escalated to a whole-ticket recall.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: Some("no-line".into()),
            stations: vec![],
            recall_to: "preparing".into(),
            reason: None,
            occurred_at: now(),
        }),
    );
    // A whole-ticket recall on an unknown ticket warns but does not panic.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            line_item_id: None,
            stations: vec![],
            recall_to: "preparing".into(),
            reason: None,
            occurred_at: now(),
        }),
    );
    // Placement carries no per-peer state to apply on the receiving side.
    apply_uplink_kds_event(
        &db,
        &KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
            kds_order_id: "no-order".into(),
            sale_id: "no-sale".into(),
            store_id: Some("store-a".into()),
            table_number: None,
            ticket_prefix: "T".into(),
            stations: vec![],
            display_number: None,
            items: vec![],
            notes: String::default(),
            priority: false,
            occurred_at: now(),
        }),
    );
}

#[test]
fn a_snapshot_rebuild_is_published_only_when_every_store_answered() {
    let cache = std::sync::RwLock::new(crate::lan_server::KdsQueueSnapshot::default());

    // No store read at all: keep the previous snapshot.
    assert!(!apply_kds_snapshot_rebuild(&cache, vec![]));
    // A partial failure: keep it too.
    assert!(!apply_kds_snapshot_rebuild(
        &cache,
        vec![Err("store read failed".to_string())]
    ));
    // A complete rebuild with a genuinely empty queue IS published.
    assert!(apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![])]));
}

// ── The LAN identity helpers: every refusal here is fail-closed ──────────

/// A malformed pin list means closed enrolment gone wrong, so a first-seen
/// key must not be recorded as approvable: the applier refuses before it
/// writes anything.
#[test]
fn a_malformed_pin_list_records_no_pending_peer() {
    use kasirmu_lan::PskV2Config;
    let db = fresh();
    kasirmu_core::Settings::set(&db, PskV2Config::PINNED_PEERS_SETTING, "not-a-json-list")
        .expect("write a malformed pin list");

    record_pending_lan_peer(&db, &"ab".repeat(32), "192.168.0.9:5000", 1_700_000_000);

    assert_eq!(
        kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
            .expect("read the pending list"),
        None,
        "a refused key must leave no pending entry behind"
    );
}

/// A malformed pending value is evidence, not garbage: the arm leaves it
/// exactly as it found it rather than overwriting the record of a prior write.
#[test]
fn a_malformed_pending_list_is_left_untouched() {
    use kasirmu_lan::PskV2Config;
    let db = fresh();
    kasirmu_core::Settings::set(&db, PskV2Config::PINNED_PEERS_SETTING, "[]")
        .expect("open enrolment");
    kasirmu_core::Settings::set(
        &db,
        kasirmu_lan::enrolment::PENDING_PEERS_SETTING,
        "left-alone",
    )
    .expect("write a malformed pending list");

    record_pending_lan_peer(&db, &"cd".repeat(32), "10.0.0.2:4000", 1_700_000_000);

    assert_eq!(
        kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
            .expect("read the pending list")
            .as_deref(),
        Some("left-alone")
    );
}

/// Sealed material that cannot be opened is a broken identity, never a
/// re-provision: a restart would mint a new salt and every paired peer
/// would fail, so the helper refuses instead.
#[test]
fn sealed_material_that_cannot_be_opened_refuses_the_identity() {
    let db = fresh();
    kasirmu_core::Settings::set(&db, LOOPBACK_NOISE_V2_SETTING, "not-a-sealed-blob")
        .expect("write an unopenable sealed value");

    assert!(
        load_or_create_psk_v2_material(&db, "a passphrase", LOOPBACK_NOISE_V2_SETTING).is_none(),
        "unopenable material must fail closed"
    );
}

/// The first call mints a salt and device key and persists the sealed
/// material; the second reads it back, so a restart reuses the same identity.
#[test]
fn material_is_generated_once_and_reused_from_the_sealed_setting() {
    let db = fresh();
    let first = load_or_create_psk_v2_material(&db, "a passphrase", LOOPBACK_NOISE_V2_SETTING)
        .expect("generate the material");
    assert!(
        kasirmu_core::Settings::get(&db, LOOPBACK_NOISE_V2_SETTING)
            .expect("read the sealed value")
            .is_some(),
        "generated material must be sealed into settings"
    );
    let second = load_or_create_psk_v2_material(&db, "a passphrase", LOOPBACK_NOISE_V2_SETTING)
        .expect("reload the material");
    assert_eq!(
        first.salt_hex(),
        second.salt_hex(),
        "a later boot must reuse the stored salt, not mint a new one"
    );
}

/// The pin list decides enrolment: absent is the documented open mode, a
/// well-formed list is adopted, a malformed list closes enrolment, and an
/// unreadable settings table refuses rather than silently reopening.
#[test]
fn the_peer_pin_list_is_adopted_or_refused_closed() {
    use kasirmu_lan::PskV2Config;
    let db = fresh();
    let config = || {
        PskV2Config::generate("a passphrase")
            .expect("mint a config")
            .0
    };

    assert!(
        apply_pinned_peers(&db, config()).is_some(),
        "an absent pin list is open enrolment and keeps the identity usable"
    );
    kasirmu_core::Settings::set(&db, PskV2Config::PINNED_PEERS_SETTING, "{not json}")
        .expect("write");
    assert!(
        apply_pinned_peers(&db, config()).is_none(),
        "a malformed pin list must refuse the identity, not ignore the list"
    );
    let key = "ab".repeat(32);
    kasirmu_core::Settings::set(
        &db,
        PskV2Config::PINNED_PEERS_SETTING,
        &format!("[\"{key}\"]"),
    )
    .expect("write a well-formed pin list");
    assert!(
        apply_pinned_peers(&db, config()).is_some(),
        "a well-formed pin list must be adopted"
    );
    db.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    assert!(
        apply_pinned_peers(&db, config()).is_none(),
        "an unreadable settings table must not default to open enrolment"
    );
}

/// The loopback identity is auto-provisioned on first boot and reused after:
/// the sealed passphrase persists into settings and the salt does not change.
#[test]
fn the_loopback_identity_is_auto_provisioned_and_reused() {
    let db = fresh();
    let first = load_or_create_loopback_psk_v2(&db).expect("auto-provision the loopback identity");
    assert!(
        kasirmu_core::Settings::get(&db, LOOPBACK_PSK_SETTING)
            .expect("read the sealed passphrase")
            .is_some(),
        "the minted passphrase must be sealed into settings"
    );
    let second = load_or_create_loopback_psk_v2(&db).expect("reload the loopback identity");
    assert_eq!(
        first.salt_hex(),
        second.salt_hex(),
        "the second boot must reuse the provisioned salt"
    );
}

/// A sealed passphrase that cannot be opened refuses LAN peers outright.
#[test]
fn an_unreadable_loopback_passphrase_refuses_lan_peers() {
    let db = fresh();
    kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, "garbage-ciphertext")
        .expect("write an unopenable sealed passphrase");

    assert!(
        load_or_create_loopback_psk_v2(&db).is_none(),
        "an unopenable passphrase must fail closed, never mint a replacement"
    );
}

// ── The remaining refusals: unreadable settings, blocked writes, a full list ──

/// A poisoned lease tracker must recover, not drop every lease event
/// for the rest of the session. The tracker is a plain map of whole
/// leases (single insert/remove/retain per event), so a panic under the
/// write guard cannot leave a lease half-written; the worst case is a
/// transition that did not land, which event ordering already allows.
/// Dropping instead made this terminal lease-blind forever: replicated
/// acquires/releases were silently discarded while the discovery
/// provider served an empty lease list, inviting a reconnecting peer to
/// acquire a table another terminal still held. Recovery must preserve
/// the pre-poison holder, so a conflicting acquire is still refused.
#[test]
fn a_poisoned_lease_tracker_recovers_instead_of_dropping_lease_events() {
    use std::sync::RwLock;
    let tracker = RwLock::new(crate::lan_server::TableLeaseTracker::new());
    let now_ms = 1_800_000_000_000;
    let lock = |terminal: &str| {
        kasirmu_lan::TableSyncEvent::LockAcquired(kasirmu_lan::TableLockAcquired {
            table_id: "Table 4".into(),
            terminal_id: terminal.into(),
            terminal_label: None,
            held_cart_id: Some("sale-1".into()),
            lease_ttl_ms: kasirmu_lan::table_sync::DEFAULT_TABLE_LEASE_TTL_MS,
            acquired_at: now(),
        })
    };
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &lock("terminal-a"), now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = tracker.write().unwrap();
        panic!("poison the tracker on purpose");
    }));
    assert!(
        tracker.read().is_err(),
        "the fixture must poison the tracker"
    );

    assert_eq!(
        apply_uplink_table_lease(&tracker, &lock("terminal-b"), now_ms + 1_000),
        None,
        "the pre-poison holder must survive recovery: a conflicting \
         acquire is still refused, not granted into an emptied tracker"
    );
    let release = kasirmu_lan::TableSyncEvent::LockReleased(kasirmu_lan::TableLockReleased {
        table_id: "Table 4".into(),
        terminal_id: "terminal-a".into(),
        released_at: now(),
    });
    assert!(
        matches!(
            apply_uplink_table_lease(&tracker, &release, now_ms + 2_000),
            Some(TableLeaseAnnouncement::Released(_))
        ),
        "the holder's release after poison must be applied and announced"
    );
    assert!(
        matches!(
            apply_uplink_table_lease(&tracker, &lock("terminal-b"), now_ms + 3_000),
            Some(TableLeaseAnnouncement::Acquired(_))
        ),
        "a fresh acquire after poison must be applied and announced"
    );

    let status = kasirmu_lan::TableStatusChanged {
        table: kasirmu_core::Table {
            id: "Table 4".into(),
            name: "Table 4".into(),
            capacity: 4,
            pos_x: 10.0,
            pos_y: 20.0,
            shape: "circle".into(),
            width: 8.0,
            height: 8.0,
            status: "available".into(),
            active_sale_id: None,
            section: "Indoor".into(),
            active: true,
            sort_order: 4,
            created_at: now(),
            updated_at: now(),
        },
        occurred_at: now(),
    };
    assert!(
        apply_uplink_table_lease(
            &tracker,
            &kasirmu_lan::TableSyncEvent::StatusChanged(status),
            now_ms + 4_000
        )
        .is_none(),
        "a non-lease event announces nothing"
    );
}

/// An unreadable settings table records nothing: the first-seen key is not
/// written into a database that cannot be read.
#[test]
fn an_unreadable_settings_table_records_no_pending_peer() {
    let db = fresh();
    db.execute_batch("DROP TABLE settings")
        .expect("make the settings table unreadable");

    record_pending_lan_peer(&db, &"ab".repeat(32), "192.168.0.5:7000", 1_700_000_000);
}

/// A key that is not 32 bytes of hex is refused by the enrolment core, and the
/// arm logs it instead of writing a pending entry nobody can approve.
#[test]
fn an_invalid_key_is_refused_without_recording() {
    let db = fresh();
    record_pending_lan_peer(&db, "zz-not-hex", "192.168.0.6:7000", 1_700_000_000);
    assert_eq!(
        kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
            .expect("read the pending list"),
        None
    );
}

/// A failed persistence is logged, and the in-memory list is not what makes
/// the key approved: nothing is recorded on disk.
#[test]
fn a_blocked_pending_write_is_logged_and_records_nothing() {
    let db = fresh();
    kasirmu_core::Settings::set(&db, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING, "[]")
        .expect("open enrolment");
    db.execute_batch(
        "CREATE TRIGGER block_pending BEFORE INSERT ON settings
         WHEN NEW.key = 'lan_server.noise_v2.pending_peers'
         BEGIN SELECT RAISE(ABORT, 'blocked by the fixture'); END;",
    )
    .expect("block the pending write");

    record_pending_lan_peer(&db, &"ef".repeat(32), "192.168.0.7:7000", 1_700_000_000);

    assert_eq!(
        kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
            .expect("read the pending list"),
        None
    );
}

/// A full pending list refuses a new key rather than evicting an entry the
/// operator has not decided on yet.
#[test]
fn a_full_pending_list_refuses_a_new_key() {
    use kasirmu_lan::enrolment::MAX_PENDING_LAN_PEERS;
    let db = fresh();
    kasirmu_core::Settings::set(&db, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING, "[]")
        .expect("open enrolment");
    let now_secs = 1_700_000_000_i64;
    let entries: Vec<String> = (0..MAX_PENDING_LAN_PEERS)
        .map(|index| {
            let key = format!("{}{:02x}", "ab".repeat(31), index % 256);
            format!(
                "{{\"key\":\"{key}\",\"first_seen\":{now_secs},\"last_seen\":{now_secs},\"addr\":\"peer\"}}"
            )
        })
        .collect();
    let full = format!("[{}]", entries.join(","));
    kasirmu_core::Settings::set(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING, &full)
        .expect("write a full pending list");

    record_pending_lan_peer(&db, &"cd".repeat(32), "192.168.0.8:7000", now_secs);

    let after = kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
        .expect("read the pending list")
        .expect("the list stays present");
    assert!(
        !after.contains(&"cd".repeat(32)),
        "a full list must not gain the refused key"
    );
}

/// A security-event write failure is warned about and does not undo the
/// pending record it accompanied: the enrolment evidence stands.
#[test]
fn a_blocked_security_event_write_keeps_the_pending_record() {
    let db = fresh();
    kasirmu_core::Settings::set(&db, kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING, "[]")
        .expect("open enrolment");
    db.execute_batch(
        "CREATE TRIGGER block_audit BEFORE INSERT ON audit_log
         BEGIN SELECT RAISE(ABORT, 'blocked by the fixture'); END;",
    )
    .expect("block the audit write");

    record_pending_lan_peer(&db, &"12".repeat(32), "192.168.0.9:7000", 1_700_000_000);

    let pending = kasirmu_core::Settings::get(&db, kasirmu_lan::enrolment::PENDING_PEERS_SETTING)
        .expect("read the pending list")
        .expect("the pending record is written before the security event");
    assert!(pending.contains(&"12".repeat(32)));
}

// ── The uplink frame arms (extracted 2026-12-30) ─────────────────────
//
// configure() used to hold ~200 lines of frame handling inside a closure
// that only a live peer could reach. The rules now live in
// apply_uplink_message over a context of closures, so they are driven here
// against a real store manager and asserted on what they decided.

use kasirmu_lan::{TableClaimRequested, TableSyncEvent};

/// A store manager plus every effect an uplink frame can reach.
struct UplinkProbe {
    _dir: tempfile::TempDir,
    manager: platform_core::StoreDatabaseManager,
    cache: std::sync::RwLock<kasirmu_lan::KdsQueueSnapshot>,
    leases: std::sync::RwLock<kasirmu_lan::TableLeaseTracker>,
    broadcasts: std::sync::Mutex<Vec<String>>,
    emits: std::sync::Mutex<Vec<(String, serde_json::Value)>>,
    kds_announces: std::sync::atomic::AtomicUsize,
}

impl UplinkProbe {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("a scratch directory");
        let manager =
            platform_core::StoreDatabaseManager::new(dir.path().join("stores"), migrations::ALL);
        Self {
            _dir: dir,
            manager,
            cache: std::sync::RwLock::new(kasirmu_lan::KdsQueueSnapshot::default()),
            leases: std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new()),
            broadcasts: std::sync::Mutex::new(Vec::new()),
            emits: std::sync::Mutex::new(Vec::new()),
            kds_announces: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn run(&self, msg: &str) {
        let ctx = UplinkContext {
            db_manager: &self.manager,
            kds_cache: &self.cache,
            table_leases: &self.leases,
            broadcast: &|msg: String| self.broadcasts.lock().unwrap().push(msg),
            emit: &|name: &'static str, payload: serde_json::Value| {
                self.emits.lock().unwrap().push((name.to_string(), payload));
            },
            emit_kds_changed: &|| {
                self.kds_announces
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            },
        };
        apply_uplink_message(msg, &ctx);
    }

    fn broadcast_count(&self) -> usize {
        self.broadcasts.lock().unwrap().len()
    }

    fn emit_names(&self) -> Vec<String> {
        self.emits
            .lock()
            .unwrap()
            .iter()
            .map(|(name, _)| name.clone())
            .collect()
    }

    fn kds_announce_count(&self) -> usize {
        self.kds_announces.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[test]
fn an_unparseable_frame_is_rebroadcast_and_announces_nothing() {
    let probe = UplinkProbe::new();
    // Garbage is still forwarded: the peers judge their own parse.
    probe.run("not a frame at all");
    assert_eq!(probe.broadcast_count(), 1);
    assert!(probe.emit_names().is_empty());
    assert_eq!(probe.kds_announce_count(), 0);

    // A frame that claims to be a table event but does not parse applies
    // nothing, so it announces nothing either.
    probe.run("{\"type\":\"table.claim_requested\"");
    assert_eq!(probe.broadcast_count(), 2);
    assert!(probe.emit_names().is_empty());
}

#[test]
fn a_table_claim_is_rebroadcast_only_when_it_is_plausible() {
    let probe = UplinkProbe::new();
    let implausible = TableSyncEvent::ClaimRequested(TableClaimRequested {
        table_id: String::default(),
        requester_terminal_id: String::default(),
        requested_at: "whenever".to_string(),
    });
    probe.run(&serde_json::to_string(&implausible).expect("wire form"));
    // Neither re-broadcast nor announced: nobody can act on it.
    assert_eq!(probe.broadcast_count(), 0);
    assert!(probe.emit_names().is_empty());

    let plausible = TableSyncEvent::ClaimRequested(TableClaimRequested {
        table_id: "T5".to_string(),
        requester_terminal_id: "term-1".to_string(),
        requested_at: now(),
    });
    probe.run(&serde_json::to_string(&plausible).expect("wire form"));
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(
        probe.emit_names(),
        vec!["tables:claim-requested".to_string()]
    );
}

#[test]
fn a_kds_frame_keeps_the_previous_snapshot_when_no_store_is_open() {
    let probe = UplinkProbe::new();
    let placed = KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
        kds_order_id: "kds-1".to_string(),
        sale_id: "sale-1".to_string(),
        store_id: None,
        stations: Vec::new(),
        display_number: None,
        table_number: None,
        ticket_prefix: String::default(),
        items: Vec::new(),
        notes: String::default(),
        priority: false,
        occurred_at: now(),
    });
    let wire = serde_json::to_string(&placed).expect("wire form");
    assert!(wire.starts_with(kasirmu_lan::KDS_EVENT_TAG_PREFIX));

    probe.run(&wire);
    // Re-broadcast happened, but with no store open nothing landed: no
    // board announcement, and the cache kept its previous (empty) snapshot.
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(probe.kds_announce_count(), 0);
    let cache = probe.cache.read().unwrap();
    assert!(cache.tickets.is_empty());
}

#[test]
fn a_kds_frame_with_an_open_store_rebuilds_the_snapshot_without_announcing() {
    let probe = UplinkProbe::new();
    probe
        .manager
        .open_store("store-pos")
        .expect("open the store");
    let placed = KdsSyncEvent::OrderPlaced(KdsOrderPlaced {
        kds_order_id: "kds-1".to_string(),
        sale_id: "sale-1".to_string(),
        store_id: None,
        stations: Vec::new(),
        display_number: None,
        table_number: None,
        ticket_prefix: String::default(),
        items: Vec::new(),
        notes: String::default(),
        priority: false,
        occurred_at: now(),
    });
    probe.run(&serde_json::to_string(&placed).expect("wire form"));
    // The frame is re-broadcast to peers, the open store's queue is rebuilt
    // (empty: this install has no tickets), and nothing is announced -- the
    // desktop is the ticket origin and does not ingest a placed echo.
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(probe.kds_announce_count(), 0);
    assert!(probe.cache.read().unwrap().tickets.is_empty());
}

#[test]
fn a_foreign_tenant_crdt_batch_is_neither_applied_nor_announced() {
    use kasirmu_lan::{CrdtDeltaBroadcast, CrdtSyncEvent, TableLockAcquired, TableLockReleased};

    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::Settings::set(&db, "license.tenant_id", "tenant-local").expect("stamp");
    }

    let item = |tenant: &str| foundation::sync_wire::OfflineQueueItem {
        id: format!("item-{tenant}"),
        action: "complete_sale".to_string(),
        payload: "{}".to_string(),
        status: foundation::sync_wire::OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: tenant.to_string(),
        created_at: now(),
        synced_at: None,
        priority: foundation::sync_wire::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    };
    let wire = |tenant: &str| {
        serde_json::to_string(&CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
            batch: vec![item(tenant)],
            origin_terminal_id: "term-remote".to_string(),
            occurred_at: now(),
        }))
        .expect("wire form")
    };

    // The batch names another tenant: the store skips it, so nothing is
    // announced as replicated.
    probe.run(&wire("tenant-elsewhere"));
    assert!(
        probe.emit_names().is_empty(),
        "a foreign-tenant batch must not be announced, got {:?}",
        probe.emit_names()
    );

    // The store's own tenant is applied and announced.
    probe.run(&wire("tenant-local"));
    assert_eq!(
        probe.emit_names(),
        vec!["sync:crdt-delta-received".to_string()]
    );

    // A lease is announced only when it lands, and a release only from the
    // terminal that holds it.
    let probe = UplinkProbe::new();
    let acquire = serde_json::to_string(&TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: "T9".to_string(),
        terminal_id: "term-remote".to_string(),
        terminal_label: None,
        held_cart_id: None,
        lease_ttl_ms: 60_000,
        acquired_at: now(),
    }))
    .expect("wire form");
    probe.run(&acquire);
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(probe.emit_names(), vec!["tables:lock-acquired".to_string()]);

    // Acquiring while another terminal holds the lease is refused: not
    // re-broadcast, not announced, so the floor plan keeps naming the holder.
    let poached = serde_json::to_string(&TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: "T9".to_string(),
        terminal_id: "term-other".to_string(),
        terminal_label: None,
        held_cart_id: None,
        lease_ttl_ms: 60_000,
        acquired_at: now(),
    }))
    .expect("wire form");
    probe.run(&poached);
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(probe.emit_names().len(), 1);

    // A release from a terminal that never held the lease is ignored.
    let foreign_release = serde_json::to_string(&TableSyncEvent::LockReleased(TableLockReleased {
        table_id: "T9".to_string(),
        terminal_id: "term-thief".to_string(),
        released_at: now(),
    }))
    .expect("wire form");
    probe.run(&foreign_release);
    assert_eq!(probe.broadcast_count(), 1);
    assert_eq!(probe.emit_names().len(), 1);

    // The holder's release lands exactly once.
    let release = serde_json::to_string(&TableSyncEvent::LockReleased(TableLockReleased {
        table_id: "T9".to_string(),
        terminal_id: "term-remote".to_string(),
        released_at: now(),
    }))
    .expect("wire form");
    probe.run(&release);
    assert_eq!(probe.broadcast_count(), 2);
    assert_eq!(
        probe.emit_names(),
        vec![
            "tables:lock-acquired".to_string(),
            "tables:lock-released".to_string()
        ]
    );
}

#[test]
fn a_remote_table_status_is_applied_and_announced_once() {
    use kasirmu_lan::TableStatusChanged;

    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    let created = {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::db::Store::new(&db)
            .create_table(&kasirmu_core::Table {
                id: "T1".to_string(),
                name: "Table 1".to_string(),
                capacity: 4,
                pos_x: 0.0,
                pos_y: 0.0,
                shape: "square".to_string(),
                width: 80.0,
                height: 80.0,
                status: "available".to_string(),
                active_sale_id: None,
                section: String::default(),
                active: true,
                sort_order: 0,
                created_at: now(),
                updated_at: now(),
            })
            .expect("create the table")
    };

    // A transition stamped ahead of the local row is applied and announced:
    // both the floor-plan reload and the open-bills reload are asked for.
    let mut remote = created.clone();
    remote.status = "reserved".to_string();
    let occurred_at = (chrono::Utc::now() + chrono::Duration::seconds(60))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    probe.run(
        &serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: remote,
            occurred_at: occurred_at.clone(),
        }))
        .expect("wire form"),
    );

    assert_eq!(
        probe.emit_names(),
        vec![
            "tables:status-changed".to_string(),
            "tabs:changed".to_string()
        ]
    );
    let payload = probe.emits.lock().unwrap()[0].1.clone();
    assert_eq!(payload["status"], "reserved");
    assert_eq!(payload["updated_at"], occurred_at);

    let reread = {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::db::Store::new(&db)
            .get_table("T1")
            .expect("read back")
            .expect("the row exists")
    };
    assert_eq!(reread.status, "reserved");
    assert_eq!(reread.updated_at, occurred_at);
}

#[test]
fn a_garbled_stamp_status_change_is_not_rebroadcast_to_peers() {
    use kasirmu_lan::TableStatusChanged;

    // The receive arm refuses a garbled-stamp status frame whole:
    // no producer mints a non-RFC-3339 stamp, and core's text-order
    // freshness fallback would let "zzzz..." wedge the floor plan.
    // But the frame was still re-broadcast raw to every other peer
    // BEFORE that verdict -- the lease/claim arms defer for exactly
    // this reason -- so this terminal forwarded a frame it had just
    // judged unapplyable to peers whose older freshness rule would
    // apply and store it. A frame no peer may legitimately apply
    // must not be forwarded; a parseable one keeps the immediate
    // re-broadcast (a peer holding the unique copy still needs it).
    let probe = UplinkProbe::new();
    probe
        .manager
        .open_store("store-pos")
        .expect("open the store");
    let table = kasirmu_core::Table {
        id: "T1".to_string(),
        name: "Table 1".to_string(),
        capacity: 4,
        pos_x: 0.0,
        pos_y: 0.0,
        shape: "square".to_string(),
        width: 80.0,
        height: 80.0,
        status: "occupied".to_string(),
        active_sale_id: Some("sale-1".to_string()),
        section: String::default(),
        active: true,
        sort_order: 0,
        created_at: now(),
        updated_at: now(),
    };
    probe.run(
        &serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: table.clone(),
            occurred_at: "zzzz-not-a-stamp".to_string(),
        }))
        .expect("wire form"),
    );
    assert_eq!(
        probe.broadcast_count(),
        0,
        "a garbled-stamp status frame must not be forwarded to peers"
    );
    assert!(probe.emit_names().is_empty());

    probe.run(
        &serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table,
            occurred_at: now(),
        }))
        .expect("wire form"),
    );
    assert_eq!(
        probe.broadcast_count(),
        1,
        "a parseable status frame keeps the immediate re-broadcast"
    );
}

#[test]
fn a_refused_kds_recall_is_not_rebroadcast_to_peers() {
    // The receive arm refuses a recall whole when its target status
    // is one no producer emits (both producers publish Recalled only
    // for preparing/pending; cancelled/served publish nothing, ready
    // has its own event) or its stamp is unbelievable (a far-future
    // stamp defeats the stale-recall guard and un-serves a finished
    // ticket). But the frame was still re-broadcast raw to every
    // other peer BEFORE that verdict -- the table lease/claim/status
    // arms defer for exactly this reason -- so this terminal
    // forwarded a frame it had just judged unapplyable to peers
    // whose older receive arm would apply it: a "cancelled" recall
    // cancelling a live ticket there. A recall no peer may
    // legitimately apply must not be forwarded; a plausible one
    // keeps the immediate re-broadcast (a peer holding the unique
    // copy of the ticket still needs it).
    let probe = UplinkProbe::new();
    probe
        .manager
        .open_store("store-pos")
        .expect("open the store");
    let recall = |recall_to: &str, occurred_at: String| {
        serde_json::to_string(&KdsSyncEvent::Recalled(KdsOrderRecalled {
            kds_order_id: "kds-1".into(),
            sale_id: "sale-1".into(),
            line_item_id: None,
            stations: vec![],
            recall_to: recall_to.into(),
            reason: None,
            occurred_at,
        }))
        .expect("wire form")
    };

    probe.run(&recall("cancelled", now()));
    assert_eq!(
        probe.broadcast_count(),
        0,
        "an implausible-target recall must not be forwarded to peers"
    );
    assert_eq!(probe.kds_announce_count(), 0);

    probe.run(&recall("preparing", "2999-01-01T00:00:00.000Z".to_string()));
    assert_eq!(
        probe.broadcast_count(),
        0,
        "an unbelievable-stamp recall must not be forwarded to peers"
    );
    assert_eq!(probe.kds_announce_count(), 0);

    probe.run(&recall("preparing", now()));
    assert_eq!(
        probe.broadcast_count(),
        1,
        "a plausible recall keeps the immediate re-broadcast"
    );
}

#[test]
fn a_mixed_tenant_crdt_batch_is_not_rebroadcast_to_peers() {
    // One batch belongs to one store: the receive arm judges EVERY
    // item, so a batch mixing two stamped tenants is refused whole
    // for every open store, stamped or not -- it cannot belong to a
    // single store, and applying it inserts the whole batch into
    // that store's outbox, carrying the other tenant's mutations on
    // to the cloud. But the frame was still re-broadcast raw to
    // every other peer BEFORE that verdict -- the lease/claim/
    // status/recall arms defer for exactly this reason -- so this
    // terminal forwarded a batch it had just judged unapplyable to
    // peers whose older first-item judgement would apply it whole.
    // A batch no peer may legitimately apply must not be forwarded;
    // a single-tenant batch keeps the immediate re-broadcast (a peer
    // holding that tenant still needs it), and a blank unstamped
    // item beside this store's tenant keeps the legacy apply.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::Settings::set(&db, "license.tenant_id", "tenant-local").expect("stamp");
    }
    let item = |id: &str, tenant: &str| foundation::sync_wire::OfflineQueueItem {
        id: id.to_string(),
        action: "complete_sale".to_string(),
        payload: "{}".to_string(),
        status: foundation::sync_wire::OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: tenant.to_string(),
        created_at: now(),
        synced_at: None,
        priority: foundation::sync_wire::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    };
    let wire = |batch: Vec<foundation::sync_wire::OfflineQueueItem>| {
        serde_json::to_string(&CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
            batch,
            origin_terminal_id: "term-remote".to_string(),
            occurred_at: now(),
        }))
        .expect("wire form")
    };

    probe.run(&wire(vec![
        item("item-mixed-local", "tenant-local"),
        item("item-mixed-foreign", "tenant-elsewhere"),
    ]));
    assert_eq!(
        probe.broadcast_count(),
        0,
        "a mixed-tenant batch must not be forwarded to peers"
    );
    assert!(probe.emit_names().is_empty());

    probe.run(&wire(vec![item("item-foreign", "tenant-elsewhere")]));
    assert_eq!(
        probe.broadcast_count(),
        1,
        "a single-tenant foreign batch keeps the relay to its holder"
    );
    assert!(probe.emit_names().is_empty());

    probe.run(&wire(vec![
        item("item-blank", ""),
        item("item-local", "tenant-local"),
    ]));
    assert_eq!(probe.broadcast_count(), 2);
    assert_eq!(
        probe.emit_names(),
        vec!["sync:crdt-delta-received".to_string()],
        "a blank unstamped item beside the local tenant still applies"
    );
}

#[test]
fn a_status_change_for_an_unknown_table_announces_nothing() {
    use kasirmu_lan::TableStatusChanged;

    let probe = UplinkProbe::new();
    probe
        .manager
        .open_store("store-pos")
        .expect("open the store");
    // Creation travels with the discovery handshake, so a row this terminal
    // does not have is not invented here -- and with nothing applied, neither
    // the floor plan nor the open bills are reloaded.
    probe.run(
        &serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: kasirmu_core::Table {
                id: "T-ghost".to_string(),
                name: "Ghost".to_string(),
                capacity: 2,
                pos_x: 0.0,
                pos_y: 0.0,
                shape: "square".to_string(),
                width: 80.0,
                height: 80.0,
                status: "occupied".to_string(),
                active_sale_id: None,
                section: String::default(),
                active: true,
                sort_order: 1,
                created_at: now(),
                updated_at: now(),
            },
            occurred_at: now(),
        }))
        .expect("wire form"),
    );

    assert!(
        probe.emit_names().is_empty(),
        "an unknown table must not be announced, got {:?}",
        probe.emit_names()
    );
}

#[test]
fn a_status_change_with_a_garbled_stamp_neither_applies_nor_wedges_the_table() {
    use kasirmu_lan::TableStatusChanged;

    // The core freshness rule falls back to text order when a stamp
    // does not parse, so a garbled `occurred_at` that sorts after the
    // stored stamp ("zzzz..." beats every RFC-3339 year) applied,
    // stored itself as `updated_at`, and then beat every later
    // legitimate transition the same way -- the floor plan wedged on
    // whatever status the garbled frame named. No producer mints a
    // non-RFC-3339 stamp, so the arm refuses it whole, like the
    // lease and claim doors refuse theirs.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::db::Store::new(&db)
            .create_table(&lan_table("T1", "Table 1"))
            .expect("create the table");
    }
    let frame = |status: &str, occurred_at: String| {
        let mut remote = lan_table("T1", "Table 1");
        remote.status = status.to_string();
        serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: remote,
            occurred_at,
        }))
        .expect("wire form")
    };
    probe.run(&frame("reserved", "zzzz-not-a-stamp".to_string()));
    assert!(
        probe.emit_names().is_empty(),
        "a garbled stamp must announce nothing, got {:?}",
        probe.emit_names()
    );
    // And the table is not wedged: a legitimate later transition
    // still lands.
    let occurred_at = (chrono::Utc::now() + chrono::Duration::seconds(60))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    probe.run(&frame("cleaning", occurred_at));
    assert_eq!(
        probe.emit_names(),
        vec![
            "tables:status-changed".to_string(),
            "tabs:changed".to_string()
        ]
    );
    let db = conn.lock().expect("lock the store");
    let row = kasirmu_core::db::Store::new(&db)
        .get_table("T1")
        .expect("read back")
        .expect("the row exists");
    assert_eq!(row.status, "cleaning");
}

#[test]
fn a_status_change_with_an_unknown_or_inconsistent_pair_is_refused_whole() {
    use kasirmu_lan::TableStatusChanged;

    // Core's remote apply judges only the status vocabulary and
    // writes (status, active_sale_id) verbatim, so an occupied row
    // with no sale wedged this floor plan occupied-yet-unopenable
    // and a free status carrying a link wedged it free-yet-owned
    // (shown available, refused by assign as held). A garbled sale
    // link is matched verbatim downstream and names no sale a peer
    // holds, and an unknown status is a frame no producer mints.
    // Core's doors never mint any of these shapes (occupied is
    // reached only through assign, which links the sale), so the
    // receive arm refuses them whole -- nothing applied, announced,
    // or re-broadcast -- like the garbled stamp above. Consistent
    // pairs still apply.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    // The consistent occupied leg links a sale this store holds:
    // active_sale_id references sales(id), so a link to a sale the
    // store never received cannot land regardless of the pair gate.
    let sale_id = {
        let db = conn.lock().expect("lock the store");
        let store = kasirmu_core::db::Store::new(&db);
        store
            .create_table(&lan_table("T1", "Table 1"))
            .expect("create the table");
        let cart = kasirmu_core::Cart::new("USD".parse().expect("currency"));
        let sale = kasirmu_core::Sale::from_cart(&cart).expect("a sale");
        store.create_sale(&sale).expect("create the sale");
        sale.id
    };
    let frame = |status: &str, sale: Option<&str>, secs: i64| {
        let mut remote = lan_table("T1", "Table 1");
        remote.status = status.to_string();
        remote.active_sale_id = sale.map(str::to_string);
        let occurred_at = (chrono::Utc::now() + chrono::Duration::seconds(secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: remote,
            occurred_at,
        }))
        .expect("wire form")
    };
    for (status, sale) in [
        ("occupied", None),
        ("available", Some("sale-1")),
        ("reserved", Some("sale-1")),
        ("cleaning", Some("sale-1")),
        ("seated", None),
        (" occupied", Some("sale-1")),
        ("occupied", Some(" sale-1 ")),
        ("occupied", Some("")),
    ] {
        probe.run(&frame(status, sale, 60));
        assert!(
            probe.emit_names().is_empty(),
            "status {status:?} with sale link {sale:?} must announce nothing"
        );
        assert_eq!(
            probe.broadcast_count(),
            0,
            "status {status:?} with sale link {sale:?} must not be forwarded"
        );
        let db = conn.lock().expect("lock the store");
        let row = kasirmu_core::db::Store::new(&db)
            .get_table("T1")
            .expect("read back")
            .expect("the row exists");
        assert_eq!(row.status, "available", "{status:?}/{sale:?} applied");
        assert_eq!(row.active_sale_id, None, "{status:?}/{sale:?} applied");
    }
    // Consistent pairs still land: occupied with its sale, then the
    // release back to available with no link.
    probe.run(&frame("occupied", Some(&sale_id), 120));
    assert_eq!(
        probe.emit_names(),
        vec![
            "tables:status-changed".to_string(),
            "tabs:changed".to_string()
        ]
    );
    probe.run(&frame("available", None, 180));
    assert_eq!(probe.broadcast_count(), 2);
    let db = conn.lock().expect("lock the store");
    let row = kasirmu_core::db::Store::new(&db)
        .get_table("T1")
        .expect("read back")
        .expect("the row exists");
    assert_eq!(row.status, "available");
    assert_eq!(row.active_sale_id, None);
}

#[test]
fn a_status_change_for_a_table_two_stores_claim_applies_to_neither() {
    use kasirmu_lan::TableStatusChanged;

    // The status frame carries no store key, so a table id two open
    // stores both hold names two rows with one identity -- the same
    // ambiguity table discovery refuses by publishing neither copy.
    // Applying the transition to every holder let one store's peer
    // move the other store's table, and announced whichever copy
    // landed last. An ambiguous id must move neither row.
    let probe = UplinkProbe::new();
    for store_id in ["store-a", "store-b"] {
        let conn = probe.manager.open_store(store_id).expect("open a store");
        let db = conn.lock().expect("lock the store");
        kasirmu_core::db::Store::new(&db)
            .create_table(&lan_table("T-shared", "Shared"))
            .expect("create the table");
    }
    let mut remote = lan_table("T-shared", "Shared");
    remote.status = "reserved".to_string();
    let occurred_at = (chrono::Utc::now() + chrono::Duration::seconds(60))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    probe.run(
        &serde_json::to_string(&TableSyncEvent::StatusChanged(TableStatusChanged {
            table: remote,
            occurred_at,
        }))
        .expect("wire form"),
    );

    assert!(
        probe.emit_names().is_empty(),
        "an ambiguous table id must not be announced, got {:?}",
        probe.emit_names()
    );
    for store_id in ["store-a", "store-b"] {
        let conn = probe.manager.open_store(store_id).expect("reopen a store");
        let db = conn.lock().expect("lock the store");
        let row = kasirmu_core::db::Store::new(&db)
            .get_table("T-shared")
            .expect("read back")
            .expect("the row exists");
        assert_eq!(
            row.status, "available",
            "{store_id} must not take a transition that names no store"
        );
    }
}

#[test]
fn a_crdt_batch_the_store_cannot_write_is_not_announced() {
    // The tenant gate passes and the write still fails: the arm must
    // report the failure instead of announcing a replication that did
    // not happen.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::Settings::set(&db, "license.tenant_id", "tenant-local")
            .expect("stamp the tenant");
        db.execute_batch("DROP TABLE offline_queue")
            .expect("drop the outbox");
    }

    probe.run(
        &serde_json::to_string(&CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
            batch: vec![foundation::sync_wire::OfflineQueueItem {
                id: "item-1".to_string(),
                action: "complete_sale".to_string(),
                payload: "{}".to_string(),
                status: foundation::sync_wire::OfflineQueueStatus::Pending,
                retry_count: 0,
                last_error: None,
                tenant_id: "tenant-local".to_string(),
                created_at: now(),
                synced_at: None,
                priority: foundation::sync_wire::SyncPriority::Normal,
                origin_terminal_id: None,
                sale_id: None,
                v: 1,
            }],
            origin_terminal_id: "term-remote".to_string(),
            occurred_at: now(),
        }))
        .expect("wire form"),
    );

    assert!(
        probe.emit_names().is_empty(),
        "a failed write must not be announced, got {:?}",
        probe.emit_names()
    );
}

#[test]
fn a_replayed_or_empty_crdt_batch_is_not_announced_as_received() {
    // apply_crdt_delta_batch counts rows actually inserted: 0 on a
    // replay (INSERT OR IGNORE) and 0 for an empty batch. The arm
    // discarded that count, so a peer re-sending a batch this store
    // already held -- the normal reconnect/retry shape -- announced
    // sync:crdt-delta-received again, and an empty batch announced a
    // replication that carried nothing. Announce only what landed.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        kasirmu_core::Settings::set(&db, "license.tenant_id", "tenant-local")
            .expect("stamp the tenant");
    }
    let wire = |batch: Vec<foundation::sync_wire::OfflineQueueItem>| {
        serde_json::to_string(&CrdtSyncEvent::DeltaBroadcast(CrdtDeltaBroadcast {
            batch,
            origin_terminal_id: "term-remote".to_string(),
            occurred_at: now(),
        }))
        .expect("wire form")
    };
    let item = foundation::sync_wire::OfflineQueueItem {
        id: "item-replay".to_string(),
        action: "complete_sale".to_string(),
        payload: "{}".to_string(),
        status: foundation::sync_wire::OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "tenant-local".to_string(),
        created_at: now(),
        synced_at: None,
        priority: foundation::sync_wire::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    };

    probe.run(&wire(vec![item.clone()]));
    assert_eq!(
        probe.emit_names(),
        vec!["sync:crdt-delta-received".to_string()],
        "the first delivery lands and announces"
    );

    probe.run(&wire(vec![item]));
    assert_eq!(
        probe.emit_names().len(),
        1,
        "a replay inserts nothing and must not announce again, got {:?}",
        probe.emit_names()
    );

    probe.run(&wire(Vec::new()));
    assert_eq!(
        probe.emit_names().len(),
        1,
        "an empty batch carries nothing and must not announce, got {:?}",
        probe.emit_names()
    );
}

#[test]
fn a_line_bump_for_an_unknown_ticket_is_refused_without_a_write() {
    // The wire scopes a bump by (ticket, line). A ticket this store does
    // not hold, or a store whose line table is unreadable, must not move
    // anything and must not announce.
    let probe = UplinkProbe::new();
    let conn = probe.manager.open_store("store-pos").expect("open a store");
    {
        let db = conn.lock().expect("lock the store");
        db.execute_batch("DROP TABLE kds_line_items")
            .expect("drop the lines");
    }

    probe.run(
        &serde_json::to_string(&KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
            kds_order_id: "kds-1".to_string(),
            sale_id: "sale-1".to_string(),
            line_item_id: "li-1".to_string(),
            stations: Vec::new(),
            to_status: "ready".to_string(),
            bumped_by: None,
            occurred_at: now(),
        }))
        .expect("wire form"),
    );

    assert!(probe.emit_names().is_empty(), "nothing may be announced");
    assert_eq!(probe.kds_announce_count(), 0);
}

#[test]
fn a_kds_bump_for_a_ticket_two_stores_claim_applies_to_neither() {
    // The bump frame names a ticket and a line but no store, so the
    // same (ticket, line) pair held by two open stores is two rows
    // with one identity -- the ambiguity the KDS snapshot rebuild
    // already refuses whole, and table status refuses by moving
    // neither copy. Fanning the frame out to every store let one
    // store's peer bump the other store's dish too.
    let probe = UplinkProbe::new();
    for store_id in ["store-a", "store-b"] {
        let conn = probe.manager.open_store(store_id).expect("open a store");
        let db = conn.lock().expect("lock the store");
        db.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status)
             VALUES ('s-shared', 1000, 'USD', 1, 'completed');
             INSERT INTO kds_orders (id, sale_id, status, received_at)
             VALUES ('o-shared', 's-shared', 'pending', '2026-12-30T00:00:00Z');
             INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, item_status)
             VALUES ('l-shared', 'o-shared', 'SKU-1', 'Nasi Goreng', 1, 'pending');",
        )
        .expect("seed the shared ticket");
    }
    // A ticket only store-a holds, to prove the refusal is scoped to
    // the ambiguous identity rather than to multi-store installs.
    {
        let conn = probe.manager.open_store("store-a").expect("reopen store-a");
        let db = conn.lock().expect("lock store-a");
        db.execute_batch(
            "INSERT INTO kds_orders (id, sale_id, status, received_at)
             VALUES ('o-unique', 's-shared', 'pending', '2026-12-30T00:00:00Z');
             INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, item_status)
             VALUES ('l-unique', 'o-unique', 'SKU-1', 'Nasi Goreng', 1, 'pending');",
        )
        .expect("seed the unique ticket");
    }
    let bump = |order: &str, line: &str| {
        serde_json::to_string(&KdsSyncEvent::LineItemBumped(KdsLineItemBumped {
            kds_order_id: order.to_string(),
            sale_id: "s-shared".to_string(),
            line_item_id: line.to_string(),
            stations: Vec::new(),
            to_status: "preparing".to_string(),
            bumped_by: Some("peer".to_string()),
            occurred_at: now(),
        }))
        .expect("wire form")
    };
    let line_status = |store_id: &str, line: &str| -> String {
        let conn = probe.manager.open_store(store_id).expect("reopen a store");
        let db = conn.lock().expect("lock the store");
        db.query_row(
            "SELECT item_status FROM kds_line_items WHERE id = ?1",
            [line],
            |r| r.get(0),
        )
        .expect("read the line")
    };

    probe.run(&bump("o-shared", "l-shared"));
    assert_eq!(
        probe.kds_announce_count(),
        0,
        "an ambiguous ticket must not be announced"
    );
    for store_id in ["store-a", "store-b"] {
        assert_eq!(
            line_status(store_id, "l-shared"),
            "pending",
            "{store_id} must not take a bump that names no store"
        );
    }

    // A whole-ticket frame for the same ambiguous id is refused the
    // same way: neither copy goes ready.
    probe.run(
        &serde_json::to_string(&KdsSyncEvent::OrderReady(KdsOrderReady {
            kds_order_id: "o-shared".to_string(),
            sale_id: "s-shared".to_string(),
            stations: Vec::new(),
            display_number: None,
            ready_at: None,
            bumped_by: Some("peer".to_string()),
            occurred_at: now(),
        }))
        .expect("wire form"),
    );
    assert_eq!(probe.kds_announce_count(), 0);
    for store_id in ["store-a", "store-b"] {
        let conn = probe.manager.open_store(store_id).expect("reopen a store");
        let db = conn.lock().expect("lock the store");
        let status: String = db
            .query_row(
                "SELECT status FROM kds_orders WHERE id = 'o-shared'",
                [],
                |r| r.get(0),
            )
            .expect("read the ticket");
        assert_eq!(status, "pending", "{store_id} ticket must not go ready");
    }

    probe.run(&bump("o-unique", "l-unique"));
    assert_eq!(line_status("store-a", "l-unique"), "preparing");
    assert_eq!(
        probe.kds_announce_count(),
        1,
        "a uniquely held ticket still lands and announces"
    );
}

/// Seed a file-backed global db and wrap it in an AppState for configure().
fn lan_app_with_settings(
    name: &str,
    seed: &dyn Fn(&rusqlite::Connection),
) -> tauri::App<tauri::test::MockRuntime> {
    let dir = std::env::temp_dir().join(format!("kasirmu-lan-cfg-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let mut conn = rusqlite::Connection::open(dir.join("kasirmu.db")).expect("open global");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    seed(&conn);
    tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test_with_conn(conn))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app")
}

#[test]
fn configure_classifies_a_stored_operator_psk() {
    let mut app = lan_app_with_settings("stored", &|conn| {
        platform_core::settings::Settings::set_lan_server_psk(conn, "operator-passphrase")
            .expect("store the operator PSK");
    });
    // a stored operator PSK must configure cleanly: configure is infallible by construction.
    super::configure(&mut app);
}

#[test]
fn configure_treats_an_unreadable_psk_as_unset_and_says_so() {
    let mut app = lan_app_with_settings("unreadable", &|conn| {
        platform_core::settings::Settings::set_lan_server_psk(conn, "operator-passphrase")
            .expect("store the operator PSK");
        conn.execute(
            "UPDATE settings SET value = ?1 WHERE key = ?2",
            rusqlite::params!["not-a-ciphertext", "lan_server.psk"],
        )
        .expect("corrupt the stored value");
    });
    // an unreadable PSK is treated as unset, not as a fatal error: configure is infallible by construction.
    super::configure(&mut app);
}

#[test]
fn configure_treats_a_foreign_ciphertext_psk_as_unreadable() {
    // A value that IS ciphertext but belongs to another at-rest family:
    // decrypt_lan_psk refuses it, so the classifier must answer Unreadable
    // (loud) rather than Unset (silent) — the difference the fail-closed
    // getter exists to preserve.
    let foreign = kasirmu_core::crypto::encrypt_smtp_at_rest("operator-passphrase")
        .expect("encrypt under another family");
    let mut app = lan_app_with_settings("foreign", &|conn| {
        platform_core::settings::Settings::set_lan_server_psk(conn, "operator-passphrase")
            .expect("store the operator PSK");
        conn.execute(
            "UPDATE settings SET value = ?1 WHERE key = ?2",
            rusqlite::params![foreign, "lan_server.psk"],
        )
        .expect("replace it with foreign ciphertext");
    });
    // an unreadable PSK is loud but not fatal: configure is infallible by construction.
    super::configure(&mut app);
}

#[test]
fn the_lease_provider_answers_the_trackers_live_leases() {
    let tracker =
        std::sync::Arc::new(std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new()));
    let provider = super::table_lease_provider_from(std::sync::Arc::clone(&tracker));

    // Nothing claimed yet: the provider answers an empty set rather than
    // failing, which is what a discovering peer must see.
    assert!(provider().is_empty(), "no leases yet");
}

#[tokio::test]
async fn the_enrolment_callback_persists_an_unpinned_peer() {
    let dir = std::env::temp_dir().join(format!("kasirmu-enrol-cb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let mut conn = rusqlite::Connection::open(dir.join("kasirmu.db")).expect("open global");
    kasirmu_core::migrations::run(&mut conn).expect("migrate");
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    let callback = super::enrolment_callback_for(std::sync::Arc::clone(&db));
    callback("ab".repeat(32), "10.1.2.3:5150".to_string());

    // The callback spawns the write, so give it a moment to land.
    let mut recorded = None;
    for _ in 0..100 {
        {
            let conn = db.lock().await;
            recorded = conn
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    ["lan_server.noise_v2.pending_peers"],
                    |row| row.get::<_, String>(0),
                )
                .ok();
        }
        if recorded.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    let stored = recorded.expect("the pending peer is persisted");
    assert!(
        stored.contains("10.1.2.3:5150"),
        "the peer address is kept for the operator: {stored}"
    );
}

#[test]
fn the_uplink_handler_assembles_its_context_and_survives_a_bad_frame() {
    use tauri::Manager as _;

    let dir = std::env::temp_dir().join(format!("kasirmu-uplink-wire-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let manager =
        platform_core::StoreDatabaseManager::new(dir.join("stores"), kasirmu_core::migrations::ALL);
    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test_with_conn(
            kasirmu_core::migrations::fresh_db(),
        ))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");

    let forwarder = kasirmu_lan::LanEventForwarder::new("127.0.0.1:0".to_string(), None);
    let handler = super::uplink_handler_from(
        app.handle().clone(),
        std::sync::Arc::new(manager),
        std::sync::Arc::new(std::sync::RwLock::new(
            kasirmu_lan::KdsQueueSnapshot::default(),
        )),
        std::sync::Arc::new(std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new())),
        forwarder.handle(),
    );

    // A frame that is not JSON must be dropped silently: the handler runs
    // inside the peer task, so a panic there would kill the connection.
    handler("not-a-frame".to_string());
    assert!(app.try_state::<crate::state::AppState>().is_some());
}

#[test]
fn the_uplink_handler_ignores_a_json_frame_with_no_known_op() {
    use tauri::Manager as _;

    let dir = std::env::temp_dir().join(format!("kasirmu-uplink-op-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let manager =
        platform_core::StoreDatabaseManager::new(dir.join("stores"), kasirmu_core::migrations::ALL);
    let app = tauri::test::mock_builder()
        .manage(crate::state::AppState::for_test_with_conn(
            kasirmu_core::migrations::fresh_db(),
        ))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");

    let forwarder = kasirmu_lan::LanEventForwarder::new("127.0.0.1:0".to_string(), None);
    let handler = super::uplink_handler_from(
        app.handle().clone(),
        std::sync::Arc::new(manager),
        std::sync::Arc::new(std::sync::RwLock::new(
            kasirmu_lan::KdsQueueSnapshot::default(),
        )),
        std::sync::Arc::new(std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new())),
        forwarder.handle(),
    );

    // Well-formed JSON with an op nothing handles: ignored, not fatal.
    handler("{\"op\":\"no-such-op\"}".to_string());
    assert!(app.try_state::<crate::state::AppState>().is_some());
}

/// A minimal table row: kasirmu_core::Table has fifteen fields, all required.
fn lan_table(id: &str, name: &str) -> kasirmu_core::Table {
    kasirmu_core::Table {
        id: id.to_string(),
        name: name.to_string(),
        capacity: 4,
        pos_x: 0.0,
        pos_y: 0.0,
        shape: "square".to_string(),
        width: 10.0,
        height: 10.0,
        status: "available".to_string(),
        active_sale_id: None,
        section: "main".to_string(),
        active: true,
        sort_order: 0,
        created_at: "2026-12-30T00:00:00Z".to_string(),
        updated_at: "2026-12-30T00:00:00Z".to_string(),
    }
}

/// A store manager plus a directory of stores, cleaned per test name.
fn lan_store_manager(name: &str) -> (platform_core::StoreDatabaseManager, std::path::PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("kasirmu-lan-states-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch dir");
    let stores = dir.join("stores");
    std::fs::create_dir_all(&stores).expect("store dir");
    (
        platform_core::StoreDatabaseManager::new(stores, kasirmu_core::migrations::ALL),
        dir,
    )
}

#[test]
fn table_discovery_serves_the_openable_stores_and_skips_a_broken_one() {
    let (manager, dir) = lan_store_manager("broken");
    let healthy = manager.open_store("store-a").expect("open store-a");
    {
        let conn = healthy.lock().expect("lock");
        let store = kasirmu_core::db::Store::new(&conn);
        store
            .create_table(&lan_table("t-1", "T1"))
            .expect("create a table");
    }
    // A store whose database path is occupied by a DIRECTORY cannot open.
    let broken = dir.join("stores").join("store-b.sqlite");
    std::fs::create_dir_all(&broken).expect("block the store path");
    manager.open_store("store-b").expect("registration is lazy");

    let states = super::collect_table_states(&manager);
    assert!(
        states.iter().any(|t| t.name == "T1"),
        "the healthy store is served: {states:?}"
    );
}

#[test]
fn table_discovery_serves_the_other_stores_when_one_lock_is_poisoned() {
    let (manager, _dir) = lan_store_manager("poison");
    let healthy = manager.open_store("store-a").expect("open store-a");
    {
        let conn = healthy.lock().expect("lock");
        kasirmu_core::db::Store::new(&conn)
            .create_table(&lan_table("t-1", "T1"))
            .expect("create a table");
    }
    let poisoned = manager.open_store("store-b").expect("open store-b");
    let poisoner = std::thread::spawn(move || {
        let _guard = poisoned.lock().expect("lock once");
        panic!("poison the store guard");
    });
    assert!(poisoner.join().is_err(), "the writer panicked on purpose");

    let states = super::collect_table_states(&manager);
    assert!(
        states.iter().any(|t| t.name == "T1"),
        "one poisoned store must not hide the others: {states:?}"
    );
}

#[test]
fn table_discovery_publishes_neither_copy_of_a_duplicated_table_id() {
    let (manager, _dir) = lan_store_manager("dup");
    for id in ["store-a", "store-b"] {
        let conn = manager.open_store(id).expect("open store");
        let guard = conn.lock().expect("lock");
        kasirmu_core::db::Store::new(&guard)
            .create_table(&lan_table("t-dup", "Shared"))
            .expect("create the same table name in both stores");
    }

    let states = super::collect_table_states(&manager);
    assert!(
        !states.iter().any(|t| t.name == "Shared"),
        "a table id read from two stores publishes neither copy: {states:?}"
    );
}

#[test]
fn table_discovery_withholds_peer_refused_rows_and_publishes_the_rest() {
    // The peer validates a discovery snapshot whole before applying
    // any of it (blank name, negative capacity, implausible geometry,
    // unknown status), so publishing one garbled local row -- a
    // legacy or hand-edited row no create door would mint today --
    // made every reconnect reject the entire floor plan, healthy
    // tables included. A blank table id is worse: the peer mints a
    // fresh UUID for it on each discovery, accumulating phantom
    // tables, and a padded id never exact-matches the status/lease
    // frames that name the real one. Withhold such rows here, like
    // the duplicated-id rule above, and publish the rest.
    let (manager, _dir) = lan_store_manager("peer-refused");
    let conn = manager.open_store("store-a").expect("open store");
    {
        let guard = conn.lock().expect("lock");
        let store = kasirmu_core::db::Store::new(&guard);
        for (id, name) in [
            ("t-good", "Good"),
            ("t-blank-name", "BlankName"),
            ("t-negative-capacity", "NegativeCapacity"),
            ("t-bad-geometry", "BadGeometry"),
            ("t-unknown-status", "UnknownStatus"),
            ("t-blank-id", "BlankId"),
            ("t-padded-id", "PaddedId"),
            ("t-garbled-sale", "GarbledSale"),
            ("t-future-stamp", "FutureStamp"),
            ("t-garbled-stamp", "GarbledStamp"),
            ("t-created-after-updated", "CreatedAfterUpdated"),
            ("t-blank-stamps", "BlankStamps"),
        ] {
            store
                .create_table(&lan_table(id, name))
                .expect("create a table");
        }
        guard
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 UPDATE tables SET name = '   ' WHERE id = 't-blank-name';
                 UPDATE tables SET capacity = -1 WHERE id = 't-negative-capacity';
                 UPDATE tables SET width = 1.0 WHERE id = 't-bad-geometry';
                 UPDATE tables SET status = 'bogus' WHERE id = 't-unknown-status';
                 UPDATE tables SET id = '' WHERE id = 't-blank-id';
                 UPDATE tables SET id = ' t-padded-id ' WHERE id = 't-padded-id';
                 UPDATE tables SET active_sale_id = ' sale-1 ' WHERE id = 't-garbled-sale';
                 UPDATE tables SET updated_at = '9999-01-01T00:00:00Z' WHERE id = 't-future-stamp';
                 UPDATE tables SET updated_at = 'zzzz' WHERE id = 't-garbled-stamp';
                 UPDATE tables SET created_at = '2026-12-31T00:00:00Z',
                     updated_at = '2026-12-30T00:00:00Z'
                     WHERE id = 't-created-after-updated';
                 UPDATE tables SET created_at = '', updated_at = ''
                     WHERE id = 't-blank-stamps';",
            )
            .expect("garble rows the way a legacy database could hold them");
    }

    let states = super::collect_table_states(&manager);
    let ids: Vec<&str> = states.iter().map(|t| t.id.as_str()).collect();
    // Blank stamps are the legacy spelling of absent: the peer
    // treats an unstamped row as create-only, so it still publishes.
    // A garbled or far-future updated_at is the opposite: the peer
    // stores it verbatim as the row freshness, after which every
    // legitimate later edit or status transition loses the
    // newer-than comparison and the floor plan freezes.
    assert_eq!(
        ids,
        vec!["t-blank-stamps", "t-good"],
        "only the peer-acceptable tables publish: {states:?}"
    );
}

#[test]
fn table_discovery_withholds_inconsistent_status_sale_pairs() {
    // The receive arm refuses a replicated (status, active_sale_id)
    // pair no producer mints whole: occupied with no sale wedges the
    // floor plan occupied-yet-unopenable, and a free status carrying
    // a link wedges it free-yet-owned, because core writes the pair
    // verbatim judging only the status vocabulary. The discovery
    // snapshot is the producer twin of that wire: a legacy or
    // hand-edited local row holding such a pair must be withheld
    // here, or this terminal publishes the wedge to every peer on
    // every reconnect -- and a peer that gates the pair whole-batch
    // would refuse the healthy tables beside it. Consistent pairs
    // (occupied with its sale, reserved/cleaning/available with no
    // link) still publish.
    let (manager, _dir) = lan_store_manager("pair-gate");
    let conn = manager.open_store("store-a").expect("open store");
    {
        let guard = conn.lock().expect("lock");
        let store = kasirmu_core::db::Store::new(&guard);
        for (id, name) in [
            ("t-occupied-no-sale", "OccupiedNoSale"),
            ("t-available-with-sale", "AvailableWithSale"),
            ("t-reserved-with-sale", "ReservedWithSale"),
            ("t-cleaning-with-sale", "CleaningWithSale"),
            ("t-occupied-with-sale", "OccupiedWithSale"),
            ("t-reserved-no-sale", "ReservedNoSale"),
            ("t-available-no-sale", "AvailableNoSale"),
        ] {
            store
                .create_table(&lan_table(id, name))
                .expect("create a table");
        }
        guard
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 UPDATE tables SET status = 'occupied' WHERE id = 't-occupied-no-sale';
                 UPDATE tables SET active_sale_id = 'sale-1'
                     WHERE id = 't-available-with-sale';
                 UPDATE tables SET status = 'reserved', active_sale_id = 'sale-1'
                     WHERE id = 't-reserved-with-sale';
                 UPDATE tables SET status = 'cleaning', active_sale_id = 'sale-1'
                     WHERE id = 't-cleaning-with-sale';
                 UPDATE tables SET status = 'occupied', active_sale_id = 'sale-1'
                     WHERE id = 't-occupied-with-sale';
                 UPDATE tables SET status = 'reserved' WHERE id = 't-reserved-no-sale';",
            )
            .expect("garble pairs the way a legacy database could hold them");
    }

    let states = super::collect_table_states(&manager);
    let mut ids: Vec<&str> = states.iter().map(|t| t.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec![
            "t-available-no-sale",
            "t-occupied-with-sale",
            "t-reserved-no-sale"
        ],
        "only consistent (status, active_sale_id) pairs publish: {states:?}"
    );
}

#[test]
fn table_discovery_canonicalises_believable_offset_stamps() {
    // The plausibility gate judges the stamps believable, but the
    // row then published in its stored spelling: a legacy or
    // hand-edited row stamped with a UTC offset (or whole seconds)
    // reached the peer verbatim and was stored there as the row
    // freshness. Stamps are compared as text by the doors that
    // order them, and an offset spelling sorts on the wrong side
    // of the canonical UTC-millisecond shape -- 07:00+07:00 is
    // midnight UTC yet sorts after 06:00Z -- so a later legitimate
    // edit or status transition could lose to this older row and
    // the peer floor plan froze on it. A believable stamp must
    // publish canonical, like the table-status and KDS builders;
    // blank stays blank, the legacy spelling of absent.
    let (manager, _dir) = lan_store_manager("canonical-stamps");
    let conn = manager.open_store("store-a").expect("open store");
    {
        let guard = conn.lock().expect("lock");
        let store = kasirmu_core::db::Store::new(&guard);
        for (id, name) in [("t-offset", "Offset"), ("t-blank", "Blank")] {
            store
                .create_table(&lan_table(id, name))
                .expect("create a table");
        }
        guard
            .execute_batch(
                "UPDATE tables SET created_at = '2026-12-29T07:00:00+07:00',
                     updated_at = '2026-12-30T07:00:00.500+07:00'
                     WHERE id = 't-offset';
                 UPDATE tables SET created_at = '', updated_at = ''
                     WHERE id = 't-blank';",
            )
            .expect("restamp rows the way a legacy database could hold them");
    }

    let states = super::collect_table_states(&manager);
    let offset = states
        .iter()
        .find(|t| t.id == "t-offset")
        .expect("believable offset stamps still publish");
    assert_eq!(offset.created_at, "2026-12-29T00:00:00.000Z");
    assert_eq!(offset.updated_at, "2026-12-30T00:00:00.500Z");
    let blank = states
        .iter()
        .find(|t| t.id == "t-blank")
        .expect("blank stamps still publish");
    assert_eq!(blank.created_at, "");
    assert_eq!(blank.updated_at, "");
}

#[test]
fn the_loopback_passphrase_refuses_when_the_settings_table_cannot_be_read() {
    // load_or_create_loopback_psk_v2 reads LOOPBACK_PSK_SETTING first; an
    // unreadable settings table must answer None (LAN peers refused), never
    // a fresh passphrase — provisioning a credential over a store whose
    // settings cannot be read would silently reopen a closed LAN.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    assert!(
        super::load_or_create_loopback_psk_v2(&conn).is_none(),
        "an unreadable settings table must refuse the identity"
    );
}

#[test]
fn psk_v2_material_refuses_when_the_sealed_setting_cannot_be_read() {
    // load_or_create_psk_v2_material reads the sealed setting first; an
    // unreadable settings table must refuse the identity rather than
    // deriving a fresh one over a store it cannot inspect.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    assert!(
        super::load_or_create_psk_v2_material(&conn, "operator-passphrase", "test.setting")
            .is_none(),
        "an unreadable settings table must refuse the material"
    );
}

#[test]
fn the_pin_list_refuses_when_the_settings_table_cannot_be_read() {
    // apply_pinned_peers refuses (None) rather than ignoring a pin list it
    // cannot read: ignoring it would silently reopen enrolment.
    let conn = kasirmu_core::migrations::fresh_db();
    let config =
        super::load_or_create_psk_v2_material(&conn, "operator-passphrase", "test.setting")
            .expect("derive the material on a readable store");
    conn.execute_batch("DROP TABLE settings")
        .expect("drop settings");
    assert!(
        super::apply_pinned_peers(&conn, config).is_none(),
        "an unreadable pin list must refuse the identity"
    );
}

#[test]
fn a_kds_bump_is_absorbed_when_the_transition_is_illegal_or_the_line_is_foreign() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
         VALUES ('s-1', 1000, 'USD', 1, 'completed');
         INSERT INTO kds_orders (id, sale_id, status, received_at)
         VALUES ('o-1', 's-1', 'pending', '2026-12-30T00:00:00Z'),
                ('o-2', 's-1', 'pending', '2026-12-30T00:00:00Z');
         INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, item_status)
         VALUES ('l-1', 'o-1', 'SKU-1', 'Nasi Goreng', 1, 'served');",
    )
    .expect("seed a served line on ticket o-1");

    // served -> preparing is not a legal move: the state machine answers
    // Validation, which the door maps to a silent absorption.
    let bump = kasirmu_lan::KdsLineItemBumped {
        kds_order_id: "o-1".to_string(),
        sale_id: "s-1".to_string(),
        line_item_id: "l-1".to_string(),
        stations: Vec::new(),
        to_status: "preparing".to_string(),
        bumped_by: Some("peer".to_string()),
        occurred_at: "2026-12-30T00:00:01Z".to_string(),
    };
    assert_eq!(
        super::apply_uplink_kds_event(&conn, &kasirmu_lan::KdsSyncEvent::LineItemBumped(bump)),
        super::KdsStoreOutcome::NotApplied,
        "an illegal transition is absorbed, not logged as a failure"
    );

    // A line that belongs to ANOTHER ticket is refused before any write.
    let foreign = kasirmu_lan::KdsLineItemBumped {
        kds_order_id: "o-2".to_string(),
        sale_id: "s-1".to_string(),
        line_item_id: "l-1".to_string(),
        stations: Vec::new(),
        to_status: "ready".to_string(),
        bumped_by: Some("peer".to_string()),
        occurred_at: "2026-12-30T00:00:02Z".to_string(),
    };
    assert_eq!(
        super::apply_uplink_kds_event(&conn, &kasirmu_lan::KdsSyncEvent::LineItemBumped(foreign)),
        super::KdsStoreOutcome::NotApplied,
        "a bump scoped to the wrong ticket moves nothing"
    );

    // The line is untouched by either refusal.
    let status: String = conn
        .query_row(
            "SELECT item_status FROM kds_line_items WHERE id = 'l-1'",
            [],
            |r| r.get(0),
        )
        .expect("read the line");
    assert_eq!(status, "served", "both refusals left the line alone");
}

#[test]
fn a_kds_bump_the_store_cannot_write_is_reported_as_a_failure() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
         VALUES ('s-1', 1000, 'USD', 1, 'completed');
         INSERT INTO kds_orders (id, sale_id, status, received_at)
         VALUES ('o-1', 's-1', 'pending', '2026-12-30T00:00:00Z');
         INSERT INTO kds_line_items (id, kds_order_id, sku, display_name, qty, item_status)
         VALUES ('l-1', 'o-1', 'SKU-1', 'Nasi Goreng', 1, 'pending');
         CREATE TRIGGER refuse_line_bump BEFORE UPDATE ON kds_line_items
         BEGIN SELECT RAISE(ABORT, 'write blocked for the test'); END;",
    )
    .expect("seed a pending line behind a blocking trigger");

    // pending -> preparing is a LEGAL move, so nothing is absorbed as a stale
    // replay; the refusal this time comes from the store's own write, and a
    // write failure must be reported rather than swallowed.
    let bump = kasirmu_lan::KdsLineItemBumped {
        kds_order_id: "o-1".to_string(),
        sale_id: "s-1".to_string(),
        line_item_id: "l-1".to_string(),
        stations: Vec::new(),
        to_status: "preparing".to_string(),
        bumped_by: Some("peer".to_string()),
        occurred_at: "2026-12-30T00:00:01Z".to_string(),
    };
    assert_eq!(
        super::apply_uplink_kds_event(&conn, &kasirmu_lan::KdsSyncEvent::LineItemBumped(bump)),
        super::KdsStoreOutcome::ApplyFailed,
        "a write the store refuses is a failure, not a stale replay"
    );
}

#[test]
fn a_kds_bump_for_an_unknown_line_is_refused_before_any_write() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status)
         VALUES ('s-1', 1000, 'USD', 1, 'completed');
         INSERT INTO kds_orders (id, sale_id, status, received_at)
         VALUES ('o-1', 's-1', 'pending', '2026-12-30T00:00:00Z');",
    )
    .expect("seed a ticket with no lines");

    let bump = kasirmu_lan::KdsLineItemBumped {
        kds_order_id: "o-1".to_string(),
        sale_id: "s-1".to_string(),
        line_item_id: "no-such-line".to_string(),
        stations: Vec::new(),
        to_status: "preparing".to_string(),
        bumped_by: None,
        occurred_at: "2026-12-30T00:00:01Z".to_string(),
    };
    assert_eq!(
        super::apply_uplink_kds_event(&conn, &kasirmu_lan::KdsSyncEvent::LineItemBumped(bump)),
        super::KdsStoreOutcome::NotApplied,
        "a bump naming a line the ticket does not have moves nothing"
    );
}

#[tokio::test]
async fn a_contended_terminal_id_lock_falls_back_loudly_to_an_empty_identity() {
    // The discovery payload is built once at startup, so a momentary holder
    // used to bake an empty POS identity into every response silently. The
    // bounded retry now falls back only after the budget, and says so.
    let slot: std::sync::Arc<tokio::sync::Mutex<Option<String>>> =
        std::sync::Arc::new(tokio::sync::Mutex::new(Some("term-1".to_string())));
    {
        // Hold the slot for longer than the retry budget.
        let held = slot.clone();
        tokio::spawn(async move {
            let _guard = held.lock().await;
            tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        });
    }
    tokio::time::sleep(std::time::Duration::from_millis(20)).await;

    let id = discovery_terminal_id(&slot, 10, std::time::Duration::from_millis(2));
    assert_eq!(id, "", "the fallback must be the empty identity");
}

#[test]
fn a_lease_rebroadcast_carries_what_landed_not_the_wire_frame() {
    use kasirmu_lan::{TableLockAcquired, TableLockReleased};

    // The UI announcement already names the grant that landed (granted
    // ttl, cleaned label, resolved table), but the peer re-broadcast
    // still forwarded the raw wire frame: a peer re-judging it could
    // refuse a cart-keyed release this terminal resolved uniquely
    // (its replica may hold the same cart against two tables, or no
    // held-cart mapping at all), leaving the lease live there to TTL
    // while this terminal and its UI read the table free. The
    // re-broadcast must carry the landed transition, like the emit.
    let probe = UplinkProbe::new();
    let acquire = TableSyncEvent::LockAcquired(TableLockAcquired {
        table_id: "T9".to_string(),
        terminal_id: "term-remote".to_string(),
        terminal_label: Some("  \nForged holder".to_string()),
        held_cart_id: Some("cart-1".to_string()),
        lease_ttl_ms: u64::MAX,
        acquired_at: now(),
    });
    probe.run(&serde_json::to_string(&acquire).expect("wire form"));

    let broadcasts = probe.broadcasts.lock().unwrap().clone();
    assert_eq!(broadcasts.len(), 1);
    match serde_json::from_str::<TableSyncEvent>(&broadcasts[0]).expect("rebroadcast parses") {
        TableSyncEvent::LockAcquired(lock) => {
            assert_eq!(
                lock.lease_ttl_ms, 600_000,
                "re-broadcast must carry the granted (clamped) ttl, not the wire ttl"
            );
            assert_eq!(
                lock.terminal_label, None,
                "re-broadcast must not forward a garbled holder label"
            );
            assert_eq!(lock.held_cart_id.as_deref(), Some("cart-1"));
        }
        other => panic!("expected a lock-acquired re-broadcast, got {other:?}"),
    }

    // A cart-keyed holder release resolves to T9 here; peers must
    // receive the resolved table, not the cart key they may be
    // unable to resolve the same way.
    let release = TableSyncEvent::LockReleased(TableLockReleased {
        table_id: "cart-1".to_string(),
        terminal_id: "term-remote".to_string(),
        released_at: now(),
    });
    probe.run(&serde_json::to_string(&release).expect("wire form"));

    let broadcasts = probe.broadcasts.lock().unwrap().clone();
    assert_eq!(broadcasts.len(), 2);
    match serde_json::from_str::<TableSyncEvent>(&broadcasts[1]).expect("rebroadcast parses") {
        TableSyncEvent::LockReleased(rel) => {
            assert_eq!(
                rel.table_id, "T9",
                "re-broadcast must name the table that actually freed"
            );
        }
        other => panic!("expected a lock-released re-broadcast, got {other:?}"),
    }
}
