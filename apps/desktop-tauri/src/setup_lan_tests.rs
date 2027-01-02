use super::*;
use foundation::identity::{crdt_batch_belongs_to_store, trimmed_identity};
use kasirmu_bridge::ctx::EventSink;
use std::sync::Arc;

#[test]
fn external_bind_without_operator_psk_falls_back_to_loopback() {
    // The documented contract: external bind requires an operator PSK.
    // Every non-loopback spelling must fall back, not only the exact
    // string "0.0.0.0" — otherwise the forwarder downstream refuses to
    // serve at all and even loopback peers lose the listener.
    for bind in ["0.0.0.0", "192.168.1.10", "::", " 0.0.0.0 ", "10.0.0.5"] {
        assert_eq!(
            resolve_lan_bind_addr(bind, false),
            "127.0.0.1:9180",
            "bind {bind:?} without operator PSK must fall back to loopback"
        );
    }
}

#[test]
fn external_bind_with_operator_psk_is_preserved() {
    assert_eq!(resolve_lan_bind_addr("0.0.0.0", true), "0.0.0.0:9180");
    assert_eq!(
        resolve_lan_bind_addr("192.168.1.10", true),
        "192.168.1.10:9180"
    );
    assert_eq!(resolve_lan_bind_addr("::", true), "[::]:9180");
}

#[test]
fn loopback_and_invalid_binds_resolve_fail_closed() {
    assert_eq!(resolve_lan_bind_addr("127.0.0.1", false), "127.0.0.1:9180");
    assert_eq!(resolve_lan_bind_addr("::1", false), "[::1]:9180");
    assert_eq!(resolve_lan_bind_addr("localhost", false), "127.0.0.1:9180");
    // Unparseable / host:port / blank values must not produce a
    // malformed or widened listener address.
    for bind in [
        "",
        "  ",
        "evil.example",
        "127.0.0.1:9999",
        "[::1]",
        "0.0.0.0:9180",
    ] {
        assert_eq!(
            resolve_lan_bind_addr(bind, true),
            "127.0.0.1:9180",
            "bind {bind:?} must fail closed to loopback"
        );
    }
}

#[test]
fn unreadable_bind_setting_is_not_an_unset_bind_setting() {
    // A failed lan_server.bind read used to flatten into "unset":
    // the listener fell back to loopback with nothing logged, so a
    // terminal whose operator had configured an external bind
    // silently stopped serving LAN peers and the operator could
    // not tell a database read failure from never having set the
    // bind at all -- the exact distinction the lan_server.psk
    // unreadable arm already logs loudly. The fallback stays
    // fail-closed (loopback even with an operator PSK), but the
    // read error must surface for the caller to log, while a
    // genuinely unset bind and a PSK-refused external bind carry
    // no read error.
    let (addr, read_error) =
        resolve_lan_bind_read::<String>(Err("settings table unreadable".to_string()), true);
    assert_eq!(addr, "127.0.0.1:9180");
    assert_eq!(read_error.as_deref(), Some("settings table unreadable"));

    let (addr, read_error) = resolve_lan_bind_read::<String>(Ok(None), true);
    assert_eq!(addr, "127.0.0.1:9180");
    assert_eq!(read_error, None);

    let (addr, read_error) = resolve_lan_bind_read::<String>(Ok(Some("0.0.0.0".to_string())), true);
    assert_eq!(addr, "0.0.0.0:9180");
    assert_eq!(read_error, None);

    let (addr, read_error) =
        resolve_lan_bind_read::<String>(Ok(Some("0.0.0.0".to_string())), false);
    assert_eq!(addr, "127.0.0.1:9180");
    assert_eq!(read_error, None);
}

#[test]
fn discovery_terminal_id_survives_a_contended_lock() {
    // The discovery payload is built once and served all session. A
    // single try_lock() that lost to a momentary holder baked an
    // empty restaurant_pos_id into it: a registered terminal read as
    // unregistered to every KDS peer until restart, silently. The
    // identity read must retry briefly (the kernel-lock registration
    // in configure already does, for the same reason) and recover the
    // registered id once the holder releases.
    let terminal_id = std::sync::Arc::new(tokio::sync::Mutex::new(Some("pos-1".to_string())));
    let guard = terminal_id.clone().try_lock_owned().expect("hold the lock");
    let releaser = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(30));
        drop(guard);
    });
    assert_eq!(
        // 2000 attempts, not 250: the releaser is an OS thread and a full
        // 1100-test sweep can starve it for longer than half a second, which
        // made this test read the empty fallback and fail in some sweeps.
        discovery_terminal_id(&terminal_id, 2000, std::time::Duration::from_millis(2)),
        "pos-1",
        "a contended terminal_id lock must not bake an empty POS identity into discovery"
    );
    releaser.join().expect("releaser thread");
    // A genuinely unregistered terminal still reads empty: only the
    // contended case changed.
    let unregistered = tokio::sync::Mutex::new(None);
    assert_eq!(
        discovery_terminal_id(&unregistered, 1, std::time::Duration::ZERO),
        ""
    );
}

fn setting(db: &rusqlite::Connection, key: &str) -> Option<String> {
    kasirmu_core::Settings::get(db, key).unwrap()
}

#[test]
fn corrupt_sealed_material_refuses_and_is_left_untouched() {
    // Corrupt sealed material must fail closed AND stay as evidence:
    // silently regenerating would mint a new salt/device key and break
    // every paired peer while looking healthy.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_V2_SETTING, "not-sealed-material").unwrap();
    assert!(load_or_create_psk_v2(&db, "operator-passphrase").is_none());
    assert_eq!(
        setting(&db, NOISE_V2_SETTING).as_deref(),
        Some("not-sealed-material")
    );
}

#[test]
fn material_reload_reuses_salt_across_passphrase_rotation() {
    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_psk_v2(&db, "operator-passphrase").expect("first load mints");
    let sealed = setting(&db, NOISE_V2_SETTING).expect("material persisted");
    assert!(!sealed.contains("operator-passphrase"));
    let second = load_or_create_psk_v2(&db, "operator-passphrase").expect("reload opens");
    assert_eq!(first.salt_hex(), second.salt_hex(), "salt must be stable");
    // A rotated passphrase reuses the same salt/static identity by
    // design (unseal docs): it derives a different PSK, so peers on
    // the old passphrase fail the handshake, not startup.
    let rotated = load_or_create_psk_v2(&db, "rotated-passphrase").expect("rotation loads");
    assert_eq!(first.salt_hex(), rotated.salt_hex());
    assert_eq!(
        setting(&db, NOISE_V2_SETTING).as_deref(),
        Some(sealed.as_str())
    );
}

#[test]
fn unpersistable_material_refuses_instead_of_serving_unpersisted() {
    // If the sealed material cannot be persisted, serving it anyway
    // would look healthy until restart minted a different identity.
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch(&format!(
        "CREATE TRIGGER refuse_noise_insert BEFORE INSERT ON settings          WHEN NEW.key = '{NOISE_V2_SETTING}'          BEGIN SELECT RAISE(ABORT, 'refused'); END;          CREATE TRIGGER refuse_noise_update BEFORE UPDATE ON settings          WHEN NEW.key = '{NOISE_V2_SETTING}'          BEGIN SELECT RAISE(ABORT, 'refused'); END;"
    ))
    .unwrap();
    assert!(load_or_create_psk_v2(&db, "operator-passphrase").is_none());
    assert_eq!(setting(&db, NOISE_V2_SETTING), None);
}

#[test]
fn corrupt_or_blank_loopback_passphrase_refuses_untouched() {
    for sealed in [
        "not-sealed".to_string(),
        kasirmu_core::crypto::encrypt_lan_psk("   ").unwrap(),
    ] {
        let db = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, &sealed).unwrap();
        assert!(load_or_create_loopback_psk_v2(&db).is_none());
        assert_eq!(
            setting(&db, LOOPBACK_PSK_SETTING).as_deref(),
            Some(sealed.as_str())
        );
        assert_eq!(setting(&db, LOOPBACK_NOISE_V2_SETTING), None);
    }
}

#[test]
fn loopback_auto_provision_is_stable_across_reload() {
    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_loopback_psk_v2(&db).expect("auto-provisions");
    assert!(setting(&db, LOOPBACK_PSK_SETTING).is_some());
    let second = load_or_create_loopback_psk_v2(&db).expect("reloads");
    assert_eq!(first.salt_hex(), second.salt_hex());
}

#[test]
fn blank_sealed_rows_are_unset_and_regenerate_stable_identities() {
    // A blank stored value is "unset" everywhere else in the LAN
    // identity stack (LAN-PSK-BLANK-01), and the mobile twin
    // regenerates. Here a blank sealed row fell into the corrupt
    // arm: unseal/decrypt fails, so the desktop refused LAN peers
    // on every restart forever with no operator remedy, since no
    // UI exposes these settings. A blank row carries no salt or
    // identity to protect (unlike corrupt non-blank material,
    // which stays refused and untouched above), so it must take
    // the first-use path for both sealed slots.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, NOISE_V2_SETTING, "  \n").unwrap();
    let first = load_or_create_psk_v2(&db, "operator-passphrase").expect("blank row regenerates");
    assert!(!setting(&db, NOISE_V2_SETTING).unwrap().trim().is_empty());
    let second = load_or_create_psk_v2(&db, "operator-passphrase").expect("reload opens");
    assert_eq!(first.salt_hex(), second.salt_hex(), "salt must be stable");

    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, " \t").unwrap();
    let first = load_or_create_loopback_psk_v2(&db).expect("blank row auto-provisions");
    let second = load_or_create_loopback_psk_v2(&db).expect("reload opens");
    assert_eq!(first.salt_hex(), second.salt_hex(), "salt must be stable");
}

#[test]
fn padded_sealed_rows_load_the_same_identity() {
    // A sealed row with surrounding whitespace (legacy
    // provisioning/restore padding) must not read as corrupt and
    // refuse a pinnable desktop identity forever: trim before
    // opening, for both the v2 material and the loopback
    // passphrase slots.
    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_psk_v2(&db, "operator-passphrase").expect("first load mints");
    let sealed = setting(&db, NOISE_V2_SETTING).expect("material persisted");
    kasirmu_core::Settings::set(&db, NOISE_V2_SETTING, &format!("  {sealed}\n")).unwrap();
    let second = load_or_create_psk_v2(&db, "operator-passphrase").expect("padded row opens");
    assert_eq!(first.salt_hex(), second.salt_hex());

    let db = kasirmu_core::migrations::fresh_db();
    let first = load_or_create_loopback_psk_v2(&db).expect("auto-provisions");
    let sealed = setting(&db, LOOPBACK_PSK_SETTING).expect("passphrase persisted");
    kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, &format!("\t{sealed}  ")).unwrap();
    let second = load_or_create_loopback_psk_v2(&db).expect("padded row opens");
    assert_eq!(first.salt_hex(), second.salt_hex());
}

#[test]
fn padded_tenant_ids_match_after_trimming() {
    // The CRDT tenant gate compares exactly; a padded stored
    // license.tenant_id (or padded wire tenant) mismatched the same
    // tenant unpadded and every replicated delta was skipped on the
    // desktop. A whitespace-only tenant is unstamped, not a tenant
    // named spaces (which also mismatched every real batch).
    let store = trimmed_identity(Some(" tenant-a \n".to_string()));
    let batch = trimmed_identity(Some("tenant-a".to_string()));
    assert!(kasirmu_lan::crdt_sync::delta_belongs_to_store(
        store.as_deref(),
        batch.as_deref()
    ));
    let padded_batch = trimmed_identity(Some("\ttenant-a ".to_string()));
    assert!(kasirmu_lan::crdt_sync::delta_belongs_to_store(
        Some("tenant-a"),
        padded_batch.as_deref()
    ));
    // A genuinely different tenant still refuses after trimming.
    let other = trimmed_identity(Some(" tenant-b ".to_string()));
    assert!(!kasirmu_lan::crdt_sync::delta_belongs_to_store(
        Some("tenant-a"),
        other.as_deref()
    ));
}

#[test]
fn blank_tenant_ids_read_as_unstamped() {
    assert_eq!(trimmed_identity(None), None);
    assert_eq!(trimmed_identity(Some(String::default())), None);
    assert_eq!(trimmed_identity(Some("   ".to_string())), None);
    // Interior whitespace is part of the value, not paste noise.
    assert_eq!(
        trimmed_identity(Some(" tenant a ".to_string())),
        Some("tenant a".to_string())
    );
}

