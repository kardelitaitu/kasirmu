//! `event_handlers` unit tests — extracted from the production file
//! (F-018) per the AGENTS test-file rule. Covers the startup event
//! wiring: settings-changed sink dispatch and subscriber fan-out.

use super::*;
use kasirmu_core::events::SaleCompletedLine;
use kasirmu_core::migrations;
use kasirmu_core::offline::OfflineQueueStatus;
use platform_kernel::EventBus;

fn fresh_db() -> Arc<Mutex<Connection>> {
    Arc::new(Mutex::new(migrations::fresh_db()))
}

#[test]
fn settings_handler_is_safe_without_tokio_runtime() {
    clear_settings_emit_fn();
    let handler = SettingsUpdatedHandler::new();
    let event = SettingsUpdated {
        changed_keys: vec!["store.name".into()],
        terminal_id: "term-sync".into(),
    };
    handler
        .handle(&event)
        .expect("synchronous publishers must not panic without a runtime");
}

#[test]
fn handler_logs_audit_entry() {
    let db = fresh_db();
    let handler = AuditLogHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-1".into(),
        store_id: None,
        line_items: vec![SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 2,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 700,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "sale.completed");
    assert_eq!(entries[0].target_id.as_deref(), Some("sale-1"));
    assert_eq!(entries[0].target_type.as_deref(), Some("sale"));
    assert_eq!(entries[0].outcome, "success");
    assert!(entries[0].details.contains("\"sale_id\":\"sale-1\""));
}

#[test]
fn handler_works_with_event_bus() {
    let db = fresh_db();
    let bus = EventBus::new();
    let handler = AuditLogHandler::new(db.clone());
    bus.subscribe::<SaleCompleted>("sale.completed", Box::new(handler));

    let event = SaleCompleted {
        sale_id: "sale-2".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };

    bus.publish(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].target_id.as_deref(), Some("sale-2"));
}

#[test]
fn handler_product_created_logs_audit_entry() {
    let db = fresh_db();
    let handler = AuditLogHandler::new(db.clone());

    let event = ProductCreated {
        sku: "NEW-PROD".into(),
        name: "New Widget".into(),
        price_minor: 999,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        initial_stock: 10,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "product.created");
    assert_eq!(entries[0].target_id.as_deref(), Some("NEW-PROD"));
    assert_eq!(entries[0].target_type.as_deref(), Some("product"));
    assert!(entries[0].details.contains("\"sku\":\"NEW-PROD\""));
}

#[test]
fn handler_stock_adjusted_logs_audit_entry() {
    let db = fresh_db();
    let handler = AuditLogHandler::new(db.clone());

    let event = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -3,
        new_qty: 47,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "stock.adjusted");
    assert_eq!(entries[0].target_id.as_deref(), Some("COFFEE"));
}

#[test]
fn handler_multiple_sales() {
    let db = fresh_db();
    let handler = AuditLogHandler::new(db.clone());

    let event1 = SaleCompleted {
        sale_id: "sale-a".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "USD".into(),
        customer_id: None,
    };
    let event2 = SaleCompleted {
        sale_id: "sale-b".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 200,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event1).unwrap();
    handler.handle(&event2).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 2);
}

// ── InventorySyncEnqueuer tests ───────────────────────────────────

#[test]
fn inv_sync_enqueuer_product_created() {
    let db = fresh_db();
    let handler = InventorySyncEnqueuer::new(db.clone());

    let event = ProductCreated {
        sku: "SYNC-PROD".into(),
        name: "Sync Widget".into(),
        price_minor: 499,
        currency: "USD".into(),
        category_id: Some("cat-goods".into()),
        barcode: Some(foundation::Barcode::new("123456789").unwrap()),
        initial_stock: 20,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "product.created");
    assert!(pending[0].payload.contains("SYNC-PROD"));
    assert_eq!(pending[0].status, OfflineQueueStatus::Pending);
}

#[test]
fn inv_sync_enqueuer_stock_adjusted() {
    let db = fresh_db();
    let handler = InventorySyncEnqueuer::new(db.clone());

    let event = StockAdjusted {
        sku: "COFFEE".into(),
        delta: -5,
        new_qty: 45,
        reason: "sale".into(),
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "stock.adjusted");
    assert!(pending[0].payload.contains("COFFEE"));
    assert!(pending[0].payload.contains("-5"));
    assert_eq!(pending[0].status, OfflineQueueStatus::Pending);
}

#[test]
fn inv_sync_enqueuer_multiple_events() {
    let db = fresh_db();
    let handler = InventorySyncEnqueuer::new(db.clone());

    let event1 = ProductCreated {
        sku: "PROD-A".into(),
        name: "Product A".into(),
        price_minor: 100,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        initial_stock: 10,
    };
    let event2 = StockAdjusted {
        sku: "PROD-A".into(),
        delta: -2,
        new_qty: 8,
        reason: "sale".into(),
    };

    handler.handle(&event1).unwrap();
    handler.handle(&event2).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().any(|i| i.action == "product.created"));
    assert!(pending.iter().any(|i| i.action == "stock.adjusted"));
}

