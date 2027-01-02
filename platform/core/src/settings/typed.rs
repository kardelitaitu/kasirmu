//! Typed store configuration helpers.
//!
//! # Credential fail-closed surface
//!
//! The credential families encrypted at rest are covered by two different fail-closed
//! gates; a reader extending a family picks the right one.
//!
//! **The shared gate — `decrypt_or_fail_closed`.** Used by the **five portable-family
//! typed getters** that read an encrypted settings value and refuse to return it when it
//! has ciphertext shape but decrypts under no known derivation:
//! `get_sync_api_key`, `get_sync_terminal_secret`, `get_pg_sync_password`,
//! `get_rate_sync_api_key`, `get_lan_server_psk`. These are the implemented fail-closed
//! gate for those families — the decisions companion's D1 row once named them as the open
//! "fallback sites"; that was stale.
//!
//! **The family-specific gate — for legacy plaintext that IS ciphertext-shaped.** Required
//! when the family's legacy plaintext passes [`has_ciphertext_shape`], because then the
//! shared helper's shape gate never fires and every pre-upgrade row would surface as a
//! decrypt error. Two families use it today:
//! - `get_local_api_secret` → `decrypt_local_api_secret_or_legacy`, because the legacy
//!   local-API secret is exactly 64 lowercase hex characters (valid base64, decodes past
//!   the 12 + 16 bar), so gating on shape would brick every existing install. The
//!   exception is bounded by a POSITIVE test of the legacy shape (see the doc on
//!   `get_local_api_secret` and its sibling `decrypt_local_api_secret_or_legacy`).
//! - The two JSON-blob families — `smtp_config.password` (in `Store::get_smtp_config`,
//!   via `kasirmu_crypto::decrypt_smtp_at_rest`) and the credential fields inside
//!   `cloud_export_config` (in `unseal_cloud_export_credentials`, via
//!   `kasirmu_crypto::decrypt_cloud_export_secret`) — use branch-tolerant decryptors with
//!   format-gated legacy passthrough, for the same reason.
//!
//! **The one gap worth naming — the machine-bound API key path.** The portable families
//! above derive through the static/install master-key machinery; the machine-bound API key
//! (`license.api_key`, decrypted via `kasirmu_crypto::decrypt_api_key` with a machine id)
//! is a different derivation. Its reads on the license path
//! (`crates/kasirmu-bridge/src/license.rs`) use `unwrap_or_else(|e| { warn; value })`,
//! which is the pre-upgrade passthrough shape — fail-open on a decrypt failure. That is
//! the one credential read that still does not fail closed, and it is bounded by the fact
//! that a value that is not ciphertext-shaped passes through unchanged, so the hazard is
//! a ciphertext-shaped value the current machine key cannot open — i.e. a row written by
//! another install or a rotated key, not a tampered one (the GCM tag still authenticates
//! in that case). Do not silently widen this: any new machine-bound credential reader
//! should use the same family-specific pattern as `local_api.secret`.
//!
//! last audited 25-07-26 by RSA-Agent (platform-core slice C: settings/typed deep read)
//! crate: platform-core | status: SAFE | lint: CLEAN
//! findings: clean typed accessors with documented defaults; sync API key, terminal secret,
//! and PG password transparently ENCRYPTED at rest via kasirmu_crypto with legacy-plaintext
//! read fallback (corrects the broader COR-17/30 note: these secrets are not plaintext);
//! decrypt-failure now fails closed when the stored value has ciphertext shape and decrypts
//! under no derivation (C1 slice S1.5) while legacy plaintext still reads back unchanged;
//! currency default has documented old-key migration fallback; credential fail-closed surface
//! documented 2026-11-05
//! next: none | perf: N/A

use super::{Settings, keys};
use crate::error::PlatformError;
use rusqlite::Connection;

/// The three states a stored LAN pre-shared key can be in.
///
/// `Unset` and `Unreadable` are NOT interchangeable. An absent key is a
/// legitimately unauthenticated store LAN (`LanClientConfig.psk = None` dials
/// in CLEARTEXT by documentation), while a key that exists and will not decrypt
/// is a credential integrity failure that must stop a reader rather than let it
/// fall back to cleartext.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LanPskState {
    /// No key saved, or one that is blank: the LAN is unauthenticated on purpose.
    Unset,
    /// The key exists but could not be decrypted under any known derivation.
    Unreadable,
    /// A usable key, returned exactly as stored (never trimmed: a key with
    /// significant surrounding space must still match the server's bytes).
    Set(String),
}

