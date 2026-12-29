//! Setup bridge module (Wave E).
//!
//! Bodies extracted verbatim from
//! apps/desktop-tauri/src/commands/setup.rs (Wave E slice E8). The only
//! rewrites are mechanical: `state.*` → `ctx.*` and `AppError::` →
//! `BridgeError::`. Settings keys, transaction boundaries, gate order and
//! log lines are byte-identical to the original command bodies.

use kasirmu_core::db::provisioning::{LocationKind, ProvisioningMode, ProvisioningRecord};
use kasirmu_core::{Settings, Store};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── Args ─────────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
/// Completesetupargs.
pub struct CompleteSetupArgs {
    /// Store preset name (e.g. `"simple-retail"`, `"restaurant"`).
    pub preset: String,
    /// Enabled feature keys (kebab-case, e.g. `"cash-payment"`).
    pub features: Vec<String>,
    /// ISO-4217 default currency code (e.g. `"IDR"`, `"USD"`).
    #[serde(default = "default_currency")]
    pub default_currency: String,
}

fn default_currency() -> String {
    "IDR".to_string()
}

// ── Response types ───────────────────────────────────────────────────

#[derive(Debug, Serialize)]
/// Setupstatus.
pub struct SetupStatus {
    /// Whether the setup wizard has been completed.
    pub completed: bool,
    /// The store preset name, if set.
    pub preset: Option<String>,
}

// ── Provisioning (ADR #56 §2.1/§2.2) ────────────────────────────────

/// The first-run state of one terminal, as the shell reads it.
///
/// A tagged enum rather than a boolean pair: the two states are mutually
/// exclusive at the type level, so a shell cannot render "provisioned" and
/// "unprovisioned" at once, and there is no third value a partial read could
/// invent. `state` is the tag; the payload carries what a provisioned terminal
/// needs to route (its location, owner and region).
#[derive(Debug, Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FirstRunStateDto {
    /// No provisioning row for this terminal — run the provisioning flow.
    Unprovisioned,
    /// A row exists; the session decides which screen renders.
    Provisioned {
        /// The location this terminal belongs to.
        location_id: Option<String>,
        /// The bootstrapped owner.
        owner_user_id: Option<String>,
        /// `local` or `linked` (ADR #56 §2.4).
        mode: String,
        /// Residency mirror — which deployment holds this tenant's data.
        home_region: String,
        /// The licence server's tenant id; `null` on a `local` install.
        tenant_id: Option<String>,
    },
}

impl FirstRunStateDto {
    /// The unprovisioned state, for a terminal with no row.
    #[must_use]
    pub fn unprovisioned() -> Self {
        Self::Unprovisioned
    }

    /// Project a stored record into the wire shape.
    #[must_use]
    pub fn provisioned(rec: &ProvisioningRecord) -> Self {
        Self::Provisioned {
            location_id: rec.location_id.clone(),
            owner_user_id: rec.owner_user_id.clone(),
            mode: rec.mode.as_str().to_owned(),
            home_region: rec.home_region.clone(),
            tenant_id: rec.tenant_id.clone(),
        }
    }
}

/// What `provision_device` created, for the shell to route with.
#[derive(Debug, Serialize, specta::Type)]
pub struct ProvisionDeviceResultDto {
    /// The terminal this record belongs to.
    pub terminal_id: String,
    /// The location provisioning created.
    pub location_id: String,
    /// The owner provisioning created.
    pub owner_user_id: String,
    /// True on a fresh provision, false when an existing row was replayed.
    ///
    /// The shell distinguishes "welcome" from "already set up" on this rather
    /// than by comparing rows, so a retry is visibly a retry.
    pub created: bool,
    /// `local` or `linked`.
    pub mode: String,
    /// Residency mirror.
    pub home_region: String,
}

impl From<&kasirmu_core::db::provisioning::ProvisionDeviceResult> for ProvisionDeviceResultDto {
    fn from(r: &kasirmu_core::db::provisioning::ProvisionDeviceResult) -> Self {
        Self {
            terminal_id: r.record.terminal_id.clone(),
            location_id: r.location_id.clone(),
            owner_user_id: r.owner_user_id.clone(),
            created: r.created,
            mode: r.record.mode.as_str().to_owned(),
            home_region: r.record.home_region.clone(),
        }
    }
}

