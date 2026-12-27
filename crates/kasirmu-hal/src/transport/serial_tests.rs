use super::*;

#[test]
fn probe_serial_does_not_panic() {
    // This test just verifies the function runs without panicking.
    // No hardware expected in CI — should return an empty vec or error.
    let result = probe_ports(true);
    assert!(result.is_ok() || result.is_err());
}

// ── SerialPortInfo struct tests ──────────────────────────────────

#[test]
fn serial_port_info_debug() {
    let info = SerialPortInfo {
        port_name: "COM3".into(),
        description: "FTDI FT232R USB UART".into(),
        vid: Some(0x0403),
        pid: Some(0x6001),
    };
    let debug = format!("{info:?}");
    assert!(debug.contains("COM3"));
    assert!(debug.contains("FTDI"));
    assert!(debug.contains("1027")); // 0x0403 in decimal
    assert!(debug.contains("24577")); // 0x6001 in decimal
}

#[test]
fn serial_port_info_clone_eq() {
    let info = SerialPortInfo {
        port_name: "COM3".into(),
        description: "Test".into(),
        vid: Some(0x0403),
        pid: Some(0x6001),
    };
    let cloned = info.clone();
    assert_eq!(info.port_name, cloned.port_name);
    assert_eq!(info.description, cloned.description);
    assert_eq!(info.vid, cloned.vid);
    assert_eq!(info.pid, cloned.pid);
}

#[test]
fn serial_port_info_no_vid_pid() {
    let info = SerialPortInfo {
        port_name: "COM1".into(),
        description: "Onboard Serial".into(),
        vid: None,
        pid: None,
    };
    assert_eq!(info.port_name, "COM1");
    assert!(info.vid.is_none());
    assert!(info.pid.is_none());
}

#[test]
fn serial_port_info_vid_only() {
    let info = SerialPortInfo {
        port_name: "/dev/ttyS0".into(),
        description: "Legacy Serial".into(),
        vid: Some(0x0403),
        pid: None,
    };
    assert_eq!(info.vid, Some(0x0403));
    assert!(info.pid.is_none());
}

#[test]
fn serial_port_info_empty_description() {
    let info = SerialPortInfo {
        port_name: "/dev/ttyUSB0".into(),
        description: String::new(),
        vid: None,
        pid: None,
    };
    assert_eq!(info.description, "");
}

// ── description_for_type tests ───────────────────────────────────

#[test]
fn description_for_usb_port_with_manufacturer() {
    let info = UsbPortInfo {
        vid: 0x0403,
        pid: 0x6001,
        serial_number: Some("A123".into()),
        manufacturer: Some("FTDI".into()),
        product: Some("FT232R".into()),
    };
    let desc = description_for_type(&SerialPortType::UsbPort(info));
    assert_eq!(desc, "FTDI FT232R");
}

#[test]
fn description_for_usb_port_without_manufacturer() {
    let info = UsbPortInfo {
        vid: 0x1A86,
        pid: 0x7523,
        serial_number: None,
        manufacturer: None,
        product: None,
    };
    let desc = description_for_type(&SerialPortType::UsbPort(info));
    assert_eq!(desc, "Unknown USB Serial");
}

#[test]
fn description_for_usb_port_product_only() {
    let info = UsbPortInfo {
        vid: 0x1A86,
        pid: 0x7523,
        serial_number: None,
        manufacturer: None,
        product: Some("CH340".into()),
    };
    let desc = description_for_type(&SerialPortType::UsbPort(info));
    assert_eq!(desc, "Unknown CH340");
}

#[test]
fn description_for_bluetooth_port() {
    let desc = description_for_type(&SerialPortType::BluetoothPort);
    assert_eq!(desc, "Bluetooth Serial");
}

#[test]
fn description_for_pci_port() {
    let desc = description_for_type(&SerialPortType::PciPort);
    assert_eq!(desc, "PCI Serial");
}

// ── Known serial adapters tests ──────────────────────────────────

#[test]
fn known_serial_adapters_non_empty() {
    assert!(!KNOWN_SERIAL_ADAPTERS.is_empty());
}

#[test]
fn known_serial_adapters_no_duplicates() {
    let len = KNOWN_SERIAL_ADAPTERS.len();
    let mut unique: Vec<_> = KNOWN_SERIAL_ADAPTERS.to_vec();
    unique.sort();
    unique.dedup();
    assert_eq!(
        unique.len(),
        len,
        "KNOWN_SERIAL_ADAPTERS has duplicate entries"
    );
}

#[test]
fn known_serial_adapters_contains_ftdi() {
    assert!(KNOWN_SERIAL_ADAPTERS.contains(&(0x0403, 0x6001)));
}

