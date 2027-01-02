//! Workspace wire/row types: type and instance rows, navigation
//! screens, the resolved workspace DTO sent to the frontend, and the
//! create-instance argument set.
//!
//! Pure data shapes only: the SQL that fills them lives in
//! `kasirmu_core::db::workspaces`, which re-exports these types so its
//! public paths are unchanged. The workspace-type key constants these
//! rows carry live in [`crate::workspace_type`].

use serde::Serialize;

// ── Legacy DTOs (backward compatible) ────────────────────────────────────

/// DTO for a workspace type row — matches the old `workspaces` table.
/// Kept for backward compatibility during Phase 1 transition.
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceRow {
    /// Unique key identifying the workspace.
    pub key: String,
    /// Human-readable display name.
    pub name: String,
    /// Short description of the workspace purpose.
    pub description: String,
    /// Icon identifier for the workspace card.
    pub icon: String,
}

/// DTO for workspace screen data.
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceScreenRow {
    /// Key identifying the screen within a workspace.
    pub screen_key: String,
    /// Display order (ascending).
    pub sort_order: i32,
}

// ── New DTOs (ADR #4) ────────────────────────────────────────────────────

/// DTO for a workspace type (UI template).
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceTypeRow {
    /// Unique key — 'restaurant-pos', 'store-pos', 'kds', 'inventory', 'admin'.
    pub key: String,
    /// Human-readable display name.
    pub name: String,
    /// Short description.
    pub description: String,
    /// Layout hint — 'fullscreen' or 'sidebar'.
    pub layout_mode: String,
    /// Icon identifier.
    pub icon: String,
    /// Display order.
    pub sort_order: i32,
    /// Default accent colour (overridable per instance).
    pub accent_colour: String,
}

/// DTO for a workspace instance row.
#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceInstanceRow {
    /// Instance ID — 'default-restaurant-pos', 'ws-dt-cashier-1', etc.
    pub id: String,
    /// FK to workspace_types.key.
    pub type_key: String,
    /// The store this instance belongs to.
    pub store_id: String,
    /// Display name — 'Downtown - Cashier 1'.
    pub name: String,
    /// Description.
    pub description: String,
    /// Optional per-instance accent colour override.
    pub colour: Option<String>,
    /// Controlled business purpose independent from type and display label.
    pub purpose_key: String,
    /// Instance status — 'active', 'quota_suspended', 'archived'.
    pub status: String,
    /// ISO timestamp.
    pub created_at: String,
    /// ISO timestamp.
    pub updated_at: String,
}

/// Comprehensive workspace DTO sent to the frontend.
///
/// Contains the full resolution chain: store → instance → type.
#[derive(Debug, Clone, Serialize, specta::Type)]
pub struct WorkspaceDto {
    /// Instance ID.
    pub instance_id: String,
    /// Workspace type key (determines UI component).
    pub type_key: String,
    /// Store ID for data scoping.
    pub store_id: String,
    /// Store display name (from locations).
    pub store_name: String,
    /// Controlled business purpose, independent from type, label, and access policy.
    pub purpose_key: String,
    /// Instance display name.
    pub name: String,
    /// Description (from the type).
    pub description: String,
    /// Icon identifier (from the type).
    pub icon: String,
    /// Layout hint — 'fullscreen' or 'sidebar'.
    pub layout_mode: String,
    /// Accent colour (instance override or type default).
    pub colour: Option<String>,
    /// Whether this is the user's default instance.
    pub is_default: bool,
}

/// Input parameters for creating a workspace instance with a purpose.
///
/// Bundled into a struct so the creator's signature stays under clippy's
/// `too_many_arguments` threshold as it grows.
#[derive(Debug, Clone)]
pub struct CreateWorkspaceInstanceArgs {
    /// Unique workspace instance id.
    pub id: String,
    /// Technical instance type key (e.g. `store-pos`).
    pub type_key: String,
    /// Owning store profile id.
    pub store_id: String,
    /// Human-readable instance name.
    pub name: String,
    /// Optional free-text description.
    pub description: String,
    /// Optional accent colour.
    pub colour: Option<String>,
    /// Controlled business purpose key, independent from the technical
    /// type and the label (`general` is the neutral default).
    pub purpose_key: String,
}

#[cfg(test)]
#[path = "workspace_dto_tests.rs"]
mod tests;
