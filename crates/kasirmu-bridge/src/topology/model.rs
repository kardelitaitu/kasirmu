//! Topology model re-export shim: the types live in
//! `foundation::topology_model`; this module keeps
//! `kasirmu_bridge::topology::model::*` and the mounted tests resolving.

pub use foundation::topology_model::*;

#[cfg(test)]
#[path = "model_tests.rs"]
mod model_tests;

#[cfg(test)]
#[path = "topology_field_tests.rs"]
mod topology_field_tests;

#[cfg(test)]
#[path = "topology_serde_tests.rs"]
mod topology_serde_tests;

#[cfg(test)]
#[path = "topology_stress_tests.rs"]
mod topology_stress_tests;

#[cfg(test)]
#[path = "topology_tests.rs"]
mod topology_tests;

#[cfg(test)]
#[path = "topology_command_tests.rs"]
mod topology_command_tests;
