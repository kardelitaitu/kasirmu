#!/usr/bin/env python3
"""Drift gate for Specta-generated IPC bindings (pilot 2026-12-25).

Default mode grades the committed bindings' invariants (loggedInvoke
routing, no raw Tauri invoke, pilot command presence, per-shell subset,
shared AppErrorDto union, KDS specta events, and the registry shape:
each shell's PILOT_COMMANDS == its collect_commands! entries == the
generated command strings, and its #[tauri_specta(event_name)] set ==
the generated event names).
--regen additionally regenerates both files via
scripts/dev/gen-ipc-bindings.sh into a temp dir and byte-diffs them
against the committed copies (needs a Rust toolchain; CI runs this leg
in the cargo-check job, check.sh runs invariants + self-test).

--self-test plants drift (renamed field, dropped command, raw-invoke
import) in temp copies and proves each is caught, and grades a synthetic
fixture tree through check_dir/check_registry (forbidden cross-shell
commands, missing typ exports/files, registry mismatches, and a registry
source with no PILOT_COMMANDS/collect_commands! definition, which must be
refused by name rather than crash).
"""
from __future__ import annotations
import argparse, pathlib, re, shutil, subprocess, sys, tempfile

ROOT = pathlib.Path(__file__).resolve().parents[2]
GEN = ROOT / "ui/src/api/generated"
DESKTOP_COMMANDS = ["currency_info","list_currencies_scoped","get_default_currency","get_default_currency_scoped","set_default_currency_scoped","list_exchange_rates_scoped","list_latest_exchange_rates_scoped","create_exchange_rate_scoped","delete_exchange_rate_scoped","get_latest_exchange_rate_scoped","list_categories_scoped","create_category_scoped","update_category_scoped","delete_category_scoped","list_audit_log_scoped","list_security_events_scoped","get_audit_review_status_scoped","mark_audit_reviewed_scoped","export_audit_log_scoped","export_security_events_scoped","list_customers_scoped","get_customer_scoped","create_customer_scoped","update_customer_scoped","delete_customer_scoped","search_customers_scoped","get_customer_history_scoped","adjust_stock_scoped","list_products_scoped","list_warehouse_products_at_location","lookup_by_barcode_scoped","lookup_product_by_sku_scoped","create_product_scoped","update_product_scoped","get_product_track_serial_scoped","get_product_track_serial_batch_scoped","record_product_search_scoped","delete_product_scoped","get_recipe_scoped","set_recipe_scoped","delete_recipe_scoped","get_staff_analytics_scoped","get_staff_analytics_daily_scoped","create_inventory_location","list_inventory_locations","update_inventory_location","deactivate_inventory_location","get_workspace_locations_scoped","invalidate_location_cache_scoped","set_workspace_inventory_locations","get_workspace_inventory_locations","start_inventory_shift","end_inventory_shift","get_active_inventory_shift","list_inventory_shifts","create_inventory_transaction","list_inventory_transactions","list_inventory_transactions_for_shift","get_inventory_transaction","set_stock_threshold","get_stock_thresholds","delete_stock_threshold","get_low_stock_alerts_at_location_scoped","active_stock_alerts_scoped","acknowledge_stock_alert_scoped","finalize_sale","void_pending_sale","get_menu_engineering_scoped","get_sale_line_margins_scoped","get_daily_revenue_scoped","get_weekly_revenue_scoped","get_monthly_revenue_scoped","get_top_products_scoped","get_category_popularity_scoped","get_category_popularity_trend_scoped","get_category_forecast_scoped","get_hourly_heatmap_scoped","get_low_stock_alerts_scoped","get_category_breakdown_scoped","get_piutang_collections_scoped","get_payment_method_breakdown_scoped","get_voided_sales_summary_scoped","get_voided_items_scoped","get_basket_size_scoped","get_basket_size_trend_scoped","get_customer_split_scoped","get_discounts_summary_scoped","get_inventory_turnover_scoped","get_inventory_trend_scoped","get_table_turnover_scoped","get_hourly_occupancy_scoped","build_custom_report_scoped","edc_terminal_status_scoped","edc_sale","edc_refund","edc_void","edc_settle","edc_inquiry","list_edc_terminals_scoped","create_edc_terminal_scoped","update_edc_terminal_scoped","delete_edc_terminal_scoped","qris_auto_charge_scoped","qris_auto_status_scoped","get_qris_listener_status_scoped","open_qris_listener_settings_scoped","simulate_qris_notification_scoped","get_local_payment_methods_scoped","set_local_payment_methods_scoped","get_payment_gateway_config_scoped","list_payment_gateways_scoped","set_payment_gateway_config_scoped","delete_payment_gateway_scoped","can_save_topology","save_topology_template","load_topology_template","list_topology_templates","delete_topology_template","load_topology","pin_topology_revision","list_topology_revisions","load_topology_revision","get_receipt_settings_scoped","set_receipt_settings_scoped","get_store_settings_scoped","set_store_settings_scoped","set_credit_settings_scoped","list_credit_sales_scoped","settle_credit_scoped","set_hardware_settings_scoped","get_user_preferences_scoped","set_user_preferences_scoped","gateway_status","set_setting_scoped","set_settings_scoped","get_credit_settings_scoped","get_setting_scoped","get_hardware_settings_scoped","get_deployment_info","set_cart_discount_scoped","start_sale_scoped","add_line_scoped","override_line_price_scoped","set_line_course_scoped","publish_course_fired_scoped","override_cart_deduction_location_scoped","get_cart_deduction_location_scoped","compute_cart_tax_scoped","hold_cart_scoped","list_held_carts_scoped","list_open_bills_scoped","get_held_cart_scoped","delete_held_cart_scoped","preview_promoted_total_scoped","preview_promoted_total_from_lines_scoped","complete_sale_with_resolved_shortfalls_scoped","complete_sale_scoped","list_receivables_scoped","list_customer_receivables_scoped","get_receivable_scoped","get_customer_receivables_summary_scoped","create_receivable_scoped","record_receivable_payment_scoped","write_off_receivable_scoped","get_ar_aging_report_scoped","open_shift_scoped","close_shift_scoped","get_active_shift_scoped","list_shifts_scoped","get_shift_scoped","create_cash_payout_scoped","get_shift_report_scoped","get_shift_expected_cash_scoped","list_legal_entities_scoped","get_legal_entity_scoped","create_legal_entity_scoped","update_legal_entity_scoped","get_loyalty_account_scoped","list_loyalty_accounts_scoped","earn_loyalty_points_scoped","redeem_loyalty_points_scoped","list_loyalty_tiers_scoped","update_loyalty_tier_scoped","get_points_value_scoped","get_or_create_loyalty_account_scoped","get_document_number_sequence_scoped","upsert_document_number_sequence_scoped","list_document_number_sequences_scoped","list_document_number_sequences_for_entity_scoped","list_fiscal_schemes_scoped","issue_tax_invoice_scoped","get_sale_statutory_number_scoped","list_promotions_scoped","get_promotion_scoped","create_promotion_scoped","update_promotion_scoped","delete_promotion_scoped","apply_promotion_scoped","get_sale_promotions_scoped","list_locations_scoped","get_location_profile_scoped","get_primary_location_scoped","create_location_profile_scoped","update_location_profile_scoped","set_primary_location_scoped","delete_location_profile_scoped","get_location_ticket_prefix_scoped","set_location_ticket_prefix_scoped","create_stock_transfer_scoped","get_stock_transfer_scoped","list_stock_transfers_scoped","list_in_transit_transfers_scoped","get_stock_transfer_lines_scoped","add_stock_transfer_line_scoped","remove_stock_transfer_line_scoped","send_stock_transfer_scoped","receive_stock_transfer_scoped","cancel_stock_transfer_scoped","list_suppliers_scoped","get_supplier_scoped","create_supplier_scoped","update_supplier_scoped","list_purchase_orders_scoped","get_purchase_order_scoped","create_purchase_order_scoped","update_po_status_scoped","receive_purchase_order_scoped","receive_purchase_order_with_lines_scoped","staff_check_username","staff_login","create_session","list_organizations","switch_organization","impersonate_user_scoped","has_users","destroy_session","session_keepalive","verify_pin","refresh_picker_ticket","list_staff_scoped","get_staff_profile_scoped","list_roles_scoped","list_permission_keys_scoped","create_role_scoped","update_role_scoped","delete_role_scoped","list_role_holders_scoped","delete_staff_scoped","restore_staff_scoped","list_staff_trash_scoped","restore_role_scoped","list_role_trash_scoped","create_staff_scoped","update_staff_scoped","bootstrap_owner","void_sale_scoped","open_product_images_scoped","read_scale_weight_scoped","list_scale_devices_scoped","set_avatar_scoped","clear_avatar_scoped","get_own_avatar_scoped","get_regional_config_scoped","set_regional_config_scoped","get_active_market_profile_scoped","list_bundles_scoped","get_bundle_scoped","create_bundle_scoped","update_bundle_scoped","delete_bundle_scoped","lookup_bundle_by_sku_scoped","list_all_features","list_all_features_scoped","set_features_bulk","set_feature","products_set_image_scoped","products_clear_image_scoped","products_list_images_scoped","get_receipt_format_scoped","set_receipt_layout_scoped","set_receipt_content_scoped","resolve_kds_targets_scoped","get_kds_routing_rules_scoped","save_kds_routing_rules_scoped","get_subscription_capabilities","explain_feature_availability_scoped","get_over_quota_report","get_over_quota_report_scoped","get_enabled_features","get_preset_features","get_first_run_state","provision_device","seed_default_roles_scoped","list_product_variants_scoped","get_product_variant_scoped","delete_product_variant_scoped","create_product_variant_scoped","update_product_variant_scoped","issue_gift_card_scoped","get_gift_card_scoped","list_gift_cards_scoped","get_gift_card_balance_scoped","redeem_gift_card_scoped","top_up_gift_card_scoped","freeze_gift_card_scoped","unfreeze_gift_card_scoped","list_tax_rates_scoped","create_tax_rate_scoped","update_tax_rate_scoped","delete_tax_rate_scoped","get_tax_rate_dependency_counts_scoped","list_category_tax_rates_scoped","set_category_tax_rates_scoped","list_tax_rate_rounding_modes_scoped","list_sales_scoped","get_sale_scoped","export_daily_summary_scoped","export_sales_by_hour_scoped","export_eod_report_scoped","stamp_faktur_pajak_scoped","create_faktur_pengganti_scoped","get_brand_settings_scoped","get_brand_settings","set_brand_primary_colour_scoped","set_brand_store_name_scoped","set_brand_logo_path_scoped","pick_logo_file_scoped","process_refund_scoped","lookup_sale_by_receipt_barcode_scoped","list_refunds_scoped","list_tables_scoped","get_table_scoped","list_sections_scoped","create_table_scoped","update_table_scoped","delete_table_scoped","update_table_status_scoped","assign_table_order_scoped","release_table_scoped","claim_table_lease_scoped","release_table_lease_scoped","create_stock_count_scoped","get_stock_count_scoped","list_stock_counts_scoped","get_count_lines_scoped","add_count_line_scoped","update_count_line_scoped","remove_count_line_scoped","complete_stock_count_scoped","update_stock_count_status_scoped","list_stock_adjustments_scoped","list_kds_orders_scoped","get_kds_queue_scoped","update_kds_order_items_scoped","update_kds_status_scoped","create_kds_order_from_sale_scoped","get_kds_order_scoped","print_kds_chit_scoped","get_kds_order_lines_scoped","update_kds_line_item_status_scoped","enqueue_offline_scoped","list_pending_offline_scoped","list_all_offline_scoped","offline_queue_status_summary_scoped","pending_offline_count_scoped","retry_offline_sync_scoped","delete_offline_item_scoped","requeue_remote_failure_scoped","list_remote_failures_scoped","link_device_google","request_email_login_code","verify_email_login_code","login_with_email_password","link_device_email_request","link_device_email_consume","start_device_pairing","poll_device_pairing","ping","version","version_scoped","get_device_id","get_local_ip","get_storage_health","export_diagnostics","record_crash_report","export_data","import_preview","import_data","get_backup_status_scoped","create_backup_scoped","list_restore_candidates","restore_status","restore_prepare","create_memo_scoped","publish_memo_scoped","list_active_memos_scoped","acknowledge_memo_scoped","list_authored_memos_scoped","stop_memo_scoped","revise_memo_scoped","register_kds_device_scoped","list_kds_devices_scoped","get_kds_device_scoped","update_kds_device_status_scoped","deactivate_kds_device_scoped","ack_kds_order_scoped","local_api_status_scoped","local_api_set_enabled_scoped","local_api_set_port_scoped","local_api_set_store_scoped","local_api_rotate_secret_scoped","local_api_mint_token_scoped","local_api_create_key_scoped","local_api_list_keys_scoped","local_api_revoke_key_scoped","local_api_revoke_all_keys_scoped","local_api_create_webhook_scoped","local_api_list_webhooks_scoped","local_api_update_webhook_scoped","local_api_set_webhook_active_scoped","local_api_rotate_webhook_secret_scoped","local_api_delete_webhook_scoped","local_api_ping_webhook_scoped","local_api_list_webhook_deliveries_scoped","local_api_requeue_webhook_delivery_scoped","local_api_lan_status_scoped","local_api_lan_update_config_scoped","local_api_lan_rotate_identity_scoped","local_api_lan_export_cert_scoped","list_payables_scoped","create_payable_scoped","record_payable_payment_scoped","write_off_payable_scoped","get_ap_aging_report_scoped","send_test_report","save_report_schedule","get_report_schedule_scoped","get_key_rotation_info_scoped","rotate_encryption_key_scoped","export_data_without_session","list_terminals_scoped","get_terminal_scoped","ping_terminal_scoped","list_terminal_overrides_scoped","list_terminal_profiles_scoped","get_terminal_profile_scoped","get_device_binding_scoped","register_terminal_scoped","update_terminal_scoped","delete_terminal_scoped","set_terminal_override_scoped","delete_terminal_override_scoped","set_terminal_profile_scoped","delete_terminal_profile_scoped","set_device_binding_scoped","clear_device_binding_scoped","activate_license","get_machine_id","get_hardware_fingerprint","test_auth_connection","get_license_status","get_machine_id_scoped","get_hardware_fingerprint_scoped","renew_license_scoped","check_license_status_scoped","get_license_status_scoped","pause_subscription_scoped","resume_subscription_scoped","list_workspaces","list_workspace_screens","list_workspaces_scoped","get_workspace_instance_scoped","create_workspace_instance_scoped","update_workspace_instance_scoped","archive_workspace_instance_scoped","recover_workspace_instances_scoped","suspend_surplus_workspace_instances_scoped","list_workspace_screens_scoped","set_user_workspace_instances_scoped","get_user_workspace_instances_scoped","list_workspaces_for_store_scoped","list_all_workspaces_scoped","resolve_boot_store","print_edc_settlement_slip_scoped","print_kasbon_settlement_slip_scoped","print_sales_receipt_scoped","open_cash_drawer_scoped","print_receipt_scoped","list_scanners_scoped","start_scanner_scoped","stop_scanner_scoped","list_displays_scoped","display_show_scoped","discover_hardware_scoped","display_clear_scoped","get_sync_settings_scoped","update_sync_settings_scoped","get_pg_sync_settings_scoped","update_pg_sync_settings_scoped","pg_sync_status_scoped","pg_sync_start_scoped","pg_sync_stop_scoped","request_sync_token_scoped","get_sync_plan_scoped","test_sync_connection","test_sync_connection_scoped","sync_run_scoped","sync_pull_scoped","list_sync_conflicts_scoped","resolve_sync_conflict_scoped","list_pending_lan_peers_scoped","approve_lan_peer_scoped","reject_lan_peer_scoped"]
TABLET_COMMANDS = [c if c != "list_warehouse_products_at_location" else "list_warehouse_products_scoped"
                   for c in DESKTOP_COMMANDS
                   if c not in ("get_backup_status_scoped","create_backup_scoped","list_restore_candidates","restore_status","restore_prepare","create_memo_scoped","publish_memo_scoped","list_authored_memos_scoped","stop_memo_scoped","revise_memo_scoped","get_kds_device_scoped","update_kds_device_status_scoped","deactivate_kds_device_scoped","ack_kds_order_scoped","local_api_status_scoped","local_api_set_enabled_scoped","local_api_set_port_scoped","local_api_set_store_scoped","local_api_rotate_secret_scoped","local_api_mint_token_scoped","local_api_create_key_scoped","local_api_list_keys_scoped","local_api_revoke_key_scoped","local_api_revoke_all_keys_scoped","local_api_create_webhook_scoped","local_api_list_webhooks_scoped","local_api_update_webhook_scoped","local_api_set_webhook_active_scoped","local_api_rotate_webhook_secret_scoped","local_api_delete_webhook_scoped","local_api_ping_webhook_scoped","local_api_list_webhook_deliveries_scoped","local_api_requeue_webhook_delivery_scoped","local_api_lan_status_scoped","local_api_lan_update_config_scoped","local_api_lan_rotate_identity_scoped","local_api_lan_export_cert_scoped","list_payables_scoped","create_payable_scoped","record_payable_payment_scoped","write_off_payable_scoped","get_ap_aging_report_scoped","send_test_report","save_report_schedule","get_report_schedule_scoped","get_key_rotation_info_scoped","rotate_encryption_key_scoped", "pick_logo_file_scoped", "resolve_kds_targets_scoped", "open_product_images_scoped",   "can_save_topology", "save_topology_template", "load_topology_template", "list_topology_templates", "delete_topology_template", "load_topology", "pin_topology_revision", "list_topology_revisions", "load_topology_revision","list_terminal_profiles_scoped","get_terminal_profile_scoped","set_terminal_profile_scoped","delete_terminal_profile_scoped","activate_license","get_machine_id","get_hardware_fingerprint","test_auth_connection","get_machine_id_scoped","get_hardware_fingerprint_scoped","renew_license_scoped","get_license_status_scoped","pause_subscription_scoped","resume_subscription_scoped","list_workspaces_scoped","get_workspace_instance_scoped","create_workspace_instance_scoped","update_workspace_instance_scoped","archive_workspace_instance_scoped","recover_workspace_instances_scoped","suspend_surplus_workspace_instances_scoped","list_workspace_screens_scoped","set_user_workspace_instances_scoped","get_user_workspace_instances_scoped","list_workspaces_for_store_scoped","get_pg_sync_settings_scoped","update_pg_sync_settings_scoped","pg_sync_status_scoped","pg_sync_start_scoped","pg_sync_stop_scoped","list_pending_lan_peers_scoped","approve_lan_peer_scoped","reject_lan_peer_scoped")] + ["open_product_images","get_build_fingerprint","create_backup_to","notify_memory_pressure","check_app_update","start_apk_download","prepare_and_launch_update"]
