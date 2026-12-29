//! Per-install at-rest key rotation — `kasir rekey` (C1 slice S2c).
//!
//! Every settings and profile credential in this build is sealed under a key
//! derived from the **per-install at-rest key** held in the OS keychain
//! (`oz-pos/at-rest-key.v1`). Rotating that key is therefore not a keychain-only
//! operation: the moment the old key is gone, every row still sealed under it is
//! unreadable. `kasir rekey` is the command that re-encrypts those rows.
//!
//! # The ordering, and why it is the whole design
//!
//! `kasirmu_crypto::set_install_key` is a first-call-wins `OnceLock` holding ONE
//! key per process, and the read order is `[install, previous, legacy, master]`.
//! Re-encrypting to a key the keychain does not yet hold means an interruption
//! leaves rows under a key no boot can install — the install is bricked. So the
//! rotation **parks the OLD key and promotes the NEW one**, and from that instant
//! the keychain holds both:
//!
//! 1. `begin_install_key_rotation` parks the current key at
//!    `oz-pos/at-rest-key.v1-prev` and promotes a fresh one;
//! 2. this process installs **both** (`set_install_key` + `set_previous_install_key`)
//!    before it touches a single row;
//! 3. the sweep re-encrypts every in-scope row under the current key, in one
//!    transaction;
//! 4. the sweep is verified **inside that transaction**, so a failure rolls back
//!    to "all rows under the old key, both keys present" rather than leaving the
//!    store half-converted;
//! 5. only then is the parked key retired — the last step, and the only
//!    destructive one.
//!
//! An interruption anywhere before step 5 leaves **both** keys durably present,
//! so any boot reads every row whether it is still under the old key or already
//! re-encrypted. Re-running `kasir rekey --confirm` resumes rather than restarting.
//!
//! # The sweep is TOTAL, over seven row SHAPES
//!
//! A row left under the old key is unreadable the moment the parked key is
//! retired, and a partial sweep does not fail loudly — it strands rows. So the
//! sweep covers every family that derives from the install key, read off the
//! `portable_key` / `candidate_keys` call sites, and those families live in seven
//! different shapes:
//!
//! 1. **seven plain `settings` rows**, whose whole `value` is the ciphertext —
//!    `sync_api_key`, `sync_terminal_secret`, `pg_sync.password`,
//!    `rate_sync.api_key`, `lan_server.psk`, `local_api.secret`,
//!    `local_api.lan_tls_key` (the sealed LAN TLS private key, ADR-88 D3;
//!    its certificate row is public and never rewrapped);
//! 2. **one FIELD inside a JSON blob** — the `password` member of
//!    `settings.smtp_config`, whose sibling members are in the clear;
//! 3. **two `users` COLUMNS** — `national_id` and `monthly_take_home_minor`;
//! 4. **one FIELD inside a second JSON blob** — the BigQuery
//!    `service_account_key_b64` or the Snowflake `password` member of
//!    `settings.cloud_export_config`, whose identifiers stay legible;
//! 5. **one whole COLUMN of a third table** — `payment_gateways.config_json`.
//! 6. **one further whole-value `settings` row**, `license.api_key`, which is a
//!    shape of its own because it cannot ride the generic rewrap: its post-M3c
//!    rows sit under the install key, but its pre-M3c rows are sealed under the
//!    installation machine id, which the family machinery cannot carry. It is read
//!    through the licence reader's own candidate chain and re-sealed through the
//!    CHECKED licence writer, and it is all-or-nothing: a licence row this sweep
//!    cannot migrate aborts the rotation before the outgoing key is retired, because
//!    that credential is what renewals and support authenticate with;
//! 7. **one whole COLUMN of a fourth table** —
//!    `webhook_endpoints_local.secret_ciphertext`, the sealed `whsec_`
//!    signing secret of each outbound-webhook endpoint (ADR-89 D4). The
//!    registry is authoritative in the global DB and the table is created
//!    in every database file, so the sweep walks it wherever it is present;
//!    a store whose migrations predate the registry has no such table, and
//!    that absence is zero rows, not an error. This family has no legacy
//!    plaintext form, so a plaintext row is unreadable to the sweep, never
//!    converted.
//!
//! (2) to (5) and (7) are why a "settings table only" sweep is not sufficient, and why
//! this module walks one table after the other instead of one statement.
//!
//! Shapes (4) and (5) were MISSED until REKEY-SCOPE-01: the sweep walked three
//! shapes while `AtRestFamily` had held ten variants since the at-rest families
//! were added, so a rotation re-encrypted neither the cloud-export credentials
//! nor the gateway configs, retired the outgoing key anyway, and left both
//! unreadable. The list of shapes is therefore checked against the enum rather
//! than against memory: see `every_at_rest_family_is_either_walked_or_named_out_of_scope`
//! in this module's tests.
//!
//! One family remains **machine-bound** — `encrypt_smtp_password`, whose key
//! material is the installation fingerprint — and it has no caller left in the
//! tree, so no row can hold it. It is named out of scope rather than silently
//! skipped.
//!
//! # What this module reads, and what it will not say
//!
//! The walk reads the `value` column because that is what a rewrite must write
//! back. Nothing derived from a value leaves this module: the report prints key
//! names, column names and counts, and no value is ever printed, logged, or put
//! into an error message.

use std::borrow::Cow;
use std::sync::LazyLock;

use anyhow::{Context, Result, bail};
use rusqlite::{Connection, params};

use kasirmu_core::crypto::{
    AtRestFamily, opens_under_current_key_only, rewrap, rewrap_license_api_key,
};
use kasirmu_core::export::cloud_destination::CLOUD_EXPORT_SETTINGS_KEY;
use kasirmu_core::settings::{Settings, keys};
use kasirmu_security::Keyring;
use kasirmu_security::install_key::{
    INSTALL_KEY_PREV_ENTRY, InstallKeyRotation, begin_install_key_rotation,
    resume_install_key_rotation, retire_previous_install_key,
};

use crate::cli::RekeyArgs;

/// The table holding the seven portable whole-row families, the licence
/// whole-row family and the SMTP blob.
pub(crate) const SETTINGS_TABLE: &str = "settings";

/// The table holding the two profile columns.
pub(crate) const USERS_TABLE: &str = "users";

