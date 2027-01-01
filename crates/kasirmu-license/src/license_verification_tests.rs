use super::*;
use rsa::PrivateKey;
use rsa::pkcs8::{DecodePublicKey, EncodePublicKey};
use rsa::signature::SignatureEncoding;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const KASIRMU_LICENSE_CHILD_ENV: &str = "KASIRMU_LICENSE_CHILD";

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
    // Hash-only: cleartext never round-trips through serialisation.
    assert_eq!(verified.entries[0].key, "");
    assert_eq!(verified.entries[0].key_hash, "a".repeat(64));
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

// ── HTTP doors against a loopback stub ──────────────────────────────
//
// The stub runs as a task on the test's own tokio runtime (never a
// dropped runtime beside a std listener — see attestation_tests.rs for
// the Windows hang that pattern caused). Each queued response answers
// one request; captured requests let tests pin where credentials travel.

struct StubServer {
    base: String,
    requests: tokio::sync::mpsc::UnboundedReceiver<String>,
    task: tokio::task::JoinHandle<()>,
}

async fn stub_server(responses: Vec<(u16, String)>) -> StubServer {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, requests) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        for (status, body) in responses {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf);
                        if let Some(head_end) = text.find("\r\n\r\n") {
                            let len: usize = text[..head_end]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse().ok())
                                })
                                .unwrap_or(0);
                            if buf.len() >= head_end + 4 + len {
                                break;
                            }
                        }
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
            let reason = if status < 300 { "OK" } else { "ERR" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    StubServer {
        base,
        requests,
        task,
    }
}

async fn dead_base() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    format!("http://{addr}")
}

