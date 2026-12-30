use super::*;

fn layer(
    scope: ConfigScope,
    locale: Option<&str>,
    timezone: Option<&str>,
    currency: Option<&str>,
    country: Option<&str>,
) -> RegionalLayer {
    RegionalLayer {
        scope,
        locale: locale.map(str::to_owned),
        timezone: timezone.map(str::to_owned),
        currency: currency.map(str::to_owned),
        country_code: country.map(str::to_owned),
    }
}

#[test]
fn empty_chain_returns_the_documented_defaults() {
    // The defaults are the pre-regional column defaults, so a tenant that
    // configures nothing resolves to what it means today — the slice cannot
    // change an existing store's numbers by existing.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(ConfigScope::Location, None, None, None, None)],
    );
    assert_eq!(cfg.locale.value, DEFAULT_LOCALE);
    assert_eq!(cfg.timezone.value, DEFAULT_TIMEZONE);
    assert_eq!(cfg.currency.value, DEFAULT_CURRENCY);
    assert_eq!(cfg.locale.scope, ConfigScope::BuiltIn);
    assert_eq!(cfg.currency.scope, ConfigScope::BuiltIn);
    assert!(cfg.is_unconfigured());
}

#[test]
fn narrowest_layer_wins_per_axis() {
    let cfg = RegionalConfig::resolve(
        "loc-1",
        Some("ent-1".into()),
        &[
            layer(
                ConfigScope::Location,
                Some("id-ID"),
                Some("+07:00"),
                Some("IDR"),
                None,
            ),
            layer(
                ConfigScope::LegalEntity,
                Some("en-GB"),
                Some("UTC"),
                Some("GBP"),
                Some("GB"),
            ),
            layer(
                ConfigScope::Organization,
                Some("ja-JP"),
                None,
                Some("JPY"),
                None,
            ),
        ],
    );
    assert_eq!(cfg.locale.value, "id-ID");
    assert_eq!(cfg.timezone.value, "+07:00");
    assert_eq!(cfg.currency.value, "IDR");
    assert_eq!(cfg.locale.scope, ConfigScope::Location);
    assert_eq!(cfg.legal_entity_id.as_deref(), Some("ent-1"));
}

#[test]
fn provenance_is_per_axis_not_per_config() {
    // A location that overrides only the currency still inherits the locale
    // from the entity. One scope field on RegionalConfig could not express
    // this, which is why each axis carries its own.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        Some("ent-1".into()),
        &[
            layer(ConfigScope::Location, None, None, Some("SGD"), None),
            layer(
                ConfigScope::LegalEntity,
                Some("en-SG"),
                Some("+08:00"),
                Some("SGD"),
                Some("SG"),
            ),
        ],
    );
    assert_eq!(cfg.currency.scope, ConfigScope::Location);
    assert_eq!(cfg.locale.scope, ConfigScope::LegalEntity);
    assert_eq!(cfg.timezone.scope, ConfigScope::LegalEntity);
    assert_eq!(cfg.locale.value, "en-SG");
    assert!(!cfg.is_unconfigured());
}

#[test]
fn blank_values_inherit_rather_than_win() {
    // The schema stores "not set" as '' on NOT NULL columns. A whitespace-only
    // value must not become the effective locale.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[
            layer(ConfigScope::Location, Some("   "), Some(""), None, None),
            layer(ConfigScope::LegalEntity, Some("id-ID"), None, None, None),
        ],
    );
    assert_eq!(cfg.locale.value, "id-ID");
    assert_eq!(cfg.locale.scope, ConfigScope::LegalEntity);
    assert_eq!(cfg.timezone.value, DEFAULT_TIMEZONE);
    assert_eq!(cfg.timezone.scope, ConfigScope::BuiltIn);
}

#[test]
fn blank_constructor_trims_the_value_it_keeps() {
    let l = RegionalLayer::blank(ConfigScope::Location, " id-ID ", "", "SGD", "  ");
    assert_eq!(l.locale.as_deref(), Some("id-ID"));
    assert_eq!(l.timezone, None);
    assert_eq!(l.currency.as_deref(), Some("SGD"));
    assert_eq!(l.country_code, None);
}

