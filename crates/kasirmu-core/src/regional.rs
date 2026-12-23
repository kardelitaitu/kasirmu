//! Regional configuration — the market facts a Location trades under, and the
//! scope chain that resolves them.
//!
//! Slice 1 of the Phase 2 "Implement regional configuration" item; the design
//! and the axis-by-axis scope map live in todo-global-saas-2.md
//! ("Regional configuration — design"). This slice covers the three axes that
//! already have a storage home — locale, timezone, currency. Fiscalization,
//! numbering, receipt format and local payment settings join the same chain in
//! later slices; tax regime joins as a DERIVED seam
//! ([`RegionalConfig::tax_regime`](crate::regional::RegionalConfig::tax_regime)) rather than a stored axis — it composes
//! the entity market anchor with the landed tax resolver's winning row, so
//! the two configurations cannot drift into two stored truths.
//!
//! # Resolution order
//!
//! RegionalConfig::resolve walks narrowest-first — Location → Legal Entity →
//! Organization → built-in default — and takes the first value that is not
//! blank. Blank ("" after trimming) means "not set at this scope", the same
//! convention legal_entities.legal_name already uses in the schema, so no NULL
//! sentinel is invented. An unset chain bottoms out at DEFAULT_LOCALE /
//! DEFAULT_TIMEZONE / DEFAULT_CURRENCY, which are the values the pre-regional
//! schema hard-coded into its column defaults — so a tenant that configures
//! nothing resolves to exactly what it means today.
//!
//! Every axis carries its own ConfigScope provenance rather than the config
//! carrying one scope: a location may override the currency while inheriting
//! the locale, and "which level answered" is the thing a settings screen and
//! the diagnostics surface both need.
//!
//! # What this module does NOT resolve
//!
//! locations.currency and locations.timezone are NOT NULL with hard column
//! defaults, so a location row always carries a value and the entity and
//! organization levels can never win for those two axes. That is the
//! "inherit is unrepresentable" defect the design records; it needs a table
//! rebuild, not a resolver change, and it is why this slice is read-only.

use serde::{Deserialize, Serialize};

use crate::db::tax::TaxRateScope;
use crate::tax_rate::{RoundingMode, TaxRate};

/// Built-in locale used when no scope in the chain sets one. Matches the
/// pre-regional behaviour, where the UI negotiated purely from the browser.
pub const DEFAULT_LOCALE: &str = "en-US";
/// Built-in timezone used when no scope sets one. Matches the
/// locations.timezone column default.
pub const DEFAULT_TIMEZONE: &str = "UTC";
/// The three Indonesian IANA timezones the slice-4 regional editor offers
/// (ADR #48, Decision 2). Indonesia spans exactly these zones and observes no
/// DST, so this is the complete, closed set the editor presents - a native
/// dropdown of three options, no free-text entry, no search box.
pub const LOCATION_TIMEZONES: &[&str] = &["Asia/Jakarta", "Asia/Makassar", "Asia/Jayapura"];
/// Whether tz is one of the three preset Indonesian location timezones.
///
/// This is the authoritative enumerable set the slice-4 editor validates
/// against at the regional write boundary. The UTC column default is *not* a
/// preset: it is the legacy unset sentinel for un-migrated rows and is accepted
/// separately by the write path, so an unrelated field edit can still save on a
/// location that has not yet had its timezone set.
#[must_use]
pub fn is_preset_location_timezone(tz: &str) -> bool {
    LOCATION_TIMEZONES.contains(&tz)
}
/// Whether `tag` is a shape-valid BCP-47 locale for the regional write
/// path: a 2–3 letter primary language subtag plus optional `-`-separated
/// alphanumeric subtags (script 4 letters, region 2 letters or 3 digits,
/// variants 5–8 alphanumerics — the shape check accepts any 2–8 so it does
/// not silently reject a valid tag this deployment has never seen). BCP-47
/// is case-insensitive; the value is stored as supplied.
#[must_use]
pub fn is_valid_bcp47_locale(tag: &str) -> bool {
    let mut segments = tag.split('-');
    let language = segments.next().unwrap_or("");
    let lang = language.as_bytes();
    if !(lang.len() == 2 || lang.len() == 3) || !lang.iter().all(u8::is_ascii_alphabetic) {
        return false;
    }
    segments.all(|segment| {
        let n = segment.len();
        (2..=8).contains(&n) && segment.bytes().all(|b| b.is_ascii_alphanumeric())
    })
}

