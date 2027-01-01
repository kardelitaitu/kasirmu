//! Email report delivery — SMTP configuration and report email generation.
/*
findings: HTML path escapes all user-controlled cells properly; SMTP password encrypted at rest via kasirmu_crypto with transparent decrypt and documented legacy-plaintext fallback (test-pinned).
next: none | perf: N/A
*/
//!
//! [`crate::email_report::SmtpConfig`] holds the SMTP server connection parameters and is
//! persisted in the `settings` table under key `smtp_config` as JSON
//! (same pattern as [`ReportScheduleConfig`](crate::ReportScheduleConfig)).
//!
//! [`crate::email_report::ReportEmailBuilder`] consumes an [`AnalyticsBundle`]
//! and produces a structured email with HTML and plain-text alternatives
//! suitable for SMTP delivery.

use serde::{Deserialize, Serialize};

use foundation::{Currency, format_minor};

use crate::{AnalyticsBundle, ExportError, SettingsStore};

// ── SMTP Configuration ─────────────────────────────────────────────

/// SMTP server connection parameters for sending report emails.
///
/// Persisted in the `settings` table under key `smtp_config` as JSON.
///
/// # Example
///
/// ```json
/// {
///   "host": "smtp.example.com",
///   "port": 587,
///   "username": null,
///   "password": null,
///   "from": "reports@store.com",
///   "use_tls": true
/// }
/// ```
#[derive(Clone, Serialize, Deserialize)]
pub struct SmtpConfig {
    /// SMTP server hostname.
    pub host: String,
    /// SMTP server port (25, 465, 587, etc.).
    pub port: u16,
    /// Optional SMTP username (for authenticated relays).
    pub username: Option<String>,
    /// Optional SMTP password (for authenticated relays).
    ///
    /// Encrypted at rest by `Store::save_smtp_config` (kasirmu-core) and decrypted
    /// transparently by `Store::get_smtp_config` (kasirmu-core). `None` on a save does
    /// NOT mean "clear it" — it means the masked front-end field was not
    /// modified, so the stored secret is carried over. See
    /// [`merge_smtp_password_json`].
    pub password: Option<String>,
    /// From-address for outgoing emails.
    pub from: String,
    /// Whether to use STARTTLS (true) or plaintext (false).
    /// Port 465 typically uses implicit TLS via lettre's TlsParameters.
    pub use_tls: bool,
}
impl std::fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SmtpConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("from", &self.from)
            .field("use_tls", &self.use_tls)
            .finish()
    }
}

impl Default for SmtpConfig {
    fn default() -> Self {
        Self {
            host: String::default(),
            port: 587,
            username: None,
            password: None,
            from: String::default(),
            use_tls: true,
        }
    }
}

impl SmtpConfig {
    /// Validate the configuration — returns an error message for the
    /// first field that fails validation.
    ///
    /// Parity contract with `build_smtp_transport`, the shared choke
    /// point every sender reaches: a config this accepts must not be
    /// one the builder refuses, or the cloud save door stores it
    /// successfully and the failure only surfaces at send time. The
    /// one deliberate exception is a half credential pair — this also
    /// runs on the pre-merge save blob, where a masked password is
    /// legitimately absent (keep-on-blank), so half a pair passes
    /// here and the builder refuses it on the merged config.
    pub fn validate(&self) -> Result<(), ExportError> {
        let host = self.host.trim();
        if host.is_empty() {
            return Err(ExportError::Validation {
                field: "smtp_host",
                message: "SMTP host must not be empty".into(),
            });
        }
        // Whitespace/control inside the host is a typo the builder
        // refuses; '@' and '/' appear in no hostname and mark a
        // credential-in-URL or scheme shape pasted into the host field.
        if host
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '@' || c == '/')
        {
            return Err(ExportError::Validation {
                field: "smtp_host",
                message: "SMTP host must be a hostname, without whitespace,                           control characters, or URL parts"
                    .into(),
            });
        }
        if self.port == 0 {
            return Err(ExportError::Validation {
                field: "smtp_port",
                message: "SMTP port must be between 1 and 65535".into(),
            });
        }
        if self.from.trim().is_empty() {
            return Err(ExportError::Validation {
                field: "smtp_from",
                message: "From-address must not be empty".into(),
            });
        }
        // Control characters (CR/LF above all) in the from-address are
        // a header-injection shape; lettre refuses them at send time,
        // so refuse them here where the field can be named. Spaces
        // stay allowed: a display-name mailbox is sendable.
        if self.from.chars().any(|c| c.is_control()) {
            return Err(ExportError::Validation {
                field: "smtp_from",
                message: "From-address must not contain control characters".into(),
            });
        }
        // Basic email format check
        if !self.from.contains('@') || !self.from.contains('.') {
            return Err(ExportError::Validation {
                field: "smtp_from",
                message: "From-address must be a valid email".into(),
            });
        }
        // COR-34 at this door too: both credential halves supplied
        // (judged trimmed for blankness, as the builder judges them)
        // over plaintext can never send. Half a pair is the pre-merge
        // masked-field shape and passes — see the parity contract.
        let has_username = self
            .username
            .as_deref()
            .is_some_and(|u| !u.trim().is_empty());
        let has_password = self
            .password
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty());
        if has_username && has_password && !self.use_tls && self.port != 465 {
            return Err(ExportError::Validation {
                field: "smtp_credentials",
                message: "plaintext SMTP cannot be used with credentials —                           set use_tls=true or use the implicit-TLS port 465 (COR-34)"
                    .into(),
            });
        }
        Ok(())
    }
}