impl From<ProvisionDeviceArgs> for kasirmu_core::db::provisioning::ProvisionDeviceArgs {
    fn from(a: ProvisionDeviceArgs) -> Self {
        Self {
            terminal_id: a.terminal_id,
            location_name: a.location_name,
            currency: a.currency,
            timezone: a.timezone,
            owner_username: a.owner_username,
            owner_display_name: a.owner_display_name,
            owner_pin: a.owner_pin,
            preset: a.preset,
            features: a.features,
            location_kind: a.location_kind,
            mode: a.mode,
            tenant_id: a.tenant_id,
            device_credential_id: a.device_credential_id,
            tax_preset: a.tax_preset,
            seed_sample_products: a.seed_sample_products,
        }
    }
}

/// The wire shape for `provision_device` (ADR #56 §2.1/§2.2).
///
/// Deserialized from the shell, then converted into the core args. Kept as its
/// own type so the IPC contract can stay `serde`-friendly (a `local` install
/// sends no `tenant_id`) while the core type keeps every field explicit.
#[derive(Deserialize, specta::Type)]
pub struct ProvisionDeviceArgs {
    /// `terminals.device_id` — this device.
    pub terminal_id: String,
    /// The location's display name.
    pub location_name: String,
    /// ISO-4217 currency.
    pub currency: String,
    /// IANA timezone.
    pub timezone: String,
    /// Owner login name.
    pub owner_username: String,
    /// Owner display name.
    pub owner_display_name: String,
    /// Owner PIN (>= 4 characters).
    pub owner_pin: String,
    /// Store-type preset (`simple-retail`, `restaurant`, ...).
    pub preset: String,
    /// Enabled feature keys for that preset.
    #[serde(default)]
    pub features: Vec<String>,
    /// `retail` or `restaurant` — selects the workspace topology.
    pub location_kind: LocationKind,
    /// `local` or `linked`.
    pub mode: ProvisioningMode,
    /// The licence server's tenant id; required for `linked`.
    #[serde(default)]
    pub tenant_id: Option<String>,
    /// The device credential; required for `linked`.
    #[serde(default)]
    pub device_credential_id: Option<String>,
    /// Tax configuration preset ('ppn11', 'ppn11_service5', 'tax_free').
    #[serde(default)]
    pub tax_preset: Option<String>,
    /// Whether to seed 5 starter sample products.
    #[serde(default)]
    pub seed_sample_products: Option<bool>,
}

/// Redacted: secret-named fields never print (check-secret-debug gate).
impl std::fmt::Debug for ProvisionDeviceArgs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProvisionDeviceArgs")
            .field("terminal_id", &self.terminal_id)
            .field("location_name", &self.location_name)
            .field("currency", &self.currency)
            .field("timezone", &self.timezone)
            .field("owner_username", &self.owner_username)
            .field("owner_display_name", &self.owner_display_name)
            .field("owner_pin", &"<redacted>")
            .field("preset", &self.preset)
            .field("features", &self.features)
            .field("location_kind", &self.location_kind)
            .field("mode", &self.mode)
            .field("tenant_id", &self.tenant_id)
            .field("device_credential_id", &self.device_credential_id)
            .field("tax_preset", &self.tax_preset)
            .field("seed_sample_products", &self.seed_sample_products)
            .finish()
    }
}

// ── Response types ───────────────────────────────────────────────────

/// The enabled feature keys returned by `get_enabled_features`.
#[derive(Debug, Serialize, specta::Type)]
pub struct EnabledFeaturesResult {
    /// Kebab-case feature keys (e.g. `"cash-payment"`, `"barcode-scanning"`).
    pub features: Vec<String>,
}

// ── Operations ───────────────────────────────────────────────────────