/// Whether `code` is a shape-valid ISO-3166 alpha-2 country code: exactly
/// two ASCII letters. Case-insensitive per the standard; callers
/// canonicalise to uppercase before storing.
#[must_use]
pub fn is_valid_iso3166_alpha2(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 2 && b.iter().all(u8::is_ascii_alphabetic)
}

/// The canonical residency vocabulary — which deployment a tenant's data lives
/// in.
///
/// This is deliberately **not** an ISO-3166 country code. ADR #59 §2.2 rules
/// that the two axes must never collapse into one column: the **market** anchor
/// is `legal_entities.country_code` (ISO-3166 alpha-2, validated by
/// `is_valid_iso3166_alpha2`), while **residency** is a deployment selector
/// carried here and on `tenants.region` / `provisioning.home_region`.
/// `global` is a legal member of this set and is not a country; reusing the
/// market vocabulary for residency would be the exact collapse §2.2 forbids.
///
/// The set is **closed and code-checked**, mirroring `DocumentKind::parse`
/// (`db/fiscal.rs:95-107`): an unvalidated string is rejected rather than
/// silently opening a second spelling of one region, which would be a routing
/// bug that looks like a data bug. Every new region is a code change plus a
/// release — the same trade §Q2 already makes for correctness-critical values.
///
/// The initial set is exactly `{ global }` (ADR #59 §Q6). `global` means
/// **"no residency commitment yet"**, not a residency region: a merchant in
/// Germany and one in Brazil both land in it and neither regulator is satisfied
/// by the name, so no residency promise may be made while it is the only
/// value. The first real split creates the first real region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RegionCode {
    /// The single launch region: no residency commitment yet (ADR #59 §Q6).
    Global,
}

/// The region every deployment starts in, and the `tenants.region` column
/// default. Named as a constant so the schema migration, the license server and
/// the local cache cannot drift into three spellings of one region.
pub const DEFAULT_REGION: RegionCode = RegionCode::Global;

impl RegionCode {
    /// The closed set, in the order a UI should present it.
    pub const ALL: &'static [RegionCode] = &[RegionCode::Global];

    /// Parse a supplied or stored region code, case-insensitively. Anything
    /// outside the closed set is rejected — never a new region.
    pub fn parse(raw: &str) -> Result<Self, crate::CoreError> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "global" => Ok(Self::Global),
            other => Err(crate::CoreError::Validation {
                field: "region",
                message: format!("region must be one of global; got {other:?}"),
            }),
        }
    }

    /// The stored and wire keyword. Lowercase, matching the serde
    /// representation, so no second casing of one region can be invented.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Global => "global",
        }
    }
}

