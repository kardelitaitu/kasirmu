//! Tests for the tax-rate write validator the hub Postgres arm runs.
//!
//! The ceiling is not this module own invention: `MAX_TAX_RATE_BPS` is the
//! bound core `validate_tax_rate_input` enforces on every device write, and
//! the reason is arithmetic (`line_total_minor * rate_bps` and
//! `10_000 + rate_bps` must stay inside i64). The hub is the OTHER authoring
//! door for a tax rate, and a rate it accepts travels to every branch in the
//! sync snapshot, so the two doors must agree on the bound.
//!
//! These are pure tests: the validator takes no pool.

use super::*;

use kasirmu_core::db::tax::MAX_TAX_RATE_BPS;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// A rate core would refuse must not be storable through the hub either.
///
/// Before the bound existed this validator only rejected a negative rate, so
/// `POST /api/v1/tax-rates` with `rate_bps: 5_000_000` (a 50,000% rate)
/// answered 201 on a Postgres-backed hub while the same body on the SQLite
/// arm answered 400. The accepted row then shipped verbatim in the snapshot
/// and priced every branch sale with it.
#[test]
fn a_rate_above_the_core_ceiling_is_refused() {
    let err = validate_tax_rate_identity("VAT", MAX_TAX_RATE_BPS + 1)
        .expect_err("the hub must refuse a rate the device layer would refuse");
    match err {
        PgError::Validation(message) => assert!(
            message.contains(&MAX_TAX_RATE_BPS.to_string()),
            "the refusal must name the ceiling so the operator can fix the input, got: {message}"
        ),
        other => panic!("a ceiling breach is a 400, not {other:?}"),
    }
}

/// The ceiling itself stays legal: the bound is inclusive on both ends, so a
/// fix cannot be earned by refusing everything.
#[test]
fn the_core_ceiling_itself_is_accepted() {
    assert!(
        validate_tax_rate_identity("VAT", MAX_TAX_RATE_BPS).is_ok(),
        "a rate exactly at the ceiling is what core accepts, so the hub must too"
    );
    assert!(
        validate_tax_rate_identity("VAT", 0).is_ok(),
        "zero is a real rate (an exempt line), not a missing one"
    );
}

/// Counter-pins for the two rules this validator already carried, so the
/// ceiling cannot be added by weakening them.
#[test]
fn a_negative_rate_is_still_refused() {
    assert!(matches!(
        validate_tax_rate_identity("VAT", -1),
        Err(PgError::Validation(_))
    ));
}

#[test]
fn a_blank_name_is_still_refused() {
    assert!(matches!(
        validate_tax_rate_identity("   ", 1100),
        Err(PgError::Validation(_))
    ));
}

// -- The write validator (pure) ---------------------------------------------

#[test]
fn validate_tax_rate_write_accepts_each_tier_and_window() {
    let global = validate_tax_rate_write(None, None, None, None, None).expect("global");
    assert_eq!(global, TaxRateWrite::tenant_global());

    let entity = validate_tax_rate_write(
        Some("ent-1"),
        None,
        Some("2026-01-01"),
        Some("2027-01-01"),
        Some("half_up"),
    )
    .expect("entity-scoped");
    assert_eq!(entity.scope, TaxRateScope::LegalEntity("ent-1".into()));
    assert_eq!(entity.window.effective_from.as_deref(), Some("2026-01-01"));
    assert_eq!(entity.window.effective_to.as_deref(), Some("2027-01-01"));
    assert_eq!(entity.rounding_mode, "half_up");

    let location = validate_tax_rate_write(None, Some("loc-1"), None, None, Some("truncate"))
        .expect("location-scoped");
    assert_eq!(location.scope, TaxRateScope::Location("loc-1".into()));
    assert_eq!(location.rounding_mode, "truncate");

    // '' is the store-preference spelling, exactly like omitting it.
    let blank = validate_tax_rate_write(None, None, None, None, Some("")).expect("blank mode");
    assert_eq!(blank.rounding_mode, "");
}

