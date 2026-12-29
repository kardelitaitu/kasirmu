use super::*;
use base64::Engine;
use kasirmu_license::CrlEntry;
use rsa::PublicKey;
use rsa::pkcs1v15::VerifyingKey;
use rsa::signature::Verifier;
use sha2::Sha256;

use crate::error::CoreError;
use rsa::PrivateKey;
use rsa::pkcs8::{DecodePublicKey, EncodePublicKey};
use rsa::signature::SignatureEncoding;

/// Generate a test RSA key pair and return (private, public_pem).
fn generate_test_keypair() -> (PrivateKey, String) {
    let mut rng = rand::rng();
    let private_key = PrivateKey::new(&mut rng, 2048).expect("failed to generate test RSA key");
    let public_pem = private_key
        .to_public_key()
        .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
        .expect("failed to export public key PEM");
    (private_key, public_pem)
}

/// Sign a payload using a test RSA key (matching the license server Go code).
fn sign_test_payload(key: &PrivateKey, payload: &str) -> String {
    use rsa::pkcs1v15::SigningKey;
    use rsa::signature::Signer;

    let signing_key = SigningKey::<Sha256>::new(key.clone());
    let sig = signing_key.sign(payload.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sig.to_bytes())
}

#[test]
fn store_subscription_inserts_row() {
    use crate::migrations;

    let conn = migrations::fresh_db();

    let payload = r#"{
        "tenant_id": "test-tenant",
        "tier_key": "pro",
        "status": "active",
        "max_stores": 2,
        "max_pos_instances": 3,
        "allowed_types": ["restaurant-pos", "store-pos"],
        "starts_at": "2026-01-01T00:00:00Z",
        "expires_at": "2027-01-01T00:00:00Z",
        "grace_until": "2027-01-15T00:00:00Z",
        "issued_at": "2026-01-01T00:00:00Z"
    }"#;

    // ADR-81: a row's entitlement is only readable through a key that can
    // verify its payload, so this signs with a throwaway keypair and loads
    // with its public half (the production key is not in the repo).
    let (signing_key, public_pem) = generate_test_keypair();
    let signature = sign_test_payload(&signing_key, payload);

    let result = store_subscription(&conn, "test-tenant", payload, &signature);
    assert!(result.is_ok(), "store_subscription failed: {result:?}");

    // Verify the row was inserted
    let stored = TenantSubscription::load_with_public_key(&conn, "test-tenant", Some(&public_pem))
        .expect("load")
        .expect("should exist");
    assert_eq!(stored.tenant_id, "test-tenant");
    assert_eq!(stored.tier, crate::subscription::SubscriptionTier::Pro);
    assert_eq!(stored.max_locations, 2);
    assert_eq!(stored.max_pos_instances, 3);
    assert_eq!(stored.signature, signature);
    assert_eq!(stored.signed_payload, payload);
    assert_eq!(
        stored.api_key, "",
        "the cleartext copy is closed: the column holds only its empty default"
    );
}

/// Phase C round-trip: a trial payload stored through the production path
/// and re-loaded from the row still reports both trial fields. This is the
/// proof that the wire change needs no migration — the fields ride inside
/// the `signed_payload` column the table already has, so nothing new is
/// persisted and a tampered row cannot invent a trial without breaking the
/// signature that covers the payload.
#[test]
fn store_subscription_round_trips_trial_fields() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    let payload = r#"{
        "tenant_id": "trial-tenant",
        "tier_key": "pro",
        "status": "active",
        "max_locations": 2,
        "max_pos_instances": 3,
        "allowed_types": ["restaurant-pos", "store-pos"],
        "starts_at": "2026-09-08T00:00:00Z",
        "expires_at": "2026-09-22T00:00:00Z",
        "grace_until": "2026-10-06T00:00:00Z",
        "issued_at": "2026-09-08T00:00:00Z",
        "is_trial": true,
        "trial_ends_at": "2026-09-22T00:00:00Z"
    }"#;

    store_subscription(&conn, "trial-tenant", payload, "BOOTSTRAP_FREE")
        .expect("store_subscription should succeed");

    let stored = TenantSubscription::load(&conn, "trial-tenant")
        .expect("load")
        .expect("row should exist");
    assert!(stored.is_trial(), "trial flag must survive the round trip");
    assert_eq!(
        stored.trial_ends_at().as_deref(),
        Some("2026-09-22T00:00:00Z"),
        "trial end must survive the round trip"
    );
    // And the quota answer is untouched by any of it.
    assert_eq!(stored.tier, crate::subscription::SubscriptionTier::Pro);
}

/// The mirror case: a pre-Phase-C payload (no trial fields at all) loads
/// through the same path and reads as not-a-trial rather than erroring.
#[test]
fn store_subscription_trial_fields_absent_reads_as_paid() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    let payload = r#"{
        "tenant_id": "paid-tenant",
        "tier_key": "pro",
        "status": "active",
        "max_locations": 2,
        "max_pos_instances": 3,
        "allowed_types": ["store-pos"],
        "starts_at": "2026-09-08T00:00:00Z",
        "expires_at": "2027-09-08T00:00:00Z",
        "grace_until": "2027-09-22T00:00:00Z",
        "issued_at": "2026-09-08T00:00:00Z"
    }"#;

    store_subscription(&conn, "paid-tenant", payload, "BOOTSTRAP_FREE")
        .expect("store_subscription should succeed");

    let stored = TenantSubscription::load(&conn, "paid-tenant")
        .expect("load")
        .expect("row should exist");
    assert!(!stored.is_trial());
    assert_eq!(stored.trial_ends_at(), None);
}

