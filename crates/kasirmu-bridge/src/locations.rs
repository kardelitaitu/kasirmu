//! Location-profile commands (Wave E / E7) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/locations.rs`.
//!
//! Every operation talks to the [`kasirmu_core::Store`] facade over the session's
//! store-scoped connection, exactly as the shell did: the store DB is opened
//! through [`BridgeCtx::resolve_scope`](crate::ctx::BridgeCtx::resolve_scope) and wrapped with `Store::new`
//! (cache-free), so location-row cache invalidation and location-scoped store
//! opening stay on the original code path. The unscoped [`get_primary_location`](crate::locations::get_primary_location)
//! still reads the GLOBAL database, unchanged.
//!
//! Gate order is verbatim: resolve the session scope, authorize
//! `settings:read` / `settings:edit` against the GLOBAL identity DB (ADR #4/#7),
//! and — on the four location-named writes — the ADR #47 hierarchical
//! location-resource gate ([`BridgeCtx::require_permission_for_session_resource`](crate::ctx::BridgeCtx::require_permission_for_session_resource),
//! the ctx port of `commands/authz.rs::require_permission_for_session_resource`)
//! before the store connection is locked. The create path keeps its C1.2
//! subscription-quota gate (including the debug Free -> Premium shim) and the
//! physical store-db creation; the delete path keeps its drop-then-delete-db
//! ordering and the warn-on-residue log. The ADR #48 timezone check keeps its
//! exact message, guard placement (before the store lock) and fail-closed shape.
//!
//! Wire contract is unchanged: `LocationProfileDto` keeps its snake_case field names;
//! the DTOs moved here with the bodies and are re-exported by the desktop
//! module, so `use super::*` in `locations_tests.rs` still resolves them.

use serde::{Deserialize, Serialize};

use kasirmu_core::availability::UsageCounts;
use kasirmu_core::db::Store;
use kasirmu_core::db::assignments::ScopeType;
use kasirmu_core::entitlements::Entitlements;
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;
use kasirmu_core::{CoreError, LocationProfile};
// The debug-only Free->Premium shim below (`#[cfg(debug_assertions)]`) is the only
// consumer of `SubscriptionTier` in this file, so the name is imported only where
// it is used; release would otherwise see an unused import under `-D warnings`.
#[cfg(debug_assertions)]
use kasirmu_core::subscription::SubscriptionTier;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── DTOs ───────────────────────────────────────────────────────────

/// JSON-safe representation of a location profile for the front-end.
#[derive(Debug, Clone, Serialize, Deserialize, specta::Type)]
pub struct LocationProfileDto {
    /// Unique identifier.
    pub id: String,
    /// Base62 dynamic branch/location code (e.g. "01", "02").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
    /// Display name.
    pub name: String,
    /// Street address.
    pub address: String,
    /// ID of the associated tax.
    pub tax_id: String,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Timezone.
    pub timezone: String,
    /// Whether this is primary.
    pub is_primary: bool,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<LocationProfile> for LocationProfileDto {
    fn from(p: LocationProfile) -> Self {
        Self {
            id: p.id,
            code: None,
            name: p.name,
            address: p.address,
            tax_id: p.tax_id,
            currency: p.currency,
            timezone: p.timezone,
            is_primary: p.is_primary,
            created_at: p.created_at,
            updated_at: p.updated_at,
        }
    }
}

/// Helper to enrich a [`LocationProfileDto`] with its Base62 code.
pub fn to_location_dto(
    store: &Store<'_>,
    profile: LocationProfile,
) -> Result<LocationProfileDto, CoreError> {
    // Propagates: a code that cannot be READ is not a location without one, and
    // a blank `code` in a DTO is indistinguishable from a location whose code
    // was never assigned.
    let code = store.get_location_code(&profile.id)?;
    let mut dto = LocationProfileDto::from(profile);
    dto.code = code;
    Ok(dto)
}

/// Arguments for creating a location profile.
#[derive(Debug, Deserialize, specta::Type)]
pub struct CreateLocationArgs {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Street address.
    pub address: Option<String>,
    /// ID of the associated tax.
    pub tax_id: Option<String>,
    /// ISO-4217 currency code.
    pub currency: Option<String>,
    /// Timezone.
    pub timezone: Option<String>,
}

/// Arguments for updating a location profile.
#[derive(Debug, Deserialize, specta::Type)]
pub struct UpdateLocationArgs {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Street address.
    pub address: String,
    /// ID of the associated tax.
    pub tax_id: String,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Timezone.
    pub timezone: String,
}

// ── Canonical commands ─────────────────────────────────────────────

/// Get the primary location profile (global DB, unscoped).
///
/// # Errors
///
/// Returns [`BridgeError::Core`] on DB errors.
pub async fn get_primary_location(
    ctx: &BridgeCtx<'_>,
) -> Result<Option<LocationProfileDto>, BridgeError> {
    let conn = ctx.lock_global().await;
    let store = Store::new(&conn);
    let profile = store.get_primary_location()?;
    Ok(profile.map(|p| to_location_dto(&store, p)).transpose()?)
}

/// List location profiles for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:read`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn list_locations_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<LocationProfileDto>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    let profiles = store.list_locations()?;
    Ok(profiles
        .into_iter()
        .map(|p| to_location_dto(&store, p))
        .collect::<Result<Vec<_>, _>>()?)
}

