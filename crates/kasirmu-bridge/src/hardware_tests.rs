//! Hardware command unit tests (Wave-D test relocation: moved out of
//! `apps/desktop-client/src/commands/hardware_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `hardware.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs and the scanner-preference helper
//! directly. The desktop tests were pure DTO/serde/plain-fn assertions with
//! no `AppState` coupling, so the bodies port verbatim; the scanner
//! fail-closed test below additionally pins the Wave-D Option A rule that a
//! `None` event sink must refuse to start a scanner.
use super::*;
use crate::testing::TestBridge;

#[test]
fn print_receipt_args_deserialise() {
    let json = r#"{"body":"COFFEE\n3.50\n"}"#;
    let args: PrintReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.body.lines().count(), 2);
}

#[test]
fn money_dto_to_money() {
    let dto = MoneyDto {
        minor_units: 1550,
        currency: "USD".into(),
    };
    let m = dto.to_money().unwrap();
    assert_eq!(m.minor_units, 1550);
}

#[test]
fn money_dto_invalid_currency() {
    let dto = MoneyDto {
        minor_units: 100,
        currency: "INVALID".into(),
    };
    assert!(dto.to_money().is_err());
}

#[test]
fn print_sales_receipt_args_deserialise() {
    let json = r#"{
        "date": "01 Jan 2026",
        "receiptNumber": "REC-001",
        "items": [
            {
                "name": "Coffee",
                "quantity": 1,
                "unitPrice": { "minor_units": 350, "currency": "USD" },
                "totalPrice": { "minor_units": 350, "currency": "USD" }
            }
        ],
        "subtotal": { "minor_units": 350, "currency": "USD" },
        "total": { "minor_units": 350, "currency": "USD" },
        "payments": [
            {
                "method": "CASH",
                "amount": { "minor_units": 500, "currency": "USD" },
                "change": { "minor_units": 150, "currency": "USD" }
            }
        ]
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.date, "01 Jan 2026");
    assert_eq!(args.items.len(), 1);
    assert_eq!(args.payments.len(), 1);
}

#[test]
fn print_sales_receipt_args_deserialise_camel_case() {
    let json = r#"{
        "date": "01 Jan 2026",
        "receiptNumber": "REC-001",
        "items": [
            {
                "name": "Coffee",
                "quantity": 1,
                "unitPrice": { "minorUnits": 350, "currency": "USD" },
                "totalPrice": { "minorUnits": 350, "currency": "USD" }
            }
        ],
        "subtotal": { "minorUnits": 350, "currency": "USD" },
        "total": { "minorUnits": 350, "currency": "USD" },
        "payments": [
            {
                "method": "CASH",
                "amount": { "minorUnits": 500, "currency": "USD" },
                "change": { "minorUnits": 150, "currency": "USD" }
            }
        ]
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.date, "01 Jan 2026");
    assert_eq!(args.items.len(), 1);
    assert_eq!(args.items[0].unit_price.minor_units, 350);
    assert_eq!(args.subtotal.minor_units, 350);
    assert_eq!(args.total.minor_units, 350);
    assert_eq!(args.payments[0].amount.minor_units, 500);
}

#[test]
fn print_sales_receipt_args_accept_legacy_statutory_rounding_key() {
    // Phase 0 7B: print args no longer declare a statutory rounding mode
    // (no total was ever rounded by one), but a legacy client still
    // sending `statutoryRounding` must deserialize and keep its total.
    let json = r#"{
        "date": "01 Jan 2026",
        "receiptNumber": "REC-001",
        "items": [],
        "subtotal": { "minorUnits": 351, "currency": "USD" },
        "total": { "minorUnits": 351, "currency": "USD" },
        "payments": [],
        "statutoryRounding": "truncate"
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.total.minor_units, 351);
}

#[test]
fn line_item_dto_deserialise_with_note() {
    let json = r#"{
        "name": "Nasi Goreng Spesial",
        "quantity": 1,
        "unitPrice": { "minor_units": 35000, "currency": "IDR" },
        "totalPrice": { "minor_units": 35000, "currency": "IDR" },
        "note": "pedas"
    }"#;
    let item: LineItemDto = serde_json::from_str(json).unwrap();
    assert_eq!(item.note.as_deref(), Some("pedas"));
}

// -- DTO struct tests --

#[test]
fn open_cash_drawer_args_default_device() {
    let json = r#"{}"#;
    let args: OpenCashDrawerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.device_id, None);
}

#[test]
fn open_cash_drawer_args_with_device() {
    let json = r#"{"device_id":"drawer-1"}"#;
    let args: OpenCashDrawerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.device_id.as_deref(), Some("drawer-1"));
}

#[test]
fn open_cash_drawer_args_debug() {
    let args = OpenCashDrawerArgs {
        device_id: Some("d".into()),
    };
    let d = format!("{args:?}");
    assert!(d.contains('d'));
}

#[test]
fn open_cash_drawer_result_serialize() {
    let result = OpenCashDrawerResult { opened: true };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["opened"].as_bool(), Some(true));
}

#[test]
fn print_receipt_result_serialize() {
    let result = PrintReceiptResult { printed_lines: 42 };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["printed_lines"], 42);
}

#[test]
fn scanner_info_serialize() {
    let info = ScannerInfo {
        id: "scanner-1".into(),
    };
    let json = serde_json::to_value(&info).unwrap();
    assert_eq!(json["id"], "scanner-1");
}

#[test]
fn scanner_info_debug() {
    let info = ScannerInfo { id: "s".into() };
    let d = format!("{info:?}");
    assert!(d.contains('s'));
}

#[test]
fn display_show_args_deserialize() {
    let json = r##"{"display_id":"d1","line1":"Welcome","line2":"Customer"}"##;
    let args: DisplayShowArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.line1, "Welcome");
    assert_eq!(args.line2, "Customer");
}

#[test]
fn display_show_args_debug() {
    let args = DisplayShowArgs {
        display_id: "d".into(),
        line1: "L1".into(),
        line2: "L2".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("L1"));
}

#[test]
fn print_receipt_args_deserialize() {
    let json = r#"{"body":"Hello\nWorld"}"#;
    let args: PrintReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.body.lines().count(), 2);
}

#[test]
fn print_receipt_args_debug() {
    let args = PrintReceiptArgs {
        body: "test".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("test"));
}

#[test]
fn line_item_dto_deserialize() {
    let json = r#"{"name":"Coffee","quantity":2,"unitPrice":{"minor_units":350,"currency":"USD"},"totalPrice":{"minor_units":700,"currency":"USD"}}"#;
    let item: LineItemDto = serde_json::from_str(json).unwrap();
    assert_eq!(item.name, "Coffee");
    assert_eq!(item.quantity, 2);
    assert!(item.tax_amount.is_none());
}

#[test]
fn payment_dto_deserialize() {
    let json = r#"{"method":"CASH","amount":{"minor_units":500,"currency":"USD"},"change":{"minor_units":150,"currency":"USD"}}"#;
    let p: PaymentDto = serde_json::from_str(json).unwrap();
    assert_eq!(p.method, "CASH");
    assert!(p.change.is_some());
}

// ── scanner preference ───────────────────────────────────────────────

fn ids(list: &[&str]) -> Vec<ScannerInfo> {
    list.iter()
        .map(|id| ScannerInfo { id: (*id).into() })
        .collect()
}

fn ordered(scanners: &[ScannerInfo]) -> Vec<&str> {
    scanners.iter().map(|s| s.id.as_str()).collect()
}

#[test]
fn the_saved_scanner_is_moved_to_the_front_for_the_autodetect() {
    // useBarcodeScanner.ts takes scanners[0]; this is the only place the
    // saved scanner_device_id can influence which device that is.
    let got = prefer_first(ids(&["scanner:a", "scanner:b", "scanner:c"]), "scanner:c");
    assert_eq!(ordered(&got), ["scanner:c", "scanner:a", "scanner:b"]);
}

#[test]
fn moving_the_preferred_scanner_keeps_the_rest_in_order() {
    // A swap would leave the tail unordered, so the second device would
    // depend on where the preferred one happened to sit.
    let got = prefer_first(ids(&["a", "b", "c", "d"]), "c");
    assert_eq!(ordered(&got), ["c", "a", "b", "d"]);
}

#[test]
fn an_unset_preference_leaves_discovery_order_alone() {
    // Settings::get_scanner_device_id returns "" when never written, which
    // is every install that has not been through a wizard.
    let got = prefer_first(ids(&["b", "a"]), "");
    assert_eq!(ordered(&got), ["b", "a"]);
}

#[test]
fn a_preference_naming_an_absent_scanner_changes_nothing() {
    // The saved id may point at a device that has since been unplugged;
    // that must not empty the list or invent an entry.
    let got = prefer_first(ids(&["a", "b"]), "scanner:gone");
    assert_eq!(ordered(&got), ["a", "b"]);
}

#[test]
fn preference_survives_an_empty_registry() {
    assert!(prefer_first(vec![], "a").is_empty());
}

// ── ids_for_mode ────────────────────────────────────────────────────

fn ids_of(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| (*s).to_string()).collect()
}

#[test]
fn keyboard_mode_offers_no_scanner_at_all() {
    // A keyboard-wedge scanner types into the focused field and sends
    // Enter; there is no port for HAL to open. Offering one anyway is how
    // a wedge terminal came to open COM7 and report a scanner failure.
    let got = crate::hardware::ids_for_mode(
        ids_of(&["scanner:usb:1", "scanner:serial:COM7"]),
        "keyboard",
    );
    assert!(got.is_empty(), "{got:?} must be empty in keyboard mode");
}

#[test]
fn a_disabled_scanner_offers_nothing() {
    // "none" is the explicit off switch added alongside the mode select.
    let got = crate::hardware::ids_for_mode(ids_of(&["scanner:usb:1"]), "none");
    assert_eq!(got, [] as [std::string::String; 0]);
}

#[test]
fn serial_mode_offers_only_port_backed_scanners() {
    let got = crate::hardware::ids_for_mode(
        ids_of(&["scanner:usb:1", "scanner:serial:COM7", "scanner:bt:COM9"]),
        "serial",
    );
    // Filtering preserves the list's order, which is the family-ranked
    // order from the registry — it does not re-sort.
    assert_eq!(got, ids_of(&["scanner:serial:COM7", "scanner:bt:COM9"]));
}

// -- a scanner preference that cannot be read is not an unconfigured terminal --

/// `scanner_prefs` returned a bare `(String, String)` and folded all three of
/// its reads into defaults: a FAILED `hardware_profiles` query fell through via
/// `.ok()`, and both legacy keys via `unwrap_or_default()`. An unreadable
/// `settings` table therefore produced `("", "")` -- byte-identical to a
/// terminal that was never configured. The saved Device ID stopped being
/// fronted, and an empty mode falls to the `_ => ids` arm of `ids_for_mode`, so
/// a `keyboard`-wedge terminal would open COM ports and a serial-only one would
/// be handed a HID device.
///
/// The pin makes `settings` PRESENT but unreadable (BLOB `value`) and asserts
/// the read refuses instead of answering "nothing saved". No profile row exists
/// for the terminal, so the legacy branch is the one exercised.
#[test]
fn an_unreadable_settings_table_is_not_an_unconfigured_terminal() {
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory settings db");
    conn.execute_batch(
        "CREATE TABLE hardware_profiles (terminal_id TEXT PRIMARY KEY, profile_json TEXT NOT NULL); \
         CREATE TABLE settings (key TEXT PRIMARY KEY, value BLOB NOT NULL, \
                                 updated_at TEXT NOT NULL DEFAULT ''); \
         INSERT INTO settings (key, value) VALUES ('scanner.device_id', x'80');",
    )
    .expect("building the settings tables");

    let err = scanner_prefs(&conn, "term-1")
        .expect_err("an unreadable settings table must not read as no preference");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "expected the read failure to surface, got {err:?}"
    );
}

#[test]
fn a_missing_profile_row_falls_through_to_the_legacy_keys() {
    // The ONE legitimate absence: no profile row yet. It must not error, and it
    // must still resolve the legacy keys.
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory settings db");
    conn.execute_batch(
        "CREATE TABLE hardware_profiles (terminal_id TEXT PRIMARY KEY, profile_json TEXT NOT NULL); \
         CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL, \
                                 updated_at TEXT NOT NULL DEFAULT ''); \
         INSERT INTO settings (key, value) VALUES ('scanner.device_id', 'scanner:usb:abc');",
    )
    .expect("building the settings tables");

    let (preferred, mode) = scanner_prefs(&conn, "term-1").expect("absence must not error");
    assert_eq!(preferred, "scanner:usb:abc");
    // The getter's own documented default for an ABSENT key is "auto"
    // (platform/core/src/settings/typed.rs:523), which is what makes the outer
    // `unwrap_or_default()` the old code carried doubly wrong: it could only
    // fire on an error, and it would have replaced that documented default with
    // an empty string.
    assert_eq!(mode, "auto");
}

// -- receipt config: a failed legacy footer read must not read as "no footer" --

