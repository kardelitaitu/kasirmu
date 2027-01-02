//! ADR-88 D3 / Slice 3 lane B pins for the LAN TLS identity.
//!
//! The refusal paths are the point: a corrupt, half-written, expired or
//! name-mismatched identity must fail closed with the stored rows
//! untouched — never silently regenerate over an identity integrators
//! may already have pinned, and never serve a certificate a client
//! would be trained to click past.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use chrono::{Duration, Utc};

use super::*;

fn bind() -> IpAddr {
    IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50))
}

fn stored_rows(conn: &rusqlite::Connection) -> (Option<String>, Option<String>) {
    (
        kasirmu_core::Settings::get(conn, SETTINGS_LAN_TLS_CERT).unwrap(),
        kasirmu_core::Settings::get(conn, SETTINGS_LAN_TLS_KEY).unwrap(),
    )
}

#[test]
fn generate_persist_and_reload_yield_the_same_fingerprint() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert_eq!(stored_rows(&conn), (None, None), "fresh DB has no identity");

    let created = load_or_create_identity(&conn, bind()).unwrap();
    let (cert_row, key_row) = stored_rows(&conn);
    assert!(cert_row.is_some(), "certificate row persisted");
    assert!(key_row.is_some(), "sealed key row persisted");

    let reloaded = load_or_create_identity(&conn, bind()).unwrap();
    assert_eq!(
        created.fingerprint_sha256(),
        reloaded.fingerprint_sha256(),
        "reload must present the pinned identity, not a fresh one"
    );
    assert_eq!(created.cert_pem(), reloaded.cert_pem());
    assert_eq!(
        stored_rows(&conn),
        (cert_row, key_row),
        "a clean reload writes nothing"
    );
}

#[test]
fn generated_certificate_sans_are_exactly_the_bind_ip_and_local_name() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();

    // The stored row is leaf block then anchor block; the leaf
    // carries the SANs, the exported anchor carries none.
    let (cert_row, _) = stored_rows(&conn);
    let blocks =
        pem_blocks_to_der(&cert_row.expect("cert row"), "CERTIFICATE").expect("chain row decodes");
    assert_eq!(blocks.len(), 2, "leaf + anchor chain");
    assert_eq!(
        identity.cert_pem(),
        blocks[1].0,
        "the export is the anchor block, not the leaf"
    );
    let parsed = parse_certificate_der(&blocks[0].1).expect("generated leaf parses");
    let anchor = parse_certificate_der(&blocks[1].1).expect("generated anchor parses");
    assert!(
        anchor.sans.is_empty(),
        "anchor names no host: {:?}",
        anchor.sans
    );
    assert_eq!(
        parsed.sans,
        vec![
            SubjectAltName::Ip(bind()),
            SubjectAltName::Dns("kasirmu.local".to_string()),
        ],
        "SANs are exactly the bind IP and kasirmu.local — no store or tenant identity"
    );

    let now = Utc::now();
    assert!(identity.not_before() <= now, "valid from generation");
    let validity_days = (identity.not_after() - identity.not_before()).num_days();
    assert!(
        (5 * 365 - 2..=5 * 366).contains(&validity_days),
        "five-year validity, got {validity_days} days"
    );
    assert_eq!(parsed.not_after, identity.not_after());
}

#[test]
fn ipv6_unique_local_bind_generates_an_identity() {
    let conn = kasirmu_core::migrations::fresh_db();
    let ula: IpAddr = "fd12:3456::50".parse().unwrap();
    let identity = load_or_create_identity(&conn, ula).unwrap();
    let (cert_row, _) = stored_rows(&conn);
    let blocks = pem_blocks_to_der(&cert_row.expect("cert row"), "CERTIFICATE").unwrap();
    let parsed = parse_certificate_der(&blocks[0].1).unwrap();
    assert_eq!(
        parsed.sans,
        vec![
            SubjectAltName::Ip(ula),
            SubjectAltName::Dns("kasirmu.local".to_string()),
        ]
    );
    // And it reloads under the same bind.
    let reloaded = load_or_create_identity(&conn, ula).unwrap();
    assert_eq!(identity.fingerprint_sha256(), reloaded.fingerprint_sha256());
}

#[test]
fn rotation_changes_the_fingerprint_and_replaces_the_sealed_key() {
    let conn = kasirmu_core::migrations::fresh_db();
    let before = load_or_create_identity(&conn, bind()).unwrap();
    let (_, old_key_row) = stored_rows(&conn);

    let after = rotate_identity(&conn, bind()).unwrap();
    assert_ne!(
        before.fingerprint_sha256(),
        after.fingerprint_sha256(),
        "rotation is a fresh keypair, so pinned integrators see a new fingerprint"
    );
    let (_, new_key_row) = stored_rows(&conn);
    assert_ne!(
        old_key_row, new_key_row,
        "old sealed key is gone from the DB"
    );

    let reloaded = load_or_create_identity(&conn, bind()).unwrap();
    assert_eq!(after.fingerprint_sha256(), reloaded.fingerprint_sha256());
}

#[test]
fn cert_pem_export_contains_a_certificate_and_no_key_material() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();
    let pem = identity.cert_pem();
    assert!(pem.contains("-----BEGIN CERTIFICATE-----"));
    assert!(pem.contains("-----END CERTIFICATE-----"));
    assert!(
        !pem.contains("PRIVATE KEY"),
        "the exportable PEM is public material only"
    );
}

#[test]
fn stored_key_row_is_sealed_ciphertext_not_a_pem() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    let (_, key_row) = stored_rows(&conn);
    let key_row = key_row.expect("key row exists");
    assert!(
        !key_row.contains("PRIVATE KEY") && !key_row.contains("-----BEGIN"),
        "the private key must never sit in settings.value as a PEM"
    );
    let opened = kasirmu_core::crypto::decrypt_lan_tls_key(&key_row)
        .expect("the row opens under the LAN TLS key family");
    assert!(opened.contains("-----BEGIN PRIVATE KEY-----"));
    assert!(opened.contains("-----END PRIVATE KEY-----"));
}

