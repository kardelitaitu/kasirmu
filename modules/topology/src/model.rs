//! Topology Apply request shapes owned by this module.
//!
//! [`CreateInstanceRequest`] is the workspace-creation element of a
//! topology Apply diff: it is hashed into the Apply fingerprint and
//! persisted verbatim in the cross-database recovery journal, so its
//! serde shape is a stored-format contract. It moved here from
//! `kasirmu_bridge::workspaces` (2026-12-28), which re-exports it at
//! the old path; field names, order, defaults and the Specta type name
//! are unchanged, so journal rows and generated bindings do not move.

/// Request body for creating a workspace instance.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, specta::Type)]
pub struct CreateInstanceRequest {
    /// Unique identifier.
    pub id: String,
    /// Type Key.
    pub type_key: String,
    /// ID of the associated store.
    pub store_id: String,
    /// Display name.
    pub name: String,
    /// Controlled business purpose, independent from the technical type and label.
    #[serde(default)]
    pub purpose_key: Option<String>,
    /// Human-readable description.
    pub description: Option<String>,
    /// Colour.
    pub colour: Option<String>,
}
