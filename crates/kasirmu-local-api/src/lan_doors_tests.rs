//! ADR-88 Slice 6 door-service tests: tier mapping fail-closed,
//! boot decision matrix, status assembly without identity
//! generation, atomic settings persistence.

use super::*;
use kasirmu_core::availability::UsageCounts;
use kasirmu_core::subscription::SubscriptionLifecycleState;

fn ent(tier: SubscriptionTier, state: SubscriptionLifecycleState, loaded: bool) -> Entitlements {
    Entitlements {
        tier,
        state,
        loaded,
        addons: Vec::new(),
        is_trial: false,
        trial_ends_at: None,
        usage: UsageCounts::default(),
    }
}

fn migrated_conn() -> Connection {
    let mut conn = Connection::open_in_memory().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn
}

#[allow(deprecated)]
#[test]
fn tier_access_maps_d10_split() {
    use SubscriptionLifecycleState::Active;
    assert_eq!(
        lan_tier_access(&ent(SubscriptionTier::Free, Active, true)),
        LanTierAccess::NoAccess
    );
    assert_eq!(
        lan_tier_access(&ent(SubscriptionTier::OneTime, Active, true)),
        LanTierAccess::NoAccess,
        "legacy perpetual is free-equivalent for LAN"
    );
    assert_eq!(
        lan_tier_access(&ent(SubscriptionTier::Plus, Active, true)),
        LanTierAccess::Read
    );
    for tier in [
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ] {
        assert_eq!(
            lan_tier_access(&ent(tier.clone(), Active, true)),
            LanTierAccess::ReadWrite,
            "{tier:?}"
        );
    }
    // Grace keeps entitlements flowing (grants_entitlements).
    assert_eq!(
        lan_tier_access(&ent(
            SubscriptionTier::Pro,
            SubscriptionLifecycleState::Grace,
            true
        )),
        LanTierAccess::ReadWrite
    );
}

#[test]
fn tier_access_fails_closed_on_unreadable_or_lapsed() {
    for e in [
        ent(
            SubscriptionTier::Premium,
            SubscriptionLifecycleState::Active,
            false,
        ),
        ent(
            SubscriptionTier::Premium,
            SubscriptionLifecycleState::Expired,
            true,
        ),
        ent(
            SubscriptionTier::Pro,
            SubscriptionLifecycleState::Canceled,
            true,
        ),
        ent(
            SubscriptionTier::Enterprise,
            SubscriptionLifecycleState::Revoked,
            true,
        ),
        ent(
            SubscriptionTier::Plus,
            SubscriptionLifecycleState::Paused,
            true,
        ),
        Entitlements::fail_closed(UsageCounts::default()),
    ] {
        assert_eq!(lan_tier_access(&e), LanTierAccess::NoAccess, "{e:?}");
    }
    assert!(
        tier_refusal(LanTierAccess::NoAccess)
            .unwrap()
            .contains("paid plan")
    );
    assert!(tier_refusal(LanTierAccess::Read).unwrap().contains("Pro"));
    assert_eq!(tier_refusal(LanTierAccess::ReadWrite), None);
}

fn settings(enabled: bool, bind: Option<&str>, port: u16) -> LanSettings {
    LanSettings {
        enabled,
        discovery_enabled: false,
        bind: bind.map(str::to_string),
        port,
    }
}