EVENTS = ["kds:orders-changed", "kds:course-fired"]
SHELLS = {"desktop.ts": "apps/desktop-tauri/src/ipc_specta.rs",
          "tablet.ts": "apps/mobile-tauri/src/ipc_specta.rs"}

def _routing_errors(name: str, text: str) -> list[str]:
    """Generated header, loggedInvoke routing, and no raw Tauri invoke."""
    errs = []
    if "@generated by tauri-specta" not in text:
        errs.append(f"{name}: missing @generated header")
    if 'import { loggedInvoke as __TAURI_INVOKE } from "../../utils/logged-invoke";' not in text:
        errs.append(f"{name}: generated calls do not route through loggedInvoke")
    # tauri-specta rc.29 emits a type-only InvokeOptions import from
    # @tauri-apps/api/core; that cannot call raw invoke. Any other
    # reference to the module is the raw-invoke leak this guards against.
    if any("@tauri-apps/api/core" in line and not line.startswith("import type ")
           for line in text.splitlines()):
        errs.append(f"{name}: raw Tauri invoke import present")
    return errs

MONEY_FIELDS = ["rate_millionths: number", "affected_products: number", "unreviewed_count: number", "total_minor: number", "minor_units: number", "cost_minor: number", "sale_total_minor: number", "shift_sales_minor: number", "current_qty: number", "price_minor: number", "gross_profit_minor: number", "margin_minor: number", "amountMinor: number", "totalMinor: number", "maxLimitMinor: number", "unitPriceMinor: number", "baseTotalMinor: number", "discountMinor: number", "tenderedMinor: number", "newPriceMinor: number", "cogsMinor: number", "grossProfitMinor: number", "currentMinor: number", "totalOutstandingMinor: number", "discount_minor: number", "openingBalanceMinor: number", "value_minor: number", "min_order_minor: number", "unit_cost_minor: number", "line_total_minor: number", "subtotal_minor: number", "tax_minor: number", "monthly_take_home_minor: number | null", "bundle_price_minor: number", "unit_price_minor: number", "tendered_minor: number", "base_total_minor: number", "tip_minor: number", "service_charge_minor: number", "initial_balance_minor: number", "current_balance_minor: number", "initial_amount_minor: number", "amount_minor: number", "balance_after_minor: number", "balance_minor: number", "rate_bps: number", "rateBps: number", "lineTotalMinor: number", "total_revenue_minor: number", "discount_total_minor: number", "net_revenue_minor: number", "void_total_minor: number", "refund_minor: number", "taxMinor: number", "tipMinor: number", "serviceChargeMinor: number"]

