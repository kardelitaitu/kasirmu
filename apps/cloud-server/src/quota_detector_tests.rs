use super::*;
use rusqlite::Connection;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn setup_test_db() -> Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT OR IGNORE INTO roles (id, name, permissions) VALUES
         ('role-owner', 'Owner', '[]'),
         ('role-manager', 'Manager', '[]'),
         ('role-staff', 'Staff', '[]');",
    )
    .unwrap();
    conn
}

fn seed_product(conn: &Connection, tenant_id: &str, id: &str, sku: &str) {
    conn.execute(
        "INSERT INTO products (id, tenant_id, sku, name, price_minor, currency, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'Test Product', 1000, 'IDR', 1, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, tenant_id, sku],
    )
    .unwrap();
}

fn seed_user(conn: &Connection, tenant_id: &str, id: &str, role_id: &str, is_active: i64) {
    conn.execute(
        "INSERT INTO users (id, tenant_id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'dummy_pin_hash', 'Test User', ?4, ?5, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, tenant_id, id, role_id, is_active],
    )
    .unwrap();
}

fn seed_location(conn: &Connection, tenant_id: &str, id: &str) {
    conn.execute(
        "INSERT INTO locations (id, tenant_id, name, created_at, updated_at)
         VALUES (?1, ?2, 'Test Location', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        params![id, tenant_id],
    )
    .unwrap();
}

#[test]
fn test_resolve_tenant_tier_priority() {
    let conn = setup_test_db();

    // Default tenant without records resolves to Free
    assert_eq!(
        resolve_tenant_tier_sqlite(&conn, "tenant-unknown").expect("the lookup runs"),
        SubscriptionTier::Free
    );

    // Tenant in tenant_plans resolves to Pro
    conn.execute(
        "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ('tenant-plans-pro', 'pro', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    assert_eq!(
        resolve_tenant_tier_sqlite(&conn, "tenant-plans-pro").expect("the lookup runs"),
        SubscriptionTier::Pro
    );

    // Tenant in tenant_subscription overrides tenant_plans
    conn.execute(
        "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ('tenant-sub', 'free', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
         VALUES ('tenant-sub', 'plus', 'active', 1, 2, '[]', 'sig', 'payload', 'key', '2026-01-01T00:00:00Z')",
        [],
    )
    .unwrap();
    assert_eq!(
        resolve_tenant_tier_sqlite(&conn, "tenant-sub").expect("the lookup runs"),
        SubscriptionTier::Plus
    );
}

#[test]
fn test_under_quota_no_violations() {
    let conn = setup_test_db();
    let tenant = "tenant-normal";

    // Seed 5 products (Free cap is 200)
    for i in 1..=5 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }

    // Seed 1 owner, 1 active staff (Free staff cap is 1)
    seed_user(
        &conn,
        tenant,
        "u-owner",
        kasirmu_core::builtin_roles::OWNER,
        1,
    );
    seed_user(
        &conn,
        tenant,
        "u-staff",
        kasirmu_core::builtin_roles::STAFF,
        1,
    );

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert!(violations.is_empty(), "expected no violations under quota");
}

#[test]
fn test_at_quota_limit_no_violations() {
    let conn = setup_test_db();
    let tenant = "tenant-at-limit";

    // Free tier max_products = 200
    for i in 1..=200 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }
    // Free tier max_staff_users = 1
    seed_user(
        &conn,
        tenant,
        "u-owner",
        kasirmu_core::builtin_roles::OWNER,
        1,
    );
    seed_user(
        &conn,
        tenant,
        "u-staff",
        kasirmu_core::builtin_roles::STAFF,
        1,
    );

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert!(
        violations.is_empty(),
        "expected no violations when exactly at quota cap"
    );
}

#[test]
fn test_products_over_quota_detected() {
    let conn = setup_test_db();
    let tenant = "tenant-products-over";

    // Free tier max_products = 200, seed 201 products
    for i in 1..=201 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert_eq!(violations.len(), 1);
    let v = &violations[0];
    assert_eq!(v.tenant_id, tenant);
    assert_eq!(v.tier, SubscriptionTier::Free);
    assert_eq!(v.dimension, QuotaDimensionKind::Products);
    assert_eq!(v.observed_count, 201);
    assert_eq!(v.allowed_cap, 200);
}

#[test]
fn test_staff_over_quota_detected_excludes_owner_and_inactive() {
    let conn = setup_test_db();
    let tenant = "tenant-staff-over";

    // Owner should not count towards staff quota
    seed_user(
        &conn,
        tenant,
        "u-owner",
        kasirmu_core::builtin_roles::OWNER,
        1,
    );
    // Inactive staff should not count
    seed_user(
        &conn,
        tenant,
        "u-inactive",
        kasirmu_core::builtin_roles::STAFF,
        0,
    );
    // 2 active non-owner staff (Free tier cap is 1)
    seed_user(
        &conn,
        tenant,
        "u-staff-1",
        kasirmu_core::builtin_roles::STAFF,
        1,
    );
    seed_user(
        &conn,
        tenant,
        "u-staff-2",
        kasirmu_core::builtin_roles::MANAGER,
        1,
    );

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert_eq!(violations.len(), 1);
    let v = &violations[0];
    assert_eq!(v.tenant_id, tenant);
    assert_eq!(v.dimension, QuotaDimensionKind::Staff);
    assert_eq!(v.observed_count, 2);
    assert_eq!(v.allowed_cap, 1);
}

#[test]
fn test_unlimited_tier_no_violations() {
    let conn = setup_test_db();
    let tenant = "tenant-enterprise";

    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
         VALUES (?1, 'enterprise', 'active', 0, 0, '[]', 'sig', 'payload', 'key', '2026-01-01T00:00:00Z')",
        params![tenant],
    )
    .unwrap();

    // 250 products (exceeds Free/Plus, but Enterprise is unlimited)
    for i in 1..=250 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }
    // 10 staff
    for i in 1..=10 {
        seed_user(
            &conn,
            tenant,
            &format!("u-{i}"),
            kasirmu_core::builtin_roles::STAFF,
            1,
        );
    }

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert!(
        violations.is_empty(),
        "unlimited Enterprise tier must never report quota violations"
    );
}