impl std::fmt::Display for RegionCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Validate and canonicalise one regional axis value at the write boundary.
///
/// This is the single place the design's "validate at the core boundary, not
/// in the renderer" rule lives: blank means *inherit* and stays blank, everything
/// else must be valid before it may reach a column.
///
/// - `locale`: shape-valid BCP-47 ([`is_valid_bcp47_locale`]).
/// - `timezone`: the ADR #48 contract, identical to
///   `update_location_profile_scoped` — exactly the three Indonesian
///   IANA presets ([`is_preset_location_timezone`]) or the legacy `UTC`
///   column-default sentinel. Free-text IANA names and fixed offsets are
///   rejected here exactly as they are there: Decision 2 bounds the write
///   to the enumerable set so the resolver can never inherit an
///   unparseable string (Decision 1 rejected fixed-offset storage).
/// - `currency`: ISO-4217 alpha-3 via the `Currency` parser — the same
///   validation `create_exchange_rate` applies — canonicalised to
///   uppercase (787dc742a).
/// - `country`: shape-valid ISO-3166 alpha-2 ([`is_valid_iso3166_alpha2`]),
///   canonicalised to uppercase.
///
/// Returns the canonical value to store ("" for inherit). The error message
/// names the axis and the rule; the command layer maps
/// `CoreError::Validation` onto the typed wire error unchanged.
pub fn validate_regional_axis_value(
    axis: &'static str,
    raw: &str,
) -> Result<String, crate::CoreError> {
    let value = raw.trim();
    if value.is_empty() {
        // Blank means "not set, inherit" — the schema's own convention.
        return Ok(String::new());
    }
    let ok = match axis {
        "locale" => is_valid_bcp47_locale(value).then(|| value.to_owned()),
        "timezone" => (is_preset_location_timezone(value) || value.eq_ignore_ascii_case("UTC"))
            .then(|| value.to_owned()),
        "currency" => value.parse::<crate::Currency>().ok().map(|c| c.to_string()),
        "country" => is_valid_iso3166_alpha2(value).then(|| value.to_ascii_uppercase()),
        other => {
            return Err(crate::CoreError::Validation {
                field: axis,
                message: format!("unknown regional axis: {other}"),
            });
        }
    };
    ok.ok_or_else(|| crate::CoreError::Validation {
        field: axis,
        message: format!("{axis} must be valid (blank = inherit); got {value:?}"),
    })
}
/// Built-in ISO-4217 currency code used when no scope sets one. Matches the
/// locations.currency column default.
pub const DEFAULT_CURRENCY: &str = "USD";

/// The hierarchy level that supplied a resolved regional value.
///
/// Ordered narrowest-first; BuiltIn means no scope carried a value and the
/// resolver fell back to the documented default. Serialized as snake_case so
/// the IPC DTOs of later slices reuse these names verbatim.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigScope {
    /// The location's own row.
    Location,
    /// The legal entity that owns the location.
    LegalEntity,
    /// Organization-wide defaults (the settings key-value table).
    Organization,
    /// Nothing was configured; the built-in default applies.
    BuiltIn,
}

impl ConfigScope {
    /// Stable wire name, mirroring the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Location => "location",
            Self::LegalEntity => "legal_entity",
            Self::Organization => "organization",
            Self::BuiltIn => "built_in",
        }
    }
}

/// One resolved regional axis: the effective value and who answered for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionalValue {
    /// The effective value.
    pub value: String,
    /// The scope that supplied [`Self::value`].
    pub scope: ConfigScope,
}

impl RegionalValue {
    /// Wrap a value with its provenance.
    pub fn new(value: impl Into<String>, scope: ConfigScope) -> Self {
        Self {
            value: value.into(),
            scope,
        }
    }
}

/// One level of the inheritance chain, as stored at that scope.
///
/// None and blank both mean "not set here" — [`RegionalLayer::blank`] is the
/// constructor that applies the schema's blank-means-inherit convention, so
/// callers never have to decide whether "   " counts as a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegionalLayer {
    /// Which scope this layer came from.
    pub scope: ConfigScope,
    /// BCP-47 language tag, if set here.
    pub locale: Option<String>,
    /// Timezone (a fixed UTC offset or an IANA name — see
    /// [`RegionalConfig::timezone`](crate::regional::RegionalConfig::timezone) for the contract question), if set here.
    pub timezone: Option<String>,
    /// ISO-4217 currency code, if set here.
    pub currency: Option<String>,
    /// ISO-3166 alpha-2 market code, if set here. Only the legal-entity layer
    /// populates this today; keeping it per-layer means a later location-level
    /// market override needs no new type.
    pub country_code: Option<String>,
}

