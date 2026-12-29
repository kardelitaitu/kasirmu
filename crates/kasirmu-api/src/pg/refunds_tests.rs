//! Postgres pins for the ADR-87 D1 refunds list: same contract as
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
    parse_list_query(&params, false).unwrap()
}

async fn seed(pool: &Pool, tenant: &str, sale_id: &str, refund_id: &str, created_at: &str) {
    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    tx.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at,
                            updated_at, subtotal_minor, tax_total_minor, tenant_id)
         VALUES ($1, 1000, 'IDR', 1, 'completed', $2, $2, 1000, 0, $3)
         ON CONFLICT (id) DO NOTHING",
        &[&sale_id, &created_at, &tenant],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                              processed_by, created_at, tenant_id)
         VALUES ($1, $2, 500, 'IDR', 'damaged', 'note', 'cashier-1', $3, $4)",
        &[&refund_id, &sale_id, &created_at, &tenant],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor,
                                   line_minor, currency, created_at)
         VALUES ($1, $2, $3, 'SKU-1', 1, 500, 500, 'IDR', $4)",
        &[
            &format!("{refund_id}-line"),
            &refund_id,
            &format!("{sale_id}-line"),
            &created_at,
        ],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_refunds_list_pages_by_created_at_and_isolates_tenant() {
    let Some((pool, db_name, admin_pool)) = throwaway("oz_pgrefunds_list").await else {
        eprintln!("PG refunds list test skipped: throwaway_test_pool returned None");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    seed(&pool, "org-a", "s-a", "r-b", "2026-01-02T00:00:00.000Z").await;
    seed(&pool, "org-a", "s-a", "r-a", "2026-01-02T00:00:00.000Z").await;
    seed(&pool, "org-a", "s-a", "r-c", "2026-01-03T00:00:00.000Z").await;
    seed(&pool, "org-b", "s-b", "r-other", "2026-01-02T00:00:00.000Z").await;

    let page1 = list_refunds_pg(&pool, "org-a", &query(&[("limit", "2")]))
        .await
        .unwrap();
    let ids: Vec<&str> = page1.refunds.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["r-a", "r-b"], "same-ms tie broken by id");
    assert!(page1.has_more);
    assert_eq!(page1.refunds[0].lines.len(), 1);
    assert_eq!(page1.refunds[0].total.minor_units, 500);

    let cursor = page1.next_after.clone().expect("cursor");
    let page2 = list_refunds_pg(
        &pool,
        "org-a",
        &query(&[("limit", "2"), ("after", &cursor)]),
    )
    .await
    .unwrap();
    let ids: Vec<&str> = page2.refunds.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["r-c"]);
    assert!(!page2.has_more);
    assert!(page2.next_after.is_none());

    let window = list_refunds_pg(
        &pool,
        "org-a",
        &query(&[
            ("since", "2026-01-03T00:00:00Z"),
            ("until", "2026-01-04T00:00:00Z"),
        ]),
    )
    .await
    .unwrap();
    let ids: Vec<&str> = window.refunds.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["r-c"]);

    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
