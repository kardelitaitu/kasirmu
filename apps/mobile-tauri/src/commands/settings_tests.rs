use super::*;
use kasirmu_core::SyncPriority;
use kasirmu_core::migrations;
use kasirmu_test_support::tempdir;
use rusqlite::Connection;

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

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
        margin_top: 3,
        margin_bottom: 5,
        margin_left: 1,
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
    assert_eq!(result.margin_top, 3);
    assert_eq!(result.margin_bottom, 5);
    assert_eq!(result.margin_left, 1);
    assert_eq!(result.margin_right, 2);
    assert_eq!(result.tax_rounding_mode, Some("truncate".to_string()));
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
            show_table_number: true,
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
            show_table_number: false,
            margin_top: 5,
            margin_bottom: 2,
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
    assert!(
        !result.show_table_number,
        "v2 overwrites show_table_number to false"
    );
    assert_eq!(result.margin_top, 5);
    assert_eq!(result.margin_bottom, 2);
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

// ── DTO struct tests ──────────────────────────────────────────

#[test]
fn receipt_settings_dto_debug() {
    let dto = ReceiptSettingsDto {
        show_currency: true,
        decimal_separator: "comma".into(),
        show_tax: false,
        footer: "Thank you".into(),
        paper_width: "narrow".into(),
        show_table_number: true,
        margin_top: 5,
        margin_bottom: 3,
        margin_left: 2,
        margin_right: 2,
        tax_rounding_mode: Some("half_up".into()),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("comma"));
    assert!(d.contains("narrow"));
}

#[test]
fn receipt_settings_dto_serialize() {
    let dto = ReceiptSettingsDto {
        show_currency: false,
        decimal_separator: "dot".into(),
        show_tax: true,
        footer: "".into(),
        paper_width: "standard".into(),
        show_table_number: false,
        margin_top: 0,
        margin_bottom: 0,
        margin_left: 0,
        margin_right: 0,
        tax_rounding_mode: Some("half_up".into()),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert!(!json["showCurrency"].as_bool().unwrap());
    assert_eq!(json["decimalSeparator"], "dot");
    assert_eq!(json["paperWidth"], "standard");
}

#[test]
fn receipt_settings_dto_deserialize() {
    let json = r#"{"showCurrency":true,"decimalSeparator":"comma","showTax":false,"footer":"Thanks","paperWidth":"narrow","showTableNumber":false,"marginTop":4,"marginBottom":2,"marginLeft":1,"marginRight":1}"#;
    let dto: ReceiptSettingsDto = serde_json::from_str(json).unwrap();
    assert!(dto.show_currency);
    assert_eq!(dto.decimal_separator, "comma");
    assert_eq!(dto.margin_top, 4);
}

#[test]
fn store_settings_dto_debug() {
    let dto = StoreSettingsDto {
        name: "My Store".into(),
        address: "123 Main".into(),
        tax_id: "TAX-001".into(),
        currency: "USD".into(),
        branch: "Main".into(),
        logo: "abc123".into(),
        thousands_separator: None,
    };
    let d = format!("{dto:?}");
    assert!(d.contains("My Store"));
    assert!(d.contains("USD"));
}

#[test]
fn store_settings_dto_serialize() {
    let dto = StoreSettingsDto {
        name: "Cafe".into(),
        address: "456 Oak".into(),
        tax_id: "".into(),
        currency: "IDR".into(),
        branch: "Mall".into(),
        logo: "".into(),
        thousands_separator: None,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Cafe");
    assert_eq!(json["currency"], "IDR");
    assert_eq!(json["address"], "456 Oak");
}

#[test]
fn store_settings_dto_deserialize() {
    let json =
        r#"{"name":"Shop","address":"1 Rd","taxId":"TX","currency":"EUR","branch":"A","logo":"L"}"#;
    let dto: StoreSettingsDto = serde_json::from_str(json).unwrap();
    assert_eq!(dto.name, "Shop");
    assert_eq!(dto.currency, "EUR");
    assert_eq!(dto.branch, "A");
}

#[test]
fn credit_settings_dto_serialize() {
    let dto = CreditSettingsDto {
        enabled: true,
        reminder_interval_hours: 24,
        max_limit_minor: 500000,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert!(json["enabled"].as_bool().unwrap());
    assert_eq!(json["reminderIntervalHours"], 24);
    assert_eq!(json["maxLimitMinor"], 500000);
}

#[test]
fn hardware_settings_dto_serialize() {
    let dto = HardwareSettingsDto {
        printer_connection: "usb".into(),
        printer_device_path: "/dev/usb/lp0".into(),
        printer_paper_size: "80mm".into(),
        scanner_device_id: "scanner-01".into(),
        scanner_input_mode: "keyboard".into(),
        scale_connection: "none".into(),
        scale_device_path: "".into(),
        scale_baud_rate: 9600,
        scale_zero_on_boot: false,
        sound_volume: 80,
        dark_mode: false,
        kitchen_printer_connection: "disabled".into(),
        kitchen_printer_device_path: "".into(),
        schema_version: 1,
        scale_auto_zero: false,
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["printerConnection"], "usb");
    assert_eq!(json["scannerInputMode"], "keyboard");
}

#[test]
fn user_pref_entry_debug() {
    let entry = UserPrefEntry {
        key: "theme".into(),
        value: "dark".into(),
    };
    let d = format!("{entry:?}");
    assert!(d.contains("theme"));
    assert!(d.contains("dark"));
}

#[test]
fn user_pref_entry_serialize() {
    let entry = UserPrefEntry {
        key: "lang".into(),
        value: "en".into(),
    };
    let json = serde_json::to_value(&entry).unwrap();
    assert_eq!(json["key"], "lang");
    assert_eq!(json["value"], "en");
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
        scale_connection: "serial".into(),
        scale_device_path: "/dev/ttyS1".into(),
        scale_baud_rate: 9600,
        scale_zero_on_boot: true,
        sound_volume: 55,
        dark_mode: true,
        kitchen_printer_connection: "network".into(),
        kitchen_printer_device_path: "192.168.1.50".into(),
        schema_version: 1,
        scale_auto_zero: true,
    };
    let json = serde_json::to_value(&dto).unwrap();
    let back: HardwareSettingsDto = serde_json::from_value(json).unwrap();
    assert_eq!(back.printer_connection, "Network");
    assert_eq!(back.scanner_device_id, "scanner-2");
}

// ── Generic get_setting / set_setting tests (C-3 fix verification) ─

#[test]
fn get_setting_returns_none_for_missing_key() {
    let conn = fresh_conn();
    let result = run_get_setting(&conn, "nonexistent.key").unwrap();
    assert!(result.is_none());
}

/// ADR #22 parity: the tablet's settings write must record a delta
/// (version 1), not just overwrite the row — the delta ledger is the
/// basis for version-LWW when the change syncs.
#[test]
fn run_set_setting_writes_delta_row() {
    let conn = fresh_conn();
    run_set_setting(&conn, "delta.test", "delta-val", "term-delta").unwrap();
    assert_eq!(
        Settings::get(&conn, "delta.test").unwrap(),
        Some("delta-val".into())
    );
    assert_eq!(
        Settings::get_version(&conn, "delta.test", "term-delta").unwrap(),
        Some(1)
    );
}

/// SYNC-10 parity: a tablet settings save must enqueue a
/// `settings.update` item on the global queue so the tablet's sync
/// daemon pushes it to the cloud (and the desktop's pull re-applies it).
#[test]
fn set_setting_enqueues_settings_update_item() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    enqueue_settings_update(&store, "theme", "dark", "term-1").unwrap();

    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "settings.update");
    assert_eq!(pending[0].tenant_id, "default");
    assert_eq!(pending[0].priority, SyncPriority::Low);
    let v: serde_json::Value = serde_json::from_str(&pending[0].payload).unwrap();
    assert_eq!(v["key"], "theme");
    assert_eq!(v["value"], "dark");
    assert_eq!(v["terminal_id"], "term-1");
}

/// INVERTED from `set_setting_persists_and_get_returns_it`, which asserted
/// that `sync.auth_token` round-trips back to the renderer through
/// `get_setting`. That claim was never testable, because the reader it
/// described does not exist: `git grep -n auth_token -- ui/src` returns the
/// writer (`SettingsPage.tsx`) and a copy of that writer inside a UI test,
/// and nothing else — no `getSettingScoped(.., 'sync.auth_token')` call, no
/// Rust reader outside this suite. A test that asserts a round trip needs two
/// ends; this one only ever exercised the write, so it was pinning the
/// storage layer to itself and calling the pair a contract.
///
/// The key is now registered as `keys::AUTH_TOKEN` and sits on the shared
/// credential deny list, so the honest assertion is the refusal — the same
/// shape `get_setting_redacts_secret_keys` already takes. The row is seeded
/// through `Settings::set`, NOT through the funnel: since 0f26a4b29 the tracked
/// funnel refuses a deny-listed credential stored in cleartext as well, so the
/// old premise — that the funnel guards only manager-owned keys and the write
/// therefore still lands — is false, and a funnel seed would fail on the write
/// before the read boundary was ever exercised. The read is still the thing
/// under test, which is why the row has to exist for it to mean anything.
///
/// Named for the two INDEPENDENT facts it pins: the row is in the table (when
/// a raw door put it there) and the read still refuses it. The first half used
/// to read "set_setting persists", which stopped being true at 0f26a4b29 — the
/// funnel refuses the write now — so the persistence claim is scoped to the
/// door that actually performed it.
#[test]
fn denied_key_persists_when_written_raw_but_get_refuses_it() {
    let conn = fresh_conn();
    // Seed door: the untracked `Settings::set`. The funnel refuses this write
    // now, so it cannot be the scaffolding for a read-side test.
    Settings::set(
        &conn,
        kasirmu_core::settings::keys::AUTH_TOKEN,
        "sk_test_abc123",
    )
    .unwrap();
    assert_eq!(
        run_get_setting(&conn, kasirmu_core::settings::keys::AUTH_TOKEN).unwrap(),
        None,
        "sync.auth_token is a cleartext copy of the sync API key and must never reach the renderer"
    );
    // The row is still there — the refusal is at the IPC surface, not in the
    // table. Naming the difference keeps the next reader from "fixing" this
    // by deleting the write and concluding the guard works.
    assert_eq!(
        Settings::get(&conn, kasirmu_core::settings::keys::AUTH_TOKEN).unwrap(),
        Some("sk_test_abc123".into()),
        "the row must exist, or the read refusal above proves nothing"
    );
}

#[test]
fn set_setting_overwrites_previous_value() {
    let conn = fresh_conn();
    run_set_setting(&conn, "my.key", "v1", "term-1").unwrap();
    run_set_setting(&conn, "my.key", "v2", "term-1").unwrap();
    let result = run_get_setting(&conn, "my.key").unwrap();
    assert_eq!(result, Some("v2".into()));
}

#[test]
fn set_setting_empty_string_is_stored_as_empty() {
    let conn = fresh_conn();
    run_set_setting(&conn, "key", "hello", "term-1").unwrap();
    run_set_setting(&conn, "key", "", "term-1").unwrap();
    let result = run_get_setting(&conn, "key").unwrap();
    assert_eq!(result, Some("".into()));
}