#[tokio::test]
async fn ping_reports_operational_degraded_and_unavailable() {
    use crate::service_health::HealthState;
    let mut stub = stub_server(vec![
        (200, r#"{"status":"ok","db_connected":true}"#.into()),
        (503, r#"{"status":"degraded","db_connected":false}"#.into()),
        (500, "not json".into()),
    ])
    .await;
    let ok = ping_license_server_at(&stub.base).await;
    assert!(ok.ok && ok.state == HealthState::Operational && ok.latency_ms.is_some());
    assert!(ok.status.starts_with("Connected"), "{}", ok.status);
    let degraded = ping_license_server_at(&stub.base).await;
    assert!(
        !degraded.ok && degraded.state == HealthState::Degraded,
        "{degraded:?}"
    );
    assert!(
        degraded.status.starts_with("Degraded"),
        "{}",
        degraded.status
    );
    let broken = ping_license_server_at(&stub.base).await;
    assert!(
        !broken.ok && broken.state != HealthState::Operational,
        "{broken:?}"
    );
    let req = stub.requests.recv().await.unwrap();
    assert!(req.starts_with("GET /api/health"), "{req}");
    stub.task.abort();

    let dead = ping_license_server_at(&dead_base().await).await;
    assert!(!dead.ok && dead.state == HealthState::Unavailable && dead.latency_ms.is_none());
}

fn activate_req(api_key: Option<&str>) -> ActivateLicenseRequest {
    ActivateLicenseRequest {
        key: "KEY-1".into(),
        machine_id: "machine-1".into(),
        email: "a@example.com".into(),
        phone: "+62000".into(),
        trial_vertical: None,
        bundle_id: None,
        hardware_fingerprint: None,
        api_key: api_key.map(str::to_string),
    }
}

#[cfg(debug_assertions)]
#[tokio::test]
async fn activate_success_sends_key_in_header_never_body() {
    let mut stub = stub_server(vec![(
        200,
        r#"{"signed_payload":"{\"tenant_id\":\"t1\",\"tier_key\":\"pro\",\"status\":\"active\",\"starts_at\":\"2026-12-01T00:00:00Z\",\"expires_at\":\"2027-12-01T00:00:00Z\",\"grace_until\":\"2027-12-15T00:00:00Z\",\"issued_at\":\"2026-12-31T00:00:00Z\"}","signature":"BOOTSTRAP_FREE","tenant_id":"t1","api_key":"ak1"}"#
            .into(),
    )])
    .await;
    let resp = activate_license_at(&stub.base, &activate_req(Some("secret-key")))
        .await
        .unwrap();
    assert_eq!(resp.tenant_id, "t1");
    assert_eq!(resp.api_key, "ak1");
    let req = stub.requests.recv().await.unwrap();
    let (head, body) = req.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /api/v1/license/activate"), "{head}");
    assert!(
        head.to_ascii_lowercase()
            .contains("authorization: bearer secret-key"),
        "{head}"
    );
    assert!(
        !body.contains("secret-key"),
        "credential leaked into body: {body}"
    );
    stub.task.abort();
}

#[tokio::test]
async fn activate_refuses_error_status_bad_json_and_bad_signature() {
    let stub = stub_server(vec![
        (403, r#"{"error":"Wrong email or phone number"}"#.into()),
        (200, "not json".into()),
        (
            200,
            r#"{"signed_payload":"{}","signature":"TAMPERED","tenant_id":"t","api_key":"k"}"#
                .into(),
        ),
    ])
    .await;
    let err = activate_license_at(&stub.base, &activate_req(None))
        .await
        .unwrap_err();
    assert!(err.to_string().contains("Wrong email"), "{err}");
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_err()
    );
    let err = activate_license_at(&stub.base, &activate_req(None))
        .await
        .unwrap_err();
    assert!(
        matches!(err, LicenseError::InvalidSubscriptionSignature(_)),
        "{err:?}"
    );
    stub.task.abort();
    assert!(
        activate_license_at(&dead_base().await, &activate_req(None))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn renew_status_pause_resume_doors() {
    let mut stub = stub_server(vec![
        (
            200,
            r#"{"signed_payload":"{\"tenant_id\":\"t1\",\"tier_key\":\"pro\",\"status\":\"active\",\"starts_at\":\"2026-12-01T00:00:00Z\",\"expires_at\":\"2027-12-01T00:00:00Z\",\"grace_until\":\"2027-12-15T00:00:00Z\",\"issued_at\":\"2026-12-31T00:00:00Z\"}","signature":"BOOTSTRAP_FREE"}"#.into(),
        ),
        (400, r#"{"error":"bad key"}"#.into()),
        (
            200,
            r#"{"tenant_id":"t1","status":"active","tier":"pro","active":true,"device_revoked":true,"max_locations":3,"max_stores":3}"#
                .into(),
        ),
        (401, "unauthorized".into()),
        (
            200,
            r#"{"status":"paused","tier_key":"pro","paused_at":"2026-01-01T00:00:00Z","paused_until":"2026-03-01T00:00:00Z"}"#
                .into(),
        ),
        (200, r#"{"status":"active","tier_key":"pro"}"#.into()),
        (409, r#"{"error":"not paused"}"#.into()),
    ])
    .await;
    let renew = RenewLicenseRequest {
        tenant_id: "t1".into(),
        api_key: "ak1".into(),
        key: "KEY-2".into(),
        machine_id: "machine-1".into(),
    };
    #[cfg(debug_assertions)]
    assert!(renew_license_at(&stub.base, &renew).await.is_ok());
    #[cfg(not(debug_assertions))]
    assert!(renew_license_at(&stub.base, &renew).await.is_err());
    let req = stub.requests.recv().await.unwrap();
    let (head, body) = req.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /api/v1/license/renew"), "{head}");
    assert!(!body.contains("ak1"), "credential leaked into body: {body}");
    assert!(renew_license_at(&stub.base, &renew).await.is_err());
    let _ = stub.requests.recv().await.unwrap();

    let status = check_license_status_at(
        &stub.base,
        "ak1",
        "machine-1",
        Some("fp"),
        Some("hw"),
        Some("tok"),
    )
    .await
    .unwrap();
    assert!(status.active && status.device_revoked);
    assert_eq!(status.effective_max_locations(), 3);
    let req = stub.requests.recv().await.unwrap();
    assert!(
        req.contains("build_fingerprint") && req.contains("hardware_token"),
        "{req}"
    );
    assert!(
        check_license_status_at(&stub.base, "ak1", "", None, None, None)
            .await
            .is_err()
    );

    let paused = pause_subscription_at(&stub.base, "ak1", 2).await.unwrap();
    assert_eq!(paused.status, "paused");
    assert!(paused.paused_until.is_some());
    let resumed = resume_subscription_at(&stub.base, "ak1").await.unwrap();
    assert_eq!(resumed.status, "active");
    assert!(resume_subscription_at(&stub.base, "ak1").await.is_err());
    stub.task.abort();

    let dead = dead_base().await;
    assert!(renew_license_at(&dead, &renew).await.is_err());
    assert!(
        check_license_status_at(&dead, "ak1", "m", None, None, None)
            .await
            .is_err()
    );
    assert!(pause_subscription_at(&dead, "ak1", 1).await.is_err());
    assert!(resume_subscription_at(&dead, "ak1").await.is_err());
}

#[test]
fn extract_server_error_and_quota_resolution() {
    assert_eq!(extract_server_error(r#"{"error":"nope"}"#), "nope");
    assert_eq!(extract_server_error("plain failure"), "plain failure");
    assert_eq!(extract_server_error(r#"{"other":1}"#), r#"{"other":1}"#);
    assert_eq!(extract_server_error(r#"{"error":42}"#), r#"{"error":42}"#);

    let payload: SignedSubscriptionPayload = serde_json::from_str(
        r#"{"tenant_id":"t","tier_key":"pro","status":"active","max_stores":5,"starts_at":"a","expires_at":"b","grace_until":"c","issued_at":"d"}"#,
    )
    .unwrap();
    assert_eq!(payload.effective_max_locations(), 5);
    let payload: SignedSubscriptionPayload = serde_json::from_str(
        r#"{"tenant_id":"t","tier_key":"free","status":"active","starts_at":"a","expires_at":"b","grace_until":"c","issued_at":"d"}"#,
    )
    .unwrap();
    assert_eq!(payload.effective_max_locations(), 0);
    assert!(!payload.is_trial && payload.features.is_empty());
}

#[tokio::test]
async fn every_door_refuses_malformed_success_bodies() {
    let stub = stub_server(vec![
        (200, "not json".into()),
        (
            200,
            r#"{"signed_payload":"{}","signature":"TAMPERED"}"#.into(),
        ),
        (200, "not json".into()),
        (403, r#"{"error":"pause not allowed"}"#.into()),
        (200, "not json".into()),
        (200, "not json".into()),
    ])
    .await;
    let renew = RenewLicenseRequest {
        tenant_id: "t1".into(),
        api_key: "ak1".into(),
        key: "KEY-2".into(),
        machine_id: "machine-1".into(),
    };
    assert!(renew_license_at(&stub.base, &renew).await.is_err());
    let err = renew_license_at(&stub.base, &renew).await.unwrap_err();
    assert!(
        matches!(err, LicenseError::InvalidSubscriptionSignature(_)),
        "{err:?}"
    );
    assert!(
        check_license_status_at(&stub.base, "ak1", "m", None, None, None)
            .await
            .is_err()
    );
    let err = pause_subscription_at(&stub.base, "ak1", 1)
        .await
        .unwrap_err();
    assert!(err.to_string().contains("pause not allowed"), "{err}");
    assert!(pause_subscription_at(&stub.base, "ak1", 1).await.is_err());
    assert!(resume_subscription_at(&stub.base, "ak1").await.is_err());
    stub.task.abort();
}

/// The public doors resolve the origin from the environment override.
/// Exercised in a child process so no test mutates process-global env
/// beside its neighbours: the parent serves the stub and re-executes
/// this test binary with the override pointed at it; the child (marker
/// env set) drives every public door against it.
#[tokio::test]
async fn public_doors_honour_env_override_in_child_process() {
    if std::env::var_os(KASIRMU_LICENSE_CHILD_ENV).is_some() {
        let ping = ping_license_server().await;
        assert!(ping.ok, "{ping:?}");
        #[cfg(debug_assertions)]
        assert!(activate_license(&activate_req(None)).await.is_ok());
        #[cfg(not(debug_assertions))]
        assert!(activate_license(&activate_req(None)).await.is_err());
        let renew = RenewLicenseRequest {
            tenant_id: "t1".into(),
            api_key: "ak1".into(),
            key: "KEY-2".into(),
            machine_id: "machine-1".into(),
        };
        #[cfg(debug_assertions)]
        assert!(renew_license(&renew).await.is_ok());
        #[cfg(not(debug_assertions))]
        assert!(renew_license(&renew).await.is_err());
        assert!(
            check_license_status("ak1", "machine-1", None, None, None)
                .await
                .is_ok()
        );
        assert!(pause_subscription("ak1", 1).await.is_ok());
        assert!(resume_subscription("ak1").await.is_ok());
        return;
    }
    let stub = stub_server(vec![
        (200, r#"{"status":"ok","db_connected":true}"#.into()),
        (
            200,
            r#"{"signed_payload":"{\"tenant_id\":\"t1\",\"tier_key\":\"pro\",\"status\":\"active\",\"starts_at\":\"2026-12-01T00:00:00Z\",\"expires_at\":\"2027-12-01T00:00:00Z\",\"grace_until\":\"2027-12-15T00:00:00Z\",\"issued_at\":\"2026-12-31T00:00:00Z\"}","signature":"BOOTSTRAP_FREE","tenant_id":"t1","api_key":"ak1"}"#
                .into(),
        ),
        (
            200,
            r#"{"signed_payload":"{\"tenant_id\":\"t1\",\"tier_key\":\"pro\",\"status\":\"active\",\"starts_at\":\"2026-12-01T00:00:00Z\",\"expires_at\":\"2027-12-01T00:00:00Z\",\"grace_until\":\"2027-12-15T00:00:00Z\",\"issued_at\":\"2026-12-31T00:00:00Z\"}","signature":"BOOTSTRAP_FREE"}"#.into(),
        ),
        (
            200,
            r#"{"tenant_id":"t1","status":"active","tier":"pro","active":true}"#.into(),
        ),
        (200, r#"{"status":"paused","tier_key":"pro"}"#.into()),
        (200, r#"{"status":"active","tier_key":"pro"}"#.into()),
    ])
    .await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "tests::public_doors_honour_env_override_in_child_process",
                "--nocapture",
            ])
            .env(KASIRMU_LICENSE_CHILD_ENV, "1")
            .env(crate::server_origin::ORIGIN_ENV_OVERRIDE, &base)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Secret-bearing wire types must never print their secrets through
/// `Debug` (logs and panic messages format with `{:?}`/`{:#?}`), while
/// the non-secret fields stay visible for diagnosis. Each sentinel is
/// unique so a leak names the field that printed it.
#[test]
fn debug_output_redacts_every_secret_field() {
    let activate_req = ActivateLicenseRequest {
        key: "SENTINEL-activate-key".into(),
        machine_id: "machine-visible".into(),
        email: "owner@example.com".into(),
        phone: "+62000".into(),
        trial_vertical: Some("restaurant".into()),
        bundle_id: Some("restaurant_starter".into()),
        hardware_fingerprint: Some("hw_visible".into()),
        api_key: Some("SENTINEL-activate-api-key".into()),
    };
    let activate_resp = ActivateLicenseResponse {
        signed_payload: "SENTINEL-activate-payload".into(),
        signature: "SENTINEL-activate-signature".into(),
        tenant_id: "tenant-visible".into(),
        api_key: "SENTINEL-activate-response-api-key".into(),
    };
    let renew_req = RenewLicenseRequest {
        tenant_id: "tenant-visible".into(),
        api_key: "SENTINEL-renew-api-key".into(),
        key: "SENTINEL-renew-key".into(),
        machine_id: "machine-visible".into(),
    };
    let renew_resp = RenewLicenseResponse {
        signed_payload: "{\"tenant_id\":\"tenant-visible\"}".into(),
        signature: "SENTINEL-renew-signature".into(),
    };
    let status_resp = LicenseStatusResponse {
        tenant_id: "tenant-visible".into(),
        status: "active".into(),
        tier: "pro".into(),
        active: true,
        device_revoked: false,
        hardware_verified: Some(true),
        hardware_token: Some("SENTINEL-hardware-token".into()),
        expires_at: Some("2027-01-01T00:00:00Z".into()),
        grace_until: Some("2027-01-15T00:00:00Z".into()),
        max_locations: Some(3),
        max_stores: Some(3),
    };

    let cases: Vec<(String, Vec<&str>, Vec<&str>)> = vec![
        (
            format!("{activate_req:?} {activate_req:#?}"),
            vec!["SENTINEL-activate-key", "SENTINEL-activate-api-key"],
            vec!["machine-visible", "owner@example.com", "restaurant"],
        ),
        (
            format!("{activate_resp:?} {activate_resp:#?}"),
            vec![
                "SENTINEL-activate-payload",
                "SENTINEL-activate-signature",
                "SENTINEL-activate-response-api-key",
            ],
            vec!["tenant-visible"],
        ),
        (
            format!("{renew_req:?} {renew_req:#?}"),
            vec!["SENTINEL-renew-api-key", "SENTINEL-renew-key"],
            vec!["tenant-visible", "machine-visible"],
        ),
        (
            format!("{renew_resp:?} {renew_resp:#?}"),
            vec!["SENTINEL-renew-signature"],
            vec!["tenant-visible"],
        ),
        (
            format!("{status_resp:?} {status_resp:#?}"),
            vec!["SENTINEL-hardware-token"],
            vec!["tenant-visible", "active", "pro"],
        ),
    ];

    for (rendered, secrets, visible) in cases {
        for secret in secrets {
            assert!(
                !rendered.contains(secret),
                "Debug output leaked {secret}: {rendered}"
            );
        }
        assert!(
            rendered.contains("<redacted>"),
            "Debug output shows no redaction marker: {rendered}"
        );
        for field in visible {
            assert!(
                rendered.contains(field),
                "Debug output lost non-secret field {field}: {rendered}"
            );
        }
    }
}

#[test]
fn license_clients_start_from_the_hardened_builder() {
    // Every license door (ping, activate, renew, status, pause,
    // resume) plus CRL fetch and origin attestation starts from the
    // one hardened builder (`no_proxy` + `Policy::none()`); a bare
    // builder or plain client reappearing in any of them would
    // restore proxy honouring and redirect following for the bearer
    // api key and license-key/fingerprint bodies. Pinned on source
    // because reqwest exposes neither config at runtime and
    // env-proxy proof would race parallel tests; the redirect
    // behaviour itself is proven live below.
    let lib_src = include_str!("lib.rs");
    assert!(
        lib_src.contains(".no_proxy()"),
        "the hardened builder must not honour env/system proxies"
    );
    assert!(
        lib_src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the hardened builder must not follow redirects"
    );
    assert_eq!(
        lib_src.matches("reqwest::Client::builder()").count(),
        1,
        "lib.rs must build clients only through the hardened helper"
    );
    for (name, src) in [
        ("lib.rs", lib_src),
        ("crl.rs", include_str!("crl.rs")),
        ("attestation.rs", include_str!("attestation.rs")),
        ("desktop_link.rs", include_str!("desktop_link.rs")),
    ] {
        assert!(
            !src.contains("reqwest::Client::new()"),
            "{name} must not fall back to a plain Client::new()"
        );
        assert!(
            src.contains("hardened_http_client_builder()"),
            "{name} must use the hardened helper"
        );
    }
    for (name, src) in [
        ("crl.rs", include_str!("crl.rs")),
        ("attestation.rs", include_str!("attestation.rs")),
        ("desktop_link.rs", include_str!("desktop_link.rs")),
    ] {
        assert!(
            !src.contains("reqwest::Client::builder()"),
            "{name} must build clients only through the hardened helper"
        );
    }
}

/// A 307 from the configured license origin must not re-aim the
/// activation — bearer api key header and license-key body included —
/// at a second origin. reqwest follows redirects by default and
/// strips only its known sensitive headers cross-host; the
/// 307-preserved body would otherwise reach whatever origin the
/// first server names.
#[tokio::test]
async fn activate_does_not_follow_redirect_to_second_origin() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    async fn capture_once(listener: tokio::net::TcpListener, response: String) -> String {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            match sock.read(&mut chunk).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    let text = String::from_utf8_lossy(&buf);
                    if let Some(head_end) = text.find("\r\n\r\n") {
                        let len: usize = text[..head_end]
                            .lines()
                            .find_map(|l| {
                                l.to_ascii_lowercase()
                                    .strip_prefix("content-length:")
                                    .and_then(|v| v.trim().parse().ok())
                            })
                            .unwrap_or(0);
                        if buf.len() >= head_end + 4 + len {
                            break;
                        }
                    }
                }
            }
        }
        let _ = sock.write_all(response.as_bytes()).await;
        let _ = sock.shutdown().await;
        String::from_utf8_lossy(&buf).into_owned()
    }

    // Second origin: captures anything that reaches it, answering a
    // valid activation payload so a followed redirect would read as
    // success (in debug builds, where BOOTSTRAP_FREE verifies).
    let second = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let second_port = second.local_addr().unwrap().port();
    let second_body =
        r#"{"signed_payload":"{}","signature":"BOOTSTRAP_FREE","tenant_id":"t2","api_key":"ak2"}"#;
    let second_task = tokio::spawn(capture_once(
        second,
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
            second_body.len(),
            second_body
        ),
    ));

    // First origin: captures the activation, answers 307 to origin two.
    let first = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let first_port = first.local_addr().unwrap().port();
    let first_task = tokio::spawn(capture_once(
        first,
        format!(
            "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://127.0.0.1:{second_port}/api/v1/license/activate\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        ),
    ));

    let err = activate_license_at(
        &format!("http://127.0.0.1:{first_port}"),
        &activate_req(Some("admin-key-for-redirect-test")),
    )
    .await
    .unwrap_err();
    let first_request = first_task.await.unwrap();
    assert!(
        first_request
            .to_ascii_lowercase()
            .contains("authorization: bearer admin-key-for-redirect-test"),
        "activation must carry the api key to the configured origin: {first_request}"
    );
    assert!(
        first_request.contains("KEY-1"),
        "activation must carry its body to the configured origin: {first_request}"
    );
    assert!(
        err.to_string().contains("307"),
        "a redirect answer is not an activation: {err}"
    );
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(300), second_task)
            .await
            .is_err(),
        "the second origin must receive neither api key nor body"
    );
}

/// Not-yet-valid refusal: `starts_at` is "when the subscription
/// becomes active", but the verdict never parsed it, so a signed
/// payload whose period starts tomorrow (scheduled upgrade,
/// pre-issued renewal) already reported Valid today, and a clock
/// rolled back to before the period began still granted. The start
/// bound is judged as an instant (offset spellings of the same
/// moment answer alike) with the same five-minute clock-skew
/// tolerance the CRL freshness door allows, so a client clock a
/// little behind the server is not refused at activation. An empty
/// or unparseable `starts_at` carries no start bound — producers
/// sign an empty string for an unset record field — and the status
/// verdict governs, exactly as before.
#[test]
fn local_payload_verdict_refuses_not_yet_valid_starts_at() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-30T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let mk = |status: &str, starts_at: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: status.into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: starts_at.into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: "2027-02-13T00:00:00Z".into(),
        issued_at: "2026-12-29T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    // A period starting tomorrow grants nothing today, under either
    // grant-carrying status, and is not a debug-forgivable lapse.
    for status in ["active", "grace_period"] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(status, "2026-12-31T00:00:00Z"), now, 14);
        assert!(
            !active,
            "status {status} starting tomorrow must be inactive"
        );
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{status}");
        assert!(!forgivable, "{status}");
    }
    // The skew tolerance is a boundary, not a mood: exactly 300
    // seconds ahead still activates, 301 refuses — in Z spelling
    // and in an offset spelling of the same instants alike.
    for starts_at in ["2026-12-30T00:05:00Z", "2026-12-30T07:05:00+07:00"] {
        let (active, verdict, _, _) = local_payload_verdict(&mk("active", starts_at), now, 14);
        assert!(active, "starts_at {starts_at} is within skew tolerance");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{starts_at}");
    }
    for starts_at in ["2026-12-30T00:05:01Z", "2026-12-30T07:05:01+07:00"] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk("active", starts_at), now, 14);
        assert!(!active, "starts_at {starts_at} is past skew tolerance");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{starts_at}");
        assert!(!forgivable, "{starts_at}");
    }
    // Controls: a period already begun, and the empty/unparseable
    // producer shapes carrying no start bound, stay Valid.
    for starts_at in [
        "2026-12-01T00:00:00Z",
        "2026-12-30T00:00:00Z",
        "",
        "not-a-date",
    ] {
        let (active, verdict, _, _) = local_payload_verdict(&mk("active", starts_at), now, 14);
        assert!(active, "starts_at {starts_at:?} must not refuse");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{starts_at:?}");
    }
}

/// Future-`issued_at` refusal: every producer mints `issued_at` at
/// signing time (the admin grant path signs `starts_at`, itself
/// `now`), so a parseable `issued_at` beyond the five-minute
/// clock-skew tolerance means the local clock sits before the
/// payload was issued — a rolled-back clock replaying a re-signed
/// payload (renewal, resume, feature-grant refresh) inside its
/// period, or a payload that does not exist yet. The verdict never
/// parsed `issued_at`, so both reported Valid. Judged as an
/// instant with the same tolerance as `starts_at`/the CRL door; an
/// empty or unparseable value carries no issuance bound, mirroring
/// the `starts_at` producer shapes.
#[test]
fn local_payload_verdict_refuses_future_issued_at() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-30T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let mk = |status: &str, issued_at: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: status.into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-12-01T00:00:00Z".into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: "2027-02-13T00:00:00Z".into(),
        issued_at: issued_at.into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    // Issued tomorrow, period already begun: grants nothing today,
    // under either grant-carrying status, and is not a
    // debug-forgivable lapse.
    for status in ["active", "grace_period"] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(status, "2026-12-31T00:00:00Z"), now, 14);
        assert!(!active, "status {status} issued tomorrow must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{status}");
        assert!(!forgivable, "{status}");
    }
    // Issued after the period it claims to grant has ended, while
    // `now` is still inside that period: the issuance instant is
    // in the future, so the same refusal applies.
    let (active, verdict, _, forgivable) =
        local_payload_verdict(&mk("active", "2027-02-01T00:00:00Z"), now, 14);
    assert!(!active, "issued_at after expires_at must be inactive");
    assert_eq!(verdict, LocalPayloadVerdict::Expired);
    assert!(!forgivable);
    // The skew tolerance is a boundary, not a mood: exactly 300
    // seconds ahead still activates, 301 refuses — in Z spelling,
    // in an offset spelling of the same instants, and at
    // sub-second precision past the boundary alike.
    for issued_at in ["2026-12-30T00:05:00Z", "2026-12-30T07:05:00+07:00"] {
        let (active, verdict, _, _) = local_payload_verdict(&mk("active", issued_at), now, 14);
        assert!(active, "issued_at {issued_at} is within skew tolerance");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{issued_at}");
    }
    for issued_at in [
        "2026-12-30T00:05:01Z",
        "2026-12-30T07:05:01+07:00",
        "2026-12-30T00:05:00.500Z",
    ] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk("active", issued_at), now, 14);
        assert!(!active, "issued_at {issued_at} is past skew tolerance");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{issued_at}");
        assert!(!forgivable, "{issued_at}");
    }
    // Controls: issued in the past (including after `starts_at`,
    // the normal re-sign shape), and the empty/unparseable shapes
    // carrying no issuance bound, stay Valid.
    for issued_at in [
        "2026-12-01T00:00:00Z",
        "2026-12-30T00:00:00Z",
        "",
        "not-a-date",
    ] {
        let (active, verdict, _, _) = local_payload_verdict(&mk("active", issued_at), now, 14);
        assert!(active, "issued_at {issued_at:?} must not refuse");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{issued_at:?}");
    }
}

