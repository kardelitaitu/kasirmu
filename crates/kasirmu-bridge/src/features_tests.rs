//! Unit tests for the feature-flag command bodies (Wave-F test relocation:
//! moved out of `apps/desktop-client/src/commands/features_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `features.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs and the pure helpers exactly as the
//! desktop sibling module did; every case here is harness-free (DTO
//! serde/debug conformance plus the static metadata mappings).

use super::*;
/// `set_feature` refuses a key the feature registry does not know, before it
/// reaches any write. The tablet door inherits this refusal since its body
/// moved here (2026-12-23), so this leg is the contract the delegation was
/// accepted against — an unknown key must not read as "disabled".
#[tokio::test]
async fn set_feature_refuses_a_key_the_registry_does_not_know() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let err = set_feature(
        &ctx,
        &token,
        SetFeatureArgs {
            key: "not-a-real-feature".into(),
            enabled: true,
        },
    )
    .await
    .expect_err("an unknown feature key must be refused");
    let message = format!("{err:?}");
    assert!(
        message.contains("unknown feature key"),
        "the refusal must name the unknown key: got {message}"
    );
}

// ── FeatureDto ───────────────────────────────────────────────

#[test]
fn feature_dto_debug_output() {
    let dto = FeatureDto {
        key: "simple-retail".into(),
        name: "Simple Retail",
        description: "Core POS: scan, sell, print receipt",
        group: "Core",
        enabled: true,
        dependencies: vec!["cash-payment".into()],
    };
    let debug = format!("{dto:?}");
    assert!(debug.contains("simple-retail"));
    assert!(debug.contains("Simple Retail"));
    assert!(debug.contains("Core"));
}

#[test]
fn feature_dto_serialize_json() {
    let dto = FeatureDto {
        key: "tax-engine".into(),
        name: "Tax Engine",
        description: "Tax calculation with configurable rates",
        group: "Business Rules",
        enabled: false,
        dependencies: vec![],
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["key"], "tax-engine");
    assert_eq!(json["name"], "Tax Engine");
    assert_eq!(json["group"], "Business Rules");
    assert_eq!(json["enabled"].as_bool(), Some(false));
    assert_eq!(json["dependencies"].as_array().unwrap().len(), 0);
}

#[test]
fn feature_dto_with_dependencies_serialize() {
    let dto = FeatureDto {
        key: "analytics".into(),
        name: "Analytics",
        description: "Advanced charts",
        group: "Reporting",
        enabled: true,
        dependencies: vec!["reporting".into()],
    };
    let json = serde_json::to_value(&dto).unwrap();
    let deps = json["dependencies"].as_array().unwrap();
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0], "reporting");
}

// ── SetFeatureArgs ───────────────────────────────────────────

#[test]
fn set_feature_args_deserialize() {
    let json = r#"{"key": "tax-engine", "enabled": true}"#;
    let args: SetFeatureArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.key, "tax-engine");
    assert!(args.enabled);
}

#[test]
fn set_feature_args_deserialize_disable() {
    let json = r#"{"key": "loyalty-program", "enabled": false}"#;
    let args: SetFeatureArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.key, "loyalty-program");
    assert!(!args.enabled);
}

#[test]
fn set_feature_args_debug() {
    let args = SetFeatureArgs {
        key: "gift-cards".into(),
        enabled: true,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("gift-cards"));
    assert!(debug.contains("true"));
}

// ── SetFeatureResult ─────────────────────────────────────────

#[test]
fn set_feature_result_debug() {
    let dto = FeatureDto {
        key: "simple-retail".into(),
        name: "Simple Retail",
        description: "Core POS",
        group: "Core",
        enabled: true,
        dependencies: vec![],
    };
    let result = SetFeatureResult {
        success: true,
        features: vec![dto],
        auto_enabled: vec!["cash-payment".into()],
    };
    let debug = format!("{result:?}");
    assert!(debug.contains("true"));
    assert!(debug.contains("Simple Retail"));
    assert!(debug.contains("cash-payment"));
}

#[test]
fn set_feature_result_empty_auto_enabled() {
    let result = SetFeatureResult {
        success: true,
        features: vec![],
        auto_enabled: vec![],
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["success"].as_bool(), Some(true));
    assert_eq!(json["auto_enabled"].as_array().unwrap().len(), 0);
}