#[test]
fn get_setting_after_multiple_keys_only_returns_requested() {
    let conn = fresh_conn();
    run_set_setting(&conn, "a", "1", "term-1").unwrap();
    run_set_setting(&conn, "b", "2", "term-1").unwrap();
    run_set_setting(&conn, "c", "3", "term-1").unwrap();
    assert_eq!(run_get_setting(&conn, "b").unwrap(), Some("2".into()));
    assert_eq!(run_get_setting(&conn, "d").unwrap(), None);
}

#[test]
fn get_setting_redacts_secret_keys() {
    let conn = fresh_conn();
    // WHY THESE SEEDS DO NOT GO THROUGH run_set_setting: this test asserts a
    // READ-side property, so the write is scaffolding only. Since 0f26a4b29 the
    // tracked funnel refuses a deny-listed credential stored in cleartext
    // (Settings::refuse_cleartext_credential), so funnel-seeding it fails on the
    // write and never reaches the redaction assertion. Settings::set is the
    // untracked door the lifecycle managers themselves use, and it stores what it
    // is handed - the same seed the desktop bridge redaction test uses. Do NOT
    // tidy these lines back onto run_set_setting.
    Settings::set(&conn, "sync_api_key", "secret-key").unwrap();
    Settings::set(&conn, "pg_sync.password", "db-pass").unwrap();
    // lan_server.* is manager-owned: the guarded writer rejects it (see
    // run_set_setting_rejects_lan_server_bind), so seed it raw — same as the
    // desktop bridge's redaction test.
    Settings::set(&conn, "lan_server.psk", "psk-val").unwrap();
    // smtp_config is the one named exception to that cleartext refusal
    // (Settings::CLEARTEXT_CREDENTIAL_EXCEPTION), so it still goes through the
    // writer a real tablet save takes - the merge seam, not a refusal.
    run_set_setting(&conn, "smtp_config", "smtp-secret", "t").unwrap();
    Settings::set(&conn, "stripe.api_key", "sk_test_stripe").unwrap();
    Settings::set(&conn, "square.api_key", "sq_test_square").unwrap();
    Settings::set(&conn, "midtrans.server_key", "mid_test").unwrap();
    assert_eq!(run_get_setting(&conn, "pg_sync.password").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "lan_server.psk").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "smtp_config").unwrap(), None);
    // UI-1: payment gateway credentials must never reach the renderer.
    assert_eq!(run_get_setting(&conn, "stripe.api_key").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "square.api_key").unwrap(), None);
    assert_eq!(run_get_setting(&conn, "midtrans.server_key").unwrap(), None);
    // license.api_key was asserted here without ever being seeded, so the
    // refusal passed over an absent row; seed it like the desktop twin does.
    Settings::set(&conn, "license.api_key", "lic-key").unwrap();
    assert_eq!(run_get_setting(&conn, "license.api_key").unwrap(), None);
    run_set_setting(&conn, "store.name", "My Store", "t").unwrap();
    assert_eq!(
        run_get_setting(&conn, "store.name").unwrap(),
        Some("My Store".into())
    );
}

/// Manager-owned keys (`local_api.*`, `lan_server.*`) must be refused by the
/// tablet write funnel exactly as the desktop bridge refuses them — the shared
/// `platform_core::settings::is_manager_owned_key` predicate is the rule, so
/// the two shells cannot drift on what the prefixes mean. A tablet save of
/// `local_api.secret` would silently replace the Local API signing secret.
#[test]
fn run_set_setting_rejects_local_api_secret_and_writes_nothing() {
    let conn = fresh_conn();
    let err = run_set_setting(&conn, "local_api.secret", "attacker-secret", "term-1").unwrap_err();
    assert!(
        matches!(&err, AppError::Invalid(m) if m.contains("local_api.secret")),
        "refusal must be the bridge-shaped Invalid error naming the key: {err:?}"
    );
    // And nothing was persisted — no value, no delta row.
    assert!(
        Settings::get(&conn, "local_api.secret").unwrap().is_none(),
        "a refused write must not reach the settings table"
    );
    assert!(
        Settings::get_version(&conn, "local_api.secret", "term-1")
            .unwrap()
            .is_none(),
        "a refused write must not create a delta row either"
    );
}

/// lan_server.* is the same manager-owned class (PSK + bind + enabled owned by
/// the LAN server module): the tablet funnel must refuse it too.
#[test]
fn run_set_setting_rejects_lan_server_bind() {
    let conn = fresh_conn();
    let err = run_set_setting(&conn, "lan_server.bind", "0.0.0.0:48080", "term-1").unwrap_err();
    assert!(
        matches!(&err, AppError::Invalid(m) if m.contains("lan_server.bind")),
        "refusal must name the key: {err:?}"
    );
    assert!(
        Settings::get(&conn, "lan_server.bind").unwrap().is_none(),
        "a refused write must not reach the settings table"
    );
}

/// The refusal sentence itself, spelled out. Out-of-band ON PURPOSE.
///
/// The parity sweep at the bottom of this file proves the lanes do not RESTATE
/// the manager-owned-key sentence. This proves the sentence does not MOVE — a
/// different question, and one the sweep is structurally unable to ask: by
/// design it reads the expected words out of the producer at run time, so it
/// transcribes no single word of the sentence and therefore cannot notice a word
/// leaving. `9f1eca86c` is the demonstration: it centralised the sentence,
/// reworded what this lane shows the operator, and the sweep stayed green
/// because the sweep was right to.
///
/// Nor can the two door tests above fail on a rewording — they assert only that
/// the message contains the KEY NAME, and every paraphrase keeps the key.
///
/// So the expectation here is deliberately NOT asked of the producer: an
/// expectation derived from the thing under test cannot notice a paraphrase of
/// it. It also deliberately lives in THIS file and not in `settings.rs`: the
/// sweep reads that file's literals and fails on a restated sentence, and does
/// not read this one.
#[test]
fn tablet_manager_refusal_sentence_drift_pin() {
    let conn = fresh_conn();
    // Both keys are genuinely manager-owned — `is_manager_owned_key` matches the
    // `local_api.` / `lan_server.` prefixes in
    // `platform/core/src/settings/raw.rs` — and the manager door in
    // `run_set_setting` runs BEFORE the credential door, so this probe value is
    // refused by the door under test whichever way the predicates are ordered.
    // The bridge funnel owns the manager-name lookup, so the refusal names
    // the owner (Local API / LAN server) rather than the generic label the
    // tablet copy produced. `\u{2014}` is the em dash inside that
    // sentence, spelled as an escape exactly as the bridge's byte-identical
    // literals at `crates/kasirmu-bridge/src/settings_tests.rs` spell theirs.
    for (key, expected) in [
        (
            "local_api.enabled",
            "local_api.enabled is managed by the Local API controls \u{2014} use those",
        ),
        (
            "lan_server.bind",
            "lan_server.bind is managed by the LAN server controls \u{2014} use those",
        ),
    ] {
        let err = run_set_setting(&conn, key, "not-a-value-just-a-probe", "term-1").unwrap_err();
        let AppError::Invalid(message) = &err else {
            panic!("{key}: the manager door must refuse as AppError::Invalid, got {err:?}");
        };
        assert_eq!(
            message.as_str(),
            expected,
            "{key}: this lane's refusal sentence has moved off the producer's — a \
             reworded refusal is a second definition of the policy"
        );
    }
}

/// The THIRD refusal this door must raise, and the one that was misclassified.
///
/// `pg_sync.password` is on the credential deny list but is NOT manager-owned,
/// so neither the `local_api.*` / `lan_server.*` guard above nor the read-side
/// redaction can be what stops it — only the cleartext-credential rule can.
///
/// READ THIS BEFORE CALLING IT A DOOR: the tablet never stored the credential.
/// `run_set_setting` ends in `Settings::set_tracked`, and platform-core asks
/// `refuse_cleartext_credential` before it opens the transaction (and again per
/// row inside it), so the write was refused here all along. What was missing was
/// the CLASS: platform-core raises `PlatformError::Internal`, which reaches a
/// tablet renderer as `AppError::Core { sub_kind: Platform }` — "the shell
/// broke" — while the desktop bridge pre-flights the same rule and answers
/// `Invalid` — "you asked for the wrong thing". Same refusal, two error
/// classes, and the operator sees the wrong one on exactly one of the two
/// shells. The pre-flight is now mirrored; these assertions pin both halves.
#[test]
fn run_set_setting_refuses_a_deny_listed_credential_as_invalid() {
    let conn = fresh_conn();
    const SPOOF: &str = "spoofed-db-password";
    let err = run_set_setting(&conn, "pg_sync.password", SPOOF, "term-1").unwrap_err();
    assert!(
        matches!(&err, AppError::Invalid(m)
            if m.contains("pg_sync.password") && !m.contains(SPOOF)),
        "refusal must be Invalid, must name the key, and must never carry the value: {err:?}"
    );
    // And nothing was persisted — no value, no delta row. This is the leg that
    // proves the class fix did not open a door on its way to renaming one.
    assert!(
        Settings::get(&conn, "pg_sync.password").unwrap().is_none(),
        "a refused credential must not reach the settings table"
    );
    assert!(
        Settings::get_version(&conn, "pg_sync.password", "term-1")
            .unwrap()
            .is_none(),
        "a refused credential must not create a delta row either"
    );
}

/// The tablet must not PARAPHRASE the rule. The sentence it returns has to be
/// platform-core's, byte for byte — the same text the desktop bridge hands back
/// (the bridge's `both_write_doors_credential_refusals_carry_the_identical_message`
/// pins the pair on that side). A reworded refusal is a second definition of the
/// policy wearing a message, and the day the exception changes, one shell keeps
/// refusing while the other starts accepting and nothing fails.
#[test]
fn run_set_setting_credential_refusal_carries_platform_core_wording() {
    let conn = fresh_conn();
    let expected = platform_core::settings::Settings::cleartext_credential_refusal(
        kasirmu_core::settings::keys::STRIPE_API_KEY,
    )
    .expect("stripe.api_key must be on the credential deny list");
    let err = run_set_setting(
        &conn,
        kasirmu_core::settings::keys::STRIPE_API_KEY,
        "sk_test_live",
        "term-1",
    )
    .unwrap_err();
    match err {
        AppError::Invalid(m) => assert_eq!(m, expected),
        other => panic!("expected AppError::Invalid, got {other:?}"),
    }
}

