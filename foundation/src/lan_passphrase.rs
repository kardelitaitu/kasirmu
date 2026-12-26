//! LAN passphrase strength validation.
//!
//! The LAN passphrase (`lan_server.psk`) is the only secret behind the
//! noise-psk-v2 handshake: Argon2id derives the PSK from it with a
//! per-store salt that is not secret, so anyone who captures one
//! handshake can test passphrase guesses offline at Argon2id speed.
//! Argon2id raises the price of a guess; it cannot rescue a passphrase
//! a dictionary reaches in its first thousand tries. This module is
//! the strength gate for the doors that SET or CHANGE the passphrase.
//!
//! It deliberately does not gate reads or startup: a store that
//! already holds a weak passphrase keeps running (the operator rotates
//! it when ready) instead of bricking its LAN on upgrade.
//!
//! # Why foundation
//!
//! The canonical validator lives in this bottom tier because both of
//! its consumers sit above it and neither can depend on the other:
//! `kasirmu-lan` re-exports it from its noise module (the transport
//! whose handshake the passphrase protects), and `platform-core`'s
//! typed setter calls it directly. `platform-core` cannot depend on
//! `kasirmu-lan` — that crate reaches `platform-core` through
//! `kasirmu-core`, so the edge would be a cycle — and a second copy of
//! the rules in the setter would drift from the first. Pure
//! computation over a `&str` is exactly what this tier is for.
//!
//! # The rules, in refusal order
//!
//! 1. At least [`LAN_PASSPHRASE_MIN_CHARS`] characters.
//! 2. Not a single repeated character.
//! 3. Not a common password, including decorated variants
//!    (`Password123!`, `p@ssw0rd`, `kasir2024`, a common word
//!    repeated). A long sentence that merely contains a common word
//!    is not refused for that word alone.
//! 4. No sequential run of four (`abcd`, `dcba`, `1234`, `9876`).
//! 5. No keyboard walk of four (`qwer`, `asdf`, `1qaz`, reversed
//!    rows included).
//! 6. Estimated entropy at least
//!    [`LAN_PASSPHRASE_MIN_ENTROPY_BITS`] bits: charset-class pool
//!    size, with repeated characters discounted and a passphrase that
//!    is one unit repeated capped near that unit's entropy.
//!
//! The empty passphrase is refused here as too short; clearing the
//! setting is the setter's decision, made before it calls this gate.

/// Minimum LAN passphrase length in characters.
pub const LAN_PASSPHRASE_MIN_CHARS: usize = 12;

/// Minimum estimated LAN passphrase entropy in bits.
///
/// 50 bits at Argon2id's OWASP-floor cost (19 MiB, 2 passes) puts an
/// offline search out of practical reach while still admitting a
/// passphrase sentence an operator can type on two terminals.
pub const LAN_PASSPHRASE_MIN_ENTROPY_BITS: u32 = 50;

/// Longest sequential / keyboard run tolerated is one below this.
const PATTERN_RUN: usize = 4;

/// A common word may make up a refused passphrase plus at most this
/// many extra normalised characters of decoration (`password` +
/// `2024`-style padding, already digit-stripped, or a short prefix).
/// Beyond that the passphrase is a sentence that contains the word,
/// and its entropy is judged by the estimator instead.
const COMMON_DECORATION_SLACK: usize = 6;

/// Small embedded common-password list, normalised (lowercase,
/// alphanumeric only, no digits). Deliberately short: it covers the
/// passwords an attacker tries first against a POS LAN — generic
/// top-list entries plus the product/store vocabulary an operator is
/// likeliest to pick — while the length, pattern and entropy rules
/// carry the rest. Growing it is a one-line, reviewable act.
const COMMON_PASSWORDS: &[&str] = &[
    "password",
    "passwd",
    "passwort",
    "admin",
    "administrator",
    "kasir",
    "kasirmu",
    "kasirku",
    "qwerty",
    "qwertyuiop",
    "asdfgh",
    "zxcvbn",
    "letmein",
    "welcome",
    "monkey",
    "dragon",
    "football",
    "baseball",
    "iloveyou",
    "sunshine",
    "princess",
    "superman",
    "batman",
    "starwars",
    "pokemon",
    "naruto",
    "indonesia",
    "jakarta",
    "bismillah",
    "rahasia",
    "changeme",
    "default",
    "secret",
    "master",
    "login",
    "guest",
    "root",
    "warung",
    "sayang",
    "cinta",
    "merdeka",
    "garuda",
    "pancasila",
    "komputer",
    "internet",
    "samsung",
    "xiaomi",
    "hunter",
];

