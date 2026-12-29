/*
last audited 31-08-26 by DSH-Agent (four PLANNED stubs replaced with real CRUD)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: the stubs were the reason card terminals could never be configured — the HAL registry category (459f852c) and the fail-closed commands (ad908e96) had no source of truth to read. Signatures were free functions taking a &Store and nothing else, which cannot express a create; they are now Store methods. Adds a cross-field rule the CHECK constraints do not: connection_type must agree with transport, so 'wired' + 'tcp' is rejected rather than stored and then silently unregistrable. Writes go through unchecked_transaction per the crate idiom; every statement is parameterized. tenant_id is left to the column DEFAULT — no caller threads a tenant yet, and writing 'default' explicitly would read as multi-tenancy that does not exist.
next: commands should take a terminal_id once more than one terminal is configured | perf: idx_edc_terminals_tenant covers the active list
*/
//! EDC terminal registry — CRUD for configured card-payment terminals.
//! Backs `edc_terminals` (migration `20260824_media_edc.sql`); the HAL
//! reads it at startup via `platform_startup::hardware`, which is what
//! lets a card tender reach real hardware instead of failing closed.
//! A terminal is only *described* here — no port is opened or probed.

use foundation::identity::classify_identity;
use rusqlite::{OptionalExtension, params};

use crate::error::CoreError;

use super::Store;

/// A configured card-payment terminal, mirroring one `edc_terminals` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EdcTerminalConfig {
    /// UUID v7.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Connection type: "wired" or "wireless".
    pub connection_type: String,
    /// Transport: "serial", "usb", "bluetooth", "tcp".
    pub transport: String,
    /// Device path / MAC address / host:port.
    pub address: String,
    /// Vendor (e.g. "ingenico", "verifone", "pax").
    pub vendor: Option<String>,
    /// Model identifier.
    pub model: Option<String>,
    /// Whether the terminal is active.
    pub is_active: bool,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 update timestamp.
    pub updated_at: String,
}

/// What a caller supplies to create or replace a terminal row.
///
/// Deliberately not [`EdcTerminalConfig`]: id and timestamps are minted by
/// the database, so accepting them from a caller would let a client pin an
/// id or forge a creation time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewEdcTerminal {
    /// Human-readable name, e.g. "Front counter EDC".
    pub name: String,
    /// `"wired"` or `"wireless"`.
    pub connection_type: String,
    /// `"serial"`, `"usb"`, `"bluetooth"` or `"tcp"`.
    pub transport: String,
    /// Device path, MAC, or `host:port`.
    pub address: String,
    /// Vendor, stored lowercased. Optional.
    pub vendor: Option<String>,
    /// Model identifier. Optional.
    pub model: Option<String>,
    /// Defaults to active when `None`.
    pub is_active: Option<bool>,
}

/// The transports each connection type may use.
///
/// The schema CHECKs each column separately, so `wired` + `tcp` would pass
/// the database and then produce a terminal the HAL cannot build a driver
/// for. Pairing them here is what makes a stored row registrable.
fn transport_is_valid(connection_type: &str, transport: &str) -> bool {
    matches!(
        (connection_type, transport),
        ("wired", "serial" | "usb") | ("wireless", "bluetooth" | "tcp")
    )
}

/// `true` when `address` ends in `:port` with a usable port number.
///
/// Split on the LAST colon so an IPv6 literal's own colons are not mistaken for the
/// port separator; the port must parse and be non-zero.
fn tcp_address_has_port(address: &str) -> bool {
    address.rsplit_once(':').is_some_and(|(host, port)| {
        !host.trim().is_empty() && port.parse::<u16>().is_ok_and(|p| p != 0)
    })
}

