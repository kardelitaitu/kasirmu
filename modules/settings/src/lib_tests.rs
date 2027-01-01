//! Unit tests for `lib`.
//!
//! Moved out of `lib.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `lib.rs` with:
//!   `#[cfg(test)] #[path = "lib_tests.rs"] mod tests;`

use super::*;

use platform_kernel::Kernel;

#[test]
fn settings_module_id() {
    let module = SettingsModule::new();
    assert_eq!(module.id(), "settings");
}

#[test]
fn settings_module_lifecycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(SettingsModule::new())).unwrap();
    assert!(kernel.is_registered("settings"));
    assert_eq!(kernel.module_count(), 1);

    kernel.load_all().unwrap();
    assert!(kernel.is_loaded());

    kernel.start_all().unwrap();
    assert!(kernel.is_started());

    kernel.stop_all().unwrap();
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn settings_module_duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(SettingsModule::new())).unwrap();
    let err = kernel.register(Box::new(SettingsModule::new()));
    assert!(err.is_err());
}

#[test]
fn settings_module_on_load_succeeds() {
    let mut module = SettingsModule::new();
    assert!(module.on_load().is_ok());
}

#[test]
fn settings_module_on_start_succeeds() {
    let mut module = SettingsModule::new();
    assert!(module.on_start().is_ok());
}

#[test]
fn settings_module_on_stop_succeeds() {
    let mut module = SettingsModule::new();
    assert!(module.on_stop().is_ok());
}

#[test]
fn settings_module_full_lifecycle_with_kernel() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(SettingsModule::new())).unwrap();

    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();

    assert!(kernel.is_registered("settings"));
}

#[test]
fn multiple_modules_can_coexist() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(SettingsModule::new())).unwrap();
    kernel.register(Box::new(OtherModule)).unwrap();

    assert!(kernel.is_registered("settings"));
    assert!(kernel.is_registered("other"));
    assert_eq!(kernel.module_count(), 2);
}

#[derive(Debug)]
struct OtherModule;

impl Module for OtherModule {
    fn id(&self) -> &'static str {
        "other"
    }
    fn on_load(&mut self) -> ModuleResult {
        Ok(())
    }
    fn on_start(&mut self) -> ModuleResult {
        Ok(())
    }
    fn on_stop(&mut self) -> ModuleResult {
        Ok(())
    }
}

/// `Default` is part of the module's public construction surface (generic
/// registration code may build it that way): a default-constructed module
/// must be the same module `new()` builds — same id, same lifecycle.
#[test]
// The point of this test is the `Default` construction path itself, so
// constructing the unit struct directly would delete what it pins.
#[allow(clippy::default_constructed_unit_structs)]
fn settings_module_default_constructs_the_same_module() {
    let mut kernel = Kernel::new();
    let module: SettingsModule = SettingsModule::default();
    kernel.register(Box::new(module)).unwrap();
    assert!(kernel.is_registered("settings"));
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    assert!(kernel.is_started());
    kernel.stop_all().unwrap();
    assert!(!kernel.is_loaded());
}

/// Mutation (2026-12-31): dropping the `SettingsRepository` or
/// `SettingsError` re-export survived — internal tests reach both
/// through their defining modules, and the doctest names only the
/// other three. The re-exports are the crate's public surface
/// (lib.rs "Re-exports"), so name every one through the crate root.
#[test]
fn crate_root_reexports_the_public_surface() {
    let _ = std::any::type_name::<crate::SettingsModule>();
    let _ = std::any::type_name::<crate::SettingsService>();
    let _ = std::any::type_name::<crate::SettingsRepository<'_>>();
    let _ = std::any::type_name::<crate::SettingsError>();
    let _ = std::any::type_name::<crate::SettingItem>();
}