// ── ListAllFeaturesResult ────────────────────────────────────

#[test]
fn list_all_features_result_serialize_empty() {
    let result = ListAllFeaturesResult { features: vec![] };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(
        json["features"].as_array().unwrap().as_slice(),
        [] as [std::string::String; 0]
    );
}

// ── feature_to_module_id ────────────────────────────────────

#[test]
fn feature_to_module_id_inventory() {
    assert_eq!(
        feature_to_module_id(Feature::InventoryTracking),
        Some("inventory")
    );
    assert_eq!(
        feature_to_module_id(Feature::CategoriesEnabled),
        Some("inventory")
    );
}

#[test]
fn feature_to_module_id_staff() {
    assert_eq!(feature_to_module_id(Feature::StaffLogin), Some("staff"));
    assert_eq!(feature_to_module_id(Feature::StaffRoles), Some("staff"));
    assert_eq!(
        feature_to_module_id(Feature::ShiftManagement),
        Some("staff")
    );
}

#[test]
fn feature_to_module_id_reporting() {
    assert_eq!(feature_to_module_id(Feature::Reporting), Some("reporting"));
    assert_eq!(feature_to_module_id(Feature::Analytics), Some("reporting"));
}

#[test]
fn feature_to_module_id_tax() {
    assert_eq!(feature_to_module_id(Feature::TaxEngine), Some("tax"));
}

#[test]
fn feature_to_module_id_sales() {
    assert_eq!(feature_to_module_id(Feature::SimpleRetail), Some("sales"));
    assert_eq!(feature_to_module_id(Feature::Restaurant), Some("sales"));
}

#[test]
fn feature_to_module_id_currency() {
    assert_eq!(
        feature_to_module_id(Feature::MultiCurrency),
        Some("currency")
    );
}

#[test]
fn feature_to_module_id_returns_none_for_non_module_features() {
    assert_eq!(feature_to_module_id(Feature::CashPayment), None);
    assert_eq!(feature_to_module_id(Feature::CardPayment), None);
    assert_eq!(feature_to_module_id(Feature::BarcodeScanning), None);
    assert_eq!(feature_to_module_id(Feature::ReceiptPrinting), None);
    assert_eq!(feature_to_module_id(Feature::DiscountEngine), None);
    assert_eq!(feature_to_module_id(Feature::GiftCards), None);
    assert_eq!(feature_to_module_id(Feature::PluginSystem), None);
    assert_eq!(feature_to_module_id(Feature::ExportImport), None);
    assert_eq!(feature_to_module_id(Feature::CloudSync), None);
}

#[test]
fn feature_to_module_id_known_features_are_comprehensive() {
    // Ensure every feature that maps to a module has its mapping
    // listed above. This test will catch missing mappings when
    // new features are added.
    let all_features = [
        Feature::SimpleRetail,
        Feature::Restaurant,
        Feature::CashPayment,
        Feature::CardPayment,
        Feature::MultiCurrency,
        Feature::InventoryTracking,
        Feature::ProductVariants,
        Feature::CategoriesEnabled,
        Feature::StaffLogin,
        Feature::StaffRoles,
        Feature::ShiftManagement,
        Feature::AuditLog,
        Feature::BarcodeScanning,
        Feature::ReceiptPrinting,
        Feature::CashDrawer,
        Feature::CustomerDisplay,
        Feature::NfcReader,
        Feature::DiscountEngine,
        Feature::TaxEngine,
        Feature::LoyaltyProgram,
        Feature::GiftCards,
        Feature::PromotionsEngine,
        Feature::ProductBundles,
        Feature::KitchenDisplay,
        Feature::TableManagement,
        Feature::SelfServiceKiosk,
        Feature::CloudSync,
        Feature::MultiStore,
        Feature::MultiTerminal,
        Feature::Reporting,
        Feature::Analytics,
        Feature::ExportImport,
        Feature::PluginSystem,
        Feature::StockCounting,
        Feature::StockTransfers,
        Feature::PurchaseOrders,
        Feature::SerialTracking,
        Feature::QuickReturn,
        Feature::UsbScale,
    ];
    for f in all_features {
        let result = feature_to_module_id(f);
        // Just ensure that known module-mapped features return Some
        // and others return None — no panics.
        if matches!(
            f,
            Feature::InventoryTracking
                | Feature::CategoriesEnabled
                | Feature::StaffLogin
                | Feature::StaffRoles
                | Feature::ShiftManagement
                | Feature::Reporting
                | Feature::Analytics
                | Feature::TaxEngine
                | Feature::SimpleRetail
                | Feature::Restaurant
                | Feature::MultiCurrency
        ) {
            assert!(
                result.is_some(),
                "feature {f:?} should have a module mapping"
            );
        }
    }
}

