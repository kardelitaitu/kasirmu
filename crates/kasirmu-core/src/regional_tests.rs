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

fn rate(id: &str, name: &str, bps: i64) -> crate::tax_rate::TaxRate {
    crate::tax_rate::TaxRate {
        id: id.into(),
        name: name.into(),
        rate_bps: bps,
        is_default: false,
        is_inclusive: false,
        created_at: "2026-09-26T00:00:00.000Z".into(),
        updated_at: "2026-09-26T00:00:00.000Z".into(),
    }
}
fn regime_seed(conn: &rusqlite::Connection) {
    conn.execute(
        "INSERT INTO legal_entities (id, tenant_id, name, legal_name, country_code)
         VALUES ('ent-1', 'default', 'Entity One', 'Entity One', 'ID')",
        [],
    )
    .unwrap();
    // A distinct id: fresh_db already seeds the 'default' primary location,
    // so the fixture must not collide with it.
    conn.execute(
        "INSERT INTO locations (id, name, tenant_id, legal_entity_id)
         VALUES ('loc-main', 'Main', 'default', 'ent-1')",
        [],
    )
    .unwrap();
}

fn insert_rate(
    conn: &rusqlite::Connection,
    id: &str,
    entity: Option<&str>,
    location: Option<&str>,
    is_default: bool,
) {
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, tenant_id, is_active, legal_entity_id, location_id)
         VALUES (?1, ?2, 1100, ?3, 0, 'default', 1, ?4, ?5)",
        rusqlite::params![id, format!("Rate {id}"), i32::from(is_default), entity, location],
    )
    .unwrap();
}

#[test]
fn tax_regime_carries_the_statutory_rounding_directive() {
    // E1-7: the provenance surface exposes the row's statutory directive so
    // the badge (E1-8) and the compute path agree without a second read.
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
    use crate::db::tax::TaxRateScope;
    let regime = cfg.tax_regime(Some((
        &r,
        &TaxRateScope::Location("loc-1".into()),
        Some(crate::tax_rate::RoundingMode::Truncate),
    )));
    let got = regime.rate.expect("a resolved rate must carry one");
    assert_eq!(
        got.rounding,
        Some(crate::tax_rate::RoundingMode::Truncate),
        "a statutory directive rides the regime"
    );

    // '' = no directive: the preference applies, nothing statutory to show.
    let plain = cfg.tax_regime(Some((&r, &TaxRateScope::Global, None)));
    assert_eq!(plain.rate.as_ref().unwrap().rounding, None);
}

