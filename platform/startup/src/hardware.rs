/*
last audited 31-08-26 by DSH-Agent (hardware bootstrap, new)
crate: platform-startup | status: SAFE | lint: CLEAN
findings: the missing write side of the HAL registry. Both clients built an empty DriverRegistry and nothing ever registered into it, so every hardware command resolved None while the setup wizard could still list devices. Reads the profile the UI already saves; adds no new configuration surface. Scanners are registered by enumeration (autodetect_scanners), not from the profile: start_scanner_scoped does look a scanner up by id and useBarcodeScanner.ts auto-detects with scanners[0], so an earlier note here claiming "nothing looks a scanner up by id" was wrong and left barcode input dead in both clients. Scales stay unwired (drivers/scale.rs is a stub whose read_weight always fails, so registering one would turn the weight command's clean Ok(None) into an error on every poll; TerminalProfile also records a device path where HidWeightScale wants a vendor/product pair). Card terminals now come from edc_terminals via register_card_terminals; a wired row gets DEFAULT_BAUD because the table records no baud column.
next: implement HID POS reads in drivers/scale.rs before wiring any scale; baud_rate + is_default columns on edc_terminals | perf: one indexed profile read, one ordered terminal read
*/
//! Startup hardware registration — the missing write side of the HAL registry.
//!
//! The UI already lets an operator save a
//! [`TerminalProfile`](platform_core::terminal_profile::TerminalProfile)
//! describing their printer, kitchen printer, scanner and scale, and an
//! `edc_terminals` table holds their card terminals. Until now nothing read
//! either back into drivers, so `AppState` held an empty
//! [`DriverRegistry`](kasirmu_hal::DriverRegistry) and every hardware command
//! resolved `None`.
//!
//! [`load_profile`](crate::hardware::load_profile) reads the profile the same
//! way the settings command does — database first, JSON file as fallback — and
//! [`register_hardware`](crate::hardware::register_hardware) maps it onto
//! [`HardwareConfig`](kasirmu_hal::bootstrap::HardwareConfig) and applies it.
//! [`register_card_terminals`](crate::hardware::register_card_terminals) does
//! the same for terminal rows. Both mappings are pure where they can be, so
//! they are testable without a device.

use std::path::Path;

use platform_core::terminal_profile::TerminalProfile;
use rusqlite::Connection;
use rusqlite::OptionalExtension;

use kasirmu_hal::DriverRegistry;
use kasirmu_hal::bootstrap::{
    BootstrapReport, Connection as HalConnection, HardwareConfig, PrinterConfig, TerminalConfig,
};
use kasirmu_hal::drivers::edc::WirelessTarget;
use kasirmu_hal::types::DeviceInfo;

use kasirmu_core::db::edc_terminals::EdcTerminalConfig;

/// Registry id the main receipt printer is looked up under.
///
/// `run_print_receipt_inner` asks for exactly this string; binding the
/// configured printer to any other id leaves receipt printing broken.
pub const MAIN_PRINTER_ID: &str = "default";

/// Registry id the kitchen display system looks its printer up under.
pub const KITCHEN_PRINTER_ID: &str = "kitchen";

/// Describe a configured device for logs and the setup wizard.
///
/// The profile records addressing, not identity, so the transport and its
/// address stand in for vendor and model.
fn configured_info(kind: &str, address: &str) -> DeviceInfo {
    if address.is_empty() {
        DeviceInfo::new("configured", kind, "")
    } else {
        DeviceInfo::new("configured", kind, address)
    }
}

/// Map a saved terminal profile onto the HAL's own hardware description.
///
/// Only what the profile can express becomes a driver:
///
/// | Profile field | Becomes |
/// |---|---|
/// | `printer_connection` + `printer_device_path` | printer under [`MAIN_PRINTER_ID`] |
/// | `kitchen_printer_connection` + path | printer under [`KITCHEN_PRINTER_ID`] |
/// | `scanner_*` | nothing directly — the stored id cannot build a driver, which needs a `SerialPortInfo` from enumeration. Scanners are registered by autodetect instead; see [`HardwareConfig::autodetect_scanners`] |
/// | `scale_*` | nothing — see [`HardwareConfig`] docs |
///
/// A `"disabled"`, `"none"` or `"auto"` connection yields no entry rather
/// than a placeholder, so an unconfigured kitchen printer does not shadow a
/// working one.
#[must_use]
pub fn config_from_profile(profile: &TerminalProfile) -> HardwareConfig {
    let mut printers = Vec::new();

    if let Some(connection) =
        HalConnection::parse(&profile.printer_connection, &profile.printer_device_path, 0)
    {
        printers.push(PrinterConfig {
            id: MAIN_PRINTER_ID.to_string(),
            info: configured_info("printer", connection.address().unwrap_or("")),
            connection,
        });
    }

    if let Some(connection) = HalConnection::parse(
        &profile.kitchen_printer_connection,
        &profile.kitchen_printer_device_path,
        0,
    ) {
        printers.push(PrinterConfig {
            id: KITCHEN_PRINTER_ID.to_string(),
            info: configured_info("kitchen printer", connection.address().unwrap_or("")),
            connection,
        });
    }

    HardwareConfig {
        printers,
        // Scanners are the exception to "the operator names the device":
        // the UI auto-detects with scanners[0] and never asks, and a
        // discovery-minted id round-trips through the same call that listed
        // it. See HardwareConfig::autodetect_scanners.
        autodetect_scanners: true,
        ..HardwareConfig::default()
    }
}

