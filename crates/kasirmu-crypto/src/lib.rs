/*
findings: CryptoError marked #[non_exhaustive] per house convention; one .expect() in hmac_key documented as INVARIANT (32-byte HMAC key never empty, safe by construction); 0 unsafe blocks verified by source sweep; portable derivation is documented obfuscation (not confidentiality), master-key opt-in available via OZ_MASTER_KEY env; 196-line test suite covers all paths. No new defects found.
next: none — crate is stable and well-tested | perf: N/A
*/
//! AES-256-GCM encryption helpers for encrypting sensitive data at rest.
//!
//! Uses AES-256-GCM with a key derived from a domain prefix and either
//! the machine's hardware fingerprint (machine-bound) or a static
//! derivation (portable across machines).
//!
//! Ciphertext format (envelope v2, G5.1):
//! `kasirmu.v2.<key-id>.<base64url(nonce || ciphertext || tag)>` where
//! `nonce` is 12 bytes (random), `tag` is the 16-byte GCM tag, and
//! `key-id` is 16 lowercase hex chars identifying the derived key that
//! wrote the row (see [`survey_envelope`]). The `kasirmu.v2.<key-id>`
//! header is bound into the AEAD as additional data, so relabelling a
//! row fails authentication. Readers also accept the pre-v2 (v1) bare
//! `base64(nonce || ciphertext || tag)` form forever; a `kasirmu.v<N>.`
//! value with `N != 2` is refused, never passed through as legacy
//! plaintext. The `kasirmu.v<digits>.` namespace is therefore reserved:
//! a legacy plaintext credential in that shape is refused rather than
//! returned.
//!
//! Reads are branch-tolerant: a row is accepted under whichever candidate
//! derivation authenticates it - the family's legacy derivation, the
//! `OZ_MASTER_KEY` HMAC derivation, or (C1 slice S2b-1) a per-install key
//! installed into this process with [`set_install_key`]. Writes still use
//! exactly one derivation, selected by [`portable_key`]: install key when one is
//! installed, else `OZ_MASTER_KEY`, else legacy. With no key installed the
//! selection is byte-identical to the pre-S2b-1 behaviour, so this seam alone
//! changes nothing at runtime.
//!
//! Reads stay tolerant of a MALFORMED master key (it is treated as absent, so
//! legacy rows still open); writes do not. [`portable_key_checked`] refuses to
//! seal anything when [`MASTER_KEY_ENV`] is present and is not 64 hex
//! characters, because silently falling back to the legacy derivation is the H1
//! defect: that key is a compile-time function of the domain, so anyone who can
//! read this source can recompute it.

// rustdoc::private_intra_doc_links is allowed crate-wide, deliberately.
//
// The crate's public API is small (`encrypt`, `decrypt`, `install_key`,
// `set_install_key`, `install_key_derivation_active`,
// `master_key_derivation_active`) but its correctness argument lives in the
// PRIVATE derivation helpers: `portable_key`, `candidate_keys`, `hmac_key`
// and `master_key_from_env`. The public doc comments reference those helpers
// by intra-doc link because naming the actual function is more precise than a
// prose description — "falls back in `portable_key`" says something a reader
// can verify, "falls back to the legacy derivation" does not.
//
// Rustdoc cannot resolve a link to a private item from a public doc, so
// `RUSTDOCFLAGS="-D warnings"` turns each one into an error (measured
// 2026-09-27: 10 sites across this file). Rendering them as plain code spans
// instead would keep the build green and lose the navigability that makes
// them worth writing.
//
// The allow is scoped to this lint only, so a genuinely broken link — one
// pointing at an item that does NOT exist — still fails the build. Only
// "private but present" is tolerated, which is exactly the case that is
// correct here.
#![deny(unsafe_code)]
#![allow(rustdoc::private_intra_doc_links)]

pub mod audit_chain;

use aes_gcm::{
    Aes256Gcm, KeyInit,
    aead::{Aead, Payload, array::Array},
};
use hmac::{Hmac, Mac};
use rand::Rng;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// Error type for cryptographic operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CryptoError {
    /// An internal cryptographic error occurred.
    #[error("crypto error: {0}")]
    Internal(String),
    /// The at-rest master key is present but unusable, so a WRITE was refused
    /// rather than sealed under the legacy derivation (H1).
    ///
    /// Transparent: the message is [`MasterKeyError`]'s, which names the
    /// variable and the expected format and never echoes the value.
    #[error(transparent)]
    MalformedMasterKey(MasterKeyError),
    /// Confidential writes are required in this process (boot found no
    /// durable keyring) and neither an install key nor a master key is
    /// available, so sealing under the public-constant legacy derivation
    /// was refused instead of silently downgrading.
    #[error(
        "refusing to seal a credential under the legacy public-constant derivation:          no per-install key is installed and no master key is configured. The OS          keychain/Keystore was unavailable at boot; fix it and restart. Existing          rows remain readable."
    )]
    LegacyDerivationRefused,
}

/// Whether this process refuses new writes under the legacy derivation.
///
/// Set once at boot by the shell when the per-install key could not be
/// resolved from a durable keyring (Android Keystore / iOS-macOS Keychain /
/// Windows Credential Manager / Linux Secret Service). Default off so
/// library consumers, tests and the CLI keep the documented legacy
/// behaviour; the shipped shells turn it on exactly when they would
/// otherwise silently downgrade every credential family to a key anyone
/// with the source can recompute.
static REQUIRE_CONFIDENTIAL_WRITES: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Require confidential at-rest writes for the rest of this process:
/// [`portable_key_checked`] refuses the legacy derivation when neither an
/// install key nor a valid master key is present. Reads are unaffected —
/// legacy rows keep opening so a later boot with a working keyring can
/// rewrap them.
pub fn require_confidential_at_rest_writes() {
    REQUIRE_CONFIDENTIAL_WRITES.store(true, std::sync::atomic::Ordering::SeqCst);
}

/// Whether [`require_confidential_at_rest_writes`] has been called.
#[must_use]
pub fn confidential_at_rest_writes_required() -> bool {
    REQUIRE_CONFIDENTIAL_WRITES.load(std::sync::atomic::Ordering::SeqCst)
}

// ── Key derivation ───────────────────────────────────────────────────

/// Derive a 256-bit AES key from a domain prefix and machine ID via SHA-256.
///
/// The key is deterministic for the same domain + machine ID — this is by
/// design: machine-bound encryption binds the ciphertext to the hardware
/// that owns it.
///
/// # Unsalted-KDF note (audit F-029)
///
/// SHA-256 is used directly over `domain || machine_id` with no salt.
/// This is acceptable here because the input is a hardware fingerprint,
/// not a user-chosen low-entropy secret: there is no offline-guessing
/// target, and domain separation (see the `*_DOMAIN` prefixes) prevents
/// cross-domain key reuse. The machine ID's entropy is not verified by
/// this crate — deployments should pass a UUID-grade fingerprint
/// (`kasirmu_hal` device id), not a guessable name.
fn derive_key(domain: &[u8], machine_id: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    hasher.update(machine_id.as_bytes());
    let hash = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

/// Derive the default static 256-bit key from a domain prefix (no
/// machine binding).
///
/// # Threat model (audit F-029)
///
/// This key is a public constant: anyone with the repo can derive it
/// and decrypt every portable at-rest value in any deployment's
/// database. It protects against opportunistic database inspection
/// only — it is obfuscation, NOT confidentiality. Deployments that
/// need real at-rest confidentiality set [`MASTER_KEY_ENV`] (`KASIRMU_MASTER_KEY`;
/// the legacy `OZ_MASTER_KEY` is still read) — see [`derive_static_key`];
/// a value that is present but is not 64 hex characters is refused by every
/// write path rather than silently landing here ([`portable_key_checked`]);
/// a keyring-backed master key was
/// deliberately NOT adopted because it would break the documented
/// cross-machine portability of these fields.
fn derive_static_key(domain: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(domain);
    let hash = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&hash);
    key
}

/// The preferred environment variable holding the at-rest master key.
///
/// `OZ_MASTER_KEY` ([`MASTER_KEY_ENV_LEGACY`]) is the pre-rebrand name and is
/// still read, because renaming it outright would orphan every credential
/// family derived from it; this name is preferred so a deployment can move over
/// before the alias is retired.
const MASTER_KEY_ENV: &str = "KASIRMU_MASTER_KEY";

/// The pre-rebrand alias of [`MASTER_KEY_ENV`], honoured while it is set.
const MASTER_KEY_ENV_LEGACY: &str = "OZ_MASTER_KEY";

/// Pick the master-key value, preferring the new name over the legacy alias, and
/// report WHICH variable it came from so an error can name it.
///
/// Split out of [`master_key_state_from`] so the precedence is testable without
/// mutating the process environment, where a `set_var` would race every other
/// case in this binary that reads the key. The preferred name is judged
/// *instead of* the alias whenever it is set at all, so a set-but-empty preferred
/// value does not fall through to a valid alias — the pre-fix answer, preserved.
fn master_key_raw_and_var_from<'a>(
    preferred: Option<&'a str>,
    legacy: Option<&'a str>,
) -> Option<(&'a str, &'static str)> {
    match (preferred, legacy) {
        (Some(raw), _) => Some((raw, MASTER_KEY_ENV)),
        (None, Some(raw)) => Some((raw, MASTER_KEY_ENV_LEGACY)),
        (None, None) => None,
    }
}

/// [`master_key_raw_and_var_from`] without the provenance, kept because the
/// precedence case predates the variable name mattering.
#[cfg(test)]
fn master_key_raw_from(preferred: Option<String>, legacy: Option<String>) -> Option<String> {
    master_key_raw_and_var_from(preferred.as_deref(), legacy.as_deref())
        .map(|(raw, _)| raw.to_string())
}

/// Why the at-rest master key read from the environment cannot be used.
///
/// The variants are "present, non-empty, and not a key" and "present and the
/// all-zero key". **Absence is not an
/// error**: it is the documented legacy selection (local development must not need
/// a key), which [`master_key_from_env_checked`] reports as `Ok(false)`.
///
/// The message names the variable and the expected format and never the value: an
/// error string reaches a log, and a log is where key material must not land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum MasterKeyError {
    /// The variable holds a non-empty value that is not 64 hexadecimal characters.
    #[error(
        "{var} is malformed: expected exactly 64 hexadecimal characters (32 bytes) after \
         trimming whitespace; the value is deliberately not echoed. Sealing new values is \
         refused while the variable is set but unusable, so a typo cannot silently move \
         every sealed column onto the key derived from a public constant. Unset the \
         variable to use the legacy derivation, or set a valid 64-hex-character key."
    )]
    Malformed {
        /// The variable that holds the malformed value.
        var: &'static str,
    },
    /// The variable holds the all-zero key: well-formed hex, but publicly
    /// known key material — the hex twin of a blank secret. Honest
    /// generation produces it with probability 2^-256, so its presence
    /// means a placeholder or a zeroed buffer was configured. Sealing
    /// under it would derive every at-rest family from a key anyone can
    /// guess, so writes refuse exactly as for a malformed value; reads
    /// keep it as a candidate so rows already sealed under it stay
    /// readable for migration.
    #[error(
        "{var} is the all-zero key: publicly known key material, so sealing new \
         values under it is refused. Set a randomly generated 64-hex-character \
         key, or unset the variable to use the legacy derivation. Existing rows \
         sealed under the all-zero key remain readable."
    )]
    KnownZero {
        /// The variable that holds the all-zero value.
        var: &'static str,
    },
}