#[test]
fn boot_decision_matrix() {
    // Disabled: skip regardless of tier/running/bind validity —
    // LAN intent is independent of loopback (D2).
    assert_eq!(
        boot_decision(
            &settings(false, Some("8.8.8.8"), 3100),
            LanTierAccess::NoAccess,
            false,
            3099
        ),
        LanBootDecision::SkipDisabled
    );
    // Already running wins over every refusal.
    assert_eq!(
        boot_decision(
            &settings(true, Some("192.168.1.50"), 3100),
            LanTierAccess::Read,
            true,
            3099
        ),
        LanBootDecision::SkipRunning
    );
    // Free cannot boot LAN even with a perfect config.
    match boot_decision(
        &settings(true, Some("192.168.1.50"), 3100),
        LanTierAccess::NoAccess,
        false,
        3099,
    ) {
        LanBootDecision::RefuseTier(msg) => assert!(msg.contains("paid plan"), "{msg}"),
        other => panic!("expected RefuseTier, got {other:?}"),
    }
    // Plus boots (read), Pro boots (read/write).
    for access in [LanTierAccess::Read, LanTierAccess::ReadWrite] {
        match boot_decision(
            &settings(true, Some("192.168.1.50"), 3100),
            access,
            false,
            3099,
        ) {
            LanBootDecision::Start(config) => {
                assert_eq!(config.bind.to_string(), "192.168.1.50");
                assert_eq!(config.port, 3100);
            }
            other => panic!("expected Start for {access:?}, got {other:?}"),
        }
    }
    // Enabled without bind / with garbage / colliding port: refuse
    // config, naming the remedy, bind nothing.
    for (bind, port) in [
        (None, 3100),
        (Some("8.8.8.8"), 3100),
        (Some("kasirmu.local"), 3100),
        (Some("192.168.1.50"), 3099),
        (Some("192.168.1.50"), 9180),
    ] {
        match boot_decision(
            &settings(true, bind, port),
            LanTierAccess::ReadWrite,
            false,
            3099,
        ) {
            LanBootDecision::RefuseConfig(msg) => assert!(!msg.is_empty()),
            other => panic!("bind={bind:?} port={port}: expected RefuseConfig, got {other:?}"),
        }
    }
}

#[test]
fn status_never_generates_identity() {
    let conn = migrated_conn();
    let status = build_status(
        &conn,
        &settings(false, None, 3100),
        None,
        "store-a",
        None,
        Utc::now(),
    );
    assert!(!status.enabled && !status.running);
    assert!(!status.discovery_enabled && !status.discovery_running);
    assert_eq!(status.discovery_error, None);
    assert_eq!(status.fingerprint, None);
    assert_eq!(status.fingerprint_sha256, None);
    assert_eq!(status.cert_expires_at, None);
    assert_eq!(status.cert_expiry_state, "none");
    assert_eq!(status.identity_error, None);
    assert_eq!(status.store_id, "store-a");
    // The read left storage untouched: still no identity rows.
    assert!(
        tls_identity::peek_identity(&conn).unwrap().is_none(),
        "status read must not mint an identity"
    );
}

#[test]
fn status_reports_identity_and_running_facts() {
    let conn = migrated_conn();
    let bind: std::net::IpAddr = "192.168.1.50".parse().unwrap();
    let identity = tls_identity::load_or_create_identity(&conn, bind).unwrap();
    let running = LanRunningFacts {
        base_url: "https://192.168.1.50:3100/api/v1".into(),
        store_id: "store-live".into(),
        discovery_running: true,
        discovery_error: None,
    };
    let status = build_status(
        &conn,
        &settings(true, Some("192.168.1.50"), 3100),
        Some(&running),
        "store-persisted",
        Some("earlier failure".into()),
        Utc::now(),
    );
    assert!(status.enabled && status.running);
    // Discovery intent off in the fixture settings, advertiser
    // facts carried from the running handle.
    assert!(!status.discovery_enabled);
    assert!(status.discovery_running);
    assert_eq!(status.discovery_error, None);
    assert_eq!(
        status.fingerprint.as_deref(),
        Some(identity.fingerprint_display().as_str())
    );
    assert_eq!(
        status.fingerprint_sha256.as_deref(),
        Some(identity.fingerprint_sha256().as_str())
    );
    assert_eq!(status.cert_expiry_state, "ok");
    assert!(status.cert_expires_at.is_some());
    // Running store wins over the persisted selection.
    assert_eq!(status.store_id, "store-live");
    assert_eq!(status.base_url.as_deref(), Some(running.base_url.as_str()));
    assert_eq!(status.last_error.as_deref(), Some("earlier failure"));
}

#[test]
fn status_surfaces_corrupt_identity_without_failing() {
    let conn = migrated_conn();
    kasirmu_core::Settings::set(&conn, tls_identity::SETTINGS_LAN_TLS_CERT, "not a pem").unwrap();
    let status = build_status(
        &conn,
        &settings(true, Some("192.168.1.50"), 3100),
        None,
        "store-a",
        None,
        Utc::now(),
    );
    assert_eq!(status.fingerprint, None);
    let err = status.identity_error.expect("corrupt identity named");
    assert!(err.contains("rotate"), "remedy named: {err}");
}

