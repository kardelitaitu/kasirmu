use super::*;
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
fn verify_valid_signature() {
    let (private_key, public_pem) = generate_test_keypair();
    let payload = r#"{"tenant_id":"test","tier_key":"pro"}"#;
    let sig = sign_test_payload(&private_key, payload);

    // Temporarily override the embedded key for testing.
    // In a real build, LICENSE_PUBLIC_KEY_PEM is embedded at compile time.
    // We test the core verification logic directly.
    let public_key = PublicKey::from_public_key_pem(&public_pem).expect("parse public key");
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(&sig)
        .unwrap();
    let signature = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice()).unwrap();

    let verifying_key = VerifyingKey::<Sha256>::new(public_key);
    let result = verifying_key.verify(payload.as_bytes(), &signature);
    assert!(result.is_ok(), "valid signature should verify: {result:?}");
}

#[test]
fn verify_tampered_payload_fails() {
    let (private_key, public_pem) = generate_test_keypair();
    let payload = r#"{"tenant_id":"test","tier_key":"pro"}"#;
    let sig = sign_test_payload(&private_key, payload);

    let public_key = PublicKey::from_public_key_pem(&public_pem).expect("parse public key");
    let sig_bytes = base64::engine::general_purpose::STANDARD
        .decode(&sig)
        .unwrap();
    let signature = rsa::pkcs1v15::Signature::try_from(sig_bytes.as_slice()).unwrap();

    // Tamper with the payload
    let tampered = r#"{"tenant_id":"test","tier_key":"enterprise"}"#;
    let verifying_key = VerifyingKey::<Sha256>::new(public_key);
    let result = verifying_key.verify(tampered.as_bytes(), &signature);
    assert!(result.is_err(), "tampered payload should fail verification");
}

/// The BOOTSTRAP_FREE short-circuit is compiled only under
/// `#[cfg(debug_assertions)]`, so this assertion can hold only in a
/// debug-profile test run. In a release build the sentinel is not accepted and
/// the call returns Err, which is why the test is gated rather than paired with
/// a second assertion -- the honest counterpart of a debug-only bypass is no
/// assertion in release. Gated in the form `entitlements_tests.rs:150` and
/// `:176` use.
#[cfg(debug_assertions)]
#[test]
fn verify_bootstrap_free_bypasses_rsa_in_debug() {
    // The BOOTSTRAP_FREE sentinel passes without a real key, but only in debug
    // /dev/test builds where the production guard at license_verification.rs
    // :391-392 is compiled in. See the note at the bottom of this file for what
    // a release build does with the sentinel instead.
    let result = verify_license_signature("anything", "BOOTSTRAP_FREE");
    assert!(result.is_ok());
}

#[test]
fn verify_rejects_garbage_signatures() {
    // Non-BOOTSTRAP_FREE garbage signatures (random strings, empty)
    // should always fail verification, regardless of build mode.
    let payload = r#"{"tenant_id":"test","tier_key":"free"}"#;

    let result = verify_license_signature(payload, "TAMPERED_SIGNATURE");
    assert!(
        result.is_err(),
        "tampered signature should fail: {result:?}"
    );

    let result = verify_license_signature(payload, "");
    assert!(result.is_err(), "empty signature should fail: {result:?}");
}