#[test]
fn corrupt_sealed_key_fails_closed_and_leaves_rows_untouched() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_KEY, "not-a-sealed-key").unwrap();
    let before = stored_rows(&conn);

    let err = load_or_create_identity(&conn, bind()).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::Corrupt { .. }),
        "expected Corrupt, got {err:?}"
    );
    assert_eq!(
        stored_rows(&conn),
        before,
        "a corrupt identity is never regenerated over"
    );
}

#[test]
fn corrupt_certificate_row_fails_closed_and_leaves_rows_untouched() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    kasirmu_core::Settings::set(
        &conn,
        SETTINGS_LAN_TLS_CERT,
        "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    let before = stored_rows(&conn);

    let err = load_or_create_identity(&conn, bind()).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::Corrupt { .. }),
        "expected Corrupt, got {err:?}"
    );
    assert_eq!(stored_rows(&conn), before);
}

#[test]
fn a_key_that_does_not_match_the_certificate_fails_closed() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    // A valid sealed key from a different identity: decrypts cleanly,
    // but is not the certificate's keypair.
    let other = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&other, bind()).unwrap();
    let (_, other_key) = stored_rows(&other);
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_KEY, &other_key.unwrap()).unwrap();
    let before = stored_rows(&conn);

    let err = load_or_create_identity(&conn, bind()).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::Corrupt { .. }),
        "expected Corrupt, got {err:?}"
    );
    assert_eq!(stored_rows(&conn), before);
}

#[test]
fn exactly_one_row_present_is_corrupt_and_untouched() {
    for present in [SETTINGS_LAN_TLS_CERT, SETTINGS_LAN_TLS_KEY] {
        let conn = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(&conn, present, "half-an-identity").unwrap();
        let before = stored_rows(&conn);

        let err = load_or_create_identity(&conn, bind()).unwrap_err();
        assert!(
            matches!(err, TlsIdentityError::Corrupt { .. }),
            "only {present} present: expected Corrupt, got {err:?}"
        );
        assert_eq!(
            stored_rows(&conn),
            before,
            "half an identity is not completed silently"
        );
    }
}

#[test]
fn san_mismatch_on_a_moved_bind_refuses_and_names_rotation() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    let before = stored_rows(&conn);

    let moved = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 51));
    let err = load_or_create_identity(&conn, moved).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::SanMismatch { bind_ip } if bind_ip == moved),
        "expected SanMismatch, got {err:?}"
    );
    assert!(
        err.to_string().contains("rotate"),
        "the refusal names the remedy: {err}"
    );
    assert_eq!(
        stored_rows(&conn),
        before,
        "mismatch never re-mints in place"
    );
}

#[test]
fn expired_certificate_is_refused_and_untouched() {
    let conn = kasirmu_core::migrations::fresh_db();
    // Internal seam: mint an already-expired identity straight into
    // the rows, the state a five-year-old install reaches.
    generate_and_persist(&conn, bind(), (2020, 1, 1), (2021, 1, 1)).unwrap();
    let before = stored_rows(&conn);

    let err = load_or_create_identity(&conn, bind()).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::Expired { .. }),
        "expected Expired, got {err:?}"
    );
    assert!(err.to_string().contains("rotate"), "remedy named: {err}");
    assert_eq!(stored_rows(&conn), before);
}

#[test]
fn not_yet_valid_certificate_is_refused_and_untouched() {
    let conn = kasirmu_core::migrations::fresh_db();
    let year = Utc::now().format("%Y").to_string().parse::<i32>().unwrap();
    generate_and_persist(&conn, bind(), (year + 2, 1, 1), (year + 7, 1, 1)).unwrap();
    let before = stored_rows(&conn);

    let err = load_or_create_identity(&conn, bind()).unwrap_err();
    assert!(
        matches!(err, TlsIdentityError::NotYetValid { .. }),
        "expected NotYetValid, got {err:?}"
    );
    assert_eq!(stored_rows(&conn), before);
}

#[test]
fn rotation_recovers_a_corrupt_identity() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_CERT, "garbage").unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_KEY, "garbage").unwrap();

    let rotated = rotate_identity(&conn, bind()).unwrap();
    let reloaded = load_or_create_identity(&conn, bind()).unwrap();
    assert_eq!(rotated.fingerprint_sha256(), reloaded.fingerprint_sha256());
}

#[test]
fn bind_matrix_refuses_everything_but_private_and_unique_local() {
    let refused: &[IpAddr] = &[
        IpAddr::V4(Ipv4Addr::LOCALHOST),
        IpAddr::V6(Ipv6Addr::LOCALHOST),
        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        IpAddr::V6(Ipv6Addr::UNSPECIFIED),
        IpAddr::V4(Ipv4Addr::new(8, 8, 8, 8)),     // public
        "2606:4700:4700::1111".parse().unwrap(),   // public v6
        IpAddr::V4(Ipv4Addr::new(169, 254, 1, 1)), // link-local v4
        "fe80::1".parse().unwrap(),                // link-local v6
        IpAddr::V4(Ipv4Addr::new(224, 0, 0, 1)),   // multicast v4
        "ff02::1".parse().unwrap(),                // multicast v6
        IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),  // CGNAT, not RFC 1918
        IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),   // documentation
        IpAddr::V4(Ipv4Addr::BROADCAST),
        "::ffff:192.168.1.50".parse().unwrap(), // v4-mapped v6
    ];
    for ip in refused {
        let conn = kasirmu_core::migrations::fresh_db();
        let err = load_or_create_identity(&conn, *ip).unwrap_err();
        assert!(
            matches!(err, TlsIdentityError::InvalidBindIp { ip: got, .. } if got == *ip),
            "{ip}: expected InvalidBindIp, got {err:?}"
        );
        assert_eq!(
            stored_rows(&conn),
            (None, None),
            "{ip}: a refused bind mints and persists nothing"
        );
        // Rotation is bound by the same rule.
        assert!(matches!(
            rotate_identity(&conn, *ip),
            Err(TlsIdentityError::InvalidBindIp { .. })
        ));
    }

    let accepted: &[IpAddr] = &[
        IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 16, 0, 1)),
        IpAddr::V4(Ipv4Addr::new(172, 31, 255, 254)),
        IpAddr::V4(Ipv4Addr::new(192, 168, 255, 254)),
        "fc00::1".parse().unwrap(),
        "fdff::1".parse().unwrap(),
    ];
    for ip in accepted {
        let conn = kasirmu_core::migrations::fresh_db();
        load_or_create_identity(&conn, *ip)
            .unwrap_or_else(|e| panic!("{ip} is a private/ULA bind and must mint: {e}"));
    }
}

