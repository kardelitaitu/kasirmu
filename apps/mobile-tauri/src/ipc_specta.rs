//! Specta IPC pilot (2026-12-25, docs/plans/_active/plan-specta-ipc-pilot.md).
//!
//! Owns dispatch + generated bindings for the pilot commands
//! (currency / exchange-rates / categories / audit / customers / products / analytics / inventory / reports /
//! edc / qris / local-payment / settings / pos / receivables / shifts /
//! legal-entities / loyalty / fiscal / promotions / locations /
//! stock-transfers / purchasing / auth / staff / void / browser / scale /
//! avatars / regional / bundles / features /
//! products-images / receipt-format / kds-routing / subscription / setup /
//! product-variants / gift-cards / tax / history / branding / refunds /
//! tables / inventory-counts / kds / offline / desktop-link /
//! health / data / memo / kds-device / local-api / payables / email / security /
//! terminals / license / workspaces / updater / hardware / sync).
//! Every other command keeps
//! dispatching through `generate_handler!` in `app_builder`.
//! The builder registry (`collect_commands!`) lives in the
//! `ipc_specta_builder.rs` sibling so neither file crosses the
//! 1000-line budget; `PILOT_COMMANDS` stays here.
//!
//! Foundation slice (2026-12-25): also collects the KDS domain events
//! (`kds:orders-changed`, `kds:course-fired`) via `collect_events!`;
//! payload shapes live in `kasirmu_bridge::kds`, shells own event names.
//! `app_builder` mounts the events in setup so typed emit works.
//!
//! Make-or-break invariant: generated TS calls `loggedInvoke`
//! (timing + ERR-06 + IPC timeout), never raw Tauri invoke. The exporter
//! rewrites the generated import and refuses to write a file that still
//! references `@tauri-apps/api/core`.

use serde::{Deserialize, Serialize};

#[path = "ipc_specta_builder.rs"]
mod registry;
pub(crate) use registry::builder;

