/*
last audited 25-07-26 by RSA-Agent (modules-terminal slice A: repository verified)
crate: modules-terminal | status: SAFE | lint: CLEAN
findings: clean parameterized terminal queries
next: none | perf: N/A
*/
//! Terminal Repository — database persistence layer for POS terminals.

use crate::error::TerminalError;
use crate::models::Terminal;
use kasirmu_core::db::Store;
use kasirmu_core::db::namespaced::{Grants, ModuleId, NamespacedStore};
use rusqlite::Connection;

/// The terminal module's own namespace id, as the ownership map names it.
const OWNER: ModuleId = ModuleId("terminal");

/// The module's own manifest, embedded so the runtime grant set is derived from
/// the same declaration the governance checker reads (Phase 4 P4.1 item 2).
const MANIFEST: &str = include_str!("../manifest.json");

/// Database access repository for terminal records.
///
/// Phase 3 P3.2: the repository reaches the database through a
/// [`NamespacedStore`] scoped to the `terminal` namespace rather than a bare
/// `&Connection`. `terminal` owns the `terminals` table
/// (`modules/ownership.json`), so it holds no foreign grant; the grant set is
/// derived from the embedded manifest (Phase 4 P4.1) and every statement is
/// checked against the ownership map before it runs.
pub struct TerminalRepository<'a> {
    ns: NamespacedStore<'a>,
}

impl<'a> TerminalRepository<'a> {
    /// Create a new `TerminalRepository` over the module's own namespace.
    pub fn new(conn: &'a Connection) -> Self {
        Self {
            ns: NamespacedStore::new(
                Store::new(conn),
                OWNER,
                Grants::from_manifest_json(OWNER, MANIFEST),
            ),
        }
    }

    /// Retrieve a terminal by ID.
    ///
    /// A well-formed id naming no row returns `Ok(None)`. A blank,
    /// whitespace-padded, or control-bearing id is refused instead:
    /// mint doors refuse such identities, so a row carrying one is
    /// legacy/mirrored material, and resolving it would hand every
    /// blank-id caller the same shared terminal identity — secret
    /// included. Interior plain space stays allowed so a stored
    /// legacy id carrying one can still exact-match. Same refusal
    /// shape as the inventory module lookup.
    ///
    /// A blank stored `terminal_secret` reads as absent (`None`), never
    /// `Some("")`: the core register/update doors land a blank secret
    /// as NULL, so such a row is legacy/mirrored material, and
    /// presenting it as a credential would let any blank presentation
    /// match it. A padded real secret is exact credential material and
    /// round-trips verbatim.
    ///
    /// A stored blank, whitespace-padded, or control-bearing
    /// `device_id` refuses the lookup outright, for the same reason
    /// the id argument does: the mint doors refuse such device
    /// identities, so the row is legacy/mirrored material, and
    /// answering it would present the shared blank device identity —
    /// secret and active flag included — to a caller whose binding
    /// check against a blank device id would then pass for anyone.
    /// Interior plain space stays allowed so a stored legacy
    /// hostname-style device id carrying one still resolves.
    pub fn get_terminal(&self, id: &str) -> Result<Option<Terminal>, TerminalError> {
        refuse_inexact_identity("id", id)?;
        let rows = self.ns.own().query(
            "SELECT id, name, device_id, terminal_secret, is_active, last_seen_at, metadata, created_at, updated_at
             FROM terminals WHERE id = ?1",
            rusqlite::params![id],
            |row| {
                Ok(Terminal {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    device_id: row.get(2)?,
                    terminal_secret: row
                        .get::<_, Option<String>>(3)?
                        .filter(|secret| !secret.trim().is_empty()),
                    is_active: row.get::<_, i64>(4)? != 0,
                    last_seen_at: row.get(5)?,
                    metadata: row.get(6)?,
                    created_at: row.get(7)?,
                    updated_at: row.get(8)?,
                })
            },
        )?;
        let terminal = rows.into_iter().next();
        if let Some(terminal) = &terminal {
            refuse_inexact_identity("device_id", &terminal.device_id)?;
        }
        Ok(terminal)
    }
}

/// One identity value must be exact: blank, whitespace-padded, and
/// control-bearing spellings refuse, interior plain space is part of
/// the value and kept. Shared by the id argument and the stored
/// `device_id` projection so the two doors cannot drift.
fn refuse_inexact_identity(field: &'static str, value: &str) -> Result<(), TerminalError> {
    if value.trim().is_empty() || value.trim() != value || value.chars().any(char::is_control) {
        return Err(TerminalError::validation(
            field,
            format!(
                "terminal {field} must not be empty, whitespace-padded, or contain control characters"
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "repository_tests.rs"]
mod tests;
