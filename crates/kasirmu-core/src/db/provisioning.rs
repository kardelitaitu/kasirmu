//! First-run provisioning — the per-terminal record whose presence IS the
//! "this device is set up" fact (ADR #56 §2.1).
//!
//! Replaces three independently-read booleans (`setup.completed`, the wizard's
//! `show_setup_wizard` dismissal key, and the owner-existing check). A failed
//! read of a boolean can FORGE a verdict — which is why the shells carried a
//! boot-retry workaround for a lost IPC response. A row cannot be forged the
//! same way: an unreadable DB yields no row, and no row means unprovisioned, so
//! a retry becomes an ordinary idempotent re-read.
//!
//! Key invariants:
//! - One row per **terminal**, so the gate is an indexed local lookup and never
//!   a network call (§2.1, §5 Q4).
//! - `home_region` is RESIDENCY, never the market anchor; the market is
//!   `legal_entities.country_code` (§2.1, mirroring ADR #59 §2.2).
//! - The row is written LAST inside one transaction (§2.2), so its presence
//!   proves the licence, location and owner were all written.

use foundation::{validate_identity, validate_identity_exact};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::ledger_mapping::{
    LedgerAccountMapping, LedgerMappingKey, upsert_ledger_account_mapping_in_tx,
};
use crate::ledger_seed::seed_chart_of_accounts_in_tx;

use super::Store;

/// Which onboarding tier produced this terminal (ADR #56 §2.4).
///
/// `local` is the DEFAULT, not a fallback: the target deployment includes
/// merchants with unreliable connectivity, and a first run that demands the
/// network fails the merchant who most needs the product. `linked` adds the
/// identity step and is the only route to server-side enforcement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum ProvisioningMode {
    /// No network: a working OS and a sellable terminal.
    Local,
    /// Identity-linked: adds `tenant_id`, sync and topology.
    Linked,
}

impl ProvisioningMode {
    /// The stored keyword, matching the column CHECK constraint.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Linked => "linked",
        }
    }

    /// Parse a stored keyword; anything else is a validation error rather than
    /// a silently-unknown mode.
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw {
            "local" => Ok(Self::Local),
            "linked" => Ok(Self::Linked),
            other => Err(CoreError::Validation {
                field: "mode",
                message: format!("provisioning mode must be local or linked; got {other:?}"),
            }),
        }
    }
}

/// What kind of business trades at this location (ADR #56 §2.3 step 3).
///
/// Drives which default workspace types provisioning creates, because a
/// restaurant needs a kitchen display and a shop does not. Two variants rather
/// than the UI's six presets: the presets differ in *features* (which the
/// wizard owns) while only these two differ in *workspace topology*.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "lowercase")]
pub enum LocationKind {
    /// A shop: store POS, warehouse, admin.
    Retail,
    /// A restaurant or cafe: adds the kitchen display.
    Restaurant,
}

impl LocationKind {
    /// The workspace `type_key`s this kind creates, in creation order.
    ///
    /// Mirrors the `default-*` rows the migration used to seed
    /// (`20260813_init.sql:1505-1510`), minus the kinds a given location does
    /// not need: a store with no merchant should have no workspaces, and one
    /// with a merchant gets only the ones its trade requires.
    #[must_use]
    pub fn workspace_types(self) -> &'static [&'static str] {
        match self {
            Self::Retail => &["store-pos", "warehouse", "admin"],
            Self::Restaurant => &["restaurant-pos", "warehouse", "admin", "kds"],
        }
    }

    /// The stored keyword.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Retail => "retail",
            Self::Restaurant => "restaurant",
        }
    }

    /// Parse a stored keyword; anything else is a validation error.
    pub fn parse(raw: &str) -> Result<Self, CoreError> {
        match raw {
            "retail" => Ok(Self::Retail),
            "restaurant" => Ok(Self::Restaurant),
            other => Err(CoreError::Validation {
                field: "location_kind",
                message: format!("location kind must be retail or restaurant; got {other:?}"),
            }),
        }
    }
}

/// One terminal's provisioning record (ADR #56 §2.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvisioningRecord {
    /// Matches `terminals.device_id`, not the `terminals.id` surrogate: a
    /// replaced tablet keeps its id but changes its device.
    pub terminal_id: String,
    /// The licence server's tenant id. `None` for a `local` install — and
    /// deliberately NOT the local literal `'default'`, a different namespace.
    pub tenant_id: Option<String>,
    /// The `locations` row this terminal belongs to.
    pub location_id: Option<String>,
    /// The bootstrapped owner.
    pub owner_user_id: Option<String>,
    /// The credential this device authenticates to sync with.
    pub device_id: Option<String>,
    /// Which tier of §2.4 was used.
    pub mode: ProvisioningMode,
    /// RESIDENCY mirror — which deployment holds this tenant's data. Never a
    /// market anchor and never a country code; see the module docs.
    pub home_region: String,
    /// Audit timestamp.
    pub provisioned_at: String,
}