#[test]
fn tax_regime_derivation_matches_the_landed_resolver_end_to_end() {
    // The whole point of the seam: the regime the pure type derives is the
    // regime the STORE resolver actually answers, tier for tier. Location
    // outranks entity outranks global, exactly as
    // Store::resolve_tax_rate_for_location walks them.
    let conn = crate::migrations::fresh_db();
    regime_seed(&conn);
    insert_rate(&conn, "rate-g", None, None, true);
    insert_rate(&conn, "rate-e", Some("ent-1"), None, false);
    insert_rate(&conn, "rate-l", None, Some("loc-main"), false);
    let store = crate::db::Store::new(&conn);

    let win = |store: &crate::db::Store| {
        let won = store
            .resolve_tax_rate_for_location("loc-main", Some("ent-1"), "2026-09-26")
            .unwrap()
            .expect("a live rate must resolve");
        let scope = store
            .tax_rate_scope(&won.id)
            .unwrap()
            .expect("winner carries a scope");
        RegionalConfig::resolve(
            "default",
            Some("ent-1".into()),
            &[layer(
                ConfigScope::LegalEntity,
                None,
                None,
                None,
                Some("ID"),
            )],
        )
        .tax_regime(Some((&won, &scope, None)))
    };

    let regime = win(&store);
    assert_eq!(
        regime.rate.as_ref().unwrap().rate_id,
        "rate-l",
        "the location-scoped row wins while it is active"
    );
    assert_eq!(
        regime.rate.as_ref().unwrap().scope,
        TaxRegimeScope::Location
    );
    assert_eq!(regime.country_code.as_deref(), Some("ID"));

    // Deactivate the location row: the entity tier takes over.
    conn.execute("UPDATE tax_rates SET is_active = 0 WHERE id = 'rate-l'", [])
        .unwrap();
    let regime = win(&store);
    assert_eq!(regime.rate.as_ref().unwrap().rate_id, "rate-e");
    assert_eq!(
        regime.rate.as_ref().unwrap().scope,
        TaxRegimeScope::LegalEntity
    );

    // Deactivate the entity row too: the tenant-global default answers.
    conn.execute("UPDATE tax_rates SET is_active = 0 WHERE id = 'rate-e'", [])
        .unwrap();
    let regime = win(&store);
    assert_eq!(regime.rate.as_ref().unwrap().rate_id, "rate-g");
    assert_eq!(regime.rate.as_ref().unwrap().scope, TaxRegimeScope::Global);

    // And with nothing active, the market stays and the rate drops out.
    conn.execute("UPDATE tax_rates SET is_active = 0 WHERE id = 'rate-g'", [])
        .unwrap();
    let none = store
        .resolve_tax_rate_for_location("loc-main", Some("ent-1"), "2026-09-26")
        .unwrap();
    assert!(none.is_none());
}
// ── RegionCode: the closed residency vocabulary (ADR #59 §Q2) ──────────

// ── ActiveMarketProfile: load + verify_regional_mutation_allowed ─────────

