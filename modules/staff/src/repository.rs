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
    ///
    /// The id comparison pins `COLLATE BINARY` explicitly, the twin
    /// of the crm/terminal lookups: the match must not loosen to
    /// whatever collation a rebuilt/restored table declares, or a
    /// case-variant spelling (`COLLATE NOCASE`) or a padded
    /// spelling (`COLLATE RTRIM`) would resolve the account —
    /// `pin_hash` and role included — that the exact spelling
    /// alone may name. More than one live row carrying the id
    /// refuses as an ambiguous identity for the same reason: the
    /// id column is the primary key, so duplicates mean the table
    /// was rebuilt/restored outside the writers, and the rows can
    /// disagree on the credential hash and role a caller trusts.
    /// The query reads at most two rows, which is all the
    /// ambiguity verdict needs. A second live row claiming the
    /// same id under another SQLite storage type (a BLOB carrying
    /// the id bytes, an integer/real whose cast spelling is the
    /// id) refuses beside the text row for the same reason: text
    /// equality never returns that twin, so without the claimant
    /// check the lookup would present the text row's `pin_hash`
    /// and role while another row claims the identity under
    /// different ones. A type-variant row with no live text twin
    /// still resolves for no spelling.
    pub fn get_user(&self, id: &str) -> Result<Option<User>, StaffError> {
        let rows = self.ns.own().query(
            "SELECT id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at
             FROM users WHERE id = ?1 COLLATE BINARY AND deleted_at IS NULL LIMIT 2",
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
        if rows.len() > 1 {
            return Err(StaffError::validation(
                "id",
                format!("user id {id} matches more than one row; identity is ambiguous"),
            ));
        }
        if !rows.is_empty() {
            self.refuse_type_variant_claimant(
                "SELECT id FROM users
                 WHERE typeof(id) <> 'text'
                   AND CAST(id AS TEXT) = ?1 COLLATE BINARY
                   AND deleted_at IS NULL LIMIT 1",
                id,
                "user",
            )?;
        }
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
    /// the restore door, never through a plain lookup. The exact-id
    /// and duplicate-row rules are [`Self::get_user`]'s too: a
    /// loosened collation, a first-row-wins duplicate, or a
    /// type-variant second row claiming the id would present one
    /// role's permission grants under another spelling's name.
    pub fn get_role(&self, id: &str) -> Result<Option<Role>, StaffError> {
        let rows = self.ns.own().query(
            "SELECT id, name, description, permissions, created_at, updated_at
             FROM roles WHERE id = ?1 COLLATE BINARY AND deleted_at IS NULL LIMIT 2",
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
        if rows.len() > 1 {
            return Err(StaffError::validation(
                "id",
                format!("role id {id} matches more than one row; identity is ambiguous"),
            ));
        }
        if !rows.is_empty() {
            self.refuse_type_variant_claimant(
                "SELECT id FROM roles
                 WHERE typeof(id) <> 'text'
                   AND CAST(id AS TEXT) = ?1 COLLATE BINARY
                   AND deleted_at IS NULL LIMIT 1",
                id,
                "role",
            )?;
        }
        Ok(rows.into_iter().next())
    }

    /// Refuse when a live row claims `id` under a non-text SQLite
    /// storage type beside the text row a lookup would present:
    /// `CAST(id AS TEXT)` names the BLOB/integer/real spellings
    /// text equality cannot see, and the `typeof` arm keeps the
    /// text row itself out of the claimant set. The caller only
    /// asks beside a row it would present, so a lone type-variant
    /// row still resolves for no spelling, and the live-only
    /// filter mirrors the duplicate check it twins.
    fn refuse_type_variant_claimant(
        &self,
        sql: &'static str,
        id: &str,
        entity: &'static str,
    ) -> Result<(), StaffError> {
        let claimants: Vec<()> = self
            .ns
            .own()
            .query(sql, rusqlite::params![id], |_row| Ok(()))?;
        if claimants.is_empty() {
            Ok(())
        } else {
            Err(StaffError::validation(
                "id",
                format!("{entity} id {id} matches more than one row; identity is ambiguous"),
            ))
        }
    }
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