/// The derived first-run state (ADR #56 §2.1).
///
/// One value replaces the three booleans. Note what is NOT representable:
/// "setup completed but nothing provisioned" was reachable via the wizard's
/// Skip button and is now unrepresentable rather than merely guarded, because
/// the row cannot exist unless the whole transaction committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstRunState {
    /// No `provisioning` row for this terminal — render the provisioning flow.
    Unprovisioned,
    /// A row exists; the session decides which screen renders.
    Provisioned(ProvisioningRecord),
}
impl Store<'_> {
    /// Read one terminal's provisioning record, or `None` when it has none.
    pub fn get_provisioning(
        &self,
        terminal_id: &str,
    ) -> Result<Option<ProvisioningRecord>, CoreError> {
        // One line on purpose: a Rust line-continuation inside a Rust string
        // literal is emitted verbatim, so a wrapped query reaches SQLite with
        // the backslashes in it and fails to parse.
        let mut stmt = self.conn.prepare(
            "SELECT terminal_id, tenant_id, location_id, owner_user_id, device_id, mode, home_region, provisioned_at FROM provisioning WHERE terminal_id = ?1",
        )?;
        // `.optional()` already turns the no-rows error into `None`, so the
        // mapper's own `Result` is what remains — no transpose needed.
        let row = stmt
            .query_row(params![terminal_id], Self::row_to_provisioning)
            .optional()?;
        Ok(row)
    }

    /// The single derived first-run state for a terminal (ADR #56 §2.1).
    ///
    /// This is the gate: `Unprovisioned` for any terminal without a row, so an
    /// unreadable or empty database can never report a provisioned device.
    pub fn first_run_state(&self, terminal_id: &str) -> Result<FirstRunState, CoreError> {
        Ok(match self.get_provisioning(terminal_id)? {
            Some(rec) => FirstRunState::Provisioned(rec),
            None => FirstRunState::Unprovisioned,
        })
    }

    /// Whether this terminal has been provisioned.
    ///
    /// Its own method because it is the question the boot ladder asks, and
    /// because a boolean derived FROM a row read is safe where a stored boolean
    /// was not: the only way to get `true` is a row that exists.
    pub fn is_provisioned(&self, terminal_id: &str) -> Result<bool, CoreError> {
        Ok(self.get_provisioning(terminal_id)?.is_some())
    }

    /// Insert a provisioning record, or return the existing one unchanged.
    ///
    /// The idempotency guard of ADR #56 §2.2 step 1, and the reason a retry
    /// after a crash, a lost Android IPC response, or a re-polled pairing claim
    /// is safe: the same device can never mint two terminals. Returns
    /// `(record, created)` so a caller can distinguish a fresh provision from a
    /// replay without a second read.
    pub fn provision_terminal(
        &self,
        rec: &ProvisioningRecord,
    ) -> Result<(ProvisioningRecord, bool), CoreError> {
        if let Some(existing) = self.get_provisioning(&rec.terminal_id)? {
            return Ok((existing, false));
        }
        self.conn.execute(
            "INSERT INTO provisioning (terminal_id, tenant_id, location_id, owner_user_id, device_id, mode, home_region) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                rec.terminal_id,
                rec.tenant_id,
                rec.location_id,
                rec.owner_user_id,
                rec.device_id,
                rec.mode.as_str(),
                rec.home_region,
            ],
        )?;
        // Re-read rather than trusting the in-memory copy: `provisioned_at` is a
        // column default, so the stored value is the authority.
        let stored = self
            .get_provisioning(&rec.terminal_id)?
            .ok_or_else(|| CoreError::Internal("provisioning row vanished after insert".into()))?;
        Ok((stored, true))
    }
    /// Promote a `local` provisioning record to `linked` (ADR #56 §2.4).
    ///
    /// This is the in-app upgrade that makes ADR #54's optional Account step
    /// unnecessary: the same action moves from "step 8 of setup" to "an action
    /// on a working terminal", and stops being skippable because it is no longer
    /// part of a linear gate.
    ///
    /// Refuses to overwrite an already-linked tenant with a different one — that
    /// would reassign a device between merchants.
    pub fn link_provisioning(
        &self,
        terminal_id: &str,
        tenant_id: &str,
        device_id: &str,
    ) -> Result<ProvisioningRecord, CoreError> {
        if tenant_id.is_empty() || tenant_id.trim() != tenant_id {
            return Err(CoreError::Validation {
                field: "tenant_id",
                message: "tenant id must not be empty or padded".into(),
            });
        }
        let existing =
            self.get_provisioning(terminal_id)?
                .ok_or_else(|| CoreError::Validation {
                    field: "terminal_id",
                    message: format!("cannot link an unprovisioned terminal: {terminal_id:?}"),
                })?;
        if let Some(current) = &existing.tenant_id
            && current != tenant_id
        {
            return Err(CoreError::Validation {
                field: "tenant_id",
                message: format!(
                    "terminal {terminal_id:?} already belongs to tenant {current:?}; refusing to reassign it to {tenant_id:?}"
                ),
            });
        }
        self.conn.execute(
            "UPDATE provisioning SET tenant_id = ?1, device_id = ?2, mode = 'linked' WHERE terminal_id = ?3",
            params![tenant_id, device_id, terminal_id],
        )?;
        self.get_provisioning(terminal_id)?
            .ok_or_else(|| CoreError::Internal("provisioning row vanished after link".into()))
    }

    /// Replace the cached residency mirror (ADR #56 §2.1).
    ///
    /// The licence server's `tenants.region` is authoritative (ADR #59 §Q5) and
    /// this column is a local copy written only from a server response — the same
    /// relationship the subscription row has. There is deliberately no local
    /// writer that invents a region.
    pub fn set_provisioning_home_region(
        &self,
        terminal_id: &str,
        home_region: &str,
    ) -> Result<(), CoreError> {
        let changed = self.conn.execute(
            "UPDATE provisioning SET home_region = ?1 WHERE terminal_id = ?2",
            params![home_region, terminal_id],
        )?;
        if changed == 0 {
            return Err(CoreError::Validation {
                field: "terminal_id",
                message: format!("no provisioning row for terminal {terminal_id:?}"),
            });
        }
        Ok(())
    }

    /// Row mapper for a provisioning record.
    fn row_to_provisioning(row: &rusqlite::Row<'_>) -> rusqlite::Result<ProvisioningRecord> {
        let mode: String = row.get(5)?;
        Ok(ProvisioningRecord {
            terminal_id: row.get(0)?,
            tenant_id: row.get(1)?,
            location_id: row.get(2)?,
            owner_user_id: row.get(3)?,
            device_id: row.get(4)?,
            // A mode outside the CHECK constraint cannot be stored, so this maps
            // rather than failing: an unreadable mode must not turn a
            // provisioned terminal into an error at boot.
            mode: ProvisioningMode::parse(&mode).unwrap_or(ProvisioningMode::Local),
            home_region: row.get(6)?,
            provisioned_at: row.get(7)?,
        })
    }
}

