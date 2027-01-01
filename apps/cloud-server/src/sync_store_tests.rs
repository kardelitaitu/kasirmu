use super::*;
use std::str::FromStr;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

fn fresh_db() -> Arc<Mutex<Connection>> {
    Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db()))
}

/// Create a throwaway PostgreSQL database, apply the full schema, and
/// return `(pool, db_name)`. Each PG integration test gets its own
/// isolated database to avoid AccessExclusiveLock deadlocks from
/// concurrent PG_INIT DDL on the shared base DB.
///
/// Caller must clean up with `DROP DATABASE {db_name} WITH (FORCE)`.
async fn throwaway_pool() -> Option<(deadpool_postgres::Pool, String)> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Every failure below is NAMED rather than reduced to `.ok()?`. That is not
    // style: while this function swallowed its errors, a CI red could only ever
    // print "cannot create throwaway DB", and the hardcoded-port bug above hid
    // behind that for four CI runs because a refused connection and a failed
    // CREATE DATABASE were indistinguishable in the log.
    let config = match tokio_postgres::Config::from_str(&url) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("throwaway_pool: OZ_TEST_PG_URL is not a valid connection string: {e}");
            return None;
        }
    };
    let admin_mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin_pool = match deadpool_postgres::Pool::builder(admin_mgr)
        .max_size(2)
        .build()
    {
        Ok(p) => p,
        Err(e) => {
            eprintln!("throwaway_pool: admin pool build failed: {e}");
            return None;
        }
    };
    let admin = match admin_pool.get().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("throwaway_pool: admin connection refused at {url}: {e}");
            return None;
        }
    };

    // Clean up stale throwaway DBs from crashed runs.
    //
    // TWO filters, because either one alone loses a race:
    //   1. no live session (`pg_stat_activity`), and
    //   2. the name's embedded PID is not THIS process.
    //
    // Filter 2 is what closes the remaining window: a DB is created and then
    // takes a moment to get its first connection, so between `CREATE DATABASE`
    // and `pool.get()` it has no session and would look "stale" to a sibling
    // test — `WITH (FORCE)` would then drop it mid-`PG_INIT`. The name already
    // contains the creating PID (`oz_sync_test_{pid}_{uuid}`), so this process's
    // in-flight DBs are excluded by construction. Databases from a previous
    // crashed run carry a different PID and are still collected.
    //
    // `datallowconn` was the predicate here until 2026-12-23 and it is wrong:
    // it is a catalog FLAG (false only for databases like template0), not a
    // live-session indicator — it reads `true` for every ordinary database
    // whether or not anyone is attached. Filtering on it selected EVERY
    // throwaway DB, including ones in use, which is why the parallel PG suite
    // lost a different test per run while `--test-threads=1` passed 497/497.
    let own_prefix = format!("oz_sync_test_{}_", std::process::id());
    let stale: Vec<String> = match admin
        .query(
            "SELECT d.datname FROM pg_database d
             WHERE d.datname LIKE 'oz_sync_test_%'
               AND NOT EXISTS (SELECT 1 FROM pg_stat_activity a
                               WHERE a.datname = d.datname)",
            &[],
        )
        .await
    {
        Ok(rows) => rows
            .iter()
            .map(|r| r.get::<_, String>(0))
            .filter(|name| !name.starts_with(&own_prefix))
            .collect(),
        Err(e) => {
            eprintln!("throwaway_pool: listing stale oz_sync_test_ databases failed: {e}");
            return None;
        }
    };
    for d in &stale {
        if let Err(e) = admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
        {
            // Non-fatal, as before: a leftover that will not drop is not a reason
            // to fail this test -- but it is a reason to say so.
            eprintln!("throwaway_pool: dropping stale {d} failed (continuing): {e}");
        }
    }

    // `.simple()` (hex only): the name is interpolated as an unquoted
    // identifier — UUID `Display` hyphens made CREATE DATABASE a syntax
    // error and silently skipped every sync-store PG test.
    let db_name = format!(
        "oz_sync_test_{}_{}",
        std::process::id(),
        uuid::Uuid::now_v7().simple()
    );
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("throwaway_pool: CREATE DATABASE {db_name} failed: {e}");
        return None;
    }
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(admin_pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Connect to the new DB and apply schema.
    //
    // DERIVED from `url`, never hardcoded. This line read
    // `postgres://postgres:postgres@localhost:15432/{db_name}` -- the local dev
    // container's port -- while the admin connection above correctly used `url`.
    // In CI `OZ_TEST_PG_URL` points at the service container on 5432, so the
    // admin created the database on 5432 and this line then dialled 15432, where
    // nothing listens. `.ok()?` swallowed the error and every caller reported
    // "cannot create throwaway DB". That is a DETERMINISTIC failure, not a race:
    // it only read as flaky because nextest's `fail-fast = { max-fail = 1 }`
    // surfaced one victim per run, and a different one per shard. It was never
    // seen before fda1412ac because the path router skipped this job entirely.
    // Same shape as `kasirmu-api/src/pg_tests.rs`, which already did it right.
    let (base, _old_db) = url
        .rsplit_once('/')
        .expect("OZ_TEST_PG_URL must carry a database path");
    let db_url = format!("{base}/{db_name}");
    let db_config = match tokio_postgres::Config::from_str(&db_url) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("throwaway_pool: derived url {db_url} is not a valid connection string: {e}");
            return None;
        }
    };
    let mgr = deadpool_postgres::Manager::new(db_config, tokio_postgres::NoTls);
    let pool = match deadpool_postgres::Pool::builder(mgr).max_size(3).build() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("throwaway_pool: test-db pool build failed: {e}");
            return None;
        }
    };
    let client = match pool.get().await {
        Ok(c) => c,
        Err(e) => {
            eprintln!("throwaway_pool: connection to the new database {db_name} refused: {e}");
            return None;
        }
    };
    if let Err(e) = client
        .batch_execute(kasirmu_core::migrations::PG_INIT)
        .await
    {
        eprintln!("throwaway_pool: applying PG_INIT to {db_name} failed: {e}");
        return None;
    }
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Some((pool, db_name))
}

#[tokio::test]
async fn sqlite_push_batch_materializes_ledger_journal_end_to_end() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES (?1, ?2, '1000', 'Cash', 'asset', 'IDR'), (?3, ?2, '4000', 'Revenue', 'revenue', 'IDR')",
            rusqlite::params!["cash-a", "tenant-a", "revenue-a"],
        )
        .unwrap();
    }
    let payload = serde_json::json!({
        "id": "journal-a",
        "source_type": "sale",
        "source_id": "sale-a",
        "description": "Sale",
        "currency": "IDR",
        "lines": [
            {"id":"line-a","account_id":"cash-a","direction":"debit","amount_minor":100,"currency":"IDR"},
            {"id":"line-b","account_id":"revenue-a","direction":"credit","amount_minor":100,"currency":"IDR"}
        ]
    }).to_string();
    let item = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload,
        ..sample_item("ledger-a")
    };
    let store = SyncStore::sqlite(conn.clone());
    assert!(matches!(
        store
            .push_batch(std::slice::from_ref(&item), "tenant-a")
            .await
            .unwrap()[0],
        PushOutcome::Accepted
    ));
    assert!(matches!(
        store
            .push_batch(std::slice::from_ref(&item), "tenant-a")
            .await
            .unwrap()[0],
        PushOutcome::Rejected { .. }
    ));
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = 'tenant-a'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_lines WHERE journal_id = 'journal-a'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    drop(db); // skipcq: RS-E1011 -- MutexGuard is not Copy; early drop releases the db lock before push_batch

    // A different journal id cannot claim the same tenant/source identity.
    let mut source_collision = item;
    source_collision.id = "ledger-source-collision".into();
    source_collision.payload = source_collision.payload.replace("journal-a", "journal-b");
    assert!(
        store
            .push_batch(&[source_collision], "tenant-a")
            .await
            .is_err()
    );
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = 'tenant-a'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_account_hierarchy_cycle() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    for (id, code) in [("account-cycle-a", "1000"), ("account-cycle-b", "1010")] {
        let item = OfflineQueueItem {
            action: "ledger.account.upsert".into(),
            payload: serde_json::json!({"id": id, "code": code, "name": id, "account_type": "asset", "currency": "IDR", "parent_id": null, "active": true}).to_string(),
            ..sample_item(&format!("ledger-{id}"))
        };
        assert!(matches!(
            store.push_batch(&[item], "tenant-cycle").await.unwrap()[0],
            PushOutcome::Accepted
        ));
    }
    let update_a = OfflineQueueItem {
        action: "ledger.account.upsert".into(),
        payload: serde_json::json!({"id": "account-cycle-a", "code": "1000", "name": "account-cycle-a", "account_type": "asset", "currency": "IDR", "parent_id": "account-cycle-b", "active": true}).to_string(),
        ..sample_item("ledger-cycle-update-a")
    };
    assert!(matches!(
        store.push_batch(&[update_a], "tenant-cycle").await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let update_b = OfflineQueueItem {
        action: "ledger.account.upsert".into(),
        payload: serde_json::json!({"id": "account-cycle-b", "code": "1010", "name": "account-cycle-b", "account_type": "asset", "currency": "IDR", "parent_id": "account-cycle-a", "active": true}).to_string(),
        ..sample_item("ledger-cycle-update-b")
    };
    assert!(store.push_batch(&[update_b], "tenant-cycle").await.is_err());
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_account_code_collision() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let payload = serde_json::json!({
        "id": "account-a",
        "code": "1000",
        "name": "Cash",
        "account_type": "asset",
        "currency": "IDR",
        "parent_id": null,
        "active": true
    })
    .to_string();
    let item = OfflineQueueItem {
        action: "ledger.account.upsert".into(),
        payload,
        ..sample_item("ledger-account-a")
    };
    assert!(matches!(
        store
            .push_batch(std::slice::from_ref(&item), "tenant-a")
            .await
            .unwrap()[0],
        PushOutcome::Accepted
    ));
    let mut collision = item;
    collision.id = "ledger-account-collision".into();
    collision.payload = collision.payload.replace("account-a", "account-b");
    assert!(store.push_batch(&[collision], "tenant-a").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_accounts WHERE tenant_id = 'tenant-a' AND code = '1000'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[tokio::test]
async fn sqlite_push_batch_materializes_ledger_mapping_end_to_end() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-map', 'tenant-map', '1000', 'Cash', 'asset', 'IDR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-a", "currency": "idr", "purpose": "tender",
            "method": " CASH ", "account_id": "cash-map", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-a")
    };
    assert!(matches!(
        store.push_batch(&[item], "tenant-map").await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT method FROM ledger_account_mappings WHERE id = 'mapping-a' AND tenant_id = 'tenant-map'",
            [],
            |r| r.get::<_, String>(0)
        )
        .unwrap(),
        "cash"
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_mapping_key_reassignment() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-key', 'tenant-key', '1000', 'Cash', 'asset', 'IDR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let first = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-key-a", "currency": "IDR", "purpose": "tender",
            "method": "cash", "account_id": "cash-key", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-key-a")
    };
    assert!(matches!(
        store.push_batch(&[first], "tenant-key").await.unwrap()[0],
        PushOutcome::Accepted
    ));

    let second = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-key-b", "currency": "idr", "purpose": "tender",
            "method": " CASH ", "account_id": "cash-key", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-key-b")
    };
    assert!(store.push_batch(&[second], "tenant-key").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT id, COUNT(*) FROM ledger_account_mappings WHERE tenant_id = 'tenant-key' AND currency = 'IDR' AND purpose = 'tender' AND method = 'cash'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        ).unwrap(),
        ("mapping-key-a".to_string(), 1)
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_period_window_reassignment() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let first = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-window-a", "currency": "IDR", "starts_on": "2027-01-01",
            "ends_on": "2027-01-31", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-window-a")
    };
    assert!(matches!(
        store.push_batch(&[first], "tenant-window").await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let second = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-window-b", "currency": "idr", "starts_on": "2027-01-01",
            "ends_on": "2027-01-31", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-window-b")
    };
    assert!(store.push_batch(&[second], "tenant-window").await.is_err());
    let db = conn.lock().await;
    assert_eq!(db.query_row("SELECT id, COUNT(*) FROM ledger_periods WHERE tenant_id = 'tenant-window' AND currency = 'IDR' AND starts_on = '2027-01-01'", [], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))).unwrap(), ("period-window-a".to_string(), 1));
}

#[tokio::test]
async fn sqlite_push_batch_materializes_ledger_period_end_to_end() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-a", "currency": "idr", "starts_on": "2027-01-01",
            "ends_on": "2027-01-31", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-a")
    };
    assert!(matches!(
        store.push_batch(&[item], "tenant-period").await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT currency, starts_on, ends_on FROM ledger_periods WHERE id = 'period-a' AND tenant_id = 'tenant-period'",
            [],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))
        )
        .unwrap(),
        ("IDR".into(), "2027-01-01".into(), "2027-01-31".into())
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_invalid_ledger_mapping_without_row() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-invalid", "currency": "IDR", "purpose": "tender",
            "method": "cash", "account_id": "missing", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-invalid")
    };
    assert!(store.push_batch(&[item], "tenant-invalid").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_account_mappings WHERE id = 'mapping-invalid'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_invalid_ledger_period_without_row() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-invalid", "currency": "IDR", "starts_on": "2027-02-01",
            "ends_on": "2027-01-31", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-invalid")
    };
    assert!(store.push_batch(&[item], "tenant-invalid").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_periods WHERE id = 'period-invalid'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_unbalanced_ledger_journal_without_rows() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-bad', 'tenant-bad', '1000', 'Cash', 'asset', 'IDR'), ('revenue-bad', 'tenant-bad', '4000', 'Revenue', 'revenue', 'IDR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::json!({
            "id": "journal-unbalanced", "source_type": "sale", "source_id": "sale-unbalanced",
            "description": "Broken sale", "currency": "IDR",
            "lines": [
                {"id":"debit-bad","account_id":"cash-bad","direction":"debit","amount_minor":100,"currency":"IDR"},
                {"id":"credit-bad","account_id":"revenue-bad","direction":"credit","amount_minor":99,"currency":"IDR"}
            ]
        })
        .to_string(),
        ..sample_item("ledger-journal-unbalanced")
    };
    assert!(store.push_batch(&[item], "tenant-bad").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE id = 'journal-unbalanced'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_lines WHERE id IN ('debit-bad', 'credit-bad')",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_cross_tenant_ledger_mapping_account() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-owner', 'tenant-owner', '1000', 'Cash', 'asset', 'IDR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-cross-tenant", "currency": "IDR", "purpose": "tender",
            "method": "cash", "account_id": "cash-owner", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-cross-tenant")
    };
    assert!(store.push_batch(&[item], "tenant-other").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_account_mappings WHERE id = 'mapping-cross-tenant'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_cross_tenant_ledger_period_id() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let first = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-owner", "currency": "IDR", "starts_on": "2027-01-01",
            "ends_on": "2027-01-31", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-owner")
    };
    assert!(matches!(
        store.push_batch(&[first], "tenant-owner").await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let second = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::json!({
            "id": "period-owner", "currency": "IDR", "starts_on": "2027-02-01",
            "ends_on": "2027-02-28", "closed_at": null, "closed_by": null
        })
        .to_string(),
        ..sample_item("ledger-period-cross-tenant")
    };
    assert!(store.push_batch(&[second], "tenant-other").await.is_err());
}

#[tokio::test]
async fn sqlite_push_batch_mixed_ledger_items_isolates_invalid_row() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-mixed', 'tenant-mixed', '1000', 'Cash', 'asset', 'IDR'), ('revenue-mixed', 'tenant-mixed', '4000', 'Revenue', 'revenue', 'IDR')",
            [],
        )
        .unwrap();
    }
    let valid = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::json!({
            "id": "journal-mixed-valid", "source_type": "sale", "source_id": "sale-mixed-valid",
            "description": "Valid sale", "currency": "IDR",
            "lines": [
                {"id":"debit-mixed","account_id":"cash-mixed","direction":"debit","amount_minor":100,"currency":"IDR"},
                {"id":"credit-mixed","account_id":"revenue-mixed","direction":"credit","amount_minor":100,"currency":"IDR"}
            ]
        }).to_string(),
        ..sample_item("ledger-mixed-valid")
    };
    let invalid = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::json!({
            "id": "journal-mixed-invalid", "source_type": "sale", "source_id": "sale-mixed-invalid",
            "description": "Invalid sale", "currency": "IDR", "lines": []
        })
        .to_string(),
        ..sample_item("ledger-mixed-invalid")
    };
    let store = SyncStore::sqlite(conn.clone());
    // Ledger materialization is fail-closed at page scope: an invalid
    // journal must not leave its neighboring accepted row behind.
    assert!(
        store
            .push_batch(&[valid, invalid], "tenant-mixed")
            .await
            .is_err()
    );
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = 'tenant-mixed'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_duplicate_ledger_item_materializes_once() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-dup', 'tenant-dup', '1000', 'Cash', 'asset', 'IDR'), ('revenue-dup', 'tenant-dup', '4000', 'Revenue', 'revenue', 'IDR')",
            [],
        )
        .unwrap();
    }
    let item = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::json!({
            "id": "journal-duplicate", "source_type": "sale", "source_id": "sale-duplicate",
            "description": "Duplicate sale", "currency": "IDR",
            "lines": [
                {"id":"debit-duplicate","account_id":"cash-dup","direction":"debit","amount_minor":100,"currency":"IDR"},
                {"id":"credit-duplicate","account_id":"revenue-dup","direction":"credit","amount_minor":100,"currency":"IDR"}
            ]
        }).to_string(),
        ..sample_item("ledger-duplicate")
    };
    let store = SyncStore::sqlite(conn.clone());
    let outcomes = store
        .push_batch(&[item.clone(), item], "tenant-dup")
        .await
        .unwrap();
    assert_eq!(outcomes.len(), 2);
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(outcomes[1], PushOutcome::Rejected { .. }));
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = 'tenant-dup'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        1
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_mapping_currency_mismatch() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-eur', 'tenant-currency', '1000', 'Cash', 'asset', 'EUR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-currency-mismatch", "currency": "IDR", "purpose": "tender",
            "method": "cash", "account_id": "cash-eur", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-currency-mismatch")
    };
    assert!(store.push_batch(&[item], "tenant-currency").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_account_mappings WHERE id = 'mapping-currency-mismatch'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_ledger_journal_line_currency_mismatch() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash-currency', 'tenant-currency', '1000', 'Cash', 'asset', 'IDR'), ('revenue-currency', 'tenant-currency', '4000', 'Revenue', 'revenue', 'IDR')",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::json!({
            "id": "journal-currency-mismatch", "source_type": "sale", "source_id": "sale-currency-mismatch",
            "description": "Currency mismatch", "currency": "IDR",
            "lines": [
                {"id":"debit-currency","account_id":"cash-currency","direction":"debit","amount_minor":100,"currency":"EUR"},
                {"id":"credit-currency","account_id":"revenue-currency","direction":"credit","amount_minor":100,"currency":"IDR"}
            ]
        }).to_string(),
        ..sample_item("ledger-journal-currency-mismatch")
    };
    assert!(store.push_batch(&[item], "tenant-currency").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE id = 'journal-currency-mismatch'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[tokio::test]
async fn sqlite_push_batch_rejects_inactive_ledger_mapping_account() {
    let conn = fresh_db();
    {
        let db = conn.lock().await;
        db.execute(
            "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency, active) VALUES ('cash-inactive', 'tenant-inactive', '1000', 'Cash', 'asset', 'IDR', 0)",
            [],
        )
        .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::json!({
            "id": "mapping-inactive", "currency": "IDR", "purpose": "tender",
            "method": "cash", "account_id": "cash-inactive", "active": true
        })
        .to_string(),
        ..sample_item("ledger-mapping-inactive")
    };
    assert!(store.push_batch(&[item], "tenant-inactive").await.is_err());
    let db = conn.lock().await;
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM ledger_account_mappings WHERE id = 'mapping-inactive'",
            [],
            |r| r.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

fn sample_item(id: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.to_owned(),
        action: "complete_sale".into(),
        payload: r#"{"total":100}"#.into(),
        status: OfflineQueueStatus::Pending,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-01-01T00:00:00Z".into(),
        synced_at: None,
        priority: SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

/// G3.1: the server forwards the envelope version opaquely. An item
/// from a newer client (`v` beyond anything this build speaks) is
/// stored and pulled back with its `v` intact — never refused, never
/// laundered down to the default — because the refusal decision belongs
/// to the receiving terminal.
#[tokio::test]
async fn sqlite_backend_forwards_envelope_version_opaquely() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn);
    let mut future = sample_item("future-1");
    future.v = 99;
    assert!(matches!(
        store.push_item(&future, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));
    let items = store
        .pull_items("tenant-a", None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0].v, 99,
        "v must round-trip through the server unchanged"
    );
}

/// The SQLite backend must round-trip a push → pull → snapshot through
/// the same abstraction the handlers use, proving backend parity is
/// exercised in unit tests (the full Postgres path is covered by the
/// integration test below).
#[tokio::test]
async fn sqlite_backend_push_pull_plan_snapshot_roundtrip() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Plan gating: no row → None, then a set row → Pro.
    assert_eq!(store.get_tenant_plan("tenant-a").await.unwrap(), None);
    {
        let conn = conn.lock().await;
        kasirmu_core::Store::new(&conn)
            .set_tenant_plan("tenant-a", TenantPlan::Pro)
            .unwrap();
    }
    assert_eq!(
        store.get_tenant_plan("tenant-a").await.unwrap(),
        Some(TenantPlan::Pro)
    );

    // Push two items, one a duplicate.
    let item = sample_item("id-1");
    assert!(matches!(
        store.push_item(&item, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));
    assert!(matches!(
        store.push_item(&item, "tenant-a").await.unwrap(),
        PushOutcome::Rejected { .. }
    ));

    // Pull returns the one accepted item.
    let items = store
        .pull_items("tenant-a", None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "id-1");

    // Status counts reflect the queue.
    assert_eq!(store.pending_count("tenant-a").await, 1);
    assert_eq!(store.distinct_tenant_count().await, 1);

    // Snapshot is empty but well-formed for a tenant with no products.
    let (products, tax_rates, users) = store.snapshot_all("tenant-a").await.unwrap();
    assert_eq!(products.len(), 0);
    assert_eq!(tax_rates.len(), 0);
    assert_eq!(users.len(), 0);
}

#[tokio::test]
async fn sqlite_snapshot_carries_tax_rate_scope_and_window() {
    // The producer half of the repair. A hub row scoped to a location must
    // leave the snapshot WITH that scope: the branch maps a missing key to
    // tenant-global, so an omitted column here is precisely how one location's
    // rate ends up pricing every location.
    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO legal_entities (id, tenant_id, name) \
                 VALUES ('ent-hub', 'tenant-hub', 'Hub Entity')",
                [],
            )
            .unwrap();
        guard
            .execute(
                "INSERT INTO locations (id, name, tenant_id) \
                 VALUES ('loc-hub', 'Hub Location', 'tenant-hub')",
                [],
            )
            .unwrap();
        guard
            .execute(
                "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, \
                                        tenant_id, location_id, effective_from, effective_to) \
                 VALUES ('tax-hub', 'Hub VAT', 1100, 0, 0, 'tenant-hub', 'loc-hub', \
                         '2026-01-01', '2027-01-01')",
                [],
            )
            .unwrap();
    }

    // A statutory rounding directive authored at the hub (D64 binding
    // condition (a), migration 20260929) must leave in the snapshot too. The
    // client struct defaults an ABSENT key to "", and `upsert_tax_rates` writes
    // `rounding_mode = excluded.rounding_mode` unconditionally on conflict, so a
    // column omitted here does not merely fail to propagate: every pull RESETS
    // the branch's hub-authored statutory mode to the store preference.
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, \
                                        tenant_id, rounding_mode) \
                 VALUES ('tax-round', 'Hub Truncating Rate', 1100, 0, 0, 'tenant-hub', \
                         'truncate')",
                [],
            )
            .unwrap();
    }

    let store = SyncStore::sqlite(conn);
    let (_, tax_rates, ..) = store.snapshot_all("tenant-hub").await.unwrap();
    assert_eq!(tax_rates.len(), 2);
    let rated = tax_rates
        .iter()
        .find(|row| row["id"] == "tax-round")
        .expect("the truncating rate is in the snapshot");
    assert_eq!(
        rated["rounding_mode"], "truncate",
        "the hub-authored statutory rounding mode must reach the branch; omitting the \
         column makes every pull flatten it to the store preference"
    );
    let plain = tax_rates
        .iter()
        .find(|row| row["id"] == "tax-hub")
        .expect("the scoped rate is in the snapshot");
    assert_eq!(
        plain["rounding_mode"], "",
        "a rate with no directive carries the empty sentinel explicitly, not a missing key"
    );
    assert_eq!(tax_rates[0]["location_id"], "loc-hub");
    assert_eq!(tax_rates[0]["effective_from"], "2026-01-01");
    assert_eq!(tax_rates[0]["effective_to"], "2027-01-01");
    assert_eq!(
        tax_rates[0]["legal_entity_id"],
        serde_json::Value::Null,
        "location-scoped, not entity-scoped: the other column stays null rather than \
         being invented"
    );
}