/// Control for the two tests directly above, run on ONE connection: a guard
/// that refused every key would pass them and brick the settings page. The
/// ordinary key leg is what separates the pin from the decoration, and the
/// `smtp_config` leg is the exception the pre-flight must NOT restate — if this
/// lane ever writes its own copy of the deny list instead of asking
/// `cleartext_credential_refusal`, the email card's save turns into a refusal
/// here first.
#[test]
fn credential_refusal_is_per_key_and_the_smtp_exception_still_writes() {
    let conn = fresh_conn();
    let err = run_set_setting(&conn, "sync_api_key", "secret-key", "term-1").unwrap_err();
    assert!(
        matches!(&err, AppError::Invalid(m) if m.contains("sync_api_key")),
        "the credential must be refused as Invalid: {err:?}"
    );
    run_set_setting(&conn, "store.name", "My Store", "term-1").unwrap();
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap(),
        Some("My Store".into())
    );
    assert_eq!(
        Settings::get_version(&conn, "store.name", "term-1").unwrap(),
        Some(1)
    );
    // Non-blob value: `merged_smtp_password_json` passes it through unchanged,
    // so this line exercises the exception, not the merge seam.
    run_set_setting(&conn, "smtp_config", "smtp-blob", "term-1").unwrap();
    assert_eq!(
        Settings::get(&conn, "smtp_config").unwrap(),
        Some("smtp-blob".into())
    );
}

/// Control: a guard that refused EVERYTHING would pass the two tests above
/// and fail the shop — an ordinary store-owned key must still land through
/// the tracked path, exactly as before the guard existed.
#[test]
fn run_set_setting_store_name_control_still_writes() {
    let conn = fresh_conn();
    run_set_setting(&conn, "store.name", "My Store", "term-1").unwrap();
    assert_eq!(
        Settings::get(&conn, "store.name").unwrap(),
        Some("My Store".into())
    );
    assert_eq!(
        Settings::get_version(&conn, "store.name", "term-1").unwrap(),
        Some(1)
    );
}

/// INVERTED from `sync_auth_token_cross_screen_roundtrip`, which pinned the
/// opposite contract: that a token saved on SettingsPage must be readable by
/// "another screen (RetailOptionsScreen / useCloudSync)" through
/// `get_setting`. No such reader exists. `useCloudSync` is not in the tree at
/// all — the only surviving mention of it is the comment on the writer at
/// `ui/src/features/settings/SettingsPage.tsx:478` and a doc line in
/// `ui/src/hooks/useSyncConnection.ts` saying that hook replaced it — and
/// `RetailOptionsScreen` survives only as two prose mentions in
/// `PosScreen.tsx`. So the "cross-screen" leg this test claimed to verify was
/// never a screen: both ends of the round trip were the same test writing and
/// reading one row, which is why it could assert a contract the code had no
/// way to honour and still pass.
///
/// What the key actually did was leave the device: a second cleartext copy of
/// the sync API key, posted through the generic funnel, on no deny list, so
/// both untrusted lanes carried it. Now that it is registered as
/// `keys::AUTH_TOKEN` and denied, the honest assertion is the refusal on the
/// read surface AND on the sync egress surface. Since 0f26a4b29 the generic
/// funnel refuses the WRITE too, so the row below is seeded through
/// `Settings::set`: a funnel seed would leave the row absent and turn every
/// refusal asserted on it into a pass over a missing key.
#[test]
fn sync_auth_token_is_refused_on_read_and_never_replicated() {
    use kasirmu_core::settings::IngestPolicyKind as _;
    let conn = fresh_conn();
    let key = kasirmu_core::settings::keys::AUTH_TOKEN;

    // Seeded through the untracked door so every refusal below is a refusal of
    // an EXISTING row, not a vacuous pass over a missing one; the row-exists
    // assertion right below is what keeps that honest.
    Settings::set(&conn, key, "jwt-token-xyz").unwrap();
    assert_eq!(
        Settings::get(&conn, key).unwrap(),
        Some("jwt-token-xyz".into()),
        "the row must exist for the refusals below to mean anything"
    );

    // Read surface: no screen gets it back, which is the claim this test used
    // to make in the opposite direction.
    assert_eq!(
        run_get_setting(&conn, key).unwrap(),
        None,
        "sync.auth_token is a cleartext copy of the sync API key and must never reach the renderer"
    );
    assert!(
        platform_core::settings::keys::is_secret_setting_key(key),
        "it must be denied as a credential, not merely absent"
    );
    assert!(
        !platform_core::settings::keys::NON_EXPORTABLE_DEVICE_KEYS.contains(&key),
        "it is a credential, not device identity — the two lists record different acts"
    );

    // Both untrusted lanes refuse it; the local lane still admits it, because
    // SettingsPage writes it locally and that write is not what is being
    // refused here.
    for policy in [IngestPolicy::RemoteSync, IngestPolicy::PortablePackage] {
        assert!(
            !policy.admits(key),
            "{policy:?} must refuse sync.auth_token"
        );
    }
    assert!(
        IngestPolicy::TrustedLocal.admits(key),
        "the local write must keep working"
    );

    // Egress: a locally saved token must not be offered to the network.
    let store = Store::new(&conn);
    enqueue_settings_update(&store, key, "jwt-token-xyz", "term-1").unwrap();
    assert!(
        store.list_pending_offline().unwrap().is_empty(),
        "the duplicate sync secret must not be queued for sync egress"
    );
}

// ── Scoped user preferences (tablet parity — AUDIT-25) ─────────

use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

/// Seed a session for `token` bound to `store_id` and `user_id`.
fn seed_session(state: &mut AppState, token: &str, store_id: &str, user_id: &str) {
    state.session_store.write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            "role-staff".into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
}

/// Seed a live roster row for `user_id` in the global identity DB.
/// The own-preferences doors re-check the holder against that roster
/// (`deleted_at IS NULL AND is_active = 1`), so a bare seeded session
/// whose user has no roster row is refused `InvalidSession` — as a
/// trashed/deactivated holder's pre-existing session must be. A real
/// session is only minted for a live user; the fixture must say so.
fn seed_live_user(conn: &Connection, user_id: &str) {
    Store::new(conn).seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [user_id],
    )
    .unwrap();
}

fn pref(key: &str, value: &str) -> UserPrefEntry {
    UserPrefEntry {
        key: key.into(),
        value: value.into(),
    }
}

#[tokio::test]
async fn scoped_user_preferences_rejects_invalid_token() {
    let app = tauri::test::mock_builder()
        .manage(AppState::for_test())
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let read = get_user_preferences_scoped("missing-token".into(), app.state()).await;
    assert!(matches!(read, Err(AppError::InvalidSession)));

    let write = set_user_preferences_scoped(
        "missing-token".into(),
        vec![pref("cardsize", "3")],
        app.state(),
    )
    .await;
    assert!(matches!(write, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn scoped_user_preferences_roundtrip_targets_session_store_and_user() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_live_user(&conn, "cashier-a");
    seed_live_user(&conn, "cashier-b");
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    seed_session(&mut state, "store-a-token", "store-a", "cashier-a");
    seed_session(&mut state, "store-b-token", "store-b", "cashier-a");
    seed_session(&mut state, "other-user-token", "store-a", "cashier-b");
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    // The restaurant-menu hamburger configuration for cashier-a in
    // store-a — the exact keys RestaurantMenu persists scoped.
    set_user_preferences_scoped(
        "store-a-token".into(),
        vec![
            pref("sort", "popularity"),
            pref("cardsize", "3"),
            pref("fontsize", "2"),
        ],
        app.state(),
    )
    .await
    .unwrap();

    let prefs = get_user_preferences_scoped("store-a-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(prefs.get("sort").map(String::as_str), Some("popularity"));
    assert_eq!(prefs.get("cardsize").map(String::as_str), Some("3"));
    assert_eq!(prefs.get("fontsize").map(String::as_str), Some("2"));

    // Isolated per store: the same user in store-b must not see store-a.
    let store_b = get_user_preferences_scoped("store-b-token".into(), app.state())
        .await
        .unwrap();
    assert!(
        store_b.is_empty(),
        "store B must not see store A user preferences"
    );

    // Isolated per user: another user in store-a must not see them.
    let other = get_user_preferences_scoped("other-user-token".into(), app.state())
        .await
        .unwrap();
    assert!(
        other.is_empty(),
        "another user in the same store must not see cashier-a preferences"
    );
}
/// The bypass reproduce (egress-gate parity with the bridge funnel): a
/// locally written credential must NOT leave the device in a settings.update
/// sync item, even though the local write itself succeeds and is non-fatal.
#[test]
fn enqueue_settings_update_refuses_credential_key_for_egress() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    enqueue_settings_update(
        &store,
        kasirmu_core::settings::keys::LOCAL_API_SECRET,
        "signing-secret",
        "term-1",
    )
    .unwrap();
    assert!(
        store.list_pending_offline().unwrap().is_empty(),
        "local_api.secret must not be queued for sync egress"
    );
}

/// Tablet-lane mirror of the bridge finding: `redis.url` is spelled like an
/// endpoint but the form operators save is `redis://:PASSWORD@host:6379`, so
/// the value IS the credential. It must not be readable through this shell's
/// get_setting and must not be queued for peers, while the daemon's typed
/// accessor keeps reading it for cache setup.
#[test]
fn redis_url_with_embedded_password_is_refused_for_read_and_egress() {
    let conn = fresh_conn();
    let url = "redis://:s3cr3t@10.0.0.5:6379";
    let key = kasirmu_core::settings::keys::REDIS_URL;
    // Seed door: the untracked `Settings::set`. Since 0f26a4b29 the funnel
    // refuses a cleartext `redis.url`, so seeding through it would fail the
    // write and leave the read and egress refusals below untested. Do NOT tidy
    // this back onto run_set_setting.
    Settings::set(&conn, key, url).unwrap();
    assert_eq!(
        run_get_setting(&conn, key).unwrap(),
        None,
        "the redis password must never reach the renderer"
    );
    let store = Store::new(&conn);
    enqueue_settings_update(&store, key, url, "term-1").unwrap();
    assert!(
        store.list_pending_offline().unwrap().is_empty(),
        "redis.url must not be queued for sync egress"
    );
    assert_eq!(
        kasirmu_core::Settings::get_redis_url(&conn).unwrap(),
        url,
        "the local typed accessor is not an egress surface"
    );
}

/// Control for the gate: an ordinary key still queues, so the refusal above
/// is the policy and not a broken enqueue path.
#[test]
fn enqueue_settings_update_still_queues_ordinary_key() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    enqueue_settings_update(
        &store,
        kasirmu_core::settings::keys::STORE_NAME,
        "Renamed",
        "term-1",
    )
    .unwrap();
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1, "store.name must still queue for egress");
    assert_eq!(pending[0].action, "settings.update");
}
/// license.phone is PII captured at activation and per-install identity, not
/// device identity: the credential act (deny list — also hidden from the raw
/// get_setting surface) is the correct set, argued by family consistency with
/// license.tenant_id, which was already denied while identifying LESS. Both
/// untrusted lanes must refuse it; the local activation write keeps working,
/// and a restore to a second till is unaffected because the whole license
/// family (api_key KDF-bound to machine_id, payload, signature, tenant_id)
/// already refused the portable package before this key was registered.
#[test]
fn license_phone_is_denied_as_a_credential_and_refused_on_egress() {
    use kasirmu_core::settings::IngestPolicyKind as _;
    let phone = kasirmu_core::settings::keys::LICENSE_PHONE;
    assert!(
        platform_core::settings::keys::is_secret_setting_key(phone),
        "license.phone must be IPC-hidden like the rest of the license family"
    );
    assert!(
        !kasirmu_core::settings::keys::NON_EXPORTABLE_DEVICE_KEYS.contains(&phone),
        "it is per-install identity, not device identity — the acts differ"
    );
    for policy in [IngestPolicy::RemoteSync, IngestPolicy::PortablePackage] {
        assert!(
            !policy.admits(phone),
            "{policy:?} must refuse license.phone"
        );
    }
    assert!(
        IngestPolicy::TrustedLocal.admits(phone),
        "the activation write in license.rs is local and must keep working"
    );

    // And the tablet egress boundary queues nothing for it.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    enqueue_settings_update(&store, phone, "+62-811-000-0000", "term-1").unwrap();
    assert!(
        store.list_pending_offline().unwrap().is_empty(),
        "license.phone must not be queued for sync egress"
    );
}