/// Exact-second boundaries of the expiry ladder: the paid window
/// is `[starts_at, expires_at)` and grace is
/// `[expires_at, expires_at + grace_days)`, so the expiry instant
/// itself is already grace (never Valid, never forgivable) and
/// the grace-deadline instant itself is already a plain,
/// debug-forgivable lapse. One second inside each bound keeps
/// the earlier verdict, under either grant-carrying status.
#[test]
fn local_payload_verdict_exact_second_expiry_boundaries() {
    let mk = |status: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: status.into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-12-01T00:00:00Z".into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: "2027-02-13T00:00:00Z".into(),
        issued_at: "2026-12-29T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    let at = |rfc3339: &str| {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    // One second before expiry: still the paid window.
    let (active, verdict, _, forgivable) =
        local_payload_verdict(&mk("active"), at("2027-01-29T23:59:59Z"), 14);
    assert!(active);
    assert_eq!(verdict, LocalPayloadVerdict::Valid);
    assert!(!forgivable);
    // The expiry instant itself: grace, under either status, and
    // not a forgivable lapse.
    for status in ["active", "grace_period"] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(status), at("2027-01-30T00:00:00Z"), 14);
        assert!(active, "{status} at expires_at is in grace");
        assert_eq!(verdict, LocalPayloadVerdict::GracePeriod, "{status}");
        assert!(!forgivable, "{status}");
    }
    // One second before the grace deadline (expires_at + 14d):
    // still grace.
    let (active, verdict, _, forgivable) =
        local_payload_verdict(&mk("active"), at("2027-02-12T23:59:59Z"), 14);
    assert!(active);
    assert_eq!(verdict, LocalPayloadVerdict::GracePeriod);
    assert!(!forgivable);
    // The grace-deadline instant itself: a plain date lapse.
    for status in ["active", "grace_period"] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(status), at("2027-02-13T00:00:00Z"), 14);
        assert!(!active, "{status} at grace deadline must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{status}");
        assert!(forgivable, "{status}");
    }
}