def _command_field_errors(name: str, text: str, commands: list[str]) -> list[str]:
    """Pilot command presence and money fields as TS number, never bigint."""
    errs = []
    for cmd in commands:
        if f'"{cmd}"' not in text:
            errs.append(f"{name}: pilot command {cmd} missing from bindings")
    for field in MONEY_FIELDS:
        if field not in text:
            errs.append(f"{name}: money field not TS number: {field}")
    # POS ambient door retired 2026-12-26: neither shell may promise
    # the unscoped deduction-location lookup (exact quoted name; the
    # scoped twin contains the stem).
    if '"get_cart_deduction_location"' in text:
        errs.append(f"{name}: promises retired ambient get_cart_deduction_location")
    if "bigint" in text:
        errs.append(f"{name}: bigint leaked into bindings (money must be number)")
    return errs

def _shared_shape_errors(name: str, text: str) -> list[str]:
    """Shared AppErrorDto union, specta events, and display_number typing."""
    errs = []
    # Shared AppErrorDto (bridge) is the union both shells emit subsets of:
    # desktop topologyValidation, tablet insufficientStorage. Both kinds
    # must be named in BOTH shells' bindings or the mirror drift is back.
    for kind in ["topologyValidation", "insufficientStorage"]:
        if f'kind: "{kind}"' not in text:
            errs.append(f"{name}: shared AppErrorDto kind {kind} missing")
    if "export const events" not in text:
        errs.append(f"{name}: generated specta events missing")
    for ev in EVENTS:
        if f'"{ev}"' not in text:
            errs.append(f"{name}: specta event {ev} missing from bindings")
    if "display_number" in text and "display_number?: number" not in text \
            and "display_number: number" not in text:
        errs.append(f"{name}: kds course display_number not TS number")
    return errs

