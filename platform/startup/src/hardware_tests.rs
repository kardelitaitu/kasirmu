//! Startup hardware registration — profile mapping and profile loading.

use std::path::Path;

use platform_core::terminal_profile::TerminalProfile;
use rusqlite::Connection;

use super::*;
use kasirmu_hal::bootstrap::Connection as HalConnection;

/// Build a profile from a partial JSON object. Every field carries a serde
/// default, so this also pins forward-compatibility: an old profile missing
/// newer keys must still load.
fn profile(json: &str) -> TerminalProfile {
    serde_json::from_str(json).expect("profile fields all have serde defaults")
}

fn create_profiles_table(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE hardware_profiles (
             terminal_id    TEXT PRIMARY KEY,
             profile_json   TEXT NOT NULL,
             schema_version INTEGER NOT NULL DEFAULT 1,
             updated_at     TEXT NOT NULL DEFAULT ''
         );",
    )
    .expect("create table");
}

fn put_profile(conn: &Connection, terminal_id: &str, json: &str) {
    conn.execute(
        "INSERT INTO hardware_profiles (terminal_id, profile_json) VALUES (?1, ?2)",
        rusqlite::params![terminal_id, json],
    )
    .expect("insert profile");
}

// ── config_from_profile ──────────────────────────────────────────────

#[test]
fn every_profile_turns_scanner_autodetect_on() {
    // Barcode input depends on it: start_scanner_scoped looks the device up
    // by id and useBarcodeScanner.ts auto-detects with scanners[0], so with
    // nothing registering scanners both clients silently lose scanning.
    // Tested on an empty profile too — a first run has no printer configured
    // and must still see its scanner.
    for json in ["{}", r#"{"printer_connection":"disabled"}"#] {
        let cfg = config_from_profile(&profile(json));
        assert!(
            cfg.autodetect_scanners,
            "profile {json} must still enumerate scanners"
        );
    }
}

#[test]
fn autodetect_is_not_reported_as_a_configured_device() {
    // A fresh install enumerates but has configured nothing; if the flag
    // counted, the startup log would claim hardware the operator never set
    // up and is_empty() would never be true.
    let cfg = config_from_profile(&profile("{}"));
    assert!(cfg.is_empty(), "an empty profile configures no device");
    assert_eq!(cfg.len(), 0);
    assert!(cfg.autodetect_scanners);
}

#[test]
fn a_network_printer_becomes_the_id_the_receipt_path_looks_up() {
    let cfg = config_from_profile(&profile(
        r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100"}"#,
    ));
    assert_eq!(cfg.printers.len(), 1);
    assert_eq!(cfg.printers[0].id, MAIN_PRINTER_ID);
    assert_eq!(
        cfg.printers[0].connection,
        HalConnection::Network {
            addr: "10.0.0.5:9100".into()
        }
    );
}

#[test]
fn kitchen_and_main_printers_get_distinct_ids() {
    let cfg = config_from_profile(&profile(
        r#"{
            "printer_connection":"network","printer_device_path":"10.0.0.5:9100",
            "kitchen_printer_connection":"network","kitchen_printer_device_path":"10.0.0.6:9100"
        }"#,
    ));
    assert_eq!(cfg.printers.len(), 2);
    // Literal ids, not the constants: the receipt/KDS paths look up
    // exactly these strings, and asserting MAIN_PRINTER_ID against
    // itself let "default" -> "main" survive mutation.
    assert_eq!(cfg.printers[0].id, "default");
    assert_eq!(cfg.printers[1].id, "kitchen");
}

#[test]
fn a_disabled_kitchen_printer_does_not_shadow_a_working_one() {
    let cfg = config_from_profile(&profile(
        r#"{
            "printer_connection":"network","printer_device_path":"10.0.0.5:9100",
            "kitchen_printer_connection":"disabled","kitchen_printer_device_path":"10.0.0.6:9100"
        }"#,
    ));
    assert_eq!(cfg.printers.len(), 1);
    assert_eq!(cfg.printers[0].id, MAIN_PRINTER_ID);
}

#[test]
fn auto_and_none_and_blank_are_not_connections() {
    // "auto" is the profile default. Treating it as a connection would
    // register a device the operator never chose.
    for kind in ["auto", "none", "disabled", "", "usb-but-typed-wrong"] {
        let cfg = config_from_profile(&profile(&format!(
            r#"{{"printer_connection":"{kind}","printer_device_path":"10.0.0.5:9100"}}"#
        )));
        assert_eq!(
            cfg.printers.len(),
            0,
            "{kind:?} must not register a printer"
        );
    }
}

