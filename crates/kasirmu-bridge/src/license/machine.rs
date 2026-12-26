//! Machine-identity re-export shim: the implementation lives in
//! `kasirmu_security::machine_id`; this module keeps
//! `kasirmu_bridge::license::machine::*` resolving.

pub use kasirmu_security::machine_id::{
    generate_hardware_fingerprint, generate_machine_id, get_system_uuid,
};