/// Status/malformed-date refusals of the verdict ladder (mutation
/// slice 2026-12-30): the date-boundary tests above never exercised
/// a non-granting status, so mutants that reported a paused /
/// canceled / revoked / expired / unknown / malformed-date payload
/// as active survived the whole crate suite. A server verdict of
/// inactive wins whatever the dates say, an unrecognised status is
/// inactive, and a malformed `expires_at` OR `grace_until` is
/// inactive — none of them a debug-forgivable lapse. Status
/// spelling is normalised (trim + case) before matching, and a
/// `grace_period` status inside the paid window still reports
/// GracePeriod, never Valid. An overflowing grace window fails
/// closed to the expiry instant instead of granting forever.
#[test]
fn local_payload_verdict_status_and_malformed_date_refusals() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-30T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let mk = |status: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: status.into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-12-01T00:00:00Z".into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: "2027-02-13T00:00:00Z".into(),
        issued_at: "2026-12-29T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    // Known inactive verdicts: inactive despite future dates, and
    // reported as that status — not as an unrecognised one.
    for status in ["paused", "canceled", "revoked", "expired"] {
        let (active, verdict, message, forgivable) = local_payload_verdict(&mk(status), now, 14);
        assert!(!active, "status {status} must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{status}");
        assert!(!forgivable, "{status}");
        let message = message.expect("inactive verdict carries a message");
        assert!(
            message.contains(status) && !message.contains("Unrecognized"),
            "status {status} must be reported as itself: {message}"
        );
    }
    // Unknown statuses fail closed the same way.
    for status in ["trialing", ""] {
        let (active, verdict, message, forgivable) = local_payload_verdict(&mk(status), now, 14);
        assert!(!active, "unknown status {status:?} must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{status:?}");
        assert!(!forgivable, "{status:?}");
        assert!(
            message
                .expect("unknown verdict carries a message")
                .contains("Unrecognized"),
            "{status:?}"
        );
    }
    // A malformed expiry OR grace date is inactive, never a
    // perpetual grace.
    for field in ["expires_at", "grace_until"] {
        let mut payload = mk("active");
        if field == "expires_at" {
            payload.expires_at = "not-a-date".into();
        } else {
            payload.grace_until = "not-a-date".into();
        }
        let (active, verdict, _, forgivable) = local_payload_verdict(&payload, now, 14);
        assert!(!active, "malformed {field} must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{field}");
        assert!(!forgivable, "{field}");
    }
    // Status spelling is normalised before matching.
    for status in [" Active ", "ACTIVE"] {
        let (active, verdict, _, _) = local_payload_verdict(&mk(status), now, 14);
        assert!(active, "status {status:?} must normalise to active");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{status:?}");
    }
    // `grace_period` inside the paid window is grace, never Valid.
    let (active, verdict, _, forgivable) = local_payload_verdict(&mk(" Grace_Period "), now, 14);
    assert!(active);
    assert_eq!(verdict, LocalPayloadVerdict::GracePeriod);
    assert!(!forgivable);
    // An absurd grace window that overflows the calendar fails
    // closed at the expiry instant: past expiry it is a plain
    // lapse, not grace until the end of time.
    let after_expiry = chrono::DateTime::parse_from_rfc3339("2027-02-01T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let (active, verdict, _, forgivable) =
        local_payload_verdict(&mk("active"), after_expiry, 1_000_000_000);
    assert!(!active, "overflowing grace window must fail closed");
    assert_eq!(verdict, LocalPayloadVerdict::Expired);
    assert!(forgivable);
}

