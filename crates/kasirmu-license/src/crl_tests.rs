//! Unit tests for crl (super).

use super::*;
use rsa::PrivateKey;
use rsa::pkcs8::{EncodePublicKey, LineEnding};
use rsa::signature::{SignatureEncoding, Signer};

fn keypair() -> (PrivateKey, String) {
    let mut rng = rand::rng();
    let private_key = PrivateKey::new(&mut rng, 2048).expect("test RSA key");
    let public_pem = private_key
        .to_public_key()
        .to_public_key_pem(LineEnding::LF)
        .expect("export public PEM");
    (private_key, public_pem)
}

fn sign(key: &PrivateKey, payload: &str) -> String {
    let signing_key = rsa::pkcs1v15::SigningKey::<Sha256>::new(key.clone());
    base64::engine::general_purpose::STANDARD
        .encode(signing_key.sign(payload.as_bytes()).to_bytes())
}

fn payload() -> CrlPayload {
    CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-01-01T00:00:00Z".into(),
        entries: vec![
            CrlEntry {
                key: "KEY-REVOKED".into(),
                key_hash: String::default(),
                tenant_id: Some("t9".into()),
                revoked_at: "2026-01-01T00:00:00Z".into(),
                reason: None,
            },
            CrlEntry {
                key: String::default(),
                key_hash: hex::encode(<Sha256 as sha2::Digest>::digest(b"KEY-HASHED")),
                tenant_id: None,
                revoked_at: "2026-01-01T00:00:00Z".into(),
                reason: Some("chargeback".into()),
            },
        ],
        revoked_tenants: vec!["tenant-bad".into()],
        revoked_devices: vec!["machine-bad".into()],
    }
}

#[test]
fn revocation_membership_every_arm() {
    let crl = payload();
    assert!(is_revoked_in_crl_payload(
        &crl,
        None,
        Some("tenant-bad"),
        None
    ));
    assert!(is_revoked_in_crl_payload(
        &crl,
        None,
        None,
        Some("machine-bad")
    ));
    assert!(is_revoked_in_crl_payload(
        &crl,
        Some("KEY-REVOKED"),
        None,
        None
    ));
    // Hashed entry matches by digest, never needing the cleartext stored.
    assert!(is_revoked_in_crl_payload(
        &crl,
        Some("KEY-HASHED"),
        None,
        None
    ));
    assert!(!is_revoked_in_crl_payload(
        &crl,
        Some("KEY-GOOD"),
        Some("t1"),
        Some("m1")
    ));
    assert!(!is_revoked_in_crl_payload(&crl, None, None, None));
    // Empty key/hash entries must not make the empty string revoked.
    assert!(!is_revoked_in_crl_payload(&crl, Some(""), None, None));
}

#[test]
fn parsed_cache_round_trip_and_miss() {
    let crl = payload();
    let json = serde_json::to_string(&crl).unwrap();
    store_parsed_crl_cache(json.clone(), Arc::new(ParsedCrlSets::from(&crl)));
    let hit = parsed_crl_cache_for(&json).expect("cache hit");
    assert!(hit.is_revoked(Some("KEY-REVOKED"), None, None));
    assert!(parsed_crl_cache_for("{\"different\":true}").is_none());
}

#[test]
fn crl_signature_verifies_and_refuses_every_forgery_shape() {
    let (key, pem) = keypair();
    let json = serde_json::to_string(&payload()).unwrap();
    let sig = sign(&key, &json);
    let verified = verify_crl_signature_with_pem(&json, &sig, &pem).unwrap();
    // Hash-only serialisation: the legacy cleartext entry verifies and
    // revokes (derived digest) but its key never round-trips.
    let mut expected = payload();
    expected.entries[0].key = String::default();
    assert_eq!(verified, expected);

    // Tampered payload under a genuine signature.
    let tampered = json.replace("tenant-bad", "tenant-good");
    assert!(matches!(
        verify_crl_signature_with_pem(&tampered, &sig, &pem),
        Err(LicenseError::InvalidSubscriptionSignature(_))
    ));
    // Not base64, base64 of the wrong length, garbage PEM.
    assert!(verify_crl_signature_with_pem(&json, "!!!", &pem).is_err());
    let short = base64::engine::general_purpose::STANDARD.encode([7_u8; 16]);
    assert!(verify_crl_signature_with_pem(&json, &short, &pem).is_err());
    assert!(verify_crl_signature_with_pem(&json, &sig, "not a pem").is_err());
    // Genuinely signed but not a CRL payload: signature passes, parse refuses.
    let not_json_sig = sign(&key, "hello");
    assert!(matches!(
        verify_crl_signature_with_pem("hello", &not_json_sig, &pem),
        Err(LicenseError::Internal(_))
    ));
    // The embedded-key door refuses a signature from a foreign key.
    assert!(verify_crl_signature(&json, &sig).is_err());
}