// ── The one transaction (ADR #56 §2.2) ───────────────────────────

/// Everything `provision_device` needs, all of it required.
///
/// Every field is needed because the row it feeds cannot be written from a
/// partial input: a terminal with a location but no owner is not a working
/// terminal, and §2.3 requires onboarding to END at a working terminal.
#[derive(Clone)]
pub struct ProvisionDeviceArgs {
    /// `terminals.device_id` — this device, not this terminal row.
    pub terminal_id: String,
    /// The display name the merchant chose for their location.
    pub location_name: String,
    /// The location's ISO-4217 currency; also becomes the default currency.
    pub currency: String,
    /// The location's IANA timezone.
    pub timezone: String,
    /// Owner login name (lowercased on write).
    pub owner_username: String,
    /// Owner display name (as typed).
    pub owner_display_name: String,
    /// Owner PIN, at least 4 characters. Hashed before it reaches a column.
    pub owner_pin: String,
    /// The store-type preset (`simple-retail`, `restaurant`, ...).
    ///
    /// PASSED IN rather than derived here. §2.3 says a provisioned terminal's
    /// feature set is derived from the store type the merchant chose — the
    /// `PRESET_FEATURES` map is *evaluated instead of interrogated*. That
    /// derivation lives with the wizard that asks the question; re-deriving it
    /// in core would give the same fact two owners and let them drift.
    pub preset: String,
    /// Enabled feature keys for the chosen preset (kebab-case).
    pub features: Vec<String>,
    /// Whether the store trades as a restaurant/cafe or a shop. Drives which
    /// workspace types step 3 creates.
    pub location_kind: LocationKind,
    /// Which tier of §2.4 this install is using.
    pub mode: ProvisioningMode,
    /// The licence server's tenant id. Required for `linked`; supplied for
    /// `local` it is written too, so blank/padded is refused in both.
    pub tenant_id: Option<String>,
    /// The credential id from `TerminalCredential`. Required for `linked`.
    pub device_credential_id: Option<String>,
    /// Tax rate preset to seed during onboarding ('ppn11', 'ppn11_service5', 'tax_free').
    pub tax_preset: Option<String>,
    /// Whether to seed 5 starter sample products.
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

/// What provisioning produced, including the ids the caller needs next.
#[derive(Debug, Clone)]
pub struct ProvisionDeviceResult {
    /// The record, as stored (so `provisioned_at` is the column's value).
    pub record: ProvisioningRecord,
    /// The location created for this terminal.
    pub location_id: String,
    /// The owner user id.
    pub owner_user_id: String,
    /// True when this call provisioned, false when it replayed an existing
    /// row (§2.2 step 1). A caller that needs to know whether to show
    /// 'welcome' or 'already set up' reads this rather than comparing rows.
    pub created: bool,
}
/// Provision one terminal in a single idempotent transaction (ADR #56 §2.2).
///
/// The order below is the decision, not an implementation detail: the
/// `provisioning` row is written LAST so its presence IS the commit marker —
/// a terminal is set up exactly when that row exists, and it cannot exist
/// unless every step before it committed.
///
/// Steps 2, 4 and 5 call existing code (`seed_default_roles`, the owner
/// bootstrap's store calls, `write_setup`'s statement list); the new work is
/// the guard, the location row and the marker. Every write goes through
/// `conn` directly rather than the `Store` methods that wrap their OWN
/// transaction — a nested BEGIN inside this one would fail with "cannot start
/// a transaction within a transaction", the same class the CLI-1 and
/// `import_data` fixes recorded.
///
/// # Errors
///
/// [`CoreError::Validation`] for an empty location name, an empty owner
/// username/display name, a PIN shorter than 4 characters, a timezone outside
/// the accepted set (the three Indonesian IANA presets or `UTC`), a currency
/// that is not a 3-letter ISO-4217 code, an empty terminal id, or a
/// `linked` mode missing its tenant or credential id. [`CoreError::Internal`]
/// when a write succeeds but its row cannot be read back.
pub fn provision_device(
    conn: &Connection,
    args: &ProvisionDeviceArgs,
) -> Result<ProvisionDeviceResult, CoreError> {
    let store = Store::new(conn);

    // ── Step 1: the idempotency guard ────────────────────────────
    // Before any write, so a retry is free. This is what makes a crash,
    // a lost Android IPC response, or a re-polled pairing claim safe.
    if let Some(existing) = store.get_provisioning(&args.terminal_id)? {
        let location_id = existing.location_id.clone().unwrap_or_default();
        let owner_user_id = existing.owner_user_id.clone().unwrap_or_default();
        return Ok(ProvisionDeviceResult {
            record: existing,
            location_id,
            owner_user_id,
            created: false,
        });
    }

    // ── Validate before opening the transaction ──────────────────
    // Fail on bad input before taking the write lock: a rejected call must
    // not have held the DB against a concurrent reader.
    validate_provision_args(args)?;

    // Canonicalise the currency once, here, so every write below (location,
    // sample products, store default) stores the code the parser judged —
    // validation trims and the parser upper-cases, so storing the raw
    // argument persisted " idr " where readers compare "IDR" verbatim.
    let mut args = args.clone();
    args.currency = args.currency.trim().to_ascii_uppercase();

    let tx = conn.unchecked_transaction()?;
    let result = provision_device_inner(&tx, &args);
    match result {
        Ok(done) => {
            tx.commit()?;
            Ok(done)
        }
        Err(e) => {
            // Explicit rollback so a half-written terminal cannot survive a
            // failure at step 3 or later: the location, its workspaces and
            // the owner are all-or-nothing with the marker.
            tx.rollback()?;
            Err(e)
        }
    }
}

/// One seeded sample product: `(sku, name, price_minor, qty, category, notes)`.
/// Named because the six-field tuple trips `clippy::type_complexity` under
/// `-D warnings`, and the name says which `i64` is price and which is quantity.
type SampleItem<'a> = (&'a str, &'a str, i64, i64, &'a str, Option<&'a str>);

/// Is this primary location the untouched install placeholder rather than a
/// merchant's own location?
///
/// Two writers create such a row, both before any merchant data exists:
/// `apps/desktop-tauri/src/state.rs` `seed_primary_store` (id `'default'`,
/// name `'Main Store'`, so a pre-wizard boot has a store to open) and
/// `migrations::seed_provisioned_baseline` (id `'default'`, name
/// `'Default Store'`, reached only from the bridge test harness).
///
/// The name is checked as well as the id on purpose: a merchant who renamed the
/// placeholder to their real shop has claimed the row, and demoting it would then
/// discard a location they meant to keep. Only the two shipped names qualify.
fn is_install_placeholder_location(id: &str, name: &str) -> bool {
    id == "default" && matches!(name, "Main Store" | "Default Store")
}

/// The transactional body, split out so the commit/rollback pairing above
/// stays in one place and every early return here rolls back.
fn provision_device_inner(
    tx: &rusqlite::Transaction<'_>,
    args: &ProvisionDeviceArgs,
) -> Result<ProvisionDeviceResult, CoreError> {
    let store = Store::new(tx);

    // ── Step 2: roles before the owner who references them ───────
    // Was implicit in `run_bootstrap_owner`; called here so the ordering is
    // visible and matches the bridge's own sequence.
    store.seed_default_roles()?;

    // ── Step 3: the location row, and the workspaces that point at it ─
    // §2.6 decided the seeded 'Default Store' placeholder and the five
    // default workspaces are REMOVED and created here instead, so this is a
    // genuine first insert on a fresh install rather than a promotion of rows
    // the migration shipped.
    //
    // The two are one step, not two, because §2.6 is explicit that the
    // coupling is the honest cost of the decision: the workspaces reference
    // `locations(id)` with ON DELETE RESTRICT, so a location without them
    // would leave the merchant with a store and nothing to open.
    // `is_primary` is set only when this is the install's FIRST location.
    //
    // The invariant is exactly one primary row (`idx_locations_primary`, a
    // partial UNIQUE on `is_primary = 1` from 20260906:22-23), so writing 1
    // unconditionally would make provisioning a SECOND terminal fail with a
    // constraint violation. A second terminal shares its Location-owning
    // merchant's primary rather than promoting itself.
    let location_id = new_id();
    // Does an existing primary DISPLACE this insert, or is it only the install
    // placeholder? The distinction is not cosmetic: asking "does any primary row
    // exist?" conflated the two and cost a real install its workspaces on
    // 2026-12-14.
    //
    // The desktop shell seeds a placeholder primary (`'default'` / `'Main Store'`,
    // `apps/desktop-tauri/src/state.rs` `seed_primary_store`) before the wizard runs,
    // so `has_primary` was ALWAYS true and the merchant's location was written
    // `is_primary = 0`. `resolve_boot_store` then falls back to
    // `get_primary_location()` whenever the device has no terminal binding — the
    // normal state just after provisioning — and got the placeholder id, which owns
    // no `workspace_instances`. `list_workspaces` returned zero rows, the UI never
    // minted a session token, and every session-scoped screen degraded silently:
    // Staff Management → Roles sat on its loading skeleton forever and Save became
    // a no-op. The operator's report was "add role is not working".
    //
    // A placeholder is demoted first and this location takes primary, so exactly one
    // primary survives (`idx_locations_primary` forbids two). Any OTHER primary — a
    // real second terminal's location — is left alone and this insert stays
    // secondary, which is the pre-existing multi-terminal behaviour.
    let existing_primary: Option<(String, String)> = tx
        .query_row(
            "SELECT id, name FROM locations WHERE is_primary = 1 LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let mut becomes_primary = existing_primary.is_none();
    if let Some((primary_id, primary_name)) = &existing_primary
        && is_install_placeholder_location(primary_id, primary_name)
    {
        // Demote BEFORE the insert: the two writes cannot be swapped, or the
        // partial UNIQUE on `is_primary = 1` rejects the second primary.
        tx.execute(
            "UPDATE locations SET is_primary = 0 WHERE id = ?1",
            params![primary_id],
        )?;
        becomes_primary = true;
    }
    // TENANT (RLS): `locations` is RLS-covered
    // (scripts/db/generate-pg-migration.py RLS_TABLES) and this column was
    // previously left to its DEFAULT, so every provisioned location read
    // 'default' — the cloud quota detector counts locations per tenant
    // (apps/cloud-server/src/quota_detector.rs:439) and would score a paying
    // tenant 0. The value is the caller's own claim, the SAME one this
    // function already trusts for the peer `provisioning` row at step 6
    // below (which binds `args.tenant_id` verbatim), so the two rows cannot
    // disagree about who owns the terminal.
    //
    // The `local` arm (None) deliberately OMITS the column rather than
    // binding a value: `migrations/20260907_add_location_tenant_id.sql:10-11`
    // states "Default 'default' preserves single-tenant store-DB semantics: a
    // desktop store database is scoped to one tenant by construction". So
    // 'default' for an unlinked local install is the DECLARED value of this
    // column, not a value this code invents — and binding NULL is not an
    // option, the column is NOT NULL. Do not "fix" this into a literal or a
    // code fallback: the omit IS the fix.
    match args.tenant_id.as_deref() {
        Some(tenant_id) => tx.execute(
            "INSERT INTO locations (id, name, currency, timezone, is_primary, tenant_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                location_id,
                args.location_name.trim(),
                args.currency,
                args.timezone,
                i32::from(becomes_primary),
                tenant_id,
            ],
        )?,
        None => tx.execute(
            "INSERT INTO locations (id, name, currency, timezone, is_primary) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                location_id,
                args.location_name.trim(),
                args.currency,
                args.timezone,
                i32::from(becomes_primary),
            ],
        )?,
    };
    create_workspaces_in_tx(tx, &location_id, args.location_kind)?;
    // LOCATIONS-QUOTA-AXIS-INERT-01: the provisioned location is a real
    // counted location, so its `location.created` row rides this same tx —
    // a provisioning rollback takes the queue row with it. No tenant_id in
    // the payload (D9), even on the linked arm.
    super::locations::enqueue_location_profile_in_tx(tx, "location.created", &location_id)?;

