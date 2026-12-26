//! Staff DTO re-export shim: the wire types live in
//! `foundation::staff_dto`; this module keeps
//! `kasirmu_bridge::staff::dto::*` resolving. [`BootstrapOwnerResult`]
//! stays here because it carries the platform `LoginSession`, which
//! foundation cannot name.

use serde::Serialize;

pub use foundation::staff_dto::*;

/// Result of a successful owner bootstrap — returns a login session
/// so the front-end can auto-login immediately.
#[derive(Debug, Serialize, specta::Type)]
pub struct BootstrapOwnerResult {
    /// LoginSession dto.
    pub session: kasirmu_core::auth::LoginSession,
    /// Short-lived picker ticket (audit-open-findings residual).
    ///
    /// The pre-session `list_workspaces` / `list_workspace_screens`
    /// commands verify this ticket and resolve the caller REAL role
    /// from the database — caller-supplied `role_id` / `user_id` are
    /// never trusted for the workspace picker.
    pub picker_ticket: String,
}
