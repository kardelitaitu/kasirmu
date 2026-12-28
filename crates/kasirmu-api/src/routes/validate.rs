//! Shared request-validation predicates for the kasir.mu API routes.
//!
//! Kept here so validation rules (e.g. the tenant-id charset) are defined
//! once and reused across handlers instead of being copy-pasted per route.

use foundation::identity::classify_identity;

/// A tenant id must be a non-empty string of `[a-zA-Z0-9_-]` (max 64) so
/// scoped keys stay sane and unambiguous (`{base}:{tenant}`).
///
/// The empty/whitespace/control refusal is the strict identity seam
/// (`foundation::identity::classify_identity`): a padded tenant is
/// refused, never trimmed into the tenant it almost names. The charset
/// and the 64-byte cap are the domain rules layered on top of it.
pub fn valid_tenant(tenant: &str) -> bool {
    classify_identity(tenant).is_ok()
        && tenant.len() <= 64
        && tenant
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
