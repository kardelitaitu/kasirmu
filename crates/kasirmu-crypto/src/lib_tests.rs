use super::*;

#[test]
fn encrypt_decrypt_roundtrip() {
    let plaintext = "my-secret-api-key-12345";
    let machine_id = "test-machine-uuid";
    let encrypted = encrypt_api_key(plaintext, machine_id).unwrap();
    assert_ne!(encrypted, plaintext);
    let decrypted = decrypt_api_key(&encrypted, machine_id).unwrap();
    assert_eq!(decrypted, plaintext);
}

#[test]
fn wrong_machine_id_fails() {
    let plaintext = "secret";
    let encrypted = encrypt_api_key(plaintext, "machine-a").unwrap();
    let result = decrypt_api_key(&encrypted, "machine-b");
    assert!(result.is_err());
}

#[test]
fn static_key_roundtrip() {
    let plaintext = "sync-api-key-value";
    let encrypted = encrypt_sync_api_key(plaintext).unwrap();
    assert_ne!(encrypted, plaintext);
    let decrypted = decrypt_sync_api_key(&encrypted).unwrap();
    assert_eq!(decrypted, plaintext);
}

#[test]
fn smtp_at_rest_roundtrip() {
    let password = "smtp-password-123";
    // F-029: now Result — encrypt failure must not fall back to plaintext.
    let encrypted = encrypt_smtp_at_rest(password).unwrap();
    assert_ne!(encrypted, password);
    let decrypted = decrypt_smtp_at_rest(&encrypted).unwrap();
    assert_eq!(decrypted, password);
}

#[test]
fn smtp_password_legacy_plaintext_passthrough() {
    // Legacy plaintext (not encrypted) should pass through unchanged.
    let legacy = "plaintext-password";
    let result = decrypt_smtp_password(legacy, "machine-id").unwrap();
    assert_eq!(result, legacy);
}

#[test]
fn profile_field_roundtrip() {
    let field = "sensitive-national-id";
    let encrypted = encrypt_profile_field(field).unwrap();
    let decrypted = decrypt_profile_field(&encrypted).unwrap();
    assert_eq!(decrypted, field);
}

#[test]
fn payment_gateway_config_roundtrip() {
    let config = r#"{"serverKey":"SB-Mid-server-xxx","clientKey":"SB-Mid-client-yyy"}"#;
    let encrypted = encrypt_payment_gateway_config(config).unwrap();
    assert_ne!(encrypted, config);
    let decrypted = decrypt_payment_gateway_config(&encrypted).unwrap();
    assert_eq!(decrypted, config);
}

#[test]
fn payment_gateway_config_legacy_plaintext_passthrough() {
    let legacy = r#"{"merchantId":"G12345"}"#;
    let result = decrypt_payment_gateway_config(legacy).unwrap();
    assert_eq!(result, legacy);
}

#[test]
fn corrupted_ciphertext_fails() {
    let result = decrypt_api_key("not-valid-base64!!!", "machine-id");
    assert!(result.is_err());
}

#[test]
fn too_short_ciphertext_fails() {
    // base64 of 5 bytes (< 12 + 16 minimum)
    let short = base64_encode(&[1, 2, 3, 4, 5]);
    let result = decrypt_api_key(&short, "machine-id");
    assert!(result.is_err());
}

#[test]
fn domain_separation() {
    let plaintext = "shared-value";
    let machine_id = "same-machine";
    let api_encrypted = encrypt_api_key(plaintext, machine_id).unwrap();
    let smtp_encrypted = encrypt_smtp_password(plaintext, machine_id).unwrap();
    // Different domains produce different ciphertexts
    assert_ne!(api_encrypted, smtp_encrypted);
    // Each decrypts with its own key only
    assert_eq!(
        decrypt_api_key(&api_encrypted, machine_id).unwrap(),
        plaintext
    );
    assert_eq!(
        decrypt_smtp_password(&smtp_encrypted, machine_id).unwrap(),
        plaintext
    );
}