/// The table holding one sealed credential column per gateway row.
pub(crate) const PAYMENT_GATEWAYS_TABLE: &str = "payment_gateways";

/// The `payment_gateways` column that is sealed as a whole.
pub(crate) const PAYMENT_GATEWAY_CONFIG_COLUMN: &str = "config_json";

/// The ADR-89 webhook endpoint registry table. Authoritative only in the
/// global DB, created in every database file; a store that predates the
/// registry migration does not have it, and the walk skips its absence.
pub(crate) const WEBHOOK_ENDPOINTS_TABLE: &str = "webhook_endpoints_local";

/// The `webhook_endpoints_local` column holding the sealed signing secret.
pub(crate) const WEBHOOK_SECRET_COLUMN: &str = "secret_ciphertext";

/// The two `users` columns sealed by the profile at-rest family.
///
/// `national_id_hash` is deliberately absent: it is a SHA-256 uniqueness proof,
/// not a sealed value, and re-encrypting it would destroy the uniqueness check.
/// `national_id_type` and `tax_id` are in the clear by design.
pub(crate) const PROFILE_COLUMNS: [&str; 2] = ["national_id", "monthly_take_home_minor"];

/// The head of the long help: what the command does, in the order it does it.
pub(crate) const HELP_HEAD: &str = concat!(
    "Rotate the per-install at-rest key and re-encrypt every row that derives from it.\n",
    "\n",
    "The rotation PARKS the outgoing key (oz-pos/at-rest-key.v1-prev) and PROMOTES a fresh one\n",
    "BEFORE anything is re-encrypted, so the keychain holds both keys for the whole operation and\n",
    "an interruption at any point leaves every row readable. The parked key is retired LAST, and\n",
    "only after the sweep has been verified inside its own transaction. Re-running with --confirm\n",
    "after an interruption RESUMES the rotation rather than starting a new one.\n",
    "\n",
    "The sweep is TOTAL over the seven shapes the install-key-derived families live in: the seven\n",
    "portable whole-row settings keys, the password FIELD inside settings.smtp_config's JSON blob,\n",
    "the users.national_id / users.monthly_take_home_minor columns, the credential FIELD inside\n",
    "settings.cloud_export_config's JSON blob, the whole payment_gateways.config_json column,\n",
    "settings.license.api_key — whose post-M3c rows sit under the install key and whose pre-M3c\n",
    "rows are migrated with the machine id they were sealed under — and the whole\n",
    "webhook_endpoints_local.secret_ciphertext column (the sealed signing secret of each\n",
    "outbound-webhook endpoint; a store without that table yet contributes zero rows). A\n",
    "settings-table-only sweep would strand rows, and a stranded row does not fail loudly —\n",
    "it becomes unreadable the moment the outgoing key is retired. A licence row that cannot be\n",
    "migrated ABORTS the rotation instead of retiring a key that still decrypts live data."
);

/// What the command deliberately does not touch.
pub(crate) const OUT_OF_SCOPE_NOTE: &str = concat!(
    "NOT in scope, and deliberately so: the smtp_password family (encrypt_smtp_password), which\n",
    "has no caller left in the tree, so no row can hold it and its machine-bound ciphertext does\n",
    "not change meaning when the install key rotates. Also out of scope: users.national_id_hash\n",
    "(a uniqueness proof, not a sealed value), and every whole-file page copy (.db / .backup.db),\n",
    "which keeps whatever keys sealed it when it was written. license.api_key IS in scope: its\n",
    "post-M3c rows derive from the install key and its pre-M3c rows are migrated through the\n",
    "machine id."
);

/// The byte-level caveat, matching the sibling commands.
pub(crate) const BYTES_NOT_CONTENT: &str = concat!(
    "READ-ONLY IN CONTENT ON A BARE RUN, NOT BYTE-FOR-BYTE: a bare run writes no row and rotates\n",
    "no key, but the CLI opens the database with PRAGMA journal_mode=WAL, which persists WAL in\n",
    "the file header and creates <db>-wal and <db>-shm beside it for the duration of the run. And\n",
    "--db defaults to var/kasir.db relative to the working directory, where opening a MISSING path\n",
    "creates\n",
    "one — which is why this command refuses a path it would have to create. Take a copy first:\n",
    "kasir backup --output <copy.db>, then kasir rekey --db <copy.db>."
);

/// Why a rotation is refused on a non-durable keychain, stated before it is.
pub(crate) const NON_DURABLE_REFUSAL: &str = concat!(
    "REFUSED: the OS keychain on this host is not durable, so it does not survive a restart. A\n",
    "rotation here would re-encrypt every credential under a key that is gone at the next boot,\n",
    "and two of the families (rate_sync.api_key, lan_server.psk) have no production setter at\n",
    "all — the rows could never be re-entered. Nothing was rotated and nothing was written."
);

/// The whole long help, assembled from the SAME constants the run prints, so the
/// help text and the report can never disagree about what is in scope.
pub(crate) static LONG_HELP: LazyLock<String> =
    LazyLock::new(|| format!("{HELP_HEAD}\n\n{OUT_OF_SCOPE_NOTE}\n\n{BYTES_NOT_CONTENT}"));

/// Which at-rest family owns a `settings` key, or `None` when none does.
///
/// The key is canonicalised through [`keys::credential_base`] first, so the
/// case and whitespace variants the settings table tolerates
/// (`SYNC_API_KEY`, `" sync_api_key "`) resolve to the family that owns them
/// rather than being walked past — a skip here would strand the row, which is
/// exactly the failure this module exists to prevent.
///
/// `smtp_config` is deliberately NOT mapped here: its value is a JSON blob whose
/// other members are in the clear, so it is a different shape with a different
/// rewrite. See [`SweepTarget`].
pub(crate) fn settings_family(key: &str) -> Option<AtRestFamily> {
    match keys::credential_base(key)? {
        keys::SYNC_API_KEY => Some(AtRestFamily::SyncApiKey),
        keys::SYNC_TERMINAL_SECRET => Some(AtRestFamily::SyncTerminalSecret),
        keys::PG_SYNC_PASSWORD => Some(AtRestFamily::PgSyncPassword),
        keys::RATE_SYNC_API_KEY => Some(AtRestFamily::RateApiKey),
        keys::LAN_SERVER_PSK => Some(AtRestFamily::LanPsk),
        keys::LOCAL_API_SECRET => Some(AtRestFamily::LocalApiSecret),
        keys::LOCAL_API_LAN_TLS_KEY => Some(AtRestFamily::LanTlsKey),
        // Whole-value like the seven above, but NOT rewrapped through the generic
        // family path: the pre-M3c rows are machine-bound and need the machine id.
        // See [`rewrap_license_row`].
        keys::LICENSE_API_KEY => Some(AtRestFamily::LicenseApiKey),
        _ => None,
    }
}

