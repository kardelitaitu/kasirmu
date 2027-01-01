//! Tests for the product read path: the stock-fold rule behind the lateral
//! aggregate, and the projection's shape.
//!
//! The pure tests run everywhere. The two tests that need a real catalogue
//! (multiple @stock_summary rows per product; a product with none) are
//! pg-tests-gated: written in @pg_tests.rs, they compile on every machine and
//! are skipped unless the pg-tests feature is on AND a Postgres is reachable.

use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

// -- The stock fold (pure) --------------------------------------------------

/// A product stocked at SEVERAL locations must still be ONE product row, and
/// its @stock_qty must be the SUM across locations - never one location's
/// qty, and never a multiplied row count.
///
/// This is the exact fact a bare LEFT JOIN stock_summary would break: the key
/// is (item_id, location_id) (ADR-18), so three locations are three rows. The
/// lateral aggregate folds them into one row carrying the SUM, and this test
/// pins that the fold's RESULT is what the mapper reports.
#[test]
fn several_stock_summary_rows_fold_into_one_total() {
    // 2 at the store, 3 at the warehouse, 5 in transit.
    let folded = product_stock_qty(ProductStock::LocationRows(2 + 3 + 5));
    assert_eq!(
        folded,
        Some(10),
        "a product stocked at three locations reports the SUM, once"
    );
    // A single location is the degenerate case of the same fold.
    assert_eq!(product_stock_qty(ProductStock::LocationRows(7)), Some(7));
    // Zero is a REAL answer once a location row exists: an empty shelf is not
    // "unknown stock", and must not degrade to NULL.
    assert_eq!(
        product_stock_qty(ProductStock::LocationRows(0)),
        Some(0),
        "a location row with qty 0 is zero stock, not unknown stock"
    );
}

/// A product with NO @stock_summary row must be RETURNED (the lateral
/// aggregate always emits exactly one row, so the outer join has nothing to
/// drop) and must fall back to the legacy @inventory.qty, including its NULL.
#[test]
fn no_stock_summary_rows_falls_back_to_the_inventory_aggregate() {
    assert_eq!(
        product_stock_qty(ProductStock::NoLocationRows(Some(42))),
        Some(42),
        "no location rows -> the legacy inventory aggregate answers, as before"
    );
    assert_eq!(
        product_stock_qty(ProductStock::NoLocationRows(None)),
        None,
        "neither table row -> unknown stock, which serialises as null"
    );
}

// -- The projection (pure) --------------------------------------------------

/// @PRODUCT_SELECT must contain no correlated @stock_summary subquery, and
/// must carry the stock columns the mapper reads.
///
/// This is a guard, not decoration: the debt entry named a per-row scalar
/// subquery inside this constant, and the whole point of the rewrite is that
/// the row's stock arrives from a lateral aggregate instead. A revert to the
/// subquery would still COMPILE and still return correct numbers, so only a
/// test on the SQL text itself can catch it.
#[test]
fn product_select_has_no_correlated_stock_subquery() {
    let projection = PRODUCT_SELECT.to_ascii_lowercase();
    assert!(
        !projection.contains("(select sum(ss.qty)"),
        "the per-row SUM(stock_summary.qty) subquery is back: {PRODUCT_SELECT}"
    );
    assert!(
        projection.contains("left join lateral"),
        "stock must come from the per-row lateral aggregate: {PRODUCT_SELECT}"
    );
    assert!(
        projection.contains("coalesce(sk.ss_qty, i.qty)"),
        "the COALESCE fallback to inventory.qty must survive: {PRODUCT_SELECT}"
    );
    assert!(
        projection.contains("sk.ss_has_rows as stock_has_location_rows"),
        "the mapper reads stock_has_location_rows to pick the winner: {PRODUCT_SELECT}"
    );
}

/// The aggregate must be evaluated PER PRODUCT, never for the whole table:
/// exactly one @stock_summary read and no unscoped GROUP BY over it.
///
/// A grouped LEFT JOIN (SELECT item_id, SUM(qty) ... GROUP BY item_id) is
/// correct but makes every page cost a full aggregate over every tenant's
/// rows; it is the shape this projection deliberately replaces.
#[test]
fn stock_aggregate_is_scoped_to_the_current_row() {
    let projection = PRODUCT_SELECT.to_ascii_lowercase();
    assert_eq!(
        projection.matches("from stock_summary").count(),
        1,
        "exactly one stock_summary read: {PRODUCT_SELECT}"
    );
    assert!(
        projection.contains("where ss.item_id = p.id"),
        "the aggregate must be keyed to the CURRENT row: {PRODUCT_SELECT}"
    );
    assert!(
        !projection.contains("group by"),
        "no unscoped GROUP BY: {PRODUCT_SELECT}"
    );
}

// -- PG behaviour: missing hashes, images, create/adjust refusals ----------
//
// These run on a throwaway database (full PG_INIT schema) via the pg
// suite's harness, exactly like pg_tests.rs: ignored unless the pg-tests
// feature is on, and a hard panic under that feature when no throwaway
// database can be created, so an enabled run can never pass by skipping.