/// `read_receipt_config_for_scope` resolves the footer from three layers, the
/// legacy `settings` key last. That read used to be wrapped in `.ok()`, so a
/// real failure (a locked or corrupt `settings` table) became `None` -- the
/// same value an operator sees when they configured no footer at all. The
/// receipt then printed with the configured footer missing and nothing said so.
///
/// The pin makes `settings` PRESENT but unreadable (its `value` column is a
/// BLOB, so every `row.get::<_, String>(0)` fails), then asserts the config
/// builder REFUSES rather than returning a footer-less config. Every other
/// settings read in the same function already propagates, which is why `?`
/// here is consistency rather than a new policy.
#[test]
fn a_failed_legacy_footer_read_refuses_instead_of_printing_without_a_footer() {
    // A provisioned store db: the resolver reads `locations` and the scoped
    // `receipt_formats` rows before it ever reaches the legacy key, so an
    // empty in-memory db would fail earlier for the wrong reason.
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    platform_core::settings::Settings::set(&guard, "receipt.footer", "Thank you")
        .expect("seeding the legacy footer");

    let _ = read_receipt_config_for_scope(&guard, None)
        .expect("a readable settings table must resolve a config");

    // Rebuild `settings` with the value stored as a BLOB. Every read in this
    // path does `row.get::<_, String>(0)`, which fails on a blob, so the
    // settings layer is PRESENT but unreadable -- exactly the locked/corrupt
    // case the swallow used to absorb. Rows the resolver only probes with
    // `is_ok_and(..)` still answer falsy, so control reaches the footer chain.
    guard
        .execute_batch(
            "DROP TABLE settings; \
         CREATE TABLE settings (key TEXT PRIMARY KEY, value BLOB NOT NULL, \
                                     updated_at TEXT NOT NULL DEFAULT ''); \
         INSERT INTO settings (key, value) VALUES ('receipt.footer', x'80');",
        )
        .expect("rebuilding settings with an unreadable value");

    let err = read_receipt_config_for_scope(&guard, None).unwrap_err();
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "a failed footer read must surface as a Core error, not a config whose footer silently vanished; got {err:?}"
    );
}

#[test]
fn auto_and_unset_modes_offer_everything() {
    // A profile predating the mode field reads as "", which must behave
    // like auto rather than silently disabling the scanner.
    for mode in ["auto", "", "AUTO", " something-else "] {
        let got =
            crate::hardware::ids_for_mode(ids_of(&["scanner:usb:1", "scanner:serial:COM7"]), mode);
        assert_eq!(
            got,
            ids_of(&["scanner:usb:1", "scanner:serial:COM7"]),
            "mode {mode:?} must not narrow the list"
        );
    }
}

#[tokio::test]
async fn starting_a_scanner_without_an_event_sink_fails_closed() {
    // Wave-D Option A: the shell emits barcode:* through the injected sink;
    // headless (None) must refuse to start rather than scan silently.
    let bridge = TestBridge::new();
    bridge
        .registry()
        .register_scanner(
            "scanner-1",
            std::sync::Arc::new(kasirmu_hal::drivers::mock::MockBarcodeScanner::default()),
        )
        .await;
    seed_session(&bridge, "tok");
    let ctx = bridge.ctx();
    let err = crate::hardware::start_scanner_scoped(&ctx, "scanner-1", "tok")
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Internal(m) if m == "AppHandle unavailable"));
}

#[tokio::test]
async fn open_cash_drawer_scoped_resolves_companion_drawer_when_default() {
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::PAYMENTS_CASH)
        .await;

    let companion = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("drawer:kick:default", companion.clone())
        .await;

    let ctx = bridge.ctx();
    let res = crate::hardware::open_cash_drawer_scoped(
        &ctx,
        OpenCashDrawerArgs { device_id: None },
        &token,
    )
    .await;

    assert!(res.is_ok());
    assert_eq!(
        companion
            .open_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

/// A sales receipt whose caller-supplied payments claim a cash tender.
/// The payments array is operator input, not proof of a recorded sale,
/// so it must never by itself authorise opening the cash drawer.
fn cash_sales_receipt_args() -> PrintSalesReceiptArgs {
    serde_json::from_str(
        r#"{
            "date": "01 Jan 2026",
            "receiptNumber": "REC-CASH-1",
            "items": [],
            "subtotal": { "minorUnits": 500, "currency": "USD" },
            "total": { "minorUnits": 500, "currency": "USD" },
            "payments": [
                {
                    "method": "cash",
                    "amount": { "minorUnits": 500, "currency": "USD" }
                }
            ]
        }"#,
    )
    .unwrap()
}

/// Seed a session whose role grants exactly `permissions` (the multi-grant
/// twin of `TestBridge::token_granting`, which seeds a single permission).
/// The Staff cashier flow needs `sales:process` to print at all plus
/// `payments:cash` for the advisory drawer pulse, so neither single-grant
/// fixture can express it. Rows mirror `token_granting`'s columns; the
/// session shape (store-pin / pos) matches it too.
async fn token_granting_all(bridge: &TestBridge, slug: &str, permissions: &[&str]) -> String {
    let role_id = format!("role-pin-{slug}");
    let user_id = format!("user-pin-{slug}");
    let token = format!("token-pin-{slug}");
    let stamp = "2026-07-31T00:00:00.000Z";
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![
                &role_id,
                format!("Pin {slug}"),
                format!("Seeded by token_granting_all for {permissions:?}"),
                serde_json::to_string(&permissions).unwrap(),
                stamp,
                stamp,
            ],
        )
        .expect("seed the multi-grant pin role row");
        conn.execute(
            "INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES (?1, ?2, 'hash', ?3, ?4, 1, ?5, ?5)",
            rusqlite::params![&user_id, format!("pin-{slug}"), format!("Pin user for {slug}"), &role_id, stamp],
        )
        .expect("seed the multi-grant pin user row");
    }
    bridge.sessions().write().unwrap().insert(
        token.clone(),
        kasirmu_core::session::SessionContext::new(
            user_id,
            role_id,
            "terminal-pin".into(),
            "store-pin".into(),
            "instance-pin".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    token
}

#[tokio::test]
async fn print_sales_receipt_scoped_without_payments_cash_does_not_pulse_drawer() {
    // The drawer door (`open_cash_drawer_scoped`) requires
    // `payments:cash`; printing a receipt that merely CLAIMS a cash
    // payment must not bypass that gate. Printing hard-requires
    // `sales:process` (BRIDGE-7 slice A) and the pulse stays advisory:
    // a sales-only session still prints, drawer shut.
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;

    let ctx = bridge.ctx();
    let res = print_sales_receipt_scoped(&ctx, &token, cash_sales_receipt_args())
        .await
        .unwrap();

    assert!(res.printed);
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a session without payments:cash must not pulse the drawer via receipt printing"
    );
}

#[tokio::test]
async fn print_sales_receipt_scoped_with_payments_cash_pulses_drawer() {
    // The legitimate Staff cashier flow is unchanged: a session holding
    // `sales:process` (to print) and `payments:cash` (for the pulse)
    // printing a cash receipt still pulses the drawer once.
    let bridge = TestBridge::new();
    let token = token_granting_all(
        &bridge,
        "staff-cashier",
        &[
            kasirmu_core::permissions::SALES_PROCESS,
            kasirmu_core::permissions::PAYMENTS_CASH,
        ],
    )
    .await;
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;

    let ctx = bridge.ctx();
    let res = print_sales_receipt_scoped(&ctx, &token, cash_sales_receipt_args())
        .await
        .unwrap();

    assert!(res.printed);
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

// ── receipt config: digit grouping (D6) ──────────────────────────────

/// D6: the renderer had no grouping at all, so an Indonesian receipt printed
/// `Rp15000` while the on-screen preview — which groups through
/// `Intl.NumberFormat('id-ID')` — showed `Rp 15.000`. These pin the loader's
/// three-way resolution of `currency.thousands_separator`.
#[test]
fn an_explicit_grouping_setting_is_honoured() {
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    platform_core::settings::Settings::set(
        &guard,
        platform_core::settings::keys::CURRENCY_THOUSANDS_SEPARATOR,
        "space",
    )
    .expect("seeding the separator");

    let (config, _) = read_receipt_config_for_scope(&guard, None).expect("a config");
    assert_eq!(
        config.grouping,
        receipt::ThousandSeparator::Space,
        "a store that wrote the key must get exactly what it asked for"
    );
}

/// The trap this deliberately avoids: the setting's OWN default is `"comma"`
/// (`platform/core/src/settings/typed.rs:1100`), which is English. Trusting it
/// for an unset key would print `Rp15,000` beside a preview reading
/// `Rp 15.000` — trading one divergence for another.
#[test]
fn an_unset_grouping_key_follows_the_stores_currency_not_the_settings_english_default() {
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    // A fresh store has no separator key written.
    platform_core::settings::Settings::set_default_currency(&guard, "IDR")
        .expect("seeding the currency");

    let (config, _) = read_receipt_config_for_scope(&guard, None).expect("a config");
    assert_eq!(
        config.grouping,
        receipt::ThousandSeparator::Dot,
        "an IDR store must group with dots, matching the preview; the setting's \
         own comma default would print Rp15,000 beside a Rp 15.000 preview"
    );
}

/// A non-IDR store that never wrote the key keeps the ungrouped behaviour every
/// receipt had before this field existed. This is the case that proves the
/// grouping arrival cannot restyle existing stores by itself.
#[test]
fn an_unset_grouping_key_leaves_a_non_idr_store_ungrouped() {
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    platform_core::settings::Settings::set_default_currency(&guard, "USD")
        .expect("seeding the currency");

    let (config, _) = read_receipt_config_for_scope(&guard, None).expect("a config");
    assert_eq!(config.grouping, receipt::ThousandSeparator::None);
}

/// BRIDGE-7 closure test: a session that lacks `receivables:view` must be
/// denied when it tries to print the Kasbon settlement slip (the one hardware
/// command in this module that discloses cross-customer PII).
#[tokio::test]
async fn print_kasbon_settlement_slip_requires_receivables_view() {
    use crate::error::BridgeError;
    use crate::testing::temp_conn;

    let conn = temp_conn();

    // Seed a staff user whose role does NOT grant receivables:view.
    // TestBridge seeds the same role table that BridgeCtx reads.
    let bridge = TestBridge::new().with_conn(conn);
    // Insert a session under a role that holds no permissions at all.
    bridge.sessions().write().unwrap().insert(
        "tok-no-perm".into(),
        kasirmu_core::session::SessionContext::new(
            "user-noperm".into(),
            "role-noperm".into(),
            "term-1".into(),
            "store-a".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    let args = PrintKasbonSettlementArgs {
        date: "2026-11-10".into(),
        settlement_number: "PAY-001".into(),
        customer_name: "Siti Nurhaliza".into(),
        customer_phone: Some("0812345678".into()),
        receivable_reference: None,
        payment_method: "cash".into(),
        previous_balance: MoneyDto {
            minor_units: 50_000,
            currency: "IDR".into(),
        },
        amount_paid: MoneyDto {
            minor_units: 30_000,
            currency: "IDR".into(),
        },
        remaining_balance: MoneyDto {
            minor_units: 20_000,
            currency: "IDR".into(),
        },
        cashier_name: None,
        note: None,
        printer_target: None,
    };

    let result = print_kasbon_settlement_slip_scoped(&bridge.ctx(), args, "tok-no-perm").await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "expected PermissionDenied for a session without receivables:view, got {:?}",
        result
    );
}

#[test]
fn print_kasbon_settlement_args_deserialise() {
    let json = r#"{
        "date": "2026-10-21 16:00",
        "settlementNumber": "PAY-00123",
        "customerName": "Siti Nurhaliza",
        "customerPhone": "0812345678",
        "receivableReference": "REC-01",
        "paymentMethod": "cash",
        "previousBalance": { "minorUnits": 50000, "currency": "IDR" },
        "amountPaid": { "minorUnits": 30000, "currency": "IDR" },
        "remainingBalance": { "minorUnits": 20000, "currency": "IDR" },
        "cashierName": "Budi",
        "note": "Cicilan kasbon"
    }"#;
    let args: PrintKasbonSettlementArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.settlement_number, "PAY-00123");
    assert_eq!(args.customer_name, "Siti Nurhaliza");
    assert_eq!(args.payment_method, "cash");
    assert_eq!(args.amount_paid.minor_units, 30000);
    assert_eq!(args.remaining_balance.minor_units, 20000);
}

#[test]
fn print_sales_receipt_args_with_credit_terms_deserialise() {
    let json = r#"{
        "date": "2026-10-21",
        "receiptNumber": "R-101",
        "items": [],
        "subtotal": { "minorUnits": 10000, "currency": "IDR" },
        "total": { "minorUnits": 10000, "currency": "IDR" },
        "payments": [
            { "method": "pay_later", "amount": { "minorUnits": 10000, "currency": "IDR" } }
        ],
        "customerName": "Pak Joko",
        "customerPhone": "081999888",
        "dueDate": "2026-11-20",
        "outstandingBalance": { "minorUnits": 25000, "currency": "IDR" }
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.customer_name.as_deref(), Some("Pak Joko"));
    assert_eq!(args.customer_phone.as_deref(), Some("081999888"));
    assert_eq!(args.due_date.as_deref(), Some("2026-11-20"));
    assert_eq!(
        args.outstanding_balance.as_ref().map(|b| b.minor_units),
        Some(25000)
    );
}

