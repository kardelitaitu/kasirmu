//! Unit tests for the settings bridge module.
//!
//! Relocated from `apps/desktop-client/src/commands/settings_tests.rs`, since renamed to desktop-tauri (Wave E /
//! EW1). The shell's `AppState::for_test` is replaced by the headless
//! `TestBridge` harness ([`crate::testing`]); the conn-taking `run_*`
use super::*;
use crate::testing::TestBridge;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    crate::testing::temp_conn()
}

/// The portable-package refusal, asked of the sealed policy directly.
///
/// Replaces the deleted bridge-local `is_non_exportable_key`, which was
/// `is_non_exportable_setting_key(key) || is_managed_key(key)` — exactly the
/// negation of what [`IngestPolicy::PortablePackage`] admits. The bridge kept
/// a hand-copied OR of two rules it did not own; asking the policy keeps ONE
/// rule in the tree, which is the whole point of the funnel.
fn refused_by_portable_package(key: &str) -> bool {
    !IngestPolicy::PortablePackage.admits(key)
}

// ── Token rejection tests ──────────────────────────────

#[test]
fn settings_scoped_rejects_invalid_token() {
    let tb = crate::testing::TestBridge::new();
    let result = tb.ctx().resolve_session("nonexistent-token");
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Receipt settings tests ─────────────────────────────

#[test]
fn get_receipt_settings_returns_defaults() {
    let conn = fresh_conn();
    let result = run_get_receipt_settings(&conn).unwrap();

    assert!(!result.show_currency, "show_currency defaults to false");
    assert_eq!(result.decimal_separator, "dot");
    assert!(result.show_tax, "show_tax defaults to true");
    assert_eq!(result.footer, "");
    assert_eq!(result.paper_width, "standard");
    assert!(
        !result.show_table_number,
        "show_table_number defaults to false"
    );
    assert_eq!(result.margin_top, 0);
    assert_eq!(result.margin_bottom, 0);
    assert_eq!(result.margin_left, 0);
    assert_eq!(result.margin_right, 0);
    assert_eq!(result.tax_rounding_mode, Some("half_up".to_string()));
}

#[test]
fn set_receipt_settings_persists() {
    let conn = fresh_conn();
    let dto = ReceiptSettingsDto {
        show_currency: false,
        decimal_separator: "comma".into(),
        show_tax: false,
        footer: "Thanks!".into(),
        paper_width: "narrow".into(),
        show_table_number: true,
        margin_top: 5,
        margin_bottom: 3,
        margin_left: 2,
        margin_right: 2,
        tax_rounding_mode: Some("truncate".into()),
    };

    run_set_receipt_settings(&conn, &dto).unwrap();
    let result = run_get_receipt_settings(&conn).unwrap();

    assert!(!result.show_currency);
    assert_eq!(result.decimal_separator, "comma");
    assert!(!result.show_tax);
    assert_eq!(result.footer, "Thanks!");
    assert_eq!(result.paper_width, "narrow");
    assert!(result.show_table_number);
    assert_eq!(result.margin_top, 5);
    assert_eq!(result.margin_bottom, 3);
    assert_eq!(result.margin_left, 2);
    assert_eq!(result.margin_right, 2);
    assert_eq!(result.tax_rounding_mode, Some("truncate".to_string()));
}

/// Regression pin for the T4-2 finding in `todo-refactor-oz-pos-app-agents-3.md`.
///
/// The restaurant POS settings card sends **ten** of the eleven receipt keys
/// and omits `taxRoundingMode`. `#[serde(default =
/// "default_tax_rounding_mode")]` turned that absence into `"half_up"`, and
/// `run_set_receipt_settings` then stamped it unconditionally — so a merchant
/// who had chosen `truncate` and afterwards saved anything from that card
/// silently got `half_up` back, with no error and no visible field.
///
/// Absence has to mean "this caller does not speak to this key".
#[test]
fn set_receipt_settings_without_tax_rounding_mode_leaves_the_stored_mode_alone() {
    let conn = fresh_conn();

    // The merchant's choice, written the way a card that owns the field writes
    // it (the store POS card sends all eleven keys).
    Settings::set_tax_rounding_mode_str(&conn, "truncate").unwrap();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap().wire_name(),
        "truncate",
    );

    // The restaurant POS card's exact wire payload: ten keys, no
    // `taxRoundingMode`.
    let wire = r#"{
        "showCurrency": true,
        "decimalSeparator": "dot",
        "showTax": true,
        "footer": "Thanks",
        "paperWidth": "standard",
        "showTableNumber": true,
        "marginTop": 0,
        "marginBottom": 0,
        "marginLeft": 0,
        "marginRight": 0
    }"#;
    let dto: ReceiptSettingsDto = serde_json::from_str(wire).unwrap();

    run_set_receipt_settings(&conn, &dto).unwrap();

    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap().wire_name(),
        "truncate",
        "a payload that omits taxRoundingMode must not reset the stored mode",
    );
    // The ten keys it does carry were still written — the fix must not turn a
    // partial save into a no-op.
    let after = run_get_receipt_settings(&conn).unwrap();
    assert!(after.show_table_number);
    assert_eq!(after.footer, "Thanks");
}

#[test]
fn get_store_settings_returns_defaults() {
    let conn = fresh_conn();
    let result = run_get_store_settings(&conn).unwrap();

    assert_eq!(result.name, "");
    assert_eq!(result.address, "");
    assert_eq!(result.tax_id, "");
    assert_eq!(result.currency, "IDR");
    assert_eq!(result.branch, "");
    assert_eq!(result.logo, "");
}

#[test]
fn set_store_settings_persists() {
    let conn = fresh_conn();
    let dto = StoreSettingsDto {
        name: "My Coffee Shop".into(),
        address: "123 Main St".into(),
        tax_id: "TAX-12345".into(),
        currency: "USD".into(),
        branch: "Downtown".into(),
        logo: "iVBORw0KGgoAAAANSUhEUgAAAAEAAAA".into(),
        thousands_separator: None,
    };

    run_set_store_settings(&conn, &dto).unwrap();
    let result = run_get_store_settings(&conn).unwrap();

    assert_eq!(result.name, "My Coffee Shop");
    assert_eq!(result.address, "123 Main St");
    assert_eq!(result.tax_id, "TAX-12345");
    assert_eq!(result.currency, "USD");
    assert_eq!(result.branch, "Downtown");
    assert_eq!(result.logo, "iVBORw0KGgoAAAANSUhEUgAAAAEAAAA");
}

#[test]
fn set_receipt_settings_overwrites_previous() {
    let conn = fresh_conn();

    run_set_receipt_settings(
        &conn,
        &ReceiptSettingsDto {
            show_currency: true,
            decimal_separator: "dot".into(),
            show_tax: false,
            footer: "v1".into(),
            paper_width: "standard".into(),
            show_table_number: false,
            margin_top: 0,
            margin_bottom: 0,
            margin_left: 0,
            margin_right: 0,
            tax_rounding_mode: Some("half_up".into()),
        },
    )
    .unwrap();

    run_set_receipt_settings(
        &conn,
        &ReceiptSettingsDto {
            show_currency: false,
            decimal_separator: "comma".into(),
            show_tax: true,
            footer: "v2".into(),
            paper_width: "narrow".into(),
            show_table_number: true,
            margin_top: 10,
            margin_bottom: 5,
            margin_left: 0,
            margin_right: 0,
            tax_rounding_mode: Some("half_up".into()),
        },
    )
    .unwrap();

    let result = run_get_receipt_settings(&conn).unwrap();

    assert!(!result.show_currency);
    assert_eq!(result.decimal_separator, "comma");
    assert!(result.show_tax);
    assert_eq!(result.footer, "v2");
    assert_eq!(result.paper_width, "narrow");
    assert!(result.show_table_number);
    assert_eq!(result.margin_top, 10);
    assert_eq!(result.margin_bottom, 5);
    assert_eq!(result.margin_left, 0);
    assert_eq!(result.margin_right, 0);
}

#[test]
fn set_store_settings_overwrites_previous() {
    let conn = fresh_conn();

    run_set_store_settings(
        &conn,
        &StoreSettingsDto {
            name: "Old Name".into(),
            address: "Old Address".into(),
            tax_id: "".into(),
            currency: "USD".into(),
            branch: "".into(),
            logo: "".into(),
            thousands_separator: None,
        },
    )
    .unwrap();

    run_set_store_settings(
        &conn,
        &StoreSettingsDto {
            name: "New Name".into(),
            address: "New Address".into(),
            tax_id: "TAX-999".into(),
            currency: "IDR".into(),
            branch: "Mall".into(),
            logo: "logo_data".into(),
            thousands_separator: None,
        },
    )
    .unwrap();

    let result = run_get_store_settings(&conn).unwrap();

    assert_eq!(result.name, "New Name");
    assert_eq!(result.address, "New Address");
    assert_eq!(result.tax_id, "TAX-999");
    assert_eq!(result.currency, "IDR");
    assert_eq!(result.branch, "Mall");
    assert_eq!(result.logo, "logo_data");
}

// -- DTO struct tests --

#[test]
fn receipt_settings_dto_debug() {
    let dto = ReceiptSettingsDto {
        show_currency: false,
        decimal_separator: "dot".into(),
        show_tax: true,
        footer: "Thanks".into(),
        paper_width: "standard".into(),
        show_table_number: false,
        margin_top: 0,
        margin_bottom: 0,
        margin_left: 0,
        margin_right: 0,
        tax_rounding_mode: Some("half_up".into()),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Thanks"));
    assert!(d.contains("dot"));
}

#[test]
fn receipt_settings_dto_deserialize() {
    let json = r##"{"showCurrency":true,"decimalSeparator":"comma","showTax":false,"footer":"","paperWidth":"narrow","showTableNumber":true,"marginTop":5,"marginBottom":3,"marginLeft":2,"marginRight":2}"##;
    let dto: ReceiptSettingsDto = serde_json::from_str(json).unwrap();
    assert!(dto.show_currency);
    assert_eq!(dto.decimal_separator, "comma");
    assert_eq!(dto.margin_top, 5);
}

#[test]
fn store_settings_dto_debug() {
    let dto = StoreSettingsDto {
        name: "Test Store".into(),
        address: "123 Rd".into(),
        tax_id: "T1".into(),
        currency: "IDR".into(),
        branch: "Main".into(),
        logo: String::default(),
        thousands_separator: None,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Test Store"));
}

#[test]
fn store_settings_dto_serialize() {
    let dto = StoreSettingsDto {
        name: "S".into(),
        address: "A".into(),
        tax_id: "T".into(),
        currency: "USD".into(),
        branch: "B".into(),
        logo: "L".into(),
        thousands_separator: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "S");
    assert_eq!(json["currency"], "USD");
}

// ── Credit settlement ─────────────────────────────────

/// Seed one completed sale plus a tender row so `settle_credit_scoped` has
/// something real to claim, and one owner session that may write settings.
fn credit_settlement_fixture(sale_id: &str, method: &str) -> (TestBridge, String) {
    // Two databases: the identity DB holds the user and the role that grants
    // settings.edit, the store DB holds the sale and its tender row.
    let identity = fresh_conn();
    Store::new(&identity).seed_default_roles().unwrap();
    identity
        .execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
               VALUES ('u-1', 'rina', 'h', 'Rina', 'role-owner', 1, '2026-01-01', '2026-01-01');",
        )
        .expect("seeding the identity user");
    let bridge = TestBridge::new().with_conn(identity);
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at, updated_at)
               VALUES ('{sale_id}', 25000, 'IDR', 1, 'completed', 'u-1', '2026-01-01', '2026-01-01');
             INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
               VALUES ('pay-{sale_id}', '{sale_id}', '{method}', 25000, 'IDR', '2026-01-01');"
        ))
        .expect("seeding a completed sale");
    }
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        kasirmu_core::session::SessionContext::new(
            "u-1".into(),
            "role-owner".into(),
            "term-1".into(),
            "default".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (bridge, sale_id.to_string())
}

/// SETTLE-CREDIT-SILENT-NOOP-01. The UPDATE had no status predicate and its row
/// count was discarded, so an unknown sale id, a sale with no credit tender, and a
/// replay all reported success. The replay also MOVED `settled_at` forward and lost
/// the original settlement time.
#[tokio::test]
async fn settle_credit_refuses_a_sale_that_does_not_exist() {
    let (bridge, _) = credit_settlement_fixture("s-credit", "credit");
    let err = settle_credit_scoped(&bridge.ctx(), "tok", "s-missing")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("does not exist"),
        "an unknown sale must be named, got: {err}"
    );
}

#[tokio::test]
async fn settle_credit_refuses_a_sale_with_no_credit_tender() {
    let (bridge, _) = credit_settlement_fixture("s-cash", "cash");
    let err = settle_credit_scoped(&bridge.ctx(), "tok", "s-cash")
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("no credit tender"),
        "a non-credit sale must be refused, got: {err}"
    );
}

#[tokio::test]
async fn settle_credit_keeps_the_first_settlement_time_on_replay() {
    let (bridge, sale_id) = credit_settlement_fixture("s-replay", "credit");
    settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .unwrap();
    let first: String = bridge
        .db_manager()
        .open_store("default")
        .unwrap()
        .lock()
        .unwrap()
        .query_row(
            "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap();

    // A second click is harmless and must not rewrite the record.
    settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .unwrap();
    let second: String = bridge
        .db_manager()
        .open_store("default")
        .unwrap()
        .lock()
        .unwrap()
        .query_row(
            "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        first, second,
        "the first settlement time must survive a replay"
    );
}

#[test]
fn credit_settings_dto_deserialize() {
    let json = r##"{"enabled":true,"reminderIntervalHours":24,"maxLimitMinor":500000}"##;
    let dto: CreditSettingsDto = serde_json::from_str(json).unwrap();
    assert!(dto.enabled);
    assert_eq!(dto.reminder_interval_hours, 24);
}

#[test]
fn credit_settings_dto_debug() {
    let dto = CreditSettingsDto {
        enabled: false,
        reminder_interval_hours: 12,
        max_limit_minor: 100000,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("100000"));
}

#[test]
fn hardware_settings_dto_serialize() {
    let dto = HardwareSettingsDto {
        printer_connection: "USB".into(),
        printer_device_path: "/dev/usb/lp0".into(),
        printer_paper_size: "80mm".into(),
        scanner_device_id: "scanner-1".into(),
        scanner_input_mode: "keyboard".into(),
        scale_connection: "serial".into(),
        scale_device_path: "COM3".into(),
        scale_baud_rate: 115200,
        scale_zero_on_boot: true,
        kitchen_printer_connection: "network".into(),
        kitchen_printer_device_path: "192.168.1.51".into(),
        schema_version: 1,
        sound_volume: 60,
        dark_mode: true,
        scale_auto_zero: false,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["printerConnection"], "USB");
    assert_eq!(json["scaleConnection"], "serial");
    assert_eq!(json["soundVolume"], 60);
}

#[test]
fn user_pref_entry_deserialize() {
    let json = r##"{"key":"theme","value":"dark"}"##;
    let entry: UserPrefEntry = serde_json::from_str(json).unwrap();
    assert_eq!(entry.key, "theme");
    assert_eq!(entry.value, "dark");
}

// ── Generic get_setting / set_setting tests ──────────────────

#[test]
fn get_setting_returns_none_for_missing_key() {
    let conn = fresh_conn();
    let result = run_get_setting(&conn, "nonexistent.key").unwrap();
    assert!(result.is_none());
}

#[test]
fn set_setting_persists_and_get_returns_it() {
    let conn = fresh_conn();
    run_set_setting(
        &conn,
        "payment.stripe_key",
        "sk_test_abc123",
        "test-terminal",
    )
    .unwrap();
    let result = run_get_setting(&conn, "payment.stripe_key").unwrap();
    assert_eq!(result, Some("sk_test_abc123".into()));
}

#[test]
fn set_setting_overwrites_previous_value() {
    let conn = fresh_conn();
    run_set_setting(&conn, "my.key", "v1", "test-terminal").unwrap();
    run_set_setting(&conn, "my.key", "v2", "test-terminal").unwrap();
    let result = run_get_setting(&conn, "my.key").unwrap();
    assert_eq!(result, Some("v2".into()));
}

#[test]
fn set_setting_empty_string_clears_value() {
    let conn = fresh_conn();
    run_set_setting(&conn, "key", "hello", "test-terminal").unwrap();
    run_set_setting(&conn, "key", "", "test-terminal").unwrap();
    let result = run_get_setting(&conn, "key").unwrap();
    assert_eq!(result, Some("".into()));
}

#[test]
fn run_set_setting_writes_delta_row() {
    let conn = fresh_conn();
    run_set_setting(&conn, "delta.test", "delta-val", "term-delta").unwrap();
    // Settings value must be persisted.
    assert_eq!(
        Settings::get(&conn, "delta.test").unwrap(),
        Some("delta-val".into())
    );
    // Delta row must exist at version 1.
    assert_eq!(
        Settings::get_version(&conn, "delta.test", "term-delta").unwrap(),
        Some(1)
    );
}

#[test]
fn get_setting_after_multiple_keys_only_returns_requested() {
    let conn = fresh_conn();
    run_set_setting(&conn, "a", "1", "test-terminal").unwrap();
    run_set_setting(&conn, "b", "2", "test-terminal").unwrap();
    run_set_setting(&conn, "c", "3", "test-terminal").unwrap();
    assert_eq!(run_get_setting(&conn, "b").unwrap(), Some("2".into()));
    assert_eq!(run_get_setting(&conn, "d").unwrap(), None);
}

#[test]
fn get_setting_redacts_secret_keys() {
    let conn = fresh_conn();
    // Write secret values via Settings directly (bypassing get_setting).
    //
    // WHY THE SEED DOES NOT GO THROUGH run_set_setting: this test asserts a
    // READ-side property, so the write is scaffolding only. Since 0f26a4b29 the
    // tracked funnel refuses a deny-listed credential stored in cleartext
    // (Settings::refuse_cleartext_credential), so funnel-seeding it fails on the
    // write and never reaches the redaction assertion - the test would then prove
    // nothing about the read. Settings::set is the untracked door the lifecycle
    // managers themselves use, and it stores what it is handed, which is the only
    // way to plant a cleartext secret and show the reader refuses to hand it back.
    // Do NOT tidy these lines back onto run_set_setting.
    Settings::set(&conn, "sync_api_key", "secret-key").unwrap();
    Settings::set(&conn, "pg_sync.password", "db-pass").unwrap();
    // lan_server.* is manager-owned: the guarded writer rejects it (see
    // run_set_setting_rejects_lan_server_keys), so seed it raw.
    Settings::set(&conn, "lan_server.psk", "psk-val").unwrap();
    // smtp_config is the one named exception to that cleartext refusal
    // (Settings::CLEARTEXT_CREDENTIAL_EXCEPTION), so it still goes through the
    // writer a real save takes - the merge seam, not a refusal.
    run_set_setting(&conn, "smtp_config", "smtp-secret", "t").unwrap();
    Settings::set(&conn, "license.api_key", "lic-key").unwrap();
    Settings::set(&conn, "stripe.api_key", "sk_test_stripe").unwrap();
    Settings::set(&conn, "square.api_key", "sq_test_square").unwrap();
    Settings::set(&conn, "midtrans.server_key", "mid_test").unwrap();
    // All secret keys must return None via get_setting.
    assert_eq!(run_get_setting(&conn, "sync_api_key").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "pg_sync.password").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "lan_server.psk").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "smtp_config").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "license.api_key").unwrap(), None);
    // UI-1: payment gateway credentials must never reach the renderer.
    assert_eq!(run_get_setting(&conn, "stripe.api_key").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "square.api_key").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "midtrans.server_key").unwrap(), None);
    // Non-secret keys still work.
    run_set_setting(&conn, "store.name", "My Store", "t").unwrap();
    assert_eq!(
        run_get_setting(&conn, "store.name").unwrap(),
        Some("My Store".into())
    );
}

// ── CamelCase serde round-trip tests ─────────────────────────

#[test]
fn receipt_settings_dto_serde_roundtrip() {
    let dto = ReceiptSettingsDto {
        show_currency: true,
        decimal_separator: "comma".into(),
        show_tax: false,
        footer: "Round Trip".into(),
        paper_width: "narrow".into(),
        show_table_number: true,
        margin_top: 5,
        margin_bottom: 3,
        margin_left: 2,
        margin_right: 1,
        tax_rounding_mode: Some("half_up".into()),
    };
    let json = serde_json::to_value(&dto).unwrap();
    let back: ReceiptSettingsDto = serde_json::from_value(json).unwrap();
    assert!(back.show_currency);
    assert_eq!(back.decimal_separator, "comma");
    assert!(!back.show_tax);
    assert_eq!(back.footer, "Round Trip");
    assert_eq!(back.paper_width, "narrow");
    assert!(back.show_table_number);
    assert_eq!(back.margin_top, 5);
}

#[test]
fn store_settings_dto_serde_roundtrip() {
    let dto = StoreSettingsDto {
        name: "Round".into(),
        address: "Trip St".into(),
        tax_id: "RT-001".into(),
        currency: "EUR".into(),
        branch: "Main".into(),
        logo: "logo_data".into(),
        thousands_separator: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    let back: StoreSettingsDto = serde_json::from_value(json).unwrap();
    assert_eq!(back.name, "Round");
    assert_eq!(back.tax_id, "RT-001");
    assert_eq!(back.logo, "logo_data");
}

#[test]
fn credit_settings_dto_serde_roundtrip() {
    let dto = CreditSettingsDto {
        enabled: true,
        reminder_interval_hours: 48,
        max_limit_minor: 999999,
    };
    let json = serde_json::to_value(&dto).unwrap();
    let back: CreditSettingsDto = serde_json::from_value(json).unwrap();
    assert!(back.enabled);
    assert_eq!(back.reminder_interval_hours, 48);
}

#[test]
fn hardware_settings_dto_serde_roundtrip() {
    let dto = HardwareSettingsDto {
        printer_connection: "Network".into(),
        printer_device_path: "192.168.1.100".into(),
        printer_paper_size: "58mm".into(),
        scanner_device_id: "scanner-2".into(),
        scanner_input_mode: "serial".into(),
        scale_connection: "usb".into(),
        scale_device_path: "/dev/hidraw0".into(),
        scale_baud_rate: 9600,
        scale_zero_on_boot: false,
        kitchen_printer_connection: "network".into(),
        kitchen_printer_device_path: "10.0.0.50".into(),
        schema_version: 1,
        sound_volume: 80,
        dark_mode: false,
        scale_auto_zero: true,
    };
    let json = serde_json::to_value(&dto).unwrap();
    let back: HardwareSettingsDto = serde_json::from_value(json).unwrap();
    assert_eq!(back.printer_connection, "Network");
    assert_eq!(back.scanner_device_id, "scanner-2");
    assert_eq!(back.scale_connection, "usb");
    assert_eq!(back.sound_volume, 80);
    assert!(back.scale_auto_zero);
}

/// The orphan-cleanup keys in `get_hardware_settings` must stay
/// in sync with the constants in `platform_core::settings::keys`.
///
/// Converted in the same pass as the license pin below, because it had the
/// identical tautological shape: it retyped `"printer.connection"` and the other
/// four **inside this test** and compared those transcriptions to the constants,
/// so both sides of the equality were written by hand in one file. It stayed
/// green however `settings.rs` moved and went red only when the test was edited.
/// Now it sweeps `SETTINGS_RS` — `include_str!` of the real producer — and asks
/// the two questions worth asking: does the producer name only declared keys in
/// these families, and are all of the family constants still named there at all.
/// A red run means `settings.rs` or `keys.rs` changed, not this file.
#[test]
fn hw_orphan_keys_match_platform_core_constants() {
    assert_producer_names_only_declared_keys(SETTINGS_RS, "settings.rs", "PRINTER_");
    assert_producer_names_only_declared_keys(SETTINGS_RS, "settings.rs", "SCANNER_");
}

// ── Managed-key write guard (review MED-1) ─────────────────────

#[test]
fn run_set_setting_rejects_local_api_keys() {
    let conn = fresh_conn();
    for key in ["local_api.enabled", "local_api.port", "local_api.secret"] {
        let err = run_set_setting(&conn, key, "1", "t-1").unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("Local API controls")),
            "{key} must be rejected from the raw settings writer: {err:?}"
        );
        // And nothing was persisted.
        assert!(
            Settings::get(&conn, key).unwrap().is_none(),
            "{key} must not reach the settings table"
        );
    }
}

