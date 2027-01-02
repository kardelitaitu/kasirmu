//! Tests for the promotions module stub lifecycle.

use super::*;
use platform_kernel::{Kernel, KernelError, ModuleManifest};

/// Minimal stand-in for a dependency the kernel must resolve.
#[derive(Debug)]
struct StubModule(&'static str);

impl Module for StubModule {
    fn id(&self) -> ModuleId {
        self.0
    }
}

fn kernel_with_deps() -> Kernel {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");
    kernel
}

#[test]
fn module_id_matches_manifest() {
    assert_eq!(PromotionsModule::new().id(), "promotions");
    assert_eq!(MODULE_ID, "promotions");
}

#[test]
fn declares_sales_dependency() {
    assert_eq!(PromotionsModule::new().dependencies(), &["sales"]);
}

#[test]
fn manifest_json_matches_module_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(parsed["id"], "promotions");

    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, PromotionsModule::new().dependencies().to_vec());
}

#[test]
fn full_lifecycle_through_kernel() {
    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("register promotions");
    assert!(kernel.is_registered("promotions"));

    kernel.load_all().expect("load_all");
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("stop_all");

    assert!(kernel.is_registered("promotions"));
}

#[test]
fn missing_dependency_is_rejected() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("register promotions");
    match kernel.load_all() {
        Err(KernelError::MissingDependency { module, dep }) => {
            assert_eq!(module, "promotions");
            assert_eq!(dep, "sales");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
}

#[test]
fn duplicate_registration_fails() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("first registration");
    match kernel.register(Box::new(PromotionsModule::new())) {
        Err(KernelError::DuplicateModule(id)) => assert_eq!(id, "promotions"),
        other => panic!("expected DuplicateModule, got {other:?}"),
    }
}

#[test]
fn lifecycle_hooks_are_individually_ok() {
    let mut module = PromotionsModule::new();
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn validation_error_carries_field_and_message() {
    let err = PromotionsError::validation("discount_bps", "must be between 0 and 10000");
    assert!(err.to_string().contains("discount_bps"));
    assert!(err.to_string().contains("10000"));
}

/// The manifest is the boot-time capability source for this module, so its
/// permission/capability surface is pinned exactly, as in the purchasing
/// and reporting stubs: widening it (for example adding `write:sales`,
/// which would hand this lifecycle stub a write grant over the sales
/// namespace its discounts are evaluated against, or a `promotions:delete`
/// permission no handler enforces) must fail here rather than silently
/// expand the declared surface before any promotions logic exists in this
/// crate to justify it. The working engine lives in kasirmu-core; this
/// crate owns no handlers yet.
#[test]
fn manifest_permissions_and_capabilities_are_exactly_the_declared_surface() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");

    let strings = |key: &str| -> Vec<&str> {
        parsed[key]
            .as_array()
            .unwrap_or_else(|| panic!("{key} must be an array"))
            .iter()
            .map(|v| {
                v.as_str()
                    .unwrap_or_else(|| panic!("{key} entries must be strings"))
            })
            .collect()
    };

    assert_eq!(
        strings("permissions"),
        ["promotions:view", "promotions:apply", "promotions:manage"]
    );
    assert_eq!(
        strings("capabilities"),
        ["read:promotions", "read:sales", "write:promotions"]
    );
}