/// Settings key used to persist SMTP configuration.
pub const SMTP_CONFIG_SETTINGS_KEY: &str = "smtp_config";
/// Server-side keep-on-blank merge for a raw `smtp_config` JSON write.
///
/// `smtp_config` sits on the credential deny list
/// (`platform_core::settings::keys::SECRET_KEY_DENY_LIST`), so the email-report
/// card can never read the stored blob back: `get_setting_scoped` refuses the
/// whole key, the form renders empty fields, and the save posts a blob whose
/// optional fields are `null`. Without this merge that write blanks the stored
/// secret and mail silently stops sending — and it blanked the stored
/// account too, which is the same failure one field over: a relay password
/// with no username authenticates as nobody.
///
/// So the rule covers EVERY optional field of [`SmtpConfig`], and it is
/// derived rather than enumerated. `SmtpConfig` declares no serde defaults, so
/// a required field cannot be absent or `null` in a blob that has just
/// deserialized into it — which means "absent or null after a successful
/// parse" IS the optional set, read off the struct by `optional_smtp_fields`.
/// No per-field list lives here, and an `Option` added to the struct tomorrow
/// is preserved by this code with no edit — the class of silent gap this
/// file has been chasing all week.
///
/// Per field the rule is the one the sync credentials already use
/// (`crates/kasirmu-bridge/src/sync.rs:137-142` for the API key, `:172-178` for the PG
/// settings): ABSENT or `null` means "the masked field was not modified", so
/// the stored value is carried over verbatim; a genuinely supplied value
/// replaces it; an explicit empty string clears it — keep-on-blank is not
/// keep-forever. Exactly one field carries a different policy, and it is not a
/// keep-on-blank difference: `password` is encrypted at rest, so a supplied one
/// is replaced by its ciphertext. That is the only per-field branch in the
/// body, it is numbered (2), and it reads the REQUEST rather than the merged
/// blob so a carried-over secret is never re-encrypted.
///
/// The carried-over value is copied AS STORED (ciphertext or legacy plaintext)
/// and is never decrypted, so preserving a secret cannot fail closed on a
/// corrupt one. A newly supplied password is encrypted at rest; the F-029
/// fail-closed rule still applies.
///
/// `incoming` is the JSON the caller wants persisted; `stored` is the raw value
/// currently in the settings table. An unparseable `incoming` is an error; an
/// unparseable `stored` is treated as nothing to preserve, since a blob that
/// cannot be read holds no recoverable secret.
pub fn merge_smtp_password_json(
    incoming: &str,
    stored: Option<&str>,
) -> Result<String, ExportError> {
    let config: SmtpConfig = serde_json::from_str(incoming)
        .map_err(|e| ExportError::Internal(format!("failed to deserialize SMTP config: {e}")))?;
    // The same bytes read a second time as what the caller SUPPLIED, which is
    // not the same question as what the struct holds after deserialising:
    // an absent key and a `null` key both become `None` in `config`, and only
    // the raw view can tell "not sent" from "sent as empty".
    let requested: serde_json::Value = serde_json::from_str(incoming)
        .map_err(|e| ExportError::Internal(format!("failed to deserialize SMTP config: {e}")))?;
    let stored_blob: Option<serde_json::Value> =
        stored.and_then(|raw| serde_json::from_str(raw).ok());

    let mut merged = serde_json::to_value(&config)
        .map_err(|e| ExportError::Internal(format!("failed to serialize SMTP config: {e}")))?;
    let Some(fields) = merged.as_object_mut() else {
        return Err(ExportError::Internal(
            "SMTP config did not serialize to an object".to_string(),
        ));
    };

    // (1) keep-on-blank, for the WHOLE optional set — see the doc comment.
    for field in optional_smtp_fields() {
        let Some(slot) = fields.get_mut(field.as_str()) else {
            continue;
        };
        match requested.get(&field) {
            // Not sent, or sent as null: carry the stored value forward
            // exactly as stored. Nothing worth carrying means the field is
            // null, not the empty string.
            None | Some(serde_json::Value::Null) => {
                *slot = stored_blob
                    .as_ref()
                    .and_then(|s| s.get(&field))
                    .and_then(carriable_value)
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
            }
            // Sent blank (empty or whitespace-only): the documented
            // clear. A blank credential is no credential — the same
            // reading `smtp_password_configured` and the transport
            // builder already give it — so it clears rather than
            // replacing the stored value with spaces.
            Some(serde_json::Value::String(s)) if s.trim().is_empty() => {
                *slot = serde_json::Value::Null;
            }
            // Sent with a value: `slot` already holds it, canonically.
            Some(_) => {}
        }
    }

    // (2) The one per-field policy, and it is not a keep-on-blank rule:
    // `password` is encrypted at rest, so a SUPPLIED password is replaced by
    // its ciphertext. It reads `requested`, never `merged`, and runs after the
    // carry loop, so a value that was only carried over is never re-encrypted
    // (F-029 fail-closed: an encrypt failure is an error, never plaintext).
    if let Some(serde_json::Value::String(pwd)) = requested.get("password")
        && !pwd.trim().is_empty()
    {
        let encrypted = kasirmu_crypto::encrypt_smtp_at_rest(pwd)
            .map_err(|e| ExportError::Internal(format!("failed to encrypt SMTP password: {e}")))?;
        fields.insert("password".to_string(), serde_json::Value::String(encrypted));
    }

    serde_json::to_string(&merged)
        .map_err(|e| ExportError::Internal(format!("failed to serialize SMTP config: {e}")))
}