/// Return the list of currently-enabled feature keys.
///
/// The front-end calls this once on mount to decide which nav items
/// and UI elements to show/hide.
pub async fn get_enabled_features(
    ctx: &BridgeCtx<'_>,
) -> Result<EnabledFeaturesResult, BridgeError> {
    let conn = ctx.lock_global().await;
    let registry = Settings::load_features(&conn)?;

    let features: Vec<String> = registry
        .enabled_features()
        .map(|f| kasirmu_core::features::feature_key(f).to_string())
        .collect();

    Ok(EnabledFeaturesResult { features })
}

/// Return the feature keys a store-type preset enables.
///
/// First-run provisioning asks the merchant for a store type (`ProvisioningFlow`
/// step 1) and must send the resulting feature set to `provision_device`. The
/// preset→features fact lives in `kasirmu_core::features::preset_feature_keys`;
/// this exposes it so the UI does not carry a second copy of the lists — which
/// is exactly the drift `ProvisionDeviceArgs::preset`'s own doc warns against.
///
/// No session is required: the flow calls this BEFORE any account exists, the
/// same pre-session position as `get_first_run_state`. The answer is a static
/// table rather than tenant state, so there is nothing to authorise.
pub async fn get_preset_features(
    _ctx: &BridgeCtx<'_>,
    preset: String,
) -> Result<EnabledFeaturesResult, BridgeError> {
    kasirmu_core::features::preset_feature_keys(&preset)
        .map(|features| EnabledFeaturesResult { features })
        .ok_or_else(|| BridgeError::Invalid(format!("unknown store preset: {preset}")))
}

// ── Retired by ADR #56 §2.2 ──────────────────────────────────────────
//
// `complete_setup` was REMOVED here. It wrote exactly the two booleans §2.1
// retires (steps 5 and 7 below, `SETUP_COMPLETE` and `SHOW_SETUP_WIZARD`), and
// once both shells' first-run path calls `provision_device` nothing invoked it:
// the wizard that used to call it is no longer on the critical path (§2.3).
//
// The effective content it persisted is NOT lost — `provision_device` step 5
// writes the feature rows, the preset and the default currency from the same
// statement list, inside the transaction that also creates the location and
// the owner. What is gone is the pair of writes that let a terminal claim to
// be set up without being provisioned.

/// The first-run state for one terminal (ADR #56 §2.1).
///
/// Replaces `get_setup_status`. The old read reported a BOOLEAN derived from
/// the `show_setup_wizard` dismissal key, which a failed read could forge in
/// either direction — that is why the shells carried a boot-retry workaround
/// for a lost IPC response. This returns the provisioning row instead: an
/// unreadable database yields no row, and no row means unprovisioned, so a
/// retry is an ordinary idempotent re-read rather than a guess.
///
/// The shell renders from this: `unprovisioned` runs the provisioning flow,
/// `provisioned` routes to a session (or the login screen when there is none).
///
/// # The runtime legacy backfill, and why it lives HERE
///
/// `20261008_provisioning_legacy_backfill.sql` writes the missing row from SQL,
/// keyed on `terminals.device_id` — the only SQL-readable spelling of the
/// hostname. A legacy install that never registered a terminal row has no such
/// spelling, so that migration is inert for it and an already-set-up device
/// re-enters onboarding on every boot. `terminal_id` HERE is that hostname
/// (`get_device_id`), so the same rule can be applied where the SQL could not:
/// a terminal with no row whose legacy signal proves the pre-#56 wizard
/// completed gets its row written now, and reads as provisioned immediately.
///
/// The predicate is the migration's, and it is deliberately the same three
/// facts: the key exists, its value is exactly `"false"`, and nothing else. A
/// MISSING key or any other value leaves the device `Unprovisioned` — a forged
/// row would silently skip onboarding for a genuinely new device, which is
/// strictly worse than the bug this closes.
///
/// The write is `Store::provision_terminal`, which returns the existing row
/// unchanged when one exists (an `INSERT` guarded by a read, in the same
/// connection), so this is idempotent and can never overwrite or duplicate.
///
/// The row is shaped exactly as the migration's: `mode = 'local'`, `home_region
/// = 'global'` (§Q6), and NULL tenant / owner / device — the legacy install had
/// no licence-server tenant, no SQL-provable owner identity and no credential,
/// so claiming any of them would be a guess. `location_id` is carried only
/// when the device's own `terminals` row resolves it AND the `locations` row
/// still exists, mirroring the migration's correlated subquery that yields NULL
/// rather than a dangling id.
pub async fn get_first_run_state(
    ctx: &BridgeCtx<'_>,
    terminal_id: &str,
) -> Result<FirstRunStateDto, BridgeError> {
    let db = ctx.lock_global().await;
    let store = Store::new(&db);

    Ok(match store.get_provisioning(terminal_id)? {
        None => match backfill_legacy_provisioning(&store, terminal_id)? {
            Some(rec) => FirstRunStateDto::provisioned(&rec),
            None => FirstRunStateDto::unprovisioned(),
        },
        Some(rec) => FirstRunStateDto::provisioned(&rec),
    })
}