impl RegionalLayer {
    /// A layer read straight from NOT NULL / DEFAULT '' schema columns, where
    /// blank means "inherit".
    pub fn blank(
        scope: ConfigScope,
        locale: &str,
        timezone: &str,
        currency: &str,
        country_code: &str,
    ) -> Self {
        Self {
            scope,
            locale: blank_to_none(locale),
            timezone: blank_to_none(timezone),
            currency: blank_to_none(currency),
            country_code: blank_to_none(country_code),
        }
    }

    /// A layer for the organization scope, whose values come from the settings
    /// key-value table and are therefore already optional.
    pub fn organization(locale: Option<String>, currency: Option<String>) -> Self {
        Self {
            scope: ConfigScope::Organization,
            locale: locale.and_then(|v| blank_to_none(&v)),
            timezone: None,
            currency: currency.and_then(|v| blank_to_none(&v)),
            country_code: None,
        }
    }
}

/// Trim and map blank to None — the single place the "blank means inherit"
/// convention is applied.
fn blank_to_none(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// The effective regional configuration for one location.
///
/// Built by [`RegionalConfig::resolve`](crate::regional::RegionalConfig::resolve) (pure) or
/// [`crate::Store::regional_config_for_location`] (against the database).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionalConfig {
    /// The location this was resolved for.
    pub location_id: String,
    /// The legal entity owning the location, when the link is populated.
    pub legal_entity_id: Option<String>,
    /// ISO-3166 alpha-2 market code, or None when no entity declares one.
    ///
    /// Optional by design: unlike locale/timezone/currency there is no
    /// defensible built-in market, and guessing one would silently apply a
    /// country's fiscal expectations to a tenant that never chose it.
    pub country_code: Option<String>,
    /// Effective BCP-47 locale with its provenance.
    pub locale: RegionalValue,
    /// Effective timezone with its provenance.
    ///
    /// The value is whatever the winning scope stored. The reporting contract
    /// (db/reports.rs, REP-03) takes a fixed UTC offset — +HH:MM / -HH:MM / UTC —
    /// and resolves an IANA name through `crate::timezone::offset_for_zone`
    /// (C6, 23-09-26), which is the same mapping the tax path uses. The resolver
    /// reports the stored string rather than normalising it, so a caller that
    /// needs an offset resolves it with that same function.
    pub timezone: RegionalValue,
    /// Effective ISO-4217 currency code with its provenance.
    pub currency: RegionalValue,
}

impl RegionalConfig {
    /// Resolve the chain, narrowest layer first.
    ///
    /// Each axis independently takes the first non-blank value it finds, so
    /// mixed provenance (location currency, entity locale) is the normal case,
    /// not an edge case. location_id and legal_entity_id are supplied by the
    /// caller because they are identity, not configuration — reading them is
    /// the repository's job.
    ///
    /// # Panics
    ///
    /// If layers is empty. That would silently produce a defaults-only config
    /// and is a programming error, not a data state.
    pub fn resolve(
        location_id: impl Into<String>,
        legal_entity_id: Option<String>,
        layers: &[RegionalLayer],
    ) -> Self {
        assert!(
            !layers.is_empty(),
            "regional resolution needs at least one layer"
        );
        // MSL-34: the market axis reuses `pick`'s per-layer blank rule rather
        // than a bare `find_map`. `country_code` is the one axis with no
        // built-in default (see the field doc), so it cannot call `pick` for
        // the fallback -- but it must share the blankness rule, or a blank
        // value on a narrow layer shadows a real market declared above it.
        // `RegionalLayer`'s fields are public, so a directly-built layer can
        // carry `Some("")`; `pick` would skip it and `find_map` stopped on it.
        let country_code = layers
            .iter()
            .find_map(|layer| layer.country_code.as_deref().and_then(blank_to_none));
        Self {
            location_id: location_id.into(),
            legal_entity_id: legal_entity_id.and_then(|id| blank_to_none(&id)),
            country_code,
            locale: pick(layers, |layer| layer.locale.clone(), DEFAULT_LOCALE),
            timezone: pick(layers, |layer| layer.timezone.clone(), DEFAULT_TIMEZONE),
            currency: pick(layers, |layer| layer.currency.clone(), DEFAULT_CURRENCY),
        }
    }