def check_text(name: str, text: str, commands: list[str]) -> list[str]:
    return (_routing_errors(name, text)
            + _command_field_errors(name, text, commands)
            + _shared_shape_errors(name, text))

def check_registry(name: str, text: str, src: str | None = None) -> list[str]:
    """PILOT_COMMANDS == collect_commands! == generated; events likewise."""
    # The registry splits across ipc_specta*.rs siblings on both shells:
    # collect_commands! in ipc_specta_builder.rs, PILOT_COMMANDS in
    # ipc_specta.rs (local) or ipc_specta_pilot.rs (desktop, main). Grade
    # every PILOT_COMMANDS definition across the siblings (union), anchored
    # on the typed definition so doc mentions and re-exports cannot shadow
    # the registry. The src parameter lets the self-test grade a synthetic registry.
    if src is None:
        shell = ROOT / SHELLS[name]
        texts = [f.read_text()
                 for f in sorted(shell.parent.glob("ipc_specta*.rs"))]
        src = "\n".join(texts)
    else:
        texts = [src]
    pilot = set()
    pilot_found = False
    for sibling_text in texts:
        for match in re.finditer(
                r"(?:const\s+)?PILOT_COMMANDS\s*:[^=]*=\s*&\[(.*?)\];",
                sibling_text, re.S):
            pilot_found = True
            pilot |= set(re.findall(r'"([a-z0-9_]+)"', match.group(1)))
    collect_m = re.search(r"collect_commands!\[(.*?)\]\)", src, re.S)
    # A registry source with no definition at all is a finding, not a
    # crash: .group(1) on a failed search raised AttributeError, so the
    # gate died with a traceback naming neither shell nor registry.
    errs = []
    if not pilot_found:
        errs.append(f"{name}: no PILOT_COMMANDS definition in registry source")
    if collect_m is None:
        errs.append(f"{name}: no collect_commands! invocation in registry source")
    if errs:
        return errs
    collect = set(re.findall(r"commands::\w+::([a-z0-9_]+)", collect_m.group(1)))
    generated = set(re.findall(r'__TAURI_INVOKE(?:<[^>]*>)?\("([a-z0-9_]+)"', text))
    if pilot != collect:
        errs.append(f"{name}: PILOT_COMMANDS != collect_commands! "
                    f"(only-pilot={sorted(pilot-collect)} only-collect={sorted(collect-pilot)})")
    if pilot != generated:
        errs.append(f"{name}: PILOT_COMMANDS != generated commands "
                    f"(only-pilot={sorted(pilot-generated)} only-generated={sorted(generated-pilot)})")
    declared = set(re.findall(r'event_name\s*=\s*"([^"]+)"', src))
    if declared != set(EVENTS):
        errs.append(f"{name}: declared specta events {sorted(declared)} != {EVENTS}")
    return errs