/// Whether a `settings` key names the SMTP blob whose `password` field is sealed.
pub(crate) fn is_smtp_config_key(key: &str) -> bool {
    keys::credential_base(key) == Some(keys::SMTP_CONFIG)
}

/// Whether a `settings` key names the cloud-export blob whose credential field
/// is sealed.
///
/// `credential_base` cannot answer this: `cloud_export_config` is not on
/// `SECRET_KEY_DENY_LIST`, so the identity function returns `None` for it. The
/// fold is reused anyway, for the same reason `settings_family` folds — the
/// settings table is BINARY-collated, so `CLOUD_EXPORT_CONFIG` and
/// `" cloud_export_config "` are distinct rows, and walking past one strands it.
pub(crate) fn is_cloud_export_config_key(key: &str) -> bool {
    keys::normalised_candidate(key) == CLOUD_EXPORT_SETTINGS_KEY
}

/// The BigQuery member holding the sealed service-account key.
const BIGQUERY_CREDENTIAL_FIELD: &str = "service_account_key_b64";

/// The Snowflake member holding the sealed password.
const SNOWFLAKE_CREDENTIAL_FIELD: &str = "password";

/// The one destination variant of a `cloud_export_config` blob and the member
/// inside it that carries the sealed credential.
///
/// `ExportDestination` is a serde enum, so the blob holds exactly one member
/// under `destination`, tagged with the variant name. Anything else — no member,
/// two members, an unknown variant — names no sealed field this module can
/// safely rewrite, and `None` says so rather than guessing.
fn cloud_export_destination_field(
    destination: &serde_json::Map<String, serde_json::Value>,
) -> Option<(&'static str, &'static str)> {
    if destination.len() != 1 {
        return None;
    }
    let variant = destination.keys().next()?;
    match variant.as_str() {
        "BigQuery" => Some(("BigQuery", BIGQUERY_CREDENTIAL_FIELD)),
        "Snowflake" => Some(("Snowflake", SNOWFLAKE_CREDENTIAL_FIELD)),
        _ => None,
    }
}

/// The sealed credential inside a `cloud_export_config` blob, if it carries a
/// non-empty one.
///
/// `None` covers every case in which there is nothing to rotate: not JSON, not
/// an object, no `destination`, no single known variant, no credential member, a
/// non-string member, or an empty string (which is how a cleared credential is
/// stored). The same gate the SMTP shape uses, so the report and the sweep
/// cannot disagree about what is in scope.
pub(crate) fn cloud_export_credential_field(blob: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(blob).ok()?;
    let destination = parsed.get("destination")?.as_object()?;
    let (variant, field) = cloud_export_destination_field(destination)?;
    let value = destination.get(variant)?.get(field)?.as_str()?;
    if value.is_empty() {
        return None;
    }
    Some(value.to_owned())
}

/// Replace the credential member of a `cloud_export_config` blob, leaving every
/// other member — including the destination identifiers — byte-identical.
///
/// Re-serialised by `serde_json`, so whitespace and member order may differ from
/// the input while the parsed value does not. That is safe for the same reason it
/// is safe for the SMTP blob: the only reader parses it
/// (`Store::get_cloud_export_config`), and it is stated rather than left to be
/// discovered.
pub(crate) fn rebuild_cloud_export_blob(blob: &str, new_credential: &str) -> Result<String> {
    let mut parsed: serde_json::Value = serde_json::from_str(blob)
        .context("re-reading the cloud export config that was just parsed")?;
    let (variant, field) = {
        let Some(destination) = parsed
            .get("destination")
            .and_then(|value| value.as_object())
        else {
            bail!("the cloud export config has no destination object");
        };
        let Some((variant, field)) = cloud_export_destination_field(destination) else {
            bail!("the cloud export config names no single known destination");
        };
        (variant, field)
    };
    let Some(inner) = parsed
        .get_mut("destination")
        .and_then(|value| value.as_object_mut())
        .and_then(|destination| destination.get_mut(variant))
        .and_then(|inner| inner.as_object_mut())
    else {
        bail!("the cloud export destination is not a JSON object");
    };
    inner.insert(
        field.to_owned(),
        serde_json::Value::String(new_credential.to_owned()),
    );
    serde_json::to_string(&parsed).context("re-serialising the cloud export config")
}

/// One in-scope row, addressed by enough to rewrite it and nothing more.
///
/// Every variant carries a key name or a user id — never a value. That is what
/// makes "no secret escapes this module" structural rather than a discipline:
/// there is nowhere in this type for a value to be stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SweepTarget {
    /// A `settings` row whose whole `value` is the family's ciphertext.
    SettingsValue {
        /// The STORED key, used verbatim in the `WHERE` clause.
        key: String,
        /// The family that owns it.
        family: AtRestFamily,
    },
    /// The `password` FIELD inside `settings.smtp_config`'s JSON blob.
    SmtpPasswordField {
        /// The STORED key, used verbatim in the `WHERE` clause.
        key: String,
    },
    /// One sealed column of one `users` row.
    ProfileColumn {
        /// The `users.id` of the row.
        user_id: String,
        /// The column name, from [`PROFILE_COLUMNS`].
        column: &'static str,
    },
    /// The credential FIELD inside `settings.cloud_export_config`'s JSON blob.
    CloudExportCredentialField {
        /// The STORED key, used verbatim in the `WHERE` clause.
        key: String,
    },
    /// The whole `payment_gateways.config_json` column of one gateway row.
    PaymentGatewayConfig {
        /// The `payment_gateways.id` of the row.
        id: String,
    },
    /// The whole `webhook_endpoints_local.secret_ciphertext` column of one
    /// endpoint row (ADR-89 D4).
    WebhookSecret {
        /// The `webhook_endpoints_local.id` of the row.
        id: String,
    },
}