// -- Parity: the manager-owned refusal has exactly one producer ----------
//
// The credential sentence got one at fb63dc535 and a sweep at 371b6ace0.
// This is the same seam one rule over: both lanes already asked
// `is_manager_owned_key`, but the WORDING had no owner — the tablet
// hardcoded one phrasing and the bridge built another at both of its
// doors, so a paraphrase could drift with nothing failing.
// `manager_owned_key_refusal` in platform-core is now the only place the
// sentence exists.
//
// Mirrors the pattern the credential sweep established and transcribes no
// wording: the sentence is read out of the producer at run time with a
// marker owner name, split into the fixed words on either side of the
// marker, and the lanes are read out of their own files. Nothing below is
// a copy of a sentence, so a fix to platform-core wording moves this test
// with it instead of failing here first. The helpers are duplicated from
// `crates/kasirmu-bridge/src/settings_tests.rs` because that file guards the
// credential seam and is not this commit to edit.

/// The producer, named once so the three files below are compared against it.
use platform_core::settings::Settings as ManagerProducer;

const PLAT_RAW_RS: &str = include_str!("../../../../platform/core/src/settings/raw.rs");
// The bridge lane split into a `settings/` module on 2026-09-28 and the two concerns this file sweeps
// now live in DIFFERENT files: `settings.rs` keeps the doors and the literals (65), while the two
// `manager_owned_key_refusal` calls the count leg expects moved to `settings/core.rs` (4 literals).
// One const served both legs before the split, which is why the refusal count read 0 while the code
// was intact. Two consts, one per concern, so neither can hide the other.
const BRIDGE_SETTINGS_RS: &str = include_str!("../../../../crates/kasirmu-bridge/src/settings.rs");
const BRIDGE_SETTINGS_CORE_RS: &str =
    include_str!("../../../../crates/kasirmu-bridge/src/settings/core.rs");
const TABLET_SETTINGS_RS: &str = include_str!("settings.rs");

/// String literals in a file, comments removed, so prose cannot be counted
/// as a restated sentence.
fn swept_literals(source: &str) -> Vec<String> {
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

/// Code only: comments never count as a call site.
fn swept_code_lines(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_block = false;
    for line in source.lines() {
        let t = line.trim_start();
        if in_block {
            if t.contains("*/") {
                in_block = false;
            }
            continue;
        }
        if t.starts_with("/*") {
            in_block = true;
            continue;
        }
        if t.starts_with("//") {
            continue;
        }
        let cut = match line.find("//") {
            Some(at) => &line[..at],
            None => line,
        };
        out.push(cut.to_string());
    }
    out
}

/// The longest contiguous case-insensitive word run two sentences share:
/// the paraphrase meter — a copy shares everything, a paraphrase a phrase.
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

#[test]
fn both_shell_lanes_take_the_manager_refusal_from_its_one_producer() {
    // (A) Read the sentence out of the producer with a marker in the NAME
    // slot, so the fixed words on either side of the label are derived.
    let marker = "marker-owner-name";
    let probe = "local_api.enabled";
    let sentence = ManagerProducer::manager_owned_key_refusal(probe, Some(marker))
        .expect("the producer refuses a manager-owned key");
    assert!(
        sentence.starts_with(probe),
        "the refusal must name the key: {sentence:?}"
    );
    let (head, tail) = sentence
        .split_once(marker)
        .expect("the producer puts the owner name inside the sentence");
    let head_words: Vec<&str> = head[probe.len()..].split_whitespace().collect();
    let tail_words: Vec<&str> = tail.split_whitespace().collect();
    let frame = head_words.len() + tail_words.len();
    assert!(
        head_words.len() >= 3 && tail_words.len() >= 3 && frame >= 6,
        "the sentence frame around the owner name collapsed to {frame} words, too thin to sweep against: {sentence:?}"
    );
    let head_run = head_words.join(" ");
    let tail_run = tail_words.join(" ");

    // The rule, asked of the producer: a generic label where a lane has no
    // name, and silence for a key nobody owns — including a credential,
    // which is the other door and must not collapse into this one.
    let generic = ManagerProducer::manager_owned_key_refusal("lan_server.bind", None)
        .expect("lan_server.* is manager-owned");
    assert!(
        !generic.contains(marker) && generic != sentence,
        "the generic refusal is not a named one: {generic:?}"
    );
    for not_mine in [
        "store.name",
        "sync.auth_token",
        "local_api",
        "my_local_api.x",
    ] {
        assert!(
            ManagerProducer::manager_owned_key_refusal(not_mine, None).is_none(),
            "{not_mine} is not manager-owned, so the producer must not refuse it"
        );
    }

    // (B) Exactly one of the three swept files carries the sentence.
    let mut carriers: Vec<String> = Vec::new();
    for (label, source) in [
        ("platform/core/src/settings/raw.rs", PLAT_RAW_RS),
        // The literal sweep reads the shell, not `settings/core.rs`: measured 2026-09-28, the
        // shell carries 65 string literals and core.rs only 4, and this leg asserts at least five
        // to prove the include path resolves to a file that actually holds wording.
        ("crates/kasirmu-bridge/src/settings.rs", BRIDGE_SETTINGS_RS),
        (
            "apps/mobile-tauri/src/commands/settings.rs",
            TABLET_SETTINGS_RS,
        ),
    ] {
        let literals = swept_literals(source);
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
            literals.len() >= floor,
            "the sweep read only {} string literals out of {label}: the include_str path moved, so this leg finds nothing rather than finding agreement",
            literals.len()
        );
        let borrowed: Vec<String> = literals
            .iter()
            // A paraphrase keeps one half of the frame and bends the other, so
            // the meter adds the two runs and lets exactly one word go: a copy
            // scores the full frame, a reworded lane still scores frame - 1, and
            // an unrelated sentence about the same subject scores one or two.
            .filter(|lit| {
                let h = longest_shared_word_run(lit, &head_run);
                let t = longest_shared_word_run(lit, &tail_run);
                h >= 2 && t >= 2 && h + t >= frame - 1
            })
            .cloned()
            .collect();
        assert!(
            borrowed.len() <= 1,
            "{label} carries the manager-refusal wording in {} separate literals, so the sentence is being rebuilt inside one lane: {borrowed:?}",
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
        "the manager-owned-key refusal sentence has {carrier_n} carrier(s) among the swept lanes: {carriers:?} — it must live in raw.rs alone, beside cleartext_credential_refusal, and be CALLED from the lanes. Swept scope is those three files, not the whole tree."
    );

    // (C) Each lane asks the producer and wraps the answer in its own
    // Invalid. Counts are what the files hold: bridge at two doors,
    // platform-core defining it once, and the tablet at ZERO — its
    // settings doors delegate to the bridge funnel, so a tablet-side
    // ask reappearing here is a second lane being born.
    for (label, source, wrap, asks) in [
        (
            "platform/core/src/settings/raw.rs",
            PLAT_RAW_RS,
            "pub fn",
            1usize,
        ),
        (
            "crates/kasirmu-bridge/src/settings/core.rs",
            BRIDGE_SETTINGS_CORE_RS,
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
        let lines = swept_code_lines(source);
        let asked: Vec<usize> = lines
            .iter()
            .enumerate()
            .filter(|(_, line)| line.contains("manager_owned_key_refusal("))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(
            asked.len(),
            asks,
            "{label} names manager_owned_key_refusal at code lines {asked:?}, expected {asks}"
        );
        if wrap != "pub fn" {
            let wrapped = asked
                .iter()
                .filter(|i| {
                    lines
                        .iter()
                        .skip(**i)
                        .take(5)
                        .any(|later| later.contains(wrap))
                })
                .count();
            assert_eq!(
                wrapped, asks,
                "{label} asks the producer {asks} time(s) but wraps the answer in {wrap} only {wrapped} time(s): a lane refusing the same act with a different variant, or building its own wording, is what this sweep exists to catch"
            );
        }
    }

    // (D) Executable leg, tablet side: the door emits the producer sentence
    // unchanged and leaks no value into it.
    let conn = fresh_conn();
    let value = "0.0.0.0:48080";
    let err = run_set_setting(&conn, "lan_server.bind", value, "term-1").unwrap_err();
    let AppError::Invalid(message) = &err else {
        panic!("the tablet door must refuse a manager key as Invalid: {err:?}")
    };
    assert_eq!(
        message,
        &ManagerProducer::manager_owned_key_refusal("lan_server.bind", Some("LAN server"))
            .expect("the producer refuses lan_server.bind"),
        "the tablet lane did not pass the producer sentence through unchanged: {message:?}"
    );
    assert!(
        !message.contains(value),
        "the refusal leaked the value it was handed: {message}"
    );
}

// ── The read door and the key the status bar asks for ─────────────────────
//
// Appended for the `useGatewayStatus` claim: a reviewer measured that
// `ui/src/hooks/useGatewayStatus.ts:23` calls the UNGATED `get_setting`
// command with a deny-listed credential name and concluded the credential
// reaches the renderer, because the refusal built all night sits on the write
// path (`set_tracked`) and on the egress/ingest policies. These two tests
// settle whether the READ half answers it. It refuses.

/// A sentinel value, not a credential — shaped like a Stripe test key so a
/// reader recognises the field, and carrying a word no real key contains so it
/// cannot be mistaken for live material.
const GATEWAY_PROBE_SENTINEL: &str = "sk_test_SENTINEL_NOT_A_REAL_KEY_deadbeef";

/// Extract one function body, through its closing brace, from a source string.
fn read_door_body(src: &str, signature: &str) -> String {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("signature `{signature}` no longer exists: the door moved"));
    let rest = &src[start..];
    let open = rest.find('{').expect("a function body opens with a brace");
    let mut depth = 0usize;
    let mut body = String::default();
    for ch in rest[open..].chars() {
        body.push(ch);
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    body
}

/// DECISION PIN — `run_get_setting` refuses `stripe.api_key`; the caller is
/// dead code, not a leak.
///
/// The refusal is on the READ path, not only the write path: `run_get_setting`
/// asks `is_secret_key` (-> `platform_core::settings::keys::is_secret_setting_key`
/// -> `credential_base` -> whole-key equality against `SECRET_KEY_DENY_LIST`)
/// and returns `Ok(None)` before it touches the table. The bare spelling
/// `stripe.api_key` is inside that domain by construction; the suffix-blind
/// miss (`smtp_config:tenant-a`) is a different shape and is pinned in
/// `keys_tests.rs`, not here.
///
/// The second assertion is the one that keeps the first honest, and it is also
/// the measurement the claim turned on: BELOW the door, `Settings::get` hands
/// the sentinel back byte for byte. There is no decrypt step on this path, so
/// whatever is stored is what a caller would receive — the name test is the
/// only thing between a stored credential and an IPC surface that checks no
/// permission. If a read gate is ever removed, this pin does not "become
/// wrong": the hazard it names becomes real, and the value it asserts is the
/// evidence.
#[test]
fn decision_pin_run_get_setting_refuses_the_key_the_status_bar_hook_asks_for() {
    let conn = fresh_conn();
    // Premise, measured: the caller's spelling resolves to a credential base.
    assert_eq!(
        platform_core::settings::keys::credential_base("stripe.api_key"),
        Some("stripe.api_key"),
        "the bare spelling must be inside the credential domain, or this pin          refuses a key nothing owns"
    );
    assert!(
        platform_core::settings::keys::is_secret_setting_key("stripe.api_key"),
        "SECRET_KEY_DENY_LIST lost stripe.api_key"
    );

    // Seed through the untracked door: the tracked funnel refuses a cleartext
    // deny-listed write, so a funnel seed would leave the row absent and make
    // the refusal below a pass over nothing.
    Settings::set(&conn, "stripe.api_key", GATEWAY_PROBE_SENTINEL).unwrap();
    assert_eq!(
        Settings::get(&conn, "stripe.api_key").unwrap().as_deref(),
        Some(GATEWAY_PROBE_SENTINEL),
        "one level below the door the read path returns the stored value          verbatim — it does not decrypt, it does not withhold"
    );
    assert_eq!(
        run_get_setting(&conn, "stripe.api_key").unwrap(),
        None,
        "the ungated get_setting door must answer a deny-listed name with None"
    );
    // Control: the door is a name test, not a broken read.
    Settings::set(&conn, "store.name", "Counter Store").unwrap();
    assert_eq!(
        run_get_setting(&conn, "store.name").unwrap().as_deref(),
        Some("Counter Store"),
        "an ordinary key must still read back through the same door"
    );
}

/// DECISION PIN — both doors, on both shells, reach that one refused function.
///
/// The unscoped command is what `useGatewayStatus` calls; the scoped twin is
/// what a future "fix" would reach for. Both must delegate. A door that reads
/// the table itself puts the credential back on the wire, and on the scoped
/// side a `settings:read` permission is NOT a credential rule — a manager can
/// hold the permission and still have no business reading a secret. Sweep, not
/// a call, because the standing-up of a session adds nothing to what is being
/// pinned here: which function the body names.
#[test]
fn decision_pin_both_read_doors_on_both_shells_reach_the_refused_function() {
    // Wave5 census: the tablet's unscoped `get_setting` door was deleted
    // (the desktop census removed its last UI wrapper); only the scoped
    // tablet door and both bridge doors remain to pin.
    for (label, src, signatures) in [
        (
            "tablet settings.rs",
            TABLET_SETTINGS_RS,
            &["pub async fn get_setting_scoped("][..],
        ),
        (
            "kasirmu-bridge settings.rs",
            BRIDGE_SETTINGS_RS,
            &[
                "pub async fn get_setting(",
                "pub async fn get_setting_scoped(",
            ][..],
        ),
    ] {
        for signature in signatures {
            let body = read_door_body(src, signature);
            // ADR #49 moved the tablet's body into the bridge, so a shell door
            // may now name the SHARED door instead of the local
            // `run_get_setting`. That is still a reachable path to the refusal,
            // and the extra hop is itself pinned: this same loop sweeps
            // BRIDGE_SETTINGS_RS, whose `get_setting` body must still contain
            // `run_get_setting`. Accepting the shared door therefore does not
            // shorten the chain — it adds a link that is checked right here.
            //
            // The trailing `(` is load-bearing: without it the `_scoped`
            // spelling would satisfy the unscoped case, because
            // `kasirmu_bridge::settings::get_setting_scoped(` contains
            // `kasirmu_bridge::settings::get_setting` as a prefix.
            // The scoped tablet door delegates to the bridge's scoped
            // door, whose own body is swept in this same loop and must
            // reach `run_get_setting`; naming either bridge door is the
            // checked hop, reading the table is not.
            let reaches_the_refusal = body.contains("run_get_setting")
                || body.contains("kasirmu_bridge::settings::get_setting(")
                || body.contains("kasirmu_bridge::settings::get_setting_scoped(");
            assert!(
                reaches_the_refusal,
                "{label}: `{signature}` no longer reaches the refused door —                  it either reads the table itself or the door was renamed. Body: {body}"
            );
            assert!(
                !body.contains("Settings::get"),
                "{label}: `{signature}` grew its own read of the settings                  table, which bypasses the credential refusal in run_get_setting"
            );
        }
    }
}

// ── Phase 3.3 T4: the settings wire pins ────────────────────────────
//
// Everything above this line either builds a Rust value and asserts on the
// JSON that value produces, or hand-writes JSON transcribed from that same
// output. Neither shape can see the bug class T3 found in
// `LocalPaymentRailArgs`: a DTO and its only caller may disagree about key
// casing, and every self-referential test still passes, because the fixture
// was copied from the wrong side of the boundary. The card reports "saved"
// and the value never lands.
//
// These pins are written from the renderer instead. Every expected key list
// below is transcribed field-for-field from `ui/src/api/settings.ts` (and
// `ui/src/api/gateway.ts` for the status entry), so a Rust field renamed
// without the UI following — in either direction, camelCase or snake_case —
// reads red here instead of shipping.
//
#[test]
fn wire_pin_credit_sale_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:78 — CreditSaleDto. The renderer reads it as
    // camelCase in three places: features/retail/RetailModals.tsx:419-435
    // (`c.saleId` as the row key and again for Settle, `c.customerName`,
    // `c.totalMinor`, `c.createdAt`) and features/retail/RetailPosScreen.tsx:2937
    // and :2970 (`!c.settledAt`, `c.saleId !== saleId`).
    //
    // The struct carried no `rename_all` in ANY of its three definitions
    // (kasirmu-bridge, the desktop re-export of it, and this shell's own copy), so it
    // emitted snake_case and every one of those reads was `undefined`: the list
    // showed an em-dash for the customer, NaN for the amount and "Invalid Date"
    // for the date; Settle sent `sale_id: undefined`; and the quiet one — the
    // `!c.settledAt` filter passed EVERY row, so a settled tab stayed on the
    // unpaid list forever. Invisible because
    // `ui/src/dev-mock/handlers/payment.ts:429-430` answers both
    // `list_credit_sales` variants with `[]`, and because nothing in the repo
    // had serialized this type in a test before this one.
    let dto = CreditSaleDto {
        sale_id: "s-1".into(),
        customer_name: "Bagus".into(),
        total_minor: 25_000,
        currency: "IDR".into(),
        created_at: "2026-09-15T00:00:00Z".into(),
        settled_at: None,
        cashier_name: "Rina".into(),
    };
    let mut want = [
        "saleId",
        "customerName",
        "totalMinor",
        "currency",
        "createdAt",
        "settledAt",
        "cashierName",
    ];
    want.sort_unstable();
    assert_eq!(
        wire_keys(&dto),
        want.iter().map(|k| k.to_string()).collect::<Vec<String>>(),
        "CreditSaleDto must serialize the keys the retail credit list reads"
    );
    // Names alone are not the contract: a renamed field whose value was mapped
    // to the wrong source would pass the key set above and still render the
    // wrong amount, so two values are read out by key.
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["totalMinor"], 25_000);
    assert_eq!(json["saleId"], "s-1");
    assert!(
        json["settledAt"].is_null(),
        "an open tab must emit `settledAt: null` rather than omit the key, so the renderer can tell an open tab from an absent field"
    );
}

