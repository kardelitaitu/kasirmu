//! Postgres pins for the ADR-87 D2 stock snapshot: same contract
//! as the SQLite arm in `routes::inventory::tests`, proven against
//! a throwaway database. Ignored unless `pg-tests` is on; under
//! that feature a missing database is a failure, never a skip.

use std::collections::HashMap;

use super::*;
use crate::routes::inventory::parse_stock_query;

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn throwaway(prefix: &str) -> Option<(Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    crate::pg::tests::throwaway_test_pool(&url, prefix).await
}

fn query(pairs: &[(&str, &str)]) -> StockQuery {
    let params: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    parse_stock_query(&params).unwrap()
}

/// Seed the same catalogue shape as the SQLite pins, plus a second
/// tenant holding the same sku and a foreign-only sku. The location
/// table is shared (no tenant column), so scoping must ride the
/// product rows.
async fn seed_catalogue(pool: &Pool) {
    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&"org-a"])
        .await
        .unwrap();
    for (id, name, kind, is_active) in [
        ("loc-1-store", "Store", "store", 1i64),
        ("loc-2-warehouse", "Warehouse", "warehouse", 1),
        ("loc-3-old", "Old Depot", "warehouse", 0),
    ] {
        tx.execute(
            "INSERT INTO inventory_locations (id, name, type, is_active) \
             VALUES ($1, $2, $3, $4) ON CONFLICT (id) DO NOTHING",
            &[&id, &name, &kind, &is_active],
        )
        .await
        .unwrap();
    }
    for (tenant, id, sku, name) in [
        ("org-a", "prod-a", "SKU-A", "Alpha"),
        ("org-a", "prod-b", "SKU-B", "Beta"),
        ("org-a", "prod-c", "SKU-C", "Gamma"),
        ("org-a", "prod-d", "SKU-D", "Delta"),
        ("org-b", "prod-b-a", "SKU-A", "Alpha B"),
        ("org-b", "prod-b-z", "SKU-Z", "Zulu B"),
    ] {
        tx.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id) \
             VALUES ($1, $2, $3, 1000, 'IDR', $4)",
            &[&id, &sku, &name, &tenant],
        )
        .await
        .unwrap();
    }
    for (item, location, qty) in [
        ("prod-a", "loc-1-store", 5i64),
        ("prod-a", "loc-2-warehouse", 7),
        ("prod-a", "loc-3-old", 3),
        ("prod-d", "loc-1-store", 0),
        ("prod-b-a", "loc-1-store", 50),
        ("prod-b-z", "loc-1-store", 9),
    ] {
        tx.execute(
            "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) \
             VALUES ($1, $2, $3, '2026-01-02T03:04:05.000Z')",
            &[&item, &location, &qty],
        )
        .await
        .unwrap();
    }
    // Divergent legacy row for SKU-A (must not win) and the
    // legacy-only SKU-B.
    for (item, qty) in [("prod-a", 999i64), ("prod-b", 42)] {
        tx.execute(
            "INSERT INTO inventory (product_id, qty) VALUES ($1, $2)",
            &[&item, &qty],
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_stock_snapshot_matches_sqlite_contract() {
    let Some((pool, db_name, admin_pool)) = throwaway("oz_pgstock_snapshot").await else {
        eprintln!("PG stock snapshot test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    seed_catalogue(&pool).await;

    let page = stock_snapshot_pg(&pool, "org-a", &query(&[]))
        .await
        .unwrap();
    let skus: Vec<&str> = page.stock.iter().map(|e| e.sku.as_str()).collect();
    assert_eq!(skus, ["SKU-A", "SKU-B", "SKU-C", "SKU-D"]);
    assert!(!page.has_more);
    assert!(page.next_after.is_none());
    chrono::DateTime::parse_from_rfc3339(&page.as_of)
        .unwrap_or_else(|_| panic!("as_of must be RFC3339: {}", page.as_of));

    // Multi-location SUM, inactive counted, legacy 999 ignored.
    let a = &page.stock[0];
    assert_eq!(a.stock_qty, Some(15), "5 + 7 + 3 inactive");
    assert_eq!(a.locations.len(), 3);
    assert_eq!(a.locations[0].location_id, "loc-1-store");
    assert_eq!(a.locations[0].location_name, "Store");
    assert_eq!(a.locations[0].location_type, "store");
    assert!(a.locations[0].is_active);
    assert_eq!(a.locations[0].qty, 5);
    assert_eq!(a.locations[0].updated_at, "2026-01-02T03:04:05.000Z");
    assert_eq!(a.locations[2].location_id, "loc-3-old");
    assert!(!a.locations[2].is_active);
    assert_eq!(a.locations[2].qty, 3);

    // Legacy fallback / untracked null / tracked-at-zero.
    assert_eq!(page.stock[1].stock_qty, Some(42));
    assert!(page.stock[1].locations.is_empty());
    assert_eq!(page.stock[2].stock_qty, None);
    assert!(page.stock[2].locations.is_empty());
    assert_eq!(page.stock[3].stock_qty, Some(0));
    assert_eq!(page.stock[3].locations.len(), 1);

    // Location filter narrows the breakdown, never the aggregate.
    let filtered = stock_snapshot_pg(
        &pool,
        "org-a",
        &query(&[("location_id", "loc-2-warehouse")]),
    )
    .await
    .unwrap();
    assert_eq!(filtered.stock.len(), 4);
    assert_eq!(filtered.stock[0].stock_qty, Some(15));
    assert_eq!(filtered.stock[0].locations.len(), 1);
    assert_eq!(filtered.stock[0].locations[0].qty, 7);
    assert_eq!(filtered.stock[1].stock_qty, Some(42));

    // Sku keyset paging: partition with no dup/gap, plain next_after.
    let page1 = stock_snapshot_pg(&pool, "org-a", &query(&[("limit", "3")]))
        .await
        .unwrap();
    let skus: Vec<&str> = page1.stock.iter().map(|e| e.sku.as_str()).collect();
    assert_eq!(skus, ["SKU-A", "SKU-B", "SKU-C"]);
    assert!(page1.has_more);
    assert_eq!(page1.next_after.as_deref(), Some("SKU-C"));
    let page2 = stock_snapshot_pg(
        &pool,
        "org-a",
        &query(&[("limit", "3"), ("after", "SKU-C")]),
    )
    .await
    .unwrap();
    let skus: Vec<&str> = page2.stock.iter().map(|e| e.sku.as_str()).collect();
    assert_eq!(skus, ["SKU-D"]);
    assert!(!page2.has_more);
    assert!(page2.next_after.is_none());

    // Tenant isolation: org-b sees its own SKU-A stock and SKU-Z,
    // org-a never saw either (asserted by the exact sku list above).
    let other = stock_snapshot_pg(&pool, "org-b", &query(&[]))
        .await
        .unwrap();
    let skus: Vec<&str> = other.stock.iter().map(|e| e.sku.as_str()).collect();
    assert_eq!(skus, ["SKU-A", "SKU-Z"]);
    assert_eq!(other.stock[0].name, "Alpha B");
    assert_eq!(other.stock[0].stock_qty, Some(50));
    assert_eq!(other.stock[0].locations[0].qty, 50);

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