#[test]
fn all_secret_types_roundtrip() {
    let val = "test-value";
    let machine = "test-machine";

    // Machine-bound
    assert_eq!(
        decrypt_api_key(&encrypt_api_key(val, machine).unwrap(), machine).unwrap(),
        val
    );
    assert_eq!(
        decrypt_smtp_password(&encrypt_smtp_password(val, machine).unwrap(), machine).unwrap(),
        val
    );

    // Static key
    assert_eq!(
        decrypt_sync_api_key(&encrypt_sync_api_key(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_sync_terminal_secret(&encrypt_sync_terminal_secret(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_pg_sync_password(&encrypt_pg_sync_password(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_rate_api_key(&encrypt_rate_api_key(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_lan_psk(&encrypt_lan_psk(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_profile_field(&encrypt_profile_field(val).unwrap()).unwrap(),
        val
    );
    assert_eq!(
        decrypt_payment_gateway_config(&encrypt_payment_gateway_config(val).unwrap()).unwrap(),
        val
    );
}

// ── F-029: master-key portable derivation ─────────────────────────

#[test]
fn master_key_overrides_portable_derivation() {
    let master = Some([0x42u8; 32]);
    // Under a master key the portable key differs from the public
    // static derivation; without one it is byte-identical to legacy.
    let with_master = portable_key_with(SMTP_AT_REST_DOMAIN, &master, derive_static_key);
    let legacy = portable_key_with(SMTP_AT_REST_DOMAIN, &None, derive_static_key);
    assert_ne!(with_master, legacy);
    assert_eq!(legacy, derive_static_key(SMTP_AT_REST_DOMAIN));

    // Same override applies to the "static"-machine-id families.
    let sync_master = portable_key_with(SYNC_API_KEY_DOMAIN, &master, |d| derive_key(d, "static"));
    let sync_legacy = portable_key_with(SYNC_API_KEY_DOMAIN, &None, |d| derive_key(d, "static"));
    assert_ne!(sync_master, sync_legacy);
    assert_eq!(sync_legacy, derive_key(SYNC_API_KEY_DOMAIN, "static"));

    // Two different domains under the same master still differ
    // (domain separation survives the HMAC step).
    assert_ne!(
        portable_key_with(SMTP_AT_REST_DOMAIN, &master, derive_static_key),
        portable_key_with(PROFILE_AT_REST_DOMAIN, &master, derive_static_key)
    );
}

#[test]
fn master_key_sealed_roundtrip() {
    // End-to-end: values written under a master key decrypt under it.
    let master = Some([0x11u8; 32]);
    let key = portable_key_with(SMTP_AT_REST_DOMAIN, &master, derive_static_key);
    let encrypted = encrypt("smtp-secret", &key).unwrap();
    let decrypted = decrypt(&encrypted, &key).unwrap();
    assert_eq!(decrypted, "smtp-secret");
}

// ── F-029: fail-closed SMTP at-rest paths ─────────────────────────

#[test]
fn encrypt_smtp_at_rest_is_result_and_roundtrips() {
    let encrypted = encrypt_smtp_at_rest("smtp-password-123").unwrap();
    assert_ne!(encrypted, "smtp-password-123");
    assert_eq!(
        decrypt_smtp_at_rest(&encrypted).unwrap(),
        "smtp-password-123"
    );
}

#[test]
fn decrypt_smtp_at_rest_distinguishes_legacy_from_tamper() {
    // Legacy plaintext (not our format) passes through.
    assert_eq!(
        decrypt_smtp_at_rest("plaintext-legacy").unwrap(),
        "plaintext-legacy"
    );
    // Well-formed ciphertext with a corrupted tag is tampering, NOT
    // legacy — it must error instead of returning the ciphertext.
    let encrypted = encrypt_smtp_at_rest("real-secret").unwrap();
    let mut bytes = encrypted.into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
    let corrupted = String::from_utf8(bytes).unwrap();
    let err = decrypt_smtp_at_rest(&corrupted).expect_err("tampered ciphertext must fail closed");
    assert!(err.to_string().contains("decryption failed"));
}

#[test]
fn decrypt_smtp_password_distinguishes_legacy_from_tamper() {
    // Legacy plaintext passes through (existing behaviour).
    assert_eq!(
        decrypt_smtp_password("plaintext-legacy", "machine").unwrap(),
        "plaintext-legacy"
    );
    // Tampered well-formed ciphertext errors (old code returned it
    // unchanged, indistinguishable from a successful decrypt).
    let encrypted = encrypt_smtp_password("real-password", "machine").unwrap();
    let mut bytes = encrypted.into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
    let corrupted = String::from_utf8(bytes).unwrap();
    assert!(decrypt_smtp_password(&corrupted, "machine").is_err());
}

#[test]
fn looks_like_ciphertext_shape_gate() {
    assert!(!looks_like_ciphertext("plaintext-legacy"));
    assert!(!looks_like_ciphertext(""));
    let encrypted = encrypt_api_key("x", "machine").unwrap();
    assert!(looks_like_ciphertext(&encrypted));
}

/// **RED (round 34).** A legacy plaintext credential written in a base64
/// dialect this crate never emits was unreadable AND unrecoverable.
///
/// `base64_encode` (`lib.rs:2128`) is `URL_SAFE_NO_PAD`, so a stored value
/// carrying `+`, `/` or `=` is provably NOT this crate's ciphertext. But
/// `base64_decode` (`lib.rs:2134`) accepts the STANDARD engines too, so
/// [`looks_like_ciphertext`] answered "our format" for it — and every reader
/// gated on that answer then refused the legacy passthrough its own doc
/// (`lib.rs:1845-1849`) promises, returning `Err` for a password the operator
/// typed. `rewrap` (`lib.rs:1745`) took the same answer and returned
/// `Ok(None)`, which the rotation reports as `Unreadable`, so the plaintext
/// credential stayed cleartext in `settings.value` for the life of the install.
///
/// A tampered ciphertext of OURS keeps URL-safe characters, so narrowing the
/// gate costs none of the tamper detection F-029 added.
#[test]
fn smtp_legacy_plaintext_in_standard_base64_is_recoverable() {
    // A pre-sealing SMTP password in the STANDARD alphabet: 40 characters
    // carrying `+` and `/`, decoding to 30 bytes — above the 12+16 floor, and a
    // length that is a multiple of four so `STANDARD_NO_PAD` accepts it.
    let legacy = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789ab+/";
    assert_eq!(legacy.len(), 40);
    assert!(legacy.contains('+') && legacy.contains('/'));
    // The dialect `base64_encode` actually emits: URL-safe, no padding.
    assert!(
        !legacy
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "fixture must carry a STANDARD-alphabet character, or it proves nothing"
    );
    assert!(
        !legacy
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'),
        "fixture must carry a STANDARD-alphabet character, or it proves nothing"
    );

    // 1. The reader must hand back what the operator stored.
    assert_eq!(decrypt_smtp_at_rest(legacy).unwrap(), legacy);

    // 2. The rotation must be able to SEAL it, not abandon it as `Unreadable`.
    let sealed = rewrap(AtRestFamily::SmtpAtRest, legacy)
        .unwrap()
        .expect("a provably-unwritten value must be recoverable, not Unreadable");
    assert_ne!(sealed, legacy, "the sealed form must not be the plaintext");
    assert_eq!(decrypt_smtp_at_rest(&sealed).unwrap(), legacy);
}

/// **RED (round 34), counter-pin.** The narrowing above must not buy the
/// readability it promises by giving up the F-029 tamper detection: a
/// ciphertext this crate actually wrote, corrupted, is still tampering.
#[test]
fn tampered_ciphertext_of_ours_still_fails_closed() {
    let encrypted = encrypt_smtp_at_rest("real-secret").unwrap();
    assert!(
        encrypted.starts_with("kasirmu.v2."),
        "fixture precondition: the writer emits envelope v2 (G5.1)"
    );
    let mut bytes = encrypted.into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
    let corrupted = String::from_utf8(bytes).unwrap();
    let err = decrypt_smtp_at_rest(&corrupted).expect_err("tampered ciphertext must fail closed");
    assert!(err.to_string().contains("decryption failed"));

    // And the rotation still must not silently seal a tampered value.
    assert!(
        rewrap(AtRestFamily::SmtpAtRest, &corrupted)
            .unwrap()
            .is_none()
    );
}
// ── Derivation-selection report ──────────────────────────────────────

// Truth table for the selection answer, exercised WITHOUT touching the process
// environment: every other test in this binary calls `portable_key`, which
// reads OZ_MASTER_KEY, so a set_var here would race them.
fn selection_from_raw(raw: Option<String>) -> bool {
    match raw {
        Some(v) => hex::decode(v.trim()).is_ok_and(|b| b.len() == 32),
        None => false,
    }
}

#[test]
fn selection_reports_only_usable_master_values() {
    let valid = "ab".repeat(32);
    assert!(
        !selection_from_raw(None),
        "unset must report the legacy selection"
    );
    assert!(
        !selection_from_raw(Some(String::default())),
        "empty must not count as set"
    );
    assert!(
        !selection_from_raw(Some("nope".into())),
        "non-hex must not count"
    );
    assert!(
        !selection_from_raw(Some(valid[..62].into())),
        "31 bytes is not a master key"
    );
    assert!(
        !selection_from_raw(Some(valid.clone() + "ab")),
        "33 bytes is not a master key"
    );
    assert!(
        selection_from_raw(Some(valid.clone())),
        "64 hex chars is the master selection"
    );
    assert!(
        selection_from_raw(Some("  ".to_string() + &valid + "  ")),
        "whitespace is trimmed by the same reader the derivation uses"
    );
}

/// The preferred name wins over the legacy alias, and the alias keeps working on
/// its own. Split from the environment read so the precedence is testable without
/// a `set_var`, which would race every other case in this binary.
#[test]
fn master_key_prefers_the_new_name_and_still_reads_the_legacy_alias() {
    assert_eq!(
        master_key_raw_from(Some("new".into()), Some("legacy".into())),
        Some("new".to_string()),
        "the documented name must win when both are set"
    );
    assert_eq!(
        master_key_raw_from(None, Some("legacy".into())),
        Some("legacy".to_string()),
        "the legacy alias keeps working: retiring it outright would orphan stored rows"
    );
    assert_eq!(
        master_key_raw_from(Some("new".into()), None),
        Some("new".to_string())
    );
    assert_eq!(master_key_raw_from(None, None), None);
}

/// The report and the derivation must never disagree: the accessor calls the
/// very reader `portable_key` branches on, so drift is a test failure rather
/// than an operator misdiagnosis.
#[test]
fn accessor_agrees_with_the_reader_the_derivation_uses() {
    assert_eq!(
        master_key_derivation_active(),
        master_key_from_env().is_some(),
        "the selection report must be the derivation own answer"
    );
    assert_eq!(
        master_key_derivation_active(),
        selection_from_raw(master_key_raw_from(
            std::env::var(MASTER_KEY_ENV).ok(),
            std::env::var(MASTER_KEY_ENV_LEGACY).ok(),
        )),
        "the selection report must match the value it describes"
    );
}

// ── Branch-tolerant reads ───────────────────────────────────────────

/// A row is accepted under whichever candidate key authenticates it, and
/// the try order does not decide the answer: the legacy key first or last
/// both open a legacy row. Exercised with explicit key lists rather than
/// through `candidate_keys`, which reads `OZ_MASTER_KEY` and would race
/// the other cases in this binary.
#[test]
fn decrypt_with_candidates_accepts_any_authenticating_key() {
    let legacy = derive_static_key(PROFILE_AT_REST_DOMAIN);
    let master = hmac_key(&[0x11u8; 32], PROFILE_AT_REST_DOMAIN);
    let row = encrypt("profile-secret", &legacy).unwrap();

    // The slice's whole point: the master branch can still read a row the
    // legacy branch wrote, in either position of the candidate list.
    assert_eq!(
        decrypt_with_candidates(&row, &[legacy, master]).unwrap(),
        "profile-secret"
    );
    assert_eq!(
        decrypt_with_candidates(&row, &[master, legacy]).unwrap(),
        "profile-secret"
    );
    // ... and tolerance is not 'any key works': a list without the key that
    // wrote the row still fails.
    assert!(decrypt_with_candidates(&row, &[master]).is_err());
    assert!(
        decrypt_with_candidates(&row, &[hmac_key(&[0x22u8; 32], PROFILE_AT_REST_DOMAIN)]).is_err()
    );
}

/// The SMTP at-rest family must read through the SAME branch-tolerant path as
/// every other portable family.
///
/// `decrypt_smtp_at_rest` was the one reader still calling the single-key
/// `portable_key`, so a row written while `OZ_MASTER_KEY` was set could not be
/// opened once the master branch was in use -- the exact orphaning the
/// branch-tolerant reader exists to prevent, and one of the blast-radius
/// locations review C1/D1 enumerates.
///
/// Exercised with explicit key lists (like the `decrypt_with_candidates` case
/// above) rather than by setting `OZ_MASTER_KEY`, which other cases in this
/// binary read and which a `set_var` here would race.
#[test]
fn smtp_at_rest_reads_are_branch_tolerant() {
    let legacy = derive_static_key(SMTP_AT_REST_DOMAIN);
    let master = hmac_key(&[0x33u8; 32], SMTP_AT_REST_DOMAIN);
    // A row the MASTER branch wrote -- unreachable for the old single-key reader.
    let row = encrypt("smtp-secret", &master).unwrap();

    // The property that matters: a master-written row opens when the master key
    // is among the candidates, in either position. `decrypt_smtp_at_rest_under`
    // is the PRODUCTION reader with its key list injected, so this asserts the
    // real path rather than a reimplementation of it.
    assert_eq!(
        decrypt_smtp_at_rest_under(&row, &[legacy, master]).unwrap(),
        "smtp-secret"
    );
    assert_eq!(
        decrypt_smtp_at_rest_under(&row, &[master, legacy]).unwrap(),
        "smtp-secret"
    );

    // Tolerance is not "any key works": without the key that wrote the row the
    // reader still fails, and it fails CLOSED rather than returning ciphertext.
    assert!(
        decrypt_smtp_at_rest_under(&row, &[hmac_key(&[0x44u8; 32], SMTP_AT_REST_DOMAIN)]).is_err()
    );

    // The legacy arm is unchanged: a value that is not ciphertext still passes
    // through byte for byte, which is the compatibility the doc promises.
    assert_eq!(
        decrypt_smtp_at_rest_under("plaintext-legacy", &[legacy]).unwrap(),
        "plaintext-legacy"
    );
}

/// With no usable `OZ_MASTER_KEY` there is exactly one candidate, so a
/// read stays byte-for-byte the single-key decrypt it was.
#[test]
fn candidate_keys_is_single_when_no_master_key_is_set() {
    if master_key_from_env().is_some() {
        return; // ambient master key: the two-candidate case is covered above
    }
    assert_eq!(
        candidate_keys(PROFILE_AT_REST_DOMAIN, derive_static_key),
        vec![derive_static_key(PROFILE_AT_REST_DOMAIN)]
    );
}

/// The flag tracks the key the portable families actually derive - a selection
/// report, not a security assertion.
#[test]
fn selection_flag_tracks_the_derived_key() {
    let active = master_key_derivation_active();
    let legacy_key = portable_key(SMTP_AT_REST_DOMAIN, derive_static_key);
    let master = master_key_from_env();
    let selected = portable_key_with(SMTP_AT_REST_DOMAIN, &master, derive_static_key);
    assert_eq!(
        active,
        selected != legacy_key,
        "the flag must be true exactly when the derived key is not the legacy one"
    );
}

// ── H1: a malformed master key fails CLOSED on write, tolerant on read ──

/// The decoded bytes of a VALID resolution.
fn valid_bytes(state: MasterKeyState) -> [u8; 32] {
    match state {
        MasterKeyState::Valid(key) => *key.as_array(),
        MasterKeyState::KnownZero(..) => panic!("resolved as known-zero, expected a valid key"),
        MasterKeyState::Absent => panic!("resolved as absent, expected a valid key"),
        MasterKeyState::Malformed(err) => {
            panic!("resolved as malformed, expected a valid key: {err}")
        }
    }
}

/// The variable a MALFORMED resolution names.
fn malformed_var(state: MasterKeyState) -> &'static str {
    match state {
        MasterKeyState::Malformed(MasterKeyError::Malformed { var }) => var,
        MasterKeyState::Absent => panic!("resolved as absent, expected malformed"),
        MasterKeyState::Valid(_) => panic!("resolved as valid, expected malformed"),
        MasterKeyState::KnownZero(..) => panic!("resolved as known-zero, expected malformed"),
        MasterKeyState::Malformed(MasterKeyError::KnownZero { .. }) => {
            panic!("resolved as known-zero error, expected malformed")
        }
    }
}

/// The whole truth table of the environment read, per the H1 ruling.
///
/// Requirement 1 (unset keeps the legacy family) and requirement 3 (a present but
/// unusable value is an ERROR, never a silent fallback) are the two halves that
/// used to be the same `None`; this pins them apart. Driven through the pure
/// resolution, because a `set_var` here would race every other case in this binary.
#[test]
fn master_key_state_truth_table() {
    let valid = "ab".repeat(32);
    assert_eq!(valid.len(), 64);

    // 1. Exactly 64 hex chars selects the master family. Case is not significant
    //    and surrounding whitespace is trimmed, exactly as before.
    assert_eq!(
        valid_bytes(master_key_state_from(Some(&valid), None)),
        [0xabu8; 32],
        "64 hex chars is the master selection"
    );
    assert_eq!(
        valid_bytes(master_key_state_from(Some(&valid.to_uppercase()), None)),
        [0xabu8; 32],
        "hex case must stay insignificant"
    );
    assert_eq!(
        valid_bytes(master_key_state_from(Some(&format!("\n {valid} \t")), None)),
        [0xabu8; 32],
        "a key pasted with surrounding whitespace trims clean and is VALID"
    );
    assert_eq!(
        valid_bytes(master_key_state_from(None, Some(&valid))),
        [0xabu8; 32],
        "the legacy alias is still read"
    );

    // 2. Absence stays today's behaviour: the legacy family, no key needed.
    assert!(
        matches!(master_key_state_from(None, None), MasterKeyState::Absent),
        "unset must keep the legacy derivation"
    );
    assert!(
        matches!(
            master_key_state_from(Some(""), None),
            MasterKeyState::Absent
        ),
        "an empty value is the documented absence, not a defect"
    );
    assert!(
        matches!(
            master_key_state_from(Some("  \t\n "), None),
            MasterKeyState::Absent
        ),
        "whitespace-only trims to empty, which is absence"
    );
    // A set-but-EMPTY preferred value does not fall through to a valid alias: the
    // precedence answer the pre-fix reader gave, preserved deliberately.
    assert!(
        matches!(
            master_key_state_from(Some(""), Some(&valid)),
            MasterKeyState::Absent
        ),
        "the preferred name is judged instead of the alias, as before"
    );

    // 3. Everything else that is present and non-empty is MALFORMED.
    let malformed = [
        (valid[..63].to_string(), "63 hex chars"),
        (format!("{valid}a"), "65 hex chars"),
        ("zz".repeat(32), "64 non-hex chars"),
        (
            format!("{} {}", &valid[..32], &valid[32..]),
            "inner whitespace",
        ),
        (
            format!("{}\n{}", &valid[..32], &valid[32..]),
            "an embedded newline",
        ),
        (format!("\"{valid}\""), "a stray quote"),
    ];
    for (raw, why) in malformed {
        assert_eq!(
            malformed_var(master_key_state_from(Some(&raw), None)),
            MASTER_KEY_ENV,
            "{why} must be malformed, not a silent legacy fallback"
        );
    }
    // The alias reports its own name, so the operator is sent to the variable that
    // actually holds the defect.
    assert_eq!(
        malformed_var(master_key_state_from(None, Some("nope"))),
        MASTER_KEY_ENV_LEGACY
    );
}

/// The error must be actionable and must not be a leak: it names the variable and
/// the expected format, and never echoes the value into a log.
#[test]
fn malformed_master_key_names_the_variable_and_format_but_never_the_value() {
    let raw = format!("{}z", "ab".repeat(31));
    let MasterKeyState::Malformed(err) = master_key_state_from(Some(&raw), None) else {
        panic!("a 63-char non-hex value must resolve as malformed");
    };
    let msg = err.to_string();
    assert!(
        msg.contains(MASTER_KEY_ENV),
        "the message must name the variable: {msg}"
    );
    assert!(
        msg.contains("64 hexadecimal characters"),
        "the message must name the expected format: {msg}"
    );
    assert!(
        !msg.contains(&raw) && !msg.contains("abab"),
        "the message must never echo the value: {msg}"
    );

    // `CryptoError::MalformedMasterKey` is transparent, so a caller that only sees
    // the crate's error channel still gets that text.
    let wrapped = CryptoError::MalformedMasterKey(err);
    assert_eq!(wrapped.to_string(), msg);
    assert!(matches!(wrapped, CryptoError::MalformedMasterKey(_)));
}

/// The ruling's core: a malformed variable must make SEALING fail, and the legacy
/// derivation must never be consulted as the fallback.
#[test]
fn a_checked_write_refuses_to_seal_under_legacy_when_the_key_is_malformed() {
    let malformed = master_key_state_from(Some("nope"), None);
    let touched = std::cell::Cell::new(false);
    let err = portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &malformed, |d| {
        touched.set(true);
        derive_static_key(d)
    })
    .expect_err("a malformed master key must refuse the write, not fall back");
    assert!(
        !touched.get(),
        "the legacy derivation must not be consulted at all"
    );
    assert!(
        matches!(err, CryptoError::MalformedMasterKey(_)),
        "the refusal must be the typed error, not a generic string: {err:?}"
    );
    assert!(err.to_string().contains(MASTER_KEY_ENV));

    // Even with an install key available. The install arm is not legacy, so this
    // is a deliberate choice: a typo must be visible, not masked.
    let install = [0x07u8; 32];
    assert!(
        portable_key_checked_from(
            SMTP_AT_REST_DOMAIN,
            Some(&install),
            &malformed,
            derive_static_key
        )
        .is_err(),
        "a typo in the variable must not be masked by an install key"
    );

    // And the same state is INVISIBLE to readers, which is why old rows survive.
    assert_eq!(
        master_key_from_state(&malformed),
        None,
        "reads treat a malformed value as absent so legacy rows still open"
    );

    // The PRE-FIX behaviour, still reachable for reads: a malformed value answers
    // `None`, and the tolerant selector then falls through to the derivation
    // computed from the public constant. That is the defect, pinned here so the
    // asymmetry (reads may, writes must not) cannot read as an accident.
    assert_eq!(
        portable_key_from(
            SMTP_AT_REST_DOMAIN,
            None,
            master_key_from_state(&malformed).as_ref(),
            derive_static_key
        ),
        derive_static_key(SMTP_AT_REST_DOMAIN),
        "the tolerant selector still yields the public legacy key in this state,          which is exactly what a WRITE must never inherit"
    );
}

/// Confidential-write policy: with no install/master key the legacy arm
/// refuses; install or master still seal.
#[test]
fn confidential_write_policy_refuses_legacy_derivation() {
    let absent = master_key_state_from(None, None);
    let err = portable_key_checked_policy_from(
        SMTP_AT_REST_DOMAIN,
        None,
        &absent,
        true,
        derive_static_key,
    )
    .expect_err("legacy write must refuse under the policy");
    assert!(matches!(err, CryptoError::LegacyDerivationRefused));
    let install = [0x07u8; 32];
    assert!(
        portable_key_checked_policy_from(
            SMTP_AT_REST_DOMAIN,
            Some(&install),
            &absent,
            true,
            derive_static_key
        )
        .is_ok(),
        "install key satisfies the policy"
    );
    assert!(
        portable_key_checked_policy_from(
            SMTP_AT_REST_DOMAIN,
            None,
            &absent,
            false,
            derive_static_key
        )
        .is_ok(),
        "policy off keeps documented legacy behaviour"
    );
}

/// A valid key keeps selecting the master family on the write path, and the
/// install key keeps winning over it (D1), unchanged.
#[test]
fn a_checked_write_uses_the_master_key_and_still_prefers_an_install_key() {
    let master = [0x42u8; 32];
    let state = master_key_state_from(Some(&hex::encode(master)), None);
    let master_key =
        portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &state, derive_static_key)
            .expect("a valid key must not refuse the write");
    assert_eq!(
        master_key,
        hmac_key(&master, SMTP_AT_REST_DOMAIN),
        "a valid key must select the master family, as before"
    );
    assert_ne!(master_key, derive_static_key(SMTP_AT_REST_DOMAIN));

    let install = [0x07u8; 32];
    assert_eq!(
        portable_key_checked_from(
            SMTP_AT_REST_DOMAIN,
            Some(&install),
            &state,
            derive_static_key
        )
        .unwrap(),
        install_key(SMTP_AT_REST_DOMAIN, &install),
        "install > master, unchanged"
    );
}

/// Requirements 1 and 4 together: with the variable unset a write is still the
/// legacy derivation, and every row written before this fix still decrypts.
#[test]
fn the_legacy_family_still_writes_and_reads_when_no_key_is_set() {
    let legacy = derive_static_key(SMTP_AT_REST_DOMAIN);
    let state = master_key_state_from(None, None);
    let key = portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &state, derive_static_key)
        .expect("an unset variable must not refuse the legacy write");
    assert_eq!(key, legacy, "unset must keep today's behaviour");

    // A row the pre-fix code wrote: the legacy key, no master candidate at all.
    let legacy_row = encrypt("written-before-the-fix", &legacy).unwrap();
    let candidates = candidate_keys_from(SMTP_AT_REST_DOMAIN, None, None, None, derive_static_key);
    assert_eq!(
        decrypt_smtp_at_rest_under(&legacy_row, &candidates)
            .expect("the pre-fix row must still open"),
        "written-before-the-fix"
    );

    // The frozen pre-v2 fixture, written under the legacy derivation, still reads.
    assert_eq!(
        decrypt_smtp_at_rest(V1_SMTP_FIXTURE).expect("frozen v1 row must still read"),
        "v1-smtp-secret"
    );

    // And a row this build writes with no key set round-trips through the reader.
    let fresh = encrypt_smtp_at_rest("fresh-secret").expect("legacy write");
    assert_eq!(decrypt_smtp_at_rest(&fresh).unwrap(), "fresh-secret");
}

/// The process-lifetime copy is not a plain array: it is overwritten in place.
/// Asserted directly, because a dropped value cannot be inspected afterwards.
#[test]
fn the_decoded_master_key_is_overwritten_in_place() {
    let mut key = MasterKeyBytes([0x5au8; 32]);
    assert!(key.as_array().iter().all(|b| *b == 0x5a));
    key.zero_in_place();
    assert_eq!(
        key.as_array(),
        &[0u8; 32],
        "the decoded bytes must be overwritten, not left in memory"
    );
}

/// The checked accessor and the tolerant report must agree on the REAL environment;
/// the checked one is the only place a malformed value becomes an error. No
/// `set_var` here — it would race every other case in this binary.
#[test]
fn the_checked_accessor_agrees_with_the_tolerant_report() {
    match master_key_from_env_checked() {
        Ok(active) => assert_eq!(
            active,
            master_key_derivation_active(),
            "Ok(true)/Ok(false) must be the same answer the derivation report gives"
        ),
        Err(err) => {
            assert!(
                !master_key_derivation_active(),
                "a malformed key is not an active derivation"
            );
            let msg = err.to_string();
            assert!(
                msg.contains(MASTER_KEY_ENV) || msg.contains(MASTER_KEY_ENV_LEGACY),
                "the error must name the offending variable: {msg}"
            );
        }
    }
}

// ── The static fallback and C1's release clause (review C1, plan §10) ─

/// The scope's other edge: with NO install key, the static fallback IS still the
/// writer.
///
/// **This test began as a tripwire and is now a positive pin.** Its original doc
/// said the release gate "must go red when this lands". The gate landed on
/// 2026-09-29 as plan §10 **option (a)** — a RE-SCOPED behavioural clause, not the
/// hard-error reading of §8.4 — so the tripwire is **discharged rather than
/// tripped**: the assertion below is still correct, and it is correct *because*
/// the clause is scoped. What it now pins is the edge the scope allows:
///
/// > in a release build the static fallback is never the WRITER **whenever a
/// > durable keychain exists**.
///
/// "Whenever a durable keychain exists" is doing real work. Every shipped install
/// is in the *other* case — NOTHING in the repository sets `OZ_MASTER_KEY` (zero
/// occurrences in `ops/`, `scripts/`, `.github/`, `.env.example`, any compose file
/// or Dockerfile), and a host with no usable keychain cannot resolve an install key
/// either — so this is the state a release build actually boots into. §10 refused
/// option (b) precisely because a hard error here would stop those installs
/// booting. The clause's affirmative half is pinned by
/// [`the_static_fallback_is_never_the_writer_when_an_install_key_exists`].
#[test]
fn the_static_fallback_is_the_default_derivation_and_is_pinned_as_reachable() {
    if master_key_from_env().is_some() {
        // Ambient master key: the fallback is not the selected branch here, and
        // this case is about the default. Covered by the branch-tolerant cases.
        return;
    }
    // `portable_key` is the PRODUCTION selector -- every at-rest write and every
    // single-key read calls it. Asserting on it, rather than on the parameterised
    // `portable_key_with` (which takes the master key as an argument and therefore
    // cannot observe this branch at all), is what makes this pin non-vacuous. The
    // first version of this test used the helper and PASSED with the production
    // selector deliberately broken -- the falsification caught it.
    let selected = portable_key(SMTP_AT_REST_DOMAIN, derive_static_key);
    assert_eq!(
        selected,
        derive_static_key(SMTP_AT_REST_DOMAIN),
        "with no master key the static derivation is selected -- if this fails, a \
         release gate was added and C1's decision was taken; invert this test \
         deliberately in the same change"
    );
}

/// **C1's release clause, re-scoped 2026-09-29 (plan §10, option (a)).**
///
/// The clause: *in a release build the static fallback is never the WRITER
/// whenever a durable keychain exists.* It survives only as a **read candidate**
/// for rows written before the upgrade — which hazard H4 requires, and which is
/// why the clause cannot be a `compile_error!` build gate: `derive_static_key`
/// must stay **compiled** for that legacy read path. The only honest assertion is
/// behavioural, and this is it.
///
/// **Both halves are asserted, because asserting only the first would also be
/// satisfied by the wrong fix** — deleting the static derivation from the
/// candidate list, which would orphan every pre-upgrade row:
///
/// 1. an install key wins the **write** arm (the clause), and
/// 2. the static derivation is **still a read candidate** (H4's requirement).
#[test]
fn the_static_fallback_is_never_the_writer_when_an_install_key_exists() {
    let install = [0x0Au8; 32];

    // 1. The clause: the install key is the writer; the static derivation is not.
    let written = portable_key_from(SMTP_AT_REST_DOMAIN, Some(&install), None, derive_static_key);
    assert_eq!(
        written,
        install_key(SMTP_AT_REST_DOMAIN, &install),
        "an install key must win the write arm"
    );
    assert_ne!(
        written,
        derive_static_key(SMTP_AT_REST_DOMAIN),
        "the static fallback must not be the writer when a durable keychain exists"
    );

    // 2. H4's requirement: the static derivation stays readable for rows written
    //    before the upgrade. This is the half that makes the clause a SCOPE and
    //    not a deletion.
    let candidates = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&install),
        None,
        None,
        derive_static_key,
    );
    assert!(
        candidates.contains(&derive_static_key(SMTP_AT_REST_DOMAIN)),
        "the static derivation must remain a READ candidate (H4) -- a fix that \
         removed it would orphan every pre-upgrade row"
    );
    assert!(
        candidates.contains(&install_key(SMTP_AT_REST_DOMAIN, &install)),
        "the install derivation must be readable by the process that wrote it (H1)"
    );
    assert_ne!(
        candidates.first(),
        Some(&derive_static_key(SMTP_AT_REST_DOMAIN)),
        "the static derivation must not be the FIRST candidate while an install \
         key exists -- it is a fallback for old rows, not the primary"
    );
}

// ── C1 slices S2a + S2b-1: the per-install key seam ──────────────────

/// The install-key derivation is HMAC-SHA256(install_secret, domain) --
/// domain separation identical in shape to the master-key derivation, so a
/// row written under a per-install key is a DIFFERENT ciphertext from one
/// written under the master key for the same domain.
#[test]
fn install_key_is_domain_separated_and_deterministic() {
    let secret = [7u8; 32];
    let a = install_key(SMTP_AT_REST_DOMAIN, &secret);
    let b = install_key(SMTP_AT_REST_DOMAIN, &secret);
    let other_domain = install_key(PROFILE_AT_REST_DOMAIN, &secret);
    let other_secret = install_key(SMTP_AT_REST_DOMAIN, &[8u8; 32]);

    assert_eq!(a, b, "same secret + same domain must derive the same key");
    assert_ne!(a, other_domain, "domains must not share a key");
    assert_ne!(a, other_secret, "different secrets must not share a key");
}

/// The install branch enters the reader's candidate list ONLY when a key is
/// installed, and it is tried FIRST.
///
/// This REPLACES the S2a-era pin that asserted the derivation could never appear
/// in `candidate_keys`. S2b-1 changes that deliberately: hazard H1 is a writer
/// using a derivation no reader tries, which bricks the install on its own rows
/// immediately, so the candidate branch ships in the same slice as the write arm.
/// What must stay true is the CONDITION — with no key installed the list is
/// byte-identical to the pre-seam list, so no existing row gains a derivation its
/// writer never used.
#[test]
fn install_key_enters_the_candidate_list_only_when_installed_and_goes_first() {
    let secret = [7u8; 32];
    let derived = install_key(SMTP_AT_REST_DOMAIN, &secret);

    // Not installed: the pre-seam list, in the pre-seam order.
    let without = candidate_keys_from(SMTP_AT_REST_DOMAIN, None, None, None, derive_static_key);
    assert_eq!(
        without,
        vec![derive_static_key(SMTP_AT_REST_DOMAIN)],
        "with no install key the candidate list must be the pre-S2b-1 list"
    );
    assert!(
        !without.contains(&derived),
        "an uninstalled derivation must never be a read candidate -- adding it \
         would widen READ acceptance for every family without any writer using it"
    );

    // Installed: present, first, and without dropping the legacy branch.
    let with = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&secret),
        None,
        None,
        derive_static_key,
    );
    assert_eq!(
        with.first(),
        Some(&derived),
        "the newest derivation is the likeliest writer, so it is tried first"
    );
    assert!(
        with.contains(&derive_static_key(SMTP_AT_REST_DOMAIN)),
        "widening for reading must not drop the legacy branch"
    );
}

/// The previous-key slot is a READ candidate and never a writer (C1 slice S2c).
///
/// A rotation promotes the NEW key and parks the OLD one in the previous slot, so
/// mid-sweep a row exists under either. This pins the two halves that make that
/// safe, and the reason a partial sweep is a brick rather than a warning.
#[test]
fn a_previous_install_key_is_a_read_candidate_and_never_a_writer() {
    let old = [1u8; 32];
    let new = [2u8; 32];
    let old_derived = install_key(SMTP_AT_REST_DOMAIN, &old);
    let new_derived = install_key(SMTP_AT_REST_DOMAIN, &new);

    // Reading mid-rotation: current first, previous second, legacy still present.
    let keys = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&new),
        Some(&old),
        None,
        derive_static_key,
    );
    assert_eq!(
        keys.first(),
        Some(&new_derived),
        "the current key is tried before the outgoing one"
    );
    assert_eq!(
        keys.get(1),
        Some(&old_derived),
        "the outgoing key is the other key a mid-sweep row can be under, so it is tried second"
    );
    assert!(
        keys.contains(&derive_static_key(SMTP_AT_REST_DOMAIN)),
        "adding the previous branch must not drop the legacy branch (hazard H4)"
    );

    // A write must use the CURRENT key. `portable_key_from` has no previous slot
    // to consult at all, which is the structural half of this guarantee; the
    // behavioural half is that the outgoing derivation cannot be produced here.
    let written = portable_key_from(SMTP_AT_REST_DOMAIN, Some(&new), None, derive_static_key);
    assert_eq!(written, new_derived, "a write uses the current key");
    assert_ne!(
        written, old_derived,
        "the outgoing key must never win a write, or a rekey that died half way \
         would leave the survivors split across two writers"
    );

    // The point of the slot, end to end: a row written under the outgoing key must
    // still open mid-rotation, and must NOT open once that key is retired.
    let row = encrypt("legacy-row", &old_derived).expect("encrypt under the outgoing key");
    assert_eq!(
        decrypt_with_candidates(&row, &keys).expect("the mid-rotation reader opens it"),
        "legacy-row",
        "a row still under the outgoing key must read while the rotation is in flight"
    );
    assert!(
        decrypt_with_candidates(&row, &[new_derived, derive_static_key(SMTP_AT_REST_DOMAIN)])
            .is_err(),
        "and it must FAIL once the outgoing key is retired — which is exactly why \
         `oz rekey` must sweep every install-key-derived row before retiring it"
    );
}