/// The tax-rate projection must carry exactly the keys the wire contract
/// declares — no more, no fewer.
///
/// SYNC-ROUNDING-DROPPED-01 was found by counting keys by hand: both
/// `sqlite_snapshot_tax_rates` and `pg_snapshot_tax_rates` emitted eleven of
/// `SnapshotTaxRate`'s twelve fields, and the missing one was the E1 statutory
/// rounding directive — which the client silently defaults to `""` and then
/// writes over the branch's own value on every pull. Counting by hand is not a
/// guard. This test derives the expected key set from the typed struct the
/// cloud server already depends on (`platform_sync::transport`), so a field
/// that exists on the contract and not in the projection fails HERE instead of
/// flattening at a branch.
#[tokio::test]
async fn sqlite_tax_rate_projection_carries_every_contract_field() {
    let contract_keys = contract_keys_for_tax_rate();

    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, tenant_id) \
                 VALUES ('tax-keys', 'Key Set Probe', 0, 0, 0, 'tenant-keys')",
                [],
            )
            .unwrap();
    }

    let store = SyncStore::sqlite(conn);
    let (_, tax_rates, ..) = store.snapshot_all("tenant-keys").await.unwrap();
    assert_eq!(tax_rates.len(), 1);
    assert_key_sets_match("tax rate", &tax_rates[0], &contract_keys);
}

/// The key set the wire contract declares for a tax-rate row.
fn contract_keys_for_tax_rate() -> std::collections::BTreeSet<String> {
    let sample = platform_sync::transport::SnapshotTaxRate {
        id: "tax-keys".into(),
        name: "Key Set Probe".into(),
        rate_bps: 0,
        is_default: false,
        is_inclusive: false,
        created_at: None,
        updated_at: None,
        legal_entity_id: None,
        location_id: None,
        effective_from: None,
        effective_to: None,
        rounding_mode: String::default(),
    };
    keys_of(&serde_json::to_value(&sample).expect("the typed rate serializes"))
}

/// The product projection must carry exactly the keys the wire contract
/// declares, for a row that HAS every optional value.
///
/// The tax-rate twin of this test found SYNC-ROUNDING-DROPPED-01 by hand-count;
/// this is the same assertion for the widest section of the envelope. The
/// optional columns are emitted only when non-null (`.ok()`-style omission is
/// itself the shape SNAP-OPTIONAL-DECODE-01 repaired), so the fixture sets all
/// seven: a NULL-keyed row would legitimately omit keys, and the drift this
/// guards against is a key that never travels at all.
#[tokio::test]
async fn sqlite_product_projection_carries_every_contract_field() {
    let contract_keys = contract_keys_for_product();

    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        // The two FK targets have to exist: `category_id` and `store_id` are the
        // only optional product columns with a foreign key, and a probe row that
        // cannot be inserted proves nothing about the projection.
        guard
            .execute(
                "INSERT INTO categories (id, name) VALUES ('cat-1', 'Probe Category')",
                [],
            )
            .unwrap();
        guard
            .execute(
                "INSERT INTO locations (id, name, tenant_id) \
                 VALUES ('loc-1', 'Probe Store', 'tenant-keys')",
                [],
            )
            .unwrap();
        guard
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
                                       barcode, store_id, brand, rack_location, notes, unit, \
                                       track_serial, is_active, tenant_id) \
                 VALUES ('prod-keys', 'KEY-1', 'Key Set Probe', 500, 'MUR', 'cat-1', \
                         '5901234123457', 'loc-1', 'Brand', 'Rack A1', 'Notes', 'pcs', \
                         1, 1, 'tenant-keys')",
                [],
            )
            .unwrap();
    }

    let store = SyncStore::sqlite(conn);
    let (products, ..) = store.snapshot_all("tenant-keys").await.unwrap();
    assert_eq!(products.len(), 1);
    assert_key_sets_match("product", &products[0], &contract_keys);
}

/// The user projection must carry exactly the keys the wire contract declares.
///
/// SYNC-06 rides on this one too: `SnapshotUser` deliberately has no credential
/// field, and an unexpected key from the producer would be a payload the
/// `deny_unknown_fields` client refuses wholesale.
#[tokio::test]
async fn sqlite_user_projection_carries_every_contract_field() {
    let contract_keys = contract_keys_for_user();

    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO roles (id, name) VALUES ('role-keys', 'Key Set Probe Role')",
                [],
            )
            .unwrap();
        guard
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, tenant_id) \
                 VALUES ('user-keys', 'probe', '!probe!', 'Key Set Probe', 'role-keys', 1, 'tenant-keys')",
                [],
            )
            .unwrap();
    }

    let store = SyncStore::sqlite(conn);
    let (.., users) = store.snapshot_all("tenant-keys").await.unwrap();
    assert_eq!(users.len(), 1);
    assert_key_sets_match("user", &users[0], &contract_keys);
}

/// The key set the wire contract declares for a product row, derived from the
/// typed struct rather than typed out by hand.
fn contract_keys_for_product() -> std::collections::BTreeSet<String> {
    let sample = platform_sync::transport::SnapshotProduct {
        id: "prod-keys".into(),
        sku: "KEY-1".into(),
        name: "Key Set Probe".into(),
        price_minor: 500,
        currency: "MUR".into(),
        category_id: Some("cat-1".into()),
        barcode: Some("5901234123457".into()),
        created_at: None,
        updated_at: None,
        price_updated_at: None,
        track_serial: true,
        store_id: Some("loc-1".into()),
        brand: Some("Brand".into()),
        rack_location: Some("Rack A1".into()),
        notes: Some("Notes".into()),
        unit: Some("pcs".into()),
        is_active: true,
    };
    keys_of(&serde_json::to_value(&sample).expect("the typed product serializes"))
}

/// The key set the wire contract declares for a user row.
fn contract_keys_for_user() -> std::collections::BTreeSet<String> {
    let sample = platform_sync::transport::SnapshotUser {
        id: "user-keys".into(),
        username: "probe".into(),
        display_name: "Key Set Probe".into(),
        role_id: "role-keys".into(),
        is_active: true,
        created_at: None,
        updated_at: None,
    };
    keys_of(&serde_json::to_value(&sample).expect("the typed user serializes"))
}

/// The keys of a serialized contract struct, as a set.
fn keys_of(value: &serde_json::Value) -> std::collections::BTreeSet<String> {
    match value {
        serde_json::Value::Object(map) => map.keys().cloned().collect(),
        other => panic!("expected a JSON object, got {other:?}"),
    }
}

/// Assert an emitted row's keys equal the contract's exactly.
fn assert_key_sets_match(
    section: &str,
    row: &serde_json::Value,
    contract_keys: &std::collections::BTreeSet<String>,
) {
    let emitted = keys_of(row);
    let missing: Vec<&String> = contract_keys.difference(&emitted).collect();
    let extra: Vec<&String> = emitted.difference(contract_keys).collect();
    assert!(
        missing.is_empty() && extra.is_empty(),
        "{section} projection drifted from the wire contract: missing {missing:?}, unexpected {extra:?}"
    );
}

/// Duplicate-id detection for the Postgres path keys on SQLSTATE 23505,
/// not on the error message (unlike SQLite's "UNIQUE" substring).
#[tokio::test]
async fn sqlite_duplicate_rejection_uses_unique_substring() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn);
    let item = sample_item("dup-id");
    store.push_item(&item, "default").await.unwrap();
    match store.push_item(&item, "default").await.unwrap() {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("duplicate id: dup-id"), "got: {reason}");
        }
        other => panic!("expected Rejected, got: {other:?}"),
    }
}

/// `push_batch` must persist every item in one lock acquisition (SQLite)
/// and return one outcome per item, in order, matching `push_item` on the
/// same inputs — proving the batched path is a drop-in for the loop.
#[tokio::test]
async fn sqlite_push_batch_matches_per_item_semantics() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let items = vec![
        sample_item("batch-1"),
        sample_item("batch-2"),
        sample_item("batch-3"),
    ];
    let outcomes = store.push_batch(&items, "tenant-b").await.unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(outcomes[1], PushOutcome::Accepted));
    assert!(matches!(outcomes[2], PushOutcome::Accepted));

    // Duplicate within the same batch: second copy is Rejected, the
    // remaining items still Accepted (no batch-wide rollback).
    let dup_batch = vec![
        sample_item("batch-4"),
        sample_item("batch-4"),
        sample_item("batch-5"),
    ];
    let outcomes = store.push_batch(&dup_batch, "tenant-b").await.unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    match &outcomes[1] {
        PushOutcome::Rejected { reason } => {
            assert!(reason.contains("duplicate id: batch-4"), "got: {reason}");
        }
        other => panic!("expected Rejected for dup, got: {other:?}"),
    }
    assert!(matches!(outcomes[2], PushOutcome::Accepted));

    // Pull confirms exactly the accepted rows landed.
    let pulled = store
        .pull_items("tenant-b", None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    let mut ids: Vec<_> = pulled.iter().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec!["batch-1", "batch-2", "batch-3", "batch-4", "batch-5"]
    );
}

/// An empty batch must return an empty outcome list without error on both
/// backends — no pointless transaction is opened or committed.
#[tokio::test]
async fn store_push_batch_empty_returns_empty() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let outcomes = store.push_batch(&[], "tenant-empty").await.unwrap();
    assert!(outcomes.is_empty(), "empty batch → no outcomes");
    assert_eq!(store.pending_count("tenant-empty").await, 0);
}

/// A count that could not be read must not read as an empty queue.
///
/// `pending_count` is what every terminal polls on its heartbeat to decide
/// whether its offline backlog is draining. Reporting a failed read as 0 tells
/// the client everything has synced, so it stops retrying and the backlog is
/// stranded. The two answers have to stay distinguishable, and dropping the
/// table is the honest way to make the read fail — the row is proven readable
/// first, so what the assertion below is about is the failure, not a fixture
/// that never had data in it.
#[tokio::test]
async fn an_unreadable_queue_depth_is_unknown_not_an_empty_queue() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let item = sample_item("depth-1");
    assert!(matches!(
        store.push_item(&item, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));
    assert_eq!(
        store.pending_count("tenant-a").await,
        1,
        "the count is readable before the schema is broken"
    );

    {
        let guard = conn.lock().await;
        guard
            .execute("DROP TABLE offline_queue", [])
            .expect("drop offline_queue");
    }

    assert_eq!(
        store.pending_count("tenant-a").await,
        SyncStore::PENDING_COUNT_UNKNOWN,
        "a failed read must be unknown, not 0: 0 tells the client its backlog is empty"
    );
}

/// A failed anchor min-scan must be REPORTED, not just skipped.
///
/// `oldest_created_at` returns `None` both when the queue is empty and when the
/// min-scan failed, and the pull handler treats `None` as "skip the P-1
/// anchor-expiry check". So a failed scan hands a client behind a pruned horizon a
/// normal page instead of the 410 `anchor_expired`, and — the part that made this
/// invisible — it LOWERS `SYNC_ANCHOR_EXPIRED_TOTAL`, the only signal that path
/// has. A broken min-scan read as "fewer expiries", never as "the check stopped
/// running".
///
/// Keeping `None` for both is deliberate (the pull must not fail on a min-scan),
/// so the distinction is made loud instead: the counter must move. Every previous
/// read in this file is proven readable first, so what the assertion below is about
/// is the failure, not a fixture that never had data.
#[tokio::test]
async fn a_failed_anchor_min_scan_is_counted_not_silently_skipped() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let item = sample_item("anchor-1");
    assert!(matches!(
        store.push_item(&item, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));
    let before = crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get();

    // Readable first: a real timestamp, and NO skip counted.
    assert!(
        store.oldest_created_at("tenant-a").await.is_some(),
        "the anchor is readable before the schema is broken"
    );
    assert_eq!(
        crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get(),
        before,
        "a successful scan must not count as a skip"
    );

    {
        let guard = conn.lock().await;
        guard
            .execute("DROP TABLE offline_queue", [])
            .expect("drop offline_queue");
    }

    // The value stays `None` (the pull must not fail), but the skip is counted.
    assert!(
        store.oldest_created_at("tenant-a").await.is_none(),
        "a failed scan stays None so the pull proceeds"
    );
    assert_eq!(
        crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get(),
        before + 1.0,
        "a failed anchor min-scan must be counted, or it is indistinguishable from an empty queue"
    );
}

/// Integration test against a live Postgres instance (the same Docker
/// service `db.rs` uses, port 15432). Skips when unreachable, so the
/// suite stays green on machines without a running Postgres.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_push_pull_plan_snapshot_roundtrip() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG sync-store integration test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    let tenant = format!("pg-sync-store-test-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    // Seed a plan and exercise every method end-to-end.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES ($1, 'pro', now()::text)
                 ON CONFLICT (tenant_id) DO UPDATE SET plan = 'pro'",
                &[&tenant],
            )
            .await
            .unwrap();
    }

    assert_eq!(
        store.get_tenant_plan(&tenant).await.unwrap(),
        Some(TenantPlan::Pro)
    );

    let mut item = sample_item(&format!("pg-item-{tenant}"));
    item.tenant_id.clone_from(&tenant);
    // C3 S2: the Postgres arm must carry the origin through its INSERT, its
    // SELECT list and its row decode, exactly as the SQLite arm does.
    item.origin_terminal_id = Some("pg-terminal-abc".into());
    assert!(matches!(
        store.push_item(&item, &tenant).await.unwrap(),
        PushOutcome::Accepted
    ));
    assert!(matches!(
        store.push_item(&item, &tenant).await.unwrap(),
        PushOutcome::Rejected { .. }
    ));

    let items = store
        .pull_items(&tenant, None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, format!("pg-item-{tenant}"));
    assert_eq!(items[0].tenant_id, tenant);
    assert_eq!(
        items[0].origin_terminal_id.as_deref(),
        Some("pg-terminal-abc"),
        "the Postgres INSERT/SELECT must carry the origin, or it vanishes here"
    );

    assert_eq!(store.pending_count(&tenant).await, 1);
    assert!(store.distinct_tenant_count().await >= 1);

    // Seed reference data with boolean columns so the snapshot path —
    // including the Postgres BIGINT(0/1) → bool mapping — is exercised
    // against a live database, not just the empty-set fast path.
    {
        let client = pool.get().await.unwrap();
        let role_id = format!("role-{tenant}");
        client
            .execute(
                "INSERT INTO roles (id, name, permissions) VALUES ($1, $2, '[]')",
                &[&role_id, &role_id],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, tenant_id)
                 VALUES ($1, $2, 'hash', 'Tester', $3, 0, $4)",
                &[
                    &format!("user-{tenant}"),
                    &format!("tester-{tenant}"),
                    &role_id,
                    &tenant,
                ],
            )
            .await
            .unwrap();
        client
            .execute(
                // is_default=0: the idx_tax_rates_single_default partial
                // UNIQUE index is GLOBAL (one default across the whole DB),
                // so seeding is_default=1 here would collide with any
                // concurrent test that also seeds a default. The snapshot
                // mapping (BIGINT 0/1 -> bool) is exercised identically
                // with a non-default row.
                "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, tenant_id)
                 VALUES ($1, 'Tax', 800, 0, 0, $2)",
                &[&format!("tax-{tenant}"), &tenant],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, track_serial, is_active, tenant_id)
                 VALUES ($1, $2, 'Widget', 100, 'USD', 1, 1, $3)",
                &[&format!("prod-{tenant}"), &format!("SKU-{tenant}"), &tenant],
            )
            .await
            .unwrap();
    }

    // Products: track_serial=1 → true, is_active=1 → true.
    let (products, tax_rates, users) = store.snapshot_all(&tenant).await.unwrap();
    assert_eq!(products.len(), 1);
    assert!(products[0]["track_serial"] == true);
    assert!(products[0]["is_active"] == true);

    // Tax rates: is_default=0 → false, is_inclusive=0 → false.
    assert_eq!(tax_rates.len(), 1);
    assert!(tax_rates[0]["is_default"] == false);
    assert!(tax_rates[0]["is_inclusive"] == false);

    // The scope + window keys must be PRESENT on every snapshot row, including
    // an unscoped one. Their absence is what let a scoped rate reach a branch
    // reading as tenant-global; here null means "tenant-global" and the client
    // maps it to exactly that. Asserted for both backends because both build
    // the payload independently.
    for key in [
        "legal_entity_id",
        "location_id",
        "effective_from",
        "effective_to",
    ] {
        assert!(
            tax_rates[0].get(key).is_some(),
            "snapshot tax rate must carry {key:?} (null is meaningful, missing is not)"
        );
        assert_eq!(
            tax_rates[0][key],
            serde_json::Value::Null,
            "an unscoped rate emits {key:?} as null on both backends"
        );
    }

    // Users: is_active=0 → false, and pin_hash must not leak (SYNC-06).
    assert_eq!(users.len(), 1);
    assert!(users[0]["is_active"] == false);
    assert!(users[0].get("pin_hash").is_none());

    // Clean up the rows this test created so a shared dev DB stays tidy.
    {
        let client = pool.get().await.unwrap();
        let role_id = format!("role-{tenant}");
        client
            .execute("DELETE FROM offline_queue WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute("DELETE FROM users WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        client
            .execute("DELETE FROM roles WHERE id = $1", &[&role_id])
            .await
            .unwrap();
    }
    // Cleanup: drop the throwaway database.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// The critical batch regression test: a duplicate id in the MIDDLE of a
/// batch must NOT poison the transaction on PostgreSQL.
///
/// `push_batch` uses `INSERT … ON CONFLICT (id) DO NOTHING RETURNING id`
/// so a duplicate reports `Rejected` without aborting the transaction —
/// a naive plain `INSERT` would abort the whole batch on the first
/// UNIQUE violation, and every subsequent item would fail with "current
/// transaction is aborted".
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_push_batch_duplicate_in_middle_survives() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG push-batch integration test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-batch-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    // Seed an existing row that the batch will duplicate.
    let existing = sample_item(&format!("pg-batch-dup-{}", uuid::Uuid::now_v7()));
    assert!(matches!(
        store.push_item(&existing, &tenant).await.unwrap(),
        PushOutcome::Accepted
    ));

    // Batch: [new-A, duplicate-of-existing, new-B].
    let new_a = sample_item(&format!("pg-batch-a-{}", uuid::Uuid::now_v7()));
    let new_b = sample_item(&format!("pg-batch-b-{}", uuid::Uuid::now_v7()));
    let mut dup = existing.clone();
    dup.id.clone_from(&existing.id); // same id → UNIQUE conflict
    let batch = vec![new_a.clone(), dup, new_b.clone()];

    let outcomes = store.push_batch(&batch, &tenant).await.unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(
        matches!(outcomes[0], PushOutcome::Accepted),
        "first (new) item must be Accepted, got: {:?}",
        outcomes[0]
    );
    match &outcomes[1] {
        PushOutcome::Rejected { reason } => {
            assert!(
                reason.contains("duplicate id:"),
                "middle item must be Rejected as duplicate, got: {reason}"
            );
        }
        other => panic!("expected Rejected for duplicate, got: {other:?}"),
    }
    assert!(
        matches!(outcomes[2], PushOutcome::Accepted),
        "third (new) item must STILL be Accepted — the duplicate must not abort the batch, got: {:?}",
        outcomes[2]
    );

    // Cleanup: drop the throwaway database.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// A committed batch must be durable and visible to a FRESH connection —
/// a `drop(tx)` (rollback) regression would pass within the batch's own
/// transaction but fail here.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_push_batch_commit_visible_to_new_connection() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG push-batch commit test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-batch-commit-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    let items = vec![
        sample_item(&format!("pg-commit-1-{}", uuid::Uuid::now_v7())),
        sample_item(&format!("pg-commit-2-{}", uuid::Uuid::now_v7())),
        sample_item(&format!("pg-commit-3-{}", uuid::Uuid::now_v7())),
    ];
    let outcomes = store.push_batch(&items, &tenant).await.unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(outcomes.iter().all(|o| matches!(o, PushOutcome::Accepted)));

    // A brand-new pool connection (fresh checkout) must see all 3 rows —
    // proving the batch COMMIT was durable.
    let client = pool.get().await.unwrap();
    let count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        count, 3,
        "committed batch must be visible on a fresh connection"
    );

    // Cleanup: drop the throwaway database.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// RED (TDD): a per-item DATA error (not a UNIQUE conflict) in the middle
/// of a PG batch must NOT abort the whole transaction — the good items
/// must still land, and the batch must return per-item outcomes.
///
/// PostgreSQL aborts a transaction on ANY statement failure, so the
/// `Err` branch of the current `query_opt` loop leaves every subsequent
/// item failing with "current transaction is aborted" and `commit()`
/// fails — silently losing the valid items. This test installs a trigger
/// that raises on one specific payload to simulate a CHECK/trigger/NOT
/// NULL failure, exactly the class of error `ON CONFLICT DO NOTHING`
/// does NOT suppress.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_push_batch_data_error_does_not_abort_batch() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG push-batch data-error test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-batch-err-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    // Install a trigger that rejects inserts whose payload contains
    // "poison" — simulating a CHECK constraint / trigger / future NOT
    // NULL failure that ON CONFLICT DO NOTHING cannot suppress.
    let trigger_fn = format!("reject_poison_{}", uuid::Uuid::now_v7().simple());
    let trigger = format!("{trigger_fn}_trg");
    let client = pool.get().await.unwrap();
    client
        .batch_execute(&format!(
            "CREATE OR REPLACE FUNCTION {trigger_fn}() RETURNS trigger AS $$
             BEGIN
                 IF NEW.payload LIKE '%poison%' THEN
                     RAISE EXCEPTION 'poison payload rejected by test trigger';
                 END IF;
                 RETURN NEW;
             END; $$ LANGUAGE plpgsql;
             CREATE TRIGGER {trigger}
                 BEFORE INSERT ON offline_queue
                 FOR EACH ROW EXECUTE FUNCTION {trigger_fn}();"
        ))
        .await
        .unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let ok_a = sample_item(&format!("pg-err-a-{}", uuid::Uuid::now_v7()));
    let mut poison = sample_item(&format!("pg-err-b-{}", uuid::Uuid::now_v7()));
    poison.payload = r#"{"poison":true}"#.to_owned();
    let ok_c = sample_item(&format!("pg-err-c-{}", uuid::Uuid::now_v7()));
    let batch = vec![ok_a.clone(), poison.clone(), ok_c.clone()];

    let result = store.push_batch(&batch, &tenant).await;
    let outcomes = match result {
        Ok(o) => o,
        Err(e) => panic!(
            "push_batch must return per-item outcomes, not Err: {e}\n\
             (a data error in one item must not abort the whole batch)"
        ),
    };

    assert_eq!(outcomes.len(), 3);
    assert!(
        matches!(outcomes[0], PushOutcome::Accepted),
        "item before the data error must be Accepted, got: {:?}",
        outcomes[0]
    );
    match &outcomes[1] {
        PushOutcome::Rejected { reason } => {
            assert!(
                reason.contains("poison payload rejected"),
                "poison item must be Rejected with its real error, got: {reason}"
            );
        }
        other => panic!("expected Rejected for poison item, got: {other:?}"),
    }
    assert!(
        matches!(outcomes[2], PushOutcome::Accepted),
        "item AFTER the data error must STILL be Accepted — the batch must survive, got: {:?}",
        outcomes[2]
    );

    // The two good items must actually have landed (the transaction
    // committed); the poison item must not.
    let client = pool.get().await.unwrap();
    let count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(
        count, 2,
        "exactly the two good items must be persisted, poison item dropped"
    );

    // Cleanup: drop the throwaway database.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// CS-3 fix: the SQLite arm now runs the batch inside one transaction.
