//! Per-user display preferences — card size, font size, theme, locale, etc.
//!
//! Preferences are stored as key-value pairs in the `user_preferences` table,
//! scoped by `user_id`. Each staff member can have their own settings that
//! persist across sessions and terminals.

use std::collections::HashMap;

use rusqlite::Connection;

use crate::error::CoreError;

/// Key-value user preferences stored in the `user_preferences` table.
///
/// Each row is scoped by `user_id` so every staff member can have their
/// own display preferences (card size, font size, etc.) that persist
/// across sessions and terminals.
pub struct UserPreferences;

/// Largest preference batch one `set_batch` call may carry. The biggest
/// legitimate UI batch is the restaurant receipt save (14 keys); every
/// other caller sends six or fewer.
pub const MAX_PREFERENCE_BATCH_COUNT: usize = 64;

/// Longest preference key, in bytes. Legitimate keys are short
/// identifiers (longest today: `resto_rcpt_thousands_sep`, 24 bytes).
pub const MAX_PREFERENCE_KEY_BYTES: usize = 128;

/// Largest single preference value, in bytes. The biggest legitimate
/// value is the restaurant receipt logo, a data URL for an image the
/// UI caps at 2 MiB (~2.8 MB base64-encoded).
pub const MAX_PREFERENCE_VALUE_BYTES: usize = 4 * 1024 * 1024;

/// Largest whole batch, in bytes of keys plus values. Count and
/// per-value caps alone would still allow 64 x 4 MiB in one call.
pub const MAX_PREFERENCE_BATCH_BYTES: usize = 8 * 1024 * 1024;

impl UserPreferences {
    /// Load every preference for a user as a `(key, value)` map.
    pub fn get_all(conn: &Connection, user_id: &str) -> Result<HashMap<String, String>, CoreError> {
        let mut stmt = conn.prepare_cached(
            "SELECT pref_key, pref_value FROM user_preferences WHERE user_id = ?1",
        )?;
        let rows = stmt.query_map([user_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        let mut map = HashMap::new();
        for row in rows {
            let (k, v) = row?;
            map.insert(k, v);
        }
        Ok(map)
    }

    /// Upsert multiple preferences for a user inside a single transaction.
    ///
    /// The batch is refused whole (nothing written) when it exceeds
    /// [`MAX_PREFERENCE_BATCH_COUNT`], carries an empty or overlong key
    /// ([`MAX_PREFERENCE_KEY_BYTES`]), an oversize value
    /// ([`MAX_PREFERENCE_VALUE_BYTES`]), or more than
    /// [`MAX_PREFERENCE_BATCH_BYTES`] in total. The door is own-user
    /// only, so the caps bound what one session can write into its own
    /// rows rather than guarding another user's data.
    pub fn set_batch(
        conn: &Connection,
        user_id: &str,
        prefs: &[(String, String)],
    ) -> Result<(), CoreError> {
        let refuse = |message: String| CoreError::Validation {
            field: "user_preferences",
            message,
        };
        if prefs.len() > MAX_PREFERENCE_BATCH_COUNT {
            return Err(refuse(format!(
                "batch of {} preferences exceeds the {MAX_PREFERENCE_BATCH_COUNT} cap",
                prefs.len()
            )));
        }
        let mut total_bytes = 0usize;
        for (key, value) in prefs {
            if key.is_empty() || key.len() > MAX_PREFERENCE_KEY_BYTES {
                return Err(refuse(format!(
                    "preference key must be 1..={MAX_PREFERENCE_KEY_BYTES} bytes"
                )));
            }
            if value.len() > MAX_PREFERENCE_VALUE_BYTES {
                return Err(refuse(format!(
                    "preference value for {key} exceeds the {MAX_PREFERENCE_VALUE_BYTES} byte cap"
                )));
            }
            total_bytes = total_bytes.saturating_add(key.len() + value.len());
            if total_bytes > MAX_PREFERENCE_BATCH_BYTES {
                return Err(refuse(format!(
                    "batch exceeds the {MAX_PREFERENCE_BATCH_BYTES} byte cap"
                )));
            }
        }
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO user_preferences (user_id, pref_key, pref_value, updated_at)
                 VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
                 ON CONFLICT(user_id, pref_key)
                 DO UPDATE SET pref_value = excluded.pref_value,
                               updated_at  = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')",
            )?;
            for (key, value) in prefs {
                stmt.execute(rusqlite::params![user_id, key, value])?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}

#[cfg(test)]
#[path = "user_preferences_tests.rs"]
mod tests;
