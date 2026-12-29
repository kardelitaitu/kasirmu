//! Cloud-sync wire types and pure settings logic: the sync/PG settings
//! DTOs and argument sets, their validation and write-plan
//! normalisation, the probe-URL resolution, the pull-consent gate, and
//! the sync-conflict DTOs with their path-encoding and HTTP-outcome
//! judgements.
//!
//! Moved from kasirmu-bridge (`sync.rs`, which keeps the session-gated
//! doors, the database-backed persistence bodies and re-exports at the
//! old paths) in the bridge-size extraction: everything here is
//! value-level logic with no database, bridge-context or shell types.
//! Refusals travel as [`SyncSettingsError`], whose single `Invalid` arm
//! the bridge maps onto the same-named `BridgeError` variant, so the
//! wire shape is unchanged. The transport URL parser (`reqwest::Url`)
//! stays in the bridge — a network crate does not enter this tier —
//! and its verdict arrives as the `parsed_usable` argument; the
//! judgement over that verdict, and every refusal message, lives here.

use serde::{Deserialize, Serialize};

use crate::identity::{trimmed_identity, trimmed_identity_ref};

/// A sync-settings refusal. Every refusal the moved helpers produce is
/// a caller-named value the policy rejects, so one `Invalid` arm
/// carries them all; the bridge maps it onto `BridgeError::Invalid`
/// with the message byte-for-byte.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncSettingsError {
    /// Invalid request/argument: the named sync setting is refused.
    #[error("invalid request: {0}")]
    Invalid(String),
}

/// Get the current sync configuration settings.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncSettingsDto {
    /// Server Url.
    pub server_url: Option<String>,
    /// Has Api Key.
    pub has_api_key: bool,
    /// Enabled.
    pub enabled: bool,
    /// The origin the app actually resolves to (ADR #55): the environment
    /// override, an attested pin, or the canonical compiled origin.
    pub resolved_origin: String,
    /// Which tier supplied `resolved_origin` — `env-override`, `pinned`, `main`,
    /// `fallback` or `debug-local`. Carried so the settings surface can say *why*
    /// an origin won: a silent fallback is otherwise indistinguishable from
    /// misconfiguration.
    pub resolved_origin_source: String,
}

/// Build the sync-settings DTO from the stored rows: a blank stored
/// URL reads as unconfigured (`None`), and the API key is reduced to
/// its presence — the secret itself never reaches the front-end.
pub fn sync_settings_dto(
    server_url: Option<String>,
    api_key: Option<String>,
    enabled: bool,
    resolved_origin: String,
    resolved_origin_source: String,
) -> SyncSettingsDto {
    SyncSettingsDto {
        server_url: trimmed_identity(server_url),
        has_api_key: trimmed_identity_ref(api_key.as_deref()).is_some(),
        enabled,
        resolved_origin,
        resolved_origin_source,
    }
}

/// Update sync settings.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdateSyncSettingsArgs {
    /// Server Url.
    pub server_url: Option<String>,
    /// Api Key.
    pub api_key: Option<String>,
    /// Enabled.
    pub enabled: bool,
}

impl std::fmt::Debug for UpdateSyncSettingsArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdateSyncSettingsArgs")
            .field("server_url", &self.server_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// Reject a save that would claim sync is on while it cannot run: `enabled`
/// requires an absolute http(s) URL the transport can actually reach.
///
/// Without this an operator could clear the URL and leave the Enable toggle on;
/// the row then says `enabled = true` (the Settings screen's "not configured"
/// hint is keyed on `!enabled`, so it hides) while the daemon skips every tick
/// because `server_url` is empty. A schemeless or non-http target is refused for
/// the same reason: the transport would fail on every tick while the UI
/// reported sync as on.
///
/// `parsed_usable` is the caller's transport-parser verdict on the
/// trimmed URL (`None` when there is no non-blank URL to parse): the
/// parser is `reqwest::Url`, which does not enter this tier, so the
/// bridge parses — scheme http(s), a non-empty host, no embedded
/// credentials — and this judgement decides what the verdict means.
/// Parse, do not prefix-match: "https://?tenant=1" has something after
/// the scheme and no host at all, and a credential-bearing URL would
/// persist a password in the settings row while the transport quietly
/// sends it as basic auth. Both saved as "configured" under a prefix
/// check and failed every cycle.
pub fn validate_sync_target(
    server_url: Option<&str>,
    enabled: bool,
    parsed_usable: Option<bool>,
) -> Result<(), SyncSettingsError> {
    if !enabled {
        return Ok(());
    }
    let Some(url) = server_url.map(str::trim).filter(|url| !url.is_empty()) else {
        return Err(SyncSettingsError::Invalid(
            "enabling sync requires a server URL (for example https://sync.example.com)".into(),
        ));
    };
    if parsed_usable != Some(true) {
        return Err(SyncSettingsError::Invalid(format!(
            "enabling sync requires an absolute http(s) server URL, got {url:?}"
        )));
    }
    Ok(())
}

/// The normalised sync-settings write: exactly the values the bridge
/// persists, borrowed from the argument set so no secret is cloned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncSettingsWrite<'a> {
    /// Server URL as the validator saw it (trimmed); empty clears it.
    pub server_url: &'a str,
    /// API key to write, or `None` to preserve the stored key (the
    /// masked field the UI did not modify).
    pub api_key: Option<&'a str>,
    /// Enabled flag to write.
    pub enabled: bool,
}

