/*
last audited 25-07-26 by RSA-Agent (modules-settings slice A: service verified)
crate: modules-settings | status: SAFE | lint: CLEAN
findings: thin service facade; credential keys refuse in repository, permission/policy/delta arms of MSL-5 remain (see repository)
next: none | perf: N/A
*/
//! Settings Service — configuration business logic.

use crate::error::SettingsError;
use crate::repository::SettingsRepository;
use rusqlite::Connection;

/// Service encapsulating settings workflows.
pub struct SettingsService;

impl SettingsService {
    /// Retrieve setting by key.
    pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, SettingsError> {
        let repo = SettingsRepository::new(conn);
        repo.get(key)
    }

    /// Insert or update a setting value by key.
    ///
    /// # Known hazard — only partly guarded
    ///
    /// Deny-listed credential keys refuse on both doors (the repository
    /// asks platform-core's predicate through kasirmu-core), and the
    /// write door also refuses manager-owned, device-identity,
    /// peer-named hazard, token-revocation-record, audit-owned
    /// security-state, sync-clock-counter, feature-flag, and
    /// updater-owned keys,
    /// and asks the canonical typed-value/bounds and table-capacity
    /// gates.
    /// Still absent:
    /// no `settings:edit` permission check, no ingest policy, and no
    /// `terminal_id`, so writes stay invisible to the DB-08 delta ledger.
    /// Zero production callers as of 2026-12-25; latent, not live. The
    /// policy-aware funnel is
    /// `platform_core::settings::Settings::set_tracked`.
    pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), SettingsError> {
        let repo = SettingsRepository::new(conn);
        repo.set(key, value)
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