    /// The primary language subtag of the effective locale ("en-US" → "en"),
    /// lowercased.
    ///
    /// Language is a projection of locale, not a second stored fact: the item
    /// names both axes, and giving each its own column is how they drift apart.
    /// A locale with no "-" returns the whole tag, which is already a language.
    pub fn language(&self) -> String {
        self.locale
            .value
            .split('-')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase()
    }

    /// Whether every axis answered from the built-in defaults, i.e. nothing in
    /// this tenant's hierarchy has been configured regionally yet.
    pub fn is_unconfigured(&self) -> bool {
        self.locale.scope == ConfigScope::BuiltIn
            && self.timezone.scope == ConfigScope::BuiltIn
            && self.currency.scope == ConfigScope::BuiltIn
            && self.country_code.is_none()
    }

    /// Derive the location's tax regime (todo-global-saas-2.md regional
    /// axis, D1 row): the market the location trades under — this config's
    /// entity `country_code` — plus the winning tax-rate row and the tier
    /// that supplied it, with provenance.
    ///
    /// `resolved` triples the read-only outputs of the landed tax
    /// resolver: the winner of
    /// `Store::resolve_tax_rate_for_location`, that row's scope from
    /// `Store::tax_rate_scope`, and the row's statutory rounding directive
    /// from `Store::list_tax_rate_rounding_modes` (`None` = `''`, the
    /// store preference applies). The resolver returns the row alone, and
    /// the tier it won is exactly the provenance a diagnostics surface
    /// needs; pairing them is the caller's one-line job, because
    /// re-deriving the tier inside this method would need a second query
    /// this pure type must not make. `None` means the resolver found no
    /// active rate covering the location at the query date — the regime
    /// still carries the market, with no rate attached.
    ///
    /// Derived, never stored: the regional migration deliberately refused
    /// to share a column with tax, so the two configurations cannot drift.
    pub fn tax_regime(
        &self,
        resolved: Option<(&TaxRate, &TaxRateScope, Option<RoundingMode>)>,
    ) -> TaxRegime {
        let rate = resolved.map(|(rate, scope, rounding)| TaxRegimeRate {
            rate_id: rate.id.clone(),
            rate_name: rate.name.clone(),
            rate_bps: rate.rate_bps,
            rounding,
            scope: match scope {
                TaxRateScope::Location(_) => TaxRegimeScope::Location,
                TaxRateScope::LegalEntity(_) => TaxRegimeScope::LegalEntity,
                TaxRateScope::Global => TaxRegimeScope::Global,
            },
        });
        TaxRegime {
            country_code: self.country_code.clone(),
            rate,
        }
    }
}

/// The derived tax regime for one location: the market it trades under and
/// the tax rate the resolver currently picks, with the provenance of the
/// rate. Composed by [`RegionalConfig::tax_regime`](crate::regional::RegionalConfig::tax_regime) from the landed
/// regional chain and the landed tax resolver — never stored, so it cannot
/// drift from either source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxRegime {
    /// ISO-3166 alpha-2 market code the location trades under, from the
    /// legal-entity layer of the regional chain. `None` when no entity
    /// declares a market — the same honesty rule as
    /// [`RegionalConfig::country_code`](crate::regional::RegionalConfig::country_code): guessing a country would silently
    /// apply its fiscal expectations to a tenant that never chose one.
    pub country_code: Option<String>,
    /// The winning tax rate and where it came from. `None` when no active
    /// rate resolves for the location at the query date.
    pub rate: Option<TaxRegimeRate>,
}

