//! Unit tests for `lib`.
//!
//! Moved out of `lib.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `lib.rs` with:
//!   `#[cfg(test)] #[path = "lib_tests.rs"] mod tests;`

use super::*;

use platform_kernel::Kernel;

/// Minimal stand-in for a module `loyalty` depends on.
///
/// `LoyaltyModule::dependencies()` declares `crm` and `giftcards` (P3.3: the
/// cross-vertical gift-card read is a declared dependency), so any test that
/// drives `load_all`/`start_all` must register both ids or dependency
/// resolution fails with `MissingDependency`.
#[derive(Debug)]
struct StubModule(&'static str);

impl Module for StubModule {
    fn id(&self) -> &'static str {
        self.0
    }
}

fn kernel_with_deps() -> Kernel {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("crm")))
        .expect("register crm stub");
    kernel
        .register(Box::new(StubModule("giftcards")))
        .expect("register giftcards stub");
    kernel
}

#[test]
fn loyalty_module_id() {
    let module = LoyaltyModule::new();
    assert_eq!(module.id(), "loyalty");
}

#[test]
fn loyalty_module_declares_its_dependencies() {
    assert_eq!(LoyaltyModule::new().dependencies(), &["crm", "giftcards"]);
}

#[test]
fn loyalty_module_manifest_matches_declaration() {
    let parsed: serde_json::Value = serde_json::from_str(include_str!("../manifest.json"))
        .expect("manifest.json must be valid JSON");
    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, LoyaltyModule::new().dependencies().to_vec());
}

#[test]
fn loyalty_module_load_fails_without_its_dependencies() {
    // With neither dependency registered, load must fail closed rather than
    // silently load a module whose gift-card read has no owner to declare.
    let mut kernel = Kernel::new();
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();
    assert!(kernel.load_all().is_err());
}

#[test]
fn loyalty_module_load_fails_with_giftcards_but_no_crm() {
    // P3.3: declaring $giftcards$ adds a second dependency; a kernel that
    // registers only one of the two still refuses to load.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("giftcards")))
        .expect("register giftcards stub");
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();
    assert!(kernel.load_all().is_err());
}

#[test]
fn loyalty_module_lifecycle() {
    let mut kernel = kernel_with_deps();
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();
    assert!(kernel.is_registered("loyalty"));
    // crm + giftcards stubs + loyalty itself.
    assert_eq!(kernel.module_count(), 3);

    kernel.load_all().unwrap();
    assert!(kernel.is_loaded());

    kernel.start_all().unwrap();
    assert!(kernel.is_started());

    kernel.stop_all().unwrap();
    assert!(!kernel.is_loaded());
    assert!(!kernel.is_started());
}

#[test]
fn loyalty_module_duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();
    let err = kernel.register(Box::new(LoyaltyModule::new()));
    assert!(err.is_err());
}

#[test]
fn loyalty_module_on_load_succeeds() {
    let mut module = LoyaltyModule::new();
    assert!(module.on_load().is_ok());
}

#[test]
fn loyalty_module_on_start_succeeds() {
    let mut module = LoyaltyModule::new();
    assert!(module.on_start().is_ok());
}

#[test]
fn loyalty_module_on_stop_succeeds() {
    let mut module = LoyaltyModule::new();
    assert!(module.on_stop().is_ok());
}

#[test]
fn loyalty_module_full_lifecycle_with_kernel() {
    let mut kernel = kernel_with_deps();
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();

    kernel.load_all().unwrap();
    kernel.start_all().unwrap();
    kernel.stop_all().unwrap();

    assert!(kernel.is_registered("loyalty"));
}

#[test]
fn multiple_modules_can_coexist() {
    let mut kernel = Kernel::new();
    kernel.register(Box::new(LoyaltyModule::new())).unwrap();
    kernel.register(Box::new(OtherModule)).unwrap();

    assert!(kernel.is_registered("loyalty"));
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

#[test]
fn loyalty_module_namespace_grants_are_exactly_the_giftcards_read() {
    // Mutation pin: emptying or retargeting namespace_grants() passed
    // every lifecycle test, yet the grant declaration is what the
    // kernel checks the cross-vertical gift-card read against. It must
    // name exactly the one foreign namespace the repository reads, and
    // every grant must be a declared dependency.
    let module = LoyaltyModule::new();
    assert_eq!(module.namespace_grants(), &["giftcards"]);
    for grant in module.namespace_grants() {
        assert!(
            module.dependencies().contains(grant),
            "grant {grant} must be a declared dependency"
        );
    }
}

#[test]
fn public_reexports_stay_reachable_through_the_crate_root() {
    // Mutation pin: dropping a name from the crate-root `pub use` list
    // passed every test, because in-crate code reaches the types
    // through `crate::models` / `crate::repository` / `crate::service`.
    // The re-export list is the module's public contract for consumers
    // (see the crate docs); each name must stay reachable as
    // `modules_loyalty::<Name>`, so reference every one here.
    let _: Option<crate::LoyaltyError> = None;
    let _: Option<crate::GiftCard> = None;
    let _: Option<crate::GiftCardFilter> = None;
    let _: Option<crate::GiftCardTransaction> = None;
    let _: Option<crate::GiftCardWithTransactions> = None;
    let _: Option<crate::IssueGiftCardInput> = None;
    let _: Option<crate::LoyaltyAccount> = None;
    let _: Option<crate::LoyaltyAccountWithDetails> = None;
    let _: Option<crate::LoyaltyTier> = None;
    let _: Option<crate::LoyaltyTransaction> = None;
    let _: Option<crate::RedeemGiftCardResult> = None;
    let _: Option<crate::LoyaltyRepository<'static>> = None;
    let _: Option<crate::LoyaltyService> = None;
    let _: Option<crate::LoyaltyModule> = None;
}