/// Get a location profile for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:read`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn get_location_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<Option<LocationProfileDto>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    let profile = store.get_location_profile(id)?;
    Ok(profile.map(|p| to_location_dto(&store, p)).transpose()?)
}

/// Get the primary location for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:read`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn get_primary_location_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Option<LocationProfileDto>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    let profile = store.get_primary_location()?;
    Ok(profile.map(|p| to_location_dto(&store, p)).transpose()?)
}

/// Create a location profile for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:edit`,
/// [`BridgeError::Internal`] when the store lock is poisoned, the default
/// tenant subscription row is missing, or the location's own store database
/// cannot be created, and [`BridgeError::Core`] on DB and
/// subscription-limit errors.
///
/// A store-database failure is fatal to the call, not tolerated: the profile
/// row is written only after the branch's database exists, so this command
/// either returns a location that can be opened or returns an error and writes
/// nothing. Before O-M21 the creation failure was discarded and the profile was
/// inserted anyway, which produced a branch that failed later, in
/// `create_session`, with an error naming the open rather than the create.
pub async fn create_location_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &CreateLocationArgs,
) -> Result<LocationProfileDto, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);

    // C1.2: enforce the subscription tier's location-count limit before
    // creating a new location. Debug builds mirror the capability command's
    // bootstrap-Free development shim.
    let sub = TenantSubscription::load(&conn, "default")?
        .ok_or_else(|| BridgeError::Internal("default tenant subscription not found".into()))?;
    sub.verify_signature()?;
    // Quota tier now flows from the entitlements read model (Phase B one
    // limit table), so the gate and the caps projection share one source.
    //
    // MSL-36: the LEDGER-aware constructor. This door grants a capability, and
    // nothing on its path calls `validate_clock_rollback`, so the wall-clock
    // reader would hand the paid cap to a subscription whose grace window had
    // genuinely lapsed when the OS clock was rolled back.
    let tier =
        Entitlements::from_subscription_for_connection(&sub, &conn, UsageCounts::default()).tier;
    // Dev shim, and a deliberately PARKED release arm
    // (`docs/plans/_done/done-todo-open-debt-program.md`). Debug upgrades bootstrap-Free to
    // Premium so a fresh install is not dead-ended by a 1-location quota the
    // UI calls unlimited; release keeps Free and enforces the real limit.
    //
    // The release arm is not reachable from a test and is parked beside
    // `license.rs:670-683` rather than faked. Reaching the quota call below
    // means getting past `sub.verify_signature()?` above, and no fixture can
    // mint a verifying signature (`testing.rs:105-162` — the licence private
    // key is not in this checkout). The permission gate at `:220` is upstream
    // of the signature read, so it makes a PERMISSION refusal assertable in
    // both profiles — it does not make this quota outcome reachable. Do not
    // add a shared bootstrap/Free helper to get here: that converts a loud
    // forged-row error into a silent Free run.
    //
    // Debug coverage is implicit but real: `create_location_profile_scoped_
    // end_to_end_owner` succeeds on a Free-seeded db only because of this.
    #[cfg(debug_assertions)]
    let tier = if tier == SubscriptionTier::Free {
        SubscriptionTier::Premium
    } else {
        tier
    };
    store.enforce_location_quota(&tier)?;

    // The database manager still uses the historical store-db abstraction;
    // it is a physical data-store name, not the site-unit hierarchy term.
    //
    // O-M21: this result used to be DISCARDED — `let _ = …` with no log — so a
    // create that could not write the branch's database (an unwritable data
    // directory, a store id the manager refuses, a migration failure) still
    // returned `Ok` with the profile row inserted. The merchant got a branch
    // they could see and could not open: the failure surfaced one command
    // later, in `create_session`, as `opening store db: …` — an error naming
    // nothing about the create that had dropped the real cause. There is no
    // safe fallback here (a memory DB would be a branch whose data is gone on
    // restart, and `open_store` would still try the real path on the next
    // command), so the error propagates and nothing is inserted on failure.
    //
    // Ordering note: this runs BEFORE `create_location_profile`, so propagating
    // here leaves no profile row behind. Nothing in this function wrote
    // anything before this point (the quota gate arms an in-memory slot and
    // warms marker rows; neither is the profile), so the refusal is clean.
    //
    // Ruling R3 (path-free client errors) is honoured the same way
    // `topology/commands.rs:598` honours it: the cause — which carries the
    // absolute path — goes to the log at error level, and the returned message
    // names the store instead.
    //
    // MEASURED, on the pre-fix tree, with the fixture
    // `create_location_profile_refuses_when_the_store_db_cannot_be_created`:
    // the discarded call was `create_store_db("loc-..-o-m21")`, whose failure
    // `checked_store_db_path` reports without touching the filesystem. The
    // command then answered `Ok`, `list_locations_scoped` returned
    // `["default", "loc-..-o-m21"]`, and `store_db_exists` answered `false`.
    ctx.db_manager.create_store_db(&args.id).map_err(|e| {
        tracing::error!(
            location_id = %args.id,
            error = %e,
            "creating the location's store database failed — no profile was written"
        );
        BridgeError::Internal(format!(
            "creating store database for location '{}': {e}",
            args.id
        ))
    })?;

    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let profile = LocationProfile {
        id: args.id.clone(),
        name: args.name.clone(),
        address: args.address.clone().unwrap_or_default(),
        tax_id: args.tax_id.clone().unwrap_or_default(),
        currency: args.currency.clone().unwrap_or_else(|| "USD".into()),
        timezone: args.timezone.clone().unwrap_or_else(|| "UTC".into()),
        is_primary: false,
        created_at: now.clone(),
        updated_at: now,
    };
    let created = store.create_location_profile(&profile)?;
    Ok(to_location_dto(&store, created)?)
}