/// Extreme `grace_days` must fail closed, never panic: the ladder
/// documents an overflowing grace window as a plain lapse at the
/// expiry instant, but that was only exercised at 1e9 days, where
/// the duration still constructs and the calendar addition is what
/// overflows. At the i64 extremes the duration construction itself
/// is out of range, so a caller handing the verdict an absurd
/// window (a corrupted tier table, a future caller deriving the
/// window from stored data) crashed the licence check instead of
/// answering Expired — a bricked store, not a refusal. Before
/// expiry the paid window still governs; past it, no grace.
#[test]
fn local_payload_verdict_extreme_grace_days_fail_closed_without_panic() {
    let mk = || SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: "active".into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-12-01T00:00:00Z".into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: "2027-02-13T00:00:00Z".into(),
        issued_at: "2026-12-29T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    let at = |rfc3339: &str| {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    for grace_days in [i64::MAX, i64::MIN] {
        // Inside the paid window the verdict is Valid whatever the
        // grace window claims.
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(), at("2026-12-30T00:00:00Z"), grace_days);
        assert!(active, "grace_days {grace_days} before expiry");
        assert_eq!(verdict, LocalPayloadVerdict::Valid, "{grace_days}");
        assert!(!forgivable, "{grace_days}");
        // Past expiry an unrepresentable window grants no grace:
        // a plain, debug-forgivable lapse, not grace forever and
        // not a panic.
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(), at("2027-02-01T00:00:00Z"), grace_days);
        assert!(!active, "grace_days {grace_days} past expiry");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{grace_days}");
        assert!(forgivable, "{grace_days}");
    }
}

