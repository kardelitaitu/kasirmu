//! Terminal profile CRUD — kiosk/kds lockdown per terminal.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice B5 part 6)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: exists-check then ON CONFLICT upsert; clean
next: none | perf: N/A
*/
//!
//! Each terminal can have a profile type that controls which UI is
//! rendered and whether navigation is restricted. See the `050_terminal_profiles`
//! migration for schema details.

use foundation::identity::classify_identity;
use rusqlite::params;

use crate::error::CoreError;
use crate::terminal_profile::TerminalProfile;

use super::Store;

impl Store<'_> {
    /// Get the profile for a terminal, if one exists.
    pub fn get_terminal_profile(
        &self,
        terminal_id: &str,
    ) -> Result<Option<TerminalProfile>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT terminal_id, profile_type, locked_screen, updated_at
             FROM terminal_profiles WHERE terminal_id = ?1",
        )?;
        let result = stmt.query_row(params![terminal_id], |row| {
            Ok(TerminalProfile {
                terminal_id: row.get("terminal_id")?,
                profile_type: row.get("profile_type")?,
                locked_screen: row.get("locked_screen")?,
                updated_at: row.get("updated_at")?,
            })
        });
        match result {
            Ok(p) => Ok(Some(p)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// Set (upsert) the profile for a terminal.
    ///
    /// If a profile already exists, it is replaced; otherwise a new
    /// row is inserted.
    pub fn set_terminal_profile(
        &self,
        terminal_id: &str,
        profile_type: &str,
        locked_screen: Option<&str>,
    ) -> Result<(), CoreError> {
        // terminal_id keys the row and locked_screen names a screen
        // verbatim, so classify both before the existence check and the
        // profile_type vocabulary: a padded/blank/control spelling can
        // never match what it almost names. `profile_type` itself is
        // already an exact vocabulary match below.
        classify_identity(terminal_id).map_err(|_| CoreError::Validation {
            field: "terminal_id",
            message: "terminal_id must not be empty or contain whitespace/control characters"
                .into(),
        })?;
        if let Some(locked_screen) = locked_screen {
            classify_identity(locked_screen).map_err(|_| CoreError::Validation {
                field: "locked_screen",
                message: "locked_screen must not be empty or contain whitespace/control characters"
                    .into(),
            })?;
        }
        // Verify the terminal exists.
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM terminals WHERE id = ?1",
            params![terminal_id],
            |row| row.get(0),
        )?;

        if count == 0 {
            return Err(CoreError::NotFound {
                entity: "terminal",
                id: terminal_id.to_owned(),
            });
        }

        // MSL-52: the vocabulary is the schema's CHECK, and until this guard it was
        // the ONLY thing enforcing it — the bridge checks non-emptiness only
        // (`crates/kasirmu-bridge/src/terminals.rs:697`) and the UI types the field as
        // a bare `string`, so an unknown value surfaced as a raw
        // `CHECK constraint failed` naming no field.
        // The front-end branches on `profileType === 'kds_kiosk'`
        // (`useTerminalProfile.ts:86`), so the vocabulary is a real contract, and
        // one lookup names the reject instead of leaking a storage fault.
        const PROFILE_TYPES: [&str; 4] = [
            "counter_pos",
            "kds_kiosk",
            "customer_display",
            "unrestricted",
        ];
        if !PROFILE_TYPES.contains(&profile_type) {
            return Err(CoreError::Validation {
                field: "profile_type",
                message: format!(
                    "profile_type must be one of {PROFILE_TYPES:?}, got {profile_type:?}"
                ),
            });
        }

        self.conn.execute(
            "INSERT INTO terminal_profiles (terminal_id, profile_type, locked_screen, updated_at)
             VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             ON CONFLICT(terminal_id) DO UPDATE SET
                profile_type = excluded.profile_type,
                locked_screen = excluded.locked_screen,
                updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
            params![terminal_id, profile_type, locked_screen],
        )?;
        Ok(())
    }

    /// Delete a terminal's profile row.
    pub fn delete_terminal_profile(&self, terminal_id: &str) -> Result<(), CoreError> {
        let affected = self.conn.execute(
            "DELETE FROM terminal_profiles WHERE terminal_id = ?1",
            params![terminal_id],
        )?;
        if affected == 0 {
            return Err(CoreError::NotFound {
                entity: "terminal_profile",
                id: terminal_id.to_owned(),
            });
        }
        self.persist_over_quota_markers()?;
        Ok(())
    }

    /// List all terminal profiles.
    pub fn list_terminal_profiles(&self) -> Result<Vec<TerminalProfile>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT terminal_id, profile_type, locked_screen, updated_at
             FROM terminal_profiles ORDER BY terminal_id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(TerminalProfile {
                terminal_id: row.get("terminal_id")?,
                profile_type: row.get("profile_type")?,
                locked_screen: row.get("locked_screen")?,
                updated_at: row.get("updated_at")?,
            })
        })?;
        rows.map(|r| Ok(r?)).collect()
    }
}

#[cfg(test)]
#[path = "terminal_profiles_tests.rs"]
mod tests;
