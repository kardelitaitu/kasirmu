//! Tax-rate command DTOs and pure command bodies.
//!
//! Extracted from `kasirmu_bridge::tax` (bridge ceiling bank, 2026-12-28):
//! the rate/scope/window DTOs the TaxConfigurationScreen consumes and the
//! pure `&Connection` bodies behind them are tax-domain logic, so they
//! live in the tax module; the bridge keeps the eight session-scoped
//! doors (session resolution, permission and resource gates, lock
//! order), re-exports these types so shell imports, Specta registration
//! and wire shapes are unchanged, and delegates the `run_*` bodies.
//!
//! Error contract: every body returns the `kasirmu_core::CoreError` the
//! core store produced (the both-set scope refusal is a typed
//! `CoreError::Validation` raised here). The bridge maps it through its
//! `From<CoreError>` impl, so the wire error is exactly the
//! `BridgeError::Core` variant — same `CoreErrorKind` discriminator,
//! same message — the bodies produced before the move.
//!
//! Store construction stays cache-free (`Store::new`), as the bridge
//! bodies had it; gate order and error paths are verbatim ports.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use foundation::identity::{classify_identity, trimmed_identity_ref};
use kasirmu_core::CoreError;
use kasirmu_core::db::Store;
use kasirmu_core::db::tax::TaxRateWindow;
use kasirmu_core::tax_rate::RoundingMode;
use rusqlite::{Connection, OptionalExtension};

/// DTO for a tax rate sent to the front-end.
#[derive(Debug, Serialize, specta::Type)]
pub struct TaxRateDto {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Rate Bps.
    pub rate_bps: i64,
    /// Whether this is default.
    pub is_default: bool,
    /// Whether this is inclusive.
    pub is_inclusive: bool,
    /// Display Rate.
    pub display_rate: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
    /// The rate's authoring scope, joined from `list_tax_rate_scopes`
    /// (Option B side-channel: the core `TaxRate` struct stays 7 fields and
    /// the sync snapshot wire is untouched). `None` only when the active
    /// row has no scope entry, which a migrated database does not produce.
    pub scope: Option<TaxRateScopeDto>,
    /// The rate's validity window, joined the same way.
    pub window: Option<TaxRateWindowDto>,
}

/// The authoring scope of a tax-rate row, in wire form.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TaxRateScopeDto {
    /// `global` | `legal_entity` | `location`.
    pub scope: String,
    /// The owning legal entity, for entity-scoped rows.
    pub legal_entity_id: Option<String>,
    /// The owning location, for location-scoped rows.
    pub location_id: Option<String>,
}

/// The validity window of a tax-rate row, in wire form.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct TaxRateWindowDto {
    /// Inclusive first business date, `YYYY-MM-DD`. `None` = no lower bound.
    pub effective_from: Option<String>,
    /// EXCLUSIVE last business date, `YYYY-MM-DD`. `None` = never expires.
    pub effective_to: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Createtaxrateargs.