#[test]
fn run_set_setting_allows_unmanaged_keys() {
    let conn = fresh_conn();
    run_set_setting(&conn, "sync.enabled", "1", "t-1").unwrap();
    // Prefix lookalikes are NOT managed keys.
    run_set_setting(&conn, "local_api_x.enabled", "1", "t-1").unwrap();
    run_set_setting(&conn, "my_local_api.enabled", "1", "t-1").unwrap();
}

/// The prefix rule, asserted through the shared predicate the bridge now calls.
///
/// This used to be a test of a bridge-local `is_managed_key` with a bridge-local
/// list of prefixes. It keeps the same cases — including `sync.auth_token`, which
/// is a credential but NOT manager-owned, so it is the case that would break if
/// the two rules were ever collapsed into one — and adds the agreement check:
/// the label lookup may never widen or narrow what the shared predicate claims.
#[test]
fn manager_owned_prefix_semantics() {
    assert!(is_manager_owned_key("local_api.enabled"));
    assert!(is_manager_owned_key("local_api.")); // even the bare prefix is owned
    assert!(!is_manager_owned_key("local_api"));
    assert!(is_manager_owned_key("lan_server.psk")); // same class, same guard
    assert!(is_manager_owned_key("lan_server.enabled"));
    assert!(!is_manager_owned_key("sync.auth_token"));
    for key in [
        "local_api.enabled",
        "lan_server.psk",
        "sync.auth_token",
        "local_api",
    ] {
        assert_eq!(
            managed_key_owner(key).is_some(),
            is_manager_owned_key(key),
            "{key}: the owner label must never widen or narrow the shared rule",
        );
    }
}

/// The one thing the bridge still owns about this rule: which manager a refused
/// key belongs to, for the message the UI shows. Built from the shared key
/// constants, so no second prefix list exists in this crate.
#[test]
fn managed_key_owner_labels_the_manager() {
    assert_eq!(managed_key_owner("local_api.secret"), Some("Local API"));
    assert_eq!(managed_key_owner("local_api."), Some("Local API"));
    assert_eq!(managed_key_owner("lan_server.enabled"), Some("LAN server"));
    assert_eq!(managed_key_owner("lan_server.bind"), Some("LAN server"));
    // Prefix lookalikes are not families, and neither is an ordinary key.
    assert_eq!(managed_key_owner("local_api_x.enabled"), None);
    assert_eq!(managed_key_owner("my_local_api.enabled"), None);
    assert_eq!(managed_key_owner("sync.auth_token"), None);
}

/// The guard folds and the label lookup has to fold the same way, or a refusal
/// names the wrong manager. The case above cannot see this: every spelling it
/// tries is already exact lowercase, so the two agree by construction. This was
/// the third site of that half-folded pattern in one subsystem (`d690f8f66`
/// closed the ingest boolean; the deny and device lists folded before it), and
/// it is why `keys::normalised_candidate` is public instead of a second
/// normalisation being written here. The lookalikes are tried folded too, to
/// show the fold only re-labels a claim the shared rule already makes — it
/// never widens the rule.
#[test]
fn managed_key_owner_labels_a_variant_spelling_like_the_lowercase_form() {
    for (variant, exact, owner) in [
        ("LOCAL_API.SECRET", "local_api.secret", Some("Local API")),
        ("  Lan_Server.Bind  ", "lan_server.bind", Some("LAN server")),
        ("\tLAN_SERVER.PSK\n", "lan_server.psk", Some("LAN server")),
    ] {
        assert!(
            is_manager_owned_key(variant),
            "{variant:?}: the shared gate does not claim this variant, so the case proves nothing"
        );
        assert_eq!(
            managed_key_owner(variant),
            owner,
            "{variant:?}: a refused key must carry the name of its manager, not the generic label"
        );
        assert_eq!(
            managed_key_owner(variant),
            managed_key_owner(exact),
            "{variant:?} must label exactly like the lowercase form {exact:?}"
        );
    }
    for variant in ["LOCAL_API_X.ENABLED", "  My_Lan_Server.Bind  "] {
        assert!(
            !is_manager_owned_key(variant),
            "{variant:?}: the shared gate must not claim a prefix lookalike"
        );
        assert!(
            managed_key_owner(variant).is_none(),
            "{variant:?}: folding a lookalike must not turn it into a managed key"
        );
    }
}

/// The refusal text is what the UI shows, so it is pinned byte for byte — the
/// owner name included. Deleting the bridge-local predicate must not move it.
#[test]
fn run_set_setting_refusal_message_is_byte_identical() {
    let conn = fresh_conn();
    let err = run_set_setting(&conn, "local_api.enabled", "1", "t-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.as_str() == "local_api.enabled is managed by the Local API controls \u{2014} use those"),
        "exact message the UI shows: {err:?}",
    );
    let err = run_set_setting(&conn, "lan_server.bind", "0.0.0.0", "t-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.as_str() == "lan_server.bind is managed by the LAN server controls \u{2014} use those"),
        "exact message the UI shows: {err:?}",
    );
}

#[test]
fn run_set_setting_rejects_lan_server_keys() {
    let conn = fresh_conn();
    let err = run_set_setting(&conn, "lan_server.enabled", "1", "t-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("LAN server controls")),
        "lan_server.* must name its owning controls: {err:?}"
    );
}

// ── Deployment info tests ───────────────────────────────────

#[test]
fn build_deployment_info_returns_pkg_version() {
    let info = build_deployment_info();
    assert_eq!(info.app_version, env!("CARGO_PKG_VERSION"));
}

// ── Shared credential deny list (C-2 · the sync_terminal_secret typo) ──

use platform_core::settings::keys;

use crate::data::exportable_settings_rows;

/// The platform-core key registry, read as text so this test can sweep every
/// declared constant instead of trusting a hand-typed list of them.
const KEYS_RS: &str = include_str!("../../../platform/core/src/settings/keys.rs");

/// Every `pub const NAME: &str = "value";` declared in the platform-core key
/// registry, as (const name, key value) pairs.
fn declared_keys() -> Vec<(String, String)> {
    KEYS_RS
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("pub const ")?;
            let (name, tail) = rest.split_once(": &str = \"")?;
            let value = tail.split_terminator('"').next()?.to_string();
            Some((name.to_string(), value))
        })
        .collect()
}

/// True when a constant NAME marks the credential / device-identity family.
///
/// Judged on the NAME, not the value, so a new secret cannot escape the guard
/// by being spelled like an ordinary setting key.
fn is_credential_family(name: &str) -> bool {
    const MARKERS: &[&str] = &[
        "SECRET",
        "API_KEY",
        "PASSWORD",
        "SERVER_KEY",
        "PSK",
        "LICENSE_",
        "SMTP_CONFIG",
        "TERMINAL_ID",
        "MACHINE_ID",
        "FINGERPRINT",
        // `redis.url` carries its password INSIDE the URL
        // (`redis://:PASSWORD@host:6379`), so the whole value is a
        // credential. The marker is the full constant name on purpose:
        // "_URL" would also sweep `sync_server_url`, which is an endpoint
        // and must stay replicable — a second install that is not told the
        // server URL cannot sync at all. Refusing an endpoint is not the
        // same act as refusing a secret.
        "REDIS_URL",
        // `sync.auth_token` is a second cleartext copy of the sync API key.
        // It matched nothing above until it was declared as a constant at
        // all, which is the whole reason it needed a marker of its own: the
        // name carries neither SECRET nor API_KEY nor PASSWORD, so the
        // family test could only catch it by the token word itself. Narrowed
        // to the full constant name for the same reason REDIS_URL is — a
        // bare "TOKEN" would sweep any future `*_TOKEN` setting into the
        // credential family before anyone had decided it was one.
        "AUTH_TOKEN",
        // The LAN TLS identity pair (ADR-88 D3): the sealed private key
        // is a credential and the certificate is device identity, but
        // neither name carries SECRET/API_KEY/PASSWORD. Full constant
        // names, narrowed like REDIS_URL / AUTH_TOKEN above, so a future
        // `*_TLS_*` setting is not swept in before anyone decides it.
        "LOCAL_API_LAN_TLS_KEY",
        "LOCAL_API_LAN_TLS_CERT",
        // The tablet LAN client Noise static secret: a credential whose
        // name carries no SECRET/API_KEY/PASSWORD marker. Full constant
        // name, narrowed like the TLS pair above.
        "LAN_CLIENT_NOISE_STATIC",
    ];
    MARKERS.iter().any(|marker| name.contains(marker))
}

/// `license.rs` and `settings.rs`, read as TEXT, so a sweep can look at what the
/// writers actually say rather than at this file's recollection of it. A table
/// here that retypes those spellings can only ever compare a transcription to a
/// constant: it would go red by being edited and stay green while the producer
/// drifted, which is the one thing a drift pin must not do. Same mechanism as
/// [`KEYS_RS`] above, applied to the consumers.
const LICENSE_RS: &str = include_str!("license.rs");
const SETTINGS_RS: &str = include_str!("settings.rs");

/// Suffixes that make a dotted literal a filename rather than a settings key.
const NON_KEY_SUFFIXES: &[&str] = &[
    ".rs", ".sql", ".json", ".toml", ".md", ".db", ".txt", ".css", ".ts", ".tsx",
];

/// Every string literal in a Rust source text, comments removed and backslash
/// escapes honoured, so a key named in prose can never be mistaken for a key a
/// call actually writes.
fn string_literals(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '/' && next == Some('/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if c == '/' && next == Some('*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            continue;
        }
        if c == '"' {
            i += 1;
            let mut lit = String::default();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' && i + 1 < chars.len() {
                    lit.push(chars[i + 1]);
                    i += 2;
                } else {
                    lit.push(chars[i]);
                    i += 1;
                }
            }
            i += 1;
            out.push(lit);
            continue;
        }
        i += 1;
    }
    out
}

/// Whether a literal has the shape of a `family.leaf` settings key.
///
/// Deliberately conservative — dotted, lowercase, nothing the registry never
/// spells. An underscore-only key (`machine_id`, `smtp_config`) is outside the
/// shape rule, and a drift there is caught by the reverse leg below, which
/// requires every constant of a swept family to still be named by the producer.
fn looks_like_a_settings_key(lit: &str) -> bool {
    let bytes = lit.as_bytes();
    lit.len() >= 4
        && lit.len() <= 48
        && bytes[0].is_ascii_lowercase()
        && lit.contains('.')
        && !lit.starts_with('.')
        && !lit.ends_with('.')
        && !lit.contains("..")
        && !lit.contains("__")
        && !lit.ends_with('_')
        && !NON_KEY_SUFFIXES.iter().any(|suffix| lit.ends_with(suffix))
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'.' || *b == b'_')
}

/// The swept assertion, run once per producer-and-family pair.
///
/// Forward: every key-shaped literal the producer actually wrote, in that
/// family, must be a value `keys.rs` declares. Both directions of a rename trip
/// this, because the writer's bytes are compared against the registry's bytes —
/// nothing in this test file names a spelling at all.
///
/// Reverse: every declared constant of the family must still be named by the
/// producer, either as a literal or through the constant. A writer that quietly
/// stops naming a denied row is a fact worth a red line.
fn assert_producer_names_only_declared_keys(source: &str, producer: &str, name_prefix: &str) {
    let declared = declared_keys();
    let families: Vec<(String, String)> = declared
        .iter()
        .filter(|(name, value)| name.starts_with(name_prefix) && looks_like_a_settings_key(value))
        .cloned()
        .collect();
    assert!(
        !families.is_empty(),
        "keys.rs declares no {name_prefix}* constant with a dotted key: the parser broke, \
         not the guard"
    );
    let swept: Vec<String> = string_literals(source)
        .into_iter()
        .filter(|lit| looks_like_a_settings_key(lit))
        .collect();
    assert!(
        !swept.is_empty(),
        "the sweep read no key-shaped literal out of {producer}: the include_str path \
         moved or the parser broke"
    );
    for lit in &swept {
        let prefix = format!("{}.", lit.split('.').next().unwrap_or_default());
        if !families
            .iter()
            .any(|(_, value)| value.starts_with(prefix.as_str()))
        {
            continue;
        }
        assert!(
            declared.iter().any(|(_, value)| value == lit),
            "{producer} names the settings key {lit:?}, which no constant in \
             platform/core/src/settings/keys.rs declares. The guard lists are built FROM \
             those constants, so this row is written unguarded. Fix the call site or the \
             registry — editing this test file cannot make this true."
        );
    }
    for (name, value) in &families {
        let named = source.contains(name.as_str()) || swept.iter().any(|lit| lit == value);
        assert!(
            named,
            "keys.rs declares {name} = {value:?}, but {producer} names it neither as a \
             literal nor through the constant: the guard now covers a row this producer \
             does not write. Either name it, or retire the constant in the same commit."
        );
    }
}

#[test]
fn every_credential_family_key_declared_in_keys_rs_is_blocked() {
    let declared = declared_keys();
    assert!(
        declared.len() > 40,
        "parsed only {} key constants out of keys.rs - the parser broke, not the guard",
        declared.len()
    );

    // (1) forward: every credential-family constant is denied somewhere - the
    // credentials on both surfaces, the two device-identity keys on the export
    // surface only (that asymmetry is a recorded decision, see the table test).
    let mut swept = 0;
    for (name, key) in &declared {
        if !is_credential_family(name) {
            continue;
        }
        swept += 1;
        assert!(
            refused_by_portable_package(key),
            "credential {name} = {key:?} leaks through the GUI export/restore redaction"
        );
        if !NON_EXPORTABLE_DEVICE_KEYS.contains(&key.as_str()) {
            assert!(
                is_secret_key(key),
                "credential {name} = {key:?} is readable through the raw get_setting IPC"
            );
        }
    }
    // (2) reverse: nothing is denied by an ad-hoc literal that no constant
    // declares - that is exactly how the dotted "sync.terminal_secret" entry
    // looked correct while covering nothing.
    for key in SECRET_KEY_DENY_LIST
        .iter()
        .chain(NON_EXPORTABLE_DEVICE_KEYS.iter())
    {
        assert!(
            declared.iter().any(|(_, v)| v.as_str() == *key),
            "deny-list entry {key:?} is a retyped literal, not a declared key constant"
        );
    }
    // (3) no entry is only half-registered: the swept set and the two lists
    // must be the same size, so a family constant cannot be added outside a
    // list and a list entry cannot be dropped without a name change.
    assert_eq!(
        swept,
        SECRET_KEY_DENY_LIST.len() + NON_EXPORTABLE_DEVICE_KEYS.len(),
        "keys.rs declares a different credential family than the deny lists cover"
    );

    let mut dedup: Vec<&str> = SECRET_KEY_DENY_LIST.to_vec();
    dedup.sort_unstable();
    dedup.dedup();
    assert_eq!(
        dedup.len(),
        SECRET_KEY_DENY_LIST.len(),
        "the shared deny list carries a duplicate entry"
    );
}

/// The same family stated as a table, so a review reads the coverage without
/// parsing the registry: name -> constant -> both verdicts.
#[test]
fn credential_table_is_blocked_by_both_surfaces() {
    let table: [(&str, &str); 23] = [
        ("SYNC_API_KEY", keys::SYNC_API_KEY),
        ("AUTH_TOKEN", keys::AUTH_TOKEN),
        ("SYNC_TERMINAL_SECRET", keys::SYNC_TERMINAL_SECRET),
        ("PG_SYNC_PASSWORD", keys::PG_SYNC_PASSWORD),
        ("REDIS_URL", keys::REDIS_URL),
        ("RATE_SYNC_API_KEY", keys::RATE_SYNC_API_KEY),
        ("LAN_SERVER_PSK", keys::LAN_SERVER_PSK),
        ("LAN_CLIENT_NOISE_STATIC", keys::LAN_CLIENT_NOISE_STATIC),
        ("LOCAL_API_SECRET", keys::LOCAL_API_SECRET),
        ("SMTP_CONFIG", keys::SMTP_CONFIG),
        ("LICENSE_API_KEY", keys::LICENSE_API_KEY),
        ("LICENSE_PAYLOAD", keys::LICENSE_PAYLOAD),
        ("LICENSE_SIGNATURE", keys::LICENSE_SIGNATURE),
        ("LICENSE_TENANT_ID", keys::LICENSE_TENANT_ID),
        ("LICENSE_PHONE", keys::LICENSE_PHONE),
        ("STRIPE_API_KEY", keys::STRIPE_API_KEY),
        ("SQUARE_API_KEY", keys::SQUARE_API_KEY),
        ("MIDTRANS_SERVER_KEY", keys::MIDTRANS_SERVER_KEY),
        ("SYNC_TERMINAL_ID", keys::SYNC_TERMINAL_ID),
        ("MACHINE_ID", keys::MACHINE_ID),
        ("HARDWARE_FINGERPRINT", keys::HARDWARE_FINGERPRINT),
        ("LOCAL_API_LAN_TLS_KEY", keys::LOCAL_API_LAN_TLS_KEY),
        ("LOCAL_API_LAN_TLS_CERT", keys::LOCAL_API_LAN_TLS_CERT),
    ];
    // The table is the readable statement of the swept set, so it must BE the
    // swept set. The computed balance in
    // `every_credential_family_key_declared_in_keys_rs_is_blocked` passes on
    // its own while this table lags a constant behind (LICENSE_PHONE did,
    // between bfd03822f and here) — a subset table that passes and a balance
    // that passes are two different guarantees, so the one-to-one is an
    // assertion, not a review act.
    let mut swept_names: Vec<String> = declared_keys()
        .into_iter()
        .filter(|(name, _)| is_credential_family(name))
        .map(|(name, _)| name)
        .collect();
    swept_names.sort();
    let mut table_names: Vec<String> = table.iter().map(|(name, _)| name.to_string()).collect();
    table_names.sort();
    assert_eq!(
        table_names, swept_names,
        "the credential table and the swept family must be the same set"
    );
    for (name, key) in table {
        assert!(
            refused_by_portable_package(key),
            "{name} = {key:?} must never be exported"
        );
        let credential = !keys::NON_EXPORTABLE_DEVICE_KEYS.contains(&key);
        assert_eq!(
            is_secret_key(key),
            credential,
            "{name} = {key:?}: credentials are IPC-blocked, device identity is not"
        );
    }
}

/// The hardware fingerprint is device identity like machine_id (it is the
/// license server's one-trial-per-device lock), so BOTH untrusted lanes
/// refuse it while the local manager lane keeps minting it.
#[test]
fn hardware_fingerprint_is_refused_on_both_untrusted_lanes() {
    for policy in [IngestPolicy::RemoteSync, IngestPolicy::PortablePackage] {
        assert!(
            !policy.admits(keys::HARDWARE_FINGERPRINT),
            "{policy:?} must refuse the device fingerprint"
        );
    }
    assert!(
        IngestPolicy::TrustedLocal.admits(keys::HARDWARE_FINGERPRINT),
        "license.rs mints the fingerprint locally and must keep working"
    );
}

/// The reviewer's finding: `redis.url` is spelled like an endpoint and
/// declared like one, but the form operators actually save embeds the
/// password in the URL — `redis://:PASSWORD@10.0.0.5:6379`. It was absent
/// from the credential list, so `RemoteSync` admitted it verbatim and every
/// peer got the cleartext password; symmetrically a peer could repoint this
/// install's Redis. Both untrusted lanes now refuse it, and the local lane
/// still admits it because the operator has to be able to save it.
#[test]
fn redis_url_with_embedded_password_is_refused_on_both_untrusted_lanes() {
    let conn = fresh_conn();
    let url = "redis://:s3cr3t@10.0.0.5:6379";
    // Ingress: a peer cannot write it onto this install.
    for policy in [IngestPolicy::RemoteSync, IngestPolicy::PortablePackage] {
        assert!(
            !policy.admits(keys::REDIS_URL),
            "{policy:?} must refuse redis.url"
        );
        assert!(
            !Settings::set_with_policy(&conn, keys::REDIS_URL, url, policy).unwrap(),
            "{policy:?} must write nothing"
        );
    }
    assert_eq!(Settings::get(&conn, keys::REDIS_URL).unwrap(), None);
    // Egress: saving it locally must not queue it for peers.
    Settings::set(&conn, keys::REDIS_URL, url).unwrap();
    let store = Store::new(&conn);
    let entries = HashMap::from([(keys::REDIS_URL.to_string(), url.to_string())]);
    enqueue_settings_updates(&store, &entries, "term-1", "store-x").unwrap();
    assert!(
        store
            .list_pending_offline_for_tenant("store-x")
            .unwrap()
            .is_empty(),
        "the redis password must not be offered to the network"
    );
    // Reads: the raw IPC surface must not hand it to the renderer...
    assert_eq!(run_get_setting(&conn, keys::REDIS_URL).unwrap(), None);
    // ...while the daemon's own typed accessor still works, which is what
    // keeps terminal startup reading its cache config.
    assert_eq!(Settings::get_redis_url(&conn).unwrap(), url);
    // And the local lane that owns the write still admits it.
    assert!(IngestPolicy::TrustedLocal.admits(keys::REDIS_URL));
}

/// The typo regression itself: the stored key is UNDERSCORED, the old entry
/// was DOTTED, so get_setting handed back the terminal secret ciphertext.
#[test]
fn get_setting_blocks_underscored_sync_terminal_secret() {
    let conn = fresh_conn();
    Settings::set(&conn, keys::SYNC_TERMINAL_SECRET, "enc:v1:deadbeef").unwrap();
    Settings::set(&conn, keys::LOCAL_API_SECRET, "a1b2c3").unwrap();
    assert_eq!(
        run_get_setting(&conn, keys::SYNC_TERMINAL_SECRET).unwrap(),
        None,
        "sync_terminal_secret ciphertext must never reach the raw get_setting IPC"
    );
    assert_eq!(
        run_get_setting(&conn, keys::LOCAL_API_SECRET).unwrap(),
        None,
        "local_api.secret must be blocked on both shells (the tablet list omitted it)"
    );
    let rows = exportable_settings_rows(vec![(
        keys::SYNC_TERMINAL_SECRET.to_string(),
        "enc:v1:deadbeef".to_string(),
    )]);
    assert!(
        rows.is_empty(),
        "the terminal secret must not ride in a package"
    );
}

