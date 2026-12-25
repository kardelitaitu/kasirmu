/*
last audited 25-12-26 by lead (cli settings lane)
crate: kasirmu-cli | status: SAFE | lint: CLEAN
findings: operator surface over the settings table with a deliberate ALLOW-LIST (plan D3). Editable keys are store.name, store.address, store.tax_id, currency.default, store.branch, store.logo and receipt.footer; any other key is refused as a validation error instead of creating typo rows. Credential and device-bound keys (platform-core is_non_exportable_setting_key) are never writable here and are redacted in `list`; `get` refuses them and points at credential-deltas. Values are trimmed only where the domain does (store.name); currency.default is upper-cased and must be three ASCII letters.
next: none | perf: N/A
*/
//! Settings commands: list, get and guarded set.
//!
//! `list` reads the whole table but redacts credential and device-bound keys;
//! `get` refuses to read them; `set` writes only the keys in [`EDITABLE_KEYS`]
//! and validates the value before touching the store.

use anyhow::{Context, Result};

use kasirmu_core::db::Store;
use kasirmu_core::settings::{Settings, keys};

use crate::cli::{SettingsAction, SettingsArgs};
use crate::error::CliError;

/// Keys an operator may change from the CLI.
///
/// Deliberately a list, not a pattern: the settings table is free-form TEXT,
/// so an allow-any-key `set` turns a typo into a row nothing ever reads. Add a
/// key here only with the code that consumes it.
pub(crate) const EDITABLE_KEYS: &[&str] = &[
    keys::STORE_NAME,
    keys::STORE_ADDRESS,
    keys::STORE_TAX_ID,
    keys::DEFAULT_CURRENCY,
    keys::STORE_BRANCH,
    keys::STORE_LOGO,
    keys::RECEIPT_FOOTER,
];

/// The JSON shape of one setting row.
#[derive(serde::Serialize)]
pub(crate) struct SettingJson<'a> {
    pub(crate) key: &'a str,
    pub(crate) value: Option<&'a str>,
    pub(crate) redacted: bool,
}

impl<'a> SettingJson<'a> {
    fn row(key: &'a str, value: &'a str) -> Self {
        let redacted = keys::is_non_exportable_setting_key(key);
        Self {
            key,
            value: if redacted { None } else { Some(value) },
            redacted,
        }
    }
}

/// Dispatch a settings subcommand.
pub(crate) fn run_settings(store: &Store<'_>, args: SettingsArgs) -> Result<()> {
    match args.action {
        SettingsAction::List => run_list(store),
        SettingsAction::Get { key } => run_get(store, &key),
        SettingsAction::Set { key, value } => run_set(store, &key, &value),
    }
}

/// Print every setting, with credential values redacted.
pub(crate) fn run_list(store: &Store<'_>) -> Result<()> {
    let mut rows = Settings::load_all(store.conn()).context("loading settings")?;
    rows.sort_by(|a, b| a.0.cmp(&b.0));

    if crate::output::is_json() {
        let rows: Vec<SettingJson<'_>> = rows
            .iter()
            .map(|(key, value)| SettingJson::row(key, value))
            .collect();
        crate::output::json(&rows)?;
        return Ok(());
    }

    if rows.is_empty() {
        println!("No settings found.");
        return Ok(());
    }
    for (key, value) in rows {
        let shown = if keys::is_non_exportable_setting_key(&key) {
            "<redacted>"
        } else {
            &value
        };
        println!("{key} = {shown}");
    }
    Ok(())
}

/// Print one setting.
pub(crate) fn run_get(store: &Store<'_>, key: &str) -> Result<()> {
    let key = key.trim();
    if keys::is_non_exportable_setting_key(key) {
        return Err(CliError::Validation {
            field: "key",
            message: format!(
                "credential or device-bound setting '{key}' is not readable here; use `kasir credential-deltas` for credential rows"
            ),
        }
        .into());
    }
    let value = Settings::get(store.conn(), key)
        .context("reading setting")?
        .ok_or_else(|| CliError::not_found("setting", key))?;

    if crate::output::is_json() {
        crate::output::json(&SettingJson::row(key, &value))?;
        return Ok(());
    }
    println!("{key} = {value}");
    Ok(())
}

/// Write one setting after checking the allow-list and validating the value.
pub(crate) fn run_set(store: &Store<'_>, key: &str, value: &str) -> Result<()> {
    let key = key.trim();
    let value = validate_setting(key, value)?;

    Settings::set(store.conn(), key, &value).context("writing setting")?;

    if crate::output::mutation(serde_json::json!({
        "ok": true,
        "key": key,
        "value": value,
    }))? {
        return Ok(());
    }
    println!("Updated setting: {key}");
    Ok(())
}

/// Validate an editable key/value pair, returning the value to store.
///
/// Public within the crate so the tests can pin the exact refusals without a
/// store; the write path is the only caller.
pub(crate) fn validate_setting(key: &str, value: &str) -> Result<String> {
    if keys::is_non_exportable_setting_key(key) {
        return Err(CliError::Validation {
            field: "key",
            message: format!(
                "credential or device-bound setting '{key}' is not settable from the CLI; use `kasir credential-deltas`/`kasir rekey` for the lanes that own it"
            ),
        }
        .into());
    }
    if !EDITABLE_KEYS.contains(&key) {
        return Err(CliError::Validation {
            field: "key",
            message: format!(
                "unsupported setting '{key}'; editable keys: {}",
                EDITABLE_KEYS.join(", ")
            ),
        }
        .into());
    }
    match key {
        keys::STORE_NAME => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err(CliError::Validation {
                    field: "value",
                    message: "store.name must not be empty".into(),
                }
                .into());
            }
            Ok(trimmed.to_string())
        }
        keys::DEFAULT_CURRENCY => {
            let code = value.trim();
            if code.len() != 3 || !code.chars().all(|c| c.is_ascii_alphabetic()) {
                return Err(CliError::Validation {
                    field: "value",
                    message: format!(
                        "currency.default must be a three-letter ISO code, got '{code}'"
                    ),
                }
                .into());
            }
            // `set_default_currency` stores the upper-case spelling; match it.
            Ok(code.to_ascii_uppercase())
        }
        _ => Ok(value.trim().to_string()),
    }
}