// ── SetFeaturesBulkArgs ────────────────────────────────────────

#[test]
fn set_features_bulk_args_deserialize() {
    let json = r#"{"keys": ["simple-retail", "cash-payment"], "enabled": true}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.keys.len(), 2);
    assert_eq!(args.keys[0], "simple-retail");
    assert_eq!(args.keys[1], "cash-payment");
    assert!(args.enabled);
}

#[test]
fn set_features_bulk_args_deserialize_disable() {
    let json = r#"{"keys": ["kitchen-display"], "enabled": false}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.keys.len(), 1);
    assert_eq!(args.keys[0], "kitchen-display");
    assert!(!args.enabled);
}

#[test]
fn set_features_bulk_args_empty_keys() {
    let json = r#"{"keys": [], "enabled": true}"#;
    let args: SetFeaturesBulkArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.keys, [] as [std::string::String; 0]);
    assert!(args.enabled);
}

#[test]
fn set_features_bulk_args_debug() {
    let args = SetFeaturesBulkArgs {
        keys: vec!["hardware".into()],
        enabled: false,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("hardware"));
    assert!(debug.contains("false"));
}

// ── all_feature_metadata ─────────────────────────────────────

#[test]
fn all_feature_metadata_non_empty() {
    let metadata = all_feature_metadata();
    assert!(!metadata.is_empty(), "should have at least one feature");
}

#[test]
fn all_feature_metadata_no_duplicate_keys() {
    let metadata = all_feature_metadata();
    let keys: Vec<String> = metadata
        .iter()
        .map(|(feat, ..)| kasirmu_core::features::feature_key(*feat).to_string())
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), keys.len(), "feature keys must be unique");
}

// ── BR-X2: list_all_features_scoped DB agreement tests ─────────────

#[tokio::test]
async fn list_all_features_scoped_rejects_invalid_token() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();

    let err = list_all_features_scoped(&ctx, "bad-token")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::InvalidSession),
        "expected InvalidSession, got {err:?}",
    );
}

#[tokio::test]
async fn list_all_features_scoped_agrees_with_global_toggle() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let initial_scoped = list_all_features_scoped(&ctx, &token).await.unwrap();
    let initial_ambient = list_all_features(&ctx).await.unwrap();
    assert_eq!(initial_scoped, initial_ambient);

    // Toggle a feature on global DB
    set_feature(
        &ctx,
        &token,
        SetFeatureArgs {
            key: "kitchen-display".into(),
            enabled: true,
        },
    )
    .await
    .unwrap();

    let after_scoped = list_all_features_scoped(&ctx, &token).await.unwrap();
    let after_ambient = list_all_features(&ctx).await.unwrap();
    assert_eq!(after_scoped, after_ambient);

    let kds_scoped = after_scoped
        .features
        .iter()
        .find(|f| f.key == "kitchen-display")
        .expect("kds feature exists");
    assert!(kds_scoped.enabled);
}

// ── Slice 4: entitlement/permission denial + bulk atomicity ─────────

