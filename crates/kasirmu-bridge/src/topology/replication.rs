//! Topology replication bridge re-export.
//!
//! The replication client bodies live in `modules_topology::replication`
//! (2026-12-28); this module keeps the old
//! `kasirmu_bridge::topology::replication::*` paths valid. The one
//! surface delta: `TopologyReplicationError::Bridge(BridgeError)` is
//! now `::Topology(TopologyError)` — the Display text is preserved
//! byte-for-byte (the `bridge error: ` prefix over the arm-for-arm
//! `TopologyError` rendering), and no caller outside the moved tests
//! matched on the old arm. Nothing here authorizes a caller; callers
//! gate first, as before.

pub use modules_topology::replication::*;