/// Validate a sync-settings save and normalise it into its write plan.
///
/// STORED AS THE VALIDATOR SAW IT (round 63): `validate_sync_target`
/// trims before checking, so a pasted `" https://host "` passed the
/// guard and was then written verbatim. The daemon builds
/// `format!("{base}/api/sync/push")`, which reqwest refuses for a
/// padded base — the install looked configured and failed every cycle,
/// with the padding invisible in the field. Trim here, once, at the
/// only boundary all three hosts write through. Clearing the server
/// URL (passing `null` or an empty string) plans an EMPTY row rather
/// than a deletion: that row-presence contract is what
/// `sync_bootstrap::should_auto_provision` relies on to distinguish a
/// cleared+disabled install from a fresh one.
pub fn plan_sync_settings_write(
    args: &UpdateSyncSettingsArgs,
    parsed_usable: Option<bool>,
) -> Result<SyncSettingsWrite<'_>, SyncSettingsError> {
    validate_sync_target(args.server_url.as_deref(), args.enabled, parsed_usable)?;
    Ok(SyncSettingsWrite {
        server_url: args.server_url.as_deref().unwrap_or("").trim(),
        api_key: args.api_key.as_deref(),
        enabled: args.enabled,
    })
}

// ── PostgreSQL sync settings ─────────────────────────────────────

/// PostgreSQL sync configuration (the PG transport's connection settings).
/// `has_password` reports whether a secret is stored — the password itself
/// is never echoed back to the front-end.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct PgSyncSettingsDto {
    /// Whether PostgreSQL sync is enabled.
    pub enabled: bool,
    /// PostgreSQL hostname or IP.
    pub host: Option<String>,
    /// PostgreSQL port.
    pub port: Option<String>,
    /// PostgreSQL database name.
    pub dbname: Option<String>,
    /// PostgreSQL user.
    pub user: Option<String>,
    /// Whether a password is stored (never echoed back).
    pub has_password: bool,
    /// Whether the transport requires a TLS connection to PostgreSQL.
    pub require_tls: bool,
}

/// Build the PG sync-settings DTO from the stored rows: a blank
/// stored field reads as unset (`None`).
pub fn pg_sync_settings_dto(
    enabled: bool,
    host: Option<String>,
    port: Option<String>,
    dbname: Option<String>,
    user: Option<String>,
    has_password: bool,
    require_tls: bool,
) -> PgSyncSettingsDto {
    PgSyncSettingsDto {
        enabled,
        host: trimmed_identity(host),
        port: trimmed_identity(port),
        dbname: trimmed_identity(dbname),
        user: trimmed_identity(user),
        has_password,
        require_tls,
    }
}