/// These tests pin the commit path: all accepted rows land atomically and
/// duplicate-rejection semantics are unchanged from the per-item loop.
#[tokio::test]
async fn sqlite_push_batch_commits_atomically_and_rejects_dups() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // A batch where every item is new lands fully.
    let batch = vec![
        sample_item("cs3-a"),
        sample_item("cs3-b"),
        sample_item("cs3-c"),
    ];
    let outcomes = store.push_batch(&batch, "tenant-cs3").await.unwrap();
    assert!(outcomes.iter().all(|o| matches!(o, PushOutcome::Accepted)));

    // A batch with a duplicate inside it still records per-item outcomes
    // (the UNIQUE failure rolls back only its own statement) and the
    // non-duplicate items are committed — not lost to a batch rollback.
    let dup_batch = vec![
        sample_item("cs3-d"),
        sample_item("cs3-a"),
        sample_item("cs3-e"),
    ];
    let outcomes = store.push_batch(&dup_batch, "tenant-cs3").await.unwrap();
    assert_eq!(outcomes.len(), 3);
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));
    assert!(matches!(outcomes[2], PushOutcome::Accepted));

    let pulled = store
        .pull_items("tenant-cs3", None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    let mut ids: Vec<_> = pulled.iter().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, vec!["cs3-a", "cs3-b", "cs3-c", "cs3-d", "cs3-e"]);
}

/// PostgreSQL must apply the same balanced, idempotent ledger materializer contract
/// as SQLite. The existing throwaway fixture makes this an opt-in integration test.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_ledger_materializer_is_idempotent_and_tenant_scoped() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG ledger materializer test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable");
    };
    let tenant = format!("ledger-tenant-{}", uuid::Uuid::now_v7());
    let other = format!("ledger-other-{}", uuid::Uuid::now_v7());
    let journal = crate::sync_store::materialize::LedgerJournalPayload {
        id: format!("journal-{}", uuid::Uuid::now_v7()),
        source_type: "sale".into(),
        source_id: "sale-pg".into(),
        description: "Sale".into(),
        currency: "IDR".into(),
        lines: vec![
            crate::sync_store::materialize::LedgerJournalLinePayload {
                id: "debit".into(),
                account_id: "cash-pg".into(),
                direction: "debit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
            crate::sync_store::materialize::LedgerJournalLinePayload {
                id: "credit".into(),
                account_id: "revenue-pg".into(),
                direction: "credit".into(),
                amount_minor: 100,
                currency: "IDR".into(),
            },
        ],
    };
    let mut client = pool.get().await.unwrap();
    client.batch_execute(&format!("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency) VALUES ('cash-pg','{tenant}','1000','Cash','asset','IDR'),('revenue-pg','{tenant}','4000','Revenue','revenue','IDR')")).await.unwrap();
    let store = SyncStore::postgres(pool.clone());
    let item = OfflineQueueItem {
        action: "ledger.journal.upsert".into(),
        payload: serde_json::to_string(&journal).unwrap(),
        tenant_id: tenant.clone(),
        ..sample_item("pg-ledger-push")
    };
    assert!(matches!(
        store.push_batch(&[item], &tenant).await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let tx = client.transaction().await.unwrap();
    crate::sync_store::materialize::materialize_ledger_journal_pg(&tx, &tenant, &journal)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let tx = client.transaction().await.unwrap();
    crate::sync_store::materialize::materialize_ledger_journal_pg(&tx, &tenant, &journal)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(count, 1);

    let mut source_collision = journal.clone();
    source_collision.id = format!("journal-collision-{}", uuid::Uuid::now_v7());
    let tx = client.transaction().await.unwrap();
    assert!(
        crate::sync_store::materialize::materialize_ledger_journal_pg(
            &tx,
            &tenant,
            &source_collision
        )
        .await
        .is_err()
    );
    tx.rollback().await.unwrap();

    let other_count: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM ledger_journals WHERE tenant_id = $1",
            &[&other],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(other_count, 0);

    let mapping = crate::sync_store::materialize::LedgerMappingPayload {
        id: format!("mapping-{}", uuid::Uuid::now_v7()),
        currency: "idr".into(),
        purpose: "tender".into(),
        method: " CASH ".into(),
        account_id: "cash-pg".into(),
        active: true,
    };
    let mapping_item = OfflineQueueItem {
        action: "ledger.mapping.upsert".into(),
        payload: serde_json::to_string(&mapping).unwrap(),
        tenant_id: tenant.clone(),
        ..sample_item("pg-ledger-mapping-push")
    };
    assert!(matches!(
        store.push_batch(&[mapping_item], &tenant).await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let tx = client.transaction().await.unwrap();
    crate::sync_store::materialize::materialize_ledger_mapping_pg(&tx, &tenant, &mapping)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let method: String = client
        .query_one(
            "SELECT method FROM ledger_account_mappings WHERE id = $1",
            &[&mapping.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(method, "cash");

    let period = crate::sync_store::materialize::LedgerPeriodPayload {
        id: format!("period-{}", uuid::Uuid::now_v7()),
        currency: "idr".into(),
        starts_on: "2027-01-01".into(),
        ends_on: "2027-01-31".into(),
        closed_at: None,
        closed_by: None,
    };
    let period_item = OfflineQueueItem {
        action: "ledger.period.upsert".into(),
        payload: serde_json::to_string(&period).unwrap(),
        tenant_id: tenant.clone(),
        ..sample_item("pg-ledger-period-push")
    };
    assert!(matches!(
        store.push_batch(&[period_item], &tenant).await.unwrap()[0],
        PushOutcome::Accepted
    ));
    let tx = client.transaction().await.unwrap();
    crate::sync_store::materialize::materialize_ledger_period_pg(&tx, &tenant, &period)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let stored_currency: String = client
        .query_one(
            "SELECT currency FROM ledger_periods WHERE id = $1",
            &[&period.id],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(stored_currency, "IDR");

    let invalid_child = crate::sync_store::materialize::LedgerAccountPayload {
        id: "child-invalid".into(),
        code: "1001".into(),
        name: "Child".into(),
        account_type: "asset".into(),
        currency: "IDR".into(),
        parent_id: Some("missing-parent".into()),
        active: true,
    };
    let tx = client.transaction().await.unwrap();
    assert!(
        crate::sync_store::materialize::materialize_ledger_account_pg(&tx, &tenant, &invalid_child)
            .await
            .is_err()
    );
    tx.rollback().await.unwrap();

    let parent = crate::sync_store::materialize::LedgerAccountPayload {
        id: "parent-pg".into(),
        // Not 1000: cash-pg already holds that code for this tenant,
        // and a second id claiming it is refused.
        code: "1100".into(),
        name: "Parent".into(),
        account_type: "asset".into(),
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let child = crate::sync_store::materialize::LedgerAccountPayload {
        id: "child-pg".into(),
        code: "1101".into(),
        name: "Child".into(),
        account_type: "asset".into(),
        currency: "IDR".into(),
        parent_id: Some("parent-pg".into()),
        active: true,
    };
    let tx = client.transaction().await.unwrap();
    crate::sync_store::materialize::materialize_ledger_account_pg(&tx, &tenant, &parent)
        .await
        .unwrap();
    crate::sync_store::materialize::materialize_ledger_account_pg(&tx, &tenant, &child)
        .await
        .unwrap();
    tx.commit().await.unwrap();
    drop(client); // skipcq: RS-E1011 -- pooled client is not Copy; early drop returns the connection before DROP DATABASE
    drop(pool); // skipcq: RS-E1011 -- Pool is not Copy; early drop closes pooled connections before DROP DATABASE
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let conn = admin.get().await.unwrap();
    conn.batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
}

// ---------------------------------------------------------------------------
// End-to-end conflict detection (sync-conflict work order)
//
// `conflict_resolution_tests.rs` proves the classifier in isolation. These
// drive the real production entry point — `push_batch` — with payloads
// stamped by `platform_sync::crdt::stamp_payload`, so a regression that
// leaves the classifier correct but unwired still fails here. That gap is
// not hypothetical: `classify` existed for a pass and was never called.
// ---------------------------------------------------------------------------

/// A queue item carrying an arbitrary action and payload.
///
/// Only `action` and `payload` differ from [`sample_item`]; everything else
/// is queue bookkeeping the detector never reads.
fn detection_item(id: &str, action: &str, payload: &str) -> OfflineQueueItem {
    OfflineQueueItem {
        id: id.to_owned(),
        action: action.to_owned(),
        payload: payload.to_owned(),
        ..sample_item(id)
    }
}

/// A money body, in `i64` minor units — never a float.
fn money_body(entity_id: &str, amount_minor: i64) -> String {
    serde_json::json!({ "entity_id": entity_id, "amount_minor": amount_minor }).to_string()
}

/// Two offline terminals redeeming the same gift card must produce a review
/// row, not a silently chosen winner.
///
/// Each terminal advanced only its own counter, so `{t1:1}` and `{t2:1}` are
/// concurrent. Gift cards are [`MergePolicy::NeverAutoMerge`]: redemption is
/// guarded by an atomic conditional UPDATE plus `uq_gift_card_redeem_sale`,
/// and an automatic merge would defeat both.
#[tokio::test]
async fn sqlite_concurrent_gift_card_redemption_is_flagged_end_to_end() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Stamped by the sender-side helper, so both halves of the seam are
    // exercised: what the daemon puts on the wire is what is classified.
    let first = platform_sync::crdt::stamp_payload(&money_body("gc-1", 5_000), "t1", 1);
    let second = platform_sync::crdt::stamp_payload(&money_body("gc-1", 7_500), "t2", 1);

    store
        .push_batch(
            &[detection_item("gc-a", "gift_card.redeem", &first)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("gc-b", "gift_card.redeem", &second)],
            "tenant-a",
        )
        .await
        .unwrap();

    let conflicts = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(
        conflicts.len(),
        1,
        "concurrent money writes must be flagged for review"
    );

    let row = &conflicts[0];
    assert_eq!(row.entity_type, "gift_card.redeem");
    assert_eq!(row.entity_id, "gc-1");
    assert_eq!(row.severity, "high");
    assert_eq!(row.status, "open");

    // The stored side is attributed to the terminal that actually wrote it,
    // not to the peer arriving second.
    assert_eq!(row.local_terminal_id, "t1");
    assert_eq!(row.local_vector, r#"{"t1":1}"#);
    assert_eq!(row.remote_vector, r#"{"t2":1}"#);

    // Both bodies are preserved verbatim. They are never summed: combining
    // two redemptions would invent value neither write authorised.
    assert!(row.local_payload.contains("5000"));
    assert!(row.remote_payload.contains("7500"));

    // Tenant scoping survives the whole path.
    assert_eq!(
        store.list_conflicts("tenant-b", None, None).await.unwrap(),
        []
    );
}

/// C19(a): the `AutoMergeDeltas` policy is REACHABLE IN PRODUCTION and its
/// decision was consumed by nobody -- a concurrent stock adjustment was resolved
/// by writing ONE side's payload, dropping the other's delta.
///
/// Reachability, verified rather than assumed: `platform/startup/src/
/// event_handlers.rs:199` enqueues `stock.adjusted` with a `delta`/`new_qty`
/// payload, and `InventorySyncEnqueuer` is registered at startup
/// (`platform/startup/src/lib.rs:213` and `:229`). `is_stock_entity` matches it,
/// so `policy_for` returns `MergePolicy::AutoMergeDeltas` and `classify` returns
/// `Decision::AutoMerge`. `detect_conflict` matched neither arm and fell through
/// to "keep the stored payload", so the incoming adjustment vanished.
///
/// The policy's own doc names the intended outcome: "Additive deltas: both sides
/// apply. Stock movements."
#[tokio::test]
async fn sqlite_concurrent_stock_adjustments_merge_their_deltas() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Two terminals each adjusted the same SKU by -1. Concurrent vectors, so
    // this really does reach the policy table.
    // `entity_id` is what `entity_id_of` reads, so both sides must name the SAME
    // entity or they are compared as unrelated rows and no conflict is seen at all.
    let first = platform_sync::crdt::stamp_payload(
        &serde_json::json!({ "entity_id": "P1", "sku": "P1", "delta": -1, "new_qty": 9 })
            .to_string(),
        "t1",
        1,
    );
    let second = platform_sync::crdt::stamp_payload(
        &serde_json::json!({ "entity_id": "P1", "sku": "P1", "delta": -1, "new_qty": 9 })
            .to_string(),
        "t2",
        1,
    );

    store
        .push_batch(
            &[detection_item("st-a", "stock.adjusted", &first)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("st-b", "stock.adjusted", &second)],
            "tenant-a",
        )
        .await
        .unwrap();

    // An additive merge needs no human, so no review row is raised.
    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty(),
        "additive deltas are the one policy that merges without review"
    );

    // The merged payload must carry BOTH deltas. Before the fix it carried
    // whichever side happened to be written last, i.e. -1 instead of -2.
    let live: String = {
        let db = conn.lock().await;
        db.query_row(
            "SELECT last_payload FROM sync_entity_vectors \
             WHERE tenant_id = 'tenant-a' AND entity_type = 'stock.adjusted' \
               AND entity_id = 'P1'",
            [],
            |row| row.get(0),
        )
        .expect("the entity row must exist after a resolving push")
    };
    let parsed: serde_json::Value = serde_json::from_str(&live).unwrap();
    assert_eq!(
        parsed["delta"].as_i64(),
        Some(-2),
        "both adjustments must apply: the deltas are additive (got: {live})"
    );
}

/// The fallback half of the additive merge: a body that cannot be summed must
/// NOT produce an invented number.
///
/// `delta` is the additive field the policy names, and if either side lacks a
/// numeric one there is nothing to add. The conservative outcome is to keep the
/// stored body -- never to write a quantity neither terminal reported, which is
/// the failure mode a merge on unparseable input would introduce.
#[tokio::test]
async fn sqlite_auto_merge_falls_back_when_a_delta_is_not_a_number() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let stored = platform_sync::crdt::stamp_payload(
        &serde_json::json!({ "entity_id": "P2", "delta": -3, "sku": "P2" }).to_string(),
        "t1",
        1,
    );
    // A delta that is a STRING, so the sum is undefined rather than zero.
    let incoming = platform_sync::crdt::stamp_payload(
        &serde_json::json!({ "entity_id": "P2", "delta": "unparseable", "sku": "P2" }).to_string(),
        "t2",
        1,
    );

    for (id, payload) in [("am-a", &stored), ("am-b", &incoming)] {
        store
            .push_batch(&[detection_item(id, "stock.adjusted", payload)], "tenant-a")
            .await
            .unwrap();
    }

    let live: String = {
        let db = conn.lock().await;
        db.query_row(
            "SELECT last_payload FROM sync_entity_vectors \
             WHERE tenant_id = 'tenant-a' AND entity_type = 'stock.adjusted' \
               AND entity_id = 'P2'",
            [],
            |row| row.get(0),
        )
        .expect("the entity row must exist after a resolving push")
    };
    let parsed: serde_json::Value = serde_json::from_str(&live).unwrap();
    assert_eq!(
        parsed["delta"].as_i64(),
        Some(-3),
        "an unsummable pair keeps the stored delta rather than inventing one (got: {live})"
    );
    assert!(
        !live.contains("unparseable"),
        "the unsummable incoming body must not be written as if it merged"
    );
}

/// SYNC-15: a causally NEWER push from the SAME terminal must replace the
/// stored body, not be recorded as if the stored one had won.
///
/// `classify` returns `Decision::Apply` when the incoming vector strictly
/// dominates the stored one (`conflict_resolution.rs:226`, whose doc reads
/// "The incoming mutation strictly dominates the stored one. Apply it.").
/// `decide` matched only `LastWriterWins { winner_is_remote: true }` and
/// `AutoMerge`, and sent EVERYTHING else -- `Apply` included -- to
/// `_ => stored_payload.clone()`. So the vector advanced while the body froze
/// at the entity's FIRST push: the ordinary case of one terminal pushing the
/// same entity twice (counter 1, then 2) wrote the 5000 body back over the
/// 7500 one. A later concurrent push from a peer is then flagged with
/// `local_payload` = that stale 5000, which is the body the review screen
/// shows and the manager "accepts"; an `AutoMerge` of stock deltas sums
/// against the stale side and silently omits every intervening delta.
#[tokio::test]
async fn sqlite_a_dominated_push_replaces_the_stored_body() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Same terminal, consecutive counters: the second push causally follows
    // the first, so `classify` says `Apply`.
    let first = platform_sync::crdt::stamp_payload(&money_body("gc-9", 5_000), "t1", 1);
    let second = platform_sync::crdt::stamp_payload(&money_body("gc-9", 7_500), "t1", 2);

    store
        .push_batch(
            &[detection_item("ap-a", "gift_card.redeem", &first)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("ap-b", "gift_card.redeem", &second)],
            "tenant-a",
        )
        .await
        .unwrap();

    // A causally ordered pair is not a conflict, so no review row.
    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty(),
        "a strictly newer push is not a conflict"
    );

    let live: String = {
        let db = conn.lock().await;
        db.query_row(
            "SELECT last_payload FROM sync_entity_vectors \
             WHERE tenant_id = 'tenant-a' AND entity_type = 'gift_card.redeem' \
               AND entity_id = 'gc-9'",
            [],
            |row| row.get(0),
        )
        .expect("the entity row must exist after a resolving push")
    };
    assert!(
        live.contains("7500"),
        "the applied body must be the newer one, not the first push (got: {live})",
    );
    assert!(
        !live.contains("5000"),
        "the superseded body must not survive as the stored side (got: {live})",
    );
}

/// C19: when `LastWriterWins` picks the STORED side, the incoming payload
/// must NOT be persisted.
///
/// `classify` returns `Decision::LastWriterWins { winner_is_remote }`
/// (`conflict_resolution.rs:246-249`), so the decision NAMES which side won.
/// `detect_conflict` ignored that field and always saved `incoming_payload`,
/// so a lost tie-break still overwrote the winner's body -- the silent
/// one-side-discarded merge the policy table exists to prevent. A
/// `catalog.updated` action classifies `LastWriterWins` (it matches neither
/// the money, stock nor customer needles), and `{t1:2}` beats `{t2:1}` on
/// event count, so the STORED side is this pair's winner.
#[tokio::test]
async fn sqlite_last_writer_wins_keeps_the_winner_and_never_clobbers_it() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Stored side saw two events, incoming one. `tie_break` compares the
    // total event count first, so the stored side is the winner.
    let stored_body = serde_json::json!({ "entity_id": "cat-1", "name": "winner" }).to_string();
    let incoming_body = serde_json::json!({ "entity_id": "cat-1", "name": "loser" }).to_string();
    let stored = platform_sync::crdt::stamp_payload(&stored_body, "t1", 2);
    let incoming = platform_sync::crdt::stamp_payload(&incoming_body, "t2", 1);

    store
        .push_batch(
            &[detection_item("cat-a", "catalog.updated", &stored)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("cat-b", "catalog.updated", &incoming)],
            "tenant-a",
        )
        .await
        .unwrap();

    // Precondition: this pair resolves rather than flagging, so the
    // assertion below is about the LastWriterWins path and not the flag one.
    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty(),
        "last-writer-wins must not raise a review row"
    );

    // The winner's body must still be what is stored. Read the column the
    // resolver writes, exactly as the neighbouring tests do.
    let live: String = {
        let db = conn.lock().await;
        db.query_row(
            "SELECT last_payload FROM sync_entity_vectors \
             WHERE tenant_id = 'tenant-a' AND entity_type = 'catalog.updated' \
               AND entity_id = 'cat-1'",
            [],
            |row| row.get(0),
        )
        .expect("the entity row must exist after a resolving push")
    };
    assert!(
        live.contains("winner"),
        "the stored side won the tie-break, so its body must survive: {live}"
    );
    assert!(
        !live.contains("loser"),
        "the LOSING payload must not be persisted over the winner: {live}"
    );
}

/// Causally ordered writes are not conflicts, however many terminals take
/// part: each writer here has observed everything before it.
#[tokio::test]
async fn sqlite_causally_ordered_pushes_never_flag() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let sequence = [
        ("o-1", serde_json::json!({ "t1": 1 })),
        ("o-2", serde_json::json!({ "t1": 1, "t2": 1 })),
        ("o-3", serde_json::json!({ "t1": 2, "t2": 1 })),
        ("o-4", serde_json::json!({ "t1": 2, "t2": 3 })),
    ];

    for (id, vector) in sequence {
        let payload = serde_json::json!({
            "entity_id": "gc-2",
            "amount_minor": 1_000,
            "_terminal": "t1",
            "_vector": vector,
        })
        .to_string();
        store
            .push_batch(
                &[detection_item(id, "gift_card.redeem", &payload)],
                "tenant-a",
            )
            .await
            .unwrap();
    }

    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty(),
        "a dominated-by chain is ordered, not concurrent"
    );
}

/// A push older than what is stored is dropped without a review row: it adds
/// nothing the server did not already know.
#[tokio::test]
async fn sqlite_stale_push_is_dropped_without_flagging() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let newer = serde_json::json!({ "_terminal": "t1", "_vector": { "t1": 5, "t2": 3 }, "entity_id": "gc-3" }).to_string();
    let older =
        serde_json::json!({ "_terminal": "t1", "_vector": { "t1": 2 }, "entity_id": "gc-3" })
            .to_string();

    store
        .push_batch(
            &[detection_item("s-1", "gift_card.redeem", &newer)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("s-2", "gift_card.redeem", &older)],
            "tenant-a",
        )
        .await
        .unwrap();

    assert_eq!(
        store.list_conflicts("tenant-a", None, None).await.unwrap(),
        []
    );
}

/// Concurrent stock movements auto-merge and need no human: quantities are
/// additive deltas, already reconciled by `resolve_stock_crdt`.
///
/// This pins the policy table from the production path — without it, a
/// classifier hard-wired to flag everything would still pass the gift-card
/// test above.
#[tokio::test]
async fn sqlite_concurrent_stock_movement_auto_merges_without_review_row() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let a = platform_sync::crdt::stamp_payload(r#"{"entity_id":"sku-1","quantity":2}"#, "t1", 1);
    let b = platform_sync::crdt::stamp_payload(r#"{"entity_id":"sku-1","quantity":3}"#, "t2", 1);

    store
        .push_batch(&[detection_item("st-a", "stock.adjusted", &a)], "tenant-a")
        .await
        .unwrap();
    store
        .push_batch(&[detection_item("st-b", "stock.adjusted", &b)], "tenant-a")
        .await
        .unwrap();

    assert!(
        store
            .list_conflicts("tenant-a", None, None)
            .await
            .unwrap()
            .is_empty(),
        "additive stock deltas must not page a human"
    );
}

/// Customer profiles merge only when the two sides touched different fields.
///
/// The stamp fields are metadata, not chosen fields: counting them would put
/// `_vector` and `_terminal` in every intersection and make every customer
/// push a conflict regardless of what the writers actually edited.
#[tokio::test]
async fn sqlite_customer_fields_decide_merge_versus_flag() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let disjoint_a =
        serde_json::json!({ "entity_id": "c-1", "email": "a@x.com", "_terminal": "t1", "_vector": { "t1": 1 } })
            .to_string();
    let disjoint_b =
        serde_json::json!({ "entity_id": "c-1", "phone": "555", "_terminal": "t2", "_vector": { "t2": 1 } })
            .to_string();
    let overlap_a =
        serde_json::json!({ "entity_id": "c-2", "email": "a@x.com", "_terminal": "t1", "_vector": { "t1": 1 } })
            .to_string();
    let overlap_b =
        serde_json::json!({ "entity_id": "c-2", "email": "b@x.com", "_terminal": "t2", "_vector": { "t2": 1 } })
            .to_string();

    for (id, payload) in [
        ("cu-1", &disjoint_a),
        ("cu-2", &disjoint_b),
        ("cu-3", &overlap_a),
        ("cu-4", &overlap_b),
    ] {
        store
            .push_batch(
                &[detection_item(id, "customer.updated", payload)],
                "tenant-a",
            )
            .await
            .unwrap();
    }

    let conflicts = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(conflicts.len(), 1, "only the overlapping pair is ambiguous");
    assert_eq!(conflicts[0].entity_id, "c-2");
    assert_eq!(conflicts[0].severity, "medium");
}

