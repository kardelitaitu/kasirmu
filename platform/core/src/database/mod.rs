//! Database infrastructure — migration runner, connection pool,
//! and store-scoped database manager (ADR #4 Phase 2).

pub mod credential_strip;
pub mod identity_sync;
pub mod manager;
pub mod migrations;
pub mod namespaced;
pub mod pool;
pub mod recovery;
pub mod starter_catalog;
pub mod starter_currency;
pub mod starter_location;
pub mod starter_tax_rates;

/// SQL statement text — splitting, tokenizing, the canonical DDL form —
/// and the significance predicate the runner applies per fragment. Private to
/// this module tree: the runner is its only consumer.
mod statements;

/// Whether a statement's effect has already landed, or would not land at all —
/// the two skip proofs the drift re-apply consults. Private to this module
/// tree: the runner is its only consumer.
mod proofs;

pub use credential_strip::{backup_stripped, copy_stripped, wipe_api_keys, wipe_api_keys_in_file};
pub use manager::StoreDatabaseManager;
pub use migrations::{Migration, rollback, run};
pub use pool::Pool;
