//! Postgres pins for the ADR-87 D1 sales list: same contract as
//! the SQLite arm in `routes::sales::list_tests`, proven against a
//! throwaway database. Ignored unless `pg-tests` is on; under that
//! feature a missing database is a failure, never a skip.

use std::collections::HashMap;

use super::*;
use crate::routes::integration_list::parse_list_query;

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn throwaway(prefix: &str) -> Option<(Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    crate::pg::tests::throwaway_test_pool(&url, prefix).await
}

fn query(pairs: &[(&str, &str)]) -> ListQuery {
    let params: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    parse_list_query(&params, true).unwrap()
}

async fn seed_sale(pool: &Pool, tenant: &str, id: &str, status: &str, updated_at: &str) {
    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    tx.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, user_id, created_at, updated_at, subtotal_minor,
                            tax_total_minor, tenant_id)
         VALUES ($1, 1000, 'IDR', 1, $2, 'cash', 1000, 'cashier-1', $3, $3, 1000, 0, $4)",
        &[&id, &status, &updated_at, &tenant],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position, tax_minor, tenant_id)
         VALUES ($1, $2, 'SKU-1', 1, 1000, 1000, 'IDR', 1, 0, $3)",
        &[&format!("{id}-line"), &id, &tenant],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_sales_list_pages_isolates_and_keeps_raw_status() {
    let Some((pool, db_name, admin_pool)) = throwaway("oz_pgsales_list").await else {
        eprintln!("PG sales list test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    seed_sale(
        &pool,
        "org-a",
        "sale-b",
        "completed",
        "2026-01-01T00:00:00.000Z",
    )
    .await;
    seed_sale(
        &pool,
        "org-a",
        "sale-a",
        "refunded",
        "2026-01-01T00:00:00.000Z",
    )
    .await;
    seed_sale(
        &pool,
        "org-a",
        "sale-c",
        "active",
        "2026-01-01T00:00:01.000Z",
    )
    .await;
    seed_sale(
        &pool,
        "org-b",
        "sale-other",
        "completed",
        "2026-01-01T00:00:00.000Z",
    )
    .await;

    let page1 = list_sales_pg(&pool, "org-a", &query(&[("limit", "2")]))
        .await
        .unwrap();
    let ids: Vec<&str> = page1.sales.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["sale-a", "sale-b"], "same-ms tie broken by id");
    assert!(page1.has_more);
    assert_eq!(page1.sales[0].status, "refunded", "raw status, not pending");
    assert_eq!(page1.sales[0].lines.len(), 1);
    assert_eq!(page1.sales[0].lines[0].sku, "SKU-1");

    let cursor = page1.next_after.clone().expect("cursor");
    let page2 = list_sales_pg(
        &pool,
        "org-a",
        &query(&[("limit", "2"), ("after", &cursor)]),
    )
    .await
    .unwrap();
    let ids: Vec<&str> = page2.sales.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["sale-c"]);
    assert!(!page2.has_more);
    assert!(page2.next_after.is_none());

    // Status filter on the raw value + [since, until) window.
    let filtered = list_sales_pg(
        &pool,
        "org-a",
        &query(&[
            ("status", "refunded"),
            ("since", "2026-01-01T00:00:00Z"),
            ("until", "2026-01-01T00:00:01Z"),
        ]),
    )
    .await
    .unwrap();
    let ids: Vec<&str> = filtered.sales.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["sale-a"]);

    // Get-by-id: raw status, tenant isolation.
    let one = get_sale_detail_pg(&pool, "org-a", "sale-a")
        .await
        .unwrap()
        .expect("sale-a for org-a");
    assert_eq!(one.status, "refunded");
    assert!(
        get_sale_detail_pg(&pool, "org-b", "sale-a")
            .await
            .unwrap()
            .is_none(),
        "another tenant's sale must not resolve"
    );

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
