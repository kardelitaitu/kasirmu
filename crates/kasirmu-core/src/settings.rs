//! Settings store — key-value operations and feature flag integration.
/*
last audited 25-07-26 by RSA-Agent (kasirmu-core slice C3: settings deep read)
crate: kasirmu-core | status: SAFE | lint: CLEAN
findings: clean typed delegation facade over platform_core::settings::Settings (get/set/remove/batch + delta ledger per ADR #22); rounding-mode parse: unknown -> HalfUp default (documented TAX-05) but the str setter rejects garbage explicitly — good; set_batch single tx; prune_stale_features loops removes without a tx (RUST-08 advisory, INFO); secrets (sync API key, terminal secret, PG password, Redis URL, rate-sync key) stored plaintext in the unencrypted settings table — same local-threat-model note as COR-17/30, revisit for cloud sync
next: none here | perf: N/A
*/
//!
//! The raw key-value operations and typed store-configuration helpers
//! are delegated to [`platform_core::settings::Settings`]. This module
//! adds feature-flag integration on top via [`FeatureRegistry`].

use rusqlite::Connection;

use crate::error::CoreError;
use crate::features::FeatureRegistry;
use crate::tax_rate::RoundingMode;

/// Well-known settings keys for store configuration.
pub mod keys {
    pub use platform_core::settings::keys::*;
}

/// The sealed ingest policy, re-exported so every lane can name it.
///
/// `platform-core` owns both the type and the accessors that enforce it
/// (`Settings::load_exportable`, `Settings::set_with_policy`,
/// `Settings::set_batch_with_policy`). This crate already delegates its raw
/// key-value helpers there, so the re-export costs NO new dependency edge:
/// `platform-core` is already in this crate's graph and every lane already
/// reaches `kasirmu_core::settings::keys::*`. Pointing a lane at the funnel is
/// therefore a call-site change, never a `Cargo.toml` change.
pub use platform_core::settings::{IngestPolicy, IngestPolicyKind};

/// Largest number of distinct keys the settings table may hold under an
/// untrusted ingest policy. Re-exported so a lane importing a whole
/// settings arm can preflight its distinct-key count against the same
/// cap `set_with_policy` enforces per row, instead of restating 8192.
pub use platform_core::settings::MAX_SETTINGS_KEYS;

/// Typed access to the `settings` table.
///
/// Raw get/set/remove/batch operations are delegated to
/// `platform-core`; feature-flag methods are implemented here.
pub struct Settings;

// ── Raw key-value helpers (delegated to platform-core) ──────────────

