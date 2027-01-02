//! Signature verification for plugin packages (C2, D7's last clause).
//!
//! # What this adds that the grant store could not
//!
//! `crate::grants` turned a plugin's self-declared permissions into an operator
//! approval, but it stated plainly what it does **not** buy: `plugin-grants.json`
//! lives in the plugins directory, so anyone able to add a plugin is able to add
//! a grant for it. This module is the missing half — a signature over the plugin's
//! contents that the operator's key can check and a plugin author cannot forge.
//!
//! # The digest is over the plugin's whole behaviour, not just its manifest
//!
//! A signature that covered only `plugin.toml` would be decorative: the manifest
//! names its scripts, so an attacker who may rewrite `discount.lua` while leaving
//! the manifest untouched would keep a valid signature over a plugin that now does
//! something else entirely. The digest therefore covers, in a fixed order:
//!
//! 1. the plugin id and version,
//! 2. the **canonicalised** declared permission set (sorted, deduplicated — the
//!    same canonicalisation `hash_plugin_set` documents, because the manager tests
//!    each permission independently so order and duplicates cannot change behaviour),
//! 3. each resolved script's **relative path** and its **exact bytes**, in
//!    **execution (manifest declaration) order** -- scripts run into one
//!    shared environment in that order, so a later script can redefine a
//!    global or legacy hook an earlier one set; a digest that sorted the
//!    scripts would let a signed plugin be reordered on disk, changing
//!    which definition wins, and still verify.
//!
//! Relative rather than absolute paths, deliberately: an absolute path embeds the
//! installation directory, so a plugin signed on one machine would fail to verify
//! on another. Verification must be reproducible across installs.
//!
//! # What this does NOT buy
//!
//! * **It does not make the plugin sandbox stronger.** It decides whether a plugin
//!   may run at all; the Lua sandbox and the capability-gated `oz` table still
//!   govern what it can do once running.
//! * **Signing is required for non-bundled plugins (G8.1).** Every plugin
//!   loaded from a directory must carry a signature that verifies against
//!   the configured public key. With no key configured an unsigned plugin
//!   is refused, not loaded — the earlier opt-in default meant an install
//!   that never set a key silently ran unauthenticated code. The one
//!   exception is explicit dev mode
//!   ([`SigningPolicy::AllowUnsignedDevMode`]), which a developer turns on
//!   deliberately to iterate on an unsigned plugin; it never waives a
//!   signature that is present but bad.
//! * **It does not verify the grant file.** `plugin-grants.json` is the operator's
//!   own approval; it is local policy, not signed material.
//! * **Revocation is not handled.** A key that leaks cannot be un-trusted without
//!   a new build, because the key is embedded/configured rather than fetched from
//!   a CRL. `kasirmu-core` has a CRL mechanism for licences; extending it here is
//!   deliberately out of scope.

use std::path::Path;

use base64::Engine;
use rsa::PublicKey;
use rsa::pkcs1v15::Signature;
use rsa::pkcs8::DecodePublicKey;
use rsa::signature::Verifier;
use rsa::traits::PublicKeyParts as _;
use sha2::{Digest, Sha256};

use crate::error::PluginError;
use crate::manifest::{path_entry_present, read_sidecar_bounded};

/// File name of a plugin's detached signature, beside its `plugin.toml`.
pub const SIGNATURE_FILE_NAME: &str = "plugin.toml.sig";

/// Whether an unsigned plugin may load (G8.1).
///
/// The default everywhere is [`SigningPolicy::Required`]: a non-bundled
/// plugin without a verifiable signature is refused. Dev mode is the
/// explicit, opt-in exception for plugin development — it waives only the
/// *absence* of a signature. A signature that is present must still
/// verify (or, with no key configured, is still refused as unverifiable),
/// so dev mode can never train an author to ignore a broken signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SigningPolicy {
    /// Refuse any plugin whose signature is missing or does not verify.
    #[default]
    Required,
    /// Explicit dev mode: allow a plugin with no signature file to load.
    /// Present signatures are still checked exactly as under
    /// [`SigningPolicy::Required`].
    AllowUnsignedDevMode,
}

