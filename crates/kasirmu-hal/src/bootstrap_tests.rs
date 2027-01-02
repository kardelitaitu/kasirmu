//! Registry bootstrap — config parsing and fail-open registration.

use std::sync::Arc;

use super::*;
use crate::traits::edc::EdcTerminal;

fn info(model: &str) -> DeviceInfo {
    DeviceInfo::new("vendor", model, "SN-1")
}

fn printer(id: &str, connection: Connection) -> PrinterConfig {
    PrinterConfig {
        id: id.into(),
        connection,
        info: info(id),
    }
}

// ── Connection::parse ────────────────────────────────────────────────

#[test]
fn parse_accepts_the_profile_vocabulary() {
    assert_eq!(Connection::parse("usb", "", 0), Some(Connection::Usb));
    assert_eq!(
        Connection::parse("serial", "COM3", 115200),
        Some(Connection::Serial {
            port: "COM3".into(),
            baud: 115200
        })
    );
    assert_eq!(
        Connection::parse("bluetooth", "COM7", 0),
        Some(Connection::Bluetooth {
            port: "COM7".into()
        })
    );
    assert_eq!(
        Connection::parse("network", "10.0.0.5:9100", 0),
        Some(Connection::Network {
            addr: "10.0.0.5:9100".into()
        })
    );
}

#[test]
fn parse_is_case_insensitive_and_trims() {
    // Profiles saved by older builds used "USB" and "Network" verbatim from
    // the UI select; settings_tests.rs still asserts both spellings.
    assert_eq!(Connection::parse("USB", "", 0), Some(Connection::Usb));
    assert_eq!(
        Connection::parse("  Network ", " 10.0.0.5:9100 ", 0),
        Some(Connection::Network {
            addr: "10.0.0.5:9100".into()
        })
    );
    assert_eq!(
        Connection::parse("TCP", "host:1", 0),
        Some(Connection::Network {
            addr: "host:1".into()
        })
    );
}

#[test]
fn parse_treats_absent_disabled_and_auto_as_no_connection() {
    for kind in ["none", "disabled", "auto", "", "wat"] {
        assert_eq!(
            Connection::parse(kind, "COM3", 9600),
            None,
            "{kind:?} must not produce a connection"
        );
    }
    // A named transport with no address is unusable, not a default.
    assert_eq!(Connection::parse("serial", "   ", 9600), None);
    assert_eq!(Connection::parse("network", "", 9600), None);
}

#[test]
fn zero_baud_falls_back_to_the_documented_default() {
    assert_eq!(
        Connection::parse("serial", "COM3", 0),
        Some(Connection::Serial {
            port: "COM3".into(),
            baud: DEFAULT_BAUD
        })
    );
    assert_eq!(DEFAULT_BAUD, 9600);
}

// ── apply_config ─────────────────────────────────────────────────────

#[tokio::test]
async fn empty_config_registers_nothing_and_is_not_an_error() {
    let reg = DriverRegistry::default();
    let report = apply_config(&reg, &HardwareConfig::empty()).await;
    assert!(report.ok());
    assert_eq!(report.registered_count(), 0);
    assert_eq!(reg.printer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn network_printer_lands_under_the_id_the_receipt_path_looks_up() {
    // run_print_receipt_inner does registry.printer("default"); before the
    // bootstrap existed that lookup could never resolve.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Network {
                addr: "10.0.0.5:9100".into(),
            },
        )],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered, vec!["printer:default".to_string()]);
    let printer = reg.printer("default").await.expect("registered");
    assert_eq!(printer.device_info().model, "default");
}

#[tokio::test]
async fn registering_a_printer_also_gives_it_a_kick_drawer() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Network { addr: "h:1".into() },
        )],
        ..HardwareConfig::default()
    };
    apply_config(&reg, &cfg).await;
    assert!(
        reg.cash_drawer("drawer:kick:default").await.is_some(),
        "the companion drawer must come from the same config entry"
    );
}

#[tokio::test]
async fn kitchen_and_main_printers_coexist_under_their_own_ids() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer("default", Connection::Network { addr: "a:1".into() }),
            printer(
                "kitchen",
                Connection::Bluetooth {
                    port: "COM8".into(),
                },
            ),
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 2);
    assert!(reg.printer("default").await.is_some());
    assert!(reg.printer("kitchen").await.is_some());
}