impl Settings {
    /// Read a single setting by key. Returns `None` if the key doesn't exist.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get(conn: &Connection, key: &str) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get(conn, key)?)
    }

    /// Insert or update a setting.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set(conn: &Connection, key: &str, value: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set(conn, key, value)?)
    }

    /// Delete a setting. Returns `true` if the key existed.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn remove(conn: &Connection, key: &str) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::remove(conn, key)?)
    }

    /// Load every row from the `settings` table as `(key, value)` pairs.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn load_all(conn: &Connection) -> Result<Vec<(String, String)>, CoreError> {
        Ok(platform_core::settings::Settings::load_all(conn)?)
    }

    /// Write multiple settings inside a single transaction.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_batch(conn: &Connection, rows: &[(String, String)]) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_batch(conn, rows)?)
    }

    /// Load only the rows a portable package may carry.
    ///
    /// Delegates to platform-core. `load_all` above stays unfiltered on
    /// purpose — it is also the internal accessor behind `load_features` and
    /// `prune_stale_features` in this module — so portable egress is expressed
    /// by THIS method, never by narrowing `load_all`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn load_exportable(conn: &Connection) -> Result<Vec<(String, String)>, CoreError> {
        Ok(platform_core::settings::Settings::load_exportable(conn)?)
    }

    /// Insert or update a setting under an explicit [`IngestPolicy`].
    ///
    /// Delegates to platform-core, which owns the sealed policy and the shared
    /// deny list. Returns `true` when the row was written and `false` when the
    /// policy refused it (warned, nothing written, batch continues); an `Err`
    /// is a SQL failure, never a refusal. Callers must not collapse the two.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table write
    /// fails. A policy refusal returns `Ok(false)`, never an error.
    pub fn set_with_policy(
        conn: &Connection,
        key: &str,
        value: &str,
        policy: impl IngestPolicyKind,
    ) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::set_with_policy(
            conn, key, value, policy,
        )?)
    }

    /// Insert or update a setting under an explicit [`IngestPolicy`]
    /// and origin stamp (G3.3). Returns `true` when written, `false`
    /// when the policy refused the key or the stamp lost to the stored
    /// winner. Delegates to platform-core.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// write fails. A refusal or a stale stamp returns `Ok(false)`,
    /// never an error.
    pub fn set_with_policy_and_stamp(
        conn: &Connection,
        key: &str,
        value: &str,
        policy: impl IngestPolicyKind,
        created_at: &str,
        terminal_id: &str,
    ) -> Result<bool, CoreError> {
        Ok(
            platform_core::settings::Settings::set_with_policy_and_stamp(
                conn,
                key,
                value,
                policy,
                created_at,
                terminal_id,
            )?,
        )
    }

    /// The winning origin stamp stored for `key`, if any (G3.3).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// read fails.
    pub fn origin_stamp(
        conn: &Connection,
        key: &str,
    ) -> Result<Option<(String, String)>, CoreError> {
        Ok(platform_core::settings::Settings::origin_stamp(conn, key)?)
    }

    /// Write multiple settings under an explicit [`IngestPolicy`], inside the
    /// caller's own transaction.
    ///
    /// Delegates to platform-core. Takes `&rusqlite::Transaction` so a lane
    /// that already owns one (the sync dispatcher, a `.kasirpkg` import) does not
    /// open a nested transaction. Refused rows are warned about and skipped and
    /// the call still returns `Ok(())` — there is no counter by design.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table write
    /// fails. Refused rows are skipped, never errors.
    pub fn set_batch_with_policy(
        tx: &rusqlite::Transaction<'_>,
        rows: &[(String, String)],
        policy: impl IngestPolicyKind + Copy,
    ) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_batch_with_policy(
            tx, rows, policy,
        )?)
    }

    /// Get the store display name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_store_name(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_store_name(conn)?)
    }

    /// Set the store display name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_store_name(conn: &Connection, name: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_store_name(
            conn, name,
        )?)
    }

    /// Get the store address (printed on receipts).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_store_address(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_store_address(conn)?)
    }

    /// Set the store address.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_store_address(conn: &Connection, addr: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_store_address(
            conn, addr,
        )?)
    }

    /// Get the store tax / VAT registration number.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_store_tax_id(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_store_tax_id(conn)?)
    }

    /// Set the store tax / VAT registration number.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_store_tax_id(conn: &Connection, id: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_store_tax_id(
            conn, id,
        )?)
    }

    /// Get the default currency code (ISO-4217).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_default_currency(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_default_currency(
            conn,
        )?)
    }

    /// Set the default currency code.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_default_currency(conn: &Connection, code: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_default_currency(
            conn, code,
        )?)
    }

    /// Get the store branch name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_store_branch(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_store_branch(conn)?)
    }

    /// Set the store branch name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_store_branch(conn: &Connection, branch: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_store_branch(
            conn, branch,
        )?)
    }

    /// Get the store logo (base64-encoded PNG).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_store_logo(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_store_logo(conn)?)
    }

    /// Set the store logo (base64-encoded PNG).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_store_logo(conn: &Connection, logo: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_store_logo(
            conn, logo,
        )?)
    }

    /// Whether to show the currency symbol prefix on receipt amounts.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_show_currency(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_show_currency(conn)?)
    }

    /// Set whether to show the currency symbol prefix.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_show_currency(conn: &Connection, on: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_show_currency(conn, on)?)
    }

    /// Decimal separator style: `"dot"`, `"comma"`, or `"none"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_decimal_separator(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_decimal_separator(conn)?)
    }

    /// Set the decimal separator style.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_decimal_separator(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_decimal_separator(conn, val)?)
    }

    /// Whether to show the tax line on receipts.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_show_tax(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_show_tax(
            conn,
        )?)
    }

    /// Set whether to show the tax line.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_show_tax(conn: &Connection, on: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_show_tax(
            conn, on,
        )?)
    }

    /// Get the receipt footer text (empty = no footer).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_footer(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_footer(conn)?)
    }

    /// Set the receipt footer text.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_footer(conn: &Connection, text: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_footer(
            conn, text,
        )?)
    }

    /// Paper width: `"standard"` (80 mm) or `"narrow"` (58 mm).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_paper_width(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_paper_width(
            conn,
        )?)
    }

    /// Set the paper width.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_paper_width(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_paper_width(
            conn, val,
        )?)
    }

    /// Whether to show the table number on cart and receipts.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_show_table_number(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_show_table_number(conn)?)
    }

    /// Set whether to show the table number.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_show_table_number(conn: &Connection, on: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_show_table_number(conn, on)?)
    }

    /// Top margin in mm.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_margin_top(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_margin_top(
            conn,
        )?)
    }

    /// Set the top margin.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_margin_top(conn: &Connection, mm: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_margin_top(
            conn, mm,
        )?)
    }

    /// Bottom margin in mm.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_margin_bottom(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_margin_bottom(conn)?)
    }

    /// Set the bottom margin.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_margin_bottom(conn: &Connection, mm: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_margin_bottom(conn, mm)?)
    }

    /// Left margin in mm.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_margin_left(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_margin_left(
            conn,
        )?)
    }

    /// Set the left margin.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_margin_left(conn: &Connection, mm: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_margin_left(
            conn, mm,
        )?)
    }

    /// Right margin in mm.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_receipt_margin_right(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_receipt_margin_right(
            conn,
        )?)
    }

    /// Set the right margin.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_receipt_margin_right(conn: &Connection, mm: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_receipt_margin_right(
            conn, mm,
        )?)
    }

    /// Tax rounding mode as the domain [`RoundingMode`] enum.
    ///
    /// Unknown/legacy values fall back to [`RoundingMode::HalfUp`] (the
    /// TAX-05 default). Persisted wire values are `"half_up"` / `"truncate"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_tax_rounding_mode(conn: &Connection) -> Result<RoundingMode, CoreError> {
        let val = platform_core::settings::Settings::get_tax_rounding_mode(conn)?;
        Ok(match val.as_str() {
            "truncate" => RoundingMode::Truncate,
            _ => RoundingMode::HalfUp,
        })
    }

    /// Set the tax rounding mode for the store.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_tax_rounding_mode(conn: &Connection, mode: RoundingMode) -> Result<(), CoreError> {
        let val = match mode {
            RoundingMode::Truncate => "truncate",
            RoundingMode::HalfUp => "half_up",
        };
        Ok(platform_core::settings::Settings::set_tax_rounding_mode(
            conn, val,
        )?)
    }

    /// Set the tax rounding mode from its wire string (`"half_up"` / `"truncate"`).
    ///
    /// Rejects unknown values with a structured error so callers (e.g. the
    /// settings DTO) cannot persist garbage.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] if `val` is not `"half_up"` or
    /// `"truncate"`. Returns [`CoreError::Platform`] if the underlying
    /// settings-table write fails.
    pub fn set_tax_rounding_mode_str(conn: &Connection, val: &str) -> Result<(), CoreError> {
        let mode = match val {
            "half_up" => RoundingMode::HalfUp,
            "truncate" => RoundingMode::Truncate,
            other => {
                return Err(CoreError::Validation {
                    field: "rounding_mode",
                    message: format!("invalid tax rounding mode: {other}"),
                });
            }
        };
        Self::set_tax_rounding_mode(conn, mode)
    }

    // ── Printer settings ─────────────────────────────────────────────

    /// Printer connection type.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_printer_connection(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_printer_connection(
            conn,
        )?)
    }

    /// Set printer connection type.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_printer_connection(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_printer_connection(
            conn, val,
        )?)
    }

    /// Printer device path.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_printer_device_path(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_printer_device_path(
            conn,
        )?)
    }

    /// Set printer device path.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_printer_device_path(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_printer_device_path(
            conn, val,
        )?)
    }

    /// Printer paper size.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_printer_paper_size(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_printer_paper_size(
            conn,
        )?)
    }

    /// Set printer paper size.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_printer_paper_size(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_printer_paper_size(
            conn, val,
        )?)
    }

    // ── Scanner settings ─────────────────────────────────────────────

    /// Selected scanner device ID.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_scanner_device_id(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_scanner_device_id(
            conn,
        )?)
    }

    /// Set scanner device ID.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_scanner_device_id(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_scanner_device_id(
            conn, val,
        )?)
    }

    /// Scanner input mode.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_scanner_input_mode(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_scanner_input_mode(
            conn,
        )?)
    }

    /// Set scanner input mode.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_scanner_input_mode(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_scanner_input_mode(
            conn, val,
        )?)
    }

    // ── Credit settings ──────────────────────────────────────────────

    /// Check if credit payment is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn is_credit_enabled(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::is_credit_enabled(conn)?)
    }

    /// Enable or disable credit payment.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_credit_enabled(conn: &Connection, enabled: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_credit_enabled(
            conn, enabled,
        )?)
    }

    /// Get credit reminder interval in hours.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_credit_reminder_interval(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_credit_reminder_interval(conn)?)
    }

    /// Set credit reminder interval in hours.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_credit_reminder_interval(conn: &Connection, hours: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_credit_reminder_interval(conn, hours)?)
    }

    /// Get maximum credit limit in minor units (0 = no limit).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_credit_max_limit(conn: &Connection) -> Result<i64, CoreError> {
        Ok(platform_core::settings::Settings::get_credit_max_limit(
            conn,
        )?)
    }

    /// Set maximum credit limit in minor units.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_credit_max_limit(conn: &Connection, limit: i64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_credit_max_limit(
            conn, limit,
        )?)
    }

    // ── Redis Cache ─────────────────────────────────────────────────

    /// Get the Redis server URL.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_redis_url(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_redis_url(conn)?)
    }

    /// Set the Redis server URL.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_redis_url(conn: &Connection, url: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_redis_url(conn, url)?)
    }

    /// Get the Redis cache TTL in seconds.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_redis_cache_ttl(conn: &Connection) -> Result<u64, CoreError> {
        Ok(platform_core::settings::Settings::get_redis_cache_ttl(
            conn,
        )?)
    }

    /// Set the Redis cache TTL in seconds.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_redis_cache_ttl(conn: &Connection, ttl: u64) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_redis_cache_ttl(
            conn, ttl,
        )?)
    }

    /// Get the configured sync server URL.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_sync_server_url(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_sync_server_url(
            conn,
        )?)
    }

    /// Set the sync server URL.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_sync_server_url(conn: &Connection, url: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_sync_server_url(
            conn, url,
        )?)
    }

    /// Get the sync API key.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_sync_api_key(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_sync_api_key(conn)?)
    }

    /// Set the sync API key.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_sync_api_key(conn: &Connection, key: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_sync_api_key(
            conn, key,
        )?)
    }

    /// Get the registered sync terminal identifier (ADR sync-auth-hardening P3).
    ///
    /// Multi-terminal: each terminal has its own sync terminal ID for
    /// identifying which terminal wrote a given sync delta. Settings are
    /// store-scoped and shared across all terminals in the same store.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_sync_terminal_id(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_sync_terminal_id(
            conn,
        )?)
    }

    /// Set the registered sync terminal identifier (ADR sync-auth-hardening P3).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_sync_terminal_id(conn: &Connection, id: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_sync_terminal_id(
            conn, id,
        )?)
    }

    /// Get the registered sync terminal device secret (ADR sync-auth-hardening P3).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_sync_terminal_secret(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_sync_terminal_secret(
            conn,
        )?)
    }

    /// Set the registered sync terminal device secret (ADR sync-auth-hardening P3).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_sync_terminal_secret(conn: &Connection, secret: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_sync_terminal_secret(
            conn, secret,
        )?)
    }

    // ── Exchange Rate Auto-Sync ─────────────────────────────────

    /// Check if exchange rate auto-sync is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn is_rate_sync_enabled(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::is_rate_sync_enabled(
            conn,
        )?)
    }

    /// Enable or disable exchange rate auto-sync.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_rate_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_rate_sync_enabled(
            conn, enabled,
        )?)
    }

    /// Get the exchange rate API key.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_rate_sync_api_key(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_rate_sync_api_key(
            conn,
        )?)
    }

    /// Set the exchange rate API key.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_rate_sync_api_key(conn: &Connection, key: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_rate_sync_api_key(
            conn, key,
        )?)
    }

    /// Get the local REST API's per-install signing secret (transparently
    /// decrypted). `None` when the operator has never enabled the API.
    ///
    /// C14(a): before this family existed the value was cleartext in
    /// `settings.value`. The read is branch-tolerant and passes the *legacy
    /// plaintext shape* (64 lowercase hex chars) through — see
    /// [`platform_core::settings::Settings::get_local_api_secret`] for why this
    /// family needs its own fallback rather than the shared fail-closed one.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_local_api_secret(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_local_api_secret(
            conn,
        )?)
    }

    /// Set the local REST API's per-install signing secret (transparently
    /// encrypted at rest).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_local_api_secret(conn: &Connection, secret: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_local_api_secret(
            conn, secret,
        )?)
    }

    /// Get the exchange rate sync interval in minutes.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_rate_sync_interval(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_rate_sync_interval(
            conn,
        )?)
    }

    /// Set the exchange rate sync interval in minutes.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_rate_sync_interval(conn: &Connection, val: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_rate_sync_interval(
            conn, val,
        )?)
    }

    /// Get the base currency for exchange rate sync.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_rate_sync_base_currency(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_rate_sync_base_currency(conn)?)
    }

    /// Set the base currency for exchange rate sync.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_rate_sync_base_currency(conn: &Connection, currency: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_rate_sync_base_currency(conn, currency)?)
    }

    // ── Global Currency display settings ────────────────────────

    /// Get the currency display format: `"symbol"` or `"code"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_currency_format(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_currency_format(
            conn,
        )?)
    }

    /// Set the currency display format.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_currency_format(conn: &Connection, fmt: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_currency_format(
            conn, fmt,
        )?)
    }

    /// Get the currency symbol position: `"prefix"` or `"suffix"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_currency_symbol_position(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_currency_symbol_position(conn)?)
    }

    /// Set the currency symbol position.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_currency_symbol_position(conn: &Connection, pos: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_currency_symbol_position(conn, pos)?)
    }

    /// Get the decimal separator: `"dot"` or `"comma"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_currency_decimal_separator(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_currency_decimal_separator(conn)?)
    }

    /// Set the decimal separator.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_currency_decimal_separator(conn: &Connection, sep: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_currency_decimal_separator(conn, sep)?)
    }

    /// Get the thousands separator: `"comma"`, `"dot"`, `"space"`, or `"none"`.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_currency_thousands_separator(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_currency_thousands_separator(conn)?)
    }

    /// Set the thousands separator.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_currency_thousands_separator(conn: &Connection, sep: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_currency_thousands_separator(conn, sep)?)
    }

    /// Check if sync is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn is_sync_enabled(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::is_sync_enabled(conn)?)
    }

    /// Enable or disable sync.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_sync_enabled(
            conn, enabled,
        )?)
    }

    /// Check if PostgreSQL sync is enabled.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn is_pg_sync_enabled(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::is_pg_sync_enabled(conn)?)
    }

    /// Enable or disable PostgreSQL sync.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_enabled(
            conn, enabled,
        )?)
    }

    /// Get the PostgreSQL host.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_host(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_host(conn)?)
    }

    /// Set the PostgreSQL host.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_host(conn: &Connection, host: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_host(
            conn, host,
        )?)
    }

    /// Get the PostgreSQL port.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_port(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_port(conn)?)
    }

    /// Set the PostgreSQL port.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_port(conn: &Connection, port: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_port(
            conn, port,
        )?)
    }

    /// Get the PostgreSQL database name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_dbname(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_dbname(conn)?)
    }

    /// Set the PostgreSQL database name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_dbname(conn: &Connection, dbname: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_dbname(
            conn, dbname,
        )?)
    }

    /// Get the PostgreSQL user.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_user(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_user(conn)?)
    }

    /// Set the PostgreSQL user.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_user(conn: &Connection, user: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_user(
            conn, user,
        )?)
    }

    /// Get the PostgreSQL password.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_password(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_password(
            conn,
        )?)
    }

    /// Set the PostgreSQL password.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_password(conn: &Connection, password: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_password(
            conn, password,
        )?)
    }

    /// Get whether PG sync must connect over TLS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_pg_sync_require_tls(conn: &Connection) -> Result<bool, CoreError> {
        Ok(platform_core::settings::Settings::get_pg_sync_require_tls(
            conn,
        )?)
    }

    /// Set whether PG sync must connect over TLS.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_pg_sync_require_tls(conn: &Connection, require_tls: bool) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_pg_sync_require_tls(
            conn,
            require_tls,
        )?)
    }

    // ── Brand / White-label ─────────────────────────────────────

    /// Get the primary brand colour (hex).
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_brand_primary_colour(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_brand_primary_colour(
            conn,
        )?)
    }

    /// Set the primary brand colour.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_brand_primary_colour(conn: &Connection, colour: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_brand_primary_colour(
            conn, colour,
        )?)
    }

    /// Get the filesystem path to the store logo.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_brand_logo_path(conn: &Connection) -> Result<Option<String>, CoreError> {
        Ok(platform_core::settings::Settings::get_brand_logo_path(
            conn,
        )?)
    }

    /// Set the filesystem path to the store logo.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_brand_logo_path(conn: &Connection, path: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_brand_logo_path(
            conn, path,
        )?)
    }

    /// Get the brand store display name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_brand_store_name(conn: &Connection) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::get_brand_store_name(
            conn,
        )?)
    }

    /// Set the brand store display name.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_brand_store_name(conn: &Connection, name: &str) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_brand_store_name(
            conn, name,
        )?)
    }
}