pub struct CreateTaxRateArgs {
    /// Display name.
    pub name: String,
    /// Rate Bps.
    pub rate_bps: i64,
    /// Whether this is default.
    pub is_default: bool,
    /// Whether this is inclusive.
    pub is_inclusive: bool,
    /// Scope the rate to this legal entity (mutually exclusive with
    /// `location_id`; omit both for the tenant-global arm).
    pub legal_entity_id: Option<String>,
    /// Scope the rate to this location (mutually exclusive with
    /// `legal_entity_id`).
    pub location_id: Option<String>,
    /// Inclusive first business date, `YYYY-MM-DD`. Strict; `None` = no
    /// lower bound.
    pub effective_from: Option<String>,
    /// EXCLUSIVE last business date, `YYYY-MM-DD`. Strict; `None` = never
    /// expires.
    pub effective_to: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Updatetaxrateargs.
pub struct UpdateTaxRateArgs {
    /// Unique identifier.
    pub id: String,
    /// Display name.
    pub name: String,
    /// Rate Bps.
    pub rate_bps: i64,
    /// Whether this is default.
    pub is_default: bool,
    /// Whether this is inclusive.
    pub is_inclusive: bool,
    /// New scope for the rate (mutually exclusive with `location_id`).
    /// F1 SURFACING DEBT: moving a rate between tiers silently empties the
    /// vacated tier's default — the configuration UI must warn.
    pub legal_entity_id: Option<String>,
    /// New location scope (mutually exclusive with `legal_entity_id`).
    pub location_id: Option<String>,
    /// New inclusive first business date, `YYYY-MM-DD`.
    pub effective_from: Option<String>,
    /// New exclusive last business date, `YYYY-MM-DD`.
    pub effective_to: Option<String>,
}

#[derive(Debug, Deserialize, specta::Type)]
/// Setcategorytaxratesargs.
pub struct SetCategoryTaxRatesArgs {
    /// ID of the associated category.
    pub category_id: String,
    /// Tax Rate Ids.
    pub tax_rate_ids: Vec<String>,
}

#[derive(Debug, Serialize, specta::Type)]
/// Categorytaxraterow.
pub struct CategoryTaxRateRow {
    /// ID of the associated category.
    pub category_id: String,
    /// Tax Rate Ids.
    pub tax_rate_ids: Vec<String>,
}

/// DTO for tax-rate reference counts sent to the front-end.
///
/// # Wire
///
/// Deliberately **snake_case, with no `rename_all`**. The renderer reads
/// `sale_lines` — declared at `ui/src/api/tax.ts:114` and consumed by the
/// tax configuration screen's delete guard, whose Confirm button is
/// `disabled={(pendingDeleteCounts?.sale_lines ?? 0) > 0}`. This type used to
/// carry `rename_all = "camelCase"`, which emitted `saleLines` instead, so the
/// guard read `undefined`, `undefined > 0` is `false`, and the dialog offered a
/// rate that historical sale lines reference with no warning and a live Confirm
/// button. The backend refused the delete anyway
/// (`crates/kasirmu-core/src/db/tax/rates.rs:359`), which is why the bug cost the
/// operator the warning rather than the data — and why nothing surfaced it:
/// two of these three fields are single words, so they are spelled the same in
/// either convention, and only the key that gated the button moved.
///
/// Pinned by `tax_rate_dependency_counts_wire_is_the_key_the_delete_guard_reads`
/// against the renderer's declaration, not against this file.
#[derive(Debug, Serialize, specta::Type)]
pub struct TaxRateDependencyCountsDto {
    /// Number of product assignments referencing this rate.
    pub products: i64,
    /// Number of category assignments referencing this rate.
    pub categories: i64,
    /// Number of historical sale lines referencing this rate.
    pub sale_lines: i64,
}

/// Project a core scope onto its wire form.
fn scope_dto(s: &kasirmu_core::db::tax::TaxRateScope) -> TaxRateScopeDto {
    use kasirmu_core::db::tax::TaxRateScope;
    match s {
        TaxRateScope::Global => TaxRateScopeDto {
            scope: "global".into(),
            legal_entity_id: None,
            location_id: None,
        },
        TaxRateScope::LegalEntity(id) => TaxRateScopeDto {
            scope: "legal_entity".into(),
            legal_entity_id: Some(id.clone()),
            location_id: None,
        },
        TaxRateScope::Location(id) => TaxRateScopeDto {
            scope: "location".into(),
            legal_entity_id: None,
            location_id: Some(id.clone()),
        },
    }
}

/// Project a core validity window onto its wire form.
fn window_dto(w: &kasirmu_core::db::tax::TaxRateWindow) -> TaxRateWindowDto {
    TaxRateWindowDto {
        effective_from: w.effective_from.clone(),
        effective_to: w.effective_to.clone(),
    }
}

/// Project a core `TaxRate` onto the wire DTO, with scope/window unfilled.
fn to_dto(r: kasirmu_core::tax_rate::TaxRate) -> TaxRateDto {
    let display_rate = r.display_rate();
    TaxRateDto {
        id: r.id,
        name: r.name,
        rate_bps: r.rate_bps,
        is_default: r.is_default,
        is_inclusive: r.is_inclusive,
        display_rate,
        created_at: r.created_at,
        updated_at: r.updated_at,
        scope: None,
        window: None,
    }
}

/// Resolve the optional scope args to a core scope, refusing the both-set
/// combination the core CHECK would reject anyway — at the boundary, with
/// a message that names the mistake rather than a SQLite error.
/// Shared with the bridge authorize gate, which must refuse the
/// both-set combination with this exact message after its permission
/// check — one definition, so the two refusal shapes cannot drift.
///
/// A garbled single id is refused FIRST, naming its own field:
/// `TaxRateScope::classify` answers `None` for a blank id exactly as it
/// does for the both-set combination, so classifying first reported a
/// blank `location_id` as a `legal_entity_id` mutual-exclusion fault —
/// a refusal that named the wrong field and the wrong mistake.
pub fn scoped_scope(
    legal_entity_id: Option<&str>,
    location_id: Option<&str>,
) -> Result<kasirmu_core::db::tax::TaxRateScope, CoreError> {
    // classify answers None for two different mistakes: both targets
    // set, and a present-but-blank target (NULL means unscoped, so a
    // blank id names no tier). Name the actual one, blank first: a
    // blank location_id reported as a mutual-exclusion fault on
    // legal_entity_id sends the operator to a field they filled in
    // correctly — or never set — while the garbled field goes
    // unnamed. The check therefore runs even when both targets are
    // set; mutual exclusion is what remains once both spellings are
    // well-formed. A non-blank but padded, interior-whitespace or
    // control-bearing spelling is the garbled class
    // `refuse_garbled_id` refuses for every other id at this
    // boundary, with that same message.
    for (field, value) in [
        ("legal_entity_id", legal_entity_id),
        ("location_id", location_id),
    ] {
        if let Some(id) = value {
            if trimmed_identity_ref(Some(id)).is_none() {
                return Err(CoreError::Validation {
                    field,
                    message: format!("{field} must not be empty; NULL means unscoped"),
                });
            }
            refuse_garbled_id(field, id)?;
        }
    }
    kasirmu_core::db::tax::TaxRateScope::classify(legal_entity_id, location_id).ok_or_else(|| {
        CoreError::Validation {
            field: "legal_entity_id",
            message: "legal_entity_id and location_id are mutually exclusive: a tax rate                       is entity-scoped OR location-scoped OR tenant-global"
                .into(),
        }
    })
}

/// Refuse a blank, whitespace-bearing, or control-bearing
/// identifier at the command boundary, naming the garbled field.
/// The core doors answer a garbled rate id with `NotFound`
/// (indistinguishable from a genuinely missing row), a garbled
/// category id with a bare foreign-key `Db` error, and a garbled
/// dependency-count id with silent all-zero counts that mask the
/// real row's references; none tells the operator which field was
/// garbled, and a padded spelling must never be trimmed into the
/// row it almost names. Classification is the foundation identity
/// seam's strict rule ([`classify_identity`]): empty, any
/// whitespace (padding or an interior gap; tab/newline classify
/// as whitespace there), or any control character refuses, and
/// every fault maps to the one pinned message below.
fn refuse_garbled_id(field: &'static str, id: &str) -> Result<(), CoreError> {
    classify_identity(id).map_err(|_fault| CoreError::Validation {
        field,
        message: format!(
            "{field} must not be blank, padded with whitespace, or contain control characters"
        ),
    })
}

/// Render a stored `is_active` value for a refusal message, whatever
/// storage class a tampered/restored row parked in the column.
fn shown_is_active(value: &rusqlite::types::Value) -> String {
    use rusqlite::types::Value;
    match value {
        Value::Null => "NULL".into(),
        Value::Integer(n) => n.to_string(),
        Value::Real(r) => r.to_string(),
        Value::Text(t) => format!("{t:?}"),
        Value::Blob(b) => format!("blob({} bytes)", b.len()),
    }
}

/// Refuse a stored `is_active` that is not exactly the integer 0 or
/// 1, naming the rate. `ids` restricts the check to the rows a
/// targeted door was asked about (chunked below SQLite's variable
/// limit, like the core batch reads); `None` checks every row, for
/// the listing. Every core door behind this module filters
/// `is_active = 1` in SQL, so without this projection a
/// tampered/restored 2 or -1 — or a type-variant flag (`'active'`
/// TEXT, 1.5 REAL, a BLOB) the column affinity does not normalise
/// — reads as archived on the list/rounding doors (the rate
/// silently vanishes, its rounding directive silently drops) and
/// as `NotFound` on the targeted doors (indistinguishable from a
/// rate that never existed, so nothing names the corrupt field to
/// repair). Archived (0) and unknown ids are untouched: they keep
/// each door's documented hidden/`NotFound` contract.
fn refuse_corrupt_is_active(conn: &Connection, ids: Option<&[&str]>) -> Result<(), CoreError> {
    let chunks: Vec<Option<&[&str]>> = match ids {
        None => vec![None],
        Some(ids) => ids.chunks(500).map(Some).collect(),
    };
    for chunk in chunks {
        let (sql, params): (String, Vec<&str>) = match chunk {
            None => (
                "SELECT id, is_active FROM tax_rates
                 WHERE typeof(is_active) <> 'integer' OR is_active NOT IN (0, 1)
                 ORDER BY id LIMIT 1"
                    .into(),
                Vec::new(),
            ),
            Some(chunk) => {
                let placeholders = (1..=chunk.len())
                    .map(|i| format!("?{i}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                (
                    format!(
                        "SELECT id, is_active FROM tax_rates
                         WHERE id IN ({placeholders})
                           AND (typeof(is_active) <> 'integer' OR is_active NOT IN (0, 1))
                         ORDER BY id LIMIT 1"
                    ),
                    chunk.to_vec(),
                )
            }
        };
        let corrupt: Option<(String, rusqlite::types::Value)> = conn
            .query_row(&sql, rusqlite::params_from_iter(params.iter()), |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        if let Some((id, is_active)) = corrupt {
            return Err(CoreError::Validation {
                field: "is_active",
                message: format!(
                    "tax rate {id} stores is_active {}, outside 0 or 1",
                    shown_is_active(&is_active)
                ),
            });
        }
    }
    Ok(())
}

// ── Pure bodies ──────────────────────────────────────────────────────

/// Business logic for listing tax rates over a locked store connection.
///
/// Joins `list_tax_rate_scopes()` so each row carries its authoring scope
/// and validity window (Option B side-channel composition — the core
/// `TaxRate` struct is not widened, and the sync snapshot wire is
/// untouched: this join lives entirely in the IPC response).
///
/// # Errors
///
/// Returns [`CoreError`] when either tax query fails, a typed
/// `Validation` naming `is_active` when a stored row's flag is
/// neither 0 nor 1, and a typed `Validation` naming `rate_bps`
/// when a stored active rate sits outside the authoring bound
/// `0..=MAX_TAX_RATE_BPS` (TAX-04): the repository door beside
/// this one already refuses both rows (`project_row` /
/// `bounded_rate_bps`). The core list filters `is_active = 1` in
/// SQL, so without the flag check a tampered/restored 2 or -1 on
/// the default rate would vanish from this listing with no error
/// anywhere while sales fall back untaxed or to another tier;
/// vending an out-of-bound rate would present a rate the
/// authoring door rejects as a normal editable row while pricing
/// from it charges tax nobody authored, or negates it. A stored
/// active row whose scope id is blank, padded, or control-bearing
/// likewise refuses with a typed `Validation` naming
/// `legal_entity_id` / `location_id`: NULL means unscoped, so a
/// present-but-blank id names no tier (core's scope list would
/// misreport it as scoped to both), and a padded/control spelling
/// can never exact-match the tier row the scoped resolver looks
/// up, so the rate silently never prices its tier while the
/// listing vends it as scoped — the authoring door already names
/// the blank target ([`scoped_scope`]), so the stored door names
/// the same field. Archived rows (`is_active = 0`) are filtered
/// before every check, so garbage parked on a retired row cannot
/// block the listing.
pub fn run_list_tax_rates(conn: &Connection) -> Result<Vec<TaxRateDto>, CoreError> {
    // Exact is_active projection, mirroring the repository door:
    // the core list's `is_active = 1` filter would otherwise hide
    // a non-boolean flag as if the rate were archived.
    refuse_corrupt_is_active(conn, None)?;
    let store = Store::new(conn);
    let rates = store.list_tax_rates()?;
    for rate in &rates {
        if !(0..=kasirmu_core::db::tax::MAX_TAX_RATE_BPS).contains(&rate.rate_bps) {
            return Err(CoreError::Validation {
                field: "rate_bps",
                message: format!(
                    "tax rate {} stores rate_bps {}, outside 0..={} bps",
                    rate.id,
                    rate.rate_bps,
                    kasirmu_core::db::tax::MAX_TAX_RATE_BPS
                ),
            });
        }
    }
    // Exact stored-scope projection, for the same reason as the
    // flag/rate checks above: classify answers None for a blank
    // scope id exactly as it does for both columns set, so core's
    // scope list would name a mutual-exclusion fault that does
    // not exist, and a padded/control spelling classifies as a
    // tier the resolver's exact match can never reach. Name the
    // garbled column instead, before the scope join runs.
    let mut stmt = conn.prepare(
        "SELECT id, legal_entity_id, location_id FROM tax_rates
         WHERE is_active = 1 ORDER BY id",
    )?;
    let scope_rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, Option<String>>(2)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    for (id, legal_entity_id, location_id) in &scope_rows {
        for (field, value) in [
            ("legal_entity_id", legal_entity_id),
            ("location_id", location_id),
        ] {
            if let Some(value) = value {
                if classify_identity(value).is_err() {
                    return Err(CoreError::Validation {
                        field,
                        message: format!(
                            "tax rate {id} stores {field} {value:?}, which names no tier; \
                             NULL means unscoped"
                        ),
                    });
                }
            }
        }
    }
    let scopes = store.list_tax_rate_scopes()?;
    let by_id: HashMap<&str, &kasirmu_core::db::tax::TaxRateScopeInfo> =
        scopes.iter().map(|s| (s.id.as_str(), s)).collect();
    Ok(rates
        .into_iter()
        .map(|r| {
            let mut dto = to_dto(r);
            if let Some(info) = by_id.get(dto.id.as_str()) {
                dto.scope = Some(scope_dto(&info.scope));
                dto.window = Some(window_dto(&info.window));
            }
            dto
        })
        .collect())
}

/// Business logic for creating a tax rate.
///
/// Routes on the optional scope/window args: any of them present sends the
/// write to the tier-scoped core fn (`create_tax_rate_scoped`, which
/// validates the window and the scope target and clears only its own
/// tier's default); all absent keeps the legacy global-arm write so
/// existing callers behave byte-identically. Both-set entity+location is
/// refused here, before the core could see it.
///
/// # Errors
///
/// Returns [`CoreError`] for the mutual-exclusion refusal (a typed
/// `Validation` error) and for any core write failure (scope/window
/// validation, bounded-range rejection TAX-04).
pub fn run_create_tax_rate(
    conn: &Connection,
    args: &CreateTaxRateArgs,
) -> Result<TaxRateDto, CoreError> {
    let store = Store::new(conn);
    let wants_scope = args.legal_entity_id.is_some()
        || args.location_id.is_some()
        || args.effective_from.is_some()
        || args.effective_to.is_some();
    let dto = if wants_scope {
        let scope = scoped_scope(args.legal_entity_id.as_deref(), args.location_id.as_deref())?;
        let window = TaxRateWindow {
            effective_from: args.effective_from.clone(),
            effective_to: args.effective_to.clone(),
        };
        let rate = store.create_tax_rate_scoped(
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
            &scope,
            &window,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&scope));
        dto.window = Some(window_dto(&window));
        dto
    } else {
        let rate = store.create_tax_rate(
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&kasirmu_core::db::tax::TaxRateScope::Global));
        dto.window = Some(window_dto(&TaxRateWindow {
            effective_from: None,
            effective_to: None,
        }));
        dto
    };
    Ok(dto)
}

/// Business logic for updating a tax rate.
///
/// Same routing rule as [`run_create_tax_rate`]: scope/window args present
/// route to the tier-scoped core fn, all absent keep the legacy global-arm
/// write — unless the stored row is itself scoped or windowed, in which
/// case the all-absent shape preserves the stored scope/window through
/// the scoped writer (the legacy writer would clear the global tier
/// default on a default claim and report the wrong tier).
/// F1 SURFACING DEBT: a tier change (new legal_entity_id or
/// location_id) silently empties the vacated tier's default — the UI must
/// warn before saving, because nothing re-fills that tier.
///
/// # Errors
///
/// Returns [`CoreError`] for a blank or whitespace-bearing rate id,
/// for a stored `is_active` that is not exactly 0 or 1 (a typed
/// `Validation` naming `is_active` — the core writers filter
/// `is_active = 1`, so without it a corrupt flag answers the same
/// `NotFound` as a rate that never existed), and the
/// mutual-exclusion refusal (typed `Validation` errors naming the
/// field) and for any core write failure (validation / not-found
/// on the rate row).
pub fn run_update_tax_rate(
    conn: &Connection,
    args: &UpdateTaxRateArgs,
) -> Result<TaxRateDto, CoreError> {
    refuse_garbled_id("id", &args.id)?;
    refuse_corrupt_is_active(conn, Some(&[args.id.as_str()]))?;
    let store = Store::new(conn);
    let wants_scope = args.legal_entity_id.is_some()
        || args.location_id.is_some()
        || args.effective_from.is_some()
        || args.effective_to.is_some();
    let dto = if wants_scope {
        let scope = scoped_scope(args.legal_entity_id.as_deref(), args.location_id.as_deref())?;
        let window = TaxRateWindow {
            effective_from: args.effective_from.clone(),
            effective_to: args.effective_to.clone(),
        };
        let rate = store.update_tax_rate_scoped(
            &args.id,
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
            &scope,
            &window,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&scope));
        dto.window = Some(window_dto(&window));
        dto
    } else if let Some(stored) = store
        .list_tax_rate_scopes()?
        .into_iter()
        .find(|info| info.id == args.id)
        .filter(|info| {
            !matches!(info.scope, kasirmu_core::db::tax::TaxRateScope::Global)
                || info.window.effective_from.is_some()
                || info.window.effective_to.is_some()
        })
    {
        // All-absent args on a row stored scoped or windowed: the
        // legacy core writer preserves the stored scope/window
        // columns but clears the GLOBAL tier default when the flag
        // is claimed, and this arm used to report global/no-window
        // regardless. Route through the scoped writer carrying the
        // stored scope/window so the default claim clears only the
        // tier the row belongs to and the DTO reports the stored tier.
        let rate = store.update_tax_rate_scoped(
            &args.id,
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
            &stored.scope,
            &stored.window,
        )?;
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&stored.scope));
        dto.window = Some(window_dto(&stored.window));
        dto
    } else {
        let mut rate = store.update_tax_rate(
            &args.id,
            &args.name,
            args.rate_bps,
            args.is_default,
            args.is_inclusive,
        )?;
        // The legacy core writer returns an empty `created_at`
        // (the scoped writer carries the stored one over). Re-read
        // the row this update just wrote so the DTO vends the real
        // creation stamp, matching the scoped arm and the list
        // door; reading after the write also means a row whose
        // stored flags/rate this update repaired is projected in
        // its repaired shape. A row archived by another writer in
        // between keeps the writer's stamp rather than turning a
        // landed update into a not-found.
        if let Some(stored) = store.get_tax_rate(&args.id)? {
            rate.created_at = stored.created_at;
        }
        let mut dto = to_dto(rate);
        dto.scope = Some(scope_dto(&kasirmu_core::db::tax::TaxRateScope::Global));
        dto.window = Some(window_dto(&TaxRateWindow {
            effective_from: None,
            effective_to: None,
        }));
        dto
    };
    Ok(dto)
}