/// Seed a minimal location with legal entity and payment rail for profile tests.
fn profile_seed(conn: &rusqlite::Connection) {
    // legal entity
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name, legal_name, country_code)
         VALUES ('ent-profile', 'default', 'Profile Entity', 'Profile Entity', 'ID')",
        [],
    )
    .unwrap();
    // location linked to the entity
    conn.execute(
        "INSERT OR IGNORE INTO locations
             (id, name, tenant_id, legal_entity_id, currency, timezone, locale)
         VALUES ('loc-profile', 'Profile Store', 'default', 'ent-profile', 'IDR', 'Asia/Jakarta', 'id-ID')",
        [],
    )
    .unwrap();
    // enabled payment rail at legal_entity scope
    conn.execute(
        "INSERT OR IGNORE INTO local_payment_methods
             (id, tenant_id, scope_type, scope_id, rail_code, label, is_enabled, parameters, created_at, updated_at)
         VALUES ('lpm-1', 'default', 'legal_entity', 'ent-profile', 'cash', 'Cash', 1, '{}',
                 '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // disabled rail at location scope (should be excluded)
    conn.execute(
        "INSERT OR IGNORE INTO local_payment_methods
             (id, tenant_id, scope_type, scope_id, rail_code, label, is_enabled, parameters, created_at, updated_at)
         VALUES ('lpm-2', 'default', 'location', 'loc-profile', 'card', 'Card', 0, '{}',
                 '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // enabled qris at location scope
    conn.execute(
        "INSERT OR IGNORE INTO local_payment_methods
             (id, tenant_id, scope_type, scope_id, rail_code, label, is_enabled, parameters, created_at, updated_at)
         VALUES ('lpm-3', 'default', 'location', 'loc-profile', 'qris', 'QRIS', 1, '{}',
                 '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

#[test]
fn load_active_market_profile_basic() {
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);

    let profile = load_active_market_profile(&conn, "loc-profile").unwrap();

    assert_eq!(profile.location_id, "loc-profile");
    assert_eq!(profile.legal_entity_id, "ent-profile");
    assert_eq!(profile.country_code, "ID");
    assert_eq!(profile.currency, "IDR");
    assert_eq!(profile.default_locale, "id-ID");
    assert_eq!(profile.timezone, "Asia/Jakarta");
    assert_eq!(
        profile.tax_regime, "PB1",
        "Indonesia (country_code=ID) must resolve to PB1"
    );
    // Only is_enabled=1 rails: cash (entity) and qris (location); card is disabled
    assert!(profile.enabled_payment_rails.contains(&"cash".to_owned()));
    assert!(profile.enabled_payment_rails.contains(&"qris".to_owned()));
    assert!(
        !profile.enabled_payment_rails.contains(&"card".to_owned()),
        "disabled rail must be excluded"
    );
}

#[test]
fn load_active_market_profile_missing_location() {
    let conn = crate::migrations::fresh_db();
    let err = load_active_market_profile(&conn, "loc-does-not-exist").unwrap_err();
    assert!(
        matches!(
            err,
            crate::CoreError::NotFound {
                entity: "location",
                ..
            }
        ),
        "missing location must produce NotFound"
    );
}

#[test]
fn load_active_market_profile_no_legal_entity_country_code() {
    // A location without a legal entity should produce country_code="" and tax_regime="NONE"
    let conn = crate::migrations::fresh_db();
    let now = "2026-10-02T00:00:00.000Z";
    conn.execute(
        "INSERT INTO locations (id, name, tenant_id, currency, timezone, locale, created_at, updated_at)
         VALUES ('loc-bare', 'Bare', 'default', 'USD', 'UTC', 'en-US', ?1, ?1)",
        rusqlite::params![now],
    )
    .unwrap();
    let profile = load_active_market_profile(&conn, "loc-bare").unwrap();
    assert_eq!(profile.country_code, "");
    assert_eq!(profile.tax_regime, "NONE");
    assert_eq!(
        profile.enabled_payment_rails,
        [] as [std::string::String; 0]
    );
}

#[test]
fn verify_regional_mutation_allowed_no_terminal() {
    // When there is no terminal bound to the location, no open shift can exist
    // (the join is empty), so the guard must pass.
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);
    verify_regional_mutation_allowed(&conn, "loc-profile")
        .expect("guard must pass when no terminal is bound to the location");
}

#[test]
fn verify_regional_mutation_allowed_blocks_when_shift_open() {
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);

    // Seed a terminal bound to our location (no FK on user_id/terminal_id after
    // 20261016_shifts_drop_cross_db_fks.sql, so no user row needed)
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, bound_location_id, created_at, updated_at)
         VALUES ('term-1', 'POS 1', 'dev-1', 'loc-profile', '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // Open a shift (closed_at IS NULL)
    conn.execute(
        "INSERT INTO shifts (id, user_id, terminal_id, status)
         VALUES ('shift-1', 'user-shift', 'term-1', 'open')",
        [],
    )
    .unwrap();

    let err = verify_regional_mutation_allowed(&conn, "loc-profile").unwrap_err();
    assert!(
        matches!(
            err,
            crate::CoreError::Validation {
                field: "regional_settings",
                ..
            }
        ),
        "guard must return Validation error when shift is open: {err:?}"
    );
}

#[test]
fn verify_regional_mutation_allowed_passes_after_shift_close() {
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);

    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, bound_location_id, created_at, updated_at)
         VALUES ('term-2', 'POS 2', 'dev-2', 'loc-profile', '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let now = "2026-10-02T08:00:00.000Z";
    // Shift is CLOSED (closed_at IS NOT NULL)
    conn.execute(
        "INSERT INTO shifts (id, user_id, terminal_id, status, closed_at)
         VALUES ('shift-closed', 'user-shift2', 'term-2', 'closed', ?1)",
        rusqlite::params![now],
    )
    .unwrap();

    verify_regional_mutation_allowed(&conn, "loc-profile")
        .expect("guard must pass after shift is closed");
}

#[test]
fn load_active_market_profile_propagates_a_rail_decode_failure() {
    // A rail row exists and is enabled, but its `rail_code` holds an invalid
    // UTF-8 BLOB (a TEXT-affinity column keeps a BLOB as a BLOB). The pre-fix
    // body dropped the `String` decode error with `filter_map(Result::ok)` and
    // returned a profile whose whitelist silently omitted the rail. The read
    // failure must propagate instead.
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);
    conn.execute_batch(
        "INSERT INTO local_payment_methods
             (id, tenant_id, scope_type, scope_id, rail_code, label, is_enabled, parameters, created_at, updated_at)
         VALUES ('lpm-bad', 'default', 'location', 'loc-profile', x'FF', 'Bad', 1, '{}',
                 '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
    )
    .unwrap();

    let err = load_active_market_profile(&conn, "loc-profile").unwrap_err();
    assert!(
        matches!(err, crate::CoreError::Db(_)),
        "a rail decode failure must fail the profile read, got: {err:?}"
    );
}

// ── Core facade: validate wrapper preserves CoreError semantics ──

#[test]
fn validate_regional_axis_value_wrapper_canonicalises_and_inherits() {
    assert_eq!(
        validate_regional_axis_value("currency", " idr ").unwrap(),
        "IDR"
    );
    assert_eq!(validate_regional_axis_value("country", "id").unwrap(), "ID");
    assert_eq!(validate_regional_axis_value("locale", "  ").unwrap(), "");
    assert_eq!(
        validate_regional_axis_value("timezone", "Asia/Jakarta").unwrap(),
        "Asia/Jakarta"
    );
}

#[test]
fn validate_regional_axis_value_wrapper_rejects_as_core_validation() {
    for (axis, raw) in [
        ("locale", "not a locale!"),
        ("timezone", "Europe/Berlin"),
        ("currency", "ID"),
        ("country", "IDN"),
        ("bogus", "x"),
    ] {
        let err = validate_regional_axis_value(axis, raw).unwrap_err();
        assert!(
            matches!(&err, crate::CoreError::Validation { field, .. } if *field == axis),
            "{axis} {raw:?}: {err:?}"
        );
    }
}

#[test]
fn region_code_parse_error_converts_to_core_validation() {
    let err: crate::CoreError = RegionCode::parse("eu").unwrap_err().into();
    assert!(matches!(
        err,
        crate::CoreError::Validation {
            field: "region",
            ..
        }
    ));
}

#[test]
fn location_disable_overrides_entity_enable_in_market_profile() {
    // Twin of payment_methods: a location disable is a fact, not an
    // absence. Filtering `is_enabled = 1` before dedupe dropped the
    // location row and let the entity enable win, so the profile
    // whitelist offered a rail checkout refuses as withheld. A stored
    // non-boolean location override must likewise not fall through.
    let conn = crate::migrations::fresh_db();
    profile_seed(&conn);
    // Boolean B CHECK refuses planting the non-boolean override (2);
    // bypass it to prove the profile read still refuses to fall through.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, scope, code, enabled) in [
        ("lpm-cash-off", "location", "cash", 0),
        ("lpm-card-on", "legal_entity", "va", 1),
        ("lpm-card-odd", "location", "va", 2),
    ] {
        let scope_id = if scope == "location" {
            "loc-profile"
        } else {
            "ent-profile"
        };
        conn.execute(
            "INSERT INTO local_payment_methods
                 (id, tenant_id, scope_type, scope_id, rail_code, label, is_enabled, parameters, created_at, updated_at)
             VALUES (?1, 'default', ?2, ?3, ?4, ?4, ?5, '{}',
                     '2026-10-02T00:00:00.000Z', '2026-10-02T00:00:00.000Z')",
            rusqlite::params![id, scope, scope_id, code, enabled],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let profile = load_active_market_profile(&conn, "loc-profile").unwrap();
    assert!(
        !profile.enabled_payment_rails.contains(&"cash".to_owned()),
        "location disable must win: {:?}",
        profile.enabled_payment_rails
    );
    assert!(
        !profile.enabled_payment_rails.contains(&"va".to_owned()),
        "non-boolean location override must not fall through: {:?}",
        profile.enabled_payment_rails
    );
    assert!(profile.enabled_payment_rails.contains(&"qris".to_owned()));
}
