//! Topology revision history bridge wrappers (ADR #46).
//!
//! The database-backed bodies live in `modules_topology::revisions`
//! (2026-12-28); this module keeps the old
//! `kasirmu_bridge::topology::revisions::*` paths, re-exports the pure
//! revision shapes from `foundation::topology_revision`, and rebuilds
//! the exact `BridgeError` arms from `TopologyError`.

use rusqlite::{Connection, Transaction};

use crate::error::BridgeError;

pub use foundation::topology_revision::{
    TOPOLOGY_CHANGE_NOTE_MAX_CHARS, TOPOLOGY_REVISION_RESTORABLE_KEEP, TopologyRevisionContext,
    TopologyRevisionGraph, TopologyRevisionLookup, TopologyRevisionPinResult,
    TopologyRevisionRowTuple, TopologyRevisionSummary, normalize_topology_revision_limit,
};

/// Validate and normalise a merchant-supplied change note (ADR #46 §6).
pub fn normalize_topology_change_note(raw: Option<&str>) -> Result<String, BridgeError> {
    modules_topology::revisions::normalize_topology_change_note(raw).map_err(Into::into)
}

/// List revision summaries for one branch, newest first.
pub fn list_topology_revision_summaries(
    conn: &Connection,
    branch_id: &str,
    limit: u32,
) -> Result<Vec<TopologyRevisionSummary>, BridgeError> {
    modules_topology::revisions::list_topology_revision_summaries(conn, branch_id, limit)
        .map_err(Into::into)
}

/// List revision summaries scoped to one tenant/org, newest first.
pub fn list_topology_revision_summaries_scoped(
    conn: &Connection,
    branch_id: &str,
    tenant_id: &str,
    org_id: &str,
    limit: u32,
) -> Result<Vec<TopologyRevisionSummary>, BridgeError> {
    modules_topology::revisions::list_topology_revision_summaries_scoped(
        conn, branch_id, tenant_id, org_id, limit,
    )
    .map_err(Into::into)
}

/// Canonical payload a revision signature is computed over.
pub use modules_topology::revisions::canonical_topology_revision_payload;
/// Sign a canonical revision payload with HMAC-SHA256.
pub use modules_topology::revisions::sign_topology_revision_payload;
/// Verify a revision payload signature in constant time.
pub use modules_topology::revisions::verify_topology_revision_signature;

/// Load one revision row (or its deflated/not-found shape).
pub fn load_topology_revision_row(
    conn: &Connection,
    branch_id: &str,
    revision: i64,
) -> Result<TopologyRevisionLookup, BridgeError> {
    modules_topology::revisions::load_topology_revision_row(conn, branch_id, revision)
        .map_err(Into::into)
}

/// Pin or unpin one revision against retention cleanup.
pub fn set_topology_revision_pinned(
    conn: &Connection,
    branch_id: &str,
    revision: i64,
    pinned: bool,
) -> Result<TopologyRevisionPinResult, BridgeError> {
    modules_topology::revisions::set_topology_revision_pinned(conn, branch_id, revision, pinned)
        .map_err(Into::into)
}

/// Deflate old unpinned revision snapshots beyond the restorable keep.
pub fn cleanup_old_topology_revisions(
    conn: &Connection,
    keep_restorable: usize,
) -> Result<usize, BridgeError> {
    modules_topology::revisions::cleanup_old_topology_revisions(conn, keep_restorable)
        .map_err(Into::into)
}

/// Write the Apply audit record for one published revision.
pub fn audit_topology_apply(
    store_conn: &Connection,
    branch_id: &str,
    revision: u64,
    node_count: usize,
    wire_count: usize,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), BridgeError> {
    modules_topology::revisions::audit_topology_apply(
        store_conn, branch_id, revision, node_count, wire_count, ctx,
    )
    .map_err(Into::into)
}

/// Insert an immutable revision row inside the caller's transaction.
pub fn insert_topology_revision(
    tx: &Transaction<'_>,
    branch_id: &str,
    revision: u64,
    graph: &TopologyRevisionGraph<'_>,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), BridgeError> {
    modules_topology::revisions::insert_topology_revision(tx, branch_id, revision, graph, ctx)
        .map_err(Into::into)
}

/// Insert an immutable revision row scoped to an explicit tenant (ADR-66).
pub fn insert_topology_revision_scoped(
    tx: &Transaction<'_>,
    branch_id: &str,
    tenant_id: &str,
    revision: u64,
    graph: &TopologyRevisionGraph<'_>,
    ctx: &TopologyRevisionContext<'_>,
) -> Result<(), BridgeError> {
    modules_topology::revisions::insert_topology_revision_scoped(
        tx, branch_id, tenant_id, revision, graph, ctx,
    )
    .map_err(Into::into)
}

#[cfg(test)]
#[path = "topology_revision_tests.rs"]
mod topology_revision_tests;