/// Business logic for listing category tax rates over a locked connection.
///
/// # Errors
///
/// Returns [`CoreError`] when the category list or an assignment
/// lookup fails.
pub fn run_list_category_tax_rates(db: &Connection) -> Result<Vec<CategoryTaxRateRow>, CoreError> {
    let store = Store::new(db);
    let categories = store.list_categories()?;

    // O-M17: batch-load tax rates for all categories in one query
    let category_ids: Vec<String> = categories.iter().map(|c| c.id.clone()).collect();
    let mut rate_map = store.get_category_tax_rates_batch(&category_ids)?;

    let mut rows = Vec::with_capacity(categories.len());
    for cat in categories {
        // The batch map only carries categories with assignments, so
        // presence in the map is the whole inclusion rule.
        if let Some(ids) = rate_map.remove(&cat.id) {
            rows.push(CategoryTaxRateRow {
                category_id: cat.id,
                tax_rate_ids: ids,
            });
        }
    }
    Ok(rows)
}

/// Business logic for the batch rounding-mode read (mirrors
/// [`run_list_tax_rates`]).
///
/// # Errors
///
/// Returns [`CoreError`] for a blank, whitespace-bearing, or
/// control-bearing rate id in the batch (a typed `Validation`
/// naming `rate_ids`, refusing the whole batch before any read):
/// a garbled spelling of a rate carrying a statutory directive
/// would otherwise read as `None` ("the preference applies") and
/// silently drop the
/// directive. A well-formed unknown id keeps the core batch
/// contract and reads as `None`. Also returns [`CoreError`] when
/// a requested row's stored `is_active` is neither 0 nor 1 (a
/// typed `Validation` naming `is_active`, like the list door's
/// exact projection): the core batch filters `is_active = 1` in
/// SQL, so a tampered/restored 2, -1, or NULL on a rate carrying
/// a statutory directive would read as `None` and silently drop
/// the directive, rounding tax by the preference instead. A
/// corrupt flag on a row the batch did not request does not
/// block the read. Also returns [`CoreError`] when the batch
/// read fails — including the core's loud refusal on an
/// out-of-alphabet stored value.
pub fn run_list_tax_rate_rounding_modes(
    conn: &Connection,
    rate_ids: &[&str],
) -> Result<HashMap<String, Option<RoundingMode>>, CoreError> {
    for id in rate_ids {
        refuse_garbled_id("rate_ids", id)?;
    }
    // Exact is_active projection for the requested rows only,
    // mirroring the list door: archived (0) keeps reading `None`,
    // a non-boolean flag refuses instead of hiding the directive.
    refuse_corrupt_is_active(conn, Some(rate_ids))?;
    let store = Store::new(conn);
    store.list_tax_rate_rounding_modes(rate_ids)
}

