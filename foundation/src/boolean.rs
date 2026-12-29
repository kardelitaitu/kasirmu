//! The one exact-boolean seam: a stored or wire boolean is 0 or 1,
//! and anything else is refused by name instead of projected.
//!
//! The bug family this closes (Boolean B): a boolean column without a
//! schema CHECK could hold 2 / -1 (legacy, imported, mirrored or
//! tampered material), eligibility gates reading `= 1` treated the row
//! as inactive, and projection mappers reading `!= 0` (or rusqlite's
//! bool conversion, which is `i != 0`) reported it active — the doors
//! disagreed about whether the row may act. The 20261229 migration
//! repairs existing rows fail-closed to 0, logs them, and adds
//! `CHECK (col IN (0, 1))` to every boolean column, so a corrupt value
//! can no longer be written through a normal door. The exact refusals
//! stay as defense in depth for the doors that face stored or wire
//! material a CHECK cannot vouch for: a restored/tampered database, a
//! writer running with `ignore_check_constraints`, a sync peer.
//!
//! Callers map [`ExactBooleanError`] to their own error type, keeping
//! the field context the refusal names.

use serde::Deserialize;

/// A stored/wire boolean outside {0, 1}, refused by field name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExactBooleanError {
    /// The column/field that carried the corrupt value.
    pub field: &'static str,
    /// The value that is neither 0 nor 1.
    pub value: i64,
}

impl std::fmt::Display for ExactBooleanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "column {}: expected boolean 0 or 1, got {}",
            self.field, self.value
        )
    }
}

impl std::error::Error for ExactBooleanError {}

/// Exact boolean from a stored integer: 0 is false, 1 is true, and
/// anything else refuses naming `field` — never `value != 0`.
pub fn exact(field: &'static str, value: i64) -> Result<bool, ExactBooleanError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ExactBooleanError { field, value }),
    }
}

/// Deserialize a wire boolean exactly, refusing a non-boolean JSON
/// value (a peer sending `2` / `-1` for a boolean column) by field
/// name instead of letting it reach the schema CHECK as an unnamed
/// constraint error. The wire contract stays boolean-only: `0` / `1`
/// numbers refuse too, naming the field, exactly as the typed `bool`
/// did — only the message gains the name.
pub fn deserialize_exact<'de, D>(field: &'static str, deserializer: D) -> Result<bool, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    match value {
        serde_json::Value::Bool(b) => Ok(b),
        other => Err(serde::de::Error::custom(format!(
            "{field}: expected boolean, got {other}"
        ))),
    }
}

/// Generate a `deserialize_with` wrapper that refuses a non-boolean
/// wire value naming `$field` (see [`deserialize_exact`]).
///
/// ```ignore
/// foundation::exact_bool_deserializer!(de_is_active, "is_active");
/// #[derive(serde::Deserialize)]
/// struct Row {
///     #[serde(deserialize_with = "de_is_active")]
///     is_active: bool,
/// }
/// ```
#[macro_export]
macro_rules! exact_bool_deserializer {
    ($name:ident, $field:literal) => {
        fn $name<'de, D>(deserializer: D) -> Result<bool, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            $crate::boolean::deserialize_exact($field, deserializer)
        }
    };
}

#[cfg(test)]
#[path = "boolean_tests.rs"]
mod tests;
