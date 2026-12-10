//! Primary-location replication from the global identity DB into a store DB.
//!
//! THE DEFECT THIS EXISTS FOR (LOC-01, measured 2026-12-10 -- the fourth seam
//! of the F14a/TAX-01 family, and the one whose damage is not cosmetic).
//!
//! The setup wizard provisions the merchant location in the GLOBAL identity
//! database: `provision_device` step 3 inserts `locations(id, name, currency,
//! timezone, is_primary)` with the wizard answers, and step 6 records that id
//! on the `provisioning` row. Every store-scoped reader reads the STORE
//! database instead, and a store DB is created by `open_store` and baselined by
//! `seed_provisioned_baseline`, which writes exactly one location row:
//!
//! ```text
//! id 'default', name 'Default Store', is_primary 1
//! currency 'USD' and timezone 'UTC' -- the schema column defaults, not a copy
//! ```
//!
//! Nothing copied the wizard location between the two databases, so every
//! fresh install kept `Default Store` / `USD` / `UTC`:
//!
//! - `Store::tz_modifier` (in `kasirmu-core`, named rather than linked: this crate does not depend on it) resolves the reporting day from `locations.timezone`
//!   on the STORE connection. The baseline row says `UTC`, which parses cleanly
//!   as `+00:00`, so `daily_revenue`, the analytics staff series, the shift
//!   hourly labels, the popularity trend and menu engineering all bucket a
//!   Jakarta store seven hours off -- silently, because only an UNRESOLVABLE
//!   offset is logged;
//! - `get_primary_location_scoped` returned the baseline row, so the UI hook
//!   `useStoreTimezone` anchored every "today"/"last N days" window to UTC as
//!   well: UI and backend agreed with each other and both disagreed with the
//!   merchant;
//! - the Regional settings card showed `UTC`/`USD` on an install the wizard had
//!   just described as "Set up in IDR (Asia/Jakarta)";
//! - `list_locations_scoped` listed `Default Store` instead of the name the
//!   merchant typed.
//!
//! WHY HERE. Same seam as the catalog, tax and currency seeders beside this
//! file: at provisioning time the store DB does not exist and its id is not
//! known -- `open_store` creates it inside `create_session`, which is therefore
//! the earliest moment a store DB exists.
//!
//! WHY EVERY MODE, UNLIKE THE TAX SEEDER. A linked terminal licence snapshot
//! carries products, tax rates and users; it carries no locations
//! (`SnapshotPayload` in `platform/sync/src/transport.rs`), so a linked store
//! has exactly the same baseline row and the same wrong business day.
//!
//! WHY THE BASELINE-SENTINEL GUARD. A store location row is the operator once
//! they touch it: renaming it, adding a second branch, or setting a timezone
//! through Settings must survive every later login. The seed applies only while
//! the row is STILL the untouched baseline -- one location, id `default`, and
//! the exact literal `Default Store` with the `USD`/`UTC` column defaults -- and
//! then only fills what it can prove nobody chose. Anything else is a
//! deliberate configuration and is left alone.
//!
//! The copy is idempotent: the guard stops matching after the first successful
//! write, so later logins do nothing.

use crate::error::PlatformError;
use rusqlite::Connection;

/// The baseline location id and name `seed_provisioned_baseline` writes.
const BASELINE_LOCATION_ID: &str = "default";
const BASELINE_LOCATION_NAME: &str = "Default Store";
/// The `locations` column defaults the baseline row inherits (init.sql).
const BASELINE_LOCATION_CURRENCY: &str = "USD";
const BASELINE_LOCATION_TIMEZONE: &str = "UTC";

