//! Drives the REAL master-key environment resolution, in fresh processes.
//!
//! `MASTER_KEY_STATE` is a `OnceLock` resolved from `KASIRMU_MASTER_KEY` /
//! `OZ_MASTER_KEY` on first use, so no case inside a shared test binary can
//! observe more than the ambient environment — and mutating that environment
//! with `set_var` would race every sibling case that reads the same
//! variables. The unit suite therefore pins the pure resolution
//! (`master_key_state_from`) and the injected seams; what it cannot prove is
//! that a process which actually boots with each environment shape selects
//! the derivation, refusal, and read tolerance the contract promises.
//!
//! This file re-executes its own test binary as a child with a controlled
//! environment (the `kasirmu-logging` child-process pattern) and exchanges
//! sealed rows between children through stdout, so writer/reader agreement
//! is asserted ACROSS processes — the deployment shape, where the process
//! that seals a row is rarely the one that later opens it.
//!
//! All key material here is synthetic and fixed; nothing real is read.

use kasirmu_crypto::{
    AtRestFamily, CryptoError, MasterKeyError, current_key_id, decrypt_sync_api_key,
    encrypt_cloud_export_secret, encrypt_lan_psk, encrypt_lan_tls_key, encrypt_license_api_key,
    encrypt_local_api_secret, encrypt_payment_gateway_config, encrypt_pg_sync_password,
    encrypt_profile_field, encrypt_rate_api_key, encrypt_smtp_at_rest, encrypt_sync_api_key,
    encrypt_sync_terminal_secret, encrypt_webhook_secret, is_current_envelope,
    is_current_license_api_key_seal, master_key_derivation_active, master_key_from_env_checked,
    opens_under_current_key_only, rewrap_license_api_key, rewrap_resumable,
};

const CHILD_ENV: &str = "KASIRMU_CRYPTO_ENV_CHILD";
const CHILD_INPUT_ENV: &str = "KASIRMU_CRYPTO_ENV_CHILD_INPUT";
const PREFERRED_ENV: &str = "KASIRMU_MASTER_KEY";
const LEGACY_ENV: &str = "OZ_MASTER_KEY";
const PLAINTEXT: &str = "synthetic-row-secret";
/// Present, non-empty, and not 64 hex characters.
const MALFORMED: &str = "synthetic-not-a-key";

fn key_a() -> String {
    "0a".repeat(32)
}

fn key_b() -> String {
    "0b".repeat(32)
}

