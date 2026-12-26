//! Tests for the category list read: name order and field mapping on a
//! throwaway database (full PG_INIT schema), via the pg suite's harness.
//! Ignored unless pg-tests is on; a hard panic under that feature when no
//! throwaway database can be created, so an enabled run cannot skip-pass.

use super::*;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn throwaway_or_skip(
    prefix: &str,
) -> Option<(deadpool_postgres::Pool, String, deadpool_postgres::Pool)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@127.0.0.1:15432/postgres".into());
    let pool = crate::pg::tests::throwaway_test_pool(&url, prefix).await;
    if pool.is_none() {
        eprintln!("PG categories test skipped: throwaway_test_pool returned None ({url})");
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }
    pool
}

/// Categories come back ordered by name (not insertion order), with the
/// stored colour/icon and the schema defaults where none were written.
/// The table has no tenant column: the list is the shared catalogue.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_categories_orders_by_name_and_maps_fields() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_categories").await else {
        return;
    };
    {
        let client = pool.get().await.unwrap();
        // Seeded rows from PG_INIT, if any, are not this test's subject.
        client.execute("DELETE FROM categories", &[]).await.unwrap();
        assert!(
            list_categories(&pool).await.expect("empty list").is_empty(),
            "an empty categories table lists as empty, not an error"
        );
        for (id, name, colour, icon) in [
            ("cat-z", "Zebra", "#111111", "z-icon"),
            ("cat-a", "Apple", "#222222", "a-icon"),
            ("cat-m", "Mango", "#333333", "m-icon"),
        ] {
            client
                .execute(
                    "INSERT INTO categories (id, name, colour, icon) VALUES ($1, $2, $3, $4)",
                    &[&id, &name, &colour, &icon],
                )
                .await
                .unwrap();
        }
        client
            .execute(
                "INSERT INTO categories (id, name) VALUES ('cat-d', 'Defaults')",
                &[],
            )
            .await
            .unwrap();
    }
    let listed = list_categories(&pool).await.expect("list_categories");
    let names: Vec<&str> = listed.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, vec!["Apple", "Defaults", "Mango", "Zebra"]);
    let apple = &listed[0];
    assert_eq!(apple.id, "cat-a");
    assert_eq!(apple.colour, "#222222");
    assert_eq!(apple.icon, "a-icon");
    let defaults = &listed[1];
    assert_eq!(defaults.colour, "#6366f1", "schema default colour");
    assert_eq!(defaults.icon, "", "schema default icon");
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