/// Write the provisioning row a legacy (pre-ADR-#56) install is missing.
///
/// Returns the stored record when the legacy signal proves the retired wizard
/// completed this device's setup, and `None` in every other case — including
/// the one that matters most: a device with no `store.show_setup_wizard` key,
/// which is every fresh ADR-#56 install (`provision_device` deliberately does
/// not write that key, and no migration seeds one).
///
/// Only `"false"` counts. That exact value was written by the two retired
/// commands — `complete_setup` step 7 and `dismiss_setup_wizard` — and by
/// nothing else, so it is a legacy-ONLY fact; `"true"` is the wizard's "show me"
/// state and is not a completion.
fn backfill_legacy_provisioning(
    store: &Store<'_>,
    terminal_id: &str,
) -> Result<Option<ProvisioningRecord>, BridgeError> {
    let completed = Settings::get(
        store.conn(),
        kasirmu_core::settings::keys::SHOW_SETUP_WIZARD,
    )?
    .is_some_and(|v| v == "false");
    if !completed {
        return Ok(None);
    }

    // The location binding, and only when it still RESOLVES. `provisioning.location_id`
    // is a FOREIGN KEY, so a stale binding must yield NULL rather than a dangling
    // id — the same guard the migration's correlated subquery applies. A failed
    // read is NOT a missing location: `.ok().flatten().is_some()` would turn a
    // database fault into a NULL binding that the backfill then persists for
    // good (the row is written once and never overwritten), silently detaching
    // the device from its location. Propagate the error instead.
    let bound = match store.get_terminal_by_device_id(terminal_id)? {
        Some(t) => match store.get_terminal_bound_location(&t.id)? {
            Some(id) if store.get_location_profile(&id)?.is_some() => Some(id),
            _ => None,
        },
        None => None,
    };

    let (record, created) = store.provision_terminal(&ProvisioningRecord {
        terminal_id: terminal_id.to_owned(),
        tenant_id: None,
        location_id: bound,
        owner_user_id: None,
        device_id: None,
        mode: ProvisioningMode::Local,
        home_region: kasirmu_core::regional::DEFAULT_REGION.to_string(),
        provisioned_at: String::default(),
    })?;

    if created {
        tracing::info!(
            terminal_id = %record.terminal_id,
            "legacy setup backfilled a provisioning row at boot"
        );
    }
    Ok(Some(record))
}