    // ── Step 4: the owner, in this transaction ───────────────────
    // Reuses the bridge bootstrap's validation + hashing so an owner created
    // here is indistinguishable from one created by the standalone command.
    let owner_user_id = create_owner_in_tx(tx, args)?;

    // ── Step 5: features, preset and default currency ────────────
    // The effective content of today's write_setup, unchanged in meaning.
    // Written directly rather than through Settings::set_batch, which opens
    // its own transaction (see the doc comment above).
    write_provisioning_settings(tx, args)?;

    // ── Step 5b: bootstrap Free subscription if no subscription row exists ──
    // ADR #56 §2.4: `local` is a supported permanent Free tier. Ensure the
    // install has an active Free subscription so capabilities fail-closed
    // checks permit normal offline terminal operation.
    //
    // All client quota readers load tenant "default" (see crates/kasirmu-bridge/src/license.rs:143-154),
    // so "default" MUST be populated even when args.tenant_id is a server-assigned ID.
    if args.mode == ProvisioningMode::Local {
        let allowed_types = match args.location_kind {
            LocationKind::Restaurant => r#"["store-pos", "restaurant-pos", "admin", "kds"]"#,
            _ => r#"["store-pos", "restaurant-pos", "admin"]"#,
        };
        tx.execute(
            "INSERT OR IGNORE INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature)
             VALUES ('default', 'free', 'active', NULL, 1, 1, ?1, 'BOOTSTRAP_FREE')",
            params![allowed_types],
        )?;
        if let Some(tenant_id) = args.tenant_id.as_deref()
            && tenant_id != "default"
        {
            tx.execute(
                "INSERT OR IGNORE INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature)
                 VALUES (?1, 'free', 'active', NULL, 1, 1, ?2, 'BOOTSTRAP_FREE')",
                params![tenant_id, allowed_types],
            )?;
        }
    }

