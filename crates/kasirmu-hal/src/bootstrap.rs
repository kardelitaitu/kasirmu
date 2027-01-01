/*
last audited 31-08-26 by DSH-Agent (bootstrap module, new)
crate: kasirmu-hal | status: SAFE | lint: CLEAN
findings: exists because the registry had a complete read side and no write side — DriverRegistry::discover() had exactly one caller (registry_tests.rs:213) and no app ever called register_*, so every hardware command resolved None at runtime while the setup wizard could still list devices via probe_all(). Second, independent defect found here: discover() mints hardware-derived ids ("printer:vendor:model") while the app looks up "default"/"kitchen", so calling discover() alone would not have fixed anything — apply_config binds the operator's id to the device. Addressed transports are constructed without I/O; Connection::Usb is the one branch that enumerates the bus, since it names no address. Scales are absent because HidWeightScale is a stub: registering one would turn read_scale_weight_scoped's clean Ok(None) into an Err on every poll, so wiring waits on the driver, not on the config schema.
next: implement HID POS reads in drivers/scale.rs, then add vid/pid to TerminalProfile and scale entries here | perf: USB enumeration is synchronous and blocks the runtime thread briefly at startup
*/
//! Registry bootstrap — turning saved hardware configuration into drivers.
//!
//! [`HardwareConfig`] is the HAL's own description of what an operator
//! configured. An app reads its persistence layer (for kasir.mu that is
//! `platform_core::terminal_profile::TerminalProfile`) and maps it here;
//! the HAL never reaches into a settings table.
//!
//! [`apply_config`] then registers each entry into the
//! [`DriverRegistry`] and returns a [`BootstrapReport`] naming what was
//! registered, skipped, or rejected.
//! Addressed transports are constructed without touching the device; only a
//! `"usb"` printer enumerates the bus, because it names no address to bind.

use std::fmt;
use std::sync::Arc;

use foundation::identity::trimmed_identity_strict_control;
use serde::{Deserialize, Serialize};

use crate::drivers::drawer::PrinterKickCashDrawer;
use crate::drivers::edc::WirelessTarget;
use crate::registry::DriverRegistry;
use crate::types::DeviceInfo;

/// Baud rate assumed when a saved profile predates the baud field or
/// recorded zero. 9600 is the default on every thermal printer and pole
/// display this crate ships a driver for.
pub const DEFAULT_BAUD: u32 = 9600;

/// How a configured device is reached.
///
/// The string forms the profile uses are `"usb"`, `"serial"`, `"bluetooth"`,
/// `"network"` and `"auto"`; [`Connection::parse`] accepts them
/// case-insensitively so a profile saved by an older build still loads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Connection {
    /// Match by USB vendor/product, no address needed.
    Usb,
    /// Serial port at a given baud rate.
    Serial {
        /// Platform port name (`COM3`, `/dev/ttyUSB0`).
        port: String,
        /// Baud rate; 9600 when the profile did not record one.
        baud: u32,
    },
    /// Bluetooth SPP exposed as a serial port by the OS.
    Bluetooth {
        /// The COM/port name the stack bound the device to.
        port: String,
    },
    /// `Host[:port]` socket. Escaped so rustdoc does not read `[:port]` as a
    /// link named `:port`.
    Network {
        /// Address, e.g. `192.168.1.50:9100`.
        addr: String,
    },
}

impl Connection {
    /// Parse the profile's connection vocabulary. Returns `None` for
    /// `"none"`, `"disabled"`, `"auto"` and anything unrecognised, which the
    /// caller reports as skipped rather than failed.
    #[must_use]
    pub fn parse(kind: &str, address: &str, baud: u32) -> Option<Self> {
        match kind.trim().to_ascii_lowercase().as_str() {
            "usb" => Some(Self::Usb),
            "serial" if !address.trim().is_empty() => Some(Self::Serial {
                port: address.trim().to_owned(),
                baud: if baud == 0 { DEFAULT_BAUD } else { baud },
            }),
            "bluetooth" | "bt" if !address.trim().is_empty() => Some(Self::Bluetooth {
                port: address.trim().to_owned(),
            }),
            "network" | "tcp" | "ethernet" if !address.trim().is_empty() => Some(Self::Network {
                addr: address.trim().to_owned(),
            }),
            _ => None,
        }
    }