/// A caller that tenders short must be able to SAY so on the wire; without this
/// field the paper printed a paid-looking receipt (`RECEIPT-UNVERIFIED-PAYMENTS-01`).
#[test]
fn print_sales_receipt_args_carry_an_outstanding_balance_due() {
    let json = r#"{
        "date": "2026-12-22",
        "receiptNumber": "R-102",
        "items": [],
        "subtotal": { "minorUnits": 47000, "currency": "IDR" },
        "total": { "minorUnits": 47000, "currency": "IDR" },
        "payments": [
            { "method": "CASH", "amount": { "minorUnits": 40000, "currency": "IDR" } }
        ],
        "balanceDue": { "minorUnits": 7000, "currency": "IDR" }
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(
        args.balance_due.as_ref().map(|b| b.minor_units),
        Some(7000),
        "balanceDue must deserialize or the marker never reaches the printer"
    );
    assert!(args.balance_due.is_some());

    // Omitted field stays None, so every existing caller keeps its old paper.
    let plain = r#"{
        "date": "2026-12-22",
        "receiptNumber": "R-102",
        "items": [],
        "subtotal": { "minorUnits": 47000, "currency": "IDR" },
        "total": { "minorUnits": 47000, "currency": "IDR" },
        "payments": [
            { "method": "CASH", "amount": { "minorUnits": 40000, "currency": "IDR" } }
        ]
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(plain).unwrap();
    assert!(args.balance_due.is_none());
}

/// ADR-74 D2: the reprint stamp and unavailable-tenders line must survive
/// the wire, or the copy prints unstamped with no explanation. Omitted
/// fields stay `None`, so original checkout receipts keep their old paper.
#[test]
fn print_sales_receipt_args_carry_the_reprint_stamp_and_note() {
    let json = r#"{
        "date": "2026-12-25",
        "receiptNumber": "R-103",
        "items": [],
        "subtotal": { "minorUnits": 47000, "currency": "IDR" },
        "total": { "minorUnits": 47000, "currency": "IDR" },
        "payments": [],
        "reprintStamp": "CETAK ULANG",
        "tendersUnavailableNote": "Rincian pembayaran tidak tersedia pada salinan ini"
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.reprint_stamp.as_deref(), Some("CETAK ULANG"));
    assert_eq!(
        args.tenders_unavailable_note.as_deref(),
        Some("Rincian pembayaran tidak tersedia pada salinan ini")
    );

    let plain = r#"{
        "date": "2026-12-25",
        "receiptNumber": "R-103",
        "items": [],
        "subtotal": { "minorUnits": 47000, "currency": "IDR" },
        "total": { "minorUnits": 47000, "currency": "IDR" },
        "payments": []
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(plain).unwrap();
    assert!(args.reprint_stamp.is_none());
    assert!(args.tenders_unavailable_note.is_none());
}

/// EDC-SETTLEMENT-CURRENCY-01: the settlement slip formatted its total with the
/// CALLER's currency, falling back to a hardcoded `IDR` when it was absent. The
/// minor-unit exponent is what the printed number depends on: a USD settlement of
/// 12345 minor units prints "12345" under IDR's exponent 0 and "123.45" under
/// USD's exponent 2 — so a slip printed on a USD store with no currency named
/// understated/overstated the batch by 100×. The store's own default is the
/// authority, and a malformed code is a refusal, not a silent IDR.
#[test]
fn an_edc_settlement_slip_uses_the_store_currency() {
    let idr = settlement_currency(None, "IDR").unwrap();
    assert_eq!(&idr.0, b"IDR");
    let usd = settlement_currency(None, "USD").unwrap();
    assert_eq!(
        &usd.0, b"USD",
        "an absent currency must follow the store, never a hardcoded IDR"
    );
    let explicit = settlement_currency(Some("usd"), "IDR").unwrap();
    assert_eq!(&explicit.0, b"USD", "an explicit code is normalised");
    let bad = settlement_currency(Some("US$"), "IDR")
        .expect_err("a malformed code must be refused, not replaced with IDR");
    assert!(bad.to_string().contains("currency"), "{bad}");
}

#[test]
fn print_sales_receipt_args_carry_the_adjustment_rows() {
    // RECEIPT-PAPER-DISCOUNT-FIELD-ABSENT-01: the UI has sent `discount`, `tip` and
    // `serviceCharge` on every receipt since round 66, and the bridge dropped all
    // three because this struct had no field for them — so paper still printed a
    // SUBTOTAL larger than its TOTAL with the difference unprinted. The JSON below
    // is exactly what the sale-builder helpers and the sales-history screen
    // produce.
    let json = r#"{
        "date": "01 Jan 2026",
        "receiptNumber": "REC-001",
        "items": [
            {
                "name": "Coffee",
                "quantity": 1,
                "unitPrice": { "minorUnits": 1000, "currency": "USD" },
                "totalPrice": { "minorUnits": 1000, "currency": "USD" }
            }
        ],
        "subtotal": { "minorUnits": 1000, "currency": "USD" },
        "discount": { "minorUnits": 100, "currency": "USD" },
        "tax": { "minorUnits": 90, "currency": "USD" },
        "tip": { "minorUnits": 40, "currency": "USD" },
        "serviceCharge": { "minorUnits": 50, "currency": "USD" },
        "total": { "minorUnits": 1080, "currency": "USD" },
        "payments": [
            { "method": "CASH", "amount": { "minorUnits": 1080, "currency": "USD" } }
        ]
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.discount.map(|d| d.minor_units), Some(100));
    assert_eq!(args.tip.map(|t| t.minor_units), Some(40));
    assert_eq!(args.service_charge.map(|d| d.minor_units), Some(50));
}

#[test]
fn print_sales_receipt_args_without_adjustments_keep_them_absent() {
    // A plain sale must not grow a `DISCOUNT: 0` row: `#[serde(default)]` keeps the
    // fields optional, and the HAL prints a row only when the value is present and
    // positive.
    let json = r#"{
        "date": "01 Jan 2026",
        "receiptNumber": "REC-001",
        "items": [],
        "subtotal": { "minorUnits": 350, "currency": "USD" },
        "total": { "minorUnits": 350, "currency": "USD" },
        "payments": []
    }"#;
    let args: PrintSalesReceiptArgs = serde_json::from_str(json).unwrap();
    assert!(args.discount.is_none());
    assert!(args.tip.is_none());
    assert!(args.service_charge.is_none());
}

// ── HAL error / refusal paths (bridge coverage slice 2) ──────────────
// Device-bound residue, honestly untested here: discover_hardware_scoped's
// probe_all success arm (real USB enumeration), scanner poll loop against a
// live driver, and display connect/show/clear HAL failures —
// MockCustomerDisplay has no failure injection, so only its registry
// refusal and success arms are pinned below rather than mocking fiction.

/// Seed `token` as a Staff cashier session: a real role/user pair in the
/// global identity DB granting `sales:process`, `payments:cash` and
/// `payments:settle` — the Staff preset the hardware doors are gated for
/// (BRIDGE-7 slice A). The device-behaviour cases below exercise the doors
/// as that legitimate operator; each door's exact gate (and its denial) is
/// pinned separately by the `bridge7_*` cases at the foot of this file, so
/// this fixture granting the Staff set cannot mask a swapped gate.
/// Synchronous like its callers: the global DB lock is uncontended at seed
/// time, so `try_lock` either takes it or the fixture is misused.
fn seed_session(bridge: &TestBridge, token: &str) {
    {
        let ctx = bridge.ctx();
        let conn = ctx
            .db
            .try_lock()
            .expect("seed_session: global DB lock must be free at seed time");
        let stamp = "2026-07-31T00:00:00.000Z";
        conn.execute(
            "INSERT OR REPLACE INTO roles (id, name, description, permissions, created_at, updated_at) VALUES ('role-1', 'Staff cashier (hardware tests)', 'Seeded by seed_session', ?1, ?2, ?2)",
            rusqlite::params![
                serde_json::to_string(&[
                    kasirmu_core::permissions::SALES_PROCESS,
                    kasirmu_core::permissions::PAYMENTS_CASH,
                    kasirmu_core::permissions::PAYMENTS_SETTLE,
                ])
                .unwrap(),
                stamp,
            ],
        )
        .expect("seed the Staff role row");
        conn.execute(
            "INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES ('user-1', 'hardware-staff', 'hash', 'Hardware Staff', 'role-1', 1, ?1, ?1)",
            rusqlite::params![stamp],
        )
        .expect("seed the Staff user row");
    }
    bridge.sessions().write().unwrap().insert(
        token.into(),
        kasirmu_core::session::SessionContext::new(
            "user-1".into(),
            "role-1".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn unregistered_devices_refuse_by_name() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let ctx = bridge.ctx();

    let err = open_cash_drawer(
        &ctx,
        OpenCashDrawerArgs {
            device_id: Some("drawer:ghost".into()),
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("drawer:ghost")),
        "{err:?}"
    );

    let err = print_receipt(&ctx, PrintReceiptArgs { body: "x".into() })
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no receipt printer")),
        "{err:?}"
    );

    let err = display_show_scoped(
        &ctx,
        DisplayShowArgs {
            display_id: "pole-9".into(),
            line1: "a".into(),
            line2: "b".into(),
        },
        "tok",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("pole-9")),
        "{err:?}"
    );

    let err = display_clear_scoped(&ctx, "pole-9", "tok")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("pole-9")),
        "{err:?}"
    );

    let err = start_scanner_scoped(&ctx, "scanner:ghost", "tok")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("scanner:ghost")),
        "{err:?}"
    );
}

#[tokio::test]
async fn drawer_hal_failure_surfaces_as_hardware_and_recovers() {
    let bridge = TestBridge::new();
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    drawer.set_next_error(kasirmu_hal::HalError::Timeout(250));
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;
    let ctx = bridge.ctx();

    let err = open_cash_drawer(&ctx, OpenCashDrawerArgs { device_id: None })
        .await
        .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Timeout,
                ..
            }
        ),
        "{err:?}"
    );
    // One-shot programmed error: the retry succeeds.
    let ok = open_cash_drawer(&ctx, OpenCashDrawerArgs { device_id: None })
        .await
        .unwrap();
    assert!(ok.opened);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        2
    );
}

#[tokio::test]
async fn printer_fault_refuses_before_printing_but_low_paper_continues() {
    let bridge = TestBridge::new();
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();

    for status in [
        kasirmu_hal::PrinterStatus {
            paper: kasirmu_hal::PaperStatus::Empty,
            cover_open: false,
            drawer_open: false,
        },
        kasirmu_hal::PrinterStatus {
            paper: kasirmu_hal::PaperStatus::Ok,
            cover_open: true,
            drawer_open: false,
        },
    ] {
        printer.set_status(status);
        let err = print_receipt(
            &ctx,
            PrintReceiptArgs {
                body: "line".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("not ready")),
            "{err:?}"
        );
    }
    assert!(printer.printed.lock().unwrap().is_empty());

    printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Low,
        cover_open: false,
        drawer_open: false,
    });
    let ok = print_receipt(
        &ctx,
        PrintReceiptArgs {
            body: "a\nb".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ok.printed_lines, 2);
    assert_eq!(printer.printed.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn printer_hal_failure_surfaces_as_hardware_and_recovers() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    printer.set_next_error(kasirmu_hal::HalError::Protocol(
        "malformed status response".into(),
    ));
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();

    let err = print_receipt_scoped(
        &ctx,
        PrintReceiptArgs {
            body: "line".into(),
        },
        "tok",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Protocol,
                message,
            } if message.contains("malformed status response")
        ),
        "{err:?}"
    );
    assert!(printer.printed.lock().unwrap().is_empty());

    let ok = print_receipt_scoped(
        &ctx,
        PrintReceiptArgs {
            body: "line".into(),
        },
        "tok",
    )
    .await
    .unwrap();
    assert_eq!(ok.printed_lines, 1);
}

#[tokio::test]
async fn display_show_clear_and_listing_use_registered_mock() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let display = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCustomerDisplay::default());
    bridge
        .registry()
        .register_display("pole-1", display.clone())
        .await;
    let ctx = bridge.ctx();

    assert_eq!(list_displays_scoped(&ctx, "tok").await.unwrap(), ["pole-1"]);
    display_show_scoped(
        &ctx,
        DisplayShowArgs {
            display_id: "pole-1".into(),
            line1: "TOTAL".into(),
            line2: "Rp15.000".into(),
        },
        "tok",
    )
    .await
    .unwrap();
    let shown = display.last_content().expect("content shown");
    assert_eq!(shown.line1, "TOTAL");
    assert_eq!(shown.line2, "Rp15.000");

    display_clear_scoped(&ctx, "pole-1", "tok").await.unwrap();
    assert!(display.last_content().is_none());
    assert_eq!(
        display
            .clear_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[tokio::test]
async fn scanner_listing_and_stop_are_safe_without_a_running_scanner() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    bridge
        .registry()
        .register_scanner(
            "scanner:hid:1",
            std::sync::Arc::new(kasirmu_hal::drivers::mock::MockBarcodeScanner::default()),
        )
        .await;
    let ctx = bridge.ctx();

    let listed = list_scanners_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(
        listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
        ["scanner:hid:1"]
    );
    // Stopping with nothing running is a no-op, not an error.
    stop_scanner_scoped(&ctx, "tok").await.unwrap();
}

#[tokio::test]
async fn scoped_hardware_commands_refuse_unknown_session() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    for err in [
        print_receipt_scoped(&ctx, PrintReceiptArgs { body: "x".into() }, "nope")
            .await
            .unwrap_err(),
        list_scanners_scoped(&ctx, "nope").await.unwrap_err(),
        list_displays_scoped(&ctx, "nope").await.unwrap_err(),
        stop_scanner_scoped(&ctx, "nope").await.unwrap_err(),
        discover_hardware_scoped(&ctx, "nope").await.unwrap_err(),
    ] {
        assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    }
}