#[tokio::test]
async fn test_alert_cooldown_state() {
    let state = QuotaAlertState::default();
    let t0 = Instant::now();

    assert!(
        !state
            .is_suppressed("tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t0)
            .await
    );

    state
        .record_alert("tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t0)
        .await;

    // Inside 7-day cooldown (e.g. 1 day later)
    let t_1day = t0 + Duration::from_secs(86400);
    assert!(
        state
            .is_suppressed("tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t_1day)
            .await
    );

    // Different condition for same tenant is NOT suppressed
    assert!(
        !state
            .is_suppressed("tenant-1", CONDITION_STAFF_OVER_QUOTA, t_1day)
            .await
    );

    // Different tenant is NOT suppressed
    assert!(
        !state
            .is_suppressed("tenant-2", CONDITION_PRODUCTS_OVER_QUOTA, t_1day)
            .await
    );

    // After 7 days, cooldown expires
    let t_8days = t0 + Duration::from_secs(8 * 86400);
    assert!(
        !state
            .is_suppressed("tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t_8days)
            .await
    );
}

#[tokio::test]
async fn test_alert_cooldown_prunes_expired_tenants_on_insert() {
    let state = QuotaAlertState::default();
    let t0 = Instant::now();

    state
        .record_alert("churned-tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t0)
        .await;
    assert_eq!(state.active_tenant_count().await, 1);

    // 8 days later, another tenant records an alert; churned-tenant-1 should be pruned
    let t_8days = t0 + Duration::from_secs(8 * 86400);
    state
        .record_alert("churned-tenant-2", CONDITION_PRODUCTS_OVER_QUOTA, t_8days)
        .await;

    assert_eq!(state.active_tenant_count().await, 1);
    assert!(
        !state
            .is_suppressed("churned-tenant-1", CONDITION_PRODUCTS_OVER_QUOTA, t_8days)
            .await
    );
    assert!(
        state
            .is_suppressed("churned-tenant-2", CONDITION_PRODUCTS_OVER_QUOTA, t_8days)
            .await
    );
}

#[test]
fn test_render_quota_alert_invariants() {
    let v = TenantQuotaViolation {
        tenant_id: "test-tenant-123".into(),
        tier: SubscriptionTier::Free,
        dimension: QuotaDimensionKind::Products,
        observed_count: 215,
        allowed_cap: 200,
    };

    let (subject, body) = render_quota_alert(&v);
    assert!(subject.contains("products"));
    assert!(body.contains("test-tenant-123"));
    assert!(body.contains("215 active"));
    assert!(body.contains("200"));
    assert!(body.contains("Free"));
    assert!(body.contains("This is a SIGNAL, not proof of wrongdoing"));
    assert!(body.contains("Nothing has been locked"));
    assert!(body.contains("never auto-terminates"));
}

#[test]
fn test_scan_all_tenants_sqlite() {
    let conn = setup_test_db();
    let tenant_ok = "tenant-clean";
    let tenant_bad = "tenant-over";

    // Tenant OK: 10 products
    for i in 1..=10 {
        seed_product(&conn, tenant_ok, &format!("pok-{i}"), &format!("SKUOK-{i}"));
    }

    // Tenant BAD: 205 products (Free tier cap is 200)
    for i in 1..=205 {
        seed_product(
            &conn,
            tenant_bad,
            &format!("pbad-{i}"),
            &format!("SKUBAD-{i}"),
        );
    }

    let violations = scan_all_tenants_quota_sqlite(&conn).expect("the scan runs");
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].tenant_id, tenant_bad);
    assert_eq!(violations[0].dimension, QuotaDimensionKind::Products);
}

#[test]
fn test_location_quota_under_and_at_limit() {
    let conn = setup_test_db();
    let tenant = "tenant-loc-ok";

    // Free tier max_locations is 1
    seed_location(&conn, tenant, "loc-1");
    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert!(
        violations.is_empty(),
        "1 location on Free tier should have no violations"
    );
}

#[test]
fn test_location_quota_exceeded_violation() {
    let conn = setup_test_db();
    let tenant = "tenant-loc-over";

    // Free tier max_locations is 1. Seed 2 locations.
    seed_location(&conn, tenant, "loc-1");
    seed_location(&conn, tenant, "loc-2");

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].tenant_id, tenant);
    assert_eq!(violations[0].dimension, QuotaDimensionKind::Locations);
    assert_eq!(violations[0].observed_count, 2);
    assert_eq!(violations[0].allowed_cap, 1);
}

#[test]
fn test_location_quota_unlimited_enterprise() {
    let conn = setup_test_db();
    let tenant = "tenant-enterprise";

    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
         VALUES (?1, 'enterprise', 'active', 0, 0, '[]', 'sig', 'payload', 'key', '2026-01-01T00:00:00Z')",
        params![tenant],
    )
    .unwrap();

    // Seed 10 locations; Enterprise cap is None (unlimited)
    for i in 1..=10 {
        seed_location(&conn, tenant, &format!("loc-{i}"));
    }

    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    assert!(
        violations.is_empty(),
        "Enterprise tier allows unlimited locations"
    );
}

#[tokio::test]
async fn test_location_quota_alert_cooldown() {
    let state = QuotaAlertState::default();
    let t0 = Instant::now();

    assert!(
        !state
            .is_suppressed("tenant-1", CONDITION_LOCATIONS_OVER_QUOTA, t0)
            .await
    );

    state
        .record_alert("tenant-1", CONDITION_LOCATIONS_OVER_QUOTA, t0)
        .await;
    assert!(
        state
            .is_suppressed("tenant-1", CONDITION_LOCATIONS_OVER_QUOTA, t0)
            .await
    );

    // Still suppressed at 6 days
    let t_6days = t0 + Duration::from_secs(6 * 86400);
    assert!(
        state
            .is_suppressed("tenant-1", CONDITION_LOCATIONS_OVER_QUOTA, t_6days)
            .await
    );

    // After 7 days, cooldown expires
    let t_8days = t0 + Duration::from_secs(8 * 86400);
    assert!(
        !state
            .is_suppressed("tenant-1", CONDITION_LOCATIONS_OVER_QUOTA, t_8days)
            .await
    );
}