    /// The address this connection names, if any.
    #[must_use]
    pub fn address(&self) -> Option<&str> {
        match self {
            Self::Usb => None,
            Self::Serial { port, .. } | Self::Bluetooth { port } => Some(port),
            Self::Network { addr } => Some(addr),
        }
    }

    /// This connection with its address trimmed and a zero baud
    /// defaulted, or `None` when it names no address.
    ///
    /// [`Connection::parse`] already refuses a blank address, but the
    /// variants are `pub`, so a hand-built config could register a
    /// driver bound to a whitespace port. `apply_config` normalises
    /// through here so both construction paths share one identity rule.
    fn normalized(&self) -> Option<Self> {
        match self {
            Self::Usb => Some(Self::Usb),
            Self::Serial { port, baud } => Some(Self::Serial {
                port: normalized_id(port)?,
                baud: effective_baud(*baud),
            }),
            Self::Bluetooth { port } => Some(Self::Bluetooth {
                port: normalized_id(port)?,
            }),
            Self::Network { addr } => Some(Self::Network {
                addr: normalized_id(addr)?,
            }),
        }
    }
}

/// A registry id (or port/address) normalised through the identity
/// seam, or `None` when it names nothing usable.
///
/// These values come from an operator's saved profile, so the tolerant
/// discipline applies: padding is paste noise and is trimmed, and a
/// blank value is unconfigured (skip) — an id bound under `""` or
/// `"  "` can never satisfy the receipt path's `printer("default")`
/// lookup, and `" default "` misses it too. A control character is
/// different: garbled material, not paste noise, so the strict-control
/// variant refuses it as absent rather than binding a device under a
/// key no lookup can name.
fn normalized_id(id: &str) -> Option<String> {
    trimmed_identity_strict_control(Some(id.to_owned()))
}

/// The baud a registration actually uses: zero means the profile did
/// not record one, so the documented default applies.
fn effective_baud(baud: u32) -> u32 {
    if baud == 0 { DEFAULT_BAUD } else { baud }
}

/// The `(id, port, baud)` a serial display/drawer entry registers
/// under, or `None` when the entry is unconfigured.
///
/// Extracted as a pure decision because the drivers expose no baud
/// accessor through their traits: this is the seam that pins the
/// configured baud being honoured instead of the hardcoded 9600 the
/// registry helpers used to substitute.
fn serial_registration(id: &str, port: &str, baud: u32) -> Option<(String, String, u32)> {
    Some((
        normalized_id(id)?,
        normalized_id(port)?,
        effective_baud(baud),
    ))
}

/// A terminal connection with its address trimmed and a zero baud
/// defaulted, or `None` when it names no address.
///
/// A blank loopback address is `None` too: the loopback driver
/// approves sales, so an empty simulator address must never silently
/// build the default approving terminal.
fn normalized_terminal_connection(connection: &TerminalConnection) -> Option<TerminalConnection> {
    match connection {
        TerminalConnection::Wired { port, baud } => Some(TerminalConnection::Wired {
            port: normalized_id(port)?,
            baud: if *baud == 0 {
                crate::drivers::edc::wired::DEFAULT_BAUD
            } else {
                *baud
            },
        }),
        TerminalConnection::Wireless { target } => {
            let address = normalized_id(target.address())?;
            let target = match target {
                WirelessTarget::Bluetooth(_) => WirelessTarget::Bluetooth(address),
                WirelessTarget::Network(_) => WirelessTarget::Network(address),
            };
            Some(TerminalConnection::Wireless { target })
        }
        TerminalConnection::Loopback { address } => Some(TerminalConnection::Loopback {
            address: normalized_id(address)?,
        }),
    }
}

/// A receipt printer the operator configured.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrinterConfig {
    /// Registry id the app will look the printer up under (`"default"`,
    /// `"kitchen"`).
    pub id: String,
    /// How to reach it.
    pub connection: Connection,
    /// Identity for logs and the setup wizard.
    pub info: DeviceInfo,
}