/// Domain-separation prefix, so a signature over a plugin digest cannot be
/// replayed as a signature over anything else this codebase signs.
const PLUGIN_SIGNATURE_PREFIX: &str = "ozpos-plugin-v1:";

/// Smallest RSA modulus verification accepts, in bits.
///
/// The documented algorithm is RSA-2048 and the signing helper generates
/// 2048-bit keys, but the configured public key arrives from the
/// environment: without this floor an operator pasting an old 1024-bit
/// key would get signatures that verify yet are forgeable by factoring,
/// silently downgrading every plugin check on the install.
const MIN_RSA_KEY_BITS: usize = 2048;

/// Compute the SHA-256 digest a plugin's signature must cover.
///
/// See the module docs for why each part is included. `scripts` must be pairs of
/// (path **relative to the plugin directory**, contents) **in execution
/// order**: the digest hashes them in the order given and never sorts,
/// because reordering the manifest changes which script's definitions win
/// in the shared environment. The caller resolves the paths; this function
/// only hashes, so it is pure and testable.
///
/// The parts are length-prefixed and separated by a field marker rather than
/// concatenated raw: without that, plugin id `"ab"` + version `"c"` and id
/// `"a"` + version `"bc"` would produce the same digest, which is a
/// signature-collision an author could exploit to move a permission between
/// two plugins.
#[must_use]
pub fn plugin_digest(
    plugin_id: &str,
    version: &str,
    permissions: &[String],
    scripts: &[(String, Vec<u8>)],
) -> [u8; 32] {
    let mut hasher = Sha256::new();

    // Field helper: a namespaced, length-prefixed write.
    fn field(hasher: &mut Sha256, name: &str, bytes: &[u8]) {
        hasher.update(name.as_bytes());
        hasher.update(b":");
        hasher.update(bytes.len().to_le_bytes());
        hasher.update(b":");
        hasher.update(bytes);
        hasher.update(b"|");
    }

    field(&mut hasher, "id", plugin_id.as_bytes());
    field(&mut hasher, "version", version.as_bytes());

    // Canonicalise the permission set (sorted + deduplicated), matching
    // `hash_plugin_set`'s reasoning exactly.
    let mut granted: Vec<String> = permissions.to_vec();
    granted.sort();
    granted.dedup();
    field(&mut hasher, "permissions", granted.join(",").as_bytes());

    // Scripts in execution order, never sorted (see the fn docs):
    // declaration order is behaviour, so it is signed behaviour.
    for (path, contents) in scripts {
        field(&mut hasher, "script-path", path.as_bytes());
        field(&mut hasher, "script-body", contents);
    }

    hasher.finalize().into()
}

/// Verify `signature_base64` over `digest` against an RSA public key PEM.
///
/// The algorithm is RSA-2048 PKCS1v15/SHA-256, matching
/// `kasirmu_core::attestation::verify_attestation_signature` so the codebase has
/// one signature story rather than two. The digest is signed as its hex rendering
/// under this crate's private signature prefix constant, which is what the
/// companion signing helper (`scripts/release/sign-plugin.py`) produces. The constant is
/// named here in prose rather than linked: an intra-doc link from this public
/// item to the private one is refused by `rustdoc::private_intra_doc_links`,
/// which the `rust-doc` gate raises to an error.
pub fn verify_plugin_signature(
    public_pem: &str,
    digest: &[u8; 32],
    signature_base64: &str,
) -> Result<(), PluginError> {
    let public_key = PublicKey::from_public_key_pem(public_pem)
        .map_err(|e| PluginError::Signature(format!("plugin public key is unusable: {e}")))?;

    if public_key.size() * 8 < MIN_RSA_KEY_BITS {
        return Err(PluginError::Signature(format!(
            "plugin public key is {} bits, below the {MIN_RSA_KEY_BITS}-bit minimum — refusing to verify against a factorable key",
            public_key.size() * 8
        )));
    }

    let signature_bytes = base64::engine::general_purpose::STANDARD
        .decode(signature_base64.trim())
        .map_err(|e| PluginError::Signature(format!("plugin signature is not base64: {e}")))?;

    let signature = Signature::try_from(signature_bytes.as_slice())
        .map_err(|e| PluginError::Signature(format!("invalid plugin signature format: {e}")))?;

    let payload = signed_payload(digest);
    let verifying_key = rsa::pkcs1v15::VerifyingKey::<Sha256>::new(public_key);
    verifying_key
        .verify(payload.as_bytes(), &signature)
        .map_err(|_| {
            PluginError::Signature(
                "the plugin signature did not verify against the configured key".into(),
            )
        })
}