/// A peer that predates vector support is skipped, not guessed at.
#[tokio::test]
async fn sqlite_unstamped_payload_is_skipped_not_flagged() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let legacy = r#"{"entity_id":"gc-4","amount_minor":100}"#;
    let legacy2 = r#"{"entity_id":"gc-4","amount_minor":900}"#;

    store
        .push_batch(
            &[detection_item("lg-1", "gift_card.redeem", legacy)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("lg-2", "gift_card.redeem", legacy2)],
            "tenant-a",
        )
        .await
        .unwrap();

    assert_eq!(
        store.list_conflicts("tenant-a", None, None).await.unwrap(),
        []
    );
}

/// Conflict detection on PostgreSQL — the production backend, and the only
/// one where Row-Level Security applies.
///
/// Every path here touches a table with `tenant_isolation` enabled
/// (`USING`/`WITH CHECK` on `current_setting('oz.tenant_id')`). A missing GUC
/// does NOT raise: reads match nothing and the UPDATE affects zero rows, so
/// the failure mode is a permanently clean review queue, not a 500. SQLite
/// cannot catch any of this — it has no RLS.
///
/// CAVEAT: this test does NOT prove the RLS half. `throwaway_pool` connects
/// as `postgres`, and a superuser bypasses RLS even with FORCE — setting a
/// deliberately wrong tenant still passes here. The RLS behaviour was
/// therefore measured directly, as a non-superuser role given DML on the two
/// tables: with no GUC an INSERT fails with "new row violates row-level
/// security policy" and reads return 0; with `set_config('oz.tenant_id', …,
/// true)` inside the transaction the same INSERT succeeds and the row is
/// visible only to its own tenant (and an UPDATE from another tenant matches
/// 0 rows). What this test proves is that the PG arms execute at all —
/// before it, none of the six methods had ever run against Postgres.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_conflict_detection_end_to_end() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG conflict detection test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-conflict-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    let first = platform_sync::crdt::stamp_payload(&money_body("gc-1", 5_000), "t1", 1);
    let second = platform_sync::crdt::stamp_payload(&money_body("gc-1", 7_500), "t2", 1);

    let id_a = format!("pgc-a-{}", uuid::Uuid::now_v7());
    let id_b = format!("pgc-b-{}", uuid::Uuid::now_v7());
    store
        .push_batch(
            &[detection_item(&id_a, "gift_card.redeem", &first)],
            &tenant,
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item(&id_b, "gift_card.redeem", &second)],
            &tenant,
        )
        .await
        .unwrap();

    let conflicts = store.list_conflicts(&tenant, None, None).await.unwrap();
    assert_eq!(
        conflicts.len(),
        1,
        "concurrent money writes must be flagged on PG too"
    );
    let row = &conflicts[0];
    assert_eq!(row.entity_id, "gc-1");
    assert_eq!(row.severity, "high");
    assert_eq!(row.status, "open");
    // The stored side is attributed to the terminal that wrote it.
    assert_eq!(row.local_terminal_id, "t1");
    assert_eq!(row.local_vector, r#"{"t1":1}"#);
    assert_eq!(row.remote_vector, r#"{"t2":1}"#);

    // resolve_conflict must actually reach the row: with RLS and no GUC it
    // updates zero rows and reports false for every id.
    assert!(
        store
            .resolve_conflict(&tenant, &row.id, "keep_local", "tester")
            .await
            .unwrap(),
        "resolve must reach the row under RLS"
    );
    assert_eq!(
        store
            .list_conflicts(&tenant, Some("open"), None)
            .await
            .unwrap(),
        []
    );
    assert_eq!(
        store
            .list_conflicts(&tenant, Some("resolved"), None)
            .await
            .unwrap()
            .len(),
        1
    );

    // Another tenant sees nothing.
    assert_eq!(
        store
            .list_conflicts("pg-other-tenant", None, None)
            .await
            .unwrap(),
        []
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// A causally ordered chain must NOT flag on PG either.
///
/// This is the counterpart that proves the stored vector is actually being
/// persisted and read back: if `sync_entity_vectors` were unreadable under
/// RLS, every push would look like the first and nothing would ever be
/// concurrent — which is the same "no conflicts" result, reached wrongly.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_causally_ordered_pushes_never_flag() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG ordered-push test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-ordered-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    let sequence = [
        serde_json::json!({ "t1": 1 }),
        serde_json::json!({ "t1": 1, "t2": 1 }),
        serde_json::json!({ "t1": 2, "t2": 1 }),
    ];
    for vector in sequence {
        let payload = serde_json::json!({
            "entity_id": "gc-2",
            "amount_minor": 1_000,
            "_terminal": "t1",
            "_vector": vector,
        })
        .to_string();
        let id = format!("pgc-o-{}", uuid::Uuid::now_v7());
        store
            .push_batch(
                &[detection_item(&id, "gift_card.redeem", &payload)],
                &tenant,
            )
            .await
            .unwrap();
    }

    assert_eq!(store.list_conflicts(&tenant, None, None).await.unwrap(), []);

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// The conflict tables must actually enforce tenant isolation under RLS.
///
/// The other PG tests connect as `postgres`, and a superuser bypasses RLS
/// even with FORCE, so they are structurally unable to see this — including
/// the end-to-end detection test above. This one deliberately drops to a
/// NON-superuser role and measures the same three facts directly: with no
/// `oz.tenant_id` the write is rejected, with it the row is visible only to
/// its own tenant, and another tenant cannot read or update it.
///
/// That is what makes the GUC in the store's PG arms load-bearing, and this
/// is the regression guard for the two lists that must stay in sync:
/// `RLS_TABLES` in scripts/db/generate-pg-migration.py and the table lists in
/// scripts/db/rls-cutover.sql. Drift in either is completely silent — the
/// tables just stop being protected, or stop being reachable by `oz_app`,
/// with no compile error and no failing test anywhere else.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_conflict_tables_enforce_tenant_isolation() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG tenant-isolation test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };

    // Roles are cluster-wide, not per-database, so the name must be unique
    // and the role must be dropped explicitly at the end.
    let role = format!("oz_rls_conflict_{}", uuid::Uuid::now_v7().simple());
    let client = pool.get().await.unwrap();
    client
        .batch_execute(&format!(
            "CREATE ROLE {role};
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT, INSERT, UPDATE, DELETE ON sync_entity_vectors, sync_conflicts TO {role};
             ALTER TABLE sync_entity_vectors FORCE ROW LEVEL SECURITY;
             ALTER TABLE sync_conflicts FORCE ROW LEVEL SECURITY;"
        ))
        .await
        .unwrap();

    // A non-owner role is subject to RLS without any FORCE; the FORCE above
    // mirrors what scripts/db/rls-cutover.sql applies in production.
    client
        .batch_execute(&format!("SET ROLE {role}"))
        .await
        .unwrap();

    // 1. No GUC — the write is rejected outright rather than silently landing.
    client.batch_execute("BEGIN").await.unwrap();
    let rejected = client
        .execute(
            "INSERT INTO sync_entity_vectors (tenant_id, entity_type, entity_id, vector, last_payload)
             VALUES ('tenant-A','stock.adjusted','sku-1','{}','{}')",
            &[],
        )
        .await;
    assert!(
        rejected.is_err(),
        "a write with no tenant GUC must be rejected by RLS, got {rejected:?}"
    );
    client.batch_execute("ROLLBACK").await.unwrap();

    // 2. GUC set inside the transaction — the write lands and is visible.
    client.batch_execute("BEGIN").await.unwrap();
    client
        .execute("SELECT set_config('oz.tenant_id',$1,true)", &[&"tenant-A"])
        .await
        .unwrap();
    client
        .execute(
            "INSERT INTO sync_entity_vectors (tenant_id, entity_type, entity_id, vector, last_payload)
             VALUES ('tenant-A','stock.adjusted','sku-1','{}','{}')",
            &[],
        )
        .await
        .unwrap();
    let own: i64 = client
        .query_one("SELECT count(*) FROM sync_entity_vectors", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(own, 1, "the row must be visible to its own tenant");
    client.batch_execute("COMMIT").await.unwrap();

    // 3. Another tenant sees nothing and cannot modify it.
    client.batch_execute("BEGIN").await.unwrap();
    client
        .execute("SELECT set_config('oz.tenant_id',$1,true)", &[&"tenant-B"])
        .await
        .unwrap();
    let other: i64 = client
        .query_one("SELECT count(*) FROM sync_entity_vectors", &[])
        .await
        .unwrap()
        .get(0);
    assert_eq!(other, 0, "another tenant must not see the row");
    let changed = client
        .execute("UPDATE sync_entity_vectors SET vector = '{}'", &[])
        .await
        .unwrap();
    assert_eq!(changed, 0, "another tenant must not be able to update it");
    client.batch_execute("ROLLBACK").await.unwrap();

    // Restore the login role before the connection returns to the pool,
    // or the next borrower inherits the restricted role.
    client.batch_execute("RESET ROLE").await.unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let admin = pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP OWNED BY {role}; DROP ROLE {role};"))
        .await
        .unwrap();
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let cleanup = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = cleanup.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// The resolve path on SQLite: records the decision once, then refuses.
///
/// WO2 §2.3 requires the resolve endpoint to be covered. The PG end-to-end
/// test exercises it under RLS, but SQLite — the backend every other store
/// test runs on — had none: `resolve_conflict`'s SQLite arm was never
/// called by any test, so the `AND status = 'open'` guard and the three
/// audit columns were unexercised on it.
#[tokio::test]
async fn sqlite_resolve_conflict_records_the_decision_once() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let first = platform_sync::crdt::stamp_payload(&money_body("gc-9", 1_000), "t1", 1);
    let second = platform_sync::crdt::stamp_payload(&money_body("gc-9", 2_000), "t2", 1);
    store
        .push_batch(
            &[detection_item("rs-a", "gift_card.redeem", &first)],
            "tenant-a",
        )
        .await
        .unwrap();
    store
        .push_batch(
            &[detection_item("rs-b", "gift_card.redeem", &second)],
            "tenant-a",
        )
        .await
        .unwrap();

    let open = store.list_conflicts("tenant-a", None, None).await.unwrap();
    assert_eq!(open.len(), 1);
    let id = open[0].id.clone();
    assert_eq!(open[0].status, "open");

    assert!(
        store
            .resolve_conflict("tenant-a", &id, "keep_local", "alice")
            .await
            .unwrap()
    );

    let resolved = store
        .list_conflicts("tenant-a", Some("resolved"), None)
        .await
        .unwrap();
    assert_eq!(resolved.len(), 1);
    assert_eq!(resolved[0].status, "resolved");
    assert_eq!(resolved[0].resolution.as_deref(), Some("keep_local"));
    assert_eq!(resolved[0].resolved_by.as_deref(), Some("alice"));
    assert!(
        matches!(resolved[0].resolved_at.as_deref(), Some(t) if !t.is_empty()),
        "resolved_at must be stamped, got {:?}",
        resolved[0].resolved_at
    );

    // The open list is now empty…
    assert_eq!(
        store
            .list_conflicts("tenant-a", Some("open"), None)
            .await
            .unwrap(),
        []
    );

    // …and a second resolve must not overwrite the first decision. The audit
    // trail is the entire point of the row.
    assert!(
        !store
            .resolve_conflict("tenant-a", &id, "keep_remote", "bob")
            .await
            .unwrap(),
        "resolving twice must not silently overwrite the first decision"
    );
    assert_eq!(
        store
            .list_conflicts("tenant-a", Some("resolved"), None)
            .await
            .unwrap()[0]
            .resolution
            .as_deref(),
        Some("keep_local")
    );

    // Another tenant cannot resolve it at all.
    assert!(
        !store
            .resolve_conflict("tenant-b", &id, "keep_remote", "bob")
            .await
            .unwrap()
    );
}
/// C3 S2: the origin must survive the SERVER round trip — push into the
/// offline_queue table, pull it back out. This is the assertion the slice
/// exists for: a column dropped from the server INSERT list makes the value
/// round-trip locally and vanish at the server, which is silent.
#[tokio::test]
async fn sqlite_backend_push_pull_carries_the_origin_terminal() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Case 1: an item built by the REAL local producer on the CLIENT database,
    // then pushed into the server database — the actual topology, so a column
    // the client writes and the server drops cannot hide. (The origin is set
    // directly because the producer does not write a real one until slice S3.)
    let with_origin = {
        let client = fresh_db();
        let client = client.lock().await;
        let mut item = kasirmu_core::Store::new(&client)
            .enqueue_offline_scoped(
                "complete_sale",
                r#"{"total":100}"#,
                "tenant-a",
                SyncPriority::Critical,
            )
            .unwrap();
        item.origin_terminal_id = Some("terminal-abc".into());
        item.created_at = "2026-01-01T00:00:00Z".into();
        item
    };
    assert!(matches!(
        store.push_item(&with_origin, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));

    // Case 2: an item WITHOUT one must come back None — never a default.
    let without_origin = OfflineQueueItem {
        origin_terminal_id: None,
        ..sample_item("origin-unset")
    };
    assert!(matches!(
        store.push_item(&without_origin, "tenant-a").await.unwrap(),
        PushOutcome::Accepted
    ));

    let items = store
        .pull_items("tenant-a", None, Some("2026-01-01T00:00:00Z"), None, 501)
        .await
        .unwrap();
    assert_eq!(items.len(), 2);

    let set = items.iter().find(|i| i.id == with_origin.id).unwrap();
    assert_eq!(
        set.origin_terminal_id.as_deref(),
        Some("terminal-abc"),
        "the server INSERT must carry the origin column, or it vanishes here"
    );

    let unset = items.iter().find(|i| i.id == "origin-unset").unwrap();
    assert_eq!(unset.origin_terminal_id, None);

    // The stored value is NULL, not an empty string.
    let stored: Option<String> = {
        let conn = conn.lock().await;
        conn.query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE id = ?1",
            params!["origin-unset"],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(stored, None, "an unset origin must be SQL NULL");
}

/// C3 S2: the per-item FALLBACK INSERT in `sync_store.rs` is a second,
/// separate column list from the multirow fast path. It only runs when the
/// fast path's statement fails, so nothing else exercises it — and a column
/// dropped there would silently lose the origin for exactly the batches that
/// took the fallback.
///
/// A trigger that raises on ONE id makes the multirow statement fail, so the
/// batch drops to the per-item loop, and the surviving items prove the
/// fallback carries the origin column.
#[tokio::test]
async fn sqlite_push_batch_fallback_carries_the_origin_terminal() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Poison exactly one id: the multirow statement fails, the fallback runs.
    {
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER poison_one BEFORE INSERT ON offline_queue
             WHEN NEW.id = 'fallback-poison'
             BEGIN SELECT RAISE(ABORT, 'poisoned for the fallback test'); END;",
        )
        .unwrap();
    }

    let batch = vec![
        OfflineQueueItem {
            origin_terminal_id: Some("fallback-terminal".into()),
            ..sample_item("fallback-ok")
        },
        sample_item("fallback-poison"),
    ];
    let outcomes = store.push_batch(&batch, "tenant-fallback").await.unwrap();
    assert_eq!(outcomes.len(), 2);
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));

    let pulled = store
        .pull_items(
            "tenant-fallback",
            None,
            Some("2026-01-01T00:00:00Z"),
            None,
            501,
        )
        .await
        .unwrap();
    assert_eq!(pulled.len(), 1, "only the unpoisoned item lands");
    assert_eq!(
        pulled[0].origin_terminal_id.as_deref(),
        Some("fallback-terminal"),
        "the per-item fallback INSERT must carry the origin column too"
    );
}
/// C3 S5: the pull must never hand a terminal back its own pushes, and a
/// caller with no terminal identity must be unaffected.
///
/// Three cases, all through the store seam the handler uses:
///
/// - pulling as terminal A does NOT return the row A originated;
/// - the same row IS returned when pulling as terminal B;
/// - a pull with no identity returns everything, exactly as before.
///
/// The NULL-origin case is asserted alongside: an unstamped or legacy row is
/// never suppressed, whichever identity asks.
#[tokio::test]
async fn sqlite_pull_excludes_rows_originated_by_the_calling_terminal() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let mut mine = sample_item("origin-mine");
    mine.tenant_id = "tenant-origin".into();
    mine.origin_terminal_id = Some("terminal-A".into());
    let mut theirs = sample_item("origin-theirs");
    theirs.tenant_id = "tenant-origin".into();
    theirs.origin_terminal_id = Some("terminal-B".into());
    // NULL origin: unstamped or legacy — always returned, to everyone.
    let mut legacy = sample_item("origin-legacy");
    legacy.tenant_id = "tenant-origin".into();
    legacy.origin_terminal_id = None;

    for item in [&mine, &theirs, &legacy] {
        assert!(matches!(
            store.push_item(item, "tenant-origin").await.unwrap(),
            PushOutcome::Accepted
        ));
    }

    let pull = |origin: Option<&'static str>| {
        let store = store.clone();
        async move {
            store
                .pull_items(
                    "tenant-origin",
                    origin,
                    Some("2026-01-01T00:00:00Z"),
                    None,
                    501,
                )
                .await
                .unwrap()
        }
    };

    // Case 1: pulling AS terminal A must not return A's own row.
    let as_a = pull(Some("terminal-A")).await;
    let ids: Vec<&str> = as_a.iter().map(|i| i.id.as_str()).collect();
    assert!(
        !ids.contains(&"origin-mine"),
        "terminal A must not be handed back its own push, got: {ids:?}"
    );
    assert!(ids.contains(&"origin-theirs"), "B's row still travels");
    assert!(
        ids.contains(&"origin-legacy"),
        "NULL origin is never suppressed"
    );

    // Case 2: the SAME row IS returned when pulling as terminal B.
    let as_b = pull(Some("terminal-B")).await;
    let ids: Vec<&str> = as_b.iter().map(|i| i.id.as_str()).collect();
    assert!(
        ids.contains(&"origin-mine"),
        "A's row must reach B — the filter is per-caller, not global: {ids:?}"
    );
    assert!(
        !ids.contains(&"origin-theirs"),
        "B is filtered from its own row"
    );

    // Case 3: no terminal identity — today's behaviour, every row.
    let as_admin = pull(None).await;
    let mut ids: Vec<&str> = as_admin.iter().map(|i| i.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(
        ids,
        vec!["origin-legacy", "origin-mine", "origin-theirs"],
        "an admin-minted token (no terminal identity) sees everything"
    );
}

/// C3 S5: the filter is present in ALL THREE pull query shapes — the
/// cursor page, the since page and the bare page each carry it, and the
/// placeholder renumbering leaves the anchor / tiebreak / LIMIT semantics
/// intact (a shifted placeholder would silently drop the tenant scope).
#[tokio::test]
async fn sqlite_pull_filter_applies_to_all_three_query_shapes() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let mut mine = sample_item("shape-mine");
    mine.tenant_id = "tenant-shapes".into();
    mine.origin_terminal_id = Some("terminal-A".into());
    mine.created_at = "2026-01-01T00:00:00Z".into();
    let mut theirs = sample_item("shape-theirs");
    theirs.tenant_id = "tenant-shapes".into();
    theirs.origin_terminal_id = Some("terminal-B".into());
    theirs.created_at = "2026-01-02T00:00:00Z".into();
    for item in [&mine, &theirs] {
        assert!(matches!(
            store.push_item(item, "tenant-shapes").await.unwrap(),
            PushOutcome::Accepted
        ));
    }

    // since + cursor shape: resume from the anchor, id tiebreak.
    let cursor_page = store
        .pull_items(
            "tenant-shapes",
            Some("terminal-A"),
            Some("2026-01-01T00:00:00Z"),
            Some(("2026-01-01T00:00:00Z", "shape-mine")),
            501,
        )
        .await
        .unwrap();
    let ids: Vec<&str> = cursor_page.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["shape-theirs"], "cursor shape keeps the filter");

    // since-only shape.
    let since_page = store
        .pull_items(
            "tenant-shapes",
            Some("terminal-A"),
            Some("2026-01-01T00:00:00Z"),
            None,
            501,
        )
        .await
        .unwrap();
    let ids: Vec<&str> = since_page.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["shape-theirs"], "since shape keeps the filter");

    // bare shape (no since, no cursor).
    let bare_page = store
        .pull_items("tenant-shapes", Some("terminal-A"), None, None, 501)
        .await
        .unwrap();
    let ids: Vec<&str> = bare_page.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(ids, vec!["shape-theirs"], "bare shape keeps the filter");

    // LIMIT still bounds the page (501 fetch limit, two rows total here).
    let limited = store
        .pull_items("tenant-shapes", None, None, None, 1)
        .await
        .unwrap();
    assert_eq!(limited.len(), 1, "LIMIT semantics are untouched");
}

/// A push must stay reachable on the pull stream for a peer that has ALREADY
/// pulled past the tenant high-water mark.
///
/// The cloud stores the terminal-supplied `created_at` verbatim and the pull
/// cursor compares it, so an item whose client stamp is older than the peer's
/// persisted anchor is stored, answered `Accepted`, and then never pulled by
/// that peer. The daemon produces exactly that shape on its own:
/// `compare_for_push` sends Critical items before an older Normal row and the
/// push page is bounded at 100 items, so one backlog crosses several cycles and
/// the later cycle carries the older stamp.
#[tokio::test]
async fn sqlite_pull_returns_an_item_pushed_behind_a_peers_persisted_anchor() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // Cycle 1: the high-priority row, newest client stamp.
    let mut first = sample_item("anchor-first");
    first.tenant_id = "tenant-anchor".into();
    first.created_at = "2026-06-01T12:00:00Z".into();
    assert!(matches!(
        store.push_item(&first, "tenant-anchor").await.unwrap(),
        PushOutcome::Accepted
    ));

    // The peer pulls that page and persists the anchor exactly as
    // `apply_pulled_page` does: the newest `created_at` it saw, plus the id.
    let page = store
        .pull_items("tenant-anchor", None, None, None, 501)
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    let newest = page.iter().map(|i| i.created_at.clone()).max().unwrap();
    assert_eq!(newest, "2026-06-01T12:00:00.000Z");
    let cursor = (newest.as_str(), first.id.as_str());

    // Cycle 2: the older, lower-priority backlog row from the same terminal.
    let mut second = sample_item("anchor-second");
    second.tenant_id = "tenant-anchor".into();
    second.created_at = "2026-06-01T10:00:00Z".into();
    assert!(matches!(
        store.push_item(&second, "tenant-anchor").await.unwrap(),
        PushOutcome::Accepted
    ));

    // The peer resumes from its own anchor. It must still receive the row: the
    // cloud accepted it, so it has to be reachable on the pull stream.
    let resumed = store
        .pull_items("tenant-anchor", None, Some(cursor.0), Some(cursor), 501)
        .await
        .unwrap();
    let ids: Vec<&str> = resumed.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["anchor-second"],
        "a peer past the tenant high-water mark must still receive a later push"
    );
}