#[test]
fn a_failed_persist_writes_neither_row() {
    let conn = kasirmu_core::migrations::fresh_db();
    // Refuse the key row at the storage layer: the certificate row
    // written in the same transaction must roll back with it.
    conn.execute_batch(
        "CREATE TRIGGER refuse_lan_tls_key BEFORE INSERT ON settings \
         WHEN NEW.key = 'local_api.lan_tls_key' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();

    assert!(load_or_create_identity(&conn, bind()).is_err());
    assert_eq!(
        stored_rows(&conn),
        (None, None),
        "cert and sealed key land together or not at all"
    );
}

#[test]
fn debug_output_never_carries_key_material() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();
    let (_, sealed) = stored_rows(&conn);
    let sealed = sealed.unwrap();
    let key_pem = kasirmu_core::crypto::decrypt_lan_tls_key(&sealed).unwrap();

    let debug = format!("{identity:?}");
    assert!(
        !debug.contains("PRIVATE KEY"),
        "Debug leaked a PEM header: {debug}"
    );
    assert!(!debug.contains(&sealed), "Debug leaked the sealed row");
    // No line of the key PEM (header or base64 body) may appear.
    for line in key_pem.lines().filter(|l| l.len() > 8) {
        assert!(!debug.contains(line), "Debug leaked key material");
    }
    assert!(
        debug.contains(&identity.fingerprint_sha256()),
        "Debug still identifies the identity by fingerprint: {debug}"
    );
}

#[test]
fn fingerprint_is_sha256_hex_with_a_grouped_display_form() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();

    let fingerprint = identity.fingerprint_sha256();
    assert_eq!(fingerprint.len(), 64);
    assert!(
        fingerprint
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)),
        "lowercase hex: {fingerprint}"
    );

    // Independently recomputed from the exported certificate DER.
    let der = pem_to_der(identity.cert_pem(), "CERTIFICATE").unwrap();
    use sha2::Digest as _;
    assert_eq!(fingerprint, hex::encode(sha2::Sha256::digest(&der)));

    let display = identity.fingerprint_display();
    assert_eq!(
        display.replace(':', "").to_lowercase(),
        fingerprint,
        "grouped display is the same fingerprint, formatted for comparison"
    );
    assert!(display.contains(':'), "display form is grouped: {display}");
}

#[test]
fn expiry_state_tracks_the_90_and_30_day_warning_thresholds() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();
    let not_after = identity.not_after();

    assert_eq!(
        identity.expiry_state_at(not_after - Duration::days(100)),
        ExpiryState::Valid
    );
    assert_eq!(
        identity.expiry_state_at(not_after - Duration::days(90)),
        ExpiryState::ExpiresWithin90Days
    );
    assert_eq!(
        identity.expiry_state_at(not_after - Duration::days(31)),
        ExpiryState::ExpiresWithin90Days
    );
    assert_eq!(
        identity.expiry_state_at(not_after - Duration::days(30)),
        ExpiryState::ExpiresWithin30Days
    );
    assert_eq!(
        identity.expiry_state_at(not_after - Duration::days(1)),
        ExpiryState::ExpiresWithin30Days
    );
    assert_eq!(
        identity.expiry_state_at(not_after),
        ExpiryState::Expired,
        "at not_after the certificate is expired, not valid"
    );
    assert_eq!(
        identity.expiry_state_at(not_after + Duration::days(1)),
        ExpiryState::Expired
    );
}

#[test]
fn server_config_builds_with_h2_before_http11_and_an_acceptor() {
    let conn = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&conn, bind()).unwrap();

    let config = identity.server_config();
    assert_eq!(
        config.alpn_protocols,
        vec![b"h2".to_vec(), b"http/1.1".to_vec()],
        "ALPN preference order is h2, then http/1.1"
    );
    // The acceptor the listener slice will drive builds from the same
    // identity without touching key material again.
    let _acceptor = identity.tls_acceptor();
}

#[test]
fn stripped_backup_transplants_no_identity_and_regenerates() {
    // ADR-88 D3 transplant rule, end to end across both lanes: the
    // backup arm (credential_strip) removes cert + sealed key, the
    // copy bytes carry neither, and loading the copy mints a NEW
    // identity — a restored install is a new server.
    let live = kasirmu_core::migrations::fresh_db();
    let identity = load_or_create_identity(&live, bind()).unwrap();
    let (cert_row, key_row) = stored_rows(&live);
    let cert_row = cert_row.unwrap();
    let key_row = key_row.unwrap();

    let dir = kasirmu_test_support::tempdir_with_prefix("tls-transplant-");
    let copy_path = dir.path().join("copy.db");
    {
        let mut copy = rusqlite::Connection::open(&copy_path).unwrap();
        platform_core::database::backup_stripped(&live, &mut copy).unwrap();
        assert_eq!(stored_rows(&copy), (None, None), "identity rows stripped");
        let restored = load_or_create_identity(&copy, bind()).unwrap();
        assert_ne!(
            restored.fingerprint_sha256(),
            identity.fingerprint_sha256(),
            "restored copy presents a new fingerprint"
        );
    }
    let bytes = std::fs::read(&copy_path).unwrap();
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    assert!(
        !contains(cert_row.as_bytes()),
        "cert PEM not in backup bytes"
    );
    assert!(
        !contains(key_row.as_bytes()),
        "sealed key not in backup bytes"
    );
    assert!(
        !contains(b"PRIVATE KEY"),
        "no key PEM header in backup bytes"
    );
}