/// Outside a rotation the previous slot is absent, so the candidate list is
/// byte-identical to the pre-S2c list and no family gains a derivation its writer
/// never used.
#[test]
fn the_previous_branch_adds_nothing_outside_a_rotation() {
    let current = [3u8; 32];
    let steady = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&current),
        None,
        None,
        derive_static_key,
    );
    assert_eq!(
        steady,
        vec![
            install_key(SMTP_AT_REST_DOMAIN, &current),
            derive_static_key(SMTP_AT_REST_DOMAIN),
        ],
        "with no previous key the list must be exactly [install, legacy]; the new \
         branch must not perturb the steady state"
    );
    assert!(
        !previous_install_key_derivation_active(),
        "nothing installs a previous key in the unit-test binary; if this is now \
         true, a case primed the process global and poisoned its siblings"
    );
}

/// Every family carries its OWN domain and its OWN legacy closure (hazard H5).
///
/// Twelve families, twelve distinct domains, and rows 7–10 on `derive_static_key`
/// while rows 1–6 and the webhook / LAN-TLS rows use `derive_key(d, "static")`. Unifying the two closures — the
/// "tidy" refactor — would silently change what existing ciphertext means for one
/// group, so the difference is pinned rather than left to a comment.
#[test]
fn every_at_rest_family_has_its_own_domain_and_legacy_closure() {
    use AtRestFamily::{
        CloudExportAtRest, LanPsk, LanTlsKey, LocalApiSecret, PaymentGatewayAtRest, PgSyncPassword,
        ProfileAtRest, RateApiKey, SmtpAtRest, SyncApiKey, SyncTerminalSecret, WebhookSecret,
    };

    let families = [
        SyncApiKey,
        SyncTerminalSecret,
        PgSyncPassword,
        RateApiKey,
        LanPsk,
        LocalApiSecret,
        SmtpAtRest,
        ProfileAtRest,
        CloudExportAtRest,
        PaymentGatewayAtRest,
        WebhookSecret,
        LanTlsKey,
    ];
    let mut seen = std::collections::HashSet::new();
    for family in families {
        let (domain, legacy) = family.derivation();
        assert!(
            seen.insert(domain),
            "two families share a domain, so one key would open the other's rows: {family:?}"
        );
        let uses_static = matches!(
            family,
            SmtpAtRest | ProfileAtRest | CloudExportAtRest | PaymentGatewayAtRest
        );
        assert_eq!(
            legacy(domain) == derive_static_key(domain),
            uses_static,
            "the wrong legacy closure is attached to {family:?} (hazard H5)"
        );
    }
    assert_eq!(seen.len(), 12, "all twelve families must be distinct");
}

/// A legacy plaintext row is re-encrypted for every family, and the result opens
/// under the current key alone — which is the whole job of a rotation sweep.
///
/// The fixture differs for `LocalApiSecret` on purpose: that family accepts only its
/// real pre-encryption shape (64 lowercase hex), because its legacy form is
/// base64-shaped and the shared gate cannot tell it from ciphertext. So "a legacy
/// row" is not one string across the families, and a test that used one would
/// be asserting the wrong contract for the LocalApiSecret family. `WebhookSecret`
/// and `LanTlsKey` are in the census with the opposite expectation: they have
/// no legacy plaintext form at all (ADR-89 / ADR-88 secrets are sealed from
/// birth), so a plaintext row is unreadable to a sweep, never converted.
#[test]
fn rewrap_converts_a_legacy_plaintext_row_into_ciphertext_for_every_family() {
    use AtRestFamily::*;

    for family in [
        SyncApiKey,
        SyncTerminalSecret,
        PgSyncPassword,
        RateApiKey,
        LanPsk,
        LocalApiSecret,
        SmtpAtRest,
        ProfileAtRest,
        CloudExportAtRest,
        PaymentGatewayAtRest,
        WebhookSecret,
        LanTlsKey,
    ] {
        if matches!(family, WebhookSecret | LanTlsKey) {
            let plaintext = if family == WebhookSecret {
                format!("whsec_{}", "0123456789abcdef".repeat(4))
            } else {
                "-----BEGIN PRIVATE KEY-----\nplaintext-pem\n-----END PRIVATE KEY-----\n"
                    .to_string()
            };
            assert_eq!(
                rewrap(family, &plaintext).unwrap(),
                None,
                "{family:?} must refuse a plaintext row, not convert it"
            );
            continue;
        }
        let plaintext = match family {
            LocalApiSecret => "3f2a91c4e07b5d6812ab34cd56ef7890a1b2c3d4e5f60718293a4b5c6d7e8f90",
            _ => "kafe-lima-0725",
        };
        let rewritten = rewrap(family, plaintext)
            .unwrap_or_else(|e| panic!("{family:?} rewrap failed: {e}"))
            .unwrap_or_else(|| panic!("{family:?} refused a plaintext legacy row"));
        assert_ne!(rewritten, plaintext, "{family:?} did not encrypt");
        assert!(
            looks_like_ciphertext(&rewritten),
            "{family:?} produced something that is not ciphertext-shaped"
        );
        assert!(
            opens_under_current_key_only(family, &rewritten),
            "{family:?}: a rewritten row must open under the current key alone, or \
             retiring the outgoing key would orphan it"
        );
        assert!(
            !opens_under_current_key_only(family, plaintext),
            "{family:?}: the legacy plaintext must NOT pass the verification — it is \
             exactly the row the sweep exists to convert"
        );
    }
}

/// `local_api.secret` is the one family whose legacy plaintext is base64-SHAPED, so
/// it uses a positive discriminator instead of the shared shape gate. This pins
/// both halves: the collision that makes the gate unusable, and the refusal that
/// the positive test buys (a shape-gated family would happily "migrate" junk).
#[test]
fn the_local_api_family_uses_a_positive_legacy_test_not_the_shape_gate() {
    use AtRestFamily::{LocalApiSecret, SyncApiKey};

    let legacy = "3f2a91c4e07b5d6812ab34cd56ef7890a1b2c3d4e5f60718293a4b5c6d7e8f90";
    assert_eq!(legacy.len(), 64);
    assert!(
        is_legacy_local_api_secret(legacy),
        "the shipped generator's shape must be recognised"
    );
    assert!(
        looks_like_ciphertext(legacy),
        "THE COLLISION: the legacy value passes the crate's own ciphertext shape \
         test, which is why this family cannot use the shared gate"
    );

    assert!(
        rewrap(LocalApiSecret, legacy).unwrap().is_some(),
        "the real legacy shape must be migrated, not refused"
    );

    // The discriminator's value: short junk is NOT the legacy shape, so the positive
    // test refuses it. A family using `!looks_like_ciphertext` would have encrypted
    // it — turning a corrupt row into a confident-looking ciphertext row.
    assert!(
        !is_legacy_local_api_secret("short-junk"),
        "the positive test must not accept arbitrary junk"
    );
    assert_eq!(
        rewrap(LocalApiSecret, "short-junk").unwrap(),
        None,
        "local_api.secret must refuse a value that is neither readable nor the legacy shape"
    );
    assert!(
        rewrap(SyncApiKey, "short-junk").unwrap().is_some(),
        "and the contrast: a shape-gated family DOES migrate it, which is the \
         behaviour the positive test deliberately does not copy"
    );
}

/// A value we cannot read is left ALONE. Overwriting it would destroy whatever a
/// key restore could still open — the one outcome a sweep must never produce.
#[test]
fn rewrap_leaves_a_foreign_or_corrupt_value_untouched() {
    // Ciphertext-shaped, but written under a key no candidate list contains.
    let foreign = encrypt("someone-elses-row", &[0x99u8; 32]).unwrap();
    assert!(looks_like_ciphertext(&foreign));
    assert_eq!(
        rewrap(AtRestFamily::SyncApiKey, &foreign).unwrap(),
        None,
        "an unreadable ciphertext-shaped row must be skipped, not re-encrypted over"
    );
}

/// With no key installed the derivation reports inactive — hazard H2's guard.
///
/// This REPLACES the S2a-era pin that asserted the seam was dormant *by
/// construction*. S2b-1 makes the mechanism real, so what is pinned now is the
/// behaviour that matters: a process that installs no key — which is every
/// process until S2b-2 wires the keychain read at boot — must report inactive and
/// derive exactly as before.
///
/// Nothing in this binary calls `set_install_key`, and that is deliberate: the
/// global cannot be un-set, so installing one here would change the derivation
/// for every other case in this file. The real global is driven in
/// `tests/at_rest_key_lifecycle.rs`, which runs as its own process.
#[test]
fn install_key_derivation_is_inactive_until_a_key_is_installed() {
    assert!(
        !install_key_derivation_active(),
        "no key is installed in the unit-test binary; if this now returns true, a \
         case installed one into the process global and poisoned its siblings"
    );
}

/// Precedence is install > master > legacy (D1, answered 2026-09-29).
///
/// Exercised through `portable_key_from` with every source injected, because the
/// process global cannot be un-set and a `set_var` for the master key would race
/// every other case in this binary.
#[test]
fn install_key_wins_over_master_and_legacy() {
    let install = [0x07u8; 32];
    let master = [0x42u8; 32];

    let all_three = portable_key_from(
        SMTP_AT_REST_DOMAIN,
        Some(&install),
        Some(&master),
        derive_static_key,
    );
    assert_eq!(
        all_three,
        hmac_key(&install, SMTP_AT_REST_DOMAIN),
        "the per-install key is the real key once it exists, so it must win"
    );
    assert_ne!(all_three, hmac_key(&master, SMTP_AT_REST_DOMAIN));
    assert_ne!(all_three, derive_static_key(SMTP_AT_REST_DOMAIN));

    // Without an install key the master override still beats legacy...
    assert_eq!(
        portable_key_from(SMTP_AT_REST_DOMAIN, None, Some(&master), derive_static_key),
        hmac_key(&master, SMTP_AT_REST_DOMAIN)
    );
    // ...and with neither source the family's legacy derivation runs, unchanged.
    assert_eq!(
        portable_key_from(SMTP_AT_REST_DOMAIN, None, None, derive_static_key),
        derive_static_key(SMTP_AT_REST_DOMAIN)
    );
}

/// Hazards H1 and H4 together, through the PRODUCTION reader.
///
/// H1: a row written under an installed key is readable while that key is a
/// candidate — the self-brick the slice exists to prevent.
/// H4: a row written under the legacy derivation still reads once a key exists.
///
/// Driven through `decrypt_smtp_at_rest_under`, the production read with its key
/// list injected, so this asserts the real path rather than a reimplementation.
#[test]
fn install_key_rows_read_and_legacy_rows_survive_the_upgrade() {
    let install = [0x09u8; 32];
    let derived = install_key(SMTP_AT_REST_DOMAIN, &install);

    // H4: written BEFORE the key existed, under the legacy derivation.
    let legacy_row = encrypt(
        "written-before-upgrade",
        &derive_static_key(SMTP_AT_REST_DOMAIN),
    )
    .unwrap();
    // H1: written AFTER, under the installed key.
    let install_row = encrypt("written-after-upgrade", &derived).unwrap();

    let candidates = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&install),
        None,
        None,
        derive_static_key,
    );
    assert_eq!(
        decrypt_smtp_at_rest_under(&legacy_row, &candidates).expect("legacy row must still read"),
        "written-before-upgrade",
        "H4: the upgrade must not orphan rows written under the legacy derivation"
    );
    assert_eq!(
        decrypt_smtp_at_rest_under(&install_row, &candidates).expect("install row must read"),
        "written-after-upgrade",
        "H1: a writer's own rows must be readable by the same process"
    );

    // The pre-upgrade reader CANNOT open the new row — which is exactly why the
    // candidate branch had to ship in the same slice as the write arm.
    assert!(
        decrypt_smtp_at_rest_under(&install_row, &[derive_static_key(SMTP_AT_REST_DOMAIN)])
            .is_err(),
        "an install-key row is unreadable without the install branch: H1's failure mode"
    );
}

/// S2b-1's own gate: with no key installed, nothing on the production path moved.
///
/// Asserts the PRODUCTION selector and the production candidate list rather than
/// the injectable helpers, so the pin cannot pass while the real path is broken.
#[test]
fn no_install_key_leaves_the_production_path_unchanged() {
    assert!(
        !install_key_derivation_active(),
        "a case installed a key into the process global and poisoned this one"
    );
    let ambient_master = master_key_from_env();

    // `portable_key` is what every at-rest write calls.
    let expected = match ambient_master {
        Some(m) => hmac_key(&m, SMTP_AT_REST_DOMAIN),
        None => derive_static_key(SMTP_AT_REST_DOMAIN),
    };
    assert_eq!(
        portable_key(SMTP_AT_REST_DOMAIN, derive_static_key),
        expected,
        "with no install key the selection must be the pre-S2b-1 selection"
    );

    // The candidate list must not have gained an arm.
    assert_eq!(
        candidate_keys(SMTP_AT_REST_DOMAIN, derive_static_key).len(),
        if ambient_master.is_some() { 2 } else { 1 },
        "an uninstalled derivation must not widen the read candidate list"
    );
}