/// Sorted key set of a value as the wire carries it.
fn wire_keys<T: Serialize>(value: &T) -> Vec<String> {
    let json = serde_json::to_value(value).expect("a settings DTO must serialize");
    let mut keys: Vec<String> = json
        .as_object()
        .expect("the wire shape of a settings DTO is an object")
        .keys()
        .cloned()
        .collect();
    keys.sort();
    keys
}

/// Parse `payload` the way the command layer will, then send it back out, and
/// require every key the renderer wrote to still be there. Absence is the
/// silent-loss shape: serde ignores an unknown field unless the struct says
/// `deny_unknown_fields`, so the write returns `Ok(())` with the value gone.
fn assert_wire_matches<T>(payload: &str, expected: &[&str], label: &str)
where
    T: Serialize + serde::de::DeserializeOwned,
{
    let sent: serde_json::Map<String, serde_json::Value> = serde_json::from_str(payload)
        .unwrap_or_else(|e| panic!("{label}: pin is not valid JSON: {e}"));
    let parsed: T = serde_json::from_str(payload)
        .unwrap_or_else(|e| panic!("{label}: the DTO rejects the payload the renderer sends: {e}"));
    let mut keys = wire_keys(&parsed);
    let mut want: Vec<&str> = expected.to_vec();
    want.sort_unstable();
    keys.sort();
    let want: Vec<String> = want.iter().map(|k| (*k).to_string()).collect();
    assert_eq!(
        keys, want,
        "{label}: the wire key set does not match the renderer's declared interface"
    );
    let dropped: Vec<&String> = sent.keys().filter(|k| !keys.contains(k)).collect();
    assert!(
        dropped.is_empty(),
        "{label}: accepted and silently dropped {} renderer key(s): {dropped:?}",
        dropped.len()
    );
}

#[test]
fn wire_pin_receipt_settings_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:9 — ReceiptSettingsDto (11 keys, taxRoundingMode optional).
    const PAYLOAD: &str = r#"{
        "showCurrency": true, "decimalSeparator": "comma", "showTax": false,
        "footer": "Terima kasih", "paperWidth": "narrow", "showTableNumber": true,
        "marginTop": 5, "marginBottom": 4, "marginLeft": 3, "marginRight": 2,
        "taxRoundingMode": "truncate"
    }"#;
    assert_wire_matches::<ReceiptSettingsDto>(
        PAYLOAD,
        &[
            "showCurrency",
            "decimalSeparator",
            "showTax",
            "footer",
            "paperWidth",
            "showTableNumber",
            "marginTop",
            "marginBottom",
            "marginLeft",
            "marginRight",
            "taxRoundingMode",
        ],
        "ReceiptSettingsDto",
    );
    let parsed: ReceiptSettingsDto = serde_json::from_str(PAYLOAD).unwrap();
    // Two values from opposite ends of the object: a mis-ordered rename would
    // land one of these on the wrong field rather than dropping it.
    assert!(parsed.show_currency);
    assert_eq!(parsed.tax_rounding_mode, Some("truncate".to_string()));
    assert_eq!(parsed.margin_right, 2);
}

