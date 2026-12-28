//! Topology Module — node-topology persistence, revision history,
//! Apply orchestration support, and terminal replication.
//!
//! This module owns the topology database layer: branch-scoped diagram
//! envelope and template persistence in the settings namespace
//! ([`persistence`]), the immutable `topology_revisions` history
//! ([`revisions`]), the semantic-validation mapping and Apply
//! fingerprint/ledger helpers ([`semantics`]), the Apply
//! cross-database recovery journal with workspace compensation, and
//! the terminal replication client ([`replication`], ADR-66:
//! transport abstraction, signature verification, watermark tracking
//! and atomic application of web-authored revisions).
//!
//! The session/permission doors, entitlement and quota gate order, and
//! the IPC wire shapes stay in `kasirmu-bridge`
//! (`kasirmu_bridge::topology::commands`), whose wrappers rebuild the
//! exact `BridgeError` arms from [`TopologyError`]. Callers of this
//! crate must gate first: nothing here resolves a session or checks a
//! permission.
//!
//! ## Module manifest
//!
//! See `modules/topology/manifest.json` for the module metadata. The
//! declared `settings` dependency is the settings namespace the diagram
//! envelope, templates, runtime plan, ledger and recovery journal live
//! in (owned by the settings vertical; reached through the
//! `kasirmu_core::Settings` facade plus one prefix-scoped key listing).

#![deny(unsafe_code)]

pub mod error;
pub mod model;
pub mod persistence;
pub mod replication;
pub mod revisions;
pub mod semantics;

#[cfg(test)]
pub(crate) mod testing;

pub use error::TopologyError;
pub use model::CreateInstanceRequest;

use foundation::contracts::{Module, ModuleId, ModuleResult};
use tracing::info;

/// Stable module id, matching the `id` field in `manifest.json`.
pub const MODULE_ID: ModuleId = "topology";

/// The Topology module.
///
/// Implements [`Module`] so the kernel can order it correctly during
/// load/start and shutdown. The lifecycle hooks only log: the domain
/// bodies are called directly by the bridge doors, and no event
/// handlers are registered yet.
#[derive(Debug, Default)]
pub struct TopologyModule;

impl TopologyModule {
    /// Create a new `TopologyModule`.
    pub fn new() -> Self {
        Self
    }
}

impl Module for TopologyModule {
    fn id(&self) -> ModuleId {
        MODULE_ID
    }

    fn dependencies(&self) -> &'static [ModuleId] {
        // Must match `dependencies` in manifest.json — asserted by a test.
        &["settings"]
    }

    fn on_load(&mut self) -> ModuleResult {
        info!("topology module: on_load — validating configuration");
        Ok(())
    }

    fn on_start(&mut self) -> ModuleResult {
        info!("topology module: on_start — ready for topology operations");
        Ok(())
    }

    fn on_stop(&mut self) -> ModuleResult {
        info!("topology module: on_stop — cleaning up");
        Ok(())
    }
}

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