/// PIN (C36), CLOSED by the locations-quota closure (2026-12-25):
/// the locations quota axis is live end to end.
/// `location.created` / `location.updated` / `location.deleted` are
/// known sync actions with pull appliers (c92d1b60c), the core
/// producer enqueues them in the mutation transaction (e5e5596d7),
/// and the cloud materializer upserts them into the cloud
/// `locations` copy under the authenticated tenant (a23569562), so
/// `CONDITION_LOCATIONS_OVER_QUOTA` can fire. This final live-axis
/// pin holds the vocabulary, the device-side firing and the tier
/// caps; the over-cap cloud proof lives with the materializer and
/// is not duplicated here: `sqlite_location_push_at_cap_silent_over_cap_fires`
/// (at-cap silent, over-cap fires),
/// `pg_integration_location_materialize_quota_axis` (live PG:
/// 2 over a Free cap of 1 fires, replay does not double-count,
/// cross-tenant `default` counts separately) and
/// `sqlite_location_replay_does_not_double_count`.
///
/// Three assertions, each catching a different way the pin could rot:
///
/// 1. A device-side store WITH location rows fires the SQLite axis
///    (the detector itself was never broken — it was starved).
/// 2. The sync vocabulary carries the location actions — the
///    compile-time source scan over the shipped queue dispatcher,
///    so removing the applier arms fails loudly here.
/// 3. The tier caps the live axis must enforce are unchanged.
#[test]
fn test_locations_axis_is_live() {
    // ── 1. Device side HAS location rows; the detector fires. ──
    let conn = setup_test_db();
    let tenant = "tenant-40-stores";
    for i in 1..=40 {
        seed_location(&conn, tenant, &format!("loc-{i}"));
    }
    let device_side = count_tenant_locations_sqlite(&conn, tenant).expect("the count runs");
    assert_eq!(
        device_side, 40,
        "precondition: the device-side store really does hold 40 locations"
    );

    // Free/OneTime/Plus cap is 1, so 40 > 1 fires on the device path.
    // The cloud path receives these rows over sync; an over-cap
    // tenant firing there is proven by the materialize tests named
    // in this pin's doc comment.
    let violations = check_tenant_quota_sqlite(&conn, tenant).expect("the check runs");
    let locations_violations: Vec<_> = violations
        .iter()
        .filter(|v| v.dimension == QuotaDimensionKind::Locations)
        .collect();
    assert!(
        !locations_violations.is_empty(),
        "the SQLite axis is fed and does fire — the detector was starved, \
         not broken"
    );

    // ── 2. The live-axis claim: the vocabulary carries locations. ──
    // Compile-time source scan of the shipped queue dispatcher: both
    // dispatchers must implement the location arms, or location rows
    // silently stop reaching the cloud and the axis starves again.
    const COPY_SURFACE: &str = include_str!("bin/migrate_sqlite_to_pg/main.rs");
    const SYNC_QUEUE: &str = include_str!("../../../platform/sync/src/queue.rs");

    for action in ["location.created", "location.updated", "location.deleted"] {
        assert!(
            SYNC_QUEUE.contains(action),
            "the sync queue lost its {action} arm — location rows can no longer \
             reach the cloud and the quota axis is inert again"
        );
    }

    // The two axes that already reached PostgreSQL before this slice,
    // for contrast. If this ever fails, the copy surface itself
    // changed and the comparison above is void.
    assert!(
        COPY_SURFACE.contains("\"products\"") && COPY_SURFACE.contains("\"users\""),
        "products/users must remain on the PG copy surface — they are the live axes"
    );

    // ── 3. The caps the live axis must enforce are unchanged. ──
    assert_eq!(SubscriptionTier::Free.max_locations(), Some(1));
    // `OneTime` is deprecated (legacy perpetual) but still a live tier, so its
    // cap is asserted with the deprecation explicitly acknowledged.
    #[allow(deprecated)]
    {
        assert_eq!(SubscriptionTier::OneTime.max_locations(), Some(1));
    }
    assert_eq!(SubscriptionTier::Plus.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Pro.max_locations(), Some(2));
    assert_eq!(SubscriptionTier::Premium.max_locations(), Some(5));
    assert_eq!(
        SubscriptionTier::Enterprise.max_locations(),
        None,
        "Enterprise is unlimited, so the axis never fires there by design"
    );
    // The seeded tenant is over every finite cap, and the cloud
    // materialize path now counts pushed rows, so the firing
    // predicate `count > cap` holds end to end — asserted on the
    // cloud path by the materialize tests named above.
    let smallest_cap = SubscriptionTier::Free
        .max_locations()
        .expect("Free tier has a finite locations cap");
    assert!(
        device_side > smallest_cap,
        "the seeded tenant ({device_side}) must exceed the smallest cap \
         ({smallest_cap}) for the live-axis pin to mean anything"
    );
}

/// A scan that could not RUN must not look like a scan that found nothing.
///
/// **This is the failure mode with no observable symptom.** The detector's whole
/// output is "a list of tenants over their cap". An empty list means a healthy
/// deployment, so when the enumeration stopped running -- a dropped table, a locked
/// database, a corrupted page -- the operator received the exact same silence as on
/// every ordinary day. No violation is fabricated (the module's own invariant: flag
/// and notify, never auto-terminate), but the ABSENCE of a flag is also not
/// reported, and a quota detector that has stopped watching is indistinguishable
/// from one that found nothing.
///
/// The pair with `test_scan_all_tenants_sqlite` is the rule: a scan that RAN returns
/// its violations, a scan that FAILED returns Err. Both callers here used to be
/// unable to tell them apart -- `enumerate_active_tenants_sqlite` dropped a failed
/// `prepare`/`query_map` silently, and the cycle wrapped the whole thing in
/// `.unwrap_or_default()`.
#[test]
fn a_broken_schema_makes_the_scan_fail_rather_than_report_nothing() {
    let conn = setup_test_db();
    seed_product(&conn, "tenant-quota-over", "p1", "OVER-1");
    // The enumeration RUNS and sees the seeded tenant, so "this deployment has
    // no tenants" is not available as an explanation later.
    assert!(
        enumerate_active_tenants_sqlite(&conn)
            .expect("the enumeration runs against a live schema")
            .iter()
            .any(|t| t == "tenant-quota-over"),
        "precondition: the seeded tenant is actually enumerated"
    );
    assert!(
        scan_all_tenants_quota_sqlite(&conn).is_ok(),
        "precondition: the scan runs against a live schema"
    );

    // Now break one of the tables the enumeration reads. `prepare` fails on a
    // missing table, which is the same class of failure as a corrupt page or a
    // schema that was never migrated.
    conn.execute("DROP TABLE tenant_plans", [])
        .expect("drop tenant_plans");

    assert!(
        scan_all_tenants_quota_sqlite(&conn).is_err(),
        "a scan that could not run must report the failure. Returning an empty list
        here is indistinguishable from a healthy deployment, so a tenant over its
        cap stops being flagged and nothing anywhere says the detector is blind"
    );
    assert!(
        enumerate_active_tenants_sqlite(&conn).is_err(),
        "the enumeration is where the read fails, and it must say so rather than
        returning the 'default'-only list it would otherwise produce"
    );
}

/// The TIER lookup that could not run must not look like a Free tenant.
///
/// The third step of the same rule the two pins below cover: `resolve_tenant_tier_sqlite`
/// returned a bare `SubscriptionTier` and swallowed both `query_row` errors into the
/// Free default. A locked database was therefore reported as "tenant is Free" and
/// checked against the Free caps (200 products / 1 staff / 1 location) -- for a PAID
/// tenant that is a false violation, and when `tenant_plans` itself is unreadable the
/// check silently answers against the wrong tier instead of failing.
#[test]
fn a_tier_lookup_that_could_not_run_fails_the_check_rather_than_resolving_free() {
    let conn = setup_test_db();
    let tenant = "tenant-tier-broken";
    // A Pro tenant under the Pro cap but over the Free products cap: if a broken
    // lookup silently resolves Free it reports a violation that is not real. With
    // 201 products (over Free's 200, under Pro's 500) the healthy check is clean.
    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
         VALUES (?1, 'pro', 'active', 2, 2, '[]', 'sig', 'payload', 'key', '2026-01-01T00:00:00Z')",
        params![tenant],
    )
    .unwrap();
    for i in 1..=201 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }
    assert!(
        check_tenant_quota_sqlite(&conn, tenant)
            .expect("the check runs against a live schema")
            .is_empty(),
        "precondition: the Pro tenant is under its cap while the schema is intact"
    );

    // Break the tier table only. The counts stay readable, so the failure is
    // attributable to the tier lookup.
    conn.execute("DROP TABLE tenant_subscription", [])
        .expect("drop tenant_subscription");

    assert!(
        resolve_tenant_tier_sqlite(&conn, tenant).is_err(),
        "a tier lookup that could not run must not resolve to Free"
    );
    assert!(
        check_tenant_quota_sqlite(&conn, tenant).is_err(),
        "the check must fail, not fall back to the Free caps"
    );
    assert!(
        scan_all_tenants_quota_sqlite(&conn).is_err(),
        "a scan whose tier lookup could not run must fail rather than return the healthy list"
    );
}