/// Deliberate asymmetry, recorded: the cleartext half of the credential pair
/// and the machine fingerprint stay IPC-readable (the shipped UI reads them
/// back through get_setting) while being barred from portable packages.
#[test]
fn device_identity_keys_stay_readable_but_never_exportable() {
    let conn = fresh_conn();
    Settings::set(&conn, keys::SYNC_TERMINAL_ID, "term-42").unwrap();
    Settings::set(&conn, keys::MACHINE_ID, "MACHINE-FP").unwrap();
    assert_eq!(
        run_get_setting(&conn, keys::SYNC_TERMINAL_ID).unwrap(),
        Some("term-42".into()),
        "sync_terminal_id stays IPC-readable by decision - it is an identifier"
    );
    assert_eq!(
        run_get_setting(&conn, keys::MACHINE_ID).unwrap(),
        Some("MACHINE-FP".into()),
        "machine_id stays IPC-readable by decision - get_machine_id has no gate"
    );
    assert!(refused_by_portable_package(keys::SYNC_TERMINAL_ID));
    assert!(refused_by_portable_package(keys::MACHINE_ID));
}
// ── SYNC egress: a locally written secret must not be offered to peers ──

/// The enqueue leg was the one settings surface with no guard at all: reads
/// refused the deny list, writes refused the manager prefixes, and
/// `enqueue_settings_updates` queued anything. Fails against HEAD, where a
/// `local_api.secret` saved locally replicated to every terminal in the tenant.
#[test]
fn enqueue_settings_updates_does_not_replicate_secret_or_device_keys() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    let entries = HashMap::from([
        ("store.name".to_string(), "Warung Sedap".to_string()),
        ("receipt.footer".to_string(), "Terima kasih".to_string()),
        (
            "local_api.secret".to_string(),
            "own-signing-secret".to_string(),
        ),
        ("local_api.enabled".to_string(), "true".to_string()),
        (
            "machine_id".to_string(),
            "own-machine-fingerprint".to_string(),
        ),
        (
            "sync_terminal_secret".to_string(),
            "own-terminal-secret".to_string(),
        ),
        ("license.api_key".to_string(), "own-license-key".to_string()),
        ("lan_server.bind".to_string(), "0.0.0.0".to_string()),
    ]);

    enqueue_settings_updates(&store, &entries, "term-1", "store-x").unwrap();

    let pending = store.list_pending_offline_for_tenant("store-x").unwrap();
    let queued: Vec<String> = pending
        .iter()
        .map(|item| {
            serde_json::from_str::<serde_json::Value>(&item.payload)
                .ok()
                .and_then(|v| v["key"].as_str().map(String::from))
                .unwrap_or_default()
        })
        .collect();
    assert!(
        queued.contains(&"store.name".to_string()),
        "ordinary key must replicate: {queued:?}"
    );
    assert!(
        queued.contains(&"receipt.footer".to_string()),
        "ordinary key must replicate: {queued:?}"
    );
    for forbidden in [
        "local_api.secret",
        "local_api.enabled",
        "machine_id",
        "sync_terminal_secret",
        "license.api_key",
        "lan_server.bind",
    ] {
        assert!(
            !queued.iter().any(|k| k == forbidden),
            "{forbidden} must never be offered to the network; queued {queued:?}"
        );
    }
    assert_eq!(
        pending.len(),
        2,
        "exactly the two portable rows may be queued"
    );
}

/// The egress gate must agree with the ingest gate, or the two halves disagree
/// silently the way the two shell deny lists did.
#[test]
fn sync_egress_gate_agrees_with_the_sealed_policy() {
    for key in ["store.name", "currency.default", "theme"] {
        assert!(remote_sync_admits(key), "{key} must replicate");
    }
    for key in [
        "local_api.secret",
        "local_api.enabled",
        "lan_server.psk",
        "machine_id",
        "sync_terminal_id",
        "sync_terminal_secret",
        "stripe.api_key",
    ] {
        assert!(!remote_sync_admits(key), "{key} must not replicate");
    }
}

// ── The batch door: set_settings_scoped used to write straight through
// `Settings::set_tracked`, bypassing `run_set_setting` entirely, so neither
// the manager-key refusal nor the smtp_config keep-on-blank merge reached it.

/// A batch write of `smtp_config` that omits the password must preserve the
/// stored secret, exactly like the single-write funnel now does.
#[test]
fn batch_smtp_config_write_preserves_the_stored_password() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store
        .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
            host: "smtp.old.com".into(),
            from: "a@b.com".into(),
            password: Some("stored-secret".into()),
            ..kasirmu_core::export::email_report::SmtpConfig::default()
        })
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    run_set_settings_batch(
        &tx,
        &HashMap::from([(
            SMTP_CONFIG_SETTINGS_KEY.to_string(),
            r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"b@c.com","use_tls":true}"#
                .to_string(),
        )]),
        "term-1",
    )
    .unwrap();
    tx.commit().unwrap();

    let loaded = store.get_smtp_config().unwrap().unwrap();
    assert_eq!(
        loaded.password.as_deref(),
        Some("stored-secret"),
        "a batch save that omits the password must not destroy it"
    );
    assert_eq!(
        loaded.host, "smtp.new.com",
        "the other fields must still update"
    );
    assert_eq!(loaded.from, "b@c.com");
}

/// The batch funnel must hand back what it wrote, because that is exactly what
/// the command enqueues: the sync payload carries the MERGED blob (with the
/// stored secret carried forward), never the passwordless re-post the client
/// sent. Against the pre-fix shape — where `set_settings_scoped` enqueued the
/// ORIGINAL `entries` — the offered row was not what we had written, and it
/// shipped only because `remote_sync_admits` refuses `smtp_config`.
#[test]
fn batch_funnel_returns_what_it_wrote_so_the_enqueue_carries_the_merged_blob() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store
        .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
            host: "smtp.old.com".into(),
            from: "a@b.com".into(),
            password: Some("stored-secret".into()),
            ..kasirmu_core::export::email_report::SmtpConfig::default()
        })
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let written = run_set_settings_batch(
        &tx,
        &HashMap::from([
            (
                SMTP_CONFIG_SETTINGS_KEY.to_string(),
                r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"b@c.com","use_tls":true}"#
                    .to_string(),
            ),
            ("store_name".to_string(), "My Store".to_string()),
        ]),
        "term-1",
    )
    .unwrap();
    tx.commit().unwrap();

    // What would be offered to the network is exactly what the table holds.
    let stored = Settings::get(&conn, SMTP_CONFIG_SETTINGS_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(
        written.get(SMTP_CONFIG_SETTINGS_KEY),
        Some(&stored),
        "the enqueue map must carry smtp_config as written, not as posted"
    );
    let blob: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert!(
        !blob["password"].as_str().unwrap_or("").is_empty(),
        "the written blob must carry the stored password forward: {blob}"
    );
    assert_eq!(
        blob["host"], "smtp.new.com",
        "the other fields must still update"
    );
    assert_eq!(written.get("store_name"), Some(&"My Store".to_string()));
}

/// Same discipline for the single-write funnel: the two single-write commands
/// enqueue what `run_set_setting` returns, so it must be the value AS WRITTEN.
#[test]
fn single_write_funnel_returns_what_it_wrote() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store
        .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
            host: "smtp.old.com".into(),
            from: "a@b.com".into(),
            password: Some("stored-secret".into()),
            ..kasirmu_core::export::email_report::SmtpConfig::default()
        })
        .unwrap();

    let effective = run_set_setting(
        &conn,
        SMTP_CONFIG_SETTINGS_KEY,
        r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"b@c.com","use_tls":true}"#,
        "term-1",
    )
    .unwrap();

    let stored = Settings::get(&conn, SMTP_CONFIG_SETTINGS_KEY)
        .unwrap()
        .unwrap();
    assert_eq!(
        effective, stored,
        "the single-write funnel must return the merged blob, not the posted one"
    );
}

/// A batch containing a manager-owned key is refused and writes NOTHING — not
/// even the innocent sibling key. Refusal is batch-wide and pre-flight, which
/// is what the command's documented all-or-nothing semantics require.
#[test]
fn batch_write_refuses_local_api_secret_and_writes_nothing() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let err = run_set_settings_batch(
        &tx,
        &HashMap::from([
            (
                "local_api.secret".to_string(),
                "attacker-secret".to_string(),
            ),
            ("store_name".to_string(), "My Store".to_string()),
        ]),
        "term-1",
    )
    .unwrap_err();
    // Commit ANYWAY. The command would have dropped the transaction here, and
    // a rollback would hide a per-row guard that had already written its
    // sibling; committing proves the refusal was pre-flight, not a side effect
    // of the abort.
    tx.commit().unwrap();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("local_api.secret")),
        "refusal must be the Invalid error naming the key: {err:?}"
    );
    assert!(
        Settings::get(&conn, "local_api.secret").unwrap().is_none(),
        "a refused write must not reach the settings table"
    );
    assert!(
        Settings::get(&conn, "store_name").unwrap().is_none(),
        "one bad row must abort the batch, not skip its own row"
    );
}

/// The OTHER half of the guard `Settings::set_tracked` used to apply per row:
/// a deny-listed credential (that is NOT manager-owned, so the first guard
/// cannot see it) must be refused batch-wide before any write. This is the
/// test that pins the bridge's restatement of platform-core's
/// `refuse_cleartext_credential` — if the two ever diverge, this fails.
#[test]
fn batch_write_refuses_a_deny_listed_credential_key() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    // A credential that is NOT manager-owned, so the first guard cannot be what
    // refuses it: "machine_id" is a device key, not a secret, and "local_api.*"
    // is caught by the manager prefix rule.
    assert!(is_secret_setting_key("pg_sync.password"));
    assert!(!is_manager_owned_key("pg_sync.password"));
    let err = run_set_settings_batch(
        &tx,
        &HashMap::from([
            (
                "pg_sync.password".to_string(),
                "spoofed-password".to_string(),
            ),
            ("store_name".to_string(), "My Store".to_string()),
        ]),
        "term-1",
    )
    .unwrap_err();
    tx.commit().unwrap();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("pg_sync.password") && !m.contains("spoofed-password")),
        "refusal must name the key and never the value: {err:?}"
    );
    assert!(
        Settings::get(&conn, "store_name").unwrap().is_none(),
        "the sibling of a refused credential row must not land either"
    );
    // smtp_config is the one named exception and must still be writable, or the
    // email-report card's Save button stays broken.
    assert!(
        is_secret_setting_key(SMTP_CONFIG_SETTINGS_KEY),
        "smtp_config is on the deny list, which is what makes the exception matter"
    );
}

/// The two doors must refuse the same key with the SAME VARIANT. The batch
/// pre-flight raises `BridgeError::Invalid`; the single-write door now asks
/// platform-core the same question (`TrackedSettings::cleartext_credential_refusal`)
/// before its tracked write, so it raises `Invalid` too. Left to the funnel
/// alone its refusal came back as `PlatformError::Internal` and crossed as
/// `BridgeError::Core { sub_kind: Internal }` — one key, one sentence, two
/// error classes depending on which button the user pressed. This test is
/// what stops that drifting back.
#[test]
fn both_write_doors_refuse_a_credential_with_the_same_variant() {
    let key = "pg_sync.password";
    assert!(is_secret_setting_key(key));
    assert!(
        !is_manager_owned_key(key),
        "the manager-key guard must not be what refuses this key"
    );

    let single = run_set_setting(&fresh_conn(), key, "spoofed-password", "term-1").unwrap_err();
    assert!(
        matches!(&single, BridgeError::Invalid(_)),
        "single door must refuse a credential as Invalid, like the batch door: {single:?}"
    );

    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let batch = run_set_settings_batch(
        &tx,
        &HashMap::from([(key.to_string(), "spoofed-password".to_string())]),
        "term-1",
    )
    .unwrap_err();
    tx.commit().unwrap();
    assert!(
        matches!(&batch, BridgeError::Invalid(_)),
        "batch door must refuse a credential as Invalid: {batch:?}"
    );
}

/// And the words must be IDENTICAL: both doors ask platform-core's
/// `cleartext_credential_refusal`, so a refusal says exactly the same sentence
/// whichever door raised it — and it names the key, never the value.
#[test]
fn both_write_doors_credential_refusals_carry_the_identical_message() {
    let key = "pg_sync.password";
    let refusal_message = |err: &BridgeError| match err {
        BridgeError::Invalid(m) => m.clone(),
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    };
    let single = refusal_message(
        &run_set_setting(&fresh_conn(), key, "spoofed-password", "term-1").unwrap_err(),
    );
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let batch = refusal_message(
        &run_set_settings_batch(
            &tx,
            &HashMap::from([(key.to_string(), "spoofed-password".to_string())]),
            "term-1",
        )
        .unwrap_err(),
    );
    tx.commit().unwrap();
    assert_eq!(
        single, batch,
        "the two doors must speak platform-core's one refusal wording"
    );
    assert!(
        single.contains(key) && !single.contains("spoofed-password"),
        "the shared refusal names the key and never the value: {single}"
    );
}

#[test]
fn set_setting_and_batch_write_audit_log_entries() {
    let conn = fresh_conn();
    run_set_setting_for_user(&conn, "store.name", "Audit Store", "t-1", Some("user-123")).unwrap();

    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "setting.change");
    assert_eq!(entries[0].target_type.as_deref(), Some("setting"));
    assert_eq!(entries[0].target_id.as_deref(), Some("store.name"));
    assert_eq!(entries[0].user_id, "user-123");
    assert_eq!(entries[0].outcome, "success");

    let tx = conn.unchecked_transaction().unwrap();
    run_set_settings_batch_for_user(
        &tx,
        &HashMap::from([
            ("theme".to_string(), "dark".to_string()),
            ("currency.default".to_string(), "USD".to_string()),
        ]),
        "t-1",
        Some("user-456"),
    )
    .unwrap();
    tx.commit().unwrap();

    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 3);
    for entry in &entries {
        assert_eq!(entry.action, "setting.change");
        assert_eq!(entry.target_type.as_deref(), Some("setting"));
        assert_eq!(entry.outcome, "success");
    }
}

/// Control, and the guard against over-correction: refusing a bad row by
/// aborting the WHOLE batch is only safe because it is what the single-write
/// funnel does too. Two ordinary keys must both land.
#[test]
fn batch_write_of_two_ordinary_keys_lands_both() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let written = run_set_settings_batch(
        &tx,
        &HashMap::from([
            ("store_name".to_string(), "My Store".to_string()),
            ("currency".to_string(), "IDR".to_string()),
        ]),
        "term-1",
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, "store_name").unwrap().as_deref(),
        Some("My Store")
    );
    assert_eq!(
        Settings::get(&conn, "currency").unwrap().as_deref(),
        Some("IDR")
    );
    // The same two rows are what the funnel hands back, verbatim: an ordinary
    // key is not rewritten, so the enqueue map has one entry per posted key and
    // the merge seam touched neither of them. Without this the control test
    // would prove only that the write happened, not that the payload the
    // command now replicates is the one the caller posted.
    assert_eq!(
        written,
        HashMap::from([
            ("store_name".to_string(), "My Store".to_string()),
            ("currency".to_string(), "IDR".to_string()),
        ]),
        "for unmerged keys the returned map must equal the request"
    );
}

// ── The REAL call shape: the command owns an outer transaction ─────────
//
// Every test above calls `run_set_settings_batch` with a BARE connection, a
// shape the product never uses. `set_settings_scoped` opens its own
// `unchecked_transaction` and runs the loop INSIDE it
// (crates/kasirmu-bridge/src/settings.rs:900-903). A loop that opens a transaction
// of its own therefore nests, and SQLite rejects the second BEGIN — the same
// class `crates/kasirmu-bridge/src/setup.rs:100-106` documents for
// `Settings::set_batch`. These two tests reproduce the command's shape.

/// The batch door must work inside the transaction the command already owns.
#[test]
fn batch_funnel_runs_inside_the_commands_own_outer_transaction() {
    let conn = fresh_conn();
    let entries = HashMap::from([
        ("store_name".to_string(), "My Store".to_string()),
        ("currency".to_string(), "IDR".to_string()),
    ]);

    let outcome = {
        let tx = conn.unchecked_transaction().unwrap();
        match run_set_settings_batch(&tx, &entries, "term-1") {
            Ok(written) => tx
                .commit()
                .map(|()| written)
                .map_err(|e| format!("commit failed: {e}")),
            Err(e) => {
                drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
                Err(format!("{e:?}"))
            }
        }
    };

    let written = outcome.expect("the batch door must run inside the command's own transaction");
    assert_eq!(written.len(), 2, "one row per posted key");
    assert_eq!(
        Settings::get(&conn, "store_name").unwrap().as_deref(),
        Some("My Store")
    );
    assert_eq!(
        Settings::get(&conn, "currency").unwrap().as_deref(),
        Some("IDR")
    );
    // ADR #22: the tracked funnel owes a delta row per key, not just a value.
    for key in ["store_name", "currency"] {
        assert_eq!(
            Settings::get_version(&conn, key, "term-1").unwrap(),
            Some(1),
            "{key} must have exactly one delta row after the batch"
        );
    }
}

/// All-or-nothing as the command promises the UI: a refused row must leave
/// NOTHING behind, and the failure must be the guard's refusal, not a
/// transaction error.
#[test]
fn batch_refusal_inside_the_commands_own_transaction_writes_nothing() {
    let conn = fresh_conn();
    let outcome = {
        let tx = conn.unchecked_transaction().unwrap();
        let r = run_set_settings_batch(
            &tx,
            &HashMap::from([
                ("store_name".to_string(), "My Store".to_string()),
                ("local_api.secret".to_string(), "attacker".to_string()),
            ]),
            "term-1",
        );
        // The command propagates the error, so the outer tx is dropped
        // uncommitted — that drop IS the rollback the UI relies on.
        drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        r
    };
    let err = outcome.expect_err("a manager-owned key must abort the batch");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("local_api.secret")),
        "the failure must be the guard's refusal, not a transaction error: {err:?}"
    );
    assert!(
        Settings::get(&conn, "store_name").unwrap().is_none(),
        "the innocent sibling must not survive the aborted batch"
    );
}

// ── DRIFT PIN — the license rows must stay named by the constants ─────────

/// A DRIFT PIN, not a behaviour test. `license.rs` writes its rows through the
/// UNGUARDED `Settings::set_batch` door, and it spells several of those keys as
/// RETYPED STRING LITERALS instead of naming the shared constants.
/// `platform/core/src/settings/keys.rs` states the rule as plainly as it can be
/// stated — the guard lists are built FROM the constants declared there, "never
/// from retyped literals", exactly so that "renaming a key value moves the guard
/// with it instead of silently dropping coverage".
///
/// The guard side of that rule was never unasserted, and saying otherwise would
/// be the second wrong claim this test has carried: clause (2) of
/// [`every_credential_family_key_declared_in_keys_rs_is_blocked`] already fails
/// on a deny-list entry that is a retyped literal rather than a declared key,
/// and clause (3) fails on any entry dropped from either list. What had no
/// assertion was the opposite seam — a WRITER drifting away from a constant —
/// and that is the seam this test closes, by reading the writer.
///
/// `LICENSE_RS` is `include_str!` of the real producer, so every spelling below
/// is lifted out of the file it comes from. The first version of this test
/// carried a hand-typed table of five spellings and compared that transcription
/// to the constants: it could only go red by being edited, and stayed green
/// while `license.rs` drifted, which is a decoration wearing a drift pin's
/// name. If a reader is ever tempted to restate a spelling in here, that
/// temptation is the bug — nothing in this function should know what the key is
/// called.
///
/// Same hazard class as `edd605719` (one name, two spellings, free to drift) and
/// the same mechanism as [`KEYS_RS`], aimed at a consumer instead of the
/// registry. Not an open hole tonight either way: these values are server-issued
/// or locally minted and no renderer path reaches the key argument. And nothing
/// here claims anything about the VALUES stored under these keys, nor about
/// whether a value was encrypted — the license readers carry their own
/// legacy-plaintext tolerance, pinned in the platform-core settings suite.
#[test]
fn license_writer_literals_are_swept_from_license_rs_not_from_a_transcription() {
    assert_producer_names_only_declared_keys(LICENSE_RS, "license.rs", "LICENSE_");
    // And the sweep really is reading a file that spells these things, so a moved
    // include_str path can never pass by finding nothing.
    let swept: Vec<String> = string_literals(LICENSE_RS)
        .into_iter()
        .filter(|lit| looks_like_a_settings_key(lit))
        .collect();
    // Three, not five: M3c routed the four license-lane api_key reads through
    // one helper that names `keys::LICENSE_API_KEY` instead of retyping the
    // spelling, which is the direction this pin's rule asks for. The remaining
    // literals (tenant_id, payload, signature) still prove the include_str path
    // is live, and the reverse assertion above still requires every declared
    // LICENSE_* constant to be named by the producer.
    assert!(
        swept.len() >= 3,
        "expected the license writer to name at least three key literals, swept {swept:?}"
    );
}

// ── Cross-lane agreement on the credential refusal (desktop lane / tablet lane) ──

/// The three sources that carry a credential refusal, read as text. The shells
/// error types live in different crates and a shell may never be imported by the
/// bridge (shells depend on the bridge, not the reverse), so the EXECUTABLE half of
/// the cross-shell question stops at the desktop lane and that limit is stated in
/// leg D rather than pretended away. What is reachable from here is the seam that
/// actually broke tonight: a lane paraphrasing platform-core, or wrapping its
/// refusal in another variant.
const RAW_RS: &str = include_str!("../../../platform/core/src/settings/raw.rs");
/// The bridge's settings lane, as EVERY file that can spell a refusal door.
///
/// The 2026-09-27 `settings.rs` split moved the two `cleartext_credential_refusal`
/// doors into `settings/core.rs`, leaving `settings.rs` with none — so a scan of
/// `settings.rs` alone finds zero doors and its own count assertion fails. The
/// invariant is "the bridge asks the shared producer at both of its doors", a
/// property of the `settings` MODULE rather than of one file, so both files are
/// concatenated here. Adding a door in a third file means adding it here too.
const BRIDGE_SETTINGS_RS: &str = concat!(
    include_str!("settings.rs"),
    "\n",
    include_str!("settings/core.rs"),
);
const TABLET_SETTINGS_RS: &str =
    include_str!("../../../apps/mobile-tauri/src/commands/settings.rs");

