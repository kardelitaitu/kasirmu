//! Test doubles for the trait seams: an in-memory [`SettingsStore`] and a
//! fixed-offset resolver covering the zones the scheduler tests name.
//!
//! The resolver is deliberately NOT a copy of kasirmu-core's timezone
//! table: it pins the three offsets the moved tests rely on (UTC,
//! Asia/Jakarta +07, America/New_York -05) so the scheduling logic is
//! tested against known offsets, while the real table stays tested in
//! core, which passes its own resolver through the shim.

use std::cell::RefCell;
use std::collections::HashMap;

use chrono::FixedOffset;

use crate::{ExportError, SettingsStore};

/// In-memory settings store with the same key/value semantics as the
/// SQLite `settings` table the production `Store` impl reads.
#[derive(Default)]
pub(crate) struct FakeSettings {
    map: RefCell<HashMap<String, String>>,
}

impl FakeSettings {
    /// Every stored key, sorted — for ledger-key shape assertions.
    pub(crate) fn keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self.map.borrow().keys().cloned().collect();
        keys.sort();
        keys
    }
}

impl SettingsStore for FakeSettings {
    type Error = ExportError;

    fn get_setting(&self, key: &str) -> Result<Option<String>, ExportError> {
        Ok(self.map.borrow().get(key).cloned())
    }

    fn set_setting(&self, key: &str, value: &str) -> Result<(), ExportError> {
        self.map
            .borrow_mut()
            .insert(key.to_string(), value.to_string());
        Ok(())
    }

    fn delete_settings_with_prefix_except(
        &self,
        prefix: &str,
        keep_prefix: &str,
    ) -> Result<usize, ExportError> {
        let mut map = self.map.borrow_mut();
        let before = map.len();
        map.retain(|k, _| !(k.starts_with(prefix) && !k.starts_with(keep_prefix)));
        Ok(before - map.len())
    }
}

/// Fixed offsets for the zones the moved scheduler tests name.
pub(crate) fn test_offset_resolver(tz_name: &str) -> Option<FixedOffset> {
    match tz_name.to_ascii_lowercase().as_str() {
        "utc" | "gmt" => FixedOffset::east_opt(0),
        "asia/jakarta" => FixedOffset::east_opt(7 * 3600),
        "america/new_york" => FixedOffset::west_opt(5 * 3600),
        _ => None,
    }
}