/// The decoded 32-byte master key, zeroed in place when dropped.
///
/// This exists so the process-lifetime copy is not a bare `[u8; 32]`: `Drop`
/// overwrites the bytes. `zeroize` is not a dependency of this crate (it is
/// neither in `[workspace.dependencies]` nor in this crate's manifest) and adding
/// one was out of scope for the H1 fix, so this is the dependency-free
/// equivalent: `fill(0)` plus an opaque `black_box` use of the buffer, which
/// stops the optimizer deleting a store nothing later reads. A volatile store
/// would be stronger and is not available here — `#![deny(unsafe_code)]`.
///
/// Scope: the DECODED bytes. The hex string they were decoded from is a
/// `String` from `std::env::var` and is dropped un-zeroized, as before.
struct MasterKeyBytes([u8; 32]);

impl MasterKeyBytes {
    /// Borrow the key material.
    fn as_array(&self) -> &[u8; 32] {
        &self.0
    }

    /// Overwrite the key material in place.
    fn zero_in_place(&mut self) {
        self.0.fill(0);
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
        std::hint::black_box(&self.0);
    }
}

impl Drop for MasterKeyBytes {
    fn drop(&mut self) {
        self.zero_in_place();
    }
}

/// What the environment says about the at-rest master key, resolved once.
///
/// Cached as a RESOLUTION rather than as an `Option`, so the malformed answer is
/// cached too and a reader and a writer in one process can never disagree about
/// what the variable holds.
enum MasterKeyState {
    /// Neither variable is set, or the preferred one holds nothing but whitespace:
    /// the legacy derivation is the writer, which is the documented dev default.
    Absent,
    /// A well-formed key: the master-key HMAC derivation is the writer.
    Valid(MasterKeyBytes),
    /// Present and non-empty but not a key. Writes REFUSE; reads ignore it.
    Malformed(MasterKeyError),
    /// The all-zero key. Writes REFUSE (publicly known material); reads
    /// keep it as a candidate so already-sealed rows stay migratable.
    KnownZero(MasterKeyBytes, &'static str),
}

/// Decode exactly 64 hex characters into 32 bytes.
///
/// `hex::decode` already rejects a non-hex character, an embedded space or newline
/// and an odd-length string; `try_into` is the length gate that makes 63 or 65
/// characters a rejection rather than a short or long key. Case is not
/// significant, exactly as before.
fn decode_master_key_hex(trimmed: &str) -> Option<[u8; 32]> {
    hex::decode(trimmed).ok()?.try_into().ok()
}

/// Resolve the pair of environment values into a [`MasterKeyState`].
///
/// Pure, so the truth table (unset / empty / 63 / 64 / 65 hex chars / non-hex /
/// inner whitespace / surrounding newline) is testable without `set_var`, which
/// would race every other case in this binary that reads the same variable.
fn master_key_state_from(preferred: Option<&str>, legacy: Option<&str>) -> MasterKeyState {
    let Some((raw, var)) = master_key_raw_and_var_from(preferred, legacy) else {
        return MasterKeyState::Absent;
    };
    // Trim first: a key pasted with a trailing newline is a VALID key, and
    // "present but blank" is the documented absence rather than a defect.
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return MasterKeyState::Absent;
    }
    match decode_master_key_hex(trimmed) {
        Some(bytes) if bytes == [0u8; 32] => MasterKeyState::KnownZero(MasterKeyBytes(bytes), var),
        Some(bytes) => MasterKeyState::Valid(MasterKeyBytes(bytes)),
        None => MasterKeyState::Malformed(MasterKeyError::Malformed { var }),
    }
}

/// The resolved master-key state, read once per process.
static MASTER_KEY_STATE: OnceLock<MasterKeyState> = OnceLock::new();

/// Resolve (once) and borrow the process-wide master-key state.
fn master_key_state() -> &'static MasterKeyState {
    MASTER_KEY_STATE.get_or_init(|| {
        let preferred = std::env::var(MASTER_KEY_ENV).ok();
        let legacy = std::env::var(MASTER_KEY_ENV_LEGACY).ok();
        master_key_state_from(preferred.as_deref(), legacy.as_deref())
    })
}

/// Read the optional at-rest master key (64 hex chars = 32 bytes), tolerantly.
///
/// Prefers [`MASTER_KEY_ENV`] and falls back to [`MASTER_KEY_ENV_LEGACY`], so an
/// install configured before the rename keeps decrypting.
///
/// **This is the READ-side resolution and it is deliberately tolerant:** a
/// malformed value answers `None`, exactly as it did before the H1 fix, so rows
/// written under the legacy derivation still open. Nothing that WRITES may use
/// this: a write that took `None` at face value is the defect H1 records, where a
/// 63-character key silently sealed every column under a key derived from a
/// public constant. Writers call [`portable_key_checked`].
///
/// The decoded bytes live in a [`MasterKeyBytes`] inside the process-lifetime
/// [`MASTER_KEY_STATE`]; what is returned here is a transient stack copy.
fn master_key_from_env() -> Option<[u8; 32]> {
    master_key_from_state(master_key_state())
}

/// [`master_key_from_env`] with the resolution injected (read-side test seam).
///
/// Answers `None` for BOTH `Absent` and `Malformed`, which is the tolerance that
/// keeps pre-existing rows readable: the legacy derivation is still a candidate, so
/// only rows that really need the missing master key stay sealed.
fn master_key_from_state(state: &MasterKeyState) -> Option<[u8; 32]> {
    match state {
        MasterKeyState::Valid(key) | MasterKeyState::KnownZero(key, _) => Some(*key.as_array()),
        MasterKeyState::Absent | MasterKeyState::Malformed(_) => None,
    }
}

/// Report whether a usable at-rest master key is configured, REFUSING a malformed
/// one — the shape a boot path, a health probe or a migration check should call.
///
/// * `Ok(true)` — a well-formed 64-hex-character key is set: the master-key (HMAC)
///   derivation is the writer and a read candidate.
/// * `Ok(false)` — the variable is absent or empty: the legacy derivation is the
///   writer, which is the documented local-development default.
/// * `Err(MasterKeyError::Malformed { .. })` — present, non-empty, not 64 hex
///   characters. Sealing new values refuses in this state; nothing is ever written
///   under the legacy derivation while it holds, and the error names the variable
///   and the expected format without echoing the value.
/// * `Err(MasterKeyError::KnownZero { .. })` — the all-zero key. Sealing
///   refuses (publicly known material); reads still open rows sealed
///   under it so they can be migrated.
///
/// Reading is unaffected in the `Err` case: the `decrypt_*` readers still open
/// legacy rows, and rows sealed under the real master key stay sealed until the
/// variable is fixed — the same place the pre-fix behaviour left them, minus the
/// silent new writes under a public key.
///
/// # Errors
///
/// [`MasterKeyError::Malformed`] or [`MasterKeyError::KnownZero`].
pub fn master_key_from_env_checked() -> Result<bool, MasterKeyError> {
    master_key_checked_from(master_key_state())
}

/// [`master_key_from_env_checked`] with the resolution injected (test seam).
fn master_key_checked_from(state: &MasterKeyState) -> Result<bool, MasterKeyError> {
    match state {
        MasterKeyState::Valid(_) => Ok(true),
        MasterKeyState::Absent => Ok(false),
        MasterKeyState::Malformed(err) => Err(*err),
        MasterKeyState::KnownZero(_, var) => Err(MasterKeyError::KnownZero { var }),
    }
}

/// Derive the portable at-rest key a WRITE must use, refusing a malformed master
/// key.
///
/// Precedence is [`portable_key`]'s — install > master > legacy — with one
/// difference: when the variable is present and malformed this returns an error
/// instead of falling through to `legacy`. That fall-through is the H1 defect:
/// `legacy` is a compile-time function of the domain, so sealing under it hands
/// the column to anyone who can read this source, silently.
///
/// The malformed check comes BEFORE the install arm, deliberately. A typo in the
/// variable is a misconfiguration whether or not an install key would have masked
/// it, and masking it is how a typo survives a year in a deployment.
fn portable_key_checked(
    domain: &[u8],
    legacy: impl FnOnce(&[u8]) -> [u8; 32],
) -> Result<[u8; 32], CryptoError> {
    portable_key_checked_policy_from(
        domain,
        install_key_from_process().as_ref(),
        master_key_state(),
        confidential_at_rest_writes_required(),
        legacy,
    )
}

/// [`portable_key_checked`] with every key source injected (test seam).
///
/// Split out for the same reason [`portable_key_from`] is: the install key lives
/// in a process global that cannot be un-set, and the master-key state is cached
/// from an environment no test may mutate without racing its siblings.
#[cfg(test)]
fn portable_key_checked_from(
    domain: &[u8],
    install: Option<&[u8; 32]>,
    state: &MasterKeyState,
    legacy: impl FnOnce(&[u8]) -> [u8; 32],
) -> Result<[u8; 32], CryptoError> {
    portable_key_checked_policy_from(domain, install, state, false, legacy)
}

/// [`portable_key_checked_from`] plus the confidential-write policy: when
/// `require_confidential` holds and the only available derivation is the
/// legacy public constant, refuse instead of sealing.
fn portable_key_checked_policy_from(
    domain: &[u8],
    install: Option<&[u8; 32]>,
    state: &MasterKeyState,
    require_confidential: bool,
    legacy: impl FnOnce(&[u8]) -> [u8; 32],
) -> Result<[u8; 32], CryptoError> {
    match state {
        MasterKeyState::Malformed(err) => Err(CryptoError::MalformedMasterKey(*err)),
        MasterKeyState::KnownZero(_, var) => {
            Err(CryptoError::MalformedMasterKey(MasterKeyError::KnownZero {
                var,
            }))
        }
        MasterKeyState::Valid(master) => {
            // Install still wins the write (D1); the master key is never reached
            // through the legacy arm.
            Ok(hmac_key(install.unwrap_or(master.as_array()), domain))
        }
        MasterKeyState::Absent => match install {
            Some(secret) => Ok(hmac_key(secret, domain)),
            None if require_confidential => Err(CryptoError::LegacyDerivationRefused),
            None => Ok(legacy(domain)),
        },
    }
}

/// HMAC-SHA256(master, domain) — the master-key portable derivation.
fn hmac_key(master: &[u8; 32], domain: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(master)
        // INVARIANT: HMAC accepts keys of any length (RFC 2104), so deriving
        // from the 32-byte master key cannot fail.
        .expect("HMAC accepts any key length");
    mac.update(domain);
    mac.finalize().into_bytes().into()
}

/// Derive a portable at-rest key for `domain`.
///
/// Precedence is **install > master > legacy** (decision D1, answered
/// 2026-09-29):
///
/// 1. a per-install key installed into this process with [`set_install_key`] —
///    the real key once it exists, which is why it wins;
/// 2. otherwise the [`hmac_key`] derivation when a master key is set
///    (64 hex chars) — real at-rest confidentiality, at the cost of pinning the
///    deployment to that master key;
/// 3. otherwise the family's `legacy` derivation, so that values written before
///    either mechanism existed keep decrypting (legacy derivations are
///    deliberately kept byte-identical for backward compatibility).
///
/// With no install key installed this is exactly the pre-S2b-1 selection, so the
/// seam alone changes no ciphertext.
///
/// **This is the tolerant, READ-side selector, and it must not be used to seal.**
/// A master key that is present but malformed resolves to `None` here, which is
/// what keeps pre-existing legacy rows readable; a writer that accepted that
/// `None` would put new rows under the public constant. Every `encrypt_*` and
/// every rewrap calls [`portable_key_checked`] instead, which refuses.
#[cfg(test)]
fn portable_key(domain: &[u8], legacy: impl FnOnce(&[u8]) -> [u8; 32]) -> [u8; 32] {
    let install = install_key_from_process();
    let master = master_key_from_env();
    portable_key_from(domain, install.as_ref(), master.as_ref(), legacy)
}

