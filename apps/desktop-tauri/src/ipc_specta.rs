//! Specta IPC pilot (2026-12-25, docs/plans/_active/plan-specta-ipc-pilot.md).
//!
//! Owns dispatch + generated bindings for the pilot commands
//! (currency / exchange-rates / categories / audit / customers / products / analytics / inventory / reports /
//! edc / qris / local-payment / topology / settings / pos / receivables / shifts /
//! legal-entities / loyalty / fiscal / promotions / locations /
//! stock-transfers / purchasing / auth / staff / void / browser / scale /
//! avatars / regional / bundles / features /
//! products-images / receipt-format / kds-routing / subscription / setup /
//! product-variants). Every other command keeps
//! dispatching through `generate_handler!` in `app_builder`.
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

use crate::commands;

/// Command names dispatched through the Specta builder in this shell.
pub(crate) const PILOT_COMMANDS: &[&str] = &[
    "currency_info",
    "currency_info_scoped",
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
    "list_warehouse_products_at_location",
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
    "edc_terminal_status",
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
    "can_save_topology",
    "save_topology_template",
    "load_topology_template",
    "list_topology_templates",
    "delete_topology_template",
    "load_topology",
    "pin_topology_revision",
    "list_topology_revisions",
    "load_topology_revision",
    "get_receipt_settings_scoped",
    "set_receipt_settings_scoped",
    "get_store_settings_scoped",
    "set_store_settings_scoped",
    "set_credit_settings_scoped",
    "list_credit_sales_scoped",
    "settle_credit_scoped",
    "set_hardware_settings_scoped",
    "get_user_preferences_scoped",
    "set_user_preferences_scoped",
    "get_setting",
    "gateway_status",
    "set_setting_scoped",
    "set_settings_scoped",
    "get_credit_settings_scoped",
    "get_setting_scoped",
    "get_hardware_settings_scoped",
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
    "open_product_images_scoped",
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
    "resolve_kds_targets_scoped",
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
    "delete_product_variant_scoped",
    "create_product_variant_scoped",
    "update_product_variant_scoped",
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
pub fn emit_kds_orders_changed(handle: &tauri::AppHandle) {
    use tauri_specta::Event as _;
    let event = KdsOrdersChangedEvent(kasirmu_bridge::kds::KdsOrdersChanged(()));
    let _ = event.emit(handle);
}

/// The Specta builder collecting the pilot commands.
pub(crate) fn builder() -> tauri_specta::Builder<tauri::Wry> {
    tauri_specta::Builder::new()
        .commands(tauri_specta::collect_commands![
            commands::currencies::currency_info,
            commands::currencies::currency_info_scoped,
            commands::currencies::list_currencies_scoped,
            commands::currencies::get_default_currency,
            commands::currencies::get_default_currency_scoped,
            commands::currencies::set_default_currency_scoped,
            commands::exchange_rates::list_exchange_rates_scoped,
            commands::exchange_rates::list_latest_exchange_rates_scoped,
            commands::exchange_rates::create_exchange_rate_scoped,
            commands::exchange_rates::delete_exchange_rate_scoped,
            commands::exchange_rates::get_latest_exchange_rate_scoped,
            commands::categories::list_categories_scoped,
            commands::categories::create_category_scoped,
            commands::categories::update_category_scoped,
            commands::categories::delete_category_scoped,
            commands::audit::list_audit_log_scoped,
            commands::audit::list_security_events_scoped,
            commands::audit::get_audit_review_status_scoped,
            commands::audit::mark_audit_reviewed_scoped,
            commands::audit::export_audit_log_scoped,
            commands::audit::export_security_events_scoped,
            commands::customers::list_customers_scoped,
            commands::customers::get_customer_scoped,
            commands::customers::create_customer_scoped,
            commands::customers::update_customer_scoped,
            commands::customers::delete_customer_scoped,
            commands::customers::search_customers_scoped,
            commands::customers::get_customer_history_scoped,
            commands::products::adjust_stock_scoped,
            commands::products::list_products_scoped,
            commands::products::list_warehouse_products_at_location,
            commands::products::lookup_by_barcode_scoped,
            commands::products::lookup_product_by_sku_scoped,
            commands::products::create_product_scoped,
            commands::products::update_product_scoped,
            commands::products::get_product_track_serial_scoped,
            commands::products::get_product_track_serial_batch_scoped,
            commands::products::record_product_search_scoped,
            commands::products::delete_product_scoped,
            commands::products::get_recipe_scoped,
            commands::products::set_recipe_scoped,
            commands::products::delete_recipe_scoped,
            commands::analytics::get_staff_analytics_scoped,
            commands::analytics::get_staff_analytics_daily_scoped,
            commands::inventory::create_inventory_location,
            commands::inventory::list_inventory_locations,
            commands::inventory::update_inventory_location,
            commands::inventory::deactivate_inventory_location,
            commands::inventory::get_workspace_locations_scoped,
            commands::inventory::invalidate_location_cache_scoped,
            commands::inventory::set_workspace_inventory_locations,
            commands::inventory::get_workspace_inventory_locations,
            commands::inventory::start_inventory_shift,
            commands::inventory::end_inventory_shift,
            commands::inventory::get_active_inventory_shift,
            commands::inventory::list_inventory_shifts,
            commands::inventory::create_inventory_transaction,
            commands::inventory::list_inventory_transactions,
            commands::inventory::list_inventory_transactions_for_shift,
            commands::inventory::get_inventory_transaction,
            commands::inventory::set_stock_threshold,
            commands::inventory::get_stock_thresholds,
            commands::inventory::delete_stock_threshold,
            commands::inventory::get_low_stock_alerts_at_location_scoped,
            commands::inventory::active_stock_alerts_scoped,
            commands::inventory::acknowledge_stock_alert_scoped,
            commands::inventory::finalize_sale,
            commands::inventory::void_pending_sale,
            commands::reports::get_menu_engineering_scoped,
            commands::reports::get_sale_line_margins_scoped,
            commands::reports::get_daily_revenue_scoped,
            commands::reports::get_weekly_revenue_scoped,
            commands::reports::get_monthly_revenue_scoped,
            commands::reports::get_top_products_scoped,
            commands::reports::get_category_popularity_scoped,
            commands::reports::get_category_popularity_trend_scoped,
            commands::reports::get_category_forecast_scoped,
            commands::reports::get_hourly_heatmap_scoped,
            commands::reports::get_low_stock_alerts_scoped,
            commands::reports::get_category_breakdown_scoped,
            commands::reports::get_piutang_collections_scoped,
            commands::reports::get_payment_method_breakdown_scoped,
            commands::reports::get_voided_sales_summary_scoped,
            commands::reports::get_voided_items_scoped,
            commands::reports::get_basket_size_scoped,
            commands::reports::get_basket_size_trend_scoped,
            commands::reports::get_customer_split_scoped,
            commands::reports::get_discounts_summary_scoped,
            commands::reports::get_inventory_turnover_scoped,
            commands::reports::get_inventory_trend_scoped,
            commands::reports::get_table_turnover_scoped,
            commands::reports::get_hourly_occupancy_scoped,
            commands::reports::build_custom_report_scoped,
            commands::edc::edc_terminal_status,
            commands::edc::edc_terminal_status_scoped,
            commands::edc::edc_sale,
            commands::edc::edc_refund,
            commands::edc::edc_void,
            commands::edc::edc_settle,
            commands::edc::edc_inquiry,
            commands::edc::list_edc_terminals_scoped,
            commands::edc::create_edc_terminal_scoped,
            commands::edc::update_edc_terminal_scoped,
            commands::edc::delete_edc_terminal_scoped,
            commands::qris_auto::qris_auto_charge_scoped,
            commands::qris_auto::qris_auto_status_scoped,
            commands::qris_listener::get_qris_listener_status_scoped,
            commands::qris_listener::open_qris_listener_settings_scoped,
            commands::qris_listener::simulate_qris_notification_scoped,
            commands::local_payment::get_local_payment_methods_scoped,
            commands::local_payment::set_local_payment_methods_scoped,
            commands::local_payment::get_payment_gateway_config_scoped,
            commands::local_payment::list_payment_gateways_scoped,
            commands::local_payment::set_payment_gateway_config_scoped,
            commands::local_payment::delete_payment_gateway_scoped,
            commands::topology::can_save_topology,
            commands::topology::save_topology_template,
            commands::topology::load_topology_template,
            commands::topology::list_topology_templates,
            commands::topology::delete_topology_template,
            commands::topology::load_topology,
            commands::topology::pin_topology_revision,
            commands::topology::list_topology_revisions,
            commands::topology::load_topology_revision,
            commands::settings::get_receipt_settings_scoped,
            commands::settings::set_receipt_settings_scoped,
            commands::settings::get_store_settings_scoped,
            commands::settings::set_store_settings_scoped,
            commands::settings::set_credit_settings_scoped,
            commands::settings::list_credit_sales_scoped,
            commands::settings::settle_credit_scoped,
            commands::settings::set_hardware_settings_scoped,
            commands::settings::get_user_preferences_scoped,
            commands::settings::set_user_preferences_scoped,
            commands::settings::get_setting,
            commands::settings::gateway_status,
            commands::settings::set_setting_scoped,
            commands::settings::set_settings_scoped,
            commands::settings::get_credit_settings_scoped,
            commands::settings::get_setting_scoped,
            commands::settings::get_hardware_settings_scoped,
            commands::settings::get_deployment_info,
            commands::pos::set_cart_discount_scoped,
            commands::pos::start_sale_scoped,
            commands::pos::add_line_scoped,
            commands::pos::override_line_price_scoped,
            commands::pos::set_line_course_scoped,
            commands::pos::publish_course_fired_scoped,
            commands::pos::override_cart_deduction_location_scoped,
            commands::pos::get_cart_deduction_location_scoped,
            commands::pos::compute_cart_tax_scoped,
            commands::pos::hold_cart_scoped,
            commands::pos::list_held_carts_scoped,
            commands::pos::list_open_bills_scoped,
            commands::pos::get_held_cart_scoped,
            commands::pos::delete_held_cart_scoped,
            commands::pos::preview_promoted_total_scoped,
            commands::pos::preview_promoted_total_from_lines_scoped,
            commands::pos::complete_sale_with_resolved_shortfalls_scoped,
            commands::pos::complete_sale_scoped,
            commands::receivables::list_receivables_scoped,
            commands::receivables::list_customer_receivables_scoped,
            commands::receivables::get_receivable_scoped,
            commands::receivables::get_customer_receivables_summary_scoped,
            commands::receivables::create_receivable_scoped,
            commands::receivables::record_receivable_payment_scoped,
            commands::receivables::write_off_receivable_scoped,
            commands::receivables::get_ar_aging_report_scoped,
            commands::shifts::open_shift_scoped,
            commands::shifts::close_shift_scoped,
            commands::shifts::get_active_shift_scoped,
            commands::shifts::list_shifts_scoped,
            commands::shifts::get_shift_scoped,
            commands::shifts::create_cash_payout_scoped,
            commands::shifts::get_shift_report_scoped,
            commands::shifts::get_shift_expected_cash_scoped,
            commands::legal_entities::list_legal_entities_scoped,
            commands::legal_entities::get_legal_entity_scoped,
            commands::legal_entities::create_legal_entity_scoped,
            commands::legal_entities::update_legal_entity_scoped,
            commands::loyalty::get_loyalty_account_scoped,
            commands::loyalty::list_loyalty_accounts_scoped,
            commands::loyalty::earn_loyalty_points_scoped,
            commands::loyalty::redeem_loyalty_points_scoped,
            commands::loyalty::list_loyalty_tiers_scoped,
            commands::loyalty::update_loyalty_tier_scoped,
            commands::loyalty::get_points_value_scoped,
            commands::loyalty::get_or_create_loyalty_account_scoped,
            commands::fiscal::get_document_number_sequence_scoped,
            commands::fiscal::upsert_document_number_sequence_scoped,
            commands::fiscal::list_document_number_sequences_scoped,
            commands::fiscal::list_document_number_sequences_for_entity_scoped,
            commands::fiscal::list_fiscal_schemes_scoped,
            commands::fiscal::issue_tax_invoice_scoped,
            commands::fiscal::get_sale_statutory_number_scoped,
            commands::promotions::list_promotions_scoped,
            commands::promotions::get_promotion_scoped,
            commands::promotions::create_promotion_scoped,
            commands::promotions::update_promotion_scoped,
            commands::promotions::delete_promotion_scoped,
            commands::promotions::apply_promotion_scoped,
            commands::promotions::get_sale_promotions_scoped,
            commands::locations::list_locations_scoped,
            commands::locations::get_location_profile_scoped,
            commands::locations::get_primary_location_scoped,
            commands::locations::create_location_profile_scoped,
            commands::locations::update_location_profile_scoped,
            commands::locations::set_primary_location_scoped,
            commands::locations::delete_location_profile_scoped,
            commands::locations::get_location_ticket_prefix_scoped,
            commands::locations::set_location_ticket_prefix_scoped,
            commands::stock_transfers::create_stock_transfer_scoped,
            commands::stock_transfers::get_stock_transfer_scoped,
            commands::stock_transfers::list_stock_transfers_scoped,
            commands::stock_transfers::list_in_transit_transfers_scoped,
            commands::stock_transfers::get_stock_transfer_lines_scoped,
            commands::stock_transfers::add_stock_transfer_line_scoped,
            commands::stock_transfers::remove_stock_transfer_line_scoped,
            commands::stock_transfers::send_stock_transfer_scoped,
            commands::stock_transfers::receive_stock_transfer_scoped,
            commands::stock_transfers::cancel_stock_transfer_scoped,
            commands::purchasing::list_suppliers_scoped,
            commands::purchasing::get_supplier_scoped,
            commands::purchasing::create_supplier_scoped,
            commands::purchasing::update_supplier_scoped,
            commands::purchasing::list_purchase_orders_scoped,
            commands::purchasing::get_purchase_order_scoped,
            commands::purchasing::create_purchase_order_scoped,
            commands::purchasing::update_po_status_scoped,
            commands::purchasing::receive_purchase_order_scoped,
            commands::purchasing::receive_purchase_order_with_lines_scoped,
            commands::auth::staff_check_username,
            commands::auth::staff_login,
            commands::auth::create_session,
            commands::auth::list_organizations,
            commands::auth::switch_organization,
            commands::auth::impersonate_user_scoped,
            commands::auth::has_users,
            commands::auth::destroy_session,
            commands::auth::session_keepalive,
            commands::auth::verify_pin,
            commands::auth::refresh_picker_ticket,
            commands::staff::list_staff_scoped,
            commands::staff::get_staff_profile_scoped,
            commands::staff::list_roles_scoped,
            commands::staff::list_permission_keys_scoped,
            commands::staff::create_role_scoped,
            commands::staff::update_role_scoped,
            commands::staff::delete_role_scoped,
            commands::staff::list_role_holders_scoped,
            commands::staff::delete_staff_scoped,
            commands::staff::restore_staff_scoped,
            commands::staff::list_staff_trash_scoped,
            commands::staff::restore_role_scoped,
            commands::staff::list_role_trash_scoped,
            commands::staff::create_staff_scoped,
            commands::staff::update_staff_scoped,
            commands::staff::bootstrap_owner,
            commands::void::void_sale_scoped,
            commands::browser::open_product_images_scoped,
            commands::scale::read_scale_weight_scoped,
            commands::scale::list_scale_devices_scoped,
            commands::avatars::set_avatar_scoped,
            commands::avatars::clear_avatar_scoped,
            commands::avatars::get_own_avatar_scoped,
            commands::regional::get_regional_config_scoped,
            commands::regional::set_regional_config_scoped,
            commands::regional::get_active_market_profile_scoped,
            commands::bundles::list_bundles_scoped,
            commands::bundles::get_bundle_scoped,
            commands::bundles::create_bundle_scoped,
            commands::bundles::update_bundle_scoped,
            commands::bundles::delete_bundle_scoped,
            commands::bundles::lookup_bundle_by_sku_scoped,
            commands::features::list_all_features,
            commands::features::list_all_features_scoped,
            commands::features::set_features_bulk,
            commands::features::set_feature,
            commands::products_images::products_set_image_scoped,
            commands::products_images::products_clear_image_scoped,
            commands::products_images::products_list_images_scoped,
            commands::receipt_format::get_receipt_format_scoped,
            commands::receipt_format::set_receipt_layout_scoped,
            commands::receipt_format::set_receipt_content_scoped,
            commands::kds_routing::resolve_kds_targets_scoped,
            commands::kds_routing::get_kds_routing_rules_scoped,
            commands::kds_routing::save_kds_routing_rules_scoped,
            commands::subscription::get_subscription_capabilities,
            commands::subscription::explain_feature_availability_scoped,
            commands::subscription::get_over_quota_report,
            commands::subscription::get_over_quota_report_scoped,
            commands::setup::get_enabled_features,
            commands::setup::get_preset_features,
            commands::setup::get_first_run_state,
            commands::setup::provision_device,
            commands::setup::seed_default_roles_scoped,
            commands::product_variants::list_product_variants_scoped,
            commands::product_variants::get_product_variant_scoped,
            commands::product_variants::delete_product_variant_scoped,
            commands::product_variants::create_product_variant_scoped,
            commands::product_variants::update_product_variant_scoped,
        ])
        // apply_topology_diff is deliberately NOT collected: it takes
        // twelve parameters (eleven wire args + State) and specta
        // rc.28's SpectaFn impls stop at ten, so #[specta::specta] on
        // it does not compile. It keeps dispatching through
        // generate_handler! with its flat wire payload unchanged; only
        // its DTO types are exported here so ui/src/api/topology.ts
        // still consumes generated shapes for the hand wrapper.
        .typ::<kasirmu_bridge::workspaces::CreateInstanceRequest>()
        .typ::<kasirmu_bridge::topology::model::UpdateInstanceRequest>()
        .typ::<kasirmu_bridge::topology::commands::TopologyApplyResult>()
        .events(tauri_specta::collect_events![
            KdsOrdersChangedEvent,
            KdsCourseFiredEvent,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Throw)
        // Money crosses IPC as TS `number`; values stay within the JS
        // safe-integer bound (|v| <= 2^53 - 1) by POS construction.
        .dangerously_cast_bigints_to_number()
}

/// Export generated bindings to `path`, routing calls through
/// `loggedInvoke`. Fails rather than writing a raw-invoke file.
pub fn export_bindings(path: &std::path::Path) -> Result<(), String> {
    builder()
        .export(specta_typescript::Typescript::default(), path)
        .map_err(|e| format!("specta export failed: {e}"))?;
    let generated = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    let routed = route_through_logged_invoke(&generated)?;
    std::fs::write(path, routed).map_err(|e| e.to_string())
}

fn route_through_logged_invoke(generated: &str) -> Result<String, String> {
    let mut out = String::from(
        "// @generated by tauri-specta — DO NOT EDIT. Regenerate: scripts/dev/gen-ipc-bindings.sh\n\
         // Specta: currency + categories + audit + customers + products + analytics + inventory + reports +\n\
         // edc + qris + local-payment + topology (desktop-only) + settings + pos\n\
         // edc + qris + local-payment + topology (desktop-only) + settings + receivables + shifts + legal-entities + loyalty\n\
         // fiscal + promotions + locations + stock-transfers + purchasing + auth + staff\n\
         // void + browser + scale + avatars + regional + bundles + features\n\
         // products-images + receipt-format + kds-routing + subscription + setup + product-variants\n\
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
    if out.contains("@tauri-apps/api/core") {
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
        let out = std::env::var("IPC_BINDINGS_OUT").unwrap_or_else(|_| {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../ui/src/api/generated/desktop.ts"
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
}
