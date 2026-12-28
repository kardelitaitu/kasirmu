//! Tests for the topology module lifecycle and manifest parity.

use super::*;
use platform_kernel::Kernel;

#[test]
fn module_id_matches_manifest() {
    assert_eq!(TopologyModule::new().id(), "topology");
    assert_eq!(MODULE_ID, "topology");
}

#[test]
fn manifest_json_matches_module_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(parsed["id"], "topology");

    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, TopologyModule::new().dependencies().to_vec());
}

#[test]
fn full_lifecycle_through_kernel() {
    let mut kernel = Kernel::new();
    // The declared settings dependency must resolve for load_all.
    #[derive(Debug)]
    struct SettingsStub;
    impl Module for SettingsStub {
        fn id(&self) -> ModuleId {
            "settings"
        }
    }
    kernel
        .register(Box::new(SettingsStub))
        .expect("register settings stub");
    kernel
        .register(Box::new(TopologyModule::new()))
        .expect("register topology");
    assert!(kernel.is_registered("topology"));

    kernel.load_all().expect("load_all");
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("stop_all");

    assert!(kernel.is_registered("topology"));
}

#[test]
fn duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(TopologyModule::new()))
        .expect("first registration");
    assert!(kernel.register(Box::new(TopologyModule::new())).is_err());
}

#[test]
fn lifecycle_hooks_are_individually_ok() {
    let mut module = TopologyModule::new();
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}