/// A customer pole display.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayConfig {
    /// Registry id.
    pub id: String,
    /// Serial port name.
    pub port: String,
    /// Baud rate, 9600 when unset.
    pub baud: u32,
    /// Identity for logs.
    pub info: DeviceInfo,
}

/// A standalone cash drawer on its own serial line.
///
/// Drawers kicked through a printer's RJ11 port do not appear here: the
/// registry registers a companion `PrinterKickCashDrawer` automatically
/// whenever a printer is registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawerConfig {
    /// Registry id.
    pub id: String,
    /// Serial port name.
    pub port: String,
    /// Baud rate, 9600 when unset.
    pub baud: u32,
    /// Identity for logs.
    pub info: DeviceInfo,
}

/// A card-payment terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalConfig {
    /// Registry id.
    pub id: String,
    /// Wired serial/USB, or wireless Bluetooth/network.
    pub connection: TerminalConnection,
    /// Identity for logs.
    pub info: DeviceInfo,
}

/// How a card terminal is attached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalConnection {
    /// Serial or USB line at a baud rate.
    Wired {
        /// Platform port name.
        port: String,
        /// Baud rate.
        baud: u32,
    },
    /// Bluetooth or network address.
    Wireless {
        /// The HAL wireless target.
        target: WirelessTarget,
    },
    /// Loopback / simulator terminal.
    Loopback {
        /// Simulator configuration URI or address (e.g. "loopback", "loopback://decline").
        address: String,
    },
}

/// Everything the operator configured on this terminal, in the HAL's own
/// vocabulary.
///
/// Weight scales are intentionally absent, and not only for the config
/// reason. `TerminalProfile` records a scale device path while
/// [`crate::drivers::scale::HidWeightScale`] is constructed from a USB
/// vendor/product pair the profile never captured — but the blocking fact is
/// that the driver is a stub whose `read_weight` always fails.
/// `read_scale_weight_scoped` maps a missing scale to `Ok(None)` so the UI
/// simply shows no weight; registering a stub would make the same command
/// return `Err` on every poll. Wiring a scale is therefore a regression
/// until the driver reads a device, whatever the config schema says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HardwareConfig {
    /// Receipt printers.
    pub printers: Vec<PrinterConfig>,
    /// Customer pole displays.
    pub displays: Vec<DisplayConfig>,
    /// Standalone cash drawers.
    pub drawers: Vec<DrawerConfig>,
    /// Card-payment terminals.
    pub terminals: Vec<TerminalConfig>,
    /// Bind every barcode scanner enumeration finds, under its
    /// hardware-derived id.
    ///
    /// The one entry that is not a device the operator named, and the one
    /// that does not need naming: the UI lists registered scanner ids and
    /// `useBarcodeScanner.ts` auto-detects by taking the first, so a
    /// discovery id round-trips correctly where `printer("default")` never
    /// would. Off by default so `apply_config` stays explicit about what it
    /// binds; `config_from_profile` turns it on. Enumeration opens no port.
    pub autodetect_scanners: bool,
}

impl HardwareConfig {
    /// A config that registers nothing.
    #[must_use]
    pub fn empty() -> Self {
        Self::default()
    }

    /// `true` when the operator named no device.
    ///
    /// Deliberately ignores [`Self::autodetect_scanners`]: that is a
    /// behaviour, not a configured device, and enumeration may legitimately
    /// find nothing.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.printers.is_empty()
            && self.displays.is_empty()
            && self.drawers.is_empty()
            && self.terminals.is_empty()
    }

    /// Total number of devices the operator configured.
    #[must_use]
    pub fn len(&self) -> usize {
        self.printers.len() + self.displays.len() + self.drawers.len() + self.terminals.len()
    }
}

/// What happened during [`apply_config`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BootstrapReport {
    /// `"<category>:<id>"` for each driver registered.
    pub registered: Vec<String>,
    /// `"<category>:<id>"` for entries skipped as unconfigured or disabled.
    pub skipped: Vec<String>,
    /// `"<category>:<id>"` and why it could not be registered.
    pub rejected: Vec<(String, String)>,
}