/// Copy the provisioned primary location from the global DB into a store DB.
///
/// `terminal_id` selects the wizard location through the `provisioning` row, so
/// a terminal bound to a location that is not flagged primary still seeds the
/// location it actually trades from.
///
/// Returns `Ok(true)` when the store baseline row was filled. Every `Ok(false)`
/// is a deliberate non-action, never an error:
/// - the installed terminal has no provisioning row, or it names no location,
/// - the global location row is missing or its name is blank,
/// - the store holds anything other than exactly one location,
/// - the store location is no longer the untouched baseline.
///
/// # Errors
///
/// Returns [`PlatformError`] when a read or the write fails. The caller treats
/// that as non-fatal (a session must not be lost to a seed), but the failure is
/// surfaced so it is logged rather than swallowed.
pub fn ensure_primary_location_in_store(
    global: &Connection,
    store: &Connection,
    terminal_id: &str,
) -> Result<bool, PlatformError> {
    let terminal = terminal_id.trim();
    if terminal.is_empty() {
        return Ok(false);
    }

    // Which location did the wizard create for THIS terminal? Read through the
    // provisioning row rather than "the primary location": the identity DB can
    // legitimately hold a second location (a second terminal shares its
    // merchant primary), so the row bound to the terminal is the only
    // unambiguous answer.
    let location_id: Option<String> = match global.query_row(
        "SELECT location_id FROM provisioning WHERE terminal_id = ?1",
        [terminal],
        |r| r.get(0),
    ) {
        Ok(id) => id,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(false),
        Err(e) => {
            return Err(PlatformError::Internal(format!(
                "reading provisioning.location_id for {terminal}: {e}"
            )));
        }
    };
    let Some(location_id) = location_id else {
        return Ok(false);
    };
    let (name, currency, timezone): (String, String, String) = match global.query_row(
        "SELECT name, currency, timezone FROM locations WHERE id = ?1",
        [&location_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ) {
        Ok(row) => row,
        Err(rusqlite::Error::QueryReturnedNoRows) => return Ok(false),
        Err(e) => {
            return Err(PlatformError::Internal(format!(
                "reading the provisioned location {location_id}: {e}"
            )));
        }
    };
    let name = name.trim();
    if name.is_empty() {
        // Provisioning refuses a blank name, but a damaged row must not seed
        // one into a store.
        return Ok(false);
    }

    // The store side: exactly one location, still the baseline row.
    let count: i64 = store
        .query_row("SELECT COUNT(*) FROM locations", [], |r| r.get(0))
        .map_err(|e| PlatformError::Internal(format!("counting store locations: {e}")))?;
    if count != 1 {
        return Ok(false);
    }
    let baseline: Option<(String, String, String)> = match store.query_row(
        "SELECT name, currency, timezone FROM locations WHERE id = ?1",
        [BASELINE_LOCATION_ID],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    ) {
        Ok(row) => Some(row),
        Err(rusqlite::Error::QueryReturnedNoRows) => None,
        Err(e) => {
            return Err(PlatformError::Internal(format!(
                "reading the store primary location: {e}"
            )));
        }
    };
    let Some((store_name, store_currency, store_timezone)) = baseline else {
        return Ok(false);
    };
    if store_name != BASELINE_LOCATION_NAME
        || store_currency != BASELINE_LOCATION_CURRENCY
        || store_timezone != BASELINE_LOCATION_TIMEZONE
    {
        return Ok(false);
    }

    // A blank wizard value is not an answer: keep the column default rather
    // than writing a blank a later read would have to interpret. The WHERE
    // clause repeats the sentinel so a concurrent login cannot seed twice.
    let currency = currency.trim();
    let timezone = timezone.trim();
    let rows = store
        .execute(
            "UPDATE locations
                SET name = ?1,
                    currency = CASE WHEN ?2 = '' THEN currency ELSE ?2 END,
                    timezone = CASE WHEN ?3 = '' THEN timezone ELSE ?3 END,
                    updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
              WHERE id = 'default'
                AND name = 'Default Store'
                AND currency = 'USD'
                AND timezone = 'UTC'",
            rusqlite::params![name, currency, timezone],
        )
        .map_err(|e| PlatformError::Internal(format!("seeding the store primary location: {e}")))?;
    Ok(rows == 1)
}

#[cfg(test)]
#[path = "starter_location_tests.rs"]
mod tests;