async fn throwaway_or_skip(
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let pool = crate::pg::tests::throwaway_test_pool(&url, prefix).await;
    if pool.is_none() {
        eprintln!("PG products test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    pool
}

fn usd(minor_units: i64) -> Money {
    Money {
        minor_units,
        currency: "USD".parse().unwrap(),
    }
}

/// Validation runs BEFORE the pool is touched, so a pool that can never
/// connect is the fixture: if a refusal regressed into a database call,
/// the answer would be `Db`, not `Validation`, and this test would fail.
#[tokio::test]
async fn create_product_refuses_invalid_input_before_touching_the_pool() {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .unwrap();
    let pool = deadpool_postgres::Pool::builder(deadpool_postgres::Manager::new(
        config,
        tokio_postgres::NoTls,
    ))
    .max_size(1)
    .build()
    .unwrap();
    let long_sku = "S".repeat(51);
    let long_name = "N".repeat(256);
    let cases: [(&str, &str, i64, i64); 6] = [
        ("   ", "Widget", 100, 0),
        (long_sku.as_str(), "Widget", 100, 0),
        ("SKU-1", "   ", 100, 0),
        ("SKU-1", long_name.as_str(), 100, 0),
        ("SKU-1", "Widget", -1, 0),
        ("SKU-1", "Widget", 100, -1),
    ];
    for (sku, name, price, stock) in cases {
        let err = create_product(&pool, "tenant-a", sku, name, usd(price), None, None, stock)
            .await
            .expect_err("invalid input must be refused");
        assert!(
            matches!(err, PgError::Validation(_)),
            "sku={sku:?} name_len={} price={price} stock={stock}: expected Validation, got {err:?}",
            name.len()
        );
    }
    // MONEY-BOUNDS parity: the SQLite branch refuses a price above
    // MAX_MINOR_UNITS before it reaches the store, because a crafted
    // catalogue price at i64::MAX poisons every later qty multiplication
    // and report. The cloud branch serves the same POST route, so it must
    // refuse the same prices BEFORE the pool: against this dead pool a
    // missing ceiling answers Db, not Validation.
    for price in [foundation::money::MAX_MINOR_UNITS + 1, i64::MAX] {
        let err = create_product(
            &pool,
            "tenant-a",
            "SKU-1",
            "Widget",
            usd(price),
            None,
            None,
            0,
        )
        .await
        .expect_err("a price above the ceiling must be refused");
        assert!(
            matches!(&err, PgError::Validation(detail) if detail.contains("exceeds the maximum")),
            "price={price}: expected ceiling Validation, got {err:?}"
        );
    }
    // The ceiling itself is legitimate: exactly MAX_MINOR_UNITS passes
    // validation and only then fails on the dead pool.
    let err = create_product(
        &pool,
        "tenant-a",
        "SKU-1",
        "Widget",
        usd(foundation::money::MAX_MINOR_UNITS),
        None,
        None,
        0,
    )
    .await
    .expect_err("the dead pool must still fail the create");
    assert!(
        matches!(err, PgError::Db(_)),
        "price at the ceiling must pass validation and reach the pool, got {err:?}"
    );
}

/// `list_missing_hashes` is a TENANT-scoped set difference over ACTIVE
/// refs only: a hash another tenant holds, and a hash this tenant holds
/// at refcount 0, are both still missing for this tenant. Dropping the
/// tenant filter or the `refcount > 0` predicate each flip one arm.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_missing_hashes_is_tenant_scoped_and_refcount_aware() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_missing").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        for (tenant, hash, refcount) in [
            ("tenant-a", "hash-present", 2i64),
            ("tenant-a", "hash-zero", 0),
            ("tenant-a", "hash-also-present", 1),
            ("tenant-b", "hash-other-only", 5),
        ] {
            client
                .execute(
                    "INSERT INTO image_refs (tenant_id, hash, refcount) VALUES ($1, $2, $3)",
                    &[&tenant, &hash, &refcount],
                )
                .await
                .unwrap();
        }
    }
    let candidates: Vec<String> = [
        "hash-present",
        "hash-zero",
        "hash-other-only",
        "hash-absent",
        "hash-also-present",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let missing = list_missing_hashes(&pool, "tenant-a", &candidates)
        .await
        .expect("list_missing_hashes");
    assert_eq!(
        missing,
        vec!["hash-zero", "hash-other-only", "hash-absent"],
        "refcount-0 and other-tenant refs do not make a hash present"
    );
    // The mirror image from tenant-b: its own hash is present, tenant-a's
    // is missing.
    let missing_b = list_missing_hashes(&pool, "tenant-b", &candidates)
        .await
        .expect("list_missing_hashes tenant-b");
    assert_eq!(
        missing_b,
        vec![
            "hash-present",
            "hash-zero",
            "hash-absent",
            "hash-also-present"
        ]
    );
    assert_eq!(
        list_missing_hashes(&pool, "tenant-a", &[])
            .await
            .expect("empty candidates"),
        Vec::<String>::new(),
        "no candidates, nothing missing"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Images attach to the product they belong to, in slot order, on both
/// the single and list reads; a product with no images gets an empty
/// list, not another product's.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_product_images_attach_in_slot_order() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_images").await else {
        return;
    };
    let with_images = create_product(
        &pool,
        "tenant-a",
        "IMG-1",
        "Imaged",
        usd(100),
        None,
        None,
        0,
    )
    .await
    .expect("create imaged product");
    let bare = create_product(&pool, "tenant-a", "IMG-2", "Bare", usd(100), None, None, 0)
        .await
        .expect("create bare product");
    {
        let client = pool.get().await.unwrap();
        // Inserted out of slot order on purpose: ORDER BY slot must win.
        for (product_id, slot, hash, position) in [
            (with_images.product.id.as_str(), 2i64, "hash-b", 1i64),
            (with_images.product.id.as_str(), 1, "hash-a", 0),
            (bare.product.id.as_str(), 1, "hash-other", 0),
        ] {
            client
                .execute(
                    "INSERT INTO product_images (product_id, slot, hash, position) \
                     VALUES ($1, $2, $3, $4)",
                    &[&product_id, &slot, &hash, &position],
                )
                .await
                .unwrap();
        }
    }
    let fetched = get_product(&pool, "tenant-a", "IMG-1")
        .await
        .expect("get_product")
        .expect("product exists");
    let got: Vec<(i32, &str, i32)> = fetched
        .images
        .iter()
        .map(|i| (i.slot, i.hash.as_str(), i.position))
        .collect();
    assert_eq!(got, vec![(1, "hash-a", 0), (2, "hash-b", 1)]);

    let listed = list_products(&pool, "tenant-a").await.expect("list");
    let listed_bare = listed
        .iter()
        .find(|p| p.product.sku.as_str() == "IMG-2")
        .expect("bare product listed");
    assert_eq!(listed_bare.images.len(), 1);
    assert_eq!(listed_bare.images[0].hash, "hash-other");
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Create writes the ledger trio only for positive initial stock, trims
/// sku/name, conflicts on a same-tenant duplicate SKU (but not another
/// tenant's), and refuses an unknown category as Validation, leaving no
/// row behind.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_product_conflict_fk_and_tenant_scope() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_create").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO categories (id, name) VALUES ('cat-1', 'Drinks')",
                &[],
            )
            .await
            .unwrap();
    }
    let created = create_product(
        &pool,
        "tenant-a",
        "  SKU-1  ",
        "  Espresso  ",
        usd(250),
        Some("cat-1"),
        Some(" 12345 "),
        7,
    )
    .await
    .expect("create_product");
    assert_eq!(created.product.sku.as_str(), "SKU-1");
    assert_eq!(created.product.name, "Espresso");
    assert_eq!(created.stock_qty, Some(7));
    assert_eq!(
        created.product.barcode.as_ref().map(|b| b.as_str()),
        Some("12345")
    );
    let fetched = get_product(&pool, "tenant-a", "SKU-1")
        .await
        .unwrap()
        .expect("created product readable");
    assert_eq!(fetched.category_name.as_deref(), Some("Drinks"));
    assert_eq!(fetched.stock_qty, Some(7));

    // Ledger: inventory + one initial-stock movement + stock_summary.
    {
        let client = pool.get().await.unwrap();
        let inv: i64 = client
            .query_one(
                "SELECT qty FROM inventory WHERE product_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(inv, 7);
        let movements: Vec<(i64, Option<String>)> = client
            .query(
                "SELECT delta, reason FROM stock_movements WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        assert_eq!(movements, vec![(7, Some("initial-stock".to_string()))]);
        let summary: i64 = client
            .query_one(
                "SELECT SUM(qty)::bigint FROM stock_summary WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(summary, 7);
    }

    // Same SKU, same tenant: conflict. Same SKU, other tenant: fine.
    assert!(matches!(
        create_product(&pool, "tenant-a", "SKU-1", "Dupe", usd(1), None, None, 0).await,
        Err(PgError::Conflict)
    ));
    create_product(
        &pool,
        "tenant-b",
        "SKU-1",
        "Other Tenant",
        usd(1),
        None,
        None,
        0,
    )
    .await
    .expect("another tenant may reuse the SKU");

    // Unknown category: a stale form value, so Validation, and no row.
    assert!(matches!(
        create_product(
            &pool,
            "tenant-a",
            "SKU-2",
            "Orphan",
            usd(1),
            Some("cat-missing"),
            None,
            0
        )
        .await,
        Err(PgError::Validation(_))
    ));
    assert!(
        get_product(&pool, "tenant-a", "SKU-2")
            .await
            .unwrap()
            .is_none(),
        "a refused create must leave no product row"
    );

    // Zero initial stock: no ledger rows, stock unknown (None), not 0.
    let zero = create_product(&pool, "tenant-a", "SKU-3", "Zero", usd(1), None, None, 0)
        .await
        .expect("zero-stock create");
    assert_eq!(zero.stock_qty, None);
    {
        let client = pool.get().await.unwrap();
        let inv_rows: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM inventory WHERE product_id = $1",
                &[&zero.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(inv_rows, 0, "zero initial stock writes no inventory row");
    }
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Stock adjustments refuse to go negative or overflow, refuse another
/// tenant's SKU as NotFound, and a refused adjustment writes no ledger
/// movement and changes no quantity.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_adjust_stock_refusals_leave_the_ledger_untouched() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_adjust").await else {
        return;
    };
    let created = create_product(
        &pool,
        "tenant-a",
        "ADJ-1",
        "Adjustable",
        usd(1),
        None,
        None,
        5,
    )
    .await
    .expect("create");
    let adj = adjust_stock(&pool, "tenant-a", "ADJ-1", -5)
        .await
        .expect("adjust to zero");
    assert_eq!((adj.previous_qty, adj.new_qty), (5, 0));

    assert!(matches!(
        adjust_stock(&pool, "tenant-a", "ADJ-1", -1).await,
        Err(PgError::Validation(_))
    ));
    let adj = adjust_stock(&pool, "tenant-a", "ADJ-1", 5)
        .await
        .expect("adjust back up");
    assert_eq!((adj.previous_qty, adj.new_qty), (0, 5));
    assert!(
        matches!(
            adjust_stock(&pool, "tenant-a", "ADJ-1", i64::MAX).await,
            Err(PgError::Validation(_))
        ),
        "an overflowing adjustment is refused, not wrapped"
    );
    // Tenant scope and absence are both NotFound.
    assert!(matches!(
        adjust_stock(&pool, "tenant-b", "ADJ-1", 1).await,
        Err(PgError::NotFound)
    ));
    assert!(matches!(
        adjust_stock(&pool, "tenant-a", "ADJ-MISSING", 1).await,
        Err(PgError::NotFound)
    ));

    // Only the three accepted movements exist (initial + two adjusts);
    // the refusals wrote nothing and the quantity is still 5.
    {
        let client = pool.get().await.unwrap();
        let count: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM stock_movements WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(count, 3, "refused adjustments must not write movements");
    }
    let fetched = get_product(&pool, "tenant-a", "ADJ-1")
        .await
        .unwrap()
        .expect("product");
    assert_eq!(fetched.stock_qty, Some(5));

    // A product with no inventory row adjusts from a previous qty of 0.
    create_product(
        &pool,
        "tenant-a",
        "ADJ-2",
        "No Inventory",
        usd(1),
        None,
        None,
        0,
    )
    .await
    .expect("create no-inventory");
    let adj = adjust_stock(&pool, "tenant-a", "ADJ-2", 3)
        .await
        .expect("adjust from nothing");
    assert_eq!((adj.previous_qty, adj.new_qty), (0, 3));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Multi-location conservation, the PG twin of the SQLite dispatch
/// (LEGACY-STOCK-ADJUST-DOUBLE-COUNTS-LOCATIONS-01, closed for SQLite
/// 2026-12-28): a location-less adjustment must move ONLY the canonical
/// default location's row and report the cross-location total. Stamping
/// the aggregate over the default row double-counts every unit held
/// elsewhere (5 default + 45 branch, +1 -> read 96, phantom sellable),
/// and a draw beyond the default row but within the total must refuse
/// exactly as the SQLite canonical writer refuses it, writing nothing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_adjust_stock_multi_location_conserves_total_and_refuses_beyond_default() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_adjust_multi").await else {
        return;
    };
    let created = create_product(&pool, "tenant-a", "ML-1", "Multi", usd(1), None, None, 0)
        .await
        .expect("create");
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO inventory (product_id, qty) VALUES ($1, 50)",
                &[&created.product.id],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO inventory_locations (id, name) VALUES ($1, 'Default'), \
                 ('loc-b', 'Branch') ON CONFLICT (id) DO NOTHING",
                &[&CANONICAL_DEFAULT_LOCATION_UUID],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO stock_summary (item_id, location_id, qty) \
                 VALUES ($1, $2, 5), ($1, 'loc-b', 45)",
                &[&created.product.id, &CANONICAL_DEFAULT_LOCATION_UUID],
            )
            .await
            .unwrap();
    }

    // +1 lands on the default row only: total 50 -> 51, never 96.
    let adj = adjust_stock(&pool, "tenant-a", "ML-1", 1)
        .await
        .expect("adjust +1");
    assert_eq!((adj.previous_qty, adj.new_qty), (50, 51));
    let fetched = get_product(&pool, "tenant-a", "ML-1")
        .await
        .unwrap()
        .expect("product");
    assert_eq!(
        fetched.stock_qty,
        Some(51),
        "the branch units must not be counted twice"
    );
    {
        let client = pool.get().await.unwrap();
        let rows: Vec<(String, i64)> = client
            .query(
                "SELECT location_id, qty FROM stock_summary WHERE item_id = $1 \
                 ORDER BY location_id",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        assert_eq!(
            rows,
            vec![
                (CANONICAL_DEFAULT_LOCATION_UUID.to_string(), 6),
                ("loc-b".to_string(), 45),
            ],
            "only the canonical default row moves"
        );
        let inv: i64 = client
            .query_one(
                "SELECT qty FROM inventory WHERE product_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(inv, 51, "the aggregate is the summary sum");
    }

    // -7 exceeds the default row (6) though the total (51) covers it:
    // refuse, and write no movement.
    assert!(
        matches!(
            adjust_stock(&pool, "tenant-a", "ML-1", -7).await,
            Err(PgError::Validation(_))
        ),
        "a draw beyond the canonical default row must refuse"
    );
    {
        let client = pool.get().await.unwrap();
        let count: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM stock_movements WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(count, 1, "the refused draw wrote no movement");
    }
    let fetched = get_product(&pool, "tenant-a", "ML-1")
        .await
        .unwrap()
        .expect("product after refusal");
    assert_eq!(fetched.stock_qty, Some(51), "refusal changed no quantity");

    // Exactly the default row empties it; the branch stock remains.
    let adj = adjust_stock(&pool, "tenant-a", "ML-1", -6)
        .await
        .expect("adjust -6");
    assert_eq!((adj.previous_qty, adj.new_qty), (51, 45));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The row mapper carries every stored field, degrades an unparseable
/// (whitespace) barcode to None instead of failing the read, and the
/// tenant filter decides whose same-SKU row answers. A stored currency
/// that does not parse is a Db error, never a silently defaulted price.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_get_and_list_are_tenant_scoped_and_map_every_field() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_mapper").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO categories (id, name) VALUES ('cat-9', 'Bakery')",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
                 barcode, track_serial, product_type, cost_minor, version, brand, \
                 rack_location, notes, unit, is_active, popularity_score, image_hash, tenant_id) \
                 VALUES ('p-a', 'MAP-1', 'Zebra Cake', 999, 'IDR', 'cat-9', '   ', 1, \
                 'restaurant', 400, 3, 'BrandCo', 'Aisle 4', 'fragile', 'pcs', 0, 2.5, \
                 'hash-img', 'tenant-a')",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id) \
                 VALUES ('p-b', 'MAP-1', 'Tenant B Cake', 111, 'USD', 'tenant-b'), \
                        ('p-a2', 'MAP-2', 'Apple Tart', 222, 'USD', 'tenant-a'), \
                        ('p-bad', 'MAP-BAD', 'Bad Currency', 1, 'US1', 'tenant-a')",
                &[],
            )
            .await
            .unwrap();
    }
    let fetched = get_product(&pool, "tenant-a", "MAP-1")
        .await
        .expect("get")
        .expect("tenant-a row");
    assert_eq!(fetched.product.name, "Zebra Cake");
    assert_eq!(fetched.product.price.minor_units, 999);
    assert_eq!(fetched.category_name.as_deref(), Some("Bakery"));
    assert_eq!(
        fetched.product.barcode, None,
        "whitespace barcode degrades to None"
    );
    assert!(fetched.product.track_serial);
    assert!(!fetched.product.is_active);
    assert_eq!(fetched.product.cost_minor, 400);
    assert_eq!(fetched.product.version, 3);
    assert_eq!(fetched.product.brand.as_deref(), Some("BrandCo"));
    assert_eq!(fetched.product.rack_location.as_deref(), Some("Aisle 4"));
    assert_eq!(fetched.product.notes.as_deref(), Some("fragile"));
    assert_eq!(fetched.product.unit.as_deref(), Some("pcs"));
    assert_eq!(fetched.product.image_hash.as_deref(), Some("hash-img"));
    assert_eq!(fetched.popularity_score, 2.5);

    let other = get_product(&pool, "tenant-b", "MAP-1")
        .await
        .expect("get tenant-b")
        .expect("tenant-b row");
    assert_eq!(other.product.name, "Tenant B Cake");
    assert!(
        get_product(&pool, "tenant-c", "MAP-1")
            .await
            .unwrap()
            .is_none(),
        "a third tenant sees neither row"
    );
    assert!(
        matches!(
            get_product(&pool, "tenant-a", "MAP-BAD").await,
            Err(PgError::Db(_))
        ),
        "an unparseable stored currency must fail the read, not default"
    );

    // List: tenant-a only, ordered by (name, sku) -- Apple before Zebra,
    // and tenant-b's row never appears. (MAP-BAD would fail the mapper,
    // so remove it first: that refusal is pinned above via get.)
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DELETE FROM products WHERE id = 'p-bad'", &[])
            .await
            .unwrap();
    }
    let listed = list_products(&pool, "tenant-a").await.expect("list");
    let names: Vec<&str> = listed.iter().map(|p| p.product.name.as_str()).collect();
    assert_eq!(names, vec!["Apple Tart", "Zebra Cake"]);
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// `image_refs` is a curated RLS table, but the GC's two lookups must see every
/// tenant. The visibility probe is what stands between a FORCE-enforced role and
/// a sweep that deletes a file another tenant still references, so it is pinned
/// on both sides: a superuser connection reads `true`, and a plain role with
/// FORCE RLS reads `false`.
#[tokio::test]
#[cfg_attr(not(feature = "pg-tests"), ignore)]
async fn image_refs_globally_visible_tracks_bypass_and_force() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("image_refs_visible").await else {
        return;
    };
    let role = format!(
        "oz_gc_probe_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.subsec_nanos())
            .unwrap_or(0)
    );

    let admin = admin_pool.get().await.unwrap();
    admin
        .execute(&format!("CREATE ROLE {role} NOLOGIN"), &[])
        .await
        .expect("create probe role");
    // The table lives in the THROWAWAY database; admin_pool is connected
    // to the base database, where image_refs does not exist.
    let schema = pool.get().await.unwrap();
    schema
        .execute("ALTER TABLE image_refs ENABLE ROW LEVEL SECURITY", &[])
        .await
        .expect("enable RLS");
    schema
        .execute("ALTER TABLE image_refs FORCE ROW LEVEL SECURITY", &[])
        .await
        .expect("force RLS");

    let trusted = image_refs_globally_visible(&pool.get().await.unwrap())
        .await
        .expect("probe as superuser");
    assert!(trusted, "a superuser sees the whole table");

    let probe = pool.get().await.unwrap();
    probe
        .execute(&format!("SET ROLE {role}"), &[])
        .await
        .expect("assume the probe role");
    let enforced = image_refs_globally_visible(&probe)
        .await
        .expect("probe as the enforced role");
    probe.execute("RESET ROLE", &[]).await.expect("reset role");

    schema
        .execute("ALTER TABLE image_refs NO FORCE ROW LEVEL SECURITY", &[])
        .await
        .expect("unforce RLS");
    schema
        .execute("ALTER TABLE image_refs DISABLE ROW LEVEL SECURITY", &[])
        .await
        .expect("disable RLS");
    admin
        .execute(&format!("DROP ROLE {role}"), &[])
        .await
        .expect("drop probe role");

    assert!(
        !enforced,
        "a non-bypassing role under FORCE RLS must report itself untrusted: the GC \
         would otherwise delete a file another tenant still references"
    );

    drop(probe);
    drop(schema);
    drop(admin);
    drop(pool);
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// The batched presence probe answers POSITIONALLY: one bool per input
/// hash, in input order, duplicates included, and only for THIS tenant's
/// ACTIVE refs. A refcount-0 row and another tenant's row both answer
/// false, and a present hash past the 10k chunk boundary is still found
/// (the second chunk's placeholders start after the tenant parameter).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_image_refs_present_is_positional_tenant_scoped_and_refcount_aware() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_refs_present").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        for (tenant, hash, refcount) in [
            ("tenant-a", "hash-a", 2i64),
            ("tenant-a", "hash-zero", 0),
            ("tenant-a", "hash-c", 1),
            ("tenant-b", "hash-b-only", 5),
        ] {
            client
                .execute(
                    "INSERT INTO image_refs (tenant_id, hash, refcount) VALUES ($1, $2, $3)",
                    &[&tenant, &hash, &refcount],
                )
                .await
                .unwrap();
        }
    }
    let probe = [
        "hash-c",
        "hash-zero",
        "hash-a",
        "hash-c",
        "hash-b-only",
        "hash-absent",
    ];
    assert_eq!(
        image_refs_present(&pool, "tenant-a", &probe)
            .await
            .expect("image_refs_present tenant-a"),
        vec![true, false, true, true, false, false],
        "order and duplicates preserved; refcount-0 and other-tenant refs are absent"
    );
    assert_eq!(
        image_refs_present(&pool, "tenant-b", &["hash-b-only", "hash-a"])
            .await
            .expect("image_refs_present tenant-b"),
        vec![true, false],
        "the mirror tenant sees its own ref and not tenant-a's"
    );
    assert_eq!(
        image_refs_present(&pool, "tenant-a", &[])
            .await
            .expect("empty probe"),
        Vec::<bool>::new(),
        "no hashes, no answers"
    );

    // Past the chunk boundary: 10_000 absent hashes fill the first chunk,
    // so the one present hash is only reachable if the second chunk is
    // actually queried with correctly offset placeholders.
    let mut long_probe: Vec<String> = (0..10_000).map(|i| format!("absent-{i:05}")).collect();
    long_probe.push("hash-a".to_string());
    let long_refs: Vec<&str> = long_probe.iter().map(String::as_str).collect();
    let answers = image_refs_present(&pool, "tenant-a", &long_refs)
        .await
        .expect("image_refs_present past the chunk boundary");
    assert_eq!(answers.len(), long_probe.len());
    assert!(
        answers[..10_000].iter().all(|present| !present),
        "every absent hash before the boundary answers false"
    );
    assert_eq!(
        answers.last(),
        Some(&true),
        "the present hash in the second chunk is found"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// `product_images.position` is BIGINT in the port schema while
/// `ProductImage` carries i32, and the column has no CHECK bounding it.
/// A drifted value outside i32 must fail the read as a Db error naming
/// the column — never wrap into a plausible display order. (Slot needs
/// no twin test: its CHECK (1..=5) makes the same overflow unreachable.)
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_product_image_position_outside_i32_refuses_the_read() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_img_position").await else {
        return;
    };
    let created = create_product(
        &pool,
        "tenant-a",
        "POS-1",
        "Positioned",
        usd(1),
        None,
        None,
        0,
    )
    .await
    .expect("create product");
    for drifted in [i64::from(i32::MAX) + 1, i64::from(i32::MIN) - 1] {
        {
            let client = pool.get().await.unwrap();
            client
                .execute(
                    "INSERT INTO product_images (product_id, slot, hash, position) \
                     VALUES ($1, 1, 'hash-a', $2) \
                     ON CONFLICT (product_id, slot) DO UPDATE SET position = EXCLUDED.position",
                    &[&created.product.id, &drifted],
                )
                .await
                .unwrap();
        }
        let err = get_product(&pool, "tenant-a", "POS-1")
            .await
            .expect_err("a position outside i32 must refuse, not wrap");
        assert!(
            matches!(&err, PgError::Db(detail) if detail.contains("product_images.position")),
            "position {drifted}: expected Db naming the column, got {err:?}"
        );
    }
    // Back inside i32, the same row reads cleanly with its position intact.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "UPDATE product_images SET position = 7 WHERE product_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap();
    }
    let fetched = get_product(&pool, "tenant-a", "POS-1")
        .await
        .expect("get_product after repair")
        .expect("product exists");
    assert_eq!(fetched.images.len(), 1);
    assert_eq!(fetched.images[0].position, 7);
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// `ref_image` is the setter that STORES a hash later interpolated into
/// `{hash}.webp` paths, and the `bytes` it records is the tenant's quota
/// accounting. Both refusals must land BEFORE the pool is touched, so a
/// pool that can never connect is the fixture: a refusal that regressed
/// into a database call would answer `Db`, not `Validation`. A negative
/// `bytes` accepted here would SUBTRACT from `image_bytes_used`, i.e.
/// mint quota headroom out of a bookkeeping row.
#[tokio::test]
async fn ref_image_refuses_invalid_hash_and_negative_bytes_before_touching_the_pool() {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .unwrap();
    let pool = deadpool_postgres::Pool::builder(deadpool_postgres::Manager::new(
        config,
        tokio_postgres::NoTls,
    ))
    .max_size(1)
    .build()
    .unwrap();
    for hash in [
        "",
        "0123456789abcde",
        "0123456789abcdef0",
        "0123456789ABCDEF",
        "0123456789abcdeg",
        "../0123456789ab",
    ] {
        let err = ref_image(&pool, "tenant-a", hash, 100)
            .await
            .expect_err("a hash outside the hash16 grammar must be refused");
        assert!(
            matches!(err, PgError::Validation(_)),
            "hash={hash:?}: expected Validation, got {err:?}"
        );
    }
    let err = ref_image(&pool, "tenant-a", "0123456789abcdef", -1)
        .await
        .expect_err("negative bytes must be refused, not subtracted from quota");
    assert!(
        matches!(err, PgError::Validation(_)),
        "negative bytes: expected Validation, got {err:?}"
    );
}