    // ── Step 5c: tax preset & sample product starter catalog ───────
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    if let Some(tax_preset) = args.tax_preset.as_deref() {
        match tax_preset {
            "ppn11" => {
                let id = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at)
                     VALUES (?1, 'PPN 11%', 1100, 1, 0, ?2, ?2)",
                    params![id, now],
                )?;
            }
            "ppn11_service5" => {
                let id1 = uuid::Uuid::now_v7().to_string();
                let id2 = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at)
                     VALUES (?1, 'PPN 11%', 1100, 1, 0, ?2, ?2)",
                    params![id1, now],
                )?;
                tx.execute(
                    "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at)
                     VALUES (?1, 'Service Charge 5%', 500, 0, 0, ?2, ?2)",
                    params![id2, now],
                )?;
            }
            "tax_free" | "none" => {
                let id = uuid::Uuid::now_v7().to_string();
                tx.execute(
                    "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, created_at, updated_at)
                     VALUES (?1, 'Non-PKP (0%)', 0, 1, 0, ?2, ?2)",
                    params![id, now],
                )?;
            }
            _ => {}
        }
    }

    if args.seed_sample_products.unwrap_or(false) {
        let cur = &args.currency;
        let is_restaurant = args.location_kind == LocationKind::Restaurant
            || args.preset == "restaurant"
            || args.preset == "cafe";
        let sample_items: &[SampleItem<'_>] = if is_restaurant {
            &[
                (
                    "SMPL-REST-01",
                    "Americano (Hot/Iced)",
                    2_500_000,
                    100,
                    "restaurant",
                    None,
                ),
                (
                    "SMPL-REST-02",
                    "Butter Croissant",
                    2_800_000,
                    50,
                    "restaurant",
                    None,
                ),
                (
                    "SMPL-REST-03",
                    "Mineral Water 600ml",
                    800_000,
                    120,
                    "restaurant",
                    None,
                ),
                (
                    "SMPL-REST-04",
                    "Nasi Goreng Spesial",
                    3_500_000,
                    80,
                    "restaurant",
                    Some(
                        r#"[{"id":"grp-pedas","name":"Level Pedas","minSelections":1,"maxSelections":1,"sortOrder":1,"modifiers":[{"id":"opt-p1","name":"Pedas Sedang","priceMinor":0,"sortOrder":1,"isDefault":true},{"id":"opt-p2","name":"Extra Pedas","priceMinor":300000,"sortOrder":2,"isDefault":false},{"id":"opt-p3","name":"Tidak Pedas","priceMinor":0,"sortOrder":3,"isDefault":false}]},{"id":"grp-topping","name":"Topping Tambahan","minSelections":0,"maxSelections":3,"sortOrder":2,"modifiers":[{"id":"opt-t1","name":"Telur Mata Sapi","priceMinor":500000,"sortOrder":1,"isDefault":false},{"id":"opt-t2","name":"Tambah Kerupuk","priceMinor":200000,"sortOrder":2,"isDefault":false},{"id":"opt-t3","name":"Tambah Sambal","priceMinor":0,"sortOrder":3,"isDefault":false}]}]"#,
                    ),
                ),
                (
                    "SMPL-REST-05",
                    "Es Teh Manis",
                    1_000_000,
                    150,
                    "restaurant",
                    Some(
                        r#"[{"id":"grp-manis","name":"Level Manis","minSelections":1,"maxSelections":1,"sortOrder":1,"modifiers":[{"id":"opt-m1","name":"Manis Normal","priceMinor":0,"sortOrder":1,"isDefault":true},{"id":"opt-m2","name":"Less Sugar","priceMinor":0,"sortOrder":2,"isDefault":false},{"id":"opt-m3","name":"Tanpa Gula","priceMinor":0,"sortOrder":3,"isDefault":false}]},{"id":"grp-es","name":"Es Batu","minSelections":1,"maxSelections":1,"sortOrder":2,"modifiers":[{"id":"opt-e1","name":"Es Normal","priceMinor":0,"sortOrder":1,"isDefault":true},{"id":"opt-e2","name":"Tanpa Es","priceMinor":0,"sortOrder":2,"isDefault":false}]}]"#,
                    ),
                ),
            ]
        } else {
            &[
                (
                    "SMPL-RTL-01",
                    "Air Mineral 600ml",
                    500_000,
                    100,
                    "retail",
                    None,
                ),
                (
                    "SMPL-RTL-02",
                    "Kopi Susu Kemasan",
                    1_200_000,
                    60,
                    "retail",
                    None,
                ),
                (
                    "SMPL-RTL-03",
                    "Keripik Singkong",
                    1_500_000,
                    45,
                    "retail",
                    None,
                ),
                (
                    "SMPL-RTL-04",
                    "Buku Catatan A5",
                    2_200_000,
                    30,
                    "retail",
                    None,
                ),
                (
                    "SMPL-RTL-05",
                    "Kantong Belanja Eco",
                    500_000,
                    200,
                    "retail",
                    None,
                ),
            ]
        };

        for (sku, name, price_minor, initial_stock, ptype, notes) in sample_items {
            let id = uuid::Uuid::now_v7().to_string();
            tx.execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, is_active, product_type, notes, version, created_at, updated_at, price_updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1, ?6, ?7, 1, ?8, ?8, ?8)",
                params![id, sku, name, price_minor, cur, ptype, notes, now],
            )?;
            tx.execute(
                "INSERT OR REPLACE INTO inventory (product_id, qty, updated_at)
                 VALUES (?1, ?2, ?3)",
                params![id, initial_stock, now],
            )?;
        }
    }

    // ── Step 5d: bootstrap the standard ledger and explicit tender rails ──
    // Keep this inside the provisioning transaction so a failed account or
    // mapping write cannot leave a merchant half-configured.
    let ledger_tenant = args.tenant_id.as_deref().unwrap_or("default");
    seed_chart_of_accounts_in_tx(tx, ledger_tenant, &args.currency)
        .map_err(|e| CoreError::Internal(format!("ledger chart seed failed: {e}")))?;
    for (method, code) in [
        ("cash", "1000"),
        ("card", "1020"),
        ("qris", "1020"),
        ("bank_transfer", "1010"),
        ("credit", "1100"),
        ("open_bill", "1100"),
    ] {
        let account_id = format!("coa:{ledger_tenant}:{}:{code}", args.currency);
        let mapping = LedgerAccountMapping {
            id: format!("map:{ledger_tenant}:{}:tender:{method}", args.currency),
            tenant_id: ledger_tenant.to_string(),
            currency: args.currency.clone(),
            key: LedgerMappingKey::Tender(method.to_string()),
            account_id,
            active: true,
        };
        upsert_ledger_account_mapping_in_tx(tx, &mapping)
            .map_err(|e| CoreError::Internal(format!("ledger tender mapping failed: {e}")))?;
    }

    for (purpose, code, key) in [
        ("revenue", "4000", LedgerMappingKey::Revenue),
        ("returns", "4900", LedgerMappingKey::Returns),
        ("expense", "6000", LedgerMappingKey::PayoutExpense),
        ("cash", "1000", LedgerMappingKey::PayoutCash),
        ("receivable", "1100", LedgerMappingKey::ReceivableAccount),
        ("payable", "2000", LedgerMappingKey::PayableAccount),
        ("cogs", "5000", LedgerMappingKey::Cogs),
        ("inventory", "1200", LedgerMappingKey::Inventory),
        ("tax", "2100", LedgerMappingKey::TaxPayable),
    ] {
        let account_id = format!("coa:{ledger_tenant}:{}:{code}", args.currency);
        let mapping = LedgerAccountMapping {
            id: format!("map:{ledger_tenant}:{}:{purpose}", args.currency),
            tenant_id: ledger_tenant.to_string(),
            currency: args.currency.clone(),
            key,
            account_id,
            active: true,
        };
        upsert_ledger_account_mapping_in_tx(tx, &mapping)
            .map_err(|e| CoreError::Internal(format!("ledger {purpose} mapping failed: {e}")))?;
    }

    // ── Step 6: the marker, LAST ─────────────────────────────────
    let (record, _) = store.provision_terminal(&ProvisioningRecord {
        terminal_id: args.terminal_id.clone(),
        tenant_id: args.tenant_id.clone(),
        location_id: Some(location_id.clone()),
        owner_user_id: Some(owner_user_id.clone()),
        device_id: args.device_credential_id.clone(),
        mode: args.mode,
        home_region: crate::regional::DEFAULT_REGION.to_string(),
        provisioned_at: String::default(),
    })?;

    Ok(ProvisionDeviceResult {
        record,
        location_id,
        owner_user_id,
        created: true,
    })
}
/// Validate everything `provision_device` will write, before it writes it.
///
/// A `linked` install must name its tenant and credential: the schema CHECK
/// enforces the same rule, and failing here turns what would be a constraint
/// violation into a field-named validation error.
///
/// The timezone is checked against the SAME set the regional write path
/// enforces (`crate::regional::validate_regional_axis_value` and the bridge's
/// `update_location_profile_scoped`), so the value a store is provisioned with
/// is one the reporting and tax paths can resolve. The accepted set is read
/// from the existing helpers rather than restated here: a free-text IANA name
/// outside it resolves to UTC through the reporting path's fallback arm
/// (`crate::timezone::offset_for_zone`), which would silently report a Jakarta
/// store in UTC.
fn validate_provision_args(args: &ProvisionDeviceArgs) -> Result<(), CoreError> {
    if args.location_name.trim().is_empty() {
        return Err(CoreError::Validation {
            field: "location_name",
            message: "location name is required".into(),
        });
    }
    // The stored spelling is trimmed/lowercased by create_user_in_tx, so
    // classify that form: a control character surviving it mints an owner
    // the login door refuses to sign in.
    validate_identity_exact("owner_username", &args.owner_username.trim().to_lowercase())?;
    if args.owner_display_name.trim().is_empty() {
        return Err(CoreError::Validation {
            field: "owner_display_name",
            message: "owner display name is required".into(),
        });
    }
    if args.owner_pin.chars().count() < 4 {
        return Err(CoreError::Validation {
            field: "owner_pin",
            message: "owner PIN must be at least 4 characters".into(),
        });
    }
    // Rejected, never silently normalised to UTC: the operator learns at
    // provisioning time, not months later from a report that is hours off.
    // UTC is the legacy column-default sentinel and stays accepted, exactly as
    // the regional write path accepts it.
    if !crate::regional::is_preset_location_timezone(&args.timezone)
        && !args.timezone.eq_ignore_ascii_case("UTC")
    {
        return Err(CoreError::Validation {
            field: "timezone",
            message: format!(
                "timezone must be one of Asia/Jakarta, Asia/Makassar, Asia/Jayapura or UTC (got {})",
                args.timezone
            ),
        });
    }
    // MSL-43: the sibling of the timezone check above, which closed the same gap
    // one field over and left this one open. `currency` is written into
    // `locations.currency` AND into the store-wide
    // `Settings::set_default_currency`, and was validated nowhere — not here,
    // not in the bridge, not in the shell — while both the core args and the wire
    // DTO document it as an "ISO-4217 currency". A malformed code therefore
    // became the store's default money context rather than a field-named error.
    //
    // The parser is `Currency`'s own, the same rule MSL-42 applies to the plain
    // location update, so all three writers of this vocabulary now agree.
    if args.currency.trim().parse::<crate::Currency>().is_err() {
        return Err(CoreError::Validation {
            field: "currency",
            message: format!(
                "currency must be a 3-letter ISO-4217 code (got {:?})",
                args.currency
            ),
        });
    }
    // terminal_id is the idempotency and boot lookup key (a hostname-style
    // device id, so interior space is part of the spelling); a padded or
    // garbled form provisions a terminal the boot read can never find.
    // This runs after the replay guard, so a legacy row still replays.
    validate_identity_exact("terminal_id", &args.terminal_id)?;
    // A supplied tenant is written in both modes, so an inexact spelling
    // is refused in both; `linked` must supply one. Minted server-side
    // and matched verbatim, so no whitespace survives classification.
    if let Some(tenant_id) = args.tenant_id.as_deref() {
        validate_identity("tenant_id", tenant_id)?;
    } else if args.mode == ProvisioningMode::Linked {
        return Err(CoreError::Validation {
            field: "tenant_id",
            message: "a linked install must name its licence-server tenant".into(),
        });
    }
    // Same rule for the device credential: supplied in either mode it is
    // written as the provisioning device id; `linked` must supply one.
    if let Some(credential_id) = args.device_credential_id.as_deref() {
        validate_identity("device_credential_id", credential_id)?;
    } else if args.mode == ProvisioningMode::Linked {
        return Err(CoreError::Validation {
            field: "device_credential_id",
            message: "a linked install must name its device credential".into(),
        });
    }
    // preset is stored verbatim as STORE_PRESET and matched verbatim
    // (restaurant/cafe sample seed), tax_preset is matched verbatim for
    // rate seeding, and each feature key is matched verbatim against
    // the registry: a padded known slug silently degrades (phantom
    // preset stored, no rates seeded, feature dropped as if unknown).
    // Membership is deliberately not judged — an unknown exact slug
    // keeps its existing behaviour (stored, seeds no rates, skipped)
    // so a wizard newer than this build still provisions — but a
    // blank, padded, interior-whitespace or control spelling of any
    // of them refuses here, before any write.
    validate_identity("preset", &args.preset)?;
    if let Some(tax_preset) = args.tax_preset.as_deref() {
        validate_identity("tax_preset", tax_preset)?;
    }
    for key in &args.features {
        validate_identity("features", key)?;
    }
    Ok(())
}