#[test]
fn crdt_batch_mixed_with_another_tenants_item_is_refused() {
    // The gate judged only the first item, then the whole batch was
    // applied to the store: a batch led by this store's own item
    // smuggled another tenant's mutations in behind it.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_blank_first_item_does_not_smuggle_another_tenant() {
    // Blank is unstamped and applies on its own, so a blank first item
    // waved the rest of the batch through unjudged.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["  ", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_mixing_two_tenants_is_refused_for_unstamped_store() {
    // An unstamped store keeps the legacy apply for a single tenant's
    // batch, but a batch naming two tenants cannot belong to one store.
    assert!(!crdt_batch_belongs_to_store(None, ["tenant-a", "tenant-b"]));
    assert!(!crdt_batch_belongs_to_store(
        Some("  "),
        ["tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_padded_same_tenant_applies() {
    assert!(crdt_batch_belongs_to_store(
        Some(" tenant-a "),
        [" tenant-a", "tenant-a ", ""]
    ));
}

#[test]
fn crdt_batch_single_other_tenant_item_is_refused() {
    assert!(!crdt_batch_belongs_to_store(Some("tenant-a"), ["tenant-b"]));
}

#[test]
fn crdt_batch_unstamped_or_empty_keeps_legacy_apply() {
    assert!(crdt_batch_belongs_to_store(Some("tenant-a"), ["", "  "]));
    assert!(crdt_batch_belongs_to_store(None, ["tenant-a"]));
    assert!(crdt_batch_belongs_to_store(
        Some("tenant-a"),
        std::iter::empty()
    ));
    assert!(crdt_batch_belongs_to_store(None, std::iter::empty()));
}

#[test]
fn unreadable_store_tenant_refuses_crdt_batch() {
    // Flattening a failed license.tenant_id read to None read a
    // database error as "unstamped", and the legacy rule then applied
    // any single-tenant batch: a foreign tenant's deltas landed in
    // this store (and its outbox) whenever the stamp read errored.
    // The error must refuse, not default -- even for a batch that
    // would belong to the unknown store.
    let unreadable = || Err::<Option<String>, _>("settings unreadable".to_string());
    assert_eq!(
        crdt_batch_belongs_or_refuse(unreadable(), ["tenant-foreign"]),
        Err("settings unreadable".to_string())
    );
    assert!(crdt_batch_belongs_or_refuse(unreadable(), ["tenant-local"]).is_err());
    // A genuinely unstamped store keeps the legacy apply, and a
    // stamped store still judges every item. Only the error arm changed.
    assert_eq!(
        crdt_batch_belongs_or_refuse(Ok::<_, String>(None), ["tenant-foreign"]),
        Ok(true),
        "never-stamped installs keep replicating"
    );
    assert_eq!(
        crdt_batch_belongs_or_refuse(
            Ok::<_, String>(Some(" tenant-local ".to_string())),
            ["tenant-local"]
        ),
        Ok(true)
    );
    assert_eq!(
        crdt_batch_belongs_or_refuse(
            Ok::<_, String>(Some("tenant-local".to_string())),
            ["tenant-local", "tenant-foreign"]
        ),
        Ok(false),
        "a foreign item smuggled behind a local one still refuses"
    );
}

#[test]
fn malformed_pin_list_refuses_loopback_identity() {
    // The pin list is the operator's closed-enrolment control. The
    // operator-PSK identity refuses on a malformed list; the loopback
    // identity must too, or an unreadable operator PSK silently drops
    // the control and serves an identity with enrolment open.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(
        &db,
        kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
        "[\"zz\"]",
    )
    .unwrap();
    assert!(
        load_or_create_loopback_psk_v2(&db).is_none(),
        "malformed pin list must refuse the loopback LAN identity"
    );
}

#[test]
fn valid_pin_list_is_adopted_by_loopback_identity() {
    let db = kasirmu_core::migrations::fresh_db();
    let pinned = hex::encode([9u8; 32]);
    kasirmu_core::Settings::set(
        &db,
        kasirmu_lan::PskV2Config::PINNED_PEERS_SETTING,
        &format!("[\"{pinned}\"]"),
    )
    .unwrap();
    let config = load_or_create_loopback_psk_v2(&db).expect("valid pin list loads");
    assert_eq!(config.pinned_peers_hex(), vec![pinned]);
}

fn seed_served_ticket(db: &rusqlite::Connection) {
    let order = kasirmu_core::kds::KdsOrder {
        id: "kds-line-recall".to_string(),
        sale_id: "sale-line-recall".to_string(),
        store_id: None,
        target_instance_id: None,
        status: "served".to_string(),
        items_summary: "Steak".to_string(),
        item_count: 1,
        display_number: Some(7),
        ticket_prefix: String::default(),
        received_at: "2026-12-28T09:00:00Z".to_string(),
        started_at: Some("2026-12-28T09:05:00Z".to_string()),
        ready_at: Some("2026-12-28T09:20:00Z".to_string()),
        served_at: Some("2026-12-28T09:25:00Z".to_string()),
        prep_time_seconds: 900,
        kitchen_zone: Some("kitchen".to_string()),
        notes: String::default(),
        table_number: None,
        priority: false,
    };
    let line = kasirmu_core::kds::KdsLineItem {
        id: "kds-line-recall-line".to_string(),
        kds_order_id: "kds-line-recall".to_string(),
        sku: "STEAK".to_string(),
        display_name: "Steak".to_string(),
        qty: 1,
        course: None,
        modifiers: Vec::new(),
        line_position: 0,
        item_status: "served".to_string(),
        started_at: Some("2026-12-28T09:05:00Z".to_string()),
        ready_at: Some("2026-12-28T09:20:00Z".to_string()),
        served_at: Some("2026-12-28T09:25:00Z".to_string()),
        created_at: "2026-12-28T09:00:00Z".to_string(),
    };
    kasirmu_core::db::Store::new(db)
        .ingest_kds_order(&order, &[line], &[])
        .unwrap();
}

fn recalled_event(line_item_id: Option<&str>) -> crate::lan_server::KdsSyncEvent {
    crate::lan_server::KdsSyncEvent::Recalled(crate::lan_server::KdsOrderRecalled {
        kds_order_id: "kds-line-recall".to_string(),
        sale_id: "sale-line-recall".to_string(),
        line_item_id: line_item_id.map(str::to_string),
        stations: Vec::new(),
        recall_to: "preparing".to_string(),
        reason: None,
        occurred_at: "2026-12-28T10:00:00Z".to_string(),
    })
}

fn ticket_status(db: &rusqlite::Connection) -> String {
    kasirmu_core::db::Store::new(db)
        .get_kds_order("kds-line-recall")
        .unwrap()
        .expect("seeded ticket")
        .status
}

#[test]
fn line_scoped_recall_does_not_recall_the_whole_ticket() {
    // The wire contract: `line_item_id: Some(..)` recalls ONE line,
    // `None` recalls the whole ticket. The uplink arm ignored the
    // field and always ran the whole-ticket recall writer, so a peer
    // recalling a single dish un-served the entire ticket on this
    // board — every line back to preparing, served_at cleared.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_uplink_kds_event(&db, &recalled_event(Some("kds-line-recall-line")));
    assert_eq!(
        ticket_status(&db),
        "served",
        "a line-scoped recall must not recall the whole ticket"
    );
}

#[test]
fn blank_line_scoped_recall_does_not_recall_the_whole_ticket() {
    // `Some("  ")` names no line; it is wire drift, not a whole-ticket
    // recall (that spelling is `None`).
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_uplink_kds_event(&db, &recalled_event(Some("  ")));
    assert_eq!(ticket_status(&db), "served");
}

#[test]
fn whole_ticket_recall_still_applies() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_uplink_kds_event(&db, &recalled_event(None));
    assert_eq!(ticket_status(&db), "preparing");
}

fn recalled_event_to(recall_to: &str) -> crate::lan_server::KdsSyncEvent {
    let crate::lan_server::KdsSyncEvent::Recalled(mut recalled) = recalled_event(None) else {
        unreachable!("recalled_event builds a Recalled event")
    };
    recalled.recall_to = recall_to.to_string();
    crate::lan_server::KdsSyncEvent::Recalled(recalled)
}

#[test]
fn recall_with_an_implausible_target_status_moves_nothing() {
    // Both producers publish Recalled only for a resulting status of
    // preparing or pending (ready has its own OrderReady event;
    // served/cancelled publish nothing). This arm passed recall_to
    // straight to the core router, which routes a non-served ticket
    // through the forward-only writer -- so a recall claiming
    // cancelled cancelled a live ticket, one claiming served served
    // a ready ticket, and one claiming ready un-served a served
    // ticket through the recall writer under a spelling no producer
    // emits. Implausible target statuses are wire drift, refused
    // whole like the mobile placed/discovered plausibility gate.
    for (seeded, recall_to) in [
        ("preparing", "cancelled"),
        ("ready", "served"),
        ("served", "ready"),
        ("preparing", "bogus"),
        ("preparing", ""),
    ] {
        let db = kasirmu_core::migrations::fresh_db();
        seed_served_ticket(&db);
        db.execute(
            "UPDATE kds_orders SET status = ?1 WHERE id = 'kds-line-recall'",
            [seeded],
        )
        .unwrap();
        apply_uplink_kds_event(&db, &recalled_event_to(recall_to));
        assert_eq!(
            ticket_status(&db),
            seeded,
            "recall_to {recall_to:?} must not move a {seeded} ticket"
        );
    }
    // The legitimate producer spellings still apply: pending ->
    // preparing is published as Recalled, and pending -> pending is
    // its no-op twin.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    apply_uplink_kds_event(&db, &recalled_event_to("pending"));
    assert_eq!(ticket_status(&db), "pending");
    apply_uplink_kds_event(&db, &recalled_event_to("preparing"));
    assert_eq!(ticket_status(&db), "preparing");
}

fn recalled_event_at(occurred_at: &str) -> crate::lan_server::KdsSyncEvent {
    let crate::lan_server::KdsSyncEvent::Recalled(mut recalled) = recalled_event(None) else {
        unreachable!("recalled_event builds a Recalled event")
    };
    recalled.occurred_at = occurred_at.to_string();
    crate::lan_server::KdsSyncEvent::Recalled(recalled)
}

#[test]
fn recall_with_an_unbelievable_stamp_moves_nothing() {
    // The stamp is the stale-recall guard's only input: core
    // discards a recall no newer than `served_at`, and an
    // unreadable stamp counts as not newer. A far-future stamp
    // defeats that guard outright -- a recall generated before
    // the ticket was served, buffered by a peer whose clock is
    // broken far ahead, reads as newer than any `served_at` and
    // un-serves the finished ticket. The pending -> preparing
    // spelling has no core stamp check at all, so a garbled or
    // pre-floor stamp moved that ticket too. No producer mints
    // such a stamp; refuse whole, like the placed-ticket and
    // table-claim doors. The foundation default tolerance (24h)
    // applies: a peer clock minutes fast still recalls.
    for stamp in [
        "9999-12-31T23:59:59Z",
        "not-a-timestamp",
        "1999-12-31T23:59:59Z",
        "",
    ] {
        let db = kasirmu_core::migrations::fresh_db();
        seed_served_ticket(&db);
        apply_uplink_kds_event(&db, &recalled_event_at(stamp));
        assert_eq!(
            ticket_status(&db),
            "served",
            "stamp {stamp:?} must not un-serve the ticket"
        );

        let db = kasirmu_core::migrations::fresh_db();
        seed_pending_line(&db);
        apply_uplink_kds_event(&db, &recalled_event_at(stamp));
        assert_eq!(
            ticket_status(&db),
            "pending",
            "stamp {stamp:?} must not move a pending ticket"
        );
    }
}

fn seed_pending_line(db: &rusqlite::Connection) {
    seed_served_ticket(db);
    db.execute_batch(
        "UPDATE kds_orders SET status = 'pending';
         UPDATE kds_line_items SET item_status = 'pending';",
    )
    .unwrap();
}

fn bumped_event(kds_order_id: &str, line_item_id: &str) -> crate::lan_server::KdsSyncEvent {
    crate::lan_server::KdsSyncEvent::LineItemBumped(crate::lan_server::KdsLineItemBumped {
        kds_order_id: kds_order_id.to_string(),
        sale_id: "sale-line-recall".to_string(),
        line_item_id: line_item_id.to_string(),
        stations: Vec::new(),
        to_status: "preparing".to_string(),
        bumped_by: None,
        occurred_at: "2026-12-28T10:00:00Z".to_string(),
    })
}

fn line_status(db: &rusqlite::Connection) -> String {
    kasirmu_core::db::Store::new(db)
        .get_kds_order_lines("kds-line-recall")
        .unwrap()
        .pop()
        .expect("seeded line")
        .item_status
}

#[test]
fn line_bump_naming_another_ticket_does_not_bump_this_line() {
    // The wire contract scopes the event by (kds_order_id, line_item_id):
    // the producer always names the line's parent ticket. The uplink arm
    // used only line_item_id, so a bump claiming another ticket moved
    // this ticket's line — the desktop twin of the mobile fix.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    apply_uplink_kds_event(&db, &bumped_event("kds-other", "kds-line-recall-line"));
    assert_eq!(
        line_status(&db),
        "pending",
        "a bump naming another ticket must not move this ticket's line"
    );
}

#[test]
fn line_bump_naming_its_own_ticket_still_applies() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    apply_uplink_kds_event(
        &db,
        &bumped_event("kds-line-recall", "kds-line-recall-line"),
    );
    assert_eq!(line_status(&db), "preparing");
}