#[test]
#[allow(deprecated)] // OneTime kept for DB back-compat
fn store_subscription_handles_all_tier_keys() {
    use crate::migrations;
    use crate::subscription::SubscriptionTier;

    let conn = migrations::fresh_db();

    let tiers = vec![
        ("free", SubscriptionTier::Free, 1, 1),
        ("one_time", SubscriptionTier::OneTime, 1, 1),
        ("plus", SubscriptionTier::Plus, 1, 2),
        ("standard", SubscriptionTier::Plus, 1, 2), // legacy alias → Plus
        ("pro", SubscriptionTier::Pro, 0, 0),
        ("enterprise", SubscriptionTier::Enterprise, 0, 0),
    ];

    let (signing_key, public_pem) = generate_test_keypair();

    for (key, expected_tier, stores, pos) in tiers {
        let payload = format!(
            r#"{{
            "tenant_id": "tenant-{key}",
            "tier_key": "{key}",
            "status": "active",
            "max_stores": {stores},
            "max_pos_instances": {pos},
            "allowed_types": ["store-pos"],
            "starts_at": "2026-01-01T00:00:00Z",
            "expires_at": "2027-01-01T00:00:00Z",
            "grace_until": "2027-01-15T00:00:00Z",
            "issued_at": "2026-01-01T00:00:00Z"
        }}"#
        );

        let signature = sign_test_payload(&signing_key, &payload);
        let result = store_subscription(&conn, &format!("tenant-{key}"), &payload, &signature);
        assert!(
            result.is_ok(),
            "store_subscription for {key} failed: {result:?}"
        );

        let stored = TenantSubscription::load_with_public_key(
            &conn,
            &format!("tenant-{key}"),
            Some(&public_pem),
        )
        .unwrap()
        .unwrap();
        assert_eq!(stored.tier, expected_tier);
        assert_eq!(stored.max_locations, stores);
        assert_eq!(stored.max_pos_instances, pos);
    }
}

// We need to import TenantSubscription for the test above.
use crate::subscription::TenantSubscription;

#[test]
fn store_subscription_reads_renamed_wire_field() {
    // 1g: the license server now emits `max_locations` as the primary
    // wire name. A payload carrying ONLY the new name must parse and
    // land in the local max_locations column.
    use crate::migrations;

    let conn = migrations::fresh_db();

    let payload = r#"{
        "tenant_id": "test-tenant",
        "tier_key": "pro",
        "status": "active",
        "max_locations": 4,
        "max_pos_instances": 3,
        "allowed_types": ["restaurant-pos", "store-pos"],
        "starts_at": "2026-01-01T00:00:00Z",
        "expires_at": "2027-01-01T00:00:00Z",
        "grace_until": "2027-01-15T00:00:00Z",
        "issued_at": "2026-01-01T00:00:00Z"
    }"#;

    let (signing_key, public_pem) = generate_test_keypair();
    let signature = sign_test_payload(&signing_key, payload);
    store_subscription(&conn, "test-tenant", payload, &signature)
        .expect("store_subscription should accept the new wire name");

    let stored = TenantSubscription::load_with_public_key(&conn, "test-tenant", Some(&public_pem))
        .expect("load")
        .expect("should exist");
    assert_eq!(stored.max_locations, 4);
}

#[test]
fn store_subscription_dual_emitted_payload_prefers_consistent_value() {
    // 1g dual-emit: during the client rotation window the server sends
    // BOTH wire names with the same value. The payload must parse and
    // the quota must come through unchanged.
    use crate::migrations;

    let conn = migrations::fresh_db();

    let payload = r#"{
        "tenant_id": "test-tenant",
        "tier_key": "plus",
        "status": "active",
        "max_locations": 1,
        "max_stores": 1,
        "max_pos_instances": 2,
        "allowed_types": ["restaurant-pos", "store-pos"],
        "starts_at": "2026-01-01T00:00:00Z",
        "expires_at": "2027-01-01T00:00:00Z",
        "grace_until": "2027-01-15T00:00:00Z",
        "issued_at": "2026-01-01T00:00:00Z"
    }"#;

    store_subscription(&conn, "test-tenant", payload, "TESTSIG")
        .expect("store_subscription should accept the dual-emitted payload");

    let stored = TenantSubscription::load(&conn, "test-tenant")
        .expect("load")
        .expect("should exist");
    assert_eq!(stored.max_locations, 1);
    assert_eq!(stored.signed_payload, payload);
}

// ── trial_vertical serialization (C2.1) ────────────────────────