/// Keyboard rows and columns a walk can follow, lowercase. Reversed
/// walks are checked against the reversed strings, so each line is
/// listed once.
const KEYBOARD_LINES: &[&str] = &[
    "1234567890",
    "qwertyuiop",
    "asdfghjkl",
    "zxcvbnm",
    "!@#$%^&*()",
    "1qaz",
    "2wsx",
    "3edc",
    "4rfv",
    "5tgb",
    "6yhn",
    "7ujm",
    "8ik,",
    "9ol.",
    "0p;/",
];

/// Why a LAN passphrase was refused.
///
/// The reason is safe to show an operator: it names the rule that
/// failed and never echoes the passphrase itself.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LanPassphraseError {
    /// Shorter than [`LAN_PASSPHRASE_MIN_CHARS`] characters.
    #[error("LAN passphrase must be at least {min} characters (got {len})")]
    TooShort {
        /// Actual character count.
        len: usize,
        /// Required minimum character count.
        min: usize,
    },
    /// A common / guessable password (or a decorated variant of one).
    #[error("LAN passphrase is a common password; choose something less guessable")]
    CommonPassword,
    /// Every character is the same (ignoring case).
    #[error("LAN passphrase must not repeat a single character")]
    AllSameChar,
    /// Contains a sequential run such as `abcd` or `9876`.
    #[error("LAN passphrase must not contain a sequential run such as abcd or 1234")]
    SequentialRun,
    /// Contains a keyboard walk such as `qwer` or `asdf`.
    #[error("LAN passphrase must not contain a keyboard walk such as qwer or asdf")]
    KeyboardWalk,
    /// Estimated entropy below [`LAN_PASSPHRASE_MIN_ENTROPY_BITS`].
    #[error(
        "LAN passphrase is too predictable (estimated {estimated_bits} bits, need at least {required_bits}); use a longer passphrase"
    )]
    InsufficientEntropy {
        /// Estimated entropy in bits, rounded.
        estimated_bits: u32,
        /// Required minimum entropy in bits.
        required_bits: u32,
    },
}

/// Estimate a passphrase's entropy in bits.
///
/// Charset-class model: the pool is the sum of the classes present
/// (lowercase 26, uppercase 26, digits 10, punctuation 32, space 1,
/// non-ASCII 64), each character contributes `log2(pool)` the first
/// time it appears and a quarter of that on repeats — a repeated
/// character is far more predictable than a fresh draw from the pool.
/// A passphrase that is one unit repeated (exactly or with a partial
/// tail) is capped at the unit's estimate plus `log2(repeats)`:
/// guessing the unit guesses the whole.
///
/// This is an estimator for a refusal floor, not a measurement: it
/// cannot know a sentence is a quotation, which is what the
/// common-password list and the length floor are for.
#[must_use]
pub fn estimate_lan_passphrase_entropy_bits(passphrase: &str) -> f64 {
    let chars: Vec<char> = passphrase.chars().collect();
    if chars.is_empty() {
        return 0.0;
    }
    let base = charset_estimate(&chars);
    match smallest_period(&chars) {
        Some(period) if period < chars.len() => {
            let unit = charset_estimate(&chars[..period]);
            #[allow(clippy::cast_precision_loss)]
            let repeats = chars.len() as f64 / period as f64;
            base.min(unit + repeats.log2())
        }
        _ => base,
    }
}

/// Validate a LAN passphrase for a set/change door.
///
/// Returns the first rule that refuses it, most specific first, so
/// the operator is told what to fix rather than handed a score. See
/// the module docs for the rules and for why reads/startup are not
/// gated by this.
pub fn validate_lan_passphrase(passphrase: &str) -> Result<(), LanPassphraseError> {
    let chars: Vec<char> = passphrase.chars().collect();
    if chars.len() < LAN_PASSPHRASE_MIN_CHARS {
        return Err(LanPassphraseError::TooShort {
            len: chars.len(),
            min: LAN_PASSPHRASE_MIN_CHARS,
        });
    }
    let lowered: Vec<char> = passphrase.to_lowercase().chars().collect();
    if lowered.iter().all(|c| *c == lowered[0]) {
        return Err(LanPassphraseError::AllSameChar);
    }
    if is_common_password(passphrase) {
        return Err(LanPassphraseError::CommonPassword);
    }
    if has_sequential_run(&lowered) {
        return Err(LanPassphraseError::SequentialRun);
    }
    if has_keyboard_walk(&lowered) {
        return Err(LanPassphraseError::KeyboardWalk);
    }
    let estimated = estimate_lan_passphrase_entropy_bits(passphrase);
    if estimated < f64::from(LAN_PASSPHRASE_MIN_ENTROPY_BITS) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let estimated_bits = estimated.round() as u32;
        return Err(LanPassphraseError::InsufficientEntropy {
            estimated_bits,
            required_bits: LAN_PASSPHRASE_MIN_ENTROPY_BITS,
        });
    }
    Ok(())
}