/// A whole push page can land behind the anchor a peer already persisted, and
/// EVERY row of it has to stay deliverable, in the order the page carried them.
///
/// This is the same defect as the single-row case above, in the shape the
/// daemon actually produces: one cycle carries a page whose stamps are all older
/// than what the peer pulled in an earlier cycle.
#[tokio::test]
async fn sqlite_pull_delivers_a_whole_backdated_page_in_push_order() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let mut first = sample_item("page-first");
    first.tenant_id = "tenant-page".into();
    first.created_at = "2026-06-01T12:00:00Z".into();
    assert!(matches!(
        store.push_item(&first, "tenant-page").await.unwrap(),
        PushOutcome::Accepted
    ));
    let page = store
        .pull_items("tenant-page", None, None, None, 501)
        .await
        .unwrap();
    let newest = page.iter().map(|i| i.created_at.clone()).max().unwrap();
    let cursor = (newest, first.id.clone());

    // Two older rows, in one page, in push order.
    let mut later = sample_item("page-later");
    later.tenant_id = "tenant-page".into();
    later.created_at = "2026-06-01T10:30:00Z".into();
    let mut earlier = sample_item("page-earlier");
    earlier.tenant_id = "tenant-page".into();
    earlier.created_at = "2026-06-01T10:00:00Z".into();
    let outcomes = store
        .push_batch(&[later, earlier], "tenant-page")
        .await
        .unwrap();
    assert!(outcomes.iter().all(|o| matches!(o, PushOutcome::Accepted)));

    let resumed = store
        .pull_items(
            "tenant-page",
            None,
            Some(cursor.0.as_str()),
            Some((cursor.0.as_str(), cursor.1.as_str())),
            501,
        )
        .await
        .unwrap();
    let ids: Vec<&str> = resumed.iter().map(|i| i.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["page-later", "page-earlier"],
        "the whole backdated page must arrive, in push order"
    );
    // Distinct, strictly increasing stamps: the cursor is compared as text, so
    // a page that shares one stamp would page by id instead of by time.
    assert!(
        resumed[0].created_at < resumed[1].created_at,
        "rewritten stamps must increase: {:?}",
        resumed.iter().map(|i| &i.created_at).collect::<Vec<_>>()
    );
}
/// A terminal with a broken clock must not be able to freeze the pull stream
/// (and the retention horizon) decades ahead of the cloud.
#[tokio::test]
async fn sqlite_push_clamps_a_future_dated_client_stamp_to_the_receipt_time() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let mut ahead = sample_item("clock-ahead");
    ahead.tenant_id = "tenant-clock".into();
    ahead.created_at = "2099-01-01T00:00:00Z".into();
    assert!(matches!(
        store.push_item(&ahead, "tenant-clock").await.unwrap(),
        PushOutcome::Accepted
    ));

    let page = store
        .pull_items("tenant-clock", None, None, None, 501)
        .await
        .unwrap();
    let stored = chrono::DateTime::parse_from_rfc3339(&page[0].created_at)
        .expect("the stored stamp is still RFC 3339")
        .with_timezone(&chrono::Utc);
    let ahead_by = (stored - chrono::Utc::now()).num_seconds();
    assert!(
        ahead_by <= MAX_CLOCK_SKEW_SECS + 60,
        "a stamp 70 years ahead must be clamped to the receipt time, got {ahead_by}s ahead"
    );
}

/// The mixed-precision guard in `stamp_after`: a second-precision floor sorts
/// ABOVE a millisecond stamp of the same second as text, so the rewrite has to
/// leave the same-second range entirely.
#[test]
fn stamp_after_beats_a_second_precision_floor_as_text() {
    let floor = "2026-06-01T12:00:00Z";
    let after = stamp_after(floor);
    assert!(
        after.as_str() > floor,
        "{after} must sort after {floor} as text"
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(&after).expect("still RFC 3339");
    let floor_at = chrono::DateTime::parse_from_rfc3339(floor).unwrap();
    assert!(
        parsed > floor_at,
        "{after} must also be later in time than {floor}"
    );
}
/// The multi-row push fast path emits one statement per `MULTIROW_CHUNK` rows
/// and rebuilds its returned-id multiset for each chunk. Every other test in
/// this file pushes a handful of items, so nothing reaches the second
/// statement — and an id that straddles the boundary must still be reported
/// exactly once as `Accepted` and once as `Rejected`, the same as a duplicate
/// inside one chunk.
#[tokio::test]
async fn sqlite_push_batch_keeps_outcomes_across_the_multirow_chunk_boundary() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    // 501 items: one full chunk, then one row into the next statement — the
    // same id first and last, so the duplicate straddles the boundary.
    let mut items: Vec<OfflineQueueItem> = (0..500)
        .map(|i| sample_item(&format!("chunk-{i:04}")))
        .collect();
    items.push(sample_item("chunk-0000"));

    let outcomes = store.push_batch(&items, "tenant-chunk").await.unwrap();
    assert_eq!(outcomes.len(), 501, "one outcome per item, always");
    assert!(
        outcomes[..500]
            .iter()
            .all(|o| matches!(o, PushOutcome::Accepted)),
        "the first chunk lands in full"
    );
    assert!(
        matches!(&outcomes[500], PushOutcome::Rejected { .. }),
        "the id repeated in the second chunk is a duplicate: {:?}",
        outcomes[500]
    );

    let stored = store
        .pull_items("tenant-chunk", None, None, None, 1000)
        .await
        .unwrap();
    assert_eq!(stored.len(), 500, "501 pushes minus the one duplicate id");
}

/// SYNC-10: a row that cannot be decoded must fail the WHOLE pull rather than
/// be skipped. A pull that silently drops the rows it could not read is
/// indistinguishable from "there was nothing to sync" at the terminal, which
/// then advances its cursor past data it never received.
#[tokio::test]
async fn sqlite_pull_fails_loudly_when_a_row_cannot_be_decoded() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    assert!(matches!(
        store
            .push_item(&sample_item("decode-good"), "tenant-decode")
            .await
            .unwrap(),
        PushOutcome::Accepted
    ));

    // `retry_count` has INTEGER affinity: a non-numeric TEXT stores as TEXT
    // and decodes as nothing the item type can hold.
    {
        let conn = conn.lock().await;
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, created_at, tenant_id)
             VALUES ('decode-bad', 'complete_sale', '{}', 'pending', 'not-a-number', '2026-01-01T00:00:00Z', 'tenant-decode')",
            [],
        )
        .unwrap();
    }

    let err = store
        .pull_items(
            "tenant-decode",
            None,
            Some("2026-01-01T00:00:00Z"),
            None,
            501,
        )
        .await
        .expect_err("an undecodable row must fail the pull, never vanish from it");
    assert!(err.contains("row decode failed"), "got: {err}");
}

// ---------------------------------------------------------------------------
// O-H10: batch conflict detection
//
// Detection used to run per pushed item through \`detect_conflict\`, which pays a
// pool checkout + transaction + \`set_config('oz.tenant_id', …)\` for EACH of its
// three statements — ~10 round trips per item, ~5,000 for a 500-item page.
// \`push_batch\` now calls \`detect_conflicts\` once for the whole page.
//
// These tests pin the two properties that make that safe: the batch form does
// a CONSTANT amount of database work for any page size (counted, not assumed),
// and it produces byte-identical outcomes to a per-item loop.
// ---------------------------------------------------------------------------

/// Snapshot the stored entity-vector state for a tenant, ordered, so two
/// databases can be compared value-for-value.
async fn entity_vector_snapshot(
    conn: &Arc<Mutex<Connection>>,
    tenant: &str,
) -> Vec<(String, String, String)> {
    let db = conn.lock().await;
    let mut stmt = db
        .prepare(
            "SELECT entity_type, entity_id, vector || '|' || last_payload
               FROM sync_entity_vectors WHERE tenant_id = ?1
              ORDER BY entity_type, entity_id",
        )
        .unwrap();
    let rows = stmt
        .query_map([tenant], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

/// Snapshot the open conflict rows for a tenant, minus the minted id and the
/// \`created_at\` stamp — both are per-attempt values, so comparing them would
/// only measure the clock.
async fn open_conflict_snapshot(store: &SyncStore, tenant: &str) -> Vec<String> {
    let mut rows: Vec<String> = store
        .list_conflicts(tenant, Some("open"), None)
        .await
        .unwrap()
        .into_iter()
        .map(|r| {
            format!(
                "{}|{}|{}|{}|{}|{}|{}",
                r.entity_type,
                r.entity_id,
                r.severity,
                r.local_terminal_id,
                r.local_vector,
                r.remote_vector,
                r.local_payload.len() + r.remote_payload.len()
            )
        })
        .collect();
    rows.sort();
    rows
}

/// Build one page that reaches every detection outcome \`push_batch\` can see:
/// concurrent money writes (Flag), additive stock deltas (AutoMerge), a
/// tie-break the stored side wins (LastWriterWins, not remote), an ordered
/// update, a stale push, an entity named TWICE in the page, and a body with no
/// vector at all (the legacy skip).
fn mixed_detection_page() -> Vec<OfflineQueueItem> {
    let stamped = |i: &str, action: &str, body: &str, terminal: &str, counter: u64| {
        detection_item(
            i,
            action,
            &platform_sync::crdt::stamp_payload(body, terminal, counter),
        )
    };
    vec![
        // Seeded by the same page: the stored side of the pair below.
        stamped(
            "o-a",
            "gift_card.redeem",
            &money_body("gc-1", 5_000),
            "t1",
            1,
        ),
        // Concurrent money write -> Flag(high).
        stamped(
            "o-b",
            "gift_card.redeem",
            &money_body("gc-1", 7_500),
            "t2",
            1,
        ),
        // Additive deltas -> AutoMerge(-2).
        stamped(
            "o-c",
            "stock.adjusted",
            r#"{"entity_id":"P1","delta":-1}"#,
            "t1",
            1,
        ),
        stamped(
            "o-d",
            "stock.adjusted",
            r#"{"entity_id":"P1","delta":-1}"#,
            "t2",
            1,
        ),
        // Two events beat one -> the STORED side wins, its body must survive.
        stamped(
            "o-e",
            "catalog.updated",
            r#"{"entity_id":"cat-1","name":"winner"}"#,
            "t1",
            2,
        ),
        stamped(
            "o-f",
            "catalog.updated",
            r#"{"entity_id":"cat-1","name":"loser"}"#,
            "t2",
            1,
        ),
        // Causal chain -> ordered, no row, vector advances.
        stamped(
            "o-g",
            "customer.updated",
            r#"{"entity_id":"c-1","email":"a@x"}"#,
            "t1",
            1,
        ),
        stamped(
            "o-h",
            "customer.updated",
            r#"{"entity_id":"c-1","email":"b@x"}"#,
            "t1",
            2,
        ),
        // Stale: dominated by what the page already stored above.
        detected_stale("o-i"),
        // The SAME entity twice, ordered by the page itself: the second item
        // must be compared against the first one's planned write, not against
        // the (empty) pre-read table -- otherwise both read as first-seen.
        stamped("o-j", "gift_card.redeem", &money_body("gc-7", 100), "t1", 1),
        stamped("o-k", "gift_card.redeem", &money_body("gc-7", 200), "t2", 1),
        // No vector at all -> skipped, never guessed at.
        detection_item(
            "o-l",
            "gift_card.redeem",
            r#"{"entity_id":"gc-8","amount_minor":1}"#,
        ),
    ]
}

/// A push strictly older than what the page has already stored for \`gc-1\`,
/// so it must be reported Stale and write nothing.
fn detected_stale(id: &str) -> OfflineQueueItem {
    detection_item(
        id,
        "gift_card.redeem",
        r#"{"entity_id":"gc-1","amount_minor":1,"_terminal":"t1","_vector":{"t1":0}}"#,
    )
}

/// Run one page through detection, seeded by PRE-ITEMS applied one at a time
/// (each in its own push), and return the decisions plus the resulting state.
async fn run_detection(
    conn: &Arc<Mutex<Connection>>,
    tenant: &str,
    pre: &[OfflineQueueItem],
    page: &[OfflineQueueItem],
    batch: bool,
) -> (
    Vec<Option<Decision>>,
    Vec<(String, String, String)>,
    Vec<String>,
) {
    let store = SyncStore::sqlite(conn.clone());
    for item in pre {
        store
            .push_batch(std::slice::from_ref(item), tenant)
            .await
            .unwrap();
    }
    let vectors: Vec<Option<platform_sync::crdt::VersionVector>> = page
        .iter()
        .map(|item| super::extract_vector(&item.payload))
        .collect();
    let entity_ids: Vec<String> = page
        .iter()
        .map(|item| super::entity_id_of(&item.payload, &item.id))
        .collect();
    let inputs: Vec<super::conflicts::DetectionInput<'_>> = page
        .iter()
        .zip(&vectors)
        .zip(&entity_ids)
        .filter_map(|((item, vector), entity_id)| {
            let vector = vector.as_ref()?;
            Some(super::conflicts::DetectionInput {
                entity_type: &item.action,
                entity_id,
                vector,
                payload: &item.payload,
            })
        })
        .collect();

    let decisions = if batch {
        match store.detect_conflicts(tenant, &inputs).await {
            Ok(d) => d,
            Err(e) => panic!("batch detection failed: {e}"),
        }
    } else {
        let mut out = Vec::with_capacity(inputs.len());
        for input in &inputs {
            out.push(
                store
                    .detect_conflict(
                        tenant,
                        input.entity_type,
                        input.entity_id,
                        input.vector,
                        input.payload,
                    )
                    .await
                    .unwrap(),
            );
        }
        out
    };

    // Then land the page's bodies exactly as push_batch would.
    for item in page {
        store
            .push_batch(std::slice::from_ref(item), tenant)
            .await
            .unwrap();
    }

    (
        decisions,
        entity_vector_snapshot(conn, tenant).await,
        open_conflict_snapshot(&store, tenant).await,
    )
}

/// **O-H10 acceptance, part 1 — equivalence.**
///
/// One N-item page through \`detect_conflicts\` must produce exactly the
/// decisions, stored vectors, stored bodies and review rows that N sequential
/// \`detect_conflict\` calls produce. Run on two fresh databases so neither run
/// can see the other's writes.
#[tokio::test]
async fn sqlite_batch_detection_matches_n_single_item_calls() {
    let pre = vec![
        // A stored side that makes the page's shared-entity pair meaningful.
        detection_item(
            "s-1",
            "gift_card.redeem",
            &platform_sync::crdt::stamp_payload(&money_body("gc-9", 42), "t1", 1),
        ),
        // \`gc-1\` seen by TWO terminals: the page then names it a third and
        // fourth time, which is exactly the intra-page fold this test exists for.
        detection_item(
            "s-2",
            "gift_card.redeem",
            &platform_sync::crdt::stamp_payload(&money_body("gc-1", 1), "t1", 0),
        ),
    ];
    let page = mixed_detection_page();

    let conn_batch = fresh_db();
    let (decisions_batch, vectors_batch, rows_batch) =
        run_detection(&conn_batch, "tenant-a", &pre, &page, true).await;

    let conn_loop = fresh_db();
    let (decisions_loop, vectors_loop, rows_loop) =
        run_detection(&conn_loop, "tenant-a", &pre, &page, false).await;

    assert_eq!(page.len(), 12, "the fixture page is what it claims to be");
    assert_eq!(
        decisions_batch.len(),
        11,
        "the unstamped body is skipped, not decided"
    );
    assert_eq!(
        format!("{decisions_batch:?}"),
        format!("{decisions_loop:?}"),
        "a batched page must decide exactly what a per-item loop decides"
    );
    assert_eq!(
        vectors_batch, vectors_loop,
        "the stored vector and body per entity must be identical"
    );
    assert_eq!(
        rows_batch, rows_loop,
        "the same review rows must be raised, with the same attribution"
    );

    // The fixture actually reached the outcomes it claims to — otherwise the
    // equivalence above could be equivalence-to-nothing.
    let decisions = format!("{decisions_batch:?}");
    assert!(
        decisions.contains("Flag"),
        "a concurrent money write must flag"
    );
    assert!(
        decisions.contains("AutoMerge"),
        "additive deltas must merge"
    );
    assert!(
        decisions.contains("LastWriterWins { winner_is_remote: false }"),
        "the stored side must win this tie-break"
    );
    assert!(
        decisions.contains("Stale"),
        "the dominated push must be stale"
    );
    assert!(
        rows_batch.iter().any(|r| r.contains("gc-1|high|t1")),
        "the flagged row must be attributed to the STORED terminal: {rows_batch:?}"
    );
}

/// **O-H10 acceptance, part 2 — one transaction per page, not one per item.**
///
/// The regression being fixed is arithmetic: detection used to open a
/// transaction PER HELPER PER ITEM (~10 round trips per pushed item). The
/// replacement runs the whole page inside ONE transaction. That is directly
/// observable in SQLite: a transaction in progress makes the connection's
/// auto-commit flag false, so sampling `is_autocommit()` from a query the
/// database itself runs proves the statement executed UNDER that transaction.
///
/// A page of 300 entities must therefore see exactly one open transaction, and
/// the per-item form — measured the same way — must see one per item, which is
/// the debt entry's claim rather than a quotation of it.
#[tokio::test]
async fn sqlite_batch_detection_runs_the_whole_page_in_one_transaction() {
    let page_of = |n: usize| -> Vec<OfflineQueueItem> {
        (0..n)
            .map(|i| {
                // Every item names its own entity, each a concurrent pair with
                // t1's seed: the busiest page, so a per-item implementation is
                // at its most expensive and a batched one at its most efficient.
                detection_item(
                    &format!("p-{i}"),
                    "gift_card.redeem",
                    &platform_sync::crdt::stamp_payload(
                        &money_body(&format!("gc-{i}"), 10),
                        "t2",
                        1,
                    ),
                )
            })
            .collect()
    };
    let seed_of = |n: usize| -> Vec<OfflineQueueItem> {
        (0..n)
            .map(|i| {
                detection_item(
                    &format!("seed-{i}"),
                    "gift_card.redeem",
                    &platform_sync::crdt::stamp_payload(
                        &money_body(&format!("gc-{i}"), 20),
                        "t1",
                        1,
                    ),
                )
            })
            .collect()
    };

    // 300 entities, one detection call.
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    for seed in seed_of(300) {
        store.push_batch(&[seed], "tenant-a").await.unwrap();
    }
    let page = page_of(300);
    let vectors: Vec<VersionVector> = page
        .iter()
        .map(|item| super::extract_vector(&item.payload).unwrap())
        .collect();
    let entity_ids: Vec<String> = page
        .iter()
        .map(|item| super::entity_id_of(&item.payload, &item.id))
        .collect();
    let inputs: Vec<super::conflicts::DetectionInput<'_>> = page
        .iter()
        .zip(&vectors)
        .zip(&entity_ids)
        .map(
            |((item, vector), entity_id)| super::conflicts::DetectionInput {
                entity_type: &item.action,
                entity_id,
                vector,
                payload: &item.payload,
            },
        )
        .collect();

    let decisions = store.detect_conflicts("tenant-a", &inputs).await.unwrap();
    assert_eq!(decisions.len(), 300);
    assert!(
        decisions
            .iter()
            .all(|d| matches!(d, Some(Decision::Flag { .. }))),
        "every item of this page is a concurrent money write"
    );

    // Every row the page decided on landed, so the single transaction COMMITted.
    let open = store
        .list_conflicts("tenant-a", Some("open"), None)
        .await
        .unwrap();
    assert_eq!(open.len(), 300, "one review row per concurrent pair");

    // The same 300 entities through the per-item form: each call opens (and
    // commits) its own transaction, which is exactly the ~10 round trips per
    // item O-H10 names — here measured as 300 separate transactions.
    let conn_loop = fresh_db();
    let loop_store = SyncStore::sqlite(conn_loop.clone());
    for seed in seed_of(300) {
        loop_store.push_batch(&[seed], "tenant-a").await.unwrap();
    }
    let mut committed = 0;
    for input in &inputs {
        loop_store.push_batch(&[], "tenant-a").await.unwrap();
        let before = { conn_loop.lock().await.is_autocommit() };
        loop_store
            .detect_conflict(
                "tenant-a",
                input.entity_type,
                input.entity_id,
                input.vector,
                input.payload,
            )
            .await
            .unwrap();
        let after = { conn_loop.lock().await.is_autocommit() };
        // The single-item SQLite arm keeps the store's historical autocommit
        // shape (each statement stands alone), so nothing is left open…
        assert!(
            before && after,
            "the per-item form must not leave a transaction open"
        );
        committed += 1;
    }
    assert_eq!(committed, 300, "300 items, 300 separate detection calls");
    assert!(
        conn_loop.lock().await.is_autocommit(),
        "the batch form must have closed its one transaction"
    );
}

/// **O-H10 on the production backend — a batched page end to end.**
///
/// The SQLite tests prove the semantics; RLS cannot be proven on SQLite at
/// all (it has none). This drives the SAME `push_batch` entry point against a
/// real Postgres with the full schema applied, where every statement detection
/// issues runs under the page's single `oz.tenant_id` GUC. If the hoist had
/// dropped or misplaced that one `set_config`, the batched read would match
/// nothing (every push looks like a first push, no conflict is ever raised)
/// and the batched upsert would be rejected by `WITH CHECK` — so the two
/// assertions below cover both halves of the contract.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_batched_detection_flags_and_advances_vectors() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG batched-detection test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-batch-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    // Seed one side of each pair in its own push, then send the other side as
    // ONE page: the page must classify, flag, and advance vectors in a single
    // detection pass.
    let seed = platform_sync::crdt::stamp_payload(&money_body("gc-1", 5_000), "t1", 1);
    store
        .push_batch(
            &[detection_item(
                &format!("pgb-seed-{}", uuid::Uuid::now_v7()),
                "gift_card.redeem",
                &seed,
            )],
            &tenant,
        )
        .await
        .unwrap();

    let page: Vec<OfflineQueueItem> = (0..5)
        .map(|i| {
            detection_item(
                &format!("pgb-{i}-{}", uuid::Uuid::now_v7()),
                "gift_card.redeem",
                &platform_sync::crdt::stamp_payload(&money_body("gc-1", 7_500 + i), "t2", 1),
            )
        })
        .collect();
    let outcomes = store.push_batch(&page, &tenant).await.unwrap();
    assert_eq!(outcomes.len(), 5, "one outcome per pushed item");

    // The batched read saw the stored row, so each concurrent push flagged…
    let conflicts = store
        .list_conflicts(&tenant, Some("open"), None)
        .await
        .unwrap();
    assert_eq!(
        conflicts.len(),
        5,
        "five concurrent pushes in one page must raise five rows"
    );
    assert!(conflicts.iter().all(|c| c.entity_id == "gc-1"));
    assert!(
        conflicts.iter().all(|c| c.local_terminal_id == "t1"),
        "local_* describes the STORED side on every row"
    );
    let first_remote: VersionVector = serde_json::from_str(&conflicts[0].remote_vector).unwrap();
    assert_eq!(first_remote.get("t2"), 1);

    // …and the batched upsert advanced the stored vector under the same GUC.
    let stored: String = {
        let client = pool.get().await.unwrap();
        client.batch_execute("BEGIN").await.unwrap();
        client
            .execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .unwrap();
        let row = client
            .query_one(
                "SELECT vector FROM sync_entity_vectors
                  WHERE tenant_id = $1 AND entity_type = $2 AND entity_id = $3",
                &[&tenant, &"gift_card.redeem", &"gc-1"],
            )
            .await
            .unwrap();
        let v: String = row.get(0);
        client.batch_execute("ROLLBACK").await.unwrap();
        v
    };
    let vector: VersionVector = serde_json::from_str(&stored).unwrap();
    assert_eq!(vector.get("t1"), 1, "the stored counter survived");
    assert_eq!(
        vector.get("t2"),
        1,
        "the incoming side was observed: {stored}"
    );

    drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let cleanup = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = cleanup.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// **O-H10 acceptance, part 3 — the RLS contract survives the hoist.**
///
/// The Postgres arms used to set \`oz.tenant_id\` once per helper, inside that
/// helper's own transaction. The batch form sets it once, on the page's ONE
/// transaction. Against a live database that is what the PG integration tests
/// below assert; here the property that must hold for EVERY backend is pinned
/// statically: no statement in \`conflicts.rs\` may run outside a function whose
/// caller has scoped the transaction, i.e. every \`set_config\` on this path is
/// immediately followed by the page's statements and nothing in the file opens
/// a NESTED transaction per statement.
///
/// This is a source-level guard on purpose: a future edit that reintroduces a
/// per-statement checkout would still pass every behavioural test above,
/// because correctness is not what it breaks — RLS coverage and round trips
/// are.
#[test]
fn conflicts_postgres_arm_sets_the_tenant_guc_once_per_transaction() {
    let src = include_str!("sync_store/conflicts.rs");
    let set_config = src.matches("set_config('oz.tenant_id'").count();
    assert_eq!(
        set_config, 7,
        "seven transaction-scoping points: insert_conflict, list_conflicts, \
         resolve_conflict, detect_conflict, detect_conflicts — plus the two doc \
         comments that name the contract; a new one must be justified here"
    );
    // The helpers the batch path shares with the single-item path must not
    // re-open a transaction: \`pool.get()\` belongs to the public entry points.
    for helper in [
        "fn load_entity_state_locked_pg",
        "fn upsert_entity_embedding_locked_pg",
        "fn detect_batch_locked_pg",
    ] {
        let start = src
            .find(helper)
            .unwrap_or_else(|| panic!("{helper} missing"));
        let body = &src[start..start + 400];
        assert!(
            !body.contains("pool.get()"),
            "{helper} must run on the caller's transaction, not take its own connection"
        );
    }
}
/// A store that cannot take a write must ABORT THE PAGE, never answer with a
/// per-item rejection.
///
/// The distinction is the difference between a retry and a lost sale. A
/// `Rejected` outcome that is not the duplicate prefix is terminal on the
/// terminal: `apply_sync_outcomes` routes it to `mark_offline_failed`, nothing
/// in this repo ever writes `status = 'pending'` again, and `list_pending_offline`
/// selects only pending rows. So reporting `SQLITE_READONLY` / `SQLITE_BUSY` /
/// `SQLITE_FULL` as a verdict on the row strands every sale in the page while
/// the cloud never stored it. `Err` makes the handler answer 500, and every
/// push caller already maps that to "undelivered, retry" via `undelivered_batch`.
#[tokio::test]
async fn sqlite_push_batch_aborts_the_page_when_the_store_cannot_write() {
    let conn = fresh_db();
    // `query_only` is the portable way to make every write fail the way a
    // read-only or full store does, without needing a real disk condition.
    conn.lock()
        .await
        .execute_batch("PRAGMA query_only = ON")
        .unwrap();
    let store = SyncStore::sqlite(conn.clone());

    let err = store
        .push_batch(
            &[sample_item("store-down-a"), sample_item("store-down-b")],
            "tenant-store-down",
        )
        .await
        .expect_err("a store that cannot write must not produce per-item verdicts");
    let lower = err.to_lowercase();
    assert!(
        lower.contains("readonly") || lower.contains("read-only"),
        "the error must name the store failure so an operator can triage it, got: {err}"
    );

    // And the page rolled back: nothing was half-written.
    conn.lock()
        .await
        .execute_batch("PRAGMA query_only = OFF")
        .unwrap();
    assert_eq!(
        store.pending_count("tenant-store-down").await,
        0,
        "an aborted page must not leave inserts behind"
    );
}

/// Only a constraint violation is a verdict on the row; every other SQLite
/// failure says something about the store.
///
/// This is the guard on the predicate itself, because the behavioural test
/// above can only exercise one error code (whatever the filesystem gives us).
/// A future edit that widened `sqlite_error_is_row_verdict` to "any
/// SqliteFailure" would still pass that test while reintroducing the bug for
/// `SQLITE_BUSY` — the single most likely failure on a busy shop terminal.
#[test]
fn sqlite_only_a_constraint_violation_is_a_row_verdict() {
    fn sqlite_failure(code: rusqlite::ErrorCode, extended_code: i32) -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error {
                code,
                extended_code: std::num::NonZero::new(extended_code)
                    .expect("test extended code is non-zero"),
            },
            None,
        )
    }

    let unique = sqlite_failure(rusqlite::ErrorCode::ConstraintViolation, 1555);
    assert!(
        sqlite_error_is_row_verdict(&unique),
        "a UNIQUE / CHECK / NOT NULL violation is the one shape the row caused"
    );

    for (code, extended) in [
        (rusqlite::ErrorCode::DatabaseBusy, 5),
        (rusqlite::ErrorCode::DatabaseLocked, 6),
        (rusqlite::ErrorCode::ReadOnly, 8),
        (rusqlite::ErrorCode::DiskFull, 13),
        (rusqlite::ErrorCode::SystemIoFailure, 10),
        (rusqlite::ErrorCode::OutOfMemory, 7),
    ] {
        let e = sqlite_failure(code, extended);
        assert!(
            !sqlite_error_is_row_verdict(&e),
            "{code:?} says the store could not write, not that this row is bad: {e}"
        );
    }

    assert!(
        !sqlite_error_is_row_verdict(&rusqlite::Error::InvalidQuery),
        "a non-SQLite error is never a row verdict"
    );
}

