use super::*;
use crate::drivers::mock::MockBarcodeScanner;
use crate::drivers::mock::MockCashDrawer;
use crate::drivers::mock::MockReceiptPrinter;
use crate::types::DeviceInfo;

#[tokio::test]
async fn register_and_lookup_scanner() {
    let reg = DriverRegistry::default();
    let scanner: Arc<dyn BarcodeScanner> = Arc::new(MockBarcodeScanner::with_info(
        DeviceInfo::new("test", "MockScanner", "0001"),
    ));
    reg.register_scanner("front", scanner).await;
    let got = reg.scanner("front").await.unwrap();
    assert_eq!(got.device_info().vendor, "test");
}

#[tokio::test]
async fn missing_scanner_returns_none() {
    let reg = DriverRegistry::default();
    assert!(reg.scanner("nope").await.is_none());
}

#[tokio::test]
async fn register_printer_and_drawer() {
    let reg = DriverRegistry::default();
    let printer: Arc<dyn ReceiptPrinter> = Arc::new(MockReceiptPrinter::with_info(
        DeviceInfo::new("test", "MockPrinter", "0002"),
    ));
    let drawer: Arc<dyn CashDrawer> = Arc::new(MockCashDrawer::with_info(DeviceInfo::new(
        "test",
        "MockDrawer",
        "0003",
    )));
    reg.register_printer("default", printer).await;
    reg.register_cash_drawer("default", drawer).await;
    assert!(reg.printer("default").await.is_some());
    assert!(reg.cash_drawer("default").await.is_some());
}

#[tokio::test]
async fn cash_drawer_default_falls_back_to_companion_kick_drawer() {
    let reg = DriverRegistry::default();
    let companion_drawer: Arc<dyn CashDrawer> = Arc::new(MockCashDrawer::with_info(
        DeviceInfo::new("test", "MockKickDrawer", "0004"),
    ));
    reg.register_cash_drawer("drawer:kick:default", companion_drawer)
        .await;
    let found = reg.cash_drawer("default").await;
    assert!(found.is_some());
    assert_eq!(found.unwrap().device_info().model, "MockKickDrawer");
}

#[tokio::test]
async fn cash_drawer_default_prefers_exact_standalone_drawer() {
    let reg = DriverRegistry::default();
    let standalone: Arc<dyn CashDrawer> = Arc::new(MockCashDrawer::with_info(DeviceInfo::new(
        "test",
        "StandaloneDrawer",
        "0005",
    )));
    let companion: Arc<dyn CashDrawer> = Arc::new(MockCashDrawer::with_info(DeviceInfo::new(
        "test",
        "CompanionDrawer",
        "0006",
    )));
    reg.register_cash_drawer("default", standalone).await;
    reg.register_cash_drawer("drawer:kick:default", companion)
        .await;
    let found = reg.cash_drawer("default").await;
    assert!(found.is_some());
    assert_eq!(found.unwrap().device_info().model, "StandaloneDrawer");
}

#[tokio::test]
async fn register_overwrites_previous() {
    let reg = DriverRegistry::default();
    let old: Arc<dyn BarcodeScanner> = Arc::new(MockBarcodeScanner::with_info(DeviceInfo::new(
        "v1",
        "MockScanner",
        "0001",
    )));
    let new: Arc<dyn BarcodeScanner> = Arc::new(MockBarcodeScanner::with_info(DeviceInfo::new(
        "v2",
        "MockScanner",
        "0002",
    )));
    reg.register_scanner("main", old).await;
    reg.register_scanner("main", new).await;
    let got = reg.scanner("main").await.unwrap();
    assert_eq!(got.device_info().vendor, "v2");
}

#[tokio::test]
async fn scanner_ids_returns_registered_keys() {
    let reg = DriverRegistry::default();
    let s1: Arc<dyn BarcodeScanner> = Arc::new(MockBarcodeScanner::with_info(DeviceInfo::new(
        "t", "S1", "001",
    )));
    let s2: Arc<dyn BarcodeScanner> = Arc::new(MockBarcodeScanner::with_info(DeviceInfo::new(
        "t", "S2", "002",
    )));
    reg.register_scanner("front", s1).await;
    reg.register_scanner("back", s2).await;
    let ids = reg.scanner_ids().await;
    assert_eq!(ids.len(), 2);
    assert!(ids.contains(&"front".to_owned()));
    assert!(ids.contains(&"back".to_owned()));
}

#[tokio::test]
async fn printer_ids_returns_registered_keys() {
    let reg = DriverRegistry::default();
    let p: Arc<dyn ReceiptPrinter> = Arc::new(MockReceiptPrinter::with_info(DeviceInfo::new(
        "t", "P", "001",
    )));
    reg.register_printer("default", p).await;
    let ids = reg.printer_ids().await;
    assert_eq!(ids, vec!["default".to_owned()]);
}