#[test]
fn persist_lan_settings_roundtrips_atomically() {
    let conn = migrated_conn();
    persist_lan_settings(&conn, true, Some(" 192.168.1.50 "), 3200, true).unwrap();
    let read = crate::lan::read_lan_settings(&conn).unwrap();
    assert!(read.enabled);
    assert!(read.discovery_enabled);
    assert_eq!(read.bind.as_deref(), Some("192.168.1.50"));
    assert_eq!(read.port, 3200);

    persist_lan_settings(&conn, false, None, 3100, false).unwrap();
    let read = crate::lan::read_lan_settings(&conn).unwrap();
    assert!(!read.enabled);
    assert!(!read.discovery_enabled);
    assert_eq!(read.bind, None);
    assert_eq!(read.port, 3100);
}

#[test]
fn status_discovery_matrix() {
    let conn = migrated_conn();
    // Discovery on, LAN off: intent only — not running, no error
    // (toggle independence, ADR-88 D8).
    let mut intent = settings(false, None, 3100);
    intent.discovery_enabled = true;
    let status = build_status(&conn, &intent, None, "store-a", None, Utc::now());
    assert!(status.discovery_enabled);
    assert!(!status.discovery_running);
    assert_eq!(status.discovery_error, None);

    // Listener running, advertiser refused: error surfaced,
    // listener facts untouched (non-fatal discovery fault).
    let running = LanRunningFacts {
        base_url: "https://192.168.1.50:3100/api/v1".into(),
        store_id: "store-a".into(),
        discovery_running: false,
        discovery_error: Some("mDNS daemon refused".into()),
    };
    let mut on = settings(true, Some("192.168.1.50"), 3100);
    on.discovery_enabled = true;
    let status = build_status(&conn, &on, Some(&running), "store-a", None, Utc::now());
    assert!(status.running && status.discovery_enabled);
    assert!(!status.discovery_running);
    assert_eq!(
        status.discovery_error.as_deref(),
        Some("mDNS daemon refused")
    );
}