#[test]
fn validate_tax_rate_write_refuses_ambiguous_or_malformed_input() {
    let cases = [
        // Both scope arms: a rate prices one tier, never two.
        (Some("ent-1"), Some("loc-1"), None, None, None),
        // Blank scope ids are not the tenant-global tier.
        (Some("   "), None, None, None, None),
        (None, Some(""), None, None, None),
        // Rounding modes outside the CHECK set.
        (None, None, None, None, Some("bankers")),
        (None, None, None, None, Some("HALF_UP")),
        // Malformed window dates.
        (None, None, Some("01/01/2026"), None, None),
        (None, None, None, Some("2026-13-01"), None),
        // Empty / reversed period: the end date is exclusive.
        (None, None, Some("2026-01-01"), Some("2026-01-01"), None),
    ];
    for (entity, location, from, to, mode) in cases {
        assert!(
            matches!(
                validate_tax_rate_write(entity, location, from, to, mode),
                Err(PgError::Validation(_))
            ),
            "entity={entity:?} location={location:?} from={from:?} to={to:?} mode={mode:?} \
             must be refused as Validation"
        );
    }
    assert!(matches!(
        validate_tax_rate_write(None, None, Some("2027-01-01"), Some("2026-01-01"), None),
        Err(PgError::Validation(_))
    ));
}

/// The unknown-scope refusal names the REQUEST field, and one text covers
/// both "no such row" and "another tenant's row" so the answer cannot be
/// used to probe other tenants' scope ids.
#[test]
fn unknown_scope_target_names_the_request_field() {
    for (scope, field) in [
        (TaxRateScope::LegalEntity("ent-x".into()), "legal_entity_id"),
        (TaxRateScope::Location("loc-x".into()), "location_id"),
    ] {
        match unknown_scope_target(&scope) {
            PgError::Validation(message) => assert!(
                message.contains(field) && message.contains("of this tenant"),
                "message must name {field}: {message}"
            ),
            other => panic!("unknown scope is a 400, not {other:?}"),
        }
    }
    assert!(matches!(
        unknown_scope_target(&TaxRateScope::Global),
        PgError::Validation(_)
    ));
}

// -- PG behaviour: scoped create/update, per-tier defaults ------------------
//
// Throwaway database per test via the pg suite's harness, as in pg_tests.rs:
// ignored unless pg-tests is on, hard panic under that feature when no
// throwaway database can be created.