#[test]
fn license_signature_refusal_arms_and_embedded_key() {
    assert!(load_public_key().is_ok());
    assert!(matches!(
        verify_license_signature("{}", "!!!"),
        Err(LicenseError::InvalidSubscriptionSignature(_))
    ));
    let short = base64::engine::general_purpose::STANDARD.encode([7_u8; 16]);
    assert!(verify_license_signature("{}", &short).is_err());
    // Right length, wrong signature: reaches RSA verification and fails there.
    let wrong = base64::engine::general_purpose::STANDARD.encode([7_u8; 256]);
    assert!(verify_license_signature("{}", &wrong).is_err());
}

#[tokio::test]
async fn fetch_crl_success_error_and_transport() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let request_lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let captured = std::sync::Arc::clone(&request_lines);
    let task = tokio::spawn(async move {
        for (status, body) in [
            (200, r#"{"payload":"{}","signature":"c2ln"}"#.to_string()),
            (500, "db down".to_string()),
            (200, "not json".to_string()),
        ] {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&chunk[..n]),
                }
            }
            let request = String::from_utf8_lossy(&buf);
            captured
                .lock()
                .unwrap()
                .push(request.lines().next().unwrap_or_default().to_string());
            let resp = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    let fetched = fetch_license_crl(Some(&format!("{base}/"))).await.unwrap();
    assert_eq!(fetched.signature, "c2ln");
    let err = fetch_license_crl(Some(&base)).await.unwrap_err();
    assert!(err.to_string().contains("500"), "{err}");
    assert!(fetch_license_crl(Some(&base)).await.is_err());
    task.abort();
    // Every fetch is a GET of the CRL path exactly; the trailing slash
    // on the first base URL must not double the path separator.
    assert_eq!(
        request_lines.lock().unwrap().as_slice(),
        ["GET /api/v1/license/crl HTTP/1.1"; 3]
    );

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead = format!("http://{}", listener.local_addr().unwrap());
    drop(listener); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert!(fetch_license_crl(Some(&dead)).await.is_err());
}

#[test]
fn crl_hash_only_payload_parses_and_old_cleartext_still_revokes() {
    // New server shape: no cleartext key field at all. The client must
    // parse it (key defaults) and match by digest.
    let hash = hex::encode(<Sha256 as sha2::Digest>::digest(b"KEY-HASH-ONLY"));
    let json = format!(
        r#"{{"issuer":"kasir.mu","issued_at":"2026-01-01T00:00:00Z","entries":[{{"key_hash":"{hash}","revoked_at":"2026-01-01T00:00:00Z"}}],"revoked_tenants":[],"revoked_devices":[]}}"#
    );
    let parsed: CrlPayload = serde_json::from_str(&json).expect("hash-only CRL parses");
    assert!(is_revoked_in_crl_payload(
        &parsed,
        Some("KEY-HASH-ONLY"),
        None,
        None
    ));
    assert!(!is_revoked_in_crl_payload(
        &parsed,
        Some("KEY-GOOD"),
        None,
        None
    ));
    // Re-serialising (the local cache write) must not re-emit cleartext.
    let cached = serde_json::to_string(&parsed).unwrap();
    assert!(
        !cached.contains("\"key\":"),
        "cached CRL re-emits key field: {cached}"
    );
    assert!(!cached.contains("KEY-HASH-ONLY"));

    // Old server shape: cleartext present, hash absent. Still parses and
    // still revokes (derived digest), but never round-trips cleartext.
    let old = r#"{"issuer":"kasir.mu","issued_at":"2026-01-01T00:00:00Z","entries":[{"key":"KEY-OLD","key_hash":"","revoked_at":"2026-01-01T00:00:00Z"}],"revoked_tenants":[],"revoked_devices":[]}"#;
    let parsed_old: CrlPayload = serde_json::from_str(old).expect("old CRL parses");
    assert!(is_revoked_in_crl_payload(
        &parsed_old,
        Some("KEY-OLD"),
        None,
        None
    ));
    let cached_old = serde_json::to_string(&parsed_old).unwrap();
    assert!(
        !cached_old.contains("KEY-OLD"),
        "old cleartext must not round-trip: {cached_old}"
    );
}

