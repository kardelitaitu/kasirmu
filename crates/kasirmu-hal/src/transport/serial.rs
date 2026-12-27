/*
last audited 25-07-26 by RSA-Agent (kasirmu-hal slice A: verified)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: clean
next: none | perf: N/A
*/
//! Serial port enumeration and connection helpers for serial barcode
//! scanners and serial receipt printers.
//!
//! Many barcode scanners (e.g. Honeywell, Datalogic) and receipt printers
//! (e.g. Epson) offer a serial (RS-232) interface. On modern machines
//! this is usually accessed via a USB-to-serial adapter (FTDI, CH340,
//! CP210x, Prolific).

use std::time::Duration;

use serialport::{SerialPort, SerialPortBuilder, SerialPortType, UsbPortInfo, available_ports};

use crate::error::HalError;

/// Known VID/PID pairs for common USB-to-serial adapters used by POS
/// hardware. These are matched against the adapter, not the peripheral
/// itself (which might have a generic serial interface).
const KNOWN_SERIAL_ADAPTERS: &[(u16, u16)] = &[
    (0x0403, 0x6001), // FTDI FT232R
    (0x0403, 0x6015), // FTDI FT231X
    (0x0403, 0x6010), // FTDI FT2232C
    (0x0403, 0x6011), // FTDI FT4232
    (0x1A86, 0x7523), // CH340
    (0x1A86, 0x55D4), // CH34x (newer)
    (0x10C4, 0xEA60), // CP210x
    (0x10C4, 0xEA70), // CP210x (CP2102N)
    (0x067B, 0x2303), // Prolific PL2303
    (0x067B, 0x23C3), // Prolific PL2303GC
    (0x0403, 0xFA00), // Honeywell specific adapter
];

/// Static metadata about a discovered serial port.
#[derive(Debug, Clone)]
pub struct SerialPortInfo {
    /// OS port name (e.g. `"COM3"` on Windows, `"/dev/ttyUSB0"` on Linux).
    pub port_name: String,
    /// Human-readable description (if available).
    pub description: String,
    /// USB vendor ID if the port is behind a USB adapter.
    pub vid: Option<u16>,
    /// USB product ID if the port is behind a USB adapter.
    pub pid: Option<u16>,
}

/// Enumerate serial ports and return those connected via known POS
/// hardware adapters, or all ports when `only_known` is false.
///
/// With `only_known` the result is the set of *candidate* POS ports: a USB
/// port must sit behind a known adapter, and Bluetooth SPP ports are
/// excluded outright. Bluetooth ports are not unidentified hardware — they
/// are enumerated separately by [`probe_bluetooth()`] and bound by their own
/// drivers (`BtBarcodeScanner`, `BtReceiptPrinter`). Listing them here too
/// registered one paired COM port twice and put an unopened, unproven port
/// ahead of a real HID scanner in the auto-detect order.
///
/// Pass `false` for a raw listing (setup-wizard style pickers), which keeps
/// every port the OS reports.
pub fn probe_ports(only_known: bool) -> Result<Vec<SerialPortInfo>, HalError> {
    let ports =
        available_ports().map_err(|e| HalError::Io(std::io::Error::other(e.to_string())))?;

    Ok(ports
        .into_iter()
        .filter_map(|port| candidate_port_info(only_known, port))
        .collect())
}

/// Classify one enumerated port for [`probe_ports`]: `Some` keeps it as a
/// candidate, `None` drops it.
///
/// Extracted pure because the decision is the part that can go wrong — a
/// Bluetooth SPP port kept here as well as in [`probe_bluetooth`] gives one
/// physical port two registry entries, and an unrecognised USB adapter kept
/// under `only_known` offers a random serial gadget as POS hardware — while
/// the enumeration around it needs real ports to reach.
fn candidate_port_info(
    only_known: bool,
    port: serialport::SerialPortInfo,
) -> Option<SerialPortInfo> {
    let (vid, pid) = match &port.port_type {
        SerialPortType::UsbPort(UsbPortInfo { vid, pid, .. }) => (Some(*vid), Some(*pid)),
        SerialPortType::BluetoothPort => (None, None),
        SerialPortType::PciPort => (None, None),
        _ => (None, None),
    };

    if only_known {
        // Bluetooth SPP has its own enumeration and its own drivers;
        // binding it here as well would give one physical port two
        // registry entries under two different drivers.
        if matches!(port.port_type, SerialPortType::BluetoothPort) {
            return None;
        }

        let adapter_matched = vid
            .zip(pid)
            .is_some_and(|(v, p)| KNOWN_SERIAL_ADAPTERS.contains(&(v, p)));

        // If vid/pid are available but not in our known list, skip.
        // If no vid/pid (e.g. PCI serial card), include it — the
        // user might have explicitly configured it.
        if vid.is_some() && pid.is_some() && !adapter_matched {
            return None;
        }
    }

    Some(SerialPortInfo {
        port_name: port.port_name,
        description: description_for_type(&port.port_type),
        vid,
        pid,
    })
}

/// Open a serial port at the given baud rate with typical POS device
/// settings (8 data bits, 1 stop bit, no parity, no flow control).
pub fn open_port(port_name: &str, baud_rate: u32) -> Result<Box<dyn SerialPort>, HalError> {
    serialport::new(port_name, baud_rate)
        .data_bits(serialport::DataBits::Eight)
        .stop_bits(serialport::StopBits::One)
        .parity(serialport::Parity::None)
        .flow_control(serialport::FlowControl::None)
        .timeout(Duration::from_millis(1000))
        .open()
        .map_err(|e| HalError::NotFound(format!("failed to open serial port {port_name}: {e}")))
}

/// Open a serial port with full custom settings.
pub fn open_port_with_settings(
    builder: SerialPortBuilder,
) -> Result<Box<dyn SerialPort>, HalError> {
    builder
        .open()
        .map_err(|e| HalError::NotFound(format!("failed to open serial port: {e}")))
}

/// Enumerate only Bluetooth SPP serial ports — used by BT receipt printers.
///
/// On Windows these appear as virtual COM ports after pairing; on Linux
/// as `/dev/rfcomm*` or `/dev/tty*` with Bluetooth port type.
pub fn probe_bluetooth() -> Result<Vec<SerialPortInfo>, HalError> {
    let ports =
        available_ports().map_err(|e| HalError::Io(std::io::Error::other(e.to_string())))?;

    Ok(bluetooth_port_infos(ports))
}

/// Keep only the Bluetooth SPP ports from an enumeration, as
/// [`probe_bluetooth`] reports them: no VID/PID (a paired SPP port has
/// neither), the Bluetooth description. Extracted pure for the same
/// reason as [`candidate_port_info`].
fn bluetooth_port_infos(ports: Vec<serialport::SerialPortInfo>) -> Vec<SerialPortInfo> {
    ports
        .into_iter()
        .filter(|p| matches!(p.port_type, SerialPortType::BluetoothPort))
        .map(|p| SerialPortInfo {
            port_name: p.port_name,
            description: description_for_type(&p.port_type),
            vid: None,
            pid: None,
        })
        .collect()
}

fn description_for_type(port_type: &SerialPortType) -> String {
    match port_type {
        SerialPortType::UsbPort(info) => {
            format!(
                "{} {}",
                info.manufacturer.as_deref().unwrap_or("Unknown"),
                info.product.as_deref().unwrap_or("USB Serial"),
            )
        }
        SerialPortType::BluetoothPort => "Bluetooth Serial".into(),
        SerialPortType::PciPort => "PCI Serial".into(),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
#[path = "serial_tests.rs"]
mod tests;