/// Update PG sync settings.
#[derive(Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct UpdatePgSyncSettingsArgs {
    /// Whether PostgreSQL sync is enabled.
    pub enabled: bool,
    /// PostgreSQL hostname or IP (`None` clears).
    pub host: Option<String>,
    /// PostgreSQL port (`None` clears).
    pub port: Option<String>,
    /// PostgreSQL database name (`None` clears).
    pub dbname: Option<String>,
    /// PostgreSQL user (`None` clears).
    pub user: Option<String>,
    /// PostgreSQL password — written only when `Some`, so the UI's masked
    /// untouched field never blanks the stored secret (mirror of the
    /// HTTP sync API-key handling).
    pub password: Option<String>,
    /// Whether the transport requires a TLS connection to PostgreSQL.
    /// Written only when present, so a partial update that omits the
    /// field preserves the stored requirement instead of silently
    /// stripping TLS (mirror of the password handling above).
    pub require_tls: Option<bool>,
}

impl std::fmt::Debug for UpdatePgSyncSettingsArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpdatePgSyncSettingsArgs")
            .field("enabled", &self.enabled)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("dbname", &self.dbname)
            .field("user", &self.user)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("require_tls", &self.require_tls)
            .finish()
    }
}

/// Reject an `enabled` PG sync save whose connection fields cannot work: the
/// daemon would otherwise build no transport and skip every cycle (a silent
/// "on" that pushes nothing).
pub fn validate_pg_target(args: &UpdatePgSyncSettingsArgs) -> Result<(), SyncSettingsError> {
    if !args.enabled {
        return Ok(());
    }
    let present = |value: Option<&str>| value.is_some_and(|value| !value.trim().is_empty());
    let mut missing = Vec::new();
    for (label, value) in [
        ("host", args.host.as_deref()),
        ("database name", args.dbname.as_deref()),
        ("user", args.user.as_deref()),
    ] {
        if !present(value) {
            missing.push(label);
        }
    }
    if !missing.is_empty() {
        return Err(SyncSettingsError::Invalid(format!(
            "enabling PostgreSQL sync requires {}",
            missing.join(", ")
        )));
    }
    // Presence is not usability: a host/dbname/user carrying inner
    // whitespace or control characters is stored trimmed-but-verbatim
    // and handed to the transport, which can never connect with it —
    // the same silent "on" the presence check exists to refuse.
    for (label, value) in [
        ("host", args.host.as_deref()),
        ("database name", args.dbname.as_deref()),
        ("user", args.user.as_deref()),
    ] {
        if value.is_some_and(|value| {
            value
                .trim()
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        }) {
            return Err(SyncSettingsError::Invalid(format!(
                "PostgreSQL {label} must not contain whitespace"
            )));
        }
    }
    if let Some(port) = args
        .port
        .as_deref()
        .map(str::trim)
        .filter(|port| !port.is_empty())
    {
        // Digits only: u16 parsing accepts a leading "+", which the
        // transport then receives verbatim as the port spelling.
        match port
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| port.parse::<u16>())
        {
            Some(Ok(parsed)) if parsed > 0 => {}
            _ => {
                return Err(SyncSettingsError::Invalid(format!(
                    "PostgreSQL port must be 1-65535, got {port:?}"
                )));
            }
        }
    }
    Ok(())
}

/// The normalised PG sync-settings write: exactly the values the
/// bridge persists, borrowed from the argument set so no secret is
/// cloned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PgSyncSettingsWrite<'a> {
    /// Enabled flag to write.
    pub enabled: bool,
    /// Host as the validator saw it (trimmed); empty clears it.
    pub host: &'a str,
    /// Port as the validator saw it (trimmed); empty clears it.
    pub port: &'a str,
    /// Database name as the validator saw it (trimmed); empty clears.
    pub dbname: &'a str,
    /// User as the validator saw it (trimmed); empty clears it.
    pub user: &'a str,
    /// Password to write byte-for-byte, or `None` to preserve the
    /// stored secret.
    pub password: Option<&'a str>,
    /// TLS requirement to write, or `None` to preserve the stored one.
    pub require_tls: Option<bool>,
}