/// Load the profile for `terminal_id`, preferring the database.
///
/// Mirrors the read order of the `get_hardware_settings` command:
/// `hardware_profiles.profile_json` first, then the crash-safe JSON file
/// under `base_dir/terminal_profiles/`. Returns `None` when neither has a
/// parsable row, which the caller treats as "nothing to register" rather
/// than an error — a first run has no profile yet.
#[must_use]
pub fn load_profile(
    conn: &Connection,
    terminal_id: &str,
    base_dir: &Path,
) -> Option<TerminalProfile> {
    // HARDWARE-READ-FAILOPEN-01: `.ok()` collapsed a FAILED read — a missing table,
    // a schema mismatch, a locked or corrupt DB — into the ABSENT case, and the absent
    // case falls through to the JSON file. One broken query therefore resurrected a
    // profile the row was meant to supersede, and boot registered the file's devices
    // while the settings screen (which propagates the same failure as
    // `SETTINGS-HW-PROFILE-READ-FAILOPEN-01`) could show something else entirely.
    //
    // The two cases are now distinct: no row is a first run and may seed from the file;
    // a read failure is not, and registers nothing.
    let stored: Option<String> = match conn
        .query_row(
            "SELECT profile_json FROM hardware_profiles WHERE terminal_id = ?1",
            rusqlite::params![terminal_id],
            |row| row.get(0),
        )
        .optional()
    {
        Ok(row) => row,
        Err(e) => {
            tracing::error!(
                terminal_id,
                error = %e,
                "reading hardware_profiles failed; registering no hardware rather than \
                 re-seeding from the profile file the row supersedes"
            );
            return None;
        }
    };

    if let Some(json) = stored {
        match serde_json::from_str::<TerminalProfile>(&json) {
            Ok(profile) => return Some(profile),
            Err(e) => tracing::warn!(
                terminal_id,
                error = %e,
                "hardware profile in DB is unparsable; falling back to the JSON file"
            ),
        }
    }

    let path = TerminalProfile::profile_path(base_dir, terminal_id);
    match TerminalProfile::load(&path) {
        Ok(profile) => profile,
        Err(e) => {
            tracing::warn!(
                terminal_id,
                error = %e,
                "could not read the hardware profile file"
            );
            None
        }
    }
}

/// Register every device the profile describes, unbinding profile-owned
/// printers the profile no longer describes.
///
/// The profile owns exactly two printer ids ([`MAIN_PRINTER_ID`] and
/// [`KITCHEN_PRINTER_ID`]), so this is a desired-state reconciliation for
/// those ids only: a printer switched to `"disabled"`/`"none"`, or
/// configured over USB with nothing on the bus to bind, is unregistered
/// (companion drawer kick included) instead of staying live until restart.
/// [`kasirmu_hal::apply_config`] itself stays additive — it is also called
/// per EDC row by [`register_card_terminals`], where diffing against the
/// whole registry would unregister sibling terminals — and ids this
/// profile does not own (discovered scanners, EDC terminals, KDS routing
/// printers) are never touched here.
///
/// Does not call [`DriverRegistry::discover`]: discovery binds hardware-
/// derived ids and probes devices the operator never named. The two are
/// complementary and the caller decides whether to also discover.
pub async fn register_hardware(
    registry: &DriverRegistry,
    profile: &TerminalProfile,
) -> BootstrapReport {
    let report = kasirmu_hal::apply_config(registry, &config_from_profile(profile)).await;
    for id in [MAIN_PRINTER_ID, KITCHEN_PRINTER_ID] {
        if !report
            .registered
            .iter()
            .any(|key| key == &format!("printer:{id}"))
        {
            registry.unregister_printer(id).await;
        }
    }
    report
}