/// A row written under the install key round-trips through it, and fails
/// under the legacy and master derivations -- the property S2c will rely on.
#[test]
fn install_key_round_trips_and_is_not_interchangeable() {
    let secret = [7u8; 32];
    let key = install_key(SMTP_AT_REST_DOMAIN, &secret);
    let ciphertext = encrypt("sk-install-secret", &key).expect("encrypt under install key");

    assert_eq!(
        decrypt(&ciphertext, &key).expect("decrypt under the same key"),
        "sk-install-secret"
    );
    assert!(
        decrypt(&ciphertext, &derive_static_key(SMTP_AT_REST_DOMAIN)).is_err(),
        "the public-constant derivation must not open an install-key row"
    );
}

// ── C14(a): the local-API secret family ──────────────────────────────

/// The new family round-trips and is not interchangeable with its siblings.
#[test]
fn local_api_secret_round_trips_and_is_not_interchangeable() {
    let secret = "0123456789abcdef".repeat(4); // the exact legacy shape, 64 hex
    let ciphertext = encrypt_local_api_secret(&secret).expect("encrypt");

    assert_ne!(ciphertext, secret, "the stored form must not be the secret");
    assert_eq!(
        decrypt_local_api_secret(&ciphertext).expect("decrypt"),
        secret
    );

    // Domain separation: a sibling reader must not open this family's row.
    assert!(decrypt_lan_psk(&ciphertext).is_err());
    assert!(decrypt_sync_api_key(&ciphertext).is_err());
    assert!(decrypt_smtp_at_rest(&ciphertext).is_err());
}

/// **The C14(a) hazard, pinned.** The legacy plaintext shape PASSES the crate's
/// only shape test, so a passthrough gated on it would never fire — every
/// pre-upgrade row would surface as a decrypt ERROR instead of reading. This
/// asserts the collision, asserts the resulting failure, and asserts that the
/// ciphertext this family writes can never be mistaken for the legacy shape
/// (which is what lets the caller discriminate *positively*).
#[test]
fn local_api_secret_legacy_shape_collides_with_the_shape_test() {
    let legacy = "0123456789abcdef".repeat(4);
    assert_eq!(legacy.len(), 64);

    // 1. The collision: the legacy value IS "ciphertext-shaped" to the repo's
    //    only predicate, because 64 hex chars are valid base64 and decode to 48
    //    bytes — past the 12 nonce + 16 tag bar. This is exactly why the generic
    //    fail-closed reader cannot serve this family.
    assert!(
        looks_like_ciphertext(&legacy),
        "a 64-char hex secret passes looks_like_ciphertext; if this ever goes \
         false, the generic reader would still be the wrong design here"
    );

    // 2. And it genuinely does NOT decrypt under this family's key — so the
    //    generic reader would have failed closed on every existing install.
    assert!(
        decrypt_local_api_secret(&legacy).is_err(),
        "the legacy plaintext must not decrypt; this error is what the generic \
         reader would have surfaced as a bricked local API"
    );

    // 3. The ciphertext is 12 + 64 + 16 = 92 bytes -> 124 base64url chars, so it
    //    is disjoint from the 64-char legacy shape on BOTH length and alphabet.
    let ciphertext = encrypt_local_api_secret(&legacy).expect("encrypt");
    assert_ne!(
        ciphertext.len(),
        64,
        "ciphertext length must be disjoint from the legacy shape"
    );
    assert!(
        !ciphertext
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)),
        "ciphertext must never look like lowercase hex"
    );
}

// ── ADR-89: the webhook signing-secret family ────────────────────────

/// The webhook family round-trips its real plaintext shape (`whsec_` + 64
/// hex) under envelope v2 and is not interchangeable with its siblings.
#[test]
fn webhook_secret_round_trips_and_is_not_interchangeable() {
    let secret = format!("whsec_{}", "0123456789abcdef".repeat(4));
    let ciphertext = encrypt_webhook_secret(&secret).expect("encrypt");

    assert_ne!(ciphertext, secret, "the stored form must not be the secret");
    assert!(
        ciphertext.starts_with("kasirmu.v2."),
        "writer must emit the v2 envelope, got {ciphertext}"
    );
    assert_eq!(
        decrypt_webhook_secret(&ciphertext).expect("decrypt"),
        secret
    );
    assert!(is_current_envelope(
        AtRestFamily::WebhookSecret,
        &ciphertext
    ));
    assert!(opens_under_current_key_only(
        AtRestFamily::WebhookSecret,
        &ciphertext
    ));

    // Domain separation, both directions.
    assert!(decrypt_local_api_secret(&ciphertext).is_err());
    assert!(decrypt_sync_api_key(&ciphertext).is_err());
    assert!(decrypt_smtp_at_rest(&ciphertext).is_err());
    let sibling = encrypt_local_api_secret(&secret).expect("encrypt sibling");
    assert!(decrypt_webhook_secret(&sibling).is_err());
}

/// **The ADR-89 trap, pinned.** There is no legacy plaintext form: secrets
/// are sealed from birth, so `accepts_legacy_plaintext` is explicitly false
/// for this family. The plaintext shape (`whsec_` + 64 hex) LOOKS
/// ciphertext-shaped, but it never passes the crate's shape test: 70
/// characters is 2 mod 4, so canonical base64url-no-pad requires the final
/// character's low four bits to be zero, and no hex character satisfies
/// that. The shared gate (`!looks_like_ciphertext`) would therefore
/// classify a stored plaintext secret as legacy plaintext — a passthrough
/// reader would hand it back and a sweep would seal over it as if it were
/// a pre-encryption row. Both must refuse plaintext instead, of the real
/// shape and of no shape at all.
#[test]
fn webhook_secret_plaintext_is_refused_never_passed_through() {
    let plaintext = format!("whsec_{}", "0123456789abcdef".repeat(4));
    assert!(
        !looks_like_ciphertext(&plaintext),
        "THE TRAP: whsec_+64hex fails the shape test, so the shared legacy \
         gate would accept it as legacy plaintext; the explicit false in \
         accepts_legacy_plaintext is the only thing refusing it"
    );
    for value in [plaintext.as_str(), "not-a-secret", ""] {
        assert!(
            decrypt_webhook_secret(value).is_err(),
            "plaintext {value:?} must be refused, never passed through"
        );
        assert_eq!(
            rewrap(AtRestFamily::WebhookSecret, value).unwrap(),
            None,
            "a sweep must leave a plaintext webhook row untouched: {value:?}"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::WebhookSecret, value).unwrap(),
            RewrapOutcome::Unreadable,
            "plaintext is unreadable to this family, not legacy: {value:?}"
        );
        assert!(
            !AtRestFamily::WebhookSecret.accepts_legacy_plaintext(value),
            "accepts_legacy_plaintext is explicitly false: {value:?}"
        );
    }
}

// ── ADR-88: the LAN TLS private-key family ───────────────────────────

/// A synthetic PKCS#8-shaped PEM: the real plaintext shape the LAN
/// listener stores sealed.
const LAN_TLS_PEM: &str = "-----BEGIN PRIVATE KEY-----\n\
                           MC4CAQAwBQYDK2VwBCIEIExampleSyntheticKeyMaterialOnly0000\n\
                           -----END PRIVATE KEY-----\n";

/// The LAN TLS family round-trips a PEM under envelope v2 and is not
/// interchangeable with its siblings (ADR-88 D3).
#[test]
fn lan_tls_key_round_trips_and_is_not_interchangeable() {
    let ciphertext = encrypt_lan_tls_key(LAN_TLS_PEM).expect("encrypt");

    assert_ne!(
        ciphertext, LAN_TLS_PEM,
        "the stored form must not be the key"
    );
    assert!(
        !ciphertext.contains("PRIVATE KEY"),
        "no PEM armour may survive sealing"
    );
    assert!(
        ciphertext.starts_with("kasirmu.v2."),
        "writer must emit the v2 envelope, got {ciphertext}"
    );
    assert_eq!(
        decrypt_lan_tls_key(&ciphertext).expect("decrypt"),
        LAN_TLS_PEM
    );
    assert!(is_current_envelope(AtRestFamily::LanTlsKey, &ciphertext));
    assert!(opens_under_current_key_only(
        AtRestFamily::LanTlsKey,
        &ciphertext
    ));

    // Domain separation, both directions: a sibling family's ciphertext
    // is refused here, and this family's is refused by the siblings.
    assert!(decrypt_local_api_secret(&ciphertext).is_err());
    assert!(decrypt_webhook_secret(&ciphertext).is_err());
    assert!(decrypt_lan_psk(&ciphertext).is_err());
    let sibling = encrypt_webhook_secret(LAN_TLS_PEM).expect("encrypt sibling");
    assert!(decrypt_lan_tls_key(&sibling).is_err());
    let sibling = encrypt_local_api_secret(LAN_TLS_PEM).expect("encrypt sibling");
    assert!(decrypt_lan_tls_key(&sibling).is_err());
}

/// **Sealed from birth (ADR-88 D3).** There is no legacy plaintext era:
/// a stored plaintext PEM is corruption or a transplant, so the reader
/// refuses it and a rotation sweep leaves it unreadable — never passes
/// it through, never seals over it.
#[test]
fn lan_tls_key_plaintext_pem_is_refused_never_passed_through() {
    for value in [LAN_TLS_PEM, "not-a-key", ""] {
        assert!(
            decrypt_lan_tls_key(value).is_err(),
            "plaintext {value:?} must be refused, never passed through"
        );
        assert_eq!(
            rewrap(AtRestFamily::LanTlsKey, value).unwrap(),
            None,
            "a sweep must leave a plaintext LAN TLS row untouched: {value:?}"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::LanTlsKey, value).unwrap(),
            RewrapOutcome::Unreadable,
            "plaintext is unreadable to this family, not legacy: {value:?}"
        );
        assert!(
            !AtRestFamily::LanTlsKey.accepts_legacy_plaintext(value),
            "accepts_legacy_plaintext is explicitly false: {value:?}"
        );
    }
}

// ── G5.1 envelope v2 ─────────────────────────────────────────────────

/// V1 fixtures generated with the PRE-v2 format exactly as shipped:
/// base64url(nonce(0..12) || AES-256-GCM(plaintext) || tag), no AAD, under
/// each family's legacy derivation. These bytes are frozen: a reader that
/// cannot open them orphans every credential written before v2.
const V1_SYNC_FIXTURE: &str = "AAECAwQFBgcICQoL4tBS2f36QaQv0TtSqmebh8tG5x1tDmVMJ99C-Qwx4gmK";
const V1_SMTP_FIXTURE: &str = "AAECAwQFBgcICQoL2whl4px4OUfw_QPunnrZODyO2m459dpThyLM_i_A";
const V1_API_FIXTURE: &str = "AAECAwQFBgcICQoLTONJxKcj3aADkAVaHgTF9s5RbbAKZCZBzgaMZdATH0u0";

#[test]
fn v1_fixture_rows_still_decrypt() {
    assert_eq!(
        decrypt_sync_api_key(V1_SYNC_FIXTURE).expect("v1 sync row must read"),
        "v1-fixture-secret"
    );
    assert_eq!(
        decrypt_smtp_at_rest(V1_SMTP_FIXTURE).expect("v1 smtp row must read"),
        "v1-smtp-secret"
    );
    assert_eq!(
        decrypt_api_key(V1_API_FIXTURE, "fixture-machine").expect("v1 machine row must read"),
        "v1-license-secret"
    );
    assert_eq!(survey_envelope(V1_SYNC_FIXTURE), EnvelopeSurvey::V1);
    assert!(has_ciphertext_shape(V1_SYNC_FIXTURE));
}