def _read_if_exists(path: pathlib.Path) -> str | None:
    return path.read_text() if path.exists() else None

def _forbidden_command_errors(name: str, text: str | None, scope: str,
                              commands: list[str]) -> list[str]:
    """Commands belonging to the OTHER shell (`scope`) this one must not promise."""
    if text is None:
        return []
    return [f"{name}: promises {scope}-only {cmd}"
            for cmd in commands if f'"{cmd}"' in text]

def _missing_type_errors(name: str, text: str | None,
                         labelled: list[tuple[str, str]]) -> list[str]:
    """Typ-exported types absent from the bindings; (message label, type name)."""
    if text is None:
        return []
    return [f"{name}: typ-exported {label} missing"
            for label, ty in labelled if f"export type {ty}" not in text]

def _shell_errors(gen: pathlib.Path) -> list[str]:
    """Per-shell invariants + registry shape, or a missing-file error."""
    errs = []
    for name, cmds in [("desktop.ts", DESKTOP_COMMANDS), ("tablet.ts", TABLET_COMMANDS)]:
        text = _read_if_exists(gen / name)
        if text is None:
            errs.append(f"{name}: missing (run scripts/dev/gen-ipc-bindings.sh)")
            continue
        errs += check_text(name, text, cmds)
        errs += check_registry(name, text)
    return errs

def check_dir(gen: pathlib.Path) -> list[str]:
    errs = _shell_errors(gen)
    tablet_text = _read_if_exists(gen / "tablet.ts")
    desktop_text = _read_if_exists(gen / "desktop.ts")
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop",
        ["list_warehouse_products_at_location",
         "edc_terminal_status"])
    # Topology is desktop-only (tablet registers no topology module);
    # apply_topology_diff is in neither registry (specta arity cap).
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop",
        ["can_save_topology", "save_topology_template", "load_topology_template",
         "list_topology_templates", "delete_topology_template", "load_topology",
         "pin_topology_revision", "list_topology_revisions",
         "load_topology_revision", "apply_topology_diff"])
    # apply_topology_diff DTOs ride Builder::typ exports (the command
    # itself exceeds specta's ten-parameter cap); pin their presence.
    errs += _missing_type_errors(
        "desktop.ts", desktop_text,
        [(f"topology type {ty}", ty) for ty in
         ["TopologyApplyResult", "CreateInstanceRequest_Deserialize",
          "UpdateInstanceRequest_Deserialize"]])
    errs += _forbidden_command_errors(
        "desktop.ts", desktop_text, "tablet", ["list_warehouse_products_scoped"])
    # Settings asymmetry: the set_setting door was deleted on desktop;
    # it is tablet-only and desktop bindings must not promise it. The
    # unscoped get_hardware_settings and check_license_status doors are
    # retired on BOTH shells, so neither binding may promise them.
    errs += _forbidden_command_errors(
        "desktop.ts", desktop_text, "tablet", ["set_setting"])
    errs += _forbidden_command_errors(
        "desktop.ts", desktop_text, "retired", ["get_hardware_settings", "check_license_status"])
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "retired", ["get_hardware_settings", "check_license_status"])
    # Gate-debt slice 3 retired six dead scoped twins (no production
    # caller on either shell); neither binding may promise them again.
    for name, text in [("desktop.ts", desktop_text), ("tablet.ts", tablet_text)]:
        errs += _forbidden_command_errors(
            name, text, "retired",
            ["ping_scoped", "get_device_id_scoped", "get_local_ip_scoped",
             "currency_info_scoped", "settings_changed_sink_scoped",
             "test_auth_connection_scoped"])
    # Browser/scale asymmetries: desktop registers the scoped browser
    # door only; the tablet registers the unscoped browser door and the
    # unscoped scale read only. Neither binding may promise the other's.
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop", ["open_product_images_scoped"])
    # KDS routing asymmetry: resolve_kds_targets_scoped is desktop-only
    # (the tablet registers only the routing-rule get/save doors).
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop", ["resolve_kds_targets_scoped"])
    # Branding asymmetry: the logo file picker is desktop-only
    # (AppHandle dialog); the tablet registers only the five
    # brand-settings doors. Exact quoted names (scoped contains stem).
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop",
        ["pick_logo_file", "pick_logo_file_scoped"])
    # ProcessRefundArgs is unreachable from any registered command
    # (only its scoped twin is), so it rides Builder::typ exports in
    # both shells; pin its presence like the topology typ exports.
    for name, text in [("desktop.ts", desktop_text), ("tablet.ts", tablet_text)]:
        errs += _missing_type_errors(
            name, text,
            [("ProcessRefundArgs_Deserialize", "ProcessRefundArgs_Deserialize")])
    errs += _forbidden_command_errors(
        "desktop.ts", desktop_text, "tablet",
        ["open_product_images", "read_scale_weight"])
    # Hardware (12) and sync (10) are collected on BOTH shells with
    # identical bridge/core DTOs; only the five PG sync doors and the
    # three LAN peer enrolment doors are desktop-only,
    # so tablet bindings must not promise those. The updater trio is
    # tablet-only.
    errs += _forbidden_command_errors(
        "tablet.ts", tablet_text, "desktop",
        ["get_pg_sync_settings_scoped", "update_pg_sync_settings_scoped",
         "pg_sync_status_scoped", "pg_sync_start_scoped", "pg_sync_stop_scoped",
         "list_pending_lan_peers_scoped", "approve_lan_peer_scoped",
         "reject_lan_peer_scoped"])
    errs += _forbidden_command_errors(
        "desktop.ts", desktop_text, "tablet",
        ["check_app_update", "start_apk_download", "prepare_and_launch_update"])
    # DownloadProgressPayload is event-only, typ-exported on tablet.
    errs += _missing_type_errors(
        "tablet.ts", tablet_text,
        [("DownloadProgressPayload", "DownloadProgressPayload")])
    return errs