/// Build a minimal status response for the verdict tests.
fn status_response(
    status: &str,
    device_revoked: bool,
    expires_at: Option<&str>,
) -> LicenseStatusResponse {
    LicenseStatusResponse {
        tenant_id: "test-tenant".into(),
        status: status.into(),
        tier: "pro".into(),
        active: status.eq_ignore_ascii_case("active"),
        device_revoked,
        expires_at: expires_at.map(str::to_string),
        grace_until: None,
        max_locations: None,
        max_stores: None,
        hardware_verified: None,
        hardware_token: None,
    }
}

/// Seed the `default` subscription row the cache write targets.
fn seed_subscription_row(conn: &rusqlite::Connection, status: &str, expires_at: Option<&str>) {
    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription
         (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances,
          allowed_types_json, signature, signed_payload,
          updated_at)
         VALUES ('default', 'pro', ?1, ?2, 2, 1, '[]', 'SIG', '{}',
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![status, expires_at],
    )
    .expect("seed subscription row");
}

/// The function reports the TENANT verdict as its return value, which is what
/// the caller keys the live-session sweep on. A device-level revocation must
/// NOT be reported through this return value — the session gate reads that
/// from the cache instead (ADR #58 §2.4a.2), and conflating them would sweep
/// every session on a per-device verdict.
#[test]
fn verdict_return_is_the_tenant_status_not_the_device_flag() {
    use crate::migrations;
    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let device_only = apply_license_verdict_to_cache(
        &conn,
        &status_response("active", true, Some("2027-01-01T00:00:00Z")),
    );
    assert!(
        !device_only,
        "a device revocation is not a tenant revocation"
    );

    let tenant = apply_license_verdict_to_cache(&conn, &status_response("revoked", false, None));
    assert!(tenant, "the revoked tenant status must be reported");
}

/// The device verdict is cached under `device.revoked`, and the write is
/// unconditional — a later `false` must CLEAR an earlier `true`, or an
/// un-revoke could never take effect on a device that had been locked out.
#[test]
fn verdict_caches_and_clears_the_device_flag() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    apply_license_verdict_to_cache(&conn, &status_response("active", true, None));
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("true"),
        "a revoked device must be cached as true"
    );

    apply_license_verdict_to_cache(&conn, &status_response("active", false, None));
    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("false"),
        "an un-revoke must clear the cached verdict, not leave it stuck"
    );
}

#[test]
fn verdict_attestation_caches_hardware_token_and_verified_at() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let mut resp = status_response("active", false, None);
    resp.hardware_verified = Some(true);
    resp.hardware_token = Some("hwt_sig_12345".to_string());

    apply_license_verdict_to_cache(&conn, &resp);

    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("false")
    );
    assert_eq!(
        Settings::get(&conn, keys::HARDWARE_TOKEN)
            .unwrap()
            .as_deref(),
        Some("hwt_sig_12345")
    );
    assert!(
        Settings::get(&conn, keys::MACHINE_VERIFIED_AT)
            .unwrap()
            .is_some()
    );
}

#[test]
fn verdict_hardware_mismatch_locks_device() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let mut resp = status_response("active", false, None);
    resp.hardware_verified = Some(false); // hardware mismatch detected by server

    apply_license_verdict_to_cache(&conn, &resp);

    assert_eq!(
        Settings::get(&conn, keys::DEVICE_REVOKED)
            .unwrap()
            .as_deref(),
        Some("true"),
        "hardware mismatch must lock the device under device.revoked"
    );
}

#[test]
fn test_status_response_deserialization_hardware_fields() {
    let json_verified = r#"{
        "tenant_id": "t1",
        "status": "active",
        "tier": "pro",
        "active": true,
        "device_revoked": false,
        "hardware_verified": true,
        "hardware_token": "hwt_test_token"
    }"#;

    let parsed: LicenseStatusResponse = serde_json::from_str(json_verified).unwrap();
    assert_eq!(parsed.hardware_verified, Some(true));
    assert_eq!(parsed.hardware_token.as_deref(), Some("hwt_test_token"));

    let json_legacy = r#"{
        "tenant_id": "t1",
        "status": "active",
        "tier": "pro",
        "active": true,
        "device_revoked": false
    }"#;
    let parsed_legacy: LicenseStatusResponse = serde_json::from_str(json_legacy).unwrap();
    assert_eq!(parsed_legacy.hardware_verified, None);
    assert_eq!(parsed_legacy.hardware_token, None);
}

/// The subscription row's server-authoritative STATUS is refreshed, so the
/// next capability read reflects the new lifecycle without re-activation.
///
/// ADR-81 D4: the EXPIRY is not. The seeded row's payload cannot be verified
/// (`SIG` over `{}`), so there is no signed expiry to bind the server's value
/// to — and rewriting a signature-covered claim from an unsigned response is
/// the defect itself. But the refusal covers the EXPIRY ONLY: the status
/// verdict is the server's to write unsigned, and coupling the two meant a
/// `revoked` verdict carrying an unbound expiry (the status response always
/// carries one) never reached the cached row at all.
#[test]
fn verdict_refreshes_status_but_refuses_an_unsigned_expiry_rewrite() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    apply_license_verdict_to_cache(
        &conn,
        &status_response("canceled", false, Some("2026-06-01T00:00:00Z")),
    );

    let stored = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row must exist");
    assert_eq!(
        stored.expires_at.as_deref(),
        Some("2027-01-01T00:00:00Z"),
        "an unsigned expiry must never overwrite the stored one (ADR-81 D4)"
    );
    assert_eq!(
        stored.status, "canceled",
        "the tenant verdict must refresh the cached row even when its expiry is unbound"
    );

    // A status-only refresh still lands and still leaves the expiry alone.
    apply_license_verdict_to_cache(&conn, &status_response("active", false, None));
    let stored = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(stored.status, "active");
    assert_eq!(stored.expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
}