/// Child entry point. In a normal run (no `CHILD_ENV`) this is a no-op; the
/// parent case below spawns it with `CHILD_ENV = "<kind>:<action>"` and a
/// controlled master-key environment.
///
/// `kind` is the environment shape the parent installed, and the child
/// asserts the checked accessor and the derivation report agree with it
/// before performing `action` — so a resolution change (preferring the
/// legacy alias, treating malformed as absent, echoing the value) fails in
/// the child and surfaces through the parent's status assertion.
#[test]
fn master_key_env_child_entry() {
    let Ok(spec) = std::env::var(CHILD_ENV) else {
        return;
    };
    let (kind, action) = spec
        .split_once(':')
        .unwrap_or_else(|| panic!("child spec must be <kind>:<action>, got {spec:?}"));

    match kind {
        "absent" => {
            assert!(
                !master_key_from_env_checked().expect("absent is not an error"),
                "no usable master key must report Ok(false)"
            );
            assert!(
                !master_key_derivation_active(),
                "absent must not report an active master derivation"
            );
        }
        "valid" => {
            assert!(
                master_key_from_env_checked().expect("valid is not an error"),
                "a well-formed master key must report Ok(true)"
            );
            assert!(
                master_key_derivation_active(),
                "a valid master key must report an active derivation"
            );
        }
        "malformed-preferred" | "malformed-legacy" => {
            let expected_var = if kind == "malformed-preferred" {
                PREFERRED_ENV
            } else {
                LEGACY_ENV
            };
            let err = master_key_from_env_checked()
                .expect_err("a malformed master key must be refused by the checked accessor");
            assert!(
                matches!(err, MasterKeyError::Malformed { var } if var == expected_var),
                "the error must name {expected_var}, got {err:?}"
            );
            let message = err.to_string();
            assert!(
                message.contains(expected_var),
                "the message must name the variable: {message}"
            );
            assert!(
                !message.contains(MALFORMED),
                "the message must never echo the value: {message}"
            );
            assert!(
                !master_key_derivation_active(),
                "a malformed key is not an active derivation"
            );
        }
        "known-zero" => {
            let err = master_key_from_env_checked()
                .expect_err("the all-zero master key must be refused by the checked accessor");
            assert!(
                matches!(err, MasterKeyError::KnownZero { var } if var == PREFERRED_ENV),
                "the error must name {PREFERRED_ENV}, got {err:?}"
            );
            assert!(
                !master_key_derivation_active(),
                "publicly known key material is not an active master derivation"
            );
        }
        other => panic!("unknown child kind {other}"),
    }

    match action {
        "seal" => {
            let sealed = encrypt_sync_api_key(PLAINTEXT).expect("seal in child");
            assert_ne!(sealed, PLAINTEXT);
            println!("SEALED={sealed}");
        }
        "seal-licence" => {
            let sealed = encrypt_license_api_key(PLAINTEXT).expect("seal licence in child");
            println!("SEALED={sealed}");
        }
        "refuse-current" => {
            // Input is "<sync legacy row>|<licence legacy row>", both sealed
            // with no master key. A writer that would REFUSE (malformed or
            // all-zero master) has no current key, so no row may report
            // current and no rewrap may report a clean no-op over it.
            let input = std::env::var(CHILD_INPUT_ENV).expect("refuse-current needs rows");
            let (sync_row, licence_row) = input
                .split_once('|')
                .expect("refuse-current input must be <sync>|<licence>");
            assert!(
                !is_current_license_api_key_seal(licence_row),
                "a legacy licence row is not current when the writer refuses"
            );
            assert!(
                matches!(
                    rewrap_license_api_key(licence_row, None),
                    Err(CryptoError::MalformedMasterKey(_))
                ),
                "licence rewrap must refuse, never report Ok(None) as a clean sweep"
            );
            assert!(
                matches!(
                    rewrap_license_api_key("", None),
                    Err(CryptoError::MalformedMasterKey(_))
                ),
                "even an empty licence row must not report a clean sweep"
            );
            assert!(
                !is_current_envelope(AtRestFamily::SyncApiKey, sync_row),
                "a legacy row is not a current envelope when the writer refuses"
            );
            assert!(
                !opens_under_current_key_only(AtRestFamily::SyncApiKey, sync_row),
                "no current key exists when the writer refuses"
            );
            assert!(
                current_key_id(AtRestFamily::SyncApiKey).is_empty(),
                "a refusing writer stamps no key id, so survey compares fail closed"
            );
        }
        "open-ok" => {
            let input = std::env::var(CHILD_INPUT_ENV).expect("open-ok needs an input row");
            assert_eq!(
                decrypt_sync_api_key(&input).expect("row must open in this environment"),
                PLAINTEXT
            );
        }
        "open-err" => {
            let input = std::env::var(CHILD_INPUT_ENV).expect("open-err needs an input row");
            assert!(
                decrypt_sync_api_key(&input).is_err(),
                "row must NOT open in this environment"
            );
        }
        "refuse-writes" => {
            // H1 uniformity: EVERY portable writer refuses a malformed
            // master key instead of sealing under the legacy derivation,
            // and the rotation doors refuse before reporting a clean sweep.
            let writers: [(&str, Result<String, CryptoError>); 13] = [
                ("sync api key", encrypt_sync_api_key(PLAINTEXT)),
                (
                    "sync terminal secret",
                    encrypt_sync_terminal_secret(PLAINTEXT),
                ),
                ("pg sync password", encrypt_pg_sync_password(PLAINTEXT)),
                ("rate api key", encrypt_rate_api_key(PLAINTEXT)),
                ("lan psk", encrypt_lan_psk(PLAINTEXT)),
                ("local api secret", encrypt_local_api_secret(PLAINTEXT)),
                ("smtp at rest", encrypt_smtp_at_rest(PLAINTEXT)),
                ("profile field", encrypt_profile_field(PLAINTEXT)),
                (
                    "cloud export secret",
                    encrypt_cloud_export_secret(PLAINTEXT),
                ),
                (
                    "payment gateway config",
                    encrypt_payment_gateway_config(PLAINTEXT),
                ),
                ("licence api key", encrypt_license_api_key(PLAINTEXT)),
                ("webhook secret", encrypt_webhook_secret(PLAINTEXT)),
                ("lan tls key", encrypt_lan_tls_key(PLAINTEXT)),
            ];
            for (family, result) in writers {
                let err = result.expect_err(&format!(
                    "{family} writer must refuse a malformed master key"
                ));
                assert!(
                    matches!(err, CryptoError::MalformedMasterKey(_)),
                    "{family} refusal must name the master key, got {err:?}"
                );
            }
            assert!(
                matches!(
                    rewrap_resumable(AtRestFamily::SyncApiKey, PLAINTEXT),
                    Err(CryptoError::MalformedMasterKey(_))
                ),
                "a rotation sweep must refuse before reporting rows current"
            );
            assert!(
                matches!(
                    rewrap_license_api_key(PLAINTEXT, None),
                    Err(CryptoError::MalformedMasterKey(_))
                ),
                "licence rewrap must refuse rather than seal under legacy"
            );
        }
        other => panic!("unknown child action {other}"),
    }
}