/// The source with comments removed, line for line, so a name mentioned in prose
/// cannot be counted as a call.
fn code_lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in source.lines() {
        let chars: Vec<char> = line.chars().collect();
        let mut code = String::default();
        let mut i = 0usize;
        let mut in_str = false;
        while i < chars.len() {
            let c = chars[i];
            if in_block {
                if c == '*' && chars.get(i + 1) == Some(&'/') {
                    in_block = false;
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            if in_str {
                code.push(c);
                if c == '\\' {
                    if let Some(n) = chars.get(i + 1) {
                        code.push(*n);
                    }
                    i += 2;
                } else {
                    if c == '"' {
                        in_str = false;
                    }
                    i += 1;
                }
                continue;
            }
            if c == '"' {
                in_str = true;
                code.push(c);
                i += 1;
                continue;
            }
            if c == '/' && chars.get(i + 1) == Some(&'/') {
                break;
            }
            if c == '/' && chars.get(i + 1) == Some(&'*') {
                in_block = true;
                i += 2;
                continue;
            }
            code.push(c);
            i += 1;
        }
        out.push(code);
    }
    out
}

/// The longest contiguous run of words two sentences share, case-insensitively.
/// The paraphrase meter: a copy shares the whole sentence, a paraphrase shares a
/// phrase, and an unrelated line about the same subject shares one or two ordinary
/// words. Calibrated at 5 below, measured: platform-core own warn line
/// ("...refused by the tracked settings funnel") shares a 4-word run with the
/// refusal sentence and is a log line, not a refusal a caller sees, while a lane
/// that restates the rule shares five or more.
fn longest_shared_word_run(text: &str, sentence: &str) -> usize {
    let a: Vec<&str> = sentence.split_whitespace().collect();
    let b: Vec<&str> = text.split_whitespace().collect();
    let mut best = 0usize;
    for i in 0..a.len() {
        for j in 0..b.len() {
            let mut k = 0usize;
            while i + k < a.len() && j + k < b.len() && a[i + k].eq_ignore_ascii_case(b[j + k]) {
                k += 1;
            }
            if k > best {
                best = k;
            }
        }
    }
    best
}

/// The seam the two existing door tests cannot reach: they compare the bridge
/// single-write door with the bridge batch door, and the tablet lane is a different
/// crate. A lane that refuses the same act with a different variant, or that writes
/// its own sentence for it, is what `fb63dc535` fixed and what nothing asserted.
///
/// Nothing here types the wording or the key: the sentence is read out of
/// `TrackedSettings::cleartext_credential_refusal` at run time, the keys walked are
/// `SECRET_KEY_DENY_LIST` itself, and the lanes are read out of their own files.
#[test]
fn both_shell_lanes_take_the_credential_refusal_from_its_one_producer() {
    // (A) One producer answers for the whole family, in one sentence shape.
    let refused: Vec<&str> = SECRET_KEY_DENY_LIST
        .iter()
        .copied()
        .filter(|key| TrackedSettings::cleartext_credential_refusal(key).is_some())
        .collect();
    let refused_n = refused.len();
    let list_n = SECRET_KEY_DENY_LIST.len();
    assert!(
        refused_n >= 10,
        "only {refused_n} of the {list_n} deny-listed keys are refused by the shared producer: \
         a dropped entry or a broken predicate, not a passing test"
    );
    let probe = refused[0];
    let canonical =
        TrackedSettings::cleartext_credential_refusal(probe).expect("leg A refused this key");
    let canonical_words: Vec<&str> = canonical.split_whitespace().collect();
    // Everything the sentence says after the key. Derived, never retyped, so a fix
    // to platform-core wording moves this with it instead of failing here first.
    let tail = canonical_words[1..].join(" ");
    let tail_len = canonical_words[1..].len();
    for key in &refused {
        let message = TrackedSettings::cleartext_credential_refusal(key).unwrap();
        assert!(
            message.starts_with(key),
            "{key} is refused by a sentence that does not name it: {message:?}"
        );
        assert_eq!(
            longest_shared_word_run(&message, &tail),
            tail_len,
            "{key} is refused in different words from {probe}: {message:?} vs {canonical:?}"
        );
    }

    // (B) Exactly one of the three sources carries the sentence.
    let mut carriers: Vec<String> = Vec::new();
    for (label, source) in [
        ("platform/core/src/settings/raw.rs", RAW_RS),
        (
            "crates/kasirmu-bridge/src/settings.rs + settings/core.rs",
            BRIDGE_SETTINGS_RS,
        ),
        (
            "apps/mobile-tauri/src/commands/settings.rs",
            TABLET_SETTINGS_RS,
        ),
    ] {
        let literals = string_literals(source);
        let read_n = literals.len();
        // The tablet shell file is pure bridge shims since the 2026-12-26
        // delegation of its last native doors, so it carries only four
        // string literals; its identity is proved by the delegation
        // marker instead of a literal count it can no longer meet.
        let floor = if label.starts_with("apps/mobile-tauri") {
            assert!(
                source.contains("kasirmu_bridge::settings::"),
                "the sweep read {label} but it delegates nowhere: the include_str path moved"
            );
            1
        } else {
            5
        };
        assert!(
            read_n >= floor,
            "the sweep read only {read_n} string literal(s) out of {label}: the include_str \
             path moved, so this leg finds nothing rather than finding agreement"
        );
        let borrowed: Vec<String> = literals
            .iter()
            .filter(|lit| longest_shared_word_run(lit, &tail) >= 5)
            .cloned()
            .collect();
        assert!(
            borrowed.len() <= 1,
            "{label} carries the refusal wording in {} separate literals, so the sentence \
             is being restated inside one lane: {borrowed:?}",
            borrowed.len()
        );
        if !borrowed.is_empty() {
            carriers.push(label.to_string());
        }
    }
    let carrier_n = carriers.len();
    assert_eq!(
        carriers,
        vec!["platform/core/src/settings/raw.rs".to_string()],
        "the credential-refusal sentence has {carrier_n} carrier(s) among the swept lanes: \
         {carriers:?} - it must live in raw.rs alone and be CALLED from the lanes. Swept \
         scope is those three files, not the whole tree."
    );

    // (C) Each lane asks the producer and wraps the answer in its own Invalid.
    // The expected counts are what the two files contain: the bridge asks at both
    // of its doors (now in `settings/core.rs` after the 2026-09-27 split); the
    // tablet asks at ZERO doors since its settings bodies were deleted in
    // favour of this funnel — a tablet-side ask reappearing is a second lane.
    for (label, source, wrap, asks) in [
        (
            "crates/kasirmu-bridge/src/settings.rs + settings/core.rs",
            BRIDGE_SETTINGS_RS,
            "BridgeError::Invalid(refusal)",
            2usize,
        ),
        (
            "apps/mobile-tauri/src/commands/settings.rs",
            TABLET_SETTINGS_RS,
            "AppError::Invalid(refusal)",
            0usize,
        ),
    ] {
        let lines = code_lines(source);
        let asked: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("cleartext_credential_refusal("))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            asked.len(),
            asks,
            "{label} asks the shared producer at code lines {asked:?}, expected {asks} \
             refusal door(s)"
        );
        let wrapped = asked
            .iter()
            .filter(|i| {
                lines
                    .iter()
                    .skip(**i)
                    .take(4)
                    .any(|later| later.contains(wrap))
            })
            .count();
        assert_eq!(
            wrapped, asks,
            "{label} asks the producer {asks} time(s) but wraps the answer in {wrap} only \
             {wrapped} time(s): a lane refusing the same act with a different variant, or \
             building its own wording, is what the tablet door did until fb63dc535"
        );
    }

    // (D) The executable half, desktop only: the lane emits the producer sentence
    // unchanged and leaks no value into it.
    let secret_value = "a-value-that-is-not-a-real-secret";
    let desktop = run_set_setting(&fresh_conn(), probe, secret_value, "term-1").unwrap_err();
    let BridgeError::Invalid(desktop_message) = &desktop else {
        panic!("the desktop lane must refuse {probe} as Invalid, got {desktop:?}");
    };
    assert_eq!(
        desktop_message, &canonical,
        "the desktop lane did not pass platform-core sentence through unchanged"
    );
    assert!(
        !desktop_message.contains(secret_value),
        "the refusal leaked the value it was handed: {desktop_message}"
    );
}

/// Pin [`CreditSaleDto`]'s outbound key set against the only consumer it has.
///
/// Until 2026-09-15 this type serialized snake_case while the retail credit
/// list read camelCase, so six of its seven fields arrived `undefined` — and
/// the failure raised no error anywhere: the row rendered an em-dash, NaN and
/// "Invalid Date", `!c.settledAt` passed every row so a settled tab stayed on
/// the unpaid list, and Settle sent `sale_id: undefined`. It survived because
/// `ui/src/dev-mock/handlers/payment.ts:231-232` answers this command with an
/// empty array, so no UI test could see a field at all. See the doc comment on
/// the struct for the full record.
#[test]
fn credit_sale_dto_emits_the_camel_case_wire_the_retail_list_reads() {
    let dto = CreditSaleDto {
        sale_id: "s-1".into(),
        customer_name: "Bagus".into(),
        total_minor: 25_000,
        currency: "IDR".into(),
        created_at: "2026-09-15T00:00:00Z".into(),
        settled_at: None,
        cashier_name: "Rina".into(),
    };
    let json = serde_json::to_value(&dto).expect("CreditSaleDto must serialize");
    let mut keys: Vec<String> = json
        .as_object()
        .expect("the wire shape is an object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    let mut want = [
        "cashierName",
        "createdAt",
        "currency",
        "customerName",
        "saleId",
        "settledAt",
        "totalMinor",
    ];
    want.sort_unstable();
    assert_eq!(
        keys,
        want.iter().map(|k| k.to_string()).collect::<Vec<String>>(),
        "both shells read this type out of the bridge, so the camelCase wire is pinned here as well as on the tablet"
    );
    // Names are not the whole contract: the values must land under them.
    assert_eq!(json["saleId"], "s-1");
    assert_eq!(json["totalMinor"], 25_000);
    assert_eq!(json["customerName"], "Bagus");
    assert!(
        json["settledAt"].is_null(),
        "an open tab must emit settledAt: null rather than omitting the key"
    );
}

/// What the QUERY actually puts in each field. The projection joins `customers`
/// to populate `customer_name` with `customers.name` (falling back to empty string
/// when unassigned), and `users` to populate `cashier_name` with `users.display_name`.
#[test]
fn the_credit_sale_projection_maps_customer_name_from_customers_table() {
    let conn = fresh_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO customers (id, name) VALUES ('cus-1', 'Bagus');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('u-1', 'rina', 'h', 'Rina', 'role-owner', 1, '2026-01-01', '2026-01-01');
         INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, customer_id, created_at, updated_at)
           VALUES ('s-1', 25000, 'IDR', 1, 'completed', 'u-1', 'cus-1', '2026-01-01', '2026-01-01');
         INSERT INTO payments (id, sale_id, method, gateway_reference, amount_minor, currency, created_at)
           VALUES ('pay-1', 's-1', 'credit', 'GW-REF-9', 25000, 'IDR', '2026-01-01');",
    )
    .expect("seeding a completed credit sale");

    let rows = run_list_credit_sales(&conn).expect("the listing must resolve");
    assert_eq!(rows.len(), 1);
    let sale = &rows[0];

    assert_eq!(
        sale.customer_name, "Bagus",
        "customer_name comes from the joined customers table"
    );
    assert_eq!(
        sale.cashier_name, "Rina",
        "cashier_name comes from the user"
    );

    // Also test a sale without a customer attached (customer_id IS NULL)
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, customer_id, created_at, updated_at)
           VALUES ('s-2', 10000, 'IDR', 1, 'completed', 'u-1', NULL, '2026-01-02', '2026-01-02');
         INSERT INTO payments (id, sale_id, method, gateway_reference, amount_minor, currency, created_at)
           VALUES ('pay-2', 's-2', 'credit', NULL, 10000, 'IDR', '2026-01-02');",
    )
    .expect("seeding a completed credit sale without customer");

    let rows = run_list_credit_sales(&conn).expect("the listing must resolve");
    assert_eq!(rows.len(), 2);
    // Newest first (s-2 was created 2026-01-02, s-1 was 2026-01-01)
    assert_eq!(rows[0].sale_id, "s-2");
    assert_eq!(rows[0].customer_name, "");
    assert_eq!(rows[1].sale_id, "s-1");
    assert_eq!(rows[1].customer_name, "Bagus");
}

// ── R10 gate-KIND: the scoped settings WRITERS are scope-aware ──────────

/// A `settings:edit` holder whose only assignment covers a DIFFERENT branch is
/// denied, and the store DB is never opened.
///
/// **This is the guard for R10's gate-KIND half on `settings`** (owner ruling
/// 2026-09-20, `done-todo-owner-rulings.md:272`). Every scoped setter used to gate
/// with the non-scope-aware `BridgeCtx::require_permission_for_user` over a store
/// `Store` it could only obtain *after* `open_store`, while this module's own
/// readers ran the scope-aware `require_session_permission`. The two forms agree on
/// a role that simply lacks `settings:edit` — which is why the existing
/// `denies_staff_without_settings_edit` tests could not see the difference, and why
/// they stay green if this migration is reverted. This test asks the one question
/// only the scope-aware form answers: the caller HAS the permission, and is refused
/// because their assignment does not cover the store they addressed.
///
/// Mutation-tested rather than assumed: restoring `require_permission_for_user` at
/// `settings.rs` makes this fail with `Ok(())` — the write lands in another branch's
/// store.
#[tokio::test]
async fn scoped_settings_writer_denies_a_settings_edit_holder_out_of_scope() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};
    use kasirmu_core::session::SessionContext;

    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-scoped-editor', 'ScopedEditor', 'Settings editor, one branch', '[\"settings:edit\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-scoped-editor', 'editor', 'hash', 'Editor', 'role-scoped-editor', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    // The assignment names store-a; the session below addresses store-b.
    Store::new(&conn)
        .set_assignment(
            "user-scoped-editor",
            "role-scoped-editor",
            &AssignmentSpec {
                scope_mode: ScopeMode::Scoped,
                branches_all: false,
                branches: vec!["store-a".into()],
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Organization,
                scope_id: None,
            },
        )
        .unwrap();

    // `TestBridge::new()` supplies its own unique store directory, so the
    // session's store is created on first `open_store` — which is exactly what
    // this test must NOT reach.
    let bridge = crate::testing::TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "editor-token".into(),
        SessionContext::new(
            "user-scoped-editor".into(),
            "role-scoped-editor".into(),
            "terminal-1".into(),
            "store-b".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = set_receipt_settings_scoped(
        &bridge.ctx(),
        "editor-token",
        ReceiptSettingsDto {
            show_currency: true,
            decimal_separator: "dot".into(),
            show_tax: true,
            footer: String::default(),
            paper_width: "standard".into(),
            show_table_number: false,
            margin_top: 0,
            margin_bottom: 0,
            margin_left: 0,
            margin_right: 0,
            tax_rounding_mode: None,
        },
    )
    .await;

    // The DENIAL MESSAGE is the discriminator, and it is not decoration. Both gate
    // forms answer `PermissionDenied` here, so a bare variant match cannot tell the
    // scope-aware gate from the unscoped one: the unscoped form runs
    // `require_permission` against the STORE db, and store dbs carry no `users` rows
    // (identity lives only in the global db), so it denies for the wrong reason and a
    // matches!() on the variant passes either way — proved by mutating this setter
    // back to the unscoped form, which left a variant-only assertion GREEN. The
    // scope-aware path is the one that names the scope:
    // `crates/kasirmu-core/src/db/staff.rs:627`.
    match result {
        Err(BridgeError::PermissionDenied(message)) => assert!(
            message.contains("out of scope"),
            "the refusal must name the SCOPE (not a missing user row), got {message:?}"
        ),
        other => panic!("expected a scope denial, got {other:?}"),
    }
}

// ── Hardware-settings precedence (TODO 4e) ─────────────────────
//
// The ticket's three boxes: make the `hardware_profiles` row authoritative; decide
// the no-row case (seed once from the JSON file, then stop reading it); and pin the
// precedence with a test so a fallback added below the DB read cannot silently win.
// These tests drive the real `get_hardware_settings` over a `TestBridge`, with a
// unique temp base dir per case so the profile file is a real file on disk.

/// A unique base directory for one hardware-settings test, with the `ScratchDir`
/// guard that owns it.
///
/// Rooted under `target/test-scratch` -- `std::env::temp_dir()` resolves to the
/// MACHINE-level `C:\WINDOWS\TEMP` on this project's Windows machines, a
/// directory an ordinary user can create in but not delete from, so a stale
/// `kasirmu-bridge-hw-*` entry made the create itself fail with `os error 5`.
/// The per-call UUID of `ScratchDir::new` replaces the pid/nanos/counter triple,
/// and `target/` is writable and gitignored.
///
/// The guard is returned alongside the path rather than dropped here (the
/// `(PathBuf, ScratchDir)` shape `testing::unique_store_dir` established): the
/// test writes the profile file and then drives `get_hardware_settings` over it,
/// so a guard bound in this function would delete the directory mid-test. It
/// also stops the leak the bare `scratch_dir` path caused -- one
/// `kasirmu-bridge-hw-*` directory per case, per run, forever.
fn hw_base_dir() -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-hw");
    (scratch.path().to_path_buf(), scratch)
}

/// A profile with an unmistakable printer device path, so a value read back can be
/// attributed to exactly one source.
fn hw_profile(device_path: &str) -> TerminalProfile {
    TerminalProfile {
        printer_device_path: device_path.to_string(),
        ..TerminalProfile::default()
    }
}

/// Write a profile JSON file directly to the path `get_hardware_settings` reads.
fn write_profile_file(base_dir: &std::path::Path, terminal_id: &str, profile: &TerminalProfile) {
    let path = TerminalProfile::profile_path(base_dir, terminal_id);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, serde_json::to_string(profile).unwrap()).unwrap();
}

/// Seed a `hardware_profiles` row directly, bypassing the reader under test.
async fn seed_hw_row(
    ctx: &crate::ctx::BridgeCtx<'_>,
    terminal_id: &str,
    profile: &TerminalProfile,
) {
    let json = serde_json::to_string(profile).unwrap();
    let conn = ctx.db.lock().await;
    conn.execute(
        "INSERT OR REPLACE INTO hardware_profiles (terminal_id, profile_json, schema_version, updated_at)
         VALUES (?1, ?2, ?3, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
        rusqlite::params![terminal_id, json, profile.schema_version],
    )
    .unwrap();
}

/// TODO 4e box 1: once a row exists, the JSON file is never consulted.
#[tokio::test]
async fn hw_db_row_wins_over_json_file() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-db-wins");
    let ctx = tb.ctx();

    seed_hw_row(&ctx, "t-db-wins", &hw_profile("/db/row/wins")).await;
    write_profile_file(&base, "t-db-wins", &hw_profile("/file/should/lose"));

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        got.printer_device_path, "/db/row/wins",
        "the DB row is authoritative; the JSON file must not shadow it",
    );
}

/// TODO 4e box 2: with no row, the JSON file seeds the row once; every later read
/// then takes the row, so a later file edit cannot change the resolved profile.
#[tokio::test]
async fn hw_json_seeds_a_missing_row_once() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-seed-once");
    let ctx = tb.ctx();

    write_profile_file(&base, "t-seed-once", &hw_profile("/from/file/seed"));

    let first = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(first.printer_device_path, "/from/file/seed");

    // The read must have persisted the seeded row.
    let row_path: Option<String> = {
        let conn = ctx.db.lock().await;
        conn.query_row(
            "SELECT profile_json FROM hardware_profiles WHERE terminal_id = ?1",
            rusqlite::params!["t-seed-once"],
            |r| r.get(0),
        )
        .ok()
    };
    assert!(row_path.is_some(), "the JSON seed must create the DB row");

    // Now edit the file behind the DB's back; the row must still win.
    write_profile_file(&base, "t-seed-once", &hw_profile("/file/changed/behind/db"));
    let second = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        second.printer_device_path, "/from/file/seed",
        "after the seed row exists, the file is no longer read",
    );
}

/// TODO 4e box 2, legacy branch: with no row and no file, the old SQLite settings
/// seed the row, and the row then wins over a later file.
#[tokio::test]
async fn hw_legacy_settings_seed_a_missing_row() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-legacy-seed");
    let ctx = tb.ctx();

    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('printer.device_path', '/from/legacy')",
            [],
        )
        .unwrap();
    }

    let first = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(first.printer_device_path, "/from/legacy");

    write_profile_file(&base, "t-legacy-seed", &hw_profile("/file/after-legacy"));
    let second = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        second.printer_device_path, "/from/legacy",
        "the legacy-seeded row is canonical; a later file edit must not win",
    );
}

/// The pre-ADR #22 migration deletes the legacy settings keys, and its own
/// comment scopes that to "after successful migration" — but nothing checked
/// that the migration succeeded.
///
/// The three writes are: the JSON profile file, the canonical
/// `hardware_profiles` row, and then the five legacy `settings` keys. The first
/// two are best-effort (`warn!` and carry on), so the cleanup ran even when BOTH
/// had failed — and with the row and the file absent, those keys were the only
/// copy of the terminal's printer and scanner configuration. One failed
/// migration therefore reset a POS terminal's hardware settings to defaults,
/// permanently, with a `warn!` as the only trace.
///
/// The canonical row is what makes the cleanup safe: once it exists the keys are
/// redundant. The test makes that write impossible with a CHECK the row cannot
/// satisfy, which is the shape a disk-full or locked-database failure takes for
/// the caller — the migration did not land, so the keys must survive.
#[tokio::test]
async fn hw_failed_migration_keeps_the_legacy_keys() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-legacy-keep");
    let ctx = tb.ctx();

    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('printer.device_path', '/only/copy')",
            [],
        )
        .unwrap();
        // Readable-but-empty, and impossible to write: the read path still works,
        // the canonical INSERT cannot.
        conn.execute_batch(
            "DROP TABLE hardware_profiles;
             CREATE TABLE hardware_profiles (
               terminal_id TEXT PRIMARY KEY,
               profile_json TEXT NOT NULL,
               schema_version INTEGER NOT NULL CHECK (schema_version < 0),
               updated_at TEXT NOT NULL);",
        )
        .unwrap();
    }

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        got.printer_device_path, "/only/copy",
        "the caller still reads the legacy value on this pass"
    );

    let conn = ctx.db.lock().await;
    let survived: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'printer.device_path'",
            [],
            |r| r.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(
        survived.as_deref(),
        Some("/only/copy"),
        "a migration that did not reach the canonical row must leave the only copy of the \
         setting in place — deleting it resets the terminal's printer to defaults"
    );
}

/// The other direction of the gate: once the canonical row lands, the legacy keys
/// ARE removed, so `hw_failed_migration_keeps_the_legacy_keys` cannot be satisfied
/// by simply never cleaning up.
#[tokio::test]
async fn hw_successful_migration_removes_the_legacy_keys() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-legacy-gone");
    let ctx = tb.ctx();

    {
        let conn = ctx.db.lock().await;
        for (key, value) in [
            ("printer.connection", "usb"),
            ("printer.device_path", "/from/legacy"),
            ("printer.paper_size", "80mm"),
            ("scanner.device_id", "scan-1"),
            ("scanner.input_mode", "keyboard"),
        ] {
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?1, ?2)",
                rusqlite::params![key, value],
            )
            .unwrap();
        }
    }

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(got.printer_device_path, "/from/legacy");

    let conn = ctx.db.lock().await;
    let remaining: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key IN ('printer.connection', 'printer.device_path', 'printer.paper_size', 'scanner.device_id', 'scanner.input_mode')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        remaining, 0,
        "a landed row makes the legacy keys redundant — they must be removed"
    );
}

/// TODO 4e: a present but unreadable row does NOT fall back to the file — the row
/// stays authoritative, and the caller gets defaults instead of a superseded file.
#[tokio::test]
async fn hw_unreadable_row_does_not_fall_back_to_file() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-bad-row");
    let ctx = tb.ctx();

    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO hardware_profiles (terminal_id, profile_json, schema_version, updated_at)
             VALUES ('t-bad-row', 'not json', 1, strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))",
            [],
        )
        .unwrap();
    }
    write_profile_file(&base, "t-bad-row", &hw_profile("/file/must/not/appear"));

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        got.printer_device_path,
        TerminalProfile::default().printer_device_path,
        "an unreadable row yields defaults, never the JSON file it superseded",
    );
}

/// TODO 4e box 2 (the "no source at all" corner): when neither the DB, the file
/// nor the legacy keys carry anything, the reader still seeds a row — the legacy
/// branch composes the defaults and persists them — so the terminal is pinned to
/// one row from the first read on rather than re-deriving every time. The value
/// it returns is the type's defaults.
#[tokio::test]
async fn hw_no_source_returns_defaults_and_pins_a_row() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-nothing");
    let ctx = tb.ctx();

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        got.printer_device_path,
        TerminalProfile::default().printer_device_path
    );

    let row_exists: bool = {
        let conn = ctx.db.lock().await;
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM hardware_profiles WHERE terminal_id = 't-nothing')",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert!(
        row_exists,
        "the legacy branch seeds a row even from defaults, so the id is pinned \
         to one row from the first read on",
    );
}

