//! `pg::sales` tests.
//!
//! PgError::Validation paths run BEFORE the pool is touched, so a lazily-built
//! pool pointed at an unreachable port is enough to prove the server refuses a
//! payload the local ledger also refuses. The connection-dependent tests use
//! the disposable-Postgres throwaway-database harness from `pg_tests.rs`
//! (`throwaway_test_pool`): each test gets its own freshly-migrated database
//! on the test cluster and drops it afterwards, so claim races and rollback
//! assertions cannot collide with a parallel test process. They are ignored
//! unless the `pg-tests` feature is on, exactly like the `pg_tests.rs` suite,
//! and under that feature a missing database is a failure, never a skip.

use kasirmu_core::{Currency, Money, Refund, RefundLine, Sale, SaleLine, SaleStatus};

use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// A lazily-built pool: nothing connects until `get()`, which the validation
/// paths must never reach.
async fn unreachable_pool() -> Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build")
}

fn idr_money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "IDR".parse::<Currency>().unwrap(),
    }
}

fn sale_with_charges(tip_minor: i64, service_charge_minor: i64) -> Sale {
    let line_id = uuid::Uuid::now_v7().to_string();
    let sale_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Sale {
        id: sale_id.clone(),
        total: idr_money(10_000),
        currency: "IDR".parse::<Currency>().unwrap(),
        line_count: 1,
        status: SaleStatus::Completed,
        payment_method: Some("cash".into()),
        tendered_minor: Some(10_000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: idr_money(10_000),
        tax_total: idr_money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor,
        service_charge_minor,
        version: 1,
        lines: vec![SaleLine {
            id: line_id,
            sale_id,
            sku: "COFFEE".into(),
            qty: 1,
            unit_price: idr_money(10_000),
            line_total: idr_money(10_000),
            line_position: 1,
            tax_amount: idr_money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    }
}

/// NEGATIVE-CHARGE-UNDERCHARGE-01, cloud half. The local ledger refuses a
/// negative tip/service charge outright (`validate_sale_charges`, shared by
/// every settlement door since round 29); the Postgres writer used to accept
/// them and store a total the store had never charged. A signed-off direct
/// client could therefore book an underpaid sale that no local door would
/// produce, and reconciliation would trust it.
#[tokio::test]
async fn a_negative_tip_is_refused_before_the_pool_is_touched() {
    let pool = unreachable_pool().await;
    let sale = sale_with_charges(-500, 0);

    match create_sale(&pool, "tenant-test", &sale).await {
        Err(PgError::Validation(message)) => {
            assert!(
                message.to_lowercase().contains("tip"),
                "the refusal must name the tip, got: {message}"
            );
        }
        Err(other) => panic!("expected a validation refusal, got: {other:?}"),
        Ok(()) => panic!("a negative tip must never be written to the cloud ledger"),
    }
}

/// Same rule, same door: a negative service charge is a discount the cashier
/// never granted.
#[tokio::test]
async fn a_negative_service_charge_is_refused_before_the_pool_is_touched() {
    let pool = unreachable_pool().await;
    let sale = sale_with_charges(0, -300);

    match create_sale(&pool, "tenant-test", &sale).await {
        Err(PgError::Validation(message)) => {
            assert!(
                message.to_lowercase().contains("service"),
                "the refusal must name the service charge, got: {message}"
            );
        }
        Err(other) => panic!("expected a validation refusal, got: {other:?}"),
        Ok(()) => panic!("a negative service charge must never reach the cloud ledger"),
    }
}

fn valid_sale() -> Sale {
    sale_with_charges(0, 0)
}

fn usd_money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "USD".parse::<Currency>().unwrap(),
    }
}

/// A one-line refund against `sale`'s first line, for `total` minor units.
fn refund_for(sale: &Sale, total: i64) -> Refund {
    let refund_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Refund {
        id: refund_id.clone(),
        sale_id: sale.id.clone(),
        total: idr_money(total),
        reason: "damaged".into(),
        note: String::default(),
        processed_by: "staff-1".into(),
        created_at: now.clone(),
        lines: vec![RefundLine {
            id: uuid::Uuid::now_v7().to_string(),
            refund_id,
            sale_line_id: sale.lines[0].id.clone(),
            sku: sale.lines[0].sku.clone(),
            qty: 1,
            unit_price: idr_money(total),
            line_total: idr_money(total),
            created_at: now,
        }],
    }
}

/// Throwaway database on the disposable test cluster, via the shared
/// `pg_tests.rs` harness. `None` only when no database could be created;
/// callers report that without naming a cause they did not observe.
async fn sales_throwaway(prefix: &str) -> Option<(Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    crate::pg::tests::throwaway_test_pool(&url, prefix).await
}

async fn count_rows(pool: &Pool, sql: &str, param: &str) -> i64 {
    pool.get()
        .await
        .expect("client")
        .query_one(sql, &[&param])
        .await
        .expect("count query")
        .get::<_, i64>(0)
}

// ── Pre-pool validation refusals ──────────────────────────────────
//
// Every refusal below must be PgError::Validation from an UNREACHABLE
// pool: if validation ever moved after `pool.get()`, these would surface
// as PgError::Db connection failures instead, and a refused payload would
// have consumed a pooled connection on its way to being refused.

#[tokio::test]
async fn sale_validation_refuses_non_positive_line_qty_before_the_pool() {
    let pool = unreachable_pool().await;
    for qty in [0, -2] {
        let mut sale = valid_sale();
        sale.lines[0].qty = qty;
        assert!(
            matches!(
                create_sale(&pool, "tenant-test", &sale).await,
                Err(PgError::Validation(_))
            ),
            "qty {qty} must be refused as validation, not written or deferred to the DB CHECK"
        );
    }
}

#[tokio::test]
async fn sale_validation_refuses_negative_line_amounts_before_the_pool() {
    let pool = unreachable_pool().await;

    let mut sale = valid_sale();
    sale.lines[0].line_total = idr_money(-1);
    assert!(matches!(
        create_sale(&pool, "tenant-test", &sale).await,
        Err(PgError::Validation(_))
    ));

    let mut sale = valid_sale();
    sale.lines[0].tax_amount = idr_money(-1);
    assert!(matches!(
        create_sale(&pool, "tenant-test", &sale).await,
        Err(PgError::Validation(_))
    ));
}

/// A negative unit price is not a discount: the line total can stay
/// positive while `unit_minor` is stored negative (sale_lines carries
/// no CHECK on it in either engine), so receipts and per-unit reports
/// would read a price no till could charge. The refund materializer
/// already refuses the same shape on its lines; the sale writer must
/// refuse it before the pool. A zero unit price (a free item) stays
/// legal and must get past validation.
#[tokio::test]
async fn sale_validation_refuses_negative_unit_price_before_the_pool() {
    let pool = unreachable_pool().await;

    let mut sale = valid_sale();
    sale.lines[0].unit_price = idr_money(-1);
    match create_sale(&pool, "tenant-test", &sale).await {
        Err(PgError::Validation(message)) => assert!(
            message.contains("unit price"),
            "the refusal must name the unit price, got: {message}"
        ),
        other => panic!("negative unit price must be refused as validation, got: {other:?}"),
    }

    let mut sale = valid_sale();
    sale.lines[0].unit_price = idr_money(0);
    assert!(
        matches!(
            create_sale(&pool, "tenant-test", &sale).await,
            Err(PgError::Db(_))
        ),
        "a zero unit price is a free item and must pass validation"
    );
}

#[tokio::test]
async fn sale_validation_refuses_negative_totals_before_the_pool() {
    let pool = unreachable_pool().await;
    // Each header total is refused on its own: a sale whose lines are
    // well-formed but whose header disagrees with them is still a payload
    // no local door could produce.
    let mutations: [fn(&mut Sale); 3] = [
        |s: &mut Sale| s.total = idr_money(-1),
        |s: &mut Sale| s.subtotal = idr_money(-1),
        |s: &mut Sale| s.tax_total = idr_money(-1),
    ];
    for mutate in mutations {
        let mut sale = valid_sale();
        mutate(&mut sale);
        assert!(matches!(
            create_sale(&pool, "tenant-test", &sale).await,
            Err(PgError::Validation(_))
        ));
    }
}

/// Unlike money must never be relabelled: the PG writer stores ONE
/// currency code on the header and one on each line, taken from
/// `sale.currency` / `line.unit_price.currency`, while the minor units
/// come from six different `Money` values. A payload whose total,
/// subtotal, tax total, or any line amount is denominated in another
/// currency would be stored as if those units were sale-currency units
/// (the refund materializer already refuses the same shape). Every
/// mismatched field must refuse before the pool is touched; a fully
/// matching sale must get past validation.
#[tokio::test]
async fn sale_validation_refuses_currency_mismatch_before_the_pool() {
    let pool = unreachable_pool().await;
    type CurrencyMutation = (&'static str, fn(&mut Sale));
    let mutations: [CurrencyMutation; 6] = [
        ("total", |s: &mut Sale| s.total = usd_money(10_000)),
        ("subtotal", |s: &mut Sale| s.subtotal = usd_money(10_000)),
        ("tax_total", |s: &mut Sale| s.tax_total = usd_money(0)),
        ("unit_price", |s: &mut Sale| {
            s.lines[0].unit_price = usd_money(10_000)
        }),
        ("line_total", |s: &mut Sale| {
            s.lines[0].line_total = usd_money(10_000)
        }),
        ("tax_amount", |s: &mut Sale| {
            s.lines[0].tax_amount = usd_money(0)
        }),
    ];
    for (field, mutate) in mutations {
        let mut sale = valid_sale();
        mutate(&mut sale);
        match create_sale(&pool, "tenant-test", &sale).await {
            Err(PgError::Validation(message)) => assert!(
                message.contains("currency"),
                "{field} mismatch must name the currency, got: {message}"
            ),
            other => panic!("{field} currency mismatch must be refused, got: {other:?}"),
        }
    }
    // The matching-currency sale passes validation and fails only on
    // the unreachable pool.
    assert!(matches!(
        create_sale(&pool, "tenant-test", &valid_sale()).await,
        Err(PgError::Db(_))
    ));
}

#[tokio::test]
async fn sale_validation_refuses_negative_tendered_before_the_pool() {
    let pool = unreachable_pool().await;
    let mut sale = valid_sale();
    sale.tendered_minor = Some(-10_000);
    assert!(matches!(
        create_sale(&pool, "tenant-test", &sale).await,
        Err(PgError::Validation(_))
    ));
    // No tender recorded at all stays legal at this layer: it must get
    // PAST validation and fail on the unreachable pool instead.
    let mut sale = valid_sale();
    sale.tendered_minor = None;
    assert!(matches!(
        create_sale(&pool, "tenant-test", &sale).await,
        Err(PgError::Db(_))
    ));
}

// ── Idempotency claim / release / unguarded ───────────────────────

/// The slot lifecycle the REST door depends on: first claim holds, a
/// retry replays the ORIGINAL sale id (never its own), another tenant's
/// identical key is a different slot, a release narrowed to the wrong
/// sale id cannot evict the holder, and a correct release frees the key
/// for a genuinely new attempt.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_idempotency_claim_replay_release_cycle() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_claim").await else {
        eprintln!("PG sales claim test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-claim-{}", uuid::Uuid::now_v7());
    let key = "checkout-attempt-1";

    assert_eq!(
        claim_sale_idempotency(&pool, &tenant, key, "sale-original")
            .await
            .expect("first claim"),
        SaleClaim::Held
    );
    assert_eq!(
        claim_sale_idempotency(&pool, &tenant, key, "sale-retry")
            .await
            .expect("retry claim"),
        SaleClaim::Replay("sale-original".into()),
        "a retry must resolve to the original sale, not the id it supplied"
    );
    // Same key, different tenant: an independent slot.
    assert_eq!(
        claim_sale_idempotency(&pool, "t-other", key, "sale-other-tenant")
            .await
            .expect("other tenant claim"),
        SaleClaim::Held
    );

    // Release narrowed to a sale id that does not hold the slot: no-op.
    release_sale_idempotency(&pool, &tenant, key, "sale-retry")
        .await
        .expect("release with wrong sale id");
    assert_eq!(
        claim_sale_idempotency(&pool, &tenant, key, "sale-retry")
            .await
            .expect("claim after wrong release"),
        SaleClaim::Replay("sale-original".into()),
        "a release naming another sale must never evict the holder"
    );

    // The holder's own release frees the key.
    release_sale_idempotency(&pool, &tenant, key, "sale-original")
        .await
        .expect("holder release");
    assert_eq!(
        claim_sale_idempotency(&pool, &tenant, key, "sale-second-attempt")
            .await
            .expect("claim after release"),
        SaleClaim::Held
    );
    // Releasing a slot that does not exist is a quiet no-op, not an error:
    // the failure path that calls release must not mask the original error.
    release_sale_idempotency(&pool, &tenant, "never-claimed", "sale-x")
        .await
        .expect("release of absent slot");

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Two submits racing on one key: exactly one holds, the loser replays
/// the winner's sale id, and neither sees a unique-violation error. This
/// is the property that lets the REST door answer one 201 and one 200
/// with the same receipt instead of double-booking the sale.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_idempotency_concurrent_claims_have_one_holder() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_race").await else {
        eprintln!("PG sales claim race test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-race-{}", uuid::Uuid::now_v7());
    let key = "raced-key";

    let (a, b) = tokio::join!(
        claim_sale_idempotency(&pool, &tenant, key, "sale-a"),
        claim_sale_idempotency(&pool, &tenant, key, "sale-b"),
    );
    let a = a.expect("claim a must not error");
    let b = b.expect("claim b must not error");
    let (winner, loser) = match (&a, &b) {
        (SaleClaim::Held, SaleClaim::Replay(id)) => ("sale-a", id.clone()),
        (SaleClaim::Replay(id), SaleClaim::Held) => ("sale-b", id.clone()),
        other => panic!("exactly one claim must hold, got {other:?}"),
    };
    assert_eq!(loser, winner, "the loser must replay the winner's sale id");
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sale_idempotency WHERE tenant_id = $1",
            &tenant
        )
        .await,
        1,
        "one slot row, however the race landed"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Unguarded sales are bookkeeping with a NULL key: any number coexist
/// for one tenant (NULLs never conflict in the unique index), and none
/// of them blocks or resolves a later keyed claim.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_unguarded_records_never_block_a_claim() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_unguarded").await else {
        eprintln!("PG sales unguarded test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-unguarded-{}", uuid::Uuid::now_v7());

    record_unguarded_sale(&pool, &tenant, "sale-unguarded-1")
        .await
        .expect("first unguarded record");
    record_unguarded_sale(&pool, &tenant, "sale-unguarded-2")
        .await
        .expect("second unguarded record must not conflict with the first");
    record_unguarded_sale(&pool, &tenant, "sale-unguarded-1")
        .await
        .expect("even the same sale recorded twice stays legal bookkeeping");

    assert_eq!(
        claim_sale_idempotency(&pool, &tenant, "real-key", "sale-guarded")
            .await
            .expect("keyed claim after unguarded records"),
        SaleClaim::Held,
        "NULL-key rows must never resolve or block a keyed claim"
    );
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sale_idempotency WHERE tenant_id = $1 AND key IS NULL",
            &tenant
        )
        .await,
        3
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Refund materialization ────────────────────────────────────────