/// Update a location profile for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:edit` or when the
/// caller's assignment does not COVER the named location (ADR #47),
/// [`BridgeError::Invalid`] for a timezone outside the presets,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn update_location_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &UpdateLocationArgs,
) -> Result<LocationProfileDto, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    // ADR #47: the named location must be covered by the caller's
    // assignment — manager-of-A cannot update location B.
    ctx.require_permission_for_session_resource(
        &session,
        permissions::SETTINGS_EDIT,
        ScopeType::Location,
        &args.id,
    )
    .await?;
    // ADR #48 (Decision 2): the slice-4 editor offers exactly the three
    // Indonesian IANA zones. Reject anything else at the regional write
    // boundary, fail-closed, so a malformed or legacy payload cannot persist an
    // unparseable timezone. UTC is the column default for un-migrated rows and
    // is allowed through so an unrelated field edit still saves; the editor UI
    // never offers it, so every new write carries a real zone.
    if !kasirmu_core::regional::is_preset_location_timezone(&args.timezone)
        && !args.timezone.eq_ignore_ascii_case("UTC")
    {
        return Err(BridgeError::Invalid(format!(
            "timezone must be one of Asia/Jakarta, Asia/Makassar, Asia/Jayapura (got {})",
            args.timezone
        )));
    }
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    let updated = store.update_location_profile(
        &args.id,
        &args.name,
        &args.address,
        &args.tax_id,
        &args.currency,
        &args.timezone,
    )?;
    Ok(to_location_dto(&store, updated)?)
}