/// The signed `grace_until` is the server's own statement of when
/// offline grace ends (the producer mints it as expiry plus the
/// tier window), so it must cap the locally recomputed tier
/// window: a payload signed with a shorter grace than the local
/// tier table grants — a shortened window, a table the server has
/// since tightened — must not keep granting paid-tier grace until
/// expiry + `grace_days`. The cap binds in both directions: a
/// signed grace longer than the tier window does not extend it,
/// and a signed grace ending at expiry grants no grace at all.
/// Judged as an instant, so offset spellings answer alike.
#[test]
fn local_payload_verdict_signed_grace_until_caps_tier_window() {
    let mk = |grace_until: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: "active".into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-12-01T00:00:00Z".into(),
        expires_at: "2027-01-30T00:00:00Z".into(),
        grace_until: grace_until.into(),
        issued_at: "2026-12-29T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: Default::default(),
    };
    let at = |rfc3339: &str| {
        chrono::DateTime::parse_from_rfc3339(rfc3339)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    // Signed grace ends 2027-02-02, three days after expiry, while
    // the tier window would run to 2027-02-13.
    let short = mk("2027-02-02T00:00:00Z");
    let (active, verdict, _, _) = local_payload_verdict(&short, at("2027-02-01T23:59:59Z"), 14);
    assert!(active, "inside the signed grace bound");
    assert_eq!(verdict, LocalPayloadVerdict::GracePeriod);
    for now in ["2027-02-02T00:00:00Z", "2027-02-10T00:00:00Z"] {
        let (active, verdict, message, forgivable) = local_payload_verdict(&short, at(now), 14);
        assert!(!active, "past signed grace_until at {now} must be inactive");
        assert_eq!(verdict, LocalPayloadVerdict::Expired, "{now}");
        assert!(forgivable, "{now}");
        assert!(
            message.expect("lapse message").contains("2027-02-02"),
            "message must name the signed grace deadline at {now}"
        );
    }
    // Offset spelling of the same signed instant caps alike.
    let offset = mk("2027-02-02T07:00:00+07:00");
    let (active, verdict, _, _) = local_payload_verdict(&offset, at("2027-02-02T00:00:00Z"), 14);
    assert!(!active, "offset-spelled signed grace bound must cap");
    assert_eq!(verdict, LocalPayloadVerdict::Expired);
    // A signed grace ending at expiry grants no grace at all.
    let none = mk("2027-01-30T00:00:00Z");
    let (active, verdict, _, forgivable) =
        local_payload_verdict(&none, at("2027-01-30T00:00:00Z"), 14);
    assert!(!active, "signed grace ending at expiry grants nothing");
    assert_eq!(verdict, LocalPayloadVerdict::Expired);
    assert!(forgivable);
    // The other direction: a signed grace longer than the tier
    // window does not extend past expiry + grace_days.
    let long = mk("2027-03-01T00:00:00Z");
    let (active, verdict, _, _) = local_payload_verdict(&long, at("2027-02-12T23:59:59Z"), 14);
    assert!(active, "inside the tier window");
    assert_eq!(verdict, LocalPayloadVerdict::GracePeriod);
    let (active, verdict, _, _) = local_payload_verdict(&long, at("2027-02-13T00:00:00Z"), 14);
    assert!(!active, "signed grace must not extend the tier window");
    assert_eq!(verdict, LocalPayloadVerdict::Expired);
}

