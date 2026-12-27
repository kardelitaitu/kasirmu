//! Audit hash-chain primitives: the canonical entry hash, the shared
//! hash payload, the keyed-hash prefix and the head-checkpoint payload.
//!
//! Pure computation only — chain persistence and verification sweeps stay
//! in `kasirmu_core::db::audit`, which re-exports this surface. The HMAC
//! itself (`audit_chain_mac`) lives in the crate root beside the install
//! key it derives from.

/// Canonical SHA-256 hash calculation for an audit log entry (P1).
///
/// Hashing payload format:
/// `{previous_hash}|{id}|{user_id}|{action}|{target_type}|{target_id}|{details}|{outcome}|{created_at}`
#[allow(clippy::too_many_arguments)] // one parameter per hashed field, on purpose: the
// field list IS the hash contract, so bundling them into a struct would hide
// which fields are covered and make an omission easy to miss in review
pub fn compute_audit_entry_hash(
    previous_hash: Option<&str>,
    id: &str,
    user_id: &str,
    action: &str,
    target_type: Option<&str>,
    target_id: Option<&str>,
    details: &str,
    outcome: &str,
    created_at: &str,
) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    let prev = previous_hash.unwrap_or("");
    let tt = target_type.unwrap_or("");
    let ti = target_id.unwrap_or("");
    hasher.update(prev.as_bytes());
    hasher.update(b"|");
    hasher.update(id.as_bytes());
    hasher.update(b"|");
    hasher.update(user_id.as_bytes());
    hasher.update(b"|");
    hasher.update(action.as_bytes());
    hasher.update(b"|");
    hasher.update(tt.as_bytes());
    hasher.update(b"|");
    hasher.update(ti.as_bytes());
    hasher.update(b"|");
    hasher.update(details.as_bytes());
    hasher.update(b"|");
    hasher.update(outcome.as_bytes());
    hasher.update(b"|");
    hasher.update(created_at.as_bytes());
    hex::encode(hasher.finalize())
}

/// Canonical audit hash payload, shared by the legacy SHA-256 chain and
/// the keyed HMAC chain so both cover exactly the same fields.
#[allow(clippy::too_many_arguments)]
pub fn audit_hash_payload(
    previous_hash: Option<&str>,
    id: &str,
    user_id: &str,
    action: &str,
    target_type: Option<&str>,
    target_id: Option<&str>,
    details: &str,
    outcome: &str,
    created_at: &str,
) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}|{}",
        previous_hash.unwrap_or(""),
        id,
        user_id,
        action,
        target_type.unwrap_or(""),
        target_id.unwrap_or(""),
        details,
        outcome,
        created_at
    )
}

/// Prefix marking a keyed (HMAC) audit hash. Legacy rows carry a bare
/// SHA-256 hex digest; keyed rows carry `h1:<hmac-hex>`.
pub const AUDIT_KEYED_HASH_PREFIX: &str = "h1:";

/// Settings key holding the signed audit head checkpoint:
/// `count|head_hash|mac` where mac is the audit-chain HMAC over
/// `count|head_hash`, or empty in the degraded no-install-key mode.
/// Stored outside `audit_log` and updated in the same transaction as
/// every insert and retention sweep, so tail truncation and whole-chain
/// recompute change the observed head/count away from the checkpoint.
/// Without an install key the checkpoint is unsigned: it still catches
/// truncation/recompute by an attacker who edits only `audit_log`, but
/// not one who also rewrites this settings row — that residual is why
/// the keyed mode exists and why `checkpoint_present` is surfaced.
pub const AUDIT_HEAD_CHECKPOINT_KEY: &str = "audit.chain.head.v1";

/// Canonical head-checkpoint payload: `count|head_hash`.
pub fn checkpoint_payload(count: u64, head_hash: &str) -> String {
    format!("{count}|{head_hash}")
}

#[cfg(test)]
#[path = "audit_chain_tests.rs"]
mod tests;
