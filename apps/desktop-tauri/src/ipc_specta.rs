//! Specta IPC pilot (2026-12-25, docs/plans/_active/plan-specta-ipc-pilot.md).
//!
//! Owns dispatch + generated bindings for the pilot commands
//! (currency / exchange-rates / categories / audit / customers / products / analytics / inventory / reports /
//! edc / qris / local-payment / topology / settings / pos / receivables / shifts /
//! legal-entities / loyalty / fiscal / promotions / locations /
//! stock-transfers / purchasing / auth / staff / void / browser / scale /
//! avatars / regional / bundles / features /
//! products-images / receipt-format / kds-routing / subscription / setup /
//! product-variants / gift-cards / tax / history / branding / refunds /
//! tables / inventory-counts / kds / offline / desktop-link /
//! health / data / memo / kds-device / local-api / payables / email / security /
//! terminals / license / workspaces / hardware / sync).
//! Every other command keeps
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

#[path = "ipc_specta_export.rs"]
mod export;
pub use export::export_bindings;

#[path = "ipc_specta_pilot.rs"]
mod pilot;
pub(crate) use pilot::PILOT_COMMANDS;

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
            commands::gift_cards::issue_gift_card_scoped,
            commands::gift_cards::get_gift_card_scoped,
            commands::gift_cards::list_gift_cards_scoped,
            commands::gift_cards::get_gift_card_balance_scoped,
            commands::gift_cards::redeem_gift_card_scoped,
            commands::gift_cards::top_up_gift_card_scoped,
            commands::gift_cards::freeze_gift_card_scoped,
            commands::gift_cards::unfreeze_gift_card_scoped,
            commands::tax::list_tax_rates_scoped,
            commands::tax::create_tax_rate_scoped,
            commands::tax::update_tax_rate_scoped,
            commands::tax::delete_tax_rate_scoped,
            commands::tax::get_tax_rate_dependency_counts_scoped,
            commands::tax::list_category_tax_rates_scoped,
            commands::tax::set_category_tax_rates_scoped,
            commands::tax::list_tax_rate_rounding_modes_scoped,
            commands::history::list_sales_scoped,
            commands::history::get_sale_scoped,
            commands::history::export_daily_summary_scoped,
            commands::history::export_sales_by_hour_scoped,
            commands::history::export_eod_report_scoped,
            commands::history::stamp_faktur_pajak_scoped,
            commands::history::create_faktur_pengganti_scoped,
            commands::branding::get_brand_settings_scoped,
            commands::branding::get_brand_settings,
            commands::branding::set_brand_primary_colour_scoped,
            commands::branding::set_brand_store_name_scoped,
            commands::branding::set_brand_logo_path_scoped,
            commands::branding::pick_logo_file_scoped,
            commands::refunds::process_refund_scoped,
            commands::refunds::lookup_sale_by_receipt_barcode_scoped,
            commands::refunds::list_refunds_scoped,
            commands::tables::list_tables_scoped,
            commands::tables::get_table_scoped,
            commands::tables::list_sections_scoped,
            commands::tables::create_table_scoped,
            commands::tables::update_table_scoped,
            commands::tables::delete_table_scoped,
            commands::tables::update_table_status_scoped,
            commands::tables::assign_table_order_scoped,
            commands::tables::release_table_scoped,
            commands::tables::claim_table_lease_scoped,
            commands::tables::release_table_lease_scoped,
            commands::inventory_counts::create_stock_count_scoped,
            commands::inventory_counts::get_stock_count_scoped,
            commands::inventory_counts::list_stock_counts_scoped,
            commands::inventory_counts::get_count_lines_scoped,
            commands::inventory_counts::add_count_line_scoped,
            commands::inventory_counts::update_count_line_scoped,
            commands::inventory_counts::remove_count_line_scoped,
            commands::inventory_counts::complete_stock_count_scoped,
            commands::inventory_counts::update_stock_count_status_scoped,
            commands::inventory_counts::list_stock_adjustments_scoped,
            commands::kds::list_kds_orders_scoped,
            commands::kds::get_kds_queue_scoped,
            commands::kds::update_kds_order_items_scoped,
            commands::kds::update_kds_status_scoped,
            commands::kds::create_kds_order_from_sale_scoped,
            commands::kds::get_kds_order_scoped,
            commands::kds::print_kds_chit_scoped,
            commands::kds::get_kds_order_lines_scoped,
            commands::kds::update_kds_line_item_status_scoped,
            commands::offline::enqueue_offline_scoped,
            commands::offline::list_pending_offline_scoped,
            commands::offline::list_all_offline_scoped,
            commands::offline::offline_queue_status_summary_scoped,
            commands::offline::pending_offline_count_scoped,
            commands::offline::retry_offline_sync_scoped,
            commands::offline::delete_offline_item_scoped,
            commands::offline::requeue_remote_failure_scoped,
            commands::offline::list_remote_failures_scoped,
            commands::desktop_link::link_device_google,
            commands::desktop_link::request_email_login_code,
            commands::desktop_link::verify_email_login_code,
            commands::desktop_link::login_with_email_password,
            commands::desktop_link::link_device_email_request,
            commands::desktop_link::link_device_email_consume,
            commands::desktop_link::start_device_pairing,
            commands::desktop_link::poll_device_pairing,
            commands::health::ping,
            commands::health::version,
            commands::health::version_scoped,
            commands::health::get_device_id,
            commands::health::get_local_ip,
            commands::health::ping_scoped,
            commands::health::get_device_id_scoped,
            commands::health::get_local_ip_scoped,
            commands::health::get_storage_health,
            commands::health::export_diagnostics,
            commands::health::record_crash_report,
            commands::data::export_data,
            commands::data::import_preview,
            commands::data::import_data,
            commands::data::get_backup_status_scoped,
            commands::data::create_backup_scoped,
            commands::data::list_restore_candidates,
            commands::data::restore_status,
            commands::data::restore_prepare,
            commands::memo::create_memo_scoped,
            commands::memo::publish_memo_scoped,
            commands::memo::list_active_memos_scoped,
            commands::memo::acknowledge_memo_scoped,
            commands::memo::list_authored_memos_scoped,
            commands::memo::stop_memo_scoped,
            commands::memo::revise_memo_scoped,
            commands::kds_device::register_kds_device_scoped,
            commands::kds_device::list_kds_devices_scoped,
            commands::kds_device::get_kds_device_scoped,
            commands::kds_device::update_kds_device_status_scoped,
            commands::kds_device::deactivate_kds_device_scoped,
            commands::kds_device::ack_kds_order_scoped,
            commands::lan_peers::list_pending_lan_peers_scoped,
            commands::lan_peers::approve_lan_peer_scoped,
            commands::lan_peers::reject_lan_peer_scoped,
            commands::local_api::local_api_status_scoped,
            commands::local_api::local_api_set_enabled_scoped,
            commands::local_api::local_api_set_port_scoped,
            commands::local_api::local_api_set_store_scoped,
            commands::local_api::local_api_rotate_secret_scoped,
            commands::local_api::local_api_mint_token_scoped,
            commands::payables::list_payables_scoped,
            commands::payables::create_payable_scoped,
            commands::payables::record_payable_payment_scoped,
            commands::payables::write_off_payable_scoped,
            commands::payables::get_ap_aging_report_scoped,
            commands::email::send_test_report,
            commands::email::save_report_schedule,
            commands::email::get_report_schedule_scoped,
            commands::security::get_key_rotation_info_scoped,
            commands::security::rotate_encryption_key_scoped,
            commands::data::export_data_without_session,
            commands::terminals::list_terminals_scoped,
            commands::terminals::get_terminal_scoped,
            commands::terminals::ping_terminal_scoped,
            commands::terminals::list_terminal_overrides_scoped,
            commands::terminals::list_terminal_profiles_scoped,
            commands::terminals::get_terminal_profile_scoped,
            commands::terminals::get_device_binding_scoped,
            commands::terminals::register_terminal_scoped,
            commands::terminals::update_terminal_scoped,
            commands::terminals::delete_terminal_scoped,
            commands::terminals::set_terminal_override_scoped,
            commands::terminals::delete_terminal_override_scoped,
            commands::terminals::set_terminal_profile_scoped,
            commands::terminals::delete_terminal_profile_scoped,
            commands::terminals::set_device_binding_scoped,
            commands::terminals::clear_device_binding_scoped,
            commands::license::activate_license,
            commands::license::get_machine_id,
            commands::license::get_hardware_fingerprint,
            commands::license::check_license_status,
            commands::license::test_auth_connection,
            commands::license::get_license_status,
            commands::license::get_machine_id_scoped,
            commands::license::get_hardware_fingerprint_scoped,
            commands::license::renew_license_scoped,
            commands::license::check_license_status_scoped,
            commands::license::test_auth_connection_scoped,
            commands::license::get_license_status_scoped,
            commands::license::pause_subscription_scoped,
            commands::license::resume_subscription_scoped,
            commands::workspaces::list_workspaces,
            commands::workspaces::list_workspace_screens,
            commands::workspaces::list_workspaces_scoped,
            commands::workspaces::get_workspace_instance_scoped,
            commands::workspaces::create_workspace_instance_scoped,
            commands::workspaces::update_workspace_instance_scoped,
            commands::workspaces::archive_workspace_instance_scoped,
            commands::workspaces::recover_workspace_instances_scoped,
            commands::workspaces::suspend_surplus_workspace_instances_scoped,
            commands::workspaces::list_workspace_screens_scoped,
            commands::workspaces::set_user_workspace_instances_scoped,
            commands::workspaces::get_user_workspace_instances_scoped,
            commands::workspaces::list_workspaces_for_store_scoped,
            commands::workspaces::list_all_workspaces_scoped,
            commands::workspaces::resolve_boot_store,
            commands::hardware::print_edc_settlement_slip_scoped,
            commands::hardware::print_kasbon_settlement_slip_scoped,
            commands::hardware::print_sales_receipt_scoped,
            commands::hardware::open_cash_drawer_scoped,
            commands::hardware::print_receipt_scoped,
            commands::hardware::list_scanners_scoped,
            commands::hardware::start_scanner_scoped,
            commands::hardware::stop_scanner_scoped,
            commands::hardware::list_displays_scoped,
            commands::hardware::display_show_scoped,
            commands::hardware::discover_hardware_scoped,
            commands::hardware::display_clear_scoped,
            commands::sync::get_sync_settings_scoped,
            commands::sync::update_sync_settings_scoped,
            commands::sync::get_pg_sync_settings_scoped,
            commands::sync::update_pg_sync_settings_scoped,
            commands::sync::pg_sync_status_scoped,
            commands::sync::pg_sync_start_scoped,
            commands::sync::pg_sync_stop_scoped,
            commands::sync::request_sync_token_scoped,
            commands::sync::get_sync_plan_scoped,
            commands::sync::test_sync_connection,
            commands::sync::test_sync_connection_scoped,
            commands::sync::sync_run_scoped,
            commands::sync::sync_pull_scoped,
            commands::sync::list_sync_conflicts_scoped,
            commands::sync::resolve_sync_conflict_scoped,
            commands::sync::settings_changed_sink_scoped,
        ])
        // apply_topology_diff is deliberately NOT collected: it takes
        // twelve parameters (eleven wire args + State) and specta
        // rc.28's SpectaFn impls stop at ten, so #[specta::specta] on
        // it does not compile. It keeps dispatching through
        // generate_handler! with its flat wire payload unchanged; only
        // its DTO types are exported here so ui/src/api/topology.ts
        // still consumes generated shapes for the hand wrapper.
        .typ::<kasirmu_bridge::topology::model::UpdateInstanceRequest>()
        .typ::<kasirmu_bridge::topology::commands::TopologyApplyResult>()
        // ProcessRefundArgs is reachable from no registered command
        // (only the scoped twin is); typ-export it so ui/src/api/sales.ts
        // keeps the generated shape under its existing name.
        .typ::<kasirmu_bridge::refunds::ProcessRefundArgs>()
        .events(tauri_specta::collect_events![
            KdsOrdersChangedEvent,
            KdsCourseFiredEvent,
        ])
        .error_handling(tauri_specta::ErrorHandlingMode::Throw)
        // Money crosses IPC as TS `number`; values stay within the JS
        // safe-integer bound (|v| <= 2^53 - 1) by POS construction.
        .dangerously_cast_bigints_to_number()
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