/// Set a location as primary for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:edit` or when the
/// caller's assignment does not COVER the named location (ADR #47),
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn set_primary_location_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<LocationProfileDto, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    // ADR #47: the named location must be covered by the caller's
    // assignment — manager-of-A cannot promote location B.
    ctx.require_permission_for_session_resource(
        &session,
        permissions::SETTINGS_EDIT,
        ScopeType::Location,
        id,
    )
    .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    let profile = store.set_primary_location(id)?;
    Ok(to_location_dto(&store, profile)?)
}

/// Delete a location profile for the session's tenant (ADR #7).
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:edit` or when the
/// caller's assignment does not COVER the named location (ADR #47),
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn delete_location_profile_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<(), BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    // ADR #47: the named location must be covered by the caller's
    // assignment — manager-of-A cannot delete location B.
    ctx.require_permission_for_session_resource(
        &session,
        permissions::SETTINGS_EDIT,
        ScopeType::Location,
        id,
    )
    .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    store.delete_location_profile(id)?;
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    if let Err(e) = ctx.db_manager.delete_store_db(id) {
        tracing::warn!(
            location_id = %id,
            error = %e,
            "location profile deleted but its database file remains"
        );
    }
    Ok(())
}

// ── KDS ticket prefix (W2-A consumer slice) ────────────────────
//
// Two commands over the landed core pair (`location_ticket_prefix` /
// `set_location_ticket_prefix`). The field deliberately does NOT ride on
// `LocationProfileDto`: the core slice chose the dedicated-getter shape (same
// row as `legal_entity_id`), so the profile DTO stays as wide as the table the
// settings screen reads and a prefix edit cannot fail an unrelated save.

/// Read one location's KDS ticket prefix for the session's tenant.
///
/// `None` means "no prefix" — the same sentinel the column stores as `''`.
/// There is no fallback to the legal entity's statutory fiscal prefix, by
/// design: a fiscal re-registration must not retitle kitchen tickets.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:read`,
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn get_location_ticket_prefix_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<Option<String>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_READ)
        .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    Ok(store.location_ticket_prefix(id)?)
}

/// Set (or clear) one location's KDS ticket prefix.
///
/// Returns the value AS STORED, after the core's normalization (trim +
/// ASCII-uppercase), so the caller echoes what will be enforced rather than
/// what was typed — `" kds-a "` comes back as `Some("KDS-A")`. An empty or
/// whitespace-only prefix clears it. Unknown ids are `NotFound`; a prefix
/// already used by another location of this tenant surfaces the partial
/// unique index's violation, unsmoothed.
///
/// # Errors
///
/// Returns [`BridgeError::InvalidSession`] for an unknown/expired token,
/// [`BridgeError::PermissionDenied`] without `settings:edit` or when the
/// caller's assignment does not COVER the named location (ADR #47),
/// [`BridgeError::Internal`] when the store lock is poisoned, and
/// [`BridgeError::Core`] on DB errors.
pub async fn set_location_ticket_prefix_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
    prefix: &str,
) -> Result<Option<String>, BridgeError> {
    let (session, _conn) = ctx.resolve_scope(session_token)?;
    ctx.require_session_permission(&session, permissions::SETTINGS_EDIT)
        .await?;
    // ADR #47: the named location must be covered by the caller's
    // assignment — manager-of-A cannot retitle location B's tickets.
    ctx.require_permission_for_session_resource(
        &session,
        permissions::SETTINGS_EDIT,
        ScopeType::Location,
        id,
    )
    .await?;
    let conn = _conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&conn);
    store.set_location_ticket_prefix(id, prefix)?;
    Ok(store.location_ticket_prefix(id)?)
}

#[cfg(test)]
#[path = "locations_tests.rs"]
mod locations_tests;