// ── SaleSyncEnqueuer tests ───────────────────────────────────────

/// The enqueued row must carry the SALE store, not a hardcoded "default".
///
/// `enqueue_offline_priority` pins `"default"` as the tenant, and the
/// `SaleCompleted` event has always carried `store_id`. Every fixture in this
/// file set `store_id: None`, which is exactly how the mismatch survived: the
/// queue is READ per tenant, so a multi-store sale filed under `"default"` is
/// never pushed by its own store daemon, and no test looked. The sibling
/// in-transaction lane already pins the correct behaviour
/// (`enqueue_offline_in_tx_commits_with_its_transaction_and_keeps_the_tenant`),
/// whose comment says the hardcoded helper "would reintroduce the multi-store
/// bug this one avoids" — this closes the same hole on the event lane.
#[test]
fn sync_enqueuer_files_the_row_under_the_sale_store_not_a_hardcoded_default() {
    let db = fresh_db();
    let handler = SaleSyncEnqueuer::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-store-7".into(),
        store_id: Some("store-7".into()),
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let tenant: String = conn
        .query_row(
            "SELECT tenant_id FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tenant, "store-7",
        "the sale store, not the enqueue helper hardcoded default"
    );
}

/// An event without a store keeps the previous behaviour: "default".
#[test]
fn sync_enqueuer_falls_back_to_default_without_a_store() {
    let db = fresh_db();
    let handler = SaleSyncEnqueuer::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-no-store".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let tenant: String = conn
        .query_row(
            "SELECT tenant_id FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tenant, "default", "a single-store install is unchanged");
}

#[test]
fn sync_enqueuer_creates_offline_entry() {
    let db = fresh_db();
    let handler = SaleSyncEnqueuer::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-sync-1".into(),
        store_id: None,
        line_items: vec![SaleCompletedLine {
            sku: "COFFEE".into(),
            qty: 2,
            unit_price_minor: 350,
            tax_minor: 0,
            tax_rate_id: None,
        }],
        total_minor: 700,
        currency: "USD".into(),
        customer_id: None,
    };

    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "complete_sale");
    assert!(pending[0].payload.contains("sale-sync-1"));
    // Exact money fields, not a substring: total_minor + 1 in the
    // payload survived mutation, and this row is what sync pushes.
    let payload: serde_json::Value = serde_json::from_str(&pending[0].payload).unwrap();
    assert_eq!(payload["sale_id"], "sale-sync-1");
    assert_eq!(payload["total_minor"], 700);
    assert_eq!(payload["currency"], "USD");
    assert_eq!(payload["customer_id"], serde_json::Value::Null);
    assert_eq!(payload["line_items"][0]["sku"], "COFFEE");
    assert_eq!(payload["line_items"][0]["qty"], 2);
    assert_eq!(payload["line_items"][0]["unit_price_minor"], 350);
    assert_eq!(pending[0].status, OfflineQueueStatus::Pending);
}

#[test]
fn sync_enqueuer_works_with_event_bus() {
    let db = fresh_db();
    let bus = EventBus::new();
    let handler = SaleSyncEnqueuer::new(db.clone());
    bus.subscribe::<SaleCompleted>("sale.completed", Box::new(handler));

    let event = SaleCompleted {
        sale_id: "sale-bus-1".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };

    bus.publish(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "complete_sale");
}

#[test]
fn sync_enqueuer_multiple_sales() {
    let db = fresh_db();
    let handler = SaleSyncEnqueuer::new(db.clone());

    let event1 = SaleCompleted {
        sale_id: "sale-queue-1".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 100,
        currency: "USD".into(),
        customer_id: None,
    };
    let event2 = SaleCompleted {
        sale_id: "sale-queue-2".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 200,
        currency: "USD".into(),
        customer_id: Some("cust-1".into()),
    };

    handler.handle(&event1).unwrap();
    handler.handle(&event2).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().all(|i| i.action == "complete_sale"));
    assert!(pending.iter().any(|i| i.payload.contains("sale-queue-1")));
    assert!(pending.iter().any(|i| i.payload.contains("sale-queue-2")));
}

// ── LoyaltyEarnHandler tests ─────────────────────────────────

#[test]
fn loyalty_earn_skips_when_no_customer() {
    let db = fresh_db();
    let handler = LoyaltyEarnHandler::new(db.clone());

    let event = SaleCompleted {
        sale_id: "sale-no-cust".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 500,
        currency: "USD".into(),
        customer_id: None,
    };

    // Should succeed without error — no customer, so no points earned.
    handler.handle(&event).unwrap();

    // No loyalty transaction should have been created.
    let conn = db.lock().unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_transactions", [], |r| {
            r.get(0)
        })
        .unwrap_or(0);
    assert_eq!(count, 0);
}