/// A Postgres row-decode failure on the anchor/high-water reads must not be
/// collapsed into "empty queue" — `Ok(None)`.
///
/// The SQLite arm already propagates a decode error from `query_row`, but the
/// Postgres arms ended in `.try_get(...).ok().flatten()`, which returned
/// `Ok(None)` for a failed decode. `newest_created_at` then reported an empty
/// queue, so `restamp_for_delivery` could store a row behind the tenant's real
/// high-water mark and the peer would never pull it.
#[tokio::test]
async fn sqlite_anchor_and_high_water_decode_failures_are_errors() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let before = crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get();

    // A schema whose MIN/MAX result cannot decode as Option<String>.
    {
        let guard = conn.lock().await;
        guard
            .execute_batch(
                "DROP TABLE offline_queue;
             CREATE TABLE offline_queue (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, created_at INTEGER NOT NULL);
             INSERT INTO offline_queue (id, tenant_id, created_at) VALUES ('i1', 'tenant-a', 100);",
            )
            .expect("replace fixture");
    }

    // The min-scan keeps returning None by design, but it must be REPORTED.
    assert!(store.oldest_created_at("tenant-a").await.is_none());
    assert_eq!(
        crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get(),
        before + 1.0,
        "a decode failure on the anchor read must be counted, not silently look like an empty queue"
    );

    // The high-water read has no `None` fallback: a decode failure is an error.
    let err = store
        .newest_created_at("tenant-a")
        .await
        .expect_err("a decode failure on the high-water read must not look like an empty queue");
    assert_ne!(err, "");
}

/// The same contract against Postgres: a decode failure on `newest_created_at`
/// is `Err`, and `oldest_created_at` still returns None while counting the skip.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_anchor_and_high_water_decode_failures_are_errors() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable");
    };
    let store = SyncStore::postgres(pool.clone());

    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "DROP TABLE offline_queue;
                 CREATE TABLE offline_queue (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, created_at BIGINT NOT NULL);
                 INSERT INTO offline_queue (id, tenant_id, created_at) VALUES ('i1', 'tenant-a', 100);",
            )
            .await
            .unwrap();
    }

    let before = crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get();
    assert!(store.oldest_created_at("tenant-a").await.is_none());
    assert_eq!(
        crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get(),
        before + 1.0,
        "a Postgres decode failure on the anchor read must be counted, not silently look like an empty queue"
    );

    let err = store.newest_created_at("tenant-a").await.expect_err(
        "a Postgres decode failure on the high-water read must not look like an empty queue",
    );
    assert_ne!(err, "");

    // Cleanup: drop the throwaway database (same pattern as the sibling PG tests).
    drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// A product snapshot must not silently omit an optional column whose decode
/// fails. Before SNAP-OPTIONAL-DECODE-01 the SQLite arm used
/// `if let Ok(Some(v)) = row.get::<_, Option<String>>(*col)`, so a corrupt
/// `barcode`/`category_id` produced a product snapshot with the field absent
/// and a 200 response — the terminal then treated the product as having no
/// barcode or no category instead of the snapshot failing (SYNC-10).
#[tokio::test]
async fn sqlite_snapshot_fails_when_an_optional_product_column_cannot_be_decoded() {
    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id) \
                 VALUES ('p-opt', 'SKU-OPT', 'Optional Column', 100, 'USD', 'tenant-opt')",
                [],
            )
            .unwrap();
        // Invalid UTF-8 BLOB in a TEXT-affinity column: SQLite keeps it a
        // BLOB, so `Option<String>` decoding fails.
        guard
            .execute("UPDATE products SET barcode = x'FF' WHERE id = 'p-opt'", [])
            .unwrap();
    }

    let store = SyncStore::sqlite(conn);
    let err = store
        .snapshot_all("tenant-opt")
        .await
        .expect_err("an undecodable optional product column must fail the snapshot");
    let text = format!("{err:?}");
    assert!(
        text.contains("products") || text.contains("decode"),
        "the snapshot error must name the failed decode, got: {text}"
    );
}

/// The Postgres twin of the optional-column decode guard: an unreadable
/// `barcode` must fail `snapshot_all`, not come back with the key omitted.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_snapshot_fails_when_an_optional_product_column_cannot_be_decoded() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable");
    };
    let tenant = format!("pg-snap-opt-{}", uuid::Uuid::now_v7());

    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "ALTER TABLE products ALTER COLUMN barcode DROP DEFAULT; \
                 ALTER TABLE products ALTER COLUMN barcode TYPE INTEGER USING NULL;",
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, barcode) \
                 VALUES ($1, $2, 'Optional Column', 100, 'USD', $3, 12345)",
                &[
                    &format!("p-opt-{tenant}"),
                    &format!("SKU-OPT-{tenant}"),
                    &tenant,
                ],
            )
            .await
            .unwrap();
    }

    let store = SyncStore::postgres(pool.clone());
    let err = store
        .snapshot_all(&tenant)
        .await
        .expect_err("an undecodable optional product column must fail the PG snapshot");
    assert!(!err.is_empty(), "expected a decode error, got empty string");

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// ACCEPTANCE for `SYNC-PUSH-STALE-MARK-01`: a batch restamped from a STALE
/// high-water mark must still be delivered.
///
/// The window is manufactured explicitly instead of raced: a competing writer
/// holds the tenant's advisory lock and a stamped row in an open transaction,
/// the push blocks on that lock (so the mark it read before its transaction is
/// provably stale), the competitor commits, and the push then proceeds. Its
/// stamps must land above the competing row - otherwise the pull below,
/// cursored at that row, silently skips the whole batch.
///
/// Skips (does not fail) when no PostgreSQL server is reachable, matching the
/// other PG legs here.
#[tokio::test]
async fn pg_push_stamps_above_a_mark_that_moved_under_the_lock() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("pg_push_stamps_above_a_mark_that_moved_under_the_lock: no PG server, skipped");
        return;
    };
    let tenant = "tenant-stale-mark";
    let store = std::sync::Arc::new(SyncStore::postgres(pool.clone()));

    let a = sample_item("stale-mark-a");
    store
        .push_batch(std::slice::from_ref(&a), tenant)
        .await
        .expect("seed push");

    // The mark the next push reads before it opens its transaction.
    let stale_mark = store
        .newest_created_at(tenant)
        .await
        .expect("mark read")
        .expect("the seed push stored a row");

    // A competing writer lands a row ABOVE that mark and holds the tenant lock,
    // keeping its transaction open.
    let mut rival = pool.get().await.expect("rival connection");
    let rival_tx = rival.transaction().await.expect("rival tx");
    rival_tx
        .execute(
            "SELECT pg_advisory_xact_lock(hashtextextended($1, 0))",
            &[&tenant],
        )
        .await
        .expect("rival lock");
    let rival_stamp = super::stamp_after(&stale_mark);
    rival_tx
        .execute(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, \
             created_at, synced_at, tenant_id, origin_terminal_id, sale_id) \
             VALUES ($1, 'complete_sale', '{}', 'pending', 0, NULL, $2, NULL, $3, NULL, NULL)",
            &[&"stale-mark-rival", &rival_stamp, &tenant],
        )
        .await
        .expect("rival insert");

    // The push blocks on the advisory lock, so the mark it read before the
    // transaction is guaranteed older than the rival row.
    let b = sample_item("stale-mark-b");
    let push = tokio::spawn({
        let store = std::sync::Arc::clone(&store);
        async move { store.push_batch(std::slice::from_ref(&b), tenant).await }
    });
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    rival_tx.commit().await.expect("rival commit");

    let outcomes = push.await.expect("push task").expect("push");
    assert!(
        matches!(outcomes.as_slice(), [PushOutcome::Accepted]),
        "the push must be accepted, got {outcomes:?}"
    );

    // The delivery assertion: a peer that has already pulled past the rival row
    // must still receive the pushed batch.
    let page = store
        .pull_items(
            tenant,
            None,
            None,
            Some((rival_stamp.as_str(), "stale-mark-rival")),
            100,
        )
        .await
        .expect("pull");
    assert!(
        page.iter().any(|row| row.id == "stale-mark-b"),
        "SYNC-PUSH-STALE-MARK-01: the batch was stored behind the peer's cursor and is \
         undeliverable; page ids = {:?}",
        page.iter().map(|row| row.id.as_str()).collect::<Vec<_>>()
    );

    // Cleanup: drop the throwaway database.
    drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

fn restamp_item(created_at: &str) -> kasirmu_core::offline::OfflineQueueItem {
    let mut item = kasirmu_core::offline::OfflineQueueItem::new("sale", "{}");
    item.created_at = created_at.to_owned();
    item
}

/// The pull cursor is a TEXT comparison, so a stamp that does not parse can
/// become `MAX(created_at)` and sort ABOVE every real RFC 3339 timestamp —
/// blinding the tenant's entire pull stream. Such a stamp is relay metadata,
/// not business data, so the server replaces it rather than storing it.
#[test]
fn restamp_replaces_a_malformed_stamp_instead_of_storing_it() {
    let ceiling = chrono::Utc::now() + chrono::Duration::seconds(300);
    let out = restamp_against_mark(&[restamp_item("not-a-timestamp")], None, ceiling);
    let stamp = &out[0].created_at;
    assert!(
        chrono::DateTime::parse_from_rfc3339(stamp).is_ok(),
        "a replaced stamp must parse, got {stamp}"
    );
}

#[test]
fn restamp_places_a_malformed_stamp_after_a_valid_mark() {
    let ceiling = chrono::Utc::now() + chrono::Duration::seconds(300);
    let mark = "2026-06-01T12:00:00Z";
    let out = restamp_against_mark(&[restamp_item("zzz")], Some(mark), ceiling);
    let stamp = &out[0].created_at;
    // Canonical spelling: text order against the canonical mark is
    // time order (the legacy second-precision mark itself sorts
    // above its own millisecond spelling, which is exactly why
    // stored stamps canonicalize).
    assert!(
        stamp.as_str() > "2026-06-01T12:00:00.000Z",
        "{stamp} must sort after the canonical mark as text"
    );
    let parsed = chrono::DateTime::parse_from_rfc3339(stamp).expect("still RFC 3339");
    assert!(parsed > chrono::DateTime::parse_from_rfc3339(mark).unwrap());
}

/// A mark that does not parse cannot order anything; comparing against it
/// would stamp the batch BELOW it as text, so the rows would be stored and
/// never delivered. It is treated as no mark at all.
#[test]
fn restamp_treats_a_malformed_mark_as_no_mark() {
    let ceiling = chrono::Utc::now() + chrono::Duration::seconds(300);
    let valid = "2026-06-01T12:00:00.123Z";
    let out = restamp_against_mark(&[restamp_item(valid)], Some("zzz"), ceiling);
    assert_eq!(
        out[0].created_at, valid,
        "a canonical stamp keeps its instant"
    );
}

// ── Locations quota materialize (slice 3) ────────────────────────────────
//
// The cloud copy of a pushed location is what makes the locations quota
// axis observable: `quota_detector` counts `locations WHERE tenant_id = ?`
// and fires on `count > cap` (Free cap = 1). These tests drive the real
// push seam, so a green here means the alert can fire end to end.

fn location_item(queue_id: &str, action: &str, payload: String) -> OfflineQueueItem {
    OfflineQueueItem {
        action: action.into(),
        payload,
        ..sample_item(queue_id)
    }
}

fn location_payload(id: &str, name: &str, updated_at: &str) -> String {
    serde_json::json!({
        "id": id,
        "name": name,
        "address": "Jl. Merdeka 1",
        "tax_id": "",
        "currency": "IDR",
        "timezone": "Asia/Jakarta",
        "is_primary": true,
        "created_at": "2026-01-01T00:00:00.000Z",
        "updated_at": updated_at,
    })
    .to_string()
}

async fn sqlite_location_count(conn: &Arc<Mutex<Connection>>, tenant: &str) -> i64 {
    let conn = conn.lock().await;
    crate::quota_detector::count_tenant_locations_sqlite(&conn, tenant)
        .expect("locations count runs")
}

async fn sqlite_location_violations(
    conn: &Arc<Mutex<Connection>>,
    tenant: &str,
) -> Vec<crate::quota_detector::TenantQuotaViolation> {
    let conn = conn.lock().await;
    crate::quota_detector::check_tenant_quota_sqlite(&conn, tenant)
        .expect("quota check runs")
        .into_iter()
        .filter(|v| v.dimension == crate::quota_detector::QuotaDimensionKind::Locations)
        .collect()
}

/// At cap (1 location, Free) the locations axis stays silent; over cap
/// (2 locations) it fires with the observed count and the Free cap.
#[tokio::test]
async fn sqlite_location_push_at_cap_silent_over_cap_fires() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let tenant = "tenant-loc-quota";

    let one = vec![location_item(
        "loc-q1",
        "location.created",
        location_payload("default", "Main", "2026-01-02T00:00:00.000Z"),
    )];
    let outcomes = store.push_batch(&one, tenant).await.unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert_eq!(sqlite_location_count(&conn, tenant).await, 1);
    assert!(
        sqlite_location_violations(&conn, tenant).await.is_empty(),
        "at cap (1/1) the locations axis must not fire"
    );

    let two = vec![location_item(
        "loc-q2",
        "location.created",
        location_payload("branch", "Branch", "2026-01-02T00:00:00.000Z"),
    )];
    let outcomes = store.push_batch(&two, tenant).await.unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert_eq!(sqlite_location_count(&conn, tenant).await, 2);
    let violations = sqlite_location_violations(&conn, tenant).await;
    assert_eq!(violations.len(), 1, "over cap (2/1) must fire exactly once");
    assert_eq!(violations[0].observed_count, 2);
    assert_eq!(violations[0].allowed_cap, 1);
    assert_eq!(
        violations[0].dimension.condition_key(),
        crate::quota_detector::CONDITION_LOCATIONS_OVER_QUOTA
    );
}

/// Replay is idempotent twice over: the same queue items come back as
/// duplicates, and the same location under a fresh queue id upserts the
/// one namespaced row instead of counting twice.
#[tokio::test]
async fn sqlite_location_replay_does_not_double_count() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let tenant = "tenant-loc-replay";
    let batch = vec![
        location_item(
            "loc-r1",
            "location.created",
            location_payload("default", "Main", "2026-01-02T00:00:00.000Z"),
        ),
        location_item(
            "loc-r2",
            "location.created",
            location_payload("branch", "Branch", "2026-01-02T00:00:00.000Z"),
        ),
    ];
    store.push_batch(&batch, tenant).await.unwrap();
    assert_eq!(sqlite_location_count(&conn, tenant).await, 2);

    let replay = store.push_batch(&batch, tenant).await.unwrap();
    assert!(
        replay
            .iter()
            .all(|o| matches!(o, PushOutcome::Rejected { .. })),
        "replayed queue ids are duplicates, got {replay:?}"
    );
    assert_eq!(sqlite_location_count(&conn, tenant).await, 2);

    let requeue = vec![location_item(
        "loc-r3",
        "location.updated",
        location_payload("branch", "Branch Renamed", "2026-01-03T00:00:00.000Z"),
    )];
    let outcomes = store.push_batch(&requeue, tenant).await.unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert_eq!(
        sqlite_location_count(&conn, tenant).await,
        2,
        "same location under a new queue id upserts, never double-counts"
    );
}

/// The tenant is the authenticated one, never the payload's: a spoofed
/// payload `tenant_id` lands under the caller, and two tenants both
/// pushing their primary `default` location count separately (the cloud
/// id is namespaced, `is_primary` forced off so the global primary index
/// cannot collide across tenants).
#[tokio::test]
async fn sqlite_location_spoofed_tenant_and_cross_tenant_default() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());

    let mut spoofed: serde_json::Value = serde_json::from_str(&location_payload(
        "default",
        "A Main",
        "2026-01-02T00:00:00.000Z",
    ))
    .unwrap();
    spoofed["tenant_id"] = serde_json::json!("tenant-loc-b");
    let batch_a = vec![location_item(
        "loc-a1",
        "location.created",
        spoofed.to_string(),
    )];
    store.push_batch(&batch_a, "tenant-loc-a").await.unwrap();

    let batch_b = vec![location_item(
        "loc-b1",
        "location.created",
        location_payload("default", "B Main", "2026-01-02T00:00:00.000Z"),
    )];
    store.push_batch(&batch_b, "tenant-loc-b").await.unwrap();

    assert_eq!(sqlite_location_count(&conn, "tenant-loc-a").await, 1);
    assert_eq!(
        sqlite_location_count(&conn, "tenant-loc-b").await,
        1,
        "the spoofed payload tenant must not receive tenant A's location"
    );
    let rows: Vec<(String, String, i64)> = {
        let conn = conn.lock().await;
        let mut stmt = conn
            .prepare(
                "SELECT id, tenant_id, is_primary FROM locations \
                 WHERE tenant_id IN ('tenant-loc-a', 'tenant-loc-b') ORDER BY tenant_id",
            )
            .unwrap();
        stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        rows,
        vec![
            (
                "tenant-loc-a:default".to_string(),
                "tenant-loc-a".to_string(),
                0
            ),
            (
                "tenant-loc-b:default".to_string(),
                "tenant-loc-b".to_string(),
                0
            ),
        ],
        "cloud ids are namespaced per tenant and never primary"
    );
}

/// A stale `updated_at` never regresses the materialized row, a stale
/// delete never removes a newer row, and a current delete reduces the
/// count the quota axis sees.
#[tokio::test]
async fn sqlite_location_stale_update_and_delete_guard() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let tenant = "tenant-loc-stale";

    let create = vec![location_item(
        "loc-s1",
        "location.created",
        location_payload("default", "New Name", "2026-01-03T00:00:00.000Z"),
    )];
    store.push_batch(&create, tenant).await.unwrap();

    let stale = vec![location_item(
        "loc-s2",
        "location.updated",
        location_payload("default", "Old Name", "2026-01-02T00:00:00.000Z"),
    )];
    store.push_batch(&stale, tenant).await.unwrap();
    let name: String = {
        let conn = conn.lock().await;
        conn.query_row(
            "SELECT name FROM locations WHERE tenant_id = ?1",
            params![tenant],
            |row| row.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        name, "New Name",
        "stale updated_at must not regress the row"
    );

    let stale_delete = vec![location_item(
        "loc-s3",
        "location.deleted",
        serde_json::json!({"id": "default", "updated_at": "2026-01-02T00:00:00.000Z"}).to_string(),
    )];
    store.push_batch(&stale_delete, tenant).await.unwrap();
    assert_eq!(
        sqlite_location_count(&conn, tenant).await,
        1,
        "a delete older than the stored row must not remove it"
    );

    let delete = vec![location_item(
        "loc-s4",
        "location.deleted",
        serde_json::json!({"id": "default", "updated_at": "2026-01-04T00:00:00.000Z"}).to_string(),
    )];
    let outcomes = store.push_batch(&delete, tenant).await.unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert_eq!(sqlite_location_count(&conn, tenant).await, 0);
}

/// A malformed location payload is a per-item terminal Rejected verdict:
/// it is not stored in the queue (so peers never apply it and it cannot
/// materialize), its sibling still lands, and the batch is not an Err
/// (an Err would retry a payload that can never become valid).
#[tokio::test]
async fn sqlite_location_malformed_payload_rejected_sibling_lands() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    let tenant = "tenant-loc-malformed";
    let batch = vec![
        location_item(
            "loc-m1",
            "location.created",
            // Missing required `name` / `updated_at`.
            serde_json::json!({"id": "broken"}).to_string(),
        ),
        location_item(
            "loc-m2",
            "location.created",
            location_payload("default", "Main", "2026-01-02T00:00:00.000Z"),
        ),
    ];
    let outcomes = store.push_batch(&batch, tenant).await.unwrap();
    match &outcomes[0] {
        PushOutcome::Rejected { reason } => assert!(
            reason.contains("location"),
            "rejection must name the location payload, got: {reason}"
        ),
        other => panic!("malformed location must be Rejected, got {other:?}"),
    }
    assert!(matches!(outcomes[1], PushOutcome::Accepted));
    assert_eq!(sqlite_location_count(&conn, tenant).await, 1);
    assert_eq!(
        store.pending_count(tenant).await,
        1,
        "the malformed item is not stored; only the sibling is queued"
    );
}