/// The registry id the EDC commands resolve when no terminal is named.
///
/// Mirrors `kasirmu_bridge::edc::DEFAULT_TERMINAL_ID`; duplicated
/// because platform-startup must not depend on an app crate. A desktop test
/// asserts the two stay equal.
pub const DEFAULT_TERMINAL_ID: &str = "default";

/// Map a stored row onto the HAL's terminal connection.
///
/// A wired row needs a baud rate that `edc_terminals` does not record, so it
/// gets [`kasirmu_hal::drivers::edc::wired::DEFAULT_BAUD`]. Adding a `baud_rate`
/// column is the known follow-up; inferring one from the address would be
/// worse than using the documented default.
fn terminal_connection(
    row: &EdcTerminalConfig,
) -> Option<kasirmu_hal::bootstrap::TerminalConnection> {
    terminal_connection_with_simulation(row, cfg!(debug_assertions))
}

/// Whether a stored row names the loopback simulator rather than hardware.
///
/// Case- and padding-insensitive in every field, mirroring the bridge EDC
/// classification: the HAL loopback parser lowercases the address before
/// matching, so `Loopback://approve` is a simulator URI to the driver, and
/// the classifier must agree or a capitalised spelling registers as
/// wired/wireless hardware in a release build instead of being refused as
/// a simulator. The address marker must still LEAD the (already trimmed)
/// address and the vendor/transport/connection markers must match exactly,
/// so near-misses (`myloopback-port`, vendor `simulator-x`) stay hardware.
fn is_simulator_terminal(row: &EdcTerminalConfig, address: &str) -> bool {
    address
        .get(.."loopback".len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("loopback"))
        || row.transport.trim().eq_ignore_ascii_case("loopback")
        || row.connection_type.trim().eq_ignore_ascii_case("loopback")
        || row.vendor.as_deref().is_some_and(|vendor| {
            let vendor = vendor.trim();
            vendor.eq_ignore_ascii_case("loopback") || vendor.eq_ignore_ascii_case("simulator")
        })
}

fn terminal_connection_with_simulation(
    row: &EdcTerminalConfig,
    allow_simulator: bool,
) -> Option<kasirmu_hal::bootstrap::TerminalConnection> {
    use kasirmu_hal::bootstrap::TerminalConnection;
    let address = row.address.trim();
    if address.is_empty() {
        return None;
    }
    if is_simulator_terminal(row, address) {
        // The loopback driver approves card sales with no acquirer behind
        // it. It is a development simulator, so a release build registers
        // nothing for such a row (fail closed) instead of an approving
        // terminal a manager could configure from ordinary settings.
        if !allow_simulator {
            tracing::warn!(
                terminal_id = %row.id,
                "ignoring loopback/simulator EDC terminal row in release build"
            );
            return None;
        }
        return Some(TerminalConnection::Loopback {
            address: address.to_owned(),
        });
    }
    let connection_type = row.connection_type.trim().to_ascii_lowercase();
    let transport = row.transport.trim().to_ascii_lowercase();
    match (connection_type.as_str(), transport.as_str()) {
        ("wired", "serial" | "usb") => Some(TerminalConnection::Wired {
            port: address.to_owned(),
            baud: kasirmu_hal::drivers::edc::wired::DEFAULT_BAUD,
        }),
        ("wireless", "bluetooth") => Some(TerminalConnection::Wireless {
            target: WirelessTarget::Bluetooth(address.to_owned()),
        }),
        ("wireless", "tcp") => Some(TerminalConnection::Wireless {
            target: WirelessTarget::Network(address.to_owned()),
        }),
        _ => None,
    }
}

fn normalized_terminal_address(connection: &kasirmu_hal::bootstrap::TerminalConnection) -> &str {
    match connection {
        kasirmu_hal::bootstrap::TerminalConnection::Wired { port, .. } => port,
        kasirmu_hal::bootstrap::TerminalConnection::Wireless { target } => match target {
            WirelessTarget::Bluetooth(port) | WirelessTarget::Network(port) => port,
        },
        kasirmu_hal::bootstrap::TerminalConnection::Loopback { address } => address,
    }
}

