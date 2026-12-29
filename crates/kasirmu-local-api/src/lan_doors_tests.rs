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
    persist_lan_settings(&conn, true, Some(" 192.168.1.50 "), 3200).unwrap();
    let read = crate::lan::read_lan_settings(&conn).unwrap();
    assert!(read.enabled);
    assert_eq!(read.bind.as_deref(), Some("192.168.1.50"));
    assert_eq!(read.port, 3200);

    persist_lan_settings(&conn, false, None, 3100).unwrap();
    let read = crate::lan::read_lan_settings(&conn).unwrap();
    assert!(!read.enabled);
    assert_eq!(read.bind, None);
    assert_eq!(read.port, 3100);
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