impl Settings {
    /// Get the store display name.
    pub fn get_store_name(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::STORE_NAME)
    }

    /// Set the store display name.
    pub fn set_store_name(conn: &Connection, name: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::STORE_NAME, name)
    }

    /// Get the store address (printed on receipts).
    pub fn get_store_address(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::STORE_ADDRESS)
    }

    /// Set the store address.
    pub fn set_store_address(conn: &Connection, addr: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::STORE_ADDRESS, addr)
    }

    /// Get the store tax / VAT registration number.
    pub fn get_store_tax_id(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::STORE_TAX_ID)
    }

    /// Set the store tax / VAT registration number.
    pub fn set_store_tax_id(conn: &Connection, id: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::STORE_TAX_ID, id)
    }

    /// Get the default currency code (ISO-4217).
    ///
    /// Prefers the new global `currency.default` key and falls back to the
    /// old `store.default_currency` key for databases that haven't been
    /// migrated yet.
    ///
    /// Canonicalised on read, mirroring the modules-currency repository
    /// boundary: a row written before write-side canonicalisation (or by
    /// another writer) can hold `" idr "`, and exact-match money
    /// consumers would miss the store's own bucket. A stored value that
    /// is not a three-letter code at all is returned verbatim:
    /// substituting a fallback would silently re-denominate the store,
    /// so the malformed value stays visible to caller validation.
    pub fn get_default_currency(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let stored = match Self::get(conn, keys::DEFAULT_CURRENCY)? {
            Some(val) => Some(val),
            None => Self::get(conn, keys::OLD_DEFAULT_CURRENCY)?,
        };
        Ok(stored.map(|code| {
            code.trim()
                .parse::<foundation::Currency>()
                .map(|parsed| parsed.to_string())
                .unwrap_or(code)
        }))
    }

    /// Set the default currency code.
    ///
    /// Writes to the new global `currency.default` key and cleans up the
    /// old `store.default_currency` key.
    ///
    /// Stored in canonical form (trimmed, uppercased) through the same
    /// `foundation::Currency` parser the tracked-settings funnel
    /// applies: producers that validate a trimmed parse or accept
    /// lowercase otherwise split one currency into two exact-match
    /// buckets. A malformed code is refused here, naming the field,
    /// instead of surfacing at checkout far from the write; the
    /// previous value (and the old key) are left untouched.
    pub fn set_default_currency(conn: &Connection, code: &str) -> Result<(), PlatformError> {
        let canonical = code
            .trim()
            .parse::<foundation::Currency>()
            .map(|parsed| parsed.to_string())
            .map_err(|_| PlatformError::Validation {
                field: "code",
                message: format!(
                    "code must be a three-letter ISO-4217 currency code; got {code:?}"
                ),
            })?;
        if !conn.is_autocommit() {
            Self::set(conn, keys::DEFAULT_CURRENCY, &canonical)?;
            Self::remove(conn, keys::OLD_DEFAULT_CURRENCY)?;
            return Ok(());
        }

        conn.execute_batch("BEGIN IMMEDIATE")?;
        let result = (|| {
            Self::set(conn, keys::DEFAULT_CURRENCY, &canonical)?;
            Self::remove(conn, keys::OLD_DEFAULT_CURRENCY)?;
            Ok::<(), PlatformError>(())
        })();
        match result {
            Ok(()) => match conn.execute_batch("COMMIT") {
                Ok(()) => Ok(()),
                Err(error) => {
                    let _ = conn.execute_batch("ROLLBACK");
                    Err(error.into())
                }
            },
            Err(error) => {
                let _ = conn.execute_batch("ROLLBACK");
                Err(error)
            }
        }
    }

    /// Get the store branch name.
    pub fn get_store_branch(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::STORE_BRANCH)
    }

    /// Set the store branch name.
    pub fn set_store_branch(conn: &Connection, branch: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::STORE_BRANCH, branch)
    }

    /// Get the store logo (base64-encoded PNG).
    pub fn get_store_logo(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::STORE_LOGO)
    }

    /// Set the store logo (base64-encoded PNG).
    pub fn set_store_logo(conn: &Connection, logo: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::STORE_LOGO, logo)
    }

    // ── Receipt display settings ───────────────────────────────────

    /// Whether to show the currency symbol prefix on receipt amounts.
    pub fn get_receipt_show_currency(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::RECEIPT_SHOW_CURRENCY, false)
    }

    /// Set whether to show the currency symbol prefix.
    pub fn set_receipt_show_currency(conn: &Connection, on: bool) -> Result<(), PlatformError> {
        Self::set(
            conn,
            keys::RECEIPT_SHOW_CURRENCY,
            if on { "1" } else { "0" },
        )
    }

    /// Decimal separator style: `"dot"`, `"comma"`, or `"none"`.
    pub fn get_receipt_decimal_separator(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::RECEIPT_DECIMAL_SEP,
            "dot",
            &["dot", "comma", "none"],
        )
    }

    /// Set the decimal separator style.
    pub fn set_receipt_decimal_separator(
        conn: &Connection,
        val: &str,
    ) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::RECEIPT_DECIMAL_SEP,
            val,
            &["dot", "comma", "none"],
        )
    }

    /// Whether to show the tax line on receipts.
    pub fn get_receipt_show_tax(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::RECEIPT_SHOW_TAX, true)
    }

    /// Set whether to show the tax line.
    pub fn set_receipt_show_tax(conn: &Connection, on: bool) -> Result<(), PlatformError> {
        Self::set(conn, keys::RECEIPT_SHOW_TAX, if on { "1" } else { "0" })
    }

    /// Get the receipt footer text (empty = no footer).
    pub fn get_receipt_footer(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::RECEIPT_FOOTER)?.unwrap_or_default())
    }

    /// Set the receipt footer text.
    pub fn set_receipt_footer(conn: &Connection, text: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::RECEIPT_FOOTER, text)
    }

    /// Paper width: `"standard"` (80 mm) or `"narrow"` (58 mm).
    pub fn get_receipt_paper_width(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::RECEIPT_PAPER_WIDTH,
            "standard",
            &["standard", "narrow"],
        )
    }

    /// Set the paper width.
    pub fn set_receipt_paper_width(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::RECEIPT_PAPER_WIDTH,
            val,
            &["standard", "narrow"],
        )
    }

    /// Whether to show the table number on cart and receipts.
    pub fn get_receipt_show_table_number(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::RECEIPT_SHOW_TABLE_NUMBER, false)
    }

    /// Set whether to show the table number.
    pub fn set_receipt_show_table_number(conn: &Connection, on: bool) -> Result<(), PlatformError> {
        Self::set(
            conn,
            keys::RECEIPT_SHOW_TABLE_NUMBER,
            if on { "1" } else { "0" },
        )
    }

    /// Write a non-negative integer setting, refusing a negative
    /// value with [`PlatformError::Validation`] naming the key and
    /// writing nothing. The margin/reminder readers fold a planted
    /// negative to their default, so admitting one at this door
    /// would be a save that returns Ok and silently never takes
    /// effect; every other door for these keys (the scoped layout
    /// write path, the settings card) refuses negatives outright.
    fn set_non_negative(
        conn: &Connection,
        key: &'static str,
        value: i64,
    ) -> Result<(), PlatformError> {
        if value < 0 {
            return Err(PlatformError::Validation {
                field: key,
                message: format!("{key} must not be negative, got {value}"),
            });
        }
        Self::set(conn, key, &value.to_string())
    }

    /// Read a stored boolean token, preserving the absent-row default.
    /// Any present value other than `"0"` or `"1"` is refused.
    fn get_bool(
        conn: &Connection,
        key: &'static str,
        default: bool,
    ) -> Result<bool, PlatformError> {
        match Self::get(conn, key)?.as_deref() {
            None => Ok(default),
            Some("0") => Ok(false),
            Some("1") => Ok(true),
            Some(value) => Err(PlatformError::Validation {
                field: key,
                message: format!("must be \"0\" or \"1\"; got {value:?}"),
            }),
        }
    }

    /// Read a closed-set string setting, refusing malformed stored values.
    fn get_choice(
        conn: &Connection,
        key: &'static str,
        default: &'static str,
        allowed: &[&str],
    ) -> Result<String, PlatformError> {
        let value = Self::get(conn, key)?.unwrap_or_else(|| default.into());
        if allowed.contains(&value.as_str()) {
            Ok(value)
        } else {
            Err(PlatformError::Validation {
                field: key,
                message: format!("must be one of {}; got {value:?}", allowed.join(", ")),
            })
        }
    }

    /// Store a closed-set string setting after validating the requested value.
    /// Validation runs before any write, preserving the previous value on error.
    fn set_choice(
        conn: &Connection,
        key: &'static str,
        value: &str,
        allowed: &[&str],
    ) -> Result<(), PlatformError> {
        if !allowed.contains(&value) {
            return Err(PlatformError::Validation {
                field: key,
                message: format!("must be one of {}; got {value:?}", allowed.join(", ")),
            });
        }
        Self::set(conn, key, value)
    }

    /// Margin from paper top edge in mm. Default `"0"`.
    pub fn get_receipt_margin_top(conn: &Connection) -> Result<i64, PlatformError> {
        // Negative margins fold to 0 like garbage: the scoped layout
        // write path refuses them, so admitting one here would put a
        // layout its own write path rejects into the effective format.
        Ok(Self::get(conn, keys::RECEIPT_MARGIN_TOP)?
            .and_then(|v| v.parse().ok())
            .filter(|mm: &i64| *mm >= 0)
            .unwrap_or(0))
    }

    /// Set the top margin. A negative margin is refused and
    /// nothing is written (see [`Self::set_non_negative`]).
    pub fn set_receipt_margin_top(conn: &Connection, mm: i64) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::RECEIPT_MARGIN_TOP, mm)
    }

    /// Margin from paper bottom edge in mm. Default `"0"`.
    pub fn get_receipt_margin_bottom(conn: &Connection) -> Result<i64, PlatformError> {
        // Negative margins fold to 0 like garbage: the scoped layout
        // write path refuses them, so admitting one here would put a
        // layout its own write path rejects into the effective format.
        Ok(Self::get(conn, keys::RECEIPT_MARGIN_BOTTOM)?
            .and_then(|v| v.parse().ok())
            .filter(|mm: &i64| *mm >= 0)
            .unwrap_or(0))
    }

    /// Set the bottom margin. A negative margin is refused and
    /// nothing is written (see [`Self::set_non_negative`]).
    pub fn set_receipt_margin_bottom(conn: &Connection, mm: i64) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::RECEIPT_MARGIN_BOTTOM, mm)
    }

    /// Margin from paper left edge in mm. Default `"0"`.
    pub fn get_receipt_margin_left(conn: &Connection) -> Result<i64, PlatformError> {
        // Negative margins fold to 0 like garbage: the scoped layout
        // write path refuses them, so admitting one here would put a
        // layout its own write path rejects into the effective format.
        Ok(Self::get(conn, keys::RECEIPT_MARGIN_LEFT)?
            .and_then(|v| v.parse().ok())
            .filter(|mm: &i64| *mm >= 0)
            .unwrap_or(0))
    }

    /// Set the left margin. A negative margin is refused and
    /// nothing is written (see [`Self::set_non_negative`]).
    pub fn set_receipt_margin_left(conn: &Connection, mm: i64) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::RECEIPT_MARGIN_LEFT, mm)
    }

    /// Margin from paper right edge in mm. Default `"0"`.
    pub fn get_receipt_margin_right(conn: &Connection) -> Result<i64, PlatformError> {
        // Negative margins fold to 0 like garbage: the scoped layout
        // write path refuses them, so admitting one here would put a
        // layout its own write path rejects into the effective format.
        Ok(Self::get(conn, keys::RECEIPT_MARGIN_RIGHT)?
            .and_then(|v| v.parse().ok())
            .filter(|mm: &i64| *mm >= 0)
            .unwrap_or(0))
    }

    /// Set the right margin. A negative margin is refused and
    /// nothing is written (see [`Self::set_non_negative`]).
    pub fn set_receipt_margin_right(conn: &Connection, mm: i64) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::RECEIPT_MARGIN_RIGHT, mm)
    }

    /// Tax rounding mode: `"half_up"` or `"truncate"`. Default `"half_up"`.
    pub fn get_tax_rounding_mode(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::TAX_ROUNDING_MODE,
            "half_up",
            &["half_up", "truncate"],
        )
    }

    /// Set the tax rounding mode (`"half_up"` or `"truncate"`).
    pub fn set_tax_rounding_mode(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set_choice(conn, keys::TAX_ROUNDING_MODE, val, &["half_up", "truncate"])
    }

    // ── Printer settings ─────────────────────────────────────────

    /// Printer connection type.
    pub fn get_printer_connection(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::PRINTER_CONNECTION,
            "auto",
            &["auto", "network", "usb", "serial", "bluetooth", "disabled"],
        )
    }

    /// Set printer connection type.
    pub fn set_printer_connection(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::PRINTER_CONNECTION,
            val,
            &["auto", "network", "usb", "serial", "bluetooth", "disabled"],
        )
    }

    /// Printer device path.
    pub fn get_printer_device_path(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::PRINTER_DEVICE_PATH)?.unwrap_or_default())
    }

    /// Set printer device path.
    pub fn set_printer_device_path(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::PRINTER_DEVICE_PATH, val)
    }

    /// Printer paper size.
    ///
    /// Legacy rows spell the thermal widths `"58mm"` / `"80mm"` (the
    /// pre-ADR-#22 settings vocabulary the hardware migration reads);
    /// those normalise to the canonical `"58"` / `"80"` instead of
    /// refusing, so a migrated terminal keeps its printer. Any other
    /// malformed persisted value still refuses via `get_choice` rules.
    pub fn get_printer_paper_size(conn: &Connection) -> Result<String, PlatformError> {
        match Self::get(conn, keys::PRINTER_PAPER_SIZE)?.as_deref() {
            Some("58mm") => Ok("58".into()),
            Some("80mm") => Ok("80".into()),
            _ => Self::get_choice(
                conn,
                keys::PRINTER_PAPER_SIZE,
                "80",
                &["58", "80", "a4", "letter"],
            ),
        }
    }

    /// Set printer paper size. The legacy `"58mm"` / `"80mm"` spellings
    /// are accepted and stored canonically; unknown values refuse.
    pub fn set_printer_paper_size(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        let canonical = match val {
            "58mm" => "58",
            "80mm" => "80",
            other => other,
        };
        Self::set_choice(
            conn,
            keys::PRINTER_PAPER_SIZE,
            canonical,
            &["58", "80", "a4", "letter"],
        )
    }

    // ── Scanner settings ─────────────────────────────────────────

    /// Selected scanner device ID.
    pub fn get_scanner_device_id(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::SCANNER_DEVICE_ID)?.unwrap_or_default())
    }

    /// Set scanner device ID.
    pub fn set_scanner_device_id(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::SCANNER_DEVICE_ID, val)
    }

    /// Scanner input mode.
    pub fn get_scanner_input_mode(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::SCANNER_INPUT_MODE,
            "auto",
            &["keyboard", "serial", "auto", "none"],
        )
    }

    /// Set scanner input mode.
    pub fn set_scanner_input_mode(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::SCANNER_INPUT_MODE,
            val,
            &["keyboard", "serial", "auto", "none"],
        )
    }

    // ── Credit settings ──────────────────────────────────────────

    /// Check if credit payment is enabled.
    pub fn is_credit_enabled(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::CREDIT_ENABLED, false)
    }

    /// Enable or disable credit payment.
    pub fn set_credit_enabled(conn: &Connection, enabled: bool) -> Result<(), PlatformError> {
        Self::set(conn, keys::CREDIT_ENABLED, if enabled { "1" } else { "0" })
    }

    /// Get credit reminder interval in hours. A negative stored
    /// value folds to the 24h default like garbage: the settings
    /// card refuses to save a negative interval, so surfacing one
    /// would show a value the operator cannot re-save.
    pub fn get_credit_reminder_interval(conn: &Connection) -> Result<i64, PlatformError> {
        Ok(Self::get(conn, keys::CREDIT_REMINDER_INTERVAL)?
            .and_then(|v| v.parse().ok())
            .filter(|hours: &i64| *hours >= 0)
            .unwrap_or(24))
    }

    /// Set credit reminder interval in hours. A negative interval
    /// is refused and nothing is written (see
    /// [`Self::set_non_negative`]).
    pub fn set_credit_reminder_interval(
        conn: &Connection,
        hours: i64,
    ) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::CREDIT_REMINDER_INTERVAL, hours)
    }

    /// Get maximum credit limit in minor units (0 = no limit).
    ///
    /// # Errors
    ///
    /// `PlatformError::Internal` when the stored value is not an integer. It must NOT be
    /// read as `0`: `0` is the value that means "no ceiling", so the silent fallback
    /// (`CREDIT-LIMIT-UNREADABLE-MEANS-UNLIMITED-01`) turned one corrupt settings row into
    /// unlimited credit for the whole store — silently, in the direction that extends
    /// unsecured credit.
    pub fn get_credit_max_limit(conn: &Connection) -> Result<i64, PlatformError> {
        let Some(raw) = Self::get(conn, keys::CREDIT_MAX_LIMIT)? else {
            return Ok(0);
        };
        raw.trim().parse::<i64>().map_err(|_| {
            PlatformError::Internal(format!(
                "setting '{}' holds {raw:?}, which is not an integer; refusing to read it as 0, \
                 because 0 means no credit limit",
                keys::CREDIT_MAX_LIMIT
            ))
        })
    }

    /// Set maximum credit limit in minor units (0 = no limit). A
    /// negative limit is refused and nothing is written (see
    /// [`Self::set_non_negative`]): checkout enforces the ceiling
    /// only when it is positive, so a stored negative is not a
    /// tighter limit but no limit at all.
    pub fn set_credit_max_limit(conn: &Connection, limit: i64) -> Result<(), PlatformError> {
        Self::set_non_negative(conn, keys::CREDIT_MAX_LIMIT, limit)
    }

    // ── Cloud Sync ───────────────────────────────────────────────

    /// Get the configured sync server URL.
    pub fn get_sync_server_url(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::SYNC_SERVER_URL)
    }

    /// Set the sync server URL.
    pub fn set_sync_server_url(conn: &Connection, url: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::SYNC_SERVER_URL, url)
    }

    /// Get the sync API key (transparently decrypted).
    /// A blank stored value (empty or whitespace-only, legacy
    /// plaintext or ciphertext of blanks) reads as absent (`None`):
    /// a blank credential is no credential. Padded real values read
    /// verbatim.
    ///
    /// Fails closed on a value that has ciphertext shape but decrypts
    /// under no derivation (see [`decrypt_or_fail_closed`]).
    pub fn get_sync_api_key(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::SYNC_API_KEY)?;
        raw.map(|v| {
            decrypt_and_rewrap(
                conn,
                keys::SYNC_API_KEY,
                kasirmu_crypto::AtRestFamily::SyncApiKey,
                &v,
                kasirmu_crypto::decrypt_sync_api_key,
            )
        })
        .transpose()
        .map(|v| v.filter(|s| !s.trim().is_empty()))
    }

    /// Set the sync API key (transparently encrypted at rest).
    pub fn set_sync_api_key(conn: &Connection, key: &str) -> Result<(), PlatformError> {
        let encrypted = kasirmu_crypto::encrypt_sync_api_key(key)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::SYNC_API_KEY, &encrypted)
    }

    /// Get the registered sync terminal identifier (ADR sync-auth-hardening
    /// P3). `None` when the terminal has not been paired yet.
    pub fn get_sync_terminal_id(conn: &Connection) -> Result<Option<String>, PlatformError> {
        // Trim before the missing check (stored-config parity with the
        // pg_sync target fields): a whitespace-only row is "not
        // paired", not a blank terminal identity to stamp origins and
        // mint credentials with; a padded id means the id it names.
        Ok(Self::get(conn, keys::SYNC_TERMINAL_ID)?
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty()))
    }

    /// Set the registered sync terminal identifier (ADR sync-auth-hardening P3).
    pub fn set_sync_terminal_id(conn: &Connection, id: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::SYNC_TERMINAL_ID, id)
    }

    /// Get the registered sync terminal device secret (ADR sync-auth-hardening
    /// P3). Transparently decrypted. `None` when not paired yet.
    /// A blank stored value (empty or whitespace-only, legacy
    /// plaintext or ciphertext of blanks) reads as absent (`None`):
    /// a blank credential is no credential. Padded real values read
    /// verbatim.
    ///
    /// Fails closed on a value that has ciphertext shape but decrypts
    /// under no derivation (see [`decrypt_or_fail_closed`]).
    pub fn get_sync_terminal_secret(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::SYNC_TERMINAL_SECRET)?;
        raw.filter(|s| !s.is_empty())
            .map(|v| {
                decrypt_and_rewrap(
                    conn,
                    keys::SYNC_TERMINAL_SECRET,
                    kasirmu_crypto::AtRestFamily::SyncTerminalSecret,
                    &v,
                    kasirmu_crypto::decrypt_sync_terminal_secret,
                )
            })
            .transpose()
            .map(|v| v.filter(|s| !s.trim().is_empty()))
    }

    /// Set the registered sync terminal device secret (ADR sync-auth-hardening P3).
    /// Transparently encrypted at rest.
    pub fn set_sync_terminal_secret(conn: &Connection, secret: &str) -> Result<(), PlatformError> {
        let encrypted = kasirmu_crypto::encrypt_sync_terminal_secret(secret)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::SYNC_TERMINAL_SECRET, &encrypted)
    }

    /// Check if sync is enabled.
    pub fn is_sync_enabled(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::SYNC_ENABLED, false)
    }

    /// Enable or disable sync.
    pub fn set_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), PlatformError> {
        Self::set(conn, keys::SYNC_ENABLED, if enabled { "1" } else { "0" })
    }

    // ── PostgreSQL Sync ─────────────────────────────────────────

    /// Check if PostgreSQL sync is enabled.
    pub fn is_pg_sync_enabled(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::PG_SYNC_ENABLED, false)
    }

    /// Enable or disable PostgreSQL sync.
    pub fn set_pg_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), PlatformError> {
        Self::set(conn, keys::PG_SYNC_ENABLED, if enabled { "1" } else { "0" })
    }

    /// Get the PostgreSQL host.
    pub fn get_pg_sync_host(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::PG_SYNC_HOST)
    }

    /// Set the PostgreSQL host.
    pub fn set_pg_sync_host(conn: &Connection, host: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::PG_SYNC_HOST, host)
    }

    /// Get the PostgreSQL port.
    pub fn get_pg_sync_port(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::PG_SYNC_PORT)
    }

    /// Set the PostgreSQL port.
    pub fn set_pg_sync_port(conn: &Connection, port: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::PG_SYNC_PORT, port)
    }

    /// Get the PostgreSQL database name.
    pub fn get_pg_sync_dbname(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::PG_SYNC_DBNAME)
    }

    /// Set the PostgreSQL database name.
    pub fn set_pg_sync_dbname(conn: &Connection, dbname: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::PG_SYNC_DBNAME, dbname)
    }

    /// Get the PostgreSQL user.
    pub fn get_pg_sync_user(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::PG_SYNC_USER)
    }

    /// Set the PostgreSQL user.
    pub fn set_pg_sync_user(conn: &Connection, user: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::PG_SYNC_USER, user)
    }

    /// Get the PostgreSQL password (transparently decrypted).
    /// A blank stored value (empty or whitespace-only, legacy
    /// plaintext or ciphertext of blanks) reads as absent (`None`):
    /// a blank credential is no credential. Padded real values read
    /// verbatim.
    ///
    /// Fails closed on a value that has ciphertext shape but decrypts
    /// under no derivation (see [`decrypt_or_fail_closed`]).
    pub fn get_pg_sync_password(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::PG_SYNC_PASSWORD)?;
        raw.map(|v| {
            decrypt_and_rewrap(
                conn,
                keys::PG_SYNC_PASSWORD,
                kasirmu_crypto::AtRestFamily::PgSyncPassword,
                &v,
                kasirmu_crypto::decrypt_pg_sync_password,
            )
        })
        .transpose()
        .map(|v| v.filter(|s| !s.trim().is_empty()))
    }

    /// Set the PostgreSQL password (transparently encrypted at rest).
    pub fn set_pg_sync_password(conn: &Connection, password: &str) -> Result<(), PlatformError> {
        let encrypted = kasirmu_crypto::encrypt_pg_sync_password(password)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::PG_SYNC_PASSWORD, &encrypted)
    }

    /// Get whether PG sync must connect over TLS.
    ///
    /// Tri-state, deliberately unlike the other typed booleans: absent
    /// keeps the current default (false), `"1"`/`"0"` are explicit, and
    /// any other stored value is an error. This is the one boolean whose
    /// false direction is unsafe — a corrupt or hand-edited row must
    /// refuse the PG cycle (the daemon propagates this error) instead
    /// of silently dropping TLS.
    pub fn get_pg_sync_require_tls(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::PG_SYNC_REQUIRE_TLS, false)
    }

    /// Set whether PG sync must connect over TLS.
    pub fn set_pg_sync_require_tls(
        conn: &Connection,
        require_tls: bool,
    ) -> Result<(), PlatformError> {
        Self::set(
            conn,
            keys::PG_SYNC_REQUIRE_TLS,
            if require_tls { "1" } else { "0" },
        )
    }

    // ── Redis Cache ────────────────────────────────────────────────

    /// Get the Redis server URL.
    pub fn get_redis_url(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::REDIS_URL)?.unwrap_or_else(|| "redis://localhost:6379".into()))
    }

    /// Set the Redis server URL.
    pub fn set_redis_url(conn: &Connection, url: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::REDIS_URL, url)
    }

    /// Get the Redis cache TTL in seconds.
    ///
    /// Returns an error if the stored value cannot be parsed as a u64,
    /// or exceeds one day: this TTL is the only bound on stale
    /// product-price/inventory cache entries (sync-applied changes
    /// never invalidate Redis), so an absurd admitted value would
    /// cache money/stock effectively forever. Refusing matches the
    /// unparseable case — the desktop caller falls back to 300s.
    pub fn get_redis_cache_ttl(conn: &Connection) -> Result<u64, PlatformError> {
        let val = Self::get(conn, keys::REDIS_CACHE_TTL)?;
        let ttl: u64 = val.as_deref().unwrap_or("300").parse().map_err(|_| {
            PlatformError::Internal(format!(
                "invalid redis cache TTL: {}",
                val.as_deref().unwrap_or("(missing)")
            ))
        })?;
        if ttl > 86_400 {
            return Err(PlatformError::Internal(format!(
                "invalid redis cache TTL: {} exceeds one day ({})",
                ttl,
                keys::REDIS_CACHE_TTL
            )));
        }
        Ok(ttl)
    }

    /// Set the Redis cache TTL in seconds.
    ///
    /// The one-day upper bound matches [`Self::get_redis_cache_ttl`], so a
    /// successful write always produces a value its typed reader accepts.
    pub fn set_redis_cache_ttl(conn: &Connection, ttl: u64) -> Result<(), PlatformError> {
        if ttl > 86_400 {
            return Err(PlatformError::Validation {
                field: keys::REDIS_CACHE_TTL,
                message: format!(
                    "{} must not exceed one day (86400 seconds); got {ttl}",
                    keys::REDIS_CACHE_TTL
                ),
            });
        }
        Self::set(conn, keys::REDIS_CACHE_TTL, &ttl.to_string())
    }

    // ── Brand / White-label ─────────────────────────────────────

    /// Get the primary brand colour (hex).
    ///
    /// Returns `""` when the store never set an override: the UI treats
    /// the empty string as "follow the active theme" (light #147EFB,
    /// dark #1155CC in the theme token sheet). The old `"#147EFB"` fallback
    /// here silently pinned BOTH themes to the light blue, defeating
    /// per-theme primaries on every fresh install.
    pub fn get_brand_primary_colour(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::BRAND_PRIMARY_COLOUR)?.unwrap_or_default())
    }

    /// Set the primary brand colour.
    ///
    /// An empty string clears the override (see [`Self::get_brand_primary_colour`]).
    pub fn set_brand_primary_colour(conn: &Connection, colour: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::BRAND_PRIMARY_COLOUR, colour)
    }

    /// Get the filesystem path to the store logo.
    pub fn get_brand_logo_path(conn: &Connection) -> Result<Option<String>, PlatformError> {
        Self::get(conn, keys::BRAND_LOGO_PATH)
    }

    /// Set the filesystem path to the store logo.
    pub fn set_brand_logo_path(conn: &Connection, path: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::BRAND_LOGO_PATH, path)
    }

    /// Get the brand store display name.
    pub fn get_brand_store_name(conn: &Connection) -> Result<String, PlatformError> {
        Ok(Self::get(conn, keys::BRAND_STORE_NAME)?.unwrap_or_default())
    }

    /// Set the brand store display name.
    pub fn set_brand_store_name(conn: &Connection, name: &str) -> Result<(), PlatformError> {
        Self::set(conn, keys::BRAND_STORE_NAME, name)
    }

    // ── Exchange Rate Auto-Sync ────────────────────────────────────

    /// Check if exchange rate auto-sync is enabled.
    pub fn is_rate_sync_enabled(conn: &Connection) -> Result<bool, PlatformError> {
        Self::get_bool(conn, keys::RATE_SYNC_ENABLED, false)
    }

    /// Enable or disable exchange rate auto-sync.
    pub fn set_rate_sync_enabled(conn: &Connection, enabled: bool) -> Result<(), PlatformError> {
        Self::set(
            conn,
            keys::RATE_SYNC_ENABLED,
            if enabled { "1" } else { "0" },
        )
    }

    /// Get the exchange rate API key (transparently decrypted).
    /// A blank stored value (empty or whitespace-only, legacy
    /// plaintext or ciphertext of blanks) reads as absent (`None`):
    /// a blank credential is no credential. Padded real values read
    /// verbatim.
    ///
    /// Fails closed on a value that has ciphertext shape but decrypts
    /// under no derivation (see [`decrypt_or_fail_closed`]).
    pub fn get_rate_sync_api_key(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::RATE_SYNC_API_KEY)?;
        raw.map(|v| {
            decrypt_and_rewrap(
                conn,
                keys::RATE_SYNC_API_KEY,
                kasirmu_crypto::AtRestFamily::RateApiKey,
                &v,
                kasirmu_crypto::decrypt_rate_api_key,
            )
        })
        .transpose()
        .map(|v| v.filter(|s| !s.trim().is_empty()))
    }

    /// Set the exchange rate API key (transparently encrypted at rest).
    pub fn set_rate_sync_api_key(conn: &Connection, key: &str) -> Result<(), PlatformError> {
        let encrypted = kasirmu_crypto::encrypt_rate_api_key(key)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::RATE_SYNC_API_KEY, &encrypted)
    }

    /// Get the exchange rate sync interval in minutes.
    pub fn get_rate_sync_interval(conn: &Connection) -> Result<String, PlatformError> {
        let raw = Self::get(conn, keys::RATE_SYNC_INTERVAL)?;
        let value = raw.unwrap_or_else(|| "360".into());
        let minutes = value
            .trim()
            .parse::<u64>()
            .map_err(|_| PlatformError::Validation {
                field: keys::RATE_SYNC_INTERVAL,
                message: format!(
                    "{} must be an integer number of minutes; got {value:?}",
                    keys::RATE_SYNC_INTERVAL
                ),
            })?;
        if !(5..=24 * 60).contains(&minutes) {
            return Err(PlatformError::Validation {
                field: keys::RATE_SYNC_INTERVAL,
                message: format!(
                    "{} must be between 5 and 1440 minutes; got {minutes}",
                    keys::RATE_SYNC_INTERVAL
                ),
            });
        }
        Ok(minutes.to_string())
    }

    /// Set the exchange rate sync interval in minutes.
    ///
    /// Values are validated against the daemon's safe 5 minute to 24 hour
    /// bounds and stored in canonical decimal form.
    pub fn set_rate_sync_interval(conn: &Connection, val: &str) -> Result<(), PlatformError> {
        const MIN_MINUTES: u64 = 5;
        const MAX_MINUTES: u64 = 24 * 60;
        let minutes = val
            .trim()
            .parse::<u64>()
            .map_err(|_| PlatformError::Validation {
                field: keys::RATE_SYNC_INTERVAL,
                message: format!(
                    "{} must be an integer number of minutes; got {val:?}",
                    keys::RATE_SYNC_INTERVAL
                ),
            })?;
        if !(MIN_MINUTES..=MAX_MINUTES).contains(&minutes) {
            return Err(PlatformError::Validation {
                field: keys::RATE_SYNC_INTERVAL,
                message: format!(
                    "{} must be between {MIN_MINUTES} and {MAX_MINUTES} minutes; got {minutes}",
                    keys::RATE_SYNC_INTERVAL
                ),
            });
        }
        Self::set(conn, keys::RATE_SYNC_INTERVAL, &minutes.to_string())
    }

    /// Get the base currency for exchange rate sync.
    pub fn get_rate_sync_base_currency(conn: &Connection) -> Result<String, PlatformError> {
        let value = Self::get(conn, keys::RATE_SYNC_BASE_CURRENCY)?.unwrap_or_else(|| "USD".into());
        value
            .trim()
            .parse::<foundation::Currency>()
            .map(|currency| currency.to_string())
            .map_err(|_| PlatformError::Validation {
                field: keys::RATE_SYNC_BASE_CURRENCY,
                message: format!(
                    "{} must be a three-letter ISO-4217 currency code; got {value:?}",
                    keys::RATE_SYNC_BASE_CURRENCY
                ),
            })
    }

    /// Set the base currency for exchange rate sync.
    pub fn set_rate_sync_base_currency(
        conn: &Connection,
        currency: &str,
    ) -> Result<(), PlatformError> {
        let canonical = currency
            .trim()
            .parse::<foundation::Currency>()
            .map(|parsed| parsed.to_string())
            .map_err(|_| PlatformError::Validation {
                field: "currency",
                message: format!(
                    "currency must be a three-letter ISO-4217 currency code; got {currency:?}"
                ),
            })?;
        Self::set(conn, keys::RATE_SYNC_BASE_CURRENCY, &canonical)
    }

    // ── Global Currency display settings ───────────────────────────

    /// Get the currency display format: `"symbol"` or `"code"`.
    pub fn get_currency_format(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(conn, keys::CURRENCY_FORMAT, "symbol", &["symbol", "code"])
    }

    /// Set the currency display format.
    pub fn set_currency_format(conn: &Connection, fmt: &str) -> Result<(), PlatformError> {
        Self::set_choice(conn, keys::CURRENCY_FORMAT, fmt, &["symbol", "code"])
    }

    /// Get the currency symbol position: `"prefix"` or `"suffix"`.
    pub fn get_currency_symbol_position(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::CURRENCY_SYMBOL_POSITION,
            "prefix",
            &["prefix", "suffix"],
        )
    }

    /// Set the currency symbol position.
    pub fn set_currency_symbol_position(conn: &Connection, pos: &str) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::CURRENCY_SYMBOL_POSITION,
            pos,
            &["prefix", "suffix"],
        )
    }

    /// Get the decimal separator: `"dot"` or `"comma"`.
    pub fn get_currency_decimal_separator(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::CURRENCY_DECIMAL_SEPARATOR,
            "dot",
            &["dot", "comma", "none"],
        )
    }

    /// Set the decimal separator.
    pub fn set_currency_decimal_separator(
        conn: &Connection,
        sep: &str,
    ) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::CURRENCY_DECIMAL_SEPARATOR,
            sep,
            &["dot", "comma", "none"],
        )
    }

    /// Get the thousands separator: `"comma"`, `"dot"`, `"space"`, or `"none"`.
    pub fn get_currency_thousands_separator(conn: &Connection) -> Result<String, PlatformError> {
        Self::get_choice(
            conn,
            keys::CURRENCY_THOUSANDS_SEPARATOR,
            "comma",
            &["comma", "dot", "space", "none"],
        )
    }

    /// Set the thousands separator.
    pub fn set_currency_thousands_separator(
        conn: &Connection,
        sep: &str,
    ) -> Result<(), PlatformError> {
        Self::set_choice(
            conn,
            keys::CURRENCY_THOUSANDS_SEPARATOR,
            sep,
            &["comma", "dot", "space", "none"],
        )
    }

    // ── LAN Server PSK (secret — encrypted at rest) ─────────────

    /// Get the LAN server pre-shared key (transparently decrypted).
    ///
    /// Fails closed on a value that has ciphertext shape but decrypts
    /// under no derivation (see [`decrypt_or_fail_closed`]).
    pub fn get_lan_server_psk(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::LAN_SERVER_PSK)?;
        raw.map(|v| {
            decrypt_and_rewrap(
                conn,
                keys::LAN_SERVER_PSK,
                kasirmu_crypto::AtRestFamily::LanPsk,
                &v,
                kasirmu_crypto::decrypt_lan_psk,
            )
        })
        .transpose()
    }

    /// Classify the stored LAN pre-shared key for a reader that must not
    /// confuse a corrupt key with an absent one.
    ///
    /// [`Self::get_lan_server_psk`] already distinguishes the two - `Ok(None)`
    /// for "never set", `Err` for "present but undecryptable" - but every reader
    /// had to reproduce the distinction by hand, and two of them disagreed: the
    /// desktop shell filtered with `!s.is_empty()` (whitespace counted as a key)
    /// while the tablet filtered with `!s.trim().is_empty()` (whitespace counted
    /// as none). One classifier, used by both, is the only way the two halves of
    /// a LAN handshake can agree on whether a key exists at all.
    pub fn lan_psk_state(conn: &Connection) -> LanPskState {
        match Self::get_lan_server_psk(conn) {
            Ok(Some(v)) if !v.trim().is_empty() => LanPskState::Set(v),
            Ok(_) => LanPskState::Unset,
            Err(_) => LanPskState::Unreadable,
        }
    }

    /// Set the LAN server pre-shared key (transparently encrypted at rest).
    ///
    /// Strength-gated: the passphrase is offline-guessable from a
    /// captured noise-psk-v2 handshake plus the non-secret salt, so a
    /// weak value is refused with [`PlatformError::Validation`] and
    /// nothing is written (a refused rotation keeps the working key).
    /// The rules are the canonical `foundation::lan_passphrase` gate
    /// that `kasirmu-lan` re-exports from its noise module; this crate
    /// cannot depend on `kasirmu-lan` (cycle through `kasirmu-core`),
    /// so both doors call the bottom-tier validator directly.
    ///
    /// An empty or whitespace-only value CLEARS the key: an
    /// unauthenticated LAN is a legitimate operator choice (the bind
    /// guard confines it to loopback), and [`Self::lan_psk_state`]
    /// already classifies a blank stored value as
    /// [`LanPskState::Unset`], so the setter agrees instead of storing
    /// a blank credential. A non-blank value is stored exactly as
    /// given, surrounding space included.
    ///
    /// Reads are not gated: a weak passphrase already on disk keeps
    /// reading back through [`Self::get_lan_server_psk`] so an upgrade
    /// never bricks a store's LAN before the operator rotates it.
    pub fn set_lan_server_psk(conn: &Connection, psk: &str) -> Result<(), PlatformError> {
        if psk.trim().is_empty() {
            Self::remove(conn, keys::LAN_SERVER_PSK)?;
            return Ok(());
        }
        foundation::validate_lan_passphrase(psk).map_err(|e| PlatformError::Validation {
            field: keys::LAN_SERVER_PSK,
            message: e.to_string(),
        })?;
        let encrypted = kasirmu_crypto::encrypt_lan_psk(psk)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::LAN_SERVER_PSK, &encrypted)
    }

    // ── Local API signing secret (secret — encrypted at rest) ────

    /// Get the local REST API's per-install signing secret (transparently
    /// decrypted). `None` when the operator has never enabled the API.
    ///
    /// **This family cannot use [`decrypt_or_fail_closed`], and the reason is
    /// specific.** That helper passes a value through when it fails to decrypt
    /// *and* lacks ciphertext shape — but this family's pre-encryption value, 64
    /// lowercase hex characters, HAS ciphertext shape: hex is valid base64 and
    /// 64 chars decode to 48 bytes, well past the 12 + 16 bar. Gated on that
    /// predicate the fallback would never fire and every existing install would
    /// get an error where its secret used to be, bricking the local API. So the
    /// discriminator is stated **positively** here instead: a value that fails
    /// to decrypt and is exactly the legacy shape is pre-encryption plaintext
    /// and is returned unchanged. A real v2 ciphertext is a 28-char
    /// `kasirmu.v2.<key-id>.` header plus 124 base64url chars, so the two
    /// shapes cannot collide.
    pub fn get_local_api_secret(conn: &Connection) -> Result<Option<String>, PlatformError> {
        let raw = Self::get(conn, keys::LOCAL_API_SECRET)?;
        raw.filter(|s| !s.trim().is_empty())
            .map(|v| {
                let plain = decrypt_local_api_secret_or_legacy(keys::LOCAL_API_SECRET, &v)?;
                opportunistic_rewrap(
                    conn,
                    keys::LOCAL_API_SECRET,
                    kasirmu_crypto::AtRestFamily::LocalApiSecret,
                    &v,
                );
                Ok(plain)
            })
            .transpose()
    }

    /// Set the local REST API's per-install signing secret (transparently
    /// encrypted at rest). C14(a): before this, the secret was written by a bare
    /// `Settings::set`, so it was cleartext in `settings.value` and in every
    /// unfiltered `.db` / `.backup.db` snapshot.
    pub fn set_local_api_secret(conn: &Connection, secret: &str) -> Result<(), PlatformError> {
        let encrypted = kasirmu_crypto::encrypt_local_api_secret(secret)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::LOCAL_API_SECRET, &encrypted)
    }

    /// Re-persist a legacy **plaintext** `local_api.secret` in encrypted form.
    /// Returns `true` when a row was migrated.
    ///
    /// Idempotent, and safe to call on every boot: a row that is already
    /// ciphertext is left untouched (a v2 envelope can never
    /// match the 64-char legacy shape, so the test cannot misfire), a missing
    /// row is a no-op, and a row that is neither shape is left for
    /// [`Self::get_local_api_secret`] to refuse. Without this, C14(a) would only
    /// protect *new* installs — every existing one would keep its cleartext
    /// secret in `settings.value` and in every `.db` / `.backup.db` snapshot
    /// until an operator happened to rotate.
    pub fn migrate_local_api_secret(conn: &Connection) -> Result<bool, PlatformError> {
        let Some(raw) = Self::get(conn, keys::LOCAL_API_SECRET)? else {
            return Ok(false);
        };
        if !is_legacy_local_api_secret_shape(&raw) {
            return Ok(false);
        }
        let encrypted = kasirmu_crypto::encrypt_local_api_secret(&raw)
            .map_err(|e| PlatformError::Internal(e.to_string()))?;
        Self::set(conn, keys::LOCAL_API_SECRET, &encrypted)?;
        Ok(true)
    }
}

