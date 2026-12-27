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

/// A lazily-built pool pointed at an unreachable port: nothing connects
/// until `get()`, which then fails — the storage-error shape.
fn unreachable_pool() -> Pool {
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

/// A storage failure must never read as an empty catalogue: the POS
/// renders this list as the category picker, so a swallowed error
/// would present a healthy-looking empty shop instead of a retryable
/// failure. A dead pool surfaces `PgError::Db`.
#[tokio::test]
async fn list_categories_fails_closed_on_storage_errors() {
    let pool = unreachable_pool();
    assert!(
        matches!(list_categories(&pool).await, Err(PgError::Db(_))),
        "list_categories on a dead pool must be a storage error, not an empty list"
    );
}

/// The same rule one layer down: the pool connects but the table is
/// gone (half-applied migration, restored backup). Still a storage
/// error, never the empty-catalogue answer.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_categories_fails_closed_when_the_table_is_missing() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_categories_notable").await else {
        return;
    };
    {
        let client = pool.get().await.expect("client");
        client
            .execute("DROP TABLE categories CASCADE", &[])
            .await
            .expect("drop categories");
    }
    assert!(
        matches!(list_categories(&pool).await, Err(PgError::Db(_))),
        "list_categories without its table must be a storage error, not an empty list"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}

/// A corrupt stored row must refuse the whole list, not silently
/// drop or default the row: a NULL name (schema drift — the column
/// is `NOT NULL` in PG_INIT, relaxed inside the throwaway database
/// only) is a storage error, so the operator sees the corruption
/// instead of a picker quietly missing a category.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_list_categories_refuses_a_null_name_row() {
    let Some((pool, db_name, admin_pool)) = throwaway_or_skip("oz_categories_null").await else {
        return;
    };
    {
        let client = pool.get().await.expect("client");
        client
            .batch_execute(
                "ALTER TABLE categories ALTER COLUMN name DROP NOT NULL; \
                 INSERT INTO categories (id, name) VALUES ('cat-null', NULL);",
            )
            .await
            .expect("seed NULL-name category in the throwaway database");
    }
    assert!(
        matches!(list_categories(&pool).await, Err(PgError::Db(_))),
        "a NULL category name must be a storage error, not a defaulted row"
    );
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    crate::pg::tests::drop_throwaway_db(&admin_pool, &db_name).await;
}