#[test]
fn organization_layer_drops_blank_optionals() {
    // Some("") from the settings table is "row exists, value empty" — it must
    // not shadow the built-in default.
    let l = RegionalLayer::organization(Some(String::new()), Some("VND".into()));
    assert_eq!(l.locale, None);
    assert_eq!(l.currency.as_deref(), Some("VND"));
    assert_eq!(l.scope, ConfigScope::Organization);
    // The organization level has no timezone key today; inventing one here
    // would silently claim a scope that no writer populates.
    assert_eq!(l.timezone, None);
}

#[test]
fn country_code_is_the_first_layer_that_declares_a_market() {
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[
            layer(ConfigScope::Location, None, None, None, None),
            layer(ConfigScope::LegalEntity, None, None, None, Some("ID")),
        ],
    );
    assert_eq!(cfg.country_code.as_deref(), Some("ID"));
}

#[test]
fn absent_market_stays_absent() {
    // No built-in market: guessing one would apply a country's fiscal
    // expectations to a tenant that never chose it.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(ConfigScope::Location, None, None, None, None)],
    );
    assert_eq!(cfg.country_code, None);
}

/// MSL-34: a blank `country_code` must mean "not set here", like every
/// other axis.
///
/// `resolve` builds the market axis with a bare `find_map`, while locale,
/// timezone and currency go through `pick`, which re-checks blankness per
/// layer. `RegionalLayer`'s fields are public precisely so a caller may
/// build one directly (the IPC mapping in Slice 2 is named as one), and a
/// layer constructed that way can carry `Some("")` or `Some("   ")`.
///
/// The divergence is what makes the blank reach the answer: `pick` would
/// skip a blank layer, `find_map` stops at it. A blank market on a NARROW
/// layer (the location, whose `blank` constructor is called with a literal
/// `""` at `db/regional.rs:114`) then shadows a real market declared on the
/// entity above it — and an empty string is not "no country", it is a
/// country-shaped value nothing validates, which the fiscalisation path
/// would carry as the market.
#[test]
fn a_blank_market_does_not_shadow_a_declared_one() {
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[
            // Narrow layer declares an EMPTY market (not None — the shape a
            // directly-built layer can carry, and the shape a blank column
            // has before the constructor trims it).
            layer(ConfigScope::Location, None, None, None, Some("")),
            layer(ConfigScope::LegalEntity, None, None, None, Some("ID")),
        ],
    );
    assert_eq!(
        cfg.country_code.as_deref(),
        Some("ID"),
        "a blank market must mean \"not set here\", so the entity's declared market wins"
    );

    // Whitespace is blank too -- the same rule `pick` applies to the other
    // three axes, and the one the identity seam implements.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[
            layer(ConfigScope::Location, None, None, None, Some("   ")),
            layer(ConfigScope::LegalEntity, None, None, None, Some("ID")),
        ],
    );
    assert_eq!(cfg.country_code.as_deref(), Some("ID"));
}

#[test]
fn language_is_a_projection_of_locale() {
    let mut cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(
            ConfigScope::Location,
            Some("id-ID"),
            None,
            None,
            None,
        )],
    );
    assert_eq!(cfg.language(), "id");
    cfg.locale = RegionalValue::new("EN-us", ConfigScope::Location);
    assert_eq!(cfg.language(), "en");
    // A bare language tag has no subtag to split; the whole value is the
    // language, and the accessor must not return empty for it.
    cfg.locale = RegionalValue::new("id", ConfigScope::Location);
    assert_eq!(cfg.language(), "id");
}

#[test]
fn blank_legal_entity_id_is_not_an_entity_link() {
    // legal_entity_id is nullable in the schema, but a blank string from an
    // older writer must not surface as Some("") to an authorization check.
    let cfg = RegionalConfig::resolve(
        "loc-1",
        Some(String::new()),
        &[layer(ConfigScope::Location, None, None, None, None)],
    );
    assert_eq!(cfg.legal_entity_id, None);
}