impl SweepTarget {
    /// The family whose key seals this row's value.
    pub(crate) fn family(&self) -> AtRestFamily {
        match self {
            Self::SettingsValue { family, .. } => *family,
            Self::SmtpPasswordField { .. } => AtRestFamily::SmtpAtRest,
            Self::ProfileColumn { .. } => AtRestFamily::ProfileAtRest,
            Self::CloudExportCredentialField { .. } => AtRestFamily::CloudExportAtRest,
            Self::PaymentGatewayConfig { .. } => AtRestFamily::PaymentGatewayAtRest,
            Self::WebhookSecret { .. } => AtRestFamily::WebhookSecret,
        }
    }

    /// The sealed value INSIDE this row's stored form, or `None` when the row
    /// carries nothing sealed.
    ///
    /// The distinction matters for every shape: an SMTP `password` field may be
    /// absent or empty, and a whole-value row may hold the empty string a
    /// cleared credential is stored as. Either way there is nothing for a
    /// rotation to re-encrypt and nothing that can depend on the outgoing
    /// key. Both the sweep and the verification go through this one function, so
    /// their notion of "a row with nothing sealed" cannot drift apart — which is
    /// what makes the two counts comparable in [`rotate_at_rest_rows`].
    pub(crate) fn sealed_value<'a>(&self, stored: &'a str) -> Option<Cow<'a, str>> {
        match self {
            // An empty whole value is a CLEARED credential, not a sealed one:
            // every reader treats it as absent (the licence reader filters
            // `!s.is_empty()`), and the field shapes below skip an empty sealed
            // field for the same reason. Counting it would report a cleared
            // row as unreadable under every key — and for `license.api_key`
            // the all-or-nothing arm would refuse the whole rotation over a
            // credential that does not exist.
            Self::SettingsValue { .. }
            | Self::ProfileColumn { .. }
            | Self::PaymentGatewayConfig { .. }
            | Self::WebhookSecret { .. } => (!stored.is_empty()).then_some(Cow::Borrowed(stored)),
            Self::SmtpPasswordField { .. } => smtp_password_field(stored).map(Cow::Owned),
            Self::CloudExportCredentialField { .. } => {
                cloud_export_credential_field(stored).map(Cow::Owned)
            }
        }
    }
}

/// The `password` member of an SMTP config blob, if it is a non-empty string.
///
/// `None` covers every case in which there is nothing to rotate: not JSON, not
/// an object, no `password` member, a non-string member, or an empty string
/// (which is how the writer records a cleared password).
pub(crate) fn smtp_password_field(blob: &str) -> Option<String> {
    let parsed: serde_json::Value = serde_json::from_str(blob).ok()?;
    let password = parsed.get("password")?.as_str()?;
    if password.is_empty() {
        return None;
    }
    Some(password.to_owned())
}

/// Replace the `password` member of an SMTP config blob, leaving every other
/// member byte-identical.
///
/// The blob is re-serialised by `serde_json`, so its whitespace and member order
/// may differ from the input; the parsed value does not. That is safe because the
/// only reader parses it (`SmtpConfig` in `kasirmu-core`), and it is stated
/// rather than left to be discovered.
pub(crate) fn rebuild_smtp_blob(blob: &str, new_password: &str) -> Result<String> {
    let mut parsed: serde_json::Value = serde_json::from_str(blob)
        .context("re-reading the SMTP config blob that was just parsed")?;
    let Some(object) = parsed.as_object_mut() else {
        bail!("the SMTP config blob is not a JSON object");
    };
    object.insert(
        "password".to_owned(),
        serde_json::Value::String(new_password.to_owned()),
    );
    serde_json::to_string(&parsed).context("re-serialising the SMTP config blob")
}

/// What the walk should do with one in-scope row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum VisitOutcome {
    /// Leave the row exactly as it is.
    Skip,
    /// The row's sealed value could not be read under ANY candidate key, so a
    /// rotation leaves it alone rather than destroying it. Pre-existing damage,
    /// not something this run caused.
    Unreadable,
    /// Write this value back over the row.
    Write(String),
    /// Verification only: the row does not open under the current key ALONE.
    NotUnderCurrentKey,
}

/// What a walk saw and did. Counts only — no key, no value, no id.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SweepTally {
    /// `settings` rows whose whole value is sealed, for the seven portable families.
    pub settings_rows: usize,
    /// `settings.license.api_key` rows: also a sealed whole value, but migrated
    /// through the licence reader's candidate chain (machine id included) rather
    /// than the generic rewrap, so its count is reported on its own line.
    pub license_rows: usize,
    /// `settings.smtp_config` rows carrying a sealed `password` field.
    pub smtp_rows: usize,
    /// `users` columns carrying a sealed value.
    pub profile_rows: usize,
    /// `settings.cloud_export_config` rows carrying a sealed credential field.
    pub cloud_export_rows: usize,
    /// `payment_gateways` rows whose whole `config_json` is sealed.
    pub gateway_rows: usize,
    /// `webhook_endpoints_local` rows whose whole `secret_ciphertext` is sealed.
    pub webhook_rows: usize,
    /// Rows actually rewritten (always 0 in a report walk).
    pub rewritten: usize,
    /// Rows the rewrite could not read under any candidate key.
    pub unreadable: usize,
    /// Rows that do not open under the current key alone (verification only).
    pub not_under_current: usize,
}

impl SweepTally {
    /// Every in-scope row, across all seven shapes.
    pub(crate) fn total_rows(&self) -> usize {
        self.settings_rows
            + self.license_rows
            + self.smtp_rows
            + self.profile_rows
            + self.cloud_export_rows
            + self.gateway_rows
            + self.webhook_rows
    }