// ── Feature flags (kasirmu-core specific) ─────────────────────────────────

impl Settings {
    /// Load the feature flag registry from the `settings` table.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if reading the `settings` table fails.
    pub fn load_features(conn: &Connection) -> Result<FeatureRegistry, CoreError> {
        let rows = Self::load_all(conn)?;
        Ok(FeatureRegistry::from_settings_rows(&rows))
    }

    /// Save the feature flag registry to the `settings` table.
    ///
    /// Writes all feature rows in a single transaction. Old feature rows
    /// that are no longer enabled are **not** pruned — call
    /// [`Settings::prune_stale_features`] to clean them up.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if writing the `settings` table fails.
    pub fn save_features(conn: &Connection, reg: &FeatureRegistry) -> Result<(), CoreError> {
        let rows = reg.to_settings_rows();
        Self::set_batch(conn, &rows)
    }

    /// Remove stale feature rows (keys starting with `"feature."` whose
    /// value is `"1"`) that are not present in `reg`. Returns the number
    /// of pruned rows.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if reading or removing rows from the
    /// `settings` table fails.
    pub fn prune_stale_features(
        conn: &Connection,
        reg: &FeatureRegistry,
    ) -> Result<usize, CoreError> {
        let enabled_keys: std::collections::HashSet<String> =
            reg.to_settings_rows().into_iter().map(|(k, _)| k).collect();

        let all_features = Self::load_all(conn)?
            .into_iter()
            .filter(|(k, _)| k.starts_with("feature."))
            .filter(|(k, _)| !enabled_keys.contains(k));

        let mut removed = 0;
        for (key, _) in all_features {
            Self::remove(conn, &key)?;
            removed += 1;
        }
        Ok(removed)
    }