#[test]
fn line_bump_with_blank_or_unknown_scope_moves_nothing() {
    // Blank scope names no ticket; an unknown ticket is a bump for a
    // ticket this board never ingested. Neither may move a line.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    apply_uplink_kds_event(&db, &bumped_event("", "kds-line-recall-line"));
    apply_uplink_kds_event(&db, &bumped_event("kds-line-recall", ""));
    apply_uplink_kds_event(&db, &bumped_event("kds-ghost", "kds-line-recall-line"));
    assert_eq!(line_status(&db), "pending");
}

fn ready_event(kds_order_id: &str) -> crate::lan_server::KdsSyncEvent {
    crate::lan_server::KdsSyncEvent::OrderReady(crate::lan_server::KdsOrderReady {
        kds_order_id: kds_order_id.to_string(),
        sale_id: "sale-line-recall".to_string(),
        stations: Vec::new(),
        display_number: Some(7),
        ready_at: Some("2026-12-28T09:20:00Z".to_string()),
        bumped_by: None,
        occurred_at: "2026-12-28T09:20:00Z".to_string(),
    })
}

#[test]
fn order_ready_marks_a_preparing_ticket_ready() {
    // The OrderReady arm is the one uplink arm with no desktop pin:
    // bump and recall are covered above, so a regression here (wrong
    // target status, dropped arm) would strand every peer-readied
    // ticket in preparing on this board with no test noticing.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    db.execute_batch("UPDATE kds_orders SET status = 'preparing';")
        .unwrap();
    apply_uplink_kds_event(&db, &ready_event("kds-line-recall"));
    assert_eq!(ticket_status(&db), "ready");
    // A replayed ready (peer reconnect re-sending its last event) is
    // absorbed by the forward-only machine, not an error or a reset.
    apply_uplink_kds_event(&db, &ready_event("kds-line-recall"));
    assert_eq!(ticket_status(&db), "ready");
}

#[test]
fn order_ready_does_not_unserve_a_served_ticket() {
    // A late or replayed ready arriving after the ticket was served
    // must not pull it back to the pass: served is terminal for the
    // forward machine, and only an explicit recall may reopen it.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_uplink_kds_event(&db, &ready_event("kds-line-recall"));
    assert_eq!(ticket_status(&db), "served");
}

#[test]
fn order_ready_for_an_unknown_ticket_creates_and_moves_nothing() {
    // A ready naming a ticket this board never ingested (another
    // store's ticket, a pruned row) must not fabricate a row or move
    // an unrelated ticket; the arm absorbs the refusal.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    db.execute_batch("UPDATE kds_orders SET status = 'preparing';")
        .unwrap();
    apply_uplink_kds_event(&db, &ready_event("kds-ghost"));
    assert_eq!(ticket_status(&db), "preparing");
    assert!(
        kasirmu_core::db::Store::new(&db)
            .get_kds_order("kds-ghost")
            .unwrap()
            .is_none(),
        "a ready for an unknown ticket must not create it"
    );
}

fn placed_event(kds_order_id: &str) -> crate::lan_server::KdsSyncEvent {
    // A placed payload that disagrees with the seeded ticket on every
    // field it carries (display number, dish, qty, priority): if the
    // desktop arm ever ingested it, the assertions below would see it.
    crate::lan_server::KdsSyncEvent::OrderPlaced(crate::lan_server::KdsOrderPlaced {
        kds_order_id: kds_order_id.to_string(),
        sale_id: "sale-line-recall".to_string(),
        store_id: None,
        stations: vec!["grill".to_string()],
        display_number: Some(99),
        table_number: Some("T9".to_string()),
        ticket_prefix: String::default(),
        items: vec![kasirmu_core::kds::KdsLineItem {
            id: "kds-line-recall-line".to_string(),
            kds_order_id: kds_order_id.to_string(),
            sku: "SOUP".to_string(),
            display_name: "Soup".to_string(),
            qty: 3,
            course: None,
            modifiers: Vec::new(),
            line_position: 0,
            item_status: "pending".to_string(),
            started_at: None,
            ready_at: None,
            served_at: None,
            created_at: "2026-12-28T09:00:00Z".to_string(),
        }],
        notes: "echo".to_string(),
        priority: true,
        occurred_at: "2026-12-28T09:00:00Z".to_string(),
    })
}

#[test]
fn order_placed_echo_never_resets_or_overwrites_the_local_ticket() {
    // The desktop is the ticket origin: its own OrderPlaced comes back
    // over the uplink (peer rebroadcast, reconnect replay) and the arm
    // is a deliberate no-op, with the queue snapshot rebuilt from the
    // local database instead. Ingesting the echo the way the mobile
    // twin does would reset a worked ticket to pending and overwrite
    // its lines with the payload's frozen copy, at every status.
    for status in ["pending", "preparing", "ready", "served"] {
        let db = kasirmu_core::migrations::fresh_db();
        seed_served_ticket(&db);
        db.execute(
            "UPDATE kds_orders SET status = ?1 WHERE id = 'kds-line-recall'",
            [status],
        )
        .unwrap();
        apply_uplink_kds_event(&db, &placed_event("kds-line-recall"));
        // Replay is absorbed the same way.
        apply_uplink_kds_event(&db, &placed_event("kds-line-recall"));
        let ticket = kasirmu_core::db::Store::new(&db)
            .get_kds_order("kds-line-recall")
            .unwrap()
            .expect("seeded ticket");
        assert_eq!(ticket.status, status, "placed echo moved a {status} ticket");
        assert_eq!(ticket.items_summary, "Steak", "{status}");
        assert_eq!(ticket.item_count, 1, "{status}");
        assert_eq!(ticket.display_number, Some(7), "{status}");
        assert!(!ticket.priority, "{status}");
        let line = kasirmu_core::db::Store::new(&db)
            .get_kds_order_lines("kds-line-recall")
            .unwrap()
            .pop()
            .expect("seeded line");
        assert_eq!(line.display_name, "Steak", "{status}");
        assert_eq!(line.qty, 1, "{status}");
        assert_eq!(line.item_status, "served", "{status}");
    }
}

#[test]
fn order_placed_for_an_unknown_ticket_creates_nothing() {
    // A placed naming a ticket this desktop never originated (another
    // store's ticket rebroadcast over the LAN) must not fabricate a
    // local row from the wire payload, nor disturb a local ticket.
    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    apply_uplink_kds_event(&db, &placed_event("kds-ghost"));
    assert!(
        kasirmu_core::db::Store::new(&db)
            .get_kds_order("kds-ghost")
            .unwrap()
            .is_none(),
        "a placed for an unknown ticket must not create it on the desktop"
    );
    assert_eq!(ticket_status(&db), "pending");
    assert_eq!(line_status(&db), "pending");
}

#[test]
fn stale_order_ready_after_a_recall_re_readies_the_ticket_hazard() {
    // HAZARD PIN, not desired behaviour: the OrderReady arm ignores
    // `occurred_at`, so a ready generated before a recall but delivered
    // after it (offline peer replaying on reconnect) moves the recalled
    // ticket straight back to ready, undoing the operator's recall.
    // The honest fix is a shared core stamp guard mirroring
    // `apply_remote_kds_recall_at` for the forward arm, so both LAN
    // twins refuse stale readies the same way; a desktop-only guard
    // would diverge them. When that lands, flip this assertion to
    // "preparing" and drop the hazard name.
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    apply_uplink_kds_event(&db, &recalled_event(None));
    assert_eq!(ticket_status(&db), "preparing");
    // ready_event occurred at 09:20, before the 10:00 recall above.
    apply_uplink_kds_event(&db, &ready_event("kds-line-recall"));
    assert_eq!(ticket_status(&db), "ready");
}

fn cached_ticket() -> crate::lan_server::KdsQueueTicket {
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    db.execute(
        "UPDATE kds_orders SET status = 'pending' WHERE id = 'kds-line-recall'",
        [],
    )
    .unwrap();
    collect_kds_tickets(&db).unwrap().pop().unwrap()
}

fn seeded_cache() -> std::sync::RwLock<crate::lan_server::KdsQueueSnapshot> {
    std::sync::RwLock::new(crate::lan_server::KdsQueueSnapshot {
        generated_at: "before".to_string(),
        tickets: vec![cached_ticket()],
    })
}

#[test]
fn partial_kds_snapshot_rebuild_preserves_existing_tickets() {
    // One store read cleanly (and is now empty) while another failed:
    // the rebuilt snapshot is partial, so replacing the cache would
    // wipe the failed store's tickets for reconnecting KDS peers.
    let cache = seeded_cache();
    assert!(!apply_kds_snapshot_rebuild(
        &cache,
        vec![Ok(Vec::new()), Err("store-b unreadable".to_string())],
    ));
    let guard = cache.read().unwrap();
    assert_eq!(guard.generated_at, "before");
    assert_eq!(guard.tickets.len(), 1);
    assert_eq!(guard.tickets[0].order.id, "kds-line-recall");
}

#[test]
fn kds_snapshot_rebuild_with_no_store_read_preserves_existing_tickets() {
    let cache = seeded_cache();
    assert!(!apply_kds_snapshot_rebuild(&cache, Vec::new()));
    assert_eq!(cache.read().unwrap().tickets.len(), 1);
}

#[test]
fn complete_empty_kds_snapshot_rebuild_clears_existing_tickets() {
    // A fully-read store whose queue is genuinely empty must clear:
    // preserving here would resurrect served tickets forever.
    let cache = seeded_cache();
    assert!(apply_kds_snapshot_rebuild(&cache, vec![Ok(Vec::new())]));
    assert!(cache.read().unwrap().tickets.is_empty());
}

#[test]
fn a_poisoned_kds_cache_serves_its_snapshot_and_heals_on_rebuild() {
    // The LAN queue provider mapped a poisoned read to an empty
    // snapshot, indistinguishable from an empty queue, and the
    // uplink rebuild discarded its swap on the same poison -- so
    // one panic under the guard wedged reconnecting KDS peers to
    // no tickets for the session, even though commands/kds.rs
    // already heals its refresh. The snapshot is replaced whole,
    // so recovering the guard cannot serve half-written state.
    let cache = seeded_cache();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _guard = cache.write().unwrap();
        panic!("poison the cache on purpose");
    }));
    assert!(cache.read().is_err(), "the fixture must poison the cache");

    let served = kds_queue_snapshot(&cache);
    assert_eq!(
        served.tickets.len(),
        1,
        "a poisoned cache must not serve empty"
    );
    assert_eq!(served.tickets[0].order.id, "kds-line-recall");

    assert!(
        apply_kds_snapshot_rebuild(&cache, vec![Ok(Vec::new())]),
        "a complete rebuild must swap through the poisoned lock"
    );
    let guard = cache
        .read()
        .expect("the poison must be cleared once the snapshot is swapped in");
    assert!(guard.tickets.is_empty(), "the rebuilt queue must be served");
    assert_ne!(guard.generated_at, "before");
}

#[test]
fn failed_kds_line_read_refuses_the_store_snapshot() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    db.execute(
        "UPDATE kds_orders SET status = 'pending' WHERE id = 'kds-line-recall'",
        [],
    )
    .unwrap();
    db.execute_batch("DROP TABLE kds_line_items").unwrap();
    assert!(
        collect_kds_tickets(&db).is_err(),
        "a failed line read must not publish a ticket with no lines"
    );
}

#[test]
fn failed_kds_station_read_refuses_the_store_snapshot() {
    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    db.execute(
        "UPDATE kds_orders SET status = 'pending' WHERE id = 'kds-line-recall'",
        [],
    )
    .unwrap();
    db.execute_batch("DROP TABLE kds_order_targets").unwrap();
    assert!(
        collect_kds_tickets(&db).is_err(),
        "a failed station read must not silently widen routing to broadcast"
    );
}

#[test]
fn duplicate_bearing_kds_snapshot_rebuild_preserves_existing_tickets() {
    // The rebuild appends tickets across every open store with no
    // identity check: the same ticket id read from two stores (copied
    // or restored store DBs, id reuse) published twice, so a
    // reconnecting KDS peer saw two tickets naming one order with
    // different lines/routing, and a bump/recall for that id named
    // both. A ticket carrying one line id twice is the same ambiguity
    // one level down. Neither shape is a trustworthy complete
    // rebuild: like a partial rebuild, it must preserve the previous
    // snapshot instead of picking a winner or publishing both.
    for poison in ["duplicate-ticket", "duplicate-line"] {
        let cache = seeded_cache();
        let per_store = if poison == "duplicate-ticket" {
            let mut other_store = cached_ticket();
            other_store.stations = vec!["wrong-store".to_string()];
            vec![Ok(vec![cached_ticket()]), Ok(vec![other_store])]
        } else {
            let mut ticket = cached_ticket();
            let duplicate_line = ticket.line_items[0].clone();
            ticket.line_items.push(duplicate_line);
            vec![Ok(vec![ticket])]
        };
        assert!(
            !apply_kds_snapshot_rebuild(&cache, per_store),
            "{poison}: ambiguous rebuild must be refused"
        );
        let guard = cache.read().unwrap();
        assert_eq!(guard.generated_at, "before", "{poison}");
        assert_eq!(guard.tickets.len(), 1, "{poison}");
        assert_eq!(guard.tickets[0].line_items.len(), 1, "{poison}");
        assert!(guard.tickets[0].stations.is_empty(), "{poison}");
    }
}