#[test]
fn writer_emits_v2_with_key_id_and_roundtrips_every_family() {
    let sealed = encrypt_sync_api_key("v2-secret").expect("encrypt");
    assert!(
        sealed.starts_with("kasirmu.v2."),
        "writer must emit the v2 envelope, got {sealed}"
    );
    let EnvelopeSurvey::V2 { key_id } = survey_envelope(&sealed) else {
        panic!("survey must classify writer output as v2: {sealed}");
    };
    assert_eq!(key_id.len(), 16, "key id is 8 bytes hex");
    assert!(
        key_id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    assert_eq!(key_id, current_key_id(AtRestFamily::SyncApiKey));
    assert_eq!(decrypt_sync_api_key(&sealed).unwrap(), "v2-secret");
    assert!(has_ciphertext_shape(&sealed));
    assert!(is_current_envelope(AtRestFamily::SyncApiKey, &sealed));

    // Machine-bound families carry the envelope too.
    let machine = encrypt_api_key("lic", "machine-a").expect("encrypt");
    assert!(machine.starts_with("kasirmu.v2."), "got {machine}");
    assert_eq!(decrypt_api_key(&machine, "machine-a").unwrap(), "lic");
    assert!(decrypt_api_key(&machine, "machine-b").is_err());
}

#[test]
fn unknown_envelope_version_is_refused_never_passed_through() {
    let sealed = encrypt_smtp_at_rest("real-secret").expect("encrypt");
    let future = sealed.replacen("kasirmu.v2.", "kasirmu.v3.", 1);
    // Passthrough family: a future envelope is NOT legacy plaintext.
    let err = decrypt_smtp_at_rest(&future).expect_err("v3 must refuse");
    assert!(
        err.to_string().contains("unsupported") && err.to_string().contains("v3"),
        "error must name the unsupported version: {err}"
    );
    assert_eq!(
        survey_envelope(&future),
        EnvelopeSurvey::UnknownVersion { version: 3 }
    );
    assert!(has_ciphertext_shape(&future));
    // A sweep must not seal over a row it cannot read.
    assert_eq!(rewrap(AtRestFamily::SmtpAtRest, &future).unwrap(), None);
    assert_eq!(
        rewrap_resumable(AtRestFamily::SmtpAtRest, &future).unwrap(),
        RewrapOutcome::Unreadable
    );
    // Malformed v2 (bad key id / truncated payload) also refuses.
    for bad in [
        "kasirmu.v2.nothexnothexnot1.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "kasirmu.v2.0123456789abcdef.short",
        "kasirmu.v2.0123456789abcdef.",
        "kasirmu.v2..AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    ] {
        assert!(decrypt_smtp_at_rest(bad).is_err(), "{bad} must refuse");
        assert_eq!(survey_envelope(bad), EnvelopeSurvey::Malformed, "{bad}");
        assert!(has_ciphertext_shape(bad), "{bad}");
    }
}

#[test]
fn tampered_v2_header_or_payload_fails_closed() {
    let sealed = encrypt_smtp_at_rest("real-secret").expect("encrypt");
    // Flip a payload character.
    let mut bytes = sealed.clone().into_bytes();
    let last = bytes.len() - 1;
    bytes[last] = if bytes[last] == b'A' { b'B' } else { b'A' };
    let corrupted = String::from_utf8(bytes).unwrap();
    assert!(decrypt_smtp_at_rest(&corrupted).is_err());
    // Relabel with another well-formed key id: the header is AAD-bound and
    // the kid must match the opening key, so this must not open.
    let EnvelopeSurvey::V2 { key_id } = survey_envelope(&sealed) else {
        panic!("v2 expected");
    };
    let other_kid = if key_id == "0000000000000000" {
        "1111111111111111"
    } else {
        "0000000000000000"
    };
    let relabelled = sealed.replacen(&key_id, other_kid, 1);
    assert!(
        decrypt_smtp_at_rest(&relabelled).is_err(),
        "a relabelled key id must not open"
    );
    assert!(!is_current_envelope(AtRestFamily::SmtpAtRest, &relabelled));
    // Corrupting the brand must not demote the envelope to legacy
    // plaintext in a passthrough family.
    let brand_corrupted = sealed.replacen("kasirmu", "kasirAu", 1);
    assert!(
        decrypt_smtp_at_rest(&brand_corrupted).is_err(),
        "brand-corrupted envelope must refuse, not pass through"
    );
}

#[test]
fn rewrap_is_resumable_and_idempotent() {
    // A v1 row converts to v2-current exactly once.
    let first = rewrap_resumable(AtRestFamily::SyncApiKey, V1_SYNC_FIXTURE).expect("rewrap");
    let RewrapOutcome::Rewritten(converted) = first else {
        panic!("v1 row must be rewritten, got {first:?}");
    };
    assert!(converted.starts_with("kasirmu.v2."));
    assert_eq!(
        decrypt_sync_api_key(&converted).unwrap(),
        "v1-fixture-secret"
    );
    assert!(is_current_envelope(AtRestFamily::SyncApiKey, &converted));

    // Resuming the sweep over the converted row is a no-op, byte for byte,
    // through BOTH the resumable and the legacy rewrap entry points.
    assert_eq!(
        rewrap_resumable(AtRestFamily::SyncApiKey, &converted).unwrap(),
        RewrapOutcome::AlreadyCurrent
    );
    assert_eq!(
        rewrap(AtRestFamily::SyncApiKey, &converted).unwrap(),
        Some(converted.clone()),
        "rewrap of a current row must return it unchanged"
    );

    // Survey without decrypting: v1 vs v2 vs plaintext are distinguishable,
    // which is what makes an interrupted sweep resumable.
    assert_eq!(survey_envelope(V1_SYNC_FIXTURE), EnvelopeSurvey::V1);
    assert!(matches!(
        survey_envelope(&converted),
        EnvelopeSurvey::V2 { .. }
    ));
    assert_eq!(
        survey_envelope("plaintext-legacy"),
        EnvelopeSurvey::LegacyPlaintext
    );
    assert!(!has_ciphertext_shape("plaintext-legacy"));
    assert!(!is_current_envelope(
        AtRestFamily::SyncApiKey,
        V1_SYNC_FIXTURE
    ));
}

#[test]
fn v2_key_id_separates_families_and_derivations() {
    // Same plaintext, different families: different kids (derived-key bound).
    let sync = encrypt_sync_api_key("shared").unwrap();
    let lan = encrypt_lan_psk("shared").unwrap();
    let (EnvelopeSurvey::V2 { key_id: a }, EnvelopeSurvey::V2 { key_id: b }) =
        (survey_envelope(&sync), survey_envelope(&lan))
    else {
        panic!("both must be v2");
    };
    assert_ne!(a, b, "kid must bind the family derivation");
    assert_ne!(
        current_key_id(AtRestFamily::SyncApiKey),
        current_key_id(AtRestFamily::LanPsk)
    );
    // A v2 row does not open under a sibling family.
    assert!(decrypt_lan_psk(&sync).is_err());
}

// ── M3c: the licence api_key family ──────────────────────────────────

/// THE MIGRATION PROOF. A licence key sealed by the M3c writer must NOT open
/// under the retired machine-id derivation — that derivation is reconstructible
/// from the host, so a row still sealed by it was reproducible by anyone holding
/// the database. Proving the negative here is what makes "the family changed" a
/// measurement rather than a claim.
#[test]
fn license_api_key_new_write_is_not_readable_by_the_machine_derivation() {
    let plaintext = "oz-live-licence-key-m3c";
    let sealed = encrypt_license_api_key(plaintext).expect("encrypt");

    // The retired derivation: SHA-256(API_KEY_DOMAIN || machine_id), which is
    // exactly what encrypt_api_key writes and this row must not answer to.
    let machine_key = derive_key(API_KEY_DOMAIN, "machine-a");
    assert!(
        decrypt(&sealed, &machine_key).is_err(),
        "a post-M3c licence row must not open under the machine-id derivation"
    );

    // It opens through the licence reader, and stays portable by design: the
    // machine id is only the legacy candidate, so a sibling machine opens it too.
    assert_eq!(
        decrypt_license_api_key(&sealed, "machine-a").expect("reads"),
        plaintext
    );
    assert_eq!(
        decrypt_license_api_key(&sealed, "machine-b").expect("portable"),
        plaintext
    );
    assert!(has_ciphertext_shape(&sealed), "the row is an envelope");
    assert!(
        is_current_license_api_key_seal(&sealed),
        "a fresh write is current, so a read has nothing to re-seal"
    );
}

/// Backward compatibility: a row sealed by the pre-M3c writer still reads, and
/// stays bound to the machine that wrote it (only the LEGACY arm resolves it).
#[test]
fn license_api_key_legacy_machine_row_still_reads() {
    let legacy = encrypt_api_key("oz-live-legacy-key", "machine-a").expect("encrypt");

    assert_eq!(
        decrypt_license_api_key(&legacy, "machine-a").expect("legacy row must read"),
        "oz-live-legacy-key"
    );
    // The same public reader the daemon and the bridge always called keeps
    // working, which is why no read call site has to change for the upgrade.
    assert_eq!(
        decrypt_api_key(&legacy, "machine-a").expect("decrypt_api_key delegates"),
        "oz-live-legacy-key"
    );
    assert!(
        decrypt_license_api_key(&legacy, "machine-b").is_err(),
        "the legacy row is still machine-bound, so another machine cannot open it"
    );
    assert!(
        !is_current_license_api_key_seal(&legacy),
        "a legacy row is stale, so a read must re-seal it"
    );
}

/// Re-seal on read: the value the bridge writes back is the new form, and the
/// machine derivation that used to open the row no longer does.
#[test]
fn license_api_key_reseal_converts_the_legacy_row_to_the_current_form() {
    let legacy = encrypt_api_key("oz-live-needs-reseal", "machine-a").expect("encrypt legacy");
    let plaintext = decrypt_license_api_key(&legacy, "machine-a").expect("open legacy");

    let resealed = encrypt_license_api_key(&plaintext).expect("re-seal");
    assert_ne!(resealed, legacy, "the stored form must change");
    assert!(is_current_license_api_key_seal(&resealed));
    assert!(
        decrypt(&resealed, &derive_key(API_KEY_DOMAIN, "machine-a")).is_err(),
        "the re-sealed row must be dead to the machine derivation"
    );
    assert_eq!(
        decrypt_license_api_key(&resealed, "machine-a").expect("reads after re-seal"),
        plaintext
    );
}

/// A master key that is present but malformed must REFUSE the write. This drives
/// the exact arm encrypt_license_api_key reaches through portable_key_checked: the
/// injected seam exists because the master-key state is a process-wide cache no
/// test may mutate without racing its siblings.
#[test]
fn license_api_key_writer_refuses_a_malformed_master_key() {
    let err = portable_key_checked_from(
        LICENSE_API_KEY_DOMAIN,
        None,
        &MasterKeyState::Malformed(MasterKeyError::Malformed {
            var: MASTER_KEY_ENV,
        }),
        |d| derive_key(d, "static"),
    )
    .expect_err("a malformed master key must refuse the seal");
    assert!(
        matches!(err, CryptoError::MalformedMasterKey(_)),
        "the refusal must name the master key, got {err:?}"
    );

    // The same state does NOT stop reads: the licence reader still opens legacy
    // rows, which is what lets an operator fix the variable and keep trading.
    let legacy = encrypt_api_key("oz-live-read-through-bad-master", "machine-a").expect("legacy");
    assert_eq!(
        decrypt_license_api_key(&legacy, "machine-a").expect("reads stay tolerant"),
        "oz-live-read-through-bad-master"
    );
}

/// The writer's precedence is install > master > the family's legacy closure.
#[test]
fn license_api_key_writer_prefers_install_then_master() {
    let legacy = |d: &[u8]| derive_key(d, "static");

    // 1. install key wins when one is installed in this process.
    let install = [0x5A; 32];
    assert_eq!(
        portable_key_checked_from(
            LICENSE_API_KEY_DOMAIN,
            Some(&install),
            &MasterKeyState::Absent,
            legacy
        )
        .expect("install arm"),
        hmac_key(&install, LICENSE_API_KEY_DOMAIN)
    );

    // 2. otherwise a valid master key derives the writer key.
    let master = [0x11; 32];
    assert_eq!(
        portable_key_checked_from(
            LICENSE_API_KEY_DOMAIN,
            None,
            &MasterKeyState::Valid(MasterKeyBytes(master)),
            legacy
        )
        .expect("master arm"),
        hmac_key(&master, LICENSE_API_KEY_DOMAIN)
    );

    // 3. with neither, the portable legacy closure — never the machine id.
    assert_eq!(
        portable_key_checked_from(
            LICENSE_API_KEY_DOMAIN,
            None,
            &MasterKeyState::Absent,
            legacy
        )
        .expect("legacy arm"),
        derive_key(LICENSE_API_KEY_DOMAIN, "static")
    );
}

#[test]
fn audit_chain_mac_is_keyed_and_domain_separated() {
    let secret = [7u8; 32];
    let other = [8u8; 32];
    let mac = audit_chain_mac_with_secret(&secret, b"3|headhash");
    assert_eq!(mac.len(), 64);
    assert_eq!(mac, audit_chain_mac_with_secret(&secret, b"3|headhash"));
    assert_ne!(mac, audit_chain_mac_with_secret(&other, b"3|headhash"));
    assert_ne!(mac, audit_chain_mac_with_secret(&secret, b"2|headhash"));
}

#[test]
fn cloud_export_secret_roundtrip_and_legacy_passthrough() {
    // The cloud-export family had no in-crate test at all: a BigQuery
    // service-account key sealed here must roundtrip, and a pre-sealing
    // plaintext row must pass through unchanged for migration.
    let secret = "{\"type\":\"service_account\",\"private_key\":\"-----BEGIN-----\"}";
    let sealed = encrypt_cloud_export_secret(secret).unwrap();
    assert_ne!(sealed, secret);
    assert_eq!(decrypt_cloud_export_secret(&sealed).unwrap(), secret);
    assert_eq!(
        decrypt_cloud_export_secret("legacy-plaintext-key").unwrap(),
        "legacy-plaintext-key"
    );
    let empty = encrypt_cloud_export_secret("").unwrap();
    assert_eq!(decrypt_cloud_export_secret(&empty).unwrap(), "");
}

#[test]
fn cloud_export_secret_tampered_or_foreign_ciphertext_refuses() {
    // Ciphertext-shaped values that fail decryption are tampering, not
    // legacy plaintext: they must error, never pass through as if they
    // were the credential (the COR-17/30 hole this family documents).
    let sealed = encrypt_cloud_export_secret("real-credential").unwrap();
    let mut tampered = sealed.clone();
    let last = tampered.pop().unwrap();
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    assert!(decrypt_cloud_export_secret(&tampered).is_err());

    // Domain separation: another family's sealed row is not a cloud
    // credential, even though both use the portable derivation shape.
    let foreign = encrypt_payment_gateway_config("gateway-config").unwrap();
    assert!(decrypt_cloud_export_secret(&foreign).is_err());
    assert!(decrypt_payment_gateway_config(&sealed).is_err());
}

#[test]
fn cloud_export_rewrap_migrates_legacy_and_leaves_unreadable() {
    // Rotation sweep over this family: legacy plaintext is rewritten
    // under the current key and reads back; foreign ciphertext is
    // reported Unreadable and left for a key restore, not destroyed.
    match rewrap_resumable(AtRestFamily::CloudExportAtRest, "legacy-plaintext-key").unwrap() {
        RewrapOutcome::Rewritten(rewritten) => {
            assert_eq!(
                decrypt_cloud_export_secret(&rewritten).unwrap(),
                "legacy-plaintext-key"
            );
        }
        other => panic!("legacy plaintext must rewrite, got {other:?}"),
    }
    let foreign = encrypt_payment_gateway_config("gateway-config").unwrap();
    assert_eq!(
        rewrap_resumable(AtRestFamily::CloudExportAtRest, &foreign).unwrap(),
        RewrapOutcome::Unreadable
    );
    let sealed = encrypt_cloud_export_secret("already-current").unwrap();
    assert_eq!(
        rewrap_resumable(AtRestFamily::CloudExportAtRest, &sealed).unwrap(),
        RewrapOutcome::AlreadyCurrent
    );
}

// ── Licence rewrap: the rotation door that must refuse what it cannot move ──

/// `rewrap_license_api_key` had no in-crate coverage. Its contract is the
/// rotation safety property: rows it can move come back re-sealed under the
/// current writer, rows already current (and the empty value) come back as
/// `Ok(None)` so a resumed sweep does not rewrite them, and a
/// ciphertext-shaped row NO candidate opens is an `Err` — never `Ok(None)`,
/// which a sweep would read as "nothing to do" while retiring the outgoing
/// key would strand the credential.
#[test]
fn license_rewrap_moves_readable_rows_and_refuses_foreign_ones() {
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }

    // Nothing stored, and already-current: no write either way.
    assert_eq!(rewrap_license_api_key("", Some("machine-a")).unwrap(), None);
    let current = encrypt_license_api_key("oz-live-current").expect("seal current");
    assert_eq!(
        rewrap_license_api_key(&current, Some("machine-a")).unwrap(),
        None,
        "a current seal must not be rewritten by a resumed sweep"
    );

    // A pre-M3c machine-bound row moves to the current family and is then
    // dead to the machine derivation.
    let legacy = encrypt_api_key("oz-live-legacy-row", "machine-a").expect("seal legacy");
    let moved = rewrap_license_api_key(&legacy, Some("machine-a"))
        .expect("legacy row must move")
        .expect("legacy row must produce a new value");
    assert_ne!(moved, legacy);
    assert!(is_current_license_api_key_seal(&moved));
    assert_eq!(
        decrypt_license_api_key(&moved, "machine-a").expect("moved row reads"),
        "oz-live-legacy-row"
    );
    assert!(
        decrypt(&moved, &derive_key(API_KEY_DOMAIN, "machine-a")).is_err(),
        "the moved row must be dead to the machine derivation"
    );
    // Resuming the sweep over the moved row is a no-op.
    assert_eq!(
        rewrap_license_api_key(&moved, Some("machine-a")).unwrap(),
        None
    );

    // The same legacy row WITHOUT the machine id cannot be opened by any
    // candidate: the sweep must abort (Err), not report a clean no-op.
    assert!(
        rewrap_license_api_key(&legacy, None).is_err(),
        "an unmovable licence row must refuse, never report Ok(None)"
    );

    // Pre-sealing plaintext is migrated, not left cleartext at rest.
    let sealed_plain = rewrap_license_api_key("oz-live-plaintext", Some("machine-a"))
        .expect("plaintext must move")
        .expect("plaintext must produce a sealed value");
    assert_ne!(sealed_plain, "oz-live-plaintext");
    assert!(is_current_license_api_key_seal(&sealed_plain));
    assert_eq!(
        decrypt_license_api_key(&sealed_plain, "machine-a").expect("sealed plaintext reads"),
        "oz-live-plaintext"
    );

    // Ciphertext-shaped but foreign (another family's row) and tampered
    // rows refuse: treating either as plaintext or as already-current
    // would strand or expose the credential at rotation.
    let foreign = encrypt_sync_api_key("oz-live-foreign").expect("seal foreign");
    assert!(
        rewrap_license_api_key(&foreign, Some("machine-a")).is_err(),
        "a foreign family's ciphertext must refuse"
    );
    let mut tampered = current.clone();
    let last = tampered.pop().expect("sealed value is non-empty");
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    assert!(
        rewrap_license_api_key(&tampered, Some("machine-a")).is_err(),
        "a tampered licence row must refuse"
    );
    let future = current.replacen("kasirmu.v2.", "kasirmu.v3.", 1);
    assert!(
        rewrap_license_api_key(&future, Some("machine-a")).is_err(),
        "an unknown envelope version must refuse, never pass as plaintext"
    );
}

/// The licence family is the one `AtRestFamily` variant a generic sweep must
/// not drive through `rewrap`, but its survey identity must still agree with
/// its writer: a sweep comparing key ids would otherwise misclassify every
/// current licence row as unconverted.
#[test]
fn license_family_survey_identity_matches_its_writer() {
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }
    let sealed = encrypt_license_api_key("oz-live-survey").expect("seal");
    let EnvelopeSurvey::V2 { key_id } = survey_envelope(&sealed) else {
        panic!("writer output must survey as v2: {sealed}");
    };
    assert_eq!(key_id, current_key_id(AtRestFamily::LicenseApiKey));
    assert!(is_current_envelope(AtRestFamily::LicenseApiKey, &sealed));
    assert!(opens_under_current_key_only(
        AtRestFamily::LicenseApiKey,
        &sealed
    ));

    let legacy = encrypt_api_key("oz-live-survey-legacy", "machine-a").expect("seal legacy");
    assert!(
        !is_current_envelope(AtRestFamily::LicenseApiKey, &legacy),
        "a machine-bound row is readable but not current"
    );
    assert!(!opens_under_current_key_only(
        AtRestFamily::LicenseApiKey,
        &legacy
    ));
}

// ── Envelope shape refusals: malformed v2 never demotes to plaintext ──

/// Values inside the reserved `kasirmu.v<digits>.` namespace that are not
/// well-formed v2 envelopes must classify `Malformed` and refuse in readers
/// — including the legacy-passthrough family, where demotion would hand the
/// stored ciphertext back as if it were the credential. The one exception
/// is a value that merely starts with the brand letters (`kasirmu.vault…`):
/// no version digits, so it is not ours and stays legacy plaintext.
#[test]
fn malformed_envelope_shapes_refuse_and_brand_lookalikes_stay_legacy() {
    let payload = "A".repeat(43); // base64url shape past the nonce+tag floor
    for value in [
        "kasirmu.v2".to_string(),                         // no payload separator
        "kasirmu.v2.0123456789abcdef".to_string(),        // key id but no payload
        format!("kasirmu.v2.nothexkid0000000.{payload}"), // non-hex key id
        "kasirmu.v2.0123456789abcdef.abc".to_string(),    // payload too short
    ] {
        assert_eq!(
            survey_envelope(&value),
            EnvelopeSurvey::Malformed,
            "{value} must survey as malformed"
        );
        assert!(has_ciphertext_shape(&value), "{value} is not plaintext");
        assert!(
            decrypt_smtp_at_rest(&value).is_err(),
            "passthrough family must refuse {value}, not return it"
        );
        assert!(decrypt_sync_api_key(&value).is_err());
    }

    // A single-character corruption of the brand must not demote a real
    // envelope to legacy plaintext either.
    let sealed = encrypt_sync_api_key("brand-secret").expect("seal");
    let corrupted_brand = sealed.replacen("kasirmu.", "kasirmx.", 1);
    assert_eq!(survey_envelope(&corrupted_brand), EnvelopeSurvey::Malformed);
    assert!(decrypt_smtp_at_rest(&corrupted_brand).is_err());
    assert!(decrypt_sync_api_key(&corrupted_brand).is_err());

    // Brand lookalike with no version digits: not our envelope, so the
    // passthrough family still treats it as the legacy plaintext it is.
    let lookalike = "kasirmu.vault-legacy-password";
    assert_eq!(survey_envelope(lookalike), EnvelopeSurvey::LegacyPlaintext);
    assert!(!has_ciphertext_shape(lookalike));
    assert_eq!(decrypt_smtp_at_rest(lookalike).unwrap(), lookalike);

    // The internal decrypt door refuses the same shapes on its own, so the
    // refusal does not depend on the candidate-list pre-check surviving.
    let key = derive_static_key(SMTP_AT_REST_DOMAIN);
    let future = sealed.replacen("kasirmu.v2.", "kasirmu.v3.", 1);
    let err = decrypt(&future, &key).expect_err("unknown version must refuse");
    assert!(
        err.to_string().contains("unsupported"),
        "error must name the version refusal: {err}"
    );
    let err = decrypt("kasirmu.v2", &key).expect_err("malformed envelope must refuse");
    assert!(
        err.to_string().contains("malformed"),
        "error must name the malformed envelope: {err}"
    );
}