/// A COUNT that could not run must not look like a tenant under its cap.
///
/// The sibling pin above covers the ENUMERATION step. This one covers the step
/// after it: each axis is `count > cap`, and `count_tenant_*_sqlite` used to
/// collapse a failed count to `0` with `.unwrap_or(0)`. `0 > cap` is never true,
/// so a dropped table or locked database made that axis report the tenant as
/// COMPLIANT -- enforcement silently switched off for exactly the tenants whose
/// row counts had become unreadable, which is the worst moment to stop looking.
///
/// `check_tenant_quota_sqlite` and the three counts now propagate, matching the
/// PG backend (`check_tenant_quota_pg` / `count_tenant_*_pg`), which has always
/// returned `Result` here. The scan is the observable surface: it must fail
/// rather than return the healthy-deployment empty list.
#[test]
fn a_count_that_could_not_run_fails_the_check_rather_than_reporting_compliance() {
    let conn = setup_test_db();
    let tenant = "tenant-count-broken";
    // 201 products: genuinely over the Free cap of 200, so a working count
    // produces a violation and the test can tell success from silence.
    for i in 1..=201 {
        seed_product(&conn, tenant, &format!("p-{i}"), &format!("SKU-{i}"));
    }
    assert_eq!(
        check_tenant_quota_sqlite(&conn, tenant)
            .expect("the check runs against a live schema")
            .len(),
        1,
        "precondition: the products axis fires while the schema is intact"
    );
    assert!(
        scan_all_tenants_quota_sqlite(&conn).is_ok(),
        "precondition: the scan runs against a live schema"
    );

    // Break a table the COUNTS read (not the enumeration's tables), so the
    // failure is attributable to the count path and not the enumerate step.
    conn.execute("DROP TABLE products", [])
        .expect("drop products");

    assert!(
        check_tenant_quota_sqlite(&conn, tenant).is_err(),
        "a count that could not run must not report the tenant as compliant"
    );
    assert!(
        scan_all_tenants_quota_sqlite(&conn).is_err(),
        "a scan whose counts could not run must not return the empty healthy list"
    );
}

/// Integration test (C36, closed): the live PostgreSQL count sees a
/// materialized location row and returns 0 only for a tenant with
/// none — the executed companion to the pin above. The end-to-end
/// over-cap firing on pushed rows is
/// `pg_integration_location_materialize_quota_axis`.
///
/// Self-skips when Postgres is unreachable (the established pattern in this
/// crate), so it pins nothing in an environment without a database; the
/// structural assertions in `test_locations_axis_is_live` are what
/// hold everywhere.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_locations_axis_counts_zero_on_the_cloud() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 4, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = match pool.pg_client().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let tenant = format!("c36-locations-{}", std::process::id());

    // Step 1 — the query itself is CORRECT. Seed a location row directly in
    // PostgreSQL (the shape the materializer writes) and prove the count
    // sees it. Without this the 0 below would be vacuous.
    let seeded = client
        .execute(
            "INSERT INTO locations (id, tenant_id, name) VALUES ($1, $2, $3)",
            &[&format!("{tenant}-loc"), &tenant, &"C36 probe location"],
        )
        .await;
    match seeded {
        Ok(_) => {}
        Err(e) => {
            // Pre-cutover the app is the table owner and the INSERT succeeds.
            // Post-cutover (oz_app + FORCE RLS) it may be rejected without the
            // tenant GUC — in that case the structural assertions below still
            // carry the claim, and we say so rather than passing silently.
            eprintln!("PG locations probe insert skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    }

    let count_with_row = count_tenant_locations_pg(&client, &tenant)
        .await
        .expect("count_tenant_locations_pg should succeed against a live schema");
    assert_eq!(
        count_with_row, 1,
        "the query counts a seeded row — a production 0 means that tenant \
         has pushed no locations"
    );

    // Step 2 — a tenant with NO synced location row counts 0.
    let absent = format!("{tenant}-absent");
    let count_without = count_tenant_locations_pg(&client, &absent)
        .await
        .expect("count_tenant_locations_pg should succeed against a live schema");
    assert_eq!(
        count_without, 0,
        "a tenant that pushed no locations counts 0; pushed rows are counted \
         by the materialize tests (C36 closed)"
    );

    // Clean up the probe row so repeated runs stay idempotent.
    let _ = client
        .execute(
            "DELETE FROM locations WHERE id = $1",
            &[&format!("{tenant}-loc")],
        )
        .await;
}

/// Integration test: the PG tier resolver fails closed too.
///
/// The SQLite half is pinned by `a_tier_lookup_that_could_not_run_fails_the_check_rather_than_resolving_free`.
/// This arm proves the PG sibling (`resolve_tenant_tier_pg`) does the same against a real
/// database: a `tenant_subscription` read that fails is `Err`, not "Free". The failure is
/// induced with a **session-local temp table** that shadows the real one and lacks the
/// `tier_key` column — no DDL touches the shared table, so concurrent lanes are unaffected.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_a_tier_lookup_that_could_not_run_fails_closed() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 2, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let client = pool.pg_client().await.expect("pg_client");

    let tenant = format!("tier-probe-{}", std::process::id());
    client
        .execute(
            "INSERT INTO tenant_subscription (tenant_id, tier_key, status, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at)
             VALUES ($1, 'pro', 'active', 2, 2, '[]', 'sig', 'payload', 'key', now())",
            &[&tenant],
        )
        .await
        .expect("seed a pro tenant_subscription row");
    let tier = resolve_tenant_tier_pg(&client, &tenant)
        .await
        .expect("the lookup runs against a live schema");
    assert_eq!(tier, SubscriptionTier::Pro);
    let _ = client
        .execute(
            "DELETE FROM tenant_subscription WHERE tenant_id = $1",
            &[&tenant],
        )
        .await;

    // Shadow tenant_subscription with a temp table that lacks `tier_key` for
    // THIS session only: `SELECT tier_key` then fails with "column does not
    // exist", which is exactly the class of read error the resolver used to
    // swallow into Free.
    client
        .batch_execute("CREATE TEMP TABLE tenant_subscription (tenant_id text PRIMARY KEY)")
        .await
        .expect("create the shadowing temp table");
    let err = resolve_tenant_tier_pg(&client, &tenant).await;
    client
        .batch_execute("DROP TABLE pg_temp.tenant_subscription")
        .await
        .expect("drop the shadowing temp table");
    assert!(
        err.is_err(),
        "a failed tenant_subscription read must be Err, not Ok(Free): got {err:?}"
    );
}

/// Integration test: the PG scan fails when a tenant's check could not run.
///
/// The SQLite sibling already propagates (`scan_all_tenants_quota_sqlite`); the PG
/// scan used to `warn!` and continue, answering `Ok` with only the tenants whose
/// reads succeeded. The failure is induced with a session-local temp table that
/// shadows `tenant_subscription` without its `tier_key` column. A pool of size 1
/// makes the next checkout reuse the connection that holds the temp table.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_scan_fails_when_a_tenant_check_could_not_run() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 1, false).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let crate::db::DbPool::Postgres(pg_pool) = &pool else {
        unreachable!("connect_postgres returns a Postgres pool");
    };

    // Take the single connection, shadow the table for this session, and drop
    // the client so deadpool hands the same connection back to the scan.
    let client = pool.pg_client().await.expect("pg_client");
    client
        .batch_execute("CREATE TEMP TABLE tenant_subscription (tenant_id text PRIMARY KEY)")
        .await
        .expect("create the shadowing temp table");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let result = scan_all_tenants_quota_pg(pg_pool).await;
    assert!(
        result.is_err(),
        "a scan whose tenant check could not run must be Err, not Ok({:?})",
        result.map(|v| v.len())
    );
}