#[test]
fn distinct_tickets_from_two_stores_still_publish() {
    // The ambiguity guard must not refuse a legitimate multi-store
    // rebuild: distinct ticket ids from two stores both publish.
    let cache = seeded_cache();
    let mut other = cached_ticket();
    other.order.id = "kds-other-store".to_string();
    other.line_items[0].id = "kds-other-store-line".to_string();
    other.line_items[0].kds_order_id = "kds-other-store".to_string();
    assert!(apply_kds_snapshot_rebuild(
        &cache,
        vec![Ok(vec![cached_ticket()]), Ok(vec![other])],
    ));
    let guard = cache.read().unwrap();
    assert_eq!(guard.tickets.len(), 2);
    assert_ne!(guard.generated_at, "before");
}

#[test]
fn malformed_identity_kds_snapshot_rebuild_preserves_existing_tickets() {
    // Ticket and line ids are producer-minted UUIDs and station entries
    // are device instance ids, all matched verbatim downstream: a peer
    // bump/recall names the ticket/line id exactly, and a scoped peer
    // matches a station entry against its strict-classified
    // subscription. The duplicate guard compared spellings exactly, so
    // a blank ticket or line id published as an identity naming
    // nothing (a recall for "" then lands on that ticket in every
    // store the uplink loop visits), a padded twin of a real ticket id
    // published beside it as a second ticket no canonical bump can
    // reach, and a blank station entry made the ticket look routed
    // while matching no scoped peer. None of these is a trustworthy
    // complete rebuild: refuse it like a duplicate-bearing one and
    // keep the previous snapshot.
    for poison in [
        "blank-ticket",
        "blank-line",
        "blank-station",
        "padded-ticket-twin",
    ] {
        let cache = seeded_cache();
        let per_store = match poison {
            "blank-ticket" => {
                let mut ticket = cached_ticket();
                ticket.order.id = "  ".to_string();
                vec![Ok(vec![ticket])]
            }
            "blank-line" => {
                let mut ticket = cached_ticket();
                ticket.line_items[0].id = String::default();
                vec![Ok(vec![ticket])]
            }
            "blank-station" => {
                let mut ticket = cached_ticket();
                ticket.stations = vec![" ".to_string()];
                vec![Ok(vec![ticket])]
            }
            _ => {
                let mut twin = cached_ticket();
                twin.order.id = " kds-line-recall ".to_string();
                vec![Ok(vec![cached_ticket()]), Ok(vec![twin])]
            }
        };
        assert!(
            !apply_kds_snapshot_rebuild(&cache, per_store),
            "{poison}: malformed-identity rebuild must be refused"
        );
        let guard = cache.read().unwrap();
        assert_eq!(guard.generated_at, "before", "{poison}");
        assert_eq!(guard.tickets.len(), 1, "{poison}");
        assert_eq!(guard.tickets[0].order.id, "kds-line-recall", "{poison}");
    }
}

#[test]
fn line_resident_on_two_tickets_kds_snapshot_rebuild_preserves_existing_tickets() {
    // Twin of the commands/kds.rs resident-elsewhere refusal, one
    // level up: the rebuild appends tickets across every open store,
    // so two stores can each hold a distinct ticket carrying the same
    // line id (copied/restored store DBs, id reuse), parentage
    // matching each carrier. The duplicate guard scoped its line set
    // per ticket, so this published one line id on two tickets and a
    // peer bump/recall naming that line could steal it from its real
    // ticket. Like a duplicate-bearing rebuild, refuse it and keep
    // the previous snapshot.
    let cache = seeded_cache();
    let mut other = cached_ticket();
    other.order.id = "kds-other-store".to_string();
    other.line_items[0].kds_order_id = "kds-other-store".to_string();
    assert!(
        !apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![cached_ticket()]), Ok(vec![other])],),
        "a line id resident on two tickets must refuse the rebuild"
    );
    let guard = cache.read().unwrap();
    assert_eq!(guard.generated_at, "before");
    assert_eq!(guard.tickets.len(), 1);
    assert_eq!(guard.tickets[0].order.id, "kds-line-recall");
}

#[test]
fn implausible_line_position_kds_snapshot_rebuild_preserves_existing_tickets() {
    // Desktop twin of the mobile placed/discovered line_position
    // gate, on the publish side: the desktop never ingests a placed
    // ticket (the arm above is a no-op), but this rebuild is what a
    // reconnecting peer discovers, and the peer now refuses a ticket
    // whose positions are negative or duplicated whole. The
    // producer mints positions by enumerating a ticket's lines, so
    // they are 0-based and unique, and the board orders by course
    // then position with no tiebreak. Publishing such a ticket from
    // a copied/restored store DB would drop it on the peer (or
    // reorder its dishes) instead of keeping the last trustworthy
    // snapshot: refuse the rebuild like a duplicate-bearing one.
    for poison in ["negative-position", "duplicate-position"] {
        let cache = seeded_cache();
        let mut ticket = cached_ticket();
        if poison == "negative-position" {
            ticket.line_items[0].line_position = -1;
        } else {
            let mut second = ticket.line_items[0].clone();
            second.id = "kds-line-recall-line-2".to_string();
            ticket.line_items.push(second);
        }
        assert!(
            !apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![ticket])]),
            "{poison}: implausible-position rebuild must be refused"
        );
        let guard = cache.read().unwrap();
        assert_eq!(guard.generated_at, "before", "{poison}");
        assert_eq!(guard.tickets.len(), 1, "{poison}");
        assert_eq!(guard.tickets[0].line_items.len(), 1, "{poison}");
        assert_eq!(guard.tickets[0].line_items[0].line_position, 0, "{poison}");
    }
}

#[test]
fn peer_refused_kds_snapshot_rebuild_preserves_existing_tickets() {
    // Publish-side twin of the mobile discovered-ticket gate: a
    // reconnecting peer refuses a snapshot ticket whole when its
    // header count is non-positive, its display number is
    // non-positive, its prep time is negative, a header or line
    // status is outside the kitchen vocabulary, a line quantity is
    // below 1 or the quantities overflow i64, or a line names
    // another ticket as its parent. This rebuild checked only
    // identities and line positions, so a copied/restored store DB
    // carrying any of those shapes replaced the last trustworthy
    // snapshot with a ticket the peer then drops on discovery --
    // the dish silently never reaches the kitchen board. Refuse
    // the rebuild like a duplicate-bearing one.
    for poison in [
        "zero-item-count",
        "zero-display-number",
        "negative-prep-time",
        "unknown-order-status",
        "unknown-line-status",
        "zero-line-qty",
        "overflowing-line-qty",
        "foreign-line-parent",
    ] {
        let cache = seeded_cache();
        let mut ticket = cached_ticket();
        match poison {
            "zero-item-count" => ticket.order.item_count = 0,
            "zero-display-number" => ticket.order.display_number = Some(0),
            "negative-prep-time" => ticket.order.prep_time_seconds = -1,
            "unknown-order-status" => ticket.order.status = "bogus".to_string(),
            "unknown-line-status" => ticket.line_items[0].item_status = "bogus".to_string(),
            "zero-line-qty" => ticket.line_items[0].qty = 0,
            "overflowing-line-qty" => {
                ticket.line_items[0].qty = i64::MAX;
                let mut second = ticket.line_items[0].clone();
                second.id = "kds-line-recall-line-2".to_string();
                second.line_position = 1;
                ticket.line_items.push(second);
            }
            _ => ticket.line_items[0].kds_order_id = "kds-other".to_string(),
        }
        assert!(
            !apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![ticket])]),
            "{poison}: peer-refused rebuild must be refused"
        );
        let guard = cache.read().unwrap();
        assert_eq!(guard.generated_at, "before", "{poison}");
        assert_eq!(guard.tickets.len(), 1, "{poison}");
        assert_eq!(guard.tickets[0].line_items[0].qty, 1, "{poison}");
    }
    // The gate must not over-refuse shapes the peer accepts: a
    // legacy ticket with no display number and a cancelled line on
    // an active ticket still publishes.
    let cache = seeded_cache();
    let mut ticket = cached_ticket();
    ticket.order.display_number = None;
    ticket.line_items[0].item_status = "cancelled".to_string();
    assert!(apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![ticket])]));
    assert_eq!(cache.read().unwrap().tickets.len(), 1);
}

#[test]
fn unbelievable_stamp_kds_snapshot_rebuild_preserves_existing_tickets() {
    // Publish-side twin of the mobile discovered-ticket stamp
    // gate: the peer refuses a snapshot ticket whole when
    // `received_at` is garbled, pre-floor, or far-future, or a
    // non-blank progress stamp is unbelievable, because
    // `received_at` is its board text ordering key and the
    // progress stamps feed text comparisons in its merge and
    // recall doors. This rebuild checked identities, positions,
    // counts, and statuses but no stamps, so a copied/restored
    // store DB carrying such a header replaced the last
    // trustworthy snapshot with a ticket the peer then drops on
    // discovery. Refuse the rebuild like a duplicate-bearing
    // one; a blank optional stamp is the legacy spelling of
    // absent and still publishes.
    for poison in [
        "garbled-received",
        "pre-floor-received",
        "far-future-received",
        "garbled-started",
        "far-future-ready",
        "garbled-served",
    ] {
        let cache = seeded_cache();
        let mut ticket = cached_ticket();
        match poison {
            "garbled-received" => ticket.order.received_at = "not-a-timestamp".to_string(),
            "pre-floor-received" => ticket.order.received_at = "1999-12-31T23:59:59Z".to_string(),
            "far-future-received" => ticket.order.received_at = "9999-12-31T23:59:59Z".to_string(),
            "garbled-started" => ticket.order.started_at = Some("not-a-timestamp".to_string()),
            "far-future-ready" => ticket.order.ready_at = Some("9999-12-31T23:59:59Z".to_string()),
            _ => ticket.order.served_at = Some("not-a-timestamp".to_string()),
        }
        assert!(
            !apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![ticket])]),
            "{poison}: unbelievable-stamp rebuild must be refused"
        );
        let guard = cache.read().unwrap();
        assert_eq!(guard.generated_at, "before", "{poison}");
        assert_eq!(guard.tickets.len(), 1, "{poison}");
        assert_eq!(
            guard.tickets[0].order.received_at, "2026-12-28T09:00:00Z",
            "{poison}"
        );
    }
    let cache = seeded_cache();
    let mut ticket = cached_ticket();
    ticket.order.started_at = Some(String::default());
    assert!(apply_kds_snapshot_rebuild(&cache, vec![Ok(vec![ticket])]));
    assert_eq!(cache.read().unwrap().tickets.len(), 1);
}

fn table_lock_event(terminal_id: &str) -> crate::lan_server::TableSyncEvent {
    crate::lan_server::TableSyncEvent::LockAcquired(crate::lan_server::TableLockAcquired {
        table_id: "table-lease-1".to_string(),
        terminal_id: terminal_id.to_string(),
        terminal_label: None,
        held_cart_id: None,
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-29T07:00:00Z".to_string(),
    })
}

fn table_release_event(terminal_id: &str) -> crate::lan_server::TableSyncEvent {
    crate::lan_server::TableSyncEvent::LockReleased(crate::lan_server::TableLockReleased {
        table_id: "table-lease-1".to_string(),
        terminal_id: terminal_id.to_string(),
        released_at: "2026-12-29T07:01:00Z".to_string(),
    })
}

fn lease_tracker() -> std::sync::RwLock<crate::lan_server::TableLeaseTracker> {
    std::sync::RwLock::new(crate::lan_server::TableLeaseTracker::new())
}

#[test]
fn conflicting_table_lock_is_not_announced_as_acquired() {
    // The tracker refuses a second terminal's acquire while the first
    // lease is live, but the uplink arm used to announce the raw frame
    // to the UI anyway: the floor plan then showed the refused terminal
    // as the holder while the tracker (and the discovery payload served
    // to reconnecting peers) still named the first terminal.
    let tracker = lease_tracker();
    let now_ms = 1_800_000_000_000;
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-a"), now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-b"), now_ms + 1_000),
        None,
        "a refused acquire must not be announced to the UI"
    );
    let leases = tracker.read().unwrap().active_leases(now_ms + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].terminal_id, "terminal-a");
}