/// The payment-gateway reader's legacy passthrough is format-gated like its
/// siblings: a tampered or foreign ciphertext is an error, never the stored
/// value handed back as gateway credentials.
#[test]
fn payment_gateway_tampered_or_foreign_ciphertext_refuses() {
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }
    let sealed = encrypt_payment_gateway_config("gateway-secret").expect("seal");
    let mut tampered = sealed.clone();
    let last = tampered.pop().expect("sealed value is non-empty");
    tampered.push(if last == 'A' { 'B' } else { 'A' });
    assert!(
        decrypt_payment_gateway_config(&tampered).is_err(),
        "tampered gateway config must refuse, not pass through"
    );
    let foreign = encrypt_sync_api_key("gateway-secret").expect("seal foreign");
    assert!(
        decrypt_payment_gateway_config(&foreign).is_err(),
        "another family's ciphertext must refuse, not pass through"
    );
}

/// Two refusal arms no public writer can produce, pinned at the internal
/// door: a payload that authenticates but is not UTF-8 (a foreign or
/// corrupted writer's row) must error rather than lossy-convert into a
/// credential that was never stored, and a payload no base64 dialect
/// decodes must error naming the decode, not fall through as empty bytes.
#[test]
fn decrypt_refuses_non_utf8_plaintext_and_undecodable_payload() {
    let key = derive_static_key(SMTP_AT_REST_DOMAIN);

    // Craft a v1-shaped payload by hand: valid AES-GCM tag over bytes that
    // are not UTF-8, under the exact key `decrypt` will use.
    let cipher = Aes256Gcm::new(&Array::from(key));
    let nonce_bytes = [7u8; 12];
    let ciphertext = cipher
        .encrypt(
            &Array::from(nonce_bytes),
            Payload {
                msg: &[0xff, 0xfe, 0xfd],
                aad: b"",
            },
        )
        .expect("craft non-UTF8 payload");
    let mut combined = nonce_bytes.to_vec();
    combined.extend_from_slice(&ciphertext);
    let err = decrypt(&base64_encode(&combined), &key)
        .expect_err("authenticated non-UTF8 plaintext must refuse");
    assert!(
        err.to_string().contains("UTF-8"),
        "error must name the UTF-8 refusal: {err}"
    );

    let err = decrypt("!!!not-base64!!!", &key).expect_err("undecodable payload must refuse");
    assert!(
        err.to_string().contains("base64"),
        "error must name the base64 decode failure: {err}"
    );
}

/// Mutation survivor (nonce fill removed): sealing the same plaintext
/// twice under one key must not repeat the nonce. GCM nonce reuse under
/// one key leaks the XOR of the plaintexts and the authentication key,
/// so freshness is the security property, not a formatting detail.
#[test]
fn sealing_the_same_plaintext_twice_uses_a_fresh_nonce() {
    let key = [0x42u8; 32];
    let first = encrypt("same-secret", &key).expect("seal first");
    let second = encrypt("same-secret", &key).expect("seal second");
    assert_ne!(
        first, second,
        "two seals of one plaintext under one key must differ"
    );
    let nonce_of = |sealed: &str| {
        let payload = sealed.rsplit('.').next().expect("payload segment");
        base64_decode(payload).expect("payload decodes")[..12].to_vec()
    };
    assert_ne!(
        nonce_of(&first),
        nonce_of(&second),
        "the 12-byte nonce prefix must be freshly random per seal"
    );
    assert_eq!(decrypt(&first, &key).unwrap(), "same-secret");
    assert_eq!(decrypt(&second, &key).unwrap(), "same-secret");
}

/// Mutation survivors (key-id derivation drift, audit domain drift):
/// both derivations are stored wire format — a changed key-id orphans
/// every v2 row's survey identity and a changed audit domain makes
/// every stored MAC unverifiable — so both are pinned to known answers
/// computed independently of this crate (SHA-256 / HMAC-SHA256 by hand).
#[test]
fn envelope_key_id_and_audit_mac_are_known_answers() {
    assert_eq!(
        key_id_for(&[7u8; 32]),
        "c2568ead65ea0d90",
        "key id is the first 8 bytes of SHA-256(kid-domain || key), hex"
    );
    assert_eq!(
        audit_chain_mac_with_secret(&[7u8; 32], b"3|headhash"),
        "40c05199eb7b6df3eaa0c6b2ca858871abc2509c53cac37acb17634a008a60d6",
        "audit MAC is HMAC under HMAC(secret, audit-chain domain)"
    );
    assert_eq!(
        hex::encode(install_key(SYNC_API_KEY_DOMAIN, &[7u8; 32])),
        "6cbd642e22b94b2e8a8e272fc7714f7c8b49f91107602fa959e6fa1f323eb4ea",
        "install derivation is HMAC-SHA256(secret, family domain)"
    );
}

/// Mutation survivor (one family's domain constant edited): the domain
/// strings are stored wire format. Encrypt/decrypt share the constant,
/// so a typo round-trips cleanly while orphaning every existing row of
/// that family; only the literal table catches it. All thirteen families,
/// including the licence family the distinctness test does not list.
#[test]
fn every_family_domain_is_the_stored_wire_format() {
    let expected: [(AtRestFamily, &[u8]); 13] = [
        (AtRestFamily::SyncApiKey, b"oz-pos.sync-api-key.v1:"),
        (
            AtRestFamily::SyncTerminalSecret,
            b"oz-pos.sync-terminal-secret.v1:",
        ),
        (AtRestFamily::PgSyncPassword, b"oz-pos.pg-sync-password.v1:"),
        (AtRestFamily::RateApiKey, b"oz-pos.rate-api-key.v1:"),
        (AtRestFamily::LanPsk, b"oz-pos.lan-psk.v1:"),
        (AtRestFamily::LocalApiSecret, b"oz-pos.local-api-secret.v1:"),
        (AtRestFamily::SmtpAtRest, b"oz-pos.smtp-at-rest.v1:"),
        (
            AtRestFamily::ProfileAtRest,
            b"oz-pos.user-profile-at-rest.v1:",
        ),
        (
            AtRestFamily::CloudExportAtRest,
            b"oz-pos.cloud-export-at-rest.v1:",
        ),
        (
            AtRestFamily::PaymentGatewayAtRest,
            b"kasirmu.payment-gateway-at-rest.v1:",
        ),
        (AtRestFamily::LicenseApiKey, b"oz-pos.license-api-key.v1:"),
        (AtRestFamily::WebhookSecret, b"oz-pos.webhook-secret.v1:"),
        (AtRestFamily::LanTlsKey, b"oz-pos.lan-tls-key.v1:"),
    ];
    for (family, domain) in expected {
        assert_eq!(
            family.derivation().0,
            domain,
            "{family:?} domain drifted from the stored wire format"
        );
    }
}

/// Mutation survivor (`version != 2` weakened to `version > 2`): a
/// v0/v1-labelled envelope is an unknown version, refused — never
/// surveyed as v2 and never passed through as legacy plaintext.
#[test]
fn v0_and_v1_envelopes_are_unknown_versions_not_v2() {
    let sealed = encrypt_sync_api_key("version-secret").expect("seal");
    for (label, version) in [("kasirmu.v0.", 0), ("kasirmu.v1.", 1)] {
        let relabelled = sealed.replacen("kasirmu.v2.", label, 1);
        assert_eq!(
            survey_envelope(&relabelled),
            EnvelopeSurvey::UnknownVersion { version },
            "{label} must survey as an unknown version"
        );
        assert!(has_ciphertext_shape(&relabelled));
        assert!(decrypt_sync_api_key(&relabelled).is_err());
        assert!(
            decrypt_smtp_at_rest(&relabelled).is_err(),
            "passthrough family must refuse {label}, not return it"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::SyncApiKey, &relabelled).unwrap(),
            RewrapOutcome::Unreadable
        );
    }
}

/// Mutation survivor (uppercase hex admitted as a key id): the writer
/// emits lowercase hex only, so an uppercase key id is a malformed
/// envelope — surveyed as such and refused, not classified v2.
#[test]
fn uppercase_key_id_is_malformed_not_v2() {
    let value = format!("kasirmu.v2.ABCDEF0123456789.{}", "A".repeat(43));
    assert_eq!(survey_envelope(&value), EnvelopeSurvey::Malformed);
    assert!(has_ciphertext_shape(&value));
    assert!(decrypt_smtp_at_rest(&value).is_err());
    assert!(decrypt_sync_api_key(&value).is_err());
}

/// Mutation survivor (corrupted-brand floor lowered): the brand-length
/// boundary is deliberate — a 2-char brand is a legacy lookalike the
/// passthrough family returns, a 3-char brand in exact envelope shape
/// is a corrupted envelope it refuses.
#[test]
fn corrupted_envelope_brand_length_boundary() {
    let payload = "A".repeat(43);
    let lookalike = format!("ab.v2.0123456789abcdef.{payload}");
    assert_eq!(survey_envelope(&lookalike), EnvelopeSurvey::LegacyPlaintext);
    assert_eq!(decrypt_smtp_at_rest(&lookalike).unwrap(), lookalike);

    let corrupted = format!("abc.v2.0123456789abcdef.{payload}");
    assert_eq!(survey_envelope(&corrupted), EnvelopeSurvey::Malformed);
    assert!(has_ciphertext_shape(&corrupted));
    assert!(decrypt_smtp_at_rest(&corrupted).is_err());
}

/// Mutation survivor (uppercase hex admitted as the legacy local-api
/// shape): the shipped generator emits lowercase only, so 64 uppercase
/// hex chars are not the legacy secret — a sweep leaves the row
/// unreadable instead of sealing a value it cannot identify.
#[test]
fn uppercase_hex_is_not_a_legacy_local_api_secret() {
    let value = "AB".repeat(32);
    assert_eq!(value.len(), 64);
    assert!(!is_legacy_local_api_secret(&value));
    assert_eq!(
        rewrap_resumable(AtRestFamily::LocalApiSecret, &value).unwrap(),
        RewrapOutcome::Unreadable
    );
    assert_eq!(rewrap(AtRestFamily::LocalApiSecret, &value).unwrap(), None);
}

/// Mutation survivor (standard-base64 decode fallback removed): the
/// reader deliberately accepts the standard dialect for pre-v2 rows,
/// including payloads whose encoding carries `+` or `/` and so cannot
/// decode as base64url at all.
#[test]
fn standard_base64_v1_payload_still_decrypts() {
    use base64::Engine;
    let key = derive_static_key(SMTP_AT_REST_DOMAIN);
    let cipher = Aes256Gcm::new(&Array::from(key));
    let mut encoded = None;
    for i in 0..=255u8 {
        let nonce_bytes = [i; 12];
        let ciphertext = cipher
            .encrypt(
                &Array::from(nonce_bytes),
                Payload {
                    msg: b"standard-dialect-secret",
                    aad: b"",
                },
            )
            .expect("craft v1 payload");
        let mut combined = nonce_bytes.to_vec();
        combined.extend_from_slice(&ciphertext);
        let candidate = base64::engine::general_purpose::STANDARD.encode(&combined);
        if candidate.contains('+') || candidate.contains('/') {
            encoded = Some(candidate);
            break;
        }
    }
    let encoded = encoded.expect("some nonce yields a + or / in standard base64");
    assert!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(&encoded)
            .is_err(),
        "fixture must be undecodable as base64url, or it pins nothing"
    );
    assert_eq!(
        decrypt(&encoded, &key).expect("standard-dialect v1 row must read"),
        "standard-dialect-secret"
    );
}

/// Property (deterministic, exhaustive over positions): flipping any single
/// byte of the sealed payload — nonce, ciphertext or tag region — truncating
/// the payload or the whole envelope at any length, or extending either must
/// refuse, never return altered plaintext. The pre-existing tamper cases flip
/// only the final character; a tag check that covered only part of the
/// payload, or a reader that ignored trailing bytes, would survive those.
#[test]
fn every_payload_byte_flip_truncation_and_extension_refuses() {
    let key = [0x5au8; 32];
    let plaintext = "tamper-evidence-secret";
    let sealed = encrypt(plaintext, &key).expect("seal");
    let (header, payload) = sealed.rsplit_once('.').expect("v2 envelope");
    let combined = base64_decode(payload).expect("payload decodes");
    assert_eq!(
        combined.len(),
        12 + plaintext.len() + 16,
        "fixture shape: nonce || ciphertext || tag"
    );

    let mut failures = Vec::new();
    for i in 0..combined.len() {
        for mask in [0x01u8, 0x80] {
            let mut tampered = combined.clone();
            tampered[i] ^= mask;
            let value = format!("{header}.{}", base64_encode(&tampered));
            if decrypt(&value, &key).is_ok() {
                failures.push(format!("payload byte {i} flip mask {mask:#04x} opened"));
            }
        }
    }
    for len in 0..combined.len() {
        let value = format!("{header}.{}", base64_encode(&combined[..len]));
        if decrypt(&value, &key).is_ok() {
            failures.push(format!("payload truncated to {len} bytes opened"));
        }
    }
    for extra in [0x00u8, 0xff] {
        let mut extended = combined.clone();
        extended.push(extra);
        let value = format!("{header}.{}", base64_encode(&extended));
        if decrypt(&value, &key).is_ok() {
            failures.push(format!("payload extended with {extra:#04x} opened"));
        }
    }
    // String-level truncation at every length and extension of the envelope.
    for len in 0..sealed.len() {
        if decrypt(&sealed[..len], &key).is_ok() {
            failures.push(format!("envelope truncated to {len} chars opened"));
        }
    }
    for suffix in ["A", "=", ".extra", " "] {
        if decrypt(&format!("{sealed}{suffix}"), &key).is_ok() {
            failures.push(format!("envelope extended with {suffix:?} opened"));
        }
    }
    assert!(
        failures.is_empty(),
        "tampered envelopes must refuse, but: {}",
        failures.join("; ")
    );
}

/// Property (deterministic, exhaustive over single-character edits): no
/// one-character substitution, deletion or insertion in the v2 header
/// (brand, separators, version, key id) may demote a sealed row to legacy
/// plaintext in a passthrough family. Demotion is worse than a wrong read:
/// the passthrough reader hands the corrupted envelope back as the credential
/// itself, and a rotation sweep would seal over the corrupted string,
/// destroying the row it was meant to migrate. The pre-existing cases cover
/// a brand-letter substitution only; separator, version and non-alphanumeric
/// brand corruptions take different parse paths.
#[test]
fn single_char_header_corruptions_never_demote_to_legacy_plaintext() {
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }
    let sealed = encrypt_smtp_at_rest("header-secret").expect("seal");
    let header_end = sealed.rfind('.').expect("payload separator");
    assert!(
        sealed[..header_end].starts_with("kasirmu.v2."),
        "fixture precondition: v2 header, got {sealed}"
    );

    let mut cases: Vec<(String, String)> = Vec::new();
    for pos in 0..=header_end {
        let original = sealed.as_bytes()[pos] as char;
        for replacement in ['x', '-', '0', '.'] {
            if replacement != original {
                let mut value = sealed.clone();
                value.replace_range(pos..pos + 1, &replacement.to_string());
                cases.push((
                    format!("substitute {original:?} at {pos} with {replacement:?}"),
                    value,
                ));
            }
        }
        let mut deleted = sealed.clone();
        deleted.remove(pos);
        cases.push((format!("delete {original:?} at {pos}"), deleted));
        for inserted in ['x', '-', '0', '.'] {
            let mut value = sealed.clone();
            value.insert(pos, inserted);
            cases.push((format!("insert {inserted:?} at {pos}"), value));
        }
    }
    assert!(cases.len() > 200, "edit census must be exhaustive");

    let mut failures = Vec::new();
    for (label, value) in &cases {
        if decrypt_smtp_at_rest(value).is_ok() {
            failures.push(format!("{label}: passthrough reader returned {value:?}"));
        }
        if survey_envelope(value) == EnvelopeSurvey::LegacyPlaintext {
            failures.push(format!("{label}: surveyed as legacy plaintext"));
        }
        match rewrap_resumable(AtRestFamily::SmtpAtRest, value) {
            Ok(RewrapOutcome::Unreadable) => {}
            other => failures.push(format!("{label}: rewrap outcome {other:?}, not Unreadable")),
        }
    }
    assert!(
        failures.is_empty(),
        "single-char header corruptions must refuse, but: {}",
        failures.join("; ")
    );
}

/// Roundtrip identity across payload sizes and content classes: empty,
/// block-boundary lengths, a large value, and strings carrying NUL, control
/// characters and multi-byte Unicode. The pre-existing roundtrips use short
/// ASCII values only, so an empty-plaintext or boundary-length defect in the
/// nonce/tag framing would not be observed.
#[test]
fn roundtrip_identity_across_sizes_and_content_classes() {
    let key = [0x11u8; 32];
    let mut plaintexts: Vec<String> = [0usize, 1, 15, 16, 17, 31, 32, 33, 255, 1024, 65_536]
        .iter()
        .map(|&size| "x".repeat(size))
        .collect();
    plaintexts.push("\0\0leading and embedded\0nul".to_string());
    plaintexts.push("line one\nline two\r\n\ttabbed".to_string());
    plaintexts.push("caf\u{e9} \u{1f510} combining e\u{301} \u{65e5}\u{672c}\u{8a9e}".to_string());
    plaintexts.push("kasirmu.v2.not-an-envelope".to_string());

    for plaintext in &plaintexts {
        let sealed = encrypt(plaintext, &key).expect("seal");
        assert_ne!(&sealed, plaintext, "sealed form must not be the plaintext");
        assert_eq!(
            decrypt(&sealed, &key).expect("open"),
            *plaintext,
            "roundtrip must be identity for {} bytes",
            plaintext.len()
        );
    }

    // The empty plaintext through a public family: the sealed form is a
    // 28-byte nonce+tag payload and must read back as empty, not as legacy
    // passthrough of the envelope.
    if master_key_from_env_checked().is_ok() {
        let sealed = encrypt_sync_api_key("").expect("seal empty");
        assert_eq!(decrypt_sync_api_key(&sealed).expect("open empty"), "");
    }
}