/// The exact bytes a plugin signature is computed over.
///
/// Exposed so the signing helper and any test agree with verification by
/// construction rather than by a comment.
#[must_use]
pub fn signed_payload(digest: &[u8; 32]) -> String {
    format!("{PLUGIN_SIGNATURE_PREFIX}{}", hex::encode(digest))
}

/// Read and verify a plugin's detached signature.
///
/// Returns `Ok(true)` when a signature was present and verified,
/// `Ok(false)` when none was present and `policy` is
/// [`SigningPolicy::AllowUnsignedDevMode`], and `Err` in every other
/// failure case: missing signature under [`SigningPolicy::Required`]
/// (whether or not a key is configured — G8.1), a present signature with
/// no configured key, or a signature that does not verify.
///
/// `public_pem` is `None` when the operator has configured no key. A
/// signature, if present, is then reported rather than ignored, because
/// silently ignoring it would train an author to believe a broken
/// signature is harmless. Dev mode does not change that.
pub fn verify_plugin(
    plugin_dir: &Path,
    plugin_id: &str,
    version: &str,
    permissions: &[String],
    scripts: &[(String, Vec<u8>)],
    public_pem: Option<&str>,
    policy: SigningPolicy,
) -> Result<bool, PluginError> {
    let sig_path = plugin_dir.join(SIGNATURE_FILE_NAME);
    // Absent is the policy question below; present -- including a
    // dangling symlink, a present-but-unreadable signature dev mode
    // must not waive as absence -- is read bounded.
    let signature = match match path_entry_present(&sig_path) {
        Ok(true) => read_sidecar_bounded(&sig_path, "plugin signature file").map(Some),
        Ok(false) => Ok(None),
        Err(e) => Err(PluginError::Manifest(format!(
            "cannot read plugin signature file {sig_path:?}: {e}"
        ))),
    } {
        Ok(Some(s)) => s,
        Ok(None) => {
            // No signature on disk. Only explicit dev mode lets this load;
            // the fail-closed default refuses whether or not a key is set,
            // because "no key configured" must not mean "no check".
            return match policy {
                SigningPolicy::AllowUnsignedDevMode => Ok(false),
                SigningPolicy::Required => Err(PluginError::Signature(format!(
                    "plugin '{plugin_id}' has no {SIGNATURE_FILE_NAME} and this install \
                     requires signed plugins — refused"
                ))),
            };
        }
        Err(PluginError::Manifest(msg)) => {
            return Err(PluginError::Signature(
                msg.replace(
                    &format!("plugin signature file {:?}", sig_path),
                    &format!("{}", sig_path.display()),
                )
                .replace("cannot read plugin signature file", "cannot read"),
            ));
        }
        Err(other) => return Err(other),
    };

    let Some(pem) = public_pem else {
        // A signature exists but no key is configured. Report it rather than
        // silently passing: an author who signed a plugin must not be told
        // "fine" by an install that never checked.
        return Err(PluginError::Signature(format!(
            "plugin '{plugin_id}' ships a {SIGNATURE_FILE_NAME} but no plugin public key \
             is configured, so it cannot be verified. Configure the key or remove the \
             signature file"
        )));
    };

    let digest = plugin_digest(plugin_id, version, permissions, scripts);
    verify_plugin_signature(pem, &digest, &signature)?;
    Ok(true)
}

#[cfg(test)]
#[path = "signature_tests.rs"]
mod tests;