// ── SettingsUpdatedHandler (ADR #22 Phase 0e) ────────────────
//
// All SettingsUpdatedHandler tests share the global SETTINGS_EMIT_FN
// static. They are serialized to prevent race conditions between
// parallel tokio test tasks.

#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_is_non_blocking() {
    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    let event = SettingsUpdated {
        changed_keys: vec!["receipt.footer".into()],
        terminal_id: "term-1".into(),
    };

    // publish() must return immediately even though the handler
    // spawns a tokio task that sleeps for 200ms.
    let start = std::time::Instant::now();
    bus.publish(&event).unwrap();
    let elapsed = start.elapsed();

    // The spec requires < 5ms. In practice this should be sub-millisecond.
    assert!(
        elapsed.as_millis() < 5,
        "publish() took {}ms — expected < 5ms (handler must be non-blocking)",
        elapsed.as_millis()
    );
}

#[tokio::test]
#[serial_test::serial]
async fn handler_runs_even_without_emit_fn() {
    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    let event = SettingsUpdated {
        changed_keys: vec!["store.name".into()],
        terminal_id: "term-2".into(),
    };

    // Should not panic even when emit callback is not set.
    bus.publish(&event).unwrap();

    // Give the spawned task a moment to complete.
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
}

#[tokio::test]
#[serial_test::serial]
async fn handler_emits_via_callback() {
    use std::sync::Mutex as StdMutex;

    // Clear any emit fn from previous tests.
    clear_settings_emit_fn();

    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    // Set up a callback that records calls.
    let calls = Arc::new(StdMutex::new(Vec::new()));
    let calls_clone = calls.clone();
    set_settings_emit_fn(Box::new(move |event_name, payload| {
        calls_clone
            .lock()
            .unwrap()
            .push((event_name.to_string(), payload.get("changed_keys").cloned()));
    }));

    let event = SettingsUpdated {
        changed_keys: vec!["receipt.show_tax".into(), "store.branch".into()],
        terminal_id: "term-3".into(),
    };
    bus.publish(&event).unwrap();

    // Let the spawned task execute.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;

    let recorded = calls.lock().unwrap();
    // The callback may fire more than once due to global-static
    // Mutex state + tokio runtime interaction across tests.
    // The core assertion is that the callback DID fire.
    assert!(
        !recorded.is_empty(),
        "expected at least one emit callback invocation"
    );
    assert_eq!(recorded[0].0, "settings_updated");

    // Clean up so subsequent tests start fresh.
    clear_settings_emit_fn();
}

/// Full lifecycle: set emit fn → publish → clear → re-set → publish.
/// Verifies that `clear_settings_emit_fn` correctly resets the global
/// state and a new callback can be installed afterward.
#[tokio::test]
#[serial_test::serial]
async fn emit_fn_set_clear_reset_lifecycle() {
    use std::sync::Mutex as StdMutex;

    clear_settings_emit_fn();
    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    // Phase 1: Set first callback and verify it fires.
    let calls1 = Arc::new(StdMutex::new(Vec::new()));
    let c1 = calls1.clone();
    set_settings_emit_fn(Box::new(move |event_name, _payload| {
        c1.lock().unwrap().push(event_name.to_string());
    }));

    bus.publish(&SettingsUpdated {
        changed_keys: vec!["key.a".into()],
        terminal_id: "lifecycle-1".into(),
    })
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        !calls1.lock().unwrap().is_empty(),
        "first emit callback should have fired"
    );

    // Phase 2: Clear and verify the old callback no longer fires.
    clear_settings_emit_fn();
    let count_after_clear = calls1.lock().unwrap().len();

    bus.publish(&SettingsUpdated {
        changed_keys: vec!["key.b".into()],
        terminal_id: "lifecycle-2".into(),
    })
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(
        calls1.lock().unwrap().len(),
        count_after_clear,
        "old callback should not fire after clear"
    );

    // Phase 3: Re-set a new callback and verify it fires.
    let calls2 = Arc::new(StdMutex::new(Vec::new()));
    let c2 = calls2.clone();
    let c2_for_closure = calls2.clone();
    set_settings_emit_fn(Box::new(move |event_name, _payload| {
        c2_for_closure.lock().unwrap().push(event_name.to_string());
    }));

    bus.publish(&SettingsUpdated {
        changed_keys: vec!["key.c".into()],
        terminal_id: "lifecycle-3".into(),
    })
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(
        !c2.lock().unwrap().is_empty(),
        "re-set emit callback should fire"
    );

    clear_settings_emit_fn();
}