/// The refund insert lands header + every line inside the caller's
/// transaction, stamps the caller's tenant (never one read back from
/// the sale row), and stores the canonical header currency on lines.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_refund_materializes_header_and_lines() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_refund").await else {
        eprintln!("PG sales refund test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-refund-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let mut refund = refund_for(&sale, 4_000);
    refund.lines.push(RefundLine {
        id: uuid::Uuid::now_v7().to_string(),
        refund_id: refund.id.clone(),
        sale_line_id: sale.lines[0].id.clone(),
        sku: sale.lines[0].sku.clone(),
        qty: 2,
        unit_price: idr_money(1_500),
        line_total: idr_money(3_000),
        created_at: refund.created_at.clone(),
    });

    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    materialize_refund_tx(&tx, &tenant, &refund)
        .await
        .expect("materialize refund");
    // Caller owns the commit: nothing is visible to another connection
    // until it lands.
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refunds WHERE id = $1",
            &refund.id
        )
        .await,
        0,
        "an uncommitted refund must not be visible outside the caller's transaction"
    );
    tx.commit().await.expect("commit");

    let client = pool.get().await.expect("client");
    let header = client
        .query_one(
            "SELECT sale_id, total_minor, currency, tenant_id FROM refunds WHERE id = $1",
            &[&refund.id],
        )
        .await
        .expect("refund header row");
    assert_eq!(header.get::<_, String>(0), sale.id);
    assert_eq!(header.get::<_, i64>(1), 4_000);
    assert_eq!(header.get::<_, String>(2), "IDR");
    assert_eq!(header.get::<_, String>(3), tenant);
    let lines = client
        .query(
            "SELECT qty, unit_minor, line_minor, currency FROM refund_lines \
              WHERE refund_id = $1 ORDER BY qty",
            &[&refund.id],
        )
        .await
        .expect("refund lines");
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0].get::<_, i64>(2), 4_000);
    assert_eq!(lines[1].get::<_, i64>(0), 2);
    assert_eq!(lines[1].get::<_, i64>(2), 3_000);
    assert!(lines.iter().all(|r| r.get::<_, String>(3) == "IDR"));

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// ADR-79 D-C: a refund arriving before its sale fails with the FK
/// error and writes nothing — that failure IS the retryable signal, so
/// it must not be pre-checked into a different error or swallowed.
/// Once the sale materializes, the identical refund succeeds.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_refund_before_sale_fails_and_writes_nothing() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_refund_fk").await else {
        eprintln!("PG sales refund FK test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-refund-fk-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    let refund = refund_for(&sale, 10_000);

    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    assert!(
        matches!(
            materialize_refund_tx(&tx, &tenant, &refund).await,
            Err(PgError::Db(_))
        ),
        "refund-before-sale must surface as a DB (FK) error the drain can retry"
    );
    tx.rollback().await.expect("rollback");
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refunds WHERE id = $1",
            &refund.id
        )
        .await,
        0
    );

    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");
    let tx = client.transaction().await.expect("tx");
    materialize_refund_tx(&tx, &tenant, &refund)
        .await
        .expect("the same refund succeeds once its sale exists");
    tx.commit().await.expect("commit");
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refunds WHERE id = $1",
            &refund.id
        )
        .await,
        1
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Every refund refusal is PgError::Validation, writes nothing, and —
/// because validation runs before any SQL — leaves the caller's
/// transaction usable for the next item in the batch.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_refund_validation_refusals_write_nothing() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_refund_val").await else {
        eprintln!("PG sales refund validation test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-refund-val-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let cases: Vec<(&str, Refund)> = {
        let mut negative_total = refund_for(&sale, 10_000);
        negative_total.total = idr_money(-1);
        let mut zero_qty = refund_for(&sale, 10_000);
        zero_qty.lines[0].qty = 0;
        let mut negative_unit = refund_for(&sale, 10_000);
        negative_unit.lines[0].unit_price = idr_money(-1);
        let mut negative_line_total = refund_for(&sale, 10_000);
        negative_line_total.lines[0].line_total = idr_money(-1);
        let mut unit_currency_mismatch = refund_for(&sale, 10_000);
        unit_currency_mismatch.lines[0].unit_price = usd_money(10_000);
        let mut total_currency_mismatch = refund_for(&sale, 10_000);
        total_currency_mismatch.lines[0].line_total = usd_money(10_000);
        // MONEY-BOUNDS parity: the SQLite refund door caps the header
        // total and both line amounts at MAX_MINOR_UNITS
        // (crates/kasirmu-core/src/db/refunds.rs), because a crafted
        // i64::MAX refund poisons every aggregate that nets it. The PG
        // materializer checked only the sign, so the same payload the
        // local ledger refuses was written to the cloud ledger verbatim
        // (BIGINT happily stores it). Each figure is refused on its own.
        let over = foundation::money::MAX_MINOR_UNITS + 1;
        let mut over_ceiling_total = refund_for(&sale, 10_000);
        over_ceiling_total.total = idr_money(over);
        let mut over_ceiling_unit = refund_for(&sale, 10_000);
        over_ceiling_unit.lines[0].unit_price = idr_money(i64::MAX);
        let mut over_ceiling_line_total = refund_for(&sale, 10_000);
        over_ceiling_line_total.lines[0].line_total = idr_money(over);
        vec![
            ("negative total", negative_total),
            ("zero qty", zero_qty),
            ("negative unit price", negative_unit),
            ("negative line total", negative_line_total),
            ("unit currency mismatch", unit_currency_mismatch),
            ("line-total currency mismatch", total_currency_mismatch),
            ("over-ceiling total", over_ceiling_total),
            ("over-ceiling unit price", over_ceiling_unit),
            ("over-ceiling line total", over_ceiling_line_total),
        ]
    };

    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    for (name, refund) in &cases {
        assert!(
            matches!(
                materialize_refund_tx(&tx, &tenant, refund).await,
                Err(PgError::Validation(_))
            ),
            "{name} must be refused as validation"
        );
    }
    // The same transaction still accepts a well-formed refund: a
    // validation refusal never poisoned it.
    let good = refund_for(&sale, 10_000);
    materialize_refund_tx(&tx, &tenant, &good)
        .await
        .expect("valid refund in the same transaction after refusals");
    tx.commit().await.expect("commit");

    for (name, refund) in &cases {
        assert_eq!(
            count_rows(
                &pool,
                "SELECT COUNT(*) FROM refunds WHERE id = $1",
                &refund.id
            )
            .await,
            0,
            "{name}: a refused refund must write no header"
        );
    }
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refunds WHERE id = $1",
            &good.id
        )
        .await,
        1
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A line insert failing mid-refund (duplicate line id) must not leave
/// a header behind — even if the caller commits the aborted
/// transaction, Postgres turns that commit into a rollback.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_refund_line_failure_leaves_no_header() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_refund_atomic").await
    else {
        eprintln!("PG sales refund atomicity test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-refund-atomic-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let mut refund = refund_for(&sale, 10_000);
    let mut duplicate = refund.lines[0].clone();
    duplicate.qty = 2;
    refund.lines.push(duplicate);

    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    assert!(matches!(
        materialize_refund_tx(&tx, &tenant, &refund).await,
        Err(PgError::Db(_))
    ));
    tx.commit().await.expect("commit of aborted tx");
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refunds WHERE id = $1",
            &refund.id
        )
        .await,
        0,
        "a refund whose lines failed must not leave a header for reports to net"
    );
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refund_lines WHERE refund_id = $1",
            &refund.id
        )
        .await,
        0
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Sale materialization transaction semantics ────────────────────