/// Validate a PG sync-settings save and normalise it into its write
/// plan.
///
/// `None` (or an empty string) clears a target field — the same
/// row-presence contract the HTTP sync URL handling uses. STORED AS
/// THE VALIDATOR SAW IT (round 68, the PG twin of round 63's
/// `SYNC-PADDED-URL-STORED-VERBATIM-01`): `validate_pg_target` trims
/// before its presence checks and before parsing the port, so padded
/// values passed the guard and were then written verbatim. The daemon
/// hands these strings to the transport as the connection target, so
/// the padding became a permanent connect/parse failure on a target
/// the Settings screen called configured. `None` stays `None` in the
/// argument set; only the stored spelling changes. A password is a
/// credential, not a target: it is planned byte-for-byte, because
/// trimming it would silently change the secret. Absent `require_tls`
/// preserves the stored value: defaulting it to false wrote an
/// explicit 0 on any unrelated PG settings save and silently stripped
/// the TLS requirement.
pub fn plan_pg_sync_settings_write<'a>(
    args: &'a UpdatePgSyncSettingsArgs,
) -> Result<PgSyncSettingsWrite<'a>, SyncSettingsError> {
    validate_pg_target(args)?;
    let target = |value: Option<&'a str>| value.unwrap_or("").trim();
    Ok(PgSyncSettingsWrite {
        enabled: args.enabled,
        host: target(args.host.as_deref()),
        port: target(args.port.as_deref()),
        dbname: target(args.dbname.as_deref()),
        user: target(args.user.as_deref()),
        password: args.password.as_deref(),
        require_tls: args.require_tls,
    })
}

/// Resolve the URL used by the status-bar health probe.
///
/// Explicitly supplied and persisted URLs always win, trimmed. The
/// `fallback` is the caller's debug-only local URL (the bridge owns
/// the profile gate and the compiled origin, so production passes
/// `None` and never probes an unexpected URL); it is intentionally
/// resolved here rather than in the frontend so the status indicator
/// can recover even while auto-provisioning is still writing the
/// persisted settings row. An empty URL is unconfigured; an explicit
/// opt-out is represented by keeping a configured URL and disabling
/// sync.
pub fn resolve_sync_probe_url(
    candidate: Option<String>,
    saved: Option<String>,
    fallback: Option<&str>,
) -> Option<String> {
    if let Some(url) = candidate.filter(|url| !url.trim().is_empty()) {
        return Some(url.trim().to_string());
    }
    if let Some(url) = saved.filter(|url| !url.trim().is_empty()) {
        return Some(url.trim().to_string());
    }
    fallback.map(str::to_string)
}

/// Normalise a stored sync server URL into the base the conflict
/// calls address: trimmed, trailing slashes stripped, and `None`
/// when nothing is configured — the callers treat that as "no
/// conflicts" / not resolved.
pub fn normalize_sync_server_base(url: Option<String>) -> Option<String> {
    let url = url
        .unwrap_or_default()
        .trim()
        .trim_end_matches('/')
        .to_string();
    if url.is_empty() { None } else { Some(url) }
}

/// Arguments for `sync_pull`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SyncPullArgs {
    /// Must be `true` to proceed with the destructive pull.
    /// Prevents accidental local-data overwrite from UI double-clicks
    /// or programmatic calls without user consent (H-2).
    pub confirm_destructive: bool,
}

/// Reject a pull that lacks explicit destructive consent (H-2).
pub fn validate_pull_consent(args: &SyncPullArgs) -> Result<(), SyncSettingsError> {
    if !args.confirm_destructive {
        return Err(SyncSettingsError::Invalid(
            "confirm_destructive must be true to proceed with sync pull".into(),
        ));
    }
    Ok(())
}

// ── Sync-conflict wire types ─────────────────────────────────────

/// Filters accepted by the sync-conflict list door.
#[derive(Debug, Clone, Default, Deserialize, specta::Type)]
pub struct ListSyncConflictsArgs {
    /// `open` | `resolved` | `dismissed`; omitted means every status.
    pub status: Option<String>,
    /// `high` | `medium` | `low`; omitted means every severity.
    pub severity: Option<String>,
}

/// Arguments for the sync-conflict resolve door.
#[derive(Debug, Clone, Deserialize, specta::Type)]
pub struct ResolveSyncConflictArgs {
    /// Row to resolve.
    pub id: String,
    /// The chosen side or a custom merge, stored verbatim on the row.
    pub resolution: String,
}