async fn throwaway_or_skip(
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let pool = crate::pg::tests::throwaway_test_pool(&url, prefix).await;
    if pool.is_none() {
        eprintln!("PG tax-rates test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    pool
}

/// Seed one legal entity and one location for tenant-a, and one of each
/// for tenant-b (the cross-tenant probe targets).
async fn seed_scopes(pool: &deadpool_postgres::Pool) {
    let client = pool.get().await.unwrap();
    for (id, tenant, name) in [
        ("ent-a", "tenant-a", "Entity A"),
        ("ent-b", "tenant-b", "Entity B"),
    ] {
        client
            .execute(
                "INSERT INTO legal_entities (id, tenant_id, name) VALUES ($1, $2, $3)",
                &[&id, &tenant, &name],
            )
            .await
            .unwrap();
    }
    for (id, tenant, name) in [
        ("loc-a", "tenant-a", "Store A"),
        ("loc-b", "tenant-b", "Store B"),
    ] {
        client
            .execute(
                "INSERT INTO locations (id, tenant_id, name) VALUES ($1, $2, $3)",
                &[&id, &tenant, &name],
            )
            .await
            .unwrap();
    }
}

async fn default_flag(pool: &deadpool_postgres::Pool, id: &str) -> i64 {
    pool.get()
        .await
        .unwrap()
        .query_one("SELECT is_default FROM tax_rates WHERE id = $1", &[&id])
        .await
        .unwrap()
        .get(0)
}

/// A scoped rate can be authored at each tier, defaults are PER TIER (a
/// new default in one tier never strips another tier's), the window and
/// rounding mode persist as written, and a scope target that is missing
/// or another tenant's is a Validation refusal that writes no row.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_tax_rate_scoped_tiers_defaults_and_refusals() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_tax_create").await else {
        return;
    };
    seed_scopes(&pool).await;

    let global = create_tax_rate(&pool, "tenant-a", "Global VAT", 1100, true, false)
        .await
        .expect("global default");
    let entity_write = validate_tax_rate_write(
        Some("ent-a"),
        None,
        Some("2026-01-01"),
        Some("2027-01-01"),
        Some("half_up"),
    )
    .unwrap();
    let entity = create_tax_rate_scoped(
        &pool,
        "tenant-a",
        "Entity VAT",
        1000,
        true,
        true,
        &entity_write,
    )
    .await
    .expect("entity-scoped default");
    let location_write =
        validate_tax_rate_write(None, Some("loc-a"), None, None, Some("truncate")).unwrap();
    let location = create_tax_rate_scoped(
        &pool,
        "tenant-a",
        "Location VAT",
        900,
        true,
        false,
        &location_write,
    )
    .await
    .expect("location-scoped default");

    // All three tiers hold a default at once.
    for rate in [&global, &entity, &location] {
        assert_eq!(
            default_flag(&pool, &rate.id).await,
            1,
            "{} must stay default in its own tier",
            rate.name
        );
    }
    // Scope columns, window and rounding persisted as authored.
    {
        let client = pool.get().await.unwrap();
        let row = client
            .query_one(
                "SELECT legal_entity_id, location_id, effective_from, effective_to, \
                 rounding_mode, is_inclusive FROM tax_rates WHERE id = $1",
                &[&entity.id],
            )
            .await
            .unwrap();
        assert_eq!(row.get::<_, Option<String>>(0).as_deref(), Some("ent-a"));
        assert_eq!(row.get::<_, Option<String>>(1), None);
        assert_eq!(
            row.get::<_, Option<String>>(2).as_deref(),
            Some("2026-01-01")
        );
        assert_eq!(
            row.get::<_, Option<String>>(3).as_deref(),
            Some("2027-01-01")
        );
        assert_eq!(row.get::<_, String>(4), "half_up");
        assert_eq!(row.get::<_, i64>(5), 1);
    }

    // A second entity-tier default clears ONLY the entity tier.
    let entity2 = create_tax_rate_scoped(
        &pool,
        "tenant-a",
        "Entity VAT 2",
        1200,
        true,
        false,
        &entity_write,
    )
    .await
    .expect("second entity default");
    assert_eq!(default_flag(&pool, &entity.id).await, 0);
    assert_eq!(default_flag(&pool, &entity2.id).await, 1);
    assert_eq!(
        default_flag(&pool, &global.id).await,
        1,
        "global tier untouched"
    );
    assert_eq!(
        default_flag(&pool, &location.id).await,
        1,
        "location tier untouched"
    );

    // A second global default clears only the global tier.
    let global2 = create_tax_rate(&pool, "tenant-a", "Global VAT 2", 1300, true, false)
        .await
        .expect("second global default");
    assert_eq!(default_flag(&pool, &global.id).await, 0);
    assert_eq!(default_flag(&pool, &global2.id).await, 1);
    assert_eq!(default_flag(&pool, &entity2.id).await, 1);
    assert_eq!(default_flag(&pool, &location.id).await, 1);

    // Missing and cross-tenant scope targets: Validation, no row written.
    let before: i64 = pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT COUNT(*) FROM tax_rates WHERE tenant_id = 'tenant-a'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    for write in [
        validate_tax_rate_write(Some("ent-missing"), None, None, None, None).unwrap(),
        validate_tax_rate_write(Some("ent-b"), None, None, None, None).unwrap(),
        validate_tax_rate_write(None, Some("loc-missing"), None, None, None).unwrap(),
        validate_tax_rate_write(None, Some("loc-b"), None, None, None).unwrap(),
    ] {
        assert!(
            matches!(
                create_tax_rate_scoped(&pool, "tenant-a", "Refused", 100, false, false, &write)
                    .await,
                Err(PgError::Validation(_))
            ),
            "scope {:?} must be refused as Validation",
            write.scope
        );
    }
    let after: i64 = pool
        .get()
        .await
        .unwrap()
        .query_one(
            "SELECT COUNT(*) FROM tax_rates WHERE tenant_id = 'tenant-a'",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(before, after, "refused scoped creates write no row");
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Update rewrites in place (created_at survives), can move a row between
/// tiers claiming the destination tier's default without touching other
/// tiers, and answers NotFound for another tenant's row, an archived row
/// and a missing row alike. A refused update leaves the row unchanged.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_update_tax_rate_scoped_rewrites_moves_tiers_and_refuses() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_tax_update").await else {
        return;
    };
    seed_scopes(&pool).await;
    let global_default = create_tax_rate(&pool, "tenant-a", "Global VAT", 1100, true, false)
        .await
        .expect("global default");
    let moving = create_tax_rate(&pool, "tenant-a", "Moving VAT", 1000, false, false)
        .await
        .expect("moving rate");
    let location_write = validate_tax_rate_write(
        None,
        Some("loc-a"),
        Some("2026-06-01"),
        None,
        Some("truncate"),
    )
    .unwrap();
    let location_default = create_tax_rate_scoped(
        &pool,
        "tenant-a",
        "Location VAT",
        900,
        true,
        false,
        &location_write,
    )
    .await
    .expect("location default");

    // Move `moving` into the location tier as its default.
    let updated = update_tax_rate_scoped(
        &pool,
        "tenant-a",
        &moving.id,
        "  Moved VAT  ",
        1500,
        true,
        true,
        &location_write,
    )
    .await
    .expect("update moving rate");
    assert_eq!(updated.name, "Moved VAT");
    assert_eq!(updated.rate_bps, 1500);
    assert!(updated.is_default && updated.is_inclusive);
    assert_eq!(
        updated.created_at, moving.created_at,
        "a rewrite is not a re-creation: created_at survives"
    );
    assert_eq!(default_flag(&pool, &location_default.id).await, 0);
    assert_eq!(
        default_flag(&pool, &global_default.id).await,
        1,
        "claiming the location tier must not strip the global default"
    );
    {
        let client = pool.get().await.unwrap();
        let row = client
            .query_one(
                "SELECT legal_entity_id, location_id, effective_from, rounding_mode \
                 FROM tax_rates WHERE id = $1",
                &[&moving.id],
            )
            .await
            .unwrap();
        assert_eq!(row.get::<_, Option<String>>(0), None);
        assert_eq!(row.get::<_, Option<String>>(1).as_deref(), Some("loc-a"));
        assert_eq!(
            row.get::<_, Option<String>>(2).as_deref(),
            Some("2026-06-01")
        );
        assert_eq!(row.get::<_, String>(3), "truncate");
    }

    // Move it back to the global tier as a non-default: the global
    // default keeps its flag.
    let back = update_tax_rate_scoped(
        &pool,
        "tenant-a",
        &moving.id,
        "Moved VAT",
        1500,
        false,
        true,
        &TaxRateWrite::tenant_global(),
    )
    .await
    .expect("update back to global");
    assert!(!back.is_default);
    assert_eq!(default_flag(&pool, &global_default.id).await, 1);

    // Refusals: other tenant, missing id -- both NotFound.
    for (tenant, id) in [
        ("tenant-b", moving.id.as_str()),
        ("tenant-a", "no-such-rate"),
    ] {
        assert!(
            matches!(
                update_tax_rate_scoped(
                    &pool,
                    tenant,
                    id,
                    "Nope",
                    100,
                    false,
                    false,
                    &TaxRateWrite::tenant_global(),
                )
                .await,
                Err(PgError::NotFound)
            ),
            "tenant={tenant} id={id} must answer NotFound"
        );
    }
    // Archived row: NotFound, even for its owner.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "UPDATE tax_rates SET is_active = 0 WHERE id = $1",
                &[&global_default.id],
            )
            .await
            .unwrap();
    }
    assert!(matches!(
        update_tax_rate_scoped(
            &pool,
            "tenant-a",
            &global_default.id,
            "Nope",
            100,
            false,
            false,
            &TaxRateWrite::tenant_global(),
        )
        .await,
        Err(PgError::NotFound)
    ));

    // Unknown scope and invalid identity: Validation, row unchanged.
    let bad_scope = validate_tax_rate_write(Some("ent-b"), None, None, None, None).unwrap();
    assert!(matches!(
        update_tax_rate_scoped(
            &pool, "tenant-a", &moving.id, "Renamed", 100, false, false, &bad_scope
        )
        .await,
        Err(PgError::Validation(_))
    ));
    assert!(matches!(
        update_tax_rate_scoped(
            &pool,
            "tenant-a",
            &moving.id,
            "   ",
            100,
            false,
            false,
            &TaxRateWrite::tenant_global(),
        )
        .await,
        Err(PgError::Validation(_))
    ));
    assert!(matches!(
        update_tax_rate_scoped(
            &pool,
            "tenant-a",
            &moving.id,
            "Renamed",
            MAX_TAX_RATE_BPS + 1,
            false,
            false,
            &TaxRateWrite::tenant_global(),
        )
        .await,
        Err(PgError::Validation(_))
    ));
    let name: String = pool
        .get()
        .await
        .unwrap()
        .query_one("SELECT name FROM tax_rates WHERE id = $1", &[&moving.id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(name, "Moved VAT", "refused updates leave the row unchanged");
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Insert/update failures are classified by SQLSTATE, not flattened to a
/// 500: a unique violation (a concurrent author claiming the tier default
/// between the clear and the write) is `Conflict`, a foreign-key
/// violation (the scope target vanished between the existence probe and
/// the write) is the same `Validation` the probe itself answers, and any
/// other database failure stays `Db`. Induced with a trigger raising each
/// SQLSTATE for marker names — the race windows themselves cannot be
/// scheduled deterministically, but the classification they feed can.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_tax_rate_write_failures_are_classified_by_sqlstate() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_tax_sqlstate").await else {
        return;
    };
    seed_scopes(&pool).await;
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "CREATE OR REPLACE FUNCTION oz_tax_raise_marker() RETURNS trigger AS $$
                 BEGIN
                   IF NEW.name = 'Clash VAT' THEN
                     RAISE EXCEPTION 'tier default claimed'
                       USING ERRCODE = '23505',
                             CONSTRAINT = 'idx_tax_rates_default_global';
                   ELSIF NEW.name = 'Fk VAT' THEN
                     RAISE EXCEPTION 'scope target gone' USING ERRCODE = '23503';
                   ELSIF NEW.name = 'Boom VAT' THEN
                     RAISE EXCEPTION 'storage exploded' USING ERRCODE = '58000';
                   END IF;
                   RETURN NEW;
                 END;
                 $$ LANGUAGE plpgsql;
                 CREATE TRIGGER oz_tax_raise_marker
                   BEFORE INSERT OR UPDATE ON tax_rates
                   FOR EACH ROW EXECUTE FUNCTION oz_tax_raise_marker();",
            )
            .await
            .unwrap();
    }
    let entity_write = validate_tax_rate_write(Some("ent-a"), None, None, None, None).unwrap();
    let global_write = TaxRateWrite::tenant_global();

    // Create arm, one marker per classification.
    assert!(
        matches!(
            create_tax_rate_scoped(
                &pool,
                "tenant-a",
                "Clash VAT",
                100,
                true,
                false,
                &global_write
            )
            .await,
            Err(PgError::Conflict)
        ),
        "a unique violation on create is a retryable Conflict, not a 500"
    );
    match create_tax_rate_scoped(
        &pool,
        "tenant-a",
        "Fk VAT",
        100,
        false,
        false,
        &entity_write,
    )
    .await
    {
        Err(PgError::Validation(message)) => assert!(
            message.contains("legal_entity_id"),
            "an FK violation on create names the scope field: {message}"
        ),
        other => panic!("an FK violation on create is Validation, not {other:?}"),
    }
    assert!(
        matches!(
            create_tax_rate_scoped(
                &pool,
                "tenant-a",
                "Boom VAT",
                100,
                false,
                false,
                &global_write
            )
            .await,
            Err(PgError::Db(_))
        ),
        "an unclassified database failure on create stays Db"
    );

    // Update arm: same three classifications, row unchanged throughout.
    let stable = create_tax_rate(&pool, "tenant-a", "Stable VAT", 1000, false, false)
        .await
        .expect("stable rate");
    for (name, write) in [
        ("Clash VAT", &global_write),
        ("Fk VAT", &entity_write),
        ("Boom VAT", &global_write),
    ] {
        let result = update_tax_rate_scoped(
            &pool, "tenant-a", &stable.id, name, 100, false, false, write,
        )
        .await;
        match name {
            "Clash VAT" => assert!(
                matches!(result, Err(PgError::Conflict)),
                "a unique violation on update is Conflict, not {result:?}"
            ),
            "Fk VAT" => assert!(
                matches!(result, Err(PgError::Validation(_))),
                "an FK violation on update is Validation, not {result:?}"
            ),
            _ => assert!(
                matches!(result, Err(PgError::Db(_))),
                "an unclassified failure on update stays Db, not {result:?}"
            ),
        }
    }
    let client = pool.get().await.unwrap();
    let name: String = client
        .query_one("SELECT name FROM tax_rates WHERE id = $1", &[&stable.id])
        .await
        .unwrap()
        .get(0);
    assert_eq!(name, "Stable VAT", "classified failures write nothing");
    let markers: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM tax_rates WHERE name IN ('Clash VAT', 'Fk VAT', 'Boom VAT')",
            &[],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(markers, 0, "no marker row may land");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