#[tokio::test]
async fn serial_printer_registers_the_shared_serial_driver() {
    // Serial printers used to be rejected because drivers/ had no serial
    // printer. BtReceiptPrinter turned out to contain nothing
    // Bluetooth-specific, so they are one driver now and a wired operator
    // gets a working printer instead of a log line.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Serial {
                port: "COM3".into(),
                baud: 19200,
            },
        )],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "{report}");
    assert!(reg.printer("default").await.is_some());
    // The companion drawer must come from the same entry, as with TCP.
    assert!(reg.cash_drawer("drawer:kick:default").await.is_some());
}

#[tokio::test]
async fn every_printer_transport_the_profile_can_name_now_resolves() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer("net", Connection::Network { addr: "h:1".into() }),
            printer(
                "ser",
                Connection::Serial {
                    port: "COM3".into(),
                    baud: 9600,
                },
            ),
            printer(
                "bt",
                Connection::Bluetooth {
                    port: "COM8".into(),
                },
            ),
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "{report}");
    assert_eq!(report.registered_count(), 3);
    for id in ["net", "ser", "bt"] {
        assert!(reg.printer(id).await.is_some(), "{id} must resolve");
    }
}

#[tokio::test]
async fn one_unusable_entry_does_not_stop_the_rest() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Network { addr: "a:1".into() },
        )],
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Wired {
                port: String::default(), // unusable
                baud: 9600,
            },
            info: info("x"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 1, "the printer still lands");
    assert_eq!(report.skipped.len(), 1);
    assert!(reg.printer("default").await.is_some());
    assert!(reg.terminal("edc").await.is_none());
}

#[tokio::test]
async fn display_and_drawer_register_from_their_ports() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "COM2".into(),
            baud: 9600,
            info: info("Bixolon"),
        }],
        drawers: vec![DrawerConfig {
            id: "till".into(),
            port: "COM4".into(),
            baud: 9600,
            info: info("CD-110"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 2);
    assert!(reg.display("pole").await.is_some());
    assert!(reg.cash_drawer("till").await.is_some());
}

#[tokio::test]
async fn blank_port_entries_are_skipped_not_registered() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "  ".into(),
            baud: 9600,
            info: info("x"),
        }],
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Wired {
                port: String::default(),
                baud: 9600,
            },
            info: info("x"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "unconfigured is not a failure");
    assert_eq!(report.skipped.len(), 2);
    assert_eq!(report.registered_count(), 0);
}

#[tokio::test]
async fn card_terminals_register_wired_and_wireless() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        terminals: vec![
            TerminalConfig {
                id: "edc-front".into(),
                connection: TerminalConnection::Wired {
                    port: "COM3".into(),
                    baud: 115200,
                },
                info: info("iPP320"),
            },
            TerminalConfig {
                id: "edc-mobile".into(),
                connection: TerminalConnection::Wireless {
                    target: crate::drivers::edc::WirelessTarget::Network("10.0.0.9:9500".into()),
                },
                info: info("S920"),
            },
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 2);

    let front = reg.terminal("edc-front").await.expect("registered");
    assert_eq!(front.device_info().model, "iPP320");
    // Registered means reachable, not working: the driver is still a stub
    // and must fail closed rather than approve a card.
    assert!(matches!(
        front
            .authorize(
                kasirmu_core::Money {
                    minor_units: 100,
                    currency: "USD".parse::<kasirmu_core::Currency>().unwrap(),
                },
                None,
            )
            .await,
        Err(crate::error::HalError::Unsupported(_))
    ));
    assert!(reg.terminal("edc-mobile").await.is_some());
}

#[tokio::test]
async fn applying_the_same_config_twice_is_idempotent() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Network { addr: "a:1".into() },
        )],
        ..HardwareConfig::default()
    };
    apply_config(&reg, &cfg).await;
    apply_config(&reg, &cfg).await;
    // Overwrite semantics mean one entry per id, not two.
    assert_eq!(reg.printer_ids().await.len(), 1);
    assert_eq!(reg.drawer_ids().await.len(), 1);
}