/// The drain contract: `materialize_sale_tx` never commits on its own.
/// Rollback discards header and lines together; a validation refusal
/// inside the transaction leaves it usable; commit persists both.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_materialize_tx_caller_owns_commit_and_rollback() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_mat_tx").await else {
        eprintln!("PG sales materialize-tx test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-mat-tx-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();

    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    materialize_sale_tx(&tx, &tenant, &sale)
        .await
        .expect("materialize");
    tx.rollback().await.expect("rollback");
    assert_eq!(
        get_sale(&pool, &tenant, &sale.id).await.expect("get_sale"),
        None,
        "a rolled-back materialization must leave no sale"
    );
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = $1",
            &sale.id
        )
        .await,
        0,
        "nor orphan lines"
    );

    let tx = client.transaction().await.expect("tx");
    let mut refused = valid_sale();
    refused.lines[0].qty = 0;
    assert!(matches!(
        materialize_sale_tx(&tx, &tenant, &refused).await,
        Err(PgError::Validation(_))
    ));
    materialize_sale_tx(&tx, &tenant, &sale)
        .await
        .expect("same transaction accepts the valid sale after a refusal");
    tx.commit().await.expect("commit");
    let fetched = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("committed sale exists");
    assert_eq!(fetched.lines.len(), 1);
    assert_eq!(fetched.total.minor_units, 10_000);

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// `create_sale` atomicity at both failure points: a duplicate header
/// id is a DB error that leaves the original untouched, and a line
/// whose tax-rate FK fails rolls the header back with it. An
/// empty-lines sale is legal and round-trips with no lines.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_create_sale_is_atomic_and_empty_lines_roundtrip() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_create_atomic").await
    else {
        eprintln!("PG sales create atomicity test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-create-atomic-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    assert!(matches!(
        create_sale(&pool, &tenant, &sale).await,
        Err(PgError::Db(_))
    ));
    let fetched = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("original sale survives the duplicate attempt");
    assert_eq!(fetched.lines.len(), 1, "no duplicate lines were appended");

    let mut bad_line = valid_sale();
    bad_line.lines[0].tax_rate_id = Some("tax-rate-that-does-not-exist".into());
    assert!(matches!(
        create_sale(&pool, &tenant, &bad_line).await,
        Err(PgError::Db(_))
    ));
    assert_eq!(
        get_sale(&pool, &tenant, &bad_line.id)
            .await
            .expect("get_sale"),
        None,
        "a sale whose line insert failed must not leave a header"
    );

    let mut empty = valid_sale();
    empty.lines.clear();
    empty.line_count = 0;
    empty.total = idr_money(0);
    empty.subtotal = idr_money(0);
    empty.tendered_minor = Some(0);
    create_sale(&pool, &tenant, &empty)
        .await
        .expect("empty-lines sale is legal");
    let fetched = get_sale(&pool, &tenant, &empty.id)
        .await
        .expect("get_sale")
        .expect("empty sale exists");
    assert_eq!(fetched.lines, []);
    assert_eq!(fetched.line_count, 0);

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Stored-row edges on the read / transition paths ───────────────