#[test]
fn settlement_currency_refuses_malformed_explicit_code() {
    let err = settlement_currency(Some("RUPIAH!"), "IDR").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("RUPIAH!")),
        "{err:?}"
    );
    // Corrupt stored default falls back so a shift can always close.
    assert_eq!(
        settlement_currency(None, "not-a-currency").unwrap(),
        kasirmu_core::Currency(*b"IDR")
    );
    assert_eq!(
        settlement_currency(None, "USD").unwrap(),
        kasirmu_core::Currency(*b"USD")
    );
}

// ── slice 12a: remaining hardware doors ──────────────────────────────
// The earlier slices pinned the unscoped twins, the drawer pulse rule and
// the kasbon denial. What was still unexercised: the scoped drawer's own
// gate, both settlement slips end to end, the inner printer routing, the
// saved-scanner-preference read through the scoped list, a scanner that
// actually starts, and the unknown-session arm of every scoped door the
// first matrix did not name.

fn edc_args(currency: Option<&str>, total_amount: Option<i64>) -> PrintEdcSettlementArgs {
    PrintEdcSettlementArgs {
        settlement: crate::edc::EdcSettlementDto {
            success: true,
            batch_number: Some("000042".into()),
            transaction_count: 7,
            total_amount,
            currency: currency.map(str::to_owned),
            message: String::default(),
        },
        date: "2026-12-26".into(),
    }
}

fn kasbon_args(printer_target: Option<&str>) -> PrintKasbonSettlementArgs {
    PrintKasbonSettlementArgs {
        date: "2026-12-26".into(),
        settlement_number: "PAY-12A".into(),
        customer_name: "Siti Nurhaliza".into(),
        customer_phone: None,
        receivable_reference: Some("REC-12A".into()),
        payment_method: "cash".into(),
        previous_balance: MoneyDto {
            minor_units: 50_000,
            currency: "IDR".into(),
        },
        amount_paid: MoneyDto {
            minor_units: 30_000,
            currency: "IDR".into(),
        },
        remaining_balance: MoneyDto {
            minor_units: 20_000,
            currency: "IDR".into(),
        },
        cashier_name: None,
        note: None,
        printer_target: printer_target.map(str::to_owned),
    }
}

fn raw_text(printer: &kasirmu_hal::drivers::mock::MockReceiptPrinter) -> String {
    printer
        .printed_raw
        .lock()
        .unwrap()
        .iter()
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
        .collect::<Vec<_>>()
        .join("\n")
}

#[tokio::test]
async fn open_cash_drawer_scoped_requires_payments_cash_exactly() {
    let bridge = TestBridge::new();
    let card_token = bridge
        .token_granting(kasirmu_core::permissions::PAYMENTS_CARD)
        .await;
    let cash_token = bridge
        .token_granting(kasirmu_core::permissions::PAYMENTS_CASH)
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;
    let ctx = bridge.ctx();

    // A neighbouring payments permission is not the drawer permission.
    let err = open_cash_drawer_scoped(&ctx, OpenCashDrawerArgs { device_id: None }, &card_token)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "payments:card must not open the drawer: {err:?}"
    );
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a denied call must not pulse the drawer"
    );

    // The gate passes for payments:cash, so an unregistered device is
    // refused by name at the registry, not by the permission check.
    let err = open_cash_drawer_scoped(
        &ctx,
        OpenCashDrawerArgs {
            device_id: Some("drawer:ghost".into()),
        },
        &cash_token,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("drawer:ghost")),
        "{err:?}"
    );
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0
    );

    let ok = open_cash_drawer_scoped(&ctx, OpenCashDrawerArgs { device_id: None }, &cash_token)
        .await
        .unwrap();
    assert!(ok.opened);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        1
    );
}

#[tokio::test]
async fn print_edc_settlement_slip_scoped_prints_and_refuses_bad_currency() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let ctx = bridge.ctx();

    // No printer registered: refused before any slip is formatted.
    let err = print_edc_settlement_slip_scoped(&ctx, edc_args(Some("USD"), Some(12_345)), "tok")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no receipt printer")),
        "{err:?}"
    );

    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;

    // An explicit malformed currency is refused, never silently replaced,
    // and nothing reaches the printer.
    let err =
        print_edc_settlement_slip_scoped(&ctx, edc_args(Some("RUPIAH!"), Some(12_345)), "tok")
            .await
            .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("RUPIAH!")),
        "{err:?}"
    );
    assert!(printer.printed_raw.lock().unwrap().is_empty());

    // USD 12345 minor units prints with the USD exponent: 123.45, not 12345.
    let ok = print_edc_settlement_slip_scoped(&ctx, edc_args(Some("USD"), Some(12_345)), "tok")
        .await
        .unwrap();
    assert!(ok.printed);
    let text = raw_text(&printer);
    assert!(text.contains("EDC SETTLEMENT SLIP"), "{text}");
    assert!(text.contains("Batch: 000042"), "{text}");
    assert!(text.contains("123.45"), "{text}");
    assert!(text.contains("SETTLEMENT SUCCESS"), "{text}");

    // A slip with no total carries no BATCH TOTAL line; the currency field
    // is only read when a total is present.
    let ok = print_edc_settlement_slip_scoped(&ctx, edc_args(Some("RUPIAH!"), None), "tok")
        .await
        .unwrap();
    assert!(ok.printed);
    let second = String::from_utf8_lossy(&printer.printed_raw.lock().unwrap()[1]).into_owned();
    assert!(!second.contains("BATCH TOTAL"), "{second}");
}

#[tokio::test]
async fn print_kasbon_settlement_slip_scoped_prints_for_receivables_view() {
    // The denial arm is pinned above; this is the satisfying grant, so a
    // gate swapped to any other permission turns this red.
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::RECEIVABLES_VIEW)
        .await;
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();

    // An unregistered printer target falls back to the default printer.
    let ok = print_kasbon_settlement_slip_scoped(&ctx, kasbon_args(Some("kitchen-ghost")), &token)
        .await
        .unwrap();
    assert!(ok.printed);
    let text = raw_text(&printer);
    assert!(text.contains("PAY-12A"), "{text}");
    assert!(text.contains("Siti Nurhaliza"), "{text}");

    // A malformed money currency refuses before anything else prints.
    let mut bad = kasbon_args(None);
    bad.amount_paid.currency = "INVALID".into();
    let err = print_kasbon_settlement_slip_scoped(&ctx, bad, &token)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("INVALID")),
        "{err:?}"
    );
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);

    // With neither the target nor a default registered, both are named.
    let bare = TestBridge::new();
    let bare_token = bare
        .token_granting(kasirmu_core::permissions::RECEIVABLES_VIEW)
        .await;
    let err = print_kasbon_settlement_slip_scoped(
        &bare.ctx(),
        kasbon_args(Some("kitchen-ghost")),
        &bare_token,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("kitchen-ghost") && m.contains("default")),
        "{err:?}"
    );
}

#[tokio::test]
async fn run_print_receipt_inner_routes_by_document_kind_and_target() {
    let bridge = TestBridge::new();
    let default_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    let kitchen_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", default_printer.clone())
        .await;
    bridge
        .registry()
        .register_printer("kitchen", kitchen_printer.clone())
        .await;
    let ctx = bridge.ctx();
    let config = || receipt::ReceiptConfig::default();
    let store_info = || receipt::StoreInfo {
        name: "Kopi Senja".into(),
        address: String::default(),
        tax_id: None,
        tax_id_label: None,
    };

    // A kitchen document goes to the kitchen printer only.
    let mut args = cash_sales_receipt_args();
    args.document_kind = Some("kitchen".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    assert_eq!(kitchen_printer.printed_raw.lock().unwrap().len(), 1);
    assert!(default_printer.printed_raw.lock().unwrap().is_empty());

    // A bar document with no bar printer falls back to the default.
    let mut args = cash_sales_receipt_args();
    args.document_kind = Some("bar".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(kitchen_printer.printed_raw.lock().unwrap().len(), 1);

    // A malformed item currency refuses and prints nothing further.
    let mut args = cash_sales_receipt_args();
    args.items.push(LineItemDto {
        name: "Coffee".into(),
        quantity: 1,
        unit_price: MoneyDto {
            minor_units: 500,
            currency: "INVALID".into(),
        },
        total_price: MoneyDto {
            minor_units: 500,
            currency: "INVALID".into(),
        },
        tax_amount: None,
        note: None,
    });
    let err = run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("INVALID")),
        "{err:?}"
    );
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);

    // A faulted default printer refuses before printing.
    default_printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Empty,
        cover_open: false,
        drawer_open: false,
    });
    let err = run_print_receipt_inner(&ctx, cash_sales_receipt_args(), config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("not ready")),
        "{err:?}"
    );
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);

    // Neither the named target nor a default: both are named in the refusal.
    let bare = TestBridge::new();
    let mut args = cash_sales_receipt_args();
    args.printer_target = Some("kitchen-ghost".into());
    let err = run_print_receipt_inner(&bare.ctx(), args, config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("kitchen-ghost") && m.contains("default")),
        "{err:?}"
    );
}

#[tokio::test]
async fn print_sales_receipt_unscoped_prints_without_pulsing_the_drawer() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();

    let err = print_sales_receipt(&ctx, cash_sales_receipt_args())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no receipt printer")),
        "{err:?}"
    );

    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;

    // The unscoped door has no session, so it can never prove
    // payments:cash: even a cash-claiming receipt must not pulse.
    let ok = print_sales_receipt(&ctx, cash_sales_receipt_args())
        .await
        .unwrap();
    assert!(ok.printed);
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0
    );
}

#[tokio::test]
async fn list_scanners_scoped_honours_the_saved_terminal_profile() {
    let bridge = TestBridge::new().with_terminal_id("term-12a");
    seed_session(&bridge, "tok");
    for id in ["scanner:hid:1", "scanner:serial:COM7", "scanner:bt:2"] {
        bridge
            .registry()
            .register_scanner(
                id,
                std::sync::Arc::new(kasirmu_hal::drivers::mock::MockBarcodeScanner::default()),
            )
            .await;
    }
    let ctx = bridge.ctx();
    let seed_profile = |json: &'static str| {
        let ctx = bridge.ctx();
        async move {
            let conn = ctx.db.lock().await;
            conn.execute(
                "INSERT OR REPLACE INTO hardware_profiles \
                 (terminal_id, profile_json, schema_version, updated_at) \
                 VALUES ('term-12a', ?1, 1, '2026-12-26T00:00:00.000Z')",
                rusqlite::params![json],
            )
            .expect("seed the terminal profile");
        }
    };

    // Serial mode offers only port-backed scanners, preferred one first.
    seed_profile(r#"{"scanner_device_id":"scanner:bt:2","scanner_input_mode":"serial"}"#).await;
    let listed = list_scanners_scoped(&ctx, "tok").await.unwrap();
    let ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(
        ids.len(),
        2,
        "serial mode must hide the HID scanner: {ids:?}"
    );
    assert_eq!(ids[0], "scanner:bt:2", "the saved device is fronted");
    assert!(ids.contains(&"scanner:serial:COM7"));

    // Keyboard-wedge mode offers nothing at all.
    seed_profile(r#"{"scanner_device_id":"","scanner_input_mode":"keyboard"}"#).await;
    assert!(list_scanners_scoped(&ctx, "tok").await.unwrap().is_empty());

    // A corrupt saved profile is a refusal naming the terminal, never a
    // silent fall-through to "nothing configured".
    seed_profile("{not json").await;
    let err = list_scanners_scoped(&ctx, "tok").await.unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("term-12a")),
        "{err:?}"
    );
}