/// f43aacc9d policy applied to the quota alert path: the operator
/// recipient (`config.admin_email`) is PII and must never land in
/// logs. Both the delivered (info) and failed (error) log lines name
/// the single recipient by position/count only. Source-scan pin
/// (the midtrans_ledger_tests pattern): there is no log-capture
/// harness in this crate, and the coupling under test is exactly
/// which fields the two log macros carry.
#[test]
fn quota_alert_logs_name_recipient_by_position_and_count_only() {
    const SRC: &str = include_str!("quota_detector.rs");
    assert!(
        !SRC.contains("recipient = %config.admin_email"),
        "quota alert logs must not carry the admin_email address (PII)"
    );
    assert_eq!(
        SRC.matches("recipient_position = 1").count(),
        2,
        "both quota alert log lines name the recipient position"
    );
    assert_eq!(
        SRC.matches("recipient_count = 1").count(),
        2,
        "both quota alert log lines name the recipient count"
    );
}

// ── process_violation / scan-cycle dispatch pins ────────────────────
//
// The detector's decision arms were previously only exercised through
// the pure pieces (cooldown state, rendering, counts). These pins hold
// the dispatch contract itself: suppressed and unconfigured-SMTP
// violations send nothing and stamp no cooldown, a delivered alert
// stamps it, and a failed delivery leaves the tenant retryable. A
// loopback fake SMTP relay (plaintext, unauthenticated — the shape
// `build_smtp_transport` permits for a local relay) is the observable
// surface; no external mail leaves the test.

/// Build a config through the real env-lookup path so the SMTP fields
/// are resolved exactly as production resolves them.
fn quota_config(smtp_port: Option<u16>, admin_email: &str) -> CloudServerConfig {
    let admin_email = admin_email.to_string();
    CloudServerConfig::from_lookup(move |name| match name {
        "OZ_ALLOW_OPEN_MINT" => Some("1".to_string()),
        "OZ_ADMIN_EMAIL" => Some(admin_email.clone()),
        "OZ_SMTP_HOST" => smtp_port.map(|_| "127.0.0.1".to_string()),
        "OZ_SMTP_PORT" => smtp_port.map(|p| p.to_string()),
        "OZ_SMTP_FROM" => Some("no-reply@kasir.mu".to_string()),
        _ => None,
    })
    .expect("test config resolves")
}

fn sample_violation(tenant_id: &str) -> TenantQuotaViolation {
    TenantQuotaViolation {
        tenant_id: tenant_id.to_string(),
        tier: SubscriptionTier::Free,
        dimension: QuotaDimensionKind::Locations,
        observed_count: 2,
        allowed_cap: 1,
    }
}

/// Spawn a minimal loopback SMTP relay. Returns its port and a channel
/// yielding one string per completed DATA block (envelope + body), so
/// a test can assert exactly what would have been delivered.
async fn fake_smtp_relay() -> (u16, tokio::sync::mpsc::UnboundedReceiver<String>) {
    use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind fake smtp");
    let port = listener.local_addr().expect("fake smtp addr").port();
    // Unbounded, deliberately: a scan cycle over the SHARED dev database
    // alerts for every violating tenant it finds there before the test
    // drains anything, so a bounded channel deadlocks the cycle against
    // its own relay once the shared database holds more violations than
    // the capacity (measured 2026-12-28: capacity 16, the PG scan-cycle
    // test hung past nextest's 360s slow-timeout on a shared database
    // with 27 location tenants, while passing in 0.61s on a fresh one).
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let tx = tx.clone();
            tokio::spawn(async move {
                let (read_half, mut write_half) = socket.into_split();
                let mut lines = tokio::io::BufReader::new(read_half).lines();
                let _ = write_half.write_all(b"220 localhost fake relay\r\n").await;
                let mut envelope = String::default();
                let mut data: Option<String> = None;
                while let Ok(Some(line)) = lines.next_line().await {
                    if let Some(body) = data.as_mut() {
                        if line == "." {
                            let done = data.take().expect("data in progress");
                            let _ = tx.send(format!("{envelope}\n{done}"));
                            envelope.clear();
                            let _ = write_half.write_all(b"250 queued\r\n").await;
                        } else {
                            body.push_str(&line);
                            body.push('\n');
                        }
                        continue;
                    }
                    let upper = line.to_ascii_uppercase();
                    let reply: &[u8] = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        b"250 localhost\r\n"
                    } else if upper.starts_with("MAIL FROM") || upper.starts_with("RCPT TO") {
                        envelope.push_str(&line);
                        envelope.push('\n');
                        b"250 ok\r\n"
                    } else if upper == "DATA" {
                        data = Some(String::default());
                        b"354 end with . on its own line\r\n"
                    } else if upper == "QUIT" {
                        let _ = write_half.write_all(b"221 bye\r\n").await;
                        return;
                    } else {
                        b"250 ok\r\n"
                    };
                    if write_half.write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, rx)
}

/// Assert no further mail arrives within a short window. The send path
/// is loopback, so a delivery that was going to happen lands well
/// inside this; the window only bounds the negative assertion.
async fn assert_no_mail(rx: &mut tokio::sync::mpsc::UnboundedReceiver<String>, why: &str) {
    match tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
        Err(_) => {}
        Ok(Some(msg)) => panic!("{why}: unexpected mail delivered:\n{msg}"),
        Ok(None) => panic!("{why}: fake relay channel closed"),
    }
}

async fn recv_mail(rx: &mut tokio::sync::mpsc::UnboundedReceiver<String>, why: &str) -> String {
    tokio::time::timeout(Duration::from_secs(10), rx.recv())
        .await
        .unwrap_or_else(|_| panic!("{why}: no mail within 10s"))
        .unwrap_or_else(|| panic!("{why}: fake relay channel closed"))
}

