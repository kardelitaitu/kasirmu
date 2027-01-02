/*
last audited 25-07-26 by RSA-Agent (modules-settings slice A: models verified)
crate: modules-settings | status: SAFE | lint: CLEAN
findings: SettingItem Debug redacts value (2026-12-25); key-value record otherwise clean
next: none | perf: N/A
*/
//! Settings domain models.

use serde::{Deserialize, Serialize};
use std::fmt;

/// A key-value setting record.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingItem {
    /// Settings key name.
    pub key: String,
    /// Settings value.
    pub value: String,
    /// ISO-8601 update timestamp.
    pub updated_at: String,
}

/// Manual Debug: a setting value may be a credential, so it never prints.
impl fmt::Debug for SettingItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SettingItem")
            .field("key", &self.key)
            .field("value", &"[redacted]")
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

impl SettingItem {
    /// Create a new setting item.
    pub fn new(key: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            value: value.into(),
            updated_at: String::default(),
        }
    }
}

#[cfg(test)]
#[path = "models_tests.rs"]
mod tests;