// ── Coverage slice C: refusal arms ──────────────────────────────────

/// Every refusal names its remedy in `Display`: Settings surfaces
/// these strings verbatim, so an arm that drops the remedy (or the
/// refused value) strands the operator.
#[test]
fn error_display_names_the_remedy_for_every_variant() {
    use chrono::TimeZone as _;
    let at = Utc.with_ymd_and_hms(2031, 1, 2, 3, 4, 5).unwrap();
    let cases: Vec<(TlsIdentityError, &[&str])> = vec![
        (
            TlsIdentityError::InvalidBindIp {
                ip: "8.8.8.8".parse().unwrap(),
                reason: "public address",
            },
            &["8.8.8.8", "public address", "private"],
        ),
        (
            TlsIdentityError::Corrupt {
                detail: "sealed private key does not open".to_string(),
            },
            &["corrupt", "sealed private key does not open", "rotate"],
        ),
        (
            TlsIdentityError::SanMismatch { bind_ip: bind() },
            &["192.168.1.50", "does not cover", "rotate"],
        ),
        (
            TlsIdentityError::Expired { not_after: at },
            &["expired", "2031", "rotate"],
        ),
        (
            TlsIdentityError::NotYetValid { not_before: at },
            &["not valid before", "2031", "clock"],
        ),
        (
            TlsIdentityError::SealFailed,
            &["sealing", "nothing was stored"],
        ),
        (
            TlsIdentityError::GenerationFailed("rcgen refused".to_string()),
            &["generating", "rcgen refused"],
        ),
        (
            TlsIdentityError::StorageFailed("disk full".to_string()),
            &["storing", "disk full"],
        ),
    ];
    for (err, needles) in cases {
        let text = err.to_string();
        for needle in needles {
            assert!(
                text.contains(needle),
                "{err:?} display must name {needle:?}: {text}"
            );
        }
        // Usable as a std error for callers that box refusals.
        let _: &dyn std::error::Error = &err;
    }
}

/// The bind refusal reason names the address class, per class —
/// the operator hears why, not a generic "invalid".
#[test]
fn validate_bind_ip_reasons_name_the_class() {
    for (ip, reason) in [
        ("127.0.0.1", "loopback"),
        ("::1", "loopback"),
        ("0.0.0.0", "unspecified"),
        ("::", "unspecified"),
        ("224.0.0.1", "multicast"),
        ("ff02::1", "multicast"),
        ("169.254.1.1", "link-local"),
        ("fe80::1", "link-local"),
        ("8.8.8.8", "not a private"),
        ("100.64.0.1", "not a private"),
        ("::ffff:192.168.1.50", "not a private"),
    ] {
        let ip: IpAddr = ip.parse().unwrap();
        match validate_bind_ip(ip) {
            Err(TlsIdentityError::InvalidBindIp {
                ip: got,
                reason: got_reason,
            }) => {
                assert_eq!(got, ip);
                assert!(
                    got_reason.contains(reason),
                    "{ip}: reason {got_reason:?} must name {reason:?}"
                );
            }
            other => panic!("{ip}: expected InvalidBindIp, got {other:?}"),
        }
    }
    assert!(validate_bind_ip(bind()).is_ok());
    assert!(validate_bind_ip("fd00::1".parse().unwrap()).is_ok());
}

/// `peek_identity` is the Settings status read: it never mints, and
/// it shows an expired or bind-moved identity (that is what makes
/// the rotate remedy legible) where the load path refuses.
#[test]
fn peek_never_mints_and_shows_expired_identity() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert!(!identity_present(&conn).unwrap());
    assert!(peek_identity(&conn).unwrap().is_none());
    assert_eq!(stored_rows(&conn), (None, None), "peek writes nothing");

    let created = load_or_create_identity(&conn, bind()).unwrap();
    assert!(identity_present(&conn).unwrap());
    let peeked = peek_identity(&conn).unwrap().expect("identity stored");
    assert_eq!(peeked.fingerprint_sha256(), created.fingerprint_sha256());

    // Expired rows: load refuses, peek still shows the fingerprint.
    let conn = kasirmu_core::migrations::fresh_db();
    generate_and_persist(&conn, bind(), (2020, 1, 1), (2021, 1, 1)).unwrap();
    assert!(matches!(
        load_or_create_identity(&conn, bind()),
        Err(TlsIdentityError::Expired { .. })
    ));
    let peeked = peek_identity(&conn)
        .unwrap()
        .expect("expired identity peeks");
    assert_eq!(peeked.expiry_state_at(Utc::now()), ExpiryState::Expired);
}

/// Corrupt rows refuse the peek too — there is no honest
/// fingerprint to show — and `identity_present` reports either row.
#[test]
fn peek_refuses_corrupt_rows() {
    for present in [SETTINGS_LAN_TLS_CERT, SETTINGS_LAN_TLS_KEY] {
        let conn = kasirmu_core::migrations::fresh_db();
        kasirmu_core::Settings::set(&conn, present, "half").unwrap();
        assert!(identity_present(&conn).unwrap(), "only {present} present");
        assert!(
            matches!(peek_identity(&conn), Err(TlsIdentityError::Corrupt { .. })),
            "only {present}: peek must refuse"
        );
    }

    // Both rows, sealed key does not open.
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_KEY, "not-sealed").unwrap();
    assert!(matches!(
        peek_identity(&conn),
        Err(TlsIdentityError::Corrupt { .. })
    ));

    // Both rows, certificate is not a PEM chain.
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_CERT, "garbage").unwrap();
    assert!(matches!(
        peek_identity(&conn),
        Err(TlsIdentityError::Corrupt { .. })
    ));
}

