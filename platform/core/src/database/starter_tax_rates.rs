//! Starter tax-rate replication from the global identity DB into a store DB.
//!
//! THE DEFECT THIS EXISTS FOR (the same seam as `starter_catalog`, measured
//! 2026-12-10). `provision_device` step 5c writes the wizard tax preset --
//! `PPN 11%`, the `ppn11_service5` pair, or the 0% Non-PKP row -- into the
//! GLOBAL identity DB. The POS computes tax from the STORE DB
//! (`compute_sale_tax_for_location` -> `sales_tax` -> `get_default_tax_rate`),
//! and nothing copied `tax_rates` between the two. A fresh LOCAL install whose
//! wizard promised PPN 11% held one global rate and zero store rates, so every
//! completed sale was stamped `tax_total = 0` while the merchant collected the
//! tax they owe the state.
//!
//! WHY HERE. Identical reason to the catalog: at provisioning time the store DB
//! does not exist and its id is not known -- `open_store` is what creates it,
//! and `store_id` is a caller-supplied argument of `create_session`. This runs
//! from `create_session`, immediately after `open_store`, which is the earliest
//! moment a store DB exists.
//!
//! WHY LOCAL-MODE ONLY. A `linked` terminal receives the licence snapshot,
//! whose importer upserts the tenant authoritative `tax_rates` BY ID and never
//! deletes (`platform/sync` -> `import_snapshot`). Seeding the wizard preset
//! beside those rows would leave TWO `is_default = 1` rows, and
//! `get_default_tax_rate` has no ORDER BY, so the rate a sale applied would be
//! arbitrary. A linked terminal therefore gets nothing from this module; its
//! tax config is the snapshot. (A linked terminal that has never synced still
//! sells untaxed -- recorded as a follow-up rather than silently mixed in
//! here, because the fix for it is a sync ordering problem, not a copy.)
//!
//! WHY THE EMPTY-STORE GUARD. The same rule as the catalog: a store that
//! already holds a tax rate has been configured by the operator, and a
//! deliberate deletion must stay deleted. Only a store with NO `tax_rates` rows
//! at all is a fresh install.
//!
//! It runs once per store and is idempotent: one transaction, `ON CONFLICT (id)
//! DO NOTHING`, and the empty-store guard short-circuits every later login.

use crate::error::PlatformError;
use rusqlite::{Connection, OptionalExtension, params};

/// One `tax_rates` row copied from the global DB into a store DB.
struct PresetTaxRate {
    id: String,
    name: String,
    rate_bps: i64,
    is_default: i64,
    is_inclusive: i64,
    created_at: String,
    updated_at: String,
    tenant_id: String,
}

/// Copy the provisioned tax preset from the global DB into a store DB.
///
/// Returns the number of `tax_rates` rows inserted. Every `Ok(0)` is a
/// deliberate non-action, never an error:
/// - `terminal_id` is empty (unprovisioned caller, or a test harness),
/// - the terminal has no `provisioning` row,
/// - the install is `linked`, whose tax rates come from the licence snapshot,
/// - the store already holds at least one tax rate (the operator config),
/// - the global DB holds no unscoped tax rate to copy.
///
/// `terminal_id` is `provisioning.terminal_id` -- the device id the wizard
/// provisioned -- and decides the mode. The lookup is a read of reference data,
/// so a caller-supplied id cannot gain authority through it.
///
/// # Errors
///
/// Returns [`PlatformError`] when a read or the store transaction fails. The
/// caller treats that as non-fatal (a session must not be lost to a seed), but
/// the failure is surfaced so it is logged rather than swallowed.
pub fn ensure_starter_tax_rates_in_store(
    global: &Connection,
    store: &Connection,
    terminal_id: &str,
) -> Result<usize, PlatformError> {
    if terminal_id.is_empty() {
        return Ok(0);
    }

    let mode: Option<String> = global
        .query_row(
            "SELECT mode FROM provisioning WHERE terminal_id = ?1",
            [terminal_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| PlatformError::Internal(format!("reading provisioning mode: {e}")))?;
    if mode.as_deref() != Some("local") {
        return Ok(0);
    }

    let existing: i64 = store
        .query_row("SELECT COUNT(*) FROM tax_rates", [], |r| r.get(0))
        .map_err(|e| PlatformError::Internal(format!("counting store tax rates: {e}")))?;
    if existing > 0 {
        return Ok(0);
    }

    let rows = read_global_tax_rates(global)?;
    if rows.is_empty() {
        return Ok(0);
    }

    let tx = store
        .unchecked_transaction()
        .map_err(|e| PlatformError::Internal(format!("store db transaction: {e}")))?;
    let mut inserted = 0usize;
    for row in &rows {
        tx.execute(
            "INSERT INTO tax_rates
                 (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at, tenant_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO NOTHING",
            params![
                row.id,
                row.name,
                row.rate_bps,
                row.is_default,
                row.is_inclusive,
                row.created_at,
                row.updated_at,
                row.tenant_id,
            ],
        )
        .map_err(|e| PlatformError::Internal(format!("store db tax rate insert: {e}")))?;
        inserted += 1;
    }
    tx.commit()
        .map_err(|e| PlatformError::Internal(format!("store db commit: {e}")))?;
    Ok(inserted)
}

/// Read the tax rates provisioning wrote, which are the UNSCOPED rows.
///
/// Scoped authoring (`20260926_tax_rate_scoped_authoring`) gives a rate an
/// optional `legal_entity_id` or `location_id`, and provisioning never sets
/// either -- it seeds the tenant-wide default. Copying a scoped row would also
/// need its entity or location to exist in the store DB, which a fresh store
/// does not guarantee, so the filter is both correct and FK-safe.
fn read_global_tax_rates(global: &Connection) -> Result<Vec<PresetTaxRate>, PlatformError> {
    let mut stmt = global
        .prepare(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at, tenant_id
             FROM tax_rates
             WHERE legal_entity_id IS NULL AND location_id IS NULL
             ORDER BY id",
        )
        .map_err(|e| PlatformError::Internal(format!("preparing tax rate read: {e}")))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(PresetTaxRate {
                id: r.get(0)?,
                name: r.get(1)?,
                rate_bps: r.get(2)?,
                is_default: r.get(3)?,
                is_inclusive: r.get(4)?,
                created_at: r.get(5)?,
                updated_at: r.get(6)?,
                tenant_id: r.get(7)?,
            })
        })
        .map_err(|e| PlatformError::Internal(format!("reading tax rates: {e}")))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| PlatformError::Internal(format!("mapping tax rates: {e}")))?);
    }
    Ok(out)
}
#[cfg(test)]
#[path = "starter_tax_rates_tests.rs"]
mod tests;