#[test]
fn usb_is_a_connection_even_without_an_address() {
    // The HAL resolves it by enumerating the bus, so the profile saying
    // "usb" with no path is meaningful and must survive the mapping.
    let cfg = config_from_profile(&profile(r#"{"printer_connection":"usb"}"#));
    assert_eq!(cfg.printers.len(), 1);
    assert_eq!(cfg.printers[0].connection, HalConnection::Usb);
}

#[test]
fn serial_maps_to_serial_so_the_hal_can_report_it() {
    // The mapping does not decide what is supported; it forwards the
    // operator's intent and apply_config reports the missing driver.
    let cfg = config_from_profile(&profile(
        r#"{"printer_connection":"serial","printer_device_path":"COM3"}"#,
    ));
    assert_eq!(
        cfg.printers[0].connection,
        HalConnection::Serial {
            port: "COM3".into(),
            baud: 9600
        }
    );
}

#[test]
fn an_unconfigured_profile_describes_no_devices() {
    let cfg = config_from_profile(&profile("{}"));
    // Default printer_connection is "auto", default kitchen is "network"
    // with an empty path; neither is usable.
    assert!(cfg.is_empty(), "{cfg:?}");
}

#[test]
fn scanner_and_scale_settings_produce_no_drivers() {
    // Documented gaps, asserted so they cannot be "fixed" by guessing an id.
    let cfg = config_from_profile(&profile(
        r#"{
            "scanner_device_id":"vid:0x0c2e pid:0x0200","scanner_input_mode":"keyboard",
            "scale_connection":"serial","scale_device_path":"COM5","scale_baud_rate":9600
        }"#,
    ));
    assert!(cfg.is_empty());
}

#[test]
fn the_info_recorded_names_the_transport_and_address() {
    let cfg = config_from_profile(&profile(
        r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100"}"#,
    ));
    let info = &cfg.printers[0].info;
    assert_eq!(info.vendor, "configured");
    assert_eq!(info.model, "printer");
    assert_eq!(info.serial, "10.0.0.5:9100");
}

// ── load_profile ─────────────────────────────────────────────────────

#[test]
fn the_database_row_wins_over_the_file() {
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);
    put_profile(
        &conn,
        "term-1",
        r#"{"printer_connection":"network","printer_device_path":"1.1.1.1:9100"}"#,
    );

    // A file that disagrees must lose.
    let path = TerminalProfile::profile_path(dir.path(), "term-1");
    let from_file = profile(r#"{"printer_connection":"usb"}"#);
    from_file.save(&path).expect("save file profile");

    let loaded = load_profile(&conn, "term-1", dir.path()).expect("db row loads");
    assert_eq!(loaded.printer_device_path, "1.1.1.1:9100");
}

#[test]
fn a_missing_database_row_falls_back_to_the_file() {
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);

    let path = TerminalProfile::profile_path(dir.path(), "term-2");
    profile(r#"{"printer_connection":"serial","printer_device_path":"COM4"}"#)
        .save(&path)
        .expect("save file profile");

    let loaded = load_profile(&conn, "term-2", dir.path()).expect("file loads");
    assert_eq!(loaded.printer_connection, "serial");
    assert_eq!(loaded.printer_device_path, "COM4");
}

#[test]
fn an_unparsable_database_row_falls_back_instead_of_failing_startup() {
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);
    put_profile(&conn, "term-3", "{ not json");

    let path = TerminalProfile::profile_path(dir.path(), "term-3");
    profile(r#"{"printer_connection":"usb"}"#)
        .save(&path)
        .expect("save file profile");

    let loaded = load_profile(&conn, "term-3", dir.path()).expect("falls back to the file");
    assert_eq!(loaded.printer_connection, "usb");
}

/// HARDWARE-READ-FAILOPEN-01. The row read used `.ok()`, so a FAILED query — a missing
/// table is the cleanest stand-in for a schema mismatch or a corrupt DB — was
/// indistinguishable from "no row yet", and the absent case falls through to the profile
/// file. Boot then registered the file's devices, which the settings screen (which
/// propagates the read failure) could never have shown.
#[test]
fn a_failed_row_read_does_not_resurrect_the_profile_file() {
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    // Deliberately NO hardware_profiles table: every read fails.
    let path = TerminalProfile::profile_path(dir.path(), "term-4");
    profile(r#"{"printer_connection":"serial","printer_device_path":"COM4"}"#)
        .save(&path)
        .expect("save file profile");

    assert!(
        load_profile(&conn, "term-4", dir.path()).is_none(),
        "a failed read must register nothing, not resurrect the superseded file"
    );
}

#[test]
fn no_profile_anywhere_is_none_not_a_panic() {
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);
    assert!(load_profile(&conn, "ghost", dir.path()).is_none());
}

#[test]
fn a_missing_table_does_not_panic_either() {
    // First run before migrations, or a store db that never got the table.
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    assert!(load_profile(&conn, "term-1", dir.path()).is_none());
}

// ── register_hardware ────────────────────────────────────────────────

/// Report entries for devices the operator named.
///
/// Scanner ids come from enumeration, so they depend on what happens to be
/// plugged into the machine running the test — asserting a total count here
/// would pass on a bare CI box and fail on a developer's desk. Every
/// assertion about "what the profile configured" filters through this.
fn configured(registered: &[String]) -> Vec<String> {
    registered
        .iter()
        .filter(|id| !id.starts_with("scanner:"))
        .cloned()
        .collect()
}

fn scanner_entries(registered: &[String]) -> Vec<String> {
    registered
        .iter()
        .filter(|id| id.starts_with("scanner:"))
        .cloned()
        .collect()
}

#[tokio::test]
async fn register_hardware_makes_the_default_printer_resolvable() {
    let registry = DriverRegistry::default();
    let prof = profile(r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100"}"#);
    let report = register_hardware(&registry, &prof).await;
    assert!(report.ok(), "{report}");
    assert_eq!(
        configured(&report.registered),
        [format!("printer:{MAIN_PRINTER_ID}")],
        "the report keys entries as \"<category>:<id>\""
    );
    assert!(
        registry.printer(MAIN_PRINTER_ID).await.is_some(),
        "the whole point: this lookup used to always return None"
    );
}

#[tokio::test]
async fn disabling_a_printer_unbinds_it_and_its_companion_drawer_live() {
    let registry = DriverRegistry::default();
    let both = profile(
        r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100","kitchen_printer_connection":"network","kitchen_printer_device_path":"10.0.0.6:9100"}"#,
    );
    register_hardware(&registry, &both).await;
    assert!(registry.printer(MAIN_PRINTER_ID).await.is_some());
    assert!(registry.cash_drawer(MAIN_PRINTER_ID).await.is_some());
    assert!(registry.printer(KITCHEN_PRINTER_ID).await.is_some());

    // Disable only the main printer: it and its drawer kick must unbind
    // without a restart, and the kitchen binding must survive untouched.
    let kitchen_only = profile(
        r#"{"printer_connection":"disabled","kitchen_printer_connection":"network","kitchen_printer_device_path":"10.0.0.6:9100"}"#,
    );
    register_hardware(&registry, &kitchen_only).await;
    assert!(
        registry.printer(MAIN_PRINTER_ID).await.is_none(),
        "a disabled printer must not stay bound until restart"
    );
    assert!(
        registry.cash_drawer(MAIN_PRINTER_ID).await.is_none(),
        "the companion drawer kick rides the printer and must unbind with it"
    );
    assert!(
        registry.printer(KITCHEN_PRINTER_ID).await.is_some(),
        "disabling one printer must not unbind its sibling"
    );
    assert!(registry.cash_drawer("drawer:kick:kitchen").await.is_some());

    // Re-enabling rebinds; disabling the kitchen printer then unbinds it too.
    register_hardware(&registry, &both).await;
    assert!(registry.printer(MAIN_PRINTER_ID).await.is_some());
    let main_only = profile(
        r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100","kitchen_printer_connection":"disabled"}"#,
    );
    register_hardware(&registry, &main_only).await;
    assert!(registry.printer(MAIN_PRINTER_ID).await.is_some());
    assert!(
        registry.printer(KITCHEN_PRINTER_ID).await.is_none(),
        "a disabled kitchen printer must not stay bound until restart"
    );
    assert!(registry.cash_drawer("drawer:kick:kitchen").await.is_none());
}

#[tokio::test]
async fn an_unconfigured_profile_registers_nothing_and_reports_no_failure() {
    let registry = DriverRegistry::default();
    let report = register_hardware(&registry, &profile("{}")).await;
    assert!(report.ok());
    assert!(configured(&report.registered).is_empty(), "{report}");
    assert_eq!(registry.printer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn register_hardware_enumerates_scanners_even_with_no_profile() {
    // The reason barcode input was dead: nothing ever registered a scanner,
    // and the UI auto-detects with scanners[0]. Asserted as an equality
    // rather than a count so it holds with or without a scanner attached.
    let registry = DriverRegistry::default();
    let report = register_hardware(&registry, &profile("{}")).await;
    assert_eq!(
        scanner_entries(&report.registered),
        registry.scanner_ids().await,
        "the report and the registry must agree on what was found"
    );
    for id in scanner_entries(&report.registered) {
        assert!(
            registry.scanner(&id).await.is_some(),
            "{id} reported but not bound"
        );
    }
}

// ── register_card_terminals ──────────────────────────────────────────

fn row(id: &str, connection_type: &str, transport: &str, address: &str) -> EdcTerminalConfig {
    EdcTerminalConfig {
        id: id.into(),
        name: format!("terminal {id}"),
        connection_type: connection_type.into(),
        transport: transport.into(),
        address: address.into(),
        vendor: Some("ingenico".into()),
        model: Some("iPP320".into()),
        is_active: true,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }
}

#[tokio::test]
async fn inactive_terminal_rows_are_not_registered() {
    let registry = DriverRegistry::default();
    let mut inactive = row("inactive", "wired", "serial", "COM3");
    inactive.is_active = false;

    let report = register_card_terminals(&registry, &[inactive]).await;

    assert!(report.ok(), "inactive rows are intentionally skipped");
    assert!(
        registry.terminal("inactive").await.is_none(),
        "an inactive persisted terminal must not remain usable"
    );
    assert!(registry.terminal(DEFAULT_TERMINAL_ID).await.is_none());
}

#[tokio::test]
async fn register_bootstrap_merges_profile_and_terminal_reports() {
    let registry = DriverRegistry::default();
    let terminals = [row("terminal-1", "wired", "serial", "COM3")];
    let profile =
        profile(r#"{"printer_connection":"network","printer_device_path":"10.0.0.5:9100"}"#);

    let report = register_bootstrap(&registry, Some(&profile), &terminals).await;

    assert!(report.ok(), "{report}");
    assert!(configured(&report.registered).contains(&format!("printer:{MAIN_PRINTER_ID}")));
    assert!(
        report
            .registered
            .contains(&"terminal:terminal-1".to_string())
    );
    assert!(registry.printer(MAIN_PRINTER_ID).await.is_some());
    assert!(registry.terminal("terminal-1").await.is_some());
}

#[tokio::test]
async fn register_bootstrap_registers_terminals_without_a_profile() {
    let registry = DriverRegistry::default();
    let terminals = [row("terminal-1", "wired", "serial", "COM3")];

    let report = register_bootstrap(&registry, None, &terminals).await;

    assert!(report.ok(), "{report}");
    assert!(
        !report
            .registered
            .iter()
            .any(|id| id.starts_with("printer:"))
    );
    assert!(
        report
            .registered
            .contains(&"terminal:terminal-1".to_string())
    );
    assert!(registry.terminal(DEFAULT_TERMINAL_ID).await.is_some());
}

#[tokio::test]
async fn card_terminal_metadata_trims_vendor_and_model_like_connection_metadata() {
    let registry = DriverRegistry::default();
    let mut terminal = row("t-meta", "wired", "serial", " COM3 ");
    terminal.vendor = Some("  ingenico  ".into());
    terminal.model = Some("  iPP320  ".into());

    let report = register_card_terminals(&registry, &[terminal]).await;
    assert!(report.ok(), "{report}");
    let info = registry
        .terminal("t-meta")
        .await
        .expect("registered")
        .device_info()
        .clone();
    assert_eq!(info.vendor, "ingenico");
    assert_eq!(info.model, "iPP320");
    assert_eq!(info.serial, "COM3");
}

#[tokio::test]
async fn a_wired_row_is_reachable_under_its_own_id_and_under_default() {
    let registry = DriverRegistry::default();
    let rows = [row("t-1", "wired", "serial", "COM3")];
    let report = register_card_terminals(&registry, &rows).await;
    assert!(report.ok(), "{report}");
    assert!(registry.terminal("t-1").await.is_some());
    assert!(
        registry.terminal(DEFAULT_TERMINAL_ID).await.is_some(),
        "the commands look up \"default\"; without the alias they still see None"
    );
}

#[tokio::test]
async fn default_is_the_earliest_created_row() {
    // RENAMED 2026-09-28: this used to be `default_follows_row_order_...`,
    // which named a mechanism that no longer exists — the winner is derived
    // from (created_at, id) inside register_card_terminals, not taken from
    // the slice. The assertion is unchanged and still holds; only the name
    // was describing the wrong thing.
    // Callers pass list_active_edc_terminals(), which is ORDER BY
    // created_at, id. That row owns the default id, so the binding is
    // reproducible across restarts.
    let registry = DriverRegistry::default();
    let rows = [
        row("first", "wired", "serial", "COM3"),
        row("second", "wireless", "tcp", "10.0.0.9:9500"),
    ];
    register_card_terminals(&registry, &rows).await;
    assert_eq!(registry.terminal_ids().await.len(), 3, "two rows + default");
    let bound = registry
        .terminal(DEFAULT_TERMINAL_ID)
        .await
        .expect("default");
    assert_eq!(
        bound.device_info().serial,
        "COM3",
        "default must be the earliest-created row"
    );
}

#[tokio::test]
async fn default_does_not_move_when_the_caller_passes_rows_unordered() {
    // The regression this closes: the alias used to be "first row in the
    // slice", so a caller handing over rows in any other order — anything
    // derived from DriverRegistry::terminal_ids(), which iterates a HashMap —
    // bound a DIFFERENT terminal on every restart, and a cashier's card tender
    // would intermittently fail closed with "no card terminal configured".
    // Same set of rows, two orders, one answer.
    let forward = [
        row("t-1", "wired", "serial", "COM3"),
        row("t-2", "wireless", "tcp", "10.0.0.9:9500"),
    ];
    let backward = [
        row("t-2", "wireless", "tcp", "10.0.0.9:9500"),
        row("t-1", "wired", "serial", "COM3"),
    ];

    let a = DriverRegistry::default();
    register_card_terminals(&a, &forward).await;
    let b = DriverRegistry::default();
    register_card_terminals(&b, &backward).await;

    let bound_a = a
        .terminal(DEFAULT_TERMINAL_ID)
        .await
        .expect("default (forward)");
    let bound_b = b
        .terminal(DEFAULT_TERMINAL_ID)
        .await
        .expect("default (backward)");
    assert_eq!(
        bound_a.device_info().serial,
        bound_b.device_info().serial,
        "the same rows in two orders must bind the same terminal",
    );
    // The helper stamps every row with one created_at, so the id tiebreak
    // decides — and "t-1" sorts first in both directions.
    assert_eq!(bound_a.device_info().serial, "COM3");
}

#[tokio::test]
async fn concurrent_reloads_never_leave_a_partial_terminal_configuration() {
    // Each reload is a complete desired state. Interleaving the stale
    // previous_ids snapshot with another reload can delete both reloads' rows,
    // leaving only the default alias or one arbitrary row.
    let registry = std::sync::Arc::new(DriverRegistry::default());
    let left = [
        row("left-1", "wired", "serial", "COM1"),
        row("left-2", "wired", "serial", "COM2"),
    ];
    let right = [
        row("right-1", "wired", "serial", "COM3"),
        row("right-2", "wired", "serial", "COM4"),
    ];

    for _ in 0..100 {
        let a = register_card_terminals(&registry, &left);
        let b = register_card_terminals(&registry, &right);
        tokio::join!(a, b);
        let ids = registry.terminal_ids().await;
        let left_complete =
            ids.iter().any(|id| id == "left-1") && ids.iter().any(|id| id == "left-2");
        let right_complete =
            ids.iter().any(|id| id == "right-1") && ids.iter().any(|id| id == "right-2");
        assert!(
            left_complete || right_complete,
            "concurrent reloads left a partial configuration: {ids:?}"
        );
    }
}

#[tokio::test]
async fn wireless_transports_map_to_their_own_targets() {
    let registry = DriverRegistry::default();
    let rows = [
        row("bt", "wireless", "bluetooth", "00:11:22:33:44:55"),
        row("net", "wireless", "tcp", "10.0.0.9:9500"),
    ];
    let report = register_card_terminals(&registry, &rows).await;
    assert!(report.ok(), "{report}");
    assert_eq!(report.registered_count(), 3, "two rows + the default alias");
    // The count alone let tcp -> Bluetooth survive: a network terminal
    // registered as Bluetooth is unreachable at its IP address.
    assert_eq!(
        terminal_connection(&rows[0]),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Wireless {
            target: WirelessTarget::Bluetooth("00:11:22:33:44:55".into()),
        })
    );
    assert_eq!(
        terminal_connection(&rows[1]),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Wireless {
            target: WirelessTarget::Network("10.0.0.9:9500".into()),
        })
    );
}

#[tokio::test]
async fn a_registered_terminal_still_fails_closed() {
    // Registration makes a terminal reachable, not functional: the drivers
    // are stubs until a vendor protocol ships, and a configured terminal must
    // still never report an approval.
    let registry = DriverRegistry::default();
    register_card_terminals(&registry, &[row("t-1", "wired", "usb", "/dev/ttyUSB0")]).await;
    let terminal = registry.terminal("t-1").await.expect("registered");
    let money = kasirmu_core::Money {
        minor_units: 100,
        currency: "USD".parse::<kasirmu_core::Currency>().unwrap(),
    };
    // `reference` (the invoice/order number printed on the bank slip) was added
    // to the trait in 656f109a0, which updated every other call site; this one was
    // missed because the commit did not touch platform/startup at all. `None`
    // matches the sibling assertions -- wired_tests.rs:55, wireless_tests.rs:59,
    // registry_tests.rs:217 -- and this terminal is an unconfigured stub, so there
    // is no reference to tie to a transaction it will never authorise.
    assert!(matches!(
        terminal.authorize(money, None).await,
        Err(kasirmu_hal::HalError::Unsupported(_))
    ));
}

#[tokio::test]
async fn an_unpairable_row_is_rejected_not_dropped_silently() {
    // The CRUD layer blocks this at the door; the bootstrap still guards,
    // because a row can predate the rule.
    let registry = DriverRegistry::default();
    let report = register_card_terminals(&registry, &[row("t-1", "wired", "tcp", "1.2.3.4")]).await;
    assert!(!report.ok());
    assert_eq!(report.rejected.len(), 1);
    assert!(report.rejected[0].1.contains("no HAL terminal driver"));
    assert!(registry.terminal("t-1").await.is_none());
}

#[tokio::test]
async fn a_blank_address_never_becomes_a_terminal() {
    let registry = DriverRegistry::default();
    let report = register_card_terminals(&registry, &[row("t-1", "wired", "serial", "   ")]).await;
    assert!(!report.ok(), "an address of nothing is not a terminal");
    assert_eq!(
        registry.terminal_ids().await,
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn no_rows_leaves_the_registry_without_a_default_terminal() {
    let registry = DriverRegistry::default();
    let report = register_card_terminals(&registry, &[]).await;
    assert!(report.ok());
    assert_eq!(report.registered_count(), 0);
    assert!(registry.terminal(DEFAULT_TERMINAL_ID).await.is_none());
}

#[tokio::test]
async fn reloading_an_existing_terminal_with_an_invalid_row_removes_the_stale_driver() {
    let registry = DriverRegistry::default();
    register_card_terminals(&registry, &[row("same-id", "wired", "serial", "COM3")]).await;

    let report =
        register_card_terminals(&registry, &[row("same-id", "wired", "tcp", "1.2.3.4")]).await;

    assert!(!report.ok(), "the invalid replacement row must be rejected");
    assert!(
        registry.terminal("same-id").await.is_none(),
        "a rejected replacement must not leave the prior terminal usable"
    );
}

#[tokio::test]
async fn reloading_terminal_rows_removes_terminals_no_longer_in_the_configuration() {
    let registry = DriverRegistry::default();
    register_card_terminals(
        &registry,
        &[
            row("old", "wired", "serial", "COM3"),
            row("kept", "wired", "serial", "COM4"),
        ],
    )
    .await;

    register_card_terminals(&registry, &[row("kept", "wired", "serial", "COM5")]).await;

    assert!(
        registry.terminal("old").await.is_none(),
        "removed terminal row must not remain usable after config reload"
    );
    assert_eq!(
        registry.terminal_ids().await.len(),
        2,
        "kept row plus default alias"
    );
    assert_eq!(
        registry
            .terminal(DEFAULT_TERMINAL_ID)
            .await
            .unwrap()
            .device_info()
            .serial,
        "COM5"
    );
}

#[tokio::test]
async fn one_bad_row_does_not_stop_the_good_ones() {
    let registry = DriverRegistry::default();
    let rows = [
        row("t-1", "wired", "tcp", "1.2.3.4"), // unpairable
        row("t-2", "wired", "serial", "COM4"),
    ];
    let report = register_card_terminals(&registry, &rows).await;
    assert_eq!(report.rejected.len(), 1);
    assert!(registry.terminal("t-2").await.is_some());
    // The default alias follows the first *registrable* row's slot: row 0 was
    // rejected, so nothing claims "default" from it.
    assert!(
        registry.terminal(DEFAULT_TERMINAL_ID).await.is_some(),
        "t-2 is rows[1]; the alias must still land somewhere usable"
    );
}

// ── profile-file load error ──────────────────────────────────────────

fn write_raw_profile_file(dir: &Path, terminal_id: &str, contents: &str) {
    let path = TerminalProfile::profile_path(dir, terminal_id);
    std::fs::create_dir_all(path.parent().expect("profile path has a parent"))
        .expect("create profile dir");
    std::fs::write(&path, contents).expect("write raw profile file");
}

#[test]
fn a_corrupt_profile_file_is_none_not_a_panic() {
    // The file is the fallback when the DB has no row; a file that exists
    // but does not parse is a load *error*, distinct from the missing-file
    // Ok(None) case. Startup must register nothing rather than panic or
    // invent a default profile the operator never saved.
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);
    write_raw_profile_file(dir.path(), "term-corrupt", "{ not json");

    assert!(
        load_profile(&conn, "term-corrupt", dir.path()).is_none(),
        "an unparsable profile file must yield None, not a default profile"
    );
}

#[test]
fn corrupt_db_row_and_corrupt_file_together_are_still_none() {
    // Both sources unparsable: the DB row falls back to the file, and the
    // file error is the end of the chain — still None, still no panic.
    let dir = kasirmu_test_support::ScratchDir::new("startup-hardware-profile");
    let conn = Connection::open_in_memory().expect("in-memory db");
    create_profiles_table(&conn);
    put_profile(&conn, "term-both-corrupt", "{ not json either");
    write_raw_profile_file(dir.path(), "term-both-corrupt", "{ also not json");

    assert!(load_profile(&conn, "term-both-corrupt", dir.path()).is_none());
}

// ── terminal_connection loopback / simulator mapping ─────────────────

#[test]
fn a_loopback_address_prefix_maps_to_a_loopback_terminal() {
    // The address alone decides, even with a real vendor and an otherwise
    // wired pairing: "loopback://decline" is how a simulator scenario is
    // named, and it must never be dialled as a serial port.
    let conn = terminal_connection(&row("t-1", "wired", "serial", "loopback://decline"));
    assert_eq!(
        conn,
        Some(kasirmu_hal::bootstrap::TerminalConnection::Loopback {
            address: "loopback://decline".into(),
        })
    );
}

#[test]
fn a_loopback_vendor_maps_to_a_loopback_terminal() {
    // Vendor decides even when the connection/transport pair has no HAL
    // driver ("wired" + "tcp" is otherwise rejected): the loopback check
    // runs before the pairing match.
    let mut r = row("t-1", "wired", "tcp", "sim-1");
    r.vendor = Some("loopback".into());
    assert_eq!(
        terminal_connection(&r),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Loopback {
            address: "sim-1".into(),
        })
    );
}

#[test]
fn a_simulator_vendor_maps_to_a_loopback_terminal() {
    let mut r = row("t-1", "wireless", "serial", "sim-2");
    r.vendor = Some("simulator".into());
    assert_eq!(
        terminal_connection(&r),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Loopback {
            address: "sim-2".into(),
        })
    );
}

#[test]
fn a_simulator_row_maps_to_nothing_when_simulation_is_disabled() {
    // Release builds pass allow_simulator=false: a stored loopback row
    // must register nothing (fail closed), never an approving simulator.
    let mut r = row("t-1", "wired", "tcp", "loopback://approve");
    r.vendor = Some("simulator".into());
    assert_eq!(terminal_connection_with_simulation(&r, false), None);
    assert!(terminal_connection_with_simulation(&r, true).is_some());
}

#[test]
fn simulator_spelling_is_case_and_padding_insensitive() {
    // The HAL loopback parser lowercases the address before matching, so
    // `Loopback://approve` IS a simulator URI to the driver. This
    // classifier must agree in every field (mirroring the bridge EDC
    // classification), or a capitalised or padded spelling registers as
    // wired/wireless hardware in a release build instead of being
    // refused as a simulator.
    for (connection, transport, address, vendor) in [
        ("wired", "serial", "Loopback://approve", None),
        ("wired", "serial", "  LOOPBACK://APPROVE  ", None),
        ("wireless", "tcp", "LoopBack:9000", None),
        ("wired", "serial", "COM3", Some(" Simulator ")),
        ("wired", "serial", "COM3", Some(" loopback ")),
        ("wired", " Loopback ", "COM3", None),
        (" LOOPBACK ", "serial", "COM3", None),
    ] {
        let mut r = row("sim", connection, transport, address);
        r.vendor = vendor.map(str::to_owned);
        assert_eq!(
            terminal_connection_with_simulation(&r, false),
            None,
            "{connection}/{transport}/{address}/{vendor:?} must be refused \
             as a simulator in release posture, not registered as hardware"
        );
        assert_eq!(
            terminal_connection_with_simulation(&r, true),
            Some(kasirmu_hal::bootstrap::TerminalConnection::Loopback {
                address: address.trim().into(),
            }),
            "{connection}/{transport}/{address}/{vendor:?} must classify \
             as a simulator when simulation is allowed"
        );
    }

    // Near-misses stay hardware: the marker must lead the address and
    // match the vendor exactly, not merely appear inside either.
    let mut r = row("real", "wired", "serial", "myloopback-port");
    r.vendor = Some("simulator-x".into());
    assert_eq!(
        terminal_connection_with_simulation(&r, false),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Wired {
            port: "myloopback-port".into(),
            baud: kasirmu_hal::drivers::edc::wired::DEFAULT_BAUD,
        })
    );
}

#[test]
fn padded_case_insensitive_wired_pair_maps_to_a_terminal() {
    // Connection fields come from editable persisted settings; padding and
    // capitalization must not turn a valid serial terminal into a rejection.
    assert_eq!(
        terminal_connection(&row("t-1", " WIRED ", " SERIAL ", "  COM3  ")),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Wired {
            port: "COM3".into(),
            baud: kasirmu_hal::drivers::edc::wired::DEFAULT_BAUD,
        })
    );
}