/// The image spine lifecycle, end to end on Postgres: a repeat `ref_image`
/// raises the refcount without double-counting quota bytes, existence and
/// byte totals are tenant-scoped and count ACTIVE refs only, and the GC
/// sweep removes exactly the caller's expired zero-refcount rows — never
/// an active row however old, never a fresh zero row, never another
/// tenant's row. The cross-tenant guard then answers from what remains.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_image_spine_lifecycle_refcount_quota_and_gc_boundaries() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_spine").await else {
        return;
    };
    let hash_a = "aaaaaaaaaaaaaaaa";
    let hash_b = "bbbbbbbbbbbbbbbb";
    let hash_c = "cccccccccccccccc";
    let hash_d = "dddddddddddddddd";
    let hash_e = "eeeeeeeeeeeeeeee";
    let hash_f = "ffffffffffffffff";

    // Repeat upload of the same content: one row, refcount 2, bytes once.
    ref_image(&pool, "tenant-a", hash_a, 100).await.unwrap();
    ref_image(&pool, "tenant-a", hash_a, 100).await.unwrap();
    ref_image(&pool, "tenant-a", hash_b, 50).await.unwrap();
    ref_image(&pool, "tenant-b", hash_a, 100).await.unwrap();
    {
        let client = pool.get().await.unwrap();
        let refcount: i64 = client
            .query_one(
                "SELECT refcount FROM image_refs WHERE tenant_id = 'tenant-a' AND hash = $1",
                &[&hash_a],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(refcount, 2, "a repeat ref increments, not duplicates");
        // Zero-refcount rows either side of the grace boundary, an ACTIVE
        // row far past it, and another tenant's expired zero row. The
        // zero rows carry huge bytes so a quota sum that forgot the
        // refcount predicate cannot pass by accident.
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        for (tenant, hash, refcount, bytes, updated_at) in [
            ("tenant-a", hash_c, 0i64, 999i64, "2020-01-01T00:00:00.000Z"),
            ("tenant-a", hash_d, 0, 888, now.as_str()),
            ("tenant-a", hash_e, 1, 7, "2020-01-01T00:00:00.000Z"),
            ("tenant-b", hash_f, 0, 777, "2020-01-01T00:00:00.000Z"),
        ] {
            client
                .execute(
                    "INSERT INTO image_refs (tenant_id, hash, refcount, bytes, updated_at) \
                     VALUES ($1, $2, $3, $4, $5)",
                    &[&tenant, &hash, &refcount, &bytes, &updated_at],
                )
                .await
                .unwrap();
        }
    }

    assert!(image_ref_exists(&pool, "tenant-a", hash_a).await.unwrap());
    assert!(
        !image_ref_exists(&pool, "tenant-b", hash_b).await.unwrap(),
        "another tenant's active ref is not this tenant's"
    );
    assert!(
        !image_ref_exists(&pool, "tenant-a", hash_c).await.unwrap(),
        "a zero-refcount row is not an active reference"
    );
    assert_eq!(
        image_bytes_used(&pool, "tenant-a").await.unwrap(),
        157,
        "100 (once, despite refcount 2) + 50 + 7; zero rows excluded"
    );
    assert_eq!(image_bytes_used(&pool, "tenant-b").await.unwrap(), 100);
    assert_eq!(
        image_bytes_used(&pool, "tenant-c").await.unwrap(),
        0,
        "an unknown tenant uses no bytes, not an error"
    );

    // One day of grace: only tenant-a's expired zero row is swept.
    let swept = gc_images(&pool, "tenant-a", 86_400).await.unwrap();
    assert_eq!(swept, vec![hash_c.to_string()]);
    assert!(
        gc_images(&pool, "tenant-a", 86_400)
            .await
            .unwrap()
            .is_empty(),
        "a second sweep finds nothing new: fresh zero and active rows stay"
    );
    assert_eq!(
        image_bytes_used(&pool, "tenant-a").await.unwrap(),
        157,
        "the sweep removed no active bytes"
    );

    // The sweep list is every tenant still holding rows, distinct, sorted.
    assert_eq!(
        image_ref_tenants(&pool).await.unwrap(),
        vec!["tenant-a".to_string(), "tenant-b".to_string()]
    );
    // IMG-01 guard: shared content stays referenced while ANY tenant holds
    // it; a swept or never-active hash does not.
    assert!(image_hash_still_referenced(&pool, hash_a).await.unwrap());
    assert!(image_hash_still_referenced(&pool, hash_e).await.unwrap());
    assert!(
        !image_hash_still_referenced(&pool, hash_c).await.unwrap(),
        "the swept hash is referenced by nobody"
    );
    assert!(
        !image_hash_still_referenced(&pool, hash_f).await.unwrap(),
        "another tenant's ZERO row is not a live reference"
    );

    // Tenant-b's expired zero row survives tenant-a's sweep and is taken
    // only by its own.
    assert_eq!(
        gc_images(&pool, "tenant-b", 86_400).await.unwrap(),
        vec![hash_f.to_string()]
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Page boundaries the walk test does not reach: an empty catalogue is an
/// empty last page (no cursor, no `has_more`), a zero limit is clamped UP
/// to one rather than serving an empty page that claims more exists, a
/// catalogue that is an EXACT multiple of the page size ends on its last
/// full page, and resuming after the final row is an empty last page.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_page_boundaries_empty_zero_and_exact_multiple() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_page_bounds").await else {
        return;
    };
    let empty = list_products_page(&pool, "tenant-a", None, None)
        .await
        .expect("empty page");
    assert!(empty.products.is_empty());
    assert!(!empty.has_more, "an empty catalogue has no next page");
    assert_eq!(empty.next_after, None);

    for i in 1..=4 {
        create_product(
            &pool,
            "tenant-a",
            &format!("PAGE-{i}"),
            &format!("Product {i}"),
            usd(100),
            None,
            None,
            0,
        )
        .await
        .expect("create page product");
    }

    let zero = list_products_page(&pool, "tenant-a", Some(0), None)
        .await
        .expect("zero-limit page");
    assert_eq!(
        zero.products.len(),
        1,
        "a zero limit clamps to one, never an empty page claiming more"
    );
    assert!(zero.has_more);
    assert_eq!(zero.next_after.as_deref(), Some("PAGE-1"));

    // Exact multiple: 4 products at 2 per page ends on the second FULL
    // page. Deriving has_more from page length would invent a third page.
    let first = list_products_page(&pool, "tenant-a", Some(2), None)
        .await
        .expect("first page");
    assert_eq!(first.products.len(), 2);
    assert!(first.has_more);
    let second = list_products_page(&pool, "tenant-a", Some(2), first.next_after.as_deref())
        .await
        .expect("second page");
    assert_eq!(second.products.len(), 2);
    assert!(
        !second.has_more,
        "an exact multiple ends on its last full page"
    );
    assert_eq!(second.next_after, None);

    // Resuming after the final row: empty, and honestly the last page.
    let past_end = list_products_page(&pool, "tenant-a", Some(2), Some("PAGE-4"))
        .await
        .expect("past-end page");
    assert!(past_end.products.is_empty());
    assert!(!past_end.has_more);
    assert_eq!(past_end.next_after, None);

    // No limit asked: the default page holds the whole small catalogue.
    let defaulted = list_products_page(&pool, "tenant-a", None, None)
        .await
        .expect("default-limit page");
    assert_eq!(defaulted.products.len(), 4);
    assert!(!defaulted.has_more);
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// MSL-45, cloud half: a blank barcode must not occupy the UNIQUE
/// `uq_products_barcode` slot while reading back as absent, and a padded
/// barcode must be stored trimmed so the slot it occupies is the barcode
/// the API reports. The SQLite branch normalises before binding
/// (`normalise_barcode`); the PG branch bound the raw string, so the
/// second blank-barcode product -- in ANY tenant, the index is not
/// tenant-scoped -- conflicted, and `" 12345 "` and `"12345"` held two
/// slots for one barcode.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_product_normalises_blank_and_padded_barcodes() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_barcode").await else {
        return;
    };
    let blank_a = create_product(
        &pool,
        "tenant-a",
        "BC-1",
        "Blank A",
        usd(1),
        None,
        Some("   "),
        0,
    )
    .await
    .expect("first blank barcode");
    assert_eq!(blank_a.product.barcode, None);
    create_product(
        &pool,
        "tenant-b",
        "BC-2",
        "Blank B",
        usd(1),
        None,
        Some("   "),
        0,
    )
    .await
    .expect("a second blank barcode, in another tenant, must not conflict");
    create_product(
        &pool,
        "tenant-a",
        "BC-3",
        "No Barcode",
        usd(1),
        None,
        None,
        0,
    )
    .await
    .expect("a missing barcode alongside blank ones");

    let padded = create_product(
        &pool,
        "tenant-a",
        "BC-4",
        "Padded",
        usd(1),
        None,
        Some(" 12345 "),
        0,
    )
    .await
    .expect("padded barcode");
    assert_eq!(
        padded.product.barcode.as_ref().map(|b| b.as_str()),
        Some("12345")
    );
    // The stored value is the trimmed barcode, so the unpadded form is
    // the SAME slot and conflicts instead of duplicating the barcode.
    assert!(
        matches!(
            create_product(
                &pool,
                "tenant-a",
                "BC-5",
                "Dupe Barcode",
                usd(1),
                None,
                Some("12345"),
                0
            )
            .await,
            Err(PgError::Conflict)
        ),
        "the trimmed barcode occupies the unique slot"
    );
    {
        let client = pool.get().await.unwrap();
        let stored: Vec<(String, Option<String>)> = client
            .query("SELECT sku, barcode FROM products ORDER BY sku", &[])
            .await
            .unwrap()
            .iter()
            .map(|r| (r.get(0), r.get(1)))
            .collect();
        assert_eq!(
            stored,
            vec![
                ("BC-1".to_string(), None),
                ("BC-2".to_string(), None),
                ("BC-3".to_string(), None),
                ("BC-4".to_string(), Some("12345".to_string())),
            ],
            "blank barcodes store NULL and padded barcodes store trimmed"
        );
    }
    let fetched = get_product(&pool, "tenant-a", "BC-4")
        .await
        .unwrap()
        .expect("padded product readable");
    assert_eq!(
        fetched.product.barcode.as_ref().map(|b| b.as_str()),
        Some("12345")
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A storage failure must surface as `Db`, never as a plausible default:
/// an unreachable pool is not an empty catalogue, a missing product, no
/// missing hashes, zero bytes used, or a completed GC sweep. Each of
/// those defaults would be silently wrong in a different direction --
/// most sharply `image_ref_exists` answering false (the tenancy gate
/// would 404 a live image) and `gc_images` answering empty (the sweep
/// would report success while deleting nothing).
#[tokio::test]
async fn product_reads_fail_closed_when_the_pool_is_unreachable() {
    use std::str::FromStr;
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .unwrap();
    let pool = deadpool_postgres::Pool::builder(deadpool_postgres::Manager::new(
        config,
        tokio_postgres::NoTls,
    ))
    .max_size(1)
    .build()
    .unwrap();
    let candidates = vec!["aaaaaaaaaaaaaaaa".to_string()];
    assert!(matches!(
        list_missing_hashes(&pool, "tenant-a", &candidates).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        list_products(&pool, "tenant-a").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        list_products_page(&pool, "tenant-a", None, None).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        get_product(&pool, "tenant-a", "SKU-1").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        adjust_stock(&pool, "tenant-a", "SKU-1", 1).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        ref_image(&pool, "tenant-a", "aaaaaaaaaaaaaaaa", 1).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_ref_exists(&pool, "tenant-a", "aaaaaaaaaaaaaaaa").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_bytes_used(&pool, "tenant-a").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_refs_present(&pool, "tenant-a", &["aaaaaaaaaaaaaaaa"]).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_ref_tenants(&pool).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        gc_images(&pool, "tenant-a", 0).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_hash_still_referenced(&pool, "aaaaaaaaaaaaaaaa").await,
        Err(PgError::Db(_))
    ));
}

/// The same fail-closed rule one layer down: the pool connects but the
/// schema is gone (a half-applied migration, a restored backup missing
/// tables). Every product/image statement must answer `Db` -- including
/// `create_product`, whose insert error is neither a unique nor an FK
/// violation and must not be mislabelled as either -- and the GC
/// visibility probe must error rather than report the table visible.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_product_statements_fail_closed_when_the_schema_is_gone() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_no_schema").await else {
        return;
    };
    create_product(&pool, "tenant-a", "GONE-1", "Doomed", usd(1), None, None, 0)
        .await
        .expect("seed product before dropping tables");
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DROP TABLE product_images CASCADE", &[])
            .await
            .unwrap();
    }
    // Image attachment is part of the read: a catalogue served without
    // its images because the join table vanished would be a silent
    // partial answer, so list/get/page all refuse.
    assert!(matches!(
        list_products(&pool, "tenant-a").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        list_products_page(&pool, "tenant-a", None, None).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        get_product(&pool, "tenant-a", "GONE-1").await,
        Err(PgError::Db(_))
    ));
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DROP TABLE image_refs CASCADE", &[])
            .await
            .unwrap();
    }
    let candidates = vec!["aaaaaaaaaaaaaaaa".to_string()];
    assert!(matches!(
        list_missing_hashes(&pool, "tenant-a", &candidates).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        ref_image(&pool, "tenant-a", "aaaaaaaaaaaaaaaa", 1).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_ref_exists(&pool, "tenant-a", "aaaaaaaaaaaaaaaa").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_bytes_used(&pool, "tenant-a").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_refs_present(&pool, "tenant-a", &["aaaaaaaaaaaaaaaa"]).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_ref_tenants(&pool).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        gc_images(&pool, "tenant-a", 0).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_hash_still_referenced(&pool, "aaaaaaaaaaaaaaaa").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        image_refs_globally_visible(&pool.get().await.unwrap()).await,
        Err(PgError::Db(_))
    ));
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DROP TABLE products CASCADE", &[])
            .await
            .unwrap();
    }
    assert!(matches!(
        list_products(&pool, "tenant-a").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        get_product(&pool, "tenant-a", "GONE-1").await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        adjust_stock(&pool, "tenant-a", "GONE-1", 1).await,
        Err(PgError::Db(_))
    ));
    assert!(matches!(
        create_product(&pool, "tenant-a", "GONE-2", "Doomed", usd(1), None, None, 0).await,
        Err(PgError::Db(_))
    ));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Keyset edges the boundary test does not reach: products sharing one