/// ADR-81 D4 guard: a write to a SIGNED claim without a new signature never
/// reaches the row — the offered expiry is ignored — while the lifecycle
/// status in the same refresh still lands.
#[test]
fn a_signed_claim_write_without_a_new_signature_is_ignored_not_written() {
    use crate::migrations;

    // No row at all: the refresh is a no-op and must not create one (an
    // unsigned expiry must not conjure a subscription row into being).
    let conn = migrations::fresh_db();

    refresh_subscription_status_from_server(
        &conn,
        "default",
        "active",
        Some("2030-01-01T00:00:00Z"),
    )
    .expect("an unbound expiry is ignored, not an error");
    assert!(
        TenantSubscription::load(&conn, "default")
            .unwrap()
            .is_none(),
        "a refresh must not create a subscription row"
    );

    // A row whose payload cannot be verified binds no expiry either: the
    // offered 2030 expiry is dropped, the stored one stands, and the
    // status verdict lands.
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));
    refresh_subscription_status_from_server(
        &conn,
        "default",
        "canceled",
        Some("2030-01-01T00:00:00Z"),
    )
    .expect("an unverifiable payload cannot authorise an expiry write, but the status lands");
    let stored = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(stored.status, "canceled");
    assert_eq!(
        stored.expires_at.as_deref(),
        Some("2027-01-01T00:00:00Z"),
        "the unsigned expiry must not reach the row"
    );
}

/// ADR-81: an old cache entry that carries a payload but NO signature cannot
/// be verified, so it is DISCARDED — the row degrades to Free — rather than
/// trusted. Backward compatibility means "ignored", not "believed".
#[test]
fn a_cached_payload_without_a_signature_is_discarded() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));
    // A payload that cannot parse AND cannot verify: the shape an old cache
    // entry takes once the signature column was never populated.
    conn.execute(
        "UPDATE tenant_subscription
         SET tier_key = 'premium',
             expires_at = '2030-01-01T00:00:00Z',
             max_locations = 99,
             signature = '',
             signed_payload = 'old-cache-entry'
         WHERE tenant_id = 'default'",
        [],
    )
    .expect("seed an unverifiable cache entry");

    let stored = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row must exist");
    assert_eq!(
        stored.tier,
        crate::subscription::SubscriptionTier::Free,
        "an unverifiable cache entry must never yield the tier it claims"
    );
    assert_eq!(stored.max_locations, 1, "the free quota, not the row's 99");
}

/// A missing row is a no-op, not an error, and still reports the verdict: this
/// is the no-license-activated path a free/local install takes.
#[test]
fn verdict_on_a_missing_row_still_reports_and_does_not_panic() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    let revoked = apply_license_verdict_to_cache(&conn, &status_response("revoked", false, None));
    assert!(
        revoked,
        "the verdict is the server's answer, independent of local rows"
    );
}

// ── bundle_id serialization (C3.2) ─────────────────────────────

#[test]
fn test_crl_caching_and_revocation_checks() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let crl = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![CrlEntry {
            key: "OZ-REVOKED-KEY-123".into(),
            key_hash: {
                use sha2::Digest;
                let mut hasher = Sha256::new();
                hasher.update(b"OZ-REVOKED-KEY-123");
                hex::encode(hasher.finalize())
            },
            tenant_id: Some("tenant-bad".into()),
            revoked_at: "2026-09-22T00:00:00Z".into(),
            reason: Some("chargeback".into()),
        }],
        revoked_tenants: vec!["tenant-bad".into(), "tenant-banned-456".into()],
        revoked_devices: vec!["bad-pos-tablet-01".into()],
    };

    // 1. Initial state: not revoked
    assert!(
        !is_revoked_in_cached_crl(&conn, Some("OZ-REVOKED-KEY-123"), None, None).unwrap(),
        "before CRL caching, should not be marked revoked"
    );

    // 2. Apply CRL to cache for an innocent tenant
    let revoked = apply_crl_to_cache(
        &conn,
        &crl,
        Some("default"),
        Some("OZ-CLEAN-KEY-789"),
        Some("clean-pos-01"),
    )
    .expect("apply CRL");
    assert!(!revoked, "innocent tenant must not be revoked");

    // Check cached settings
    let cached = Settings::get(&conn, keys::CRL_CACHE_JSON).unwrap();
    assert!(cached.is_some(), "crl.cache_json must be persisted");
    let checked_at = Settings::get(&conn, keys::CRL_CHECKED_AT).unwrap();
    assert!(checked_at.is_some(), "crl.checked_at must be persisted");

    // 3. Query revocation in cached CRL
    assert!(
        is_revoked_in_cached_crl(&conn, Some("OZ-REVOKED-KEY-123"), None, None).unwrap(),
        "revoked key must match in cached CRL"
    );
    assert!(
        is_revoked_in_cached_crl(&conn, None, Some("tenant-banned-456"), None).unwrap(),
        "revoked tenant must match in cached CRL"
    );
    assert!(
        is_revoked_in_cached_crl(&conn, None, None, Some("bad-pos-tablet-01")).unwrap(),
        "revoked device must match in cached CRL"
    );
    assert!(
        !is_revoked_in_cached_crl(
            &conn,
            Some("OZ-GOOD-KEY"),
            Some("tenant-good"),
            Some("pos-02")
        )
        .unwrap(),
        "good key and tenant must not match in CRL"
    );

    // 4. Apply CRL where current tenant IS revoked -> should flip local status to revoked
    let revoked_for_bad = apply_crl_to_cache(
        &conn,
        &crl,
        Some("default"),
        Some("OZ-REVOKED-KEY-123"),
        None,
    )
    .expect("apply CRL");
    assert!(revoked_for_bad, "tenant with revoked key must return true");

    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(
        sub.status, "revoked",
        "subscription row status must be flipped to revoked"
    );
}

