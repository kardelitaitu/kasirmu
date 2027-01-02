//! Workspace CRUD — workspace types, instances, navigation screens,
//! per-user instance assignments, role-to-type access, and session resolution.
/*
findings: ADR #4 resolution chain well built (role-owner bypass -> explicit user instances -> role types), quota enforcement checks the signed entitlement's allowed_types (C3.2), no-nesting caveat documented per RUST-08 with a pinned test; dynamic SQL interpolates only internal param markers (injection-safe); hardcoded role-id allowlist (8 variants) is fragile if presets change.
next: none | perf: indexed resolution queries
*/
//!
//! ADR #4 Phase 1: Type/Instance Separation
//!
//! A user's effective workspace set is resolved as:
//! 1. `role-owner` with empty `user_location_access` → all instances in store
//! 2. `user_workspace_instances` rows exist → return ONLY those instances
//! 3. Otherwise → fall back to `role_workspace_types` → instances of allowed types

use rusqlite::params;

use crate::error::CoreError;
#[cfg(test)]
use crate::subscription::{SubscriptionTier, TenantSubscription};

use super::Store;

/// Workspace row/DTO shapes — pure data, defined in
/// `foundation::workspace_dto` and re-exported so
/// `db::workspaces::<Name>` paths are unchanged; the queries that
/// fill them stay here.
pub use foundation::workspace_dto::{
    CreateWorkspaceInstanceArgs, WorkspaceDto, WorkspaceInstanceRow, WorkspaceRow,
    WorkspaceScreenRow, WorkspaceTypeRow,
};

// ── Legacy Queries (backward compatible) ────────────────────────────────

impl Store<'_> {
    /// List all workspace types (the old `list_all_workspaces`).
    /// Maps old `workspaces` table rows to `WorkspaceRow`.
    pub fn list_all_workspace_types(&self) -> Result<Vec<WorkspaceRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT key, name, description, icon
             FROM workspaces
             ORDER BY name",
        )?;
        let rows = stmt.query_map([], Self::map_workspace_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    fn map_workspace_row(row: &rusqlite::Row) -> rusqlite::Result<WorkspaceRow> {
        Ok(WorkspaceRow {
            key: row.get(0)?,
            name: row.get(1)?,
            description: row.get(2)?,
            icon: row.get(3)?,
        })
    }

    /// Legacy: list workspaces from old tables.
    /// Resolution order:
    /// 1. `role-owner` → all workspaces
    /// 2. If `user_id` is provided and `user_workspaces` has rows
    ///    → return ONLY those workspaces (replace mode)
    /// 3. Otherwise → fall back to `role_workspaces`
    pub fn list_workspaces_legacy(
        &self,
        role_id: &str,
        user_id: Option<&str>,
    ) -> Result<Vec<WorkspaceRow>, CoreError> {
        // MSL-21: three of the eight literals below are not role ids at all —
        // `admin`, `manager`, `auditor`. Every preset id is `role-`-prefixed and
        // `users.role_id` is `REFERENCES roles(id)`, so those arms were dead. The
        // four real ones are now taken from the taxonomy.
        //
        // NOTE the deliberate difference from
        // `platform_core::rbac::role_bypasses_workspace_assignment`, which does NOT
        // admit `role-staff`: this legacy reader resolves from the pre-ADR-#4
        // tables (`user_workspaces`, `role_workspaces`) and its bypass historically
        // included Staff. It is ALSO unreachable — `list_workspaces_legacy` has no
        // caller outside its own tests — so the divergence is inert and is recorded
        // rather than silently reconciled: changing a policy on a dead path would
        // make the next reader think the two agree.
        if platform_core::rbac::builtin_roles::OWNER == role_id
            || platform_core::rbac::builtin_roles::ADMIN == role_id
            || platform_core::rbac::builtin_roles::MANAGER == role_id
            || platform_core::rbac::builtin_roles::STAFF == role_id
            || platform_core::rbac::role_bypasses_workspace_assignment(role_id)
        {
            return self.list_all_workspace_types();
        }

        if let Some(uid) = user_id {
            let mut stmt = self
                .conn
                .prepare("SELECT ws_key FROM user_workspaces WHERE user_id = ?1")?;
            let user_keys: Vec<String> = stmt
                .query_map(params![uid], |row| row.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;

            if !user_keys.is_empty() {
                let placeholders: Vec<String> = user_keys
                    .iter()
                    .enumerate()
                    .map(|(i, _)| format!("?{}", i + 1))
                    .collect();
                let sql = format!(
                    "SELECT w.key, w.name, w.description, w.icon
                     FROM workspaces w
                     WHERE w.key IN ({})
                     ORDER BY w.name",
                    placeholders.join(", ")
                );
                let mut stmt = self.conn.prepare(&sql)?;
                let param_refs: Vec<&dyn rusqlite::types::ToSql> = user_keys
                    .iter()
                    .map(|k| k as &dyn rusqlite::types::ToSql)
                    .collect();
                let rows = stmt.query_map(param_refs.as_slice(), Self::map_workspace_row)?;
                return rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from);
            }
        }

        self.list_role_workspaces_legacy(role_id)
    }

    fn list_role_workspaces_legacy(&self, role_id: &str) -> Result<Vec<WorkspaceRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT w.key, w.name, w.description, w.icon
             FROM workspaces w
             JOIN role_workspaces rw ON w.key = rw.workspace_key
             WHERE rw.role_id = ?1
             ORDER BY w.name",
        )?;
        let rows = stmt.query_map(params![role_id], Self::map_workspace_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Legacy: get screens for a workspace key (old table).
    pub fn list_workspace_screens_legacy(
        &self,
        workspace_key: &str,
    ) -> Result<Vec<WorkspaceScreenRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT screen_key, sort_order
             FROM workspace_screens
             WHERE workspace_key = ?1
             ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([workspace_key], |row| {
            Ok(WorkspaceScreenRow {
                screen_key: row.get(0)?,
                sort_order: row.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    // Retired (0048 follow-up): the `set_user_workspaces_legacy` /
    // `get_user_workspace_keys_legacy` write path is gone — the assignment
    // model (ADR #35 D5 / spec 0048) supersedes it, and staff CRUD writes
    // `assignments` + dimension rows in the global identity DB. The old
    // `user_workspaces` table is still READ by the legacy listing above and
    // kept for data compatibility; nothing writes it anymore.
}

// ── New Type Queries (ADR #4) ────────────────────────────────────────────

impl Store<'_> {
    /// List all workspace types from the `workspace_types` table.
    pub fn list_workspace_types(&self) -> Result<Vec<WorkspaceTypeRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT key, name, description, layout_mode, icon, sort_order, accent_colour
             FROM workspace_types
             ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(WorkspaceTypeRow {
                key: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                layout_mode: row.get(3)?,
                icon: row.get(4)?,
                sort_order: row.get(5)?,
                accent_colour: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Get screens for a workspace type.
    pub fn list_workspace_type_screens(
        &self,
        type_key: &str,
    ) -> Result<Vec<WorkspaceScreenRow>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT screen_key, sort_order
             FROM workspace_type_screens
             WHERE type_key = ?1
             ORDER BY sort_order",
        )?;
        let rows = stmt.query_map([type_key], |row| {
            Ok(WorkspaceScreenRow {
                screen_key: row.get(0)?,
                sort_order: row.get(1)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

#[path = "workspaces_instances.rs"]
mod workspaces_instances;

#[path = "workspaces_lifecycle.rs"]
mod workspaces_lifecycle;

#[cfg(test)]
#[path = "workspaces_tests.rs"]
mod tests;