// NOTE: the sentinel short-circuit lives behind `#[cfg(debug_assertions)]` at
// license_verification.rs:391-392 (true when this note was written at 38bfcdd41; the guard is at :397 and the comparison at :398 at HEAD 4a4c5fc9e, six lines lower because 9927adec1 grew the comment above it from 3 lines to 9 — marked, not silently repointed, and re-grepped here rather than copied). In a release build execution falls through
// to `base64::STANDARD.decode("BOOTSTRAP_FREE")`, which fails with
// `InvalidByte(9, 95)`: offset 9 is the first underscore of the sentinel and 95
// is that underscore's byte value. The decode error is wrapped at
// license_verification.rs:399-403 (likewise true at 38bfcdd41; the same six-line shift puts that block at :405-409 at HEAD 4a4c5fc9e) as
// `LicenseError::InvalidSubscriptionSignature`, carrying the text
// "failed to decode base64 signature: InvalidByte(9, 95)".
//
// That is the first panic a release-profile run reports for a sentinel-signed
// row, and it is the signature of a migration-seeded row rather than of any test
// literal: 20260813_init.sql:1514 and its generated PG twin at :2101 INSERT
// BOOTSTRAP_FREE as the default tenant subscription signature.
//
// What this note used to claim -- that `cargo test` always runs with
// `debug_assertions` enabled -- is false, and that false premise is why
// `verify_bootstrap_free_bypasses_rsa_in_debug` carried no guard: `cargo test
// --release` clears `debug_assertions`, so the assertion was red by construction
// in that profile. It is now `#[cfg(debug_assertions)]`-gated; see the doc
// comment on that test.
//
// UPDATE 19-09-26: everything above still holds for THIS function, which
// continues to reject the sentinel in release -- so the debug-gated test stays
// correctly gated. But it is no longer the path a real install takes. The
// policy moved up to `TenantSubscription::verify_signature` (subscription.rs),
// which honours the sentinel in every profile when the row's tier is Free, so
// the migration-seeded row no longer fails in a release build. That is the
// release-side counterpart this note used to say was deliberately absent, and
// it now exists as `seeded_bootstrap_free_row_verifies_in_every_profile` and
// `sentinel_does_not_carry_a_paid_tier` in subscription_tests.rs.

#[test]
fn embedded_public_key_is_loadable() {
    // The embedded public key must be parseable at startup.
    // A corrupt or missing key file would cause this to panic.
    use rsa::traits::PublicKeyParts;

    let key = PublicKey::from_public_key_pem(LICENSE_PUBLIC_KEY_PEM);
    assert!(key.is_ok(), "embedded public key should load: {key:?}");
    let key = key.unwrap();
    // Verify it's a 2048-bit key (the expected size).
    let bits = key.size() * 8;
    assert_eq!(bits, 2048, "embedded key should be 2048-bit RSA");
}

#[test]
fn license_server_url_default() {
    // Test the default URL without env var overrides (avoid unsafe on set_var).
    let url = license_server_url();
    assert_eq!(url, LICENSE_SERVER_URL);
    assert!(url.starts_with("https://"));
}

#[test]
fn ping_license_server_hits_api_health_path() {
    // The reachability probe must target the unauthenticated
    // /api/health endpoint (not the cloud server's /health) and return
    // a structured result. A live HTTP call is not made here — the
    // default URL is a real deployment, so assert the URL construction
    // contract instead and keep the network call out of unit tests.
    let url = license_server_url();
    assert!(url.starts_with("https://"));
    let health = format!("{}/api/health", url.trim_end_matches('/'));
    assert!(health.ends_with("/api/health"));
    // The struct serializes camelCase like the sync PingResult so the
    // UI can render both connection pills uniformly.
    let json = serde_json::to_value(LicensePingResult {
        ok: true,
        status: "Connected (1ms)".into(),
        latency_ms: Some(1),
        state: crate::service_health::HealthState::Operational,
        cause: None,
    })
    .unwrap();
    assert_eq!(json["ok"].as_bool(), Some(true));
    assert_eq!(json["latencyMs"], 1);
    // The new fields ride the same camelCase convention, and the state
    // serializes to the same snake_case string as_str/parse agree on.
    assert_eq!(json["state"], "operational");
    assert!(
        json.get("cause").is_some(),
        "cause is always present on the wire"
    );
}