#[test]
#[should_panic(expected = "regional resolution needs at least one layer")]
fn empty_layer_list_is_a_programming_error() {
    RegionalConfig::resolve("loc-1", None, &[]);
}

#[test]
fn scope_wire_names_are_stable() {
    // Slice 2 puts these on the wire; a rename there is a breaking change, so
    // the spelling is pinned here first.
    assert_eq!(ConfigScope::Location.as_str(), "location");
    assert_eq!(ConfigScope::LegalEntity.as_str(), "legal_entity");
    assert_eq!(ConfigScope::Organization.as_str(), "organization");
    assert_eq!(ConfigScope::BuiltIn.as_str(), "built_in");
    assert_eq!(
        serde_json::to_string(&ConfigScope::LegalEntity).unwrap(),
        "\"legal_entity\""
    );
}

#[test]
fn preset_location_timezones_are_recognized() {
    assert!(is_preset_location_timezone("Asia/Jakarta"));
    assert!(is_preset_location_timezone("Asia/Makassar"));
    assert!(is_preset_location_timezone("Asia/Jayapura"));
}

#[test]
fn non_preset_location_timezones_are_rejected() {
    // UTC is the legacy column default, not a preset.
    assert!(!is_preset_location_timezone("UTC"));
    assert!(!is_preset_location_timezone("Europe/Berlin"));
    assert!(!is_preset_location_timezone(""));
    // IANA names are case-sensitive.
    assert!(!is_preset_location_timezone("asia/jakarta"));
}

// -- tax_regime derivation seam (regional axis, D1 row) ---------------

fn rate(id: &str, name: &str, bps: i64) -> crate::tax::TaxRate {
    crate::tax::TaxRate {
        id: id.into(),
        name: name.into(),
        rate_bps: bps,
        is_default: false,
        is_inclusive: false,
        created_at: "2026-09-26T00:00:00.000Z".into(),
        updated_at: "2026-09-26T00:00:00.000Z".into(),
    }
}

#[test]
fn tax_regime_without_a_resolved_rate_still_carries_the_market() {
    let cfg = RegionalConfig::resolve(
        "loc-1",
        Some("ent-1".into()),
        &[layer(
            ConfigScope::LegalEntity,
            None,
            None,
            None,
            Some("ID"),
        )],
    );
    let regime = cfg.tax_regime(None);
    assert_eq!(
        regime.country_code.as_deref(),
        Some("ID"),
        "the market anchor survives even with no resolvable rate"
    );
    assert!(
        regime.rate.is_none(),
        "no active rate covering the location means no rate, never a guess"
    );
}

#[test]
fn tax_regime_maps_every_resolver_tier_to_its_provenance() {
    use crate::tax::TaxRateScope;
    let cfg = RegionalConfig::resolve(
        "loc-1",
        Some("ent-1".into()),
        &[layer(
            ConfigScope::LegalEntity,
            None,
            None,
            None,
            Some("ID"),
        )],
    );
    let r = rate("rate-1", "PBJT", 1100);
    for (scope, expected) in [
        (
            TaxRateScope::Location("loc-1".into()),
            TaxRegimeScope::Location,
        ),
        (
            TaxRateScope::LegalEntity("ent-1".into()),
            TaxRegimeScope::LegalEntity,
        ),
        (TaxRateScope::Global, TaxRegimeScope::Global),
    ] {
        let regime = cfg.tax_regime(Some((&r, &scope, None)));
        let got = regime.rate.expect("a resolved rate must carry one");
        assert_eq!(got.scope, expected);
        assert_eq!(got.rate_id, "rate-1");
        assert_eq!(got.rate_name, "PBJT");
        assert_eq!(got.rate_bps, 1100, "basis points pass through unchanged");
        assert_eq!(regime.country_code.as_deref(), Some("ID"));
    }
}