// ── Fail-closed decrypt ──────────────────────────────────────────────

/// The crypto crate's public shape discriminator (G5.1), delegated to
/// rather than restated: this file used to carry a private copy of the
/// predicate because none was public, and a copy is exactly what drifts
/// when the envelope changes — under envelope v2 the copy would have
/// called a `kasirmu.v2.…` value "not ciphertext" and
/// [`decrypt_or_fail_closed`] would have handed a tampered or
/// unknown-version envelope back as a credential. The delegated gate
/// covers v1 shape, v2 envelopes, and unknown/malformed envelope
/// versions (fail closed), while a STANDARD-alphabet legacy credential
/// (`+`, `/`, `=`) still reads as never-encrypted (round 34).
fn has_ciphertext_shape(value: &str) -> bool {
    kasirmu_crypto::has_ciphertext_shape(value)
}

/// [`decrypt_or_fail_closed`] plus opportunistic rewrap: when a per-install
/// key is active (durable keyring resolved at boot), a row still sealed
/// under the legacy public-constant derivation — or legacy plaintext — is
/// re-sealed under the install key on first read, so legacy rows do not
/// wait for an operator-run sweep. Best-effort: a failed rewrite never
/// fails the read, and the next read retries.
fn decrypt_and_rewrap(
    conn: &Connection,
    key: &str,
    family: kasirmu_crypto::AtRestFamily,
    value: &str,
    decrypt: impl FnOnce(&str) -> Result<String, kasirmu_crypto::CryptoError>,
) -> Result<String, PlatformError> {
    let plain = decrypt_or_fail_closed(key, value, decrypt)?;
    opportunistic_rewrap(conn, key, family, value);
    Ok(plain)
}