/// name walk in SKU order without repeating or skipping (the comparison
/// is on the whole `(name, sku)` pair, not the name alone), a cursor
/// whose row vanished mid-walk restarts from the beginning instead of
/// serving an empty page a client would read as a complete catalogue
/// (PAGES-01), and an over-large limit is clamped to
/// `MAX_PRODUCT_PAGE_LIMIT` with `has_more` still telling the truth.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_products_page_same_name_tiebreak_vanished_cursor_and_clamp() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_page_keyset").await else {
        return;
    };
    // Same name, inserted out of SKU order: only the (name, sku) pair
    // orders them, and resuming after the middle one must serve exactly
    // the last -- a name-only comparison would skip or repeat a row.
    for sku in ["SAME-3", "SAME-1", "SAME-2"] {
        create_product(&pool, "tenant-a", sku, "Twin", usd(100), None, None, 0)
            .await
            .expect("create same-name product");
    }
    let first = list_products_page(&pool, "tenant-a", Some(2), None)
        .await
        .expect("first same-name page");
    let skus: Vec<&str> = first
        .products
        .iter()
        .map(|p| p.product.sku.as_str())
        .collect();
    assert_eq!(skus, vec!["SAME-1", "SAME-2"]);
    assert!(first.has_more);
    let second = list_products_page(&pool, "tenant-a", Some(2), first.next_after.as_deref())
        .await
        .expect("second same-name page");
    let skus: Vec<&str> = second
        .products
        .iter()
        .map(|p| p.product.sku.as_str())
        .collect();
    assert_eq!(
        skus,
        vec!["SAME-3"],
        "the tiebreak row is neither skipped nor repeated"
    );
    assert!(!second.has_more);
    assert_eq!(second.next_after, None);

    // A cursor naming no row of this tenant (deleted mid-walk, or
    // another tenant's SKU) restarts the walk; it must never answer an
    // empty page that reads as "catalogue complete".
    let restarted = list_products_page(&pool, "tenant-a", Some(2), Some("SAME-GONE"))
        .await
        .expect("vanished-cursor page");
    let skus: Vec<&str> = restarted
        .products
        .iter()
        .map(|p| p.product.sku.as_str())
        .collect();
    assert_eq!(
        skus,
        vec!["SAME-1", "SAME-2"],
        "a vanished cursor restarts, not truncates"
    );
    assert!(restarted.has_more);

    // Over-large limit: clamped to the ceiling, not obeyed and not
    // refused, and the probe row still reports has_more honestly.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id) \
                 SELECT 'bulk-' || g, 'BULK-' || lpad(g::text, 4, '0'), \
                        'Bulk ' || lpad(g::text, 4, '0'), 100, 'USD', 'tenant-b' \
                 FROM generate_series(1, 502) AS g",
                &[],
            )
            .await
            .unwrap();
    }
    let clamped = list_products_page(&pool, "tenant-b", Some(usize::MAX), None)
        .await
        .expect("over-large-limit page");
    assert_eq!(
        clamped.products.len(),
        MAX_PRODUCT_PAGE_LIMIT,
        "an over-large limit clamps to the ceiling"
    );
    assert!(
        clamped.has_more,
        "rows past the ceiling are reported, not hidden"
    );
    assert_eq!(clamped.next_after.as_deref(), Some("BULK-0500"));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Stock precedence when the two stores DIVERGE, which no earlier test