/// Create the owner user inside the caller's transaction.
///
/// Calls `create_user_in_tx`, NOT `create_user`: the latter opens its own
/// transaction and would be a nested BEGIN here ("cannot start a transaction
/// within a transaction"). That is the same defect `create_user_in_tx`
/// documents having caused for staff-with-profile creation on 2026-08-31 — it
/// is reused rather than re-derived, so the row shape is identical to every
/// other owner in the system.
///
/// Deliberately does NOT call the bridge's `run_bootstrap_owner`: that guard
/// refuses when any user exists, which is right for first-run and wrong for a
/// replay that the step-1 guard has already answered.
fn create_owner_in_tx(conn: &Connection, args: &ProvisionDeviceArgs) -> Result<String, CoreError> {
    let store = Store::new(conn);
    let pin_hash = crate::auth::hash_pin(&args.owner_pin)
        .map_err(|e| CoreError::Internal(format!("hashing owner PIN: {e}")))?;
    let user = store.create_user_in_tx(
        &args.owner_username,
        &pin_hash,
        args.owner_display_name.trim(),
        crate::builtin_roles::OWNER,
    )?;
    Ok(user.id)
}

/// Persist the settings a provisioned terminal needs to be usable.
///
/// The effective content of `write_setup` (§2.2 step 5), unchanged in meaning.
/// It does NOT write `SETUP_COMPLETE` or `SHOW_SETUP_WIZARD`: those two keys
/// are precisely the booleans §2.1 retires, and the provisioning row now
/// answers the question they were asked.
fn write_provisioning_settings(
    conn: &Connection,
    args: &ProvisionDeviceArgs,
) -> Result<(), CoreError> {
    // Feature rows. Written directly rather than through `Settings::set_batch`,
    // which opens its OWN transaction and would be a nested BEGIN here.
    let mut registry = crate::FeatureRegistry::new();
    for key in &args.features {
        if let Some(feat) = crate::features::feature_from_key(key) {
            registry.enable(feat);
        }
        // An unknown key is skipped, not fatal: the wizard may offer a feature
        // a given build does not ship, and refusing to provision over that
        // would strand the merchant at the first-run screen.
    }
    for (key, value) in registry.to_settings_rows() {
        crate::Settings::set(conn, &key, &value)?;
    }
    crate::Settings::prune_stale_features(conn, &registry)?;

    crate::Settings::set_default_currency(conn, &args.currency)?;
    crate::Settings::set(
        conn,
        platform_core::settings::keys::STORE_PRESET,
        &args.preset,
    )?;
    Ok(())
}