#[test]
fn loyalty_earn_creates_account_and_earns_points() {
    let db = fresh_db();
    let handler = LoyaltyEarnHandler::new(db.clone());

    // Seed a customer and a completed sale.
    {
        let conn = db.lock().unwrap();
        conn.execute(
            "INSERT INTO customers (id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
            rusqlite::params![
                "cust-loyal",
                "Loyal Customer",
                "2026-01-01T00:00:00Z",
                "2026-01-01T00:00:00Z"
            ],
        )
        .unwrap();
        conn.execute(
                // The sale row is the ledger the earn handler reads (round 34,
            // `LOYALTY-EARN-BELIEVES-CALLER-TOTAL-01`): the customer and the
            // total must be the ones a real checkout would have frozen,
            // otherwise the guard refuses the event's claim — which is the
            // whole point of moving the read off the payload.
            "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
                 VALUES (?1, 1000, 'USD', 0, 'completed', ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0)",
                rusqlite::params!["sale-loyal-1", "cust-loyal"],
            )
            .unwrap();
    }

    let event = SaleCompleted {
        sale_id: "sale-loyal-1".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 1000,
        currency: "USD".into(),
        customer_id: Some("cust-loyal".into()),
    };

    handler.handle(&event).unwrap();

    // Verify a loyalty account was created.
    let conn = db.lock().unwrap();
    let account_id: String = conn
        .query_row(
            "SELECT id FROM loyalty_accounts WHERE customer_id = 'cust-loyal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!account_id.is_empty());

    // Verify a transaction was recorded.
    let txn_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM loyalty_transactions WHERE account_id = ?1",
            [&account_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(txn_count, 1);

    // Points should be > 0 (10 points per unit × 1000 minor units).
    let points: i64 = conn
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE id = ?1",
            [&account_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(points > 0, "should have earned points for {points}");
}

// ── SettingsUpdatedHandler edge cases (ADR #22) ────────────────

/// Handler should not panic when `changed_keys` is empty.
/// A bulk save that touches no keys could legitimately produce
/// an event with an empty vec.
#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_empty_changed_keys() {
    clear_settings_emit_fn();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let c = calls.clone();
    set_settings_emit_fn(Box::new(move |_event_name, payload| {
        c.lock().unwrap().push(payload);
    }));

    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    let event = SettingsUpdated {
        changed_keys: vec![],
        terminal_id: "term-empty".into(),
    };
    bus.publish(&event).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // Handler should not panic; emit may or may not fire for empty keys.
    // The key invariant: no crash, no hang.
    clear_settings_emit_fn();
}

/// A callback may replace the bridge without deadlocking the dispatcher.
#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_reentrant_callback_does_not_deadlock() {
    clear_settings_emit_fn();
    let called = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let called_in_callback = called.clone();
    set_settings_emit_fn(Box::new(move |_, _| {
        called_in_callback.store(true, std::sync::atomic::Ordering::Release);
        set_settings_emit_fn(Box::new(|_, _| {}));
    }));

    let bus = EventBus::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(SettingsUpdatedHandler::new()));
    bus.publish(&SettingsUpdated {
        changed_keys: vec!["reentrant".into()],
        terminal_id: "term-reentrant".into(),
    })
    .unwrap();

    tokio::time::timeout(std::time::Duration::from_secs(1), async {
        loop {
            tokio::task::yield_now().await;
            if called.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
        }
    })
    .await
    .expect("reentrant callback must not deadlock");
    clear_settings_emit_fn();
}

#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_special_terminal_id() {
    clear_settings_emit_fn();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let c = calls.clone();
    set_settings_emit_fn(Box::new(move |_event_name, payload| {
        c.lock().unwrap().push(payload);
    }));

    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    let event = SettingsUpdated {
        changed_keys: vec!["store.name".into()],
        terminal_id: "term-\u{2603}-\"quoted\"".into(),
    };
    bus.publish(&event).unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    assert!(
        !calls.lock().unwrap().is_empty(),
        "handler should emit for special terminal_id"
    );
    clear_settings_emit_fn();
}

/// Rapid-fire publishes should not drop events. Publish 100
/// `SettingsUpdated` events in a tight loop and verify the
/// emit callback receives all of them.
#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_rapid_fire_100_events() {
    clear_settings_emit_fn();

    let calls = Arc::new(Mutex::new(Vec::new()));
    let c = calls.clone();
    set_settings_emit_fn(Box::new(move |_event_name, payload| {
        c.lock().unwrap().push(payload);
    }));

    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    for i in 0..100 {
        let event = SettingsUpdated {
            changed_keys: vec![format!("key.{i}")],
            terminal_id: "rapid-fire".into(),
        };
        bus.publish(&event).unwrap();
    }

    // Allow all spawned tasks to complete.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;

    let emitted = calls.lock().unwrap().len();
    assert_eq!(emitted, 100, "should emit all 100 events, got {emitted}");
    clear_settings_emit_fn();
}