// ── BR-S6: set_setting session verification tests ───────────────────

#[tokio::test]
async fn set_setting_refuses_spoofed_identity_without_active_session() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();

    let err = set_setting(&ctx, "store.name", "Attacker Store", "spoofed-user")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::InvalidSession),
        "expected InvalidSession for actor without live session, got {err:?}",
    );
}

#[tokio::test]
async fn set_setting_accepts_user_with_active_session_and_permission() {
    let tb = crate::testing::TestBridge::new();
    let token = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&token).expect("must resolve session");

    set_setting(&ctx, "store.name", "Verified Store", &session.user_id)
        .await
        .expect("must succeed with valid active session and permission");

    let read_back = {
        let conn = ctx.db.lock().await;
        let store = kasirmu_core::db::Store::new(&conn);
        store.get_setting("store.name").unwrap()
    };
    assert_eq!(read_back.as_deref(), Some("Verified Store"));
}

/// `hardware_profiles` read failure must not look like "no row yet".
///
/// Before the fix the DB read ended in `.ok()`, so a missing table / broken
/// query became `None` — the SAME value as "this terminal has no row" — and
/// `get_hardware_settings` fell through to the JSON/legacy seed. That is the
/// wrong direction for an authoritative store: a read fault would re-seed the
/// profile from a file the row was meant to supersede. The absent-row case
/// (covered elsewhere) still falls through; a FAILED read propagates.
#[tokio::test]
async fn hw_profile_read_failure_is_not_a_missing_row() {
    let (base, _scratch) = hw_base_dir();
    let tb = crate::testing::TestBridge::new().with_terminal_id("t-broken-read");
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE hardware_profiles RENAME TO hardware_profiles_away;")
            .unwrap();
    }
    write_profile_file(&base, "t-broken-read", &hw_profile("/file/should/not/seed"));

    let err = get_hardware_settings(&ctx, &base)
        .await
        .expect_err("a failed hardware_profiles read must propagate, not re-seed from JSON");
    let message = format!("{err:?}");
    assert!(
        message.contains("hardware_profiles"),
        "the error should name the unreadable table, got: {message}"
    );
}

/// CREDIT-CEILING-NEGATIVE-01: `sales_checkout.rs:368` enforces the ceiling only
/// `if max_limit_minor > 0`, so a NEGATIVE value is not a tighter limit — it is no
/// limit at all. The settings door wrote whatever the caller sent, so a typo (`-1`,
/// `-100000`) silently disabled the store-credit control while the operator believed
/// a ceiling existed (and the settings screen reads the raw value back, so the typo
/// looks like a saved limit). `0` stays the documented "no ceiling".
#[test]
fn a_credit_ceiling_cannot_be_negative() {
    let conn = crate::testing::temp_conn();
    let args = CreditSettingsDto {
        enabled: true,
        reminder_interval_hours: 24,
        max_limit_minor: -1,
    };
    let err = run_set_credit_settings(&conn, &args)
        .expect_err("a negative ceiling must be refused, not read as no ceiling");
    assert!(
        err.to_string().contains("max_limit_minor"),
        "the refusal must name the field, got: {err}"
    );
    let args = CreditSettingsDto {
        enabled: true,
        reminder_interval_hours: 24,
        max_limit_minor: 0,
    };
    run_set_credit_settings(&conn, &args).expect("zero is the documented no-ceiling value");
}

/// STORE-CURRENCY-UNVALIDATED-01: `run_set_store_settings` wrote `args.currency`
/// verbatim. `Currency`'s own contract is a 3-letter alpha code normalised to
/// uppercase (`foundation/src/money.rs:138-153`), and both the receipt and the
/// sales defaults re-parse this setting; a value like `""`, `"rp"` or `"US$"`
/// stores a code no reader can round-trip, and the settings screen then shows the
/// broken value as if it were the store's currency. The door now refuses it.
#[test]
fn a_store_currency_must_be_a_three_letter_code() {
    let conn = crate::testing::temp_conn();
    let mut args = StoreSettingsDto {
        name: "Warung".into(),
        address: "Jl. Satu 1".into(),
        tax_id: "".into(),
        currency: "rp".into(),
        branch: "".into(),
        logo: "".into(),
        thousands_separator: None,
    };
    let err =
        run_set_store_settings(&conn, &args).expect_err("a two-letter currency must be refused");
    assert!(
        err.to_string().contains("currency"),
        "the refusal must name the currency, got: {err}"
    );

    args.currency = "idr".into();
    run_set_store_settings(&conn, &args).expect("a three-letter code is accepted");
    let stored = kasirmu_core::Settings::get_default_currency(&conn).unwrap();
    assert_eq!(
        stored.as_deref(),
        Some("IDR"),
        "the stored code must be normalised to uppercase"
    );
}

/// CREDIT-SETTLE-BYPASSES-RECEIVABLES-01: this door stamps the sale's credit tender,
/// which is what the checkout ceiling reads (`sales_checkout.rs:395-408`) — but the
/// customer's DEBT lives in `receivables`, and the AR ageing report keeps showing it.
/// One click therefore freed the ceiling while the book still owed, letting the same
/// limit be lent twice. A sale tracked by the receivables book must be collected there.
#[tokio::test]
async fn settle_credit_refuses_a_sale_tracked_by_an_open_receivable() {
    let (bridge, sale_id) = credit_settlement_fixture("s-recv", "credit");
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO customers (id, name, created_at, updated_at)
               VALUES ('cust-r', 'Kasbon Customer', '2026-01-01', '2026-01-01');
             INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                      amount_minor, paid_minor, currency, status)
               VALUES ('recv-1', 'default', 'cust-r', 's-recv', 'pos', 'KASBON-1',
                       25000, 0, 'IDR', 'open');",
        )
        .expect("seeding the receivable");
    }

    let err = settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("receivable"),
        "the refusal must name the receivables book, got: {err}"
    );

    let settled: Option<String> = bridge
        .db_manager()
        .open_store("default")
        .unwrap()
        .lock()
        .unwrap()
        .query_row(
            "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        settled.is_none(),
        "a refused settlement must not have stamped the tender row"
    );
}

/// AR-SETTLE-AFTER-WRITEOFF-01: `settle_credit_in_tx` refuses a sale tracked by an
/// OPEN receivable (CREDIT-SETTLE-BYPASSES-RECEIVABLES-01) but not one the book has
/// already WRITTEN OFF. Forgiving the debt drops it from the AR ageing
/// (`db/receivables.rs:361` counts open/partial only) while the credit tender is
/// still unsettled — so settling it afterwards frees ceiling headroom that the
/// uncollected credit sale legitimately consumed. A forgiven debt must not restore
/// the limit.
#[tokio::test]
async fn settle_credit_refuses_a_sale_whose_receivable_was_written_off() {
    let (bridge, sale_id) = credit_settlement_fixture("s-woff", "credit");
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO customers (id, name, created_at, updated_at)
               VALUES ('cust-w', 'Write-off Customer', '2026-01-01', '2026-01-01');
             INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                      amount_minor, paid_minor, currency, status)
               VALUES ('recv-w', 'default', 'cust-w', 's-woff', 'pos', 'KASBON-W',
                       25000, 0, 'IDR', 'written_off');",
        )
        .expect("seeding the written-off receivable");
    }

    let err = settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("written off"),
        "the refusal must say the debt was written off, got: {err}"
    );

    let settled: Option<String> = bridge
        .db_manager()
        .open_store("default")
        .unwrap()
        .lock()
        .unwrap()
        .query_row(
            "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        settled.is_none(),
        "a refused settlement must not have stamped the tender row"
    );
}

// ── Typed-value gate at the generic local doors ─────────────────────
//
// The receiving door refuses/canonicalises garbage typed values from
// peers; the generic local batch (and its single-write twin) must not
// write locally what every peer would refuse.

/// One garbage typed row aborts the whole batch before any write —
/// commit anyway to prove the refusal was pre-flight, not rollback.
#[test]
fn batch_write_refuses_garbage_typed_value_and_writes_nothing() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    let err = run_set_settings_batch(
        &tx,
        &HashMap::from([
            ("store.name".to_string(), "My Store".to_string()),
            ("credit.max_limit".to_string(), "-1".to_string()),
        ]),
        "term-1",
    )
    .unwrap_err();
    tx.commit().unwrap();
    assert!(
        err.to_string().contains("credit.max_limit"),
        "refusal names the typed key: {err:?}"
    );
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap(),
        None,
        "one garbage row aborts the batch, sibling included"
    );
    assert_eq!(Settings::get(&conn, "credit.max_limit").unwrap(), None);
}

/// A spelling variant lands canonicalised and the returned written map
/// — what replication is offered — carries the canonical value, not
/// the posted bytes. Unknown keys and a large logo pass verbatim.
#[test]
fn batch_write_canonicalises_typed_values_and_admits_open_namespace() {
    let conn = fresh_conn();
    let logo = "B".repeat(100_000);
    let tx = conn.unchecked_transaction().unwrap();
    let written = run_set_settings_batch(
        &tx,
        &HashMap::from([
            ("currency.default".to_string(), " idr ".to_string()),
            ("tax.rounding_mode".to_string(), "truncate".to_string()),
            ("future.feature_flag".to_string(), "on".to_string()),
            ("store.logo".to_string(), logo.clone()),
        ]),
        "term-1",
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(
        Settings::get(&conn, "currency.default").unwrap().as_deref(),
        Some("IDR")
    );
    assert_eq!(
        written.get("currency.default").map(String::as_str),
        Some("IDR"),
        "the enqueue map carries the value as written (canonical)"
    );
    assert_eq!(
        Settings::get(&conn, "future.feature_flag")
            .unwrap()
            .as_deref(),
        Some("on"),
        "unknown keys stay admitted locally"
    );
    assert_eq!(
        Settings::get(&conn, "store.logo").unwrap().as_deref(),
        Some(logo.as_str()),
        "a large logo is legitimate free text, no size cap"
    );
}

/// The single-write twin applies the same gate: garbage refuses,
/// a spelling variant returns (and stores) the canonical value, a
/// padded key and an empty terminal refuse.
#[test]
fn single_write_refuses_garbage_and_returns_canonical_typed_value() {
    let conn = fresh_conn();
    run_set_setting(&conn, "currency.default", "rp", "term-1")
        .expect_err("garbage currency must refuse at the single door too");
    assert_eq!(Settings::get(&conn, "currency.default").unwrap(), None);
    let effective = run_set_setting(&conn, "currency.default", " eur ", "term-1").unwrap();
    assert_eq!(effective, "EUR", "returns the value as written");
    assert_eq!(
        Settings::get(&conn, "currency.default").unwrap().as_deref(),
        Some("EUR")
    );
    run_set_setting(&conn, " store.name", "Planted", "term-1")
        .expect_err("a padded key must refuse");
    run_set_setting(&conn, "store.name", "Planted", "")
        .expect_err("an empty terminal_id must refuse");
    assert_eq!(Settings::get(&conn, "store.name").unwrap(), None);
}

// ── Slice 16: the async settings doors themselves ───────────────────
//
// The suites above pin the `run_*` funnels and the DTOs, but almost none
// of the async command bodies in `settings.rs` were ever driven: every
// scoped reader, `gateway_status`, `get_deployment_info`, the scoped
// receipt/store/credit/hardware writers, both preference doors and both
// generic scoped writers had no caller in this file. That left the gate
// on each door (which permission, checked at all), the store resolution
// and the refusal-leaves-nothing-written property unproven at the door
// a shell actually calls. These tests drive the doors over `TestBridge`:
// `token_granting` seeds a role carrying exactly one permission, so a
// read-only token is refused by an edit door and an edit-only token by
// a read door — neither grant implies the other.

fn s16_receipt_dto(footer: &str) -> ReceiptSettingsDto {
    ReceiptSettingsDto {
        show_currency: true,
        decimal_separator: "comma".into(),
        show_tax: false,
        footer: footer.into(),
        paper_width: "narrow".into(),
        show_table_number: true,
        margin_top: 4,
        margin_bottom: 3,
        margin_left: 2,
        margin_right: 1,
        tax_rounding_mode: Some("truncate".into()),
    }
}

fn s16_store_dto(name: &str, currency: &str) -> StoreSettingsDto {
    StoreSettingsDto {
        name: name.into(),
        address: "Jl. Dua 2".into(),
        tax_id: "TAX-16".into(),
        currency: currency.into(),
        branch: "S16".into(),
        logo: String::default(),
        thousands_separator: None,
    }
}

fn s16_hw_dto(device_path: &str) -> HardwareSettingsDto {
    HardwareSettingsDto {
        printer_connection: "usb".into(),
        printer_device_path: device_path.into(),
        printer_paper_size: "80mm".into(),
        scanner_device_id: "scan-s16".into(),
        scanner_input_mode: "keyboard".into(),
        scale_connection: "none".into(),
        scale_device_path: String::default(),
        scale_baud_rate: 9600,
        scale_zero_on_boot: false,
        kitchen_printer_connection: "disabled".into(),
        kitchen_printer_device_path: String::default(),
        schema_version: 1,
        sound_volume: 55,
        dark_mode: true,
        scale_auto_zero: true,
    }
}

/// Every scoped door refuses an unknown token as `InvalidSession`
/// before any gate or store work — readers, writers, preferences
/// (session-only by design) and deployment info alike.
#[tokio::test]
async fn s16_every_scoped_door_refuses_an_unknown_token() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let bad = "no-such-token";

    macro_rules! refused {
        ($door:expr) => {
            assert!(
                matches!($door.await, Err(BridgeError::InvalidSession)),
                "an unknown token must be InvalidSession at every scoped door"
            );
        };
    }
    refused!(get_receipt_settings_scoped(&ctx, bad));
    refused!(get_store_settings_scoped(&ctx, bad));
    refused!(get_credit_settings_scoped(&ctx, bad));
    refused!(list_credit_sales_scoped(&ctx, bad));
    refused!(get_hardware_settings_scoped(&ctx, bad, &base));
    refused!(get_user_preferences_scoped(&ctx, bad));
    refused!(get_setting_scoped(&ctx, "store.name", bad));
    refused!(get_deployment_info(&ctx, bad));
    refused!(set_receipt_settings_scoped(&ctx, bad, s16_receipt_dto("x")));
    refused!(set_store_settings_scoped(
        &ctx,
        bad,
        s16_store_dto("x", "IDR")
    ));
    refused!(set_credit_settings_scoped(
        &ctx,
        bad,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 1,
        }
    ));
    refused!(settle_credit_scoped(&ctx, bad, "s-1"));
    refused!(set_hardware_settings_scoped(
        &ctx,
        bad,
        s16_hw_dto("/dev/x"),
        &base
    ));
    refused!(set_user_preferences_scoped(
        &ctx,
        bad,
        vec![UserPrefEntry {
            key: "theme".into(),
            value: "dark".into(),
        }]
    ));
    refused!(set_setting_scoped(&ctx, bad, "store.name", "x"));
    refused!(set_settings_scoped(
        &ctx,
        bad,
        HashMap::from([("store.name".to_string(), "x".to_string())])
    ));
}

/// The gate on each door is the permission its doc comment names, and
/// the grants do not imply each other: a settings:read holder cannot
/// write, a settings:edit holder cannot read, and the credit list
/// keeps sales:view rather than settings:read.
#[tokio::test]
async fn s16_scoped_doors_refuse_the_wrong_permission() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    macro_rules! denied {
        ($door:expr) => {
            assert!(
                matches!($door.await, Err(BridgeError::PermissionDenied(_))),
                "the wrong permission must be PermissionDenied"
            );
        };
    }
    // Read does not write.
    denied!(set_receipt_settings_scoped(
        &ctx,
        &read,
        s16_receipt_dto("x")
    ));
    denied!(set_store_settings_scoped(
        &ctx,
        &read,
        s16_store_dto("x", "IDR")
    ));
    denied!(set_credit_settings_scoped(
        &ctx,
        &read,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 1,
        }
    ));
    denied!(settle_credit_scoped(&ctx, &read, "s-1"));
    denied!(set_hardware_settings_scoped(
        &ctx,
        &read,
        s16_hw_dto("/dev/x"),
        &base
    ));
    denied!(set_setting_scoped(&ctx, &read, "store.name", "x"));
    denied!(set_settings_scoped(
        &ctx,
        &read,
        HashMap::from([("store.name".to_string(), "x".to_string())])
    ));
    // Edit does not read.
    denied!(get_receipt_settings_scoped(&ctx, &edit));
    denied!(get_store_settings_scoped(&ctx, &edit));
    denied!(get_credit_settings_scoped(&ctx, &edit));
    denied!(get_hardware_settings_scoped(&ctx, &edit, &base));
    denied!(get_setting_scoped(&ctx, "store.name", &edit));
    denied!(get_deployment_info(&ctx, &edit));
    // The credit list is sales:view, not settings:read (verbatim from
    // the shell) — a settings reader is refused there.
    denied!(list_credit_sales_scoped(&ctx, &read));
}

/// Receipt settings round-trip through the scoped doors, and a refused
/// write (unknown tax rounding mode) leaves the stored row untouched:
/// the validating setter runs inside the transaction, so the earlier
/// fields of the same payload roll back with it.
#[tokio::test]
async fn s16_receipt_settings_scoped_round_trip_and_refusal_writes_nothing() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_receipt_settings_scoped(&ctx, &edit, s16_receipt_dto("S16 footer"))
        .await
        .unwrap();
    let got = get_receipt_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(got.footer, "S16 footer");
    assert_eq!(got.decimal_separator, "comma");
    assert_eq!(got.paper_width, "narrow");
    assert_eq!(got.margin_top, 4);
    assert_eq!(got.tax_rounding_mode.as_deref(), Some("truncate"));

    let mut bad = s16_receipt_dto("must not land");
    bad.tax_rounding_mode = Some("round-half-to-even-ish".into());
    let err = set_receipt_settings_scoped(&ctx, &edit, bad)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("tax") || err.to_string().contains("rounding"),
        "the refusal must name the mode, got: {err}"
    );
    let after = get_receipt_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(
        after.footer, "S16 footer",
        "a refused receipt write must not land its sibling fields"
    );
    assert_eq!(after.tax_rounding_mode.as_deref(), Some("truncate"));
}

/// Store settings round-trip through the scoped doors with the
/// currency normalised, and an invalid currency is refused before the
/// transaction opens, so the stored name survives the refused payload.
#[tokio::test]
async fn s16_store_settings_scoped_round_trip_and_refusal_writes_nothing() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_store_settings_scoped(&ctx, &edit, s16_store_dto("Warung S16", "idr"))
        .await
        .unwrap();
    let got = get_store_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(got.name, "Warung S16");
    assert_eq!(
        got.currency, "IDR",
        "the scoped door stores the normalised code"
    );
    assert_eq!(got.branch, "S16");

    let err = set_store_settings_scoped(&ctx, &edit, s16_store_dto("Must Not Land", "rp"))
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("currency"),
        "the refusal must name the currency, got: {err}"
    );
    let after = get_store_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(after.name, "Warung S16");
    assert_eq!(after.currency, "IDR");
}

/// Credit settings round-trip through the scoped doors, and the
/// negative-ceiling refusal fires at the door, not only in the funnel.
#[tokio::test]
async fn s16_credit_settings_scoped_round_trip_and_negative_ceiling_refused() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_credit_settings_scoped(
        &ctx,
        &edit,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 48,
            max_limit_minor: 750_000,
        },
    )
    .await
    .unwrap();
    let got = get_credit_settings_scoped(&ctx, &read).await.unwrap();
    assert!(got.enabled);
    assert_eq!(got.reminder_interval_hours, 48);
    assert_eq!(got.max_limit_minor, 750_000);

    let err = set_credit_settings_scoped(
        &ctx,
        &edit,
        CreditSettingsDto {
            enabled: false,
            reminder_interval_hours: 1,
            max_limit_minor: -5,
        },
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("max_limit_minor"),
        "the refusal must name the field, got: {err}"
    );
    let after = get_credit_settings_scoped(&ctx, &read).await.unwrap();
    assert!(after.enabled, "a refused credit write must not land");
    assert_eq!(after.max_limit_minor, 750_000);
}

/// The credit list at its scoped door: empty for a fresh store, then
/// exactly the seeded completed credit sale once one exists.
#[tokio::test]
async fn s16_list_credit_sales_scoped_lists_only_credit_sales() {
    let tb = TestBridge::new();
    let sales = tb.token_granting(permissions::SALES_VIEW).await;
    let ctx = tb.ctx();

    assert!(
        list_credit_sales_scoped(&ctx, &sales)
            .await
            .unwrap()
            .is_empty(),
        "a fresh store has no credit sales"
    );

    // The token's session addresses store-pin; seed that store DB.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at, updated_at)
               VALUES ('s16-credit', 40000, 'IDR', 1, 'completed', 'u-x', '2026-01-01', '2026-01-01'),
                      ('s16-cash', 9000, 'IDR', 1, 'completed', 'u-x', '2026-01-02', '2026-01-02');
             INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
               VALUES ('pay-s16-credit', 's16-credit', 'credit', 40000, 'IDR', '2026-01-01'),
                      ('pay-s16-cash', 's16-cash', 'cash', 9000, 'IDR', '2026-01-02');",
        )
        .expect("seeding store-pin sales");
    }

    let rows = list_credit_sales_scoped(&ctx, &sales).await.unwrap();
    assert_eq!(rows.len(), 1, "only the credit tender is listed");
    assert_eq!(rows[0].sale_id, "s16-credit");
    assert_eq!(rows[0].total_minor, 40_000);
    assert!(rows[0].settled_at.is_none());
}

/// Hardware settings round-trip through the scoped doors: the edit
/// door writes the canonical DB row and the JSON fallback, the read
/// door answers from them, and a read-only holder's write is refused
/// before either store changes.
#[tokio::test]
async fn s16_hardware_settings_scoped_round_trip() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s16-hw");
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_hardware_settings_scoped(&ctx, &edit, s16_hw_dto("/dev/s16-printer"), &base)
        .await
        .unwrap();
    let got = get_hardware_settings_scoped(&ctx, &read, &base)
        .await
        .unwrap();
    assert_eq!(got.printer_device_path, "/dev/s16-printer");
    assert_eq!(got.scanner_device_id, "scan-s16");
    assert_eq!(got.sound_volume, 55);
    assert!(got.dark_mode);
    assert!(
        TerminalProfile::profile_path(&base, "t-s16-hw").exists(),
        "the scoped writer also writes the JSON fallback"
    );

    let err = set_hardware_settings_scoped(&ctx, &read, s16_hw_dto("/dev/must-not-land"), &base)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::PermissionDenied(_)));
    let after = get_hardware_settings_scoped(&ctx, &read, &base)
        .await
        .unwrap();
    assert_eq!(
        after.printer_device_path, "/dev/s16-printer",
        "a refused hardware write must not move the profile"
    );
}