#[test]
fn non_owner_table_release_is_not_announced_as_released() {
    // The tracker only releases for the holding terminal, but the
    // uplink arm used to announce every release frame to the UI: a
    // foreign or stale release could clear the holder's conflict
    // warning on screen while the lease stayed live in the tracker.
    // The owner's own release is still announced and clears the lease.
    let tracker = lease_tracker();
    let now_ms = 1_800_000_000_000;
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-a"), now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_uplink_table_lease(&tracker, &table_release_event("terminal-b"), now_ms + 1_000),
        None,
        "a refused release must not be announced to the UI"
    );
    assert_eq!(
        tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
        1,
        "the holder's lease survives a foreign release"
    );
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_release_event("terminal-a"), now_ms + 2_000),
        Some(TableLeaseAnnouncement::Released(_))
    ));
    assert!(
        tracker
            .read()
            .unwrap()
            .active_leases(now_ms + 2_000)
            .is_empty()
    );
}

fn cart_claim_event(
    table_id: &str,
    cart_id: &str,
    terminal_id: &str,
) -> crate::lan_server::TableSyncEvent {
    crate::lan_server::TableSyncEvent::LockAcquired(crate::lan_server::TableLockAcquired {
        table_id: table_id.to_string(),
        terminal_id: terminal_id.to_string(),
        terminal_label: None,
        held_cart_id: Some(cart_id.to_string()),
        lease_ttl_ms: 300_000,
        acquired_at: "2026-12-29T07:00:00Z".to_string(),
    })
}

fn cart_release_event(cart_id: &str, terminal_id: &str) -> crate::lan_server::TableSyncEvent {
    crate::lan_server::TableSyncEvent::LockReleased(crate::lan_server::TableLockReleased {
        table_id: cart_id.to_string(),
        terminal_id: terminal_id.to_string(),
        released_at: "2026-12-29T07:01:00Z".to_string(),
    })
}

#[test]
fn cart_keyed_release_clears_the_table_lease_it_names() {
    // A claim is keyed by the table while the release door carries
    // only the cart/tab id: the desktop producer resolves that to
    // the table when it can, but publishes the cart key when its
    // tracker holds no match (restart/expiry) on the stated
    // expectation that peers resolve it there, and a tablet whose
    // claim-key map forgot the table publishes the cart key too.
    // The mobile receive arm resolves exactly one own lease by
    // held cart; this arm only exact-matched the table key, so a
    // legitimate holder release was refused as foreign, never
    // re-broadcast, and the lease lingered to TTL refusing the
    // next holder meanwhile.
    let tracker = lease_tracker();
    let now_ms = 1_800_000_000_000;
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("Table 1", "cart-9", "terminal-a"),
            now_ms
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    // The announcement must name the table that actually freed,
    // not the cart key the frame carried: the UI keys its
    // table-to-lease mapping by table_id, so announcing "cart-9"
    // left that mapping stale while the tracker freed "Table 1".
    let announcement = apply_uplink_table_lease(
        &tracker,
        &cart_release_event("cart-9", "terminal-a"),
        now_ms + 1_000,
    );
    match announcement {
        Some(TableLeaseAnnouncement::Released(rel)) => {
            assert_eq!(rel.table_id, "Table 1");
            assert_eq!(rel.terminal_id, "terminal-a");
        }
        other => panic!("cart-keyed holder release must announce, got {other:?}"),
    }
    assert!(
        tracker
            .read()
            .unwrap()
            .active_leases(now_ms + 1_000)
            .is_empty(),
        "the cart-keyed holder release must clear the table lease"
    );
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("Table 1", "cart-10", "terminal-b"),
            now_ms + 2_000
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
}

#[test]
fn ambiguous_or_colliding_cart_keyed_release_is_refused_whole() {
    // Resolution must name exactly one lease of the releasing
    // terminal, and the frame id must not name a live table lease:
    // one cart held against two tables would free an arbitrary
    // table in hash order, a foreign cart release would clear
    // another terminal's conflict warning, and held_cart_id is
    // wire-supplied, so a peer claiming its own table while
    // naming a victim's table as its held cart must not have its
    // refused foreign release reinterpreted as a cart release.
    let now_ms = 1_800_000_000_000;

    let tracker = lease_tracker();
    for table in ["Table 1", "Table 2"] {
        assert!(matches!(
            apply_uplink_table_lease(
                &tracker,
                &cart_claim_event(table, "cart-9", "terminal-a"),
                now_ms
            ),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }
    assert_eq!(
        apply_uplink_table_lease(
            &tracker,
            &cart_release_event("cart-9", "terminal-a"),
            now_ms + 1_000
        ),
        None,
        "an ambiguous cart-keyed release must not be announced"
    );
    assert_eq!(
        tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
        2,
        "an ambiguous cart-keyed release frees neither lease"
    );
    assert_eq!(
        apply_uplink_table_lease(
            &tracker,
            &cart_release_event("cart-9", "terminal-b"),
            now_ms + 2_000
        ),
        None,
        "a foreign cart-keyed release must not be announced"
    );

    let tracker = lease_tracker();
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("Table 1", "cart-1", "terminal-a"),
            now_ms
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("Table 2", "Table 1", "terminal-b"),
            now_ms
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_uplink_table_lease(
            &tracker,
            &cart_release_event("Table 1", "terminal-b"),
            now_ms + 1_000
        ),
        None,
        "a release naming a live foreign table must not be reinterpreted as a cart release"
    );
    assert_eq!(
        tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
        2,
        "the colliding release frees neither lease"
    );
}

#[test]
fn garbled_release_stamp_is_refused_whole_and_clears_nothing() {
    // The tracker judges a release stamp only for stale-replay
    // ordering and fails open when it cannot parse: a holder release
    // carrying a garbled `released_at` cleared the live lease, was
    // announced to the UI, and was re-broadcast to peers, even
    // though no producer in this system mints a non-RFC-3339 stamp
    // (both release doors stamp chrono UTC) and an unparseable
    // stamp proves nothing about which lease epoch it belongs to --
    // a replayed prior-epoch release with its stamp corrupted
    // evicted the holder's newer lease. Like the claim gate's
    // parseable-stamp rule and the ambiguous/foreign cart cases,
    // the frame is refused whole: nothing clears, nothing is
    // announced or re-broadcast, and the lease lingers to TTL, the
    // safe side. A well-stamped holder release still clears.
    let now_ms = 1_800_000_000_000;
    for stamp in [
        "",
        "not-a-stamp",
        "2026-13-40T99:99:99Z",
        " 2026-12-29T07:01:00Z",
    ] {
        let tracker = lease_tracker();
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &table_lock_event("terminal-a"), now_ms),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
        let mut event = table_release_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut event {
            rel.released_at = stamp.to_string();
        }
        assert_eq!(
            apply_uplink_table_lease(&tracker, &event, now_ms + 1_000),
            None,
            "a release with garbled stamp {stamp:?} must not be announced"
        );
        assert_eq!(
            tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
            1,
            "a release with garbled stamp {stamp:?} must clear nothing"
        );
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &table_release_event("terminal-a"), now_ms + 2_000),
            Some(TableLeaseAnnouncement::Released(_))
        ));
    }

    // The cart-keyed shape resolves through the same gate: a garbled
    // stamp must not clear the lease it names by held cart either.
    let tracker = lease_tracker();
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("Table 1", "cart-9", "terminal-a"),
            now_ms
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut event = cart_release_event("cart-9", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut event {
        rel.released_at = "not-a-stamp".to_string();
    }
    assert_eq!(
        apply_uplink_table_lease(&tracker, &event, now_ms + 1_000),
        None,
        "a cart-keyed release with a garbled stamp must not be announced"
    );
    assert_eq!(
        tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
        1,
        "a cart-keyed release with a garbled stamp must clear nothing"
    );
}

#[test]
fn garbled_acquire_stamp_is_refused_whole_and_installs_nothing() {
    // Sibling of the garbled-release gate: the tracker judges an
    // acquire stamp only for stale-replay ordering and fails open
    // when it cannot parse, so a claim carrying a garbled
    // `acquired_at` installed a live lease, was announced to the
    // UI, and was re-broadcast to peers, even though no producer
    // in this system mints a non-RFC-3339 stamp (both claim doors
    // stamp chrono UTC). Worse, the garbled stamp then sits in the
    // tracker as the lease epoch, where both ordering guards fail
    // open against it: a replayed prior-epoch claim from the same
    // terminal overwrites the live lease, and a stale prior-epoch
    // release clears it. Refuse the frame whole, like the release
    // and claim gates: nothing installs, nothing is announced or
    // re-broadcast, and a garbled renewal leaves the live lease
    // (and its parseable epoch) untouched. A well-stamped claim
    // still acquires.
    let now_ms = 1_800_000_000_000;
    for stamp in [
        "",
        "not-a-stamp",
        "2026-13-40T99:99:99Z",
        " 2026-12-29T07:00:00Z",
    ] {
        let tracker = lease_tracker();
        let mut event = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.acquired_at = stamp.to_string();
        }
        assert_eq!(
            apply_uplink_table_lease(&tracker, &event, now_ms),
            None,
            "an acquire with garbled stamp {stamp:?} must not be announced"
        );
        assert!(
            tracker.read().unwrap().active_leases(now_ms).is_empty(),
            "an acquire with garbled stamp {stamp:?} must install nothing"
        );
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &table_lock_event("terminal-b"), now_ms + 1_000),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }

    // A garbled renewal from the holder must not replace the live
    // lease epoch: the original lease stays, so the stale-release
    // ordering guard keeps judging against a parseable stamp.
    let tracker = lease_tracker();
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-a"), now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut event = table_lock_event("terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
        lock.acquired_at = "not-a-stamp".to_string();
        lock.held_cart_id = Some("cart-replayed".to_string());
    }
    assert_eq!(
        apply_uplink_table_lease(&tracker, &event, now_ms + 1_000),
        None,
        "a holder renewal with a garbled stamp must not be announced"
    );
    let leases = tracker.read().unwrap().active_leases(now_ms + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].acquired_at, "2026-12-29T07:00:00Z");
    assert_eq!(leases[0].held_cart_id, None);
}

#[test]
fn garbled_held_cart_id_acquire_is_refused_whole_and_installs_nothing() {
    // held_cart_id is matched verbatim downstream: the UI keys the
    // conflict warning by it (wireLeaseKey prefers it over the table
    // id) and a cart-keyed release resolves against it exactly. Both
    // claim doors validate tab_id as an identity, so no producer
    // mints a blank, padded, or control-bearing spelling -- yet
    // the receive arm installed such a lease whole: it blocked
    // the table in the tracker and was announced and
    // re-broadcast, while the warning sat under a key no tab ever
    // checks and a cart-keyed holder release could never match it,
    // so the phantom lingered to TTL. Refuse the frame whole, like
    // the garbled-stamp gates; an absent cart id (the legacy shape)
    // and a producer-shaped one still acquire.
    let now_ms = 1_800_000_000_000;
    for cart in ["", "   ", " cart-9", "cart-9 ", "cart\u{7}9"] {
        let tracker = lease_tracker();
        let mut event = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.held_cart_id = Some(cart.to_string());
        }
        assert_eq!(
            apply_uplink_table_lease(&tracker, &event, now_ms),
            None,
            "an acquire with garbled held_cart_id {cart:?} must not be announced"
        );
        assert!(
            tracker.read().unwrap().active_leases(now_ms).is_empty(),
            "an acquire with garbled held_cart_id {cart:?} must install nothing"
        );
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &table_lock_event("terminal-b"), now_ms + 1_000),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
    }
    // A garbled-cart renewal from the holder leaves the live lease
    // and its real cart key untouched.
    let tracker = lease_tracker();
    assert!(matches!(
        apply_uplink_table_lease(
            &tracker,
            &cart_claim_event("table-lease-1", "cart-9", "terminal-a"),
            now_ms
        ),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut event = cart_claim_event("table-lease-1", " cart-10", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
        lock.acquired_at = "2026-12-29T07:01:00Z".to_string();
    }
    assert_eq!(
        apply_uplink_table_lease(&tracker, &event, now_ms + 1_000),
        None,
        "a holder renewal with a garbled held_cart_id must not be announced"
    );
    let leases = tracker.read().unwrap().active_leases(now_ms + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].held_cart_id.as_deref(), Some("cart-9"));
}