/// Error constructors must preserve the exact variant and fields callers
/// match on: a validation refusal for an out-of-range discount must not be
/// silently reclassified (for example as `NotFound`, which callers may
/// treat as "no such promotion" and skip), and a lookup miss must keep the
/// entity/id pair intact for the operator-facing report.
#[test]
fn error_variants_preserve_exact_fields() {
    match PromotionsError::validation("discount_bps", "must be between 0 and 10000") {
        PromotionsError::Validation { field, message } => {
            assert_eq!(field, "discount_bps");
            assert_eq!(message, "must be between 0 and 10000");
        }
        other => panic!("expected Validation, got {other:?}"),
    }

    let err = PromotionsError::NotFound {
        entity: "promotion",
        id: "promo-42".to_string(),
    };
    match &err {
        PromotionsError::NotFound { entity, id } => {
            assert_eq!(*entity, "promotion");
            assert_eq!(id, "promo-42");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert!(std::error::Error::source(&err).is_none());
}

/// A database failure converts into the `Db` variant with the underlying
/// rusqlite error preserved as the source, so `?` in a future repository
/// layer cannot silently downgrade it to a validation-style refusal that
/// callers might retry or swallow differently.
#[test]
fn db_error_converts_with_source_preserved() {
    let err: PromotionsError = rusqlite::Error::InvalidQuery.into();
    assert!(matches!(
        err,
        PromotionsError::Db(rusqlite::Error::InvalidQuery)
    ));
    assert!(std::error::Error::source(&err).is_some());
}

/// Deterministic seeded lifecycle sequence: the stub holds no state, so
/// any interleaving of load/start/stop hooks (including repeats and
/// out-of-order stops a partial kernel shutdown could produce) must stay
/// `Ok` and must never mutate the declared identity or dependency set the
/// kernel ordered it by.
#[test]
fn seeded_lifecycle_sequence_never_fails_or_mutates_identity() {
    let mut module = PromotionsModule;
    let mut state: u64 = 0x0753_2026_1231;
    for step in 0..256 {
        // Numerical Recipes LCG constants; fixed seed, no entropy source.
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        let result = match (state >> 33) % 3 {
            0 => module.on_load(),
            1 => module.on_start(),
            _ => module.on_stop(),
        };
        assert!(result.is_ok(), "step {step} hook failed: {result:?}");
        assert_eq!(module.id(), MODULE_ID, "step {step} mutated id");
        assert_eq!(
            module.dependencies(),
            &["sales"],
            "step {step} mutated dependencies"
        );
    }
}

/// Display is the operator-facing contract of this error type, mirroring
/// the identical `Db`/`NotFound`/`Validation` shape in the giftcards
/// module: a swapped field/message or entity/id rendering would survive
/// the substring assertions above (both halves are still present, just
/// transposed, so a refusal could read as though the message were the
/// field), so pin the whole rendering of every variant.
#[test]
fn error_display_formats_are_exact() {
    assert_eq!(
        PromotionsError::validation("discount_bps", "must be between 0 and 10000").to_string(),
        "validation error on discount_bps: must be between 0 and 10000"
    );
    assert_eq!(
        PromotionsError::NotFound {
            entity: "promotion",
            id: "promo-42".into(),
        }
        .to_string(),
        "not found: promotion promo-42"
    );
    assert_eq!(
        PromotionsError::from(rusqlite::Error::QueryReturnedNoRows).to_string(),
        format!("database error: {}", rusqlite::Error::QueryReturnedNoRows)
    );
}

/// The stub owns no stores and reads no foreign namespace — the working
/// engine lives in kasirmu-core — so it must claim no namespace grants,
/// mirroring the reporting stub. The manifest's `read:sales` capability
/// declares the future cart dependency; it is not a present-tense grant.
/// Claiming `sales` here would pass the kernel's dependency check (sales
/// is a declared dependency) while silently widening the namespace
/// boundary for a module with no repository to justify it, so the empty
/// set is pinned exactly and the migration that adds a repository must
/// widen it deliberately.
#[test]
fn promotions_module_claims_no_namespace_grants() {
    assert!(PromotionsModule::new().namespace_grants().is_empty());
    // Unit-struct construction (clippy::default_constructed_unit_structs);
    // the Default derive stays pinned by the bound assertion, since
    // removing it would otherwise compile clean.
    fn assert_default<T: Default>() {}
    assert_default::<PromotionsModule>();
    assert!(PromotionsModule.namespace_grants().is_empty());
}

/// The manifest pins above parse generic JSON, so they cannot see the
/// kernel schema, mirroring the reporting stub: `ModuleManifest` denies
/// unknown fields and `validate` refuses an empty name and a non-semver
/// version, so a manifest drifting past those rules is one tooling
/// rejects while this crate stays green. Parse the shipped file through
/// the kernel type itself and pin every typed field exactly. In
/// particular the stub owns no stores — the working engine and its
/// tables live in kasirmu-core — so it must claim no
/// `database_namespace` table prefix: a `sales_` prefix would pass
/// generic-JSON pins and kernel format validation alike while silently
/// claiming the sales namespace its discounts are evaluated against.
/// The description's stub claim is pinned for the same reason: the
/// migration that moves the engine here must update it deliberately.
#[test]
fn manifest_passes_kernel_validation_with_exact_typed_fields() {
    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");

    assert_eq!(manifest.id, PromotionsModule::new().id());
    assert_eq!(manifest.name, "Promotions");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(
        manifest.description,
        "Promotion and discount rules: buy-X-get-Y, percentage off, fixed \
         amount off, and time-limited campaigns. Stub: lifecycle only, \
         domain logic not yet migrated."
    );
    assert_eq!(manifest.author, "kasir.mu contributors");
    assert_eq!(
        manifest.dependencies,
        PromotionsModule::new().dependencies()
    );
    assert_eq!(
        manifest.permissions,
        ["promotions:view", "promotions:apply", "promotions:manage"]
    );
    assert_eq!(
        manifest.capabilities,
        ["read:promotions", "read:sales", "write:promotions"]
    );
    assert!(manifest.database_namespace.is_empty());
}

/// The error source chain is part of the contract callers walk when a
/// discount refusal reaches the operator log, mirroring the purchasing
/// stub: `Db` must keep the *original* rusqlite error as its source (the
/// pins above assert a source exists and pin the rendered text, but never
/// downcast the source itself, so a source-chain divergence would destroy
/// the diagnostic a failed promotion lookup needs while staying green),
/// and the leaf variants must claim no source. Validation text must also
/// be carried verbatim from owned and borrowed inputs alike: rule-engine
/// callers build messages with `format!` (owned) and pass static text
/// through `Cow` (borrowed), and neither may be truncated, reworded, or
/// rejected by a narrowed constructor signature when the engine migrates
/// into this crate.
#[test]
fn error_source_chain_and_owned_validation_text() {
    use std::error::Error as _;

    let db: PromotionsError = rusqlite::Error::QueryReturnedNoRows.into();
    let source = db
        .source()
        .expect("Db must keep the wrapped rusqlite error as its source");
    assert!(
        matches!(
            source.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::QueryReturnedNoRows)
        ),
        "Db source must be the original rusqlite error, got {source:?}"
    );
    assert!(
        PromotionsError::validation("discount_bps", "must be between 0 and 10000")
            .source()
            .is_none(),
        "Validation is a leaf error and must claim no source"
    );
    assert!(
        PromotionsError::NotFound {
            entity: "promotion",
            id: "promo-42".to_string(),
        }
        .source()
        .is_none(),
        "NotFound is a leaf error and must claim no source"
    );

    let owned = PromotionsError::validation(
        "discount_bps",
        format!("exceeds maximum for {}", "promo-42"),
    );
    assert!(
        matches!(
            owned,
            PromotionsError::Validation {
                field: "discount_bps",
                ref message
            } if message == "exceeds maximum for promo-42"
        ),
        "owned validation text must be carried verbatim"
    );
    let borrowed = PromotionsError::validation(
        "discount_bps",
        std::borrow::Cow::Borrowed("must be between 0 and 10000"),
    );
    assert!(
        matches!(
            borrowed,
            PromotionsError::Validation { ref message, .. }
                if message == "must be between 0 and 10000"
        ),
        "borrowed validation text must be carried verbatim"
    );
    let cow_owned = PromotionsError::validation(
        "discount_bps",
        std::borrow::Cow::Owned("must be between 0 and 10000".to_string()),
    );
    assert!(
        matches!(
            cow_owned,
            PromotionsError::Validation { ref message, .. }
                if message == "must be between 0 and 10000"
        ),
        "owned Cow validation text must be carried verbatim"
    );
}

/// The manifest capability list is pinned as strings above, but strings
/// alone do not prove what the kernel actually grants this module at
/// boot: `declare_from_manifest` parses each entry and registers it as
/// both required and granted, `load_all` refuses to load when a
/// requirement is ungranted, and the context handed to the module is
/// scoped to exactly that set. Pin the whole path for the shipped
/// manifest: promotions may read the sales cart its discounts are
/// evaluated against and read/write its own namespace, but it must
/// never hold `write:sales` (a discount stub that could write sales
/// rows could fabricate the very sales its discounts attach to), the
/// `promotions:manage` *permission* must not leak into the capability
/// context, and none of the grant may bleed into the sales module's
/// own context.
#[test]
fn manifest_capabilities_grant_exactly_the_declared_context() {
    use foundation::contracts::ModuleContext as _;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");

    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("register promotions");
    kernel
        .declare_from_manifest(MODULE_ID, &manifest.capabilities)
        .expect("shipped manifest capabilities must declare cleanly");

    // Load verifies every declared requirement is granted before any
    // on_load runs, so a clean load/start proves the declared set is
    // satisfiable as shipped, not merely well-formed text.
    kernel
        .load_all()
        .expect("load_all with declared capabilities");
    kernel
        .start_all()
        .expect("start_all with declared capabilities");

    let ctx = kernel.context_for(MODULE_ID);
    assert_eq!(
        ctx.granted_capabilities(),
        ["read:promotions", "read:sales", "write:promotions"],
        "kernel must grant exactly the manifest capability set"
    );
    assert!(ctx.has_capability("read:sales"));
    assert!(
        !ctx.has_capability("write:sales"),
        "promotions must never hold a write grant over sales"
    );
    assert!(
        !ctx.has_capability("promotions:manage"),
        "manifest permissions are not capabilities and must not be granted as such"
    );
    assert!(!ctx.has_capability("read:inventory"));

    let sales_ctx = kernel.context_for("sales");
    assert!(
        sales_ctx.granted_capabilities().is_empty(),
        "promotions grant must not bleed into the sales context"
    );

    kernel.stop_all().expect("stop_all");
}

/// Replay/restart discipline through the kernel, with promotions
/// registered before its sales dependency so dependency order, not
/// registration order, drives the lifecycle. The single-cycle pins
/// above cannot see this surface: a second `start_all` is a replay
/// that must not re-run `on_start` (once the engine migrates here, a
/// double start that re-registered discount handlers could apply a
/// promotion twice to the same cart; the kernel's retry semantics
/// skip already-started modules instead of refusing the replay), a
/// stray `load_all` while started
/// must not demote the module, stop must be replayable, and a restart
/// after stop must come back with exactly the manifest capability set
/// -- no duplicated grants and no `write:sales` creep across the
/// restart boundary, which would hand the discount module a write
/// grant over the sales rows its discounts attach to.
#[test]
fn kernel_replay_and_restart_preserve_exact_grants() {
    use foundation::contracts::ModuleContext as _;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");

    // Recording dependency: the replay assertion below needs to see
    // whether `on_start` actually re-ran, which a status check alone
    // cannot distinguish from a re-run that landed back on Started.
    #[derive(Debug)]
    struct RecordingSales(std::sync::Arc<std::sync::atomic::AtomicUsize>);

    impl Module for RecordingSales {
        fn id(&self) -> ModuleId {
            "sales"
        }

        fn on_start(&mut self) -> ModuleResult {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    let sales_starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("register promotions first");
    kernel
        .register(Box::new(RecordingSales(std::sync::Arc::clone(
            &sales_starts,
        ))))
        .expect("register sales stub");
    kernel
        .declare_from_manifest(MODULE_ID, &manifest.capabilities)
        .expect("shipped manifest capabilities must declare cleanly");

    kernel.load_all().expect("first load_all");
    kernel.load_all().expect("replayed load_all is idempotent");
    kernel.start_all().expect("first start_all");
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get(MODULE_ID),
        Some(&platform_kernel::ModuleStatus::Started)
    );
    assert_eq!(
        kernel.all_statuses().get("sales"),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    kernel
        .load_all()
        .expect("load_all while started is a no-op");
    assert!(kernel.is_started(), "stray load must not demote");
    assert_eq!(
        kernel.all_statuses().get(MODULE_ID),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    // Replay: a retried `start_all` after a full start is refused
    // (only a retry after a partial start resumes), without
    // re-running any `on_start` -- the no-double-registration
    // property this pin exists for, under the kernel's current
    // retry semantics.
    assert_eq!(sales_starts.load(std::sync::atomic::Ordering::SeqCst), 1);
    let err = kernel
        .start_all()
        .expect_err("replayed start_all after a full start is refused");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    assert_eq!(
        sales_starts.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "replayed start_all must not re-run on_start"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get(MODULE_ID),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    kernel.stop_all().expect("first stop_all");
    assert!(!kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get(MODULE_ID),
        Some(&platform_kernel::ModuleStatus::Stopped)
    );
    kernel.stop_all().expect("replayed stop_all is tolerated");

    kernel.start_all().expect("restart after stop");
    assert_eq!(
        sales_starts.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "restart after stop must re-run on_start exactly once"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get(MODULE_ID),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    let ctx = kernel.context_for(MODULE_ID);
    assert_eq!(
        ctx.granted_capabilities(),
        ["read:promotions", "read:sales", "write:promotions"],
        "restart must preserve exactly the manifest capability set"
    );
    assert!(
        !ctx.has_capability("write:sales"),
        "restart must not widen promotions to a write grant over sales"
    );
    assert!(
        kernel
            .context_for("sales")
            .granted_capabilities()
            .is_empty(),
        "promotions grant must not bleed into the sales context on restart"
    );

    kernel.stop_all().expect("stop after restart");
}

/// Failure injection on the dependency edge, mirroring the purchasing
/// stub: the replay pin above proves a healthy kernel orders
/// promotions after sales, but never that a *failing* sales keeps
/// promotions down. That is the ordering property this stub exists to
/// exercise before the discount engine migrates here: if sales fails
/// to load or start, promotions must not advance past it (a discount
/// module running without the sales cart it evaluates against could
/// register handlers against a half-booted sales namespace), the
/// failure must surface naming sales and the phase, and a retry once
/// sales recovers must bring both up — a partial boot at the
/// dependency must not wedge the dependent.
#[test]
fn failing_sales_dependency_never_advances_promotions_and_recovers() {
    use platform_kernel::ModuleStatus;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Sales stand-in whose load/start hooks fail while the shared
    /// flags are set.
    #[derive(Debug)]
    struct FailingSales {
        fail_load: std::sync::Arc<AtomicBool>,
        fail_start: std::sync::Arc<AtomicBool>,
    }

    impl Module for FailingSales {
        fn id(&self) -> ModuleId {
            "sales"
        }

        fn on_load(&mut self) -> ModuleResult {
            if self.fail_load.load(Ordering::SeqCst) {
                return Err(anyhow::anyhow!("sales load failed (injected)"));
            }
            Ok(())
        }

        fn on_start(&mut self) -> ModuleResult {
            if self.fail_start.load(Ordering::SeqCst) {
                return Err(anyhow::anyhow!("sales start failed (injected)"));
            }
            Ok(())
        }
    }

    let fail_load = std::sync::Arc::new(AtomicBool::new(true));
    let fail_start = std::sync::Arc::new(AtomicBool::new(true));
    let mut kernel = Kernel::new();
    // Register promotions FIRST: hook order must come from the declared
    // dependency edge, not registration order.
    kernel
        .register(Box::new(PromotionsModule::new()))
        .expect("register promotions");
    kernel
        .register(Box::new(FailingSales {
            fail_load: std::sync::Arc::clone(&fail_load),
            fail_start: std::sync::Arc::clone(&fail_start),
        }))
        .expect("register sales stand-in");

    // Load phase: sales fails, promotions must stay Registered.
    let err = kernel.load_all().expect_err("sales load failure");
    assert!(
        matches!(
            err,
            KernelError::LifecycleError {
                module: "sales",
                operation: "load",
                ..
            }
        ),
        "expected sales load LifecycleError, got {err:?}"
    );
    assert_eq!(
        kernel.module_status(MODULE_ID),
        Some(ModuleStatus::Registered),
        "promotions must not load before its dependency"
    );
    assert_eq!(
        kernel.module_status("sales"),
        Some(ModuleStatus::Registered)
    );

    // Sales recovers for load but still fails start: both load, then
    // promotions must stay Loaded rather than starting past sales.
    fail_load.store(false, Ordering::SeqCst);
    kernel.load_all().expect("load retry after recovery");
    assert_eq!(kernel.module_status(MODULE_ID), Some(ModuleStatus::Loaded));

    let err = kernel.start_all().expect_err("sales start failure");
    assert!(
        matches!(
            err,
            KernelError::LifecycleError {
                module: "sales",
                operation: "start",
                ..
            }
        ),
        "expected sales start LifecycleError, got {err:?}"
    );
    assert_eq!(
        kernel.module_status(MODULE_ID),
        Some(ModuleStatus::Loaded),
        "promotions must not start before its dependency"
    );
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Loaded));
    assert!(!kernel.is_started(), "kernel must not report started");

    // Full recovery: retry starts both, stop tears both down.
    fail_start.store(false, Ordering::SeqCst);
    kernel.start_all().expect("start retry after recovery");
    assert_eq!(kernel.module_status("sales"), Some(ModuleStatus::Started));
    assert_eq!(kernel.module_status(MODULE_ID), Some(ModuleStatus::Started));
    kernel.stop_all().expect("stop_all");
    assert_eq!(kernel.module_status(MODULE_ID), Some(ModuleStatus::Stopped));
}
