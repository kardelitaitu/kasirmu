//! Refusal-matrix tests for LAN passphrase strength.
//!
//! The passphrase is the only secret protecting the noise-psk-v2
//! handshake: a captured handshake plus the (non-secret) salt lets an
//! attacker test guesses offline at Argon2id speed, so the set door
//! must refuse passphrases a dictionary reaches quickly. Each weak
//! class gets its own typed reason so the operator UI can say what to
//! fix; a strong passphrase sentence must pass untouched.

// The `float_cmp` assertions here compare against the EXACT 0.0 the
// estimator returns by construction for an empty character pool. An
// epsilon would weaken the refusal-floor pin; same rationale as
// `popularity_tests.rs`.
#![allow(clippy::float_cmp)]

use super::*;

fn refusal(passphrase: &str) -> LanPassphraseError {
    validate_lan_passphrase(passphrase).expect_err(&format!("{passphrase:?} must be refused"))
}

#[test]
fn lan_passphrase_rejects_shorter_than_twelve_chars() {
    assert_eq!(
        refusal("Xk9#mQ2$vL8"),
        LanPassphraseError::TooShort { len: 11, min: 12 }
    );
    assert_eq!(
        refusal(""),
        LanPassphraseError::TooShort { len: 0, min: 12 }
    );
    // Characters, not bytes: eleven multi-byte chars are still short.
    assert_eq!(
        refusal("ééééééééééé"),
        LanPassphraseError::TooShort { len: 11, min: 12 }
    );
}

#[test]
fn lan_passphrase_rejects_all_same_char() {
    assert_eq!(refusal("aaaaaaaaaaaa"), LanPassphraseError::AllSameChar);
    assert_eq!(refusal("AaAaAaAaAaAa"), LanPassphraseError::AllSameChar);
    assert_eq!(refusal("111111111111"), LanPassphraseError::AllSameChar);
}

#[test]
fn lan_passphrase_rejects_common_passwords_and_variants() {
    for weak in [
        "password1234",
        "Password123!",
        "p@ssw0rd!2024",
        "adminadmin12",
        "administrator1",
        "kasir1234567",
        "kasir.mu2024!",
        "KASIRMU!2024",
        "k4s1r-k4s1r!",
        "qwertyuiop12",
        "letmein12345",
        "welcome2024!",
        "rahasia12345",
        "changeme1234",
        "hunter2hunter2",
    ] {
        assert_eq!(
            refusal(weak),
            LanPassphraseError::CommonPassword,
            "{weak:?} is a common password or a decorated variant of one"
        );
    }
}

#[test]
fn lan_passphrase_rejects_sequential_runs() {
    for weak in [
        "xabcdY9!mQ2$v",
        "Z9!dcba-mQ2$vL",
        "mQ2$1234vL8pX",
        "mQ2$9876vL8pX",
        "Xk9#mnopQ2$vL",
    ] {
        assert_eq!(
            refusal(weak),
            LanPassphraseError::SequentialRun,
            "{weak:?} contains a sequential run"
        );
    }
}

#[test]
fn lan_passphrase_rejects_keyboard_walks() {
    for weak in [
        "Xk9#qwerQ2$vL",
        "mQ2$asdfvL8pX",
        "Zx9!weRtYu77",
        "mQ2$zxcvvL8pX",
        "Xk9#1qazQ2$vL",
        "mQ2$poiuvL8pX",
    ] {
        assert_eq!(
            refusal(weak),
            LanPassphraseError::KeyboardWalk,
            "{weak:?} contains a keyboard walk"
        );
    }
}

#[test]
fn lan_passphrase_rejects_low_entropy_repeats() {
    for weak in [
        "ababababababab",
        "kucing kucing kucing",
        "aaaaabbbbbccccc",
        "Ab1!Ab1!Ab1!Ab1!",
        "abcabcabcabcab",
    ] {
        assert!(
            matches!(
                refusal(weak),
                LanPassphraseError::InsufficientEntropy {
                    required_bits: 50,
                    ..
                }
            ),
            "{weak:?} must fail the entropy floor, got {:?}",
            refusal(weak)
        );
    }
}