/// A legacy single-block row (pre-chain self-signed leaf) still
/// loads and serves; its own DER is the fingerprint. A three-block
/// row and a swapped leaf/anchor chain never serve.
#[test]
fn legacy_single_block_loads_but_oversized_and_swapped_chains_refuse() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    let (cert_row, _) = stored_rows(&conn);
    let blocks = pem_blocks_to_der(&cert_row.unwrap(), "CERTIFICATE").unwrap();
    let (leaf_pem, leaf_der) = &blocks[0];
    let anchor_pem = &blocks[1].0;

    // Legacy shape: leaf block alone.
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_CERT, leaf_pem).unwrap();
    let legacy = load_or_create_identity(&conn, bind()).unwrap();
    use sha2::Digest as _;
    assert_eq!(
        legacy.fingerprint_sha256(),
        hex::encode(sha2::Sha256::digest(leaf_der)),
        "single-block identity fingerprints the leaf itself"
    );
    assert_eq!(legacy.cert_pem(), leaf_pem);

    // Three blocks is not a shape generation writes: corrupt.
    let three = format!("{leaf_pem}{anchor_pem}{anchor_pem}");
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_CERT, &three).unwrap();
    let before = stored_rows(&conn);
    assert!(matches!(
        load_or_create_identity(&conn, bind()),
        Err(TlsIdentityError::Corrupt { .. })
    ));
    assert_eq!(stored_rows(&conn), before, "refusal leaves rows untouched");

    // Swapped chain: the anchor names no host and the key is the
    // leaf's, so one of the build/SAN doors refuses either way.
    let swapped = format!("{anchor_pem}{leaf_pem}");
    kasirmu_core::Settings::set(&conn, SETTINGS_LAN_TLS_CERT, &swapped).unwrap();
    let before = stored_rows(&conn);
    assert!(
        load_or_create_identity(&conn, bind()).is_err(),
        "a swapped chain must never serve"
    );
    assert_eq!(stored_rows(&conn), before);
}

/// Each malformed piece of the stored pair refuses as `Corrupt`
/// with the refusing check named in the detail.
#[test]
fn build_identity_refuses_each_malformed_piece() {
    let conn = kasirmu_core::migrations::fresh_db();
    load_or_create_identity(&conn, bind()).unwrap();
    let (cert_row, key_row) = stored_rows(&conn);
    let cert_row = cert_row.unwrap();
    let blocks = pem_blocks_to_der(&cert_row, "CERTIFICATE").unwrap();
    let key_pem = kasirmu_core::crypto::decrypt_lan_tls_key(&key_row.unwrap()).unwrap();
    // Base64 of "hello": valid PEM shape, not a certificate.
    let garbage_block = "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";

    let detail = |cert: String, key: &str| match build_identity(cert, key) {
        Err(TlsIdentityError::Corrupt { detail }) => detail,
        Err(other) => panic!("expected Corrupt, got {other:?}"),
        Ok(_) => panic!("malformed identity must refuse"),
    };

    assert!(detail(String::default(), &key_pem).contains("PEM chain"));
    assert!(
        detail(format!("{garbage_block}{}", blocks[1].0), &key_pem).contains("leaf"),
        "garbage leaf named"
    );
    assert!(
        detail(format!("{}{garbage_block}", blocks[0].0), &key_pem).contains("anchor"),
        "garbage anchor named"
    );
    // Key under the wrong PEM label is not a PKCS#8 row.
    let relabelled = key_pem.replace("PRIVATE KEY", "EC PRIVATE KEY");
    assert!(detail(cert_row.clone(), &relabelled).contains("PKCS#8"));
    // Two key blocks is not the single-block shape stored.
    let doubled = format!("{key_pem}{key_pem}");
    assert!(detail(cert_row.clone(), &doubled).contains("PKCS#8"));
    assert!(detail(cert_row, "not a pem").contains("PKCS#8"));
}

/// PEM decoding is strict: nothing outside the blocks, exact
/// labels, non-empty base64 bodies, terminated blocks. Blank lines
/// and CRLF line endings (a Windows-edited row) still decode.
#[test]
fn pem_decoding_is_strict() {
    let valid = "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n";
    assert_eq!(pem_to_der(valid, "CERTIFICATE").unwrap(), b"hello");
    assert_eq!(
        pem_to_der(&format!("\n  \n{valid}\n"), "CERTIFICATE").unwrap(),
        b"hello",
        "blank lines around the block are tolerated"
    );
    assert_eq!(
        pem_to_der(&valid.replace('\n', "\r\n"), "CERTIFICATE").unwrap(),
        b"hello",
        "CRLF rows decode"
    );
    // Multi-line base64 body joins.
    let split = "-----BEGIN CERTIFICATE-----\naGVs\nbG8=\n-----END CERTIFICATE-----\n";
    assert_eq!(pem_to_der(split, "CERTIFICATE").unwrap(), b"hello");

    for (label, pem) in [
        ("empty", ""),
        (
            "garbage before",
            "junk\n-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\n",
        ),
        (
            "garbage after",
            "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END CERTIFICATE-----\njunk\n",
        ),
        (
            "wrong label",
            "-----BEGIN PRIVATE KEY-----\naGVsbG8=\n-----END PRIVATE KEY-----\n",
        ),
        (
            "empty body",
            "-----BEGIN CERTIFICATE-----\n-----END CERTIFICATE-----\n",
        ),
        (
            "bad base64",
            "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n",
        ),
        (
            "spaced base64",
            "-----BEGIN CERTIFICATE-----\naGVs bG8=\n-----END CERTIFICATE-----\n",
        ),
        ("unterminated", "-----BEGIN CERTIFICATE-----\naGVsbG8=\n"),
        ("end without begin", "-----END CERTIFICATE-----\n"),
        (
            "mismatched end",
            "-----BEGIN CERTIFICATE-----\naGVsbG8=\n-----END PRIVATE KEY-----\n",
        ),
    ] {
        assert!(
            pem_blocks_to_der(pem, "CERTIFICATE").is_none(),
            "{label} must refuse"
        );
    }
    // The single-block reader refuses a chain.
    let chain = format!("{valid}{valid}");
    assert_eq!(pem_blocks_to_der(&chain, "CERTIFICATE").unwrap().len(), 2);
    assert!(pem_to_der(&chain, "CERTIFICATE").is_none());
}

