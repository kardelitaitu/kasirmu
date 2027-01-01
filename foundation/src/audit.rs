/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice A)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: append-only audit entry type sound;
next: none | perf: N/A
*/
//! Audit log — immutable, append-only record of sensitive actions.
//!
//! # PCI-DSS Compliance
//!
//! - **10.2.1**: Audit log captures user ID, event type, date/time,
//!   and success/failure.
//! - **10.3.1**: Audit logs cannot be modified (no UPDATE/DELETE).
//! - **10.3.2**: Audit logs are retained for at least 12 months
//!   (enforced by log rotation policy in `kasirmu-logging`).

use serde::{Deserialize, Serialize};

/// A single immutable audit entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// UUID v7 identifier.
    pub id: String,
    /// FK to `users.id`. Empty string for system-initiated actions.
    pub user_id: String,
    /// Action type (kebab-case, e.g. "sale.void", "login").
    pub action: String,
    /// Type of entity affected (e.g. "sale", "user", "setting").
    pub target_type: Option<String>,
    /// Identifier of the affected entity.
    pub target_id: Option<String>,
    /// JSON blob with action-specific metadata.
    pub details: String,
    /// Outcome: "success" or "failure".
    pub outcome: String,
    /// ISO-8601 timestamp.
    pub created_at: String,
}

/// A server-side audit review checkpoint (AUD-04).
///
/// Persists each "Mark Reviewed" action with the tenant store, reviewer,
/// review timestamp, and a `(created_at, id)` high-water mark so the badge
/// state is durable, shared across managers, and auditable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditReviewCheckpoint {
    /// UUID v7 identifier.
    pub id: String,
    /// Tenant store the checkpoint belongs to.
    pub store_id: String,
    /// User who performed the review.
    pub reviewer_user_id: String,
    /// ISO-8601 timestamp of the review action.
    pub reviewed_at: String,
    /// High-water mark: newest `audit_log.created_at` covered by this review.
    pub reviewed_through_created_at: String,
    /// Tie-breaker: `audit_log.id` of the newest covered entry.
    pub reviewed_through_id: String,
}

impl AuditEntry {
    /// Create a new audit entry with a generated UUID v7 and current UTC timestamp.
    pub fn new(
        user_id: impl Into<String>,
        action: impl Into<String>,
        target_type: Option<impl Into<String>>,
        target_id: Option<impl Into<String>>,
        details: Option<impl Into<String>>,
        outcome: impl Into<String>,
    ) -> Self {
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            user_id: user_id.into(),
            action: action.into(),
            target_type: target_type.map(std::convert::Into::into),
            target_id: target_id.map(std::convert::Into::into),
            details: details.map_or_else(|| "{}".into(), std::convert::Into::into),
            outcome: outcome.into(),
            created_at: chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        }
    }
}

// ── AUD-06 details redaction ────────────────────────────────────────

/// Single word-tokens that mark a key as holding a secret (AUD-06).
/// Keys are tokenised on separators and camelCase boundaries before
/// matching, so `accessToken`, `user_password` and `newPin` are caught
/// while `shipping`, `pinned` and `secretary` - which merely contain a
/// sensitive substring - are not.
const SENSITIVE_DETAIL_TOKENS: &[&str] = &[
    "password",
    "passwd",
    "pwd",
    "secret",
    "token",
    "apikey",
    "pin",
    "cvv",
    "cvc",
    "cardnumber",
    "pan",
    "authorization",
    "passphrase",
    "psk",
    "credential",
    "credentials",
    "otp",
    "totp",
];

/// Adjacent token pairs that mark a key as holding a secret (AUD-06):
/// `api_key` / `apiKey`, `private_key` / `privateKey`,
/// `card_number` / `cardNumber`, and the other `*_key` compounds that
/// name key material (`encryption_key`, `signing_key`, `access_key`).
const SENSITIVE_DETAIL_TOKEN_PAIRS: &[(&str, &str)] = &[
    ("api", "key"),
    ("private", "key"),
    ("card", "number"),
    ("encryption", "key"),
    ("signing", "key"),
    ("access", "key"),
];