/// [`portable_key`]'s precedence with every key source injected.
///
/// Split out for the same reason [`master_key_raw_from`] and
/// [`decrypt_smtp_at_rest_under`] are: the install key lives in a process
/// global that cannot be un-set, so a test that installed one to observe the
/// precedence would race every other case in this binary. Injecting the
/// candidate sources makes the ordering observable without touching the global.
#[cfg(test)]
fn portable_key_from(
    domain: &[u8],
    install: Option<&[u8; 32]>,
    master: Option<&[u8; 32]>,
    legacy: impl FnOnce(&[u8]) -> [u8; 32],
) -> [u8; 32] {
    if let Some(secret) = install {
        return hmac_key(secret, domain);
    }
    match master {
        Some(m) => hmac_key(m, domain),
        None => legacy(domain),
    }
}

/// Whether [`portable_key`] is currently selecting the master-key HMAC
/// derivation, as a plain bool.
///
/// Returns `true` when a master key is set to a usable 32-byte value -
/// i.e. when the five portable credential families derive through [`hmac_key`]
/// instead of their byte-identical `legacy` fallback - and `false` when they
/// derive `legacy`. It reports **which derivation this process selected** and
/// nothing else: not whether the setting is correct, not whether the deployment is
/// secure, and never the key material.
///
/// Reads the same resolved state the derivation itself reads, so the
/// answer cannot drift from the code path it describes: a set-but-malformed
/// value reports `false` here because no master derivation is usable, and
/// so does the all-zero key — reads keep it as a candidate so sealed rows
/// stay migratable, but no writer may seal under publicly known material,
/// so it is not an active derivation.
///
/// `false` therefore covers unset and set-but-unusable alike, and this
/// report deliberately does not distinguish them. A caller that must tell
/// them apart (a boot path, a health probe) calls
/// [`master_key_from_env_checked`], which returns an error for the malformed case
/// instead of folding it into "not active".
///
/// # Why publishing presence is safe
///
/// The operator already controls whether the variable exists, so learning that it does
/// discloses nothing they do not know; omitting it is what leaves them unable to explain
/// why five credential families stopped decrypting.
pub fn master_key_derivation_active() -> bool {
    matches!(master_key_state(), MasterKeyState::Valid(_))
}

/// [`portable_key`] with an injected master and NO install key (test seam).
///
/// The install-key arm is deliberately not reachable from here: this helper is
/// the pre-S2b-1 seam and every existing case that calls it is asserting the
/// master-vs-legacy selection. Use [`portable_key_from`] directly to observe the
/// install arm.
#[cfg(test)]
fn portable_key_with(
    domain: &[u8],
    master: &Option<[u8; 32]>,
    legacy: impl FnOnce(&[u8]) -> [u8; 32],
) -> [u8; 32] {
    portable_key_from(domain, None, master.as_ref(), legacy)
}

/// Every key a `domain` row may have been written under, in try order: the
/// per-install key when this process has one, the **previous** per-install key when
/// a rotation is in flight (S2c), then the family's `legacy` derivation, then the
/// master-key HMAC derivation when a master key decodes to 32 bytes.
///
/// This is [`portable_key`] widened for READING only. Writes still call
/// [`portable_key`] (envelope v2 since G5.1, same derivation selection); a reader that
/// finds a newly installed key can still open rows the legacy and master
/// branches wrote before it existed.
///
/// The install branch lands in the SAME slice as the [`portable_key`] arm
/// (hazard H1): a writer that used a derivation no reader tries would brick the
/// install immediately, on its own rows.
fn candidate_keys(domain: &[u8], legacy: impl Fn(&[u8]) -> [u8; 32]) -> Vec<[u8; 32]> {
    let install = install_key_from_process();
    let previous = previous_install_key_from_process();
    let master = master_key_from_env();
    candidate_keys_from(
        domain,
        install.as_ref(),
        previous.as_ref(),
        master.as_ref(),
        legacy,
    )
}

/// [`candidate_keys`] with every key source injected. See that function for the
/// try order and why it is a read-only concern.
fn candidate_keys_from(
    domain: &[u8],
    install: Option<&[u8; 32]>,
    previous: Option<&[u8; 32]>,
    master: Option<&[u8; 32]>,
    legacy: impl Fn(&[u8]) -> [u8; 32],
) -> Vec<[u8; 32]> {
    let mut keys = Vec::with_capacity(4);
    // The install branch is tried FIRST: it is the newest derivation, so it is
    // the one a row written since the upgrade is most likely to be under. The
    // legacy-then-master tail keeps the order it had before this slice, so a
    // process with no install key produces a byte-identical list -- including
    // which error surfaces when every candidate fails. The plan that scoped this
    // slice wrote the order as "install -> master -> legacy"; the tail order is
    // preserved instead because AES-GCM's tag is the only oracle, so the order
    // decides nothing but the failure message, and preserving it is the strictly
    // smaller change.
    if let Some(secret) = install {
        keys.push(hmac_key(secret, domain));
    }
    // The previous key is tried SECOND, immediately after the current one: during
    // a rotation it is the other key a row can be under, and it is closer in time
    // than the legacy/master tail. It is absent outside a rotation, so this branch
    // adds nothing in the steady state and the list is unchanged there.
    if let Some(secret) = previous {
        keys.push(hmac_key(secret, domain));
    }
    keys.push(legacy(domain));
    if let Some(master) = master {
        keys.push(hmac_key(master, domain));
    }
    keys
}

/// Derive a portable at-rest key from a **per-install** secret rather than
/// from the environment or the public static constant.
///
/// # Status: the seam is live, the source is not (C1 slices S2a + S2b-1)
///
/// Nothing in production calls this directly yet — there is still no keychain
/// read, which is S2b-2. But as of S2b-1 the derivation is reachable through the
/// public path: [`set_install_key`] installs a secret into this process, and
/// [`portable_key`] and [`candidate_keys`] then select and try it. This function
/// stays the pure, stateless form of that derivation — what the tests drive, and
/// what S2c's re-encryption calls per row.
///
/// **S2b-2** resolves the secret from the OS keychain (entry
/// `oz-pos/at-rest-key.v1`) at boot and hands it to [`set_install_key`];
/// **S2c** (`oz rekey`) re-writes rows under a newly rotated secret.
///
/// # Why the derivation is separate from [`portable_key`]
///
/// [`portable_key`] is load-bearing for READING and its `legacy` arm must stay
/// byte-identical forever — existing rows decrypt through it. This function is a
/// third, additive derivation (public-constant legacy, `OZ_MASTER_KEY`,
/// per-install), and it is reached only through an *installed* key, so a process
/// that installs none derives exactly as it did before this seam existed.
///
/// # Threat model
///
/// This is the first derivation in the crate that is **not** a public
/// constant. Confidentiality therefore rests entirely on `install_secret`
/// being high-entropy and stored outside the repository — it is the
/// installer's job to guarantee that, and this function does not verify it.
/// The derivation is plain HMAC-SHA256 domain separation, matching
/// [`hmac_key`], so a row written under a per-install key is a different
/// ciphertext from one written under the master key even for the same domain.
///
/// # Wiring an install onto this derivation is NOT a one-line change
///
/// Switching a live deployment to a per-install key orphans every row written
/// under the previous derivation unless the reader is branch-tolerant for the
/// new candidate too — the same prerequisite (D1) that gated S2b, and which the
/// branch-tolerant reader satisfied before S2b-1 landed. The remaining ordering
/// rule is the other half: the candidate branch and the write arm ship together
/// (they did, in S2b-1), and a boot path must never install a key it cannot
/// re-read on the next boot (hazard H3 — see [`set_install_key`]).
#[must_use]
pub fn install_key(domain: &[u8], install_secret: &[u8; 32]) -> [u8; 32] {
    hmac_key(install_secret, domain)
}

/// Domain separation for audit-chain MACs. Distinct from every at-rest
/// encryption domain so an audit MAC key can never be confused with a
/// row-encryption key derived from the same install secret.
const AUDIT_CHAIN_DOMAIN: &[u8] = b"oz-pos.audit-chain.v1:";

/// HMAC-SHA256 (hex) over `payload` under a key derived from `secret`
/// for the audit chain. Pure form: tests drive this directly because the
/// process-global install key is set-once.
#[must_use]
pub fn audit_chain_mac_with_secret(secret: &[u8; 32], payload: &[u8]) -> String {
    let key = hmac_key(secret, AUDIT_CHAIN_DOMAIN);
    let mut mac =
        <Hmac<Sha256> as hmac::KeyInit>::new_from_slice(&key).expect("HMAC accepts any key length");
    mac.update(payload);
    hex::encode(mac.finalize().into_bytes())
}

/// Audit-chain MAC under the process install key, or `None` when no
/// install key is installed (non-durable keyring / pre-boot). Callers
/// must treat `None` as a documented degraded mode, never as verified.
#[must_use]
pub fn audit_chain_mac(payload: &[u8]) -> Option<String> {
    install_key_from_process().map(|secret| audit_chain_mac_with_secret(&secret, payload))
}

/// Whether `expected_hex` is a valid audit-chain MAC for `payload`
/// under the current or previous (rotating) install key. False when no
/// key is installed: an unverifiable MAC is not a verified one.
#[must_use]
pub fn audit_chain_mac_matches(payload: &[u8], expected_hex: &str) -> bool {
    let mut candidates = Vec::new();
    if let Some(secret) = install_key_from_process() {
        candidates.push(secret);
    }
    if let Some(secret) = previous_install_key_from_process() {
        candidates.push(secret);
    }
    candidates.iter().any(|secret| {
        let actual = audit_chain_mac_with_secret(secret, payload);
        actual.len() == expected_hex.len()
            && actual
                .bytes()
                .zip(expected_hex.bytes())
                .fold(0u8, |acc, (a, b)| acc | (a ^ b))
                == 0
    })
}

/// The process-wide per-install at-rest key, installed once at boot.
///
/// C1 slice S2b-1. A `OnceLock` rather than a parameter threaded through the
/// derivation: the six decrypt functions are called from `platform/core`, the
/// bridge and both shells at points far from any boot closure, so threading a
/// key would touch every caller and every test. A process global set once is the
/// smaller, safer change.
///
/// It is deliberately **optional**. A process that never installs a key behaves
/// exactly as it did before this seam existed — hazard H2, where a missing key
/// must degrade to today's derivation rather than become an error.
static INSTALL_KEY: OnceLock<[u8; 32]> = OnceLock::new();

/// Install the process-wide per-install key. Idempotent; the first call wins.
///
/// Returns `true` when this call installed the key, `false` when one was already
/// present — or when `secret` is the all-zero key, which is refused outright:
/// publicly known material would derive every at-rest family and the
/// audit-chain MAC from a key anyone can guess. A refused zero installs
/// nothing, so [`install_key_derivation_active`] stays `false` and a process
/// requiring confidential writes refuses to seal rather than downgrading.
/// The key is never logged, printed or returned.
///
/// **A `false` for a real key is not a failure.** It means another boot path already resolved
/// the same key, which is the expected outcome when more than one place installs
/// it. Boot code should treat both answers as success and must never treat a
/// missing keychain entry as an error (hazard H2).
///
/// # The caller must guarantee the key is durable (hazard H3)
///
/// This function cannot tell where the secret came from, so it cannot refuse a
/// key read from an in-memory keyring that starts empty on every boot. Installing
/// one of those orphans every row written under it. S2b-2's boot path is
/// responsible for detecting the in-memory fallback and **refusing to generate**
/// a key there — the decision recorded for D1 on 2026-09-29.
pub fn set_install_key(secret: [u8; 32]) -> bool {
    if secret == [0u8; 32] {
        return false;
    }
    INSTALL_KEY.set(secret).is_ok()
}