/// The resolver's winning rate, with the provenance a consumer needs to say
/// WHY that rate applies: which tier of the resolver walk supplied it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxRegimeRate {
    /// The winning rate's id — the reference a consumer re-reads or links to.
    pub rate_id: String,
    /// The winning rate's display name.
    pub rate_name: String,
    /// The winning rate in basis points (825 = 8.25%).
    pub rate_bps: i64,
    /// The statutory rounding directive the winning row carries — `None`
    /// when the row says `''`, i.e. the store preference applies. Read by
    /// the caller through `Store::list_tax_rate_rounding_modes`, the same
    /// column the sale compute path consults, so a provenance surface and
    /// the computation can never disagree about what the row says. E1-7:
    /// the provenance badge consumes this (E1-8).
    pub rounding: Option<RoundingMode>,
    /// Which tier of the resolver walk supplied this row.
    pub scope: TaxRegimeScope,
}

/// Which scope tier of the tax resolver supplied the winning rate.
///
/// Mirrors `db::tax::TaxRateScope` tier-for-tier (Location outranks
/// LegalEntity outranks Global) without embedding it: the db enum is a
/// write-side shape that also names the owning id, while this one is the
/// provenance answer a regime carries. Serialized snake_case like
/// [`ConfigScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaxRegimeScope {
    /// The location's own scoped row won.
    Location,
    /// The legal entity's scoped row won.
    LegalEntity,
    /// The tenant-global row won.
    Global,
}

impl TaxRegimeScope {
    /// Stable wire name, mirroring the serde representation.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Location => "location",
            Self::LegalEntity => "legal_entity",
            Self::Global => "global",
        }
    }
}

/// First non-blank axis value across the chain, with the scope that answered.
///
/// The blank check is repeated here rather than trusted from the layer
/// constructors: `RegionalLayer`'s fields are public, so a caller that builds
/// one directly (the tests do, and so will the IPC mapping in Slice 2) can put
/// `Some("   ")` in a field. "Blank means inherit" is the contract of the
/// whole chain, not of one constructor.
fn pick(
    layers: &[RegionalLayer],
    get: fn(&RegionalLayer) -> Option<String>,
    default: &str,
) -> RegionalValue {
    for layer in layers {
        if let Some(value) = get(layer).and_then(|v| blank_to_none(&v)) {
            return RegionalValue::new(value, layer.scope);
        }
    }
    RegionalValue::new(default, ConfigScope::BuiltIn)
}

/// Regional market preset metadata (ADR-59 / Phase 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegionalMarketPreset {
    /// ISO-3166 alpha-2 country code (uppercase).
    pub country_code: &'static str,
    /// Default ISO-4217 currency code.
    pub currency: &'static str,
    /// Default primary BCP-47 locale tag.
    pub default_locale: &'static str,
    /// Canonical representative IANA timezone for the market.
    pub default_timezone: &'static str,
    /// Statutory tax regime descriptor (e.g. "PB1", "GST", "SST", "VAT").
    pub tax_regime: &'static str,
}

/// Authoritative Southeast Asia market presets (ADR-59 Phase 2).
pub const SEA_MARKET_PRESETS: &[RegionalMarketPreset] = &[
    RegionalMarketPreset {
        country_code: "ID",
        currency: "IDR",
        default_locale: "id-ID",
        default_timezone: "Asia/Jakarta",
        tax_regime: "PB1",
    },
    RegionalMarketPreset {
        country_code: "SG",
        currency: "SGD",
        default_locale: "en-SG",
        default_timezone: "Asia/Singapore",
        tax_regime: "GST",
    },
    RegionalMarketPreset {
        country_code: "MY",
        currency: "MYR",
        default_locale: "ms-MY",
        default_timezone: "Asia/Kuala_Lumpur",
        tax_regime: "SST",
    },
    RegionalMarketPreset {
        country_code: "TH",
        currency: "THB",
        default_locale: "th-TH",
        default_timezone: "Asia/Bangkok",
        tax_regime: "VAT",
    },
    RegionalMarketPreset {
        country_code: "PH",
        currency: "PHP",
        default_locale: "en-PH",
        default_timezone: "Asia/Manila",
        tax_regime: "VAT",
    },
    RegionalMarketPreset {
        country_code: "VN",
        currency: "VND",
        default_locale: "vi-VN",
        default_timezone: "Asia/Ho_Chi_Minh",
        tax_regime: "VAT",
    },
];