#[tokio::test]
async fn usb_printer_enumerates_and_never_faults_on_an_empty_bus() {
    // The one branch that touches hardware. On a machine with no printer it
    // must skip rather than reject or panic, and it must never claim a
    // registration the lookup cannot confirm.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer("default", Connection::Usb)],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "an absent USB printer is not a fault");
    assert_eq!(
        report.registered.is_empty(),
        reg.printer("default").await.is_none(),
        "a reported registration must match the lookup"
    );
}

#[tokio::test]
async fn multiple_usb_printers_hoist_discovery_and_skip_when_absent() {
    // O-M44: Multiple configured USB printers must not fail or panic and
    // must hoist bus enumeration above the loop.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer("printer-1", Connection::Usb),
            printer("printer-2", Connection::Usb),
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "absent USB printers must not fault");
    assert_eq!(report.skipped.len(), 2);
}

#[test]
fn report_display_names_the_counts() {
    // The sample reason is one the bootstrap can still actually produce;
    // it used to quote the serial-printer rejection, which no longer exists.
    let report = BootstrapReport {
        registered: vec!["printer:default".into()],
        skipped: vec![],
        rejected: vec![(
            "terminal:t-1".into(),
            "no HAL terminal driver for wired + tcp".into(),
        )],
    };
    let text = report.to_string();
    assert!(text.contains("1 registered"), "{text}");
    assert!(text.contains("1 rejected"), "{text}");
    assert!(text.contains("no HAL terminal driver"), "{text}");
}

#[test]
fn config_len_counts_every_category() {
    let cfg = HardwareConfig {
        printers: vec![printer("a", Connection::Usb)],
        displays: vec![DisplayConfig {
            id: "d".into(),
            port: "COM1".into(),
            baud: 9600,
            info: info("d"),
        }],
        drawers: vec![],
        terminals: vec![],
        autodetect_scanners: true,
    };
    assert_eq!(cfg.len(), 2);
    assert!(!cfg.is_empty());
    // Autodetect is a behaviour, not a device the operator named: it must
    // not count toward len() or flip is_empty(), or "nothing configured"
    // would read as "two devices set up" on a fresh install.
    assert_eq!(cfg.len(), 2, "autodetect adds no device count");
    assert!(HardwareConfig::empty().is_empty());
    assert!(
        !HardwareConfig::empty().autodetect_scanners,
        "default must not enumerate; config_from_profile opts in"
    );
}

#[test]
fn claimed_ports_collects_every_configured_device_port() {
    // The exclusion is only as good as this list: a port missed here is a
    // port the scanner auto-detect will still try to open, which is exactly
    // the COM7 failure this wiring exists to prevent.
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Serial {
                port: "COM7".into(),
                baud: 9600,
            },
        )],
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "COM4".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: "drawer".into(),
            port: "COM5".into(),
            baud: 9600,
            info: info("drawer"),
        }],
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Wired {
                port: "COM6".into(),
                baud: 115200,
            },
            info: info("edc"),
        }],
        autodetect_scanners: true,
    };

    let claimed = claimed_ports(&cfg);
    for port in ["COM7", "COM4", "COM5", "COM6"] {
        assert!(
            claimed.iter().any(|p| p == port),
            "{port} must be claimed: {claimed:?}"
        );
    }
}

#[test]
fn an_unconfigured_device_claims_no_port() {
    // A disabled device records an empty port. Claiming "" would match
    // nothing today but silently break the moment a port were named that.
    let cfg = HardwareConfig {
        printers: vec![printer("default", Connection::Usb)],
        autodetect_scanners: true,
        ..HardwareConfig::empty()
    };
    assert_eq!(claimed_ports(&cfg), [] as [std::string::String; 0]);
    assert_eq!(
        claimed_ports(&HardwareConfig::empty()),
        [] as [std::string::String; 0]
    );
}

#[tokio::test]
async fn autodetect_off_registers_no_scanner() {
    // The opt-out has to be real, or "I configured no scanners" would still
    // bind whatever was attached.
    let reg = DriverRegistry::default();
    let report = apply_config(&reg, &HardwareConfig::empty()).await;
    assert!(report.ok());
    assert!(
        reg.scanner_ids().await.is_empty(),
        "an empty config must not enumerate"
    );
}