fn opportunistic_rewrap(
    conn: &Connection,
    key: &str,
    family: kasirmu_crypto::AtRestFamily,
    value: &str,
) {
    opportunistic_rewrap_with(
        conn,
        key,
        family,
        value,
        kasirmu_crypto::install_key_derivation_active(),
    );
}

/// [`opportunistic_rewrap`] with the install-key-active flag injected, so
/// tests can drive it without installing a process-global key. Returns
/// whether the row was rewritten.
fn opportunistic_rewrap_with(
    conn: &Connection,
    key: &str,
    family: kasirmu_crypto::AtRestFamily,
    value: &str,
    install_key_active: bool,
) -> bool {
    if !install_key_active {
        return false;
    }
    match kasirmu_crypto::rewrap_resumable(family, value) {
        Ok(kasirmu_crypto::RewrapOutcome::Rewritten(new_value)) => {
            Settings::set(conn, key, &new_value).is_ok()
        }
        _ => false,
    }
}

/// Read one stored credential: decrypt it, pass legacy plaintext through, and
/// fail closed on a value that is ciphertext-shaped but decrypts under no
/// derivation (C1 slice S1.5).
///
/// `decrypt` is the family's reader, which already tries every derivation the
/// install knows (legacy first, then the `OZ_MASTER_KEY` branch). So a failure
/// means the bytes were written by a newer binary with a key this install does
/// not have, or are corrupt — in both cases the value is NOT the secret, and
/// handing it back would put ciphertext where an SMTP client, a sync request or
/// a PostgreSQL connection expects a credential, with no error anywhere.
///
/// Values that are legitimately not ciphertext — an empty string, a value the
/// caller never set, or pre-encryption plaintext such as `sk-sync-legacy:0001`
/// — keep the old behaviour and read back byte for byte. The error names the
/// setting key and never the value.
fn decrypt_or_fail_closed(
    key: &str,
    value: &str,
    decrypt: impl FnOnce(&str) -> Result<String, kasirmu_crypto::CryptoError>,
) -> Result<String, PlatformError> {
    match decrypt(value) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if !has_ciphertext_shape(value) => Ok(value.to_string()),
        Err(_) => Err(PlatformError::Internal(format!(
            "stored setting `{key}` has ciphertext shape but could not be decrypted under any \
             known key derivation — it is corrupt or was written by another install; refusing \
             to return it as a credential"
        ))),
    }
}