#[test]
fn wire_pin_store_settings_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:35 — StoreSettingsDto (logo optional on the TS side,
    // required here, which is why the pin sends it; thousandsSeparator added 2026-10-13).
    const PAYLOAD: &str = r#"{
        "name": "Kopi Kita", "address": "Jl. Melati 12", "taxId": "NP-0001",
        "currency": "IDR", "branch": "Bandung", "logo": "abc123",
        "thousandsSeparator": "comma"
    }"#;
    assert_wire_matches::<StoreSettingsDto>(
        PAYLOAD,
        &[
            "name",
            "address",
            "taxId",
            "currency",
            "branch",
            "logo",
            "thousandsSeparator",
        ],
        "StoreSettingsDto",
    );
    let parsed: StoreSettingsDto = serde_json::from_str(PAYLOAD).unwrap();
    assert_eq!(parsed.tax_id, "NP-0001");
    assert_eq!(parsed.branch, "Bandung");
    assert_eq!(parsed.thousands_separator.as_deref(), Some("comma"));
}

#[test]
fn wire_pin_credit_settings_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:81 — CreditSettingsDto.
    const PAYLOAD: &str =
        r#"{"enabled": true, "reminderIntervalHours": 24, "maxLimitMinor": 500000}"#;
    assert_wire_matches::<CreditSettingsDto>(
        PAYLOAD,
        &["enabled", "reminderIntervalHours", "maxLimitMinor"],
        "CreditSettingsDto",
    );
    let parsed: CreditSettingsDto = serde_json::from_str(PAYLOAD).unwrap();
    assert_eq!(parsed.reminder_interval_hours, 24);
    assert_eq!(parsed.max_limit_minor, 500000);
}

#[test]
fn wire_pin_user_pref_entry_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:241 — UserPrefEntry. Single-word fields, so this
    // pin is cheap insurance against a future rename_all on the struct.
    const PAYLOAD: &str = r#"{"key": "cardsize", "value": "large"}"#;
    assert_wire_matches::<UserPrefEntry>(PAYLOAD, &["key", "value"], "UserPrefEntry");
    let parsed: UserPrefEntry = serde_json::from_str(PAYLOAD).unwrap();
    assert_eq!(parsed.key, "cardsize");
}

#[test]
fn wire_pin_deployment_info_carries_every_key_the_renderer_declares() {
    // ui/src/api/settings.ts:55 — DeploymentInfo. Response-only (`Serialize`
    // alone), so there is no inbound payload to pin and a drift here is a blank
    // "About" row rather than a lost write. The assertion is on what goes out.
    let keys = wire_keys(&DeploymentInfo {
        app_version: "0.0.39".into(),
    });
    assert_eq!(
        keys,
        ["appVersion"],
        "DeploymentInfo must emit exactly the one key the renderer reads"
    );
}

#[test]
fn wire_pin_gateway_status_entry_carries_every_key_the_renderer_declares() {
    // ui/src/api/gateway.ts — the array `gateway_status` resolves to. Response
    // only, and the whole point of UI-1 is that these three fields are ALL the
    // renderer ever sees about a credential, so the emitted key set is part of
    // the security boundary rather than a convenience: a fourth key would put a
    // value on the wire that the deny-list was written to keep off it.
    let keys = wire_keys(&GatewayStatusEntry {
        name: "Midtrans".into(),
        configured: true,
        online: false,
    });
    let mut want = ["configured", "name", "online"];
    want.sort_unstable();
    assert_eq!(
        keys,
        want.iter().map(|k| k.to_string()).collect::<Vec<String>>(),
        "GatewayStatusEntry must emit exactly name/configured/online — any extra key is a credential leak"
    );
}

// ── Phase 3.3 T4-4: the batch settings write ────────────────────────
//
// `set_settings_scoped` is registered on this shell because three workspace
// settings cards call it —
// `ui/src/features/settings/workspace-cards/WorkspaceRestaurantPosSettings.tsx:345`,
// `WorkspaceKdsSettings.tsx:184`, `WorkspaceInventorySettings.tsx:122` — and the
// tablet mounts the same `WorkspaceSettingsModal` the desktop shell does
// (`TabletAppShell.tsx:253-262`). Before it existed those three cards
// could not save on a tablet at all, and the name sat in
// `scripts/ipc-parity-allowlist.json` as the record of that gap.

/// Seed a user whose role carries every permission, into the GLOBAL identity
/// database — the one `require_permission_for_session` reads.
fn seed_owner_user(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

/// An app whose store databases live in a temp dir, with a session for
/// `user-owner` in `store-a`.
fn owner_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    state.session_store.write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn store_state(conn: rusqlite::Connection) -> AppState {
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    // Absolute, like production: the hardware doors refuse a relative
    // database directory (the `:memory:` default's parent is `""`,
    // which used to seed/write terminal_profiles relative to CWD).
    state.db_path = temp_dir.path().join("kasir.db");
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    state
}

fn batch(entries: &[(&str, &str)]) -> HashMap<String, String> {
    entries
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

/// Both halves that are easy to get wrong, pinned together: every entry lands
/// on the SESSION's store database, and the sync items are enqueued on the
/// GLOBAL queue under the session's store id as tenant.
///
/// The queue half is the one worth the ink. The tablet's background sync
/// daemon (`setup_daemons.rs`, spawned at startup, canonical tick plus wakeup
/// nudge) drains the global queue — it reads `state.db` and pushes
/// `list_pending_offline_bounded` from there. The manual `sync_run_scoped`
/// cycle drains the store queue instead, which is why this shell used to
/// enqueue there; but a settings save that only the manual cycle can push
/// sits `pending` until someone runs it, while the daemon ticks past it.
/// So the ctx passes `GlobalQueue` like the desktop shell, and this
/// assertion exists to catch a regression to the store queue.
#[tokio::test]
async fn set_settings_scoped_writes_every_entry_and_queues_on_the_global_queue() {
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let app = owner_app(store_state(conn));

    set_settings_scoped(
        "owner-token".into(),
        batch(&[
            ("restaurant.course_firing", "true"),
            ("kds.auto_accept", "1"),
        ]),
        app.state(),
    )
    .await
    .unwrap();

    let state = app.state::<AppState>();
    let session = state
        .resolve_session("owner-token")
        .expect("the session resolves");
    assert_eq!(session.store_id, "store-a");

    // The store guard is scoped so it is dropped before the `state.db` await
    // below — a std MutexGuard held across an await is `await_holding_lock`.
    {
        let conn_arc = state
            .db_manager
            .open_store(&session.store_id)
            .expect("the session's store db opens");
        let db = conn_arc.lock().unwrap();

        // Every entry landed, on the session's store and not anywhere else.
        assert_eq!(
            run_get_setting(&db, "restaurant.course_firing")
                .unwrap()
                .as_deref(),
            Some("true"),
        );
        assert_eq!(
            run_get_setting(&db, "kds.auto_accept").unwrap().as_deref(),
            Some("1"),
        );

        // The complement, so "the global queue has them" cannot be
        // satisfied by writing to BOTH: the store queue must be untouched.
        let store_settings_items = Store::new(&db)
            .list_pending_offline()
            .unwrap()
            .into_iter()
            .filter(|i| i.action == "settings.update")
            .count();
        assert_eq!(
            store_settings_items, 0,
            "the settings sync items must not be enqueued on the store              queue: the tablet's background daemon drains the global              queue, so a store item waits for a manual sync cycle",
        );
    }

    // Both entries were offered to the network from the GLOBAL queue,
    // tenant = the session's store id.
    let global = state.db.lock().await;
    let pending = Store::new(&global).list_pending_offline().unwrap();
    let mut queued: Vec<String> = pending
        .iter()
        .filter(|i| i.action == "settings.update")
        .inspect(|i| assert_eq!(i.tenant_id, "store-a"))
        .filter_map(|i| {
            serde_json::from_str::<serde_json::Value>(&i.payload)
                .ok()?
                .get("key")?
                .as_str()
                .map(str::to_string)
        })
        .collect();
    queued.sort();
    assert_eq!(
        queued,
        vec![
            "kds.auto_accept".to_string(),
            "restaurant.course_firing".to_string()
        ],
        "both entries must be offered to the network from the global          queue the tablet's background sync daemon drains",
    );
}

/// The gate this command replaced was forgeable: the old signature took a
/// caller-supplied `user_id`. `require_permission_for_session` derives the user
/// from the session and is scope-aware (ADR #35 D5), so a session whose role
/// lacks `settings:edit` is now refused with a typed denial.
#[tokio::test]
async fn set_settings_scoped_denies_a_session_without_settings_edit() {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite User', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let state = store_state(conn);
    state.session_store.write().unwrap().insert(
        "lite-token".into(),
        SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = set_settings_scoped(
        "lite-token".into(),
        batch(&[("restaurant.course_firing", "true")]),
        app.state(),
    )
    .await;

    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "a session without settings:edit must be denied, got {result:?}",
    );
}

/// SETTLE-CREDIT-MOBILE-FORK-01: the bridge's `settle_credit_in_tx` distinguishes three
/// cases (unknown sale / no credit tender / replay) and refuses to move an existing
/// `settled_at`. This shell's `settle_credit_scoped` kept the pre-fix statement — no sale
/// check, a bare UPDATE, no `settled_at IS NULL` — so on the tablet every one of those
/// answered "settled", and a replay rewrote the time the credit was actually cleared.
fn settle_editor_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let state = store_state(conn);
    state.session_store.write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// Seed a completed credit sale whose tender row is already settled long ago.
fn seed_settled_credit_sale(app: &tauri::App<tauri::test::MockRuntime>) {
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method)
         VALUES ('sale-credit', 5000, 'IDR', 1, 'completed', 'credit');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, settled_at)
         VALUES ('pay-credit', 'sale-credit', 'credit', 5000, 'IDR',
                 '2026-01-01T00:00:00.000Z', '2026-01-02T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method)
         VALUES ('sale-cash', 5000, 'IDR', 1, 'completed', 'cash');",
    )
    .unwrap();
}

#[tokio::test]
async fn settle_credit_scoped_refuses_an_unknown_sale() {
    let app = settle_editor_app();
    let result =
        settle_credit_scoped("owner-token".into(), "no-such-sale".into(), app.state()).await;
    let message = format!("{result:?}");
    assert!(
        result.is_err(),
        "settling a sale that does not exist must not report success: {message}"
    );
    assert!(message.contains("does not exist"), "got {message}");
}

#[tokio::test]
async fn settle_credit_scoped_refuses_a_sale_without_a_credit_tender() {
    let app = settle_editor_app();
    seed_settled_credit_sale(&app);
    let result = settle_credit_scoped("owner-token".into(), "sale-cash".into(), app.state()).await;
    let message = format!("{result:?}");
    assert!(
        result.is_err() && message.contains("no credit tender"),
        "settling a cash sale must record nothing: {message}"
    );
}

#[tokio::test]
async fn a_settlement_replay_keeps_the_first_settled_at() {
    let app = settle_editor_app();
    seed_settled_credit_sale(&app);
    settle_credit_scoped("owner-token".into(), "sale-credit".into(), app.state())
        .await
        .unwrap();
    let conn = app
        .state::<AppState>()
        .db_manager
        .open_store("store-a")
        .unwrap();
    let db = conn.lock().unwrap();
    let settled_at: String = db
        .query_row(
            "SELECT settled_at FROM payments WHERE id = 'pay-credit'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        settled_at, "2026-01-02T00:00:00.000Z",
        "a replay must keep the time the credit was actually cleared"
    );
}