/// Generate a collision-resistant id for a row this transaction creates.
///
/// Clock plus a per-process counter rather than sequential: a location id leaks
/// nothing about how many locations exist, and two devices provisioning against
/// one store DB cannot collide.
///
/// The cross-device half of that guarantee rests ENTIRELY on the clock field: two
/// processes each start `seq` at 0, so their ids differ only by `nanos`. The
/// previous `.map_or(0, |d| d.as_nanos())` therefore broke the guarantee rather
/// than merely weakening it — a pre-epoch clock made `nanos = 0` on BOTH devices
/// and their first ids collided exactly. A clock that cannot be read is not an
/// id that can share a prefix with another device's.
///
/// The per-process counter is mixed in regardless, so a failing clock still yields
/// ids unique WITHIN a process; the fallback only has to restore the cross-device
/// half, and it does so from a second source that cannot fail the same way.
fn new_id() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    /// Distinguishes processes when the clock cannot be read.
    static FALLBACK: std::sync::OnceLock<u128> = std::sync::OnceLock::new();
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map_or_else(
        |e| {
            tracing::error!(
                error = %e,
                "system clock is before the UNIX epoch; falling back to an OS-seeded id suffix"
            );
            // An OS-seeded value, not a constant: two devices must not agree
            // here, which is the whole job of this field.
            *FALLBACK.get_or_init(random_u128)
        },
        |d| d.as_nanos(),
    );
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("loc-{nanos:032x}{seq:04x}")
}

