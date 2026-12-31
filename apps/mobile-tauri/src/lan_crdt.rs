//! CRDT delta announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a received CRDT batch may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_table_lease`).
//!
//! The rule mirrors the table-lease arm: only a batch this store ACCEPTED
//! (it belongs to this store's tenant and the apply succeeded) is announced
//! as `sync:crdt-delta-received`. A foreign tenant's batch is skipped, and a
//! batch whose apply failed was not replicated into this store; announcing
//! either would tell the UI a delta landed that never did.

/// What happened to one received CRDT batch.
pub(crate) enum CrdtDeltaOutcome<E> {
    /// The batch belonged to this store and applied cleanly.
    Applied,
    /// The batch belonged to another tenant and was not applied.
    SkippedForeignTenant,
    /// The batch belonged to this store but the apply failed.
    ApplyFailed(E),
}

impl<E> CrdtDeltaOutcome<E> {
    /// Only an accepted batch may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, CrdtDeltaOutcome::Applied)
    }
}

/// Run one received CRDT batch: a foreign tenant's batch is never applied,
/// and the outcome says whether the batch may be announced.
pub(crate) fn run_crdt_delta<E>(
    belongs_to_store: bool,
    apply: impl FnOnce() -> Result<(), E>,
) -> CrdtDeltaOutcome<E> {
    if !belongs_to_store {
        return CrdtDeltaOutcome::SkippedForeignTenant;
    }
    match apply() {
        Ok(()) => CrdtDeltaOutcome::Applied,
        Err(e) => CrdtDeltaOutcome::ApplyFailed(e),
    }
}

/// Judge a batch against the store tenant as READ, not as defaulted.
///
/// `crdt_batch_belongs_to_store` treats an unstamped store as legacy
/// and applies any single-tenant batch. Flattening a failed
/// `license.tenant_id` read to `None` therefore read a database
/// error as "never stamped" and applied another tenant's batch to
/// this store (and into its outbox). An unreadable tenant is not an
/// absent one: the error propagates and the caller refuses the
/// batch, exactly as an unreadable LAN key refuses the dial.
pub(crate) fn crdt_batch_belongs_or_refuse<'a, E>(
    store_tenant_read: Result<Option<String>, E>,
    item_tenants: impl IntoIterator<Item = &'a str>,
) -> Result<bool, E> {
    let store_tenant = store_tenant_read?;
    Ok(foundation::identity::crdt_batch_belongs_to_store(
        store_tenant.as_deref(),
        item_tenants,
    ))
}

#[cfg(test)]
#[path = "lan_crdt_tests.rs"]
mod tests;
