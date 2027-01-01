/*
last audited 25-07-26 by RSA-Agent (modules-purchasing slice A: lib deep read)
crate: modules-purchasing | status: SAFE | lint: CLEAN
findings: clean documented STUB — kernel registration + inventory dependency only; promotion path to repository/service documented; PurchaseOrders feature flag gates the capability separately from module start; sibling tests file per convention
next: none (migrate supplier/PO logic when built) | perf: N/A
*/

//! Purchasing Module — suppliers, purchase orders, and goods receipt.
//!
//! Owns the inbound side of stock: supplier records, purchase orders,
//! partial/full goods receipt, and the cost updates a receipt implies.
//!
//! Key types: [`PurchasingModule`] (kernel lifecycle), [`PurchasingError`].
//!
//! ## Promotion status
//!
//! Promoted 2026-12-31: the supplier / purchase-order command DTOs and
//! pure `&Connection` bodies moved here from `kasirmu-bridge`
//! ([`commands`]). The bridge keeps the session/permission doors and
//! the error-arm rebuild; nothing here resolves a session or checks a
//! permission, so callers must gate first. Supplier/PO tables and
//! queries stay in `kasirmu-core` below this module. The
//! `purchase-orders` feature flag
//! (`kasirmu_core::features::Feature::PurchaseOrders`) gates the
//! capability separately from module start.
//!
//! Remaining promotion path — see `modules/README.md`:
//! 1. Move supplier/PO tables and queries into `repository.rs`.
//! 2. Subscribe to `stock.adjusted` / emit `purchase.received` in `on_load`.

#![deny(unsafe_code)]

pub mod commands;
pub mod error;

pub use error::PurchasingError;

use foundation::contracts::{Module, ModuleId, ModuleResult};
use tracing::info;

/// Stable module id, matching the `id` field in `manifest.json`.
pub const MODULE_ID: ModuleId = "purchasing";

/// The Purchasing module.
///
/// Implements [`Module`] so the kernel can order it after `inventory`
/// during load/start and before it during shutdown.
#[derive(Debug, Default)]
pub struct PurchasingModule;

impl PurchasingModule {
    /// Create a new `PurchasingModule`.
    pub fn new() -> Self {
        Self
    }
}

impl Module for PurchasingModule {
    fn id(&self) -> ModuleId {
        MODULE_ID
    }

    fn dependencies(&self) -> &'static [ModuleId] {
        // Receiving stock writes inventory levels, so inventory must be
        // loaded and started first.
        &["inventory"]
    }

    fn on_load(&mut self) -> ModuleResult {
        info!("purchasing module: on_load (no event handlers registered yet)");
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        info!("purchasing module: on_start");
        Ok(())
    }

    fn on_stop(&mut self) -> ModuleResult {
        info!("purchasing module: on_stop");
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