/// Neither the CRL signature nor the raw payload may print through Debug:
/// a legacy payload embeds cleartext revoked keys, so the payload is
/// secret-bearing until every issuer is hash-only. This is the one
/// secret-bearing Debug impl the lib.rs redaction pin does not reach,
/// because it lives in this module.
#[test]
fn crl_response_debug_redacts_signature_and_payload() {
    let response = CrlResponse {
        payload: "{\"issuer\":\"kasir.mu\"}".into(),
        signature: "SENTINEL-crl-signature".into(),
    };
    for rendered in [format!("{response:?}"), format!("{response:#?}")] {
        assert!(
            !rendered.contains("SENTINEL-crl-signature"),
            "Debug output leaked the CRL signature: {rendered}"
        );
        assert!(
            rendered.contains("<redacted>"),
            "Debug output shows no redaction marker: {rendered}"
        );
        assert!(
            !rendered.contains("kasir.mu"),
            "Debug output leaked the raw payload: {rendered}"
        );
    }
}

/// The explicit-PEM licence door (ADR-81) is what core's subscription
/// verification calls with a caller-held key, yet in this crate it was
/// only ever driven through the embedded key. Pin the non-embedded arm:
/// a genuine signature verifies, and every forgery shape refuses —
/// including a whitespace-only payload change, because the signature
/// covers the payload exactly as passed (no canonicalisation).
#[test]
fn license_signature_with_explicit_pem_verifies_and_refuses_forgeries() {
    let (key, pem) = keypair();
    let payload = r#"{"tenant_id":"t1","tier":"pro"}"#;
    let sig = sign(&key, payload);
    assert!(verify_license_signature_with_pem(payload, &sig, &pem).is_ok());

    // Tampered tier under a genuine signature.
    let tampered = payload.replace("pro", "premium");
    assert!(matches!(
        verify_license_signature_with_pem(&tampered, &sig, &pem),
        Err(LicenseError::InvalidSubscriptionSignature(_))
    ));
    // Same JSON, different bytes: no canonicalisation before verifying.
    let respaced = r#"{ "tenant_id": "t1", "tier": "pro" }"#;
    assert!(verify_license_signature_with_pem(respaced, &sig, &pem).is_err());
    // A signature from a foreign key does not verify under this PEM, and
    // this signature does not verify under a foreign PEM.
    let (foreign_key, foreign_pem) = keypair();
    let foreign_sig = sign(&foreign_key, payload);
    assert!(verify_license_signature_with_pem(payload, &foreign_sig, &pem).is_err());
    assert!(verify_license_signature_with_pem(payload, &sig, &foreign_pem).is_err());
    // Garbage PEM refuses rather than falling back to the embedded key.
    assert!(verify_license_signature_with_pem(payload, &sig, "not a pem").is_err());
    // The debug BOOTSTRAP_FREE sentinel is not honoured on this door.
    assert!(verify_license_signature_with_pem(payload, "BOOTSTRAP_FREE", &pem).is_err());
}