/// Command names dispatched through the Specta builder in this shell.
pub(crate) const PILOT_COMMANDS: &[&str] = &[
    "currency_info",
    "list_currencies_scoped",
    "get_default_currency",
    "get_default_currency_scoped",
    "set_default_currency_scoped",
    "list_exchange_rates_scoped",
    "list_latest_exchange_rates_scoped",
    "create_exchange_rate_scoped",
    "delete_exchange_rate_scoped",
    "get_latest_exchange_rate_scoped",
    "list_categories_scoped",
    "create_category_scoped",
    "update_category_scoped",
    "delete_category_scoped",
    "list_audit_log_scoped",
    "list_security_events_scoped",
    "get_audit_review_status_scoped",
    "mark_audit_reviewed_scoped",
    "export_audit_log_scoped",
    "export_security_events_scoped",
    "list_customers_scoped",
    "get_customer_scoped",
    "create_customer_scoped",
    "update_customer_scoped",
    "delete_customer_scoped",
    "search_customers_scoped",
    "get_customer_history_scoped",
    "adjust_stock_scoped",
    "list_products_scoped",
    "list_warehouse_products_scoped",
    "lookup_by_barcode_scoped",
    "lookup_product_by_sku_scoped",
    "create_product_scoped",
    "update_product_scoped",
    "get_product_track_serial_scoped",
    "get_product_track_serial_batch_scoped",
    "record_product_search_scoped",
    "delete_product_scoped",
    "get_recipe_scoped",
    "set_recipe_scoped",
    "delete_recipe_scoped",
    "get_staff_analytics_scoped",
    "get_staff_analytics_daily_scoped",
    "create_inventory_location",
    "list_inventory_locations",
    "update_inventory_location",
    "deactivate_inventory_location",
    "get_workspace_locations_scoped",
    "invalidate_location_cache_scoped",
    "set_workspace_inventory_locations",
    "get_workspace_inventory_locations",
    "start_inventory_shift",
    "end_inventory_shift",
    "get_active_inventory_shift",
    "list_inventory_shifts",
    "create_inventory_transaction",
    "list_inventory_transactions",
    "list_inventory_transactions_for_shift",
    "get_inventory_transaction",
    "set_stock_threshold",
    "get_stock_thresholds",
    "delete_stock_threshold",
    "get_low_stock_alerts_at_location_scoped",
    "active_stock_alerts_scoped",
    "acknowledge_stock_alert_scoped",
    "finalize_sale",
    "void_pending_sale",
    "get_menu_engineering_scoped",
    "get_sale_line_margins_scoped",
    "get_daily_revenue_scoped",
    "get_weekly_revenue_scoped",
    "get_monthly_revenue_scoped",
    "get_top_products_scoped",
    "get_category_popularity_scoped",
    "get_category_popularity_trend_scoped",
    "get_category_forecast_scoped",
    "get_hourly_heatmap_scoped",
    "get_low_stock_alerts_scoped",
    "get_category_breakdown_scoped",
    "get_piutang_collections_scoped",
    "get_payment_method_breakdown_scoped",
    "get_voided_sales_summary_scoped",
    "get_voided_items_scoped",
    "get_basket_size_scoped",
    "get_basket_size_trend_scoped",
    "get_customer_split_scoped",
    "get_discounts_summary_scoped",
    "get_inventory_turnover_scoped",
    "get_inventory_trend_scoped",
    "get_table_turnover_scoped",
    "get_hourly_occupancy_scoped",
    "build_custom_report_scoped",
    "edc_terminal_status_scoped",
    "edc_sale",
    "edc_refund",
    "edc_void",
    "edc_settle",
    "edc_inquiry",
    "list_edc_terminals_scoped",
    "create_edc_terminal_scoped",
    "update_edc_terminal_scoped",
    "delete_edc_terminal_scoped",
    "qris_auto_charge_scoped",
    "qris_auto_status_scoped",
    "get_qris_listener_status_scoped",
    "open_qris_listener_settings_scoped",
    "simulate_qris_notification_scoped",
    "get_local_payment_methods_scoped",
    "set_local_payment_methods_scoped",
    "get_payment_gateway_config_scoped",
    "list_payment_gateways_scoped",
    "set_payment_gateway_config_scoped",
    "delete_payment_gateway_scoped",
    "get_receipt_settings_scoped",
    "set_receipt_settings_scoped",
    "get_store_settings_scoped",
    "set_store_settings_scoped",
    "get_credit_settings_scoped",
    "set_credit_settings_scoped",
    "list_credit_sales_scoped",
    "settle_credit_scoped",
    "get_hardware_settings_scoped",
    "set_hardware_settings_scoped",
    "get_user_preferences_scoped",
    "set_user_preferences_scoped",
    "get_setting_scoped",
    "gateway_status",
    "set_setting_scoped",
    "set_settings_scoped",
    "get_deployment_info",
    "set_cart_discount_scoped",
    "start_sale_scoped",
    "add_line_scoped",
    "override_line_price_scoped",
    "set_line_course_scoped",
    "publish_course_fired_scoped",
    "override_cart_deduction_location_scoped",
    "get_cart_deduction_location_scoped",
    "compute_cart_tax_scoped",
    "hold_cart_scoped",
    "list_held_carts_scoped",
    "list_open_bills_scoped",
    "get_held_cart_scoped",
    "delete_held_cart_scoped",
    "preview_promoted_total_scoped",
    "preview_promoted_total_from_lines_scoped",
    "complete_sale_with_resolved_shortfalls_scoped",
    "complete_sale_scoped",
    "list_ledger_accounts_scoped",
    "seed_ledger_chart_scoped",
    "list_ledger_mappings_scoped",
    "upsert_ledger_mapping_scoped",
    "set_ledger_mapping_active_scoped",
    "get_ledger_trial_balance_scoped",
    "get_ledger_income_statement_scoped",
    "get_ledger_balance_sheet_scoped",
    "list_ledger_journals_scoped",
    "get_ledger_journal_scoped",
    "reverse_ledger_journal_scoped",
    "list_ledger_periods_scoped",
    "close_ledger_period_scoped",
    "reopen_ledger_period_scoped",
    "list_receivables_scoped",
    "list_customer_receivables_scoped",
    "get_receivable_scoped",
    "get_customer_receivables_summary_scoped",
    "create_receivable_scoped",
    "record_receivable_payment_scoped",
    "write_off_receivable_scoped",
    "get_ar_aging_report_scoped",
    "open_shift_scoped",
    "close_shift_scoped",
    "get_active_shift_scoped",
    "list_shifts_scoped",
    "get_shift_scoped",
    "create_cash_payout_scoped",
    "get_shift_report_scoped",
    "get_shift_expected_cash_scoped",
    "list_legal_entities_scoped",
    "get_legal_entity_scoped",
    "create_legal_entity_scoped",
    "update_legal_entity_scoped",
    "get_loyalty_account_scoped",
    "list_loyalty_accounts_scoped",
    "earn_loyalty_points_scoped",
    "redeem_loyalty_points_scoped",
    "list_loyalty_tiers_scoped",
    "update_loyalty_tier_scoped",
    "get_points_value_scoped",
    "get_or_create_loyalty_account_scoped",
    "get_document_number_sequence_scoped",
    "upsert_document_number_sequence_scoped",
    "list_document_number_sequences_scoped",
    "list_document_number_sequences_for_entity_scoped",
    "list_fiscal_schemes_scoped",
    "issue_tax_invoice_scoped",
    "get_sale_statutory_number_scoped",
    "list_promotions_scoped",
    "get_promotion_scoped",
    "create_promotion_scoped",
    "update_promotion_scoped",
    "delete_promotion_scoped",
    "apply_promotion_scoped",
    "get_sale_promotions_scoped",
    "list_locations_scoped",
    "get_location_profile_scoped",
    "get_primary_location_scoped",
    "create_location_profile_scoped",
    "update_location_profile_scoped",
    "set_primary_location_scoped",
    "delete_location_profile_scoped",
    "get_location_ticket_prefix_scoped",
    "set_location_ticket_prefix_scoped",
    "create_stock_transfer_scoped",
    "get_stock_transfer_scoped",
    "list_stock_transfers_scoped",
    "list_in_transit_transfers_scoped",
    "get_stock_transfer_lines_scoped",
    "add_stock_transfer_line_scoped",
    "remove_stock_transfer_line_scoped",
    "send_stock_transfer_scoped",
    "receive_stock_transfer_scoped",
    "cancel_stock_transfer_scoped",
    "list_suppliers_scoped",
    "get_supplier_scoped",
    "create_supplier_scoped",
    "update_supplier_scoped",
    "list_purchase_orders_scoped",
    "get_purchase_order_scoped",
    "create_purchase_order_scoped",
    "update_po_status_scoped",
    "receive_purchase_order_scoped",
    "receive_purchase_order_with_lines_scoped",
    "staff_check_username",
    "staff_login",
    "create_session",
    "list_organizations",
    "switch_organization",
    "impersonate_user_scoped",
    "has_users",
    "destroy_session",
    "session_keepalive",
    "verify_pin",
    "refresh_picker_ticket",
    "list_staff_scoped",
    "get_staff_profile_scoped",
    "list_roles_scoped",
    "list_permission_keys_scoped",
    "create_role_scoped",
    "update_role_scoped",
    "delete_role_scoped",
    "list_role_holders_scoped",
    "delete_staff_scoped",
    "restore_staff_scoped",
    "list_staff_trash_scoped",
    "restore_role_scoped",
    "list_role_trash_scoped",
    "create_staff_scoped",
    "update_staff_scoped",
    "bootstrap_owner",
    "void_sale_scoped",
    "open_product_images",
    "read_scale_weight_scoped",
    "list_scale_devices_scoped",
    "set_avatar_scoped",
    "clear_avatar_scoped",
    "get_own_avatar_scoped",
    "get_regional_config_scoped",
    "set_regional_config_scoped",
    "get_active_market_profile_scoped",
    "list_bundles_scoped",
    "get_bundle_scoped",
    "create_bundle_scoped",
    "update_bundle_scoped",
    "delete_bundle_scoped",
    "lookup_bundle_by_sku_scoped",
    "list_all_features",
    "list_all_features_scoped",
    "set_features_bulk",
    "set_feature",
    "products_set_image_scoped",
    "products_clear_image_scoped",
    "products_list_images_scoped",
    "get_receipt_format_scoped",
    "set_receipt_layout_scoped",
    "set_receipt_content_scoped",
    "get_kds_routing_rules_scoped",
    "save_kds_routing_rules_scoped",
    "get_subscription_capabilities",
    "explain_feature_availability_scoped",
    "get_over_quota_report",
    "get_over_quota_report_scoped",
    "get_enabled_features",
    "get_preset_features",
    "get_first_run_state",
    "provision_device",
    "seed_default_roles_scoped",
    "list_product_variants_scoped",
    "get_product_variant_scoped",
    "create_product_variant_scoped",
    "update_product_variant_scoped",
    "delete_product_variant_scoped",
    "issue_gift_card_scoped",
    "get_gift_card_scoped",
    "list_gift_cards_scoped",
    "get_gift_card_balance_scoped",
    "redeem_gift_card_scoped",
    "top_up_gift_card_scoped",
    "freeze_gift_card_scoped",
    "unfreeze_gift_card_scoped",
    "list_tax_rates_scoped",
    "create_tax_rate_scoped",
    "update_tax_rate_scoped",
    "delete_tax_rate_scoped",
    "get_tax_rate_dependency_counts_scoped",
    "list_category_tax_rates_scoped",
    "set_category_tax_rates_scoped",
    "list_tax_rate_rounding_modes_scoped",
    "list_sales_scoped",
    "get_sale_scoped",
    "export_daily_summary_scoped",
    "export_sales_by_hour_scoped",
    "export_eod_report_scoped",
    "stamp_faktur_pajak_scoped",
    "create_faktur_pengganti_scoped",
    "get_brand_settings_scoped",
    "get_brand_settings",
    "set_brand_primary_colour_scoped",
    "set_brand_store_name_scoped",
    "set_brand_logo_path_scoped",
    "process_refund_scoped",
    "lookup_sale_by_receipt_barcode_scoped",
    "list_refunds_scoped",
    "list_tables_scoped",
    "get_table_scoped",
    "list_sections_scoped",
    "create_table_scoped",
    "update_table_scoped",
    "delete_table_scoped",
    "update_table_status_scoped",
    "assign_table_order_scoped",
    "release_table_scoped",
    "claim_table_lease_scoped",
    "release_table_lease_scoped",
    "create_stock_count_scoped",
    "get_stock_count_scoped",
    "list_stock_counts_scoped",
    "get_count_lines_scoped",
    "add_count_line_scoped",
    "update_count_line_scoped",
    "remove_count_line_scoped",
    "complete_stock_count_scoped",
    "update_stock_count_status_scoped",
    "list_stock_adjustments_scoped",
    "list_kds_orders_scoped",
    "get_kds_queue_scoped",
    "update_kds_order_items_scoped",
    "update_kds_status_scoped",
    "create_kds_order_from_sale_scoped",
    "get_kds_order_scoped",
    "print_kds_chit_scoped",
    "get_kds_order_lines_scoped",
    "update_kds_line_item_status_scoped",
    "enqueue_offline_scoped",
    "list_pending_offline_scoped",
    "list_all_offline_scoped",
    "offline_queue_status_summary_scoped",
    "pending_offline_count_scoped",
    "retry_offline_sync_scoped",
    "delete_offline_item_scoped",
    "requeue_remote_failure_scoped",
    "list_remote_failures_scoped",
    "link_device_google",
    "request_email_login_code",
    "verify_email_login_code",
    "login_with_email_password",
    "link_device_email_request",
    "link_device_email_consume",
    "start_device_pairing",
    "poll_device_pairing",
    "ping",
    "version",
    "version_scoped",
    "get_device_id",
    "get_local_ip",
    "get_build_fingerprint",
    "get_storage_health",
    "export_diagnostics",
    "record_crash_report",
    "export_data",
    "import_preview",
    "import_data",
    "create_backup_to",
    "export_data_without_session",
    "list_active_memos_scoped",
    "acknowledge_memo_scoped",
    "register_kds_device_scoped",
    "list_kds_devices_scoped",
    "notify_memory_pressure",
    "get_device_binding_scoped",
    "clear_device_binding_scoped",
    "set_device_binding_scoped",
    "list_terminals_scoped",
    "get_terminal_scoped",
    "register_terminal_scoped",
    "update_terminal_scoped",
    "ping_terminal_scoped",
    "delete_terminal_scoped",
    "list_terminal_overrides_scoped",
    "set_terminal_override_scoped",
    "delete_terminal_override_scoped",
    "get_license_status",
    "check_license_status_scoped",
    "list_workspaces",
    "list_workspace_screens",
    "list_all_workspaces_scoped",
    "resolve_boot_store",
    "check_app_update",
    "start_apk_download",
    "prepare_and_launch_update",
    "open_cash_drawer_scoped",
    "print_receipt_scoped",
    "print_sales_receipt_scoped",
    "print_edc_settlement_slip_scoped",
    "print_kasbon_settlement_slip_scoped",
    "list_scanners_scoped",
    "start_scanner_scoped",
    "stop_scanner_scoped",
    "list_displays_scoped",
    "display_show_scoped",
    "display_clear_scoped",
    "discover_hardware_scoped",
    "get_sync_settings_scoped",
    "update_sync_settings_scoped",
    "sync_run_scoped",
    "request_sync_token_scoped",
    "get_sync_plan_scoped",
    "test_sync_connection",
    "test_sync_connection_scoped",
    "sync_pull_scoped",
    "list_sync_conflicts_scoped",
    "resolve_sync_conflict_scoped",
];