// ── Synthetic DER for the fail-closed certificate reader ────────────

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    if body.len() < 0x80 {
        out.push(u8::try_from(body.len()).unwrap());
    } else {
        let len = u16::try_from(body.len()).unwrap().to_be_bytes();
        out.push(0x82);
        out.extend_from_slice(&len);
    }
    out.extend_from_slice(body);
    out
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

fn utc_time(text: &str) -> Vec<u8> {
    tlv(0x17, text.as_bytes())
}

fn san_extension(names: &[Vec<u8>], critical: bool) -> Vec<u8> {
    let mut parts = vec![tlv(0x06, &[0x55, 0x1d, 0x11])];
    if critical {
        parts.push(tlv(0x01, &[0xff]));
    }
    parts.push(tlv(0x04, &seq(names)));
    seq(&parts)
}

fn default_san_names() -> Vec<Vec<u8>> {
    vec![tlv(0x87, &[192, 168, 1, 50]), tlv(0x82, b"kasirmu.local")]
}

/// A structurally valid certificate around `tail` (the optional
/// unique-id / extensions fields after subjectPublicKeyInfo).
fn synthetic_cert(tail: &[Vec<u8>]) -> Vec<u8> {
    synthetic_cert_with(
        Some(tlv(0xa0, &tlv(0x02, &[2]))),
        seq(&[utc_time("260101000000Z"), utc_time("310101000000Z")]),
        tail,
    )
}

fn synthetic_cert_with(version: Option<Vec<u8>>, validity: Vec<u8>, tail: &[Vec<u8>]) -> Vec<u8> {
    let mut tbs_parts: Vec<Vec<u8>> = Vec::new();
    if let Some(version) = version {
        tbs_parts.push(version);
    }
    tbs_parts.extend([
        tlv(0x02, &[1]),            // serialNumber
        seq(&[tlv(0x06, &[0x2a])]), // signature
        seq(&[]),                   // issuer
        validity,
        seq(&[]),                   // subject
        seq(&[tlv(0x03, &[0, 0])]), // subjectPublicKeyInfo
    ]);
    tbs_parts.extend(tail.iter().cloned());
    seq(&[seq(&tbs_parts), seq(&[]), tlv(0x03, &[0, 0])])
}

fn extensions_tail(extensions: &[Vec<u8>]) -> Vec<Vec<u8>> {
    vec![tlv(0xa3, &seq(extensions))]
}

#[test]
fn der_reader_accepts_the_shapes_rcgen_and_x509_allow() {
    use chrono::TimeZone as _;
    let expected_nb = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    let expected_na = Utc.with_ymd_and_hms(2031, 1, 1, 0, 0, 0).unwrap();
    let expected_sans = vec![
        SubjectAltName::Ip(bind()),
        SubjectAltName::Dns("kasirmu.local".to_string()),
    ];

    // Baseline: version present, plain SAN extension.
    let der = synthetic_cert(&extensions_tail(&[san_extension(
        &default_san_names(),
        false,
    )]));
    let parsed = parse_certificate_der(&der).expect("synthetic cert parses");
    assert_eq!(parsed.not_before, expected_nb);
    assert_eq!(parsed.not_after, expected_na);
    assert_eq!(parsed.sans, expected_sans);

    // No version field (v1 shape): serial is read directly.
    let der = synthetic_cert_with(
        None,
        seq(&[utc_time("260101000000Z"), utc_time("310101000000Z")]),
        &extensions_tail(&[san_extension(&default_san_names(), false)]),
    );
    assert_eq!(parse_certificate_der(&der).unwrap().sans, expected_sans);

    // Unique identifiers [1]/[2] before the extensions, a critical
    // SAN extension, and an unrelated extension beside it.
    let other_ext = seq(&[
        tlv(0x06, &[0x55, 0x1d, 0x0f]),
        tlv(0x04, &[0x03, 0x02, 0x00, 0x00]),
    ]);
    let mut tail = vec![tlv(0x81, &[0x00, 0x01]), tlv(0x82, &[0x00, 0x02])];
    tail.extend(extensions_tail(&[
        other_ext,
        san_extension(&default_san_names(), true),
    ]));
    assert_eq!(
        parse_certificate_der(&synthetic_cert(&tail)).unwrap().sans,
        expected_sans
    );

    // No extensions at all: no SANs, still a parseable certificate.
    let parsed = parse_certificate_der(&synthetic_cert(&[])).unwrap();
    assert!(parsed.sans.is_empty());

    // Other general-name forms are recorded, IPv6 SANs parse.
    let names = vec![
        tlv(0x86, b"https://example.invalid"),
        tlv(0x87, &[0xfd, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]),
        tlv(0x82, b"kasirmu.local"),
    ];
    let der = synthetic_cert(&extensions_tail(&[san_extension(&names, false)]));
    assert_eq!(
        parse_certificate_der(&der).unwrap().sans,
        vec![
            SubjectAltName::Other,
            SubjectAltName::Ip("fd00::1".parse().unwrap()),
            SubjectAltName::Dns("kasirmu.local".to_string()),
        ]
    );

    // GeneralizedTime validity.
    let der = synthetic_cert_with(
        Some(tlv(0xa0, &tlv(0x02, &[2]))),
        seq(&[tlv(0x18, b"20260101000000Z"), tlv(0x18, b"20310101000000Z")]),
        &[],
    );
    let parsed = parse_certificate_der(&der).unwrap();
    assert_eq!(parsed.not_before, expected_nb);
    assert_eq!(parsed.not_after, expected_na);
}