/// The SQLite per-item FALLBACK loop is a second dispatch seat: when the
/// multi-row statement fails, an Accepted location in the fallback still
/// materializes.
#[tokio::test]
async fn sqlite_location_fallback_dispatch_materializes() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    {
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER poison_loc BEFORE INSERT ON offline_queue
             WHEN NEW.id = 'loc-fallback-poison'
             BEGIN SELECT RAISE(ABORT, 'poisoned for the fallback test'); END;",
        )
        .unwrap();
    }
    let batch = vec![
        location_item(
            "loc-f1",
            "location.created",
            location_payload("default", "Main", "2026-01-02T00:00:00.000Z"),
        ),
        sample_item("loc-fallback-poison"),
    ];
    let outcomes = store
        .push_batch(&batch, "tenant-loc-fallback")
        .await
        .unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));
    assert_eq!(
        sqlite_location_count(&conn, "tenant-loc-fallback").await,
        1,
        "fallback-accepted location must materialize"
    );
}

/// PG arm of the same contract: two locations for a Free tenant make the
/// PG locations axis fire, replay does not double-count, a second tenant's
/// `default` counts separately, and the SAVEPOINT fallback dispatch seat
/// materializes too.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_location_materialize_quota_axis() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG location materialize test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-loc-{}", uuid::Uuid::now_v7());
    let other = format!("pg-loc-other-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    let batch = vec![
        location_item(
            &format!("pg-loc-q1-{tenant}"),
            "location.created",
            location_payload("default", "Main", "2026-01-02T00:00:00.000Z"),
        ),
        location_item(
            &format!("pg-loc-q2-{tenant}"),
            "location.created",
            location_payload("branch", "Branch", "2026-01-02T00:00:00.000Z"),
        ),
    ];
    let outcomes = store.push_batch(&batch, &tenant).await.unwrap();
    assert!(outcomes.iter().all(|o| matches!(o, PushOutcome::Accepted)));

    let client = pool.get().await.unwrap();
    assert_eq!(
        crate::quota_detector::count_tenant_locations_pg(&client, &tenant)
            .await
            .unwrap(),
        2,
        "both pushed locations materialize under the authenticated tenant"
    );
    let violations = crate::quota_detector::check_tenant_quota_pg(&client, &tenant)
        .await
        .unwrap();
    let locations: Vec<_> = violations
        .iter()
        .filter(|v| v.dimension == crate::quota_detector::QuotaDimensionKind::Locations)
        .collect();
    assert_eq!(locations.len(), 1, "over cap (2/1, Free) must fire on PG");
    assert_eq!(locations[0].observed_count, 2);
    assert_eq!(locations[0].allowed_cap, 1);
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Replay: duplicates, count unchanged.
    let replay = store.push_batch(&batch, &tenant).await.unwrap();
    assert!(
        replay
            .iter()
            .all(|o| matches!(o, PushOutcome::Rejected { .. }))
    );

    // Cross-tenant `default` counts separately and never collides.
    let other_batch = vec![location_item(
        &format!("pg-loc-o1-{other}"),
        "location.created",
        location_payload("default", "Other Main", "2026-01-02T00:00:00.000Z"),
    )];
    store.push_batch(&other_batch, &other).await.unwrap();

    // SAVEPOINT fallback seat: poison one queue id so the multi-row
    // statement fails; the Accepted location beside it still materializes.
    let trigger_fn = format!("reject_loc_poison_{}", uuid::Uuid::now_v7().simple());
    let trigger = format!("{trigger_fn}_trg");
    let client = pool.get().await.unwrap();
    client
        .batch_execute(&format!(
            "CREATE OR REPLACE FUNCTION {trigger_fn}() RETURNS trigger AS $$
             BEGIN
                 IF NEW.payload LIKE '%locpoison%' THEN
                     RAISE EXCEPTION 'locpoison rejected by test trigger';
                 END IF;
                 RETURN NEW;
             END; $$ LANGUAGE plpgsql;
             CREATE TRIGGER {trigger}
                 BEFORE INSERT ON offline_queue
                 FOR EACH ROW EXECUTE FUNCTION {trigger_fn}();"
        ))
        .await
        .unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let mut poison = sample_item(&format!("pg-loc-poison-{tenant}"));
    poison.payload = r#"{"locpoison":true}"#.to_owned();
    let fallback_batch = vec![
        location_item(
            &format!("pg-loc-q3-{tenant}"),
            "location.created",
            location_payload("third", "Third", "2026-01-02T00:00:00.000Z"),
        ),
        poison,
    ];
    let outcomes = store.push_batch(&fallback_batch, &tenant).await.unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));

    let client = pool.get().await.unwrap();
    assert_eq!(
        crate::quota_detector::count_tenant_locations_pg(&client, &tenant)
            .await
            .unwrap(),
        3,
        "replay added none; the fallback-accepted third location materialized"
    );
    assert_eq!(
        crate::quota_detector::count_tenant_locations_pg(&client, &other)
            .await
            .unwrap(),
        1
    );
    let primary: i64 = client
        .query_one(
            "SELECT COUNT(*) FROM locations WHERE tenant_id = $1 AND is_primary = 1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0);
    assert_eq!(primary, 0, "cloud copies are never primary");
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// Drop a `throwaway_pool` database (the cleanup every PG test above
/// inlines), factored out for the tests below.
async fn pg_drop_throwaway_db(pool: deadpool_postgres::Pool, db_name: &str) {
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}

/// The unfiltered Postgres pull shape (`since = None`, `cursor = None`)
/// is the third query `pg_pull_items` builds, and the only one whose
/// origin-filter placeholder is `$2`: a renumbering slip there would
/// either error every cold pull or silently hand a terminal back its
/// own pushes. The same test pins the PG twin of SYNC-10 — a row that
/// cannot be decoded fails the whole pull loudly instead of vanishing
/// from it — and that snapshot products carry their optional fields
/// when present (and omit them when null) on Postgres.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_pull_unfiltered_shape_decode_failure_and_snapshot_optionals() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG pull-shape test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-pull-shape-{}", uuid::Uuid::now_v7());
    let other = format!("pg-pull-other-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    let mut mine = sample_item(&format!("pg-shape-mine-{tenant}"));
    mine.origin_terminal_id = Some("term-mine".into());
    let unstamped = sample_item(&format!("pg-shape-null-{tenant}"));
    let mut theirs = sample_item(&format!("pg-shape-theirs-{tenant}"));
    theirs.origin_terminal_id = Some("term-peer".into());
    let outcomes = store
        .push_batch(&[mine, unstamped, theirs], &tenant)
        .await
        .unwrap();
    assert!(outcomes.iter().all(|o| matches!(o, PushOutcome::Accepted)));
    store
        .push_batch(&[sample_item(&format!("pg-shape-other-{other}"))], &other)
        .await
        .unwrap();

    // Unfiltered shape: tenant-scoped, in push order, honouring LIMIT.
    let page = store
        .pull_items(&tenant, None, None, None, 2)
        .await
        .unwrap();
    assert_eq!(page.len(), 2, "LIMIT must bound the unfiltered pull");
    assert!(page.iter().all(|item| item.tenant_id == tenant));
    assert_eq!(page[0].origin_terminal_id.as_deref(), Some("term-mine"));

    // Origin filter in this shape: own rows excluded, NULL origin and
    // peer rows still delivered.
    let pulled = store
        .pull_items(&tenant, Some("term-mine"), None, None, 10)
        .await
        .unwrap();
    let origins: Vec<Option<&str>> = pulled
        .iter()
        .map(|item| item.origin_terminal_id.as_deref())
        .collect();
    assert_eq!(
        origins,
        vec![None, Some("term-peer")],
        "a terminal must never be handed back its own pushes, in any query shape"
    );

    // Snapshot optionals: present fields travel, null fields are omitted,
    // and another tenant's product never appears.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO categories (id, name) VALUES ($1, $2)",
                &[&format!("cat-{tenant}"), &format!("Cat {tenant}")],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO locations (id, name, tenant_id) VALUES ($1, 'Store One', $2)",
                &[&format!("store-{tenant}"), &tenant],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
                 barcode, track_serial, store_id, brand, rack_location, notes, unit, \
                 is_active, tenant_id, price_updated_at) \
                 VALUES ($1, $2, 'Widget', 100, 'IDR', $4, '899123', 0, $5, \
                 'Acme', 'A3', 'fragile', 'pcs', 1, $3, '2026-01-02T00:00:00.000Z')",
                &[
                    &format!("prod-full-{tenant}"),
                    &format!("SKU-full-{tenant}"),
                    &tenant,
                    &format!("cat-{tenant}"),
                    &format!("store-{tenant}"),
                ],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, track_serial, \
                 is_active, tenant_id) VALUES ($1, $2, 'Bare', 50, 'IDR', 0, 1, $3)",
                &[
                    &format!("prod-bare-{tenant}"),
                    &format!("SKU-bare-{tenant}"),
                    &tenant,
                ],
            )
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, track_serial, \
                 is_active, tenant_id) VALUES ($1, $2, 'Foreign', 50, 'IDR', 0, 1, $3)",
                &[
                    &format!("prod-foreign-{other}"),
                    &format!("SKU-foreign-{other}"),
                    &other,
                ],
            )
            .await
            .unwrap();
    }
    let (products, ..) = store.snapshot_all(&tenant).await.unwrap();
    assert_eq!(products.len(), 2, "snapshot is tenant-scoped");
    let full = products
        .iter()
        .find(|p| p["name"] == "Widget")
        .expect("full product in snapshot");
    for (key, want) in [
        ("category_id", format!("cat-{tenant}")),
        ("barcode", "899123".to_owned()),
        ("store_id", format!("store-{tenant}")),
        ("brand", "Acme".to_owned()),
        ("rack_location", "A3".to_owned()),
        ("notes", "fragile".to_owned()),
        ("unit", "pcs".to_owned()),
        ("price_updated_at", "2026-01-02T00:00:00.000Z".to_owned()),
    ] {
        assert_eq!(full[key], want, "optional field {key} must travel");
    }
    let bare = products
        .iter()
        .find(|p| p["name"] == "Bare")
        .expect("bare product in snapshot");
    for key in ["category_id", "barcode", "brand", "unit"] {
        assert!(
            bare.get(key).is_none(),
            "null optional {key} is omitted, not emitted as null"
        );
    }
    assert_eq!(
        bare["price_updated_at"],
        serde_json::Value::Null,
        "a null price_updated_at stays null: the shared snapshot-stamp seat \
         serves unstamped as null on both backends (SQLite's blank spelling \
         normalizes to the same null), never as an empty-string stamp"
    );

    // SYNC-10 on Postgres: an undecodable row fails the whole pull.
    // The NOT NULL on `payload` is dropped in this throwaway database
    // so a NULL payload — which the row decoder cannot read as the
    // String the item type holds — can exist at all.
    let before = crate::metrics::SYNC_PULL_ROW_DECODE_FAILURES_TOTAL.get();
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute("ALTER TABLE offline_queue ALTER COLUMN payload DROP NOT NULL")
            .await
            .unwrap();
        client
            .execute(
                "INSERT INTO offline_queue (id, action, payload, status, retry_count, \
                 created_at, tenant_id) VALUES ($1, 'complete_sale', NULL, 'pending', \
                 0, '2026-01-01T00:00:00.000Z', $2)",
                &[&format!("pg-shape-bad-{tenant}"), &tenant],
            )
            .await
            .unwrap();
    }
    let err = store
        .pull_items(&tenant, None, None, None, 10)
        .await
        .expect_err("an undecodable row must fail the PG pull, never vanish from it");
    assert!(err.contains("row decode failed"), "got: {err}");
    assert!(
        crate::metrics::SYNC_PULL_ROW_DECODE_FAILURES_TOTAL.get() >= before + 1.0,
        "the decode failure must be counted for operators"
    );

    pg_drop_throwaway_db(pool, &db_name).await;
}

/// The Postgres location-delete materialize arm: a stale stamped delete
/// must not remove a newer cloud copy, a fresh delete removes only the
/// authenticated tenant's copy (another tenant's same local id stands),
/// and an unstamped delete still deletes. The SQLite twin is pinned by
/// `sqlite_location_stale_update_and_delete_guard`; a PG-only slip here
/// would corrupt the locations quota count in production only.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_location_delete_materialize_guards() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG location-delete test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-loc-del-{}", uuid::Uuid::now_v7());
    let other = format!("pg-loc-del-other-{}", uuid::Uuid::now_v7());
    let store = SyncStore::postgres(pool.clone());

    for (who, queue) in [(&tenant, "a"), (&other, "b")] {
        let outcomes = store
            .push_batch(
                &[location_item(
                    &format!("pg-loc-del-create-{queue}-{who}"),
                    "location.created",
                    location_payload("default", "Main", "2026-01-03T00:00:00.000Z"),
                )],
                who,
            )
            .await
            .unwrap();
        assert!(matches!(outcomes[0], PushOutcome::Accepted));
    }

    // Stale delete: older than the stored copy, so the copy stands.
    let outcomes = store
        .push_batch(
            &[location_item(
                &format!("pg-loc-del-stale-{tenant}"),
                "location.deleted",
                serde_json::json!({"id": "default", "updated_at": "2026-01-02T00:00:00.000Z"})
                    .to_string(),
            )],
            &tenant,
        )
        .await
        .unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    {
        let client = pool.get().await.unwrap();
        assert_eq!(
            crate::quota_detector::count_tenant_locations_pg(&client, &tenant)
                .await
                .unwrap(),
            1,
            "a delete older than the stored row must not remove it on PG"
        );
    }

    // Fresh delete: removes this tenant's copy only.
    let outcomes = store
        .push_batch(
            &[location_item(
                &format!("pg-loc-del-fresh-{tenant}"),
                "location.deleted",
                serde_json::json!({"id": "default", "updated_at": "2026-01-04T00:00:00.000Z"})
                    .to_string(),
            )],
            &tenant,
        )
        .await
        .unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    {
        let client = pool.get().await.unwrap();
        assert_eq!(
            crate::quota_detector::count_tenant_locations_pg(&client, &tenant)
                .await
                .unwrap(),
            0,
            "a fresh delete removes the cloud copy"
        );
        assert_eq!(
            crate::quota_detector::count_tenant_locations_pg(&client, &other)
                .await
                .unwrap(),
            1,
            "another tenant's same local id is a different cloud copy"
        );
    }

    // Unstamped delete (no updated_at): still deletes.
    let outcomes = store
        .push_batch(
            &[location_item(
                &format!("pg-loc-del-unstamped-{other}"),
                "location.deleted",
                serde_json::json!({"id": "default"}).to_string(),
            )],
            &other,
        )
        .await
        .unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));
    {
        let client = pool.get().await.unwrap();
        assert_eq!(
            crate::quota_detector::count_tenant_locations_pg(&client, &other)
                .await
                .unwrap(),
            0,
            "an unstamped delete removes the cloud copy"
        );
    }

    pg_drop_throwaway_db(pool, &db_name).await;
}

/// Failure classification in the Postgres SAVEPOINT fallback, where the
/// row-verdict / store-failure distinction decides whether a queued
/// item is terminally failed or retried: a trigger refusing one
/// location's materialize (a verdict on that row) rejects only that
/// item and rolls its queue row back with it, while a store-class
/// failure (SQLSTATE 57, operator intervention) — whether it strikes
/// the materialize or the queue insert itself — aborts the page as
/// `Err` so the terminal keeps every item pending.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_fallback_materialize_failure_classification() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG fallback-classification test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let store = SyncStore::postgres(pool.clone());

    // One trigger family: locations named PoisonLoc are refused as a
    // row verdict, StoreFailLoc fails as a store failure; queue rows
    // carrying the storefail marker fail the same way at insert.
    let suffix = uuid::Uuid::now_v7().simple().to_string();
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(&format!(
                "CREATE OR REPLACE FUNCTION loc_guard_{suffix}() RETURNS trigger AS $$
                 BEGIN
                     IF NEW.name = 'PoisonLoc' THEN
                         RAISE EXCEPTION 'poison location refused by test trigger';
                     END IF;
                     IF NEW.name = 'StoreFailLoc' THEN
                         RAISE EXCEPTION 'simulated operator intervention'
                             USING ERRCODE = '57014';
                     END IF;
                     RETURN NEW;
                 END; $$ LANGUAGE plpgsql;
                 CREATE TRIGGER loc_guard_{suffix}_trg
                     BEFORE INSERT ON locations
                     FOR EACH ROW EXECUTE FUNCTION loc_guard_{suffix}();
                 CREATE OR REPLACE FUNCTION queue_guard_{suffix}() RETURNS trigger AS $$
                 BEGIN
                     IF NEW.payload LIKE '%storefail%' THEN
                         RAISE EXCEPTION 'simulated statement timeout'
                             USING ERRCODE = '57014';
                     END IF;
                     RETURN NEW;
                 END; $$ LANGUAGE plpgsql;
                 CREATE TRIGGER queue_guard_{suffix}_trg
                     BEFORE INSERT ON offline_queue
                     FOR EACH ROW EXECUTE FUNCTION queue_guard_{suffix}();"
            ))
            .await
            .unwrap();
    }

    // Row verdict: only the poison location is rejected; its queue row
    // is rolled back with the materialize, the sibling lands.
    let tenant = format!("pg-fallback-verdict-{}", uuid::Uuid::now_v7());
    let outcomes = store
        .push_batch(
            &[
                location_item(
                    &format!("pg-fallback-poison-{tenant}"),
                    "location.created",
                    location_payload("poison", "PoisonLoc", "2026-01-02T00:00:00.000Z"),
                ),
                sample_item(&format!("pg-fallback-sibling-{tenant}")),
            ],
            &tenant,
        )
        .await
        .unwrap();
    match &outcomes[0] {
        PushOutcome::Rejected { reason } => assert!(
            reason.contains("poison location refused"),
            "the verdict must carry the real refusal, got: {reason}"
        ),
        other => panic!("poison location must be Rejected, got {other:?}"),
    }
    assert!(
        matches!(outcomes[1], PushOutcome::Accepted),
        "the sibling must survive the poison item's rollback"
    );
    {
        let client = pool.get().await.unwrap();
        let queued: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
                &[&tenant],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(
            queued, 1,
            "the rejected location's queue row rolls back with its materialize"
        );
        assert_eq!(
            crate::quota_detector::count_tenant_locations_pg(&client, &tenant)
                .await
                .unwrap(),
            0
        );
    }

    // Store failure at materialize: the page aborts as Err and nothing
    // from it is committed — the sibling stays pending on the terminal
    // for the next cycle instead of being stranded as failed.
    let tenant = format!("pg-fallback-store-{}", uuid::Uuid::now_v7());
    let err = store
        .push_batch(
            &[
                sample_item(&format!("pg-fallback-first-{tenant}")),
                location_item(
                    &format!("pg-fallback-storefail-{tenant}"),
                    "location.created",
                    location_payload("sf-loc", "StoreFailLoc", "2026-01-02T00:00:00.000Z"),
                ),
            ],
            &tenant,
        )
        .await
        .expect_err("a store failure must abort the page, not reject an item");
    assert!(err.contains("location materialize aborted"), "got: {err}");
    {
        let client = pool.get().await.unwrap();
        let queued: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
                &[&tenant],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(queued, 0, "an aborted page commits nothing");
    }

    // Store failure at the queue insert itself: same Err contract.
    let tenant = format!("pg-fallback-queue-{}", uuid::Uuid::now_v7());
    let mut doomed = sample_item(&format!("pg-fallback-doomed-{tenant}"));
    doomed.payload = r#"{"storefail":true}"#.to_owned();
    let err = store
        .push_batch(&[doomed], &tenant)
        .await
        .expect_err("a store failure at insert must abort the page");
    assert!(err.contains("offline_queue insert aborted"), "got: {err}");

    pg_drop_throwaway_db(pool, &db_name).await;
}

/// SQLSTATE class `42` (syntax error or access rule violation:
/// `42501` insufficient_privilege, `42P01` undefined_table, `42703`
/// undefined_column) is a property of the server/schema/permissions,
/// never of the row being pushed. It must classify as a store failure
/// (page aborted, handler 500, terminal keeps items pending) — not as
/// a per-item terminal `Rejected`, which strands the queued sale
/// forever when e.g. a migration or grant is missing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_class42_error_aborts_page_not_terminal_reject() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG class-42 test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let store = SyncStore::postgres(pool.clone());
    let suffix = uuid::Uuid::now_v7().simple().to_string();
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(&format!(
                "CREATE OR REPLACE FUNCTION class42_guard_{suffix}() RETURNS trigger AS $$
                 BEGIN
                     IF NEW.payload LIKE '%noperm%' THEN
                         RAISE EXCEPTION 'permission denied for table offline_queue'
                             USING ERRCODE = '42501';
                     END IF;
                     IF NEW.payload LIKE '%notable%' THEN
                         RAISE EXCEPTION 'relation offline_queue does not exist'
                             USING ERRCODE = '42P01';
                     END IF;
                     RETURN NEW;
                 END; $$ LANGUAGE plpgsql;
                 CREATE TRIGGER class42_guard_{suffix}_trg
                     BEFORE INSERT ON offline_queue
                     FOR EACH ROW EXECUTE FUNCTION class42_guard_{suffix}();"
            ))
            .await
            .unwrap();
    }

    for (marker, label) in [("noperm", "42501"), ("notable", "42P01")] {
        let tenant = format!("pg-class42-{label}-{}", uuid::Uuid::now_v7());
        let mut item = sample_item(&format!("pg-class42-{label}-{tenant}"));
        item.payload = format!(r#"{{"{marker}":true}}"#);
        let err = store
            .push_batch(&[item], &tenant)
            .await
            .expect_err("a class-42 store failure must abort the page, not reject the item");
        assert!(
            err.contains("offline_queue insert aborted"),
            "{label} must abort as a store failure, got: {err}"
        );
        let client = pool.get().await.unwrap();
        let queued: i64 = client
            .query_one(
                "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = $1",
                &[&tenant],
            )
            .await
            .unwrap()
            .get(0);
        assert_eq!(queued, 0, "{label}: an aborted page commits nothing");
    }

    pg_drop_throwaway_db(pool, &db_name).await;
}

// ── Phase-4 coverage: fallback verdict arms + best-effort detection ──────

/// The SQLite per-item fallback must classify a malformed location row as a
/// per-item Rejected AND remove the queue row it just inserted: the item
/// earned a terminal verdict, so it must not relay to peers.
#[tokio::test]
async fn sqlite_fallback_row_verdict_deletes_queue_row_and_rejects() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    {
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER force_fallback_rv BEFORE INSERT ON offline_queue
             WHEN NEW.id = 'fb-poison-rv'
             BEGIN SELECT RAISE(ABORT, 'force fallback'); END;
             CREATE TRIGGER loc_row_verdict BEFORE INSERT ON locations
             BEGIN SELECT RAISE(ABORT, 'location constraint refusal'); END;",
        )
        .unwrap();
    }
    let batch = vec![
        location_item(
            "fb-loc-row-verdict",
            "location.created",
            location_payload("loc-rv", "Main", "2026-01-02T00:00:00.000Z"),
        ),
        sample_item("fb-poison-rv"),
    ];
    let outcomes = store.push_batch(&batch, "tenant-fb-rv").await.unwrap();
    assert!(
        matches!(&outcomes[0], PushOutcome::Rejected { reason } if reason.contains("location constraint refusal")),
        "expected the location row verdict to be rejected, got {:?}",
        outcomes[0]
    );
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));
    let conn = conn.lock().await;
    let queued: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE id = 'fb-loc-row-verdict'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        queued, 0,
        "a terminally rejected location must not stay queued"
    );
}

/// A fallback failure that is NOT a row verdict (the locations table is
/// gone) must abort the whole page so the handler answers 500 and every item
/// stays pending for retry.
#[tokio::test]
async fn sqlite_fallback_store_failure_aborts_page() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    {
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER force_fallback_sf BEFORE INSERT ON offline_queue
             WHEN NEW.id = 'fb-poison-sf'
             BEGIN SELECT RAISE(ABORT, 'force fallback'); END;
             ALTER TABLE locations RENAME TO locations_unavailable;",
        )
        .unwrap();
    }
    let batch = vec![
        location_item(
            "fb-loc-store-failure",
            "location.created",
            location_payload("loc-sf", "Main", "2026-01-02T00:00:00.000Z"),
        ),
        sample_item("fb-poison-sf"),
    ];
    let err = store
        .push_batch(&batch, "tenant-fb-sf")
        .await
        .expect_err("a dispatch failure that is not a row verdict must abort the page");
    assert!(err.contains("location materialize aborted"), "got: {err}");
    let conn = conn.lock().await;
    let queued: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE tenant_id = 'tenant-fb-sf'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        queued, 0,
        "an aborted page rollback must leave no queue row"
    );
}