#[tokio::test]
async fn process_violation_without_smtp_sends_nothing_and_stamps_no_cooldown() {
    let state = QuotaAlertState::default();
    let config = quota_config(None, "operator@kasir.mu");
    let v = sample_violation("tenant-no-smtp");
    let now = Instant::now();

    process_violation(&v, &config, &state, now).await;

    // Fail-safe logging must not record cooldown: once SMTP is
    // configured the very next cycle has to be able to alert.
    assert!(
        !state
            .is_suppressed(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
            .await,
        "unconfigured SMTP must not stamp the cooldown"
    );
    assert_eq!(state.active_tenant_count().await, 0);
}

#[tokio::test]
async fn process_violation_within_cooldown_sends_nothing() {
    let (port, mut rx) = fake_smtp_relay().await;
    let state = QuotaAlertState::default();
    let config = quota_config(Some(port), "operator@kasir.mu");
    let v = sample_violation("tenant-suppressed");
    let now = Instant::now();
    state
        .record_alert(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
        .await;

    process_violation(&v, &config, &state, now).await;

    assert_no_mail(&mut rx, "a violation inside the 7-day cooldown").await;
    assert!(
        state
            .is_suppressed(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
            .await
    );
}

#[tokio::test]
async fn process_violation_delivered_alert_stamps_cooldown_and_escapes_html() {
    let (port, mut rx) = fake_smtp_relay().await;
    let state = QuotaAlertState::default();
    let config = quota_config(Some(port), "operator@kasir.mu");
    // Markup in the tenant id must reach the HTML part escaped and the
    // text part verbatim.
    let v = sample_violation("tenant-<b>&co");
    let now = Instant::now();

    process_violation(&v, &config, &state, now).await;

    let mail = recv_mail(&mut rx, "delivered quota alert").await;
    assert!(
        mail.contains("operator@kasir.mu"),
        "alert addressed to the operator:\n{mail}"
    );
    assert!(
        mail.contains("exceeded their tier cap for locations"),
        "subject names the dimension:\n{mail}"
    );
    assert!(
        mail.contains("tenant-&lt;b&gt;&amp;co"),
        "HTML part escapes the tenant id:\n{mail}"
    );
    assert!(
        state
            .is_suppressed(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
            .await,
        "a delivered alert starts the 7-day cooldown"
    );

    // And the stamped cooldown actually suppresses the repeat.
    process_violation(&v, &config, &state, now).await;
    assert_no_mail(&mut rx, "repeat violation after delivery").await;
}

#[tokio::test]
async fn process_violation_failed_delivery_stamps_nothing_and_retry_succeeds() {
    let (port, mut rx) = fake_smtp_relay().await;
    let state = QuotaAlertState::default();
    let v = sample_violation("tenant-retry");
    let now = Instant::now();

    // An unparseable operator address fails the send before any
    // connection; the error arm must not stamp cooldown, or a typo'd
    // address would silence the tenant for 7 days.
    let bad = quota_config(Some(port), "not-an-email");
    process_violation(&v, &bad, &state, now).await;
    assert_no_mail(&mut rx, "failed delivery").await;
    assert!(
        !state
            .is_suppressed(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
            .await,
        "a failed delivery must leave the tenant retryable"
    );
    assert_eq!(state.active_tenant_count().await, 0);

    let good = quota_config(Some(port), "operator@kasir.mu");
    process_violation(&v, &good, &state, now).await;
    let mail = recv_mail(&mut rx, "retry after failed delivery").await;
    assert!(mail.contains("tenant-retry"), "retry delivered:\n{mail}");
    assert!(
        state
            .is_suppressed(&v.tenant_id, CONDITION_LOCATIONS_OVER_QUOTA, now)
            .await
    );
}

#[tokio::test]
async fn run_quota_scan_cycle_sqlite_alerts_once_then_cooldown_suppresses() {
    let (port, mut rx) = fake_smtp_relay().await;
    let conn = setup_test_db();
    let tenant = "tenant-cycle-over";
    seed_location(&conn, tenant, "loc-1");
    seed_location(&conn, tenant, "loc-2");
    let db = Arc::new(Mutex::new(conn));
    let config = quota_config(Some(port), "operator@kasir.mu");
    let state = QuotaAlertState::default();

    run_quota_scan_cycle_sqlite(&db, &config, &state).await;
    let mail = recv_mail(&mut rx, "sqlite scan cycle").await;
    assert!(
        mail.contains(tenant),
        "cycle alert names the over-quota tenant:\n{mail}"
    );
    assert!(
        state
            .is_suppressed(tenant, CONDITION_LOCATIONS_OVER_QUOTA, Instant::now())
            .await,
        "the cycle's delivery stamps the cooldown"
    );

    run_quota_scan_cycle_sqlite(&db, &config, &state).await;
    assert_no_mail(&mut rx, "second cycle inside cooldown").await;
}

#[tokio::test]
async fn run_quota_scan_cycle_sqlite_broken_schema_returns_without_alerting() {
    let (port, mut rx) = fake_smtp_relay().await;
    let conn = setup_test_db();
    seed_location(&conn, "tenant-cycle-broken", "loc-1");
    seed_location(&conn, "tenant-cycle-broken", "loc-2");
    conn.execute("DROP TABLE tenant_plans", [])
        .expect("drop tenant_plans");
    let db = Arc::new(Mutex::new(conn));
    let config = quota_config(Some(port), "operator@kasir.mu");
    let state = QuotaAlertState::default();

    // The error arm logs and returns: no panic, no fabricated alert,
    // no cooldown stamped for a scan that never ran.
    run_quota_scan_cycle_sqlite(&db, &config, &state).await;

    assert_no_mail(&mut rx, "broken-schema scan cycle").await;
    assert_eq!(state.active_tenant_count().await, 0);
}

// ── PostgreSQL count / check / cycle pins ───────────────────────────
//
// Same harness as the PG pins above: gated behind `pg-tests`, the URL
// comes from `OZ_TEST_PG_URL` (point it at a dedicated database — a
// shared one may carry schema drift and other tenants), and rows are
// namespaced by pid and cleaned up.

async fn pg_pool_or_skip(pool_size: usize) -> Option<crate::db::DbPool> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, pool_size, false).await {
        Ok(p) => Some(p),
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    }
}

/// The PG counts, the per-tenant check and the tier fallback agree
/// with the SQLite siblings: owner/inactive staff are excluded, each
/// axis reports its own cap, `tenant_plans` resolves when there is no
/// subscription row, an unknown tenant is Free, and a count whose
/// table cannot be read is `Err` rather than the compliant `0`.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_counts_check_and_tier_fallback() {
    let Some(pool) = pg_pool_or_skip(2).await else {
        return;
    };
    let client = pool.pg_client().await.expect("pg_client");
    let tenant = format!("quota-pg-{}", std::process::id());
    let plan_tenant = format!("{tenant}-plan");

    // Tier fallback: plan row only -> Pro; no rows at all -> Free.
    client
        .execute(
            "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ($1, 'pro', now()::text)",
            &[&plan_tenant],
        )
        .await
        .expect("seed tenant_plans row");
    assert_eq!(
        resolve_tenant_tier_pg(&client, &plan_tenant)
            .await
            .expect("plan fallback lookup runs"),
        SubscriptionTier::Pro
    );
    assert_eq!(
        resolve_tenant_tier_pg(&client, &format!("{tenant}-unknown"))
            .await
            .expect("unknown tenant lookup runs"),
        SubscriptionTier::Free
    );

    // Free tenant: 3 products (under the 200 cap), owner + inactive +
    // 2 active staff (over the 1 cap), 2 locations (over the 1 cap).
    for i in 1..=3 {
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
                 VALUES ($1, $2, 'Quota Probe', 1000, 'IDR', $3)",
                &[
                    &format!("{tenant}-p{i}"),
                    &format!("{tenant}-SKU{i}"),
                    &tenant,
                ],
            )
            .await
            .expect("seed product");
    }
    // users.role_id is an FK on PG; seed the builtin roles idempotently.
    client
        .batch_execute(
            "INSERT INTO roles (id, name, permissions) VALUES              ('role-owner', 'Owner', '[]'),              ('role-manager', 'Manager', '[]'),              ('role-staff', 'Staff', '[]')              ON CONFLICT (id) DO NOTHING",
        )
        .await
        .expect("seed roles");
    let owner = kasirmu_core::builtin_roles::OWNER;
    let staff = kasirmu_core::builtin_roles::STAFF;
    for (suffix, role, active) in [
        ("owner", owner, 1_i64),
        ("inactive", staff, 0),
        ("staff1", staff, 1),
        ("staff2", staff, 1),
    ] {
        client
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, tenant_id)
                 VALUES ($1, $1, 'hash', 'Quota Probe', $2, $3, $4)",
                &[&format!("{tenant}-{suffix}"), &role, &active, &tenant],
            )
            .await
            .expect("seed user");
    }
    for i in 1..=2 {
        client
            .execute(
                "INSERT INTO locations (id, tenant_id, name) VALUES ($1, $2, 'Quota Probe')",
                &[&format!("{tenant}-loc{i}"), &tenant],
            )
            .await
            .expect("seed location");
    }

    assert_eq!(
        count_tenant_products_pg(&client, &tenant)
            .await
            .expect("products count runs"),
        3
    );
    assert_eq!(
        count_tenant_staff_pg(&client, &tenant)
            .await
            .expect("staff count runs"),
        2,
        "owner and inactive staff are excluded on PG too"
    );
    assert_eq!(
        count_tenant_locations_pg(&client, &tenant)
            .await
            .expect("locations count runs"),
        2
    );

    let violations = check_tenant_quota_pg(&client, &tenant)
        .await
        .expect("the PG check runs");
    assert_eq!(
        violations.len(),
        2,
        "staff and locations fire, products do not: {violations:?}"
    );
    let staff_v = violations
        .iter()
        .find(|v| v.dimension == QuotaDimensionKind::Staff)
        .expect("staff violation present");
    assert_eq!((staff_v.observed_count, staff_v.allowed_cap), (2, 1));
    assert_eq!(staff_v.tier, SubscriptionTier::Free);
    let loc_v = violations
        .iter()
        .find(|v| v.dimension == QuotaDimensionKind::Locations)
        .expect("locations violation present");
    assert_eq!((loc_v.observed_count, loc_v.allowed_cap), (2, 1));

    // Products axis boundary on PG, the one axis that had never fired
    // here: exactly at the Free cap (200) does not fire, the 201st
    // product does, and another tenant's product never counts toward
    // this tenant.
    client
        .execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
             SELECT $1 || '-bulk-' || g, $1 || '-BULK-' || g, 'Quota Probe', 1000, 'IDR', $1
             FROM generate_series(4, 200) AS g",
            &[&tenant],
        )
        .await
        .expect("seed products up to the cap");
    let at_cap = check_tenant_quota_pg(&client, &tenant)
        .await
        .expect("the PG check runs at the products cap");
    assert_eq!(
        at_cap.len(),
        2,
        "at the 200 cap products must not fire: {at_cap:?}"
    );
    assert!(
        at_cap
            .iter()
            .all(|v| v.dimension != QuotaDimensionKind::Products),
        "no products violation at exactly the cap: {at_cap:?}"
    );
    let other_tenant = format!("{tenant}-other");
    for (id, owner) in [
        (format!("{tenant}-p201"), tenant.as_str()),
        (format!("{other_tenant}-p1"), other_tenant.as_str()),
    ] {
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
                 VALUES ($1, $1, 'Quota Probe', 1000, 'IDR', $2)",
                &[&id, &owner],
            )
            .await
            .expect("seed the product past the cap");
    }
    let over_cap = check_tenant_quota_pg(&client, &tenant)
        .await
        .expect("the PG check runs past the products cap");
    assert_eq!(
        over_cap.len(),
        3,
        "all three axes fire past the products cap: {over_cap:?}"
    );
    let products_v = over_cap
        .iter()
        .find(|v| v.dimension == QuotaDimensionKind::Products)
        .expect("products violation present");
    assert_eq!(
        (products_v.observed_count, products_v.allowed_cap),
        (201, 200),
        "the other tenant's product is not counted"
    );
    assert_eq!(products_v.tier, SubscriptionTier::Free);
    let _ = client
        .execute(
            "DELETE FROM products WHERE tenant_id = $1",
            &[&other_tenant],
        )
        .await;

    // A count that cannot run is Err, never the compliant 0. Session-
    // local temp tables shadow each counted table without tenant_id.
    for table in ["products", "users", "locations"] {
        client
            .batch_execute(&format!("CREATE TEMP TABLE {table} (id text PRIMARY KEY)"))
            .await
            .expect("create shadowing temp table");
        let result = match table {
            "products" => count_tenant_products_pg(&client, &tenant).await,
            "users" => count_tenant_staff_pg(&client, &tenant).await,
            _ => count_tenant_locations_pg(&client, &tenant).await,
        };
        client
            .batch_execute(&format!("DROP TABLE pg_temp.{table}"))
            .await
            .expect("drop shadowing temp table");
        assert!(
            result.is_err(),
            "{table} count against an unreadable table must be Err, got {result:?}"
        );
    }
    // The check propagates the same failure instead of reporting the
    // tenant compliant on the broken axis.
    client
        .batch_execute("CREATE TEMP TABLE products (id text PRIMARY KEY)")
        .await
        .expect("create shadowing temp table");
    let check = check_tenant_quota_pg(&client, &tenant).await;
    client
        .batch_execute("DROP TABLE pg_temp.products")
        .await
        .expect("drop shadowing temp table");
    assert!(check.is_err(), "broken count fails the check: {check:?}");

    for table in ["products", "users", "locations"] {
        let _ = client
            .execute(
                &format!("DELETE FROM {table} WHERE tenant_id = $1"),
                &[&tenant],
            )
            .await;
    }
    let _ = client
        .execute(
            "DELETE FROM tenant_plans WHERE tenant_id = $1",
            &[&plan_tenant],
        )
        .await;
}

