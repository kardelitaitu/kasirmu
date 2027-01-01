use super::*;
use std::fs;
use std::io::Write;

#[test]
fn tls_config_builder_minimal() {
    let config = TlsConfig::builder().build().unwrap();
    assert!(config.cert_path.is_none());
    assert!(config.key_path.is_none());
    assert!(config.ca_path.is_none());
    assert!(!config.insecure_skip_verify);
}

#[test]
fn tls_config_builder_with_paths() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-test");
    let dir = scratch.path().to_path_buf();
    let cert_path = dir.join("oz-pos-test-cert.pem");
    let key_path = dir.join("oz-pos-test-key.pem");
    let ca_path = dir.join("oz-pos-test-ca.pem");
    fs::write(&cert_path, b"cert").unwrap();
    fs::write(&key_path, b"key").unwrap();
    fs::write(&ca_path, b"ca").unwrap();

    let config = TlsConfig::builder()
        .cert_path(cert_path.to_str().unwrap())
        .key_path(key_path.to_str().unwrap())
        .ca_path(ca_path.to_str().unwrap())
        .insecure_skip_verify(true)
        .build()
        .unwrap();
    assert_eq!(config.cert_path.unwrap(), cert_path);

    fs::remove_file(&cert_path).ok();
    fs::remove_file(&key_path).ok();
    fs::remove_file(&ca_path).ok();
}

#[test]
fn tls_config_validates_both_or_neither() {
    // Only cert, no key — should fail.
    let err = TlsConfig::builder()
        .cert_path("/fixtures/cert.pem")
        .build()
        .unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));

    // Only key, no cert — should fail.
    let err = TlsConfig::builder()
        .key_path("/fixtures/key.pem")
        .build()
        .unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
}

#[test]
fn tls_config_validates_file_exists() {
    let err = TlsConfig::builder()
        .cert_path("/fixtures/nonexistent-cert.pem")
        .key_path("/fixtures/nonexistent-key.pem")
        .build()
        .unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
}

#[test]
fn tls_config_load_files_roundtrip() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-config");
    let dir = scratch.path().to_path_buf();

    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    let ca_path = dir.join("ca.pem");

    let mut f = fs::File::create(&cert_path).unwrap();
    f.write_all(b"-----BEGIN CERTIFICATE-----\nfake-cert\n-----END CERTIFICATE-----\n")
        .unwrap();
    let mut f = fs::File::create(&key_path).unwrap();
    f.write_all(b"-----BEGIN PRIVATE KEY-----\nfake-key\n-----END PRIVATE KEY-----\n")
        .unwrap();
    let mut f = fs::File::create(&ca_path).unwrap();
    f.write_all(b"-----BEGIN CERTIFICATE-----\nfake-ca\n-----END CERTIFICATE-----\n")
        .unwrap();

    let config = TlsConfig::builder()
        .cert_path(&cert_path)
        .key_path(&key_path)
        .ca_path(&ca_path)
        .build()
        .unwrap();

    assert!(config.load_cert().unwrap().is_some());
    assert!(config.load_key().unwrap().is_some());
    assert!(config.load_ca().unwrap().is_some());
}

#[test]
fn tls_config_builder_insecure() {
    let config = TlsConfig::builder()
        .insecure_skip_verify(true)
        .build()
        .unwrap();
    assert!(config.insecure_skip_verify);
}

#[test]
fn tls_config_alpn() {
    let config = TlsConfig::builder()
        .alpn_protocol("h2")
        .alpn_protocol("http/1.1")
        .build()
        .unwrap();
    assert_eq!(config.alpn_protocols, vec!["h2", "http/1.1"]);
}

// ── Boundary / invariant tests for tls.rs ────────────────────────

/// `load_cert` must return `Ok(None)` (not `Err`) when `cert_path`
/// is `None`. Symmetric with `load_key` and `load_ca`. This pins
/// the API contract that a missing path is NOT a load failure —
/// it's simply "not configured".
#[test]
fn tls_config_load_cert_returns_none_when_unset() {
    let config = TlsConfig::builder().build().unwrap();
    assert!(matches!(config.load_cert(), Ok(None)));
    assert!(matches!(config.load_key(), Ok(None)));
    assert!(matches!(config.load_ca(), Ok(None)));
}

/// CA-only configuration (no cert, no key) is valid: TLS clients
/// that only need to verify a server certificate use this shape.
/// `validate()` should accept it as long as the CA file exists.
#[test]
fn tls_config_validates_ca_only() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-ca-only");
    let dir = scratch.path().to_path_buf();
    fs::create_dir_all(&dir).unwrap();
    let ca_path = dir.join("ca.pem");
    fs::write(&ca_path, b"fake-ca").unwrap();

    let config = TlsConfig::builder().ca_path(&ca_path).build().unwrap();
    assert!(config.ca_path.is_some());
    assert!(config.cert_path.is_none());
    assert!(config.key_path.is_none());
}