/// `kds:orders-changed` — bare KDS refetch signal (payload JSON `null`).
/// Transparent wrapper over the bridge payload: the bridge is tauri-free
/// and cannot derive `tauri_specta::Event`, so the shell owns the event
/// name while the payload shape stays shared. Foundation slice
/// 2026-12-25; UI call sites still listen by string name this slice.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(transparent)]
#[tauri_specta(event_name = "kds:orders-changed")]
pub struct KdsOrdersChangedEvent(pub kasirmu_bridge::kds::KdsOrdersChanged);

/// `kds:course-fired` — a course was fired for an order (see bridge
/// payload for the raw-LAN-frame caveat).
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type, tauri_specta::Event)]
#[serde(transparent)]
#[tauri_specta(event_name = "kds:course-fired")]
pub struct KdsCourseFiredEvent(pub kasirmu_bridge::kds::KdsCourseFired);

/// Emit `kds:orders-changed` through the typed event. Wire-identical to
/// the legacy `emit("kds:orders-changed", Value::Null)`: the payload
/// serializes as JSON `null`. Requires `builder().mount_events(app)` in
/// setup (app_builder does this before `app_setup::configure`).
pub fn emit_kds_orders_changed<R: tauri::Runtime>(handle: &tauri::AppHandle<R>) {
    use tauri_specta::Event as _;
    let event = KdsOrdersChangedEvent(kasirmu_bridge::kds::KdsOrdersChanged(()));
    let _ = event.emit(handle);
}