#[tokio::test]
async fn start_scanner_scoped_emits_scans_and_stops() {
    #[derive(Default)]
    struct RecordingSink(std::sync::Mutex<Vec<(String, serde_json::Value)>>);
    impl crate::ctx::EventSink for RecordingSink {
        fn emit(&self, event: &'static str, payload: serde_json::Value) {
            self.0.lock().unwrap().push((event.to_owned(), payload));
        }
    }

    let sink = std::sync::Arc::new(RecordingSink::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockBarcodeScanner::default());
    scanner.push(kasirmu_hal::Barcode::new("8991234567890"));
    bridge
        .registry()
        .register_scanner("scanner:hid:1", scanner.clone())
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:hid:1", "tok")
        .await
        .unwrap();
    // The poll task is spawned; wait boundedly for its first emission.
    let mut scanned = None;
    for _ in 0..100 {
        if let Some((_, payload)) = sink
            .0
            .lock()
            .unwrap()
            .iter()
            .find(|(event, _)| event == "barcode:scanned")
        {
            scanned = Some(payload.clone());
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    stop_scanner_scoped(&ctx, "tok").await.unwrap();
    let payload = scanned.expect("the queued barcode must be emitted as barcode:scanned");
    assert_eq!(payload["code"], "8991234567890");
    assert!(
        scanner
            .connect_calls
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1,
        "the driver must actually have been connected"
    );
}

#[tokio::test]
async fn remaining_scoped_hardware_doors_refuse_unknown_session() {
    // The first unknown-session matrix named five doors; these are the
    // rest of the scoped surface, each refused before any device access.
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    for err in [
        open_cash_drawer_scoped(&ctx, OpenCashDrawerArgs { device_id: None }, "nope")
            .await
            .unwrap_err(),
        print_sales_receipt_scoped(&ctx, "nope", cash_sales_receipt_args())
            .await
            .unwrap_err(),
        print_edc_settlement_slip_scoped(&ctx, edc_args(Some("USD"), Some(1)), "nope")
            .await
            .unwrap_err(),
        print_kasbon_settlement_slip_scoped(&ctx, kasbon_args(None), "nope")
            .await
            .unwrap_err(),
        display_show_scoped(
            &ctx,
            DisplayShowArgs {
                display_id: "pole-1".into(),
                line1: "a".into(),
                line2: "b".into(),
            },
            "nope",
        )
        .await
        .unwrap_err(),
        display_clear_scoped(&ctx, "pole-1", "nope")
            .await
            .unwrap_err(),
        start_scanner_scoped(&ctx, "scanner:hid:1", "nope")
            .await
            .unwrap_err(),
    ] {
        assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    }
}

// ── slice 19b: hardware doors/branches slice 12/18 left undistinguished ──
// The scanner connect/poll failure arms (no mock failure injection exists,
// so a scripted driver below), the receipt-config layer precedence, the
// best-effort drawer pulse, credit-terms construction, the scoped raw
// printer's own fault/low-paper arms, settlement-slip target/currency
// resolution end to end, and USB discovery behind a valid session.

/// A recording event sink shared by the slice-19b cases.
#[derive(Default)]
struct Sink19b(std::sync::Mutex<Vec<(String, serde_json::Value)>>);

impl crate::ctx::EventSink for Sink19b {
    fn emit(&self, event: &'static str, payload: serde_json::Value) {
        self.0.lock().unwrap().push((event.to_owned(), payload));
    }
}

impl Sink19b {
    fn events(&self, name: &str) -> Vec<serde_json::Value> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(event, _)| event == name)
            .map(|(_, payload)| payload.clone())
            .collect()
    }

    async fn wait_for(&self, name: &str) -> Option<serde_json::Value> {
        for _ in 0..250 {
            if let Some(payload) = self.events(name).into_iter().next() {
                return Some(payload);
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        None
    }
}

/// One scripted connect outcome. `HalError` is not `Clone`, so the script
/// stores the kind and builds a fresh error per attempt.
#[derive(Clone, Copy)]
enum ConnectStep {
    NotFound,
    Protocol,
    Ok,
    Hang,
}

#[derive(Clone, Copy)]
enum PollStep {
    Barcode(&'static str),
    Fail,
    Empty,
}

#[derive(Default)]
struct ScannerScript {
    connect: std::collections::VecDeque<ConnectStep>,
    poll: std::collections::VecDeque<PollStep>,
    connect_calls: usize,
    poll_calls: usize,
}

/// A `BarcodeScanner` whose connect/poll outcomes are scripted, because
/// `MockBarcodeScanner` has no failure injection and the retry/error arms
/// of `start_scanner_scoped` are exactly what needs pinning. The trait is
/// `async_trait`-shaped, so the futures are spelled out by hand.
#[derive(Clone, Default)]
struct ScriptedScanner(std::sync::Arc<std::sync::Mutex<ScannerScript>>);

impl ScriptedScanner {
    fn new(connect: Vec<ConnectStep>, poll: Vec<PollStep>) -> Self {
        Self(std::sync::Arc::new(std::sync::Mutex::new(ScannerScript {
            connect: connect.into(),
            poll: poll.into(),
            connect_calls: 0,
            poll_calls: 0,
        })))
    }

    fn connect_calls(&self) -> usize {
        self.0.lock().unwrap().connect_calls
    }

    fn poll_calls(&self) -> usize {
        self.0.lock().unwrap().poll_calls
    }
}

impl kasirmu_hal::BarcodeScanner for ScriptedScanner {
    fn connect<'life0, 'async_trait>(
        &'life0 self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Box<dyn kasirmu_hal::BarcodeScanner>, kasirmu_hal::HalError>,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let script = self.0.clone();
        let connected = self.clone();
        Box::pin(async move {
            let step = {
                let mut guard = script.lock().unwrap();
                guard.connect_calls += 1;
                guard.connect.pop_front().unwrap_or(ConnectStep::Ok)
            };
            match step {
                ConnectStep::NotFound => {
                    Err(kasirmu_hal::HalError::NotFound("no scanner on COM7".into()))
                }
                ConnectStep::Protocol => Err(kasirmu_hal::HalError::Protocol(
                    "garbled scanner handshake".into(),
                )),
                ConnectStep::Ok => Ok(Box::new(connected) as Box<dyn kasirmu_hal::BarcodeScanner>),
                ConnectStep::Hang => {
                    tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                    Ok(Box::new(connected) as Box<dyn kasirmu_hal::BarcodeScanner>)
                }
            }
        })
    }

    fn poll<'life0, 'async_trait>(
        &'life0 mut self,
        _timeout_ms: u32,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Option<kasirmu_hal::Barcode>, kasirmu_hal::HalError>,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let script = self.0.clone();
        Box::pin(async move {
            let step = {
                let mut guard = script.lock().unwrap();
                guard.poll_calls += 1;
                guard.poll.pop_front().unwrap_or(PollStep::Empty)
            };
            match step {
                PollStep::Barcode(code) => Ok(Some(kasirmu_hal::Barcode::new(code))),
                PollStep::Fail => Err(kasirmu_hal::HalError::Protocol(
                    "scanner read garbled".into(),
                )),
                PollStep::Empty => {
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                    Ok(None)
                }
            }
        })
    }

    fn cancel<'life0, 'async_trait>(
        &'life0 self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), kasirmu_hal::HalError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Ok(()) })
    }

    fn device_info(&self) -> kasirmu_hal::DeviceInfo {
        kasirmu_hal::DeviceInfo::new("scripted", "ScriptedScanner", "19b")
    }
}

#[tokio::test]
async fn scanner_not_found_connect_is_retried_silently_until_it_answers() {
    // "No scanner reachable" is a state, not a fault: the first connect
    // fails NotFound, nothing is emitted to the UI, and after the backoff
    // the retry connects and scans flow.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = ScriptedScanner::new(
        vec![ConnectStep::NotFound, ConnectStep::Ok],
        vec![PollStep::Barcode("8990001112223")],
    );
    bridge
        .registry()
        .register_scanner("scanner:serial:COM7", std::sync::Arc::new(scanner.clone()))
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:serial:COM7", "tok")
        .await
        .unwrap();
    let payload = sink
        .wait_for("barcode:scanned")
        .await
        .expect("the retried connect must eventually deliver the scan");
    stop_scanner_scoped(&ctx, "tok").await.unwrap();

    assert_eq!(payload["code"], "8990001112223");
    assert_eq!(
        scanner.connect_calls(),
        2,
        "one NotFound attempt plus the retry that connected"
    );
    assert!(
        sink.events("barcode:error").is_empty(),
        "a NotFound connect must never reach the UI as an error: {:?}",
        sink.events("barcode:error")
    );
}

#[tokio::test]
async fn scanner_connect_and_poll_failures_emit_errors_and_recover() {
    // A non-NotFound connect failure DOES reach the UI, the task still
    // retries, and a poll failure emits and keeps polling rather than
    // ending the scanner for the shift.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = ScriptedScanner::new(
        vec![ConnectStep::Protocol, ConnectStep::Ok],
        vec![PollStep::Fail, PollStep::Barcode("8990001112224")],
    );
    bridge
        .registry()
        .register_scanner("scanner:hid:9", std::sync::Arc::new(scanner.clone()))
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:hid:9", "tok")
        .await
        .unwrap();
    let payload = sink
        .wait_for("barcode:scanned")
        .await
        .expect("the scanner must recover from both failures and deliver");
    stop_scanner_scoped(&ctx, "tok").await.unwrap();

    assert_eq!(payload["code"], "8990001112224");
    let errors = sink.events("barcode:error");
    assert_eq!(
        errors.len(),
        2,
        "one connect error and one poll error, no more: {errors:?}"
    );
    assert!(
        errors[0]["error"]
            .as_str()
            .is_some_and(|m| m.contains("garbled scanner handshake")),
        "the connect error must carry the driver message: {errors:?}"
    );
    assert!(
        errors[1]["error"]
            .as_str()
            .is_some_and(|m| m.contains("scanner read garbled")),
        "the poll error must carry the driver message: {errors:?}"
    );
}

#[tokio::test]
async fn stopping_a_scanner_during_connect_backoff_cancels_the_retry() {
    // The backoff wait is cancellable: stopping inside it must not leave
    // a zombie retry that connects a scanner the operator turned off.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = ScriptedScanner::new(
        vec![ConnectStep::NotFound, ConnectStep::Ok],
        vec![PollStep::Barcode("8990001112225")],
    );
    bridge
        .registry()
        .register_scanner("scanner:serial:COM8", std::sync::Arc::new(scanner.clone()))
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:serial:COM8", "tok")
        .await
        .unwrap();
    // Let the first attempt fail and the task enter its 1s backoff.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert_eq!(scanner.connect_calls(), 1);
    stop_scanner_scoped(&ctx, "tok").await.unwrap();
    // Well past the backoff: no second attempt may have happened.
    tokio::time::sleep(std::time::Duration::from_millis(1_400)).await;
    assert_eq!(
        scanner.connect_calls(),
        1,
        "a stopped scanner must not retry its connect"
    );
    assert_eq!(sink.events("barcode:scanned"), [] as [serde_json::Value; 0]);
}

#[tokio::test]
async fn starting_a_second_scanner_cancels_the_first() {
    // One scanner at a time: the second start takes the cancel slot and
    // the first task stops polling instead of double-emitting scans.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let first = ScriptedScanner::new(vec![ConnectStep::Ok], vec![PollStep::Empty]);
    let second = ScriptedScanner::new(
        vec![ConnectStep::Ok],
        vec![PollStep::Barcode("8990001112226")],
    );
    bridge
        .registry()
        .register_scanner("scanner:hid:first", std::sync::Arc::new(first))
        .await;
    bridge
        .registry()
        .register_scanner("scanner:hid:second", std::sync::Arc::new(second))
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:hid:first", "tok")
        .await
        .unwrap();
    start_scanner_scoped(&ctx, "scanner:hid:second", "tok")
        .await
        .unwrap();
    let payload = sink
        .wait_for("barcode:scanned")
        .await
        .expect("the second scanner must deliver its scan");
    stop_scanner_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(payload["code"], "8990001112226");
    assert_eq!(
        sink.events("barcode:scanned").len(),
        1,
        "only the second scanner may emit"
    );
}

#[test]
fn receipt_config_legacy_keys_drive_paper_decimal_flags_and_store_info() {
    // The legacy layer is what a store that never wrote scoped rows
    // prints with: narrow paper, comma decimals, tax hidden, currency
    // shown, table number on, and the store identity from settings.
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    let set = |key: &str, value: &str| {
        platform_core::settings::Settings::set(&guard, key, value).expect("seed setting");
    };
    set("store.name", "Kopi Senja");
    set("store.address", "Jl. Merdeka 1");
    set("store.tax_id", "01.234.567.8-999.000");
    set("receipt.paper_width", "narrow");
    set("receipt.decimal_separator", "comma");
    set("receipt.show_tax", "0");
    set("receipt.show_currency", "1");
    set("receipt.show_table_number", "1");
    set("receipt.footer", "Sampai jumpa");

    let (config, info) = read_receipt_config_for_scope(&guard, None).expect("a config");
    assert!(matches!(config.paper_width, receipt::PaperWidth::Narrow));
    assert_eq!(config.decimal_separator, receipt::DecimalSeparator::Comma);
    assert!(
        !config.show_tax,
        "receipt.show_tax=0 must hide the tax line"
    );
    assert!(config.show_currency);
    assert!(config.show_table_number);
    assert_eq!(config.footer.as_deref(), Some("Sampai jumpa"));
    assert_eq!(info.name, "Kopi Senja");
    assert_eq!(info.address, "Jl. Merdeka 1");
    assert_eq!(info.tax_id.as_deref(), Some("01.234.567.8-999.000"));

    // Decimal "none" is its own arm, and an empty grouping value is an
    // ABSENT key (falls to the store currency), never an explicit none.
    set("receipt.decimal_separator", "none");
    set("currency.thousands_separator", "");
    platform_core::settings::Settings::set_default_currency(&guard, "idr").expect("seed currency");
    let (config, _) = read_receipt_config_for_scope(&guard, None).expect("a config");
    assert_eq!(config.decimal_separator, receipt::DecimalSeparator::None);
    assert_eq!(
        config.grouping,
        receipt::ThousandSeparator::Dot,
        "an empty separator value must not override the IDR grouping default"
    );
}