// ── T10 · the six scoped reads that resolved a session and ignored it ─────
//
// `get_receipt_settings_scoped`, `get_store_settings_scoped`,
// `get_credit_settings_scoped`, `get_hardware_settings_scoped`,
// `get_setting_scoped` and `list_credit_sales_scoped` each did
// `let (_session, …) = state.resolve_scope(&session_token)?` — the underscore is
// the finding — and went to the database. Every one of their
// `kasirmu_bridge::settings` twins gates: five on `settings:read`, and
// `list_credit_sales_scoped` on `sales:view` (`crates/kasirmu-bridge/src/settings.rs:267`,
// under an "F-017" comment that even records the exception: "This one keeps
// sales:view, not settings:read — verbatim from the shell"). All six were already
// on this shell's debt ledger as `resolves_session_names_no_permission`, which is
// another way of noting that the ledger describes the hole and nothing closed it.
//
// These cases pin the SPLIT, not a blanket block, because a blanket block would be
// wrong: `role-staff` holds `sales:view` and no `settings:*` key at all
// (`platform/core/src/rbac_presets.rs:136-159`), so a cashier listing the store's
// credit sales is authorized behavior while reading receipt formatting is not. The
// session below therefore uses a hand-made role carrying exactly `["sales:view"]`
// — so what decides each outcome is the grant, provable from the role row, rather
// than a role name this file happens to like.