/// One flagged divergence, as returned by the cloud.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct SyncConflictDto {
    /// Row id.
    pub id: String,
    /// Entity type, e.g. `stock.adjusted`.
    pub entity_type: String,
    /// Entity the two mutations disagree about.
    pub entity_id: String,
    /// Terminal that produced the stored side.
    pub local_terminal_id: String,
    /// JSON version vector of the stored side. Never parsed client-side.
    pub local_vector: String,
    /// JSON version vector of the incoming side. Never parsed client-side.
    pub remote_vector: String,
    /// JSON body of the stored side.
    pub local_payload: String,
    /// JSON body of the incoming side.
    pub remote_payload: String,
    /// `high` | `medium` | `low`.
    pub severity: String,
    /// `open` | `resolved` | `dismissed`.
    pub status: String,
    /// Chosen side, once resolved.
    pub resolution: Option<String>,
    /// Who resolved it.
    pub resolved_by: Option<String>,
    /// When it was resolved.
    pub resolved_at: Option<String>,
    /// When the row was created.
    pub created_at: String,
}

/// The judgement over a conflict-list HTTP answer, before decoding.
///
/// `CONFLICT-LIST-STATUS`: the list used to decode the body without
/// looking at the status, so a `403 plan_required` surfaced as a
/// decode failure instead of the subscription copy. 2xx proceeds; a
/// plan gate is the typed subscription error; every other refusal
/// names the HTTP status. The bridge owns the error types those arms
/// become; the classification over the raw status code lives here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictListOutcome {
    /// 2xx: decode the body.
    Proceed,
    /// 403 with a `plan_required` body: the subscription refusal.
    PlanRequired,
    /// Any other refusal, carrying the HTTP status code.
    Refused(u16),
}

/// Classify a conflict-list HTTP status (and body, for the plan gate).
pub fn conflict_list_outcome(status: u16, body: &str) -> ConflictListOutcome {
    if (200..300).contains(&status) {
        return ConflictListOutcome::Proceed;
    }
    if status == 403 && crate::sync_wire::body_is_plan_required(body) {
        return ConflictListOutcome::PlanRequired;
    }
    ConflictListOutcome::Refused(status)
}

/// The judgement over a conflict-resolution HTTP answer: `2xx`
/// recorded; `404` unknown/foreign/already closed; anything else is
/// a real failure (`CONFLICT-RESOLVE-STATUS`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictResolveOutcome {
    /// 2xx: the resolution was recorded.
    Recorded,
    /// 404: the row was not open.
    NotOpen,
    /// Any other refusal, carrying the HTTP status code.
    Refused(u16),
}

/// Classify a conflict-resolution HTTP status.
pub fn conflict_resolve_outcome(status: u16) -> ConflictResolveOutcome {
    if (200..300).contains(&status) {
        return ConflictResolveOutcome::Recorded;
    }
    if status == 404 {
        return ConflictResolveOutcome::NotOpen;
    }
    ConflictResolveOutcome::Refused(status)
}

/// Percent-encode one URL path segment: everything outside the
/// unreserved set becomes %XX, so a caller-supplied id containing
/// `/`, `?` or `#` stays one segment naming one conflict row
/// instead of addressing a different endpoint under the stored
/// bearer credential.
pub fn encode_path_segment(segment: &str) -> String {
    use std::fmt::Write as _;
    let mut encoded = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            _ => {
                let _ = write!(encoded, "%{byte:02X}");
            }
        }
    }
    encoded
}

/// The judgement over a device link's earned sync credential
/// (ADR #54 §2.5 step 7): a link that earned no credential is not
/// an error, but `issued` without both non-blank halves is a server
/// contract violation the bridge refuses as an Internal fault. The
/// secret is only checked for blankness — a non-blank one is stored
/// byte-for-byte, padding included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkedTerminalCredential<'a> {
    /// No credential was issued; nothing to store.
    NotIssued,
    /// `issued` was claimed without both non-blank halves.
    MissingHalves,
    /// Both halves present and non-blank, borrowed verbatim.
    Present {
        /// Terminal id to store.
        terminal_id: &'a str,
        /// Device secret to store byte-for-byte.
        device_secret: &'a str,
    },
}

/// Judge a link reply's credential halves.
pub fn judge_linked_terminal<'a>(
    issued: bool,
    terminal_id: Option<&'a str>,
    device_secret: Option<&'a str>,
) -> LinkedTerminalCredential<'a> {
    if !issued {
        return LinkedTerminalCredential::NotIssued;
    }
    match (terminal_id, device_secret) {
        (Some(terminal_id), Some(device_secret))
            if !terminal_id.trim().is_empty() && !device_secret.trim().is_empty() =>
        {
            LinkedTerminalCredential::Present {
                terminal_id,
                device_secret,
            }
        }
        _ => LinkedTerminalCredential::MissingHalves,
    }
}