impl BootstrapReport {
    /// How many drivers were registered.
    #[must_use]
    pub fn registered_count(&self) -> usize {
        self.registered.len()
    }

    /// `true` when nothing was rejected. A report can be `ok` while
    /// registering nothing — an unconfigured machine is a valid state.
    #[must_use]
    pub fn ok(&self) -> bool {
        self.rejected.is_empty()
    }

    /// Record a registration, once per key. Duplicate ids in one
    /// config overwrite in the registry (last wins, as every
    /// `register_*` documents), so the report must not claim two
    /// registrations for the one entry actually held.
    fn push_registered(&mut self, key: String) {
        if !self.registered.contains(&key) {
            self.registered.push(key);
        }
    }
}

impl fmt::Display for BootstrapReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "hardware bootstrap: {} registered, {} skipped, {} rejected",
            self.registered.len(),
            self.skipped.len(),
            self.rejected.len()
        )?;
        for (id, reason) in &self.rejected {
            write!(f, "; rejected {id}: {reason}")?;
        }
        Ok(())
    }
}

/// Register every device in `config` on `registry`.
///
/// Fail-open per device: one bad entry is recorded in
/// [`BootstrapReport::rejected`] and the rest still register, matching how
/// [`DriverRegistry::discover`] treats a driver that fails to probe.
///
/// Addressed transports — network, Bluetooth-on-a-COM-port, serial — are
/// constructed without touching the device, so a stale saved profile cannot
/// block startup and the first real I/O error surfaces on the operation that
/// needs the hardware. `Connection::Usb` is the exception: it names no
/// address, so it enumerates the bus to find something to bind.
pub async fn apply_config(registry: &DriverRegistry, config: &HardwareConfig) -> BootstrapReport {
    let mut report = BootstrapReport::default();

    // O-M44: Hoist USB printer discovery above the loop so N configured USB printers
    // perform at most one bus enumeration rather than N redundant scans.
    let mut usb_printers = if config
        .printers
        .iter()
        .any(|p| matches!(p.connection, Connection::Usb))
    {
        Some(crate::drivers::usb_printer::UsbReceiptPrinter::discover_all().into_iter())
    } else {
        None
    };

    for printer in &config.printers {
        let Some(id) = normalized_id(&printer.id) else {
            report.skipped.push("printer:".to_owned());
            continue;
        };
        let key = format!("printer:{id}");
        let Some(connection) = printer.connection.normalized() else {
            report.skipped.push(key);
            continue;
        };
        match &connection {
            Connection::Usb => {
                // The profile said "a USB printer" without naming one, so
                // this is the one branch that has to look at the bus. It is
                // also the branch that makes a bootstrap necessary at all:
                // discover() registers what it finds under hardware-derived
                // ids like "printer:vendor:model", while the receipt path
                // asks for "default". Without this binding, calling
                // discover() would still leave every lookup empty.
                //
                // O-M44: use the hoisted bus discovery iterator rather than
                // re-enumerating the bus per configured printer.
                match usb_printers.as_mut().and_then(|it| it.next()) {
                    Some(found) => {
                        let driver = Arc::new(found);
                        registry.register_printer(&id, driver.clone()).await;
                        registry
                            .register_cash_drawer(
                                &format!("drawer:kick:{id}"),
                                Arc::new(PrinterKickCashDrawer::new_pin2(driver)),
                            )
                            .await;
                        report.push_registered(key);
                    }
                    // Nothing plugged in is a normal state, not a fault.
                    None => report.skipped.push(key),
                }
            }
            Connection::Serial { port, baud } => {
                registry
                    .register_serial_printer(&id, port, *baud, printer.info.clone())
                    .await;
                report.push_registered(key);
            }
            Connection::Bluetooth { port } => {
                #[cfg(not(target_os = "android"))]
                {
                    registry
                        .register_bluetooth_printer(&id, port, DEFAULT_BAUD, printer.info.clone())
                        .await;
                    report.push_registered(key);
                }
                #[cfg(target_os = "android")]
                {
                    registry
                        .register_bt_android_printer(&id, port, printer.info.clone())
                        .await;
                    report.push_registered(key);
                }
            }
            Connection::Network { addr } => {
                registry
                    .register_tcp_printer(&id, addr, printer.info.clone())
                    .await;
                report.push_registered(key);
            }
        }
    }

    for display in &config.displays {
        let Some((id, port, baud)) = serial_registration(&display.id, &display.port, display.baud)
        else {
            report.skipped.push(format!(
                "display:{}",
                normalized_id(&display.id).unwrap_or_default()
            ));
            continue;
        };
        let key = format!("display:{id}");
        registry
            .register_serial_display(&id, &port, baud, display.info.clone())
            .await;
        report.push_registered(key);
    }

    for drawer in &config.drawers {
        let Some((id, port, baud)) = serial_registration(&drawer.id, &drawer.port, drawer.baud)
        else {
            report.skipped.push(format!(
                "drawer:{}",
                normalized_id(&drawer.id).unwrap_or_default()
            ));
            continue;
        };
        let key = format!("drawer:{id}");
        registry
            .register_serial_drawer(&id, &port, baud, drawer.info.clone())
            .await;
        report.push_registered(key);
    }

    for terminal in &config.terminals {
        let Some(id) = normalized_id(&terminal.id) else {
            report.skipped.push("terminal:".to_owned());
            continue;
        };
        let key = format!("terminal:{id}");
        let Some(connection) = normalized_terminal_connection(&terminal.connection) else {
            report.skipped.push(key);
            continue;
        };
        match &connection {
            TerminalConnection::Wired { port, baud } => {
                registry
                    .register_wired_terminal(&id, port, *baud, terminal.info.clone())
                    .await;
                report.push_registered(key);
            }
            TerminalConnection::Wireless { target } => {
                registry
                    .register_wireless_terminal(&id, target.clone(), terminal.info.clone())
                    .await;
                report.push_registered(key);
            }
            TerminalConnection::Loopback { address } => {
                let sim = Arc::new(crate::drivers::edc::LoopbackEdcTerminal::from_address(
                    address,
                ));
                registry.register_loopback_terminal_with(&id, sim).await;
                report.push_registered(key);
            }
        }
    }

    if config.autodetect_scanners {
        // Enumerate and bind every attached scanner, skipping every port
        // [`claimed_ports`] says is already spoken for. Reported per device
        // so the startup log says what the register actually picked up
        // rather than a bare "autodetect ran" — the whole reason this
        // campaign started was a registry whose contents nobody could see.
        for id in registry
            .discover_scanners_excluding(&claimed_ports(config))
            .await
        {
            report.registered.push(id);
        }
    }

    report
}