#[test]
fn test_verify_signature_with_crl_denies_revoked_tenant() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));
    // The server tenant lives in settings; the row key is "default".
    // A CRL naming the server tenant must fire (slice25e) — naming
    // "default" was the old conflation this test used to pin.
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s25e-denied").expect("seed tenant");

    let crl = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec!["tenant-s25e-denied".into()],
        revoked_devices: vec![],
    };
    apply_crl_to_cache(&conn, &crl, None, None, None).unwrap();

    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    let res = sub.verify_signature_with_crl(&conn, None);
    assert!(
        matches!(res, Err(CoreError::LicenseRevoked(_))),
        "verify_signature_with_crl must reject a tenant in CRL"
    );
}

/// Slice25e: `verify_signature_with_crl` matched the cached CRL
/// against `tenant_id` — the `tenant_subscription` ROW KEY, which
/// activation always stores as `"default"` — so a tenant revocation
/// naming the real server tenant could never fire through this door
/// (the bridge refresh door had the same conflation, fixed in
/// slice24d). The identity is the server tenant: the signed
/// payload's tenant here, never the row key.
#[test]
fn verify_signature_with_crl_matches_server_tenant_not_row_key() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    // Row key "default", payload naming the server tenant (padded:
    // identity sources are trimmed, as in the bridge). Bootstrap-free
    // signature so the not-revoked arm can reach `Ok`.
    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription \
         (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, \
          allowed_types_json, signature, signed_payload, updated_at) \
         VALUES ('default', 'free', 'active', NULL, 1, 1, '[]', 'BOOTSTRAP_FREE', \
                 '{\"tenant_id\":\" tenant-s25e-server \"}', \
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        [],
    )
    .expect("seed subscription row");
    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(sub.tenant_id, "default", "row key stays the row key");

    // Wrong tenant, and the row key itself, must not fire.
    let wrong = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec!["tenant-s25e-other".into(), "default".into()],
        revoked_devices: vec![],
    };
    apply_crl_to_cache(&conn, &wrong, None, None, None).unwrap();
    assert!(
        sub.verify_signature_with_crl(&conn, None).is_ok(),
        "a CRL naming another tenant (or the row key) must not revoke this tenant"
    );

    // The server tenant named in the payload must fire.
    let revoked = CrlPayload {
        revoked_tenants: vec!["tenant-s25e-server".into()],
        ..wrong
    };
    apply_crl_to_cache(&conn, &revoked, None, None, None).unwrap();
    assert!(
        matches!(
            sub.verify_signature_with_crl(&conn, None),
            Err(CoreError::LicenseRevoked(_))
        ),
        "a CRL naming the server tenant must revoke through this door"
    );
}

/// Slice25e, bridge semantics: the stored `license.tenant_id`
/// setting wins over the signed-payload tenant, both trimmed; a
/// blank stored value falls back to the payload rather than
/// inventing an identity.
#[test]
fn verify_signature_with_crl_stored_tenant_wins_trimmed_blank_falls_back() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription \
         (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, \
          allowed_types_json, signature, signed_payload, updated_at) \
         VALUES ('default', 'free', 'active', NULL, 1, 1, '[]', 'BOOTSTRAP_FREE', \
                 '{\"tenant_id\":\"tenant-s25e-payload\"}', \
                 strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        [],
    )
    .expect("seed subscription row");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, " tenant-s25e-stored ").expect("seed tenant");
    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();

    let crl_for = |tenant: &str| CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec![tenant.into()],
        revoked_devices: vec![],
    };

    // Stored tenant wins: revoking the payload tenant does not fire.
    apply_crl_to_cache(&conn, &crl_for("tenant-s25e-payload"), None, None, None).unwrap();
    assert!(
        sub.verify_signature_with_crl(&conn, None).is_ok(),
        "stored tenant wins over the payload tenant"
    );

    // Revoking the stored tenant (trimmed) fires.
    apply_crl_to_cache(&conn, &crl_for("tenant-s25e-stored"), None, None, None).unwrap();
    assert!(
        matches!(
            sub.verify_signature_with_crl(&conn, None),
            Err(CoreError::LicenseRevoked(_))
        ),
        "stored tenant, trimmed, is the CRL identity"
    );

    // Blank stored value falls back to the payload tenant.
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "   ").expect("blank tenant");
    apply_crl_to_cache(&conn, &crl_for("tenant-s25e-payload"), None, None, None).unwrap();
    assert!(
        matches!(
            sub.verify_signature_with_crl(&conn, None),
            Err(CoreError::LicenseRevoked(_))
        ),
        "blank stored tenant falls back to the payload tenant"
    );
}