#[tokio::test]
async fn autodetect_binds_scanners_and_reports_exactly_those() {
    // What the bootstrap reports must be what a lookup can find, and it must
    // be scanners only — a printer bound here would never be reached, since
    // the receipt path asks for "default".
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        autodetect_scanners: true,
        ..HardwareConfig::empty()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.ok(), "no attached scanner is not a fault");
    assert!(
        report.rejected.is_empty(),
        "autodetect must not reject anything: {:?}",
        report.rejected
    );
    assert_eq!(report.registered, reg.scanner_ids().await);
    assert_eq!(reg.printer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn autodetect_leaves_a_configured_printer_on_default_reachable() {
    // The whole point of splitting the two mechanisms: enumeration must not
    // disturb the id the receipt path actually looks up.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "default",
            Connection::Serial {
                port: "COM9".into(),
                baud: 9600,
            },
        )],
        autodetect_scanners: true,
        ..HardwareConfig::empty()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.registered.contains(&"printer:default".to_string()));
    assert!(reg.printer("default").await.is_some());
}

#[tokio::test]
async fn loopback_terminal_registers_and_does_not_claim_ports() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        terminals: vec![TerminalConfig {
            id: "term-sim".into(),
            connection: TerminalConnection::Loopback {
                address: "loopback://decline".into(),
            },
            info: info("Sim1"),
        }],
        ..HardwareConfig::empty()
    };
    let report = apply_config(&reg, &cfg).await;
    assert!(report.registered.contains(&"terminal:term-sim".to_string()));
    assert!(reg.terminal("term-sim").await.is_some());
    assert_eq!(claimed_ports(&cfg), [] as [std::string::String; 0]);
}

#[allow(dead_code)]
fn trait_objects_are_send_sync() {
    // The registry stores Arc<dyn Trait>; this would fail to build if a
    // config-registered driver were not usable as one.
    let _printer: Option<Arc<dyn crate::traits::printer::ReceiptPrinter>> = None;
    let _terminal: Option<Arc<dyn EdcTerminal>> = None;
}

// ── identity normalisation (HAL-3) ───────────────────────────────────

#[tokio::test]
async fn blank_printer_ids_are_skipped_not_registered() {
    // A printer bound under "" or "  " can never be reached by the
    // receipt path's printer("default") lookup, yet the report claimed
    // it registered — and its companion drawer polluted drawer_ids.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer("", Connection::Network { addr: "a:1".into() }),
            printer("   ", Connection::Network { addr: "b:1".into() }),
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped.len(), 2, "{report}");
    assert_eq!(reg.printer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn printer_id_is_trimmed_to_the_lookup_key() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer(
            "  default  ",
            Connection::Network { addr: "a:1".into() },
        )],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered, vec!["printer:default".to_string()]);
    assert!(reg.printer("default").await.is_some());
    assert!(reg.cash_drawer("drawer:kick:default").await.is_some());
}

#[tokio::test]
async fn control_bearing_ids_and_addresses_are_skipped_not_registered() {
    // Operator padding is repaired by trimming (the test above), but a
    // control character inside a registry id or address is garbled
    // material, not paste noise: registering it verbatim binds a device
    // under a key no lookup can name. Refusal reads as unconfigured,
    // the same skip a blank entry gets.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer("def\u{7}ault", Connection::Network { addr: "a:1".into() }),
            printer(
                "kitchen",
                Connection::Serial {
                    port: "COM\u{7}3".into(),
                    baud: 9600,
                },
            ),
        ],
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Loopback {
                address: "loopback\u{7}".into(),
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped.len(), 3, "{report}");
    assert!(reg.printer_ids().await.is_empty());
    assert!(reg.terminal_ids().await.is_empty());
    assert_eq!(
        claimed_ports(&cfg),
        vec!["a:1".to_string()],
        "a garbled port must not claim scanner exclusion either"
    );
}

