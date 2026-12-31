//! Shared request-validation predicates for the kasir.mu API routes.
//!
//! Kept here so validation rules (e.g. the tenant-id charset) are defined
//! once and reused across handlers instead of being copy-pasted per route.

use std::collections::HashMap;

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

/// Collapse decoded query pairs into the map the list/report parsers
/// read, refusing a repeated KNOWN parameter instead of narrowing it.
///
/// The handlers used to extract `Query<HashMap<String, String>>`,
/// which keeps only one value per key: `?status=completed&status=voided`
/// answered 200 honouring just the last status, so an accounting sync
/// silently missed every sale in the dropped one — the same
/// wrong-ledger shape the refunds `status` refusal exists to prevent,
/// and a repeated `since`/`from` narrowed the window the same way.
/// Extracting the pairs in order and refusing the repeat here is the
/// query-string twin of the duplicate `Idempotency-Key` header
/// refusal. Unknown parameters stay ignored, repeated or not, as
/// elsewhere on this surface; keys arrive percent-decoded, so an
/// encoded spelling of a known key is still the same key.
pub(crate) fn unique_query_params(
    pairs: Vec<(String, String)>,
    known: &[&str],
) -> Result<HashMap<String, String>, String> {
    let mut params = HashMap::with_capacity(pairs.len());
    for (key, value) in pairs {
        if known.contains(&key.as_str()) && params.contains_key(&key) {
            return Err(format!("query parameter {key:?} must be sent at most once"));
        }
        params.insert(key, value);
    }
    Ok(params)
}

#[cfg(test)]
#[path = "validate_tests.rs"]
mod tests;