#[test]
fn db_tier_provider_fails_closed_without_subscription() {
    // A migrated-but-unprovisioned global DB file: no verified
    // row, so the provider must answer NoAccess (never a grant).
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-lan-tier-provider");
    let path = scratch.path().join("global.db");
    {
        let mut conn = Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let provider = DbLanTierProvider::open(&path).unwrap();
    assert_eq!(provider.lan_tier_access(), LanTierAccess::NoAccess);
    let (tier, access) = {
        let conn = Connection::open(&path).unwrap();
        current_tier(&conn)
    };
    assert_eq!(tier, "free");
    assert_eq!(access, LanTierAccess::NoAccess);
}

// ── Coverage slice C: refusal arms ──────────────────────────────────

/// The export DTO carries exactly the public pairing material:
/// anchor PEM, both fingerprint forms, and the expiry — no key.
#[test]
fn cert_dto_from_identity_carries_public_material_only() {
    let conn = migrated_conn();
    let bind: std::net::IpAddr = "192.168.1.50".parse().unwrap();
    let identity = tls_identity::load_or_create_identity(&conn, bind).unwrap();

    let dto = LanCertDto::from(&identity);
    assert_eq!(dto.cert_pem, identity.cert_pem());
    assert!(!dto.cert_pem.contains("PRIVATE KEY"));
    assert_eq!(dto.fingerprint, identity.fingerprint_display());
    assert_eq!(dto.fingerprint_sha256, identity.fingerprint_sha256());
    assert_eq!(dto.cert_expires_at, identity.not_after().to_rfc3339());
}

/// Status expiry projection at the D3 thresholds: the panel must
/// warn at 90 and 30 days and name an expired certificate, driven
/// by the `now` the caller supplies.
#[test]
fn status_expiry_states_track_warning_thresholds() {
    let conn = migrated_conn();
    let bind: std::net::IpAddr = "192.168.1.50".parse().unwrap();
    tls_identity::load_or_create_identity(&conn, bind).unwrap();
    let not_after = tls_identity::peek_identity(&conn)
        .unwrap()
        .expect("identity stored")
        .not_after();

    for (days_before, state) in [
        (100, "ok"),
        (90, "warning90"),
        (31, "warning90"),
        (30, "warning30"),
        (1, "warning30"),
        (-1, "expired"),
    ] {
        let status = build_status(
            &conn,
            &settings(true, Some("192.168.1.50"), 3100),
            None,
            "store-a",
            None,
            not_after - chrono::Duration::days(days_before),
        );
        assert_eq!(
            status.cert_expiry_state, state,
            "{days_before} days before expiry"
        );
        assert!(status.fingerprint.is_some(), "identity still shown");
        assert_eq!(status.identity_error, None);
    }
}

/// Rotate rollback plumbing: a snapshot restores the exact rows
/// (the fingerprint paired clients pin), and restoring an empty
/// snapshot removes rows rather than leaving half an identity.
#[test]
fn snapshot_restore_identity_rows_roundtrip_and_removal() {
    let conn = migrated_conn();
    let bind: std::net::IpAddr = "192.168.1.50".parse().unwrap();

    // Empty snapshot of a fresh install.
    let empty = snapshot_identity_rows(&conn).unwrap();
    assert_eq!(
        empty,
        IdentityRows {
            cert: None,
            key: None
        }
    );

    let created = tls_identity::load_or_create_identity(&conn, bind).unwrap();
    let snapshot = snapshot_identity_rows(&conn).unwrap();
    assert!(snapshot.cert.is_some() && snapshot.key.is_some());

    // Rotation moves the fingerprint; restore brings the pinned
    // identity back verbatim.
    let rotated = tls_identity::rotate_identity(&conn, bind).unwrap();
    assert_ne!(rotated.fingerprint_sha256(), created.fingerprint_sha256());
    restore_identity_rows(&conn, &snapshot).unwrap();
    let restored = tls_identity::peek_identity(&conn)
        .unwrap()
        .expect("restored");
    assert_eq!(restored.fingerprint_sha256(), created.fingerprint_sha256());

    // Restoring the empty snapshot removes both rows.
    restore_identity_rows(&conn, &empty).unwrap();
    assert!(tls_identity::peek_identity(&conn).unwrap().is_none());
    assert_eq!(snapshot_identity_rows(&conn).unwrap(), empty);

    // A partial snapshot restores partial state exactly (the
    // corrupt half-identity the load path then refuses, not a
    // silently completed pair).
    let partial = IdentityRows {
        cert: Some("cert-only".to_string()),
        key: None,
    };
    restore_identity_rows(&conn, &partial).unwrap();
    assert_eq!(snapshot_identity_rows(&conn).unwrap(), partial);
}

/// Snapshot/restore/persist faults surface as errors and roll the
/// whole triple/pair back — never a partial write boot inherits.
#[test]
fn snapshot_restore_and_persist_surface_storage_faults() {
    // No settings table: snapshot names the read fault.
    let bare = Connection::open_in_memory().unwrap();
    let err = snapshot_identity_rows(&bare).unwrap_err();
    assert!(err.contains("reading"), "got: {err}");
    let err = persist_lan_settings(&bare, true, Some("192.168.1.50"), 3100, false).unwrap_err();
    assert!(err.contains("persisting"), "got: {err}");

    // A caller already inside a transaction cannot be handed the
    // atomic write.
    let conn = migrated_conn();
    conn.execute_batch("BEGIN").unwrap();
    let persist_err =
        persist_lan_settings(&conn, true, Some("192.168.1.50"), 3100, false).unwrap_err();
    let restore_err = restore_identity_rows(
        &conn,
        &IdentityRows {
            cert: None,
            key: None,
        },
    )
    .unwrap_err();
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(
        persist_err.contains("persisting LAN settings"),
        "{persist_err}"
    );
    assert!(
        restore_err.contains("restoring LAN identity"),
        "{restore_err}"
    );

    // Refuse the port write: the previous triple stays intact.
    persist_lan_settings(&conn, true, Some("192.168.1.50"), 3200, true).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refuse_lan_port_insert BEFORE INSERT ON settings \
         WHEN NEW.key = 'local_api.lan_port' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END; \
         CREATE TRIGGER refuse_lan_port_update BEFORE UPDATE ON settings \
         WHEN NEW.key = 'local_api.lan_port' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    let err = persist_lan_settings(&conn, false, Some("10.0.0.9"), 3300, false).unwrap_err();
    assert!(err.contains("local_api.lan_port"), "got: {err}");
    let read = crate::lan::read_lan_settings(&conn).unwrap();
    assert!(read.enabled, "failed save leaves the previous triple");
    assert_eq!(read.bind.as_deref(), Some("192.168.1.50"));
    assert_eq!(read.port, 3200);

    // Refuse the key-row restore: the cert row written earlier in
    // the same transaction rolls back with it.
    let conn = migrated_conn();
    kasirmu_core::Settings::set(&conn, tls_identity::SETTINGS_LAN_TLS_CERT, "old-cert").unwrap();
    kasirmu_core::Settings::set(&conn, tls_identity::SETTINGS_LAN_TLS_KEY, "old-key").unwrap();
    conn.execute_batch(
        "CREATE TRIGGER refuse_tls_key_insert BEFORE INSERT ON settings \
         WHEN NEW.key = 'local_api.lan_tls_key' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END; \
         CREATE TRIGGER refuse_tls_key_update BEFORE UPDATE ON settings \
         WHEN NEW.key = 'local_api.lan_tls_key' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    let err = restore_identity_rows(
        &conn,
        &IdentityRows {
            cert: Some("new-cert".to_string()),
            key: Some("new-key".to_string()),
        },
    )
    .unwrap_err();
    assert!(err.contains("local_api.lan_tls_key"), "got: {err}");
    let rows = snapshot_identity_rows(&conn).unwrap();
    assert_eq!(rows.cert.as_deref(), Some("old-cert"), "cert rolled back");
    assert_eq!(rows.key.as_deref(), Some("old-key"));
}

/// The per-request tier provider refuses to open an unopenable
/// global DB (naming the path), and a poisoned connection lock
/// answers `NoAccess` — fail closed, never a grant.
#[test]
fn db_tier_provider_open_refuses_and_poison_fails_closed() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-lan-tier-provider-faults");
    let missing = scratch.path().join("no-such-dir").join("global.db");
    let err = match DbLanTierProvider::open(&missing) {
        Ok(_) => panic!("a global DB in a missing directory must refuse"),
        Err(e) => e,
    };
    assert!(err.contains("global.db"), "path named: {err}");

    let err = match DbLanTierProvider::open(scratch.path()) {
        Ok(_) => panic!("a directory is not a global DB file"),
        Err(e) => e,
    };
    assert!(!err.is_empty());

    // Poison the lock from another thread: the provider must keep
    // answering, with NoAccess.
    let path = scratch.path().join("global.db");
    {
        let mut conn = Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let provider = std::sync::Arc::new(DbLanTierProvider::open(&path).unwrap());
    let poisoner = {
        let provider = provider.clone();
        std::thread::spawn(move || {
            let _guard = provider.conn.lock().unwrap();
            panic!("poison the tier provider lock");
        })
    };
    assert!(poisoner.join().is_err(), "poisoning thread panicked");
    assert_eq!(provider.lan_tier_access(), LanTierAccess::NoAccess);
}

/// An unreadable entitlement store resolves to the free tier with
/// no LAN access, and disabled intent wins over a running listener
/// in the boot decision (intent is checked first).
#[test]
fn current_tier_fails_closed_and_disabled_intent_wins_at_boot() {
    let bare = Connection::open_in_memory().unwrap();
    let (_tier, access) = current_tier(&bare);
    assert_eq!(access, LanTierAccess::NoAccess);

    assert_eq!(
        boot_decision(
            &settings(false, Some("192.168.1.50"), 3100),
            LanTierAccess::ReadWrite,
            true,
            3099
        ),
        LanBootDecision::SkipDisabled,
        "disabled intent is decided before the running check"
    );
}

#[test]
fn identity_rows_debug_redacts_sealed_key_and_cert() {
    let rows = IdentityRows {
        cert: Some("CERT-PEM-BODY".to_string()),
        key: Some("SEALED-KEY-BODY".to_string()),
    };
    let debug = format!("{rows:?}");
    assert!(
        !debug.contains("SEALED-KEY-BODY"),
        "IdentityRows Debug leaked the sealed key row: {debug}"
    );
    assert!(
        !debug.contains("CERT-PEM-BODY"),
        "IdentityRows Debug leaked the cert row: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
}