#[test]
fn receipt_config_footer_precedence_entity_then_layout_then_legacy() {
    // Footer chain: entity content, else the terminal layout note, else
    // the legacy key. Each layer is only consulted when the one above
    // carries nothing — an empty entity footer must not blank the rest.
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    platform_core::settings::Settings::set(&guard, "receipt.footer", "legacy footer")
        .expect("seed legacy footer");
    let now = "2026-12-26T00:00:00.000Z";
    // Terminal layout with a footer note (scope_id is the terminal id
    // read_receipt_config_for_scope is asked about).
    guard
        .execute(
            "INSERT INTO receipt_formats \
             (id, tenant_id, scope_type, scope_id, config, paper_width_mm, created_at, updated_at) \
             VALUES ('rf-layout-19b', 'default', 'terminal', 'term-19b', ?1, 58, ?2, ?2)",
            rusqlite::params![
                r#"{"footer_note":"layout footer","show_table_number":true}"#,
                now
            ],
        )
        .expect("seed terminal layout");
    // Entity content for the provisioned primary entity, footer EMPTY.
    guard
        .execute(
            "INSERT INTO receipt_formats \
             (id, tenant_id, scope_type, scope_id, config, paper_width_mm, created_at, updated_at) \
             VALUES ('rf-entity-19b', 'default', 'legal_entity', \
                     'default:default-legal-entity', ?1, NULL, ?2, ?2)",
            rusqlite::params![
                r#"{"footer_text":"","show_tax":false,"show_currency":true,"decimal_separator":"comma","tax_id_label":"NPWP"}"#,
                now
            ],
        )
        .expect("seed entity content");

    let (config, info) = read_receipt_config_for_scope(&guard, Some("term-19b")).expect("a config");
    assert_eq!(
        config.footer.as_deref(),
        Some("layout footer"),
        "an empty entity footer falls through to the layout note, not to blank"
    );
    assert!(matches!(config.paper_width, receipt::PaperWidth::Narrow));
    assert!(config.show_table_number);
    assert!(
        !config.show_tax,
        "entity show_tax wins over legacy defaults"
    );
    assert!(config.show_currency);
    assert_eq!(config.decimal_separator, receipt::DecimalSeparator::Comma);
    assert_eq!(info.tax_id_label.as_deref(), Some("NPWP"));

    // A non-empty entity footer outranks the layout note.
    guard
        .execute(
            "UPDATE receipt_formats SET config = ?1 WHERE id = 'rf-entity-19b'",
            rusqlite::params![
                r#"{"footer_text":"entity footer","show_tax":true,"show_currency":false,"decimal_separator":"dot"}"#
            ],
        )
        .expect("rewrite entity content");
    let (config, _) = read_receipt_config_for_scope(&guard, Some("term-19b")).expect("a config");
    assert_eq!(config.footer.as_deref(), Some("entity footer"));

    // With neither scoped layer carrying a footer, the legacy key speaks.
    guard
        .execute(
            "UPDATE receipt_formats SET config = '{}' WHERE id IN ('rf-entity-19b', 'rf-layout-19b')",
            [],
        )
        .expect("blank scoped footers");
    let (config, _) = read_receipt_config_for_scope(&guard, Some("term-19b")).expect("a config");
    assert_eq!(config.footer.as_deref(), Some("legacy footer"));
}

#[tokio::test]
async fn cash_receipt_drawer_pulse_failure_never_fails_the_print() {
    // Best-effort pulse: a faulted drawer (and, separately, no drawer at
    // all) must not turn a printed cash sale into a command failure.
    // The tender spelling is the UI's uppercase "CASH" here, so the
    // case-insensitive match is the arm under test.
    let bridge = TestBridge::new();
    let token = token_granting_all(
        &bridge,
        "staff-cashier",
        &[
            kasirmu_core::permissions::SALES_PROCESS,
            kasirmu_core::permissions::PAYMENTS_CASH,
        ],
    )
    .await;
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    drawer.set_next_error(kasirmu_hal::HalError::Disconnected);
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;
    let ctx = bridge.ctx();

    let mut args = cash_sales_receipt_args();
    args.payments[0].method = "CASH".into();
    let ok = print_sales_receipt_scoped(&ctx, &token, args)
        .await
        .expect("a drawer fault must not fail a printed sale");
    assert!(ok.printed);
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the uppercase CASH tender must still attempt the pulse"
    );

    // No drawer registered at all: same printed result, no refusal.
    let bare = TestBridge::new();
    let bare_token = token_granting_all(
        &bare,
        "staff-cashier",
        &[
            kasirmu_core::permissions::SALES_PROCESS,
            kasirmu_core::permissions::PAYMENTS_CASH,
        ],
    )
    .await;
    let bare_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bare.registry()
        .register_printer("default", bare_printer.clone())
        .await;
    let ok = print_sales_receipt_scoped(&bare.ctx(), &bare_token, cash_sales_receipt_args())
        .await
        .expect("a missing drawer must not fail a printed sale");
    assert!(ok.printed);
    assert_eq!(bare_printer.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn run_print_receipt_inner_credit_terms_overrides_and_money_refusals() {
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();
    let config = || receipt::ReceiptConfig::default();
    let store_info = || receipt::StoreInfo {
        name: "Kopi Senja".into(),
        address: String::default(),
        tax_id: Some("stored-tax-id".into()),
        tax_id_label: Some("NPWP".into()),
    };
    let printed_text = |printer: &kasirmu_hal::drivers::mock::MockReceiptPrinter| {
        printer
            .printed_raw
            .lock()
            .unwrap()
            .last()
            .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
            .unwrap_or_default()
    };

    // Due date alone (no pay_later tender) still builds credit terms.
    let mut args = cash_sales_receipt_args();
    args.customer_name = Some("Pak Joko".into());
    args.customer_phone = Some("081999888".into());
    args.due_date = Some("2027-01-20".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    let text = printed_text(&printer);
    assert!(text.contains("NOTA PIUTANG / KASBON"), "{text}");
    assert!(text.contains("Jatuh Tempo : 2027-01-20"), "{text}");
    assert!(!text.contains("TOTAL HUTANG:"), "{text}");

    // Outstanding balance alone (no due date, no pay_later) also builds
    // credit terms.
    let mut args = cash_sales_receipt_args();
    args.customer_name = Some("Pak Joko".into());
    args.outstanding_balance = Some(MoneyDto {
        minor_units: 25_000,
        currency: "IDR".into(),
    });
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    let text = printed_text(&printer);
    assert!(text.contains("NOTA PIUTANG / KASBON"), "{text}");
    assert!(text.contains("TOTAL HUTANG:"), "{text}");
    assert!(!text.contains("Jatuh Tempo"), "{text}");

    // A customer name with no credit signal prints no kasbon block, and
    // empty overrides leave the stored store identity alone.
    let mut args = cash_sales_receipt_args();
    args.customer_name = Some("Bu Sari".into());
    args.store_name = Some(String::default());
    args.tax_id = Some(String::default());
    args.tax_id_label = Some(String::default());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    let text = printed_text(&printer);
    assert!(!text.contains("NOTA PIUTANG"), "{text}");
    assert!(text.contains("Kopi Senja"), "{text}");
    assert!(text.contains("stored-tax-id"), "{text}");

    // Non-empty overrides replace name and tax identity on paper.
    let mut args = cash_sales_receipt_args();
    args.store_name = Some("Warung Override".into());
    args.tax_id = Some("override-tax-id".into());
    args.tax_id_label = Some("GST Reg No".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    let text = printed_text(&printer);
    assert!(text.contains("Warung Override"), "{text}");
    assert!(text.contains("override-tax-id"), "{text}");
    assert!(text.contains("GST Reg No"), "{text}");

    // Every optional money field refuses a malformed currency before
    // anything else prints — none may be silently dropped from paper.
    let before = printer.printed_raw.lock().unwrap().len();
    fn bad_money() -> Option<MoneyDto> {
        Some(MoneyDto {
            minor_units: 100,
            currency: "INVALID".into(),
        })
    }
    for mutate in [
        (|a: &mut PrintSalesReceiptArgs| a.discount = bad_money())
            as fn(&mut PrintSalesReceiptArgs),
        |a: &mut PrintSalesReceiptArgs| a.service_charge = bad_money(),
        |a: &mut PrintSalesReceiptArgs| a.tip = bad_money(),
        |a: &mut PrintSalesReceiptArgs| a.tax = bad_money(),
        |a: &mut PrintSalesReceiptArgs| a.balance_due = bad_money(),
        |a: &mut PrintSalesReceiptArgs| {
            a.customer_name = Some("Pak Joko".into());
            a.outstanding_balance = bad_money();
        },
        |a: &mut PrintSalesReceiptArgs| a.payments[0].change = bad_money(),
        |a: &mut PrintSalesReceiptArgs| a.subtotal.currency = "INVALID".into(),
        |a: &mut PrintSalesReceiptArgs| a.total.currency = "INVALID".into(),
    ] {
        let mut args = cash_sales_receipt_args();
        mutate(&mut args);
        let err = run_print_receipt_inner(&ctx, args, config(), store_info())
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("INVALID")),
            "{err:?}"
        );
    }
    assert_eq!(
        printer.printed_raw.lock().unwrap().len(),
        before,
        "a refused money field must print nothing"
    );

    // The completion event reports items + the fixed chrome lines.
    let events = sink.events("receipt:printed");
    assert_eq!(
        events.len(),
        4,
        "one event per successful print: {events:?}"
    );
    assert_eq!(events[0]["lines"], 6, "zero items plus six chrome lines");
}

#[tokio::test]
async fn run_print_receipt_inner_kot_explicit_target_and_low_paper() {
    let bridge = TestBridge::new();
    let default_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    let kitchen_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", default_printer.clone())
        .await;
    bridge
        .registry()
        .register_printer("kitchen", kitchen_printer.clone())
        .await;
    let ctx = bridge.ctx();
    let config = || receipt::ReceiptConfig::default();
    let store_info = || receipt::StoreInfo {
        name: "Kopi Senja".into(),
        address: String::default(),
        tax_id: None,
        tax_id_label: None,
    };

    // "kot" routes like "kitchen".
    let mut args = cash_sales_receipt_args();
    args.document_kind = Some("kot".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    assert_eq!(kitchen_printer.printed_raw.lock().unwrap().len(), 1);
    assert!(default_printer.printed_raw.lock().unwrap().is_empty());

    // An explicit target outranks the document kind.
    let mut args = cash_sales_receipt_args();
    args.document_kind = Some("kitchen".into());
    args.printer_target = Some("default".into());
    run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 1);
    assert_eq!(kitchen_printer.printed_raw.lock().unwrap().len(), 1);

    // Low paper warns and continues on the structured path too.
    default_printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Low,
        cover_open: false,
        drawer_open: false,
    });
    run_print_receipt_inner(&ctx, cash_sales_receipt_args(), config(), store_info())
        .await
        .unwrap();
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 2);

    // A print_raw HAL failure surfaces as Hardware, not a printed result.
    default_printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Ok,
        cover_open: false,
        drawer_open: false,
    });
    default_printer.set_next_error(kasirmu_hal::HalError::Timeout(900));
    let err = run_print_receipt_inner(&ctx, cash_sales_receipt_args(), config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Timeout,
                ..
            }
        ),
        "{err:?}"
    );
    assert_eq!(default_printer.printed_raw.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn raw_receipt_doors_emit_and_scoped_twin_refuses_fault() {
    // The unscoped raw door's success arm (event + line count, empty
    // body included) and the scoped twin's own fault/low-paper arms —
    // slice 12 pinned the scoped HAL error, not its status gate.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();

    let ok = print_receipt(
        &ctx,
        PrintReceiptArgs {
            body: "one\ntwo\nthree".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ok.printed_lines, 3);
    let ok = print_receipt(
        &ctx,
        PrintReceiptArgs {
            body: String::default(),
        },
    )
    .await
    .unwrap();
    assert_eq!(ok.printed_lines, 0, "an empty body is zero lines, not one");
    let events = sink.events("receipt:printed");
    assert_eq!(events.len(), 2);
    assert_eq!(events[0]["lines"], 3);
    assert_eq!(events[1]["lines"], 0);

    printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Ok,
        cover_open: true,
        drawer_open: false,
    });
    let err = print_receipt_scoped(
        &ctx,
        PrintReceiptArgs {
            body: "line".into(),
        },
        "tok",
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("not ready")),
        "{err:?}"
    );

    printer.set_status(kasirmu_hal::PrinterStatus {
        paper: kasirmu_hal::PaperStatus::Low,
        cover_open: false,
        drawer_open: false,
    });
    let ok = print_receipt_scoped(
        &ctx,
        PrintReceiptArgs {
            body: "line".into(),
        },
        "tok",
    )
    .await
    .expect("low paper continues on the scoped twin too");
    assert_eq!(ok.printed_lines, 1);
    assert_eq!(printer.printed.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn settlement_slips_use_store_currency_terminal_and_registered_target() {
    // EDC: no caller currency means the STORE default end to end (a USD
    // store's 12345 prints 123.45), and the slip names the terminal.
    let bridge = TestBridge::new().with_terminal_id("term-edc-19b");
    seed_session(&bridge, "tok");
    {
        let store = bridge.db_manager().open_store("default").unwrap();
        let guard = store.lock().expect("store db lock");
        platform_core::settings::Settings::set_default_currency(&guard, "USD")
            .expect("seed store currency");
    }
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();
    let ok = print_edc_settlement_slip_scoped(&ctx, edc_args(None, Some(12_345)), "tok")
        .await
        .unwrap();
    assert!(ok.printed);
    let text = raw_text(&printer);
    assert!(text.contains("123.45"), "store USD exponent: {text}");
    assert!(text.contains("term-edc-19b"), "slip names terminal: {text}");

    // A print_raw failure on the EDC slip surfaces as Hardware.
    printer.set_next_error(kasirmu_hal::HalError::Disconnected);
    let err = print_edc_settlement_slip_scoped(&ctx, edc_args(None, Some(100)), "tok")
        .await
        .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Disconnected,
                ..
            }
        ),
        "{err:?}"
    );

    // Kasbon: a REGISTERED target receives the slip, the default does
    // not, and the completion event fires.
    let sink = std::sync::Arc::new(Sink19b::default());
    let kasbon_bridge = TestBridge::new().with_emitter(sink.clone());
    let token = kasbon_bridge
        .token_granting(kasirmu_core::permissions::RECEIVABLES_VIEW)
        .await;
    let default_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    let office_printer =
        std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    kasbon_bridge
        .registry()
        .register_printer("default", default_printer.clone())
        .await;
    kasbon_bridge
        .registry()
        .register_printer("office", office_printer.clone())
        .await;
    let ok = print_kasbon_settlement_slip_scoped(
        &kasbon_bridge.ctx(),
        kasbon_args(Some("office")),
        &token,
    )
    .await
    .unwrap();
    assert!(ok.printed);
    assert_eq!(office_printer.printed_raw.lock().unwrap().len(), 1);
    assert!(
        default_printer.printed_raw.lock().unwrap().is_empty(),
        "a registered target must not also print on the default"
    );
    assert_eq!(sink.events("receipt:printed").len(), 1);
    assert_eq!(sink.events("receipt:printed")[0]["lines"], 14);

    // Kasbon print_raw failure surfaces as Hardware too.
    office_printer.set_next_error(kasirmu_hal::HalError::Timeout(400));
    let err = print_kasbon_settlement_slip_scoped(
        &kasbon_bridge.ctx(),
        kasbon_args(Some("office")),
        &token,
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Timeout,
                ..
            }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn discover_hardware_scoped_answers_behind_a_valid_session() {
    // The success arm: real USB enumeration answers (possibly empty on
    // a headless host) instead of refusing an authorised (Staff)
    // session. The probe folds enumeration failure into an empty list
    // by design, so Ok is the contract on every host.
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let devices = discover_hardware_scoped(&bridge.ctx(), "tok")
        .await
        .expect("an authorised session must get the discovery answer");
    for device in &devices {
        assert!(
            device.vid != 0 || device.pid != 0,
            "every discovered device carries a USB identity: {device:?}"
        );
    }
}