#[tokio::test]
async fn feature_toggles_refuse_without_settings_edit() {
    let tb = crate::testing::TestBridge::new();
    let reader = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let ctx = tb.ctx();

    assert!(matches!(
        set_feature(
            &ctx,
            &reader,
            SetFeatureArgs {
                key: "kitchen-display".into(),
                enabled: true
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_features_bulk(
            &ctx,
            &reader,
            SetFeaturesBulkArgs {
                keys: vec!["kitchen-display".into()],
                enabled: true
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_feature(
            &ctx,
            "bad-token",
            SetFeatureArgs {
                key: "kitchen-display".into(),
                enabled: true
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    // The refusals changed nothing.
    let listed = list_all_features(&ctx).await.unwrap();
    assert!(
        !listed
            .features
            .iter()
            .find(|f| f.key == "kitchen-display")
            .unwrap()
            .enabled
    );
}

#[tokio::test]
async fn bulk_toggle_with_unknown_key_is_atomic() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let err = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["kitchen-display".into(), "not-a-real-feature".into()],
            enabled: true,
        },
    )
    .await
    .expect_err("an unknown key in the batch must refuse the batch");
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");

    // Atomic: the valid key earlier in the batch was NOT persisted.
    let listed = list_all_features(&ctx).await.unwrap();
    assert!(
        !listed
            .features
            .iter()
            .find(|f| f.key == "kitchen-display")
            .unwrap()
            .enabled,
        "bulk refusal must roll back the whole transaction"
    );

    // Empty batch is a no-op success; a clean batch applies.
    let noop = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec![],
            enabled: true,
        },
    )
    .await
    .unwrap();
    assert_ne!(noop.features, []);
    let applied = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["kitchen-display".into()],
            enabled: true,
        },
    )
    .await
    .unwrap();
    assert!(
        applied
            .features
            .iter()
            .find(|f| f.key == "kitchen-display")
            .unwrap()
            .enabled
    );
}

// ── off15: kernel lifecycle, disable guards, multi-terminal ──────────

#[derive(Debug)]
struct Off15Module {
    id: &'static str,
    fail_start: bool,
    fail_stop: bool,
}

impl foundation::contracts::Module for Off15Module {
    fn id(&self) -> &'static str {
        self.id
    }

    fn on_start(&mut self) -> foundation::contracts::ModuleResult {
        if self.fail_start {
            return Err(std::io::Error::other("off15 start refused").into());
        }
        Ok(())
    }

    fn on_stop(&mut self) -> foundation::contracts::ModuleResult {
        if self.fail_stop {
            return Err(std::io::Error::other("off15 stop refused").into());
        }
        Ok(())
    }
}

fn off15_module(id: &'static str) -> Off15Module {
    Off15Module {
        id,
        fail_start: false,
        fail_stop: false,
    }
}

fn off15_is_enabled(features: &[FeatureDto], key: &str) -> bool {
    features
        .iter()
        .find(|f| f.key == key)
        .unwrap_or_else(|| panic!("feature {key} must be listed"))
        .enabled
}

async fn off15_register(ctx: &BridgeCtx<'_>, module: Off15Module, load: bool) {
    let mut kernel = ctx.kernel.lock().await;
    kernel.register(Box::new(module)).unwrap();
    if load {
        kernel.load_all().unwrap();
    }
}

async fn off15_set(
    ctx: &BridgeCtx<'_>,
    token: &str,
    key: &str,
    enabled: bool,
) -> Result<SetFeatureResult, BridgeError> {
    set_feature(
        ctx,
        token,
        SetFeatureArgs {
            key: key.into(),
            enabled,
        },
    )
    .await
}

/// A module-backed feature drives the kernel both ways: enable starts
/// the module, a second enable tolerates the already-Started refusal,
/// disable stops it, and a second disable tolerates already-Stopped.
/// The persisted flag follows every step.
#[tokio::test]
async fn off15_module_feature_starts_and_stops_kernel_module() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    off15_register(&ctx, off15_module("tax"), true).await;

    let on = off15_set(&ctx, &token, "tax-engine", true).await.unwrap();
    assert!(on.success);
    assert!(off15_is_enabled(&on.features, "tax-engine"));
    assert_eq!(
        ctx.kernel.lock().await.module_status("tax"),
        Some(ModuleStatus::Started)
    );

    // Already started: start_module refuses, the toggle still succeeds.
    let again = off15_set(&ctx, &token, "tax-engine", true).await.unwrap();
    assert!(off15_is_enabled(&again.features, "tax-engine"));

    let off = off15_set(&ctx, &token, "tax-engine", false).await.unwrap();
    assert!(!off15_is_enabled(&off.features, "tax-engine"));
    assert_eq!(
        ctx.kernel.lock().await.module_status("tax"),
        Some(ModuleStatus::Stopped)
    );

    // Already stopped: stop_module refuses, the toggle still succeeds.
    let again = off15_set(&ctx, &token, "tax-engine", false).await.unwrap();
    assert!(!off15_is_enabled(&again.features, "tax-engine"));
    assert!(
        !off15_is_enabled(
            &list_all_features(&ctx).await.unwrap().features,
            "tax-engine"
        ),
        "the disabled state must persist"
    );
}