/// Provision one terminal in a single idempotent transaction (ADR #56 §2.2).
///
/// The one command that replaces the wizard's completion path. It creates the
/// location, the workspaces that point at it, the owner, the feature rows and
/// the provisioning marker together, or none of them: the marker is written
/// last, so "setup completed but nothing provisioned" — the state the wizard's
/// Skip button reaches today — becomes unrepresentable rather than guarded.
///
/// Idempotent by construction. A retry after a crash, a lost Android IPC
/// response or a re-polled pairing claim returns the existing row and creates
/// nothing, so the same device can never mint two terminals or two owners.
///
/// # The populated-install gate
///
/// Idempotency is keyed on the caller-supplied `terminal_id`, so on a live
/// install a FRESH terminal id would otherwise mint a second Owner with a
/// caller-chosen PIN and overwrite the feature set, currency and preset —
/// no session asked. First-run provisioning is the only unauthenticated
/// path, and it is defined by the install having no users yet (the same
/// predicate `bootstrap_owner` refuses on). Once any user exists, a
/// non-replay provision requires a live session whose account is the
/// Owner (role re-read from the identity DB, never trusted from the
/// session snapshot) holding `staff:manage_roles`. A replay of an
/// already-provisioned terminal stays session-free: it creates nothing,
/// and the first-run retry after a lost response has no session yet.
/// A second terminal on its OWN device/DB is a first run there and is
/// unaffected; a second terminal against this install's DB now needs the
/// Owner signed in, which is the flow change this gate deliberately makes.
pub async fn provision_device(
    ctx: &BridgeCtx<'_>,
    session_token: Option<&str>,
    args: ProvisionDeviceArgs,
) -> Result<ProvisionDeviceResultDto, BridgeError> {
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    let is_replay = store.get_provisioning(&args.terminal_id)?.is_some();
    let populated: bool = db.query_row("SELECT EXISTS(SELECT 1 FROM users)", [], |r| r.get(0))?;
    if populated && !is_replay {
        let token = session_token.filter(|t| !t.is_empty()).ok_or_else(|| {
            BridgeError::PermissionDenied(
                "provisioning another terminal on an install that already has users requires an owner session".into(),
            )
        })?;
        let session = ctx.resolve_session(token)?;
        // Holder liveness through the core seam; the role is then
        // read plain. Dead, missing and non-owner all answer the
        // same PermissionDenied below.
        let live = store.user_is_live(&session.user_id)?;
        let role_id: Option<String> = db
            .query_row(
                "SELECT role_id FROM users WHERE id = ?1",
                rusqlite::params![session.user_id],
                |r| r.get(0),
            )
            .optional()?;
        if !live || role_id.as_deref() != Some(kasirmu_core::builtin_roles::OWNER) {
            return Err(BridgeError::PermissionDenied(
                "provisioning another terminal requires the owner".into(),
            ));
        }
        ctx.require_permission_for_user(
            &store,
            &session.user_id,
            kasirmu_core::permissions::STAFF_MANAGE_ROLES,
        )?;
    }
    let result = kasirmu_core::db::provisioning::provision_device(&db, &args.into())?;

    // Hoisted out of the macro: a field expression inside `info!` is
    // only evaluated when a subscriber is listening, so the mode
    // call sat on a line no test could cover without one (the
    // settings egress warn is the same shape).
    let mode = result.record.mode.as_str();
    tracing::info!(
        terminal_id = %result.record.terminal_id,
        created = result.created,
        mode = %mode,
        "terminal provisioned"
    );

    Ok(ProvisionDeviceResultDto::from(&result))
}

/// Requires the `staff:manage_roles` permission.
pub async fn seed_default_roles_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<usize, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    // Authorize against the GLOBAL identity DB: users + roles live there,
    // never in the store DB (which this command is about to seed).
    ctx.require_session_permission(&session, kasirmu_core::permissions::STAFF_MANAGE_ROLES)
        .await?;
    let conn = ctx
        .db_manager
        .open_store(&session.store_id)
        .map_err(|e| BridgeError::Internal(format!("opening store db: {e}")))?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let count = store.seed_default_roles()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    tracing::info!(count, "default roles seeded (scoped)");
    Ok(count)
}

// ── Retired by ADR #56 §2.2 ──────────────────────────────────────────
//
// `dismiss_setup_wizard` and `get_setup_status` were REMOVED here — see the
// provisioning surface above for what replaced them. Both served the three
// booleans §2.1 retires: the Skip escape hatch that marked setup complete
// while provisioning nothing (§1.5: a trapdoor, not an exit), and the
// `completed` read derived from the same key, which a failed read could forge
// in either direction (§1.4).

#[cfg(test)]
#[path = "setup_tests.rs"]
mod setup_tests;