/// The per-install key installed into this process, if any.
fn install_key_from_process() -> Option<[u8; 32]> {
    INSTALL_KEY.get().copied()
}

/// Whether a per-install key derivation is active **in this process**, as a plain
/// bool.
///
/// Returns `true` exactly when [`set_install_key`] has installed a key, i.e. when
/// that key is the derivation [`portable_key`] selects and the first candidate
/// [`candidate_keys`] tries. It reports **which derivation this process selected**
/// and nothing else: not whether a keychain source exists, not whether a
/// deployment is correctly configured, and never any key material — the same
/// reasoning [`master_key_derivation_active`] records for itself.
///
/// It reads the same [`install_key_from_process`] the derivations read, so the
/// answer cannot drift from the code path it describes.
///
/// Before S2b-2 wires a keychain read at boot this returns `false` everywhere,
/// which is the pre-seam behaviour rather than an error.
#[must_use]
pub fn install_key_derivation_active() -> bool {
    install_key_from_process().is_some()
}

/// The **previous** per-install at-rest key, installed only while a rotation is in
/// flight (C1 slice S2c).
///
/// `oz rekey` parks the outgoing key here and promotes the new one into
/// [`INSTALL_KEY`], so a rotation interrupted at any instant leaves every row
/// readable: rows still under the old key decrypt through this slot, rows already
/// re-encrypted decrypt through the new one. That is the whole reason the rotation
/// order is "park the OLD key, promote the NEW one" rather than the reverse — see
/// `docs/plans/_done/done-plan-c1-install-key-s2b-s2c.md` §6 S2c.
///
/// **It is a READ-ONLY slot and is deliberately NOT consulted by [`portable_key`].**
/// A write must always use the current key; if the old key could win a write, a
/// rekey that died half way would leave the surviving rows split across two
/// writers, which is hazard H1 (candidate branch and write arm ship together) read
/// in the other direction. It is absent in the steady state, so a process that never
/// rotates builds a byte-identical candidate list.
static PREVIOUS_INSTALL_KEY: OnceLock<[u8; 32]> = OnceLock::new();

/// Install the previous per-install key for the duration of a rotation.
/// Idempotent; the first call wins, exactly as [`set_install_key`] does.
///
/// Returns `true` when this call installed it. A `false` means a previous key was
/// already present, which in a single-shot `oz rekey` process means the rotation was
/// already primed — not a failure. The all-zero key is refused as in
/// [`set_install_key`]: as a read candidate it would also let a forged
/// audit-chain MAC verify. The key is never logged, printed or returned.
pub fn set_previous_install_key(secret: [u8; 32]) -> bool {
    if secret == [0u8; 32] {
        return false;
    }
    PREVIOUS_INSTALL_KEY.set(secret).is_ok()
}

/// The previous per-install key installed into this process, if any.
fn previous_install_key_from_process() -> Option<[u8; 32]> {
    PREVIOUS_INSTALL_KEY.get().copied()
}

/// Whether a rotation is primed in this process — i.e. whether
/// [`set_previous_install_key`] has installed an outgoing key.
///
/// A read-only diagnostic mirroring [`install_key_derivation_active`]: it reports
/// which candidate list this process will build and never any key material.
#[must_use]
pub fn previous_install_key_derivation_active() -> bool {
    previous_install_key_from_process().is_some()
}

/// Internal: decrypt with the first candidate key that authenticates.
///
/// AES-GCM tag verification is the oracle for WHICH candidate wrote the
/// row; the v2 key-id only names it for survey (and must match the
/// opening key, so a relabelled row is refused). An unknown envelope
/// version or a malformed v2 value is refused before any candidate is
/// tried, so that error is never masked as a generic tag failure. The
/// error returned otherwise is the last candidate's.
fn decrypt_with_candidates(encrypted_b64: &str, keys: &[[u8; 32]]) -> Result<String, CryptoError> {
    match parse_envelope(encrypted_b64) {
        EnvelopeParse::UnknownVersion(version) => {
            return Err(unsupported_version_error(version));
        }
        EnvelopeParse::Malformed => return Err(malformed_envelope_error()),
        _ => {}
    }
    let mut last_err = CryptoError::Internal("no candidate decryption key".into());
    for key in keys {
        match decrypt(encrypted_b64, key) {
            Ok(plaintext) => return Ok(plaintext),
            Err(e) => last_err = e,
        }
    }
    Err(last_err)
}

// ── Domain-separation prefixes ───────────────────────────────────────

/// SMTP password domain-separation prefix.
const SMTP_DOMAIN: &[u8] = b"oz-pos.smtp-password.v1:";

/// The pre-M3c licence api-key domain-separation prefix.
///
/// Rows still opening through this domain are read-only now: its key material is
/// the installation machine id, which is reconstructible from the host, so the
/// seal was reproducible by anyone who could read the database. New licence rows
/// live under [`LICENSE_API_KEY_DOMAIN`]; this domain is kept alive as the legacy
/// read candidate in [`decrypt_license_api_key`] and (for the migration proof and
/// the legacy fixtures) as the writer target of [`encrypt_api_key`].
const API_KEY_DOMAIN: &[u8] = b"oz-pos.api-key.v1:";

/// Licence api-key domain-separation prefix (M3c).
///
/// The family's writers derive through [`portable_key_checked`] — install key,
/// then master key, then the portable legacy closure — the same precedence every
/// other portable family uses, so a malformed master key refuses the write
/// instead of silently landing on a key anyone can recompute. The family's legacy
/// closure is [`derive_key`] over the literal `"static"`, NOT the machine id: the
/// machine id was the defect, not the fallback.
const LICENSE_API_KEY_DOMAIN: &[u8] = b"oz-pos.license-api-key.v1:";

/// Sync API key domain-separation prefix.
const SYNC_API_KEY_DOMAIN: &[u8] = b"oz-pos.sync-api-key.v1:";

/// Sync terminal secret domain-separation prefix.
const SYNC_TERMINAL_SECRET_DOMAIN: &[u8] = b"oz-pos.sync-terminal-secret.v1:";

/// PG sync password domain-separation prefix.
const PG_SYNC_PASSWORD_DOMAIN: &[u8] = b"oz-pos.pg-sync-password.v1:";

/// Rate sync API key domain-separation prefix.
const RATE_API_KEY_DOMAIN: &[u8] = b"oz-pos.rate-api-key.v1:";

/// LAN server PSK domain-separation prefix.
const LAN_PSK_DOMAIN: &[u8] = b"oz-pos.lan-psk.v1:";

/// SMTP at-rest domain-separation prefix.
const SMTP_AT_REST_DOMAIN: &[u8] = b"oz-pos.smtp-at-rest.v1:";

/// User-profile at-rest domain-separation prefix.
const PROFILE_AT_REST_DOMAIN: &[u8] = b"oz-pos.user-profile-at-rest.v1:";

/// Local-API signing-secret at-rest domain-separation prefix.
///
/// C14(a): `local_api.secret` was the last credential stored as plaintext, so
/// it rode every `.db` / `.backup.db` snapshot in the clear. It is the HS256
/// signing key for the local REST API and doubles as the operator `X-Admin-Key`.
const LOCAL_API_SECRET_DOMAIN: &[u8] = b"oz-pos.local-api-secret.v1:";

/// Cloud-export credential at-rest domain-separation prefix.
///
/// COR-17/30: the BigQuery service-account key and the Snowflake password were
/// persisted as plaintext inside the `cloud_export_config` JSON blob -- base64 is
/// an encoding, not encryption -- so they rode every `.db` snapshot in the clear.
/// Like `SMTP_AT_REST_DOMAIN` this seals ONE field of a JSON row rather than a
/// whole settings value.
const CLOUD_EXPORT_AT_REST_DOMAIN: &[u8] = b"oz-pos.cloud-export-at-rest.v1:";

/// Payment gateway credentials at-rest domain-separation prefix.
const PAYMENT_GATEWAY_AT_REST_DOMAIN: &[u8] = b"kasirmu.payment-gateway-at-rest.v1:";

/// Webhook signing-secret at-rest domain-separation prefix (ADR-89 D4).
///
/// Seals `webhook_endpoints_local.secret_ciphertext` — the `whsec_` signing
/// secret shown exactly once at endpoint creation and stored only as
/// ciphertext. Like [`LOCAL_API_SECRET_DOMAIN`] the family's legacy closure
/// is `derive_key(domain, "static")`.
const WEBHOOK_SECRET_DOMAIN: &[u8] = b"oz-pos.webhook-secret.v1:";

/// LAN TLS private-key at-rest domain-separation prefix (ADR-88 D3).
///
/// Seals `settings.local_api.lan_tls_key` — the PEM private key of the
/// self-signed certificate the LAN listener serves, generated on first
/// enable and sealed from birth. Like [`WEBHOOK_SECRET_DOMAIN`] the
/// family's legacy closure is `derive_key(domain, "static")`, and like
/// the webhook family it has no legacy plaintext form.
const LAN_TLS_KEY_DOMAIN: &[u8] = b"oz-pos.lan-tls-key.v1:";

// ── Licence api key (M3c: install/master family, machine-id legacy) ──