/// Trim an optional free-text field: blank becomes `None`, a control
/// character refuses, `lower` lowercases (vendor only).
fn optional_text(
    value: Option<&str>,
    field: &'static str,
    lower: bool,
) -> Result<Option<String>, CoreError> {
    let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) else {
        return Ok(None);
    };
    if v.chars().any(char::is_control) {
        return Err(CoreError::Validation {
            field,
            message: "must not contain control characters".into(),
        });
    }
    Ok(Some(if lower {
        v.to_ascii_lowercase()
    } else {
        v.to_owned()
    }))
}

/// The validated, normalised row [`NewEdcTerminal::normalize`] hands the
/// writers, model included so create and update share one refusal seam.
struct NormalizedEdcTerminal {
    name: String,
    connection_type: String,
    transport: String,
    address: String,
    vendor: Option<String>,
    model: Option<String>,
}

impl NewEdcTerminal {
    /// Validate the row and normalise the free-text fields.
    ///
    /// Returns the trimmed, lowercased values so the caller stores exactly
    /// what was checked.
    fn normalize(&self) -> Result<NormalizedEdcTerminal, CoreError> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err(CoreError::Validation {
                field: "name",
                message: "must not be empty — a terminal needs a label an operator can pick".into(),
            });
        }
        if name.chars().any(char::is_control) {
            return Err(CoreError::Validation {
                field: "name",
                message: "must not contain control characters".into(),
            });
        }
        if name.chars().count() > 120 {
            return Err(CoreError::Validation {
                field: "name",
                message: "must be 120 characters or fewer".into(),
            });
        }

        let connection_type = self.connection_type.trim().to_ascii_lowercase();
        if !matches!(connection_type.as_str(), "wired" | "wireless") {
            return Err(CoreError::Validation {
                field: "connection_type",
                message: format!(
                    "must be 'wired' or 'wireless', got '{}'",
                    self.connection_type.trim()
                ),
            });
        }

        let transport = self.transport.trim().to_ascii_lowercase();
        if !transport_is_valid(&connection_type, &transport) {
            return Err(CoreError::Validation {
                field: "transport",
                message: format!(
                    "'{transport}' is not valid for a {connection_type} terminal \
                     (wired: serial|usb, wireless: bluetooth|tcp)"
                ),
            });
        }

        let address = self.address.trim();
        if address.is_empty() {
            return Err(CoreError::Validation {
                field: "address",
                message: "must not be empty — a transport with nothing to bind".into(),
            });
        }
        if address.chars().any(char::is_control) {
            return Err(CoreError::Validation {
                field: "address",
                message: "must not contain control characters".into(),
            });
        }
        if address.chars().count() > 255 {
            return Err(CoreError::Validation {
                field: "address",
                message: "must be 255 characters or fewer".into(),
            });
        }

        // EDC-TCP-ADDRESS-WITHOUT-PORT-01: `address` is documented as `host:port` for the
        // `tcp` transport, and the empty-address guard above already refuses "a transport
        // with nothing to bind". Without this, `192.168.1.50` was stored as a valid
        // wireless terminal although nothing can connect to it — the cross-field rule in
        // this module exists precisely so a stored row is one the HAL can build a driver
        // for, and a port-less address is not.
        //
        // Bluetooth MACs never reach this branch (they are `bluetooth`, not `tcp`), so a
        // colon-heavy identifier is not mistaken for a missing port.
        if transport == "tcp" && !tcp_address_has_port(address) {
            return Err(CoreError::Validation {
                field: "address",
                message: format!(
                    "'{address}' has no port; a tcp terminal is addressed as host:port \
                     (e.g. 192.168.1.50:9500)"
                ),
            });
        }

        // Free text keeps its trim (vendor also lowercases, blank
        // optionals become None); a surviving control character is
        // garbled material, not a label an operator typed.
        let vendor = optional_text(self.vendor.as_deref(), "vendor", true)?;
        let model = optional_text(self.model.as_deref(), "model", false)?;

        Ok(NormalizedEdcTerminal {
            name: name.to_owned(),
            connection_type,
            transport,
            address: address.to_owned(),
            vendor,
            model,
        })
    }
}