/// The PG scan cycle end to end: an over-quota tenant is alerted and
/// stamped, and a cycle whose scan cannot run returns without
/// alerting or stamping. Pool size 1 so the shadowing temp table
/// rides the same connection into the error-arm cycle.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_run_quota_scan_cycle_alerts_then_broken_scan_is_silent() {
    let Some(pool) = pg_pool_or_skip(1).await else {
        return;
    };
    let crate::db::DbPool::Postgres(pg_pool) = &pool else {
        unreachable!("connect_postgres returns a Postgres pool");
    };
    let (port, mut rx) = fake_smtp_relay().await;
    let config = quota_config(Some(port), "operator@kasir.mu");
    let tenant = format!("quota-cycle-pg-{}", std::process::id());

    let client = pool.pg_client().await.expect("pg_client");
    // PG tenant discovery enumerates tenant_plans / offline_queue /
    // sync_terminals (+ default), so the tenant needs a plan row to
    // be scanned at all.
    client
        .execute(
            "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ($1, 'free', now()::text)",
            &[&tenant],
        )
        .await
        .expect("seed tenant_plans row");
    for i in 1..=2 {
        client
            .execute(
                "INSERT INTO locations (id, tenant_id, name) VALUES ($1, $2, 'Quota Probe')",
                &[&format!("{tenant}-loc{i}"), &tenant],
            )
            .await
            .expect("seed location");
    }
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let state = QuotaAlertState::default();
    run_quota_scan_cycle_pg(pg_pool, &config, &state).await;
    // A shared database may hold other tenants' violations too; drain
    // until our tenant's alert arrives.
    let mut ours = None;
    for _ in 0..512 {
        let mail = recv_mail(&mut rx, "pg scan cycle").await;
        if mail.contains(&tenant) {
            ours = Some(mail);
            break;
        }
    }
    assert!(ours.is_some(), "pg cycle alerted for {tenant}");
    assert!(
        state
            .is_suppressed(&tenant, CONDITION_LOCATIONS_OVER_QUOTA, Instant::now())
            .await,
        "the pg cycle's delivery stamps the cooldown"
    );

    // Error arm: shadow tenant_subscription on the sole pooled
    // connection; the scan fails, the cycle logs and returns, and a
    // fresh state stays unstamped with nothing sent.
    let client = pool.pg_client().await.expect("pg_client");
    client
        .batch_execute("CREATE TEMP TABLE tenant_subscription (tenant_id text PRIMARY KEY)")
        .await
        .expect("create shadowing temp table");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    // Drain any stragglers from the first cycle before the negative
    // assertion (other tenants on a shared database).
    while tokio::time::timeout(Duration::from_millis(100), rx.recv())
        .await
        .is_ok()
    {}
    let broken_state = QuotaAlertState::default();
    run_quota_scan_cycle_pg(pg_pool, &config, &broken_state).await;
    assert_no_mail(&mut rx, "broken pg scan cycle").await;
    assert_eq!(broken_state.active_tenant_count().await, 0);

    let client = pool.pg_client().await.expect("pg_client");
    let _ = client
        .batch_execute("DROP TABLE IF EXISTS pg_temp.tenant_subscription")
        .await;
    let _ = client
        .execute("DELETE FROM locations WHERE tenant_id = $1", &[&tenant])
        .await;
    let _ = client
        .execute("DELETE FROM tenant_plans WHERE tenant_id = ", &[&tenant])
        .await;
}