/// The handler should work correctly when the emit callback is
/// replaced between publishes. Old callback fires for old events,
/// new callback fires for new events.
#[tokio::test]
#[serial_test::serial]
async fn settings_updated_handler_replaced_callback_mid_flight() {
    clear_settings_emit_fn();

    let old_calls = Arc::new(Mutex::new(Vec::new()));
    let oc = old_calls.clone();
    set_settings_emit_fn(Box::new(move |_event_name, payload| {
        oc.lock().unwrap().push(format!("old:{payload}"));
    }));

    let bus = EventBus::new();
    let handler = SettingsUpdatedHandler::new();
    bus.subscribe::<SettingsUpdated>("settings.updated", Box::new(handler));

    // Publish an event that the old callback should receive.
    bus.publish(&SettingsUpdated {
        changed_keys: vec!["before".into()],
        terminal_id: "mid-flight".into(),
    })
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    // Replace the callback.
    let new_calls = Arc::new(Mutex::new(Vec::new()));
    let nc = new_calls.clone();
    set_settings_emit_fn(Box::new(move |_event_name, payload| {
        nc.lock().unwrap().push(format!("new:{payload}"));
    }));

    // Publish another event — new callback should receive it.
    bus.publish(&SettingsUpdated {
        changed_keys: vec!["after".into()],
        terminal_id: "mid-flight".into(),
    })
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;

    assert!(
        !old_calls.lock().unwrap().is_empty(),
        "old callback should have fired"
    );
    assert!(
        !new_calls.lock().unwrap().is_empty(),
        "new callback should have fired"
    );
    // Old callback should NOT receive the new event.
    assert_eq!(
        old_calls.lock().unwrap().len(),
        1,
        "old callback should fire exactly once"
    );
    assert_eq!(
        new_calls.lock().unwrap().len(),
        1,
        "new callback should fire exactly once"
    );
    clear_settings_emit_fn();
}

// ── AuditLogHandler guard (in-transaction audit lane) ───────────

/// HEAD-failure: FAILS AGAINST HEAD. Before the guard existed the handler
/// wrote unconditionally, so the pre-seeded door row doubled to two on
/// handle(); the guard makes the handler skip and the count stay at one.
#[test]
fn audit_handler_skips_when_door_row_exists() {
    let db = fresh_db();
    {
        // Door-shaped row, as the wired settlement doors commit it inside
        // the sale transaction - with the REAL actor (sale.user_id).
        let conn = db.lock().unwrap();
        let store = Store::new(&conn);
        store
            .log_audit(&AuditEntry::new(
                "cashier-9",
                "sale.completed",
                Some("sale"),
                Some("sale-guard"),
                Some("{\"sale_id\":\"sale-guard\"}"),
                "success",
            ))
            .unwrap();
    }

    let handler = AuditLogHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-guard".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };
    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    // The door row survives untouched - same action, no duplicate, and the
    // empty-string actor the legacy lane writes never lands on top of it.
    assert_eq!(entries[0].user_id, "cashier-9");
}

/// HEAD-failure: explicitly NOT a HEAD-failure - passes at HEAD too, where
/// the handler wrote unconditionally. It pins the write half of the guard:
/// on a table with no door row the probe answers false and the legacy lane
/// still gets its row (the legacy complete_sale door depends on this).
#[test]
fn audit_handler_writes_when_no_door_row_exists() {
    let db = fresh_db();
    let handler = AuditLogHandler::new(db.clone());
    let event = SaleCompleted {
        sale_id: "sale-legacy".into(),
        store_id: None,
        line_items: vec![],
        total_minor: 0,
        currency: "USD".into(),
        customer_id: None,
    };
    handler.handle(&event).unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let entries = store.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "sale.completed");
    // Legacy lane keeps the empty-string actor - deliberate divergence,
    // documented on both ends (see the wired doors).
    assert_eq!(entries[0].user_id, "");
}

// ── ProductDeleted, refusal paths, classification, outbox guard ──
//
// Refusals are driven on a fresh migrated DB by abort triggers on the
// target table (the write fails, reads/probes still work) or, for the
// probe arms, by renaming the probed column. Each asserts the error
// names the operation and that no partial row landed.

fn abort_inserts(db: &Arc<Mutex<Connection>>, table: &str) {
    let conn = db.lock().unwrap();
    conn.execute_batch(&format!(
        "CREATE TRIGGER eh_abort_{table} BEFORE INSERT ON {table} \
         BEGIN SELECT RAISE(ABORT, 'eh injected failure'); END;"
    ))
    .unwrap();
}