#[test]
fn lan_passphrase_accepts_strong_passphrase_sentence() {
    // A sentence an operator can type on both terminals: length and
    // word variety carry the entropy, no symbol soup required.
    assert_eq!(
        validate_lan_passphrase("kucing oranye tidur di atas meja kayu"),
        Ok(())
    );
    assert_eq!(
        validate_lan_passphrase("kopi tubruk tanpa gula pagi ini"),
        Ok(())
    );
}

#[test]
fn lan_passphrase_accepts_strong_twelve_char_mixed() {
    assert_eq!(validate_lan_passphrase("Xk9#mQ2$vL8p"), Ok(()));
    // Twelve distinct lowercase letters clear the 50-bit floor
    // (12 * log2(26) ~= 56 bits) with no pattern to exploit.
    assert_eq!(validate_lan_passphrase("xkqmzvprtbna"), Ok(()));
}

#[test]
fn lan_passphrase_common_word_inside_long_sentence_is_not_common() {
    // The common-list check targets passphrases that ARE a common
    // password (plus decoration), not a long sentence that merely
    // mentions the word: refusing the sentence would teach operators
    // to pick something shorter.
    assert_eq!(
        validate_lan_passphrase("kucing oranye tidur di atas kasir kayu"),
        Ok(())
    );
}

#[test]
fn lan_passphrase_entropy_estimate_penalises_repeats() {
    let varied = estimate_lan_passphrase_entropy_bits("xkqmzvprtbna");
    let repeated = estimate_lan_passphrase_entropy_bits("abababababab");
    assert!(varied >= 50.0, "varied estimate {varied} must clear 50");
    assert!(
        repeated < 50.0,
        "repeated estimate {repeated} must stay under 50"
    );
    assert!(varied > repeated);
}

#[test]
fn lan_passphrase_error_never_echoes_the_passphrase() {
    for weak in ["password1234", "aaaaaaaaaaaa", "xabcdY9!mQ2$v"] {
        let message = refusal(weak).to_string();
        assert!(
            !message.contains(weak),
            "error must not carry the passphrase: {message}"
        );
    }
}

#[test]
fn lan_passphrase_entropy_is_zero_for_empty_and_control_only_input() {
    // The estimator feeds a refusal floor: input with no character class
    // at all must estimate zero, never a plausible-looking pool size.
    // Control characters belong to no class (not lowercase/uppercase/
    // digit/space/punctuation/non-ASCII), so a control-only string has
    // an empty pool however long it is.
    assert_eq!(
        estimate_lan_passphrase_entropy_bits("").to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        estimate_lan_passphrase_entropy_bits("\t\n\r\u{b}\u{c}").to_bits(),
        0.0_f64.to_bits()
    );
    assert_eq!(
        estimate_lan_passphrase_entropy_bits(&"\t".repeat(64)).to_bits(),
        0.0_f64.to_bits(),
        "length alone must not manufacture entropy from an empty pool"
    );
}

#[test]
fn lan_passphrase_non_ascii_characters_carry_entropy_pool() {
    // Twelve distinct non-ASCII characters draw from the documented
    // 64-symbol non-ASCII pool: 12 * log2(64) = 72 bits, clearing the
    // 50-bit floor with no ASCII class present at all. An estimator
    // that ignored the class would read an empty pool and refuse a
    // passphrase an operator typed on a non-English keyboard layout.
    let varied = "éèêëàáâäùúûü";
    assert_eq!(varied.chars().count(), 12);
    let estimate = estimate_lan_passphrase_entropy_bits(varied);
    assert!(
        (estimate - 72.0).abs() < 1e-9,
        "non-ASCII pool estimate {estimate} must be 72 bits"
    );
    assert_eq!(validate_lan_passphrase(varied), Ok(()));

    // The repeat cap still applies inside the class: one non-ASCII
    // character repeated is one guess, not twelve.
    let repeated = estimate_lan_passphrase_entropy_bits("éééééééééééé");
    assert!(
        repeated < 50.0,
        "repeated non-ASCII estimate {repeated} must stay under 50"
    );
}