/// Split a key into lowercase word tokens on non-alphanumeric separators
/// and camelCase boundaries (`accessToken` -> `[access, token]`,
/// `APIKey` -> `[api, key]`, `user_password` -> `[user, password]`).
fn key_tokens(key: &str) -> Vec<String> {
    let chars: Vec<char> = key.chars().collect();
    let mut tokens = Vec::new();
    let mut current = String::default();
    for (i, &c) in chars.iter().enumerate() {
        if !c.is_alphanumeric() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
            continue;
        }
        let boundary = !current.is_empty()
            && c.is_uppercase()
            && (chars[i - 1].is_lowercase()
                || chars[i - 1].is_ascii_digit()
                || chars.get(i + 1).is_some_and(|next| next.is_lowercase()));
        if boundary {
            tokens.push(std::mem::take(&mut current));
        }
        current.extend(c.to_lowercase());
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// True when a key names a secret value (AUD-06), in snake_case,
/// kebab-case, camelCase or compound form.
fn is_sensitive_key(key: &str) -> bool {
    let tokens = key_tokens(key);
    tokens
        .iter()
        .any(|t| SENSITIVE_DETAIL_TOKENS.contains(&t.as_str()))
        || tokens.windows(2).any(|pair| {
            SENSITIVE_DETAIL_TOKEN_PAIRS.contains(&(pair[0].as_str(), pair[1].as_str()))
        })
}

/// Marker substituted for redacted secret values (AUD-06).
const REDACTED_MARKER: &str = "[REDACTED]";

/// Maximum persisted length (in chars) for an audit `details` payload
/// (AUD-06). Oversized payloads are truncated with an explicit marker.
const MAX_DETAIL_LEN: usize = 4000;

/// True when any key in the JSON tree matches a sensitive key name
/// (case-insensitive). Used to decide whether re-serialisation is needed.
fn has_sensitive_key(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .any(|(k, v)| is_sensitive_key(k) || has_sensitive_key(v)),
        serde_json::Value::Array(items) => items.iter().any(has_sensitive_key),
        _ => false,
    }
}

/// Redact sensitive keys (case-insensitive) from a JSON value tree.
fn redact_value(value: &serde_json::Value) -> serde_json::Value {
    match value {
        serde_json::Value::Object(map) => {
            let mut out = serde_json::Map::with_capacity(map.len());
            for (k, v) in map {
                if is_sensitive_key(k) {
                    out.insert(k.clone(), serde_json::Value::String(REDACTED_MARKER.into()));
                } else {
                    out.insert(k.clone(), redact_value(v));
                }
            }
            serde_json::Value::Object(out)
        }
        serde_json::Value::Array(items) => {
            serde_json::Value::Array(items.iter().map(redact_value).collect())
        }
        other => other.clone(),
    }
}

/// Truncate an oversized details payload, appending an explicit marker so a
/// reader knows the record was summarised (AUD-06).
fn truncate_details(details: &str) -> String {
    if details.chars().count() <= MAX_DETAIL_LEN {
        details.to_string()
    } else {
        let mut truncated: String = details.chars().take(MAX_DETAIL_LEN).collect();
        truncated.push_str("…[truncated]");
        truncated
    }
}

/// Apply the AUD-06 policy: redact secret keys in JSON details, then cap the
/// payload size.
///
/// When no sensitive key is present the original string is returned verbatim
/// (preserving exact bytes — serde only re-serialises when a redaction is
/// actually needed). Non-JSON strings are only truncated.
pub fn sanitize_details(details: &str) -> String {
    let redacted = match serde_json::from_str::<serde_json::Value>(details) {
        Ok(value) if has_sensitive_key(&value) => {
            serde_json::to_string(&redact_value(&value)).unwrap_or_else(|_| details.to_string())
        }
        _ => details.to_string(),
    };
    truncate_details(&redacted)
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod tests;