/// Nonce freshness at volume: 128 seals of one plaintext under one key must
/// carry 128 distinct nonces (and therefore distinct envelopes). The
/// pre-existing case compares two seals; this pins the property a broken or
/// counter-reset RNG seam would violate at scale. GCM nonce reuse under one
/// key leaks the plaintext XOR and the authentication key.
#[test]
fn many_seals_of_one_plaintext_use_distinct_nonces() {
    let key = [0x42u8; 32];
    let mut nonces = std::collections::HashSet::new();
    let mut envelopes = std::collections::HashSet::new();
    for _ in 0..128 {
        let sealed = encrypt("same-secret", &key).expect("seal");
        let payload = sealed.rsplit('.').next().expect("payload segment");
        let combined = base64_decode(payload).expect("payload decodes");
        nonces.insert(combined[..12].to_vec());
        envelopes.insert(sealed);
    }
    assert_eq!(nonces.len(), 128, "every seal must draw a fresh nonce");
    assert_eq!(envelopes.len(), 128, "every envelope must be distinct");
}

/// Cross-context refusal, exhaustively over families: a row sealed under one
/// family's legacy derivation must not open under any other family's —
/// including the licence family the domain-distinctness census omits — and
/// flipping any single byte of the sealing key must refuse. A domain or
/// closure mix-up that made two families share a key would otherwise surface
/// only as a credential transplant between columns.
#[test]
fn a_row_sealed_for_one_family_opens_under_no_other_family_or_near_key() {
    use AtRestFamily::*;
    let families = [
        SyncApiKey,
        SyncTerminalSecret,
        PgSyncPassword,
        RateApiKey,
        LanPsk,
        LocalApiSecret,
        SmtpAtRest,
        ProfileAtRest,
        CloudExportAtRest,
        PaymentGatewayAtRest,
        LicenseApiKey,
        WebhookSecret,
        LanTlsKey,
    ];
    let keys: Vec<[u8; 32]> = families
        .iter()
        .map(|family| {
            let (domain, legacy) = family.derivation();
            legacy(domain)
        })
        .collect();

    let mut failures = Vec::new();
    for (i, family) in families.iter().enumerate() {
        let sealed = encrypt("transplant-secret", &keys[i]).expect("seal");
        assert_eq!(
            decrypt(&sealed, &keys[i]).expect("own family opens"),
            "transplant-secret"
        );
        for (j, other) in families.iter().enumerate() {
            if i != j && decrypt(&sealed, &keys[j]).is_ok() {
                failures.push(format!("{family:?} row opened under {other:?}"));
            }
        }
        for byte in 0..32 {
            let mut near_key = keys[i];
            near_key[byte] ^= 0x01;
            if decrypt(&sealed, &near_key).is_ok() {
                failures.push(format!(
                    "{family:?} row opened with key byte {byte} flipped"
                ));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "cross-context opens must refuse, but: {}",
        failures.join("; ")
    );
}

/// Mutation survivor (envelope pre-check in `decrypt_with_candidates`
/// removed): with a non-empty candidate list the per-candidate `decrypt`
/// refuses an unknown/malformed envelope identically, so only the empty
/// list exposes the pre-check. The documented contract is that envelope
/// refusals surface before any candidate is tried — a caller handed an
/// empty list must still learn the row is a future/malformed envelope,
/// not a generic missing-key failure it might retry as legacy plaintext.
#[test]
fn decrypt_with_candidates_refuses_unknown_envelope_before_any_candidate() {
    let sealed = encrypt("future-secret", &[7u8; 32]).expect("seal");
    let future = sealed.replacen("kasirmu.v2.", "kasirmu.v3.", 1);
    let err = decrypt_with_candidates(&future, &[])
        .expect_err("unknown version must refuse even with no candidates");
    assert!(
        matches!(err, CryptoError::Internal(_))
            && err.to_string().contains("unsupported")
            && err.to_string().contains("v3"),
        "empty candidate list must not mask the version refusal: {err}"
    );

    let malformed = "kasirmu.v2.nothexnothexnot1.AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let err = decrypt_with_candidates(malformed, &[])
        .expect_err("malformed envelope must refuse even with no candidates");
    assert!(
        matches!(err, CryptoError::Internal(_)) && err.to_string().contains("malformed"),
        "empty candidate list must not mask the malformed refusal: {err}"
    );

    // A well-formed row with no candidates is the missing-key error, so
    // the two refusals above are envelope verdicts, not list verdicts.
    assert!(decrypt_with_candidates(&sealed, &[]).is_err());
}

/// Mutation survivor (ciphertext-shape gate in
/// `is_current_license_api_key_seal` removed): a v1 row transcoded to
/// STANDARD base64 (carrying `+`/`/`) still opens under the current key
/// through the decoder fallback, but it is not in any envelope shape
/// this crate writes. It must answer "not current" so a sweep reseals
/// it into the surveyable v2 form instead of reporting a clean no-op
/// over a non-canonical row.
#[test]
fn standard_base64_license_row_is_readable_but_not_current_and_reseals() {
    use base64::Engine;
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }
    let key = portable_key(LICENSE_API_KEY_DOMAIN, |d| derive_key(d, "static"));
    let cipher = Aes256Gcm::new(&Array::from(key));
    let mut encoded = None;
    for i in 0..=255u8 {
        let nonce_bytes = [i; 12];
        let ciphertext = cipher
            .encrypt(
                &Array::from(nonce_bytes),
                Payload {
                    msg: b"oz-live-standard-dialect",
                    aad: b"",
                },
            )
            .expect("craft v1 payload");
        let mut combined = nonce_bytes.to_vec();
        combined.extend_from_slice(&ciphertext);
        let candidate = base64::engine::general_purpose::STANDARD.encode(&combined);
        if candidate.contains('+') || candidate.contains('/') {
            encoded = Some(candidate);
            break;
        }
    }
    let encoded = encoded.expect("some nonce yields a + or / in standard base64");
    assert!(
        !has_ciphertext_shape(&encoded),
        "fixture must be outside every envelope shape this crate writes"
    );
    assert_eq!(
        decrypt_license_api_key(&encoded, "machine-a").expect("standard-dialect row must read"),
        "oz-live-standard-dialect"
    );
    assert!(
        !is_current_license_api_key_seal(&encoded),
        "a readable non-canonical row is not a current seal"
    );
    let resealed = rewrap_license_api_key(&encoded, Some("machine-a"))
        .expect("reseal must succeed")
        .expect("a non-canonical row must be rewritten, not skipped");
    assert!(is_current_license_api_key_seal(&resealed));
    assert_eq!(
        decrypt_license_api_key(&resealed, "machine-a").expect("resealed row reads"),
        "oz-live-standard-dialect"
    );
}

/// Mutation survivor (key-id check in `decrypt` removed): the AAD binding
/// alone does not make the key-id check redundant. A row crafted under
/// key A with a header naming key B (and that header bound as AAD, so the
/// tag verifies under A) must still refuse under BOTH keys: the envelope
/// claims B wrote it, and a reader that opens it under A has accepted a
/// transplanted label as survey truth for a rotation sweep.
#[test]
fn envelope_key_id_must_name_the_opening_key_even_when_aad_matches() {
    let key_a = [0xa1u8; 32];
    let key_b = [0xb2u8; 32];
    let header = format!("kasirmu.v2.{}", key_id_for(&key_b));
    let cipher = Aes256Gcm::new(&Array::from(key_a));
    let nonce_bytes = [9u8; 12];
    let ciphertext = cipher
        .encrypt(
            &Array::from(nonce_bytes),
            Payload {
                msg: b"transplant-secret",
                aad: header.as_bytes(),
            },
        )
        .expect("craft relabelled envelope");
    let mut combined = nonce_bytes.to_vec();
    combined.extend_from_slice(&ciphertext);
    let value = format!("{header}.{}", base64_encode(&combined));

    assert_eq!(
        survey_envelope(&value),
        EnvelopeSurvey::V2 {
            key_id: key_id_for(&key_b)
        },
        "fixture must survey as a v2 row naming key B"
    );
    assert!(
        decrypt(&value, &key_a).is_err(),
        "a row naming key B must not open under key A, tag notwithstanding"
    );
    assert!(
        decrypt(&value, &key_b).is_err(),
        "the named key did not seal this row, so it must not open either"
    );
    assert!(
        decrypt_with_candidates(&value, &[key_a, key_b]).is_err(),
        "no candidate may open a row whose label names a different key"
    );
}

/// Mutation survivor (ciphertext-shape floor lowered to 27 bytes): the
/// floor is exactly nonce (12) + tag (16). A 27-byte bare value cannot be
/// a row this crate wrote (even an empty plaintext seals to 28), so it is
/// legacy plaintext a passthrough family returns; a 28-byte value is
/// ciphertext-shaped and fails closed. Inside a v2 envelope the same
/// boundary separates Malformed from V2 survey.
#[test]
fn ciphertext_shape_floor_is_exactly_nonce_plus_tag() {
    let bare_27 = base64_encode(&[0u8; 27]);
    assert_eq!(survey_envelope(&bare_27), EnvelopeSurvey::LegacyPlaintext);
    assert!(!has_ciphertext_shape(&bare_27));
    assert_eq!(
        decrypt_smtp_at_rest(&bare_27).expect("27-byte value is legacy plaintext"),
        bare_27
    );

    let bare_28 = base64_encode(&[0u8; 28]);
    assert_eq!(survey_envelope(&bare_28), EnvelopeSurvey::V1);
    assert!(has_ciphertext_shape(&bare_28));
    assert!(
        decrypt_smtp_at_rest(&bare_28).is_err(),
        "28-byte ciphertext-shaped value that fails authentication must refuse"
    );

    let v2_27 = format!("kasirmu.v2.0123456789abcdef.{}", base64_encode(&[0u8; 27]));
    assert_eq!(survey_envelope(&v2_27), EnvelopeSurvey::Malformed);
    assert!(has_ciphertext_shape(&v2_27));
    assert!(decrypt_smtp_at_rest(&v2_27).is_err());
    assert!(decrypt_sync_api_key(&v2_27).is_err());

    let v2_28 = format!("kasirmu.v2.0123456789abcdef.{}", base64_encode(&[0u8; 28]));
    assert_eq!(
        survey_envelope(&v2_28),
        EnvelopeSurvey::V2 {
            key_id: "0123456789abcdef".to_string()
        }
    );
}

/// Mutation survivor (version fold wrapping instead of saturating): a
/// version label of 2^32 + 2 must not wrap around to v2. The namespace is
/// reserved, so an overflowing version is an unknown version — surveyed
/// as such, refused by readers, and left unreadable by a sweep — never
/// parsed as the current envelope generation.
#[test]
fn overflowing_envelope_version_never_wraps_to_v2() {
    let sealed = encrypt("future-secret", &[7u8; 32]).expect("seal");
    for digits in ["4294967298", "8589934594", "99999999999999999999"] {
        let relabelled = sealed.replacen("kasirmu.v2.", &format!("kasirmu.v{digits}."), 1);
        assert_eq!(
            survey_envelope(&relabelled),
            EnvelopeSurvey::UnknownVersion { version: u32::MAX },
            "v{digits} must survey as an unknown version, not wrap to v2"
        );
        assert!(has_ciphertext_shape(&relabelled));
        assert!(decrypt(&relabelled, &[7u8; 32]).is_err());
        assert!(
            decrypt_smtp_at_rest(&relabelled).is_err(),
            "passthrough family must refuse v{digits}, not return it"
        );
        if master_key_from_env_checked().is_ok() {
            assert_eq!(
                rewrap_resumable(AtRestFamily::SyncApiKey, &relabelled).unwrap(),
                RewrapOutcome::Unreadable,
                "a sweep must leave a v{digits} row untouched"
            );
        }
    }
}

/// Mutation survivor (merged-brand stem floor raised): when the
/// brand/version separator is corrupted away, the merged head
/// (`<stem>v<digits>`) is recognised as a damaged envelope from a
/// three-character stem, exactly like the window form's brand floor.
/// Below that floor the same shape stays a legacy lookalike.
#[test]
fn merged_corrupted_envelope_stem_length_boundary() {
    let payload = "A".repeat(43);
    let key_id = "0123456789abcdef";

    let corrupted = format!("abcv2.{key_id}.{payload}");
    assert_eq!(survey_envelope(&corrupted), EnvelopeSurvey::Malformed);
    assert!(has_ciphertext_shape(&corrupted));
    assert!(
        decrypt_smtp_at_rest(&corrupted).is_err(),
        "merged corrupted envelope must refuse, not pass through as plaintext"
    );

    let lookalike = format!("abv2.{key_id}.{payload}");
    assert_eq!(survey_envelope(&lookalike), EnvelopeSurvey::LegacyPlaintext);
    assert_eq!(decrypt_smtp_at_rest(&lookalike).unwrap(), lookalike);
}

/// Mutation survivors (two base64 decoder fallback arms removed): the
/// reader deliberately tolerates every dialect a pre-v2 row may have been
/// transcoded through — standard alphabet without padding, and URL-safe
/// alphabet with padding, each carrying characters only that dialect
/// admits so no other arm can decode the fixture. The existing case pins
/// standard-with-padding; these pin the remaining two arms.
#[test]
fn base64_reader_accepts_standard_nopad_and_urlsafe_padded_rows() {
    use base64::Engine;
    let key = derive_static_key(SMTP_AT_REST_DOMAIN);
    let cipher = Aes256Gcm::new(&Array::from(key));
    // 15-byte plaintext: combined is 43 bytes, so padded encodings end
    // in '=' and the padded/unpadded dialects are distinguishable.
    let plaintext = b"dialect-secret!";
    let mut standard_nopad = None;
    let mut urlsafe_padded = None;
    for i in 0..=255u8 {
        let nonce_bytes = [i; 12];
        let ciphertext = cipher
            .encrypt(
                &Array::from(nonce_bytes),
                Payload {
                    msg: plaintext,
                    aad: b"",
                },
            )
            .expect("craft v1 payload");
        let mut combined = nonce_bytes.to_vec();
        combined.extend_from_slice(&ciphertext);
        if standard_nopad.is_none() {
            let candidate = base64::engine::general_purpose::STANDARD_NO_PAD.encode(&combined);
            if candidate.contains('+') || candidate.contains('/') {
                standard_nopad = Some(candidate);
            }
        }
        if urlsafe_padded.is_none() {
            let candidate = base64::engine::general_purpose::URL_SAFE.encode(&combined);
            if (candidate.contains('-') || candidate.contains('_')) && candidate.ends_with('=') {
                urlsafe_padded = Some(candidate);
            }
        }
        if standard_nopad.is_some() && urlsafe_padded.is_some() {
            break;
        }
    }

    let standard_nopad = standard_nopad.expect("some nonce yields + or / in standard base64");
    assert!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(&standard_nopad)
            .is_err()
            && base64::engine::general_purpose::URL_SAFE
                .decode(&standard_nopad)
                .is_err()
            && base64::engine::general_purpose::STANDARD
                .decode(&standard_nopad)
                .is_err(),
        "fixture must decode only via the standard-no-pad arm"
    );
    assert_eq!(
        decrypt(&standard_nopad, &key).expect("standard-no-pad v1 row must read"),
        "dialect-secret!"
    );

    let urlsafe_padded = urlsafe_padded.expect("some nonce yields - or _ in urlsafe base64");
    assert!(
        base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(&urlsafe_padded)
            .is_err()
            && base64::engine::general_purpose::STANDARD_NO_PAD
                .decode(&urlsafe_padded)
                .is_err()
            && base64::engine::general_purpose::STANDARD
                .decode(&urlsafe_padded)
                .is_err(),
        "fixture must decode only via the urlsafe-padded arm"
    );
    assert_eq!(
        decrypt(&urlsafe_padded, &key).expect("urlsafe-padded v1 row must read"),
        "dialect-secret!"
    );
}

/// Mutation survivor (2026-12-31 sweep): swapping the legacy and master
/// tail of `candidate_keys_from` passed every case, because no case had
/// all four sources present at once. The try order is documented on
/// `candidate_keys` (install, previous, legacy, master) and decides
/// which candidate's error surfaces when none authenticates, so pin the
/// whole list exactly, not just its head.
#[test]
fn candidate_try_order_is_install_previous_legacy_master() {
    let install = [0x11u8; 32];
    let previous = [0x22u8; 32];
    let master = [0x33u8; 32];
    let keys = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        Some(&install),
        Some(&previous),
        Some(&master),
        derive_static_key,
    );
    assert_eq!(
        keys,
        vec![
            hmac_key(&install, SMTP_AT_REST_DOMAIN),
            hmac_key(&previous, SMTP_AT_REST_DOMAIN),
            derive_static_key(SMTP_AT_REST_DOMAIN),
            hmac_key(&master, SMTP_AT_REST_DOMAIN),
        ],
        "candidate try order must stay install, previous, legacy, master"
    );
}