#[test]
fn ids_for_mode_disabled_spellings_and_case_are_vetoes() {
    // The settings card's other off spellings, with the trim/case
    // normalisation the mode read applies.
    for mode in ["disabled", " Disabled ", "NONE", " Keyboard "] {
        let got =
            crate::hardware::ids_for_mode(ids_of(&["scanner:usb:1", "scanner:serial:COM7"]), mode);
        assert!(got.is_empty(), "mode {mode:?} must offer nothing");
    }
    let got = crate::hardware::ids_for_mode(
        ids_of(&["scanner:usb:1", "scanner:serial:COM7"]),
        " SERIAL ",
    );
    assert_eq!(got, ids_of(&["scanner:serial:COM7"]));
}

// ── slice 28a: item money arms, grouping refusal, scanner stop, display ──
// connect contract, discovery mapping, poisoned store locks.
//
// The uncovered residue was the line-item total/tax conversions (the
// existing refusal failed at unit price first), the grouping-separator
// read failure, the scanner poll loop's empty/stop arms, the USB probe
// error mapping, and every scoped door's poisoned-lock refusal. The
// display cases additionally pin a contract bug: `connect` returns the
// connected instance, and show/clear must act on it.

#[tokio::test]
async fn s28a_line_item_total_and_tax_money_refuse_independently() {
    let bridge = TestBridge::new();
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();
    let config = || receipt::ReceiptConfig::default();
    let store_info = || receipt::StoreInfo {
        name: "Kopi Senja".into(),
        address: String::default(),
        tax_id: None,
        tax_id_label: None,
    };
    let item = |total_currency: &str, tax: Option<MoneyDto>| LineItemDto {
        name: "Nasi Goreng".into(),
        quantity: 1,
        unit_price: MoneyDto {
            minor_units: 35_000,
            currency: "IDR".into(),
        },
        total_price: MoneyDto {
            minor_units: 35_000,
            currency: total_currency.into(),
        },
        tax_amount: tax,
        note: Some("pedas".into()),
    };

    // Unit price valid, total malformed: the total conversion refuses.
    let mut args = cash_sales_receipt_args();
    args.items.push(item("INVALID", None));
    let err = run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("INVALID")),
        "{err:?}"
    );

    // Unit and total valid, tax malformed: the tax conversion refuses.
    let mut args = cash_sales_receipt_args();
    args.items.push(item(
        "IDR",
        Some(MoneyDto {
            minor_units: 3_500,
            currency: "INVALID".into(),
        }),
    ));
    let err = run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("INVALID")),
        "{err:?}"
    );
    assert!(
        printer.printed_raw.lock().unwrap().is_empty(),
        "a refused item money field must print nothing"
    );

    // A fully valid item with tax and note prints.
    let mut args = cash_sales_receipt_args();
    args.items.push(item(
        "IDR",
        Some(MoneyDto {
            minor_units: 3_500,
            currency: "IDR".into(),
        }),
    ));
    let ok = run_print_receipt_inner(&ctx, args, config(), store_info())
        .await
        .unwrap();
    assert!(ok.printed);
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
    assert!(
        raw_text(&printer).contains("Nasi Goreng"),
        "the valid item must reach paper: {}",
        raw_text(&printer)
    );
}

#[test]
fn s28a_unreadable_grouping_separator_refuses_instead_of_defaulting() {
    // Only the grouping key is unreadable (BLOB value); every earlier
    // settings read answers absent, so control reaches the grouping
    // read, whose failure must refuse rather than silently regroup
    // every amount on the receipt.
    let bridge = TestBridge::new();
    let store = bridge.db_manager().open_store("default").unwrap();
    let guard = store.lock().expect("store db lock");
    guard
        .execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, x'80', '')",
            rusqlite::params![kasirmu_core::settings::keys::CURRENCY_THOUSANDS_SEPARATOR],
        )
        .expect("seed unreadable grouping value");
    let err = read_receipt_config_for_scope(&guard, None).unwrap_err();
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "a failed grouping read must surface as Core, got {err:?}"
    );
}

#[tokio::test]
async fn s28a_scanner_empty_polls_continue_and_stop_breaks_the_loop() {
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = ScriptedScanner::new(vec![ConnectStep::Ok], vec![]);
    let driver = std::sync::Arc::new(scanner.clone());
    let driver_weak = std::sync::Arc::downgrade(&driver);
    bridge
        .registry()
        .register_scanner("scanner:hid:s28a", driver)
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:hid:s28a", "tok")
        .await
        .unwrap();
    // Empty polls (Ok(None)) keep the loop alive: several poll cycles
    // pass with nothing emitted and no error.
    for _ in 0..100 {
        if scanner.poll_calls() >= 3 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        scanner.poll_calls() >= 3,
        "empty polls must keep polling, got {}",
        scanner.poll_calls()
    );
    assert!(sink.events("barcode:scanned").is_empty());
    assert!(sink.events("barcode:error").is_empty());

    stop_scanner_scoped(&ctx, "tok").await.unwrap();
    // Let the task observe the cancel (absorbing at most one in-flight
    // poll), then prove the loop broke: the poll count must freeze.
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    let frozen = scanner.poll_calls();
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    assert_eq!(
        scanner.poll_calls(),
        frozen,
        "a stopped scanner must not keep polling"
    );

    // The poll task itself must have ended, not merely stopped
    // polling: dropping the bridge (and with it the registry's driver
    // handle) leaves no owner once the task releases its driver. A
    // loop that kept spinning on the fired cancel channel would hold
    // the driver forever.
    drop(ctx);
    drop(bridge);
    for _ in 0..100 {
        if driver_weak.upgrade().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        driver_weak.upgrade().is_none(),
        "the stopped scanner task must release its driver"
    );
}

#[test]
fn s28a_discovery_probe_failure_is_internal_not_an_empty_list() {
    let err =
        map_discovery(Err(kasirmu_hal::HalError::NotFound("usb bus gone".into()))).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("hardware discovery failed") && m.contains("usb bus gone")),
        "{err:?}"
    );
    assert!(map_discovery(Ok(Vec::new())).unwrap().is_empty());
}

#[tokio::test]
async fn s28a_kasbon_without_target_or_default_printer_refuses_by_name() {
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::RECEIVABLES_VIEW)
        .await;
    let err = print_kasbon_settlement_slip_scoped(&bridge.ctx(), kasbon_args(None), &token)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no receipt printer registered")),
        "{err:?}"
    );
}

/// Poison a store connection mutex the way a panicking holder would.
fn poison_store(bridge: &TestBridge, store_id: &str) {
    let store = bridge.db_manager().open_store(store_id).unwrap();
    let handle = std::thread::spawn(move || {
        let _guard = store.lock().unwrap();
        panic!("s28a poison the store lock");
    });
    assert!(handle.join().is_err());
}

#[tokio::test]
async fn s28a_poisoned_store_lock_refuses_each_scoped_print_door() {
    // Sales receipt (session store "store-pin" via token_granting;
    // sales:process passes the print gate, the advisory payments:cash
    // pulse check failing closed must not block reaching the lock).
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    poison_store(&bridge, "store-pin");
    let err = print_sales_receipt_scoped(&bridge.ctx(), &token, cash_sales_receipt_args())
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("store db lock")),
        "sales: {err:?}"
    );

    // EDC settlement (session store "default" via seed_session).
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    poison_store(&bridge, "default");
    let err = print_edc_settlement_slip_scoped(&bridge.ctx(), edc_args(None, Some(100)), "tok")
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("locking store db")),
        "edc: {err:?}"
    );

    // Kasbon settlement (session store "store-pin" via token_granting).
    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::RECEIVABLES_VIEW)
        .await;
    poison_store(&bridge, "store-pin");
    let err = print_kasbon_settlement_slip_scoped(&bridge.ctx(), kasbon_args(None), &token)
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("locking store db")),
        "kasbon: {err:?}"
    );
}

// A display whose registered original is NOT connected: show/clear on
// it fail "not connected", and only the instance `connect` returns can
// show/clear. This is the trait contract a non-sharing driver presents.
#[derive(Default)]
struct DisplayScript {
    fail_connect: bool,
    fail_show: bool,
    fail_clear: bool,
    connects: usize,
    shown: Vec<(String, String)>,
    clears: usize,
}

#[derive(Clone, Default)]
struct ScriptedDisplay {
    script: std::sync::Arc<std::sync::Mutex<DisplayScript>>,
    connected: bool,
}

impl ScriptedDisplay {
    fn new(fail_connect: bool, fail_show: bool, fail_clear: bool) -> Self {
        Self {
            script: std::sync::Arc::new(std::sync::Mutex::new(DisplayScript {
                fail_connect,
                fail_show,
                fail_clear,
                ..DisplayScript::default()
            })),
            connected: false,
        }
    }
}

impl kasirmu_hal::CustomerDisplay for ScriptedDisplay {
    fn connect<'life0, 'async_trait>(
        &'life0 self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<Box<dyn kasirmu_hal::CustomerDisplay>, kasirmu_hal::HalError>,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let script = self.script.clone();
        Box::pin(async move {
            let mut guard = script.lock().unwrap();
            guard.connects += 1;
            if guard.fail_connect {
                return Err(kasirmu_hal::HalError::NotFound("display port gone".into()));
            }
            Ok(Box::new(ScriptedDisplay {
                script: script.clone(),
                connected: true,
            }) as Box<dyn kasirmu_hal::CustomerDisplay>)
        })
    }

    fn show<'life0, 'life1, 'async_trait>(
        &'life0 self,
        content: &'life1 DisplayContent,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), kasirmu_hal::HalError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let script = self.script.clone();
        let connected = self.connected;
        let lines = (content.line1.clone(), content.line2.clone());
        Box::pin(async move {
            if !connected {
                return Err(kasirmu_hal::HalError::NotFound(
                    "display not connected".into(),
                ));
            }
            let mut guard = script.lock().unwrap();
            if guard.fail_show {
                return Err(kasirmu_hal::HalError::Protocol(
                    "display write garbled".into(),
                ));
            }
            guard.shown.push(lines);
            Ok(())
        })
    }

    fn clear<'life0, 'async_trait>(
        &'life0 self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), kasirmu_hal::HalError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        let script = self.script.clone();
        let connected = self.connected;
        Box::pin(async move {
            if !connected {
                return Err(kasirmu_hal::HalError::NotFound(
                    "display not connected".into(),
                ));
            }
            let mut guard = script.lock().unwrap();
            if guard.fail_clear {
                return Err(kasirmu_hal::HalError::Protocol(
                    "display clear garbled".into(),
                ));
            }
            guard.clears += 1;
            Ok(())
        })
    }

    fn set_brightness<'life0, 'async_trait>(
        &'life0 self,
        _level: f32,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), kasirmu_hal::HalError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async { Ok(()) })
    }

    fn device_info(&self) -> kasirmu_hal::DeviceInfo {
        kasirmu_hal::DeviceInfo::new("scripted", "ScriptedDisplay", "s28a")
    }
}

#[tokio::test]
async fn s28a_display_show_and_clear_act_on_the_connected_instance() {
    let bridge = TestBridge::new();
    seed_session(&bridge, "tok");
    let display = ScriptedDisplay::new(false, false, false);
    bridge
        .registry()
        .register_display("pole-s28a", std::sync::Arc::new(display.clone()))
        .await;
    let ctx = bridge.ctx();

    display_show_scoped(
        &ctx,
        DisplayShowArgs {
            display_id: "pole-s28a".into(),
            line1: "TOTAL".into(),
            line2: "Rp15.000".into(),
        },
        "tok",
    )
    .await
    .expect("show must land on the connected instance");
    // Clear before/without a prior show on this handle also connects.
    display_clear_scoped(&ctx, "pole-s28a", "tok")
        .await
        .expect("clear must connect first, then clear the connected instance");

    let guard = display.script.lock().unwrap();
    assert_eq!(guard.connects, 2, "show and clear each connect");
    assert_eq!(
        guard.shown,
        vec![("TOTAL".to_string(), "Rp15.000".to_string())]
    );
    assert_eq!(guard.clears, 1);
}