/// Business logic for deleting (archiving) a tax rate.
///
/// # Errors
///
/// Returns [`CoreError`] for a blank, whitespace-bearing, or
/// control-bearing rate id (a typed `Validation` naming `id`,
/// refused before any write), for a stored `is_active` that is
/// not exactly 0 or 1 (a typed `Validation` naming `is_active`,
/// where the core archive would answer `NotFound`), for the
/// coverage-guard refusal (deleting a tier's last covering rate),
/// and for not-found on the rate row.
pub fn run_delete_tax_rate(conn: &Connection, id: &str) -> Result<(), CoreError> {
    refuse_garbled_id("id", id)?;
    refuse_corrupt_is_active(conn, Some(&[id]))?;
    Store::new(conn).delete_tax_rate(id)
}

/// Business logic for the dependency (reference) counts of a tax rate:
/// what archiving it would detach (product/category assignments) and
/// what blocks it (historical sale lines).
///
/// # Errors
///
/// Returns [`CoreError`] for a blank, whitespace-bearing, or
/// control-bearing rate id (a typed `Validation` naming `id`),
/// for a stored `is_active` that is not exactly 0 or 1 (a typed
/// `Validation` naming `is_active`, where the existence read
/// would answer `NotFound`), and for a well-formed but unknown
/// (or archived) rate id (a typed
/// `NotFound` naming the tax rate): the core counts are plain
/// COUNTs, so without the boundary and existence checks a garbled
/// or unknown spelling reads as all-zero and masks the real
/// rate's dependencies from the delete-confirmation guard.
pub fn run_tax_rate_dependency_counts(
    conn: &Connection,
    id: &str,
) -> Result<TaxRateDependencyCountsDto, CoreError> {
    refuse_garbled_id("id", id)?;
    refuse_corrupt_is_active(conn, Some(&[id]))?;
    let store = Store::new(conn);
    if store.get_tax_rate(id)?.is_none() {
        return Err(CoreError::NotFound {
            entity: "tax_rate",
            id: id.to_owned(),
        });
    }
    let counts = store.tax_rate_dependency_counts(id)?;
    Ok(TaxRateDependencyCountsDto {
        products: counts.products,
        categories: counts.categories,
        sale_lines: counts.sale_lines,
    })
}

