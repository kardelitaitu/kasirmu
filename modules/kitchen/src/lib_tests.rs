//! Tests for the kitchen module stub lifecycle.

use super::*;
use platform_kernel::Kernel;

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
        .register(Box::new(StubModule("terminal")))
        .expect("register terminal stub");
    kernel
}

#[test]
fn module_id_matches_manifest() {
    assert_eq!(KitchenModule::new().id(), "kitchen");
    assert_eq!(MODULE_ID, "kitchen");
}

#[test]
fn declares_sales_and_terminal_dependencies() {
    assert_eq!(
        KitchenModule::new().dependencies(),
        &["sales", "terminal"][..]
    );
}

#[test]
fn manifest_json_matches_module_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(parsed["id"], "kitchen");

    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, KitchenModule::new().dependencies().to_vec());
}

#[test]
fn full_lifecycle_through_kernel() {
    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(KitchenModule::new()))
        .expect("register kitchen");
    assert!(kernel.is_registered("kitchen"));

    kernel.load_all().expect("load_all");
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("stop_all");

    assert!(kernel.is_registered("kitchen"));
}

#[test]
fn partial_dependencies_are_rejected() {
    // Only `sales` is registered; `terminal` is missing.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");
    kernel
        .register(Box::new(KitchenModule::new()))
        .expect("register kitchen");
    assert!(kernel.load_all().is_err());
}

#[test]
fn duplicate_registration_fails() {
    use platform_kernel::{KernelError, ModuleStatus};

    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(KitchenModule::new()))
        .expect("first registration");
    let err = kernel
        .register(Box::new(KitchenModule::new()))
        .expect_err("duplicate registration must refuse");
    assert!(
        matches!(err, KernelError::DuplicateModule(id) if id == "kitchen"),
        "expected DuplicateModule naming kitchen, got {err:?}"
    );
    // The refusal must not replace or wedge the original registration:
    // the first module still loads, starts, and stops under its id.
    assert_eq!(kernel.module_count(), 3);
    assert!(kernel.is_registered("kitchen"));
    kernel.load_all().expect("load_all after refused duplicate");
    kernel
        .start_all()
        .expect("start_all after refused duplicate");
    assert_eq!(
        kernel.module_status("kitchen"),
        Some(ModuleStatus::Started),
        "the original registration must survive a refused duplicate"
    );
    kernel.stop_all().expect("stop_all after refused duplicate");
}

