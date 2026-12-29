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