#[tokio::test]
async fn drawer_ids_returns_registered_keys() {
    let reg = DriverRegistry::default();
    let d: Arc<dyn CashDrawer> =
        Arc::new(MockCashDrawer::with_info(DeviceInfo::new("t", "D", "001")));
    reg.register_cash_drawer("main", d).await;
    let ids = reg.drawer_ids().await;
    assert_eq!(ids, vec!["main".to_owned()]);
}

#[tokio::test]
async fn empty_registry_ids_are_empty() {
    let reg = DriverRegistry::default();
    assert_eq!(reg.scanner_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.printer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn register_tcp_printer_and_lookup() {
    let reg = DriverRegistry::default();
    reg.register_tcp_printer(
        "net-printer",
        "192.168.1.100:9100",
        DeviceInfo::new("epson", "TM-T88", "net-001"),
    )
    .await;
    let got = reg.printer("net-printer").await;
    assert!(got.is_some());
    assert_eq!(got.unwrap().device_info().vendor, "epson");
}

// --- EDC card-payment terminals ------------------------------------------

fn usd(minor: i64) -> kasirmu_core::Money {
    kasirmu_core::Money {
        minor_units: minor,
        currency: "USD".parse::<kasirmu_core::Currency>().unwrap(),
    }
}

#[tokio::test]
async fn register_and_lookup_terminal() {
    let reg = DriverRegistry::default();
    let terminal: Arc<dyn EdcTerminal> =
        Arc::new(crate::drivers::mock::MockEdcTerminal::with_info(
            DeviceInfo::new("pax", "S920", "S920-0001"),
        ));
    reg.register_terminal("front", terminal).await;
    let got = reg.terminal("front").await.unwrap();
    assert_eq!(got.device_info().vendor, "pax");
    assert_eq!(got.device_info().model, "S920");
}

#[tokio::test]
async fn missing_terminal_returns_none() {
    let reg = DriverRegistry::default();
    assert!(reg.terminal("nope").await.is_none());
}

#[tokio::test]
async fn terminal_ids_snapshot() {
    let reg = DriverRegistry::default();
    assert_eq!(reg.terminal_ids().await, [] as [std::string::String; 0]);
    reg.register_terminal(
        "front",
        Arc::new(crate::drivers::mock::MockEdcTerminal::new()),
    )
    .await;
    reg.register_terminal(
        "back",
        Arc::new(crate::drivers::mock::MockEdcTerminal::new()),
    )
    .await;
    let mut ids = reg.terminal_ids().await;
    ids.sort();
    assert_eq!(ids, vec!["back".to_string(), "front".to_string()]);
}

#[tokio::test]
async fn register_wired_terminal_installs_the_real_stub_driver() {
    let reg = DriverRegistry::default();
    reg.register_wired_terminal(
        "edc-front",
        "COM3",
        9600,
        DeviceInfo::new("ingenico", "iPP320", "IPP-0001"),
    )
    .await;
    let t = reg.terminal("edc-front").await.expect("registered");
    assert_eq!(t.device_info().model, "iPP320");
    // It is the wired stub, not a mock: an unimplemented driver must fail
    // closed rather than report an approval.
    assert!(
        matches!(
            t.authorize(usd(1000), None).await,
            Err(crate::error::HalError::Unsupported(_))
        ),
        "wired stub must not authorize"
    );
}

#[tokio::test]
async fn register_wireless_terminal_installs_the_real_stub_driver() {
    let reg = DriverRegistry::default();
    reg.register_wireless_terminal(
        "edc-mobile",
        crate::drivers::edc::WirelessTarget::Network("192.168.1.50:9500".into()),
        DeviceInfo::new("verifone", "P400", "P400-0001"),
    )
    .await;
    let t = reg.terminal("edc-mobile").await.expect("registered");
    assert_eq!(t.device_info().vendor, "verifone");
    assert!(matches!(
        t.status().await,
        Err(crate::error::HalError::Unsupported(_))
    ));
}

#[tokio::test]
async fn discover_never_registers_a_card_terminal() {
    // Deliberate design, not an oversight: a money device must be named by
    // an operator before the register can take a card on it. If discovery
    // ever grows EDC probing this test fails and the decision gets revisited.
    let reg = DriverRegistry::default();
    reg.discover().await;
    assert!(
        reg.terminal_ids().await.is_empty(),
        "discover() must not auto-register EDC terminals"
    );
}

// ── id ordering ──────────────────────────────────────────────────────

fn mock_scanner(model: &str) -> Arc<dyn BarcodeScanner> {
    Arc::new(MockBarcodeScanner::with_info(DeviceInfo::new(
        "test", model, model,
    )))
}

#[tokio::test]
async fn scanner_ids_come_back_sorted_whatever_order_they_went_in() {
    // useBarcodeScanner.ts auto-detects with scanners[0]. Under HashMap
    // iteration that element is arbitrary, so two restarts of the same
    // register with the same hardware could drive a different device.
    let reg = DriverRegistry::default();
    for id in ["zulu", "alpha", "mike"] {
        reg.register_scanner(id, mock_scanner(id)).await;
    }
    assert_eq!(
        reg.scanner_ids().await,
        vec!["alpha".to_string(), "mike".into(), "zulu".into()]
    );
}

#[tokio::test]
async fn ranked_scanner_ids_put_a_hid_scanner_ahead_of_a_com_port() {
    // useBarcodeScanner.ts takes element 0 and never asks. Alphabetical
    // order offers "scanner:serial:COM7" before "scanner:usb:1234", so the
    // register opens a COM port nobody proved was a scanner — and on
    // Windows that open is what returns ERROR_SEM_TIMEOUT — while the
    // terminal's real HID scanner sits behind it in the list.
    let reg = DriverRegistry::default();
    for id in [
        "scanner:serial:COM7",
        "scanner:usb:1234",
        "scanner:bt:COM9",
        "scanner:serial:COM3",
    ] {
        reg.register_scanner(id, mock_scanner(id)).await;
    }
    assert_eq!(
        reg.scanner_ids_ranked().await,
        vec![
            "scanner:usb:1234".to_string(),
            "scanner:bt:COM9".into(),
            "scanner:serial:COM3".into(),
            "scanner:serial:COM7".into(),
        ]
    );

    // The alphabetical view the setup wizard uses is untouched.
    let mut sorted = reg.scanner_ids().await;
    sorted.sort();
    assert_eq!(reg.scanner_ids().await, sorted);
}

#[tokio::test]
async fn ranked_scanner_ids_are_stable_within_one_family() {
    // Same hardware, two restarts, same device: the auto-detect must not
    // depend on HashMap iteration order.
    let reg = DriverRegistry::default();
    for id in [
        "scanner:serial:COM9",
        "scanner:serial:COM10",
        "scanner:serial:COM3",
    ] {
        reg.register_scanner(id, mock_scanner(id)).await;
    }
    let first = reg.scanner_ids_ranked().await;
    for _ in 0..4 {
        assert_eq!(
            reg.scanner_ids_ranked().await,
            first,
            "ordering must not drift"
        );
    }
}

#[test]
fn scanner_family_rank_orders_recognised_hardware_first() {
    assert!(scanner_family_rank("scanner:usb:1") < scanner_family_rank("scanner:bt:COM1"));
    assert!(scanner_family_rank("scanner:bt:COM1") < scanner_family_rank("scanner:serial:COM1"));
    // An id outside the scheme (a mock, or one registered by name) must
    // never shadow real hardware unless the operator pinned it.
    assert!(scanner_family_rank("scanner:serial:COM1") < scanner_family_rank("mock"));
}

#[test]
fn port_is_claimed_matches_case_insensitively_and_ignores_blanks() {
    let claimed = vec!["COM7".to_string(), "  ".to_string()];
    assert!(port_is_claimed("COM7", &claimed));
    assert!(port_is_claimed("com7", &claimed));
    assert!(!port_is_claimed("COM8", &claimed));
    assert!(!port_is_claimed("COM7", &[]));
    // An unconfigured device records an empty port; that is not a claim on
    // every port on the machine.
    assert!(!port_is_claimed("", &claimed));
}

#[tokio::test]
async fn the_id_ordering_is_stable_across_repeated_calls() {
    let reg = DriverRegistry::default();
    for id in ["b", "d", "a", "c"] {
        reg.register_printer(id, Arc::new(MockReceiptPrinter::new()))
            .await;
    }
    let first = reg.printer_ids().await;
    for _ in 0..8 {
        assert_eq!(reg.printer_ids().await, first, "ordering must not drift");
    }
}

#[tokio::test]
async fn every_category_lists_its_ids_in_order() {
    // One rule for all six views, so no caller has to know which of them
    // happens to be sorted today.
    let reg = DriverRegistry::default();
    for id in ["s2", "s1"] {
        reg.register_scanner(id, mock_scanner(id)).await;
        reg.register_printer(id, Arc::new(MockReceiptPrinter::new()))
            .await;
        reg.register_cash_drawer(id, Arc::new(MockCashDrawer::new()))
            .await;
    }
    for listed in [
        reg.scanner_ids().await,
        reg.printer_ids().await,
        reg.drawer_ids().await,
        reg.display_ids().await,
        reg.scale_ids().await,
        reg.terminal_ids().await,
    ] {
        let mut sorted = listed.clone();
        sorted.sort();
        assert_eq!(listed, sorted, "{listed:?} is not sorted");
    }
}

// ── discover_scanners ────────────────────────────────────────────────

#[tokio::test]
async fn discover_scanners_registers_only_scanners() {
    // The startup path binds scanners by enumeration while printers,
    // drawers and displays stay config-driven. If this ever registers a
    // printer it has silently become discover(), and printer("default")
    // would still be empty.
    let reg = DriverRegistry::default();
    reg.discover_scanners().await;
    assert!(
        reg.printer_ids().await.is_empty(),
        "scanner autodetect must not bind printers"
    );
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.display_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.terminal_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn discovered_scanner_ids_are_the_ones_the_registry_holds() {
    // The returned list is what the bootstrap reports, so it must agree with
    // what a later lookup can actually find. Depends on no attached device:
    // on a machine with no scanner both sides are simply empty.
    let reg = DriverRegistry::default();
    let found = reg.discover_scanners().await;
    assert_eq!(found, reg.scanner_ids().await);
    assert!(
        found.windows(2).all(|w| w[0] <= w[1]),
        "returned ids must be sorted: {found:?}"
    );
    for id in &found {
        assert!(id.starts_with("scanner:"), "unexpected id {id}");
        assert!(reg.scanner(id).await.is_some(), "{id} must resolve");
    }
}

// ── scanner_registration_plan ────────────────────────────────────────

#[test]
fn scanner_plan_excludes_claimed_ports_and_sorts_by_id() {
    // A port bound to a printer/display/terminal must not also be offered
    // as a scanner (auto-detect takes the first id without asking), and
    // the claim match folds case because enumeration and saved profiles
    // disagree on it. USB scanners name no port, so no claim can veto one.
    let plan = scanner_registration_plan(
        vec![(DeviceInfo::new("Honeywell", "Voyager", "SN-1"), "usb")],
        vec![
            ("COM7".to_string(), "serial-claimed"),
            ("COM8".to_string(), "serial-free"),
        ],
        vec![
            ("COM9".to_string(), "bt-claimed"),
            ("COM10".to_string(), "bt-free"),
        ],
        &["com7".to_string(), " COM9 ".to_string()],
    );
    assert_eq!(
        plan,
        vec![
            ("scanner:bt:COM10".to_string(), "bt-free"),
            ("scanner:serial:COM8".to_string(), "serial-free"),
            ("scanner:usb:SN-1".to_string(), "usb"),
        ]
    );
}

#[test]
fn scanner_plan_registers_a_duplicate_enumeration_once() {
    // A composite USB scanner exposing two HID interfaces enumerates
    // twice with the same serial, so both records mint the same id. The
    // registry can hold only one driver under that id, so the plan (and
    // the id list discovery returns and bootstrap reports) must name it
    // once, keeping the first enumerated interface.
    let info = || DeviceInfo::new("Honeywell", "Voyager", "SN-1");
    let plan = scanner_registration_plan(
        vec![(info(), "first-interface"), (info(), "second-interface")],
        vec![
            ("COM8".to_string(), "serial"),
            ("COM8".to_string(), "serial-again"),
        ],
        Vec::new(),
        &[],
    );
    assert_eq!(
        plan,
        vec![
            ("scanner:serial:COM8".to_string(), "serial"),
            ("scanner:usb:SN-1".to_string(), "first-interface"),
        ]
    );
}

// ── identity: rank, scales snapshot, overwrite (HAL-3) ───────────────

#[test]
fn scanner_family_rank_requires_the_scanner_prefix_and_identity() {
    // The old rank read split(':').nth(1) alone, so any id whose
    // second segment happened to be "usb" outranked real hardware,
    // while a genuine scanner id in another case ranked last.
    assert_eq!(scanner_family_rank("scanner:usb:1234"), 0);
    assert_eq!(scanner_family_rank("scanner:USB:1234"), 0);
    assert_eq!(scanner_family_rank("Scanner:Usb:1234"), 0);
    assert_eq!(scanner_family_rank(" scanner:usb:1234 "), 0);
    assert_eq!(scanner_family_rank("scanner:usb:vendor:model"), 0);
    assert_eq!(scanner_family_rank("scanner:BT:COM9"), 1);
    assert_eq!(scanner_family_rank("scanner:Serial:COM7"), 2);
    // Not scanner ids at all, however suggestive the middle segment.
    assert_eq!(scanner_family_rank("foo:usb:1234"), 3);
    assert_eq!(scanner_family_rank("printer:usb:1234"), 3);
    assert_eq!(scanner_family_rank("usb:1234"), 3);
    // A family with no identity names no device.
    assert_eq!(scanner_family_rank("scanner:usb:"), 3);
    assert_eq!(scanner_family_rank("scanner:usb:  "), 3);
    assert_eq!(scanner_family_rank("scanner:usb"), 3);
    assert_eq!(scanner_family_rank("scanner::1234"), 3);
    assert_eq!(scanner_family_rank(""), 3);
}

#[tokio::test]
async fn scales_snapshot_is_sorted_with_drivers_attached() {
    let reg = DriverRegistry::default();
    assert!(reg.scales().await.is_empty());
    for (id, model) in [("back", "ScaleB"), ("front", "ScaleF")] {
        reg.register_scale(
            id,
            Arc::new(crate::drivers::mock::MockWeightScale::with_info(
                DeviceInfo::new("test", model, id),
            )),
        )
        .await;
    }
    let snapshot = reg.scales().await;
    assert_eq!(
        snapshot
            .iter()
            .map(|(id, _)| id.as_str())
            .collect::<Vec<_>>(),
        vec!["back", "front"]
    );
    for (id, driver) in &snapshot {
        let driver = driver.as_ref().expect("snapshot carries the driver");
        assert_eq!(driver.device_info().serial, *id);
        assert!(reg.scale(id).await.is_some());
    }
    assert_eq!(
        reg.scale_ids().await,
        vec!["back".to_string(), "front".into()]
    );
}

#[tokio::test]
async fn duplicate_registration_overwrites_in_every_category() {
    // Overwrite is the documented register_* contract (re-applying a
    // config must be idempotent); pin it beyond scanners, including
    // the companion drawer a printer registration replaces.
    let reg = DriverRegistry::default();
    reg.register_printer(
        "default",
        Arc::new(MockReceiptPrinter::with_info(DeviceInfo::new(
            "v1", "P1", "1",
        ))),
    )
    .await;
    reg.register_printer(
        "default",
        Arc::new(MockReceiptPrinter::with_info(DeviceInfo::new(
            "v2", "P2", "2",
        ))),
    )
    .await;
    assert_eq!(reg.printer_ids().await.len(), 1);
    assert_eq!(
        reg.printer("default").await.unwrap().device_info().model,
        "P2"
    );

    reg.register_display(
        "pole",
        Arc::new(crate::drivers::mock::MockCustomerDisplay::with_info(
            DeviceInfo::new("v1", "D1", "1"),
        )),
    )
    .await;
    reg.register_display(
        "pole",
        Arc::new(crate::drivers::mock::MockCustomerDisplay::with_info(
            DeviceInfo::new("v2", "D2", "2"),
        )),
    )
    .await;
    assert_eq!(reg.display_ids().await.len(), 1);
    assert_eq!(reg.display("pole").await.unwrap().device_info().model, "D2");

    reg.register_terminal(
        "edc",
        Arc::new(crate::drivers::mock::MockEdcTerminal::with_info(
            DeviceInfo::new("v1", "T1", "1"),
        )),
    )
    .await;
    reg.register_terminal(
        "edc",
        Arc::new(crate::drivers::mock::MockEdcTerminal::with_info(
            DeviceInfo::new("v2", "T2", "2"),
        )),
    )
    .await;
    assert_eq!(reg.terminal_ids().await.len(), 1);
    assert_eq!(reg.terminal("edc").await.unwrap().device_info().model, "T2");

    reg.register_scale(
        "scale",
        Arc::new(crate::drivers::mock::MockWeightScale::with_info(
            DeviceInfo::new("v1", "S1", "1"),
        )),
    )
    .await;
    reg.register_scale(
        "scale",
        Arc::new(crate::drivers::mock::MockWeightScale::with_info(
            DeviceInfo::new("v2", "S2", "2"),
        )),
    )
    .await;
    assert_eq!(reg.scales().await.len(), 1);
    assert_eq!(reg.scale("scale").await.unwrap().device_info().model, "S2");

    // Re-registering a configured printer replaces its companion
    // drawer rather than accumulating a second one.
    reg.register_tcp_printer("net", "a:1", DeviceInfo::new("v", "N1", "1"))
        .await;
    reg.register_tcp_printer("net", "b:1", DeviceInfo::new("v", "N2", "2"))
        .await;
    assert_eq!(reg.drawer_ids().await, vec!["drawer:kick:net".to_string()]);
    assert_eq!(reg.printer("net").await.unwrap().device_info().model, "N2");
}

#[tokio::test]
async fn serial_display_and_drawer_register_with_configured_baud() {
    // Registration half of the baud fix: the helpers take the rate
    // (bootstrap's serial_registration pins the value passed) and a
    // zero rate still registers instead of failing.
    let reg = DriverRegistry::default();
    reg.register_serial_display("pole", " COM2 ", 19200, DeviceInfo::new("v", "Pole", "1"))
        .await;
    reg.register_serial_drawer("till", " COM4 ", 19200, DeviceInfo::new("v", "Till", "2"))
        .await;
    reg.register_serial_display("pole2", "COM3", 0, DeviceInfo::new("v", "Pole2", "3"))
        .await;
    assert_eq!(
        reg.display("pole").await.unwrap().device_info().model,
        "Pole"
    );
    assert_eq!(
        reg.cash_drawer("till").await.unwrap().device_info().model,
        "Till"
    );
    assert!(reg.display("pole2").await.is_some());
}

#[test]
fn usb_discovery_ids_fall_back_past_placeholder_serials() {
    // Real serial wins, trimmed.
    assert_eq!(
        usb_scanner_id(&DeviceInfo::new("Honeywell", "Voyager", " SN-1 ")),
        "scanner:usb:SN-1"
    );
    assert_eq!(
        usb_printer_id(&DeviceInfo::new("Epson", "TM-T88", " SN-2 ")),
        "printer:SN-2"
    );
    // Blank and placeholder serials identify nothing: fall back to
    // vendor:model so two generic devices stay two entries. The
    // printer branch used to accept "0000" as a real serial.
    for serial in ["", "   ", "0000", " 0000 ", "0000-0000"] {
        assert_eq!(
            usb_scanner_id(&DeviceInfo::new("Honeywell", "Voyager", serial)),
            "scanner:usb:Honeywell:Voyager",
            "serial {serial:?}"
        );
        assert_eq!(
            usb_printer_id(&DeviceInfo::new("Epson", "TM-T88", serial)),
            "printer:Epson:TM-T88",
            "serial {serial:?}"
        );
    }
    // Whitespace around vendor/model is not identity either, and a
    // blank segment mints "unknown" instead of a bare colon.
    assert_eq!(
        usb_scanner_id(&DeviceInfo::new(" Honeywell ", " Voyager ", "")),
        "scanner:usb:Honeywell:Voyager"
    );
    assert_eq!(
        usb_scanner_id(&DeviceInfo::new("", "  ", "")),
        "scanner:usb:unknown:unknown"
    );
    assert_eq!(
        usb_printer_id(&DeviceInfo::new("", "TM-T88", "0000")),
        "printer:unknown:TM-T88"
    );
}

#[test]
fn port_discovery_ids_trim_and_never_end_in_a_bare_colon() {
    assert_eq!(
        port_device_id("scanner", "serial", " COM7 "),
        "scanner:serial:COM7"
    );
    assert_eq!(port_device_id("scanner", "bt", "COM9"), "scanner:bt:COM9");
    assert_eq!(
        port_device_id("display", "serial", "  "),
        "display:serial:unknown"
    );
    assert_eq!(port_device_id("printer", "bt", ""), "printer:bt:unknown");
    assert_eq!(companion_drawer_id("default"), "drawer:kick:default");
    assert_eq!(
        companion_drawer_id(" printer:SN-2 "),
        "drawer:kick:printer:SN-2"
    );
    // A minted scanner id must rank as its family, or auto-detect
    // would offer a serial port ahead of the HID scanner.
    assert_eq!(
        scanner_family_rank(&usb_scanner_id(&DeviceInfo::new("v", "m", ""))),
        0
    );
    assert_eq!(
        scanner_family_rank(&port_device_id("scanner", "bt", "COM9")),
        1
    );
}

// ── Printer/drawer/display/scanner unregister ────────────────────────

#[tokio::test]
async fn unregister_printer_removes_companion_drawer_but_not_siblings() {
    let reg = DriverRegistry::default();
    for id in ["default", "kitchen"] {
        reg.register_printer(id, Arc::new(MockReceiptPrinter::new()))
            .await;
        reg.register_cash_drawer(
            &format!("drawer:kick:{id}"),
            Arc::new(MockCashDrawer::new()),
        )
        .await;
    }
    // A standalone drawer under its own id is not the printer's companion.
    reg.register_cash_drawer("standalone", Arc::new(MockCashDrawer::new()))
        .await;

    reg.unregister_printer("default").await;
    assert!(
        reg.printer("default").await.is_none(),
        "a disabled printer must no longer resolve"
    );
    assert!(
        reg.cash_drawer("default").await.is_none(),
        "the companion kick drawer must not outlive its printer"
    );
    assert!(
        reg.printer("kitchen").await.is_some(),
        "siblings stay bound"
    );
    assert!(reg.cash_drawer("drawer:kick:kitchen").await.is_some());
    assert!(reg.cash_drawer("standalone").await.is_some());

    // Defensive double-unregister and unknown ids are no-ops.
    reg.unregister_printer("default").await;
    reg.unregister_printer("never-existed").await;
    assert_eq!(reg.printer_ids().await, ["kitchen"]);
}

#[tokio::test]
async fn unregister_drawer_display_and_scanner_remove_only_their_id() {
    let reg = DriverRegistry::default();
    reg.register_cash_drawer("drawer-a", Arc::new(MockCashDrawer::new()))
        .await;
    reg.register_display(
        "display-a",
        Arc::new(crate::drivers::mock::MockCustomerDisplay::new()),
    )
    .await;
    reg.register_scanner("scanner-a", Arc::new(MockBarcodeScanner::new()))
        .await;

    reg.unregister_cash_drawer("drawer-a").await;
    reg.unregister_display("display-a").await;
    reg.unregister_scanner("scanner-a").await;
    assert!(reg.cash_drawer("drawer-a").await.is_none());
    assert!(reg.display("display-a").await.is_none());
    assert!(reg.scanner("scanner-a").await.is_none());

    reg.unregister_cash_drawer("drawer-a").await;
    reg.unregister_display("never-existed").await;
    reg.unregister_scanner("never-existed").await;
}

#[test]
fn claimed_scanner_ids_evicts_only_port_scanners_on_claimed_ports() {
    let existing = vec![
        "scanner:serial:COM7".to_string(),
        "scanner:bt:COM9".to_string(),
        "scanner:usb:SN-1".to_string(),
        "scanner:serial:COM3".to_string(),
    ];
    // Case-insensitive, matching port_is_claimed: a profile saved as
    // "com7" claims the port enumeration called COM7.
    assert_eq!(
        claimed_scanner_ids(&existing, &["com7".to_string(), "COM9".to_string()]),
        ["scanner:serial:COM7", "scanner:bt:COM9"]
    );
    assert!(claimed_scanner_ids(&existing, &[]).is_empty());
    assert!(
        claimed_scanner_ids(&existing, &["  ".to_string()]).is_empty(),
        "a blank claim is an unconfigured device, not a claim on every port"
    );
}

// ── EDC terminal lifecycle: unregister / loopback / resilient ────────

#[tokio::test]
async fn unregister_terminal_removes_only_that_terminal() {
    let reg = DriverRegistry::default();
    for id in ["front", "back"] {
        reg.register_terminal(id, Arc::new(crate::drivers::mock::MockEdcTerminal::new()))
            .await;
    }

    reg.unregister_terminal("front").await;
    assert!(
        reg.terminal("front").await.is_none(),
        "an unregistered terminal must no longer resolve — a stale entry \
         would keep taking cards on a terminal the operator removed"
    );
    assert!(reg.terminal("back").await.is_some(), "siblings stay bound");
    assert_eq!(reg.terminal_ids().await, ["back"]);

    // Removing an id that was never registered (or already removed) is a
    // no-op, not an error or a sibling casualty: config reloads unregister
    // defensively before re-registering.
    reg.unregister_terminal("front").await;
    reg.unregister_terminal("never-existed").await;
    assert_eq!(reg.terminal_ids().await, ["back"]);

    // And the id is reusable afterwards.
    reg.register_terminal(
        "front",
        Arc::new(crate::drivers::mock::MockEdcTerminal::with_info(
            DeviceInfo::new("pax", "S920", "S920-0002"),
        )),
    )
    .await;
    assert_eq!(
        reg.terminal("front").await.unwrap().device_info().serial,
        "S920-0002"
    );
}

#[tokio::test]
async fn register_loopback_terminal_installs_a_ready_simulator() {
    let reg = DriverRegistry::default();
    reg.register_loopback_terminal("sim").await;
    let t = reg.terminal("sim").await.expect("registered");
    assert_eq!(t.device_info().vendor, "loopback");
    assert_eq!(
        t.status().await.unwrap(),
        crate::traits::edc::TerminalStatus::Ready
    );
    let txn = t
        .authorize(usd(1000), None)
        .await
        .expect("the default loopback approves");
    assert!(
        txn.starts_with("LOOPBACK-"),
        "simulator ids are recognisable as such, got {txn}"
    );
}

#[tokio::test]
async fn register_resilient_terminal_wraps_without_fabricating_approval() {
    let reg = DriverRegistry::default();
    let mock = Arc::new(crate::drivers::mock::MockEdcTerminal::with_info(
        DeviceInfo::new("pax", "S920", "S920-0003"),
    ));
    reg.register_resilient_terminal("front", mock.clone()).await;
    let t = reg.terminal("front").await.expect("registered");

    // Identity passes through the decorator unchanged.
    assert_eq!(t.device_info().serial, "S920-0003");

    // Unarmed inner terminal: the wrapper must fail closed, never turn a
    // refusal into an approval.
    assert!(
        t.authorize(usd(1000), None).await.is_err(),
        "resilient wrapper must not fabricate an authorisation"
    );

    // Armed: the inner result passes through.
    mock.set_success();
    assert_eq!(t.authorize(usd(1000), None).await.unwrap(), "mock-txn-001");
    assert_eq!(
        t.status().await.unwrap(),
        crate::traits::edc::TerminalStatus::Ready
    );
}

/// Inner terminal that never answers: every call is a transient
/// disconnect, counted so a test can tell whether the breaker consulted
/// it or failed fast on its own.
struct NeverAnswersTerminal {
    calls: std::sync::atomic::AtomicUsize,
}

#[async_trait::async_trait]
impl EdcTerminal for NeverAnswersTerminal {
    async fn status(&self) -> Result<crate::traits::edc::TerminalStatus, crate::error::HalError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(crate::error::HalError::Disconnected)
    }

    async fn authorize(
        &self,
        _amount: kasirmu_core::Money,
        _reference: Option<&str>,
    ) -> Result<String, crate::error::HalError> {
        self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(crate::error::HalError::Disconnected)
    }

    async fn capture(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::traits::edc::EdcPaymentResult, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    async fn refund(
        &self,
        _transaction_id: &str,
        _amount: Option<kasirmu_core::Money>,
    ) -> Result<crate::traits::edc::EdcPaymentResult, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    async fn void(
        &self,
        _transaction_id: &str,
    ) -> Result<crate::traits::edc::EdcPaymentResult, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    async fn settle(
        &self,
    ) -> Result<crate::traits::edc::EdcSettlementResult, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    async fn inquiry(
        &self,
        _invoice: &str,
    ) -> Result<crate::traits::edc::EdcPaymentResult, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    async fn print_receipt(
        &self,
        _transaction_id: &str,
    ) -> Result<Vec<u8>, crate::error::HalError> {
        Err(crate::error::HalError::Disconnected)
    }

    fn device_info(&self) -> DeviceInfo {
        DeviceInfo::new("pax", "S920", "S920-0004")
    }
}

#[tokio::test]
async fn register_resilient_terminal_installs_the_circuit_breaker() {
    // The point of the resilient registration is the breaker: after the
    // default three consecutive transient failures the next call must
    // fail fast WITHOUT consulting the dead terminal again. Registering
    // the inner driver bare would keep hammering it on every sale.
    let reg = DriverRegistry::default();
    let inner = Arc::new(NeverAnswersTerminal {
        calls: std::sync::atomic::AtomicUsize::new(0),
    });
    reg.register_resilient_terminal("front", inner.clone())
        .await;
    let t = reg.terminal("front").await.expect("registered");

    for attempt in 1..=3 {
        assert!(
            matches!(
                t.authorize(usd(1000), None).await,
                Err(crate::error::HalError::Disconnected)
            ),
            "attempt {attempt} reaches the terminal and reports its silence"
        );
    }
    assert_eq!(inner.calls.load(std::sync::atomic::Ordering::SeqCst), 3);

    assert!(
        matches!(
            t.authorize(usd(1000), None).await,
            Err(crate::error::HalError::Timeout(0))
        ),
        "breaker open: fail fast instead of waiting on a dead terminal"
    );
    assert_eq!(
        inner.calls.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "fail-fast must not consult the inner terminal"
    );
}

#[test]
fn configured_baud_falls_back_only_when_unrecorded() {
    // Zero is the unrecorded sentinel from saved profiles: drive the
    // family default, never 0 baud (the port open would fail and the
    // drawer/display would silently never answer).
    assert_eq!(configured_baud(0, 9600), 9600);
    assert_eq!(
        configured_baud(0, crate::drivers::serial_display::DISPLAY_DEFAULT_BAUD),
        crate::drivers::serial_display::DISPLAY_DEFAULT_BAUD
    );
    // A configured rate is driven as configured, even when it differs
    // from the family default in either direction.
    assert_eq!(configured_baud(19200, 9600), 19200);
    assert_eq!(configured_baud(4800, 9600), 4800);
    assert_eq!(configured_baud(9600, 9600), 9600);
}