/// Every port the operator has already bound to a configured device.
///
/// A serial port is one physical device, and scanner auto-detect takes the
/// first id it is offered without asking, so a port spoken for by a printer,
/// pole display, cash drawer or card terminal must not also be offered as a
/// scanner — that is how the register came to open a printer's port at
/// startup and report it as a scanner failure.
///
/// Network devices name a socket rather than a port; including the address
/// is harmless, because no scanner id can match it.
#[must_use]
pub fn claimed_ports(config: &HardwareConfig) -> Vec<String> {
    let mut claimed: Vec<String> = Vec::new();
    // Trimmed, blank-free and deduped case-insensitively (keeping the
    // first spelling): the list is handed to scanner exclusion and
    // logged, so a whitespace port or a blank entry from an
    // unconfigured device must not appear as a claim.
    let mut claim = |port: &str| {
        if let Some(port) = normalized_id(port)
            && !claimed.iter().any(|c| c.eq_ignore_ascii_case(&port))
        {
            claimed.push(port);
        }
    };

    for printer in &config.printers {
        if let Some(port) = printer.connection.address() {
            claim(port);
        }
    }
    for display in &config.displays {
        claim(&display.port);
    }
    for drawer in &config.drawers {
        claim(&drawer.port);
    }
    for terminal in &config.terminals {
        match &terminal.connection {
            TerminalConnection::Wired { port, .. } => claim(port),
            TerminalConnection::Wireless { target } => claim(target.address()),
            TerminalConnection::Loopback { .. } => {}
        }
    }

    claimed
}

#[cfg(test)]
#[path = "bootstrap_tests.rs"]
mod tests;