/// Slice25e, the reverse conflation in the same lane:
/// `apply_crl_to_cache` matched the CRL against the server tenant
/// (correctly, since slice24d) but then wrote the `revoked` status
/// to a row keyed by that server tenant — a row activation never
/// creates, since it stores under `"default"`. The match fired and
/// sessions were swept, but the cached row stayed `active`. The
/// status write must target the row key; a wrong-tenant CRL must
/// leave the row alone.
#[test]
fn apply_crl_to_cache_revoked_server_tenant_flips_default_row() {
    use crate::migrations;

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let crl_for = |tenant: &str| CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec![tenant.into()],
        revoked_devices: vec![],
    };

    let wrong = apply_crl_to_cache(
        &conn,
        &crl_for("tenant-s25e-other"),
        Some("tenant-s25e-server"),
        None,
        None,
    )
    .expect("apply wrong-tenant CRL");
    assert!(!wrong, "wrong tenant must not report revoked");
    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(sub.status, "active", "wrong tenant leaves the row active");

    let revoked = apply_crl_to_cache(
        &conn,
        &crl_for("tenant-s25e-server"),
        Some("tenant-s25e-server"),
        None,
        None,
    )
    .expect("apply revoked-tenant CRL");
    assert!(revoked, "server tenant in CRL must report revoked");
    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
    assert_eq!(
        sub.status, "revoked",
        "revocation must persist on the default row, not a server-keyed row"
    );
}

#[test]
fn test_parsed_crl_sets_fast_membership_and_cache_coherence() {
    use crate::license_verification::ParsedCrlSets;
    use crate::migrations;

    let conn = migrations::fresh_db();

    let crl = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-10-21T00:00:00Z".into(),
        entries: vec![CrlEntry {
            key: "OZ-EXP-999".into(),
            key_hash: {
                use sha2::Digest;
                let mut hasher = Sha256::new();
                hasher.update(b"OZ-EXP-999");
                hex::encode(hasher.finalize())
            },
            tenant_id: Some("tenant-999".into()),
            revoked_at: "2026-10-21T00:00:00Z".into(),
            reason: Some("fraud".into()),
        }],
        revoked_tenants: vec!["tenant-999".into()],
        revoked_devices: vec!["terminal-pos-99".into()],
    };

    let sets = ParsedCrlSets::from(&crl);
    assert!(sets.is_revoked(Some("OZ-EXP-999"), None, None));
    assert!(sets.is_revoked(None, Some("tenant-999"), None));
    assert!(sets.is_revoked(None, None, Some("terminal-pos-99")));
    assert!(!sets.is_revoked(Some("OZ-VALID"), Some("tenant-clean"), Some("pos-01")));

    apply_crl_to_cache(&conn, &crl, None, None, None).unwrap();

    // Verify fast path in is_revoked_in_cached_crl hits memory cache
    assert!(is_revoked_in_cached_crl(&conn, Some("OZ-EXP-999"), None, None).unwrap());
    assert!(is_revoked_in_cached_crl(&conn, None, Some("tenant-999"), None).unwrap());
    assert!(is_revoked_in_cached_crl(&conn, None, None, Some("terminal-pos-99")).unwrap());
    assert!(
        !is_revoked_in_cached_crl(
            &conn,
            Some("OZ-VALID"),
            Some("tenant-clean"),
            Some("pos-01")
        )
        .unwrap()
    );
}