/// Export generated bindings to `path`, routing calls through
/// `loggedInvoke`. Fails rather than writing a raw-invoke file.
///
/// The generator writes to a scratch sibling, never to `path`
/// itself: its output is raw-invoke until routed, so exporting
/// straight to the destination would leave that raw file in place
/// whenever routing then refused, clobbering the previous bindings
/// the UI still compiles against. The scratch name keeps the
/// destination's name plus a non-`.ts` suffix, so even a scratch
/// file orphaned by a killed export is never picked up as bindings.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    let scratch = scratch_path(path)?;
    let result = export_via_scratch(path, &scratch);
    let _ = std::fs::remove_file(&scratch);
    result
}

fn export_via_scratch(path: &std::path::Path, scratch: &std::path::Path) -> Result<(), String> {
    builder()
        .export(specta_typescript::Typescript::default(), scratch)
        .map_err(|e| format!("specta export failed: {e}"))?;
    let generated = std::fs::read_to_string(scratch).map_err(|e| e.to_string())?;
    publish_routed(&generated, path)
}

/// A scratch sibling of `path` unique to this process and call, so
/// concurrent exports to the same destination cannot read each
/// other's half-written generator output. A destination with no
/// file name names no bindings file and is refused before
/// anything is written.
fn scratch_path(path: &std::path::Path) -> Result<std::path::PathBuf, String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let mut name = path
        .file_name()
        .ok_or_else(|| format!("bindings path has no file name: {}", path.display()))?
        .to_os_string();
    name.push(format!(
        ".specta-scratch-{}-{}",
        std::process::id(),
        CALLS.fetch_add(1, Ordering::Relaxed)
    ));
    Ok(path.with_file_name(name))
}