#[test]
fn crl_cache_decision_future_same_second_and_unparseable() {
    let cached = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec!["tenant-a".into()],
        revoked_devices: vec![],
    };
    let mut incoming = cached.clone();
    incoming.revoked_tenants = vec!["tenant-b".into()];
    // 2027-01-15, after every non-future issued_at below.
    let now = 1_800_000_000i64;
    // Same instant: union, stored — a same-second replay cannot drop
    // tenant-a, and tenant-b lands.
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-a", "tenant-b"]);
    // Older: cached wins, nothing stored.
    incoming.issued_at = "2026-09-22T06:59:59Z".into();
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(!store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-a"]);
    // Future-dated: union enforced now, never cached as the floor.
    incoming.issued_at = "2027-06-01T00:00:00Z".into();
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(!store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-a", "tenant-b"]);
    // Unparseable issued_at: same enforce-but-do-not-cache answer,
    // with and without a cache.
    incoming.issued_at = "not-a-date".into();
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(!store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-a", "tenant-b"]);
    let (effective, store) = crl_cache_decision(None, &incoming, now);
    assert!(!store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-b"]);
    // Genuinely newer: replaces, so un-revocation still lands.
    incoming.issued_at = "2026-09-22T07:00:01Z".into();
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-b"]);
}

/// Merging is the monotone union behind the same-instant and
/// future-dated cache decisions: it must keep every revocation either
/// list named (hash entries and legacy cleartext entries alike),
/// dedupe only true repeats, and keep the base issuer/issued_at.
/// Legacy entries carry an empty `key_hash`, so deduping on that field
/// alone collapses distinct cleartext revocations into one.
#[test]
fn merge_crl_payloads_keeps_every_revocation_and_dedupes_repeats() {
    let hash_a = hex::encode(<Sha256 as sha2::Digest>::digest(b"KEY-HASH-A"));
    let hash_b = hex::encode(<Sha256 as sha2::Digest>::digest(b"KEY-HASH-B"));
    let entry = |key: &str, key_hash: &str| CrlEntry {
        key: key.into(),
        key_hash: key_hash.into(),
        tenant_id: None,
        revoked_at: "2026-01-01T00:00:00Z".into(),
        reason: None,
    };
    let base = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-01-01T00:00:00Z".into(),
        entries: vec![entry("", &hash_a), entry("KEY-LEGACY-A", "")],
        revoked_tenants: vec!["tenant-a".into(), "tenant-shared".into()],
        revoked_devices: vec!["device-a".into()],
    };
    let other = CrlPayload {
        issuer: "other".into(),
        issued_at: "2026-01-02T00:00:00Z".into(),
        entries: vec![
            // True repeats: same hash, same legacy key, and the legacy
            // cleartext form of a hash the base already names.
            entry("", &hash_a),
            entry("KEY-LEGACY-A", ""),
            entry("KEY-HASH-A", ""),
            // Distinct revocations that must survive the union.
            entry("", &hash_b),
            entry("KEY-LEGACY-B", ""),
        ],
        revoked_tenants: vec!["tenant-shared".into(), "tenant-b".into()],
        revoked_devices: vec!["device-b".into(), "device-a".into()],
    };

    let merged = merge_crl_payloads(&base, &other);

    assert_eq!(merged.issuer, "kasir.mu");
    assert_eq!(merged.issued_at, "2026-01-01T00:00:00Z");
    assert_eq!(
        merged
            .entries
            .iter()
            .map(|e| (e.key.as_str(), e.key_hash.as_str()))
            .collect::<Vec<_>>(),
        vec![
            ("", hash_a.as_str()),
            ("KEY-LEGACY-A", ""),
            ("", hash_b.as_str()),
            ("KEY-LEGACY-B", ""),
        ]
    );
    for key in ["KEY-HASH-A", "KEY-HASH-B", "KEY-LEGACY-A", "KEY-LEGACY-B"] {
        assert!(
            is_revoked_in_crl_payload(&merged, Some(key), None, None),
            "{key} lost in merge"
        );
    }
    assert_eq!(
        merged.revoked_tenants,
        vec!["tenant-a", "tenant-shared", "tenant-b"]
    );
    assert_eq!(merged.revoked_devices, vec!["device-a", "device-b"]);
}

/// The future-skew tolerance is a boundary, not a mood: a CRL issued
/// exactly 300 seconds (`CRL_FUTURE_SKEW_TOLERANCE_SECS`) ahead of the local clock
/// is still cacheable, one second further is enforced-but-never-
/// cached, and a CRL issued right now is ordinary. Pinning all three
/// fixes the tolerance value and the comparison direction together.
#[test]
fn crl_cache_decision_future_skew_boundary_is_exact() {
    let now = 1_800_000_000i64;
    let at = |offset: i64| CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: chrono::DateTime::from_timestamp(now + offset, 0)
            .expect("timestamp in range")
            .to_rfc3339(),
        entries: vec![],
        revoked_tenants: vec!["tenant-b".into()],
        revoked_devices: vec![],
    };

    for offset in [0, 300] {
        let incoming = at(offset);
        let (effective, store) = crl_cache_decision(None, &incoming, now);
        assert!(store, "issued_at now+{offset}s must be cacheable");
        assert_eq!(effective, incoming);
    }

    let incoming = at(301);
    let (effective, store) = crl_cache_decision(None, &incoming, now);
    assert!(!store, "one second past the tolerance must not cache");
    // Enforced for this call even though it may not become the floor.
    assert_eq!(effective.revoked_tenants, vec!["tenant-b"]);
}

/// The signed payload's list fields are optional on the wire (an
/// issuer with nothing revoked may omit them), and an entry's absent
/// tenant/reason stay absent when the payload is re-serialised for
/// the local cache — never explicit nulls a stricter reader refuses.
#[test]
fn crl_payload_omitted_lists_default_and_none_fields_stay_omitted() {
    let parsed: CrlPayload =
        serde_json::from_str(r#"{"issuer":"kasir.mu","issued_at":"2026-01-01T00:00:00Z"}"#)
            .expect("payload with omitted lists parses");
    assert!(parsed.entries.is_empty());
    assert!(parsed.revoked_tenants.is_empty());
    assert!(parsed.revoked_devices.is_empty());
    assert!(!is_revoked_in_crl_payload(
        &parsed,
        Some("KEY-GOOD"),
        Some("tenant-good"),
        Some("device-good")
    ));

    let entry = CrlEntry {
        key: String::default(),
        key_hash: "abc123".into(),
        tenant_id: None,
        revoked_at: "2026-01-01T00:00:00Z".into(),
        reason: None,
    };
    let json = serde_json::to_string(&entry).unwrap();
    assert!(
        !json.contains("tenant_id"),
        "null tenant_id emitted: {json}"
    );
    assert!(!json.contains("reason"), "null reason emitted: {json}");
    let round_tripped: CrlEntry = serde_json::from_str(&json).unwrap();
    assert_eq!(round_tripped, entry);
}

/// A legacy entry may omit `key_hash` entirely, not merely send it
/// empty: the cleartext is present and the digest is derived from
/// it. Refusing the whole signed payload over the absent field
/// would drop every revocation the list carries.
#[test]
fn crl_legacy_entry_without_key_hash_field_still_revokes() {
    let json = r#"{"issuer":"kasir.mu","issued_at":"2026-01-01T00:00:00Z","entries":[{"key":"KEY-LEGACY-ONLY","revoked_at":"2026-01-01T00:00:00Z"}]}"#;
    let parsed: CrlPayload = serde_json::from_str(json).expect("legacy entry parses");
    assert!(is_revoked_in_crl_payload(
        &parsed,
        Some("KEY-LEGACY-ONLY"),
        None,
        None
    ));
    assert!(
        !serde_json::to_string(&parsed)
            .unwrap()
            .contains("KEY-LEGACY-ONLY")
    );
}

/// A cached list that cannot prove it is a sane freshness floor —
/// future-dated beyond the skew tolerance, or carrying an
/// unparseable `issued_at` — must neither starve genuine lists nor
/// drop the revocations it names. The incoming-side guard refuses
/// to STORE a future-dated list, but a floor can still become
/// future-dated after storage: a server clock briefly stepped
/// forward mints one, a terminal whose clock was forward with it
/// (or an older build without the guard) stores it, and once both
/// clocks are corrected every genuine list is "older than the
/// cache", so new revocations are neither enforced nor stored
/// until real time passes the poisoned instant. The decision
/// therefore judges the cached side too: enforce the union for
/// this call (revocation stays monotone, a replayed old list
/// cannot un-revoke through this door either) and store that
/// union under the incoming list's sane `issued_at`, so the next
/// genuine list replaces it normally and un-revocation lands then.
#[test]
fn crl_cache_decision_unusable_cached_floor_neither_starves_nor_drops() {
    // 2027-01-15, after every sane issued_at below.
    let now = 1_800_000_000i64;
    let incoming = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-09-22T07:00:00Z".into(),
        entries: vec![],
        revoked_tenants: vec!["tenant-b".into()],
        revoked_devices: vec![],
    };
    for cached_issued_at in ["2027-06-01T00:00:00Z", "not-a-date"] {
        let cached = CrlPayload {
            issuer: "kasir.mu".into(),
            issued_at: cached_issued_at.into(),
            entries: vec![],
            revoked_tenants: vec!["tenant-a".into()],
            revoked_devices: vec![],
        };
        let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
        assert!(
            store,
            "cached issued_at {cached_issued_at:?} must not starve the genuine list"
        );
        assert_eq!(
            effective.issued_at, incoming.issued_at,
            "stored floor must carry the sane incoming instant"
        );
        for tenant in ["tenant-a", "tenant-b"] {
            assert!(
                is_revoked_in_crl_payload(&effective, None, Some(tenant), None),
                "{tenant} lost against cached issued_at {cached_issued_at:?}"
            );
        }
        // The stored union is an ordinary floor afterwards: the
        // next genuinely newer list replaces it, so un-revocation
        // of a name only the poisoned cache carried still lands.
        let mut next = incoming.clone();
        next.issued_at = "2026-09-22T07:00:01Z".into();
        let (effective, store) = crl_cache_decision(Some(&effective), &next, now);
        assert!(store);
        assert_eq!(effective.revoked_tenants, vec!["tenant-b"]);
    }
    // Control: a cached floor future-dated only within the skew
    // tolerance is still a floor — an older incoming list enforces
    // the cache and stores nothing, exactly as before.
    let cached = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: chrono::DateTime::from_timestamp(now + 300, 0)
            .expect("timestamp in range")
            .to_rfc3339(),
        entries: vec![],
        revoked_tenants: vec!["tenant-a".into()],
        revoked_devices: vec![],
    };
    let (effective, store) = crl_cache_decision(Some(&cached), &incoming, now);
    assert!(!store);
    assert_eq!(effective.revoked_tenants, vec!["tenant-a"]);
}