/// The optional fields of [`SmtpConfig`], read off the struct instead of
/// listed: [`SmtpConfig::default`] puts `None` in every optional field and a
/// real value in every required one, so the keys that serialise to `null` in
/// the default blob ARE the optional set. A field added to the struct joins
/// this set with no edit anywhere below, which is the point — the
/// password-only version of the merge left `username` behind, and the next
/// `Option` would have been left behind too, silently.
///
/// The one assumption is the convention the struct already follows: an
/// `Option` field defaults to `None`. An optional field that defaulted to
/// `Some(..)` would read as required here, and the merge would not preserve
/// it. `SmtpConfig::default` is the place to check if that ever changes.
fn optional_smtp_fields() -> Vec<String> {
    serde_json::to_value(SmtpConfig::default())
        .ok()
        .and_then(|v| {
            v.as_object().map(|map| {
                map.iter()
                    .filter(|(_, val)| val.is_null())
                    .map(|(key, _)| key.clone())
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// A stored value worth carrying forward: a non-blank string. `null`,
/// the empty string, and a whitespace-only string preserve nothing — a
/// blank credential is no credential, and carrying one forward poisons
/// every later null save with a pair the sender reads as half-set while
/// the configured-boolean reads as unset. Any other JSON type cannot be
/// read back into the `Option<String>` field it would land in — the
/// generic settings setter stores blobs verbatim, so a stored
/// `"username": 12345` is reachable, and carrying it forward would
/// persist a merged blob that no longer deserializes at all. Dropping
/// only the ill-typed field keeps a recoverable secret in the same blob
/// preserved. (If a future optional field is not a string, this is the
/// second place to revisit, next to the default-`None` assumption in
/// `optional_smtp_fields`.)
fn carriable_value(value: &serde_json::Value) -> Option<&serde_json::Value> {
    match value {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(value),
        _ => None,
    }
}

/// The raw `password` field of a stored `smtp_config` blob, exactly as stored.
///
/// Deliberately NOT decrypted: [`merge_smtp_password_json`] carries the value
/// forward untouched, and `Store::smtp_password_configured` (kasirmu-core) reduces it to a
/// boolean so the secret itself never leaves the backend.
fn stored_password_field(raw: &str) -> Option<String> {
    serde_json::from_str::<serde_json::Value>(raw)
        .ok()
        .and_then(|v| {
            v.get("password")
                .and_then(|p| p.as_str())
                .map(str::to_owned)
        })
        .filter(|p| !p.trim().is_empty())
}

/// Save the SMTP config to the settings table.
///
/// The password field is encrypted at rest before serialization
/// so that casual database inspection does not reveal it.
/// Decryption happens transparently in [`get_smtp_config`].
///
/// F-029: encryption fails closed — an encrypt failure returns an
/// error instead of storing the plaintext password.
///
/// Keep-on-blank: a `None` password on a save means "the masked field was
/// not modified", so the stored secret is carried over rather than
/// overwritten with null. See [`merge_smtp_password_json`].
pub fn save_smtp_config<S: SettingsStore>(store: &S, config: &SmtpConfig) -> Result<(), S::Error> {
    let incoming = serde_json::to_string(config)
        .map_err(|e| ExportError::Internal(format!("failed to serialize SMTP config: {e}")))?;
    save_smtp_config_json(store, &incoming)
}

/// Save an SMTP config given as raw JSON, applying the keep-on-blank
/// merge against whatever is stored under [`SMTP_CONFIG_SETTINGS_KEY`].
///
/// This is the entry point for callers that hold the serialized blob rather
/// than a [`SmtpConfig`] — notably any generic settings-write surface the
/// email-report card posts through. Routing those writes here instead of
/// straight into `set_setting` is what stops a save that omits the
/// password from destroying it.
pub fn save_smtp_config_json<S: SettingsStore>(store: &S, incoming: &str) -> Result<(), S::Error> {
    let stored = store.get_setting(SMTP_CONFIG_SETTINGS_KEY)?;
    let json = merge_smtp_password_json(incoming, stored.as_deref())?;
    store.set_setting(SMTP_CONFIG_SETTINGS_KEY, &json)
}

/// Merge an incoming `smtp_config` blob with the stored one and return the
/// JSON that should actually be persisted, WITHOUT writing it.
///
/// This is the seam the generic settings-write surface needs. Both shells
/// own that write through `Settings::set_tracked`, which also records the
/// ADR #22 delta, so neither can call [`save_smtp_config_json`]
/// without losing the delta. Asking here and writing themselves keeps both
/// halves: the keep-on-blank merge AND the tracked write.
///
/// Lenient by design, unlike [`save_smtp_config_json`]: a value that
/// is not a [`SmtpConfig`] blob at all is passed through unchanged rather
/// than rejected. The generic setter has never required this key to hold
/// parseable JSON, and making it do so would turn a data-loss fix into a
/// write-path contract change for every other caller of the key. The warn
/// names the shape, never the value.
pub fn merged_smtp_password_json<S: SettingsStore>(
    store: &S,
    incoming: &str,
) -> Result<String, S::Error> {
    if serde_json::from_str::<SmtpConfig>(incoming).is_err() {
        tracing::warn!(
            "smtp_config write is not a SmtpConfig blob — stored verbatim, no keep-on-blank merge"
        );
        return Ok(incoming.to_string());
    }
    let stored = store.get_setting(SMTP_CONFIG_SETTINGS_KEY)?;
    Ok(merge_smtp_password_json(incoming, stored.as_deref())?)
}

/// Whether an SMTP password is stored — a boolean, never the secret.
///
/// The email-report card cannot answer this by reading the key back:
/// `smtp_config` is deny-listed against the raw `get_setting` IPC surface,
/// so the read refuses the whole blob. This is the read-back such a surface
/// may expose instead, the same shape `gateway_status` uses for
/// `stripe.api_key` (`crates/kasirmu-bridge/src/settings.rs:480-488`) and
/// `SyncSettingsDto` uses for `has_api_key` (`crates/kasirmu-bridge/src/sync.rs:96`).
pub fn smtp_password_configured<S: SettingsStore>(store: &S) -> Result<bool, S::Error> {
    Ok(store
        .get_setting(SMTP_CONFIG_SETTINGS_KEY)?
        .as_deref()
        .and_then(stored_password_field)
        .is_some())
}

/// Load the SMTP config from the settings table.
///
/// The password field is transparently decrypted if it was
/// encrypted at rest. Legacy plaintext passwords are returned
/// as-is (backward compatible); tampered ciphertext fails closed
/// with an error (F-029).
/// Returns `None` if no config has been saved yet.
pub fn get_smtp_config<S: SettingsStore>(store: &S) -> Result<Option<SmtpConfig>, S::Error> {
    let Some(raw) = store.get_setting(SMTP_CONFIG_SETTINGS_KEY)? else {
        return Ok(None);
    };
    let mut config: SmtpConfig = serde_json::from_str(&raw)
        .map_err(|e| ExportError::Internal(format!("failed to deserialize SMTP config: {e}")))?;
    // Blank credentials read absent at this door too, matching
    // `smtp_password_configured`: a whitespace-only username/password
    // (legacy plaintext, or ciphertext of blanks written before the
    // merge learned to clear them) is no credential. Padded real
    // values pass through verbatim — the foundation identity seam
    // judges blankness only, its trimmed value is never substituted.
    if foundation::identity::trimmed_identity_ref(config.username.as_deref()).is_none() {
        config.username = None;
    }
    if foundation::identity::trimmed_identity_ref(config.password.as_deref()).is_some() {
        let pwd = config.password.as_deref().unwrap_or_default();
        config.password = Some(kasirmu_crypto::decrypt_smtp_at_rest(pwd).map_err(|e| {
            ExportError::Internal(format!("stored SMTP password failed authentication: {e}"))
        })?)
        .filter(|p| foundation::identity::trimmed_identity_ref(Some(p)).is_some());
    } else {
        config.password = None;
    }
    Ok(Some(config))
}

// ── Report Email Builder ────────────────────────────────────────────

/// Built email with HTML and plain-text alternatives.
#[derive(Debug, Clone)]
pub struct ReportEmail {
    /// Subject line for the email.
    pub subject: String,
    /// HTML body (rich tables, styling).
    pub html_body: String,
    /// Plain-text fallback body.
    pub text_body: String,
}

/// Generates structured report emails from analytics bundles.
pub struct ReportEmailBuilder;

impl ReportEmailBuilder {
    /// Build a report email from the analytics bundle.
    ///
    /// The subject includes the date range and store name. The body
    /// contains summary tables for all populated report types, rendered
    /// as both HTML and plain-text.
    pub fn build(bundle: &AnalyticsBundle, store_name: &str, date_label: &str) -> ReportEmail {
        let subject = format!("kasir.mu Report — {store_name} ({date_label})");

        let html_body = Self::render_html(bundle, store_name, date_label);
        let text_body = Self::render_text(bundle, store_name, date_label);

        ReportEmail {
            subject,
            html_body,
            text_body,
        }
    }

    /// Render the analytics bundle as an HTML email body.
    fn render_html(bundle: &AnalyticsBundle, store_name: &str, date_label: &str) -> String {
        let mut sections = String::default();

        // Daily Revenue
        if !bundle.daily_revenue.is_empty() {
            sections.push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Daily Revenue</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#f0f4f8;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">Date</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Total</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Sales</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.daily_revenue {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;font-variant-numeric:tabular-nums;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.date),
                    format_amount_html(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Weekly Revenue
        if !bundle.weekly_revenue.is_empty() {
            sections.push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Weekly Revenue</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#f0f4f8;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">Week Starting</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Total</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Sales</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.weekly_revenue {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;font-variant-numeric:tabular-nums;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.week_start),
                    format_amount_html(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Monthly Revenue
        if !bundle.monthly_revenue.is_empty() {
            sections.push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Monthly Revenue</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#f0f4f8;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">Month</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Total</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Sales</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.monthly_revenue {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;font-variant-numeric:tabular-nums;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.month),
                    format_amount_html(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Top Products
        if !bundle.top_products.is_empty() {
            sections.push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Top Products</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#f0f4f8;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">SKU</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">Name</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Qty</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Revenue</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Gross Profit</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Margin</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.top_products {
                let margin = format!("{:.1}%", row.gross_margin_percent);
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;font-family:monospace;">{}</td><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;font-variant-numeric:tabular-nums;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;font-variant-numeric:tabular-nums;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.sku),
                    html_escape(&row.name),
                    row.total_qty,
                    format_amount_html(row.total_minor, &row.currency),
                    format_amount_html(row.gross_profit_minor, &row.currency),
                    margin,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Category Breakdown
        if !bundle.category_breakdown.is_empty() {
            sections
                .push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Category Breakdown</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#f0f4f8;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #d1d5db;font-size:13px;">Category</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">Revenue</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #d1d5db;font-size:13px;">%</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.category_breakdown {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #e5e7eb;font-size:13px;">{:.1}%</td></tr>"#,
                    html_escape(&row.category_name),
                    format_amount_html(row.total_minor, &row.currency),
                    row.percentage,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Low Stock Alerts
        if !bundle.low_stock_alerts.is_empty() {
            sections
                .push_str(r#"<h3 style="margin-top:24px;color:#991b1b;">⚠️ Low Stock Alerts</h3>"#);
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#fef2f2;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #fecaca;font-size:13px;">Product</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #fecaca;font-size:13px;">Stock</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #fecaca;font-size:13px;">Threshold</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.low_stock_alerts {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #fecaca;font-size:13px;">{} — {}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #fecaca;font-size:13px;font-weight:600;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #fecaca;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.sku),
                    html_escape(&row.name),
                    row.current_qty,
                    row.threshold,
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Active Stock Alerts — the second section governed by the
        // low_stock_alerts checkbox (filter_analytics_bundle clears both);
        // without this block a checked section never reached the recipient.
        if !bundle.active_stock_alerts.is_empty() {
            sections.push_str(
                r#"<h3 style="margin-top:24px;color:#991b1b;">⚠️ Active Stock Alerts</h3>"#,
            );
            sections.push_str(
                r#"<table style="width:100%;border-collapse:collapse;margin-bottom:16px;">"#,
            );
            sections.push_str(r#"<thead><tr style="background:#fef2f2;">"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #fecaca;font-size:13px;">Product</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #fecaca;font-size:13px;">Stock</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:right;border-bottom:2px solid #fecaca;font-size:13px;">Threshold</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #fecaca;font-size:13px;">Status</th>"#);
            sections.push_str(r#"<th style="padding:8px 12px;text-align:left;border-bottom:2px solid #fecaca;font-size:13px;">Triggered</th>"#);
            sections.push_str(r"</tr></thead><tbody>");
            for row in &bundle.active_stock_alerts {
                sections.push_str(&format!(
                    r#"<tr><td style="padding:6px 12px;border-bottom:1px solid #fecaca;font-size:13px;">{} — {}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #fecaca;font-size:13px;font-weight:600;">{}</td><td style="padding:6px 12px;text-align:right;border-bottom:1px solid #fecaca;font-size:13px;">{}</td><td style="padding:6px 12px;border-bottom:1px solid #fecaca;font-size:13px;">{}</td><td style="padding:6px 12px;border-bottom:1px solid #fecaca;font-size:13px;">{}</td></tr>"#,
                    html_escape(&row.product_sku),
                    html_escape(&row.product_name),
                    row.current_qty,
                    row.threshold,
                    html_escape(&row.status),
                    html_escape(&row.triggered_at),
                ));
            }
            sections.push_str(r"</tbody></table>");
        }

        // Hourly Heatmap (compact summary)
        if !bundle.hourly_heatmap.is_empty() {
            sections.push_str(r#"<h3 style="margin-top:24px;color:#1a1a2e;">Hourly Activity</h3>"#);
            sections.push_str(r#"<p style="font-size:13px;color:#6b7280;">"#);
            if let Some((day_of_week, hour, sale_count)) = peak_hourly_cell(bundle) {
                sections.push_str(&format!(
                    "Peak hour: Day {day_of_week} at {hour:02}:00 — {sale_count} sales",
                ));
            }
            sections.push_str(r"</p>");
        }

        let html = format!(
            r#"<!DOCTYPE html>
<html lang="en">
<head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"></head>
<body style="margin:0;padding:0;background:#f8fafc;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;">
<table width="100%" cellpadding="0" cellspacing="0"><tr><td align="center" style="padding:24px 16px;">
<table width="640" cellpadding="0" cellspacing="0" style="background:#ffffff;border-radius:8px;box-shadow:0 1px 3px rgba(0,0,0,0.1);">
<tr><td style="padding:32px 32px 0 32px;">
<h1 style="margin:0;font-size:22px;font-weight:700;color:#1a1a2e;">kasir.mu Report</h1>
<p style="margin:4px 0 0 0;font-size:14px;color:#6b7280;">{} &mdash; {}</p>
<hr style="border:none;border-top:1px solid #e5e7eb;margin:20px 0;">
</td></tr>
<tr><td style="padding:0 32px;">
{}
</td></tr>
<tr><td style="padding:20px 32px 32px 32px;">
<hr style="border:none;border-top:1px solid #e5e7eb;margin:0 0 16px 0;">
<p style="margin:0;font-size:12px;color:#9ca3af;text-align:center;">
Generated by kasir.mu v{}
</p>
</td></tr>
</table>
</td></tr></table>
</body>
</html>"#,
            html_escape(store_name),
            html_escape(date_label),
            sections,
            html_escape(env!("CARGO_PKG_VERSION")),
        );

        html
    }

    /// Render the analytics bundle as a plain-text email body.
    fn render_text(bundle: &AnalyticsBundle, store_name: &str, date_label: &str) -> String {
        let mut text = String::default();
        text.push_str(&format!("kasir.mu Report — {store_name} ({date_label})\n"));
        text.push_str(&"=".repeat(60));
        text.push('\n');

        // Daily Revenue
        if !bundle.daily_revenue.is_empty() {
            text.push_str("\nDAILY REVENUE\n");
            text.push_str("-------------\n");
            text.push_str(&format!("{:<14} {:>12} {:>6}\n", "Date", "Amount", "Sales"));
            for row in &bundle.daily_revenue {
                text.push_str(&format!(
                    "{:<14} {:>12} {:>6}\n",
                    row.date,
                    format_amount(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
        }

        // Weekly Revenue
        if !bundle.weekly_revenue.is_empty() {
            text.push_str("\nWEEKLY REVENUE\n");
            text.push_str("--------------\n");
            text.push_str(&format!(
                "{:<14} {:>12} {:>6}\n",
                "Period", "Amount", "Sales"
            ));
            for row in &bundle.weekly_revenue {
                text.push_str(&format!(
                    "{:<14} {:>12} {:>6}\n",
                    row.week_start,
                    format_amount(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
        }

        // Monthly Revenue
        if !bundle.monthly_revenue.is_empty() {
            text.push_str("\nMONTHLY REVENUE\n");
            text.push_str("--------------\n");
            text.push_str(&format!(
                "{:<14} {:>12} {:>6}\n",
                "Period", "Amount", "Sales"
            ));
            for row in &bundle.monthly_revenue {
                text.push_str(&format!(
                    "{:<14} {:>12} {:>6}\n",
                    row.month,
                    format_amount(row.total_minor, &row.currency),
                    row.sale_count,
                ));
            }
        }

        // Top Products
        if !bundle.top_products.is_empty() {
            text.push_str("\nTOP PRODUCTS\n");
            text.push_str("------------\n");
            text.push_str(&format!(
                "{:<10} {:<22} {:>5} {:>12} {:>12} {:>7}\n",
                "SKU", "Name", "Qty", "Revenue", "Gross Profit", "Margin"
            ));
            for row in &bundle.top_products {
                let name = if row.name.len() > 22 {
                    // COR-36: truncate at byte 21 (fits the 22-char column) but
                    // step back to a char boundary — the old &row.name[..21]
                    // byte slice panicked on multi-byte UTF-8.
                    let mut cut = 21.min(row.name.len());
                    while cut > 0 && !row.name.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    format!("{}…", &row.name[..cut])
                } else {
                    row.name.clone()
                };
                let margin = format!("{:.1}%", row.gross_margin_percent);
                text.push_str(&format!(
                    "{:<10} {:<22} {:>5} {:>12} {:>12} {:>7}\n",
                    row.sku,
                    name,
                    row.total_qty,
                    format_amount(row.total_minor, &row.currency),
                    format_amount(row.gross_profit_minor, &row.currency),
                    margin,
                ));
            }
        }

        // Category Breakdown
        if !bundle.category_breakdown.is_empty() {
            text.push_str("\nCATEGORY BREAKDOWN\n");
            text.push_str("------------------\n");
            text.push_str(&format!(
                "{:<24} {:>12} {:>8}\n",
                "Category", "Revenue", "%"
            ));
            for row in &bundle.category_breakdown {
                text.push_str(&format!(
                    "{:<24} {:>12} {:>7.1}%\n",
                    row.category_name,
                    format_amount(row.total_minor, &row.currency),
                    row.percentage,
                ));
            }
        }

        // Low Stock Alerts
        if !bundle.low_stock_alerts.is_empty() {
            text.push_str("\n⚠️ LOW STOCK ALERTS\n");
            text.push_str("-------------------\n");
            for row in &bundle.low_stock_alerts {
                text.push_str(&format!(
                    "  {} — {}: {} in stock (threshold: {})\n",
                    row.sku, row.name, row.current_qty, row.threshold,
                ));
            }
        }

        // Active Stock Alerts (see render_html: second section under the
        // low_stock_alerts checkbox)
        if !bundle.active_stock_alerts.is_empty() {
            text.push_str("\n⚠️ ACTIVE STOCK ALERTS\n");
            text.push_str("----------------------\n");
            for row in &bundle.active_stock_alerts {
                text.push_str(&format!(
                    "  {} — {}: {} in stock (threshold: {}, status: {}, triggered: {})\n",
                    row.product_sku,
                    row.product_name,
                    row.current_qty,
                    row.threshold,
                    row.status,
                    row.triggered_at,
                ));
            }
        }

        // Hourly Heatmap summary
        if !bundle.hourly_heatmap.is_empty() {
            text.push_str("\nHOURLY ACTIVITY\n");
            text.push_str("---------------\n");
            if let Some((day_of_week, hour, sale_count)) = peak_hourly_cell(bundle) {
                text.push_str(&format!(
                    "Peak: Day {day_of_week} at {hour:02}:00 — {sale_count} sales\n",
                ));
            }
        }

        text.push_str(&format!(
            "\n\n---\nGenerated by kasir.mu v{}\n",
            env!("CARGO_PKG_VERSION"),
        ));

        text
    }
}

/// The busiest (day, hour) cell as `(day_of_week, hour, sale_count)`.
///
/// REP-06 split `hourly_heatmap` into one row per cell AND currency,
/// so a cell's sale count is the sum of its currency rows — the
/// largest single row understates a multi-currency cell and can name
/// the wrong peak hour entirely (the dashboard heatmap already
/// aggregates its cells this way; the email summary was the twin
/// that did not). Ties resolve to the earliest day, then hour, so
/// the answer does not depend on row order.
fn peak_hourly_cell(bundle: &AnalyticsBundle) -> Option<(i64, i64, i64)> {
    let mut cells: std::collections::BTreeMap<(i64, i64), i64> = std::collections::BTreeMap::new();
    for row in &bundle.hourly_heatmap {
        let count = cells.entry((row.day_of_week, row.hour)).or_default();
        *count = count.saturating_add(row.sale_count);
    }
    cells
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
        .map(|((day_of_week, hour), sale_count)| (day_of_week, hour, sale_count))
}

/// Minimal HTML-escape for a string.
fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Format a minor-unit amount into a human-readable string.
///
/// Uses the currency's ISO-4217 minor-unit exponent (e.g. IDR renders
/// whole Rupiah, USD renders cents) instead of a hardcoded /100, then appends
/// the code so a multi-currency report cannot show two unlabelled numbers.
///
/// EML-CUR-01: every report row carries its own `currency` (REP-06 made the
/// revenue, top-product and category rows per currency), so callers must pass
/// `row.currency`. The empty-code branch below only exists for a defensive
/// call site: passing `""` silently formats a zero-exponent currency as USD
/// and reports 1_500_000 rupiah as `15000.00`.
fn format_amount(minor: i64, currency: &str) -> String {
    // Fall back to USD's exponent (2) if the code doesn't parse.
    let cur = currency.parse::<Currency>().unwrap_or(Currency(*b"USD"));
    if currency.is_empty() {
        format_minor(minor, cur)
    } else {
        format!("{} {}", format_minor(minor, cur), currency)
    }
}

/// [`format_amount`] for the HTML body: the currency label is
/// user-controlled text (unconstrained TEXT columns; import/sync can
/// carry an unparseable value in), so the rendered amount is escaped
/// like every other string cell in `render_html`. The plain-text twin
/// keeps the label verbatim — it is not HTML.
fn format_amount_html(minor: i64, currency: &str) -> String {
    html_escape(&format_amount(minor, currency))
}

#[cfg(test)]
#[path = "email_report_tests.rs"]
mod tests;