#[tokio::test]
async fn directly_constructed_blank_connections_are_skipped() {
    // Connection::parse refuses a blank address, but the enum variants
    // are pub: a hand-built config bypassed that guard and registered
    // drivers bound to a whitespace port/address.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![
            printer(
                "ser",
                Connection::Serial {
                    port: "  ".into(),
                    baud: 9600,
                },
            ),
            printer(
                "bt",
                Connection::Bluetooth {
                    port: String::default(),
                },
            ),
            printer(
                "net",
                Connection::Network {
                    addr: " \t ".into(),
                },
            ),
        ],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped.len(), 3, "{report}");
    assert_eq!(reg.printer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn blank_display_drawer_and_terminal_ids_are_skipped() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        displays: vec![DisplayConfig {
            id: " ".into(),
            port: "COM2".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: String::default(),
            port: "COM4".into(),
            baud: 9600,
            info: info("till"),
        }],
        terminals: vec![TerminalConfig {
            id: "  ".into(),
            connection: TerminalConnection::Wired {
                port: "COM3".into(),
                baud: 9600,
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped.len(), 3, "{report}");
    assert_eq!(reg.display_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.drawer_ids().await, [] as [std::string::String; 0]);
    assert_eq!(reg.terminal_ids().await, [] as [std::string::String; 0]);
}

#[tokio::test]
async fn display_drawer_and_terminal_ids_are_trimmed() {
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        displays: vec![DisplayConfig {
            id: " pole ".into(),
            port: " COM2 ".into(),
            baud: 19200,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: " till ".into(),
            port: " COM4 ".into(),
            baud: 19200,
            info: info("till"),
        }],
        terminals: vec![TerminalConfig {
            id: " edc ".into(),
            connection: TerminalConnection::Wireless {
                target: crate::drivers::edc::WirelessTarget::Network(" 10.0.0.9:9500 ".into()),
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 3, "{report}");
    assert!(reg.display("pole").await.is_some());
    assert!(reg.cash_drawer("till").await.is_some());
    assert!(reg.terminal("edc").await.is_some());
}

#[tokio::test]
async fn duplicate_printer_id_last_wins_and_report_counts_it_once() {
    // Registry overwrite semantics are documented, so the later entry
    // wins — but the report must not claim two registrations for the
    // one entry the registry actually holds.
    let reg = DriverRegistry::default();
    let mut first = printer("default", Connection::Network { addr: "a:1".into() });
    first.info = info("first");
    let mut second = printer("default", Connection::Network { addr: "b:1".into() });
    second.info = info("second");
    let cfg = HardwareConfig {
        printers: vec![first, second],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered, vec!["printer:default".to_string()]);
    assert_eq!(reg.printer_ids().await.len(), 1);
    assert_eq!(
        reg.printer("default").await.unwrap().device_info().model,
        "second"
    );
}

#[tokio::test]
async fn blank_loopback_terminal_address_is_skipped() {
    // A loopback terminal approves sales; a blank address silently
    // building the default approving simulator is the one skip that
    // must never become a registration.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        terminals: vec![TerminalConfig {
            id: "sim".into(),
            connection: TerminalConnection::Loopback {
                address: "  ".into(),
            },
            info: info("sim"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped.len(), 1, "{report}");
    assert!(reg.terminal("sim").await.is_none());
}

#[test]
fn claimed_ports_trims_drops_blanks_and_dedupes() {
    let cfg = HardwareConfig {
        printers: vec![
            printer(
                "default",
                Connection::Serial {
                    port: " COM7 ".into(),
                    baud: 9600,
                },
            ),
            printer(
                "kitchen",
                Connection::Bluetooth {
                    port: "COM8 ".into(),
                },
            ),
        ],
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "com7".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: "till".into(),
            port: "  ".into(),
            baud: 9600,
            info: info("till"),
        }],
        terminals: vec![
            TerminalConfig {
                id: "edc".into(),
                connection: TerminalConnection::Wired {
                    port: " COM6 ".into(),
                    baud: 115200,
                },
                info: info("edc"),
            },
            TerminalConfig {
                id: "edc-mobile".into(),
                connection: TerminalConnection::Wireless {
                    target: crate::drivers::edc::WirelessTarget::Network(" 10.0.0.9:9500 ".into()),
                },
                info: info("edc-mobile"),
            },
        ],
        autodetect_scanners: true,
    };
    assert_eq!(
        claimed_ports(&cfg),
        vec![
            "COM7".to_string(),
            "COM8".into(),
            "COM6".into(),
            "10.0.0.9:9500".into()
        ]
    );
}

#[test]
fn serial_registration_honours_the_configured_baud() {
    // DisplayConfig/DrawerConfig carried a baud the registry helpers
    // silently replaced with 9600. The pure registration decision is
    // the seam: apply_config passes exactly this baud through.
    assert_eq!(
        serial_registration(" pole ", " COM2 ", 19200),
        Some(("pole".to_string(), "COM2".to_string(), 19200))
    );
    assert_eq!(
        serial_registration("till", "COM4", 0),
        Some(("till".to_string(), "COM4".to_string(), DEFAULT_BAUD))
    );
    assert_eq!(serial_registration(" ", "COM2", 9600), None);
    assert_eq!(serial_registration("pole", "  ", 9600), None);
}

#[test]
fn connection_normalized_trims_and_defaults_zero_baud() {
    assert_eq!(
        Connection::Serial {
            port: " COM3 ".into(),
            baud: 0
        }
        .normalized(),
        Some(Connection::Serial {
            port: "COM3".into(),
            baud: DEFAULT_BAUD
        })
    );
    assert_eq!(
        Connection::Serial {
            port: "COM3".into(),
            baud: 115200
        }
        .normalized(),
        Some(Connection::Serial {
            port: "COM3".into(),
            baud: 115200
        })
    );
    assert_eq!(Connection::Usb.normalized(), Some(Connection::Usb));
    assert_eq!(Connection::Network { addr: " ".into() }.normalized(), None);
}

#[test]
fn terminal_connection_normalized_trims_and_refuses_blank() {
    assert_eq!(
        normalized_terminal_connection(&TerminalConnection::Wireless {
            target: crate::drivers::edc::WirelessTarget::Bluetooth(" AA:BB ".into()),
        }),
        Some(TerminalConnection::Wireless {
            target: crate::drivers::edc::WirelessTarget::Bluetooth("AA:BB".into()),
        })
    );
    assert_eq!(
        normalized_terminal_connection(&TerminalConnection::Wired {
            port: " COM3 ".into(),
            baud: 0,
        }),
        Some(TerminalConnection::Wired {
            port: "COM3".into(),
            baud: crate::drivers::edc::wired::DEFAULT_BAUD,
        })
    );
    assert_eq!(
        normalized_terminal_connection(&TerminalConnection::Loopback {
            address: " loopback://decline ".into(),
        }),
        Some(TerminalConnection::Loopback {
            address: "loopback://decline".into(),
        })
    );
    assert_eq!(
        normalized_terminal_connection(&TerminalConnection::Loopback {
            address: String::default(),
        }),
        None
    );
}

// ── mutation pins (2026-12-31) ───────────────────────────────────────

#[test]
fn parse_bt_and_ethernet_aliases_and_refuses_blank_bluetooth() {
    // The alias arms are profile vocabulary a saved config may carry;
    // dropping one silently skips that printer at startup.
    assert_eq!(
        Connection::parse("bt", "COM7", 0),
        Some(Connection::Bluetooth {
            port: "COM7".into()
        })
    );
    assert_eq!(
        Connection::parse("ethernet", "10.0.0.5:9100", 0),
        Some(Connection::Network {
            addr: "10.0.0.5:9100".into()
        })
    );
    // Bluetooth shares the addressed-transport rule: no port, no driver.
    assert_eq!(Connection::parse("bluetooth", "   ", 0), None);
    assert_eq!(Connection::parse("bt", "", 0), None);
}

#[test]
fn connection_address_names_only_addressed_transports() {
    assert_eq!(Connection::Usb.address(), None);
    assert_eq!(
        Connection::Serial {
            port: "COM3".into(),
            baud: 9600
        }
        .address(),
        Some("COM3")
    );
    assert_eq!(
        Connection::Bluetooth {
            port: "COM7".into()
        }
        .address(),
        Some("COM7")
    );
    assert_eq!(
        Connection::Network {
            addr: "10.0.0.5:9100".into()
        }
        .address(),
        Some("10.0.0.5:9100")
    );
}

#[test]
fn config_len_and_is_empty_count_drawers_and_terminals() {
    // A drawer-only or terminal-only till is configured hardware:
    // len/is_empty must not read it as an empty profile.
    let drawer_only = HardwareConfig {
        drawers: vec![DrawerConfig {
            id: "till".into(),
            port: "COM4".into(),
            baud: 9600,
            info: info("till"),
        }],
        ..HardwareConfig::default()
    };
    assert_eq!(drawer_only.len(), 1);
    assert!(!drawer_only.is_empty());

    let terminal_only = HardwareConfig {
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Wired {
                port: "COM3".into(),
                baud: 9600,
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    assert_eq!(terminal_only.len(), 1);
    assert!(!terminal_only.is_empty());

    let all = HardwareConfig {
        printers: vec![printer("default", Connection::Usb)],
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "COM2".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: drawer_only.drawers.clone(),
        terminals: terminal_only.terminals.clone(),
        autodetect_scanners: false,
    };
    assert_eq!(all.len(), 4);
    assert!(!all.is_empty());
}

#[test]
fn report_ok_is_false_when_anything_was_rejected() {
    // ok() is the caller's one-bit summary: a rejection hidden behind
    // ok() is a device the operator believes registered.
    let rejected = BootstrapReport {
        registered: vec!["printer:default".into()],
        skipped: vec![],
        rejected: vec![("terminal:edc".into(), "no driver".into())],
    };
    assert!(!rejected.ok());
    let skipped_only = BootstrapReport {
        registered: vec![],
        skipped: vec!["printer:".into()],
        rejected: vec![],
    };
    assert!(skipped_only.ok());
}

#[tokio::test]
async fn wireless_terminal_with_blank_target_is_skipped_not_registered() {
    for target in [
        crate::drivers::edc::WirelessTarget::Bluetooth("  ".into()),
        crate::drivers::edc::WirelessTarget::Network(String::default()),
    ] {
        assert_eq!(
            normalized_terminal_connection(&TerminalConnection::Wireless { target }),
            None
        );
    }
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        terminals: vec![TerminalConfig {
            id: "edc".into(),
            connection: TerminalConnection::Wireless {
                target: crate::drivers::edc::WirelessTarget::Network("  ".into()),
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(report.skipped, vec!["terminal:edc".to_string()]);
    assert!(reg.terminal("edc").await.is_none());
}

#[tokio::test]
async fn skipped_report_keys_name_the_category() {
    // The skipped list is what the startup log shows the operator;
    // each entry must name the category that was skipped.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        printers: vec![printer("", Connection::Network { addr: "a:1".into() })],
        displays: vec![DisplayConfig {
            id: "pole".into(),
            port: "  ".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: "till".into(),
            port: String::default(),
            baud: 9600,
            info: info("till"),
        }],
        terminals: vec![TerminalConfig {
            id: " ".into(),
            connection: TerminalConnection::Wired {
                port: "COM3".into(),
                baud: 9600,
            },
            info: info("edc"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(
        report.skipped,
        vec![
            "printer:".to_string(),
            "display:pole".into(),
            "drawer:till".into(),
            "terminal:".into(),
        ]
    );
}

#[tokio::test]
async fn control_bearing_display_and_drawer_ids_are_not_echoed_in_skipped_keys() {
    // Printer/terminal skips collapse a garbled id to "category:"; the
    // display/drawer arms echoed the raw trimmed id, control character
    // included, into the report the startup log prints.
    let reg = DriverRegistry::default();
    let cfg = HardwareConfig {
        displays: vec![DisplayConfig {
            id: "po\u{7}le".into(),
            port: "COM2".into(),
            baud: 9600,
            info: info("pole"),
        }],
        drawers: vec![DrawerConfig {
            id: "ti\u{7}ll".into(),
            port: "COM4".into(),
            baud: 9600,
            info: info("till"),
        }],
        ..HardwareConfig::default()
    };
    let report = apply_config(&reg, &cfg).await;
    assert_eq!(report.registered_count(), 0, "{report}");
    assert_eq!(
        report.skipped,
        vec!["display:".to_string(), "drawer:".into()]
    );
    assert!(reg.display_ids().await.is_empty());
    assert!(reg.drawer_ids().await.is_empty());
}