/// A process-unique value from the OS entropy source, widened to the id's field.
///
/// Used only when the clock cannot be read. `RandomState` is the one entropy
/// source already in scope through `std` — it seeds from the OS and differs per
/// process — so this needs no new dependency for a fallback that should never run.
fn random_u128() -> u128 {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    // `u128` to match `as_nanos()`, so the `{nanos:032x}` field keeps its width and
    // every id this function has ever produced stays the same shape.
    u128::from(RandomState::new().build_hasher().finish())
}
/// Create the workspace instances this location trades with (ADR #56 §2.6).
///
/// These replace the five `default-*` rows the migration used to seed. A store
/// with no merchant should have no workspaces, so they are created here — in
/// the same transaction as the location they reference — rather than shipped by
/// the baseline for a merchant who does not exist.
///
/// `name` and `description` mirror the seeded rows' wording so a provisioned
/// install looks exactly like one the old baseline produced, minus the fiction.
fn create_workspaces_in_tx(
    conn: &Connection,
    location_id: &str,
    kind: LocationKind,
) -> Result<(), CoreError> {
    for type_key in kind.workspace_types() {
        let (name, description) = workspace_label(type_key);
        conn.execute(
            "INSERT INTO workspace_instances (id, type_key, location_id, name, description, status) VALUES (?1, ?2, ?3, ?4, ?5, 'active')",
            params![new_id(), type_key, location_id, name, description],
        )?;
    }
    Ok(())
}

/// Display name and description for one workspace type.
///
/// Wording copied from the seeded rows (`20260813_init.sql:1505-1510`) so the
/// upgrade is invisible in the UI; an unrecognised key falls back to a
/// humanised form rather than failing, because a new workspace type must not
/// be able to block first-run.
fn workspace_label(type_key: &str) -> (&'static str, String) {
    match type_key {
        "store-pos" => ("Store POS", "Cashier terminal for retail".to_owned()),
        "restaurant-pos" => (
            "Restaurant POS",
            "Cashier terminal for restaurant ordering".to_owned(),
        ),
        "warehouse" => ("Warehouse", "Product and stock management".to_owned()),
        "admin" => ("Admin", "System administration".to_owned()),
        "kds" => ("Kitchen Display", "Kitchen order queue display".to_owned()),
        other => ("Workspace", other.to_owned()),
    }
}
#[cfg(test)]
#[path = "provisioning_tests.rs"]
mod tests;