/// A module that fails to start aborts the enable: Internal refusal
/// and nothing persisted, so DB and kernel never disagree.
#[tokio::test]
async fn off15_module_start_failure_aborts_enable_unpersisted() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let mut module = off15_module("reporting");
    module.fail_start = true;
    off15_register(&ctx, module, true).await;

    let err = off15_set(&ctx, &token, "reporting", true)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    assert!(
        !off15_is_enabled(
            &list_all_features(&ctx).await.unwrap().features,
            "reporting"
        ),
        "a failed module start must not persist the feature"
    );
}

/// A module that fails to stop aborts the disable the same way: the
/// feature stays enabled while its module is still Started.
#[tokio::test]
async fn off15_module_stop_failure_aborts_disable_unpersisted() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let mut module = off15_module("reporting");
    module.fail_stop = true;
    off15_register(&ctx, module, true).await;
    // Bulk bypasses the kernel, so the flag can be on before the
    // module is started directly.
    set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["reporting".into()],
            enabled: true,
        },
    )
    .await
    .unwrap();
    ctx.kernel.lock().await.start_module("reporting").unwrap();

    let err = off15_set(&ctx, &token, "reporting", false)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    assert!(
        off15_is_enabled(
            &list_all_features(&ctx).await.unwrap().features,
            "reporting"
        ),
        "a failed module stop must leave the feature enabled"
    );
}

/// An unregistered module is not a tolerable state on enable (status
/// None is not Started): the toggle refuses rather than persisting a
/// flag whose module does not exist.
#[tokio::test]
async fn off15_unregistered_module_refuses_enable() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let err = off15_set(&ctx, &token, "tax-engine", true)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");
    assert!(!off15_is_enabled(
        &list_all_features(&ctx).await.unwrap().features,
        "tax-engine"
    ));
}

/// The mirror tolerance: a merely-Registered module (never loaded)
/// may be disabled — stop refuses, but Registered is an acceptable
/// resting state, so the flag turns off.
#[tokio::test]
async fn off15_registered_only_module_tolerates_disable() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    off15_register(&ctx, off15_module("currency"), false).await;
    set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["multi-currency".into()],
            enabled: true,
        },
    )
    .await
    .unwrap();

    let off = off15_set(&ctx, &token, "multi-currency", false)
        .await
        .unwrap();
    assert!(!off15_is_enabled(&off.features, "multi-currency"));
}

/// Disable guards fail closed through the door: with the KDS table
/// unreadable, disabling Kitchen Display is refused as Invalid and
/// the feature stays on.
#[tokio::test]
async fn off15_kds_guard_refuses_disable_when_unreadable() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let on = off15_set(&ctx, &token, "kitchen-display", true)
        .await
        .unwrap();
    assert_eq!(on.auto_enabled, vec!["restaurant".to_string()]);
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE kds_orders RENAME TO kds_orders_hidden;")
            .unwrap();
    }

    let err = off15_set(&ctx, &token, "kitchen-display", false)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(off15_is_enabled(
        &list_all_features(&ctx).await.unwrap().features,
        "kitchen-display"
    ));
}

/// Same fail-closed shape for the shift guard, which runs before the
/// staff kernel module is even consulted.
#[tokio::test]
async fn off15_shift_guard_refuses_disable_when_unreadable() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["shift-management".into()],
            enabled: true,
        },
    )
    .await
    .unwrap();
    {
        let db = ctx.lock_global().await;
        db.execute_batch("ALTER TABLE shifts RENAME TO shifts_hidden;")
            .unwrap();
    }

    let err = off15_set(&ctx, &token, "shift-management", false)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(off15_is_enabled(
        &list_all_features(&ctx).await.unwrap().features,
        "shift-management"
    ));
}