    /// Count one in-scope row, hand it to `visit`, and record the outcome.
    ///
    /// A row with nothing sealed is NOT in scope and is not counted: it cannot
    /// depend on the outgoing key, so retiring that key cannot affect it. Any
    /// shape can be in that state — an SMTP `password` member absent, null, or
    /// empty, a cleared whole-value row holding the empty string — and the
    /// check is written against
    /// [`SweepTarget::sealed_value`] rather than against the shape, so the report
    /// and the sweep cannot disagree about which rows are in scope.
    fn record(
        &mut self,
        conn: &Connection,
        target: &SweepTarget,
        stored: &str,
        visit: &mut impl FnMut(&SweepTarget, &str) -> Result<VisitOutcome>,
    ) -> Result<()> {
        if target.sealed_value(stored).is_none() {
            return Ok(());
        }
        match target {
            SweepTarget::SettingsValue {
                family: AtRestFamily::LicenseApiKey,
                ..
            } => self.license_rows += 1,
            SweepTarget::SettingsValue { .. } => self.settings_rows += 1,
            SweepTarget::SmtpPasswordField { .. } => self.smtp_rows += 1,
            SweepTarget::ProfileColumn { .. } => self.profile_rows += 1,
            SweepTarget::CloudExportCredentialField { .. } => self.cloud_export_rows += 1,
            SweepTarget::PaymentGatewayConfig { .. } => self.gateway_rows += 1,
            SweepTarget::WebhookSecret { .. } => self.webhook_rows += 1,
        }
        apply_outcome(conn, target, visit(target, stored)?, self)
    }
}