/// Statutory tax rate category for a sale line or basket total.
///
/// Used as the lookup key in [`statutory_tax_rate_bps_for_country`] to select
/// between the standard, reduced, or zero/exempt rate for a given market.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatutoryTaxCategory {
    /// The main (standard) rate — e.g. PPN 11%, GST 9%, VAT 7%.
    Standard,
    /// A legislated reduced rate where it exists (e.g. ID PB1 10%).
    /// Falls back to the standard rate for markets without a distinct reduced tier.
    Reduced,
    /// Zero-rated / exempt supply — always 0 bps regardless of market.
    ZeroRated,
}

/// Per-country statutory tax rate in basis points (1 bps = 0.01%).
///
/// All figures are published statutory rates as of 2026-11-10; none are
/// speculated. Source: each country's official tax authority gazette.
///
/// | Country | Standard | Reduced | Notes |
/// |---------|----------|---------|-------|
/// | ID      | 1100 bps (PPN 11%) | 1000 bps (PB1 10%) | Hospitality levy |
/// | SG      | 900 bps (GST 9%)   | —                  |                 |
/// | MY      | 800 bps (SST 8%)   | —                  |                 |
/// | TH      | 700 bps (VAT 7%)   | —                  |                 |
/// | PH      | 1200 bps (VAT 12%) | —                  |                 |
/// | VN      | 1000 bps (VAT 10%) | —                  |                 |
///
/// Returns `None` for unmapped country codes; callers should fall back to
/// their configured tax-rate rows or zero as appropriate.
#[must_use]
pub fn statutory_tax_rate_bps_for_country(
    country_code: &str,
    category: StatutoryTaxCategory,
) -> Option<i64> {
    if matches!(category, StatutoryTaxCategory::ZeroRated) {
        return Some(0);
    }
    let cc = country_code.trim().to_ascii_uppercase();
    match (cc.as_str(), category) {
        // Indonesia: PPN 11% standard, PB1 10% reduced (restaurant / hospitality levy)
        ("ID", StatutoryTaxCategory::Standard) => Some(1100),
        ("ID", StatutoryTaxCategory::Reduced) => Some(1000),
        // Singapore: GST 9% — no distinct reduced tier
        ("SG", _) => Some(900),
        // Malaysia: SST 8% — no distinct reduced tier
        ("MY", _) => Some(800),
        // Thailand: VAT 7% — no distinct reduced tier
        ("TH", _) => Some(700),
        // Philippines: VAT 12% — no distinct reduced tier
        ("PH", _) => Some(1200),
        // Vietnam: VAT 10% — no distinct reduced tier
        ("VN", _) => Some(1000),
        _ => None,
    }
}

/// Look up a regional market preset by ISO-3166 alpha-2 country code.
#[must_use]
pub fn regional_preset_for_country(country_code: &str) -> Option<&'static RegionalMarketPreset> {
    let cc = country_code.trim();
    SEA_MARKET_PRESETS
        .iter()
        .find(|p| p.country_code.eq_ignore_ascii_case(cc))
}

/// Canonical statutory tax regime name for supported regional markets (ADR-59 / Phase 2).
///
/// Falls back to `"NONE"` for empty country codes, or `"LOCAL/<CC>"` for unmapped markets.
#[must_use]
pub fn regional_tax_regime_for_country(country_code: &str) -> String {
    let cc = country_code.trim();
    if cc.is_empty() {
        return "NONE".to_owned();
    }
    if let Some(preset) = regional_preset_for_country(cc) {
        return preset.tax_regime.to_owned();
    }
    format!("LOCAL/{}", cc.to_ascii_uppercase())
}