#[test]
fn whitespace_around_the_address_is_trimmed_before_mapping() {
    // Addresses are operator-typed; padding must not turn a serial port
    // into a different port name, nor hide the loopback prefix.
    assert_eq!(
        terminal_connection(&row("t-1", "wired", "serial", "  COM3  ")),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Wired {
            port: "COM3".into(),
            baud: kasirmu_hal::drivers::edc::wired::DEFAULT_BAUD,
        })
    );
    assert_eq!(
        terminal_connection(&row("t-2", "wired", "serial", "  loopback://approve  ")),
        Some(kasirmu_hal::bootstrap::TerminalConnection::Loopback {
            address: "loopback://approve".into(),
        })
    );
}

#[tokio::test]
async fn a_simulator_row_registers_and_claims_the_default_alias() {
    // The pure mapping is not enough: apply_config must accept the
    // Loopback connection and bind it under both ids, or a simulator
    // setup resolves None at the EDC commands like an unconfigured till.
    let registry = DriverRegistry::default();
    let mut r = row("sim-row", "wired", "tcp", "loopback://approve");
    r.vendor = Some("simulator".into());
    let report = register_card_terminals(&registry, &[r]).await;
    assert!(report.ok(), "{report}");
    let bound = registry
        .terminal(DEFAULT_TERMINAL_ID)
        .await
        .expect("simulator bound as default");
    // The loopback driver owns its identity; the row vendor that
    // selected it does not survive into the registered info.
    assert_eq!(bound.device_info().vendor, "loopback");
    assert_eq!(bound.device_info().model, "LoopbackEDC");
    assert!(registry.terminal("sim-row").await.is_some());
}

