//! Refusal-path tests for the local API image directory resolution.

use super::*;
use std::path::PathBuf;

#[test]
fn local_api_image_dir_relative_cache_is_refused() {
    // A relative cache root would make the local API server serve
    // and write product images under the launch CWD instead of the
    // per-user app cache (containment escape).
    for dir in [".", "", "cache", "../cache"] {
        let err = resolve_local_api_image_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative app cache dir must be refused");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn local_api_image_dir_resolution_failure_is_refused() {
    let err = resolve_local_api_image_dir::<&str>(Err("no cache dir"))
        .expect_err("a failed app_cache_dir() must be refused");
    assert!(
        err.contains("no cache dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn local_api_image_dir_absolute_cache_joins_images() {
    let dir = std::env::temp_dir().join("kasirmu-local-api-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_local_api_image_dir::<&str>(Ok(dir.clone())),
        Ok(dir.join("images"))
    );
}

// ── ADR-89 webhook delivery daemon tick ──

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use crate::local_api::webhook_doors;
use crate::local_api::webhooks::sender::{SendOutcome, SendRequest, Sender};

#[derive(Clone, Default)]
struct RecordingSender {
    requests: Arc<Mutex<Vec<SendRequest>>>,
}

impl Sender for RecordingSender {
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        self.requests.lock().unwrap().push(req);
        Box::pin(async { SendOutcome::Delivered { status: 200 } })
    }
}

#[tokio::test]
async fn webhook_tick_skips_without_endpoints_then_drains_registered_stores() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-webhook-daemon");
    let global_path = scratch.path().join("global.db");
    let mut global = rusqlite::Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-1', 'One', '', '', 'USD', 'UTC', 1, 'x', 'x'),
                ('store-2', 'Two', '', '', 'USD', 'UTC', 0, 'x', 'x');",
        )
        .unwrap();
    let db_manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let sender = Arc::new(RecordingSender::default());

    // No endpoints anywhere: cheap skip, nothing sent, no store opened.
    let skipped = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap();
    assert!(skipped.is_none());
    assert!(sender.requests.lock().unwrap().is_empty());
    assert!(
        db_manager.open_store_ids().is_empty(),
        "skip opens no store DB"
    );

    // Endpoint in store-1 + captured event there; store-2 registered
    // but endpoint-free still iterates without error.
    webhook_doors::create_webhook(
        &global,
        "store-1",
        "hook",
        "https://example.com/hook",
        "public_https",
        vec!["sale.completed".into()],
        "user-owner",
        &[3099, 3100],
        Some(5),
        chrono::Utc::now(),
    )
    .unwrap();
    drop(global);
    {
        let (store_conn, _path) =
            crate::local_api::open_store_connection(&db_manager, "store-1").unwrap();
        let now = chrono::Utc::now()
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string();
        store_conn
            .execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
                 VALUES ('evt-1', 'sale.completed', 'sale-1', NULL, 'store-1', ?1, '{\"id\":\"evt-1\"}')",
                [&now],
            )
            .unwrap();
    }
    let reports = webhook_daemon_tick(&global_path, &db_manager, Arc::clone(&sender), vec![])
        .await
        .unwrap()
        .expect("endpoints exist: tick drains");
    assert_eq!(reports.len(), 2, "every registered store iterates");
    let delivered: usize = reports
        .iter()
        .map(|(_, r)| r.as_ref().unwrap().delivered)
        .sum();
    assert_eq!(delivered, 1);
    assert_eq!(sender.requests.lock().unwrap().len(), 1);
    assert_eq!(WEBHOOK_POLL_INTERVAL, std::time::Duration::from_secs(15));
}