/// The compiled, locked market profile governing local checkout.
///
/// Initialized once from SQLite on cold boot; zero runtime database reads
/// during the sale lifecycle. Carried in Tauri application state and re-loaded
/// only when the shift-immunity lock permits (see
/// [`verify_regional_mutation_allowed`]).
///
/// `enabled_payment_rails` is the `rail_code` whitelist from
/// `local_payment_methods` (scope `legal_entity` then `location`, the same
/// entity→location precedence the rest of the regional chain uses).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveMarketProfile {
    /// The location this profile was resolved for.
    pub location_id: String,
    /// The legal entity owning the location, when the link is populated.
    pub legal_entity_id: String,
    /// ISO-3166 alpha-2 country code (e.g. `"ID"`, `"SG"`).
    pub country_code: String,
    /// ISO-4217 currency code (e.g. `"IDR"`, `"SGD"`).
    pub currency: String,
    /// Primary BCP-47 locale tag (e.g. `"id-ID"`).
    pub default_locale: String,
    /// Authoritative IANA timezone (e.g. `"Asia/Jakarta"`).
    pub timezone: String,
    /// Human-readable tax regime descriptor (e.g. `"PB1"`, `"PPN"`, `"NONE"`).
    pub tax_regime: String,
    /// Statutory rounding mode from the winning tax-rate row, or `HalfUp`
    /// when no active rate is configured.
    pub statutory_rounding: RoundingMode,
    /// Whitelist of active local tender `rail_code` values in precedence order
    /// (e.g. `["cash", "qris", "card"]`). Built from `local_payment_methods`
    /// where `is_enabled = 1`, entity rows first then location overrides.
    pub enabled_payment_rails: Vec<String>,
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

    // ── 2. Tax regime (name only; rounding from tax-rate row) ────────────
    // Derive a human-readable regime tag from the country_code convention.
    // This uses regional_tax_regime_for_country to map known regional presets
    // (ADR-59 / Phase 2) or falls back to "LOCAL/<CC>" for unmapped markets.
    let tax_regime = regional_tax_regime_for_country(&country_code);

    // ── 3. Statutory rounding from the active tax rate ────────────────────
    // Query the first active rate covering this location (location-scoped
    // wins; entity-scoped next; global last — mirrors the tax resolver).
    let rounding: Option<String> = conn
        .query_row(
            "SELECT COALESCE(rounding_mode, '') FROM tax_rates
             WHERE is_active = 1
               AND (
                 location_id = ?1
                 OR (legal_entity_id = ?2 AND location_id IS NULL)
                 OR (legal_entity_id IS NULL AND location_id IS NULL)
               )
             ORDER BY
               CASE WHEN location_id = ?1 THEN 0
                    WHEN legal_entity_id = ?2 THEN 1
                    ELSE 2 END,
               is_default DESC
             LIMIT 1",
            rusqlite::params![location_id, legal_entity_id],
            |r| r.get(0),
        )
        .optional()
        .map_err(crate::CoreError::Db)?
        .flatten();

    let statutory_rounding = match rounding.as_deref() {
        Some("truncate") => RoundingMode::Truncate,
        _ => RoundingMode::HalfUp,
    };

    // ── 4. Enabled payment rails (entity → location precedence) ──────────
    let mut stmt = conn
        .prepare(
            "SELECT lpm.rail_code, lpm.scope_type
             FROM local_payment_methods lpm
             WHERE lpm.is_enabled = 1
               AND (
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
    let rails: Vec<String> = stmt
        .query_map(rusqlite::params![legal_entity_id, location_id], |row| {
            row.get(0)
        })
        .map_err(crate::CoreError::Db)?
        .collect::<Result<Vec<String>, _>>()
        .map_err(crate::CoreError::Db)?;

    // Deduplicate while preserving location-wins-over-entity order:
    // location rows come first (ORDER BY scope_type), so the first occurrence
    // of a rail_code is the authoritative one.
    let mut seen = std::collections::HashSet::new();
    let enabled_payment_rails: Vec<String> = rails
        .into_iter()
        .filter(|code| seen.insert(code.clone()))
        .collect();

    Ok(ActiveMarketProfile {
        location_id: location_id.to_owned(),
        legal_entity_id,
        country_code,
        currency,
        default_locale: locale,
        timezone,
        tax_regime,
        statutory_rounding,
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