#[tokio::test]
async fn registered_terminal_info_uses_normalized_connection_address() {
    let registry = DriverRegistry::default();
    let report = register_card_terminals(
        &registry,
        &[row("padded", " WIRED ", " SERIAL ", "  COM3  ")],
    )
    .await;
    assert!(report.ok(), "{report}");
    let info = registry
        .terminal("padded")
        .await
        .expect("registered")
        .device_info()
        .clone();
    assert_eq!(info.serial, "COM3");
}

#[tokio::test]
async fn unknown_vendor_and_model_default_in_the_registered_info() {
    // vendor/model are nullable columns; a row without them still
    // registers, described as unknown/card rather than empty strings a
    // diagnostics screen would render as a blank device.
    let registry = DriverRegistry::default();
    let mut r = row("t-1", "wired", "serial", "COM3");
    r.vendor = None;
    r.model = None;
    let report = register_card_terminals(&registry, &[r]).await;
    assert!(report.ok(), "{report}");
    let info = registry
        .terminal("t-1")
        .await
        .expect("registered")
        .device_info()
        .clone();
    assert_eq!(info.vendor, "unknown");
    assert_eq!(info.model, "card");
    assert_eq!(info.serial, "COM3");
}

#[tokio::test]
async fn the_rejected_entry_names_the_terminal_and_the_exact_pairing() {
    // The report is what an operator reads when a terminal does not come
    // up; pin the whole entry, not a substring, so the id and the
    // offending connection/transport cannot silently drop out.
    let registry = DriverRegistry::default();
    let report =
        register_card_terminals(&registry, &[row("t-9", "wireless", "serial", "COM3")]).await;
    assert!(!report.ok());
    assert_eq!(
        report.rejected,
        vec![(
            "terminal:t-9".to_string(),
            "no HAL terminal driver for wireless + serial".to_string(),
        )]
    );
    assert_eq!(
        registry.terminal_ids().await,
        [] as [std::string::String; 0]
    );
}

#[allow(dead_code)]
fn path_arg_is_a_str_slice() {
    // Keeps the signature honest: base_dir is a &Path, not a String.
    fn _takes(_: &Path) {}
}
