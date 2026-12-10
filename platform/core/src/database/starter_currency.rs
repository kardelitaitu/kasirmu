//! Default-currency replication from the global identity DB into a store DB.
//!
//! THE DEFECT THIS EXISTS FOR (CUR-01, measured 2026-12-10 -- the third and
//! last seam of the F14a/TAX-01 family). The setup wizard writes the merchant
//! DEFAULT CURRENCY into the GLOBAL identity DB (write_provisioning_settings
//! -> Settings::set_default_currency). Every store-scoped reader reads the
//! STORE DB instead, and a store DB is created empty by open_store with no
//! settings rows at all. A fresh install therefore lost the merchant answer:
//!
//! - get_store_settings_scoped filled the General card with a hardcoded IDR,
//!   whatever the wizard had asked;
//! - the receipt renderer's digit grouping only dots a value it can see is
//!   IDR, so an IDR merchant (the default!) got Rp15000 on paper while the
//!   on-screen preview showed Rp 15.000;
//! - the receivables and payables aging reports labelled themselves IDR;
//! - start_sale_scoped fell back to USD when its caller passed no currency.
//!
//! WHY HERE. Identical to the catalog and the tax seeder: at provisioning time
//! the store DB does not exist -- open_store creates it and store_id is a
//! caller-supplied argument of create_session. This runs from create_session,
//! immediately after open_store, the earliest moment a store DB exists.
//!
//! WHY EVERY MODE, UNLIKE THE TAX SEEDER. A linked terminal's licence snapshot
//! carries products, tax rates and users; it carries NO settings
//! (SnapshotPayload in platform/sync/src/transport.rs). A linked store without
//! this seed therefore has exactly the same hardcoded fallbacks as a local one,
//! so the copy is not gated on provisioning.mode.
//!
//! WHY THE CONFIGURED-STORE GUARD. A store whose currency the operator has
//! already set is configured: a later login must not overwrite it, or every
//! restart would undo a Settings save. Only a store with NO value, or with a
//! blank one left by an abandoned write, is a fresh install.
//!
//! The copy is idempotent -- the guard short-circuits every later login -- and
//! it writes the same key the typed setter writes, which also removes the
//! legacy store.default_currency key.

use crate::error::PlatformError;
use crate::settings::Settings;
use rusqlite::Connection;

/// Copy the provisioned default currency from the global DB into a store DB.
///
/// Returns true when a value was written. Every Ok(false) is a deliberate
/// non-action, never an error:
/// - the global DB holds no default currency (an unprovisioned install),
/// - the value is blank,
/// - the store already holds a non-blank default currency.
///
/// The global value is copied verbatim (trimmed). It was validated when the
/// wizard wrote it -- provision_device parses it as a kasirmu_core::Currency
/// before storing -- and the global identity DB is the merchant authority for
/// it, so this module does not restate an ISO allow-list of its own.
///
/// # Errors
///
/// Returns [PlatformError] when a read or the write fails. The caller treats
/// that as non-fatal (a session must not be lost to a seed), but the failure is
/// surfaced so it is logged rather than swallowed.
pub fn ensure_default_currency_in_store(
    global: &Connection,
    store: &Connection,
) -> Result<bool, PlatformError> {
    let Some(provisioned) = Settings::get_default_currency(global)? else {
        return Ok(false);
    };
    let code = provisioned.trim();
    if code.is_empty() {
        return Ok(false);
    }

    match Settings::get_default_currency(store)? {
        Some(current) if !current.trim().is_empty() => return Ok(false),
        _ => {}
    }

    Settings::set_default_currency(store, code)?;
    Ok(true)
}

#[cfg(test)]
#[path = "starter_currency_tests.rs"]
mod tests;