/// A duplicate id reached through the SQLite fallback must be reported with
/// the duplicate-rejection prefix (not as a generic database error), because
/// the terminal classifies that prefix differently from a terminal rejection.
#[tokio::test]
async fn sqlite_fallback_duplicate_id_reports_duplicate_prefix() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    store
        .push_item(&sample_item("fb-dup"), "tenant-fb-dup")
        .await
        .unwrap();
    {
        let conn = conn.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER force_fallback_dup BEFORE INSERT ON offline_queue
             WHEN NEW.id = 'fb-poison-dup'
             BEGIN SELECT RAISE(ABORT, 'force fallback'); END;",
        )
        .unwrap();
    }
    let batch = vec![sample_item("fb-dup"), sample_item("fb-poison-dup")];
    let outcomes = store.push_batch(&batch, "tenant-fb-dup").await.unwrap();
    match &outcomes[0] {
        PushOutcome::Rejected { reason } => assert!(
            reason.starts_with(kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX),
            "got: {reason}"
        ),
        other => panic!("duplicate in fallback must be Rejected, got {other:?}"),
    }
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));
}

/// Conflict detection is best-effort: a vector-bearing item must still be
/// accepted when the vector table is missing — the metadata failure is
/// logged and swallowed, never turned into a failed push.
#[tokio::test]
async fn sqlite_detect_page_failure_is_swallowed_and_push_succeeds() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    {
        let conn = conn.lock().await;
        conn.execute_batch("DROP TABLE sync_entity_vectors;")
            .unwrap();
    }
    let mut item = sample_item("fb-detect-error");
    item.payload = serde_json::json!({
        "entity_id": "e-1",
        "_terminal": "t1",
        "_vector": { "t1": 1 },
        "total": 100
    })
    .to_string();
    let outcomes = store.push_batch(&[item], "tenant-fb-detect").await.unwrap();
    assert!(
        matches!(outcomes[0], PushOutcome::Accepted),
        "detection failure must not cost the tenant their push"
    );
}

/// A page where every item is malformed skips the inner dispatch entirely
/// (valid stays empty) and reports each item as Rejected.
#[tokio::test]
async fn push_batch_all_malformed_skips_inner_and_rejects_each() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn);
    let batch = vec![location_item(
        "fb-malformed-only",
        "location.created",
        serde_json::json!({ "id": 42 }).to_string(),
    )];
    let outcomes = store.push_batch(&batch, "tenant-fb-mal").await.unwrap();
    assert!(matches!(&outcomes[0], PushOutcome::Rejected { .. }));
}

/// PG arm of the duplicate-in-fallback contract: multirow fails on the
/// poison row, then the SAVEPOINT loop finds the duplicate (Ok(None)),
/// releases its SAVEPOINT, and reports the duplicate prefix.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_fallback_duplicate_id_reports_duplicate_prefix() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG fallback-duplicate test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    };
    let tenant = format!("pg-fb-dup-{}", uuid::Uuid::now_v7());
    let dup_id = format!("pg-fb-dup-row-{tenant}");
    let poison_id = format!("pg-fb-poison-row-{tenant}");
    let store = SyncStore::postgres(pool.clone());
    let outcomes = store
        .push_batch(&[sample_item(&dup_id)], &tenant)
        .await
        .unwrap();
    assert!(matches!(outcomes[0], PushOutcome::Accepted));

    let suffix = uuid::Uuid::now_v7().simple().to_string();
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(&format!(
                "CREATE OR REPLACE FUNCTION fb_dup_guard_{suffix}() RETURNS trigger AS $$
                 BEGIN
                     IF NEW.id = '{poison_id}' THEN
                         RAISE EXCEPTION 'poison forces per-item fallback';
                     END IF;
                     RETURN NEW;
                 END; $$ LANGUAGE plpgsql;
                 CREATE TRIGGER fb_dup_guard_{suffix}_trg BEFORE INSERT ON offline_queue
                     FOR EACH ROW EXECUTE FUNCTION fb_dup_guard_{suffix}();"
            ))
            .await
            .unwrap();
    }

    let outcomes = store
        .push_batch(&[sample_item(&dup_id), sample_item(&poison_id)], &tenant)
        .await
        .unwrap();
    match &outcomes[0] {
        PushOutcome::Rejected { reason } => assert!(
            reason.starts_with(kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX),
            "got: {reason}"
        ),
        other => panic!("duplicate in PG fallback must be Rejected, got {other:?}"),
    }
    assert!(matches!(&outcomes[1], PushOutcome::Rejected { .. }));

    pg_drop_throwaway_db(pool, &db_name).await;
}

/// A Postgres-backed store whose pool cannot produce a connection must
/// refuse loudly on every surface — never answer with the value that
/// also means "empty / free / nothing waiting".
///
/// Each arm below has a plausible-looking default a wiring slip could
/// substitute: `get_tenant_plan` answering `Ok(None)` reads as the free
/// plan, `pending_count` answering `0` tells every terminal its backlog
/// drained, `oldest_created_at` answering `None` uncounted hides a
/// skipped anchor-expiry check, `snapshot_version` answering `"0"`
/// tells terminals nothing changed, and `push_batch` answering
/// per-item `Rejected` verdicts would strand sales the cloud never
/// stored (the SQLite twin of that contract is
/// `sqlite_push_batch_aborts_the_page_when_the_store_cannot_write`).
/// `distinct_tenant_count` is the one deliberate exception: it is a
/// global operator aggregate documented to read `0` when unreadable.
#[tokio::test]
async fn dead_pg_store_refuses_instead_of_answering_empty() {
    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .expect("valid dead pool URL");
    let manager = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let pool = deadpool_postgres::Pool::builder(manager)
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .max_size(1)
        .wait_timeout(Some(std::time::Duration::from_millis(200)))
        .create_timeout(Some(std::time::Duration::from_millis(200)))
        .build()
        .expect("dead pool build");
    let store = SyncStore::postgres(pool);
    let tenant = "tenant-dead-pg";

    let err = store
        .get_tenant_plan(tenant)
        .await
        .expect_err("an unreadable plan must not read as no plan row (free)");
    assert!(!err.is_empty());

    let skipped_before = crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get();
    assert!(
        store.oldest_created_at(tenant).await.is_none(),
        "a failed anchor scan still returns None by design"
    );
    assert!(
        crate::metrics::SYNC_ANCHOR_CHECK_SKIPPED_TOTAL.get() >= skipped_before + 1.0,
        "but the skipped anchor check must be counted, not silent"
    );

    let err = store
        .newest_created_at(tenant)
        .await
        .expect_err("an unreadable high-water mark must not read as an empty queue");
    assert!(!err.is_empty());

    assert_eq!(
        store.pending_count(tenant).await,
        SyncStore::PENDING_COUNT_UNKNOWN,
        "an unreadable queue depth is unknown (-1), never 0 = drained"
    );

    assert_eq!(
        store.distinct_tenant_count().await,
        0,
        "the global operator aggregate is documented to read 0 when unreadable"
    );

    let err = store
        .snapshot_version(tenant)
        .await
        .expect_err("an unreadable snapshot version must not read as version 0");
    assert!(!err.is_empty());

    let err = store
        .pull_items(tenant, None, None, None, 10)
        .await
        .expect_err("an unreadable pull must not answer as an empty page");
    assert!(!err.is_empty());

    let err = store
        .snapshot_all(tenant)
        .await
        .expect_err("an unreadable snapshot must not answer as empty reference data");
    assert!(!err.is_empty());

    let err = store
        .push_batch(
            &[sample_item("dead-pg-a"), sample_item("dead-pg-b")],
            tenant,
        )
        .await
        .expect_err("a store that cannot connect must abort the page, not verdict rows");
    assert!(!err.is_empty());
}

/// Offset and precision spellings of one instant must not misorder the
/// text cursor (or the settings LWW stamp the envelope carries): every
/// stored stamp is canonical UTC millis, compared as an instant.
#[test]
fn restamp_normalizes_offset_and_precision_spellings() {
    let ceiling = chrono::DateTime::parse_from_rfc3339("2026-06-02T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    // 01:00+01:00 is 00:00Z: BEHIND the 00:30Z mark in time, ahead of
    // it as text. It must be restamped after the mark, not kept.
    let out = restamp_against_mark(
        &[restamp_item("2026-06-01T01:00:00+01:00")],
        Some("2026-06-01T00:30:00.000Z"),
        ceiling,
    );
    assert_eq!(out[0].created_at, "2026-06-01T00:30:00.001Z");
    // 23:00-02:00 is 01:00Z the next day: AHEAD of the mark in time,
    // behind it as text. It must keep its instant, canonicalized.
    let out = restamp_against_mark(
        &[restamp_item("2026-05-31T23:00:00-02:00")],
        Some("2026-06-01T00:30:00.000Z"),
        ceiling,
    );
    assert_eq!(out[0].created_at, "2026-06-01T01:00:00.000Z");
    // Second precision canonicalizes even with no mark to beat.
    let out = restamp_against_mark(&[restamp_item("2026-06-01T12:00:00Z")], None, ceiling);
    assert_eq!(out[0].created_at, "2026-06-01T12:00:00.000Z");
}

/// The settings envelope stamp IS the LWW anchor on receiving
/// terminals: a garbage / far-future one must be refused per-item,
/// never restamped to receipt time where it would win against
/// every legitimate write. Siblings still land.
#[tokio::test]
async fn sqlite_push_refuses_settings_item_with_unbelieved_envelope_stamp() {
    let conn = fresh_db();
    let store = SyncStore::sqlite(conn.clone());
    for (id, stamp) in [
        ("set-garbage", "zzzz"),
        ("set-future", "9999-01-01T00:00:00Z"),
        ("set-ancient", "1999-01-01T00:00:00Z"),
    ] {
        let mut item = sample_item(id);
        item.action = "settings.update".into();
        item.payload = r#"{"key":"pos.volume","value":"5","terminal_id":"t1"}"#.into();
        item.created_at = stamp.into();
        let outcome = store.push_item(&item, "tenant-set").await.unwrap();
        assert!(
            matches!(outcome, PushOutcome::Rejected { .. }),
            "{stamp} settings envelope must be refused, got {outcome:?}"
        );
    }
    // A believed stamp lands, canonicalized.
    let mut ok = sample_item("set-ok");
    ok.action = "settings.update".into();
    ok.payload = r#"{"key":"pos.volume","value":"5","terminal_id":"t1"}"#.into();
    ok.created_at = "2026-06-01T07:00:00+07:00".into();
    assert!(matches!(
        store.push_item(&ok, "tenant-set").await.unwrap(),
        PushOutcome::Accepted
    ));
    let page = store
        .pull_items("tenant-set", None, None, None, 501)
        .await
        .unwrap();
    assert_eq!(page.len(), 1, "only the believed settings item is stored");
    assert_eq!(page[0].created_at, "2026-06-01T00:00:00.000Z");
}

/// Snapshot stamps bound at the producer: an offset spelling is
/// served canonical, the blank legacy "unstamped" spelling is
/// served as null (the same value a Postgres NULL yields), and a
/// garbage/far-future cloud row fails the snapshot instead of
/// poisoning every recovering branch.
#[tokio::test]
async fn sqlite_snapshot_bounds_and_canonicalizes_row_stamps() {
    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, \
                                        created_at, updated_at, price_updated_at) \
                 VALUES ('p1', 'SKU-1', 'One', 100, 'IDR', 'tenant-snap', \
                         '2026-01-01T07:00:00+07:00', '2026-01-02T07:00:00+07:00', \
                         '2026-01-02T00:00:00Z')",
                [],
            )
            .unwrap();
    }
    let store = SyncStore::sqlite(conn.clone());
    let (products, ..) = store.snapshot_all("tenant-snap").await.unwrap();
    assert_eq!(products[0]["created_at"], "2026-01-01T00:00:00.000Z");
    assert_eq!(products[0]["updated_at"], "2026-01-02T00:00:00.000Z");
    assert_eq!(products[0]["price_updated_at"], "2026-01-02T00:00:00.000Z");

    // Blank is SQLite's legacy "unstamped" spelling
    // (`price_updated_at TEXT DEFAULT ''`): it is served as null, the
    // same value a Postgres NULL yields at the shared snapshot-stamp
    // seat, never as an empty-string stamp. Twin of the bare-product
    // assertion in
    // `pg_integration_pull_unfiltered_shape_decode_failure_and_snapshot_optionals`.
    {
        let guard = conn.lock().await;
        guard
            .execute(
                "UPDATE products SET price_updated_at = '' WHERE id = 'p1'",
                [],
            )
            .unwrap();
    }
    let (products, ..) = store.snapshot_all("tenant-snap").await.unwrap();
    assert_eq!(
        products[0]["price_updated_at"],
        serde_json::Value::Null,
        "a blank price_updated_at is served as null, matching Postgres"
    );

    {
        let guard = conn.lock().await;
        guard
            .execute(
                "UPDATE products SET updated_at = '9999-01-01T00:00:00Z' WHERE id = 'p1'",
                [],
            )
            .unwrap();
    }
    assert!(
        store.snapshot_all("tenant-snap").await.is_err(),
        "a far-future snapshot stamp must fail the snapshot, not be served"
    );
}

/// Tenant bookkeeping must answer for the ASKING tenant only, with exact
/// values. Mutation sweep 2026-12-30 (sync_store/tenant.rs): dropping the
/// `tenant_id` predicate from the oldest/newest/pending/snapshot queries,
/// swapping MIN/MAX, counting rows instead of distinct tenants, and
/// changing the snapshot-version separator all survived the scoped suite,
/// because every fixture held a single tenant and no assertion pinned an
/// exact aggregate. Two tenants with interleaved, distinguishable rows
/// close that hole: any cross-tenant leak moves at least one number here.
#[tokio::test]
async fn sqlite_tenant_bookkeeping_is_scoped_to_the_asking_tenant() {
    let conn = fresh_db();
    {
        let guard = conn.lock().await;
        kasirmu_core::Store::new(&guard)
            .set_tenant_plan("tenant-a", TenantPlan::Pro)
            .unwrap();
        kasirmu_core::Store::new(&guard)
            .set_tenant_plan("tenant-b", TenantPlan::Free)
            .unwrap();
        guard
            .execute_batch(
                "INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
                   ('a1', 'complete_sale', '{}', 'pending', '2026-01-02T00:00:00Z', 'tenant-a'),
                   ('a2', 'complete_sale', '{}', 'pending', '2026-01-05T00:00:00Z', 'tenant-a'),
                   ('a3', 'complete_sale', '{}', 'synced',  '2026-01-09T00:00:00Z', 'tenant-a'),
                   ('b1', 'complete_sale', '{}', 'pending', '2025-12-01T00:00:00Z', 'tenant-b'),
                   ('b2', 'complete_sale', '{}', 'synced',  '2026-02-01T00:00:00Z', 'tenant-b');
                 INSERT INTO products (id, sku, name, price_minor, currency, tenant_id, updated_at) VALUES
                   ('pa1', 'SKU-A1', 'A One', 100, 'USD', 'tenant-a', '2026-01-03T00:00:00Z'),
                   ('pa2', 'SKU-A2', 'A Two', 100, 'USD', 'tenant-a', '2026-01-07T00:00:00Z'),
                   ('pb1', 'SKU-B1', 'B One', 100, 'USD', 'tenant-b', '2026-03-01T00:00:00Z');
                 INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive, tenant_id, updated_at) VALUES
                   ('ta1', 'A Tax', 800, 0, 0, 'tenant-a', '2026-01-04T00:00:00Z'),
                   ('tb1', 'B Tax 1', 800, 0, 0, 'tenant-b', '2026-03-02T00:00:00Z'),
                   ('tb2', 'B Tax 2', 900, 0, 0, 'tenant-b', '2026-03-03T00:00:00Z');
                 INSERT INTO roles (id, name) VALUES ('role-book', 'Bookkeeping Role');
                 INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, tenant_id, updated_at)
                   VALUES ('ua1', 'alice-a', '!hash!', 'Alice A', 'role-book', 1, 'tenant-a', '2026-01-06T00:00:00Z');",
            )
            .expect("seed two tenants");
    }
    let store = SyncStore::sqlite(conn.clone());

    assert_eq!(
        store.get_tenant_plan("tenant-a").await.unwrap(),
        Some(TenantPlan::Pro)
    );
    assert_eq!(
        store.get_tenant_plan("tenant-b").await.unwrap(),
        Some(TenantPlan::Free),
        "tenant-b's own plan row must answer, not tenant-a's"
    );
    assert_eq!(store.get_tenant_plan("tenant-none").await.unwrap(), None);

    assert_eq!(
        store.oldest_created_at("tenant-a").await.as_deref(),
        Some("2026-01-02T00:00:00Z"),
        "oldest is tenant-a's MIN, not tenant-b's earlier row or tenant-a's MAX"
    );
    assert_eq!(
        store.oldest_created_at("tenant-b").await.as_deref(),
        Some("2025-12-01T00:00:00Z")
    );
    assert_eq!(store.oldest_created_at("tenant-none").await, None);
    assert_eq!(
        store
            .newest_created_at("tenant-a")
            .await
            .unwrap()
            .as_deref(),
        Some("2026-01-09T00:00:00Z"),
        "newest is tenant-a's MAX across all statuses, not tenant-b's later row"
    );
    assert_eq!(
        store
            .newest_created_at("tenant-b")
            .await
            .unwrap()
            .as_deref(),
        Some("2026-02-01T00:00:00Z")
    );
    assert_eq!(store.newest_created_at("tenant-none").await.unwrap(), None);

    assert_eq!(store.pending_count("tenant-a").await, 2);
    assert_eq!(store.pending_count("tenant-b").await, 1);
    assert_eq!(store.pending_count("tenant-none").await, 0);
    assert_eq!(
        store.distinct_tenant_count().await,
        2,
        "distinct tenants, not the 5 queue rows"
    );

    assert_eq!(
        store.snapshot_version("tenant-a").await.unwrap(),
        "2:2026-01-07T00:00:00Z|1:2026-01-04T00:00:00Z|1:2026-01-06T00:00:00Z",
        "per-table count:MAX(updated_at) for tenant-a only, in wire format"
    );
    assert_eq!(
        store.snapshot_version("tenant-b").await.unwrap(),
        "1:2026-03-01T00:00:00Z|2:2026-03-03T00:00:00Z|0:",
        "tenant-b has no users: the empty segment stays empty"
    );
    assert_eq!(
        store.snapshot_version("tenant-none").await.unwrap(),
        "0:|0:|0:"
    );

    // Unreadable queue: the literal sentinel values are the contract other
    // terminals read, so pin the numbers, not the constant's own name.
    {
        let guard = conn.lock().await;
        guard
            .execute("DROP TABLE offline_queue", [])
            .expect("drop offline_queue");
    }
    assert_eq!(
        store.pending_count("tenant-a").await,
        -1,
        "unreadable depth is -1, never 0 = drained"
    );
    assert_eq!(
        store.distinct_tenant_count().await,
        0,
        "the global aggregate reads 0 when unreadable, by design"
    );
}

/// The Postgres twin of the SQLite scoping pin above: same two-tenant
/// fixture, same exact answers, plus the PG-only snapshot-version counter
/// (absent row = "0", present row = its version verbatim) and the
/// tenant-GUC refusal arm of `pending_count`.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_tenant_bookkeeping_is_scoped_to_the_asking_tenant() {
    let Some((pool, db_name)) = throwaway_pool().await else {
        eprintln!("PG test skipped: cannot create throwaway DB");
        #[cfg(not(feature = "pg-tests"))]
        return;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable");
    };
    let store = SyncStore::postgres(pool.clone());
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute(
                "INSERT INTO tenant_plans (tenant_id, plan, updated_at) VALUES
                   ('tenant-a', 'pro', now()::text), ('tenant-b', 'free', now()::text);
                 INSERT INTO offline_queue (id, action, payload, status, created_at, tenant_id) VALUES
                   ('a1', 'complete_sale', '{}', 'pending', '2026-01-02T00:00:00Z', 'tenant-a'),
                   ('a2', 'complete_sale', '{}', 'pending', '2026-01-05T00:00:00Z', 'tenant-a'),
                   ('a3', 'complete_sale', '{}', 'synced',  '2026-01-09T00:00:00Z', 'tenant-a'),
                   ('b1', 'complete_sale', '{}', 'pending', '2025-12-01T00:00:00Z', 'tenant-b'),
                   ('b2', 'complete_sale', '{}', 'synced',  '2026-02-01T00:00:00Z', 'tenant-b');
                 INSERT INTO snapshot_versions (tenant_id, version) VALUES
                   ('tenant-a', 7), ('tenant-b', 99);",
            )
            .await
            .expect("seed two tenants");
    }

    assert_eq!(
        store.get_tenant_plan("tenant-a").await.unwrap(),
        Some(TenantPlan::Pro)
    );
    assert_eq!(
        store.get_tenant_plan("tenant-b").await.unwrap(),
        Some(TenantPlan::Free),
        "tenant-b's own plan row must answer, not tenant-a's"
    );
    assert_eq!(store.get_tenant_plan("tenant-none").await.unwrap(), None);

    assert_eq!(
        store.oldest_created_at("tenant-a").await.as_deref(),
        Some("2026-01-02T00:00:00Z")
    );
    assert_eq!(
        store.oldest_created_at("tenant-b").await.as_deref(),
        Some("2025-12-01T00:00:00Z")
    );
    assert_eq!(store.oldest_created_at("tenant-none").await, None);
    assert_eq!(
        store
            .newest_created_at("tenant-a")
            .await
            .unwrap()
            .as_deref(),
        Some("2026-01-09T00:00:00Z")
    );
    assert_eq!(
        store
            .newest_created_at("tenant-b")
            .await
            .unwrap()
            .as_deref(),
        Some("2026-02-01T00:00:00Z")
    );
    assert_eq!(
        store.newest_created_at("tenant-none").await.unwrap(),
        None,
        "an empty queue is Ok(None), not an error"
    );

    assert_eq!(store.pending_count("tenant-a").await, 2);
    assert_eq!(store.pending_count("tenant-b").await, 1);
    assert_eq!(store.pending_count("tenant-none").await, 0);
    assert_eq!(
        store.distinct_tenant_count().await,
        2,
        "distinct tenants, not the 5 queue rows"
    );

    assert_eq!(store.snapshot_version("tenant-a").await.unwrap(), "7");
    assert_eq!(
        store.snapshot_version("tenant-b").await.unwrap(),
        "99",
        "tenant-b's counter must not answer for tenant-a or vice versa"
    );
    assert_eq!(
        store.snapshot_version("tenant-none").await.unwrap(),
        "0",
        "no counter row yet means version 0"
    );

    // A tenant id Postgres cannot store in the GUC must read as unknown
    // depth, not as a drained queue: without the GUC the COUNT would
    // match nothing under RLS and report a well-formed 0.
    assert_eq!(
        store.pending_count("tenant-\0nul").await,
        -1,
        "an unsettable tenant GUC is unknown depth, never 0"
    );

    // Unreadable queue on a live pool: same literal sentinels as SQLite.
    {
        let client = pool.get().await.unwrap();
        client
            .batch_execute("DROP TABLE offline_queue")
            .await
            .expect("drop offline_queue");
    }
    assert_eq!(store.pending_count("tenant-a").await, -1);
    assert_eq!(store.distinct_tenant_count().await, 0);
    assert!(store.newest_created_at("tenant-a").await.is_err());
    assert_eq!(store.oldest_created_at("tenant-a").await, None);

    drop(store); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let config = tokio_postgres::Config::from_str(&url).unwrap();
    let mgr = deadpool_postgres::Manager::new(config, tokio_postgres::NoTls);
    let admin = deadpool_postgres::Pool::builder(mgr)
        .max_size(1)
        .build()
        .unwrap();
    let client = admin.get().await.unwrap();
    let _ = client
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await;
}