/// Spawn one child with exactly the given master-key environment (both
/// variables are always cleared first, so the ambient environment of the
/// test runner can never leak into a case) and return its stdout.
fn run_child(
    kind: &str,
    action: &str,
    preferred: Option<&str>,
    legacy: Option<&str>,
    input: Option<&str>,
) -> String {
    let exe = std::env::current_exe().expect("test binary path");
    let mut command = std::process::Command::new(&exe);
    command
        .args(["--exact", "master_key_env_child_entry", "--nocapture"])
        .env(CHILD_ENV, format!("{kind}:{action}"))
        .env_remove(PREFERRED_ENV)
        .env_remove(LEGACY_ENV)
        .env_remove(CHILD_INPUT_ENV);
    if let Some(value) = preferred {
        command.env(PREFERRED_ENV, value);
    }
    if let Some(value) = legacy {
        command.env(LEGACY_ENV, value);
    }
    if let Some(value) = input {
        command.env(CHILD_INPUT_ENV, value);
    }
    let output = command.output().expect("child must spawn");
    assert!(
        output.status.success(),
        "child {kind}:{action} (preferred={preferred:?}, legacy={legacy:?}) failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Seal one row in a child and recover the ciphertext it printed.
fn seal_in_child(kind: &str, preferred: Option<&str>, legacy: Option<&str>) -> String {
    let stdout = run_child(kind, "seal", preferred, legacy, None);
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("SEALED="))
        .unwrap_or_else(|| panic!("child {kind}:seal printed no SEALED line: {stdout}"))
        .to_string()
}

fn seal_licence_in_child(kind: &str, preferred: Option<&str>, legacy: Option<&str>) -> String {
    let stdout = run_child(kind, "seal-licence", preferred, legacy, None);
    stdout
        .lines()
        .find_map(|line| line.strip_prefix("SEALED="))
        .unwrap_or_else(|| panic!("child {kind}:seal-licence printed no SEALED line: {stdout}"))
        .to_string()
}

#[test]
fn master_key_environment_governs_writers_and_readers_across_processes() {
    let (a, b) = (key_a(), key_b());

    // A row sealed with no master key (the legacy derivation) keeps opening
    // everywhere a reader is tolerant: no key, a valid key (legacy stays a
    // read candidate), and a malformed key (reads ignore it so an operator
    // can fix the variable without losing the rows).
    let legacy_row = seal_in_child("absent", None, None);
    run_child("absent", "open-ok", None, None, Some(&legacy_row));
    run_child("valid", "open-ok", Some(&a), None, Some(&legacy_row));
    run_child(
        "malformed-preferred",
        "open-ok",
        Some(MALFORMED),
        None,
        Some(&legacy_row),
    );

    // A row sealed under the preferred variable opens under the same key
    // supplied through the legacy alias (the rename must not orphan rows),
    // and under neither no key nor a malformed one — proof the writer
    // really moved off the public legacy derivation.
    let master_row = seal_in_child("valid", Some(&a), None);
    assert_ne!(
        master_row.split('.').nth(2),
        legacy_row.split('.').nth(2),
        "master and legacy writers must stamp different key ids"
    );
    run_child("valid", "open-ok", Some(&a), None, Some(&master_row));
    run_child("valid", "open-ok", None, Some(&a), Some(&master_row));
    run_child("absent", "open-err", None, None, Some(&master_row));
    run_child(
        "malformed-legacy",
        "open-err",
        None,
        Some(MALFORMED),
        Some(&master_row),
    );

    // Precedence: with both variables set to different valid keys, the
    // preferred one is the writer — its row opens under it alone and not
    // under the alias alone.
    let preferred_row = seal_in_child("valid", Some(&a), Some(&b));
    run_child("valid", "open-ok", Some(&a), None, Some(&preferred_row));
    run_child("valid", "open-err", None, Some(&b), Some(&preferred_row));

    // A set-but-empty preferred variable is judged instead of the alias:
    // it does not fall through to a valid legacy key, so the process
    // reports absent and seals a legacy row.
    let shadowed_row = seal_in_child("absent", Some("  \t"), Some(&a));
    run_child("absent", "open-ok", None, None, Some(&shadowed_row));

    // Trimming and case: a pasted key with surrounding whitespace, and an
    // upper-case key, are the same key as the clean lower-case form.
    let padded = format!("\n  {a} \t");
    let padded_row = seal_in_child("valid", Some(&padded), None);
    run_child("valid", "open-ok", Some(&a), None, Some(&padded_row));
    let upper_row = seal_in_child("valid", Some(&a.to_uppercase()), None);
    run_child("valid", "open-ok", Some(&a), None, Some(&upper_row));

    // Malformed in either variable refuses every writer. The preferred
    // variable's malformed value is judged even when the alias holds a
    // valid key — masking it is how a typo survives in a deployment.
    run_child(
        "malformed-preferred",
        "refuse-writes",
        Some(MALFORMED),
        Some(&a),
        None,
    );
    run_child(
        "malformed-legacy",
        "refuse-writes",
        None,
        Some(MALFORMED),
        None,
    );

    // Current-writer predicates under a refusing master: the legacy rows
    // above must not report current, and licence rewrap must not report a
    // clean no-op, in either the malformed or the all-zero state. The
    // all-zero state also refuses every writer exactly like malformed.
    let licence_legacy_row = seal_licence_in_child("absent", None, None);
    let combined = format!("{legacy_row}|{licence_legacy_row}");
    run_child(
        "malformed-preferred",
        "refuse-current",
        Some(MALFORMED),
        None,
        Some(&combined),
    );
    let zero = "00".repeat(32);
    run_child("known-zero", "refuse-writes", Some(&zero), None, None);
    run_child(
        "known-zero",
        "refuse-current",
        Some(&zero),
        None,
        Some(&combined),
    );
}