#[test]
fn garbled_terminal_label_drops_to_none_but_lease_still_holds() {
    // Desktop twin of the mobile lease door: `terminal_label` is
    // display-only -- the UI names the holder from it
    // (`terminal_label || terminal_id`) and no tracker verdict keys
    // on it -- yet this receive arm stored and announced it
    // verbatim. A whitespace-only label is truthy in the UI, so
    // the conflict warning named an invisible holder staff cannot
    // find to ask or take over from; a control/newline label can
    // forge extra warning text; and the tracker copy rides the
    // discovery payload to every reconnecting peer. Refusing the
    // lease whole over a display field would be worse -- the
    // table would read free while the holder edits, inviting the
    // duplicate edit the lease exists to prevent. So a
    // present-but-blank/padded/control label drops to absent (the
    // UI falls back to `terminal_id`), the lease still installs
    // and refuses rivals, and a legitimate interior-whitespace
    // label survives verbatim in the announcement, the tracker,
    // and the discovery payload served from it.
    let now_ms = 1_800_000_000_000;
    for label in ["", "   ", " Counter 1", "Counter 1 ", "Counter\n1 is free"] {
        let tracker = lease_tracker();
        let mut event = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.terminal_label = Some(label.to_string());
        }
        let announced = apply_uplink_table_lease(&tracker, &event, now_ms);
        let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
            panic!("a garbled label {label:?} must not refuse the lease");
        };
        assert_eq!(lock.terminal_label, None, "garbled label {label:?} drops");
        let leases = active_table_leases(&tracker, now_ms);
        assert_eq!(leases.len(), 1);
        assert_eq!(leases[0].terminal_label, None);
        assert_eq!(
            apply_uplink_table_lease(&tracker, &table_lock_event("terminal-b"), now_ms + 1_000),
            None,
            "the cleaned lease still refuses a rival"
        );
    }

    let tracker = lease_tracker();
    let mut event = table_lock_event("terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
        lock.terminal_label = Some("Waiter Tablet 1".to_string());
    }
    let announced = apply_uplink_table_lease(&tracker, &event, now_ms);
    let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
        panic!("a legitimate label must acquire");
    };
    assert_eq!(lock.terminal_label.as_deref(), Some("Waiter Tablet 1"));
    assert_eq!(
        active_table_leases(&tracker, now_ms)[0]
            .terminal_label
            .as_deref(),
        Some("Waiter Tablet 1"),
        "a legitimate label survives into the discovery payload"
    );
}

#[test]
fn lease_frames_are_not_rebroadcast_before_the_tracker_verdict() {
    // The uplink handler used to re-broadcast the raw frame to every
    // other peer BEFORE judging it, so a refused acquire (another
    // terminal holds the lease) and a foreign release were announced
    // to peers even though this terminal's tracker refused them --
    // a peer whose replica had not seen the holder accepted the
    // refused terminal as holder. Lease frames must defer the
    // re-broadcast until the verdict; everything else (including a
    // table frame this build cannot parse, which a newer peer may
    // still understand) keeps the immediate re-broadcast.
    let lock = serde_json::to_string(&table_lock_event("terminal-b")).unwrap();
    let release = serde_json::to_string(&table_release_event("terminal-b")).unwrap();
    assert!(
        uplink_rebroadcast_deferred(&lock),
        "a lock-acquired frame must wait for the tracker verdict: {lock}"
    );
    assert!(
        uplink_rebroadcast_deferred(&release),
        "a lock-released frame must wait for the tracker verdict: {release}"
    );
    assert!(
        uplink_rebroadcast_deferred(&format!("  {lock}  ")),
        "surrounding whitespace must not smuggle a lease frame past the gate"
    );
    for frame in [
        r#"{"type":"table.claim_requested"}"#,
        r#"{"type":"table.future_variant","table_id":"t1"}"#,
        r#"{"type":"kds.order_ready"}"#,
        "not json at all",
        "",
    ] {
        assert!(
            !uplink_rebroadcast_deferred(frame),
            "non-lease frames keep the immediate re-broadcast: {frame:?}"
        );
    }
}

#[test]
fn refused_lease_transition_has_no_rebroadcast_to_make() {
    // Composition pin for the uplink wiring: a deferred frame is
    // re-broadcast only on an accepted announcement, so a refused
    // acquire / foreign release produces neither a UI announcement
    // nor a peer re-broadcast, while the holder's own transitions do.
    let tracker = lease_tracker();
    let now_ms = 1_800_000_000_000;
    let accepted = table_lock_event("terminal-a");
    assert!(uplink_rebroadcast_deferred(
        &serde_json::to_string(&accepted).unwrap()
    ));
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &accepted, now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    assert_eq!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-b"), now_ms + 1_000),
        None,
        "refused acquire: no announcement, hence no re-broadcast"
    );
    assert_eq!(
        apply_uplink_table_lease(&tracker, &table_release_event("terminal-b"), now_ms + 2_000),
        None,
        "foreign release: no announcement, hence no re-broadcast"
    );
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_release_event("terminal-a"), now_ms + 3_000),
        Some(TableLeaseAnnouncement::Released(_))
    ));
}

#[test]
fn crdt_delta_is_announced_only_after_a_store_applies_it() {
    // The DeltaBroadcast arm used to emit "sync:crdt-delta-received"
    // unconditionally after the per-store loop, so batches that landed
    // nowhere -- another tenant's, refused by every store's apply, or
    // received with no store open -- were announced as replicated.
    use CrdtStoreOutcome::{AlreadyHeld, Applied, ApplyFailed, ForeignTenant};
    assert!(
        !crdt_delta_should_announce([AlreadyHeld]),
        "a replayed or empty batch inserted nothing: no announcement"
    );
    assert!(
        !crdt_delta_should_announce([]),
        "no store attempted the batch: nothing landed, no announcement"
    );
    assert!(
        !crdt_delta_should_announce([ForeignTenant]),
        "a foreign-tenant batch must not be announced as replicated"
    );
    assert!(
        !crdt_delta_should_announce([ApplyFailed]),
        "a batch that failed to apply must not be announced as replicated"
    );
    assert!(
        !crdt_delta_should_announce([ForeignTenant, ApplyFailed]),
        "skipped plus failed still means nothing landed"
    );
    assert!(
        crdt_delta_should_announce([Applied]),
        "an applied batch is announced"
    );
}

#[test]
fn crdt_delta_applied_by_one_store_is_announced_despite_other_stores() {
    // Multi-store installs: one store landing the batch is enough to
    // announce, even when another store skips it as foreign or fails.
    use CrdtStoreOutcome::{AlreadyHeld, Applied, ApplyFailed, ForeignTenant};
    assert!(crdt_delta_should_announce([AlreadyHeld, Applied]));
    assert!(crdt_delta_should_announce([ForeignTenant, Applied]));
    assert!(crdt_delta_should_announce([ApplyFailed, Applied]));
    assert!(crdt_delta_should_announce([
        ForeignTenant,
        ApplyFailed,
        Applied
    ]));
}

#[test]
fn table_status_is_announced_only_after_a_store_applies_it() {
    // The StatusChanged arm used to emit "tables:status-changed" plus
    // "tabs:changed" unconditionally after the per-store loop, and the
    // unparseable-frame arm emitted both as null too. The floor-plan
    // listener ignores a null status payload, but "tabs:changed"
    // reloads the floor plan and the open bills, so an unknown/stale
    // table, a failed apply, no open store, or a garbled frame all
    // forced reloads for a transition that never landed.
    use TableStatusStoreOutcome::{Applied, ApplyFailed, NotApplied};
    assert!(
        !table_status_should_announce([]),
        "no store attempted the transition: nothing landed, no announcement"
    );
    assert!(
        !table_status_should_announce([NotApplied]),
        "an unknown or stale table must not be announced"
    );
    assert!(
        !table_status_should_announce([ApplyFailed]),
        "a transition that failed to apply must not be announced"
    );
    assert!(
        !table_status_should_announce([NotApplied, ApplyFailed]),
        "not-applied plus failed still means nothing landed"
    );
    assert!(
        table_status_should_announce([Applied]),
        "an applied transition is announced"
    );
}

#[test]
fn table_status_applied_by_one_store_is_announced_despite_other_stores() {
    // Multi-store installs: the table lives in one store, so the other
    // stores report NotApplied for the same frame; one Applied is
    // enough to announce.
    use TableStatusStoreOutcome::{Applied, ApplyFailed, NotApplied};
    assert!(table_status_should_announce([NotApplied, Applied]));
    assert!(table_status_should_announce([ApplyFailed, Applied]));
    assert!(table_status_should_announce([
        NotApplied,
        ApplyFailed,
        Applied
    ]));
}

#[test]
fn poisoned_lease_tracker_still_serves_its_active_leases() {
    // The discovery provider mapped a poisoned tracker read to an empty
    // lease list, indistinguishable from "no table is held": a
    // reconnecting peer then acquired a table another terminal still
    // held. Recovery must serve the real holder, while a genuinely
    // expired lease still reads as empty.
    let tracker = lease_tracker();
    let now_ms = 1_800_000_000_000;
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &table_lock_event("terminal-a"), now_ms),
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

    let leases = active_table_leases(&tracker, now_ms + 1_000);
    assert_eq!(leases.len(), 1, "a poisoned tracker must not serve empty");
    assert_eq!(leases[0].terminal_id, "terminal-a");
    assert!(
        active_table_leases(&tracker, now_ms + 300_001).is_empty(),
        "an expired lease still reads as genuinely empty after recovery"
    );
}

#[test]
fn kds_event_is_announced_only_after_a_store_applies_it() {
    // The uplink closure emitted `kds:orders-changed` for every parsed
    // KDS frame: a refused line-scoped recall, a ready the forward-only
    // machine absorbed, a foreign-scope bump, a placed echo this shell
    // deliberately does not ingest, and a frame received with no store
    // open all announced a board change that never landed -- the
    // desktop twin of the mobile announce gate, and of the CRDT and
    // table-status arms beside it. Only an event a store applied may
    // announce; in a multi-store install one Applied suffices.
    use KdsStoreOutcome::{Applied, ApplyFailed, NotApplied};
    assert!(!kds_event_should_announce([]));
    assert!(!kds_event_should_announce([NotApplied, ApplyFailed]));
    assert!(kds_event_should_announce([NotApplied, Applied]));

    let db = kasirmu_core::migrations::fresh_db();
    seed_served_ticket(&db);
    assert_eq!(
        apply_uplink_kds_event(&db, &recalled_event(Some("kds-line-recall-line"))),
        NotApplied,
        "a refused line-scoped recall applied nothing"
    );
    assert_eq!(
        apply_uplink_kds_event(&db, &ready_event("kds-line-recall")),
        NotApplied,
        "a ready absorbed by a served ticket applied nothing"
    );
    assert_eq!(
        apply_uplink_kds_event(&db, &placed_event("kds-line-recall")),
        NotApplied,
        "a placed echo is not ingested on the desktop"
    );
    let crate::lan_server::KdsSyncEvent::Recalled(mut stale) = recalled_event(None) else {
        unreachable!("recalled_event builds a Recalled event")
    };
    stale.occurred_at = "2026-12-28T09:00:00Z".to_string();
    assert_eq!(
        apply_uplink_kds_event(&db, &crate::lan_server::KdsSyncEvent::Recalled(stale)),
        NotApplied,
        "a stale recall the writer discards applied nothing"
    );
    assert_eq!(ticket_status(&db), "served");
    assert_eq!(
        apply_uplink_kds_event(&db, &recalled_event(None)),
        Applied,
        "a whole-ticket recall that lands announces"
    );
    assert_eq!(ticket_status(&db), "preparing");

    let db = kasirmu_core::migrations::fresh_db();
    seed_pending_line(&db);
    assert_eq!(
        apply_uplink_kds_event(&db, &bumped_event("kds-other", "kds-line-recall-line")),
        NotApplied,
        "a foreign-scope bump applied nothing"
    );
    assert_eq!(
        apply_uplink_kds_event(
            &db,
            &bumped_event("kds-line-recall", "kds-line-recall-line")
        ),
        Applied,
        "an own-ticket bump that lands announces"
    );
    assert_eq!(
        apply_uplink_kds_event(&db, &ready_event("kds-ghost")),
        ApplyFailed,
        "a ready for an unknown ticket is a failed apply, not a change"
    );
}

fn table_claim_event(
    table_id: &str,
    requester_terminal_id: &str,
    requested_at: &str,
) -> crate::lan_server::TableSyncEvent {
    crate::lan_server::TableSyncEvent::ClaimRequested(crate::lan_server::TableClaimRequested {
        table_id: table_id.to_string(),
        requester_terminal_id: requester_terminal_id.to_string(),
        requested_at: requested_at.to_string(),
    })
}

