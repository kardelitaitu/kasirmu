//! Sibling unit tests for `lib.rs` (AGENTS.md: no tests in production files).

use super::*;

use platform_kernel::Kernel;

#[test]
fn currency_module_id() {
    let module = CurrencyModule::new();
    assert_eq!(module.id(), "currency");
}

#[test]
fn currency_module_lifecycle() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(CurrencyModule::new())).unwrap();
    assert!(kernel.is_registered("currency"));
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
fn currency_module_duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(CurrencyModule::new())).unwrap();
    let err = kernel.register(Box::new(CurrencyModule::new()));
    assert!(err.is_err());
}

#[test]
fn currency_module_on_load_succeeds() {
    let mut module = CurrencyModule::new();
    assert!(module.on_load().is_ok());
}

#[test]
fn currency_module_on_start_succeeds() {
    let mut module = CurrencyModule::new();
    assert!(module.on_start().is_ok());
}

#[test]
fn currency_module_on_stop_succeeds() {
    let mut module = CurrencyModule::new();
    assert!(module.on_stop().is_ok());
}

#[test]
fn currency_module_full_lifecycle_with_kernel() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(CurrencyModule::new())).unwrap();

    // load → start → stop
    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();

    // Module is still registered after stop
    assert!(kernel.is_registered("currency"));
}

#[test]
fn multiple_modules_can_coexist() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(CurrencyModule::new())).unwrap();
    kernel.register(Box::new(OtherModule)).unwrap();

    // Verify both are registered
    assert!(kernel.is_registered("currency"));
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
fn customer_currency_code_blank_carried_and_invalid() {
    assert_eq!(
        customer_currency_code("cust-1", "  "),
        Ok(None),
        "a blank code is carried-none, resolved by the import door"
    );
    assert_eq!(
        customer_currency_code("cust-1", " eur "),
        Ok(Some("EUR".to_owned())),
        "a carried code is canonicalised, never stored verbatim"
    );
    let err =
        customer_currency_code("cust-1", "U1D").expect_err("a code with a digit is not a currency");
    assert!(
        err.contains("cust-1"),
        "the refusal names the customer: {err}"
    );
    assert!(
        customer_currency_code("cust-1", "EURO").is_err(),
        "a four-letter code is not a currency"
    );
}