/// The [`CoreError`] for "no such terminal", with the entity name the
/// front-end keys its message on.
fn not_found(id: &str) -> CoreError {
    CoreError::NotFound {
        entity: "edc_terminal",
        id: id.to_owned(),
    }
}

impl Store<'_> {
    /// Register a new card-payment terminal.
    ///
    /// Mints a UUID v7 id and lets the database stamp both timestamps, then
    /// returns the stored row so the caller can display what it saved.
    ///
    /// Rejects a name that is blank, a connection type or transport outside
    /// the schema's CHECK sets, a transport that does not match its
    /// connection type, and an empty address.
    pub fn create_edc_terminal(
        &self,
        input: &NewEdcTerminal,
    ) -> Result<EdcTerminalConfig, CoreError> {
        let NormalizedEdcTerminal {
            name,
            connection_type,
            transport,
            address,
            vendor,
            model,
        } = input.normalize()?;
        let is_active = input.is_active.unwrap_or(true);
        let id = uuid::Uuid::now_v7().to_string();

        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO edc_terminals
                 (id, name, connection_type, transport, address, vendor, model, is_active)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                id,
                name,
                connection_type,
                transport,
                address,
                vendor,
                model,
                i64::from(is_active)
            ],
        )?;
        let stored = read_terminal(&tx, &id)?.ok_or_else(|| {
            CoreError::Internal(format!("edc terminal {id} vanished after insert"))
        })?;
        tx.commit()?;
        Ok(stored)
    }

    /// Every configured terminal, oldest first.
    pub fn list_edc_terminals(&self) -> Result<Vec<EdcTerminalConfig>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, connection_type, transport, address, vendor, model,
                    is_active, created_at, updated_at
             FROM edc_terminals
             ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], row_to_terminal)?;
        rows.map(|r| exact_stored_terminal(r?)).collect()
    }

    /// Only the terminals an operator has left switched on, oldest first.
    ///
    /// This is what the startup bootstrap reads: an inactive row stays in
    /// the database but never becomes a driver.
    pub fn list_active_edc_terminals(&self) -> Result<Vec<EdcTerminalConfig>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, connection_type, transport, address, vendor, model,
                    is_active, created_at, updated_at
             FROM edc_terminals
             WHERE is_active = 1
             ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([], row_to_terminal)?;
        rows.map(|r| exact_stored_terminal(r?)).collect()
    }

    /// Fetch one terminal by id.
    ///
    /// Returns [`CoreError::NotFound`] rather than `Ok(None)` so a caller
    /// editing a row that vanished gets an error it must surface.
    pub fn get_edc_terminal(&self, id: &str) -> Result<EdcTerminalConfig, CoreError> {
        read_terminal(self.conn, id)?.ok_or_else(|| not_found(id))
    }

    /// Replace a terminal row in place, keeping its id and `created_at`.
    ///
    /// Full replacement, matching how a settings screen saves a form: pass
    /// the complete desired row rather than a sparse patch. `updated_at` is
    /// stamped by the database.
    pub fn update_edc_terminal(
        &self,
        id: &str,
        input: &NewEdcTerminal,
    ) -> Result<EdcTerminalConfig, CoreError> {
        // The id is matched verbatim: a padded/blank/control spelling
        // names no row the caller meant, so classify before anything
        // reads or writes. An exact unknown id still reports NotFound.
        classify_identity(id).map_err(|_| CoreError::Validation {
            field: "id",
            message: "id must not be empty or contain whitespace/control characters".into(),
        })?;
        let NormalizedEdcTerminal {
            name,
            connection_type,
            transport,
            address,
            vendor,
            model,
        } = input.normalize()?;

        // EDC-UPDATE-SILENTLY-REACTIVATES-01. This is the FULL-replacement door (the doc
        // above says so), so both "absent" cases are caller errors, not defaults:
        // `is_active: None` used to mean `unwrap_or(true)`, which switched a terminal the
        // operator had turned OFF back ON — the row would have read "inactive" a moment
        // before a registry driver appeared for it.
        //
        // The existence probe runs FIRST so a missing id still reports `NotFound` (the
        // contract `update_of_a_missing_terminal_errors_and_creates_nothing` pins) instead
        // of turning into a validation complaint about a row that does not exist.
        if read_terminal(self.conn, id)?.is_none() {
            return Err(not_found(id));
        }
        let is_active = input.is_active.ok_or_else(|| CoreError::Validation {
            field: "is_active",
            message: "must be given explicitly on a full replacement — an update must not \
                      reactivate a terminal by omission"
                .into(),
        })?;

        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE edc_terminals
             SET name = ?2, connection_type = ?3, transport = ?4, address = ?5,
                 vendor = ?6, model = ?7, is_active = ?8,
                 updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now')
             WHERE id = ?1",
            params![
                id,
                name,
                connection_type,
                transport,
                address,
                vendor,
                model,
                i64::from(is_active)
            ],
        )?;
        if changed == 0 {
            // Roll the transaction back rather than commit a no-op: the row
            // may exist with a different id, and a silent success here would
            // tell an operator their edit saved when it did not.
            drop(tx);
            return Err(not_found(id));
        }
        let stored = read_terminal(&tx, id)?.ok_or_else(|| {
            CoreError::Internal(format!("edc terminal {id} vanished after update"))
        })?;
        tx.commit()?;
        Ok(stored)
    }

    /// Delete a terminal row.
    ///
    /// Idempotent at the SQL level but reported as [`CoreError::NotFound`]
    /// when nothing matched, so a UI deleting a row already removed by
    /// another register learns about it instead of showing a success.
    pub fn delete_edc_terminal(&self, id: &str) -> Result<(), CoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute("DELETE FROM edc_terminals WHERE id = ?1", params![id])?;
        if changed == 0 {
            drop(tx);
            return Err(not_found(id));
        }
        tx.commit()?;
        Ok(())
    }
}