def _fixture_cases() -> int:
    """check_dir/check_registry on a synthetic tree, good and bad.

    The planted-drift cases above only reach check_text: deleting the
    check_registry call and a forbidden-command arm from check_dir left
    this self-test green (measured 2026-12-31, mutant rc 0), because the
    only check_dir run was the positive one on the committed bindings.
    So grade a fresh fixture tree instead: one command per shell, the
    registry sources under a temp ROOT, globals restored afterwards.
    """
    def bindings(cmd: str, types: list[str]) -> str:
        return "\n".join([
            "// @generated by tauri-specta",
            'import { loggedInvoke as __TAURI_INVOKE } from "../../utils/logged-invoke";',
            f'__TAURI_INVOKE("{cmd}");',
            "export const events = [" + ", ".join(f'"{e}"' for e in EVENTS) + "];",
            'kind: "topologyValidation"; kind: "insufficientStorage";',
            "; ".join(MONEY_FIELDS) + ";",
            *[f"export type {t} = null;" for t in types],
        ]) + "\n"

    def registry(cmd: str) -> str:
        return (f'PILOT_COMMANDS: &[&str] = &["{cmd}"];\n'
                f"collect_commands![commands::demo::{cmd}])\n"
                + "".join(f'#[tauri_specta(event_name = "{e}")]\n' for e in EVENTS))

    desktop = bindings("alpha_cmd", ["TopologyApplyResult",
                                     "CreateInstanceRequest_Deserialize",
                                     "UpdateInstanceRequest_Deserialize",
                                     "ProcessRefundArgs_Deserialize"])
    tablet = bindings("beta_cmd", ["ProcessRefundArgs_Deserialize",
                                   "DownloadProgressPayload"])
    failed = 0

    def verdict(label: str, errs: list[str], want: str | None) -> None:
        nonlocal failed
        ok = (errs == []) if want is None else any(want in e for e in errs)
        if ok:
            print(f"self-test ok: fixture {label} "
                  f"({'clean' if want is None else 'caught'})")
        else:
            print(f"self-test FAIL: fixture {label}: errs={errs!r}")
            failed += 1

    saved = (globals()["ROOT"], globals()["DESKTOP_COMMANDS"],
             globals()["TABLET_COMMANDS"])
    try:
        with tempfile.TemporaryDirectory() as td:
            root = pathlib.Path(td)
            gen = root / "generated"
            gen.mkdir()
            for shell, cmd in [("desktop-tauri", "alpha_cmd"),
                               ("mobile-tauri", "beta_cmd")]:
                d = root / "apps" / shell / "src"
                d.mkdir(parents=True)
                (d / "ipc_specta.rs").write_text(registry(cmd))
            globals()["ROOT"] = root
            globals()["DESKTOP_COMMANDS"] = ["alpha_cmd"]
            globals()["TABLET_COMMANDS"] = ["beta_cmd"]

            def build(desk: str = desktop, tab: str | None = tablet) -> None:
                (gen / "desktop.ts").write_text(desk)
                if tab is None:
                    (gen / "tablet.ts").unlink(missing_ok=True)
                else:
                    (gen / "tablet.ts").write_text(tab)

            build()
            verdict("good tree passes", check_dir(gen), None)
            build(desktop + '"set_setting";\n')
            verdict("desktop promises tablet-only set_setting", check_dir(gen),
                    "promises tablet-only set_setting")
            build(tab=tablet + '"save_topology_template";\n')
            verdict("tablet promises desktop-only topology", check_dir(gen),
                    "promises desktop-only save_topology_template")
            build(desktop.replace("export type ProcessRefundArgs_Deserialize",
                                  "export type ProcessRefundArgsGone"))
            verdict("desktop missing typ export", check_dir(gen),
                    "typ-exported ProcessRefundArgs_Deserialize missing")
            build(tab=None)
            verdict("tablet bindings missing", check_dir(gen), "tablet.ts: missing")
            # Registry drift through check_dir itself, so deleting the
            # check_registry call site (not just breaking the function)
            # turns this red.
            reg = root / "apps/desktop-tauri/src/ipc_specta.rs"
            reg.write_text(registry("alpha_cmd").replace(
                '"alpha_cmd"]', '"alpha_cmd", "gamma_cmd"]'))
            build()
            verdict("registry drift via check_dir", check_dir(gen),
                    "PILOT_COMMANDS != collect_commands!")
            reg.write_text(registry("alpha_cmd"))
            # Registry arms, graded directly on synthetic sources.
            verdict("registry agrees", check_registry(
                "desktop.ts", desktop, registry("alpha_cmd")), None)
            verdict("pilot != collect", check_registry(
                "desktop.ts", desktop,
                registry("alpha_cmd").replace('"alpha_cmd"]',
                                              '"alpha_cmd", "gamma_cmd"]')),
                "PILOT_COMMANDS != collect_commands!")
            verdict("pilot != generated", check_registry(
                "desktop.ts", desktop.replace('"alpha_cmd"', '"delta_cmd"'),
                registry("alpha_cmd")), "PILOT_COMMANDS != generated commands")
            verdict("declared events drift", check_registry(
                "desktop.ts", desktop,
                registry("alpha_cmd").replace(EVENTS[0], "kds:gone")),
                "declared specta events")
            verdict("no PILOT_COMMANDS definition refused", check_registry(
                "desktop.ts", desktop, "// no registry here\n"),
                "no PILOT_COMMANDS definition")
            verdict("no collect_commands! refused", check_registry(
                "desktop.ts", desktop,
                'PILOT_COMMANDS: &[&str] = &["alpha_cmd"];\n'),
                "no collect_commands! invocation")
    finally:
        (globals()["ROOT"], globals()["DESKTOP_COMMANDS"],
         globals()["TABLET_COMMANDS"]) = saved
    return failed