#[test]
fn region_code_round_trips_its_only_member() {
    // `global` is the entire launch set (ADR #59 §Q6), so this pins the
    // vocabulary's one legal value and the fact that it is lowercase on both
    // the stored and the wire form.
    assert_eq!(RegionCode::parse("global").unwrap(), RegionCode::Global);
    assert_eq!(RegionCode::Global.as_str(), "global");
    assert_eq!(RegionCode::Global.to_string(), "global");
    assert_eq!(DEFAULT_REGION, RegionCode::Global);
    assert_eq!(RegionCode::ALL, &[RegionCode::Global]);
}

#[test]
fn region_code_parse_is_case_and_whitespace_insensitive() {
    // One region must not acquire two spellings — the routing bug ADR #59
    // §Q2 option A warns about. Case and stray whitespace are folded, not
    // rejected, because they are the same region.
    for raw in ["global", "GLOBAL", "Global", "  global  "] {
        assert_eq!(
            RegionCode::parse(raw).unwrap(),
            RegionCode::Global,
            "{raw:?}"
        );
    }
}

#[test]
fn region_code_parse_rejects_anything_outside_the_closed_set() {
    // The set is closed: an unvalidated string must never open a second
    // region implicitly. A country code is specifically NOT a region here —
    // that is the market axis, and collapsing the two is what §2.2 forbids.
    for raw in ["", "  ", "eu", "us", "ID", "asia", "global-2"] {
        assert!(RegionCode::parse(raw).is_err(), "{raw:?} must be rejected");
    }
}

#[test]
fn active_market_profile_serializes_as_snake_case_json() {
    // The Tauri IPC wire shape — serde must produce snake_case keys that the
    // TypeScript side can consume without a custom mapper.
    let profile = ActiveMarketProfile {
        location_id: "loc-1".into(),
        legal_entity_id: "ent-1".into(),
        country_code: "ID".into(),
        currency: "IDR".into(),
        default_locale: "id-ID".into(),
        timezone: "Asia/Jakarta".into(),
        tax_regime: "PB1".into(),
        enabled_payment_rails: vec!["cash".into(), "qris".into()],
    };
    let json = serde_json::to_string(&profile).unwrap();
    assert!(
        json.contains("\"location_id\""),
        "must serialize as snake_case"
    );
    assert!(json.contains("\"enabled_payment_rails\""));
    // Phase 0 7B: no total is rounded by this mode, so the profile must
    // not declare it. Re-add only with a regulatory market that applies it.
    assert!(
        !json.contains("\"statutory_rounding\""),
        "profile must not declare statutory_rounding: {json}"
    );
}

#[test]
fn active_market_profile_accepts_legacy_statutory_rounding_key() {
    // Stored/synced profiles written before Phase 0 7B carry
    // `statutory_rounding`; deserialization must keep accepting them and
    // simply not re-declare the field.
    let json = r#"{
        "location_id": "loc-1",
        "legal_entity_id": "ent-1",
        "country_code": "ID",
        "currency": "IDR",
        "default_locale": "id-ID",
        "timezone": "Asia/Jakarta",
        "tax_regime": "PB1",
        "statutory_rounding": "truncate",
        "enabled_payment_rails": ["cash"]
    }"#;
    let profile: ActiveMarketProfile = serde_json::from_str(json).unwrap();
    assert_eq!(profile.location_id, "loc-1");
    assert_eq!(profile.tax_regime, "PB1");
    let reserialized = serde_json::to_string(&profile).unwrap();
    assert!(
        !reserialized.contains("statutory_rounding"),
        "legacy key must not be re-declared: {reserialized}"
    );
}

#[test]
fn sea_regional_presets_cover_all_six_phase_two_markets() {
    assert_eq!(SEA_MARKET_PRESETS.len(), 6);
    let expected = ["ID", "SG", "MY", "TH", "PH", "VN"];
    for code in expected {
        let preset = regional_preset_for_country(code)
            .unwrap_or_else(|| panic!("preset for {code} must exist"));
        assert_eq!(preset.country_code, code);
        assert!(!preset.currency.is_empty());
        assert!(!preset.default_locale.is_empty());
        assert!(!preset.default_timezone.is_empty());
        assert!(!preset.tax_regime.is_empty());
    }
}