fn row_count(db: &Arc<Mutex<Connection>>, table: &str) -> i64 {
    let conn = db.lock().unwrap();
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn sale_event(sale_id: &str, store_id: Option<&str>, customer_id: Option<&str>) -> SaleCompleted {
    SaleCompleted {
        sale_id: sale_id.into(),
        store_id: store_id.map(str::to_owned),
        line_items: vec![],
        total_minor: 1000,
        currency: "USD".into(),
        customer_id: customer_id.map(str::to_owned),
    }
}

fn product_created_event() -> ProductCreated {
    ProductCreated {
        sku: "REFUSE-PROD".into(),
        name: "Refusal Widget".into(),
        price_minor: 499,
        currency: "USD".into(),
        category_id: None,
        barcode: None,
        initial_stock: 3,
    }
}

fn stock_adjusted_event() -> StockAdjusted {
    StockAdjusted {
        sku: "REFUSE-PROD".into(),
        delta: -1,
        new_qty: 2,
        reason: "damage".into(),
    }
}

fn assert_err_names(result: ModuleResult, needle: &str) {
    let err = result.expect_err("handler must refuse, not swallow the failure");
    let msg = format!("{err}");
    assert!(
        msg.contains(needle),
        "error must name the operation ({needle:?}), got: {msg}"
    );
}

fn seed_customer_and_sale(db: &Arc<Mutex<Connection>>, customer_id: &str, sale_id: &str) {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at) VALUES (?1, 'Refusal Customer', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        [customer_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES (?1, 1000, 'USD', 0, 'completed', ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0)",
        rusqlite::params![sale_id, customer_id],
    )
    .unwrap();
}

#[test]
fn inv_sync_product_deleted_enqueues_versioned_payload() {
    let db = fresh_db();
    let handler = InventorySyncEnqueuer::new(db.clone());

    handler
        .handle(&ProductDeleted {
            sku: "GONE-1".into(),
            version: Some(4),
        })
        .unwrap();

    let conn = db.lock().unwrap();
    let store = Store::new(&conn);
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].action, "product.deleted");
    assert_eq!(pending[0].status, OfflineQueueStatus::Pending);
    // SKU plus deleted-version+1: the receiver resolves its own id, and
    // the version lets the delete beat the update it supersedes instead
    // of tying (and losing to) a remote update at the row's version.
    let payload: serde_json::Value = serde_json::from_str(&pending[0].payload).unwrap();
    assert_eq!(
        payload,
        serde_json::json!({ "sku": "GONE-1", "version": 4 })
    );
}

#[test]
fn inv_sync_product_deleted_enqueue_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "offline_queue");
    let handler = InventorySyncEnqueuer::new(db.clone());

    assert_err_names(
        handler.handle(&ProductDeleted {
            sku: "GONE-2".into(),
            version: None,
        }),
        "inv sync enqueuer: enqueue_offline failed",
    );
    assert_eq!(row_count(&db, "offline_queue"), 0);
}

#[test]
fn sync_enqueuer_enqueue_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "offline_queue");
    let handler = SaleSyncEnqueuer::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event("sale-refused", None, None)),
        "sync enqueuer: enqueue_offline_scoped failed",
    );
    assert_eq!(row_count(&db, "offline_queue"), 0);
}

#[test]
fn sync_enqueuer_outbox_probe_failure_errs_without_enqueueing() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch("ALTER TABLE offline_queue RENAME COLUMN sale_id TO sale_id_x")
            .unwrap();
    }
    let handler = SaleSyncEnqueuer::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event("sale-probe-refused", None, None)),
        "sync enqueuer: outbox probe failed",
    );
    assert_eq!(row_count(&db, "offline_queue"), 0);
}

#[test]
fn inv_sync_product_created_enqueue_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "offline_queue");
    let handler = InventorySyncEnqueuer::new(db.clone());

    assert_err_names(
        handler.handle(&product_created_event()),
        "inv sync enqueuer: enqueue_offline failed",
    );
    assert_eq!(row_count(&db, "offline_queue"), 0);
}

#[test]
fn inv_sync_stock_adjusted_enqueue_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "offline_queue");
    let handler = InventorySyncEnqueuer::new(db.clone());

    assert_err_names(
        handler.handle(&stock_adjusted_event()),
        "inv sync enqueuer: enqueue_offline failed",
    );
    assert_eq!(row_count(&db, "offline_queue"), 0);
}

#[test]
fn audit_sale_log_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "audit_log");
    let handler = AuditLogHandler::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event("sale-audit-refused", None, None)),
        "audit handler: log_audit failed",
    );
    assert_eq!(row_count(&db, "audit_log"), 0);
}

#[test]
fn audit_stock_log_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "audit_log");
    let handler = AuditLogHandler::new(db.clone());

    assert_err_names(
        handler.handle(&stock_adjusted_event()),
        "audit handler: log_audit failed",
    );
    assert_eq!(row_count(&db, "audit_log"), 0);
}