#[test]
fn der_reader_refuses_malformed_certificates() {
    let good_tail = extensions_tail(&[san_extension(&default_san_names(), false)]);
    let good = synthetic_cert(&good_tail);
    let validity = || seq(&[utc_time("260101000000Z"), utc_time("310101000000Z")]);
    let version = || Some(tlv(0xa0, &tlv(0x02, &[2])));

    // Field-shape corruptions inside an otherwise valid frame.
    let mut wrong_serial = synthetic_cert(&good_tail);
    // Corrupt the serial tag byte (first INTEGER after [0]).
    let pos = wrong_serial
        .windows(3)
        .position(|w| w == [0x02, 0x01, 0x01])
        .unwrap();
    wrong_serial[pos] = 0x05;

    let mut trailing = good.clone();
    trailing.push(0x00);

    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("empty", Vec::new()),
        ("outer not a sequence", tlv(0x31, &[])),
        ("trailing bytes", trailing),
        (
            "tbs not a sequence",
            seq(&[tlv(0x02, &[1]), seq(&[]), tlv(0x03, &[0])]),
        ),
        ("truncated", good[..good.len() / 2].to_vec()),
        ("serial wrong tag", wrong_serial),
        (
            "validity not a sequence",
            synthetic_cert_with(version(), tlv(0x02, &[1]), &[]),
        ),
        (
            "validity extra field",
            synthetic_cert_with(
                version(),
                seq(&[
                    utc_time("260101000000Z"),
                    utc_time("310101000000Z"),
                    utc_time("320101000000Z"),
                ]),
                &[],
            ),
        ),
        (
            "validity one time only",
            synthetic_cert_with(version(), seq(&[utc_time("260101000000Z")]), &[]),
        ),
        (
            "notBefore wrong tag",
            synthetic_cert_with(
                version(),
                seq(&[tlv(0x16, b"260101000000Z"), utc_time("310101000000Z")]),
                &[],
            ),
        ),
        (
            "notAfter impossible date",
            synthetic_cert_with(
                version(),
                seq(&[utc_time("260101000000Z"), utc_time("311301000000Z")]),
                &[],
            ),
        ),
        ("unknown tail field", synthetic_cert(&[tlv(0x83, &[0])])),
        (
            "extensions not a sequence",
            synthetic_cert(&[tlv(0xa3, &tlv(0x02, &[1]))]),
        ),
        (
            "extensions trailing inside [3]",
            synthetic_cert(&[tlv(0xa3, &[seq(&[]), tlv(0x02, &[1])].concat())]),
        ),
        (
            "extension not a sequence",
            synthetic_cert(&extensions_tail(&[tlv(0x02, &[1])])),
        ),
        (
            "extension oid wrong tag",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x05, &[0x55, 0x1d, 0x11]),
                tlv(0x04, &seq(&default_san_names())),
            ])])),
        ),
        (
            "extension value not an octet string",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x05, &[0]),
            ])])),
        ),
        (
            "extension value trailing field",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x04, &seq(&default_san_names())),
                tlv(0x02, &[1]),
            ])])),
        ),
        (
            "critical boolean then trailing field",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x01, &[0xff]),
                tlv(0x04, &seq(&default_san_names())),
                tlv(0x02, &[1]),
            ])])),
        ),
        (
            "critical boolean with no value",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x01, &[0xff]),
            ])])),
        ),
        (
            "duplicate SAN extension",
            synthetic_cert(&extensions_tail(&[
                san_extension(&default_san_names(), false),
                san_extension(&default_san_names(), false),
            ])),
        ),
        (
            "SAN value not a sequence",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x04, &tlv(0x02, &[1])),
            ])])),
        ),
        (
            "SAN sequence trailing bytes",
            synthetic_cert(&extensions_tail(&[seq(&[
                tlv(0x06, &[0x55, 0x1d, 0x11]),
                tlv(0x04, &[seq(&default_san_names()), vec![0x00]].concat()),
            ])])),
        ),
        (
            "SAN ip of neither family length",
            synthetic_cert(&extensions_tail(&[san_extension(
                &[tlv(0x87, &[192, 168, 1, 50, 1])],
                false,
            )])),
        ),
        (
            "SAN dns not utf8",
            synthetic_cert(&extensions_tail(&[san_extension(
                &[tlv(0x82, &[0xff, 0xfe])],
                false,
            )])),
        ),
    ];
    let _ = validity;
    for (label, der) in cases {
        assert!(parse_certificate_der(&der).is_none(), "{label} must refuse");
    }
}

/// The TLV and time primitives refuse non-DER encodings: indefinite
/// and non-shortest lengths, multi-byte tags, truncated bodies,
/// offset (non-Zulu) times, and impossible calendar fields.
#[test]
fn der_primitives_refuse_non_der_encodings() {
    assert_eq!(read_tlv(&[]), None);
    assert_eq!(read_tlv(&[0x30]), None, "missing length");
    assert_eq!(read_tlv(&[0x1f, 0x00]), None, "multi-byte tag");
    assert_eq!(read_tlv(&[0x30, 0x80]), None, "indefinite length");
    assert_eq!(
        read_tlv(&[0x30, 0x85, 1, 0, 0, 0, 0]),
        None,
        "length-of-length over 4"
    );
    assert_eq!(read_tlv(&[0x30, 0x82, 0x01]), None, "truncated length");
    let mut non_shortest = vec![0x30, 0x81, 0x7f];
    non_shortest.extend([0u8; 127]);
    assert_eq!(read_tlv(&non_shortest), None, "non-shortest length");
    let mut long_form = vec![0x30, 0x81, 0x80];
    long_form.extend([0u8; 128]);
    let (tag, body, rest) = read_tlv(&long_form).expect("long form at 128 is DER");
    assert_eq!((tag, body.len(), rest.len()), (0x30, 128, 0));
    assert_eq!(
        read_tlv(&[0x30, 0x84, 0xff, 0xff, 0xff, 0xff]),
        None,
        "declared length beyond the body"
    );
    assert_eq!(read_tlv(&[0x30, 0x05, 0x01]), None, "truncated body");
    assert_eq!(
        read_tlv(&[0x02, 0x01, 0x05, 0xaa]),
        Some((0x02, &[5u8][..], &[0xaau8][..]))
    );

    use chrono::Datelike as _;
    // RFC 5280 pivot: 49 is 2049, 50 is 1950.
    assert_eq!(
        parse_cert_time(0x17, b"491231235959Z").unwrap().year(),
        2049
    );
    assert_eq!(
        parse_cert_time(0x17, b"500101000000Z").unwrap().year(),
        1950
    );
    assert!(
        parse_cert_time(0x18, b"20240229000000Z").is_some(),
        "leap day"
    );
    for (tag, body) in [
        (0x17, &b"260101000000"[..]),      // no Zulu marker
        (0x17, &b"260101000000+0000"[..]), // offset form refused
        (0x17, &b"26010100000aZ"[..]),     // non-digit
        (0x17, &b"20260101000000Z"[..]),   // Generalized length under UTCTime
        (0x18, &b"260101000000Z"[..]),     // UTC length under GeneralizedTime
        (0x16, &b"260101000000Z"[..]),     // wrong tag entirely
        (0x17, &b"260001000000Z"[..]),     // month zero
        (0x17, &b"260132000000Z"[..]),     // day 32
        (0x17, &b"260101240000Z"[..]),     // hour 24
        (0x18, &b"20260229000000Z"[..]),   // Feb 29 in a non-leap year
        (0x17, &[0xff, 0xfe][..]),         // not utf8
    ] {
        assert!(
            parse_cert_time(tag, body).is_none(),
            "tag {tag:#x} {body:?} must refuse"
        );
    }
}