/// Preferences are session-scoped only (no permission gate, by
/// design): the same session writes and reads back, an overwrite
/// upserts, an empty batch is a no-op, and another user's session
/// sees none of it.
#[tokio::test]
async fn s16_user_preferences_scoped_round_trip_and_isolation() {
    let tb = TestBridge::new();
    let mine = tb.token_granting(permissions::SETTINGS_READ).await;
    let theirs = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    assert!(
        get_user_preferences_scoped(&ctx, &mine)
            .await
            .unwrap()
            .is_empty()
    );

    set_user_preferences_scoped(
        &ctx,
        &mine,
        vec![
            UserPrefEntry {
                key: "theme".into(),
                value: "dark".into(),
            },
            UserPrefEntry {
                key: "card_size".into(),
                value: "large".into(),
            },
        ],
    )
    .await
    .unwrap();
    let got = get_user_preferences_scoped(&ctx, &mine).await.unwrap();
    assert_eq!(got.get("theme").map(String::as_str), Some("dark"));
    assert_eq!(got.get("card_size").map(String::as_str), Some("large"));

    set_user_preferences_scoped(
        &ctx,
        &mine,
        vec![UserPrefEntry {
            key: "theme".into(),
            value: "light".into(),
        }],
    )
    .await
    .unwrap();
    set_user_preferences_scoped(&ctx, &mine, Vec::new())
        .await
        .unwrap();
    let after = get_user_preferences_scoped(&ctx, &mine).await.unwrap();
    assert_eq!(after.get("theme").map(String::as_str), Some("light"));
    assert_eq!(after.len(), 2, "an empty batch must not clear preferences");

    assert!(
        get_user_preferences_scoped(&ctx, &theirs)
            .await
            .unwrap()
            .is_empty(),
        "preferences belong to the session user, not the store"
    );
}

/// The preferences doors are own-session by design, not gated: identity
/// comes only from the resolved session (neither door accepts a user id),
/// so a session holding NO settings permission still reads/writes its own
/// rows, another user's write to the same key cannot move them, and
/// blank/expired tokens refuse before any store work. Batch bounds are
/// enforced at the door, whole-batch, with nothing written on refusal.
#[tokio::test]
async fn s16_user_preferences_own_session_only_no_permission_no_spoof() {
    let tb = TestBridge::new();
    // SALES_VIEW only: no settings:read/edit grant on this session.
    let mine = tb.token_granting(permissions::SALES_VIEW).await;
    let theirs = tb.token_granting(permissions::SETTINGS_READ).await;
    let ctx = tb.ctx();
    let entry = |key: &str, value: &str| UserPrefEntry {
        key: key.into(),
        value: value.into(),
    };

    set_user_preferences_scoped(&ctx, &mine, vec![entry("theme", "dark")])
        .await
        .unwrap();
    assert_eq!(
        get_user_preferences_scoped(&ctx, &mine)
            .await
            .unwrap()
            .get("theme")
            .map(String::as_str),
        Some("dark"),
        "a permissionless own session must keep its preference flow"
    );

    // Cross-user write isolation: same store, same key, other session.
    set_user_preferences_scoped(&ctx, &theirs, vec![entry("theme", "light")])
        .await
        .unwrap();
    assert_eq!(
        get_user_preferences_scoped(&ctx, &mine)
            .await
            .unwrap()
            .get("theme")
            .map(String::as_str),
        Some("dark"),
        "another user's write must not move my preferences"
    );
    assert_eq!(
        get_user_preferences_scoped(&ctx, &theirs)
            .await
            .unwrap()
            .get("theme")
            .map(String::as_str),
        Some("light")
    );

    for blank in ["", "   "] {
        assert!(matches!(
            get_user_preferences_scoped(&ctx, blank).await,
            Err(BridgeError::InvalidSession)
        ));
        assert!(matches!(
            set_user_preferences_scoped(&ctx, blank, vec![entry("theme", "x")]).await,
            Err(BridgeError::InvalidSession)
        ));
    }

    tb.sessions().write().unwrap().insert(
        "expired-pref-token".into(),
        kasirmu_core::session::SessionContext::new(
            "expired-user".into(),
            "role-pin".into(),
            "terminal-pin".into(),
            "store-pin".into(),
            "instance-pin".into(),
            "pos".into(),
            Some(1),
            0,
        ),
    );
    assert!(matches!(
        get_user_preferences_scoped(&ctx, "expired-pref-token").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_user_preferences_scoped(&ctx, "expired-pref-token", vec![entry("theme", "x")]).await,
        Err(BridgeError::InvalidSession)
    ));

    // Bounds at the door: refused whole, nothing written.
    let oversize: Vec<_> = (0..65).map(|i| entry(&format!("k{i}"), "v")).collect();
    assert!(
        set_user_preferences_scoped(&ctx, &mine, oversize)
            .await
            .is_err()
    );
    assert!(
        set_user_preferences_scoped(
            &ctx,
            &mine,
            vec![entry("must-not-land", "v"), entry("", "v")],
        )
        .await
        .is_err()
    );
    assert!(
        set_user_preferences_scoped(&ctx, &mine, vec![entry(&"k".repeat(129), "v")])
            .await
            .is_err()
    );
    let after = get_user_preferences_scoped(&ctx, &mine).await.unwrap();
    assert_eq!(
        after.len(),
        1,
        "refused batches must write nothing: {after:?}"
    );
    assert_eq!(after.get("theme").map(String::as_str), Some("dark"));
}

/// Own-data is not dead-data: resolve_session revalidation is windowed
/// and skips a token's first resolve, so without a direct live-roster
/// read a trashed-but-active or deactivated holder's pre-existing
/// session could still read preferences and WRITE new ones into the
/// store DB (surfacing on restore). Both doors refuse InvalidSession,
/// nothing persists, and a live holder keeps working.
#[tokio::test]
async fn s16_user_preferences_refuse_trashed_and_deactivated_holders() {
    let tb = TestBridge::new();
    let trashed = tb.token_granting(permissions::SALES_VIEW).await;
    let deactivated = tb.token_granting(permissions::SETTINGS_READ).await;
    let live = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let entry = |value: &str| {
        vec![UserPrefEntry {
            key: "theme".into(),
            value: value.into(),
        }]
    };
    for token in [&trashed, &deactivated, &live] {
        set_user_preferences_scoped(&ctx, token, entry("dark"))
            .await
            .unwrap();
    }
    let user_id = |token: &str| tb.sessions().read().unwrap()[token].user_id.clone();
    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = ?1",
            [user_id(&trashed)],
        )
        .unwrap();
        db.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1",
            [user_id(&deactivated)],
        )
        .unwrap();
    }
    for token in [&trashed, &deactivated] {
        assert!(
            matches!(
                get_user_preferences_scoped(&ctx, token).await,
                Err(BridgeError::InvalidSession)
            ),
            "dead holder must not read own preferences"
        );
        assert!(
            matches!(
                set_user_preferences_scoped(&ctx, token, entry("must-not-land")).await,
                Err(BridgeError::InvalidSession)
            ),
            "dead holder must not write own preferences"
        );
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        assert_eq!(
            UserPreferences::get_all(&db, &user_id(token))
                .unwrap()
                .get("theme")
                .map(String::as_str),
            Some("dark"),
            "refused write must not persist in the store DB"
        );
    }
    set_user_preferences_scoped(&ctx, &live, entry("light"))
        .await
        .unwrap();
    assert_eq!(
        get_user_preferences_scoped(&ctx, &live)
            .await
            .unwrap()
            .get("theme")
            .map(String::as_str),
        Some("light"),
        "live holder keeps the own-preferences flow"
    );
}

/// The generic scoped single-write door: an ordinary key round-trips
/// through the scoped reader, a secret key already in the store is
/// redacted on read, and a managed-key write is refused with nothing
/// stored under it.
#[tokio::test]
async fn s16_set_and_get_setting_scoped_round_trip_redact_and_refuse() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read).await.unwrap(),
        None
    );
    set_setting_scoped(&ctx, &edit, "store.name", "Scoped Warung")
        .await
        .unwrap();
    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Scoped Warung")
    );

    // A credential seeded behind the door's back never comes back out.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('stripe.api_key', 'sk-live-s16')",
            [],
        )
        .unwrap();
    }
    assert_eq!(
        get_setting_scoped(&ctx, "stripe.api_key", &read)
            .await
            .unwrap(),
        None,
        "the scoped reader redacts secret keys exactly like the global one"
    );

    let err = set_setting_scoped(&ctx, &edit, "local_api.secret", "planted")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(_)),
        "a managed key must be refused at the scoped door, got {err:?}"
    );
    let stored: Option<String> = {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let conn = conn.lock().unwrap();
        Settings::get(&conn, "local_api.secret").unwrap()
    };
    assert_eq!(stored, None, "the refused managed write stored nothing");
}

/// The generic scoped batch door: ordinary entries land together, an
/// empty batch is accepted, and one refused entry aborts the whole
/// batch — the sibling key must not land either.
#[tokio::test]
async fn s16_set_settings_scoped_batch_is_atomic() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_settings_scoped(&ctx, &edit, HashMap::new())
        .await
        .unwrap();
    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Batch Warung".to_string()),
            ("store.branch".to_string(), "Batch Branch".to_string()),
        ]),
    )
    .await
    .unwrap();
    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Batch Warung")
    );
    assert_eq!(
        get_setting_scoped(&ctx, "store.branch", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Batch Branch")
    );

    let err = set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Must Not Land".to_string()),
            ("lan_server.psk".to_string(), "planted".to_string()),
        ]),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(_)),
        "a managed key must refuse the batch, got {err:?}"
    );
    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Batch Warung"),
        "one refused entry aborts the whole batch, sibling included"
    );
}

/// Deployment info answers a settings:read holder with the build
/// version — the same payload the pure builder produces.
#[tokio::test]
async fn s16_get_deployment_info_answers_a_reader() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let info = get_deployment_info(&tb.ctx(), &read).await.unwrap();
    assert_eq!(info.app_version, build_deployment_info().app_version);
    assert_ne!(info.app_version, "");
}

/// The gate-free global readers answer from the global DB: receipt,
/// store and credit defaults on a fresh bridge, then the values
/// seeded directly into that DB, and `get_setting` redacting a
/// secret seeded the same way.
#[tokio::test]
async fn s16_global_readers_answer_from_the_global_db() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    let receipt = get_receipt_settings(&ctx).await.unwrap();
    assert_eq!(receipt.decimal_separator, "dot");
    let store = get_store_settings(&ctx).await.unwrap();
    assert_eq!(store.currency, "IDR");
    let credit = get_credit_settings(&ctx).await.unwrap();
    assert!(!credit.enabled, "credit defaults off on a fresh DB");
    assert_eq!(get_setting(&ctx, "store.name").await.unwrap(), None);

    {
        let conn = ctx.db.lock().await;
        Settings::set_store_name(&conn, "Global Warung").unwrap();
        Settings::set_credit_enabled(&conn, true).unwrap();
        Settings::set_credit_max_limit(&conn, 123_000).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('stripe.api_key', 'sk-live-s16')",
            [],
        )
        .unwrap();
    }

    assert_eq!(
        get_store_settings(&ctx).await.unwrap().name,
        "Global Warung"
    );
    let credit = get_credit_settings(&ctx).await.unwrap();
    assert!(credit.enabled);
    assert_eq!(credit.max_limit_minor, 123_000);
    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap().as_deref(),
        Some("Global Warung")
    );
    assert_eq!(
        get_setting(&ctx, "stripe.api_key").await.unwrap(),
        None,
        "the global reader never returns a credential"
    );
}

/// `gateway_status` reports booleans only: unconfigured on a fresh
/// DB, an empty-string credential still unconfigured, and a stored
/// credential flips exactly its own gateway — the secret itself
/// never appears in the answer.
#[tokio::test]
async fn s16_gateway_status_reports_booleans_never_secrets() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();

    let fresh = gateway_status(&ctx).await.unwrap();
    assert_eq!(fresh.len(), 3);
    assert!(
        fresh.iter().all(|g| !g.configured && !g.online),
        "no credentials stored means nothing configured"
    );
    let names: Vec<&str> = fresh.iter().map(|g| g.name.as_str()).collect();
    assert_eq!(names, ["Stripe", "Square", "QRIS (Midtrans)"]);

    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
               ('stripe.api_key', 'sk-live-s16-secret'),
               ('square.api_key', '');",
        )
        .unwrap();
    }
    let after = gateway_status(&ctx).await.unwrap();
    let by_name = |name: &str| after.iter().find(|g| g.name == name).unwrap();
    assert!(by_name("Stripe").configured && by_name("Stripe").online);
    assert!(
        !by_name("Square").configured,
        "an empty-string credential is not configured"
    );
    assert!(!by_name("QRIS (Midtrans)").configured);
    let wire = serde_json::to_string(&after).unwrap();
    assert!(
        !wire.contains("sk-live-s16-secret"),
        "the credential must never leave through gateway_status"
    );
}

/// A broken global settings table is an error at the gate-free
/// readers, not a defaults-shaped success: a read fault must not
/// look like a first run.
#[tokio::test]
async fn s16_global_readers_propagate_a_broken_settings_table() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE settings RENAME TO settings_away;")
            .unwrap();
    }
    assert!(get_receipt_settings(&ctx).await.is_err());
    assert!(get_store_settings(&ctx).await.is_err());
    assert!(get_credit_settings(&ctx).await.is_err());
    assert!(get_setting(&ctx, "store.name").await.is_err());
    assert!(gateway_status(&ctx).await.is_err());
}

/// The deprecated unscoped writer still checks the permission, not
/// just the live session: a read-only user's own id is refused and
/// nothing is written.
#[tokio::test]
async fn s16_set_setting_refuses_a_live_session_without_edit_permission() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&read).unwrap();

    let err = set_setting(&ctx, "store.name", "Reader Warung", &session.user_id)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "a live session without settings:edit must be denied, got {err:?}"
    );
    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap(),
        None,
        "the refused deprecated write stored nothing"
    );
}

// ── s20c: uncovered settings doors/arms ─────────────────────────────
//
// Slice 20c pins the arms the s16 door sweep did not reach: the tablet
// StoreQueue enqueue policy (the harness ctx defaults to GlobalQueue),
// warn-and-continue enqueue failures on all three write doors, the
// hardware-profile failure arms (seed sync, JSON save, legacy cleanup,
// canonical-write refusal), the partial/paid receivable settle arms,
// and the store-open / poisoned-lock / expired-session refusals.

fn s20c_store_queue_ctx<'a>(tb: &'a TestBridge) -> crate::ctx::BridgeCtx<'a> {
    let mut ctx = tb.ctx();
    ctx.settings_enqueue = SettingsEnqueueTarget::StoreQueue;
    ctx
}

/// `(tenant_id, key, value)` for every pending `settings.update` row,
/// sorted by the SQL order so assertions are deterministic.
fn s20c_settings_queue(conn: &Connection) -> Vec<(String, String, String)> {
    let mut stmt = conn
        .prepare(
            "SELECT tenant_id, payload FROM offline_queue \
             WHERE action = 'settings.update' ORDER BY tenant_id, payload",
        )
        .unwrap();
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap();
    rows.map(|row| {
        let (tenant, payload) = row.unwrap();
        let value: serde_json::Value = serde_json::from_str(&payload).unwrap();
        (
            tenant,
            value["key"].as_str().unwrap().to_string(),
            value["value"].as_str().unwrap().to_string(),
        )
    })
    .collect()
}

async fn s20c_global_queue(ctx: &crate::ctx::BridgeCtx<'_>) -> Vec<(String, String, String)> {
    let conn = ctx.db.lock().await;
    s20c_settings_queue(&conn)
}

fn s20c_store_queue(tb: &TestBridge) -> Vec<(String, String, String)> {
    let arc = tb.db_manager().open_store("store-pin").unwrap();
    let conn = arc.lock().unwrap();
    s20c_settings_queue(&conn)
}

/// Tablet policy, single write: the sync item lands on the STORE queue
/// under the staged "default" tenant, and nothing is offered on the
/// global queue the desktop daemon drains.
#[tokio::test]
async fn s20c_store_queue_single_enqueues_on_store_db_default_tenant() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = s20c_store_queue_ctx(&tb);

    set_setting_scoped(&ctx, &edit, "store.name", "Tablet Warung")
        .await
        .unwrap();

    assert_eq!(
        s20c_store_queue(&tb),
        [(
            "default".to_string(),
            "store.name".to_string(),
            "Tablet Warung".to_string()
        )],
        "StoreQueue enqueues on the store db under the default tenant"
    );
    assert!(
        s20c_global_queue(&ctx).await.is_empty(),
        "StoreQueue must not also enqueue on the global queue"
    );
}

/// Tablet policy, batch write: every written entry is enqueued on the
/// store queue under "default"; the global queue stays empty.
#[tokio::test]
async fn s20c_store_queue_batch_enqueues_on_store_db_default_tenant() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = s20c_store_queue_ctx(&tb);

    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Batch Tablet".to_string()),
            ("store.branch".to_string(), "Tablet Branch".to_string()),
        ]),
    )
    .await
    .unwrap();

    assert_eq!(
        s20c_store_queue(&tb),
        [
            (
                "default".to_string(),
                "store.branch".to_string(),
                "Tablet Branch".to_string()
            ),
            (
                "default".to_string(),
                "store.name".to_string(),
                "Batch Tablet".to_string()
            ),
        ]
    );
    assert_eq!(s20c_global_queue(&ctx).await, []);
}

/// Desktop policy content pin: single and batch writes enqueue on the
/// GLOBAL queue with tenant = the session store id, and the store
/// queue (which only the tablet drains) receives nothing.
#[tokio::test]
async fn s20c_global_queue_enqueues_on_global_db_under_store_tenant() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();

    set_setting_scoped(&ctx, &edit, "store.name", "Desktop Warung")
        .await
        .unwrap();
    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([("store.branch".to_string(), "Desktop Branch".to_string())]),
    )
    .await
    .unwrap();

    assert_eq!(
        s20c_global_queue(&ctx).await,
        [
            (
                "store-pin".to_string(),
                "store.branch".to_string(),
                "Desktop Branch".to_string()
            ),
            (
                "store-pin".to_string(),
                "store.name".to_string(),
                "Desktop Warung".to_string()
            ),
        ],
        "GlobalQueue enqueues on the global db under the store tenant"
    );
    assert!(
        s20c_store_queue(&tb).is_empty(),
        "GlobalQueue must not enqueue on the store queue"
    );
}

/// A broken global queue does not fail a committed scoped write: the
/// enqueue is warn-and-continue, and the stored value is the truth.
#[tokio::test]
async fn s20c_scoped_write_survives_a_broken_global_queue() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }

    set_setting_scoped(&ctx, &edit, "store.name", "Queue Down Warung")
        .await
        .expect("a failed enqueue must not fail the committed write");

    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Queue Down Warung")
    );
}

/// Same warn-and-continue contract on the tablet batch door: a broken
/// store queue leaves both committed values readable.
#[tokio::test]
async fn s20c_store_queue_batch_survives_a_broken_store_queue() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }
    let ctx = s20c_store_queue_ctx(&tb);

    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Store Queue Down".to_string()),
            ("store.branch".to_string(), "Still Written".to_string()),
        ]),
    )
    .await
    .expect("a failed store-queue enqueue must not fail the batch");

    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Store Queue Down")
    );
    assert_eq!(
        get_setting_scoped(&ctx, "store.branch", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Still Written")
    );
}

/// The deprecated unscoped writer has the same contract: its enqueue
/// failure is warned about, never returned, and the value lands.
#[tokio::test]
async fn s20c_deprecated_set_setting_survives_a_broken_global_queue() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&edit).unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }

    set_setting(&ctx, "store.name", "Deprecated Warung", &session.user_id)
        .await
        .expect("a failed enqueue must not fail the deprecated write");

    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap().as_deref(),
        Some("Deprecated Warung")
    );
}

/// JSON-seed sync failure: when the canonical row cannot be written,
/// the file profile is still returned, no row is pinned, and the next
/// read retries the seed (a changed file wins) instead of being stuck
/// with the first answer.
#[tokio::test]
async fn s20c_hw_json_seed_sync_failure_returns_file_and_retries() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s20c-seed-fail");
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "DROP TABLE hardware_profiles;
             CREATE TABLE hardware_profiles (
               terminal_id TEXT PRIMARY KEY,
               profile_json TEXT NOT NULL,
               schema_version INTEGER NOT NULL CHECK (schema_version < 0),
               updated_at TEXT NOT NULL);",
        )
        .unwrap();
    }
    write_profile_file(&base, "t-s20c-seed-fail", &hw_profile("/file/seed-v1"));

    let first = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(first.printer_device_path, "/file/seed-v1");

    let rows: i64 = {
        let conn = ctx.db.lock().await;
        conn.query_row("SELECT COUNT(*) FROM hardware_profiles", [], |row| {
            row.get(0)
        })
        .unwrap()
    };
    assert_eq!(rows, 0, "the failed sync must not pin a row");

    write_profile_file(&base, "t-s20c-seed-fail", &hw_profile("/file/seed-v2"));
    let second = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(
        second.printer_device_path, "/file/seed-v2",
        "with no row landed, the next read retries the JSON seed"
    );
}

/// Legacy migration with an unwritable JSON fallback (the `.tmp` path
/// is a directory): the canonical row still lands, the legacy keys are
/// still cleaned up, and the caller gets the legacy profile.
#[tokio::test]
async fn s20c_hw_legacy_migration_survives_json_save_failure() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s20c-legacy-save");
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) \
             VALUES ('printer.device_path', '/from/legacy-s20c')",
            [],
        )
        .unwrap();
    }
    // Block the atomic-save temp path without touching the read path:
    // `<id>.json` is absent (load answers None), `<id>.tmp` cannot be
    // written (it is a directory).
    let tmp_blocker =
        TerminalProfile::profile_path(&base, "t-s20c-legacy-save").with_extension("tmp");
    std::fs::create_dir_all(&tmp_blocker).unwrap();

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(got.printer_device_path, "/from/legacy-s20c");

    let conn = ctx.db.lock().await;
    let row_exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM hardware_profiles \
             WHERE terminal_id = 't-s20c-legacy-save')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        row_exists,
        "the canonical row lands despite the JSON failure"
    );
    let legacy: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'printer.device_path'",
            [],
            |row| row.get(0),
        )
        .optional()
        .unwrap();
    assert_eq!(
        legacy, None,
        "a landed row still retires the legacy keys when only the JSON copy failed"
    );
}

/// Legacy cleanup failure for one key (a trigger aborts its DELETE):
/// the migration still succeeds, that key survives for a later retry,
/// and its sibling keys are still removed.
#[tokio::test]
async fn s20c_hw_legacy_cleanup_failure_keeps_only_the_blocked_key() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s20c-legacy-del");
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
               ('printer.device_path', '/blocked/key'),
               ('scanner.device_id', 'scan-s20c');
             CREATE TRIGGER s20c_block_hw_delete
               BEFORE DELETE ON settings
               WHEN OLD.key = 'printer.device_path'
               BEGIN SELECT RAISE(ABORT, 's20c blocked delete'); END;",
        )
        .unwrap();
    }

    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(got.printer_device_path, "/blocked/key");
    assert_eq!(got.scanner_device_id, "scan-s20c");

    let conn = ctx.db.lock().await;
    let remaining: Vec<String> = {
        let mut stmt = conn
            .prepare(
                "SELECT key FROM settings \
                 WHERE key IN ('printer.device_path', 'scanner.device_id') ORDER BY key",
            )
            .unwrap();
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
        rows.map(|row| row.unwrap()).collect()
    };
    assert_eq!(
        remaining,
        ["printer.device_path"],
        "only the key whose delete failed survives the cleanup"
    );
}

/// Scoped hardware write with an unwritable JSON fallback: the door
/// still succeeds and the canonical DB row answers the next read.
#[tokio::test]
async fn s20c_set_hardware_survives_json_save_failure() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s20c-set-save");
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let tmp_blocker = TerminalProfile::profile_path(&base, "t-s20c-set-save").with_extension("tmp");
    std::fs::create_dir_all(&tmp_blocker).unwrap();

    set_hardware_settings_scoped(&ctx, &edit, s16_hw_dto("/dev/s20c-printer"), &base)
        .await
        .expect("a failed JSON fallback must not fail the canonical write");

    let got = get_hardware_settings_scoped(&ctx, &read, &base)
        .await
        .unwrap();
    assert_eq!(got.printer_device_path, "/dev/s20c-printer");
    assert!(
        !TerminalProfile::profile_path(&base, "t-s20c-set-save").exists(),
        "the JSON copy really did not land"
    );
}