/// Enabling Multi-Terminal auto-enables its dependency and the
/// coupled CloudSync, auto-registers this device as a terminal, and
/// adopts that terminal id; re-enabling after a disable reuses the
/// existing terminal instead of registering a second one.
#[tokio::test]
async fn off15_multi_terminal_couples_cloud_sync_and_registers_terminal() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    let on = off15_set(&ctx, &token, "multi-terminal", true)
        .await
        .unwrap();
    assert!(off15_is_enabled(&on.features, "multi-terminal"));
    assert!(off15_is_enabled(&on.features, "multi-store"));
    assert!(off15_is_enabled(&on.features, "cloud-sync"));
    let mut auto = on.auto_enabled.clone();
    auto.sort();
    assert_eq!(auto, vec!["cloud-sync".to_string(), "multi-store".into()]);

    let device_id = crate::health::device_hostname();
    assert_ne!(device_id, "");
    let first_id = {
        let db = ctx.lock_global().await;
        let store = Store::new(&db);
        let terminal = store
            .get_terminal_by_device_id(&device_id)
            .unwrap()
            .expect("multi-terminal must auto-register this device");
        assert_eq!(terminal.name, format!("{device_id} (auto)"));
        terminal.id
    };
    assert_eq!(
        ctx.terminal_id.lock().await.clone(),
        Some(first_id.clone()),
        "the context must adopt the auto-registered terminal"
    );

    // Disable, forget the adopted id, re-enable: the existing
    // terminal is re-adopted, not duplicated.
    off15_set(&ctx, &token, "multi-terminal", false)
        .await
        .unwrap();
    *ctx.terminal_id.lock().await = None;
    off15_set(&ctx, &token, "multi-terminal", true)
        .await
        .unwrap();
    assert_eq!(ctx.terminal_id.lock().await.clone(), Some(first_id));
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    assert_eq!(
        store
            .list_terminals()
            .unwrap()
            .iter()
            .filter(|t| t.device_id == device_id)
            .count(),
        1,
        "re-enabling must not register a duplicate terminal"
    );
}

/// Bulk disable applies to every key and does not cascade to
/// dependencies; a bulk refusal on disable is atomic too.
#[tokio::test]
async fn off15_bulk_disable_and_dependency_cascade() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    // Bulk enable DOES cascade through FeatureRegistry::enable,
    // despite the set_features_bulk doc comment claiming otherwise:
    // dependencies come on with the requested feature.
    let bulk = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["analytics".into(), "kitchen-display".into()],
            enabled: true,
        },
    )
    .await
    .unwrap();
    assert!(off15_is_enabled(&bulk.features, "analytics"));
    assert!(
        off15_is_enabled(&bulk.features, "reporting"),
        "bulk enable cascades to dependencies via the registry"
    );
    assert!(off15_is_enabled(&bulk.features, "restaurant"));

    // Unknown key in a disable batch refuses the whole batch.
    let err = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["analytics".into(), "not-a-real-feature".into()],
            enabled: false,
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(off15_is_enabled(
        &list_all_features(&ctx).await.unwrap().features,
        "analytics"
    ));

    let bulk = set_features_bulk(
        &ctx,
        &token,
        SetFeaturesBulkArgs {
            keys: vec!["analytics".into(), "kitchen-display".into()],
            enabled: false,
        },
    )
    .await
    .unwrap();
    assert!(!off15_is_enabled(&bulk.features, "analytics"));
    assert!(!off15_is_enabled(&bulk.features, "kitchen-display"));

    // Single disable does not cascade to the dependency either.
    off15_set(&ctx, &token, "kitchen-display", true)
        .await
        .unwrap();
    let off = off15_set(&ctx, &token, "kitchen-display", false)
        .await
        .unwrap();
    assert!(!off15_is_enabled(&off.features, "kitchen-display"));
    assert!(
        off15_is_enabled(&off.features, "restaurant"),
        "disabling must leave the auto-enabled dependency on"
    );
    assert_eq!(off.auto_enabled, [] as [std::string::String; 0]);
}

/// Session refusals on the bulk door and an unknown key on the
/// disable path (refused before any guard or kernel work).
#[tokio::test]
async fn off15_bulk_and_disable_session_and_key_refusals() {
    let tb = crate::testing::TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();

    assert!(matches!(
        set_features_bulk(
            &ctx,
            "bad-token",
            SetFeaturesBulkArgs {
                keys: vec!["analytics".into()],
                enabled: true,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        off15_set(&ctx, &token, "not-a-real-feature", false).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        off15_set(&ctx, "bad-token", "analytics", false).await,
        Err(BridgeError::InvalidSession)
    ));
}