/// A sale is invisible to another tenant on both the read and the
/// transition path; an unmapped stored status still serves the row
/// (Pending fallback) but refuses transitions; a stored currency that
/// cannot parse fails the read instead of inventing money.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_stored_row_edges_cross_tenant_status_and_currency() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_stored_edges").await else {
        eprintln!("PG sales stored-edges test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-stored-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    assert_eq!(
        get_sale(&pool, "t-intruder", &sale.id)
            .await
            .expect("get_sale"),
        None,
        "another tenant must not read this sale"
    );
    assert!(matches!(
        update_sale_status(&pool, "t-intruder", &sale.id, SaleStatus::Active).await,
        Err(PgError::NotFound)
    ));

    // 'refunded' is storable — the sales CHECK constraint admits it
    // (crates/kasirmu-core/migrations/20260813_init.pg.sql:4291-4292) — but
    // SaleStatus has no such variant,
    // so it is the unmapped stored status this build can actually meet.
    let client = pool.get().await.expect("client");
    client
        .execute(
            "UPDATE sales SET status = 'refunded' WHERE id = $1",
            &[&sale.id],
        )
        .await
        .expect("stamp unmapped status");
    let fetched = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("unmapped status must not cost the whole read");
    assert_eq!(fetched.status, SaleStatus::Pending);
    assert!(
        matches!(
            update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Active).await,
            Err(PgError::Validation(_))
        ),
        "but a transition from an unmapped status is refused, never guessed"
    );

    client
        .execute(
            "UPDATE sales SET status = 'completed', currency = 'ID' WHERE id = $1",
            &[&sale.id],
        )
        .await
        .expect("stamp unparseable currency");
    assert!(
        matches!(
            get_sale(&pool, &tenant, &sale.id).await,
            Err(PgError::Db(_))
        ),
        "a two-letter stored currency cannot parse and must fail the read"
    );
    client
        .execute(
            "UPDATE sales SET currency = 'IDR' WHERE id = $1",
            &[&sale.id],
        )
        .await
        .expect("restore currency");
    client
        .execute(
            "UPDATE sale_lines SET currency = 'ID' WHERE sale_id = $1",
            &[&sale.id],
        )
        .await
        .expect("stamp unparseable line currency");
    assert!(
        matches!(
            get_sale(&pool, &tenant, &sale.id).await,
            Err(PgError::Db(_))
        ),
        "an unparseable LINE currency must fail the read the same way"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The void arm of the state machine and the version bump: Pending →
/// Active → Voided is legal and increments `version` once per
/// transition; Voided is terminal and Completed cannot be voided
/// through this door.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_update_status_void_path_and_version_bumps() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_void").await else {
        eprintln!("PG sales void-path test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-void-{}", uuid::Uuid::now_v7());

    let mut sale = valid_sale();
    sale.status = SaleStatus::Pending;
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");
    let active = update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Active)
        .await
        .expect("pending -> active");
    assert_eq!(active.version, sale.version + 1);
    let voided = update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Voided)
        .await
        .expect("active -> voided");
    assert_eq!(voided.status, SaleStatus::Voided);
    assert_eq!(voided.version, sale.version + 2);
    assert!(matches!(
        update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Active).await,
        Err(PgError::Validation(_))
    ));

    let completed = valid_sale(); // fixture status is Completed
    create_sale(&pool, &tenant, &completed)
        .await
        .expect("create completed sale");
    assert!(matches!(
        update_sale_status(&pool, &tenant, &completed.id, SaleStatus::Voided).await,
        Err(PgError::Validation(_))
    ));
    let fetched = get_sale(&pool, &tenant, &completed.id)
        .await
        .expect("get_sale")
        .expect("completed sale still there");
    assert_eq!(fetched.status, SaleStatus::Completed);
    assert_eq!(
        fetched.version, completed.version,
        "a refused transition must not bump the version"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Storage failure must fail closed on every sale door, never read as
/// an answer: a dead pool is not "no such sale" (`Ok(None)` /
/// `NotFound` would tell a client its receipt never existed), not a
/// held idempotency slot (the caller would write a sale it does not
/// own the key for), and not a successful release or unguarded record
/// (a retry would then resolve to a sale that was never written, or
/// the bookkeeping row would silently never land). Each door must
/// surface `PgError::Db` so the REST layer answers a retryable 5xx.
#[tokio::test]
async fn sale_doors_fail_closed_on_storage_errors() {
    let pool = unreachable_pool().await;

    assert!(
        matches!(
            get_sale(&pool, "tenant-test", "sale-1").await,
            Err(PgError::Db(_))
        ),
        "get_sale on a dead pool must be a storage error, not Ok(None)"
    );
    assert!(
        matches!(
            update_sale_status(&pool, "tenant-test", "sale-1", SaleStatus::Voided).await,
            Err(PgError::Db(_))
        ),
        "update_sale_status on a dead pool must be a storage error, not NotFound"
    );
    assert!(
        matches!(
            claim_sale_idempotency(&pool, "tenant-test", "key-1", "sale-1").await,
            Err(PgError::Db(_))
        ),
        "a claim that never reached storage must not read as Held or Replay"
    );
    assert!(
        matches!(
            release_sale_idempotency(&pool, "tenant-test", "key-1", "sale-1").await,
            Err(PgError::Db(_))
        ),
        "a release that never reached storage must not report success"
    );
    assert!(
        matches!(
            record_unguarded_sale(&pool, "tenant-test", "sale-1").await,
            Err(PgError::Db(_))
        ),
        "an unguarded record that never reached storage must not report success"
    );
}

/// A recipe whose ingredients carry no cost sums to a BOM total of 0,
/// which is "no cost known", not a measured zero: the frozen line cost
/// must stay NULL (exactly as the local writer leaves it) rather than
/// becoming a frozen 0 that COGS reporting would read as a real,
/// fully-margined cost. The product identity still freezes.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_zero_bom_cost_freezes_null_not_zero() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_bom_zero").await else {
        eprintln!("PG sales BOM-zero test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-bom-zero-{}", uuid::Uuid::now_v7());

    // The dish (the valid_sale line's sku) and its ingredient both carry
    // cost_minor = 0: the dish's cost lives in the recipe, and the
    // ingredient has no cost recorded yet.
    crate::pg::create_product(
        &pool,
        &tenant,
        "COFFEE",
        "Coffee",
        idr_money(10_000),
        None,
        None,
        0,
    )
    .await
    .expect("create dish");
    crate::pg::create_product(
        &pool,
        &tenant,
        "BEANS",
        "Beans",
        idr_money(1_000),
        None,
        None,
        0,
    )
    .await
    .expect("create ingredient");
    let client = pool.get().await.expect("client");
    client
        .execute(
            "INSERT INTO product_recipes (id, parent_product_id, ingredient_product_id, quantity_required) \
             SELECT $1, d.id, i.id, 3 FROM products d, products i \
              WHERE d.tenant_id = $2 AND d.sku = 'COFFEE' \
                AND i.tenant_id = $2 AND i.sku = 'BEANS'",
            &[&uuid::Uuid::now_v7().to_string(), &tenant],
        )
        .await
        .expect("recipe row");

    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale");

    let row = client
        .query_one(
            "SELECT cost_minor, product_name FROM sale_lines WHERE sale_id = $1",
            &[&sale.id],
        )
        .await
        .expect("frozen line row");
    assert_eq!(
        row.get::<_, Option<i64>>(0),
        None,
        "a zero BOM total is no cost known and must freeze NULL, not a frozen zero"
    );
    assert_eq!(
        row.get::<_, Option<String>>(1).as_deref(),
        Some("Coffee"),
        "the product identity freezes even when its cost is unknown"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Deeper than a dead pool: when the schema itself is broken (a partial
/// migration, a dropped table), every sale door must still fail closed
/// with `PgError::Db`. A statement error swallowed into `Ok(None)` /
/// `NotFound` would tell a client its receipt never existed; one
/// swallowed into a held claim or a successful release would let a
/// retry resolve to a sale that was never written. Each table is
/// dropped in turn so the failure lands on a different statement of
/// each door, past the pool/transaction setup the dead-pool test covers.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_doors_fail_closed_when_tables_are_missing() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_missing_tbl").await else {
        eprintln!("PG sales missing-table test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-missing-tbl-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale)
        .await
        .expect("create_sale on the intact schema");
    let client = pool.get().await.expect("client");

    // Idempotency doors: the statement, not the pool, is what fails.
    client
        .batch_execute("DROP TABLE sale_idempotency CASCADE")
        .await
        .expect("drop sale_idempotency");
    assert!(matches!(
        claim_sale_idempotency(&pool, &tenant, "key-1", "sale-1").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        release_sale_idempotency(&pool, &tenant, "key-1", "sale-1").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        record_unguarded_sale(&pool, &tenant, "sale-1").await,
        Err(PgError::Db(_))
    ));

    // Refund materializer: header insert against a missing table.
    client
        .batch_execute("DROP TABLE refund_lines CASCADE; DROP TABLE refunds CASCADE")
        .await
        .expect("drop refund tables");
    let refund = refund_for(&sale, 10_000);
    let mut tx_client = pool.get().await.expect("client");
    let tx = tx_client.transaction().await.expect("tx");
    assert!(matches!(
        materialize_refund_tx(&tx, &tenant, &refund).await,
        Err(PgError::Db(_))
    ));
    tx.rollback().await.expect("rollback");

    // Sale lines gone: the read fails on its line query (never Ok(None)
    // for a sale that exists), and a create fails on its line insert
    // with the header rolled back.
    client
        .batch_execute("DROP TABLE sale_lines CASCADE")
        .await
        .expect("drop sale_lines");
    assert!(matches!(
        get_sale(&pool, &tenant, &sale.id).await,
        Err(PgError::Db(_))
    ));
    let orphan = valid_sale();
    assert!(matches!(
        create_sale(&pool, &tenant, &orphan).await,
        Err(PgError::Db(_))
    ));
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sales WHERE id = $1",
            &orphan.id
        )
        .await,
        0,
        "a create that failed on its lines must not leave a header"
    );

    // Products gone: the batched cost/identity lookup is the failure.
    client
        .batch_execute("DROP TABLE products CASCADE")
        .await
        .expect("drop products");
    let no_lookup = valid_sale();
    assert!(matches!(
        create_sale(&pool, &tenant, &no_lookup).await,
        Err(PgError::Db(_))
    ));
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sales WHERE id = $1",
            &no_lookup.id
        )
        .await,
        0
    );

    // Sales itself gone: read, transition and create all surface Db.
    client
        .batch_execute("DROP TABLE sales CASCADE")
        .await
        .expect("drop sales");
    assert!(matches!(
        get_sale(&pool, &tenant, &sale.id).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        update_sale_status(&pool, &tenant, &sale.id, SaleStatus::Voided).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        create_sale(&pool, &tenant, &valid_sale()).await,
        Err(PgError::Db(_))
    ));

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

