//! Regional configuration — kasirmu-core facade over `foundation::regional`.
//!
//! The pure regional domain (scope chain, market presets, statutory rates,
//! residency vocabulary, axis validation) lives in the foundation tier:
//! none of it needs a database driver, and keeping it there is what the
//! core-size ceiling measures. This module re-exports that surface so every
//! `crate::regional::…` / `kasirmu_core::regional::…` path is unchanged, and
//! keeps the two pieces that genuinely belong to core:
//!
//! - [`validate_regional_axis_value`](crate::regional::validate_regional_axis_value),
//!   wrapped to preserve the exact `CoreError::Validation` field/message
//!   semantics its callers match on (the foundation function returns
//!   `foundation::ValidationError`);
//! - the two `rusqlite` functions, [`load_active_market_profile`] and
//!   [`verify_regional_mutation_allowed`].
//!
//! `RegionCode::parse` is an inherent method, so it cannot be wrapped here;
//! it returns `foundation::ValidationError`, which converts into
//! `CoreError::Validation` with the identical field/message via the
//! existing `From` impl in `crate::error`, so `?` call sites are unchanged.

pub use foundation::regional::{
    ActiveMarketProfile, ConfigScope, DEFAULT_CURRENCY, DEFAULT_LOCALE, DEFAULT_REGION,
    DEFAULT_TIMEZONE, LOCATION_TIMEZONES, RegionCode, RegionalConfig, RegionalLayer,
    RegionalMarketPreset, RegionalValue, SEA_MARKET_PRESETS, StatutoryTaxCategory, TaxRegime,
    TaxRegimeRate, TaxRegimeScope, is_preset_location_timezone, is_valid_bcp47_locale,
    is_valid_iso3166_alpha2, regional_preset_for_country, regional_tax_regime_for_country,
    statutory_tax_rate_bps_for_country,
};

/// Validate and canonicalise one regional axis value at the write boundary.
///
/// Thin wrapper over `foundation::regional::validate_regional_axis_value`
/// (where the axis rules are documented) preserving this crate's error
/// surface: a rejection is `CoreError::Validation` with the same `field`
/// and `message` the pre-extraction implementation produced.
pub fn validate_regional_axis_value(
    axis: &'static str,
    raw: &str,
) -> Result<String, crate::CoreError> {
    Ok(foundation::regional::validate_regional_axis_value(
        axis, raw,
    )?)
}

