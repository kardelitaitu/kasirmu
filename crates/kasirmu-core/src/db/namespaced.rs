//! `NamespacedStore` - a module-scoped, runtime-checked view over the shared
//! connection (plan section 7 Phase 2, P1 of `docs/records/superseded/phase2-implementation-tickets.md`).
//!
//! The Phase 1 checker (`scripts/verify/verify-namespace-governance.py`) governs what raw
//! SQL a *file* may say. It cannot stop a runtime path that assembles SQL from data.
//! This module adds a *runtime-checked* route beside it: a module wraps the borrowed
//! connection, and every statement is validated against the table-ownership map
//! (`crate::db::ownership`) before it runs.
//!
//! The pure checker and its types live in
//! `platform_core::database::namespaced` since 2026-12-30 (core-ceiling /
//! db-bucket extraction); this module keeps the `Store`-bound handles and
//! the [`check_statement`](crate::db::namespaced::check_statement) wrapper
//! that supplies this crate's generated
//! ownership map, and re-exports the moved types so
//! `kasirmu_core::db::namespaced` paths are unchanged.

use rusqlite::Connection;

use crate::db::Store;
use crate::db::ownership;

pub use platform_core::database::namespaced::{Grants, ModuleId, NamespaceError, Posture};

/// A module-scoped view over a borrowed shared connection.
pub struct NamespacedStore<'a> {
    store: Store<'a>,
    owner: ModuleId,
    grants: Grants,
}

impl<'a> NamespacedStore<'a> {
    /// Wrap a store for `owner`, with the foreign namespaces in `grants`.
    #[must_use]
    pub fn new(store: Store<'a>, owner: ModuleId, grants: Grants) -> Self {
        Self {
            store,
            owner,
            grants,
        }
    }

    /// The owning module's own namespace (reads and writes allowed).
    #[must_use]
    pub fn own(&self) -> Namespace<'_, 'a> {
        Namespace {
            conn: self.store.conn,
            owner: self.owner,
            posture: Posture::ReadWrite,
            _handle: core::marker::PhantomData,
        }
    }

    /// A sanctioned read-only view of another module's namespace.
    ///
    /// # Errors
    /// Returns [`NamespaceError::NotGranted`] when `module` is not in the grants.
    pub fn read(&self, module: ModuleId) -> Result<Namespace<'_, 'a>, NamespaceError> {
        if self.grants.allows(module) {
            Ok(Namespace {
                conn: self.store.conn,
                owner: module,
                posture: Posture::ReadOnly,
                _handle: core::marker::PhantomData,
            })
        } else {
            Err(NamespaceError::NotGranted { module })
        }
    }

    /// The grants this store was built with.
    #[must_use]
    pub fn grants(&self) -> &Grants {
        &self.grants
    }

    /// The owning module.
    #[must_use]
    pub fn owner(&self) -> ModuleId {
        self.owner
    }

    /// The underlying borrowed connection (the migration escape hatch; prefer
    /// `own()`/`read()`).
    #[must_use]
    pub fn conn(&self) -> &'a Connection {
        self.store.conn
    }
}

/// A handle to one module's namespace. Statements are checked before execution.
#[derive(Debug)]
pub struct Namespace<'s, 'a> {
    conn: &'a Connection,
    owner: ModuleId,
    posture: Posture,
    _handle: core::marker::PhantomData<&'s ()>,
}

impl Namespace<'_, '_> {
    /// Validate a statement against the ownership map, then execute it.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check
    /// or by the database.
    pub fn execute<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<usize, NamespaceError> {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        self.conn.execute(sql, params).map_err(NamespaceError::from)
    }