/// forces: `stock_summary` rows win over the legacy `inventory.qty`
/// aggregate even when the aggregate disagrees, a summary that sums to
/// zero reports `Some(0)` rather than falling back to a stale aggregate,
/// and only with no summary rows at all does the aggregate answer.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_product_stock_summary_wins_over_divergent_inventory_aggregate() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_stock_prec").await else {
        return;
    };
    let created = create_product(
        &pool,
        "tenant-a",
        "PREC-1",
        "Precedence",
        usd(100),
        None,
        None,
        0,
    )
    .await
    .expect("create product");
    {
        let client = pool.get().await.unwrap();
        // Legacy aggregate says 99; two locations say 2 + 3.
        client
            .execute(
                "INSERT INTO inventory (product_id, qty) VALUES ($1, 99)",
                &[&created.product.id],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO inventory_locations (id, name) VALUES ('loc-a', 'A'), ('loc-b', 'B')",
                &[],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO stock_summary (item_id, location_id, qty) \
                 VALUES ($1, 'loc-a', 2), ($1, 'loc-b', 3)",
                &[&created.product.id],
            )
            .await
            .unwrap();
    }
    let fetched = get_product(&pool, "tenant-a", "PREC-1")
        .await
        .expect("get")
        .expect("product exists");
    assert_eq!(
        fetched.stock_qty,
        Some(5),
        "location rows sum and win over the divergent aggregate"
    );

    // Shelves emptied at every location: zero is the answer, the stale
    // aggregate must not resurrect 99 units.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "UPDATE stock_summary SET qty = 0 WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap();
    }
    let fetched = get_product(&pool, "tenant-a", "PREC-1")
        .await
        .expect("get zeroed")
        .expect("product exists");
    assert_eq!(
        fetched.stock_qty,
        Some(0),
        "zeroed locations report zero, not the aggregate"
    );

    // Summary rows gone entirely: only now does the aggregate answer.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "DELETE FROM stock_summary WHERE item_id = $1",
                &[&created.product.id],
            )
            .await
            .unwrap();
    }
    let fetched = get_product(&pool, "tenant-a", "PREC-1")
        .await
        .expect("get fallback")
        .expect("product exists");
    assert_eq!(
        fetched.stock_qty,
        Some(99),
        "no location rows: the aggregate answers"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// Image-spine edges the lifecycle test does not reach: a NEGATIVE grace
/// sweeps every zero-refcount row however fresh (matching the SQLite
/// path) while still never touching an active row, a repeat `ref_image`
/// re-stamps `bytes` so quota follows the latest record rather than
/// summing uploads, and the GC sweep list of an empty spine is empty,
/// not an error.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_image_gc_negative_grace_and_ref_bytes_restamp() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_gc_edges").await else {
        return;
    };
    assert_eq!(
        image_ref_tenants(&pool).await.expect("empty sweep list"),
        Vec::<String>::new(),
        "no rows, no tenants to sweep"
    );

    let hash_a = "aaaaaaaaaaaaaaaa";
    let hash_b = "bbbbbbbbbbbbbbbb";
    // First record 100 bytes, repeat upload re-stamps to 40: quota is
    // the stored record once, never 100 + 40 and never the stale 100.
    ref_image(&pool, "tenant-a", hash_a, 100).await.unwrap();
    ref_image(&pool, "tenant-a", hash_a, 40).await.unwrap();
    assert_eq!(
        image_bytes_used(&pool, "tenant-a").await.unwrap(),
        40,
        "a repeat ref re-stamps bytes instead of accumulating them"
    );

    // A FRESH zero-refcount row: positive grace keeps it, negative
    // grace sweeps it, and the active row survives both.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO image_refs (tenant_id, hash, refcount, bytes) \
                 VALUES ('tenant-a', $1, 0, 999)",
                &[&hash_b],
            )
            .await
            .unwrap();
    }
    assert!(
        gc_images(&pool, "tenant-a", 86_400)
            .await
            .unwrap()
            .is_empty(),
        "positive grace keeps a fresh zero-refcount row"
    );
    assert_eq!(
        gc_images(&pool, "tenant-a", -1).await.unwrap(),
        vec![hash_b.to_string()],
        "negative grace sweeps every zero-refcount row, however fresh"
    );
    assert!(
        image_ref_exists(&pool, "tenant-a", hash_a).await.unwrap(),
        "the active row survives a negative-grace sweep"
    );
    assert_eq!(image_bytes_used(&pool, "tenant-a").await.unwrap(), 40);
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// `list_missing_hashes` preserves the caller's list shape: a missing
/// hash asked twice is reported twice (the desktop pushes per
/// reference, so deduplicating here would under-report), a present hash
/// asked twice is absent from the answer entirely, and a present hash
/// past the 10k chunk boundary is still found -- the second chunk's
/// placeholders start after the tenant parameter, the exact offset
/// whose absence once made every non-empty call fail.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_missing_hashes_preserves_duplicates_and_crosses_chunk_boundary() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_missing_dup").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO image_refs (tenant_id, hash, refcount) \
                 VALUES ('tenant-a', 'hash-present', 1)",
                &[],
            )
            .await
            .unwrap();
    }
    let candidates: Vec<String> = ["hash-absent", "hash-present", "hash-absent", "hash-present"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    assert_eq!(
        list_missing_hashes(&pool, "tenant-a", &candidates)
            .await
            .expect("list_missing_hashes duplicates"),
        vec!["hash-absent", "hash-absent"],
        "missing duplicates are reported per reference; present ones never appear"
    );

    // 10_000 absent hashes fill the first chunk; the present hash and
    // one more absent hash live in the second.
    let mut long_candidates: Vec<String> = (0..10_000).map(|i| format!("absent-{i:05}")).collect();
    long_candidates.push("hash-present".to_string());
    long_candidates.push("absent-tail".to_string());
    let missing = list_missing_hashes(&pool, "tenant-a", &long_candidates)
        .await
        .expect("list_missing_hashes past the chunk boundary");
    assert_eq!(missing.len(), 10_001);
    assert!(
        !missing.iter().any(|h| h == "hash-present"),
        "the present hash in the second chunk is found, not reported missing"
    );
    assert_eq!(missing.last().map(String::as_str), Some("absent-tail"));
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A `Money` whose currency bytes are not UTF-8 (constructible only by
/// hand -- the parser refuses it) must be refused as Validation with
/// no product row left behind, never stored as a garbled currency the
/// read mapper would then fail on forever.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_create_product_refuses_non_utf8_currency_bytes() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_prod_bad_currency").await else {
        return;
    };
    let price = Money {
        minor_units: 100,
        currency: Currency([0xff, 0xff, 0xff]),
    };
    let err = create_product(
        &pool,
        "tenant-a",
        "CUR-1",
        "Bad Currency",
        price,
        None,
        None,
        0,
    )
    .await
    .expect_err("non-UTF8 currency bytes must be refused");
    assert!(
        matches!(&err, PgError::Validation(detail) if detail.contains("currency")),
        "expected currency Validation, got {err:?}"
    );
    assert!(
        get_product(&pool, "tenant-a", "CUR-1")
            .await
            .unwrap()
            .is_none(),
        "a refused create must leave no product row"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