/// Charset-pool estimate with the repeat discount; see
/// [`estimate_lan_passphrase_entropy_bits`].
fn charset_estimate(chars: &[char]) -> f64 {
    let mut pool: u32 = 0;
    if chars.iter().any(char::is_ascii_lowercase) {
        pool += 26;
    }
    if chars.iter().any(char::is_ascii_uppercase) {
        pool += 26;
    }
    if chars.iter().any(char::is_ascii_digit) {
        pool += 10;
    }
    if chars.contains(&' ') {
        pool += 1;
    }
    if chars.iter().any(char::is_ascii_punctuation) {
        pool += 32;
    }
    if chars.iter().any(|c| !c.is_ascii()) {
        pool += 64;
    }
    if pool == 0 {
        return 0.0;
    }
    let per_char = f64::from(pool).log2();
    let mut seen: Vec<char> = Vec::new();
    let mut total = 0.0;
    for c in chars {
        if seen.contains(c) {
            total += per_char * 0.25;
        } else {
            seen.push(*c);
            total += per_char;
        }
    }
    total
}

/// Smallest period `p` such that the whole string is the first `p`
/// characters repeated (the final repeat may be partial), if any.
fn smallest_period(chars: &[char]) -> Option<usize> {
    (1..chars.len()).find(|&p| chars.iter().enumerate().all(|(i, c)| *c == chars[i % p]))
}

/// Whether the passphrase is a common password under any of the
/// normalisations an operator's decoration survives: case folding,
/// punctuation/digit stripping, and leetspeak decoding (`p@ssw0rd`,
/// `k4s1r`). A candidate matches when it equals a list entry, is a
/// list entry repeated, or contains a list entry with at most
/// [`COMMON_DECORATION_SLACK`] characters around it.
fn is_common_password(passphrase: &str) -> bool {
    let plain: String = passphrase
        .to_lowercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let leet: String = passphrase
        .to_lowercase()
        .chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            other => other,
        })
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let candidates = [
        plain.clone(),
        plain.chars().filter(|c| !c.is_ascii_digit()).collect(),
        leet.clone(),
        leet.chars().filter(|c| !c.is_ascii_digit()).collect(),
    ];
    candidates.iter().any(|candidate| {
        COMMON_PASSWORDS.iter().any(|common| {
            candidate == common
                || is_repetition_of(candidate, common)
                || (common.len() >= 5
                    && candidate.len() <= common.len() + COMMON_DECORATION_SLACK
                    && candidate.contains(common))
        })
    })
}

/// Whether `candidate` is `unit` repeated two or more times exactly.
fn is_repetition_of(candidate: &str, unit: &str) -> bool {
    !unit.is_empty()
        && candidate.len() > unit.len()
        && candidate.len().is_multiple_of(unit.len())
        && candidate
            .as_bytes()
            .chunks(unit.len())
            .all(|chunk| chunk == unit.as_bytes())
}

/// Whether any [`PATTERN_RUN`] consecutive characters step by +1 or
/// -1 each time within the letters or within the digits (`abcd`,
/// `dcba`, `1234`, `9876`). A repeated character breaks the run:
/// `aaaab` is a repeat problem for the entropy estimator, not a
/// sequence.
fn has_sequential_run(lowered: &[char]) -> bool {
    let mut ascending = 1usize;
    let mut descending = 1usize;
    for pair in lowered.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let same_family = (a.is_ascii_lowercase() && b.is_ascii_lowercase())
            || (a.is_ascii_digit() && b.is_ascii_digit());
        if same_family && b as u32 == a as u32 + 1 {
            ascending += 1;
        } else {
            ascending = 1;
        }
        if same_family && a as u32 == b as u32 + 1 {
            descending += 1;
        } else {
            descending = 1;
        }
        if ascending >= PATTERN_RUN || descending >= PATTERN_RUN {
            return true;
        }
    }
    false
}

/// Whether any [`PATTERN_RUN`] consecutive characters walk along a
/// keyboard row or column in either direction (`qwer`, `rewq`,
/// `1qaz`). Case is folded by the caller; shifted symbols match
/// their own row (`!@#$`).
fn has_keyboard_walk(lowered: &[char]) -> bool {
    let text: String = lowered.iter().collect();
    KEYBOARD_LINES.iter().any(|line| {
        let reversed: String = line.chars().rev().collect();
        text.chars()
            .collect::<Vec<_>>()
            .windows(PATTERN_RUN)
            .any(|window| {
                let run: String = window.iter().collect();
                line.contains(&run) || reversed.contains(&run)
            })
    })
}

#[cfg(test)]
#[path = "lan_passphrase_tests.rs"]
mod tests;