/// Pair the stored terminal credential halves for a token refresh:
/// both must be present, or there is no client credential to offer.
pub fn terminal_credentials(
    terminal_id: Option<String>,
    device_secret: Option<String>,
) -> Option<(String, String)> {
    match (terminal_id, device_secret) {
        (Some(id), Some(secret)) => Some((id, secret)),
        _ => None,
    }
}

/// Borrow a paired terminal credential as the refresh call's
/// `(id, secret)` references.
pub fn terminal_credential_refs(credentials: Option<&(String, String)>) -> Option<(&str, &str)> {
    credentials.map(|(id, secret)| (id.as_str(), secret.as_str()))
}

/// The conflict-list query pairs for the present filters, in wire
/// order; omitted filters mean every status/severity.
pub fn sync_conflict_query(args: &ListSyncConflictsArgs) -> Vec<(&'static str, &str)> {
    let mut query = Vec::new();
    if let Some(status) = &args.status {
        query.push(("status", status.as_str()));
    }
    if let Some(severity) = &args.severity {
        query.push(("severity", severity.as_str()));
    }
    query
}

/// The conflict-list endpoint under a normalised server base.
pub fn sync_conflicts_url(base: &str) -> String {
    format!("{base}/api/sync/conflicts")
}

/// The conflict-resolve endpoint for one row: the id is
/// percent-encoded so it stays one path segment.
pub fn sync_conflict_resolve_url(base: &str, id: &str) -> String {
    format!(
        "{base}/api/sync/conflicts/{}/resolve",
        encode_path_segment(id)
    )
}

/// Decode a conflict-list response body into its rows. The error is
/// the decoder's message; the bridge names it as the Internal fault
/// it always produced.
pub fn decode_sync_conflict_list(body: &str) -> Result<Vec<SyncConflictDto>, String> {
    #[derive(Deserialize)]
    struct Body {
        conflicts: Vec<SyncConflictDto>,
    }
    serde_json::from_str::<Body>(body)
        .map(|body| body.conflicts)
        .map_err(|e| e.to_string())
}

/// The shaped outcome of one sync attempt, before the bridge maps
/// it onto the core `SyncAttemptResult` wire type: how much synced,
/// how much failed, the refusal message if the attempt stopped, and
/// whether the stop was the plan gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncAttemptOutcome {
    /// Number of items successfully synced.
    pub synced: usize,
    /// Number of items that failed to sync.
    pub failed: usize,
    /// Error message if the entire sync failed (e.g. network error).
    pub error: Option<String>,
    /// The server rejected the attempt because this tenant is on the
    /// `free` plan; the UI shows an upgrade prompt and queued items
    /// stay `pending`.
    pub plan_required: bool,
}

impl SyncAttemptOutcome {
    /// Sync is not configured or disabled: nothing attempted.
    pub fn not_configured() -> Self {
        Self {
            synced: 0,
            failed: 0,
            error: Some("Sync is not configured or disabled".into()),
            plan_required: false,
        }
    }
}

/// Running synced/failed totals across the bounded push batches of
/// one sync attempt, and the outcome shaping over them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SyncAttemptTotals {
    /// Items synced across every batch so far.
    pub synced: usize,
    /// Items failed across every batch so far.
    pub failed: usize,
}

impl SyncAttemptTotals {
    /// Fold one batch's counts into the totals.
    pub fn add_batch(&mut self, synced: usize, failed: usize) {
        self.synced += synced;
        self.failed += failed;
    }

    /// The attempt stopped on the plan gate with these totals.
    pub fn plan_required_outcome(&self) -> SyncAttemptOutcome {
        self.outcome(Some("cloud sync requires a paid plan".into()), true)
    }

    /// The attempt ended with these totals, an optional refusal
    /// message, and whether that refusal was the plan gate.
    pub fn outcome(&self, error: Option<String>, plan_required: bool) -> SyncAttemptOutcome {
        SyncAttemptOutcome {
            synced: self.synced,
            failed: self.failed,
            error,
            plan_required,
        }
    }
}

#[cfg(test)]
#[path = "sync_dto_tests.rs"]
mod sync_dto_tests;