/// All-zero key material is publicly known — the hex twin of a blank
/// secret. The stored-install-key door in the security crate already
/// refuses it; the master-key env door must refuse to SEAL under it too,
/// while reads keep it as a candidate so rows already sealed under it
/// stay readable for migration (the malformed-key asymmetry, extended).
#[test]
fn all_zero_master_key_refuses_writes_but_still_reads() {
    let zero_hex = "00".repeat(32);
    let state = master_key_state_from(Some(&zero_hex), None);

    // Write refused, typed, naming the variable — even with an install
    // key present, exactly like a malformed value (not masked).
    let err = portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &state, derive_static_key)
        .expect_err("the all-zero master key must refuse the write");
    assert!(
        matches!(err, CryptoError::MalformedMasterKey(_)),
        "the refusal must be the typed master-key error: {err:?}"
    );
    assert!(err.to_string().contains(MASTER_KEY_ENV));
    let install = [0x07u8; 32];
    assert!(
        portable_key_checked_from(
            SMTP_AT_REST_DOMAIN,
            Some(&install),
            &state,
            derive_static_key
        )
        .is_err(),
        "an install key must not mask an all-zero master key"
    );
    // The legacy alias names itself.
    let alias_state = master_key_state_from(None, Some(&zero_hex));
    let alias_err =
        portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &alias_state, derive_static_key)
            .expect_err("the all-zero alias value must refuse the write");
    assert!(alias_err.to_string().contains(MASTER_KEY_ENV_LEGACY));

    // The boot/health probe refuses it too, with the typed variant.
    assert_eq!(
        master_key_checked_from(&state),
        Err(MasterKeyError::KnownZero {
            var: MASTER_KEY_ENV
        })
    );

    // Reads preserved: the zero key stays a candidate, so a row sealed
    // under it before this refusal still opens for migration.
    assert_eq!(master_key_from_state(&state), Some([0u8; 32]));
    let row = encrypt(
        "sealed-under-zero",
        &hmac_key(&[0u8; 32], SMTP_AT_REST_DOMAIN),
    )
    .unwrap();
    let candidates = candidate_keys_from(
        SMTP_AT_REST_DOMAIN,
        None,
        None,
        master_key_from_state(&state).as_ref(),
        derive_static_key,
    );
    assert_eq!(
        decrypt_smtp_at_rest_under(&row, &candidates).expect("zero-sealed row must still read"),
        "sealed-under-zero"
    );

    // Counter-pin: a single non-zero byte is a real key and seals.
    let mut almost_zero = [0u8; 32];
    almost_zero[31] = 1;
    let real_state = master_key_state_from(Some(&hex::encode(almost_zero)), None);
    assert_eq!(
        portable_key_checked_from(SMTP_AT_REST_DOMAIN, None, &real_state, derive_static_key)
            .expect("a key with any non-zero byte must seal"),
        hmac_key(&almost_zero, SMTP_AT_REST_DOMAIN)
    );
}

/// The install doors refuse the all-zero secret outright: installing it
/// would make every at-rest family and the audit-chain MAC derive from
/// publicly known material (a forged audit MAC would verify). Refusal
/// installs nothing, so this case cannot poison the process globals for
/// its siblings — and no other case in this binary installs a key.
#[test]
fn all_zero_install_keys_are_refused() {
    assert!(
        !set_install_key([0u8; 32]),
        "the all-zero install key must be refused"
    );
    assert!(
        !install_key_derivation_active(),
        "a refused install must leave no key installed"
    );
    assert!(
        !set_previous_install_key([0u8; 32]),
        "the all-zero previous install key must be refused"
    );
    assert!(
        !previous_install_key_derivation_active(),
        "a refused previous install must leave the slot empty"
    );
}

/// Twin of the all-zero refusal: the CURRENT-writer predicates must not
/// call a row "current" when the checked writer would refuse. Through the
/// tolerant read selector a row sealed under the all-zero key (or a legacy
/// row under a malformed master) answered current, so a licence rewrap /
/// rotation sweep reported a clean no-op over publicly known material
/// instead of refusing — the exact shortcut `rewrap_resumable` already
/// guards against for the generic families.
#[test]
fn current_writer_predicates_refuse_when_the_writer_refuses() {
    let zero_state = master_key_state_from(Some(&"00".repeat(32)), None);
    let malformed_state = MasterKeyState::Malformed(MasterKeyError::Malformed {
        var: MASTER_KEY_ENV,
    });

    // A licence row sealed under the all-zero key before the refusal: it
    // still READS (candidate preserved) but is never current.
    let zero_licence = encrypt(
        "oz-live-sealed-under-zero",
        &hmac_key(&[0u8; 32], LICENSE_API_KEY_DOMAIN),
    )
    .unwrap();
    assert!(
        !is_current_license_api_key_seal_from(&zero_licence, None, &zero_state, false),
        "a zero-sealed licence row must not report current"
    );
    // An install key does not mask the all-zero master for the predicate
    // either, exactly as it does not mask the writer.
    assert!(
        !is_current_license_api_key_seal_from(
            &zero_licence,
            Some(&[0x07u8; 32]),
            &zero_state,
            false
        ),
        "an install key must not mask an all-zero master key"
    );

    // A legacy licence row under a malformed master: the read selector
    // falls back to legacy and would call it current; the writer refuses.
    let legacy_licence = encrypt(
        "oz-live-legacy",
        &derive_key(LICENSE_API_KEY_DOMAIN, "static"),
    )
    .unwrap();
    assert!(
        !is_current_license_api_key_seal_from(&legacy_licence, None, &malformed_state, false),
        "a legacy licence row is not current under a malformed master"
    );
    // Confidential writes required with only legacy available: same.
    assert!(
        !is_current_license_api_key_seal_from(&legacy_licence, None, &MasterKeyState::Absent, true),
        "a legacy licence row is not current when confidential writes are required"
    );

    // Generic family predicates: zero-sealed sync row, refusing states.
    let zero_sync = encrypt(
        "sealed-under-zero",
        &hmac_key(&[0u8; 32], SYNC_API_KEY_DOMAIN),
    )
    .unwrap();
    for state in [&zero_state, &malformed_state] {
        assert!(
            !opens_under_current_key_only_from(
                AtRestFamily::SyncApiKey,
                &zero_sync,
                None,
                state,
                false
            ),
            "no current key exists when the writer refuses"
        );
        assert_eq!(
            current_key_id_from(AtRestFamily::SyncApiKey, None, state, false),
            "",
            "a refusing writer stamps no key id"
        );
    }
    assert_eq!(
        current_key_id_from(
            AtRestFamily::SyncApiKey,
            None,
            &MasterKeyState::Absent,
            true
        ),
        "",
        "confidential-required legacy-only also stamps no key id"
    );

    // Counter-pins: a real master key still reports its rows current and
    // stamps its key id, and absent-without-confidential keeps the
    // documented legacy writer current.
    let real = [0x0au8; 32];
    let real_state = master_key_state_from(Some(&hex::encode(real)), None);
    let real_licence = encrypt("oz-live-real", &hmac_key(&real, LICENSE_API_KEY_DOMAIN)).unwrap();
    assert!(is_current_license_api_key_seal_from(
        &real_licence,
        None,
        &real_state,
        false
    ));
    assert_eq!(
        current_key_id_from(AtRestFamily::SyncApiKey, None, &real_state, false),
        key_id_for(&hmac_key(&real, SYNC_API_KEY_DOMAIN))
    );
    assert!(is_current_license_api_key_seal_from(
        &legacy_licence,
        None,
        &MasterKeyState::Absent,
        false
    ));
    assert_eq!(
        current_key_id_from(
            AtRestFamily::SyncApiKey,
            None,
            &MasterKeyState::Absent,
            false
        ),
        key_id_for(&derive_key(SYNC_API_KEY_DOMAIN, "static"))
    );
}

/// Mutation survivor (corrupted-envelope version segment capped below four
/// characters): the window form judges a version segment of up to four
/// characters, so a brand-corrupted envelope from a three-digit version
/// generation (`v100`) still refuses instead of demoting to legacy
/// plaintext a passthrough family would hand back as the credential.
/// Five characters is past the deliberate recognition bar and stays a
/// legacy lookalike.
#[test]
fn corrupted_envelope_version_segment_length_boundary() {
    let payload = "A".repeat(43);
    let key_id = "0123456789abcdef";

    let corrupted = format!("abc.v100.{key_id}.{payload}");
    assert_eq!(survey_envelope(&corrupted), EnvelopeSurvey::Malformed);
    assert!(has_ciphertext_shape(&corrupted));
    assert!(
        decrypt_smtp_at_rest(&corrupted).is_err(),
        "four-character version segment must refuse, not pass through"
    );
    assert_eq!(
        rewrap_resumable(AtRestFamily::SmtpAtRest, &corrupted).unwrap(),
        RewrapOutcome::Unreadable,
        "a sweep must not seal over a brand-corrupted future envelope"
    );

    let lookalike = format!("abc.v1000.{key_id}.{payload}");
    assert_eq!(survey_envelope(&lookalike), EnvelopeSurvey::LegacyPlaintext);
    assert_eq!(decrypt_smtp_at_rest(&lookalike).unwrap(), lookalike);
}

/// Mutation survivor (merged corrupted envelope recognised only with an
/// all-digit version tail): the window form already refuses a version
/// segment like `v2x` or `vx` behind a corrupted brand, but the merged
/// form — brand/version separator also gone — demoted the same shape to
/// legacy plaintext, which a passthrough family hands back as the
/// credential and a rotation sweep seals over. The merged head must judge
/// its version tail by the same bar as the window form: a `v` segment of
/// up to four characters behind a stem of at least three.
#[test]
fn merged_corrupted_envelope_version_tail_matches_window_bar() {
    let payload = "A".repeat(43);
    let key_id = "0123456789abcdef";

    for head in ["abcv2x", "abcvx", "abcv", "abcv100"] {
        let corrupted = format!("{head}.{key_id}.{payload}");
        assert_eq!(
            survey_envelope(&corrupted),
            EnvelopeSurvey::Malformed,
            "{corrupted} must survey as a malformed envelope"
        );
        assert!(has_ciphertext_shape(&corrupted));
        assert!(
            decrypt_smtp_at_rest(&corrupted).is_err(),
            "merged corrupted envelope {corrupted} must refuse, not pass through"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::SmtpAtRest, &corrupted).unwrap(),
            RewrapOutcome::Unreadable,
            "a sweep must not seal over {corrupted}"
        );
    }

    // Past the bar on either axis the same shape stays a legacy lookalike:
    // a five-character version segment, or a stem below three characters.
    for head in ["abcv1000", "abv2x"] {
        let lookalike = format!("{head}.{key_id}.{payload}");
        assert_eq!(
            survey_envelope(&lookalike),
            EnvelopeSurvey::LegacyPlaintext,
            "{lookalike} is past the recognition bar"
        );
        assert_eq!(decrypt_smtp_at_rest(&lookalike).unwrap(), lookalike);
    }
}

/// Mutation survivor: `is_current_envelope` judged by key-id alone.
/// The relabelled-kid case cannot kill that mutant (the kid itself
/// mismatches), and the tampered-payload case never asked the predicate.
/// A row carrying the CURRENT kid over a payload that does not open
/// under the current key — bit-rot, or a foreign payload transplanted
/// under a copied current header — must not report current: a resumable
/// sweep trusting the label would tally it AlreadyCurrent and skip it,
/// instead of surfacing it Unreadable before the outgoing key retires.
#[test]
fn current_kid_over_unopenable_payload_is_not_current_or_skippable() {
    let sealed = encrypt_sync_api_key("rotation-secret").unwrap();
    assert!(is_current_envelope(AtRestFamily::SyncApiKey, &sealed));

    // Flip the FIRST payload character; the header (and current kid) is
    // intact. Not the last character: it may carry only trailing bits
    // (43-byte payload), where an A->B flip breaks canonical base64url
    // and the row surveys Malformed instead of V2 — that made this
    // test fail whenever the random last character was 'A'.
    let mut bytes = sealed.clone().into_bytes();
    let first_payload = sealed.rfind('.').expect("payload separator") + 1;
    bytes[first_payload] = if bytes[first_payload] == b'A' {
        b'B'
    } else {
        b'A'
    };
    let tampered = String::from_utf8(bytes).unwrap();
    assert_eq!(
        survey_envelope(&tampered),
        EnvelopeSurvey::V2 {
            key_id: current_key_id(AtRestFamily::SyncApiKey)
        },
        "the tampered row still carries the current kid"
    );
    assert!(
        !is_current_envelope(AtRestFamily::SyncApiKey, &tampered),
        "the tag, not the label, decides currency"
    );
    assert_eq!(
        rewrap_resumable(AtRestFamily::SyncApiKey, &tampered).unwrap(),
        RewrapOutcome::Unreadable,
        "a sweep must surface the row, never skip it as already current"
    );
    assert_eq!(rewrap(AtRestFamily::SyncApiKey, &tampered).unwrap(), None);
}

/// Non-canonical envelope spellings must survey as malformed, never as a
/// current v2 row: the writer emits exactly `kasirmu.v2.<kid>.<payload>`,
/// so a zero-padded version (`v02`), an extra segment, a trailing
/// separator/space or a padded payload is a corrupted envelope. Before
/// this pin a `v02` respelling surveyed as `V2` carrying the current
/// key-id even though the header bound as AEAD additional data no
/// longer matched and the row could never open — a sweep tallying by
/// survey alone would count an unreadable row as converted. Every
/// spelling must also refuse in a passthrough family and survey as
/// Unreadable to a rotation sweep, never seal over the damaged row.
#[test]
fn non_canonical_envelope_spellings_are_malformed_not_v2() {
    let sealed = encrypt_sync_api_key("spelling-secret").expect("seal");
    assert!(sealed.starts_with("kasirmu.v2."));
    let payload_start = sealed.rfind('.').expect("payload separator") + 1;
    let mut spellings = vec![
        sealed.replacen("kasirmu.v2.", "kasirmu.v02.", 1),
        sealed.replacen("kasirmu.v2.", "kasirmu.v002.", 1),
        sealed.replacen("kasirmu.v2.", "kasirmu.v0002.", 1),
        format!("{sealed}.extra"),
        format!("{sealed}."),
        format!("{sealed} "),
        format!("{sealed}\n"),
        format!("{sealed}="),
    ];
    // An empty segment between key-id and payload.
    let mut double_dot = sealed.clone();
    double_dot.insert(payload_start, '.');
    spellings.push(double_dot);

    for value in &spellings {
        assert_eq!(
            survey_envelope(value),
            EnvelopeSurvey::Malformed,
            "{value:?} is not a spelling the writer emits"
        );
        assert!(has_ciphertext_shape(value), "{value:?} is not plaintext");
        assert!(
            !is_current_envelope(AtRestFamily::SyncApiKey, value),
            "{value:?} must not report current"
        );
        assert!(
            decrypt_sync_api_key(value).is_err(),
            "fail-closed family must refuse {value:?}"
        );
        assert!(
            decrypt_smtp_at_rest(value).is_err(),
            "passthrough family must refuse {value:?}, not return it"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::SyncApiKey, value).unwrap(),
            RewrapOutcome::Unreadable,
            "a sweep must not seal over {value:?}"
        );
    }

    // A zero-padded UNKNOWN version still names its version: only the
    // v2 spelling is canonicalised, future generations stay surveyable.
    let future = sealed.replacen("kasirmu.v2.", "kasirmu.v03.", 1);
    assert_eq!(
        survey_envelope(&future),
        EnvelopeSurvey::UnknownVersion { version: 3 }
    );
    assert!(decrypt_smtp_at_rest(&future).is_err());
}

/// Mutation survivor (`value.len() == 64` widened to `>= 63`): the
/// legacy local-API secret shape is EXACTLY 64 lowercase hex. A 63- or
/// 65-plus-character hex string was never generated by any shipped
/// build, so a rotation sweep must leave it Unreadable rather than
/// sealing over what may be a corrupted or transplanted row and
/// reporting a successful migration.
#[test]
fn legacy_local_api_secret_shape_is_exactly_64_hex() {
    assert!(is_legacy_local_api_secret(&"ab".repeat(32)));
    for len in [0usize, 32, 63, 65, 128] {
        let value = "a".repeat(len);
        assert!(
            !is_legacy_local_api_secret(&value),
            "{len} hex chars is not the generated legacy shape"
        );
        assert_eq!(
            rewrap_resumable(AtRestFamily::LocalApiSecret, &value).unwrap(),
            RewrapOutcome::Unreadable,
            "a sweep must not seal over a {len}-char hex row"
        );
    }
    // Right length, one non-hex character.
    let mut value = "a".repeat(64);
    value.replace_range(63..64, "g");
    assert!(!is_legacy_local_api_secret(&value));
}

/// A blank stored value is a CLEARED credential, not a legacy plaintext
/// one: the licence twin (`rewrap_license_api_key`) already no-ops on
/// empty, the rekey sweep filters empty rows before rewrapping, and the
/// settings getters read a blank credential as absent. The generic
/// sweep must agree for every family — sealing "" (or whitespace only)
/// resurrects a cleared row as a non-empty envelope, so any raw-value
/// "is it configured" probe flips and the sweep tallies a conversion
/// where nothing was stored. WebhookSecret / LanTlsKey / LocalApiSecret
/// already answer Unreadable here; the shape-gated families must too.
/// A padded REAL value is not blank and must still migrate verbatim:
/// the gate judges blankness, it never trims a credential.
#[test]
fn blank_stored_value_is_a_cleared_credential_never_sealed_over() {
    use AtRestFamily::*;
    if master_key_from_env_checked().is_err() {
        return; // ambient malformed key: writers refuse; covered by the env-process suite
    }
    for family in [
        SyncApiKey,
        SyncTerminalSecret,
        PgSyncPassword,
        RateApiKey,
        LanPsk,
        LocalApiSecret,
        SmtpAtRest,
        ProfileAtRest,
        CloudExportAtRest,
        PaymentGatewayAtRest,
        LicenseApiKey,
        WebhookSecret,
        LanTlsKey,
    ] {
        for blank in ["", " ", "  \t\n "] {
            assert_eq!(
                rewrap_resumable(family, blank).unwrap(),
                RewrapOutcome::Unreadable,
                "{family:?} must leave a blank row untouched, not seal it"
            );
            assert_eq!(
                rewrap(family, blank).unwrap(),
                None,
                "{family:?} must not rewrite a blank row"
            );
        }
    }
    // The licence twin agrees: a blank licence row is a no-op, never
    // sealed into a confident-looking envelope.
    for blank in ["", " ", "  \t\n "] {
        assert_eq!(
            rewrap_license_api_key(blank, Some("machine-a")).unwrap(),
            None,
            "a blank licence row must be left untouched"
        );
    }
    // Counter-pin: padding around a real legacy value is part of the
    // credential and migrates byte-for-byte.
    let padded = " padded-legacy-secret ";
    let rewritten = rewrap(SyncApiKey, padded)
        .unwrap()
        .expect("a padded real value is a legacy plaintext row");
    assert_eq!(decrypt_sync_api_key(&rewritten).unwrap(), padded);
}