/// SAN and validity doors at their exact boundaries: the bind IP
/// and the local name are both required, and validity is
/// start-inclusive / end-exclusive.
#[test]
fn check_sans_and_validity_boundaries() {
    use chrono::TimeZone as _;
    let conn = kasirmu_core::migrations::fresh_db();
    let mut identity = load_or_create_identity(&conn, bind()).unwrap();
    let dns = || SubjectAltName::Dns(LAN_TLS_DNS_NAME.to_string());

    identity.sans = vec![SubjectAltName::Ip(bind()), dns()];
    assert!(check_sans(&identity, bind()).is_ok());
    identity.sans = vec![SubjectAltName::Ip(bind()), dns(), SubjectAltName::Other];
    assert!(
        check_sans(&identity, bind()).is_ok(),
        "extra names do not refuse"
    );
    for sans in [
        vec![],
        vec![SubjectAltName::Ip(bind())],
        vec![dns()],
        vec![SubjectAltName::Ip("192.168.1.51".parse().unwrap()), dns()],
        vec![
            SubjectAltName::Ip(bind()),
            SubjectAltName::Dns("other.local".to_string()),
        ],
    ] {
        identity.sans = sans;
        assert!(
            matches!(
                check_sans(&identity, bind()),
                Err(TlsIdentityError::SanMismatch { bind_ip }) if bind_ip == bind()
            ),
            "sans {:?} must refuse",
            identity.sans
        );
    }

    identity.not_before = Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap();
    identity.not_after = Utc.with_ymd_and_hms(2031, 1, 1, 0, 0, 0).unwrap();
    assert!(
        check_validity(&identity, identity.not_before).is_ok(),
        "start-inclusive"
    );
    assert!(check_validity(&identity, identity.not_after - Duration::seconds(1)).is_ok());
    assert!(matches!(
        check_validity(&identity, identity.not_after),
        Err(TlsIdentityError::Expired { .. })
    ));
    assert!(matches!(
        check_validity(&identity, identity.not_before - Duration::seconds(1)),
        Err(TlsIdentityError::NotYetValid { .. })
    ));
}

/// Fresh validity windows backdate a day and run five calendar
/// years, clamping at month ends (leap day included).
#[test]
fn fresh_validity_window_backdates_and_clamps() {
    use chrono::TimeZone as _;
    let (nb, na) = fresh_validity_window(Utc.with_ymd_and_hms(2026, 1, 1, 12, 0, 0).unwrap());
    assert_eq!(nb, (2025, 12, 31));
    assert_eq!(na, (2031, 1, 1));
    let (nb, na) = fresh_validity_window(Utc.with_ymd_and_hms(2024, 2, 29, 12, 0, 0).unwrap());
    assert_eq!(nb, (2024, 2, 28));
    assert_eq!(
        na,
        (2029, 2, 28),
        "five years from leap day clamps to Feb 28"
    );
}

/// Storage faults surface as `StorageFailed` naming the step, and
/// a failed first-row write persists neither row.
#[test]
fn storage_faults_surface_as_storage_failed() {
    // No settings table at all: every door names the storage fault
    // instead of answering "no identity".
    let bare = rusqlite::Connection::open_in_memory().unwrap();
    assert!(matches!(
        load_or_create_identity(&bare, bind()),
        Err(TlsIdentityError::StorageFailed(_))
    ));
    assert!(matches!(
        identity_present(&bare),
        Err(TlsIdentityError::StorageFailed(_))
    ));
    assert!(matches!(
        peek_identity(&bare),
        Err(TlsIdentityError::StorageFailed(_))
    ));
    assert!(matches!(
        rotate_identity(&bare, bind()),
        Err(TlsIdentityError::StorageFailed(_))
    ));

    // Refuse the FIRST row at the storage layer: the pair still
    // lands together or not at all.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "CREATE TRIGGER refuse_lan_tls_cert BEFORE INSERT ON settings \
         WHEN NEW.key = 'local_api.lan_tls_cert' \
         BEGIN SELECT RAISE(ABORT, 'refused'); END;",
    )
    .unwrap();
    assert!(matches!(
        load_or_create_identity(&conn, bind()),
        Err(TlsIdentityError::StorageFailed(_))
    ));
    assert_eq!(stored_rows(&conn), (None, None));

    // A caller already inside a transaction cannot be handed the
    // atomic pair write; the refusal is storage, rows untouched.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch("BEGIN").unwrap();
    let result = generate_and_persist(&conn, bind(), (2026, 1, 1), (2031, 1, 1));
    conn.execute_batch("ROLLBACK").unwrap();
    assert!(matches!(result, Err(TlsIdentityError::StorageFailed(_))));
    assert_eq!(stored_rows(&conn), (None, None));
}