// ── Loop entry points + dimension identity pins ─────────────────────
//
// The scan cycles were exercised directly, but the `start_*_loop`
// entry points `main` actually calls were not: a wiring slip there
// (wrong delay, a loop that never ticks, a state rebuilt per cycle
// so the cooldown never suppresses) would leave every cycle test
// green while production never alerted — or alerted daily. The
// cadence seam drives the initial delay and the daily interval in
// milliseconds on the real clock; the cooldown stamps
// `std::time::Instant`, so the next tick lands inside the real
// 7-day window and must stay silent.

/// The three dimensions must carry distinct, stable condition keys:
/// the cooldown table is keyed by them, so a collision would let a
/// products alert suppress a staff alert for 7 days. Labels are the
/// operator-facing names in the alert subject/body.
#[test]
fn dimension_condition_keys_and_labels_are_distinct_and_stable() {
    let dims = [
        (
            QuotaDimensionKind::Products,
            CONDITION_PRODUCTS_OVER_QUOTA,
            "products",
        ),
        (
            QuotaDimensionKind::Staff,
            CONDITION_STAFF_OVER_QUOTA,
            "staff members",
        ),
        (
            QuotaDimensionKind::Locations,
            CONDITION_LOCATIONS_OVER_QUOTA,
            "locations",
        ),
    ];
    let mut keys = std::collections::HashSet::new();
    for (dim, key, label) in dims {
        assert_eq!(dim.condition_key(), key, "{dim:?} condition key");
        assert_eq!(dim.label(), label, "{dim:?} label");
        assert!(keys.insert(key), "condition key {key} used twice");
        let (subject, body) = render_quota_alert(&TenantQuotaViolation {
            tenant_id: "tenant-dim".into(),
            tier: SubscriptionTier::Free,
            dimension: dim,
            observed_count: 2,
            allowed_cap: 1,
        });
        assert!(
            subject.contains(label) && body.contains(label),
            "{dim:?} alert must name its dimension:\n{subject}\n{body}"
        );
    }
}

#[tokio::test]
async fn quota_detector_loop_sqlite_alerts_after_delay_then_daily_tick_is_suppressed() {
    let (port, mut rx) = fake_smtp_relay().await;
    let conn = setup_test_db();
    let tenant = "tenant-loop-over";
    seed_location(&conn, tenant, "loc-1");
    seed_location(&conn, tenant, "loc-2");
    let db = Arc::new(Mutex::new(conn));
    let config = quota_config(Some(port), "operator@kasir.mu");

    tokio::spawn(quota_detector_loop_sqlite(
        db,
        config,
        Duration::from_millis(400),
        Duration::from_millis(200),
    ));

    // Nothing before the initial settle delay elapses.
    assert_no_mail(&mut rx, "quota loop before its initial delay").await;
    let mail = recv_mail(&mut rx, "quota loop initial cycle").await;
    assert!(
        mail.contains(tenant) && mail.contains("locations"),
        "initial loop cycle alerts for the over-quota tenant:\n{mail}"
    );

    // The next ticks reuse the same cooldown state: still inside
    // the 7-day window, so no repeat alert. A loop that rebuilt
    // state per cycle would mail again here (the 300ms negative
    // window spans at least one 200ms tick).
    assert_no_mail(&mut rx, "quota loop daily tick inside cooldown").await;
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_quota_detector_loop_pg_alerts_after_delay_then_daily_tick_is_suppressed() {
    // Apply the schema on this pool: on a dedicated empty database
    // no earlier test has created the tables this loop scans, and
    // the test must not depend on suite ordering to have them.
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 2, true).await {
        Ok(p) => p,
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let crate::db::DbPool::Postgres(pg_pool) = &pool else {
        unreachable!("connect_postgres returns a Postgres pool");
    };
    let (port, mut rx) = fake_smtp_relay().await;
    let config = quota_config(Some(port), "operator@kasir.mu");
    let tenant = format!("quota-loop-pg-{}", std::process::id());

    let client = pool.pg_client().await.expect("pg_client");
    client
        .execute(
            "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ($1, 'free', now()::text)",
            &[&tenant],
        )
        .await
        .expect("seed tenant_plans row");
    for i in 1..=2 {
        client
            .execute(
                "INSERT INTO locations (id, tenant_id, name) VALUES ($1, $2, 'Quota Probe')",
                &[&format!("{tenant}-loc{i}"), &tenant],
            )
            .await
            .expect("seed location");
    }
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tokio::spawn(quota_detector_loop_pg(
        pg_pool.clone(),
        config,
        Duration::from_millis(400),
        Duration::from_millis(200),
    ));

    // A shared database may hold other tenants' violations too; drain
    // until our tenant's alert arrives.
    let mut ours = None;
    for _ in 0..512 {
        let mail = recv_mail(&mut rx, "pg quota loop initial cycle").await;
        if mail.contains(&tenant) {
            ours = Some(mail);
            break;
        }
    }
    assert!(ours.is_some(), "pg quota loop alerted for {tenant}");

    // Daily tick inside the cooldown: no repeat for our tenant
    // (other tenants' first-cycle stragglers are drained first).
    while tokio::time::timeout(Duration::from_millis(100), rx.recv())
        .await
        .is_ok()
    {}
    assert_no_mail(&mut rx, "pg quota loop daily tick inside cooldown").await;

    let client = pool.pg_client().await.expect("pg_client");
    let _ = client
        .execute("DELETE FROM locations WHERE tenant_id = $1", &[&tenant])
        .await;
    let _ = client
        .execute("DELETE FROM tenant_plans WHERE tenant_id = $1", &[&tenant])
        .await;
}