/// Encrypt a licence api_key under the install/master at-rest key family (M3c).
///
/// This is the WRITER every licence lane must use from M3c on. It seals through
/// [`portable_key_checked`], whose precedence is install > master > legacy, so a
/// master key that is present but malformed REFUSES the write
/// ([`CryptoError::MalformedMasterKey`]) rather than silently falling back to a
/// derivation that is recomputable from this source or from the host.
///
/// The third arm is this family's portable legacy closure
/// (`derive_key(domain, "static")`), deliberately NOT the machine id: an install
/// with neither an install key nor a master key is the documented
/// local-development default, and it must not keep producing machine-bound
/// ciphertext.
///
/// # Errors
///
/// [`CryptoError::MalformedMasterKey`] when the master key is present and
/// unusable; [`CryptoError::LegacyDerivationRefused`] when this process requires
/// confidential writes and has neither a per-install key nor a master key; and
/// [`CryptoError::Internal`] when the AEAD itself fails.
pub fn encrypt_license_api_key(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(LICENSE_API_KEY_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a licence api_key sealed by EITHER the M3c family or the retired
/// machine-id derivation.
///
/// Candidates, in try order, are [`candidate_keys`] for the M3c family (install,
/// the previous install key during a rotation, this family's portable legacy
/// closure, master) plus the pre-M3c machine-id derivation, appended LAST and
/// read-only — no writer produces it any more. That tail is the backward
/// compatibility promise: a row sealed before M3c keeps opening on the
/// installation that wrote it, so upgrading never strands a licence.
///
/// Fails closed. A ciphertext-shaped value that no candidate opens is an error,
/// never the ciphertext and never a plaintext fallback; whether a value that is
/// NOT ciphertext-shaped is pre-sealing plaintext is the CALLER's decision,
/// because only the caller knows which family the row belongs to.
///
/// # Errors
///
/// The last candidate's [`CryptoError`] when no key opens the value. Envelope
/// version refusals surface before any candidate is tried — see
/// [`decrypt_with_candidates`].
pub fn decrypt_license_api_key(
    encrypted_b64: &str,
    machine_id: &str,
) -> Result<String, CryptoError> {
    let mut keys = candidate_keys(LICENSE_API_KEY_DOMAIN, |d| derive_key(d, "static"));
    keys.push(derive_key(API_KEY_DOMAIN, machine_id));
    decrypt_with_candidates(encrypted_b64, &keys)
}

/// Whether a stored licence api_key is already sealed under the CURRENT writer's
/// key, i.e. a read has nothing to re-seal.
///
/// [`decrypt_license_api_key`] answers a broader question — "can this row be
/// opened at all" — and a row written under the retired machine-id derivation
/// answers yes while being stale. This asks the writer's question instead: does
/// the one key [`encrypt_license_api_key`] would use today open the value? The
/// licence reader uses it to re-seal exactly the stale rows and leave current
/// ones untouched, which is what keeps the upgrade from rewriting rows on every
/// read.
///
/// A value without the crate's ciphertext shape (a pre-sealing plaintext) answers
/// `false`: it needs sealing too.
///
/// This asks the CHECKED writer ([`portable_key_checked`]), never the
/// tolerant read-side selector: when the writer would refuse — a malformed
/// or all-zero master key, or confidential writes required with only the
/// legacy derivation available — there is no current key, so every row
/// answers `false` and the re-seal attempt that follows is refused by the
/// checked writer, logged by the caller and never raised as a read error.
/// Answering through the read selector instead would call a legacy row
/// (malformed master) or a row sealed under the all-zero key "current"
/// and a sweep would report a clean no-op over publicly known material.
#[must_use]
pub fn is_current_license_api_key_seal(value: &str) -> bool {
    is_current_license_api_key_seal_from(
        value,
        install_key_from_process().as_ref(),
        master_key_state(),
        confidential_at_rest_writes_required(),
    )
}

/// [`is_current_license_api_key_seal`] with every key source injected
/// (test seam, for the same process-global reason as
/// [`portable_key_checked_from`]).
fn is_current_license_api_key_seal_from(
    value: &str,
    install: Option<&[u8; 32]>,
    state: &MasterKeyState,
    require_confidential: bool,
) -> bool {
    has_ciphertext_shape(value)
        && portable_key_checked_policy_from(
            LICENSE_API_KEY_DOMAIN,
            install,
            state,
            require_confidential,
            |d| derive_key(d, "static"),
        )
        .is_ok_and(|key| decrypt(value, &key).is_ok())
}

/// Re-wrap one stored licence api_key under the CURRENT install/master key, for a
/// rotation sweep (M3c follow-up to the family sketch that recorded this one as
/// out of scope).
///
/// [`AtRestFamily::LicenseApiKey`] cannot be driven through [`rewrap`]: its
/// pre-M3c rows are sealed under the machine-id derivation, and the family's
/// [`LegacyKeyFn`] has no way to carry the machine id. This is the licence-specific
/// read a sweep uses instead, and it asks the SAME candidate chain a licence read
/// asks ([`decrypt_license_api_key`]), so a row that is readable at all is
/// migratable: the M3c family (install, previous install, portable legacy, master)
/// and then the retired machine-id derivation.
///
/// Outcomes:
///
/// - `Ok(None)` — already sealed under the current writer's key
///   ([`is_current_license_api_key_seal`]), so there is nothing to write and an
///   interrupted sweep can resume without rewriting it;
/// - `Ok(Some(new_value))` — readable (any candidate, or a legacy plaintext, which
///   the licence reader itself passes through) and now a fresh envelope under the
///   current key;
/// - `Err(_)` — ciphertext-shaped and NO candidate opens it. Deliberately an error
///   rather than `Ok(None)`: the licence credential is all-or-nothing for a
///   rotation, because a row this sweep cannot move becomes undecryptable the
///   moment the outgoing key is retired, and that breaks renewals and support on a
///   live install. The caller must abort the rotation (nothing committed, no key
///   retired) rather than report a clean sweep.
///
/// # Errors
///
/// The last candidate's [`CryptoError`] when no key opens a ciphertext-shaped
/// value, or an encrypt-side refusal from [`encrypt_license_api_key`] — a
/// malformed master key refuses the write instead of falling back to a
/// derivation anyone can recompute.
pub fn rewrap_license_api_key(
    value: &str,
    machine_id: Option<&str>,
) -> Result<Option<String>, CryptoError> {
    // Resolve the WRITE key before any no-op shortcut, exactly as
    // `rewrap_resumable` does: a sweep whose writer would refuse (malformed
    // or all-zero master, confidential writes with only legacy available)
    // must say so at once instead of reporting a clean sweep over rows it
    // cannot seal — including an already-current-looking or empty row.
    portable_key_checked(LICENSE_API_KEY_DOMAIN, |d| derive_key(d, "static"))?;
    if value.trim().is_empty() {
        return Ok(None);
    }
    if is_current_license_api_key_seal(value) {
        return Ok(None);
    }
    match decrypt_license_api_key(value, machine_id.unwrap_or_default()) {
        Ok(plaintext) => Ok(Some(encrypt_license_api_key(&plaintext)?)),
        // A value in no envelope this crate writes is the pre-sealing plaintext the
        // licence reader passes through (`unseal_api_key`), not corruption: sealing
        // it is a migration, and leaving it would keep a cleartext credential at
        // rest through the rotation.
        Err(_) if !has_ciphertext_shape(value) => Ok(Some(encrypt_license_api_key(value)?)),
        Err(e) => Err(e),
    }
}

// ── Machine-bound legacy (pre-M3c licence writer / SMTP password) ────

/// Encrypt a licence API key with the pre-M3c machine-bound key.
///
/// Retained ONLY to reproduce the retired form: the M3c migration proof, the
/// legacy-row fixtures in `kasirmu-bridge` and `kasirmu-cli`, and the v1 envelope
/// fixture. No production path may seal a new licence key this way — the write
/// path is [`encrypt_license_api_key`]. Rows it produces stay readable through
/// [`decrypt_license_api_key`], which tries this derivation as its last candidate.
pub fn encrypt_api_key(plaintext: &str, machine_id: &str) -> Result<String, CryptoError> {
    let key = derive_key(API_KEY_DOMAIN, machine_id);
    encrypt(plaintext, &key)
}

/// Decrypt a licence API key sealed by either family.
///
/// Delegates to [`decrypt_license_api_key`] so the bridge, the sync daemon and
/// every pre-M3c reader open a post-M3c row without knowing the family changed.
/// The machine id selects the legacy candidate only; it is no longer the writer's
/// key.
pub fn decrypt_api_key(encrypted_b64: &str, machine_id: &str) -> Result<String, CryptoError> {
    decrypt_license_api_key(encrypted_b64, machine_id)
}

/// Encrypt an SMTP password with a machine-bound key.
pub fn encrypt_smtp_password(plaintext: &str, machine_id: &str) -> Result<String, CryptoError> {
    let key = derive_key(SMTP_DOMAIN, machine_id);
    encrypt(plaintext, &key)
}

/// Decrypt an SMTP password previously encrypted with [`encrypt_smtp_password`].
///
/// Legacy passthrough is format-gated (see [`decrypt_smtp_at_rest`]):
/// values that are not valid ciphertext-formatted base64 pass through
/// unchanged; well-formed values that fail authentication are tampering
/// and surface as an error.
pub fn decrypt_smtp_password(encrypted_b64: &str, machine_id: &str) -> Result<String, CryptoError> {
    let key = derive_key(SMTP_DOMAIN, machine_id);
    match decrypt(encrypted_b64, &key) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if !looks_like_ciphertext(encrypted_b64) => Ok(encrypted_b64.to_string()),
        Err(e) => Err(e),
    }
}

// ── Static-key (portable across machines) ────────────────────────────

/// Encrypt an SMTP password for at-rest storage using a portable key.
///
/// Unlike [`encrypt_smtp_password`], this does NOT bind to the machine
/// fingerprint — the database can be copied between machines without
/// losing access to the SMTP password.
///
/// # Fails closed (audit F-029)
///
/// Returns the error on encryption failure instead of the plaintext —
/// the old `unwrap_or_else(|_| password.to_string())` fallback would
/// have stored an UNENCRYPTED password that every reader treats as
/// ciphertext.
pub fn encrypt_smtp_at_rest(password: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(SMTP_AT_REST_DOMAIN, derive_static_key)?;
    encrypt(password, &key)
}

/// Decrypt an SMTP password stored with [`encrypt_smtp_at_rest`].
///
/// Legacy passthrough is now format-gated (audit F-029): values that
/// are not valid base64 or shorter than our nonce+tag minimum are
/// treated as legacy plaintext and returned unchanged; values in our
/// ciphertext format that FAIL decryption are tampering, not legacy,
/// and return an error instead of silently handing back ciphertext.
pub fn decrypt_smtp_at_rest(encrypted: &str) -> Result<String, CryptoError> {
    decrypt_smtp_at_rest_under(
        encrypted,
        &candidate_keys(SMTP_AT_REST_DOMAIN, derive_static_key),
    )
}

/// [`decrypt_smtp_at_rest`] with its candidate key list injected.
///
/// Split out so a test can drive the PRODUCTION read with an explicit key list.
/// The alternative -- setting `OZ_MASTER_KEY` and calling the public function --
/// would race every other case in the binary that reads the same variable, which
/// is the reason the sibling `decrypt_with_candidates` case takes this shape too.
///
/// The legacy arm is preserved exactly: a value that is not in our ciphertext
/// format is returned unchanged, while one that IS and fails every candidate is
/// tampering and errors. On the candidate path "fails" now means "fails under
/// every key", which is what makes the master branch able to open a row the
/// legacy branch wrote -- and vice versa.
fn decrypt_smtp_at_rest_under(encrypted: &str, keys: &[[u8; 32]]) -> Result<String, CryptoError> {
    match decrypt_with_candidates(encrypted, keys) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if !looks_like_ciphertext(encrypted) => Ok(encrypted.to_string()),
        Err(e) => Err(e),
    }
}