/// Validate-time success is NOT load-time success: if the file is
/// deleted between `validate()` and `load_cert()`, the load MUST
/// return an error. Pins the TOCTOU behavior — security-relevant,
/// because a config that passes validation at startup should not
/// be assumed valid at the moment of use.
#[test]
fn tls_config_load_fails_when_file_deleted_after_validate() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-toctou");
    let dir = scratch.path().to_path_buf();
    fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    fs::write(&cert_path, b"cert-bytes").unwrap();
    fs::write(&key_path, b"key-bytes").unwrap();

    let config = TlsConfig::builder()
        .cert_path(&cert_path)
        .key_path(&key_path)
        .build()
        .unwrap();

    // Delete cert AFTER validate succeeds.
    fs::remove_file(&cert_path).unwrap();

    let err = config.load_cert().unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
}

/// ALPN protocols with unusual contents (empty strings, NUL bytes,
/// emoji) must be stored verbatim. The builder does not validate
/// ALPN strings — that's the rustls layer. We pin that contract.
#[test]
fn tls_config_alpn_preserves_arbitrary_strings() {
    let config = TlsConfig::builder()
        .alpn_protocol("")
        .alpn_protocol("h2")
        .alpn_protocol("\u{0000}weird\u{1F60A}")
        .alpn_protocol("h2") // duplicate
        .build()
        .unwrap();
    // Order is preserved; duplicates are NOT deduplicated by the builder.
    assert_eq!(
        config.alpn_protocols,
        vec!["", "h2", "\u{0000}weird\u{1F60A}", "h2"]
    );
}

/// `insecure_skip_verify` is a boolean — toggling it true then
/// false then true must round-trip correctly through `build()`.
/// Pins that the builder has no implicit state retention.
#[test]
fn tls_config_insecure_skip_verify_state_cycle() {
    let config_on = TlsConfig::builder()
        .insecure_skip_verify(true)
        .build()
        .unwrap();
    let config_off = TlsConfig::builder()
        .insecure_skip_verify(false)
        .build()
        .unwrap();
    let config_on_again = TlsConfig::builder()
        .insecure_skip_verify(true)
        .build()
        .unwrap();
    assert!(config_on.insecure_skip_verify);
    assert!(!config_off.insecure_skip_verify);
    assert!(config_on_again.insecure_skip_verify);
}

/// `TlsConfig` derives `Serialize`/`Deserialize`. A roundtrip
/// through `serde_json` must preserve all fields exactly,
/// including the `Option<PathBuf>` and `Vec<String>`. This pins
/// the on-disk shape used by the sync-config persistence layer.
#[test]
fn tls_config_json_roundtrip() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-json");
    let dir = scratch.path().to_path_buf();
    fs::create_dir_all(&dir).unwrap();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    fs::write(&cert_path, b"cert").unwrap();
    fs::write(&key_path, b"key").unwrap();

    let original = TlsConfig::builder()
        .cert_path(&cert_path)
        .key_path(&key_path)
        .ca_path(&cert_path)
        .insecure_skip_verify(true)
        .alpn_protocol("h2")
        .alpn_protocol("http/1.1")
        .build()
        .unwrap();

    let json = serde_json::to_string(&original).unwrap();
    let restored: TlsConfig = serde_json::from_str(&json).unwrap();

    assert_eq!(restored.cert_path, original.cert_path);
    assert_eq!(restored.key_path, original.key_path);
    assert_eq!(restored.ca_path, original.ca_path);
    assert_eq!(restored.insecure_skip_verify, original.insecure_skip_verify);
    assert_eq!(restored.alpn_protocols, original.alpn_protocols);
}

/// `Default::default()` for `TlsConfig` (triggered by serde
/// `#[serde(default)]` on the fields) must produce a config
/// equivalent to the minimal builder. Pins the deserialization
/// fallback for partial configs (e.g. legacy saved configs that
/// omitted a field).
#[test]
fn tls_config_json_default_resolution() {
    // Empty JSON object: all fields fall back to defaults.
    let restored: TlsConfig = serde_json::from_str("{}").unwrap();
    assert!(restored.cert_path.is_none());
    assert!(restored.key_path.is_none());
    assert!(restored.ca_path.is_none());
    assert!(!restored.insecure_skip_verify);
    assert_eq!(restored.alpn_protocols, [] as [std::string::String; 0]);

    // Partial JSON with only one field set: validate must succeed
    // because the others default to None.
    let partial = r#"{"insecure_skip_verify": true}"#;
    let restored: TlsConfig = serde_json::from_str(partial).unwrap();
    assert!(restored.insecure_skip_verify);
    assert!(restored.cert_path.is_none());
    assert!(restored.key_path.is_none());
    restored.validate().unwrap();
}