#[test]
fn offline_rsa_license_renewal_and_token_verification_against_cloud_spec() {
    use crate::migrations;
    use crate::subscription::{SubscriptionTier, TenantSubscription};

    let conn = migrations::fresh_db();
    let (server_private_key, server_public_pem) = generate_test_keypair();
    let tenant_id = "tenant-offline-spec";

    // 1. Initial State: Expired subscription within 14-day offline grace period.
    // Expired 2 days ago, grace period lasts until 12 days in the future.
    let now = chrono::Utc::now();
    let starts_at = (now - chrono::Duration::days(365)).to_rfc3339();
    let expires_at = (now - chrono::Duration::days(2)).to_rfc3339();
    let grace_until = (now + chrono::Duration::days(12)).to_rfc3339();
    let issued_at = (now - chrono::Duration::days(365)).to_rfc3339();

    let initial_payload = format!(
        r#"{{
            "tenant_id": "{tenant_id}",
            "tier_key": "pro",
            "status": "active",
            "max_locations": 2,
            "max_pos_instances": 5,
            "allowed_types": ["store-pos", "restaurant-pos", "kds"],
            "starts_at": "{starts_at}",
            "expires_at": "{expires_at}",
            "grace_until": "{grace_until}",
            "issued_at": "{issued_at}",
            "is_trial": false
        }}"#
    );
    let initial_signature = sign_test_payload(&server_private_key, &initial_payload);

    store_subscription(&conn, tenant_id, &initial_payload, &initial_signature).unwrap();

    // ADR-81: the row verifies against the CLOUD key this test minted, so the
    // entitlement is read through that key rather than the embedded one.
    let sub = TenantSubscription::load_with_public_key(&conn, tenant_id, Some(&server_public_pem))
        .unwrap()
        .unwrap();
    assert_eq!(sub.tier, SubscriptionTier::Pro);
    assert_eq!(sub.max_locations, 2);
    assert_eq!(sub.max_pos_instances, 5);

    // Cryptographic verification with server's public key
    let public_key = PublicKey::from_public_key_pem(&server_public_pem).unwrap();
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(&sub.signature)
        .unwrap();
    let rsa_signature = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice()).unwrap();
    let verifying_key = VerifyingKey::<Sha256>::new(public_key);
    assert!(
        verifying_key
            .verify(sub.signed_payload.as_bytes(), &rsa_signature)
            .is_ok(),
        "initial offline payload must verify against cloud server RSA public key"
    );

    // Offline grace evaluation:
    assert!(
        sub.is_within_grace_period(),
        "subscription is past expires_at but within grace_until: must remain valid for offline sales"
    );

    // 2. Anti-Clock-Tampering Guard (validate_clock_rollback):
    // If a cashier rolls back OS clock after creating sales, monotonic ledger detects it.
    let future_sale_time = (now + chrono::Duration::hours(5)).to_rfc3339();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) \
         VALUES ('sale-tamper-01', 10000, 'IDR', 1, 'completed', ?1, ?1)",
        [&future_sale_time],
    )
    .unwrap();

    let rollback_err = TenantSubscription::validate_clock_rollback(&conn).unwrap_err();
    assert!(
        matches!(rollback_err, CoreError::SystemClockTampered(_)),
        "monotonic ledger ahead of system clock must trigger SystemClockTampered: {rollback_err:?}"
    );

    // Clean up future sale to continue test
    conn.execute("DELETE FROM sales WHERE id = 'sale-tamper-01'", [])
        .unwrap();
    assert!(TenantSubscription::validate_clock_rollback(&conn).is_ok());

    // 3. Online Renewal via Cloud License Server:
    // Server issues renewed subscription valid for another full year.
    let renewed_starts_at = now.to_rfc3339();
    let renewed_expires_at = (now + chrono::Duration::days(365)).to_rfc3339();
    let renewed_grace_until = (now + chrono::Duration::days(379)).to_rfc3339();
    let renewed_issued_at = now.to_rfc3339();

    let renewed_payload = format!(
        r#"{{
            "tenant_id": "{tenant_id}",
            "tier_key": "pro",
            "status": "active",
            "max_locations": 2,
            "max_pos_instances": 5,
            "allowed_types": ["store-pos", "restaurant-pos", "kds"],
            "starts_at": "{renewed_starts_at}",
            "expires_at": "{renewed_expires_at}",
            "grace_until": "{renewed_grace_until}",
            "issued_at": "{renewed_issued_at}",
            "is_trial": false
        }}"#
    );
    let renewed_signature = sign_test_payload(&server_private_key, &renewed_payload);

    store_subscription(&conn, tenant_id, &renewed_payload, &renewed_signature).unwrap();

    let renewed_sub =
        TenantSubscription::load_with_public_key(&conn, tenant_id, Some(&server_public_pem))
            .unwrap()
            .unwrap();
    assert_eq!(renewed_sub.tier, SubscriptionTier::Pro);
    assert!(renewed_sub.is_within_grace_period());

    // 4. Instant Revocation via CRL (ADR #58):
    let crl = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: now.to_rfc3339(),
        entries: vec![CrlEntry {
            key: "OZ-KEY-SPEC".into(),
            key_hash: "hash-001".into(),
            tenant_id: Some(tenant_id.into()),
            revoked_at: now.to_rfc3339(),
            reason: Some("payment_default".into()),
        }],
        revoked_tenants: vec![tenant_id.into()],
        revoked_devices: vec![],
    };
    apply_crl_to_cache(&conn, &crl, Some(tenant_id), None, None).unwrap();

    let revoked_err = renewed_sub
        .verify_signature_with_crl(&conn, None)
        .unwrap_err();
    assert!(
        matches!(revoked_err, CoreError::LicenseRevoked(_)),
        "CRL revocation must immediately refuse token verification: {revoked_err:?}"
    );
}