#[test]
fn lifecycle_hooks_are_individually_ok() {
    let mut module = KitchenModule::new();
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn validation_error_carries_field_and_message() {
    let err = KitchenError::validation("station_id", "unknown station");
    assert!(err.to_string().contains("station_id"));
    assert!(err.to_string().contains("unknown station"));
}

#[test]
fn missing_dependency_names_exact_dep_and_load_recovers_after_registration() {
    // Failure injection: `terminal` absent at first load. The refusal
    // must name the exact module/dep pair (not just fail), and the
    // failed load must not poison the kernel — registering the
    // missing dependency and retrying loads cleanly, so a boot that
    // races module registration can recover without a restart.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");
    kernel
        .register(Box::new(KitchenModule::new()))
        .expect("register kitchen");

    match kernel.load_all() {
        Err(platform_kernel::KernelError::MissingDependency { module, dep }) => {
            assert_eq!(module, "kitchen");
            assert_eq!(dep, "terminal");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
    assert!(!kernel.is_loaded());

    kernel
        .register(Box::new(StubModule("terminal")))
        .expect("register terminal stub late");
    kernel.load_all().expect("retry load_all after recovery");
    kernel.start_all().expect("start_all after recovery");
    kernel.stop_all().expect("stop_all after recovery");
}

#[test]
fn lifecycle_replay_refuses_double_start_and_restarts_after_stop() {
    // Replay discipline for the promotion path: a second start_all
    // must not re-run on_start (which will spawn the SLA timer -- a
    // double start could leave two timers escalating the same
    // ticket), a stray load_all while started must neither fail nor
    // demote the module, and a stopped module must restart through a
    // fresh load/start cycle. The kernel's start-retry contract
    // resumes only after a partial start; a replay after a full
    // start is refused, and the counting dependencies pin that the
    // refusal re-runs no hook. Registration
    // order is kitchen-first to pin that dependency order, not
    // registration order, drives the lifecycle.
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Debug)]
    struct CountingStub {
        id: &'static str,
        starts: Arc<AtomicUsize>,
    }

    impl Module for CountingStub {
        fn id(&self) -> ModuleId {
            self.id
        }

        fn on_start(&mut self) -> ModuleResult {
            self.starts.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
    }

    let sales_starts = Arc::new(AtomicUsize::new(0));
    let terminal_starts = Arc::new(AtomicUsize::new(0));
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(KitchenModule::new()))
        .expect("register kitchen first");
    kernel
        .register(Box::new(CountingStub {
            id: "terminal",
            starts: Arc::clone(&terminal_starts),
        }))
        .expect("register terminal stub");
    kernel
        .register(Box::new(CountingStub {
            id: "sales",
            starts: Arc::clone(&sales_starts),
        }))
        .expect("register sales stub");

    kernel.load_all().expect("first load_all");
    kernel.load_all().expect("replayed load_all is idempotent");
    kernel.start_all().expect("first start_all");
    assert!(kernel.is_started());
    assert_eq!(sales_starts.load(Ordering::SeqCst), 1);
    assert_eq!(terminal_starts.load(Ordering::SeqCst), 1);

    kernel
        .load_all()
        .expect("load_all while started is a no-op");
    assert!(kernel.is_started(), "stray load must not demote");
    assert_eq!(
        kernel.all_statuses().get("kitchen"),
        Some(&platform_kernel::ModuleStatus::Started)
    );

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
    let err = kernel
        .start_all()
        .expect_err("second replayed start_all is refused the same way");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    assert_eq!(
        sales_starts.load(Ordering::SeqCst),
        1,
        "replayed start_all must not re-run on_start"
    );
    assert_eq!(
        terminal_starts.load(Ordering::SeqCst),
        1,
        "replayed start_all must not re-run on_start"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get("kitchen"),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    kernel.stop_all().expect("first stop_all");
    assert!(!kernel.is_started());
    kernel.stop_all().expect("replayed stop_all is tolerated");

    kernel.start_all().expect("restart after stop");
    assert_eq!(
        sales_starts.load(Ordering::SeqCst),
        2,
        "restart after stop must re-run on_start exactly once"
    );
    assert_eq!(
        terminal_starts.load(Ordering::SeqCst),
        2,
        "restart after stop must re-run on_start exactly once"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get("kitchen"),
        Some(&platform_kernel::ModuleStatus::Started)
    );
    kernel.stop_all().expect("stop after restart");
}

#[test]
fn error_variants_carry_exact_fields() {
    // Exact variant/field pins: callers match on these shapes, and a
    // field/message swap in `validation` would survive a
    // substring-only assertion.
    match KitchenError::validation("station_id", "unknown station") {
        KitchenError::Validation { field, message } => {
            assert_eq!(field, "station_id");
            assert_eq!(message, "unknown station");
        }
        other => panic!("expected Validation, got {other:?}"),
    }

    match (KitchenError::NotFound {
        entity: "ticket",
        id: "ticket-42".into(),
    }) {
        KitchenError::NotFound { entity, id } => {
            assert_eq!(entity, "ticket");
            assert_eq!(id, "ticket-42");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }

    // A missing-row database error converts through `#[from]` into
    // the Db variant, keeping the rusqlite error as its source.
    let err = KitchenError::from(rusqlite::Error::QueryReturnedNoRows);
    assert!(matches!(err, KitchenError::Db(_)));
    assert!(std::error::Error::source(&err).is_some());
}

#[test]
fn error_displays_are_exact() {
    // Mutation pin: swapping field/message in the Validation
    // display survived substring assertions.
    assert_eq!(
        KitchenError::validation("station_id", "unknown station").to_string(),
        "validation error on station_id: unknown station"
    );
    assert_eq!(
        KitchenError::NotFound {
            entity: "ticket",
            id: "ticket-42".into(),
        }
        .to_string(),
        "not found: ticket ticket-42"
    );
    assert_eq!(
        KitchenError::Internal("plan broke".into()).to_string(),
        "plan broke"
    );
    assert_eq!(
        KitchenError::OrderNotFound("order-9".into()).to_string(),
        "KDS order not found: order-9"
    );
    assert!(
        KitchenError::from(rusqlite::Error::QueryReturnedNoRows)
            .to_string()
            .starts_with("database error: ")
    );
}

#[test]
fn core_error_conversion_is_transparent_and_validation_takes_owned_text() {
    // Mutation pins: the Core arm had no conversion test — wrapping it
    // in Internal, or prefixing its display, survived. The bridge
    // rebuilds its error arms from this variant, so the inner error
    // must arrive untouched.
    let inner = kasirmu_core::CoreError::NotFound {
        entity: "kds_order",
        id: "order-42".into(),
    };
    let inner_display = inner.to_string();
    let err = KitchenError::from(inner);
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_order",
                ..
            })
        ),
        "core failures stay typed: {err:?}"
    );
    assert_eq!(err.to_string(), inner_display, "transparent display");
    // Transparent delegation: source() is the inner error's source.
    let err = KitchenError::from(kasirmu_core::CoreError::from(
        rusqlite::Error::QueryReturnedNoRows,
    ));
    assert!(matches!(err, KitchenError::Core(_)));
    assert!(std::error::Error::source(&err).is_some());

    match KitchenError::validation("station_id", String::from("unknown station")) {
        KitchenError::Validation { field, message } => {
            assert_eq!(field, "station_id");
            assert_eq!(message, "unknown station");
        }
        other => panic!("expected Validation, got {other:?}"),
    }
    match KitchenError::validation("station_id", std::borrow::Cow::Borrowed("borrowed")) {
        KitchenError::Validation { message, .. } => assert_eq!(message, "borrowed"),
        other => panic!("expected Validation, got {other:?}"),
    }
}