#[test]
fn regional_tax_regime_resolution_rules() {
    assert_eq!(regional_tax_regime_for_country("ID"), "PB1");
    assert_eq!(regional_tax_regime_for_country("id"), "PB1");
    assert_eq!(regional_tax_regime_for_country("SG"), "GST");
    assert_eq!(regional_tax_regime_for_country("my"), "SST");
    assert_eq!(regional_tax_regime_for_country("TH"), "VAT");
    assert_eq!(regional_tax_regime_for_country("PH"), "VAT");
    assert_eq!(regional_tax_regime_for_country("VN"), "VAT");
    assert_eq!(regional_tax_regime_for_country(""), "NONE");
    assert_eq!(regional_tax_regime_for_country("   "), "NONE");
    assert_eq!(regional_tax_regime_for_country("DE"), "LOCAL/DE");
    assert_eq!(regional_tax_regime_for_country("us"), "LOCAL/US");
}

#[test]
fn statutory_tax_rate_bps_sea_standard_rates() {
    // All six SEA Phase 2 markets return their published standard statutory rate.
    assert_eq!(
        statutory_tax_rate_bps_for_country("ID", StatutoryTaxCategory::Standard),
        Some(1100)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("SG", StatutoryTaxCategory::Standard),
        Some(900)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("MY", StatutoryTaxCategory::Standard),
        Some(800)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("TH", StatutoryTaxCategory::Standard),
        Some(700)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("PH", StatutoryTaxCategory::Standard),
        Some(1200)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("VN", StatutoryTaxCategory::Standard),
        Some(1000)
    );
}

#[test]
fn statutory_tax_rate_bps_id_reduced_is_pb1() {
    // Indonesia has a distinct reduced rate (PB1 10%) for the hospitality/restaurant levy.
    assert_eq!(
        statutory_tax_rate_bps_for_country("ID", StatutoryTaxCategory::Reduced),
        Some(1000)
    );
    // Other markets return the standard rate when Reduced is requested (no distinct tier).
    assert_eq!(
        statutory_tax_rate_bps_for_country("SG", StatutoryTaxCategory::Reduced),
        Some(900)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("VN", StatutoryTaxCategory::Reduced),
        Some(1000)
    );
}

#[test]
fn statutory_tax_rate_bps_zero_rated_always_zero() {
    for cc in &["ID", "SG", "MY", "TH", "PH", "VN", "DE", "US", ""] {
        assert_eq!(
            statutory_tax_rate_bps_for_country(cc, StatutoryTaxCategory::ZeroRated),
            Some(0),
            "ZeroRated must always be 0 regardless of market (got non-zero for '{cc}')"
        );
    }
}

#[test]
fn statutory_tax_rate_bps_case_insensitive() {
    // Country codes should resolve regardless of capitalisation.
    assert_eq!(
        statutory_tax_rate_bps_for_country("id", StatutoryTaxCategory::Standard),
        Some(1100)
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("sg", StatutoryTaxCategory::Standard),
        Some(900)
    );
}

#[test]
fn statutory_tax_rate_bps_unmapped_returns_none() {
    assert_eq!(
        statutory_tax_rate_bps_for_country("DE", StatutoryTaxCategory::Standard),
        None
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("", StatutoryTaxCategory::Standard),
        None
    );
    assert_eq!(
        statutory_tax_rate_bps_for_country("US", StatutoryTaxCategory::Reduced),
        None
    );
}

// -- mutation-sweep pins (2026-12-30, Coding Agent #3 slice B) --------
// A 40-mutant manual sweep of this module killed only 14; the survivors
// clustered on the write-boundary validators (no direct tests at all),
// preset field values (asserted non-empty only), and single-axis
// is_unconfigured. The tests below kill those survivors.