#[tokio::test]
async fn s28a_display_connect_show_and_clear_failures_surface_as_hardware() {
    for (fail_connect, fail_show, fail_clear, needle) in [
        (true, false, false, "display port gone"),
        (false, true, false, "display write garbled"),
        (false, false, true, "display clear garbled"),
    ] {
        let bridge = TestBridge::new();
        seed_session(&bridge, "tok");
        let display = ScriptedDisplay::new(fail_connect, fail_show, fail_clear);
        bridge
            .registry()
            .register_display("pole-s28a", std::sync::Arc::new(display))
            .await;
        let ctx = bridge.ctx();
        let err = if fail_clear {
            display_clear_scoped(&ctx, "pole-s28a", "tok")
                .await
                .unwrap_err()
        } else {
            display_show_scoped(
                &ctx,
                DisplayShowArgs {
                    display_id: "pole-s28a".into(),
                    line1: "a".into(),
                    line2: "b".into(),
                },
                "tok",
            )
            .await
            .unwrap_err()
        };
        assert!(
            matches!(&err, BridgeError::Hardware { message, .. } if message.contains(needle)),
            "{needle}: {err:?}"
        );
    }
}

// A printer whose status query itself fails: the raw door must refuse
// before printing, and a print failure after a healthy status must
// surface rather than report printed lines.
#[derive(Clone, Default)]
struct StatusFailPrinter {
    printed: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl kasirmu_hal::ReceiptPrinter for StatusFailPrinter {
    fn print_receipt<'life0, 'life1, 'async_trait>(
        &'life0 self,
        body: &'life1 str,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<(), kasirmu_hal::HalError>>
                + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        'life1: 'async_trait,
        Self: 'async_trait,
    {
        let printed = self.printed.clone();
        let body = body.to_owned();
        Box::pin(async move {
            printed.lock().unwrap().push(body);
            Ok(())
        })
    }

    fn get_status<'life0, 'async_trait>(
        &'life0 self,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<
                    Output = Result<kasirmu_hal::PrinterStatus, kasirmu_hal::HalError>,
                > + Send
                + 'async_trait,
        >,
    >
    where
        'life0: 'async_trait,
        Self: 'async_trait,
    {
        Box::pin(async {
            Err(kasirmu_hal::HalError::Protocol(
                "status response garbled".into(),
            ))
        })
    }

    fn device_info(&self) -> kasirmu_hal::DeviceInfo {
        kasirmu_hal::DeviceInfo::new("scripted", "StatusFailPrinter", "s28a")
    }
}

#[tokio::test]
async fn s28a_raw_print_refuses_on_status_failure_and_surfaces_print_failure() {
    let bridge = TestBridge::new();
    let printer = StatusFailPrinter::default();
    bridge
        .registry()
        .register_printer("default", std::sync::Arc::new(printer.clone()))
        .await;
    let err = print_receipt(
        &bridge.ctx(),
        PrintReceiptArgs {
            body: "line".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Hardware { message, .. } if message.contains("status response garbled")),
        "{err:?}"
    );
    assert!(
        printer.printed.lock().unwrap().is_empty(),
        "a failed status query must print nothing"
    );

    // Healthy status, failing print: Hardware, not a printed count.
    let bridge = TestBridge::new();
    let mock = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    mock.set_next_error(kasirmu_hal::HalError::Disconnected);
    bridge
        .registry()
        .register_printer("default", mock.clone())
        .await;
    let err = print_receipt(
        &bridge.ctx(),
        PrintReceiptArgs {
            body: "line".into(),
        },
    )
    .await
    .unwrap_err();
    assert!(
        matches!(
            &err,
            BridgeError::Hardware {
                sub_kind: kasirmu_hal::HalErrorKind::Disconnected,
                ..
            }
        ),
        "{err:?}"
    );
    assert!(mock.printed.lock().unwrap().is_empty());
}

#[tokio::test]
async fn s28a_stopping_a_scanner_during_connect_cancels_the_attempt() {
    // A connect that hangs (Bluetooth link never coming up) must not
    // pin the task: stopping during the attempt ends it and releases
    // the driver, exactly as stopping during backoff or polling does.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink.clone());
    seed_session(&bridge, "tok");
    let scanner = ScriptedScanner::new(vec![ConnectStep::Hang], vec![]);
    let driver = std::sync::Arc::new(scanner.clone());
    let driver_weak = std::sync::Arc::downgrade(&driver);
    bridge
        .registry()
        .register_scanner("scanner:bt:s28a", driver)
        .await;
    let ctx = bridge.ctx();

    start_scanner_scoped(&ctx, "scanner:bt:s28a", "tok")
        .await
        .unwrap();
    for _ in 0..100 {
        if scanner.connect_calls() >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(scanner.connect_calls(), 1, "the connect attempt must start");

    stop_scanner_scoped(&ctx, "tok").await.unwrap();
    drop(ctx);
    drop(bridge);
    for _ in 0..100 {
        if driver_weak.upgrade().is_none() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert!(
        driver_weak.upgrade().is_none(),
        "stopping during connect must end the task and release the driver"
    );
    assert!(sink.events("barcode:scanned").is_empty());
    assert!(sink.events("barcode:error").is_empty());
}

// ── BRIDGE-7 slice A: hardware door permission gates ─────────────────
// The ten scoped hardware doors that were session-only now name a
// permission, chosen so the legitimate flows keep working: Staff cashiers
// hold `sales:process` + `payments:cash`/`payments:settle`, the EOD raw
// print also answers to `reports:view`, warehouse scanning to
// `inventory:view`, and hardware discovery to `settings:read`. Each case
// below pins BOTH arms with single-permission fixtures: a session lacking
// the named permission (a `sales:view`-only, Auditor-shaped grant unless a
// neighbouring permission is the sharper counter-example) is refused with
// `PermissionDenied` before any device side effect, and each satisfying
// grant still gets through — so a gate swapped to any other permission, or
// an or-gate collapsed to one arm, turns these red.

#[tokio::test]
async fn bridge7_print_receipt_requires_sales_process_or_reports_view() {
    // Arbitrary caller-supplied text to the printer: the EOD caller holds
    // reports:view, a cashier holds sales:process, sales:view alone is
    // neither.
    let bridge = TestBridge::new();
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();
    let body = || PrintReceiptArgs {
        body: "EOD summary".into(),
    };

    let denied = bridge
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let err = print_receipt_scoped(&ctx, body(), &denied)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "sales:view alone must not print arbitrary text: {err:?}"
    );
    assert!(
        printer.printed.lock().unwrap().is_empty(),
        "a denied print must reach no printer"
    );

    for permission in [
        kasirmu_core::permissions::REPORTS_VIEW,
        kasirmu_core::permissions::SALES_PROCESS,
    ] {
        let token = bridge.token_granting(permission).await;
        let ok = print_receipt_scoped(&ctx, body(), &token).await.unwrap();
        assert_eq!(ok.printed_lines, 1, "{permission} must print");
    }
    assert_eq!(printer.printed.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn bridge7_print_sales_receipt_requires_sales_process() {
    // Printing hard-requires sales:process. Neither neighbouring grant
    // substitutes: payments:cash (the advisory drawer-pulse permission)
    // and reports:view (the EOD raw-print arm) both refuse, with nothing
    // printed and no drawer pulse. The satisfying arms are pinned above:
    // sales:process alone prints without pulsing, and the Staff
    // sales:process + payments:cash grant prints and pulses once.
    let bridge = TestBridge::new();
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let drawer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCashDrawer::default());
    bridge
        .registry()
        .register_cash_drawer("default", drawer.clone())
        .await;
    let ctx = bridge.ctx();

    for permission in [
        kasirmu_core::permissions::PAYMENTS_CASH,
        kasirmu_core::permissions::REPORTS_VIEW,
    ] {
        let token = bridge.token_granting(permission).await;
        let err = print_sales_receipt_scoped(&ctx, &token, cash_sales_receipt_args())
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "{permission} alone must not print a sales receipt: {err:?}"
        );
    }
    assert!(
        printer.printed_raw.lock().unwrap().is_empty(),
        "a denied sales print must reach no printer"
    );
    assert_eq!(
        drawer.open_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a denied sales print must not pulse the drawer"
    );
}

#[tokio::test]
async fn bridge7_print_edc_settlement_slip_requires_payments_settle() {
    // The settlement slip is a payments-settlement document: Staff hold
    // payments:settle for it. payments:cash and sales:process are the
    // neighbouring cashier grants and neither substitutes.
    let bridge = TestBridge::new();
    let printer = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockReceiptPrinter::default());
    bridge
        .registry()
        .register_printer("default", printer.clone())
        .await;
    let ctx = bridge.ctx();

    for permission in [
        kasirmu_core::permissions::PAYMENTS_CASH,
        kasirmu_core::permissions::SALES_PROCESS,
    ] {
        let token = bridge.token_granting(permission).await;
        let err = print_edc_settlement_slip_scoped(&ctx, edc_args(Some("USD"), Some(100)), &token)
            .await
            .unwrap_err();
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "{permission} alone must not print the EDC settlement slip: {err:?}"
        );
    }
    assert!(
        printer.printed_raw.lock().unwrap().is_empty(),
        "a denied settlement slip must reach no printer"
    );

    let token = bridge
        .token_granting(kasirmu_core::permissions::PAYMENTS_SETTLE)
        .await;
    let ok = print_edc_settlement_slip_scoped(&ctx, edc_args(Some("USD"), Some(100)), &token)
        .await
        .unwrap();
    assert!(ok.printed, "payments:settle must print the slip");
    assert_eq!(printer.printed_raw.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn bridge7_scanner_doors_require_sales_process_or_inventory_view() {
    // Checkout scanning rides sales:process; warehouse scanning rides
    // inventory:view. All three doors (list/start/stop) share the gate,
    // and a denied start must never connect the driver.
    let sink = std::sync::Arc::new(Sink19b::default());
    let bridge = TestBridge::new().with_emitter(sink);
    let scanner = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockBarcodeScanner::default());
    bridge
        .registry()
        .register_scanner("scanner:hid:bridge7", scanner.clone())
        .await;
    let ctx = bridge.ctx();

    let denied = bridge
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    for err in [
        list_scanners_scoped(&ctx, &denied).await.unwrap_err(),
        start_scanner_scoped(&ctx, "scanner:hid:bridge7", &denied)
            .await
            .unwrap_err(),
        stop_scanner_scoped(&ctx, &denied).await.unwrap_err(),
    ] {
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "sales:view alone must not drive the scanner: {err:?}"
        );
    }
    assert_eq!(
        scanner
            .connect_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a denied start must not connect the scanner"
    );

    for permission in [
        kasirmu_core::permissions::INVENTORY_VIEW,
        kasirmu_core::permissions::SALES_PROCESS,
    ] {
        let token = bridge.token_granting(permission).await;
        let listed = list_scanners_scoped(&ctx, &token).await.unwrap();
        assert_eq!(
            listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(),
            ["scanner:hid:bridge7"],
            "{permission} must list scanners"
        );
        start_scanner_scoped(&ctx, "scanner:hid:bridge7", &token)
            .await
            .unwrap_or_else(|e| panic!("{permission} must start the scanner: {e:?}"));
        stop_scanner_scoped(&ctx, &token)
            .await
            .unwrap_or_else(|e| panic!("{permission} must stop the scanner: {e:?}"));
    }
}

#[tokio::test]
async fn bridge7_display_doors_require_sales_process() {
    // The customer pole display is part of the checkout surface: list,
    // show and clear all ride sales:process, and a denied show/clear
    // must leave the display untouched.
    let bridge = TestBridge::new();
    let display = std::sync::Arc::new(kasirmu_hal::drivers::mock::MockCustomerDisplay::default());
    bridge
        .registry()
        .register_display("pole-bridge7", display.clone())
        .await;
    let ctx = bridge.ctx();
    let show = || DisplayShowArgs {
        display_id: "pole-bridge7".into(),
        line1: "TOTAL".into(),
        line2: "Rp15.000".into(),
    };

    let denied = bridge
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    for err in [
        list_displays_scoped(&ctx, &denied).await.unwrap_err(),
        display_show_scoped(&ctx, show(), &denied)
            .await
            .unwrap_err(),
        display_clear_scoped(&ctx, "pole-bridge7", &denied)
            .await
            .unwrap_err(),
    ] {
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "sales:view alone must not drive the display: {err:?}"
        );
    }
    assert_eq!(
        display.show_calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a denied show must not reach the display"
    );
    assert_eq!(
        display
            .clear_calls
            .load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a denied clear must not reach the display"
    );
    assert!(display.last_content().is_none());

    let token = bridge
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    assert_eq!(
        list_displays_scoped(&ctx, &token).await.unwrap(),
        ["pole-bridge7"]
    );
    display_show_scoped(&ctx, show(), &token).await.unwrap();
    assert!(display.last_content().is_some());
    display_clear_scoped(&ctx, "pole-bridge7", &token)
        .await
        .unwrap();
    assert!(display.last_content().is_none());
}

#[tokio::test]
async fn bridge7_discover_hardware_requires_sales_process_or_settings_read() {
    // USB discovery serves checkout device checks (sales:process) and
    // the settings hardware card (settings:read); sales:view is neither.
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();

    let denied = bridge
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    let err = discover_hardware_scoped(&ctx, &denied).await.unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "sales:view alone must not discover hardware: {err:?}"
    );

    for permission in [
        kasirmu_core::permissions::SETTINGS_READ,
        kasirmu_core::permissions::SALES_PROCESS,
    ] {
        let token = bridge.token_granting(permission).await;
        discover_hardware_scoped(&ctx, &token)
            .await
            .unwrap_or_else(|e| panic!("{permission} must discover hardware: {e:?}"));
    }
}