/// Read one row through any rusqlite handle.
///
/// Takes a generic connection so the same mapping serves both a plain
/// `&Connection` read and a read inside an in-flight transaction.
fn read_terminal(
    conn: &rusqlite::Connection,
    id: &str,
) -> Result<Option<EdcTerminalConfig>, CoreError> {
    let row = conn
        .query_row(
            "SELECT id, name, connection_type, transport, address, vendor, model,
                    is_active, created_at, updated_at
             FROM edc_terminals WHERE id = ?1",
            params![id],
            row_to_terminal,
        )
        .optional()?;
    row.map(exact_stored_terminal).transpose()
}

/// Exact booleans only: CHECKed since 20261229, so `is_active` outside
/// {0, 1} is tampered/restored material the `= 1` bootstrap never registers;
/// projecting it active would let driver-sync register it anyway.
fn exact_stored_terminal((t, v): (EdcTerminalConfig, i64)) -> Result<EdcTerminalConfig, CoreError> {
    match v {
        0 | 1 => Ok(t),
        _ => Err(CoreError::Validation {
            field: "is_active",
            message: format!("0 or 1, got {v}"),
        }),
    }
}

/// Map a row onto [`EdcTerminalConfig`] plus its raw `is_active`.
fn row_to_terminal(row: &rusqlite::Row<'_>) -> Result<(EdcTerminalConfig, i64), rusqlite::Error> {
    let is_active: i64 = row.get("is_active")?;
    let terminal = EdcTerminalConfig {
        id: row.get("id")?,
        name: row.get("name")?,
        connection_type: row.get("connection_type")?,
        transport: row.get("transport")?,
        address: row.get("address")?,
        vendor: row.get("vendor")?,
        model: row.get("model")?,
        is_active: is_active == 1,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    };
    Ok((terminal, is_active))
}

#[cfg(test)]
#[path = "edc_terminals_tests.rs"]
mod tests;