/// Publish generated bindings at `path`, routed through
/// `loggedInvoke`. A routing refusal must leave whatever file is
/// already at `path` untouched: the previous bindings are the ones
/// the UI still compiles against, and a raw-invoke file left in
/// their place would silently bypass `loggedInvoke` (ERR-06 +
/// timeout) on the next build even though the export reported
/// failure.
fn publish_routed(generated: &str, path: &std::path::Path) -> Result<(), String> {
    // Route first, write second: the destination is only ever
    // touched with text that has already passed the guard.
    let routed = route_through_logged_invoke(generated)?;
    std::fs::write(path, routed).map_err(|e| e.to_string())
}

fn route_through_logged_invoke(generated: &str) -> Result<String, String> {
    let mut out = String::from(
        "// @generated by tauri-specta — DO NOT EDIT. Regenerate: scripts/dev/gen-ipc-bindings.sh\n\
         // Specta: currency + categories + audit + customers + products + analytics + inventory + reports +\n\
         // edc + qris + local-payment + settings + pos\n\
         // edc + qris + local-payment + settings + receivables + shifts + legal-entities + loyalty\n\
         // fiscal + promotions + locations + stock-transfers + purchasing + auth + staff\n\
         // void + browser + scale + avatars + regional + bundles + features\n\
         // products-images + receipt-format + kds-routing + subscription + setup + product-variants\n\
         // gift-cards + tax + history + branding + refunds\n\
         // tables + inventory-counts + kds + offline + desktop-link\n         // health + data + memo + kds-device + local-api + payables + email + security\n         // terminals + license + workspaces + updater + hardware + sync\n\
         // (plan-specta-ipc-pilot) +\n\
         // KDS events. Calls route through loggedInvoke (ERR-06 + timeout), never raw invoke.\n",
    );
    let mut replaced = false;
    for line in generated.lines() {
        if line.contains("@tauri-apps/api/core") && line.contains("invoke") {
            out.push_str(
                "import { loggedInvoke as __TAURI_INVOKE } from \"../../utils/logged-invoke\";\n",
            );
            replaced = true;
        } else if line.starts_with("//") && out.contains("@generated") && line.contains("generated")
        {
            continue;
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !replaced {
        return Err(
            "generated bindings had no Tauri invoke import to route through loggedInvoke".into(),
        );
    }
    // tauri-specta rc.29 also emits a type-only InvokeOptions import from
    // @tauri-apps/api/core; that cannot call raw invoke. Any other
    // reference to the module is the raw-invoke leak this guards against.
    if out
        .lines()
        .any(|l| l.contains("@tauri-apps/api/core") && !l.starts_with("import type "))
    {
        return Err("generated bindings still reference raw Tauri invoke".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    /// Regenerates this shell's committed bindings (or `$IPC_BINDINGS_OUT`).
    /// Ignored in normal runs; scripts/dev/gen-ipc-bindings.sh drives it.
    #[test]
    #[ignore = "binding generator; run via scripts/dev/gen-ipc-bindings.sh"]
    fn export_ipc_bindings() {
        const IPC_BINDINGS_OUT_ENV: &str = "IPC_BINDINGS_OUT";
        let out = std::env::var(IPC_BINDINGS_OUT_ENV).unwrap_or_else(|_| {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../ui/src/api/generated/tablet.ts"
            )
            .to_string()
        });
        super::export_bindings(std::path::Path::new(&out)).expect("export bindings");
    }

    #[test]
    fn kds_event_names_and_null_payload_are_wire_stable() {
        use tauri_specta::Event as _;
        assert_eq!(super::KdsOrdersChangedEvent::NAME, "kds:orders-changed");
        assert_eq!(super::KdsCourseFiredEvent::NAME, "kds:course-fired");
        let event = super::KdsOrdersChangedEvent(kasirmu_bridge::kds::KdsOrdersChanged(()));
        assert_eq!(
            serde_json::to_value(&event).expect("serialize event"),
            serde_json::Value::Null
        );
    }

    #[test]
    fn pilot_commands_are_unique() {
        let mut names = super::PILOT_COMMANDS.to_vec();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), super::PILOT_COMMANDS.len());
    }

    #[test]
    fn a_refused_routing_never_touches_the_existing_bindings_file() {
        // The export contract is "refusing to write a file that still
        // references raw Tauri invoke". If the generator shape changes
        // and routing refuses, the previous bindings at the destination
        // must survive byte-for-byte: replacing them with the raw
        // generated file and then reporting failure would leave raw
        // invoke in the tree for the next build to pick up.
        let dir = std::env::temp_dir().join(format!(
            "kasirmu-mobile-specta-refusal-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("bindings.ts");
        std::fs::write(&path, "previous good bindings\n").expect("seed previous bindings");

        let err =
            super::publish_routed("export const x = 1;\n", &path).expect_err("routing refuses");

        assert!(err.contains("no Tauri invoke import"), "{err}");
        assert_eq!(
            std::fs::read_to_string(&path).expect("the previous file is still there"),
            "previous good bindings\n",
            "a refused routing must not clobber the existing bindings"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_bindings_writes_routed_bindings_and_leaves_no_scratch() {
        let dir = std::env::temp_dir().join(format!(
            "kasirmu-mobile-specta-export-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("temp dir");
        let path = dir.join("bindings.ts");
        std::fs::write(&path, "previous good bindings\n").expect("seed previous bindings");

        super::export_bindings(&path).expect("export succeeds");

        let written = std::fs::read_to_string(&path).expect("bindings written");
        assert!(
            written.contains("loggedInvoke"),
            "published bindings route through loggedInvoke"
        );
        assert!(
            !written
                .lines()
                .any(|l| l.contains("@tauri-apps/api/core") && !l.starts_with("import type ")),
            "published bindings carry no raw-invoke reference"
        );
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .expect("read temp dir")
            .map(|e| e.expect("dir entry").file_name())
            .collect();
        entries.sort();
        assert_eq!(
            entries,
            [std::ffi::OsString::from("bindings.ts")],
            "the scratch sibling is removed after a successful export"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_bindings_refuses_a_destination_with_no_file_name() {
        let err = super::export_bindings(std::path::Path::new(".."))
            .expect_err("a destination with no file name is refused");
        assert!(err.contains("no file name"), "{err}");
    }
}