// ── Foreign-parent child rows (twin of the core sale/refund fixes) ──

/// A sale line whose caller-supplied `sale_id` names a DIFFERENT sale
/// must be filed under its own header in the PG materializer too:
/// filed under the foreign sale it is invisible to this sale's reads
/// and refund bounds, while the foreign sale gains refundable qty it
/// never sold. `Sale::from_cart` stamps lines, but fields are pub.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_line_filed_under_foreign_sale_is_stamped_with_own_header() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_foreign_line").await else {
        eprintln!("PG sales foreign-line test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-foreign-line-{}", uuid::Uuid::now_v7());
    let foreign = valid_sale();
    create_sale(&pool, &tenant, &foreign)
        .await
        .expect("foreign sale");
    let mut sale = valid_sale();
    sale.lines[0].sale_id = foreign.id.clone();
    // Dodge UNIQUE(sale_id, line_position): positions are caller-set too.
    sale.lines[0].line_position += 10;
    create_sale(&pool, &tenant, &sale).await.expect("own sale");

    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = $1",
            &sale.id
        )
        .await,
        1,
        "the line must be filed under its own sale header"
    );
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM sale_lines WHERE sale_id = $1",
            &foreign.id
        )
        .await,
        1,
        "the foreign sale must not gain a line it never sold"
    );
    let fetched = get_sale(&pool, &tenant, &sale.id)
        .await
        .expect("get_sale")
        .expect("own sale exists");
    assert_eq!(fetched.lines.len(), 1, "own sale must read its line back");
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Same class on the refund materializer: a refund line claiming a
/// foreign `refund_id` must be filed under its own refund header, or
/// it escapes every bound that joins refund_lines through refunds.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_refund_line_filed_under_foreign_refund_is_stamped_with_own_header() {
    let Some((pool, db_name, admin_pool)) = sales_throwaway("oz_pgsales_foreign_refund").await
    else {
        eprintln!("PG sales foreign-refund test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("t-foreign-refund-{}", uuid::Uuid::now_v7());
    let sale = valid_sale();
    create_sale(&pool, &tenant, &sale).await.expect("sale");
    let foreign_sale = valid_sale();
    create_sale(&pool, &tenant, &foreign_sale)
        .await
        .expect("foreign sale");
    let foreign_refund = refund_for(&foreign_sale, 1_000);
    let mut client = pool.get().await.expect("client");
    let tx = client.transaction().await.expect("tx");
    materialize_refund_tx(&tx, &tenant, &foreign_refund)
        .await
        .expect("foreign refund");
    tx.commit().await.expect("commit");

    let mut refund = refund_for(&sale, 1_000);
    refund.lines[0].refund_id = foreign_refund.id.clone();
    let tx = client.transaction().await.expect("tx");
    materialize_refund_tx(&tx, &tenant, &refund)
        .await
        .expect("own refund");
    tx.commit().await.expect("commit");

    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refund_lines WHERE refund_id = $1",
            &refund.id
        )
        .await,
        1,
        "the line must be filed under its own refund header"
    );
    assert_eq!(
        count_rows(
            &pool,
            "SELECT COUNT(*) FROM refund_lines WHERE refund_id = $1",
            &foreign_refund.id
        )
        .await,
        1,
        "the foreign refund must not gain a line"
    );
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