#[test]
fn manifest_permissions_and_capabilities_are_exact() {
    // The manifest is the module's declared contract; a permission or
    // capability silently added/dropped in the JSON survived because
    // only id/dependencies were compared.
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    let strings = |key: &str| -> Vec<&str> {
        parsed[key]
            .as_array()
            .expect("manifest field must be an array")
            .iter()
            .map(|v| v.as_str().expect("manifest entry must be a string"))
            .collect()
    };
    assert_eq!(
        strings("permissions"),
        vec![
            "kitchen:view",
            "kitchen:bump",
            "kitchen:route",
            "kitchen:manage"
        ]
    );
    assert_eq!(
        strings("capabilities"),
        vec![
            "read:kitchen",
            "read:sales",
            "read:terminal",
            "write:kitchen"
        ]
    );
}

/// The manifest pins above parse generic JSON, so they cannot see the
/// kernel schema, mirroring the reporting and promotions stubs:
/// `ModuleManifest` denies unknown fields and `validate` refuses an
/// empty name and a non-semver version, so a manifest drifting past
/// those rules is one tooling rejects while this crate stays green.
/// Parse the shipped file through the kernel type itself and pin every
/// typed field exactly. In particular this module owns no stores of
/// its own — ticket tables and the pure router stay in kasirmu-core
/// below the service layer — so it must claim no
/// `database_namespace` table prefix: a `sales_` or `terminal_`
/// prefix would pass generic-JSON pins and kernel format validation
/// alike while silently claiming a dependency namespace its tickets
/// originate from. Description and author are pinned exactly, not by
/// substring or omission, so the promoted-service-layer claim tooling
/// reads can only change deliberately.
#[test]
fn manifest_passes_kernel_validation_with_exact_typed_fields() {
    use platform_kernel::ModuleManifest;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");

    assert_eq!(manifest.id, KitchenModule::new().id());
    assert_eq!(manifest.name, "Kitchen");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(
        manifest.description,
        "Restaurant kitchen operations: order firing, KDS ticket \
         queue and bump, course/table routing, and prep SLA tracking. \
         KDS service layer: runtime-plan routing, chit printing, \
         order/device/routing bodies below the bridge doors."
    );
    assert_eq!(manifest.author, "kasir.mu contributors");
    assert_eq!(manifest.dependencies, KitchenModule::new().dependencies());
    assert_eq!(
        manifest.permissions,
        [
            "kitchen:view",
            "kitchen:bump",
            "kitchen:route",
            "kitchen:manage"
        ]
    );
    assert_eq!(
        manifest.capabilities,
        [
            "read:kitchen",
            "read:sales",
            "read:terminal",
            "write:kitchen"
        ]
    );
    assert!(manifest.database_namespace.is_empty());
    // No repository here reads a foreign namespace through kernel
    // grants — the service layer reaches core tables through the core
    // Store — so the declared grant set stays empty until a
    // repository migration widens it deliberately.
    assert!(KitchenModule::new().namespace_grants().is_empty());
    // Unit-struct construction (clippy::default_constructed_unit_structs);
    // the Default derive stays pinned by the bound assertion, since
    // removing it would otherwise compile clean.
    fn assert_default<T: Default>() {}
    assert_default::<KitchenModule>();
    assert!(KitchenModule.namespace_grants().is_empty());
}
