/*
last audited 25-07-26 by RSA-Agent (modules-tax slice A: repository verified)
crate: modules-tax | status: SAFE | lint: CLEAN
findings: clean — TAX-03 soft-delete honoured at the module boundary with cross-layer parity test (modules/tax/tests/boundary_contract.rs); parameterized SQL
next: none | perf: N/A
*/
//! Tax Repository — database persistence layer for tax configuration.

use crate::error::TaxError;
use crate::models::TaxRate;
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::Connection;

/// The tax module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("tax");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for tax rates.
///
/// Phase 3 P3.2: reaches the database through a [`NamespacedStore`] scoped to
/// the `tax` namespace rather than a bare `&Connection`, so every statement is
/// checked against `modules/ownership.json` before it runs. `tax` owns
/// `tax_rates` and declares no foreign read, so its embedded manifest
/// (Phase 4 P4.1) yields no grant.
pub struct TaxRepository<'a> {
    ns: NamespacedStore<'a>,
}

/// Project a stored boolean column exactly: only 0/1 are booleans.
/// Anything else (no schema CHECK stops a corrupt or foreign writer
/// storing 2/-1) refuses instead of projecting as true via `!= 0` —
/// `is_inclusive` decides whether tax is extracted from or added to
/// the price, so a silent true would reprice sales.
fn exact_bool(field: &'static str, value: i64) -> Result<bool, TaxError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        bad => Err(TaxError::validation(field, format!("0 or 1, got {bad}"))),
    }
}

/// Project a stored rate exactly: only the authoring bound
/// `0..=MAX_TAX_RATE_BPS` (TAX-04) is a rate. The schema CHECK
/// floors the column at 0 but caps nothing, so a foreign or sync
/// writer can store an extreme positive rate constraint-clean,
/// and a negative rate arrives via tampered/restored material.
/// Vending either would hand a consumer a rate the authoring door
/// rejects — pricing from it charges tax nobody authored (or
/// negates it), the same repricing class [`exact_bool`] refuses
/// for the flag columns.
fn bounded_rate_bps(value: i64) -> Result<i64, TaxError> {
    if (0..=kasirmu_core::db::tax::MAX_TAX_RATE_BPS).contains(&value) {
        Ok(value)
    } else {
        Err(TaxError::validation(
            "rate_bps",
            format!(
                "0..={} bps, got {value}",
                kasirmu_core::db::tax::MAX_TAX_RATE_BPS
            ),
        ))
    }
}

/// Render a stored `is_active` value for a refusal message, whatever
/// storage class a tampered/restored row parked in the column.
fn shown_is_active(value: &rusqlite::types::Value) -> String {
    use rusqlite::types::Value;
    match value {
        Value::Null => "NULL".into(),
        Value::Integer(n) => n.to_string(),
        Value::Real(r) => r.to_string(),
        Value::Text(t) => format!("{t:?}"),
        Value::Blob(b) => format!("blob({} bytes)", b.len()),
    }
}

/// Project one stored row, or `None` for an archived rate.
///
/// `is_active` is projected exactly like the other flag columns:
/// only 0 (archived, hidden) and 1 (live) are booleans. Filtering
/// in SQL (`is_active = 1`) would treat a tampered/restored 2 or
/// -1 as archived, so a corrupt default rate would silently
/// vanish from every read and sales would fall back untaxed with
/// no error anywhere. The archived check runs before any other
/// column is read, so garbage parked on a retired row is never
/// projected and cannot block the live reads.
fn project_row(row: &rusqlite::Row<'_>) -> Result<Option<TaxRate>, TaxError> {
    // Read the flag as a storage-class value, not an i64: a TEXT,
    // REAL, or BLOB spelling survives the column affinity
    // unnormalised, and an i64 projection of it would surface an
    // opaque Db conversion error naming neither field nor rate,
    // where the integer spellings refuse as typed Validation.
    let is_active = match row.get::<_, rusqlite::types::Value>(7)? {
        rusqlite::types::Value::Integer(0) => false,
        rusqlite::types::Value::Integer(1) => true,
        other => {
            return Err(TaxError::validation(
                "is_active",
                format!("0 or 1, got {}", shown_is_active(&other)),
            ));
        }
    };
    if !is_active {
        return Ok(None);
    }
    Ok(Some(TaxRate {
        id: row.get(0)?,
        name: row.get(1)?,
        rate_bps: bounded_rate_bps(row.get(2)?)?,
        is_default: exact_bool("is_default", row.get(3)?)?,
        is_inclusive: exact_bool("is_inclusive", row.get(4)?)?,
        created_at: row.get(5)?,
        updated_at: row.get(6)?,
    }))
}

impl<'a> TaxRepository<'a> {
    /// Create a new `TaxRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve an active tax rate by ID.
    ///
    /// TAX-03: honours the `is_active` soft-delete flag exactly like
    /// `kasirmu_core::db::Store::get_tax_rate`, so archived (immutable) rates
    /// stay hidden through the module boundary too — projected exactly
    /// (see [`project_row`]), so a non-boolean stored flag refuses
    /// instead of hiding the rate. The cross-layer contract test
    /// `modules/tax/tests/boundary_contract.rs` pins this parity.
    pub fn get_tax_rate(&self, id: &str) -> Result<Option<TaxRate>, TaxError> {
        let rows = self.ns.own().query_try(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at,
                    is_active
             FROM tax_rates WHERE id = ?1",
            rusqlite::params![id],
            project_row,
        )?;
        Ok(rows.into_iter().next().flatten())
    }

    /// List all active tax rates, ordered by name with id breaking
    /// duplicate-name ties deterministically.
    ///
    /// TAX-03: honours the `is_active` soft-delete flag exactly like
    /// `kasirmu_core::db::Store::list_tax_rates` — archived (immutable) rates
    /// are filtered out so callers across the module boundary only ever
    /// see assignable rates, and a non-boolean stored flag refuses the
    /// whole listing instead of silently dropping that rate (see
    /// [`project_row`]). The cross-layer contract test
    /// `modules/tax/tests/boundary_contract.rs` pins this parity.
    pub fn list_tax_rates(&self) -> Result<Vec<TaxRate>, TaxError> {
        let rows = self.ns.own().query_try(
            "SELECT id, name, rate_bps, is_default, is_inclusive, created_at, updated_at,
                    is_active
             FROM tax_rates ORDER BY name, id",
            [],
            project_row,
        )?;
        Ok(rows.into_iter().flatten().collect())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