#[test]
fn crl_debug_never_prints_legacy_cleartext_key_or_payload() {
    // Legacy entries carry the revoked licence key in cleartext in
    // `key` (hash-only on the wire and in cache). A stray `{:?}` on
    // the entry, its payload, or the raw response payload string
    // must not put that key into a log line.
    let entry = CrlEntry {
        key: "LEGACY-CLEARTEXT-KEY".into(),
        key_hash: "abc123hash".into(),
        tenant_id: Some("t9".into()),
        revoked_at: "2026-01-01T00:00:00Z".into(),
        reason: None,
    };
    let debug = format!("{entry:?}");
    assert!(
        !debug.contains("LEGACY-CLEARTEXT-KEY"),
        "CrlEntry Debug leaked the cleartext key: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(
        debug.contains("abc123hash"),
        "key_hash is the public handle and stays: {debug}"
    );

    let payload = CrlPayload {
        issuer: "kasir.mu".into(),
        issued_at: "2026-01-01T00:00:00Z".into(),
        entries: vec![entry],
        revoked_tenants: vec![],
        revoked_devices: vec![],
    };
    let debug = format!("{payload:?}");
    assert!(
        !debug.contains("LEGACY-CLEARTEXT-KEY"),
        "CrlPayload Debug leaked the cleartext key: {debug}"
    );

    let response = CrlResponse {
        payload: "{\"entries\":[{\"key\":\"LEGACY-CLEARTEXT-KEY\"}]}".into(),
        signature: "sig".into(),
    };
    let debug = format!("{response:?}");
    assert!(
        !debug.contains("LEGACY-CLEARTEXT-KEY"),
        "CrlResponse Debug leaked the raw payload: {debug}"
    );
}
