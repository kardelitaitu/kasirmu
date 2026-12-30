/*
last audited 25-07-26 by RSA-Agent (modules-kitchen slice A: lib deep read)
crate: modules-kitchen | status: SAFE | lint: CLEAN
findings: clean documented STUB — kernel registration + sales/terminal dependencies; promotion path covers ticket tables, order.fired event subscription (tickets created by event, not direct call), and the SLA timer lifecycle (spawned in on_start, cancelled in on_stop so a stopped module leaves no live timer); documents existing runtime coupling (kasirmu_core features disable guard for kitchen-display while KDS tickets are open) that should consult this module on promotion; kitchen-display and table-management flags depend on restaurant; sibling tests per convention
next: none (promote KDS ticket state when built) | perf: N/A
*/

//! Kitchen Module — order firing, KDS tickets, and prep routing.
//!
//! Owns the restaurant back-of-house flow: firing an order to a station,
//! the KDS ticket queue and bump, course and table routing, and prep SLA
//! tracking for overdue escalation.
//!
//! Key types: [`KitchenModule`] (kernel lifecycle), [`KitchenError`].
//!
//! ## Promotion status
//!
//! Promoted 2026-12-30: the KDS service layer moved here from
//! `kasirmu-bridge` — runtime-plan routing ([`runtime_plan`]), chit
//! printing ([`chit`]), order reads/writes ([`orders`]), devices
//! ([`devices`]) and routing rules ([`routing`]). The bridge keeps the
//! session/permission doors, the UI events and the error-arm rebuild;
//! nothing here resolves a session or checks a permission, so callers
//! must gate first. Ticket tables and the pure 3-phase router stay in
//! `kasirmu-core` below this module.
//!
//! Remaining promotion path — see `modules/README.md`:
//! 1. Subscribe to `order.fired` in `on_load` so tickets are created by
//!    event rather than by a direct call from the POS screen.
//! 2. Move the overdue/SLA escalation timer into `on_start`, and cancel it
//!    in `on_stop` so a stopped module leaves no live timer behind.
//! 3. Repoint the `kitchen-display` disable guard in
//!    `kasirmu_core::features` at this module (it still counts open
//!    tickets in the core tables directly).

#![deny(unsafe_code)]

pub mod chit;
pub mod devices;
pub mod error;
pub mod orders;
pub mod routing;
pub mod runtime_plan;

pub use error::KitchenError;

use foundation::contracts::{Module, ModuleId, ModuleResult};
use tracing::info;

/// Stable module id, matching the `id` field in `manifest.json`.
pub const MODULE_ID: ModuleId = "kitchen";

/// The Kitchen module.
///
/// Implements [`Module`] so the kernel can order it after `sales` and
/// `terminal` during load/start and before them during shutdown.
#[derive(Debug, Default)]
pub struct KitchenModule;

impl KitchenModule {
    /// Create a new `KitchenModule`.
    pub fn new() -> Self {
        Self
    }
}

impl Module for KitchenModule {
    fn id(&self) -> ModuleId {
        MODULE_ID
    }

    fn dependencies(&self) -> &'static [ModuleId] {
        // Tickets originate from fired sales orders, and station routing is
        // per-terminal.
        &["sales", "terminal"]
    }

    fn on_load(&mut self) -> ModuleResult {
        info!("kitchen module: on_load (no event handlers registered yet)");
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        info!("kitchen module: on_start (no SLA timer spawned yet)");
        Ok(())
    }

    fn on_stop(&mut self) -> ModuleResult {
        info!("kitchen module: on_stop");
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