def self_test() -> int:
    base = {n: (GEN / n).read_text() for n in ["desktop.ts", "tablet.ts"]}
    cases = {
        "renamed field": base["desktop.ts"].replace("rate_millionths: number", "rateMillionths: number"),
        "dropped command": base["desktop.ts"].replace('"list_categories_scoped"', '"list_categories_gone"'),
        "dropped audit command": base["desktop.ts"].replace('"export_security_events_scoped"', '"export_security_events_gone"'),
        "dropped customer command": base["desktop.ts"].replace('"get_customer_history_scoped"', '"get_customer_history_gone"'),
        "dropped product command": base["desktop.ts"].replace('"delete_recipe_scoped"', '"delete_recipe_gone"'),
        "dropped analytics command": base["desktop.ts"].replace('"get_staff_analytics_daily_scoped"', '"get_staff_analytics_daily_gone"'),
        "dropped inventory command": base["desktop.ts"].replace('"void_pending_sale"', '"void_pending_gone"'),
        "dropped reports command": base["desktop.ts"].replace('"build_custom_report_scoped"', '"build_custom_report_gone"'),
        "dropped money command": base["desktop.ts"].replace('"delete_payment_gateway_scoped"', '"delete_payment_gateway_gone"'),
        "dropped topology command": base["desktop.ts"].replace('"load_topology"', '"load_topology_gone"'),
        "dropped settings command": base["desktop.ts"].replace('"get_deployment_info"', '"get_deployment_gone"'),
        "dropped pos command": base["desktop.ts"].replace('"complete_sale_scoped"', '"complete_sale_gone"'),
        "ambient pos door": base["tablet.ts"].replace('"get_cart_deduction_location_scoped"', '"get_cart_deduction_location"'),
        "dropped receivables command": base["desktop.ts"].replace('"get_ar_aging_report_scoped"', '"get_ar_aging_gone"'),
        "dropped shifts command": base["desktop.ts"].replace('"get_shift_expected_cash_scoped"', '"get_shift_expected_gone"'),
        "dropped legal command": base["desktop.ts"].replace('"update_legal_entity_scoped"', '"update_legal_gone"'),
        "dropped loyalty command": base["desktop.ts"].replace('"get_or_create_loyalty_account_scoped"', '"get_or_create_loyalty_gone"'),
        "dropped fiscal command": base["desktop.ts"].replace('"get_sale_statutory_number_scoped"', '"get_sale_statutory_gone"'),
        "dropped promotions command": base["desktop.ts"].replace('"apply_promotion_scoped"', '"apply_promotion_gone"'),
        "dropped locations command": base["desktop.ts"].replace('"set_location_ticket_prefix_scoped"', '"set_location_ticket_gone"'),
        "dropped stock-transfers command": base["desktop.ts"].replace('"cancel_stock_transfer_scoped"', '"cancel_stock_transfer_gone"'),
        "dropped purchasing command": base["desktop.ts"].replace('"receive_purchase_order_with_lines_scoped"', '"receive_purchase_order_with_lines_gone"'),
        "dropped auth command": base["desktop.ts"].replace('"refresh_picker_ticket"', '"refresh_picker_gone"'),
        "dropped staff command": base["desktop.ts"].replace('"bootstrap_owner"', '"bootstrap_gone"'),
        "dropped void command": base["desktop.ts"].replace('"void_sale_scoped"', '"void_sale_gone"'),
        "dropped browser command": base["desktop.ts"].replace('"open_product_images_scoped"', '"open_product_images_gone"'),
        "dropped scale command": base["desktop.ts"].replace('"list_scale_devices_scoped"', '"list_scale_devices_gone"'),
        "dropped avatars command": base["desktop.ts"].replace('"get_own_avatar_scoped"', '"get_own_avatar_gone"'),
        "dropped regional command": base["desktop.ts"].replace('"get_active_market_profile_scoped"', '"get_active_market_profile_gone"'),
        "dropped bundles command": base["desktop.ts"].replace('"lookup_bundle_by_sku_scoped"', '"lookup_bundle_by_sku_gone"'),
        "dropped features command": base["desktop.ts"].replace('"set_features_bulk"', '"set_features_gone"'),
        "dropped products-images command": base["desktop.ts"].replace('"products_list_images_scoped"', '"products_list_images_gone"'),
        "dropped receipt-format command": base["desktop.ts"].replace('"set_receipt_content_scoped"', '"set_receipt_content_gone"'),
        "dropped kds-routing command": base["desktop.ts"].replace('"save_kds_routing_rules_scoped"', '"save_kds_routing_rules_gone"'),
        "dropped subscription command": base["desktop.ts"].replace('"get_over_quota_report_scoped"', '"get_over_quota_gone"'),
        "dropped setup command": base["desktop.ts"].replace('"provision_device"', '"provision_gone"'),
        "dropped product-variants command": base["desktop.ts"].replace('"update_product_variant_scoped"', '"update_product_variant_gone"'),
        "dropped gift-cards command": base["desktop.ts"].replace('"unfreeze_gift_card_scoped"', '"unfreeze_gift_card_gone"'),
        "dropped tax command": base["desktop.ts"].replace('"list_tax_rate_rounding_modes_scoped"', '"list_tax_rate_rounding_modes_gone"'),
        "dropped history command": base["desktop.ts"].replace('"create_faktur_pengganti_scoped"', '"create_faktur_pengganti_gone"'),
        "dropped branding command": base["desktop.ts"].replace('"pick_logo_file_scoped"', '"pick_logo_file_gone"'),
        "dropped refunds command": base["desktop.ts"].replace('"list_refunds_scoped"', '"list_refunds_gone"'),
        "dropped tables command": base["desktop.ts"].replace('"release_table_lease_scoped"', '"release_table_lease_gone"'),
        "dropped inventory-counts command": base["desktop.ts"].replace('"list_stock_adjustments_scoped"', '"list_stock_adjustments_gone"'),
        "dropped kds command": base["desktop.ts"].replace('"update_kds_line_item_status_scoped"', '"update_kds_line_item_gone"'),
        "dropped offline command": base["desktop.ts"].replace('"list_remote_failures_scoped"', '"list_remote_failures_gone"'),
        "dropped desktop-link command": base["desktop.ts"].replace('"poll_device_pairing"', '"poll_device_gone"'),
        "dropped health command": base["desktop.ts"].replace('"record_crash_report"', '"record_crash_report_gone"'),
        "dropped data command": base["desktop.ts"].replace('"restore_prepare"', '"restore_prepare_gone"'),
        "dropped memo command": base["desktop.ts"].replace('"revise_memo_scoped"', '"revise_memo_scoped_gone"'),
        "dropped kds-device command": base["desktop.ts"].replace('"ack_kds_order_scoped"', '"ack_kds_order_scoped_gone"'),
        "dropped local-api command": base["desktop.ts"].replace('"local_api_mint_token_scoped"', '"local_api_mint_token_scoped_gone"'),
        "dropped local-api lan command": base["desktop.ts"].replace('"local_api_lan_export_cert_scoped"', '"local_api_lan_export_cert_gone"'),
        "dropped payables command": base["desktop.ts"].replace('"get_ap_aging_report_scoped"', '"get_ap_aging_report_scoped_gone"'),
        "dropped email command": base["desktop.ts"].replace('"save_report_schedule"', '"save_report_schedule_gone"'),
        "dropped security command": base["desktop.ts"].replace('"rotate_encryption_key_scoped"', '"rotate_encryption_key_scoped_gone"'),
        "dropped terminals command": base["desktop.ts"].replace('"clear_device_binding_scoped"', '"clear_device_binding_scoped_gone"'),
        "dropped license command": base["desktop.ts"].replace('"activate_license"', '"activate_license_gone"'),
        "dropped workspaces command": base["desktop.ts"].replace('"resolve_boot_store"', '"resolve_boot_store_gone"'),
        "dropped hardware command": base["desktop.ts"].replace('"discover_hardware_scoped"', '"discover_hardware_gone"'),
        "dropped sync command": base["desktop.ts"].replace('"pg_sync_status_scoped"', '"pg_sync_status_gone"'),
        "dropped updater command": base["tablet.ts"].replace('"check_app_update"', '"check_app_update_gone"'),
        "dropped tablet hardware command": base["tablet.ts"].replace('"discover_hardware_scoped"', '"discover_hardware_gone"'),
        "dropped tablet sync command": base["tablet.ts"].replace('"sync_pull_scoped"', '"sync_pull_gone"'),
        "dropped lan peer command": base["desktop.ts"].replace('"approve_lan_peer_scoped"', '"approve_lan_peer_gone"'),
        "raw invoke": base["desktop.ts"].replace("../../utils/logged-invoke", "@tauri-apps/api/core"),
        "bigint leak": base["desktop.ts"].replace("rate_millionths: number", "rate_millionths: bigint"),
        "dropped event": base["desktop.ts"].replace('"kds:course-fired"', '"kds:course-gone"'),
        "error kind drift": base["tablet.ts"].replace('kind: "topologyValidation"', 'kind: "topologyGone"'),
    }
    failed = 0
    for label, text in cases.items():
        tablet_case = label in ("error kind drift", "ambient pos door", "dropped updater command", "dropped tablet hardware command", "dropped tablet sync command")
        cmds = TABLET_COMMANDS if tablet_case else DESKTOP_COMMANDS
        errs = check_text("tablet.ts" if tablet_case else "desktop.ts", text, cmds)
        if errs:
            print(f"self-test ok: {label} caught ({errs[0]})")
        else:
            print(f"self-test FAIL: {label} not caught"); failed += 1
    failed += _fixture_cases()
    if check_dir(GEN):
        print("self-test FAIL: committed bindings do not pass invariants"); failed += 1
    return 1 if failed else 0