#[test]
fn claim_frames_are_not_rebroadcast_before_the_plausibility_verdict() {
    // ClaimRequested was the last uplink arm judged nowhere: the raw
    // frame was re-broadcast to every peer first and then announced
    // to the UI unconditionally, so a claim naming no table, no
    // requester, or no parseable request time still propagated
    // mesh-wide as a handover request nobody could act on -- the
    // lease arms defer for exactly this reason. A parseable claim
    // frame must wait for its plausibility verdict; an unparseable
    // one keeps the immediate re-broadcast (a newer peer may still
    // understand it), like every other non-lease frame.
    let claim = serde_json::to_string(&table_claim_event(
        "table-lease-1",
        "terminal-b",
        "2026-12-29T07:02:00Z",
    ))
    .unwrap();
    assert!(
        uplink_rebroadcast_deferred(&claim),
        "a claim-requested frame must wait for the plausibility verdict: {claim}"
    );
    assert!(
        uplink_rebroadcast_deferred(&format!("  {claim}  ")),
        "surrounding whitespace must not smuggle a claim frame past the gate"
    );
    assert!(
        !uplink_rebroadcast_deferred(r#"{"type":"table.claim_requested"}"#),
        "an unparseable claim frame keeps the immediate re-broadcast"
    );
}

#[test]
fn implausible_table_claim_is_not_announced_or_rebroadcast() {
    // Composition pin for the uplink wiring: a claim frame is
    // deferred (above) and the arm re-broadcasts + emits only on a
    // plausible verdict, so a claim naming no table, no requester,
    // or no parseable request time produces neither. Each field is
    // refused on its own; a producer-shaped claim still announces.
    let plausible = table_claim_event("table-lease-1", "terminal-b", "2026-12-29T07:02:00Z");
    let crate::lan_server::TableSyncEvent::ClaimRequested(claim) = &plausible else {
        unreachable!("table_claim_event builds a ClaimRequested event")
    };
    assert!(
        table_claim_should_announce(claim, 1_800_000_000_000),
        "a producer-shaped claim announces"
    );
    for (table_id, requester, requested_at) in [
        ("", "terminal-b", "2026-12-29T07:02:00Z"),
        ("table-lease-1", " terminal-b ", "2026-12-29T07:02:00Z"),
        ("table-lease-1", "terminal-b", "not-a-timestamp"),
    ] {
        let event = table_claim_event(table_id, requester, requested_at);
        let crate::lan_server::TableSyncEvent::ClaimRequested(claim) = &event else {
            unreachable!("table_claim_event builds a ClaimRequested event")
        };
        assert!(
            !table_claim_should_announce(claim, 1_800_000_000_000),
            "implausible claim must not announce: {claim:?}"
        );
        assert!(
            uplink_rebroadcast_deferred(&serde_json::to_string(&event).unwrap()),
            "implausible claim must not keep the immediate re-broadcast: {claim:?}"
        );
    }
}

#[test]
fn table_discovery_drops_a_table_id_two_stores_claim_and_skips_an_unreadable_store() {
    // The discovery payload is the union of every open store's
    // tables, and the peer applies it into ONE database keyed by
    // table id. The same id read from two stores names two rows
    // with one identity: publishing both lets whichever copy the
    // peer applies last (or, on equal stamps, first) overwrite the
    // other store's table on its floor plan. Neither copy may
    // publish; the unambiguous tables still do. A store whose
    // tables cannot be read contributes nothing rather than
    // withholding the rest -- the peer's monotonic apply makes a
    // partial union stale at worst, never a rollback.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-table-discovery");
    let manager = platform_core::StoreDatabaseManager::new(
        dir.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let seed = |store_id: &str, tables: &[(&str, &str)]| {
        let conn = manager.open_store(store_id).unwrap();
        let db = conn.lock().unwrap();
        let store = kasirmu_core::db::Store::new(&db);
        for (id, name) in tables {
            store
                .create_table(&kasirmu_core::Table {
                    id: (*id).into(),
                    name: (*name).into(),
                    capacity: 4,
                    pos_x: 10.0,
                    pos_y: 20.0,
                    shape: "circle".into(),
                    width: 10.0,
                    height: 10.0,
                    status: "available".into(),
                    active_sale_id: None,
                    section: "Main".into(),
                    active: true,
                    sort_order: 0,
                    created_at: String::default(),
                    updated_at: String::default(),
                })
                .unwrap();
        }
    };
    seed(
        "store-a",
        &[("table-shared", "A copy"), ("table-a-only", "A only")],
    );
    seed(
        "store-b",
        &[("table-shared", "B copy"), ("table-b-only", "B only")],
    );
    seed("store-broken", &[("table-broken", "Broken")]);
    {
        let conn = manager.open_store("store-broken").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE tables").unwrap();
    }

    let mut ids: Vec<String> = collect_table_states(&manager)
        .into_iter()
        .map(|table| table.id)
        .collect();
    ids.sort();
    assert_eq!(
        ids,
        vec!["table-a-only".to_string(), "table-b-only".to_string()],
        "a duplicated id publishes neither copy; an unreadable store withholds only itself"
    );
}

/// The LAN boot step is the largest unreachable block in the crate: it
/// takes `&mut tauri::App`, so no unit test could call it. Its body only
/// touches `App::state`/`App::handle`, which every Tauri runtime
/// provides, so it is generic now and a mock run can drive the real code.
///
/// With no LAN configured the step must still complete and leave the
/// app usable — that early return is the path every install takes.
#[test]
fn configure_over_a_mock_runtime_completes_with_no_lan_configured() {
    let mut app = tauri::test::mock_builder()
        .manage(AppState::for_test_with_conn(
            kasirmu_core::migrations::fresh_db(),
        ))
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build the mock app");

    configure(&mut app);
    assert!(
        app.state::<AppState>()
            .db
            .try_lock()
            .expect("state survives the boot step")
            .is_autocommit(),
        "the connection is untouched by a disabled LAN"
    );
}

#[test]
fn a_replicated_batch_is_announced_only_when_one_store_applied_it() {
    // Empty outcomes mean nothing was even attempted (no store open, or
    // the lock was unavailable); a batch every store skipped must not be
    // announced as replicated, or the UI claims a change nobody made.
    assert!(!crdt_delta_should_announce(Vec::<CrdtStoreOutcome>::new()));
    assert!(!crdt_delta_should_announce([
        CrdtStoreOutcome::ForeignTenant,
        CrdtStoreOutcome::ApplyFailed,
    ]));
    assert!(crdt_delta_should_announce([
        CrdtStoreOutcome::ForeignTenant,
        CrdtStoreOutcome::Applied,
    ]));

    assert!(!table_status_should_announce(
        Vec::<TableStatusStoreOutcome>::new()
    ));
    assert!(!table_status_should_announce([
        TableStatusStoreOutcome::NotApplied,
        TableStatusStoreOutcome::ApplyFailed,
    ]));
    assert!(table_status_should_announce([
        TableStatusStoreOutcome::NotApplied,
        TableStatusStoreOutcome::Applied,
    ]));

    assert!(!kds_event_should_announce(Vec::<KdsStoreOutcome>::new()));
    assert!(!kds_event_should_announce([
        KdsStoreOutcome::NotApplied,
        KdsStoreOutcome::ApplyFailed,
    ]));
    assert!(kds_event_should_announce([
        KdsStoreOutcome::NotApplied,
        KdsStoreOutcome::Applied,
    ]));
}

#[test]
fn a_claim_is_announced_only_in_the_producer_identity_shape() {
    let good = crate::lan_server::TableClaimRequested {
        table_id: "tbl-7".into(),
        requester_terminal_id: "term-b".into(),
        requested_at: "2026-12-30T03:00:00.000Z".into(),
    };
    assert!(table_claim_should_announce(&good, 1_800_000_000_000));

    for (table, terminal, stamp) in [
        (
            "   ".to_string(),
            "term-b".to_string(),
            "2026-12-30T03:00:00.000Z",
        ),
        (
            " tbl-7".to_string(),
            "term-b".to_string(),
            "2026-12-30T03:00:00.000Z",
        ),
        (
            "tbl-7".to_string(),
            String::default(),
            "2026-12-30T03:00:00.000Z",
        ),
        ("tbl-7".to_string(), "term-b".to_string(), "not-a-stamp"),
    ] {
        let claim = crate::lan_server::TableClaimRequested {
            table_id: table,
            requester_terminal_id: terminal,
            requested_at: stamp.into(),
        };
        assert!(
            !table_claim_should_announce(&claim, 1_800_000_000_000),
            "an implausible claim must announce nothing: {claim:?}"
        );
    }
}

#[test]
fn the_live_queue_and_lease_projections_answer_from_an_unpoisoned_guard() {
    let cache = std::sync::RwLock::new(crate::lan_server::KdsQueueSnapshot::default());
    assert!(kds_queue_snapshot(&cache).tickets.is_empty());

    let tracker = std::sync::RwLock::new(kasirmu_lan::TableLeaseTracker::new());
    assert!(
        active_table_leases(&tracker, 1_000).is_empty(),
        "no lease held means an empty list, readable as genuinely empty"
    );
}

#[test]
fn concurrent_first_use_mints_one_lan_identity_for_every_caller() {
    // Two first-use callers on separate connections (a second process
    // starting against the same store DB) must not each mint an
    // identity: the loser's sealed material is overwritten in
    // settings, so it presents a pinnable-looking salt/device key
    // this session that silently changes on the next start -- the
    // exact failure the unpersistable-material arm refuses. The
    // loopback path is worse: a passphrase/material pair minted
    // under different winners leaves material sealed under a
    // passphrase that no longer exists, refusing LAN peers on every
    // later start. Every caller must return the one persisted
    // identity, and a reload must present that same identity.
    // Repeated rounds: the race window is the read-to-write gap, so
    // one round can serialise by luck.
    let dir = kasirmu_test_support::tempdir_with_prefix("kasirmu_desktop_lan_race_");
    let path = dir.path().join("identity.db");
    {
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let race = |load: fn(&rusqlite::Connection) -> Option<kasirmu_lan::PskV2Config>| {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    let conn = rusqlite::Connection::open(&path).unwrap();
                    // Match production: state/db_open gives 5 s.
                    conn.busy_timeout(std::time::Duration::from_secs(5))
                        .unwrap();
                    barrier.wait();
                    load(&conn).map(|config| config.salt_hex())
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap().expect("identity minted or adopted"))
            .collect::<Vec<String>>()
    };
    for round in 0..10 {
        let salts = race(|conn| load_or_create_psk_v2(conn, "operator-passphrase"));
        assert!(
            salts.windows(2).all(|w| w[0] == w[1]),
            "round {round}: concurrent first use minted divergent identities: {salts:?}"
        );
        let conn = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            load_or_create_psk_v2(&conn, "operator-passphrase")
                .expect("persisted identity reloads")
                .salt_hex(),
            salts[0],
            "round {round}: the identity every caller presented must be the persisted one"
        );
        kasirmu_core::Settings::remove(&conn, NOISE_V2_SETTING).unwrap();
    }
    for round in 0..6 {
        let salts = race(load_or_create_loopback_psk_v2);
        assert!(
            salts.windows(2).all(|w| w[0] == w[1]),
            "loopback round {round}: concurrent first use minted divergent identities: {salts:?}"
        );
        let conn = rusqlite::Connection::open(&path).unwrap();
        assert_eq!(
            load_or_create_loopback_psk_v2(&conn)
                .expect("persisted loopback identity reloads")
                .salt_hex(),
            salts[0],
            "loopback round {round}: presented identity must be the persisted one"
        );
        kasirmu_core::Settings::remove(&conn, LOOPBACK_PSK_SETTING).unwrap();
        kasirmu_core::Settings::remove(&conn, LOOPBACK_NOISE_V2_SETTING).unwrap();
    }
}

#[test]
fn create_sealed_setting_adopts_a_winner_without_rewriting_it() {
    // The losing first-use caller re-reads under the write lock and
    // must present the winner's identity, not mint over it.
    let db = kasirmu_core::migrations::fresh_db();
    let sealed = kasirmu_core::crypto::encrypt_lan_psk("winner-passphrase").unwrap();
    kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, &sealed).unwrap();
    let (passphrase, minted) = create_sealed_setting(
        &db,
        LOOPBACK_PSK_SETTING,
        decode_loopback_passphrase,
        || panic!("adopting a winner must not mint"),
    )
    .expect("winner adopted");
    assert_eq!(passphrase, "winner-passphrase");
    assert!(!minted);
    assert_eq!(
        setting(&db, LOOPBACK_PSK_SETTING).as_deref(),
        Some(sealed.as_str()),
        "adopting the winner must not rewrite the sealed row"
    );
}

#[test]
fn create_sealed_setting_refuses_to_overwrite_a_corrupt_winner() {
    // A non-blank row that appeared after the first read may be
    // recoverable material: refuse, never overwrite it with a fresh
    // identity that breaks every paired peer.
    let db = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&db, LOOPBACK_PSK_SETTING, "not-a-sealed-blob").unwrap();
    assert!(
        create_sealed_setting(
            &db,
            LOOPBACK_PSK_SETTING,
            decode_loopback_passphrase,
            || { panic!("a corrupt winner must not be minted over") }
        )
        .is_none()
    );
    assert_eq!(
        setting(&db, LOOPBACK_PSK_SETTING).as_deref(),
        Some("not-a-sealed-blob")
    );
}