    // ── Delta ledger (ADR #22) ──────────────────────────────────
    // These delegate to platform_core::settings::Settings which
    // manages the `setting_updated` table for versioned change tracking.

    /// Write a setting value AND a delta record atomically.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_tracked(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::set_tracked(
            conn,
            key,
            value,
            terminal_id,
        )?)
    }

    /// The typed-value gate as a question, returning the value to
    /// store (canonicalised where the typed reader re-parses it).
    ///
    /// Delegates to platform-core, which owns the one definition both
    /// settings doors apply: the local tracked funnel enforces it per
    /// row, and the sync receiving door asks it here (this crate is
    /// platform-sync's only path to platform-core, so the re-export
    /// costs no new dependency edge — the [`IngestPolicy`] shape).
    /// Hazard keys are not decided here; callers ask their policy
    /// first, exactly as the receiving door does.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Validation`] naming the field (`key`,
    /// `terminal_id`, or `value`) when the write must refuse.
    pub fn validated_value(key: &str, value: &str, terminal_id: &str) -> Result<String, CoreError> {
        Ok(platform_core::settings::Settings::validated_value(
            key,
            value,
            terminal_id,
        )?)
    }

    /// Get the latest delta version for a (key, terminal_id) pair.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn get_version(
        conn: &Connection,
        key: &str,
        terminal_id: &str,
    ) -> Result<Option<i64>, CoreError> {
        Ok(platform_core::settings::Settings::get_version(
            conn,
            key,
            terminal_id,
        )?)
    }

    /// Write a delta record without updating the settings table.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn write_delta(
        conn: &Connection,
        key: &str,
        value: &str,
        terminal_id: &str,
    ) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::write_delta(
            conn,
            key,
            value,
            terminal_id,
        )?)
    }

    /// Batch write settings AND delta records for every row.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError::Platform`] if the underlying settings-table
    /// operation fails (a database or platform-internal error).
    pub fn set_batch_tracked(
        conn: &Connection,
        rows: &[(String, String)],
        terminal_id: &str,
    ) -> Result<(), CoreError> {
        Ok(platform_core::settings::Settings::set_batch_tracked(
            conn,
            rows,
            terminal_id,
        )?)
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