/// Scoped hardware write when the canonical DB write fails: the error
/// propagates as a Db-kind core error and the JSON fallback is NOT
/// written behind it (DB first, file second).
#[tokio::test]
async fn s20c_set_hardware_db_failure_propagates_and_writes_no_json() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new().with_terminal_id("t-s20c-set-db");
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE hardware_profiles RENAME TO hardware_profiles_away;")
            .unwrap();
    }

    let err = set_hardware_settings_scoped(&ctx, &edit, s16_hw_dto("/dev/s20c-db"), &base)
        .await
        .unwrap_err();
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "a canonical-write failure must surface as a Db error, got {err:?}"
    );
    assert!(
        !TerminalProfile::profile_path(&base, "t-s20c-set-db").exists(),
        "the JSON fallback must not be written when the DB write failed"
    );
}

/// A PARTIAL receivable refuses settlement exactly like an open one,
/// and the tender row stays unstamped.
#[tokio::test]
async fn s20c_settle_credit_refuses_a_partial_receivable() {
    let (bridge, sale_id) = credit_settlement_fixture("s-s20c-partial", "credit");
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO customers (id, name, created_at, updated_at)
               VALUES ('cust-p', 'Partial Customer', '2026-01-01', '2026-01-01');
             INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                      amount_minor, paid_minor, currency, status)
               VALUES ('recv-p', 'default', 'cust-p', 's-s20c-partial', 'pos', 'KASBON-P',
                       25000, 10000, 'IDR', 'partial');",
        )
        .expect("seeding the partial receivable");
    }

    let err = settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::Invalid(_)),
        "a partial receivable must refuse as Invalid, got {err:?}"
    );
    assert!(err.to_string().contains("recv-p"));

    let settled: Option<String> = bridge
        .db_manager()
        .open_store("default")
        .unwrap()
        .lock()
        .unwrap()
        .query_row(
            "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
            rusqlite::params![sale_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(settled, None, "the refused settlement stamped nothing");
}

/// A PAID receivable does not block settlement (the guard is not
/// over-broad), every credit tender row is stamped, and a cash tender
/// on the same sale is left untouched.
#[tokio::test]
async fn s20c_settle_credit_after_paid_receivable_stamps_only_credit_rows() {
    let (bridge, sale_id) = credit_settlement_fixture("s-s20c-paid", "credit");
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO customers (id, name, created_at, updated_at)
               VALUES ('cust-paid', 'Paid Customer', '2026-01-01', '2026-01-01');
             INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                      amount_minor, paid_minor, currency, status)
               VALUES ('recv-paid', 'default', 'cust-paid', 's-s20c-paid', 'pos', 'KASBON-PAID',
                       25000, 25000, 'IDR', 'paid');
             INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
               VALUES ('pay-s20c-credit-2', 's-s20c-paid', 'credit', 5000, 'IDR', '2026-01-01'),
                      ('pay-s20c-cash', 's-s20c-paid', 'cash', 1000, 'IDR', '2026-01-01');",
        )
        .expect("seeding the paid receivable and extra tenders");
    }

    settle_credit_scoped(&bridge.ctx(), "tok", &sale_id)
        .await
        .expect("a paid receivable must not block settlement");

    let conn = bridge.db_manager().open_store("default").unwrap();
    let conn = conn.lock().unwrap();
    let stamped = |method: &str| -> (i64, i64) {
        conn.query_row(
            "SELECT COUNT(*), COUNT(settled_at) FROM payments \
             WHERE sale_id = ?1 AND method = ?2",
            rusqlite::params![sale_id, method],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(stamped("credit"), (2, 2), "both credit tenders settle");
    assert_eq!(stamped("cash"), (1, 0), "the cash tender is untouched");
}

/// A poisoned store-db lock is an Internal refusal at every scoped
/// door that takes that lock — never a panic, never a permission
/// answer — while doors that never touch the store db still answer,
/// and no refused write reaches the sync queue.
#[tokio::test]
async fn s20c_poisoned_store_lock_refuses_scoped_doors_as_internal() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let sales = tb.token_granting(permissions::SALES_VIEW).await;
    let ctx = tb.ctx();

    // Poison the store connection mutex: panic while holding it.
    let arc = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = arc.lock().unwrap();
        panic!("s20c deliberate poison");
    });
    assert!(poisoner.join().is_err());

    macro_rules! internal {
        ($door:expr) => {
            assert!(
                matches!($door.await, Err(BridgeError::Internal(_))),
                "a poisoned store lock must be Internal at every scoped door"
            );
        };
    }
    internal!(get_receipt_settings_scoped(&ctx, &read));
    internal!(get_store_settings_scoped(&ctx, &read));
    internal!(get_credit_settings_scoped(&ctx, &read));
    internal!(list_credit_sales_scoped(&ctx, &sales));
    internal!(get_user_preferences_scoped(&ctx, &read));
    internal!(get_setting_scoped(&ctx, "store.name", &read));
    internal!(set_receipt_settings_scoped(
        &ctx,
        &edit,
        s16_receipt_dto("x")
    ));
    internal!(set_store_settings_scoped(
        &ctx,
        &edit,
        s16_store_dto("x", "IDR")
    ));
    internal!(set_credit_settings_scoped(
        &ctx,
        &edit,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 1,
        }
    ));
    internal!(settle_credit_scoped(&ctx, &edit, "s-1"));
    internal!(set_user_preferences_scoped(
        &ctx,
        &edit,
        vec![UserPrefEntry {
            key: "theme".into(),
            value: "dark".into(),
        }]
    ));
    internal!(set_setting_scoped(&ctx, &edit, "store.name", "x"));
    internal!(set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([("store.name".to_string(), "x".to_string())])
    ));

    // Doors that never take the store lock still answer.
    assert!(get_deployment_info(&ctx, &read).await.is_ok());
    assert!(
        get_hardware_settings_scoped(&ctx, &read, &base)
            .await
            .is_ok()
    );
    assert!(
        s20c_global_queue(&ctx).await.is_empty(),
        "no refused write may reach the sync queue"
    );
}

/// When the store db cannot be opened at all (the manager root is a
/// regular file), every store-backed scoped door refuses as Internal
/// naming the open failure, while the global-db hardware doors and
/// deployment info still answer.
#[tokio::test]
async fn s20c_unopenable_store_refuses_scoped_doors_as_internal() {
    let (base, scratch) = hw_base_dir();
    let blocker = scratch.path().join("not-a-directory");
    std::fs::write(&blocker, b"s20c").unwrap();
    let manager = platform_core::StoreDatabaseManager::new(blocker, kasirmu_core::migrations::ALL);
    let tb = TestBridge::new().with_db_manager_scratch(manager, scratch);
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let sales = tb.token_granting(permissions::SALES_VIEW).await;
    let ctx = tb.ctx();

    macro_rules! internal {
        ($door:expr) => {
            assert!(
                matches!($door.await, Err(BridgeError::Internal(_))),
                "an unopenable store must be Internal at every scoped door"
            );
        };
    }
    internal!(get_receipt_settings_scoped(&ctx, &read));
    internal!(get_store_settings_scoped(&ctx, &read));
    internal!(get_credit_settings_scoped(&ctx, &read));
    internal!(list_credit_sales_scoped(&ctx, &sales));
    internal!(get_user_preferences_scoped(&ctx, &read));
    internal!(get_setting_scoped(&ctx, "store.name", &read));
    internal!(set_receipt_settings_scoped(
        &ctx,
        &edit,
        s16_receipt_dto("x")
    ));
    internal!(set_store_settings_scoped(
        &ctx,
        &edit,
        s16_store_dto("x", "IDR")
    ));
    internal!(set_credit_settings_scoped(
        &ctx,
        &edit,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 1,
        }
    ));
    internal!(settle_credit_scoped(&ctx, &edit, "s-1"));
    internal!(set_user_preferences_scoped(
        &ctx,
        &edit,
        vec![UserPrefEntry {
            key: "theme".into(),
            value: "dark".into(),
        }]
    ));
    internal!(set_setting_scoped(&ctx, &edit, "store.name", "x"));
    internal!(set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([("store.name".to_string(), "x".to_string())])
    ));

    // The explicit-open doors name the failure; check one directly.
    let err = get_receipt_settings_scoped(&ctx, &read).await.unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(message) if message.contains("opening store db")),
        "the refusal must name the store open, got {err:?}"
    );

    // Global-db doors are unaffected by the broken store manager.
    assert!(get_deployment_info(&ctx, &read).await.is_ok());
    set_hardware_settings_scoped(&ctx, &edit, s16_hw_dto("/dev/s20c-global"), &base)
        .await
        .expect("hardware settings live in the global db");
    let got = get_hardware_settings_scoped(&ctx, &read, &base)
        .await
        .unwrap();
    assert_eq!(got.printer_device_path, "/dev/s20c-global");
    assert!(
        s20c_global_queue(&ctx).await.is_empty(),
        "no refused write may reach the sync queue"
    );
}

/// The deprecated writer's live-session check is per-user and
/// expiry-aware: another user's live session does not authorise the
/// caller id, and the caller's own expired session does not either.
/// Neither attempt writes anything.
#[tokio::test]
async fn s20c_deprecated_set_setting_refuses_other_user_and_expired_session() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&edit).unwrap();

    // A live session exists — for somebody else.
    let err = set_setting(&ctx, "store.name", "Borrowed Session", "user-not-live")
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::InvalidSession),
        "another user's session must not authorise the caller, got {err:?}"
    );

    // Now expire the caller's own session in place.
    {
        let sessions_arc = tb.sessions();
        let mut sessions = sessions_arc.write().unwrap();
        let entry = sessions.get_mut(&edit).unwrap();
        entry.expires_at = Some(1);
    }
    let err = set_setting(&ctx, "store.name", "Expired Session", &session.user_id)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::InvalidSession),
        "an expired session must not authorise the deprecated write, got {err:?}"
    );

    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap(),
        None,
        "neither refused deprecated write stored anything"
    );
}

// ── Slice 27c: hardware DTO serde defaults ────────────────────────
//
// The six `default_*` fns in settings/dto.rs were the file's entire
// uncovered remainder: every existing test supplies all fifteen keys,
// so an older client (or a stored profile predating a field) omitting
// the optional keys was never exercised. The defaults are the wire
// contract for that omission — a drift here silently reconfigures
// hardware (scale on, kitchen printer on, volume changed) on upgrade.

#[test]
fn s27c_hardware_dto_omitted_optional_keys_take_the_documented_defaults() {
    // Only the five required keys, as a pre-scale/kitchen client sends.
    let dto: HardwareSettingsDto = serde_json::from_str(
        r#"{"printerConnection":"usb","printerDevicePath":"/dev/usb/lp0",
            "printerPaperSize":"80mm","scannerDeviceId":"scanner-1",
            "scannerInputMode":"keyboard"}"#,
    )
    .unwrap();
    assert_eq!(dto.printer_connection, "usb");
    assert_eq!(dto.scale_connection, "none", "no scale unless configured");
    assert_eq!(dto.scale_device_path, "");
    assert_eq!(dto.scale_baud_rate, 9600);
    assert!(!dto.scale_zero_on_boot);
    assert_eq!(dto.sound_volume, 80);
    assert!(!dto.dark_mode);
    assert_eq!(
        dto.kitchen_printer_connection, "disabled",
        "no kitchen printer unless configured"
    );
    assert_eq!(dto.kitchen_printer_device_path, "");
    assert_eq!(dto.schema_version, 1);
    assert!(dto.scale_auto_zero, "auto-zero defaults on");

    // Explicit values are never overwritten by a default.
    let dto: HardwareSettingsDto = serde_json::from_str(
        r#"{"printerConnection":"usb","printerDevicePath":"/dev/usb/lp0",
            "printerPaperSize":"80mm","scannerDeviceId":"scanner-1",
            "scannerInputMode":"keyboard","scaleConnection":"serial",
            "scaleBaudRate":115200,"soundVolume":0,
            "kitchenPrinterConnection":"network","schemaVersion":7,
            "scaleAutoZero":false}"#,
    )
    .unwrap();
    assert_eq!(dto.scale_connection, "serial");
    assert_eq!(dto.scale_baud_rate, 115200);
    assert_eq!(dto.sound_volume, 0, "explicit mute is not the default");
    assert_eq!(dto.kitchen_printer_connection, "network");
    assert_eq!(dto.schema_version, 7);
    assert!(!dto.scale_auto_zero);
}

// ── Slice 28b: settings door arms ─────────────────────────────────
//
// The audit-retention sweep marker is manager-owned without belonging
// to either named family, the two enqueue warn-and-continue combos
// s20c did not break, and the deprecated writer's poisoned session
// map. Every refusal asserts the state that must survive it.

#[test]
fn s28b_audit_sweep_marker_is_dedicated_manager_owned_and_unwritable() {
    // MSL-17: `audit.retention_sweep_active` is claimed by the shared
    // manager-owned rule as an exact key, not by the local_api. /
    // lan_server. prefixes, so it takes the generic label. The label
    // matters beyond wording: whoever can write this row can delete
    // the audit trail, so both write funnels must refuse it, under
    // variant spellings too, and write nothing.
    assert_eq!(
        managed_key_owner("audit.retention_sweep_active"),
        Some("dedicated")
    );
    assert_eq!(
        managed_key_owner("  AUDIT.RETENTION_SWEEP_ACTIVE  "),
        Some("dedicated"),
        "the fold that claims the marker also labels it"
    );
    // The prefix helper the labels are built from: a dotted key keeps
    // its family, a dotless key is its own prefix (never a widened
    // match), and a leading dot is a one-character family.
    assert_eq!(family_prefix("local_api.secret"), "local_api.");
    assert_eq!(family_prefix("nodot"), "nodot");
    assert_eq!(family_prefix(".hidden"), ".");

    let conn = fresh_conn();
    let err = run_set_setting(&conn, "audit.retention_sweep_active", "1", "t-1").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.as_str() == "audit.retention_sweep_active is managed by the dedicated controls \u{2014} use those"),
        "exact message the UI shows: {err:?}"
    );
    assert_eq!(
        Settings::get(&conn, "audit.retention_sweep_active").unwrap(),
        None,
        "the refused single write stored no sweep marker"
    );

    // Batch door: one marker entry aborts the whole batch before any
    // write, so the innocent sibling is not stored either.
    let tx = conn.unchecked_transaction().unwrap();
    let err = run_set_settings_batch(
        &tx,
        &HashMap::from([
            ("store.name".to_string(), "Marker Warung".to_string()),
            ("audit.retention_sweep_active".to_string(), "1".to_string()),
        ]),
        "t-1",
    )
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("dedicated controls")),
        "the batch refusal names the dedicated controls: {err:?}"
    );
    assert_eq!(
        Settings::get(&tx, "store.name").unwrap(),
        None,
        "the aborted batch wrote no sibling row"
    );
    assert_eq!(
        Settings::get(&tx, "audit.retention_sweep_active").unwrap(),
        None
    );
}

/// StoreQueue policy, single write, broken store queue: the s20c
/// sweep broke the global queue for the single door and the store
/// queue for the batch door; this is the remaining combination. The
/// committed value is the truth and the enqueue failure is warned
/// about, never returned.
#[tokio::test]
async fn s28b_store_queue_single_survives_a_broken_store_queue() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }
    let ctx = s20c_store_queue_ctx(&tb);

    set_setting_scoped(&ctx, &edit, "store.name", "Store Queue Down Single")
        .await
        .expect("a failed store-queue enqueue must not fail the committed write");

    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Store Queue Down Single")
    );
}

/// GlobalQueue policy, batch write, broken global queue: the other
/// remaining s20c combination. Both committed values stay readable
/// and nothing is offered on the store queue as a fallback.
#[tokio::test]
async fn s28b_global_queue_batch_survives_a_broken_global_queue() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch("ALTER TABLE offline_queue RENAME TO offline_queue_away;")
            .unwrap();
    }

    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Global Queue Down".to_string()),
            (
                "store.branch".to_string(),
                "Batch Still Written".to_string(),
            ),
        ]),
    )
    .await
    .expect("a failed global-queue enqueue must not fail the committed batch");

    assert_eq!(
        get_setting_scoped(&ctx, "store.name", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Global Queue Down")
    );
    assert_eq!(
        get_setting_scoped(&ctx, "store.branch", &read)
            .await
            .unwrap()
            .as_deref(),
        Some("Batch Still Written")
    );
    assert!(
        s20c_store_queue(&tb).is_empty(),
        "a broken global queue must not reroute items to the store queue"
    );
}

/// The deprecated unscoped writer reads the session map before
/// anything else; a poisoned map is an Internal fault with the
/// shell's exact text, never an InvalidSession credential refusal,
/// and nothing is written.
#[tokio::test]
async fn s28b_deprecated_set_setting_poisoned_session_map_is_internal() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&edit).unwrap();
    let sessions = tb.sessions();
    let poisoner = std::thread::spawn(move || {
        let _guard = sessions.write().unwrap();
        panic!("s28b deliberate poison");
    });
    assert!(poisoner.join().is_err());

    let err = set_setting(&ctx, "store.name", "Poisoned Warung", &session.user_id)
        .await
        .expect_err("a poisoned session map must fault the deprecated writer");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("session store lock poisoned")),
        "got {err:?}"
    );
    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap(),
        None,
        "the faulted deprecated write stored nothing"
    );
}

// ── Slice 30d: settings fault doors ─────────────────────────────────
//
// s16 pinned the gates and round-trips, s20c the poisoned-lock and
// unopenable-store arms, s28b the remaining enqueue combos. What no
// fault had reached: the scoped doors over a BROKEN store table (the
// global readers' broken-table arm is s16's, the store-scoped closing
// lines are not), the settle door's per-stage query faults, a write
// fault landing MID-transaction in the three DTO writers, the two
// gateway arms s16 never flipped, and the unregistered-terminal
// hardware identity. Every fault asserts the state that must survive
// it — a fault swallowed as defaults/empty would present a broken
// store as a fresh one.

/// Broken STORE settings table: every scoped settings reader/writer
/// faults as Core, never defaults, never a silent write — while the
/// gate-free global readers (a different database) still answer, and
/// no refused write reaches the sync queue.
#[tokio::test]
async fn s30d_broken_store_settings_table_faults_scoped_doors_not_defaults() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    // Control: the scoped reader answers before the break.
    assert_eq!(
        get_store_settings_scoped(&ctx, &read)
            .await
            .unwrap()
            .currency,
        "IDR"
    );
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch("ALTER TABLE settings RENAME TO settings_away;")
            .unwrap();
    }

    macro_rules! core_fault {
        ($door:expr) => {
            assert!(
                matches!($door.await, Err(BridgeError::Core { .. })),
                "a broken store settings table must fault as Core at every scoped door"
            );
        };
    }
    core_fault!(get_receipt_settings_scoped(&ctx, &read));
    core_fault!(get_store_settings_scoped(&ctx, &read));
    core_fault!(get_credit_settings_scoped(&ctx, &read));
    core_fault!(get_setting_scoped(&ctx, "store.name", &read));
    core_fault!(set_receipt_settings_scoped(
        &ctx,
        &edit,
        s16_receipt_dto("x")
    ));
    core_fault!(set_store_settings_scoped(
        &ctx,
        &edit,
        s16_store_dto("x", "IDR")
    ));
    core_fault!(set_credit_settings_scoped(
        &ctx,
        &edit,
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 1,
        }
    ));
    core_fault!(set_setting_scoped(&ctx, &edit, "store.name", "x"));
    core_fault!(set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([("store.name".to_string(), "x".to_string())])
    ));

    // The global database is a different database: its readers and the
    // deployment door are unaffected by the store fault.
    assert!(get_store_settings(&ctx).await.is_ok());
    assert!(get_deployment_info(&ctx, &read).await.is_ok());
    assert!(
        s20c_global_queue(&ctx).await.is_empty(),
        "no faulted write may reach the sync queue"
    );
}

/// Broken credit/preference tables in the store: the credit list must
/// fault rather than answer "no credit sales", settling must fault
/// rather than claim a settlement, and preferences must fault rather
/// than answer "no preferences" / silently drop a write.
#[tokio::test]
async fn s30d_broken_credit_and_preference_tables_fault_not_empty() {
    let tb = TestBridge::new();
    let sales = tb.token_granting(permissions::SALES_VIEW).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    // Control: the seeded sale has no credit tender yet and
    // The sale must exist or settle refuses it as unknown before it
    // ever reaches the broken payments table.
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at, updated_at)
             VALUES ('s-1', 25000, 'IDR', 1, 'completed', 'u-x', '2026-01-01', '2026-01-01');",
        )
        .unwrap();
    }
    assert_eq!(
        list_credit_sales_scoped(&ctx, &sales).await.unwrap().len(),
        0,
        "no credit tender yet, so the credit list is empty"
    );
    assert!(
        get_user_preferences_scoped(&ctx, &edit)
            .await
            .unwrap()
            .is_empty()
    );
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch(
            "PRAGMA foreign_keys = OFF;
             ALTER TABLE payments RENAME TO payments_away;
             ALTER TABLE user_preferences RENAME TO user_preferences_away;",
        )
        .unwrap();
    }

    assert!(
        matches!(
            list_credit_sales_scoped(&ctx, &sales).await,
            Err(BridgeError::Core { .. })
        ),
        "a broken payments table must not read as an empty credit list"
    );
    assert!(
        matches!(
            settle_credit_scoped(&ctx, &edit, "s-1").await,
            Err(BridgeError::Core { .. })
        ),
        "a broken payments table must not read as a settled sale"
    );
    assert!(
        matches!(
            get_user_preferences_scoped(&ctx, &edit).await,
            Err(BridgeError::Core { .. })
        ),
        "a broken preferences table must not read as no preferences"
    );
    assert!(
        matches!(
            set_user_preferences_scoped(
                &ctx,
                &edit,
                vec![UserPrefEntry {
                    key: "theme".into(),
                    value: "dark".into(),
                }]
            )
            .await,
            Err(BridgeError::Core { .. })
        ),
        "a broken preferences table must not swallow a write"
    );
}