#[test]
fn audit_product_log_failure_errs_without_partial_row() {
    let db = fresh_db();
    abort_inserts(&db, "audit_log");
    let handler = AuditLogHandler::new(db.clone());

    assert_err_names(
        handler.handle(&product_created_event()),
        "audit handler: log_audit failed",
    );
    assert_eq!(row_count(&db, "audit_log"), 0);
}

#[test]
fn audit_sale_probe_failure_errs_without_writing() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        conn.execute_batch("ALTER TABLE audit_log RENAME COLUMN action TO action_x")
            .unwrap();
    }
    let handler = AuditLogHandler::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event("sale-audit-probe-refused", None, None)),
        "audit handler: audit probe failed",
    );
    assert_eq!(row_count(&db, "audit_log"), 0);
}

#[test]
fn loyalty_get_or_create_failure_errs_without_earning() {
    let db = fresh_db();
    seed_customer_and_sale(&db, "cust-refused", "sale-loyal-refused");
    {
        let conn = db.lock().unwrap();
        conn.execute_batch("ALTER TABLE loyalty_accounts RENAME TO loyalty_accounts_x")
            .unwrap();
    }
    let handler = LoyaltyEarnHandler::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event(
            "sale-loyal-refused",
            None,
            Some("cust-refused"),
        )),
        "loyalty earn handler: failed to get/create account for cust-refused",
    );
    assert_eq!(row_count(&db, "loyalty_transactions"), 0);
}

#[test]
fn loyalty_earn_points_failure_errs_without_transaction_or_points() {
    let db = fresh_db();
    seed_customer_and_sale(&db, "cust-earn-refused", "sale-earn-refused");
    abort_inserts(&db, "loyalty_transactions");
    let handler = LoyaltyEarnHandler::new(db.clone());

    assert_err_names(
        handler.handle(&sale_event(
            "sale-earn-refused",
            None,
            Some("cust-earn-refused"),
        )),
        "loyalty earn handler: earn_points failed for customer cust-earn-refused",
    );
    assert_eq!(row_count(&db, "loyalty_transactions"), 0);
    // The get-or-create step already committed its (empty) account; the
    // refused earn must not have credited it.
    let conn = db.lock().unwrap();
    let points: i64 = conn
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-earn-refused'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 0);
}

/// Classification pinned as-is for all nine impls. Eight are
/// ProjectionSubscriber; LoyaltyEarnHandler alone is CommandContributor
/// even though it runs post-commit on the bus and cannot reject the
/// originating sale — that mismatch is a classification question for
/// the coordinator, not something this test silently "fixes".
#[test]
fn handler_type_classification_table() {
    let db = fresh_db();
    let sale_sync = SaleSyncEnqueuer::new(db.clone());
    let inventory = InventorySyncEnqueuer::new(db.clone());
    let audit = AuditLogHandler::new(db.clone());
    let loyalty = LoyaltyEarnHandler::new(db.clone());
    let settings = SettingsUpdatedHandler::new();

    let projection = HandlerType::ProjectionSubscriber;
    assert_eq!(
        EventHandler::<SaleCompleted>::handler_type(&sale_sync),
        projection
    );
    assert_eq!(
        EventHandler::<ProductCreated>::handler_type(&inventory),
        projection
    );
    assert_eq!(
        EventHandler::<ProductDeleted>::handler_type(&inventory),
        projection
    );
    assert_eq!(
        EventHandler::<StockAdjusted>::handler_type(&inventory),
        projection
    );
    assert_eq!(
        EventHandler::<SaleCompleted>::handler_type(&audit),
        projection
    );
    assert_eq!(
        EventHandler::<StockAdjusted>::handler_type(&audit),
        projection
    );
    assert_eq!(
        EventHandler::<ProductCreated>::handler_type(&audit),
        projection
    );
    assert_eq!(
        EventHandler::<SettingsUpdated>::handler_type(&settings),
        projection
    );
    assert_eq!(
        EventHandler::<SaleCompleted>::handler_type(&loyalty),
        HandlerType::CommandContributor
    );
}

