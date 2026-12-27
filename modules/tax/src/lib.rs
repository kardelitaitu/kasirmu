/*
last audited 25-07-26 by RSA-Agent (modules-tax slice A: lib re-verify)
crate: modules-tax | status: SAFE | lint: CLEAN
findings: clean Module registration layer; unwraps test-only; previous 19-07 stamp replaced per campaign convention
next: none | perf: N/A
*/

//! Tax Module — tax rate configuration and management.
//!
//! This module owns the tax vertical: tax rate CRUD, product and
//! category tax assignments, and tax calculation helpers.
//!
//! ## Current state
//!
//! The TaxModule implements the [`Module`] trait and is registered
//! with the kernel during application startup. The canonical domain
//! types (`TaxRate`, `RoundingMode`) live in `foundation` (ADR-61 /
//! C26) and are re-exported here and by `kasirmu-core`
//! (`crates/kasirmu-core/src/tax_rate.rs`). The tax-rate command DTOs
//! and pure command bodies live in [`commands`] (moved from
//! `kasirmu-bridge`, 2026-12-28) and are the runtime path behind the
//! bridge's session-scoped doors; the remaining implementation layers
//! stay in their original locations:
//!
//! - Backend store: `crates/kasirmu-core/src/db/tax.rs`
//! - Scoped doors: `crates/kasirmu-bridge/src/tax.rs`, shells in `apps/*/src/commands/tax.rs`
//! - Frontend: `ui/src/features/tax/`
//! - API: `ui/src/api/tax.ts`
//! - Locale: `shared-ui/locales/tax.ftl`
//!
//! The boundary between this crate and the implementation layers is
//! pinned by the cross-layer contract tests in
//! `modules/tax/tests/boundary_contract.rs` (manifest registration ↔
//! type identity ↔ DB behaviour parity ↔ serde wire shape), so the
//! pieces cannot silently drift.
//!
//! ## Module manifest
//!
//! See `modules/tax/manifest.json` for the module metadata.

//! # Re-exports
//!
//! This module re-exports key tax domain types from `kasirmu-core` so that
//! consumers can access all tax-related types through a single crate:
//!
//! ```
//! # use modules_tax::{TaxModule, TaxRate};
//! ```

#![deny(unsafe_code)]

pub mod commands;
pub mod error;
pub mod models;
pub mod repository;
pub mod service;

pub use error::TaxError;

pub use models::{RoundingMode, TaxRate};
pub use repository::TaxRepository;
pub use service::TaxService;

use std::fmt::Debug;

use foundation::contracts::{Module, ModuleResult};
use tracing::info;

/// The Tax module.
///
/// Implements the [`Module`] trait to participate in the kernel
/// lifecycle. Currently acts as a registration and configuration
/// layer; the actual tax logic lives in the existing codebase
/// and will be migrated into this module in upcoming phases.
#[derive(Debug)]
pub struct TaxModule;

impl TaxModule {
    /// Create a new TaxModule instance.
    pub fn new() -> Self {
        Self
    }
}

impl Default for TaxModule {
    fn default() -> Self {
        Self::new()
    }
}

impl Module for TaxModule {
    fn id(&self) -> &'static str {
        "tax"
    }

    fn on_load(&mut self) -> ModuleResult {
        info!("tax module: on_load — validating configuration");
        // In future phases, this will:
        // 1. Register event handlers with the event bus
        // 2. Validate that the database has the required tables
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        info!("tax module: on_start — ready to manage tax rates");
        Ok(())
    }

    fn on_stop(&mut self) -> ModuleResult {
        info!("tax module: on_stop — cleaning up");
        Ok(())
    }
}

// ── Tests ─────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