/// The settle door queries sales, then payments, then receivables
/// twice before it stamps. Breaking each table in turn must fault as
/// Core/Db at that stage and — the money assertion — leave
/// `settled_at` NULL every time; once the tables are whole the same
/// call settles exactly once.
#[tokio::test]
async fn s30d_settle_credit_stage_faults_never_stamp_settled_at() {
    let (bridge, sale_id) = credit_settlement_fixture("s-s30d-settle", "credit");
    let ctx = bridge.ctx();
    let settled_at = |bridge: &TestBridge| -> Option<String> {
        bridge
            .db_manager()
            .open_store("default")
            .unwrap()
            .lock()
            .unwrap()
            .query_row(
                "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
                rusqlite::params![sale_id],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(settled_at(&bridge), None);

    for table in ["sales", "payments", "receivables"] {
        {
            let arc = bridge.db_manager().open_store("default").unwrap();
            let conn = arc.lock().unwrap();
            conn.execute_batch(&format!(
                "PRAGMA foreign_keys = OFF;
                 ALTER TABLE {table} RENAME TO {table}_away;"
            ))
            .unwrap();
        }
        let result = settle_credit_scoped(&ctx, "tok", &sale_id).await;
        {
            let arc = bridge.db_manager().open_store("default").unwrap();
            let conn = arc.lock().unwrap();
            conn.execute_batch(&format!("ALTER TABLE {table}_away RENAME TO {table};"))
                .unwrap();
        }
        assert!(
            matches!(
                &result,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "broken {table} must fault the settle as Core/Db: {result:?}"
        );
        assert_eq!(
            settled_at(&bridge),
            None,
            "broken {table} must not stamp a settlement that never happened"
        );
    }

    // Whole again: the same call settles, proving the faults above
    // were the tables and not the fixture.
    settle_credit_scoped(&ctx, "tok", &sale_id).await.unwrap();
    assert!(settled_at(&bridge).is_some());
}

/// A fault landing on the LAST setter of each DTO writer must roll
/// back the earlier fields of the same payload: the three writers
/// run inside one transaction, so a half-written receipt/store/
/// credit configuration is never observable. The fault is a trigger
/// that aborts exactly the last key each writer touches.
#[test]
fn s30d_dto_writers_roll_back_when_the_last_setter_faults() {
    fn abort_on(conn: &Connection, key: &str) {
        conn.execute_batch(&format!(
            "CREATE TRIGGER s30d_abort_insert BEFORE INSERT ON settings
             WHEN NEW.key = '{key}'
             BEGIN SELECT RAISE(ABORT, 's30d injected fault'); END;
             CREATE TRIGGER s30d_abort_update BEFORE UPDATE ON settings
             WHEN NEW.key = '{key}'
             BEGIN SELECT RAISE(ABORT, 's30d injected fault'); END;"
        ))
        .unwrap();
    }

    // Receipt: margin_right is the last margin; the tax mode after it
    // must not land either.
    let conn = fresh_conn();
    let mut before = s16_receipt_dto("before");
    before.margin_right = 1;
    run_set_receipt_settings(&conn, &before).unwrap();
    abort_on(&conn, "receipt.margin_right");
    let mut after = s16_receipt_dto("must not land");
    after.margin_right = 9;
    after.tax_rounding_mode = Some("half_up".into());
    assert!(
        run_set_receipt_settings(&conn, &after).is_err(),
        "the injected fault must surface"
    );
    let got = run_get_receipt_settings(&conn).unwrap();
    assert_eq!(got.footer, "before", "earlier receipt fields roll back");
    assert_eq!(got.margin_right, 1);
    assert_eq!(
        got.tax_rounding_mode.as_deref(),
        Some("truncate"),
        "the setter after the fault never ran"
    );

    // Store: logo is the last field written.
    let conn = fresh_conn();
    run_set_store_settings(&conn, &s16_store_dto("Before Warung", "IDR")).unwrap();
    abort_on(&conn, "store.logo");
    let mut after = s16_store_dto("Must Not Land", "USD");
    after.logo = "logo-must-not-land".into();
    assert!(run_set_store_settings(&conn, &after).is_err());
    let got = run_get_store_settings(&conn).unwrap();
    assert_eq!(got.name, "Before Warung", "earlier store fields roll back");
    assert_eq!(got.currency, "IDR");
    assert_eq!(got.logo, "");

    // Credit: max_limit is the last field written — and the ceiling
    // is the control a half-write would silently move.
    let conn = fresh_conn();
    run_set_credit_settings(
        &conn,
        &CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: 500_000,
        },
    )
    .unwrap();
    abort_on(&conn, "credit.max_limit");
    assert!(
        run_set_credit_settings(
            &conn,
            &CreditSettingsDto {
                enabled: false,
                reminder_interval_hours: 1,
                max_limit_minor: 1,
            },
        )
        .is_err()
    );
    assert!(
        Settings::is_credit_enabled(&conn).unwrap(),
        "earlier credit fields roll back"
    );
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 24);
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 500_000);
}

/// s16 flipped only Stripe. Square and Midtrans each flip exactly
/// their own entry, and clearing a credential un-configures it again
/// — the booleans track the stored rows, not a latch.
#[tokio::test]
async fn s30d_gateway_status_square_and_midtrans_flip_only_their_own_entry() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let configured = |entries: &[GatewayStatusEntry], name: &str| {
        entries.iter().find(|g| g.name == name).unwrap().configured
    };

    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
               ('square.api_key', 'sq-live-s30d'),
               ('midtrans.server_key', '');",
        )
        .unwrap();
    }
    let after = gateway_status(&ctx).await.unwrap();
    assert!(!configured(&after, "Stripe"));
    assert!(
        configured(&after, "Square"),
        "square credential flips Square"
    );
    assert!(
        !configured(&after, "QRIS (Midtrans)"),
        "an empty midtrans key is not configured"
    );
    let wire = serde_json::to_string(&after).unwrap();
    assert!(!wire.contains("sq-live-s30d"), "the secret never leaves");

    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
               ('square.api_key', ''),
               ('midtrans.server_key', 'mid-live-s30d');",
        )
        .unwrap();
    }
    let after = gateway_status(&ctx).await.unwrap();
    assert!(
        !configured(&after, "Square"),
        "clearing the credential un-configures the gateway"
    );
    assert!(configured(&after, "QRIS (Midtrans)"));
    assert!(!configured(&after, "Stripe"));
}

/// A whitespace-only credential is no credential: it must not light
/// the status-bar pill as configured/online (the LAN-PSK classifier
/// settled blank-is-unset for the same reason). A padded real key
/// still counts — the stored value is never trimmed or returned.
#[tokio::test]
async fn gateway_status_whitespace_credential_is_unconfigured() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT OR REPLACE INTO settings (key, value) VALUES
               ('stripe.api_key', '   '),
               ('square.api_key', char(9) || char(10)),
               ('midtrans.server_key', ' mid-live-pad ');",
        )
        .unwrap();
    }
    let after = gateway_status(&ctx).await.unwrap();
    let by_name = |name: &str| after.iter().find(|g| g.name == name).unwrap();
    assert!(
        !by_name("Stripe").configured && !by_name("Stripe").online,
        "whitespace-only stripe key is unconfigured"
    );
    assert!(
        !by_name("Square").configured && !by_name("Square").online,
        "tab/newline square key is unconfigured"
    );
    assert!(by_name("QRIS (Midtrans)").configured);
    let wire = serde_json::to_string(&after).unwrap();
    assert!(!wire.contains("mid-live-pad"), "the secret never leaves");
}

/// An unregistered terminal has no id to key a profile by: both
/// hardware doors fall back to the literal `unknown` identity, so a
/// write before registration is the profile the next unregistered
/// read answers with — row and JSON file alike — instead of erroring
/// or scattering across identities.
#[tokio::test]
async fn s30d_hardware_doors_use_the_unknown_terminal_identity() {
    let (base, _scratch) = hw_base_dir();
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    assert_eq!(ctx.terminal_id().await, None, "fixture is unregistered");

    set_hardware_settings_scoped(&ctx, &edit, s16_hw_dto("/dev/unknown-term"), &base)
        .await
        .unwrap();
    let got = get_hardware_settings_scoped(&ctx, &read, &base)
        .await
        .unwrap();
    assert_eq!(got.printer_device_path, "/dev/unknown-term");
    assert!(
        TerminalProfile::profile_path(&base, "unknown").exists(),
        "the JSON fallback is keyed by the unknown identity"
    );
    let row: Option<String> = {
        let conn = ctx.db.lock().await;
        conn.query_row(
            "SELECT profile_json FROM hardware_profiles WHERE terminal_id = 'unknown'",
            [],
            |r| r.get(0),
        )
        .ok()
    };
    assert!(row.is_some(), "the canonical row is keyed 'unknown'");

    // The gate-free reader resolves the same identity.
    let got = get_hardware_settings(&ctx, &base).await.unwrap();
    assert_eq!(got.printer_device_path, "/dev/unknown-term");
}

/// A credit sale row whose total cannot be read as minor units must
/// fault the list, not be skipped or zeroed: a reminders list that
/// silently drops a debt is worse than one that errors.
#[test]
fn s30d_list_credit_sales_faults_on_an_unreadable_total() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at, updated_at)
         VALUES ('s30d-credit', 'not-a-number', 'IDR', 1, 'completed', 'u-x', '2026-01-01', '2026-01-01');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-s30d-credit', 's30d-credit', 'credit', 40000, 'IDR', '2026-01-01');",
    )
    .expect("seeding a corrupt-total credit sale");
    let result = run_list_credit_sales(&conn);
    assert!(
        matches!(
            &result,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "an unreadable total must fault as Core/Db: {result:?}"
    );
}

// ── Slice 32c: settings doors the ranking left ──────────────────────
//
// The slice-31 ranking left settings.rs at 704/712 lines: the three
// write doors each carried their own publish-and-warn copy (a bus
// failure arm no test could reach, because the bus swallows handler
// faults and never answers Err), the settle UPDATE's own fault arm,
// and the serialize / currency-bytes mappings a plain profile and a
// parsed currency can never trip. The publish now goes through the
// shared fire-and-forget door, and the two mappings are one named
// body each, pinned below with inputs that do fail.

struct S32cFailingSerialize;

impl serde::Serialize for S32cFailingSerialize {
    fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("s32c serialize fault"))
    }
}

#[test]
fn s32c_serialize_profile_and_currency_bytes_name_their_faults() {
    let err = serialize_profile_json(&S32cFailingSerialize)
        .expect_err("a failing serializer must fault, not yield an empty profile row");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("serializing profile") && msg.contains("s32c serialize fault")),
        "{err:?}"
    );
    // Control: a real profile serializes to the JSON object the
    // canonical row stores.
    let json = serialize_profile_json(&hw_profile("/dev/s32c")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(value["printer_device_path"], "/dev/s32c");

    let err = currency_code_string(&[0xff, b'I', b'D'])
        .expect_err("non-UTF-8 currency bytes must fault, not be stored lossily");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("invalid currency bytes")),
        "{err:?}"
    );
    assert_eq!(currency_code_string(b"IDR").unwrap(), "IDR");
}

/// The settle stages before the stamp are pinned (s30d); the stamp
/// itself faulting — a trigger aborting exactly the settled_at
/// UPDATE — must surface as an error and leave the tender unsettled,
/// never report a settlement the row does not carry.
#[tokio::test]
async fn s32c_settle_credit_update_fault_never_stamps_settled_at() {
    let (bridge, sale_id) = credit_settlement_fixture("s-s32c-settle", "credit");
    let ctx = bridge.ctx();
    let settled_at = |bridge: &TestBridge| -> Option<String> {
        bridge
            .db_manager()
            .open_store("default")
            .unwrap()
            .lock()
            .unwrap()
            .query_row(
                "SELECT settled_at FROM payments WHERE sale_id = ?1 AND method = 'credit'",
                rusqlite::params![sale_id],
                |row| row.get(0),
            )
            .unwrap()
    };
    {
        let arc = bridge.db_manager().open_store("default").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch(
            "CREATE TRIGGER s32c_abort_settle BEFORE UPDATE OF settled_at ON payments
             WHEN NEW.settled_at IS NOT NULL
             BEGIN SELECT RAISE(ABORT, 's32c injected settle fault'); END;",
        )
        .unwrap();
    }

    let result = settle_credit_scoped(&ctx, "tok", &sale_id).await;
    assert!(
        result.is_err(),
        "a faulted settlement stamp must surface, not answer settled: {result:?}"
    );
    assert_eq!(
        settled_at(&bridge),
        None,
        "the faulted stamp left the tender unsettled"
    );

    {
        let arc = bridge.db_manager().open_store("default").unwrap();
        let conn = arc.lock().unwrap();
        conn.execute_batch("DROP TRIGGER s32c_abort_settle;")
            .unwrap();
    }
    settle_credit_scoped(&ctx, "tok", &sale_id).await.unwrap();
    assert!(
        settled_at(&bridge).is_some(),
        "control: the same call settles once the fault is disarmed"
    );
}

struct S32cFailingHandler {
    calls: std::sync::Arc<std::sync::Mutex<usize>>,
}

impl foundation::contracts::EventHandler<kasirmu_core::events::SettingsUpdated>
    for S32cFailingHandler
{
    fn handle(
        &self,
        _event: &kasirmu_core::events::SettingsUpdated,
    ) -> foundation::contracts::ModuleResult {
        *self.calls.lock().unwrap() += 1;
        Err(std::io::Error::other("s32c handler failure").into())
    }
}

struct S32cRecordingHandler {
    calls: std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>,
}

impl foundation::contracts::EventHandler<kasirmu_core::events::SettingsUpdated>
    for S32cRecordingHandler
{
    fn handle(
        &self,
        event: &kasirmu_core::events::SettingsUpdated,
    ) -> foundation::contracts::ModuleResult {
        self.calls.lock().unwrap().push(event.changed_keys.clone());
        Ok(())
    }
}

/// All three settings write doors publish through the shared
/// fire-and-forget door: a handler that errors on every event must
/// neither fail a committed write nor starve the handlers after it,
/// and each door's event names exactly the keys it wrote.
#[tokio::test]
async fn s32c_settings_write_doors_publish_past_a_failing_handler() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&edit).unwrap();
    let failing_calls = std::sync::Arc::new(std::sync::Mutex::new(0usize));
    let recording_calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let kernel = ctx.kernel.lock().await;
        let bus = kernel.event_bus();
        bus.subscribe(
            "settings.updated",
            Box::new(S32cFailingHandler {
                calls: failing_calls.clone(),
            }),
        );
        bus.subscribe(
            "settings.updated",
            Box::new(S32cRecordingHandler {
                calls: recording_calls.clone(),
            }),
        );
    }

    set_setting(&ctx, "store.name", "Publish Warung", &session.user_id)
        .await
        .expect("a failing handler must not fail the deprecated write");
    set_setting_scoped(&ctx, &edit, "store.branch", "Publish Branch")
        .await
        .expect("a failing handler must not fail the scoped write");
    set_settings_scoped(
        &ctx,
        &edit,
        HashMap::from([
            ("store.name".to_string(), "Batch Warung".to_string()),
            ("store.branch".to_string(), "Batch Branch".to_string()),
        ]),
    )
    .await
    .expect("a failing handler must not fail the batch write");

    assert_eq!(
        get_setting(&ctx, "store.name").await.unwrap().as_deref(),
        Some("Publish Warung"),
        "the deprecated write landed"
    );
    {
        let arc = tb.db_manager().open_store("store-pin").unwrap();
        let conn = arc.lock().unwrap();
        let stored = |key: &str| -> Option<String> {
            conn.query_row(
                "SELECT value FROM settings WHERE key = ?1",
                rusqlite::params![key],
                |row| row.get(0),
            )
            .ok()
        };
        assert_eq!(stored("store.name").as_deref(), Some("Batch Warung"));
        assert_eq!(stored("store.branch").as_deref(), Some("Batch Branch"));
    }

    assert_eq!(*failing_calls.lock().unwrap(), 3, "every door published");
    let recorded = recording_calls.lock().unwrap().clone();
    assert_eq!(
        recorded.len(),
        3,
        "handlers after the failing one still ran"
    );
    assert_eq!(recorded[0], ["store.name"]);
    assert_eq!(recorded[1], ["store.branch"]);
    let mut batch_keys = recorded[2].clone();
    batch_keys.sort();
    assert_eq!(batch_keys, ["store.branch", "store.name"]);
}

/// The deprecated writer's funnel refusal: an authorized caller
/// naming a credential key is refused as Invalid and nothing is
/// stored — the live-session and permission checks in front of the
/// funnel do not widen what the funnel admits.
#[tokio::test]
async fn s32c_deprecated_set_setting_refuses_a_credential_key() {
    let tb = TestBridge::new();
    let edit = tb.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = tb.ctx();
    let session = ctx.resolve_session(&edit).unwrap();

    let err = set_setting(
        &ctx,
        "pg_sync.password",
        "spoofed-password",
        &session.user_id,
    )
    .await
    .expect_err("a credential key must refuse at the deprecated door too");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("pg_sync.password") && !msg.contains("spoofed-password")),
        "the refusal names the key, never the value: {err:?}"
    );
    let stored: Option<String> = {
        let conn = ctx.db.lock().await;
        conn.query_row(
            "SELECT value FROM settings WHERE key = 'pg_sync.password'",
            [],
            |row| row.get(0),
        )
        .ok()
    };
    assert_eq!(stored, None, "the refused credential was not stored");
}

// ── Slice 34e: the egress refusal warn ──────────────────────────────

/// A refused settings key is warned about and skipped, and the warn
/// is the only trace the refusal leaves: it must name the key and
/// the `remote_sync` policy — never the value, which for a refused
/// key is exactly the secret that must not replicate. A capturing
/// subscriber is also what makes the tracing macro evaluate its
/// fields at all. The admitted sibling still queues, so the refusal
/// is per-key, not a batch abort.
#[test]
fn s34e_enqueue_refusal_warn_names_key_and_policy_never_the_value() {
    type CapturedEvents = Vec<Vec<(String, String)>>;
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<std::sync::Mutex<CapturedEvents>>);
    impl tracing::Subscriber for Capture {
        fn enabled(&self, _m: &tracing::Metadata<'_>) -> bool {
            true
        }
        fn event(&self, ev: &tracing::Event<'_>) {
            struct V(Vec<(String, String)>);
            impl tracing::field::Visit for V {
                fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                    self.0.push((f.name().to_string(), format!("{val:?}")));
                }
                fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                    self.0.push((f.name().to_string(), val.to_string()));
                }
            }
            let mut v = V(Vec::new());
            ev.record(&mut v);
            self.0.lock().unwrap().push(v.0);
        }
        fn new_span(&self, _s: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }
        fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record<'_>) {}
        fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
        fn enter(&self, _i: &tracing::span::Id) {}
        fn exit(&self, _i: &tracing::span::Id) {}
    }

    let conn = fresh_conn();
    let store = Store::new(&conn);
    let entries = HashMap::from([
        ("store.name".to_string(), "Warung S34e".to_string()),
        (
            "local_api.secret".to_string(),
            "s34e-own-signing-secret".to_string(),
        ),
    ]);

    let capture = Capture::default();
    {
        let _guard = tracing::subscriber::set_default(capture.clone());
        enqueue_settings_updates(&store, &entries, "term-34e", "store-34e").unwrap();
    }

    let events = capture.0.lock().unwrap().clone();
    let refusals: Vec<&Vec<(String, String)>> = events
        .iter()
        .filter(|fields| fields.iter().any(|(k, _)| k == "policy"))
        .collect();
    assert_eq!(
        refusals.len(),
        1,
        "exactly the refused key is warned about: {events:?}"
    );
    let field = |name: &str| {
        refusals[0]
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(field("key"), Some("local_api.secret"));
    assert_eq!(
        field("policy"),
        Some("remote_sync"),
        "the warn names the egress policy that refused the key"
    );
    assert!(
        field("message").is_some_and(|m| m.contains("refused by sync egress policy")),
        "the warn says what happened: {refusals:?}"
    );
    assert!(
        !format!("{events:?}").contains("s34e-own-signing-secret"),
        "the refused value must never reach the log: {events:?}"
    );

    let pending = store.list_pending_offline_for_tenant("store-34e").unwrap();
    assert_eq!(pending.len(), 1, "only the admitted key queues");
    assert!(
        pending[0].payload.contains("store.name"),
        "the admitted sibling still replicates: {}",
        pending[0].payload
    );
}

// ── slice 35e: credit-sale projection fault ──────────────────────────

/// A completed credit sale whose stored total is not an integer (a
/// hand-edited or corrupt row: SQLite affinity keeps the text) faults
/// the whole listing as Core/Db instead of reporting the sale with a
/// defaulted or coerced total — a receivables list that silently
/// invents an amount owed is worse than one that refuses.
#[test]
fn s35e_credit_sale_with_unreadable_total_faults_the_listing() {
    let conn = fresh_conn();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, customer_id, created_at, updated_at)
           VALUES ('s35e-good', 25000, 'IDR', 1, 'completed', NULL, NULL, '2026-01-01', '2026-01-01');
         INSERT INTO payments (id, sale_id, method, gateway_reference, amount_minor, currency, created_at)
           VALUES ('s35e-pay-good', 's35e-good', 'credit', NULL, 25000, 'IDR', '2026-01-01');",
    )
    .expect("seeding a readable completed credit sale");
    let rows = run_list_credit_sales(&conn).expect("the readable listing resolves");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].total_minor, 25000);

    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, customer_id, created_at, updated_at)
           VALUES ('s35e-corrupt', 'not-a-number', 'IDR', 1, 'completed', NULL, NULL, '2026-01-02', '2026-01-02');
         INSERT INTO payments (id, sale_id, method, gateway_reference, amount_minor, currency, created_at)
           VALUES ('s35e-pay-corrupt', 's35e-corrupt', 'credit', NULL, 10000, 'IDR', '2026-01-02');",
    )
    .expect("seeding a corrupt completed credit sale");
    // The corrupt row really is stored as text, or this proves nothing.
    let stored_type: String = conn
        .query_row(
            "SELECT typeof(total_minor) FROM sales WHERE id = 's35e-corrupt'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored_type, "text", "fixture must be genuinely unreadable");

    let err = run_list_credit_sales(&conn)
        .expect_err("an unreadable credit total must fault the listing");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "unreadable row must fault as Core/Db, not a partial list: {err:?}"
    );
}

/// The settings CORE fault doors: a broken settings table faults the
/// receipt/store reads and the smtp merge (single and batch) as Core
/// instead of answering defaults or storing the passwordless blob
/// verbatim, and a broken audit table faults a write whose value
/// already landed rather than reporting a clean save with no audit
/// row. None of these may read as "not configured".
#[test]
fn s35e_settings_core_fault_doors_are_core_not_defaults() {
    let blob = r#"{"host":"smtp.new.com","port":465,"username":null,"password":null,"from":"b@c.com","use_tls":true}"#;

    // Broken settings table: reads and both smtp-merge doors fault.
    let conn = fresh_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE settings;")
        .unwrap();
    assert!(
        matches!(
            run_get_receipt_settings(&conn),
            Err(BridgeError::Core { .. })
        ),
        "receipt settings over a broken table must fault, not default"
    );
    assert!(
        matches!(run_get_store_settings(&conn), Err(BridgeError::Core { .. })),
        "store settings over a broken table must fault, not default"
    );
    assert!(
        matches!(
            run_set_setting(&conn, SMTP_CONFIG_SETTINGS_KEY, blob, "term-35e"),
            Err(BridgeError::Core { .. })
        ),
        "the smtp merge must fault when the stored blob cannot be read"
    );
    {
        let tx = conn.unchecked_transaction().unwrap();
        let entries = HashMap::from([(SMTP_CONFIG_SETTINGS_KEY.to_string(), blob.to_string())]);
        assert!(
            matches!(
                run_set_settings_batch(&tx, &entries, "term-35e"),
                Err(BridgeError::Core { .. })
            ),
            "the batch smtp merge must fault when the stored blob cannot be read"
        );
    }

    // Broken audit table: the single write faults after landing, the
    // batch write faults inside the caller's transaction (which the
    // caller then rolls back, so nothing lands).
    let conn = fresh_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE audit_log;")
        .unwrap();
    assert!(
        matches!(
            run_set_setting(&conn, "store.name", "Faulty", "term-35e"),
            Err(BridgeError::Core { .. })
        ),
        "a write with no audit row must not report a clean save"
    );
    {
        let tx = conn.unchecked_transaction().unwrap();
        let entries = HashMap::from([("store.name".to_string(), "Faulty".to_string())]);
        assert!(
            matches!(
                run_set_settings_batch(&tx, &entries, "term-35e"),
                Err(BridgeError::Core { .. })
            ),
            "a batch write with no audit row must fault in-transaction"
        );
    }
}