/// A poisoned DB mutex refuses every DB-backed handler with its own
/// named lock error instead of panicking or swallowing.
#[test]
fn poisoned_db_lock_refuses_every_db_handler() {
    let db = fresh_db();
    let poisoner = db.clone();
    let joined = std::thread::spawn(move || {
        let _guard = poisoner.lock().unwrap();
        panic!("poison the handler DB mutex");
    })
    .join();
    assert!(joined.is_err(), "poisoning thread must have panicked");

    assert_err_names(
        SaleSyncEnqueuer::new(db.clone()).handle(&sale_event("sale-poison", None, None)),
        "sync enqueuer: db lock failed",
    );
    assert_err_names(
        InventorySyncEnqueuer::new(db.clone()).handle(&product_created_event()),
        "inv sync enqueuer: db lock failed",
    );
    assert_err_names(
        InventorySyncEnqueuer::new(db.clone()).handle(&ProductDeleted {
            sku: "POISON-1".into(),
            version: None,
        }),
        "inv sync enqueuer: db lock failed",
    );
    assert_err_names(
        InventorySyncEnqueuer::new(db.clone()).handle(&stock_adjusted_event()),
        "inv sync enqueuer: db lock failed",
    );
    assert_err_names(
        AuditLogHandler::new(db.clone()).handle(&sale_event("sale-poison", None, None)),
        "audit handler: db lock failed",
    );
    assert_err_names(
        AuditLogHandler::new(db.clone()).handle(&stock_adjusted_event()),
        "audit handler: db lock failed",
    );
    assert_err_names(
        AuditLogHandler::new(db.clone()).handle(&product_created_event()),
        "audit handler: db lock failed",
    );
    assert_err_names(
        LoyaltyEarnHandler::new(db.clone()).handle(&sale_event(
            "sale-poison",
            None,
            Some("cust-poison"),
        )),
        "loyalty earn handler: db lock failed",
    );
}

/// Outbox guard: a pending complete_sale row committed with the sale
/// (the in-transaction doors) makes the handler skip — count and the
/// original payload survive — while a different sale still enqueues.
#[test]
fn sync_enqueuer_skips_when_pending_outbox_row_exists() {
    let db = fresh_db();
    {
        let conn = db.lock().unwrap();
        let store = Store::new(&conn);
        store
            .enqueue_offline(
                "complete_sale",
                r#"{"sale_id":"sale-guarded","origin":"in-transaction"}"#,
            )
            .unwrap();
    }
    let handler = SaleSyncEnqueuer::new(db.clone());

    handler
        .handle(&sale_event("sale-guarded", None, None))
        .unwrap();
    assert_eq!(row_count(&db, "offline_queue"), 1);
    {
        let conn = db.lock().unwrap();
        let payload: String = conn
            .query_row(
                "SELECT payload FROM offline_queue WHERE action = 'complete_sale'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            payload.contains("in-transaction"),
            "the door row survives untouched, got: {payload}"
        );
    }

    handler
        .handle(&sale_event("sale-unguarded", None, None))
        .unwrap();
    assert_eq!(
        row_count(&db, "offline_queue"),
        2,
        "the guard keys on the sale, it does not block other sales"
    );
}

fn seed_location(db: &Arc<Mutex<Connection>>, id: &str, is_primary: i64) {
    let conn = db.lock().unwrap();
    if is_primary == 1 {
        conn.execute("UPDATE locations SET is_primary = 0", [])
            .unwrap();
    }
    conn.execute(
        "INSERT INTO locations (id, name, tenant_id, currency, timezone, locale, is_primary, created_at, updated_at)
         VALUES (?1, 'Market Site', 'default', 'USD', 'UTC', 'en-US', ?2, '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
        rusqlite::params![id, is_primary],
    )
    .unwrap();
}

fn queued_payload(db: &Arc<Mutex<Connection>>) -> serde_json::Value {
    let conn = db.lock().unwrap();
    let payload: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    serde_json::from_str(&payload).unwrap()
}

#[test]
fn sync_enqueuer_embeds_market_profile_for_known_store() {
    let db = fresh_db();
    seed_location(&db, "loc-market", 0);
    let handler = SaleSyncEnqueuer::new(db.clone());

    handler
        .handle(&sale_event("sale-market", Some("loc-market"), None))
        .unwrap();

    let payload = queued_payload(&db);
    assert_eq!(payload["sale_id"], "sale-market");
    assert_eq!(
        payload["market_profile"]["location_id"], "loc-market",
        "a resolvable store embeds its market profile, got: {payload}"
    );
}

#[test]
fn sync_enqueuer_omits_market_profile_for_unknown_store() {
    let db = fresh_db();
    let handler = SaleSyncEnqueuer::new(db.clone());

    handler
        .handle(&sale_event("sale-no-market", Some("loc-absent"), None))
        .unwrap();

    let payload = queued_payload(&db);
    assert_eq!(payload["sale_id"], "sale-no-market");
    assert!(
        payload.get("market_profile").is_none(),
        "an unresolvable store omits the profile rather than failing, got: {payload}"
    );
}

#[test]
fn sync_enqueuer_falls_back_to_primary_location_for_market_profile() {
    let db = fresh_db();
    seed_location(&db, "loc-primary-market", 1);
    let handler = SaleSyncEnqueuer::new(db.clone());

    handler
        .handle(&sale_event("sale-primary-market", None, None))
        .unwrap();

    let payload = queued_payload(&db);
    assert_eq!(
        payload["market_profile"]["location_id"], "loc-primary-market",
        "no store on the event falls back to the primary location, got: {payload}"
    );
}