/// Encrypt a sync API key for at-rest storage (static key, portable).
pub fn encrypt_sync_api_key(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(SYNC_API_KEY_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a sync API key previously encrypted with [`encrypt_sync_api_key`].
pub fn decrypt_sync_api_key(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(SYNC_API_KEY_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a sync terminal secret for at-rest storage (static key, portable).
pub fn encrypt_sync_terminal_secret(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(SYNC_TERMINAL_SECRET_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a sync terminal secret previously encrypted with [`encrypt_sync_terminal_secret`].
pub fn decrypt_sync_terminal_secret(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(SYNC_TERMINAL_SECRET_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a PG sync password for at-rest storage (static key, portable).
pub fn encrypt_pg_sync_password(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(PG_SYNC_PASSWORD_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a PG sync password previously encrypted with [`encrypt_pg_sync_password`].
pub fn decrypt_pg_sync_password(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(PG_SYNC_PASSWORD_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a rate sync API key for at-rest storage (static key, portable).
pub fn encrypt_rate_api_key(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(RATE_API_KEY_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a rate sync API key previously encrypted with [`encrypt_rate_api_key`].
pub fn decrypt_rate_api_key(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(RATE_API_KEY_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a LAN server PSK for at-rest storage (static key, portable).
pub fn encrypt_lan_psk(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(LAN_PSK_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a LAN server PSK previously encrypted with [`encrypt_lan_psk`].
pub fn decrypt_lan_psk(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(LAN_PSK_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt the local API's per-install signing secret for at-rest storage
/// (static key, portable).
///
/// C14(a). Until this family existed the secret was written by a bare
/// `Settings::set`, so it was cleartext in `settings.value` and in every
/// unfiltered `.db` / `.backup.db` snapshot. It is the HS256 signing key for
/// every token the local REST API mints, and the same value is the operator
/// `X-Admin-Key`, so one leak is two authorities.
pub fn encrypt_local_api_secret(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(LOCAL_API_SECRET_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a local-API secret previously encrypted with
/// [`encrypt_local_api_secret`].
///
/// This is the branch-tolerant read (install key, then legacy, then master) and
/// nothing more. **It deliberately does NOT pass legacy plaintext through**, and
/// the reason is specific to this family: the crate's only shape test,
/// [`looks_like_ciphertext`], is TRUE for the value this family has always
/// stored. A legacy secret is 64 lowercase hex characters — valid base64, and
/// decoding to 48 bytes, well past the 12 + 16 bar — so a passthrough gated on
/// that predicate would never fire and every pre-upgrade row would surface as a
/// decrypt ERROR. The family-specific legacy discriminator therefore lives with
/// the caller, which can state it positively:
/// `platform_core::settings::Settings::get_local_api_secret`.
pub fn decrypt_local_api_secret(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(LOCAL_API_SECRET_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a webhook endpoint signing secret for at-rest storage
/// (static key, portable; ADR-89 D4).
///
/// Modelled on [`encrypt_local_api_secret`]: the write goes through
/// [`portable_key_checked`], so a malformed master key refuses it and a
/// process requiring confidential writes refuses the legacy public-constant
/// derivation — endpoint creation fails rather than sealing the secret
/// under a key anyone with this source can recompute.
pub fn encrypt_webhook_secret(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(WEBHOOK_SECRET_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a webhook signing secret previously encrypted with
/// [`encrypt_webhook_secret`].
///
/// Fails closed with **no legacy plaintext passthrough**: this family has
/// no plaintext era — secrets are sealed from birth (ADR-89 D4) — and the
/// plaintext shape, `whsec_` plus 64 hex characters, fails
/// [`looks_like_ciphertext`] (at 70 characters no hex final character
/// satisfies canonical base64url-no-pad trailing bits), so a shape-gated
/// passthrough would hand a stored plaintext straight back. A stored
/// plaintext is corruption or a transplant, and it errors.
pub fn decrypt_webhook_secret(ciphertext: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        ciphertext,
        &candidate_keys(WEBHOOK_SECRET_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt the LAN listener's TLS private key (PEM) for at-rest storage
/// in `settings.local_api.lan_tls_key` (static key, portable; ADR-88 D3).
///
/// Modelled on [`encrypt_webhook_secret`]: the write goes through
/// [`portable_key_checked`], so a malformed master key refuses it and a
/// process requiring confidential writes refuses the legacy
/// public-constant derivation — certificate generation fails rather
/// than sealing the server identity under a key anyone with this
/// source can recompute.
pub fn encrypt_lan_tls_key(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(LAN_TLS_KEY_DOMAIN, |d| derive_key(d, "static"))?;
    encrypt(plaintext, &key)
}

/// Decrypt a LAN TLS private key previously encrypted with
/// [`encrypt_lan_tls_key`].
///
/// Fails closed with **no legacy plaintext passthrough**: this family
/// has no plaintext era — the key is sealed from birth (ADR-88 D3) —
/// so a stored plaintext PEM is corruption or a transplant from
/// another install, and it errors rather than being served as this
/// install's server identity.
pub fn decrypt_lan_tls_key(ciphertext: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        ciphertext,
        &candidate_keys(LAN_TLS_KEY_DOMAIN, |d| derive_key(d, "static")),
    )
}

/// Encrypt a user-profile sensitive field for at-rest storage (static key).
pub fn encrypt_profile_field(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(PROFILE_AT_REST_DOMAIN, derive_static_key)?;
    encrypt(plaintext, &key)
}

/// Decrypt a user-profile sensitive field previously encrypted with
/// [`encrypt_profile_field`].
///
/// Fails closed: corrupted, truncated, or cross-domain ciphertext returns
/// an error — never plaintext.
pub fn decrypt_profile_field(encrypted_b64: &str) -> Result<String, CryptoError> {
    decrypt_with_candidates(
        encrypted_b64,
        &candidate_keys(PROFILE_AT_REST_DOMAIN, derive_static_key),
    )
}

/// Encrypt a cloud-export credential field (a BigQuery service-account key or a
/// Snowflake password) for at-rest storage inside the `cloud_export_config` JSON
/// blob. Static, portable key, mirroring [`encrypt_smtp_at_rest`].
///
/// Returns the error on encryption failure instead of the plaintext: a fallback
/// that stored the cleartext would be read back by [`decrypt_cloud_export_secret`]
/// as legacy plaintext and silently accepted, which is the exact hole COR-17/30
/// records.
pub fn encrypt_cloud_export_secret(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(CLOUD_EXPORT_AT_REST_DOMAIN, derive_static_key)?;
    encrypt(plaintext, &key)
}

/// Decrypt a cloud-export credential field stored with
/// [`encrypt_cloud_export_secret`].
///
/// Legacy passthrough is format-gated exactly as in [`decrypt_smtp_at_rest`]: a
/// value that is not in our ciphertext format is a pre-sealing plaintext and is
/// returned unchanged; one that IS and fails every candidate key is tampering and
/// errors rather than handing back ciphertext.
pub fn decrypt_cloud_export_secret(encrypted: &str) -> Result<String, CryptoError> {
    match decrypt_with_candidates(
        encrypted,
        &candidate_keys(CLOUD_EXPORT_AT_REST_DOMAIN, derive_static_key),
    ) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if !looks_like_ciphertext(encrypted) => Ok(encrypted.to_string()),
        Err(e) => Err(e),
    }
}

/// Encrypt payment gateway configuration for at-rest storage (static key, portable).
pub fn encrypt_payment_gateway_config(plaintext: &str) -> Result<String, CryptoError> {
    let key = portable_key_checked(PAYMENT_GATEWAY_AT_REST_DOMAIN, derive_static_key)?;
    encrypt(plaintext, &key)
}

/// Decrypt payment gateway configuration previously encrypted with [`encrypt_payment_gateway_config`].
///
/// Legacy passthrough is format-gated: values that are not valid base64 or shorter than our
/// nonce+tag minimum are treated as legacy plaintext and returned unchanged; values in our
/// ciphertext format that fail decryption return an error.
pub fn decrypt_payment_gateway_config(encrypted: &str) -> Result<String, CryptoError> {
    match decrypt_with_candidates(
        encrypted,
        &candidate_keys(PAYMENT_GATEWAY_AT_REST_DOMAIN, derive_static_key),
    ) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if !looks_like_ciphertext(encrypted) => Ok(encrypted.to_string()),
        Err(e) => Err(e),
    }
}

// ── Rotation: re-encrypting a row under the current key (C1 slice S2c) ──

/// One install-key-derived at-rest family, for a rotation sweep.
///
/// The variants exist because a rotation must ask a family two questions that no
/// single `encrypt_*`/`decrypt_*` pair answers: *what does this row decrypt to,
/// whatever key wrote it*, and *does it now decrypt under the current key ALONE*.
/// Both need the family's domain and its legacy closure, and both are private to
/// this crate — which is why a sweep is driven from here rather than from the
/// caller.
///
/// The licence api-key family IS included (`LicenseApiKey`), because since M3c
/// its WRITES derive through the install/master key ([`encrypt_license_api_key`])
/// and a rotation therefore DOES change the key its rows sit under. It is the one
/// variant whose legacy read arm is NOT expressible through [`LegacyKeyFn`]: a
/// pre-M3c row is sealed under the machine-id derivation, which needs the machine
/// id the sweep holds outside this crate. Driving it through [`rewrap`] would
/// therefore misreport every legacy row as unreadable, so a rotation must call
/// [`rewrap_license_api_key`] for this family instead — it asks the full licence
/// candidate chain (machine id included) and REFUSES a row it cannot move.
///
/// It also does not include the still machine-bound writer
/// ([`encrypt_smtp_password`], no caller left in the tree): its key material is
/// the installation fingerprint, so its ciphertext does not change meaning when
/// the install key rotates and a rotation must not touch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AtRestFamily {
    /// `settings.sync_api_key`.
    SyncApiKey,
    /// `settings.sync_terminal_secret`.
    SyncTerminalSecret,
    /// `settings.pg_sync.password`.
    PgSyncPassword,
    /// `settings.rate_sync.api_key`.
    RateApiKey,
    /// `settings.lan_server.psk`.
    LanPsk,
    /// `settings.local_api.secret`.
    LocalApiSecret,
    /// The `password` FIELD inside `settings.smtp_config`'s JSON blob.
    SmtpAtRest,
    /// The `users.national_id` and `users.monthly_take_home_minor` columns.
    ProfileAtRest,
    /// A credential FIELD inside `settings.cloud_export_config`'s JSON blob:
    /// the BigQuery `service_account_key_b64` or the Snowflake `password`.
    CloudExportAtRest,
    /// Gateway credentials in `payment_gateways.config_json`.
    PaymentGatewayAtRest,
    /// `settings.license.api_key`, sealed by the install/master key family (M3c).
    ///
    /// The only family whose PRE-M3c rows are machine-bound rather than plaintext,
    /// so it is rewrapped by [`rewrap_license_api_key`] during a rotation and not
    /// through the generic [`rewrap`]. Its own writer is
    /// [`encrypt_license_api_key`]; the machine-id derivation survives only as a
    /// read candidate (`API_KEY_DOMAIN`).
    LicenseApiKey,
    /// `webhook_endpoints_local.secret_ciphertext` (ADR-89 D4): the sealed
    /// `whsec_` signing secret of one outbound-webhook endpoint. The
    /// registry is authoritative in the global DB and the table exists in
    /// every database file, so a rotation sweep walks it wherever it is
    /// present and skips a store that does not have it yet.
    WebhookSecret,
    /// `settings.local_api.lan_tls_key` (ADR-88 D3): the sealed PEM
    /// private key of the LAN listener's self-signed certificate. A
    /// plain whole-row settings family like `LocalApiSecret`, sealed
    /// from birth; the matching certificate row
    /// (`local_api.lan_tls_cert`) is public pairing material and is
    /// deliberately NOT a family — a rotation never rewraps it.
    LanTlsKey,
}

/// The signature every install-key derivation closure in this crate shares: a
/// domain-separation prefix in, a 32-byte at-rest key out.
///
/// Named rather than spelled inline so that [`AtRestFamily::derivation`] can hand
/// back a *pair* — `(&'static [u8], fn(&[u8]) -> [u8; 32])` — without the bare fn
/// pointer tripping `clippy::type_complexity`.
type LegacyKeyFn = fn(&[u8]) -> [u8; 32];

impl AtRestFamily {
    /// The family's domain-separation prefix and its byte-identical legacy closure.
    ///
    /// The two closures are **not** interchangeable (hazard H5): `SmtpAtRest`,
    /// `ProfileAtRest`, `CloudExportAtRest` and `PaymentGatewayAtRest` derive
    /// through [`derive_static_key`], the other nine through
    /// `derive_key(d, "static")`. Unifying them would change what existing
    /// ciphertext means.
    fn derivation(self) -> (&'static [u8], LegacyKeyFn) {
        match self {
            Self::SyncApiKey => (SYNC_API_KEY_DOMAIN, |d| derive_key(d, "static")),
            Self::SyncTerminalSecret => (SYNC_TERMINAL_SECRET_DOMAIN, |d| derive_key(d, "static")),
            Self::PgSyncPassword => (PG_SYNC_PASSWORD_DOMAIN, |d| derive_key(d, "static")),
            Self::RateApiKey => (RATE_API_KEY_DOMAIN, |d| derive_key(d, "static")),
            Self::LanPsk => (LAN_PSK_DOMAIN, |d| derive_key(d, "static")),
            Self::LocalApiSecret => (LOCAL_API_SECRET_DOMAIN, |d| derive_key(d, "static")),
            Self::SmtpAtRest => (SMTP_AT_REST_DOMAIN, derive_static_key),
            Self::ProfileAtRest => (PROFILE_AT_REST_DOMAIN, derive_static_key),
            Self::CloudExportAtRest => (CLOUD_EXPORT_AT_REST_DOMAIN, derive_static_key),
            Self::PaymentGatewayAtRest => (PAYMENT_GATEWAY_AT_REST_DOMAIN, derive_static_key),
            Self::LicenseApiKey => (LICENSE_API_KEY_DOMAIN, |d| derive_key(d, "static")),
            Self::WebhookSecret => (WEBHOOK_SECRET_DOMAIN, |d| derive_key(d, "static")),
            Self::LanTlsKey => (LAN_TLS_KEY_DOMAIN, |d| derive_key(d, "static")),
        }
    }

    /// Whether a value that is NOT this crate's ciphertext is a legacy plaintext
    /// this family should re-encrypt during a rotation.
    ///
    /// Every family but LocalApiSecret, WebhookSecret and LanTlsKey answers
    /// "anything not in our ciphertext format", which is the same gate their
    /// own readers use.
    /// [`Self::LocalApiSecret`] cannot use that gate and takes a **positive** test
    /// instead: its legacy plaintext is exactly 64 lowercase hex characters, which
    /// IS valid base64 of 48 bytes and so passes [`looks_like_ciphertext`]. See
    /// [`is_legacy_local_api_secret`].
    ///
    /// [`Self::WebhookSecret`] answers **false, explicitly** (ADR-89): the family
    /// has no legacy plaintext form — secrets are sealed from birth — and its
    /// plaintext shape (`whsec_` plus 64 hex) fails the shape test, so the shared
    /// gate would misclassify a stored plaintext as a legacy row and seal over
    /// it. A plaintext row is unreadable to a sweep, never converted into
    /// confident ciphertext. [`Self::LanTlsKey`] answers **false, explicitly**
    /// for the same reason (ADR-88 D3): the private key is sealed from birth,
    /// and a stored plaintext PEM — which also fails the shape test — is
    /// corruption or a transplant, never a legacy row to seal over.
    fn accepts_legacy_plaintext(self, value: &str) -> bool {
        // A blank value is a CLEARED credential, never a legacy plaintext
        // one, in every family: the licence twin
        // ([`rewrap_license_api_key`]) no-ops on empty, the rekey sweep
        // filters empty rows out before rewrapping, and the settings
        // getters read a blank credential as absent. Sealing "" (or
        // whitespace only) would resurrect a cleared row as a non-empty
        // envelope — flipping any raw-value "is it configured" probe and
        // tallying a conversion where nothing was stored. Judging
        // blankness never trims: a padded real value still migrates
        // byte-for-byte through the arms below.
        if value.trim().is_empty() {
            return false;
        }
        match self {
            Self::LocalApiSecret => is_legacy_local_api_secret(value),
            Self::WebhookSecret | Self::LanTlsKey => false,
            _ => !looks_like_ciphertext(value),
        }
    }
}

/// The pre-encryption shape of `local_api.secret`: exactly 64 lowercase hex
/// characters — 32 CSPRNG bytes, hex-encoded, which is what every shipped build's
/// secret generator produced.
///
/// Stated as a whitelist rather than inferred from [`looks_like_ciphertext`],
/// because that predicate returns **true** for this value: 64 hex chars are valid
/// base64 and decode to 48 bytes. Exposed so that every instrument which classifies
/// a stored form gives the same answer; `platform/core/src/settings/typed.rs` and
/// `crates/kasirmu-cli/src/commands/credential_deltas.rs` hold private copies of
/// this predicate and should delegate here.
#[must_use]
pub fn is_legacy_local_api_secret(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The key-id the CURRENT writer for `family` stamps on new v2 rows.
///
/// Lets a sweep survey which rows already sit under the current key
/// without decrypting anything: compare each row's [`survey_envelope`]
/// key-id against this. It identifies a derivation, never key material.
///
/// Empty when the writer would refuse (malformed or all-zero master key,
/// or confidential writes required with only the legacy derivation
/// available): a refusing writer stamps nothing, and no envelope carries
/// an empty key-id, so every survey comparison fails closed instead of
/// naming the legacy or all-zero derivation as current.
#[must_use]
pub fn current_key_id(family: AtRestFamily) -> String {
    current_key_id_from(
        family,
        install_key_from_process().as_ref(),
        master_key_state(),
        confidential_at_rest_writes_required(),
    )
}

/// [`current_key_id`] with every key source injected (test seam).
fn current_key_id_from(
    family: AtRestFamily,
    install: Option<&[u8; 32]>,
    state: &MasterKeyState,
    require_confidential: bool,
) -> String {
    let (domain, legacy) = family.derivation();
    portable_key_checked_policy_from(domain, install, state, require_confidential, legacy)
        .map(|key| key_id_for(&key))
        .unwrap_or_default()
}

/// Whether `value` is already a v2 envelope under `family`'s current key.
///
/// The resumable-sweep skip test: key-id matches the current writer AND
/// the row actually opens under the current key alone (the prefix is
/// survey metadata, so the tag — not the label — decides). A v1 row
/// under the current key answers `false`: cryptographically current,
/// but not yet converted to the surveyable envelope.
#[must_use]
pub fn is_current_envelope(family: AtRestFamily, value: &str) -> bool {
    match survey_envelope(value) {
        EnvelopeSurvey::V2 { key_id } => {
            key_id == current_key_id(family) && opens_under_current_key_only(family, value)
        }
        _ => false,
    }
}

/// Outcome of [`rewrap_resumable`]: the three states a sweep tally needs
/// kept apart. `AlreadyCurrent` is what makes an interrupted sweep
/// resumable — converted rows are recognised and skipped, not rewritten
/// (and not miscounted as unreadable).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RewrapOutcome {
    /// Already a v2 envelope under the current key; leave the row as is.
    AlreadyCurrent,
    /// Readable (any candidate key, or legacy plaintext) and re-encrypted
    /// as a v2 envelope under the current key; write this value.
    Rewritten(String),
    /// Could not be read at all (foreign/corrupt ciphertext, or an
    /// envelope version this build refuses); leave the row untouched
    /// rather than destroying whatever a key restore could still open.
    Unreadable,
}

/// [`rewrap`] with the already-current state reported instead of folded
/// into a rewrite, so a sweep can resume after interruption and survey
/// its progress row by row.
///
/// # Errors
///
/// Only from the encrypt step — an RNG or AEAD failure.
pub fn rewrap_resumable(family: AtRestFamily, value: &str) -> Result<RewrapOutcome, CryptoError> {
    let (domain, legacy) = family.derivation();
    // Resolve the WRITE key before the "already current" shortcut: a sweep on a
    // process whose master key is malformed must say so at once instead of
    // reporting a clean no-op over rows it would refuse to seal.
    let key = portable_key_checked(domain, legacy)?;
    if is_current_envelope(family, value) {
        return Ok(RewrapOutcome::AlreadyCurrent);
    }
    if let Ok(plaintext) = decrypt_with_candidates(value, &candidate_keys(domain, legacy)) {
        return Ok(RewrapOutcome::Rewritten(encrypt(&plaintext, &key)?));
    }
    if family.accepts_legacy_plaintext(value) {
        return Ok(RewrapOutcome::Rewritten(encrypt(value, &key)?));
    }
    Ok(RewrapOutcome::Unreadable)
}

/// Re-encrypt one stored at-rest value under the CURRENT install key.
///
/// Returns `Ok(Some(new_value))` when the value was readable — ciphertext under any
/// candidate key (current, previous, legacy, master) or a legacy plaintext — and has
/// been re-encrypted as a v2 envelope; `Ok(None)` when it could not be read at all, so a sweep leaves
/// it untouched rather than destroying it. A row already current is
/// returned byte-for-byte unchanged, so re-running a sweep is idempotent;
/// use [`rewrap_resumable`] to tell that state apart from a rewrite.
///
/// This is the read half of a rotation. The write half is the `encrypt_*` arm
/// [`portable_key`] selects, which is always the current key.
///
/// # Errors
///
/// Only from the encrypt step — an RNG or AEAD failure. An unreadable value is
/// `Ok(None)`, deliberately not an error: pre-existing damage must not stop a sweep.
pub fn rewrap(family: AtRestFamily, value: &str) -> Result<Option<String>, CryptoError> {
    Ok(match rewrap_resumable(family, value)? {
        RewrapOutcome::AlreadyCurrent => Some(value.to_string()),
        RewrapOutcome::Rewritten(new_value) => Some(new_value),
        RewrapOutcome::Unreadable => None,
    })
}

/// Whether `value` decrypts under the CURRENT install key **alone**.
///
/// The rotation's verification question, and the one that decides whether the
/// outgoing key may be retired. A legacy plaintext, or a row still under the
/// previous / master / legacy derivation, answers `false` — which is exactly what
/// must block the retirement. Envelope version is not asked here: a v1 row
/// under the current key answers `true` (retirement is safe) even though
/// [`is_current_envelope`] answers `false` (conversion is incomplete).
///
/// A writer that would refuse has no current key, so this answers
/// `false` for every row in that state — retirement must not proceed on
/// the strength of a legacy or all-zero derivation the writer rejects.
#[must_use]
pub fn opens_under_current_key_only(family: AtRestFamily, value: &str) -> bool {
    opens_under_current_key_only_from(
        family,
        value,
        install_key_from_process().as_ref(),
        master_key_state(),
        confidential_at_rest_writes_required(),
    )
}

/// [`opens_under_current_key_only`] with every key source injected
/// (test seam).
fn opens_under_current_key_only_from(
    family: AtRestFamily,
    value: &str,
    install: Option<&[u8; 32]>,
    state: &MasterKeyState,
    require_confidential: bool,
) -> bool {
    let (domain, legacy) = family.derivation();
    portable_key_checked_policy_from(domain, install, state, require_confidential, legacy)
        .is_ok_and(|key| decrypt(value, &key).is_ok())
}

// ── Internal encrypt / decrypt ───────────────────────────────────────

// ── Envelope v2 (G5.1) ───────────────────────────────────────────────

/// What a stored value's envelope says about itself, without decrypting.
///
/// The survey instrument a resumable rewrap sweep needs: converted rows
/// (`V2` with the current key-id, see [`current_key_id`]) are
/// distinguishable from unconverted ones (`V1`, or `V2` under another
/// key-id) by inspection alone. The key-id is a truncated hash of the
/// derived key — it identifies the derivation, never the key material,
/// and the AEAD header binding means a relabelled row does not open.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EnvelopeSurvey {
    /// Not ciphertext-shaped: a legacy plaintext (or junk a family gate
    /// will judge), in no envelope this crate wrote.
    LegacyPlaintext,
    /// Pre-v2 bare `base64url(nonce || ciphertext || tag)`: readable,
    /// but names no key or version.
    V1,
    /// Envelope v2 carrying the key-id of the derivation that wrote it.
    V2 {
        /// 16 lowercase hex chars; compare with [`current_key_id`].
        key_id: String,
    },
    /// A `kasirmu.v<N>.` envelope from a newer format generation.
    /// Readers refuse it; a sweep must leave it untouched.
    UnknownVersion {
        /// The version the value claims.
        version: u32,
    },
    /// Claims the v2 namespace but is not a well-formed v2 envelope
    /// (bad key-id, truncated or non-base64url payload). Refused.
    Malformed,
}

/// Classify a stored value's envelope without decrypting it.
#[must_use]
pub fn survey_envelope(value: &str) -> EnvelopeSurvey {
    match parse_envelope(value) {
        EnvelopeParse::V2 { key_id, .. } => EnvelopeSurvey::V2 {
            key_id: key_id.to_string(),
        },
        EnvelopeParse::UnknownVersion(version) => EnvelopeSurvey::UnknownVersion { version },
        EnvelopeParse::Malformed => EnvelopeSurvey::Malformed,
        EnvelopeParse::NotEnvelope if looks_like_v1_ciphertext(value) => EnvelopeSurvey::V1,
        EnvelopeParse::NotEnvelope => EnvelopeSurvey::LegacyPlaintext,
    }
}

/// Whether `value` has the shape of this crate's ciphertext, in either
/// envelope generation — the public discriminator every reader gate
/// should call instead of restating the shape locally.
///
/// `true` for a v1-shaped bare value, a well-formed v2 envelope, and
/// also for unknown-version / malformed `kasirmu.v<N>.` values: those
/// must fail closed, never pass through as legacy plaintext. `false`
/// only for values in no envelope this crate writes, which is exactly
/// the legacy-plaintext arm.
///
/// # Round 34: the dialect the ENCODER emits, not the union the DECODER tolerates
///
/// The v1 arm decodes with the ONE engine [`base64_encode`] uses
/// (`URL_SAFE_NO_PAD`), so a legacy credential carrying `+`, `/` or `=`
/// is correctly "not our format" and passes through, while corrupted
/// ciphertext of ours still answers `true` and still fails closed.
#[must_use]
pub fn has_ciphertext_shape(value: &str) -> bool {
    !matches!(survey_envelope(value), EnvelopeSurvey::LegacyPlaintext)
}

/// Internal alias kept for the family gates below.
fn looks_like_ciphertext(value: &str) -> bool {
    has_ciphertext_shape(value)
}

/// The v1 shape test: decodable base64url-no-pad of at least
/// 12 nonce + 16 tag bytes.
fn looks_like_v1_ciphertext(value: &str) -> bool {
    use base64::Engine;
    match base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(value) {
        Ok(bytes) => bytes.len() >= 12 + 16,
        Err(_) => false,
    }
}

/// Parsed envelope header. `NotEnvelope` covers both v1 values and
/// legacy plaintext; the shape test separates those.
enum EnvelopeParse<'a> {
    NotEnvelope,
    V2 {
        key_id: &'a str,
        header: &'a str,
        payload: &'a str,
    },
    UnknownVersion(u32),
    Malformed,
}

/// Parse the `kasirmu.v<digits>.` namespace. Anything outside it is
/// `NotEnvelope`; anything inside it is judged strictly, because the
/// namespace is reserved (see the module doc).
fn parse_envelope(value: &str) -> EnvelopeParse<'_> {
    let Some(rest) = value.strip_prefix("kasirmu.v") else {
        // A single-character corruption of the brand must not demote an
        // envelope to legacy plaintext: a value still shaped exactly
        // like `<brand>.v<digits>.<key-id>.<payload>` is a malformed
        // envelope, refused. A legacy credential colliding with that
        // whole shape is not a plausible typed password.
        return if looks_like_corrupted_envelope(value) {
            EnvelopeParse::Malformed
        } else {
            EnvelopeParse::NotEnvelope
        };
    };
    let digit_len = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digit_len == 0 {
        // e.g. a legacy password starting "kasirmu.vault…": not ours. But a
        // value still carrying the full key-id/payload shape behind a
        // corrupted version segment ("kasirmu.vx.…", "kasirmu.v.…") is a
        // damaged envelope, not a password: demoting it would hand the
        // corrupted string back as the credential in a passthrough family
        // and let a rotation sweep seal over the row.
        return if looks_like_corrupted_envelope(value) {
            EnvelopeParse::Malformed
        } else {
            EnvelopeParse::NotEnvelope
        };
    }
    let (digits, after) = rest.split_at(digit_len);
    let Some(body) = after.strip_prefix('.') else {
        return EnvelopeParse::Malformed;
    };
    let version = digits.bytes().fold(0u32, |acc, b| {
        acc.saturating_mul(10).saturating_add(u32::from(b - b'0'))
    });
    if version != 2 {
        return EnvelopeParse::UnknownVersion(version);
    }
    if digits != "2" {
        // Zero-padded spellings ("v02", "v002") name version 2 but are
        // not a spelling the writer emits: the header is bound as AEAD
        // additional data, so such a row can never open, and surveying
        // it as V2 would let a sweep tally an unreadable row as
        // converted. It is a corrupted envelope, judged Malformed like
        // every other damaged header.
        return EnvelopeParse::Malformed;
    }
    let Some((key_id, payload)) = body.split_once('.') else {
        return EnvelopeParse::Malformed;
    };
    let kid_ok = key_id.len() == 16
        && key_id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if !kid_ok || !looks_like_v1_ciphertext(payload) {
        return EnvelopeParse::Malformed;
    }
    EnvelopeParse::V2 {
        key_id,
        // "kasirmu.v2." + key_id, bound as AEAD additional data.
        header: &value[..value.len() - payload.len() - 1],
        payload,
    }
}

/// Loose envelope shape with a possibly-corrupted header; see
/// [`parse_envelope`].
///
/// The recognition bar is the part of the envelope a single-character
/// corruption cannot plausibly fake: a 16-lowercase-hex key-id segment and a
/// base64url payload segment past the nonce+tag floor, preceded by a
/// version-ish segment and a brand segment of at least three characters.
/// The brand and version segments themselves are judged loosely — any
/// characters, an extra or missing separator, a merged brand/version — so
/// corrupting one header character (substituting, deleting or inserting)
/// cannot demote the row to legacy plaintext. A legacy credential colliding
/// with the whole key-id/payload shape is not a plausible typed password;
/// the three-character brand floor keeps short lookalikes
/// (`ab.v2.<key-id>.<payload>`) on the legacy side, as before.
fn looks_like_corrupted_envelope(value: &str) -> bool {
    fn key_id_shape(segment: &str) -> bool {
        segment.len() == 16
            && segment
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
    fn version_shape(segment: &str) -> bool {
        // "v2", "v02", "x2", "-2", "02", "2", "v", "vx", "v-2", "-v2", …
        // but not a word: at most four characters, alphanumeric or '-',
        // and carrying a digit or the version 'v'.
        segment.is_empty()
            || (segment.len() <= 4
                && segment
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                && (segment.bytes().any(|b| b.is_ascii_digit()) || segment.starts_with('v')))
    }

    let parts: Vec<&str> = value.split('.').collect();
    // Window form: <brand…>.<version>.<key-id>.<payload>[.…]. The brand may
    // itself contain a corrupted separator, so it is every segment before
    // the version segment, joined; only its length is judged.
    for i in 1..parts.len().saturating_sub(2) {
        if version_shape(parts[i])
            && key_id_shape(parts[i + 1])
            && looks_like_v1_ciphertext(parts[i + 2])
        {
            let brand_len: usize =
                parts[..i].iter().map(|part| part.len()).sum::<usize>() + (i - 1);
            if brand_len >= 3 {
                return true;
            }
        }
    }
    // Merged form: the brand/version separator itself was corrupted or
    // deleted, leaving <brand><version>.<key-id>.<payload> in three
    // segments. Judge the alphanumeric skeleton of the head segment: a
    // version tail behind a stem of at least three, held to the same bar
    // as the window form's version segment — a `v` segment of at most
    // four characters, digits or not ("…v2", "…v2x", "…vx", "…v").
    if parts.len() == 3 && key_id_shape(parts[1]) && looks_like_v1_ciphertext(parts[2]) {
        let head: Vec<u8> = parts[0].bytes().filter(u8::is_ascii_alphanumeric).collect();
        for (index, byte) in head.iter().enumerate() {
            if *byte == b'v' && index >= 3 && head.len() - index <= 4 {
                return true;
            }
        }
    }
    false
}

fn unsupported_version_error(version: u32) -> CryptoError {
    CryptoError::Internal(format!(
        "unsupported credential envelope version v{version}: this build reads v1 and v2;          refusing to treat the value as plaintext"
    ))
}

fn malformed_envelope_error() -> CryptoError {
    CryptoError::Internal(
        "malformed credential envelope v2: refusing to treat the value as plaintext".into(),
    )
}

/// The key-id stamped on rows `key` writes: the first 8 bytes of
/// SHA-256 over a domain separator and the derived key, hex-encoded.
///
/// Safe to publish in the stored value: the derived key is 32 bytes of
/// (in the install/master branches) high-entropy material, and a
/// truncated hash of it gives an attacker no more of an oracle than
/// the GCM tag already does. In the legacy branch the key is a public
/// constant, so its key-id is public too — and that is the point: a
/// sweep can see the row is still on the public derivation.
fn key_id_for(key: &[u8; 32]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"kasirmu.envelope-kid.v2:");
    hasher.update(key);
    hex::encode(&hasher.finalize()[..8])
}

/// Internal: encrypt plaintext with a pre-derived key, as envelope v2.
fn encrypt(plaintext: &str, key: &[u8; 32]) -> Result<String, CryptoError> {
    let cipher = Aes256Gcm::new(&Array::from(*key));

    let mut nonce_bytes = [0u8; 12];
    rand::rng().fill_bytes(&mut nonce_bytes);
    let nonce = Array::from(nonce_bytes);

    let header = format!("kasirmu.v2.{}", key_id_for(key));
    let ciphertext = cipher
        .encrypt(
            &nonce,
            Payload {
                msg: plaintext.as_bytes(),
                aad: header.as_bytes(),
            },
        )
        .map_err(|e| CryptoError::Internal(format!("encryption failed: {e}")))?;

    // Payload format (as v1): nonce (12) + ciphertext+tag (variable)
    let mut combined = Vec::with_capacity(12 + ciphertext.len());
    combined.extend_from_slice(&nonce_bytes);
    combined.extend_from_slice(&ciphertext);

    Ok(format!("{header}.{}", base64_encode(&combined)))
}

/// Internal: decrypt a stored value with a pre-derived key.
///
/// Accepts envelope v2 (key-id must name THIS key, header bound as AAD)
/// and the pre-v2 bare form. Unknown versions and malformed v2 values
/// are refused with an error that says so.
fn decrypt(encrypted: &str, key: &[u8; 32]) -> Result<String, CryptoError> {
    let (payload, aad): (&str, &[u8]) = match parse_envelope(encrypted) {
        EnvelopeParse::UnknownVersion(version) => {
            return Err(unsupported_version_error(version));
        }
        EnvelopeParse::Malformed => return Err(malformed_envelope_error()),
        EnvelopeParse::V2 {
            key_id,
            header,
            payload,
        } => {
            if key_id != key_id_for(key) {
                return Err(CryptoError::Internal(
                    "credential envelope key id does not name this key".into(),
                ));
            }
            (payload, header.as_bytes())
        }
        EnvelopeParse::NotEnvelope => (encrypted, b""),
    };

    let cipher = Aes256Gcm::new(&Array::from(*key));
    let combined = base64_decode(payload)?;

    if combined.len() < 12 + 16 {
        return Err(CryptoError::Internal(
            "encrypted data too short: corrupted or tampered".into(),
        ));
    }

    let mut nonce_bytes = [0u8; 12];
    nonce_bytes.copy_from_slice(&combined[..12]);
    let nonce = Array::from(nonce_bytes);
    let ciphertext = &combined[12..];

    let plaintext = cipher
        .decrypt(
            &nonce,
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|e| CryptoError::Internal(format!("decryption failed: {e}")))?;

    String::from_utf8(plaintext)
        .map_err(|e| CryptoError::Internal(format!("decrypted data is not valid UTF-8: {e}")))
}

// ── Base64 helpers ───────────────────────────────────────────────────

/// Encode bytes as URL-safe base64 (no padding).
fn base64_encode(data: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

/// Decode URL-safe base64 (with or without padding).
fn base64_decode(encoded: &str) -> Result<Vec<u8>, CryptoError> {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(encoded))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(encoded))
        .or_else(|_| base64::engine::general_purpose::STANDARD.decode(encoded))
        .map_err(|e| CryptoError::Internal(format!("failed to decode base64 ciphertext: {e}")))
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