#[test]
fn bcp47_locale_shape_boundaries() {
    for ok in [
        "id",          // bare 2-letter language
        "fil",         // 3-letter primary language
        "id-ID",       // language-region
        "zh-Hans",     // 4-letter script subtag
        "es-419",      // 3-digit region: subtags may be alphanumeric
        "de-CH-1901",  // variant subtag
        "en-abcdefgh", // 8-char subtag: the accepted maximum
        "EN-us",       // BCP-47 is case-insensitive
    ] {
        assert!(is_valid_bcp47_locale(ok), "{ok:?} must be accepted");
    }
    for bad in [
        "",             // no language at all
        "i",            // language below the 2-letter minimum
        "indo",         // language above the 3-letter maximum
        "i1",           // language must be alphabetic, not alphanumeric
        "1d",           // ditto, digit first
        "en-X",         // 1-char subtag below the 2-char minimum
        "en-abcdefghi", // 9-char subtag above the 8-char maximum
        "id-",          // trailing separator leaves an empty subtag
        "id_ID",        // underscore is not the BCP-47 separator
        "id-I!",        // punctuation is not alphanumeric
    ] {
        assert!(!is_valid_bcp47_locale(bad), "{bad:?} must be rejected");
    }
}

#[test]
fn iso3166_alpha2_shape_boundaries() {
    for ok in ["ID", "id", "Sg"] {
        assert!(is_valid_iso3166_alpha2(ok), "{ok:?} must be accepted");
    }
    for bad in ["", "I", "IDN", "I1", "1D", "I "] {
        assert!(!is_valid_iso3166_alpha2(bad), "{bad:?} must be rejected");
    }
}

#[test]
fn validate_axis_blank_means_inherit_on_every_axis() {
    for axis in ["locale", "timezone", "currency", "country"] {
        assert_eq!(
            validate_regional_axis_value(axis, "").unwrap(),
            "",
            "{axis}"
        );
        assert_eq!(
            validate_regional_axis_value(axis, "   ").unwrap(),
            "",
            "{axis}: whitespace-only is blank, not a value"
        );
    }
}

#[test]
fn validate_axis_canonicalises_and_trims() {
    assert_eq!(
        validate_regional_axis_value("locale", " id-ID ").unwrap(),
        "id-ID"
    );
    assert_eq!(
        validate_regional_axis_value("currency", " idr ").unwrap(),
        "IDR",
        "currency is stored uppercase however it was typed"
    );
    assert_eq!(
        validate_regional_axis_value("country", " id ").unwrap(),
        "ID",
        "country is stored uppercase however it was typed"
    );
    assert_eq!(
        validate_regional_axis_value("timezone", " Asia/Jakarta ").unwrap(),
        "Asia/Jakarta"
    );
}

#[test]
fn validate_axis_timezone_is_the_closed_preset_set_plus_utc() {
    for ok in [
        "Asia/Jakarta",
        "Asia/Makassar",
        "Asia/Jayapura",
        "UTC",
        "utc",
    ] {
        assert_eq!(
            validate_regional_axis_value("timezone", ok).unwrap(),
            ok,
            "{ok:?} must be accepted as supplied"
        );
    }
    // Free-text IANA names and fixed offsets are refused at this boundary
    // (ADR #48 Decision 2), even though the resolver can read them.
    for bad in ["Europe/Berlin", "+07:00", "Asia/Singapore", "GMT"] {
        let err = validate_regional_axis_value("timezone", bad).unwrap_err();
        assert_eq!(err.field, "timezone", "{bad:?}");
    }
}

#[test]
fn validate_axis_refusals_name_the_axis() {
    for (axis, bad) in [
        ("locale", "i"),
        ("locale", "id_ID"),
        ("currency", "ID"),
        ("currency", "IDR1"),
        ("country", "IDN"),
        ("country", "I1"),
    ] {
        let err = validate_regional_axis_value(axis, bad).unwrap_err();
        assert_eq!(
            err.field, axis,
            "{axis} {bad:?} must refuse naming the axis"
        );
    }
    // An axis this boundary does not know is a programming error, never a
    // silently stored value.
    let err = validate_regional_axis_value("language", "id").unwrap_err();
    assert_eq!(err.field, "language");
}

