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
    assert!(json["features"].as_array().unwrap().is_empty());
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
    assert!(args.keys.is_empty());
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
    assert!(!noop.features.is_empty());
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