    /// Validate a statement, then run it and map rows with `map`.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check
    /// or by the database.
    pub fn query<T, P, F>(&self, sql: &str, params: P, mut map: F) -> Result<Vec<T>, NamespaceError>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
    {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        let mut stmt = self.conn.prepare(sql).map_err(NamespaceError::from)?;
        let rows = stmt
            .query_map(params, |row| map(row))
            .map_err(NamespaceError::from)?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(NamespaceError::from)?);
        }
        Ok(out)
    }

    /// Validate a statement, then run it and map rows with a mapper that may
    /// itself fail with a domain error.
    ///
    /// [`query`](Self::query) pins the mapper to [`rusqlite::Result`], which
    /// cannot express a *deliberate* domain rejection such as "this column is not
    /// a valid currency". Modules that fail closed on parsed values use this
    /// variant instead: `E` is the module error, which must be constructible
    /// from both a [`rusqlite::Error`] and a [`NamespaceError`].
    ///
    /// # Errors
    /// Returns `E` when the statement is rejected by the check, the database
    /// rejects it, or the mapper rejects a row.
    pub fn query_try<T, P, F, E>(&self, sql: &str, params: P, mut map: F) -> Result<Vec<T>, E>
    where
        P: rusqlite::Params,
        F: FnMut(&rusqlite::Row<'_>) -> Result<T, E>,
        E: From<rusqlite::Error> + From<NamespaceError>,
    {
        check_statement(self.owner, &Grants::none(), sql, self.posture).map_err(E::from)?;
        let mut stmt = self.conn.prepare(sql).map_err(E::from)?;
        let mut rows = stmt.query(params).map_err(E::from)?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(E::from)? {
            out.push(map(row)?);
        }
        Ok(out)
    }
    /// Validate a statement against the ownership map, then execute it from the
    /// connection's **prepared-statement cache**.
    ///
    /// This is the cached form of [`execute`](Self::execute), and it exists so a
    /// caller does not have to choose between the ownership check and the cache.
    /// Before this method the two could not be combined: every checking entry
    /// point took an SQL string and executed immediately, so a caller that
    /// wanted to prepare once outside a loop had to reach past the namespace API
    /// onto the raw `Connection` -- dropping `check_statement` with it. That is
    /// exactly what was attempted and reverted under O-L22 in
    /// `docs/plans/_done/done-todo-optimize-crates.md`.
    ///
    /// The check runs on **every call**, not once per SQL string: the cache is
    /// keyed by SQL text alone, so a cache hit must not be read as "already
    /// validated" (the same text can be handed to a different owner or posture).
    /// `check_statement` is a cheap in-memory parse against the ownership map;
    /// what the cache saves is the compile, which is the expensive half.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check or
    /// the database.
    pub fn execute_cached<P: rusqlite::Params>(
        &self,
        sql: &str,
        params: P,
    ) -> Result<usize, NamespaceError> {
        let mut stmt = self.prepare_cached(sql)?;
        stmt.execute(params).map_err(NamespaceError::from)
    }

    /// Validate a statement, then prepare it from the connection's cache.
    ///
    /// The returned statement has **already passed** `check_statement`, so a
    /// caller looping over rows can prepare once and execute per row without
    /// losing the guard. Prefer this over [`execute_cached`](Self::execute_cached)
    /// when the same SQL runs more than once.
    ///
    /// # Errors
    /// Returns a [`NamespaceError`] if the statement is rejected by the check or
    /// fails to prepare.
    pub fn prepare_cached(
        &self,
        sql: &str,
    ) -> Result<rusqlite::CachedStatement<'_>, NamespaceError> {
        check_statement(self.owner, &Grants::none(), sql, self.posture)?;
        self.conn.prepare_cached(sql).map_err(NamespaceError::from)
    }
}

/// The pure core of the namespace check: what tables does `sql` name, and may
/// `owner` touch them given `grants`?
///
/// Supplies this crate's generated table-ownership map to
/// `platform_core::database::namespaced::check_statement_with_owner`.
///
/// # Errors
/// [`NamespaceError::Sql`] for unparseable/unsafe SQL,
/// [`NamespaceError::UnknownTable`] for an unmapped table, and
/// [`NamespaceError::Foreign`] for a mapped table the module may not read.
pub fn check_statement(
    owner: ModuleId,
    grants: &Grants,
    sql: &str,
    posture: Posture,
) -> Result<(), NamespaceError> {
    platform_core::database::namespaced::check_statement_with_owner(
        owner,
        grants,
        sql,
        posture,
        ownership::owner_of,
    )
}

#[cfg(test)]
#[path = "namespaced_tests.rs"]
mod tests;