/// The pre-encryption shape of `local_api.secret`: exactly 64 lowercase hex
/// characters — 32 CSPRNG bytes, hex-encoded, which is what every shipped
/// build's secret generator produced.
///
/// Stated as a whitelist rather than inferred from [`has_ciphertext_shape`],
/// because that predicate returns **true** for this value: 64 hex chars are
/// valid base64 and decode to 48 bytes. See [`Settings::get_local_api_secret`]
/// for why that inverts the usual fallback.
fn is_legacy_local_api_secret_shape(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Read the local-API secret: decrypt it, pass the **legacy plaintext shape**
/// through, and fail closed on anything else that will not decrypt (C14(a)).
///
/// The family-specific sibling of [`decrypt_or_fail_closed`]. It exists because
/// that helper's gate is inverted for this value — the legacy plaintext IS
/// ciphertext-shaped, so gating on shape would error on every existing install
/// rather than pass the value through. Here the shape that is *explicitly*
/// allowed to be plaintext is named, and everything else that fails to decrypt
/// is still refused.
fn decrypt_local_api_secret_or_legacy(key: &str, value: &str) -> Result<String, PlatformError> {
    match kasirmu_crypto::decrypt_local_api_secret(value) {
        Ok(plaintext) => Ok(plaintext),
        Err(_) if is_legacy_local_api_secret_shape(value) => Ok(value.to_string()),
        Err(_) => Err(PlatformError::Internal(format!(
            "stored setting `{key}` could not be decrypted under any known key derivation and is \
             not the legacy plaintext shape — it is corrupt or was written by another install; \
             refusing to return it as a credential"
        ))),
    }
}

#[cfg(test)]
#[path = "typed_tests.rs"]
mod typed_tests;