/// Quota dual-name precedence (mutation slice 2026-12-30): when a
/// payload carries BOTH wire names with different values, the
/// primary `max_locations` wins on both response shapes, and a
/// status response carrying neither name resolves to 0 — mutants
/// swapping the precedence or defaulting the status shape to 1
/// survived because every fixture carried at most one name.
#[test]
fn effective_max_locations_primary_name_wins_on_both_shapes() {
    let payload: SignedSubscriptionPayload = serde_json::from_str(
        r#"{"tenant_id":"t","tier_key":"pro","status":"active","max_locations":7,"max_stores":5,"starts_at":"a","expires_at":"b","grace_until":"c","issued_at":"d"}"#,
    )
    .unwrap();
    assert_eq!(payload.effective_max_locations(), 7);

    let status: LicenseStatusResponse = serde_json::from_str(
        r#"{"tenant_id":"t","status":"active","tier":"pro","active":true,"max_locations":7,"max_stores":5}"#,
    )
    .unwrap();
    assert_eq!(status.effective_max_locations(), 7);

    let status: LicenseStatusResponse =
        serde_json::from_str(r#"{"tenant_id":"t","status":"active","tier":"free","active":true}"#)
            .unwrap();
    assert_eq!(status.effective_max_locations(), 0);
}

/// Signed-payload tenant binding (replay refusal): signature
/// verification proves the server signed *some* payload, not that
/// the payload names the tenant it is about to be stored under.
/// A genuine signed payload for another tenant — replayed by a
/// hijacked origin, or returned by a server fault — verified
/// cleanly on both doors, so renew overwrote the local
/// subscription with a foreign tenant's tier/quota/expiry while
/// the stored tenant id and api_key stayed ours, and activate
/// mixed an unsigned response `tenant_id` with a payload naming
/// someone else. The payload must parse and name exactly the
/// tenant the door is binding: the request tenant on renew
/// (producer: renew.go signs `TenantID: req.TenantID`), the
/// response tenant on activate, non-empty on both.
#[tokio::test]
async fn activate_and_renew_refuse_payload_naming_another_tenant() {
    fn payload_for(tenant_id: &str) -> String {
        serde_json::json!({
            "tenant_id": tenant_id,
            "tier_key": "enterprise",
            "status": "active",
            "starts_at": "2026-12-01T00:00:00Z",
            "expires_at": "2029-12-01T00:00:00Z",
            "grace_until": "2030-01-30T00:00:00Z",
            "issued_at": "2026-12-31T00:00:00Z",
        })
        .to_string()
    }
    fn activate_body(payload_tenant: &str, response_tenant: &str) -> String {
        serde_json::json!({
            "signed_payload": payload_for(payload_tenant),
            "signature": "BOOTSTRAP_FREE",
            "tenant_id": response_tenant,
            "api_key": "ak1",
        })
        .to_string()
    }
    fn renew_body(payload_tenant: &str) -> String {
        serde_json::json!({
            "signed_payload": payload_for(payload_tenant),
            "signature": "BOOTSTRAP_FREE",
        })
        .to_string()
    }
    let stub = stub_server(vec![
        (200, renew_body("other-tenant")),
        (200, renew_body("t1")),
        (
            200,
            serde_json::json!({"signed_payload": "{}", "signature": "BOOTSTRAP_FREE"}).to_string(),
        ),
        (200, activate_body("other-tenant", "t1")),
        (200, activate_body("t1", "t1")),
        (200, activate_body("", "")),
        (200, activate_body(" t1 ", " t1 ")),
        (200, activate_body("   ", "   ")),
    ])
    .await;
    let renew = RenewLicenseRequest {
        tenant_id: "t1".into(),
        api_key: "ak1".into(),
        key: "KEY-2".into(),
        machine_id: "machine-1".into(),
    };
    // Foreign payload on renew: refused as a binding failure, in
    // every profile (release refuses the sentinel even earlier).
    let err = renew_license_at(&stub.base, &renew).await.unwrap_err();
    assert!(
        matches!(err, LicenseError::InvalidSubscriptionSignature(_)),
        "foreign renew payload must refuse: {err:?}"
    );
    // The matching payload still renews (debug sentinel path).
    #[cfg(debug_assertions)]
    assert!(renew_license_at(&stub.base, &renew).await.is_ok());
    #[cfg(not(debug_assertions))]
    assert!(renew_license_at(&stub.base, &renew).await.is_err());
    // An unparseable payload names no tenant: refused at the door,
    // not stored for a later parse to trip over.
    assert!(renew_license_at(&stub.base, &renew).await.is_err());
    // Foreign payload on activate: unsigned response tenant and
    // signed payload tenant disagree, so neither is trusted.
    let err = activate_license_at(&stub.base, &activate_req(None))
        .await
        .unwrap_err();
    assert!(
        matches!(err, LicenseError::InvalidSubscriptionSignature(_)),
        "foreign activate payload must refuse: {err:?}"
    );
    #[cfg(debug_assertions)]
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_ok()
    );
    #[cfg(not(debug_assertions))]
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_err()
    );
    // Empty tenant on both sides is not a binding.
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_err()
    );
    // Nor is a padded or blank-spaces tenant, even when the signed
    // payload and the response agree verbatim: tenant ids are
    // canonical identities (foundation::identity), never trimmed
    // into the tenant they almost name.
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_err()
    );
    assert!(
        activate_license_at(&stub.base, &activate_req(None))
            .await
            .is_err()
    );
    stub.task.abort();
}