/// Load and compile the [`ActiveMarketProfile`] for `location_id` from the
/// local SQLite database in a single read pass.
///
/// Call this once on cold boot; the result is placed in Tauri application
/// state and never re-read during a sale. Returns
/// [`crate::CoreError::NotFound`] when the location or its legal entity is
/// missing.
pub fn load_active_market_profile(
    conn: &rusqlite::Connection,
    location_id: &str,
) -> Result<ActiveMarketProfile, crate::CoreError> {
    use rusqlite::OptionalExtension;
    // ── 1. Location + legal entity (Location -> Legal Entity inheritance) ──
    let row: Option<(String, String, String, String, String)> = conn
        .query_row(
            "SELECT COALESCE(NULLIF(l.currency, ''), NULLIF(le.currency, ''), '') AS currency,
                    COALESCE(NULLIF(l.timezone, ''), NULLIF(le.timezone, ''), '') AS timezone,
                    COALESCE(NULLIF(l.locale, ''), NULLIF(le.locale, ''), '') AS locale,
                    COALESCE(l.legal_entity_id, '') AS legal_entity_id,
                    COALESCE(le.country_code, '') AS country_code
             FROM locations l
             LEFT JOIN legal_entities le ON le.id = l.legal_entity_id
             WHERE l.id = ?1",
            rusqlite::params![location_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()
        .map_err(crate::CoreError::Db)?;

    let (currency, timezone, locale, legal_entity_id, country_code) =
        row.ok_or_else(|| crate::CoreError::NotFound {
            entity: "location",
            id: location_id.to_owned(),
        })?;

    // ── 2. Tax regime (name only) ─────────────────────────────────────
    // Derive a human-readable regime tag from the country_code convention.
    // This uses regional_tax_regime_for_country to map known regional presets
    // (ADR-59 / Phase 2) or falls back to "LOCAL/<CC>" for unmapped markets.
    let tax_regime = regional_tax_regime_for_country(&country_code);

    // ── 3. Enabled payment rails (entity → location precedence) ──────────
    let mut stmt = conn
        .prepare(
            "SELECT lpm.rail_code, lpm.is_enabled
             FROM local_payment_methods lpm
             WHERE (
                 (lpm.scope_type = 'legal_entity' AND lpm.scope_id = ?1)
                 OR (lpm.scope_type = 'location'   AND lpm.scope_id = ?2)
               )
             ORDER BY
               CASE lpm.scope_type WHEN 'location' THEN 0 ELSE 1 END,
               lpm.label, lpm.rail_code",
        )
        .map_err(crate::CoreError::Db)?;

    // **REGIONAL-RAIL-READ-FAILOPEN-01.** A row whose `rail_code` cannot be
    // decoded is a read failure, not an absent rail: collecting with
    // `Result<_, _>::ok` would silently drop that rail from the whitelist,
    // and the tender UI treats a SHORT whitelist as authoritative. Propagate
    // the error so a corrupt page/type mismatch cannot silently withhold a
    // configured tender.
    let rails: Vec<(String, i64)> = stmt
        .query_map(rusqlite::params![legal_entity_id, location_id], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(crate::CoreError::Db)?
        .collect::<Result<Vec<(String, i64)>, _>>()
        .map_err(crate::CoreError::Db)?;

    // Location rows come first, so the first occurrence of a rail_code is
    // authoritative: a location disable (or non-boolean) must not fall
    // through to the entity enable, matching the checkout surface.
    let mut seen = std::collections::HashSet::new();
    let enabled_payment_rails: Vec<String> = rails
        .into_iter()
        .filter_map(|(code, enabled)| (seen.insert(code.clone()) && enabled == 1).then_some(code))
        .collect();

    Ok(ActiveMarketProfile {
        location_id: location_id.to_owned(),
        legal_entity_id,
        country_code,
        currency,
        default_locale: locale,
        timezone,
        tax_regime,
        enabled_payment_rails,
    })
}

/// Guard regional mutation while a shift is open for `location_id`.
///
/// Looks up the location via the `terminals.bound_location_id` column
/// (renamed from `bound_store_id` in migration
/// `20260906_rename_store_to_location.sql`). If any shift for the location
/// has `closed_at IS NULL` the mutation is rejected with
/// [`crate::CoreError::Validation`] on `field = "regional_settings"`.
///
/// This is a read-only guard, not a write: call it inside the same
/// transaction as the write that follows.
pub fn verify_regional_mutation_allowed(
    conn: &rusqlite::Connection,
    location_id: &str,
) -> Result<(), crate::CoreError> {
    use rusqlite::OptionalExtension;
    // `shifts` has no `location_id` column — join through `terminals`.
    // `terminals.bound_location_id` (renamed from `bound_store_id` in
    // migration 20260906_rename_store_to_location.sql) is the FK to
    // `inventory_locations.id`. If a future migration adds `location_id`
    // directly to `shifts`, simplify to a single-table predicate.
    let open: Option<String> = conn
        .query_row(
            "SELECT s.id FROM shifts s
             JOIN terminals t ON t.id = s.terminal_id
             WHERE t.bound_location_id = ?1
               AND s.closed_at IS NULL
             LIMIT 1",
            rusqlite::params![location_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(crate::CoreError::Db)?;

    if open.is_some() {
        return Err(crate::CoreError::Validation {
            field: "regional_settings",
            message: "Cannot modify currency, country, or tax regime while a \
                      cashier shift is active. Close all open shifts first."
                .into(),
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "regional_tests.rs"]
mod tests;