/// A signed CRL is replayable: its signature stays valid forever, so
/// freshness has to come from `issued_at` monotonicity at the cache.
/// Replaying an older (pre-revocation) CRL — stale CDN, rolled-back
/// server, network attacker re-serving a captured response — must not
/// overwrite a newer cached CRL and un-revoke the tenant/device. The
/// comparison is by instant, not string: `13:00+07:00` sorts after
/// `07:00Z` lexically but is the earlier instant (06:00Z). A genuinely
/// newer CRL still replaces the cache, so a server-side un-revocation
/// is not frozen out.
#[test]
fn replayed_older_crl_does_not_unrevoke_cached_newer_crl() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));

    let newer = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec!["tenant-replay".into()],
        revoked_devices: vec!["device-replay".into()],
    };
    assert!(
        apply_crl_to_cache(
            &conn,
            &newer,
            Some("tenant-replay"),
            None,
            Some("device-replay")
        )
        .unwrap(),
        "newer CRL revokes the current tenant"
    );
    // Sentinel: a refused replay must not restamp the poll clock either,
    // or each replay would push the next genuine poll a TTL further out.
    Settings::set(&conn, keys::CRL_CHECKED_AT, "sentinel-checked-at").unwrap();

    let replayed_older = CrlPayload {
        issuer: "kasir.mu".into(),
        // 06:00Z — one hour BEFORE the cached CRL, despite sorting after it.
        issued_at: "2026-09-22T13:00:00+07:00".into(),
        entries: vec![],
        revoked_tenants: vec![],
        revoked_devices: vec![],
    };
    assert!(
        apply_crl_to_cache(
            &conn,
            &replayed_older,
            Some("tenant-replay"),
            None,
            Some("device-replay"),
        )
        .unwrap(),
        "replayed older CRL must report the cached (newer) revocation verdict"
    );
    assert!(
        is_revoked_in_cached_crl(&conn, None, Some("tenant-replay"), None).unwrap(),
        "cached CRL must still revoke the tenant after a replay"
    );
    assert!(
        is_revoked_in_cached_crl(&conn, None, None, Some("device-replay")).unwrap(),
        "cached CRL must still revoke the device after a replay"
    );
    assert_eq!(
        Settings::get(&conn, keys::CRL_CHECKED_AT)
            .unwrap()
            .as_deref(),
        Some("sentinel-checked-at"),
        "a refused replay must not restamp crl.checked_at"
    );

    // Monotonic, not frozen: a genuinely newer CRL replaces the cache.
    let newest = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-23T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec![],
        revoked_devices: vec![],
    };
    assert!(
        !apply_crl_to_cache(
            &conn,
            &newest,
            Some("tenant-replay"),
            None,
            Some("device-replay")
        )
        .unwrap(),
        "newer CRL without the tenant un-revokes through the cache"
    );
    assert!(
        !is_revoked_in_cached_crl(&conn, None, Some("tenant-replay"), None).unwrap(),
        "newest CRL must replace the cached one"
    );
}

/// Same-second CRL replacement and future-dated floors: the server
/// mints at second precision, so an equal `issued_at` replay used to
/// replace the cache and drop revocations; a future-dated list cached
/// as the floor refused every genuine list minted before it.
#[test]
fn same_second_and_future_crl_do_not_unrevoke_or_starve() {
    use crate::migrations;
    use crate::settings::{Settings, keys};

    let conn = migrations::fresh_db();
    seed_subscription_row(&conn, "active", Some("2027-01-01T00:00:00Z"));
    let mk = |issued_at: String, tenants: Vec<String>| CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at,
        entries: vec![],
        revoked_tenants: tenants,
        revoked_devices: vec![],
    };
    let base = mk(
        "2026-09-22T07:00:00Z".into(),
        vec!["tenant-same-second".into()],
    );
    assert!(apply_crl_to_cache(&conn, &base, Some("tenant-same-second"), None, None).unwrap());

    // Same instant, empty list: union keeps the revocation.
    let replay = mk("2026-09-22T07:00:00Z".into(), vec![]);
    assert!(
        apply_crl_to_cache(&conn, &replay, Some("tenant-same-second"), None, None).unwrap(),
        "same-second replay must not un-revoke"
    );
    assert!(is_revoked_in_cached_crl(&conn, None, Some("tenant-same-second"), None).unwrap());

    Settings::set(&conn, keys::CRL_CHECKED_AT, "sentinel-checked-at").unwrap();
    // Future-dated empty list: enforced as union, not cached, and the
    // poll clock is not restamped.
    let future = mk(
        (chrono::Utc::now() + chrono::Duration::days(365)).to_rfc3339(),
        vec![],
    );
    assert!(
        apply_crl_to_cache(&conn, &future, Some("tenant-same-second"), None, None).unwrap(),
        "future-dated CRL must not un-revoke the cached verdict"
    );
    assert_eq!(
        Settings::get(&conn, keys::CRL_CHECKED_AT)
            .unwrap()
            .as_deref(),
        Some("sentinel-checked-at"),
        "a refused future CRL must not restamp crl.checked_at"
    );

    // A genuine newer list still lands after the future attempt —
    // the floor was not poisoned.
    let newer = mk("2026-09-23T07:00:00Z".into(), vec![]);
    assert!(
        !apply_crl_to_cache(&conn, &newer, Some("tenant-same-second"), None, None).unwrap(),
        "genuine newer CRL un-revokes; future floor must not starve it"
    );
}
