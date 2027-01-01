/*
last audited 31-08-26 by RSA-Agent (user-role campaign, Section E)
crate: modules-staff | status: SAFE | lint: CLEAN
findings: clean read-only user/role lookups, fully parameterized queries, Option-returning (no row-loss panics)
next: none | perf: indexed PK lookups
*/

//! Staff Repository — database persistence for users and roles.

use crate::error::StaffError;
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use platform_core::staff::{Role, User};
use rusqlite::Connection;

/// The staff module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("staff");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for users and roles.
///
/// Phase 3 P3.2: reaches the database through a [`NamespacedStore`] scoped to
/// the `staff` namespace rather than a bare `&Connection`, so every statement is
/// checked against `modules/ownership.json` before it runs. `staff` owns
/// `users` and `roles` and declares no foreign read, so its embedded manifest
/// (Phase 4 P4.1) yields no grant.
pub struct StaffRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> StaffRepository<'a> {
    /// Create a new `StaffRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a live user by ID. A trashed row reads as absent:
    /// this facade has no trash surface, and the projection carries
    /// `pin_hash`, so a soft-deleted account must not present as an
    /// ordinary live row (the core raw twin stays unfiltered for
    /// the policy/trash doors that must see trashed rows).
    pub fn get_user(&self, id: &str) -> Result<Option<User>, StaffError> {
        let rows = self.ns.own().query(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at
             FROM users WHERE id = ?1 AND deleted_at IS NULL",
            rusqlite::params![id],
            |row| {
                let is_active: i64 = row.get(5)?;
                Ok((
                    User {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        pin_hash: row.get(2)?,
                        display_name: row.get(3)?,
                        role_id: row.get(4)?,
                        is_active: is_active == 1,
                        created_at: row.get(6)?,
                        updated_at: row.get(7)?,
                    },
                    is_active,
                ))
            },
        )?;
        // Exact booleans only, as on the core projection doors: a stored
        // value outside {0, 1} is inactive to every `is_active = 1` gate,
        // so presenting it (pin_hash included) as active would split the
        // roster/login view from liveness and quota.
        match rows.into_iter().next() {
            Some((user, 0 | 1)) => Ok(Some(user)),
            Some((_, stored)) => Err(StaffError::validation(
                "is_active",
                format!("user is_active must be 0 or 1, got {stored}"),
            )),
            None => Ok(None),
        }
    }

    /// Retrieve a live role by ID; a trashed role reads as absent,
    /// as on [`Self::get_user`] — its grants revive only through
    /// the restore door, never through a plain lookup.
    pub fn get_role(&self, id: &str) -> Result<Option<Role>, StaffError> {
        let rows = self.ns.own().query(
            "SELECT id, name, description, permissions, created_at, updated_at
             FROM roles WHERE id = ?1 AND deleted_at IS NULL",
            rusqlite::params![id],
            |row| {
                Ok(Role {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    description: row.get(2)?,
                    permissions: row.get(3)?,
                    created_at: row.get(4)?,
                    updated_at: row.get(5)?,
                })
            },
        )?;
        Ok(rows.into_iter().next())
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