def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--regen", action="store_true", help="regenerate and byte-diff (needs cargo)")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    errs = check_dir(GEN)
    if args.regen and not errs:
        sh = shutil.which("sh")
        if sh is None:
            print("ipc-bindings: regeneration failed (no sh on PATH)")
            return 1
        with tempfile.TemporaryDirectory() as td:
            # argv is fully fixed (which-resolved sh, fixed repo script,
            # TemporaryDirectory path); no external input reaches it.
            r = subprocess.run(  # nosemgrep: python.lang.security.audit.dangerous-subprocess-use-audit
                [sh, "scripts/dev/gen-ipc-bindings.sh", td], cwd=ROOT, check=False
            )
            if r.returncode != 0:
                print("ipc-bindings: regeneration failed")
                return 1
            for name in ["desktop.ts", "tablet.ts"]:
                if (pathlib.Path(td) / name).read_bytes() != (GEN / name).read_bytes():
                    errs.append(f"{name}: drift vs regenerated bindings (run scripts/dev/gen-ipc-bindings.sh)")
    if errs:
        for e in errs: print("ipc-bindings:", e)
        return 1
    print(f"ipc-bindings: ok (desktop {len(DESKTOP_COMMANDS)} + tablet {len(TABLET_COMMANDS)} specta commands, loggedInvoke-routed, "
          "shared AppErrorDto, kds events, registry shape)")
    return 0

if __name__ == "__main__":
    sys.exit(main())