#[test]
fn create_sealed_setting_refuses_inside_a_caller_transaction() {
    // The mint serialises on BEGIN IMMEDIATE. A caller already inside
    // a transaction cannot take that lock, and minting inside the
    // caller's transaction instead would present an identity the
    // caller can still roll back -- presented but unpersisted, the
    // failure every other arm here refuses. The documented contract
    // is refusal without minting, and the caller's transaction must
    // survive untouched so its own work can still commit.
    let db = kasirmu_core::migrations::fresh_db();
    db.execute_batch("BEGIN").unwrap();
    kasirmu_core::Settings::set(&db, "caller.work", "kept").unwrap();
    assert!(
        create_sealed_setting(
            &db,
            LOOPBACK_PSK_SETTING,
            decode_loopback_passphrase,
            || panic!("refusing under a caller transaction must not mint"),
        )
        .is_none(),
        "a sealed identity must not mint inside a caller transaction"
    );
    db.execute_batch("COMMIT").unwrap();
    assert_eq!(
        setting(&db, "caller.work").as_deref(),
        Some("kept"),
        "the refusal must not roll back the caller's own work"
    );
    assert_eq!(setting(&db, LOOPBACK_PSK_SETTING), None);
    // The refusal leaks no lock or transaction state: the next
    // first-use call mints and persists normally.
    let identity = load_or_create_loopback_psk_v2(&db).expect("mint after refusal");
    assert!(setting(&db, LOOPBACK_PSK_SETTING).is_some());
    assert_eq!(
        load_or_create_loopback_psk_v2(&db)
            .expect("reload after refusal")
            .salt_hex(),
        identity.salt_hex()
    );
}

#[test]
fn announced_lease_ttl_matches_the_granted_lease() {
    // The announcement is what the UI counts the conflict warning
    // from, so it must carry the ttl the tracker actually granted,
    // not the wire value: a zero ttl states no duration and the
    // tracker defaults it, and an over-long ttl clamps to the
    // remote ceiling. Announcing the raw wire value disagreed with
    // the installed lease in both directions -- zero announced a
    // lease already lapsed while the replica still refused rivals,
    // and a huge ttl announced a phantom holder long after the
    // replica lease lapses. The mobile live arm already announces
    // the granted ttl; the desktop uplink arm must match it.
    let now_ms = 1_800_000_000_000;
    for (wire_ttl_ms, granted_ttl_ms) in [(0, 300_000), (u64::MAX, 600_000)] {
        let tracker = lease_tracker();
        let mut event = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.lease_ttl_ms = wire_ttl_ms;
        }
        let announced = apply_uplink_table_lease(&tracker, &event, now_ms);
        let Some(TableLeaseAnnouncement::Acquired(lock)) = announced else {
            panic!("a normalised ttl must not refuse the lease");
        };
        assert_eq!(
            lock.lease_ttl_ms, granted_ttl_ms,
            "announced ttl must be the granted ttl for wire ttl {wire_ttl_ms}"
        );
        let held = tracker.read().unwrap().active_leases(now_ms);
        assert_eq!(held.len(), 1);
        assert_eq!(held[0].lease_ttl_ms, granted_ttl_ms);
        assert_eq!(held[0].expires_at_epoch_ms, now_ms + granted_ttl_ms);
    }
}

/// Recording `EventSink`: the seam the uplink announcements now
/// ride instead of a raw `AppHandle` (R10 #3).
#[derive(Default)]
struct RecordingSink {
    events: std::sync::Mutex<Vec<(&'static str, serde_json::Value)>>,
}

impl EventSink for RecordingSink {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.events
            .lock()
            .expect("recording sink lock")
            .push((event, payload));
    }
}

#[test]
fn future_dated_acquire_stamp_is_refused_whole_and_wedges_nothing() {
    // Sibling of the garbled-acquire gate: a parseable but far-future
    // `acquired_at` installed a live lease whose epoch every later
    // same-terminal frame loses against -- the holder's real-stamped
    // renewal reads as a stale prior-epoch replay and its release
    // predates the lease, so both are refused and the table stays
    // wedged to TTL expiry while the announcement, the peer
    // re-broadcast, and the discovery payload all carry the future
    // stamp. A peer can mint this naming any terminal (the uplink
    // identity is self-asserted), and a holder whose clock steps
    // back after claiming hits the same wedge honestly. No producer
    // stamps more than the table-status family's five-minute skew
    // tolerance ahead of a receiver with a sane clock, so refuse
    // the frame whole, like the garbled stamp: nothing installs,
    // nothing is announced or re-broadcast, and the named holder's
    // real claim and release still land. A stamp inside the skew
    // tolerance still acquires.
    let now_ms = 1_800_000_000_000;
    let stamp_at = |offset_ms: i64| {
        foundation::timestamp::render_stamp(
            chrono::DateTime::from_timestamp_millis(now_ms as i64 + offset_ms)
                .expect("test instant"),
        )
    };
    for stamp in [stamp_at(3_600_000), "1999-12-31T23:59:59Z".to_string()] {
        let tracker = lease_tracker();
        let mut event = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut event {
            lock.acquired_at = stamp.clone();
        }
        assert_eq!(
            apply_uplink_table_lease(&tracker, &event, now_ms),
            None,
            "an acquire stamped {stamp:?} must not be announced"
        );
        assert!(
            tracker.read().unwrap().active_leases(now_ms).is_empty(),
            "an acquire stamped {stamp:?} must install nothing"
        );
        // The named holder is not wedged: its real-stamped claim
        // lands and its release clears it.
        let mut claim = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut claim {
            lock.acquired_at = stamp_at(0);
        }
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &claim, now_ms),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
        let mut release = table_release_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut release {
            rel.released_at = stamp_at(60_000);
        }
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &release, now_ms + 60_000),
            Some(TableLeaseAnnouncement::Released(_))
        ));
    }

    // Inside the skew tolerance the claim still acquires, and a
    // future-dated renewal from the holder leaves the live lease
    // epoch and cart untouched.
    let tracker = lease_tracker();
    let mut claim = cart_claim_event("table-lease-1", "cart-9", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut claim {
        lock.acquired_at = stamp_at(240_000);
    }
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &claim, now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut renewal = cart_claim_event("table-lease-1", "cart-replayed", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut renewal {
        lock.acquired_at = stamp_at(3_600_000);
    }
    assert_eq!(
        apply_uplink_table_lease(&tracker, &renewal, now_ms + 1_000),
        None,
        "a future-dated holder renewal must not be announced"
    );
    let leases = tracker.read().unwrap().active_leases(now_ms + 1_000);
    assert_eq!(leases.len(), 1);
    assert_eq!(leases[0].acquired_at, stamp_at(240_000));
    assert_eq!(leases[0].held_cart_id.as_deref(), Some("cart-9"));
}

#[test]
fn future_dated_release_stamp_is_refused_whole_and_clears_nothing() {
    // Twin of the future-acquire gate: the tracker judges a release
    // stamp only against the live lease epoch (a stamp predating it
    // is a stale prior-epoch replay), so a far-future `released_at`
    // always passes that ordering proof, clears the holder lease,
    // and is announced and re-broadcast carrying the unbelievable
    // stamp -- the frame proves nothing about which epoch it
    // belongs to, exactly like the garbled stamp. No producer
    // stamps more than the table-status family's five-minute skew
    // tolerance ahead of a receiver with a sane clock (a holder
    // whose clock ran that far ahead had its acquire refused
    // whole), so refuse the frame whole: nothing clears, nothing
    // is announced, and the holder real-stamped release still
    // lands. A release inside the skew tolerance still clears,
    // table-keyed and cart-keyed alike.
    let now_ms = 1_800_000_000_000;
    let stamp_at = |offset_ms: i64| {
        foundation::timestamp::render_stamp(
            chrono::DateTime::from_timestamp_millis(now_ms as i64 + offset_ms)
                .expect("test instant"),
        )
    };
    for stamp in [stamp_at(3_600_000), "1999-12-31T23:59:59Z".to_string()] {
        let tracker = lease_tracker();
        let mut claim = table_lock_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut claim {
            lock.acquired_at = stamp_at(0);
        }
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &claim, now_ms),
            Some(TableLeaseAnnouncement::Acquired(_))
        ));
        let mut release = table_release_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut release {
            rel.released_at = stamp.clone();
        }
        assert_eq!(
            apply_uplink_table_lease(&tracker, &release, now_ms + 1_000),
            None,
            "a release stamped {stamp:?} must not be announced"
        );
        assert_eq!(
            tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
            1,
            "a release stamped {stamp:?} must clear nothing"
        );
        // The holder is not wedged: its real-stamped release clears.
        let mut release = table_release_event("terminal-a");
        if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut release {
            rel.released_at = stamp_at(60_000);
        }
        assert!(matches!(
            apply_uplink_table_lease(&tracker, &release, now_ms + 60_000),
            Some(TableLeaseAnnouncement::Released(_))
        ));
    }

    // Cart-keyed: a future-dated release clears nothing either, and
    // one inside the skew tolerance still resolves and clears.
    let tracker = lease_tracker();
    let mut claim = cart_claim_event("table-lease-1", "cart-9", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockAcquired(lock) = &mut claim {
        lock.acquired_at = stamp_at(0);
    }
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &claim, now_ms),
        Some(TableLeaseAnnouncement::Acquired(_))
    ));
    let mut release = cart_release_event("cart-9", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut release {
        rel.released_at = stamp_at(3_600_000);
    }
    assert_eq!(
        apply_uplink_table_lease(&tracker, &release, now_ms + 1_000),
        None,
        "a cart-keyed future-dated release must not be announced"
    );
    assert_eq!(
        tracker.read().unwrap().active_leases(now_ms + 1_000).len(),
        1
    );
    let mut release = cart_release_event("cart-9", "terminal-a");
    if let crate::lan_server::TableSyncEvent::LockReleased(rel) = &mut release {
        rel.released_at = stamp_at(240_000);
    }
    assert!(matches!(
        apply_uplink_table_lease(&tracker, &release, now_ms + 1_000),
        Some(TableLeaseAnnouncement::Released(_))
    ));
}

#[test]
fn future_dated_claim_stamp_is_not_announced() {
    // A claim is a request, not a state change, so plausibility is
    // the whole gate -- and a far-future (or pre-floor)
    // `requested_at` is not plausible: no producer stamps more than
    // the table-status family's five-minute skew tolerance ahead
    // of a receiver with a sane clock. Announcing and
    // re-broadcasting it propagates a handover request dated
    // tomorrow mesh-wide, the same unbelievable-stamp shape the
    // acquire and release gates refuse whole. A claim inside the
    // skew tolerance still announces.
    let now_ms: u64 = 1_800_000_000_000;
    let stamp_at = |offset_ms: i64| {
        foundation::timestamp::render_stamp(
            chrono::DateTime::from_timestamp_millis(now_ms as i64 + offset_ms)
                .expect("test instant"),
        )
    };
    for stamp in [stamp_at(3_600_000), "1999-12-31T23:59:59Z".to_string()] {
        let event = table_claim_event("table-lease-1", "terminal-b", &stamp);
        let crate::lan_server::TableSyncEvent::ClaimRequested(claim) = &event else {
            unreachable!("table_claim_event builds a ClaimRequested event")
        };
        assert!(
            !table_claim_should_announce(claim, now_ms),
            "a claim stamped {stamp:?} must not announce"
        );
    }
    for stamp in [stamp_at(0), stamp_at(240_000)] {
        let event = table_claim_event("table-lease-1", "terminal-b", &stamp);
        let crate::lan_server::TableSyncEvent::ClaimRequested(claim) = &event else {
            unreachable!("table_claim_event builds a ClaimRequested event")
        };
        assert!(
            table_claim_should_announce(claim, now_ms),
            "a claim stamped {stamp:?} inside the skew tolerance announces"
        );
    }
}

#[test]
fn uplink_announcements_ride_the_event_sink_seam() {
    let sink = Arc::new(RecordingSink::default());
    let emitter: Option<Arc<dyn EventSink>> = Some(sink.clone());

    emit_via(emitter.as_ref(), "tabs:changed", serde_json::Value::Null);
    emit_serialized_via(
        emitter.as_ref(),
        "tables:lock-acquired",
        &serde_json::json!({ "table_id": "tbl-7" }),
    );

    let events = sink.events.lock().expect("recording sink lock");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0], ("tabs:changed", serde_json::Value::Null));
    assert_eq!(events[1].0, "tables:lock-acquired");
    assert_eq!(events[1].1["table_id"], "tbl-7");
}

#[test]
fn uplink_announcements_without_a_sink_are_a_silent_no_op() {
    // The headless/mock shape: `AppState` holds no handle, so the
    // `BridgeCtx` emitter is `None`. Dispatch must not fail or
    // panic for want of a UI to announce to.
    emit_via(None, "tabs:changed", serde_json::Value::Null);
    emit_serialized_via(None, "tables:lock-acquired", &"tbl-7");
}

#[test]
fn an_unserializable_uplink_payload_announces_nothing() {
    // A payload that cannot serialise must not reach the UI as a
    // placeholder: a `null` lock/claim names no table and no
    // holder, so announcing it would force a reload on a lie.
    let sink = Arc::new(RecordingSink::default());
    let emitter: Option<Arc<dyn EventSink>> = Some(sink.clone());
    let unserializable: std::collections::HashMap<(i32, i32), i32> =
        [((1, 2), 3)].into_iter().collect();

    emit_serialized_via(emitter.as_ref(), "tables:lock-acquired", &unserializable);

    assert!(
        sink.events.lock().expect("recording sink lock").is_empty(),
        "nothing may be announced for an unserializable payload"
    );
}