/// Walk every install-key-derived row in the store, across the seven shapes,
/// calling `visit` with each row's CURRENT stored form.
///
/// The `settings` and `users` rows are read into memory before any write, because
/// a `SELECT` being iterated on a connection cannot safely have `UPDATE`s
/// interleaved with it. The values held there are ciphertext, which the
/// application holds anyway.
///
/// Returns what was seen and done. Nothing derived from a value is returned or
/// logged.
pub(crate) fn walk_at_rest_rows(
    conn: &Connection,
    mut visit: impl FnMut(&SweepTarget, &str) -> Result<VisitOutcome>,
) -> Result<SweepTally> {
    let mut tally = SweepTally::default();

    // Shapes (i) and (ii): the `settings` table, whole-row families first.
    let settings: Vec<(String, String)> = {
        let sql = format!("SELECT key, value FROM {SETTINGS_TABLE}");
        let mut stmt = conn
            .prepare(&sql)
            .with_context(|| format!("reading the {SETTINGS_TABLE} table"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .with_context(|| format!("reading the {SETTINGS_TABLE} table"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .with_context(|| format!("reading the {SETTINGS_TABLE} table"))?
    };
    for (key, stored) in &settings {
        let target = if let Some(family) = settings_family(key) {
            SweepTarget::SettingsValue {
                key: key.clone(),
                family,
            }
        } else if is_smtp_config_key(key) {
            SweepTarget::SmtpPasswordField { key: key.clone() }
        } else if is_cloud_export_config_key(key) {
            SweepTarget::CloudExportCredentialField { key: key.clone() }
        } else {
            continue;
        };
        tally.record(conn, &target, stored, &mut visit)?;
    }

    // Shape (iii): the sealed `users` columns.
    let users: Vec<(String, Option<String>, Option<String>)> = {
        let sql = format!("SELECT id, national_id, monthly_take_home_minor FROM {USERS_TABLE}");
        let mut stmt = conn
            .prepare(&sql)
            .with_context(|| format!("reading the {USERS_TABLE} table"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, Option<String>>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .with_context(|| format!("reading the {USERS_TABLE} table"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .with_context(|| format!("reading the {USERS_TABLE} table"))?
    };
    for (user_id, national_id, pay) in &users {
        for (column, raw) in [(PROFILE_COLUMNS[0], national_id), (PROFILE_COLUMNS[1], pay)] {
            // An absent or empty column carries nothing sealed: NULL means the
            // field was never set, and the empty string is how a cleared one is
            // stored. Neither can depend on the outgoing key.
            let Some(stored) = raw.as_deref().filter(|value| !value.is_empty()) else {
                continue;
            };
            let target = SweepTarget::ProfileColumn {
                user_id: user_id.clone(),
                column,
            };
            tally.record(conn, &target, stored, &mut visit)?;
        }
    }

    // Shape (v): the whole sealed column of every payment gateway row.
    let gateways: Vec<(String, String)> = {
        let sql =
            format!("SELECT id, {PAYMENT_GATEWAY_CONFIG_COLUMN} FROM {PAYMENT_GATEWAYS_TABLE}");
        let mut stmt = conn
            .prepare(&sql)
            .with_context(|| format!("reading the {PAYMENT_GATEWAYS_TABLE} table"))?;
        let rows = stmt
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
            .with_context(|| format!("reading the {PAYMENT_GATEWAYS_TABLE} table"))?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
            .with_context(|| format!("reading the {PAYMENT_GATEWAYS_TABLE} table"))?
    };
    for (id, config_json) in &gateways {
        let target = SweepTarget::PaymentGatewayConfig { id: id.clone() };
        tally.record(conn, &target, config_json, &mut visit)?;
    }

    // Shape (vii): the whole sealed secret column of every webhook endpoint
    // row — when the registry table exists in this file at all. It is
    // authoritative only in the global DB and created in every file, so a
    // store predating the registry migration simply has no table; that
    // absence is zero rows, never a failed rotation. A table that IS
    // present but lacks the sealed column is a different matter: the query
    // below fails loudly rather than stranding rows it cannot see.
    let webhook_table_present: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            params![WEBHOOK_ENDPOINTS_TABLE],
            |row| row.get(0),
        )
        .with_context(|| format!("looking for the {WEBHOOK_ENDPOINTS_TABLE} table"))?;
    if webhook_table_present > 0 {
        let endpoints: Vec<(String, Option<String>)> = {
            let sql = format!("SELECT id, {WEBHOOK_SECRET_COLUMN} FROM {WEBHOOK_ENDPOINTS_TABLE}");
            let mut stmt = conn
                .prepare(&sql)
                .with_context(|| format!("reading the {WEBHOOK_ENDPOINTS_TABLE} table"))?;
            let rows = stmt
                .query_map([], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
                })
                .with_context(|| format!("reading the {WEBHOOK_ENDPOINTS_TABLE} table"))?;
            rows.collect::<rusqlite::Result<Vec<_>>>()
                .with_context(|| format!("reading the {WEBHOOK_ENDPOINTS_TABLE} table"))?
        };
        for (id, secret_ciphertext) in &endpoints {
            // NULL or empty carries nothing sealed, as with the profile
            // columns: it cannot depend on the outgoing key.
            let Some(stored) = secret_ciphertext
                .as_deref()
                .filter(|value| !value.is_empty())
            else {
                continue;
            };
            let target = SweepTarget::WebhookSecret { id: id.clone() };
            tally.record(conn, &target, stored, &mut visit)?;
        }
    }

    Ok(tally)
}

/// Carry out one row's [`VisitOutcome`]: write when told to, count what happened.
fn apply_outcome(
    conn: &Connection,
    target: &SweepTarget,
    outcome: VisitOutcome,
    tally: &mut SweepTally,
) -> Result<()> {
    match outcome {
        VisitOutcome::Skip => {}
        VisitOutcome::Unreadable => tally.unreadable += 1,
        VisitOutcome::NotUnderCurrentKey => tally.not_under_current += 1,
        VisitOutcome::Write(new_value) => {
            if write_target(conn, target, &new_value)? {
                tally.rewritten += 1;
            }
        }
    }
    Ok(())
}

/// Write `new_value` over the row `target` names. Returns whether a row matched.
fn write_target(conn: &Connection, target: &SweepTarget, new_value: &str) -> Result<bool> {
    let changed = match target {
        SweepTarget::SettingsValue { key, .. }
        | SweepTarget::SmtpPasswordField { key }
        | SweepTarget::CloudExportCredentialField { key } => conn
            .execute(
                &format!("UPDATE {SETTINGS_TABLE} SET value = ?1 WHERE key = ?2"),
                params![new_value, key],
            )
            .with_context(|| format!("rewriting the {SETTINGS_TABLE} row for {key}"))?,
        SweepTarget::PaymentGatewayConfig { id } => conn
            .execute(
                &format!(
                    "UPDATE {PAYMENT_GATEWAYS_TABLE} SET {PAYMENT_GATEWAY_CONFIG_COLUMN} = ?1                      WHERE id = ?2"
                ),
                params![new_value, id],
            )
            .with_context(|| format!("rewriting the {PAYMENT_GATEWAYS_TABLE} row for {id}"))?,
        SweepTarget::WebhookSecret { id } => conn
            .execute(
                &format!(
                    "UPDATE {WEBHOOK_ENDPOINTS_TABLE} SET {WEBHOOK_SECRET_COLUMN} = ?1 \
                     WHERE id = ?2"
                ),
                params![new_value, id],
            )
            .with_context(|| format!("rewriting the {WEBHOOK_ENDPOINTS_TABLE} row for {id}"))?,
        SweepTarget::ProfileColumn { user_id, column } => conn
            .execute(
                // `column` comes from PROFILE_COLUMNS, a fixed `&'static str`
                // array, so it can never carry caller input into the statement.
                &format!("UPDATE {USERS_TABLE} SET {column} = ?1 WHERE id = ?2"),
                params![new_value, user_id],
            )
            .with_context(|| format!("rewriting {USERS_TABLE}.{column} for a user row"))?,
    };
    Ok(changed > 0)
}

/// The re-encrypt visitor: rewrap each row's sealed value under the current key.
///
/// `machine_id` is the persisted installation identity a PRE-M3c `license.api_key`
/// row was sealed under. It is read once by [`rotate_at_rest_rows`] and passed in
/// rather than looked up per row; every other family ignores it.
pub(crate) fn rewrap_visitor(
    target: &SweepTarget,
    stored: &str,
    machine_id: Option<&str>,
) -> Result<VisitOutcome> {
    let Some(sealed) = target.sealed_value(stored) else {
        return Ok(VisitOutcome::Skip);
    };
    if target.family() == AtRestFamily::LicenseApiKey {
        return rewrap_license_row(&sealed, machine_id);
    }
    match rewrap(target.family(), &sealed) {
        Ok(Some(new_sealed)) => {
            let row_value = match target {
                SweepTarget::SmtpPasswordField { .. } => rebuild_smtp_blob(stored, &new_sealed)?,
                SweepTarget::CloudExportCredentialField { .. } => {
                    rebuild_cloud_export_blob(stored, &new_sealed)?
                }
                _ => new_sealed,
            };
            Ok(VisitOutcome::Write(row_value))
        }
        // Unreadable under every candidate key: pre-existing damage. Left alone,
        // counted, and never treated as a reason to destroy the row.
        Ok(None) => Ok(VisitOutcome::Unreadable),
        Err(e) => Err(anyhow::Error::new(e).context("re-encrypting an at-rest value")),
    }
}

/// Re-seal one `license.api_key` row for the rotation, or REFUSE the rotation.
///
/// `rewrap_license_api_key` asks the licence reader's full candidate chain — the
/// M3c install/master family (current install key, the parked previous key, the
/// portable legacy closure, the master key) and the retired machine-id derivation
/// — so both a post-M3c row and a pre-M3c machine-bound row are migrated by the
/// same step. An already-current row is a `Skip`, which is what lets an
/// interrupted rotation resume without rewriting it.
///
/// An unreadable row is an ERROR, deliberately unlike every other family: the
/// licence credential is what renewals and support authenticate with, so a
/// rotation that cannot move it must fail loudly BEFORE the outgoing key is
/// retired (this error rolls the transaction back; `run_rekey` never reaches
/// `retire_previous_install_key`), rather than report a clean sweep over a row it
/// silently leaves behind.
fn rewrap_license_row(stored: &str, machine_id: Option<&str>) -> Result<VisitOutcome> {
    match rewrap_license_api_key(stored, machine_id) {
        Ok(Some(sealed)) => Ok(VisitOutcome::Write(sealed)),
        Ok(None) => Ok(VisitOutcome::Skip),
        Err(e) => bail!(
            "settings.license.api_key is readable but could not be re-sealed under the new \
             install key ({e}). The rotation is REFUSED and nothing was committed: the \
             transaction is rolled back and the outgoing key is still parked, so both keys \
             remain in the keychain and every row still reads. Retiring the old key here \
             would make the licence credential undecryptable and break renewals and support."
        ),
    }
}

/// The verification visitor: does this row open under the CURRENT key alone?
pub(crate) fn verify_visitor(target: &SweepTarget, stored: &str) -> Result<VisitOutcome> {
    let Some(sealed) = target.sealed_value(stored) else {
        return Ok(VisitOutcome::Skip);
    };
    Ok(if opens_under_current_key_only(target.family(), &sealed) {
        VisitOutcome::Skip
    } else {
        VisitOutcome::NotUnderCurrentKey
    })
}

/// What one completed rotation did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RotationOutcome {
    /// The sweep's own tally.
    pub swept: SweepTally,
    /// The verification's tally, run inside the same transaction.
    pub verified: SweepTally,
}

/// Re-encrypt every in-scope row under the current key, in ONE transaction, and
/// verify it before committing.
///
/// # Why the verification is inside the transaction
///
/// A commit before the check would leave a store half-converted on a failure,
/// with the two counts disagreeing and no way to tell which rows were done. Doing
/// both inside one transaction makes the unit "all rows converted and verified,
/// or none of them" — and a rollback is harmless, because the keychain still holds
/// both keys and every row therefore still reads.
///
/// # The one failure that is allowed to commit nothing
///
/// A row that no candidate key can open was already damaged before this ran; the
/// sweep counts it as `unreadable` and leaves it. Verification sees the same row
/// through the same [`SweepTarget::sealed_value`] gate and counts it as
/// `not_under_current`, so a clean run has the two numbers EQUAL. Any other
/// relation means the two instruments disagree about the store, which is a reason
/// to keep the outgoing key rather than to trust the sweep.
///
/// # Errors
///
/// A read/write failure, an encrypt failure, or the disagreement above — in every
/// case the transaction rolls back and the caller must not retire the outgoing
/// key.
pub(crate) fn rotate_at_rest_rows(conn: &Connection) -> Result<RotationOutcome> {
    let tx = conn
        .unchecked_transaction()
        .context("beginning the rekey transaction")?;
    // The machine id is the legacy read candidate for `license.api_key`; it is a
    // persisted setting, not the hardware fingerprint, and it is read INSIDE the
    // transaction so the sweep sees the same store it rewrites.
    let machine_id = Settings::get(&tx, keys::MACHINE_ID)
        .context("reading the machine id that pre-M3c licence rows were sealed under")?
        .filter(|id| !id.is_empty());
    let swept = walk_at_rest_rows(&tx, |target, stored| {
        rewrap_visitor(target, stored, machine_id.as_deref())
    })?;
    let verified = walk_at_rest_rows(&tx, verify_visitor)?;
    if verified.not_under_current != swept.unreadable {
        bail!(
            "the sweep rewrote {} row(s), but {} row(s) still do not open under the new key \
             while the sweep found {} unreadable before it ran. The two counts disagree, so \
             the transaction is rolled back and the outgoing key is NOT retired. Nothing is \
             lost: both keys are still in the keychain, so every row still reads.",
            swept.rewritten,
            verified.not_under_current,
            swept.unreadable
        );
    }
    tx.commit().context("committing the rekey sweep")?;
    Ok(RotationOutcome { swept, verified })
}

/// Refuse a database that is not a store BEFORE rotating anything.
///
/// The same footgun the sibling report commands guard: `--db` defaults to
/// `var/kasir.db` (relative to the working directory) and `Connection::open` CREATES a missing
/// path. For a rotation that is worse than a misleading report — the operator
/// would be told a rotation succeeded against a file the command had just made.
/// `commands::open_store_for_rekey` refuses the missing path upstream; this is the
/// second line of defence, about the CONTENTS.
pub(crate) fn require_rekey_database(conn: &Connection) -> Result<()> {
    let path = conn
        .path()
        .map(|p| p.to_string())
        .unwrap_or_else(|| "<unknown path>".to_string());
    for table in [SETTINGS_TABLE, USERS_TABLE, PAYMENT_GATEWAYS_TABLE] {
        let present: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                params![table],
                |row| row.get(0),
            )
            .with_context(|| format!("looking for the {table} table"))?;
        if present == 0 {
            bail!(
                "the database at {path} has no {table} table, so it is not a migrated kasir.mu \
                 store and a rotation against it would re-encrypt nothing while reporting \
                 success. Note that --db defaults to var/kasir.db relative to the working directory and \
                 opening a MISSING path CREATES one, so this file may have been made by the \
                 very command meant to rotate it. Point --db at a real store, or take a copy \
                 first with kasir backup --output <copy.db> and run this against the copy."
            );
        }
    }
    Ok(())
}

/// `kasir rekey` — report what is in scope, or rotate it with `--confirm`.
pub(crate) fn run_rekey(conn: &Connection, args: &RekeyArgs) -> Result<()> {
    require_rekey_database(conn)?;

    let keyring = kasirmu_security::default_keyring()
        .context("opening the OS keychain that holds the per-install at-rest key")?;
    run_rekey_with_keyring(conn, args, keyring.as_ref())
}

/// [`run_rekey`] against an explicit keyring, so the report and refusal arms
/// can be exercised without the host OS keychain. Production passes the
/// platform keyring; the ordering and refusals below are the command's.
pub(crate) fn run_rekey_with_keyring(
    conn: &Connection,
    args: &RekeyArgs,
    keyring: &dyn Keyring,
) -> Result<()> {
    require_rekey_database(conn)?;

    let durable = keyring.is_durable();
    let parked = keyring
        .get_secret(INSTALL_KEY_PREV_ENTRY)
        .context("reading the parked-key entry")?;

    // The report walk never rewraps, so it needs no key installed and writes
    // nothing: it answers "what is in scope", which is a question about the store.
    let scope = walk_at_rest_rows(conn, |_, _| Ok(VisitOutcome::Skip))?;

    println!("{}", LONG_HELP.as_str());
    println!();
    println!(
        "Keychain: {}",
        if durable {
            "durable — a rotation can be performed here"
        } else {
            "NOT DURABLE — a rotation is refused here"
        }
    );
    println!(
        "Rotation in flight: {}",
        if parked.is_some() {
            format!(
                "YES — a key is parked at {INSTALL_KEY_PREV_ENTRY}. --confirm will RESUME that \
                 rotation (re-sweep and retire the parked key), not start a new one."
            )
        } else {
            "no".to_string()
        }
    );
    println!();
    println!("In scope in this store — every row that derives from the install key:");
    println!(
        "{:>6}  settings row(s), whole value sealed (sync_api_key, sync_terminal_secret, \
         pg_sync.password, rate_sync.api_key, lan_server.psk, local_api.secret, \
         local_api.lan_tls_key)",
        scope.settings_rows
    );
    println!(
        "{:>6}  settings.license.api_key row(s), whole value sealed by the install/master \
         family (a pre-M3c machine-bound row is migrated here; one that cannot be migrated \
         REFUSES the rotation before any key is retired)",
        scope.license_rows
    );
    println!(
        "{:>6}  settings.smtp_config row(s) carrying a sealed password field",
        scope.smtp_rows
    );
    println!(
        "{:>6}  users column(s) sealed by the profile family ({})",
        scope.profile_rows,
        PROFILE_COLUMNS.join(", ")
    );
    println!(
        "{:>6}  settings.cloud_export_config row(s) carrying a sealed credential field",
        scope.cloud_export_rows
    );
    println!(
        "{:>6}  {PAYMENT_GATEWAYS_TABLE} row(s) whose whole {PAYMENT_GATEWAY_CONFIG_COLUMN} is          sealed",
        scope.gateway_rows
    );
    println!(
        "{:>6}  {WEBHOOK_ENDPOINTS_TABLE} row(s) whose whole {WEBHOOK_SECRET_COLUMN} is sealed \
         (zero when this store has no webhook registry table yet)",
        scope.webhook_rows
    );
    println!("{:>6}  TOTAL", scope.total_rows());
    println!();
    println!("{OUT_OF_SCOPE_NOTE}");
    println!();

    if !args.confirm {
        println!(
            "NOTHING ROTATED — a bare invocation only reports. Re-run with --confirm to rotate."
        );
        println!("{BYTES_NOT_CONTENT}");
        return Ok(());
    }

    // Checked before ANY keychain write: a rotation into a non-durable store is
    // the hazard the whole per-install key exists to avoid.
    if !durable {
        bail!("{NON_DURABLE_REFUSAL}");
    }

    // Resume an interrupted rotation rather than refusing: `begin_install_key_rotation`
    // is right to refuse a silent restart, but the operator would otherwise be
    // stuck with two keys on disk and no way to finish the sweep.
    let rotation = if parked.is_some() {
        resume_install_key_rotation(keyring).context("resuming the interrupted rotation")?
    } else {
        begin_install_key_rotation(keyring).context("beginning the rotation")?
    };

    finish_confirmed_rotation(
        conn,
        keyring,
        rotation,
        kasirmu_core::crypto::set_install_key,
        kasirmu_core::crypto::set_previous_install_key,
    )
}

/// The tail of a confirmed rotation, once the keychain holds both keys:
/// install both, sweep and verify in one transaction, retire the parked key
/// LAST, then report.
///
/// The two installers are parameters because the production setters write
/// process-global `OnceLock`s — first-call-wins, impossible to undo — so the
/// ordering this function exists to guarantee (retire only after a verified
/// sweep; a refusal anywhere keeps the parked key) could otherwise only be
/// exercised by a real rotation against a real keychain. Production passes
/// the real setters; tests pass recording stand-ins and drive the same body.
fn finish_confirmed_rotation(
    conn: &Connection,
    keyring: &dyn Keyring,
    rotation: InstallKeyRotation,
    install_current: impl FnOnce([u8; 32]) -> bool,
    install_previous: impl FnOnce([u8; 32]) -> bool,
) -> Result<()> {
    // CRITICAL ORDERING: `set_install_key` is first-call-wins for the whole
    // process, so both keys must be installed before ANY other crypto call. The
    // parked key is installed as a READ candidate only; `portable_key` never
    // consults it, so no write can land under the outgoing key.
    if !install_current(rotation.new_secret) {
        bail!(
            "an install key was already installed in this process before the rotation began, so \
             a sweep would re-encrypt under the wrong key. This is a programming error, not a \
             store problem. Nothing was swept; both keys are in the keychain and every row still \
             reads. Run `kasir rekey --confirm` as its own command."
        );
    }
    if let Some(outgoing) = rotation.outgoing
        && !install_previous(outgoing)
    {
        bail!(
            "the outgoing key could not be installed as a read candidate, so rows still under it \
             would read as unreadable and the sweep would leave them behind. Nothing was swept; \
             both keys are in the keychain and every row still reads."
        );
    }

    let outcome = rotate_at_rest_rows(conn)?;
    let retired = retire_previous_install_key(keyring)
        .context("retiring the outgoing key after a verified sweep")?;

    println!("ROTATED. The per-install at-rest key has been replaced.");
    println!(
        "  re-encrypted {} of {} in-scope row(s) ({} settings whole-value, {} licence \
         api_key, {} smtp password field, {} profile column, {} cloud export credential \
         field, {} gateway config, {} webhook secret).",
        outcome.swept.rewritten,
        outcome.swept.total_rows(),
        outcome.swept.settings_rows,
        outcome.swept.license_rows,
        outcome.swept.smtp_rows,
        outcome.swept.profile_rows,
        outcome.swept.cloud_export_rows,
        outcome.swept.gateway_rows,
        outcome.swept.webhook_rows
    );
    if outcome.swept.unreadable > 0 {
        println!(
            "  {} row(s) were already unreadable under EVERY candidate key before this ran and \
             were left byte-identical. Retiring the outgoing key does not make them worse — they \
             were already unopenable — but they are still unopenable now. Use `kasir \
             credential-deltas` to see them by key name.",
            outcome.swept.unreadable
        );
    }
    println!(
        "  verification: {} row(s) do not open under the new key alone, matching the {} found \
         unreadable before the sweep.",
        outcome.verified.not_under_current, outcome.swept.unreadable
    );
    if retired {
        println!("  the parked outgoing key has been retired; the rotation is complete.");
    } else {
        println!(
            "  NOTE: no parked key was found to retire, which means this rotation promoted a \
             first key for an install that had none."
        );
    }
    println!();
    println!(
        "Whole-file copies (.db / .backup.db) taken before now keep their old ciphertext and are \
         NOT re-encrypted by this command; they were already readable only with the key that \
         sealed them."
    );
    Ok(())
}

#[cfg(test)]
#[path = "rekey_tests.rs"]
mod tests;