/// Register every card terminal the operator configured.
///
/// Each active row is registered under its own database id, and one row is
/// additionally bound to [`DEFAULT_TERMINAL_ID`] — the string the EDC
/// commands look up. Bindings from a previous registration pass that are absent
/// from the current rows are removed, including the default alias when no row
/// can claim it.
///
/// # Which row wins, and why that is no longer the caller's problem
///
/// The alias is interim, not design: `edc_terminals` has no `is_default`
/// column, so "which terminal is this register's" is answered by creation
/// order until the column exists or the commands take an explicit
/// `terminal_id` (owner question R4).
///
/// Until 2026-09-28 that order was taken from the *slice*, so a caller who
/// passed rows in anything other than creation order bound a **different
/// terminal on every restart** — the `DriverRegistry::terminal_ids()` case,
/// which iterates a `HashMap`. The function now derives the winner itself from
/// `(created_at, id)`, the same key `list_active_edc_terminals()` sorts on, so
/// the same set of rows always binds the same terminal regardless of the order
/// they arrive in. Callers no longer have to care, and the footgun is gone
/// rather than documented.
///
/// Both fields are strings from the same writer — an ISO-8601 UTC stamp and a
/// UUID v7 — so a lexicographic compare is a chronological one here. It would
/// not be if a row ever carried a non-UTC or non-zero-padded offset.
pub async fn register_card_terminals(
    registry: &DriverRegistry,
    rows: &[EdcTerminalConfig],
) -> BootstrapReport {
    // Serialize the complete desired-state reconciliation. Without this guard,
    // concurrent reloads snapshot and clean up against each other's state.
    let _reconciliation = registry.lock_terminal_reconciliation().await;
    let mut report = BootstrapReport::default();
    let mut current_ids = std::collections::HashSet::new();
    let previous_ids = registry.terminal_ids().await;
    // Carries the identity alongside the connection so the alias registers
    // the same device, not rows[0] which may have been rejected.
    let mut default_terminal: Option<(kasirmu_hal::bootstrap::TerminalConnection, DeviceInfo)> =
        None;
    // Sort key of the row currently winning, so the alias follows the row DATA
    // rather than the slice position. `None` means nothing has claimed it yet.
    let mut default_key: Option<(&str, &str)> = None;

    for row in rows {
        // Inactive persisted rows are desired-state removals, not devices to
        // register. Leaving them in the loop keeps a disabled terminal live
        // across config reloads because `apply_config` only sees the transport.
        if !row.is_active {
            continue;
        }
        let Some(connection) = terminal_connection(row) else {
            report.rejected.push((
                format!("terminal:{}", row.id),
                format!(
                    "no HAL terminal driver for {} + {}",
                    row.connection_type, row.transport
                ),
            ));
            continue;
        };
        current_ids.insert(row.id.clone());
        let vendor = row
            .vendor
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("unknown");
        let model = row
            .model
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or("card");
        let info = DeviceInfo::new(vendor, model, normalized_terminal_address(&connection));
        // The earliest-created *registrable* row claims the default id, not
        // merely the first one offered. An unpairable row cannot claim it at
        // all — the `continue` above has already skipped it — so a dead row
        // earlier in the table no longer leaves the register with no terminal.
        let key = (row.created_at.as_str(), row.id.as_str());
        if default_key.is_none_or(|best| key < best) {
            default_key = Some(key);
            default_terminal = Some((connection.clone(), info.clone()));
        }

        let config = HardwareConfig {
            terminals: vec![TerminalConfig {
                id: row.id.clone(),
                connection,
                info,
            }],
            ..HardwareConfig::default()
        };
        merge(
            &mut report,
            kasirmu_hal::apply_config(registry, &config).await,
        );
    }

    if let Some((connection, info)) = default_terminal {
        current_ids.insert(DEFAULT_TERMINAL_ID.to_string());
        let config = HardwareConfig {
            terminals: vec![TerminalConfig {
                id: DEFAULT_TERMINAL_ID.to_string(),
                connection,
                info,
            }],
            ..HardwareConfig::default()
        };
        merge(
            &mut report,
            kasirmu_hal::apply_config(registry, &config).await,
        );
    }

    // Reconcile this registrar's EDC namespace so removed or invalid rows
    // cannot remain usable, and clear the default alias when no row claims it.
    for id in registry.terminal_ids().await {
        if previous_ids.contains(&id) && !current_ids.contains(&id) {
            registry.unregister_terminal(&id).await;
        }
    }

    report
}

/// Register the saved hardware profile and configured card terminals together.
///
/// Startup shells share one registry and one bootstrap report. Keeping the composition here
/// makes profile and terminal registration order consistent across desktop and mobile.
pub async fn register_bootstrap(
    registry: &DriverRegistry,
    profile: Option<&TerminalProfile>,
    terminals: &[EdcTerminalConfig],
) -> BootstrapReport {
    let mut report = match profile {
        Some(profile) => register_hardware(registry, profile).await,
        None => BootstrapReport::default(),
    };
    merge(
        &mut report,
        register_card_terminals(registry, terminals).await,
    );
    report
}

/// Fold one device's report into the running total.
fn merge(into: &mut BootstrapReport, from: BootstrapReport) {
    into.registered.extend(from.registered);
    into.skipped.extend(from.skipped);
    into.rejected.extend(from.rejected);
}

#[cfg(test)]
#[path = "hardware_tests.rs"]
mod tests;