/// An app with one session whose role holds exactly `sales:view` — enough for the
/// credit-sale list, not enough for any of the five settings reads. The store
/// databases live in the temp dir `store_state` creates, matching this file's
/// existing tests.
fn one_grant_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-view-only', 'View Only', 'holds sales:view and nothing else',
                 '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-view-only', 'viewonly', 'hash', 'View Only', 'role-view-only', 1,
                 '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let state = store_state(conn);
    state.session_store.write().unwrap().insert(
        "view-only-token".into(),
        SessionContext::new(
            "user-view-only".into(),
            "role-view-only".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

/// The five settings reads the bridge gates on `settings:read`.
#[tokio::test]
async fn scoped_settings_reads_deny_a_session_without_settings_read() {
    let app = one_grant_app();

    for (label, result) in [
        (
            "get_receipt_settings_scoped",
            matches!(
                get_receipt_settings_scoped("view-only-token".into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
        ),
        (
            "get_store_settings_scoped",
            matches!(
                get_store_settings_scoped("view-only-token".into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
        ),
        (
            "get_credit_settings_scoped",
            matches!(
                get_credit_settings_scoped("view-only-token".into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
        ),
        (
            "get_hardware_settings_scoped",
            matches!(
                get_hardware_settings_scoped("view-only-token".into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
        ),
        (
            "get_setting_scoped",
            matches!(
                get_setting_scoped("view-only-token".into(), "store.name".into(), app.state())
                    .await,
                Err(AppError::PermissionDenied(_))
            ),
        ),
    ] {
        assert!(
            result,
            "{label} must refuse a session holding only sales:view"
        );
    }
}

/// The sixth is the exception the bridge documents, and it must stay open: this
/// session holds `sales:view`, so the credit-sale list has to reach its body.
/// Without this case, tightening the five into a block on everything settings-ish
/// would still pass the file above.
#[tokio::test]
async fn scoped_credit_sale_list_stays_open_to_a_session_with_sales_view() {
    let app = one_grant_app();

    let result = list_credit_sales_scoped("view-only-token".into(), app.state()).await;
    assert!(
        !matches!(result, Err(AppError::PermissionDenied(_))),
        "list_credit_sales_scoped gates on sales:view, which this session holds; \
         got {result:?}"
    );
    assert!(
        result.is_ok(),
        "an empty store should answer with an empty list"
    );
    assert_eq!(result.unwrap().len(), 0);
}

/// All six reach their bodies for a session that holds everything. Same shape as
/// the denial cases, and the pair is what makes either one meaningful: the denial
/// cannot be vacuous because the owner gets through, and the owner case cannot be
/// vacuous because the restricted session is refused.
#[tokio::test]
async fn scoped_settings_reads_reach_their_bodies_for_an_owner() {
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let app = owner_app(store_state(conn));

    assert!(
        get_receipt_settings_scoped("owner-token".into(), app.state())
            .await
            .is_ok()
    );
    assert!(
        get_store_settings_scoped("owner-token".into(), app.state())
            .await
            .is_ok()
    );
    assert!(
        get_credit_settings_scoped("owner-token".into(), app.state())
            .await
            .is_ok()
    );
    assert!(
        get_hardware_settings_scoped("owner-token".into(), app.state())
            .await
            .is_ok()
    );
    assert!(!matches!(
        get_setting_scoped("owner-token".into(), "store.name".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(
        list_credit_sales_scoped("owner-token".into(), app.state())
            .await
            .is_ok()
    );
}

// ── T11: a hard-coded updater actor cannot write settings ─────────────────
//
// HISTORICAL: `system_updater` used to be the actor UpdateBanner passed to the
// unscoped setSetting in a pre-login settings write; that production call site is
// gone (updater settings now live in localStorage via updater-manifest.ts and the
// tablet writes through its scaffolded commands). The test keeps the actor as a
// standing guard: a hard-coded actor that names no user must not be able to write
// settings. `system_updater` occurs in this file only.
//
// And the command is not decorative about its `user_id`.
// `kasirmu_bridge::settings::set_setting` runs
// `ctx.require_permission_for_user(&store, user_id, SETTINGS_EDIT)?` at
// `crates/kasirmu-bridge/src/settings.rs:843`, which reaches
// `Store::require_permission` → `assignment_for_user(user_id)?`
// (`crates/kasirmu-core/src/db/staff.rs:220`) — so an id that resolves to no user is
// an error before `run_set_setting` is ever called.
//
// The read-back goes through `get_setting`, the same layer the write targets, so
// this does not encode any assumption about table or column names.

// ── Divergence pins before settings deletion ─────────────────────────────
// Each asserts the bridge behaviour the tablet fork lacks; written against
// the tablet-native bodies first, where they fail.

#[test]
fn pin_hardware_settings_dto_carries_every_renderer_key() {
    // ui/src/api/settings.ts HardwareSettingsDto declares fifteen keys; the
    // tablet DTO carried five, so a save silently dropped scale, kitchen
    // printer, sound and dark-mode values the card sent.
    let payload = serde_json::json!({
        "printerConnection": "usb",
        "printerDevicePath": "/dev/usb/lp0",
        "printerPaperSize": "80mm",
        "scannerDeviceId": "scanner-01",
        "scannerInputMode": "keyboard",
        "scaleConnection": "serial",
        "scaleDevicePath": "/dev/ttyS1",
        "scaleBaudRate": 9600,
        "scaleZeroOnBoot": true,
        "kitchenPrinterConnection": "network",
        "kitchenPrinterDevicePath": "192.168.1.50",
        "schemaVersion": 1,
        "soundVolume": 55,
        "darkMode": true,
        "scaleAutoZero": true
    });
    let dto: HardwareSettingsDto = serde_json::from_value(payload).unwrap();
    let back = serde_json::to_value(&dto).unwrap();
    assert_eq!(back["scaleConnection"], "serial");
    assert_eq!(back["kitchenPrinterDevicePath"], "192.168.1.50");
    assert_eq!(back["soundVolume"], 55);
    assert_eq!(back["darkMode"].as_bool(), Some(true));
    assert_eq!(back["scaleAutoZero"].as_bool(), Some(true));
}

#[tokio::test]
async fn pin_set_credit_settings_scoped_refuses_a_negative_ceiling() {
    // CREDIT-CEILING-NEGATIVE-01: checkout enforces the ceiling only when
    // max_limit_minor > 0, so a negative value disables the control while
    // the screen shows it as a saved limit. The bridge door refuses it.
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let app = owner_app(store_state(conn));
    let err = set_credit_settings_scoped(
        "owner-token".into(),
        CreditSettingsDto {
            enabled: true,
            reminder_interval_hours: 24,
            max_limit_minor: -1,
        },
        app.state(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(err, AppError::Invalid(_)),
        "negative ceiling refused as Invalid, got {err:?}"
    );
}

/// Security pin: the caller-named-user set_setting door must not be
/// registered; set_setting_scoped derives the actor from the session.
#[test]
fn unscoped_set_setting_is_not_registered() {
    let builder = include_str!("../app_builder.rs");
    assert!(
        !builder.contains("commands::settings::set_setting,"),
        "set_setting trusts a caller-supplied user_id; use set_setting_scoped"
    );
}

/// A relative database directory must refuse the hardware-settings
/// doors: the base dir feeds `terminal_profiles/<id>.json`, which the
/// bridge reads as a one-time seed into the authoritative DB row and
/// writes back as the JSON fallback. A bare `kasir.db` (parent `""`),
/// `./kasir.db`, or the old `"."` fallback would read/write that file
/// relative to the launch CWD, so a planted profile there could
/// redirect receipts -- the same door `hardware_profile_base_dir`
/// already closes for bootstrap registration. Production db_path is
/// built from the app data dir and guarded absolute at boot, so a
/// relative parent means resolution already went wrong.
#[tokio::test]
async fn hardware_settings_refuse_a_relative_database_directory() {
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let mut state = store_state(conn);
    state.db_path = "kasir.db".into();
    let app = owner_app(state);
    let err = get_hardware_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, AppError::Internal(msg) if msg.contains("absolute")),
        "relative database directory must refuse naming the cause, got {err:?}"
    );
}

/// The pure resolver behind both hardware doors: every non-absolute
/// parent refuses, an absolute parent passes through unchanged.
#[test]
fn hardware_base_dir_refuses_non_absolute_parents() {
    for db_path in [
        "kasir.db",
        "./kasir.db",
        "../kasir.db",
        "data/kasir.db",
        ":memory:",
        "/",
    ] {
        let err = super::hardware_base_dir(std::path::Path::new(db_path))
            .expect_err("a non-absolute database directory must refuse");
        assert!(
            matches!(&err, AppError::Internal(msg) if msg.contains("absolute")),
            "refusal for {db_path:?} must name the cause, got {err:?}"
        );
    }
    assert_eq!(
        super::hardware_base_dir(std::path::Path::new("/data/app/kasir.db")).unwrap(),
        std::path::PathBuf::from("/data/app")
    );
}

/// Tablet twin of the desktop live-reload pin: disabling the main printer
/// through the real command unbinds it and its companion drawer without a
/// restart, and the kitchen binding survives.
#[tokio::test]
async fn disabling_a_printer_unbinds_it_live_on_tablet() {
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let app = owner_app(store_state(conn));

    let mut hardware = get_hardware_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    hardware.printer_connection = "network".into();
    hardware.printer_device_path = "192.0.2.10:9100".into();
    hardware.kitchen_printer_connection = "network".into();
    hardware.kitchen_printer_device_path = "192.0.2.11:9100".into();
    set_hardware_settings_scoped("owner-token".into(), hardware.clone(), app.state())
        .await
        .unwrap();
    let registry = app.state::<AppState>().registry.clone();
    assert!(registry.printer("default").await.is_some());
    assert!(registry.cash_drawer("default").await.is_some());
    assert!(registry.printer("kitchen").await.is_some());

    hardware.printer_connection = "disabled".into();
    set_hardware_settings_scoped("owner-token".into(), hardware, app.state())
        .await
        .unwrap();
    assert!(
        registry.printer("default").await.is_none(),
        "a disabled printer must not stay bound until restart"
    );
    assert!(
        registry.cash_drawer("default").await.is_none(),
        "the companion drawer kick unbinds with its printer"
    );
    assert!(
        registry.printer("kitchen").await.is_some(),
        "disabling the main printer must not unbind the kitchen printer"
    );
}

/// The refusal half of the live-reload arm, plus which printer is
/// bound: the disable pin above asserts only that *a* printer is
/// bound, so a reload that kept the first binding forever -- or one
/// that ran before the bridge call's `?` -- would leave it green.
/// The reload sits after the accepted write, so a caller whose
/// session does not resolve must not repoint the tablet's printer
/// (and its companion drawer) at an address of their choosing by
/// handing the command a profile it then refuses to persist; and an
/// accepted repoint must overwrite the previous binding, read back
/// by address (`device_info().serial`), not mere presence. Desktop
/// twin: `hardware_live_reload_registers_only_on_an_accepted_write`.
#[tokio::test]
async fn refused_hardware_write_does_not_repoint_the_live_printer() {
    let conn = migrations::fresh_db();
    seed_owner_user(&conn);
    let app = owner_app(store_state(conn));
    let registry = app.state::<AppState>().registry.clone();
    let bound_serial = |registry: std::sync::Arc<kasirmu_hal::DriverRegistry>| async move {
        registry
            .printer("default")
            .await
            .map(|printer| printer.device_info().serial)
    };

    let mut hardware = get_hardware_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    hardware.printer_connection = "network".into();
    hardware.printer_device_path = "192.0.2.10:9100".into();
    set_hardware_settings_scoped("owner-token".into(), hardware.clone(), app.state())
        .await
        .unwrap();
    assert_eq!(
        bound_serial(registry.clone()).await.as_deref(),
        Some("192.0.2.10:9100"),
        "premise: the accepted write binds the configured printer"
    );

    let mut hostile = hardware.clone();
    hostile.printer_device_path = "192.0.2.99:9100".into();
    assert!(
        set_hardware_settings_scoped("bogus-token".into(), hostile, app.state())
            .await
            .is_err(),
        "an unresolvable session must refuse the write"
    );
    assert_eq!(
        bound_serial(registry.clone()).await.as_deref(),
        Some("192.0.2.10:9100"),
        "a refused write must leave the bound printer where it was"
    );
    assert!(
        registry.cash_drawer("default").await.is_some(),
        "a refused write must not unbind the companion drawer either"
    );

    hardware.printer_device_path = "192.0.2.12:9100".into();
    set_hardware_settings_scoped("owner-token".into(), hardware, app.state())
        .await
        .unwrap();
    assert_eq!(
        bound_serial(registry).await.as_deref(),
        Some("192.0.2.12:9100"),
        "an accepted repoint must overwrite the previous binding"
    );
}

// ── Scoped receipt / store / gateway / deployment doors ─────────
//
// These five doors measured dark while the helper funnels above were well
// covered: the suite drove run_set_setting and run_get_receipt_settings but
// never crossed a #[tauri::command]. Each door is four lines of session +
// permission plumbing, so the gate is the whole assertion.

/// Owner + staff on one store, so the settings:edit / settings:read gates have
/// both a holder and a refusal in the same fixture.
fn scoped_settings_app() -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    {
        kasirmu_core::Store::new(&conn)
            .seed_default_roles()
            .unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('cashier-owner', 'cashier-owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('cashier-staff', 'cashier-staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp_dir.path().to_path_buf(), kasirmu_core::migrations::ALL);
    seed_session(&mut state, "owner-token", "store-a", "cashier-owner");
    seed_session(&mut state, "staff-token", "store-a", "cashier-staff");
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, temp_dir)
}

fn receipt_args() -> ReceiptSettingsDto {
    ReceiptSettingsDto {
        show_currency: false,
        decimal_separator: "comma".into(),
        show_tax: false,
        footer: "Danke".into(),
        paper_width: "narrow".into(),
        show_table_number: true,
        margin_top: 7,
        margin_bottom: 8,
        margin_left: 9,
        margin_right: 10,
        tax_rounding_mode: Some("truncate".into()),
    }
}

#[tokio::test]
async fn scoped_receipt_settings_roundtrip_and_gates() {
    let (app, _dir) = scoped_settings_app();

    set_receipt_settings_scoped("owner-token".into(), receipt_args(), app.state())
        .await
        .unwrap();
    let read = get_receipt_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.footer, "Danke");
    assert_eq!(read.paper_width, "narrow");
    assert_eq!(read.decimal_separator, "comma");
    assert!(
        !read.show_currency,
        "the write is the whole struct, not a delta"
    );
    assert_eq!((read.margin_top, read.margin_bottom), (7, 8));
    assert_eq!((read.margin_left, read.margin_right), (9, 10));
    assert_eq!(
        read.tax_rounding_mode.as_deref(),
        Some("truncate"),
        "an explicit rounding mode is stored as written"
    );

    // role-staff holds sales:view/sales:process only: the write needs
    // settings:edit and the read needs settings:read.
    let refused =
        set_receipt_settings_scoped("staff-token".into(), receipt_args(), app.state()).await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    let refused_read = get_receipt_settings_scoped("staff-token".into(), app.state()).await;
    assert!(matches!(refused_read, Err(AppError::PermissionDenied(_))));
    let ghost = get_receipt_settings_scoped("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)));
}

#[tokio::test]
async fn scoped_store_settings_roundtrip_and_gates() {
    let (app, _dir) = scoped_settings_app();

    set_store_settings_scoped(
        "owner-token".into(),
        StoreSettingsDto {
            name: "Warung Uji".into(),
            address: "12 Jalan Satu".into(),
            tax_id: "TAX-9".into(),
            currency: "MYR".into(),
            branch: "Branch B".into(),
            logo: String::default(),
            thousands_separator: Some("dot".into()),
        },
        app.state(),
    )
    .await
    .unwrap();

    let read = get_store_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.name, "Warung Uji");
    assert_eq!(read.currency, "MYR");
    assert_eq!(read.branch, "Branch B");
    // STORE-SEPARATOR-UNPERSISTED-01 (found 2026-12-31): the read path projects
    // currency.thousands_separator, but run_set_store_settings never writes it,
    // so a Some("dot") on the wire is silently dropped and the read answers the
    // stored default. Pinned as-is: flipping this assertion is the fix, and the
    // finding is recorded in the campaign doc rather than repaired inside a
    // coverage slice (the write path is shared by both shells and changes what
    // printed receipts group by).
    assert_eq!(
        read.thousands_separator.as_deref(),
        Some("comma"),
        "the separator field is READ-ONLY today: the write path drops it"
    );
    // Isolate the read path from the write path: storing the key directly is
    // reflected, so the omission is the door's, not the projection's.
    {
        // The projection reads the SESSION STORE db, not the global one, so the
        // direct write has to land where the door reads.
        let state = app.state::<AppState>();
        let store = state.db_manager.open_store("store-a").unwrap();
        let conn = store.lock().unwrap();
        kasirmu_core::Settings::set_currency_thousands_separator(&conn, "dot").unwrap();
    }
    let projected = get_store_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        projected.thousands_separator.as_deref(),
        Some("dot"),
        "the projection honours the stored key; only the door forgets to write it"
    );

    let refused = set_store_settings_scoped(
        "staff-token".into(),
        StoreSettingsDto {
            name: "Nope".into(),
            address: String::default(),
            tax_id: String::default(),
            currency: "IDR".into(),
            branch: String::default(),
            logo: String::default(),
            thousands_separator: None,
        },
        app.state(),
    )
    .await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    let unchanged = get_store_settings_scoped("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        unchanged.name, "Warung Uji",
        "a refused write changes nothing"
    );
}

#[tokio::test]
async fn gateway_status_reports_configured_from_the_stored_credentials() {
    let (app, _dir) = scoped_settings_app();

    let before = gateway_status(app.state()).await.unwrap();
    assert_eq!(before.len(), 3);
    assert!(
        before
            .iter()
            .all(|entry| !entry.configured && !entry.online),
        "a fresh install has no gateway credentials: {before:?}"
    );
    let names: Vec<&str> = before.iter().map(|entry| entry.name.as_str()).collect();
    assert_eq!(names, ["Stripe", "Square", "QRIS (Midtrans)"]);

    {
        let state = app.state::<AppState>();
        let db = state.db.lock().await;
        kasirmu_core::Settings::set(&db, "stripe.api_key", "sk_test_123").unwrap();
        // Whitespace is not a credential: the door trims before deciding.
        kasirmu_core::Settings::set(&db, "square.api_key", "   ").unwrap();
    }

    let after = gateway_status(app.state()).await.unwrap();
    assert!(after[0].configured && after[0].online);
    assert!(
        !after[1].configured,
        "a whitespace-only value must not read as configured"
    );
    assert!(!after[2].configured);
}

#[tokio::test]
async fn scoped_setting_write_then_read_roundtrip_and_gates() {
    let (app, _dir) = scoped_settings_app();

    set_setting_scoped(
        "owner-token".into(),
        "receipt.footer".into(),
        "Line A".into(),
        app.state(),
    )
    .await
    .unwrap();
    let read = get_setting_scoped("owner-token".into(), "receipt.footer".into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.as_deref(), Some("Line A"));
    let missing = get_setting_scoped("owner-token".into(), "receipt.nope".into(), app.state())
        .await
        .unwrap();
    assert_eq!(missing, None, "an unwritten key reads as absent, not empty");

    let refused_write = set_setting_scoped(
        "staff-token".into(),
        "receipt.footer".into(),
        "Hijacked".into(),
        app.state(),
    )
    .await;
    assert!(matches!(refused_write, Err(AppError::PermissionDenied(_))));
    let refused_read =
        get_setting_scoped("staff-token".into(), "receipt.footer".into(), app.state()).await;
    assert!(matches!(refused_read, Err(AppError::PermissionDenied(_))));
    let ghost = set_setting_scoped(
        "ghost".into(),
        "receipt.footer".into(),
        "x".into(),
        app.state(),
    )
    .await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)));

    let unchanged = get_setting_scoped("owner-token".into(), "receipt.footer".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        unchanged.as_deref(),
        Some("Line A"),
        "a refused write changes nothing"
    );
}

#[tokio::test]
async fn deployment_info_needs_settings_read() {
    let (app, _dir) = scoped_settings_app();

    let owner = get_deployment_info("owner-token".into(), app.state())
        .await
        .unwrap();
    assert_eq!(
        owner.app_version,
        env!("CARGO_PKG_VERSION"),
        "the door reports the running build, not a hardcoded release line"
    );
    let refused = get_deployment_info("staff-token".into(), app.state()).await;
    assert!(matches!(refused, Err(AppError::PermissionDenied(_))));
    let ghost = get_deployment_info("ghost".into(), app.state()).await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)));
}