#[test]
fn known_serial_adapters_contains_ch340() {
    assert!(KNOWN_SERIAL_ADAPTERS.contains(&(0x1A86, 0x7523)));
}

#[test]
fn known_serial_adapters_count() {
    assert_eq!(KNOWN_SERIAL_ADAPTERS.len(), 11);
}

// ── probe classification (candidate_port_info / bluetooth_port_infos) ──

fn enumerated(name: &str, port_type: SerialPortType) -> serialport::SerialPortInfo {
    serialport::SerialPortInfo {
        port_name: name.into(),
        port_type,
    }
}

fn usb_adapter(vid: u16, pid: u16) -> SerialPortType {
    SerialPortType::UsbPort(UsbPortInfo {
        vid,
        pid,
        serial_number: None,
        manufacturer: Some("FTDI".into()),
        product: Some("FT232R".into()),
    })
}

#[test]
fn only_known_keeps_a_known_adapter_with_its_ids() {
    let kept = candidate_port_info(
        true,
        enumerated("/dev/ttyUSB0", usb_adapter(0x0403, 0x6001)),
    )
    .expect("a known FTDI adapter is a POS candidate");
    assert_eq!(kept.port_name, "/dev/ttyUSB0");
    assert_eq!(kept.vid, Some(0x0403));
    assert_eq!(kept.pid, Some(0x6001));
    assert_eq!(kept.description, "FTDI FT232R");
}

#[test]
fn only_known_drops_an_unrecognised_usb_adapter() {
    // A known vendor with an unknown product is still unrecognised: the
    // pair must match, or any FTDI gadget would be offered as POS hardware.
    for (vid, pid) in [(0x1234, 0x5678), (0x0403, 0x9999)] {
        assert!(
            candidate_port_info(true, enumerated("/dev/ttyUSB1", usb_adapter(vid, pid))).is_none(),
            "{vid:#06x}:{pid:#06x} must not be a candidate under only_known"
        );
    }
}

#[test]
fn only_known_drops_bluetooth_so_it_is_not_registered_twice() {
    // Bluetooth SPP is enumerated by probe_bluetooth and bound by its own
    // drivers; keeping it here too gave one port two registry entries.
    assert!(candidate_port_info(true, enumerated("COM7", SerialPortType::BluetoothPort)).is_none());
}

#[test]
fn only_known_keeps_ports_without_vid_pid() {
    // No VID/PID means the OS cannot identify the device (PCI card, or an
    // unclassified port) — the operator may have configured it explicitly,
    // so it stays a candidate rather than vanishing from the picker.
    for (name, port_type) in [
        ("COM1", SerialPortType::PciPort),
        ("/dev/ttyS0", SerialPortType::Unknown),
    ] {
        let kept = candidate_port_info(true, enumerated(name, port_type))
            .unwrap_or_else(|| panic!("{name} without VID/PID stays a candidate"));
        assert_eq!(kept.port_name, name);
        assert_eq!(kept.vid, None);
        assert_eq!(kept.pid, None);
    }
}

#[test]
fn raw_listing_keeps_every_port() {
    // only_known=false is the setup-wizard raw listing: Bluetooth and
    // unrecognised adapters included, ids still carried for display.
    let bt = candidate_port_info(false, enumerated("COM7", SerialPortType::BluetoothPort))
        .expect("raw listing keeps Bluetooth");
    assert_eq!(bt.description, "Bluetooth Serial");
    assert_eq!(bt.vid, None);

    let unknown = candidate_port_info(
        false,
        enumerated("/dev/ttyUSB2", usb_adapter(0x1234, 0x5678)),
    )
    .expect("raw listing keeps unrecognised adapters");
    assert_eq!(unknown.vid, Some(0x1234));
    assert_eq!(unknown.pid, Some(0x5678));
}

#[test]
fn bluetooth_listing_keeps_only_bluetooth_ports() {
    let ports = bluetooth_port_infos(vec![
        enumerated("/dev/ttyUSB0", usb_adapter(0x0403, 0x6001)),
        enumerated("COM7", SerialPortType::BluetoothPort),
        enumerated("COM1", SerialPortType::PciPort),
        enumerated("COM9", SerialPortType::BluetoothPort),
    ]);
    let names: Vec<&str> = ports.iter().map(|p| p.port_name.as_str()).collect();
    assert_eq!(names, ["COM7", "COM9"], "enumeration order is preserved");
    for port in &ports {
        assert_eq!(port.description, "Bluetooth Serial");
        assert_eq!(port.vid, None, "a paired SPP port reports no VID");
        assert_eq!(port.pid, None, "a paired SPP port reports no PID");
    }
}

#[test]
fn description_for_unknown_port_names_the_type() {
    assert_eq!(
        description_for_type(&SerialPortType::Unknown),
        "Unknown",
        "an unclassified port is labelled, not blank"
    );
}