/// Business logic for setting (replacing) the tax rates assigned to a
/// category.
///
/// # Errors
///
/// Returns [`CoreError`] for a blank or whitespace-bearing
/// category or rate id (a typed `Validation` naming the field,
/// refused before any write), for a rate whose stored `is_active`
/// is not exactly 0 or 1 (a typed `Validation` naming
/// `is_active`, where the core assignment guard would answer
/// `NotFound`), for a well-formed but unknown
/// category id (a typed `NotFound` naming the category — the
/// core door would answer a
/// bare foreign-key `Db` error when rates are assigned and silent
/// success when the list is empty, so a clear of a category that
/// does not exist would read as done), and for an unknown rate id.
pub fn run_set_category_tax_rates(
    conn: &Connection,
    args: &SetCategoryTaxRatesArgs,
) -> Result<(), CoreError> {
    refuse_garbled_id("category_id", &args.category_id)?;
    for id in &args.tax_rate_ids {
        refuse_garbled_id("tax_rate_ids", id)?;
    }
    let rate_ids: Vec<&str> = args.tax_rate_ids.iter().map(String::as_str).collect();
    refuse_corrupt_is_active(conn, Some(&rate_ids))?;
    let store = Store::new(conn);
    if store.get_category(&args.category_id)?.is_none() {
        return Err(CoreError::NotFound {
            entity: "category",
            id: args.category_id.clone(),
        });
    }
    store.set_category_tax_rates(&args.category_id, &args.tax_rate_ids)
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