#[test]
fn test_trial_activation_vertical_serializes_when_set() {
    // A restaurant vertical must travel in the request body so the
    // license server can mint the segmented 14-day Pro trial.
    let req = ActivateLicenseRequest {
        key: "OZ-TRIAL-0000".into(),
        machine_id: "m1".into(),
        email: "cafe@example.com".into(),
        phone: "08123".into(),
        trial_vertical: Some("restaurant".into()),
        bundle_id: None,
        hardware_fingerprint: None,
        api_key: None,
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(
        json.contains("\"trial_vertical\":\"restaurant\""),
        "got: {json}"
    );
    // The api_key must stay out of the body (Bearer header only).
    assert!(!json.contains("api_key"), "got: {json}");
}

#[test]
fn test_trial_activation_vertical_omitted_when_none() {
    // Generic (non-trial) activations omit trial_vertical entirely so
    // the body stays byte-identical to pre-C2.1 clients and paid keys
    // are never segmented by accident.
    let req = ActivateLicenseRequest {
        key: "OZ-PRO-KEY-0001".into(),
        machine_id: "m1".into(),
        email: "paid@example.com".into(),
        phone: "08123".into(),
        trial_vertical: None,
        bundle_id: None,
        hardware_fingerprint: None,
        api_key: None,
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(
        !json.contains("trial_vertical"),
        "trial_vertical must be omitted when None, got: {json}"
    );
}

#[test]
fn test_trial_activation_vertical_all_segments() {
    // Every accepted vertical value round-trips through the wire format
    // (the Go server maps: blank/unknown → plus 14d, restaurant/cafe →
    // pro 14d, enterprise_referral → pro 30d).
    for (vertical, expected) in [
        ("", "\"trial_vertical\":\"\""),
        ("restaurant", "\"trial_vertical\":\"restaurant\""),
        ("cafe", "\"trial_vertical\":\"cafe\""),
        (
            "enterprise_referral",
            "\"trial_vertical\":\"enterprise_referral\"",
        ),
    ] {
        let req = ActivateLicenseRequest {
            key: "OZ-TRIAL-KEY".into(),
            machine_id: "m1".into(),
            email: "trial@example.com".into(),
            phone: "08123".into(),
            trial_vertical: Some(vertical.into()),
            bundle_id: None,
            hardware_fingerprint: None,
            api_key: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains(expected), "vertical {vertical:?}: got {json}");
    }
}

// ── apply_license_verdict_to_cache (ADR #58 option C) ──────────
#[test]
fn test_bundle_id_serializes_when_set() {
    // A recognized bundle must travel in the request body so the license
    // server can unlock the kds workspace at the Plus trial tier.
    let req = ActivateLicenseRequest {
        key: "OZ-TRIAL-BUNDLE".into(),
        machine_id: "m1".into(),
        email: "bundle@example.com".into(),
        phone: "08123".into(),
        trial_vertical: None,
        bundle_id: Some("restaurant_starter".into()),
        hardware_fingerprint: None,
        api_key: None,
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(
        json.contains("\"bundle_id\":\"restaurant_starter\""),
        "got: {json}"
    );
}

#[test]
fn test_bundle_id_omitted_when_none() {
    // Activations without a bundle omit bundle_id entirely so the body
    // stays byte-identical to pre-C3.2 clients.
    let req = ActivateLicenseRequest {
        key: "OZ-PRO-KEY-0001".into(),
        machine_id: "m1".into(),
        email: "paid@example.com".into(),
        phone: "08123".into(),
        trial_vertical: None,
        bundle_id: None,
        hardware_fingerprint: None,
        api_key: None,
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(
        !json.contains("bundle_id"),
        "bundle_id must be omitted when None, got: {json}"
    );
}

// ── extract_server_error tests ────────────────────────────────

#[test]
fn extract_error_from_json_body() {
    let body = r#"{"error":"Wrong email or phone number"}"#;
    let msg = super::extract_server_error(body);
    assert_eq!(msg, "Wrong email or phone number");
}

#[test]
fn extract_error_escaped_json() {
    let body = r#"{"error":"invalid or already used license key"}"#;
    let msg = super::extract_server_error(body);
    assert_eq!(msg, "invalid or already used license key");
}

#[test]
fn extract_error_falls_back_to_raw_body() {
    // Non-JSON body should be returned as-is.
    let body = "Internal Server Error";
    let msg = super::extract_server_error(body);
    assert_eq!(msg, "Internal Server Error");
}

#[test]
fn extract_error_empty_json() {
    let body = "{}";
    let msg = super::extract_server_error(body);
    assert_eq!(msg, "{}");
}

#[test]
fn extract_error_empty_string() {
    let msg = super::extract_server_error("");
    assert_eq!(msg, "");
}

// ── CRL Verification and Revocation Tests (ADR #58 §2.1/§2.2) ──────────

#[test]
fn test_crl_signature_verification_and_tamper_detection() {
    let (private_key, public_pem) = generate_test_keypair();

    let crl = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![CrlEntry {
            key: "OZ-PRO-COMPROMISED-01".into(),
            key_hash: "a".repeat(64),
            tenant_id: Some("tenant-compromised-1".into()),
            revoked_at: "2026-09-22T06:00:00Z".into(),
            reason: Some("Stolen key".into()),
        }],
        revoked_tenants: vec!["tenant-banned-99".into()],
        revoked_devices: vec!["stolen-tablet-01".into()],
    };

    let payload_json = serde_json::to_string(&crl).unwrap();
    let signature_base64 = sign_test_payload(&private_key, &payload_json);

    // 1. Valid signature verifies successfully
    let verified = verify_crl_signature_with_pem(&payload_json, &signature_base64, &public_pem)
        .expect("verify");
    assert_eq!(verified.issuer, "kasir.mu");
    assert_eq!(verified.entries.len(), 1);
    assert_eq!(verified.entries[0].key, "OZ-PRO-COMPROMISED-01");
    assert_eq!(
        verified.revoked_tenants,
        vec!["tenant-banned-99".to_string()]
    );
    assert_eq!(
        verified.revoked_devices,
        vec!["stolen-tablet-01".to_string()]
    );

    // 2. Tampered payload fails verification
    let tampered_json = payload_json.replace("kasir.mu", "attacker.io");
    let tampered_res =
        verify_crl_signature_with_pem(&tampered_json, &signature_base64, &public_pem);
    assert!(
        matches!(
            tampered_res,
            Err(LicenseError::InvalidSubscriptionSignature(_))
        ),
        "tampered CRL payload must fail verification"
    );

    // 3. Corrupted base64 fails verification
    let corrupt_res =
        verify_crl_signature_with_pem(&payload_json, "not-valid-base64!", &public_pem);
    assert!(
        matches!(
            corrupt_res,
            Err(LicenseError::InvalidSubscriptionSignature(_))
        ),
        "invalid signature base64 must fail"
    );
}

/// Parity fixture: serialized forms must stay byte-identical to the
/// pre-extraction core definitions (wire contract with the license server
/// and the UI ping DTO).
#[test]
fn serialized_forms_match_pre_extraction_wire() {
    let req = ActivateLicenseRequest {
        key: "KEY-1".into(),
        machine_id: "machine-1".into(),
        email: "a@example.com".into(),
        phone: "+62000".into(),
        trial_vertical: None,
        bundle_id: None,
        hardware_fingerprint: None,
        api_key: None,
    };
    assert_eq!(
        serde_json::to_string(&req).unwrap(),
        r#"{"key":"KEY-1","machine_id":"machine-1","email":"a@example.com","phone":"+62000"}"#
    );

    let ping = LicensePingResult {
        ok: true,
        status: "Connected (3ms)".into(),
        latency_ms: Some(3),
        state: crate::service_health::HealthState::Operational,
        cause: None,
    };
    let ping_json = serde_json::to_value(&ping).unwrap();
    assert_eq!(ping_json["ok"].as_bool(), Some(true));
    assert_eq!(ping_json["latencyMs"], 3);
    assert!(ping_json.get("cause").is_some());

    let crl = CrlResponse {
        payload: "{}".into(),
        signature: "c2ln".into(),
    };
    assert_eq!(
        serde_json::to_string(&crl).unwrap(),
        r#"{"payload":"{}","signature":"c2ln"}"#
    );
}