/// JSON deserialization that sets cert WITHOUT key must produce a
/// config that fails `validate()`. Pins that the on-disk format
/// cannot bypass the cert/key coupling guard.
#[test]
fn tls_config_json_cert_without_key_fails_validate() {
    let json = r#"{"cert_path": "/fixtures/cert.pem"}"#;
    let config: TlsConfig = serde_json::from_str(json).unwrap();
    let err = config.validate().unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
    assert!(err.to_string().contains("key_path"));
}

/// SEC-5: `insecure_skip_verify` is INERT configuration, and this pins that.
///
/// The finding as filed said to "warn or gate insecure_skip_verify in release
/// builds", which presumes a live insecure path. There is none: this crate has
/// no TLS implementation (no rustls/native-tls dependency, it builds no
/// `ClientConfig`), `TlsConfig` is a plain data type, and nothing in the
/// workspace reads the field. The hazard is latent — it activates the day a
/// connector is written against this struct — not present.
///
/// If a consumer is ever added and this test is deleted rather than updated,
/// that is the signal SEC-5 was waiting for: see the field docs on `TlsConfig`.
#[test]
fn insecure_skip_verify_is_inert_configuration_not_a_live_bypass() {
    assert!(
        TlsConfig::insecure_verification_is_inert(),
        "the flag is inert only while no connector consumes TlsConfig"
    );
    // Setting it true changes the stored value and nothing else. There is no
    // side effect to observe, which is precisely the point: a caller cannot
    // tell from behaviour whether verification was disabled.
    let permissive = TlsConfig::builder()
        .insecure_skip_verify(true)
        .build()
        .unwrap();
    assert!(permissive.insecure_skip_verify);
    assert!(
        permissive.validate().is_ok(),
        "the flag must not alter validation — it has no effect"
    );
}

/// The TOCTOU refusal must hold for the key and the CA bundle too, not
/// just the cert: a load that silently returned `Ok(None)` for a
/// vanished key would downgrade mutual TLS to anonymous, and for a
/// vanished CA bundle would fall back to whatever roots the connector
/// defaults to. The error must also name WHICH file failed, or the
/// operator is sent to the wrong path.
#[test]
fn tls_config_load_key_and_ca_fail_loudly_when_deleted_after_validate() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-toctou-key-ca");
    let dir = scratch.path().to_path_buf();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    let ca_path = dir.join("ca.pem");
    fs::write(&cert_path, b"cert-bytes").unwrap();
    fs::write(&key_path, b"key-bytes").unwrap();
    fs::write(&ca_path, b"ca-bytes").unwrap();

    let config = TlsConfig::builder()
        .cert_path(&cert_path)
        .key_path(&key_path)
        .ca_path(&ca_path)
        .build()
        .unwrap();

    fs::remove_file(&key_path).unwrap();
    fs::remove_file(&ca_path).unwrap();

    let err = config.load_key().unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
    assert!(
        err.to_string().contains("reading key"),
        "the failure names the key file: {err}"
    );

    let err = config.load_ca().unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
    assert!(
        err.to_string().contains("reading CA"),
        "the failure names the CA file: {err}"
    );

    // The cert that still exists still loads: the refusal is per-file,
    // not a blanket failure once any path is gone.
    assert_eq!(config.load_cert().unwrap(), Some(b"cert-bytes".to_vec()));
}

/// A CA-only config whose bundle does not exist must fail validation.
/// Accepting it would defer the failure to connect time — or worse,
/// to a silent fallback to default roots the operator never chose.
#[test]
fn tls_config_validates_ca_path_exists() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-ca-missing");
    let missing = scratch.path().join("missing-ca.pem");

    let err = TlsConfig::builder().ca_path(&missing).build().unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
    assert!(
        err.to_string().contains("missing-ca.pem"),
        "the refusal names the missing bundle: {err}"
    );
}

/// Existence is checked per file, not per pair: a present key must not
/// vouch for a missing cert, nor a present cert for a missing key.
/// The both-missing fixture cannot tell which paths the loop actually
/// visits. (Mutation survivors: dropping cert_path or key_path from
/// the existence chain both lived.)
#[test]
fn tls_config_validates_cert_and_key_existence_individually() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-tls-each-path");
    let dir = scratch.path().to_path_buf();
    let cert_path = dir.join("cert.pem");
    let key_path = dir.join("key.pem");
    fs::write(&cert_path, b"cert").unwrap();
    fs::write(&key_path, b"key").unwrap();
    let missing = dir.join("missing.pem");

    let err = TlsConfig::builder()
        .cert_path(&missing)
        .key_path(&key_path)
        .build()
        .unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));

    let err = TlsConfig::builder()
        .cert_path(&cert_path)
        .key_path(&missing)
        .build()
        .unwrap_err();
    assert!(matches!(err, SecurityError::KeyUnavailable(_)));
}