#[test]
fn a_single_configured_axis_is_not_unconfigured() {
    // is_unconfigured is a conjunction: any one answered axis (or a
    // declared market) means the tenant has configured something.
    let country_only = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(
            ConfigScope::LegalEntity,
            None,
            None,
            None,
            Some("ID"),
        )],
    );
    assert!(!country_only.is_unconfigured(), "declared market counts");
    let currency_only = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(ConfigScope::Location, None, None, Some("IDR"), None)],
    );
    assert!(!currency_only.is_unconfigured(), "currency alone counts");
    let locale_only = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(
            ConfigScope::Location,
            Some("id-ID"),
            None,
            None,
            None,
        )],
    );
    assert!(!locale_only.is_unconfigured(), "locale alone counts");
    let timezone_only = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(
            ConfigScope::Location,
            None,
            Some("Asia/Jakarta"),
            None,
            None,
        )],
    );
    assert!(!timezone_only.is_unconfigured(), "timezone alone counts");
}

#[test]
fn tax_regime_carries_the_rounding_directive_through() {
    use crate::tax::{RoundingMode, TaxRateScope};
    let cfg = RegionalConfig::resolve(
        "loc-1",
        None,
        &[layer(
            ConfigScope::LegalEntity,
            None,
            None,
            None,
            Some("ID"),
        )],
    );
    let r = rate("rate-1", "PBJT", 1000);
    let scope = TaxRateScope::Global;
    let regime = cfg.tax_regime(Some((&r, &scope, Some(RoundingMode::Truncate))));
    assert_eq!(
        regime.rate.expect("resolved rate").rounding,
        Some(RoundingMode::Truncate),
        "the winning row's rounding directive must survive derivation"
    );
}

#[test]
fn tax_regime_scope_wire_names_are_stable() {
    assert_eq!(TaxRegimeScope::Location.as_str(), "location");
    assert_eq!(TaxRegimeScope::LegalEntity.as_str(), "legal_entity");
    assert_eq!(TaxRegimeScope::Global.as_str(), "global");
}

#[test]
fn sea_preset_fields_are_the_published_market_facts() {
    // Exact fields, not non-emptiness: a swapped currency or timezone in
    // this table would seed a new tenant with another market's facts.
    let expected = [
        ("ID", "IDR", "id-ID", "Asia/Jakarta", "PB1"),
        ("SG", "SGD", "en-SG", "Asia/Singapore", "GST"),
        ("MY", "MYR", "ms-MY", "Asia/Kuala_Lumpur", "SST"),
        ("TH", "THB", "th-TH", "Asia/Bangkok", "VAT"),
        ("PH", "PHP", "en-PH", "Asia/Manila", "VAT"),
        ("VN", "VND", "vi-VN", "Asia/Ho_Chi_Minh", "VAT"),
    ];
    for (cc, currency, locale, tz, regime) in expected {
        let p = regional_preset_for_country(cc).expect("preset exists");
        assert_eq!(
            (
                p.currency,
                p.default_locale,
                p.default_timezone,
                p.tax_regime
            ),
            (currency, locale, tz, regime),
            "{cc} preset fields"
        );
    }
    // Lookup trims and folds case like the other country entry points,
    // and an unmapped market stays unmapped.
    assert_eq!(
        regional_preset_for_country(" sg ").map(|p| p.country_code),
        Some("SG")
    );
    assert!(regional_preset_for_country("DE").is_none());
    assert!(regional_preset_for_country("").is_none());
}

#[test]
fn statutory_rate_lookup_trims_the_country_code() {
    assert_eq!(
        statutory_tax_rate_bps_for_country(" id ", StatutoryTaxCategory::Standard),
        Some(1100)
    );
}

#[test]
fn organization_layer_has_no_market_and_trims_what_it_keeps() {
    let l = RegionalLayer::organization(Some(" id-ID ".into()), Some(" idr ".into()));
    assert_eq!(l.locale.as_deref(), Some("id-ID"));
    assert_eq!(l.currency.as_deref(), Some("idr"));
    assert_eq!(
        l.country_code, None,
        "the organization scope declares no market; inventing one would \
         apply a country's fiscal expectations unchosen"
    );
}
