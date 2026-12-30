//! Unit tests for `lib`.
//!
//! Moved out of `lib.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `lib.rs` with:
//!   `#[cfg(test)] #[path = "lib_tests.rs"] mod tests;`

use super::*;

use platform_kernel::Kernel;

#[test]
fn terminal_module_id() {
    let module = TerminalModule::new();
    assert_eq!(module.id(), "terminal");
}

#[test]
fn terminal_module_lifecycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TerminalModule::new())).unwrap();
    assert!(kernel.is_registered("terminal"));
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
fn terminal_module_duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TerminalModule::new())).unwrap();
    let err = kernel.register(Box::new(TerminalModule::new()));
    assert!(err.is_err());
}

#[test]
fn terminal_module_on_load_succeeds() {
    let mut module = TerminalModule::new();
    assert!(module.on_load().is_ok());
}

#[test]
fn terminal_module_on_start_succeeds() {
    let mut module = TerminalModule::new();
    assert!(module.on_start().is_ok());
}

#[test]
fn terminal_module_on_stop_succeeds() {
    let mut module = TerminalModule::new();
    assert!(module.on_stop().is_ok());
}

#[test]
fn terminal_module_full_lifecycle_with_kernel() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TerminalModule::new())).unwrap();

    // load → start → stop
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();

    // Module is still registered after stop
    assert!(kernel.is_registered("terminal"));
}

#[test]
fn multiple_modules_can_coexist() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(TerminalModule::new())).unwrap();
    kernel.register(Box::new(OtherModule)).unwrap();

    // Verify both are registered
    assert!(kernel.is_registered("terminal"));
    assert!(kernel.is_registered("other"));
    assert_eq!(kernel.module_count(), 2);
}

/// Minimal module for coexistence test.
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

#[test]
// The point of this test is the `Default` construction path itself, so
// constructing the unit struct directly would delete what it pins.
#[allow(clippy::default_constructed_unit_structs)]
fn terminal_module_default_matches_new() {
    // Default is public API surface alongside new(): a defaulted
    // module must be the same terminal module, lifecycle included,
    // never a differently-identified or inert registration.
    let mut module = <TerminalModule as Default>::default();
    assert_eq!(module.id(), "terminal");
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}
