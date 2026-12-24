//! Payload validation and the origin gate on the atomic pull path.
//!
//! `apply_remote_atomic_full` is the ONLY path a pulled item takes into this
//! database, and it is fail-closed by design: a payload that cannot be parsed,
//! an action this build does not implement, and an item this terminal itself
//! originated must each end in a DECIDED state — a validation error the caller
//! quarantine on, or a receipted skip — never a partial mutation and never a
//! silent retry loop.
//!
//! These tests exist because every arm below the happy path was uncovered: a
//! malformed pull payload is exactly the shape a version-skewed peer sends, and
//! the receipt row is what stops it being re-delivered on every subsequent page.

use super::*;

fn item(action: &str, payload: &str, id: &str) -> OfflineQueueItem {
    let mut it = OfflineQueueItem::new(action, payload);
    it.id = id.to_owned();
    it
}

fn count(conn: &rusqlite::Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
        .unwrap()
}

fn product_payload(sku: &str) -> String {
    format!(
        r#"{{"sku":"{sku}","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0}}"#
    )
}

#[test]
fn an_unsupported_action_is_a_validation_failure_not_a_retry() {
    // A permanent refusal: no replay of an action this build does not
    // implement will ever succeed, so it must not burn the retry budget.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let err = queue
        .apply_remote_atomic_full(&store, &item("quantum.entangle", "{}", "i1"))
        .unwrap_err();

    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "action");
            assert!(message.contains("quantum.entangle"), "message: {message}");
        }
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(
        count(&conn, "sync_applied_items"),
        0,
        "no receipt for a refusal"
    );
}

#[test]
fn every_action_rejects_a_payload_that_is_not_json() {
    // One broken peer, one version skew: each arm parses its OWN typed shape,
    // so every arm owes the same fail-closed answer and the same no-receipt
    // rollback. `product.created` and the delta arms included.
    for (i, action) in [
        "complete_sale",
        "stock.adjusted",
        "product.created",
        "stock.movement",
        "settings.update",
        "settings.change",
        "finalize_sale",
        "refund_sale",
        "void_sale",
        "payment.recorded",
    ]
    .iter()
    .enumerate()
    {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();

        let err = queue
            .apply_remote_atomic_full(&store, &item(action, "{not json", "i1"))
            .unwrap_err();

        match err {
            CoreError::Validation { field, message } => {
                assert_eq!(field, "payload", "{action} named the wrong field");
                assert!(
                    message.starts_with("invalid pull payload"),
                    "{action}: {message}"
                );
            }
            other => panic!("{action}: expected a Validation error, got {other:?}"),
        }
        assert_eq!(
            count(&conn, "sync_applied_items"),
            0,
            "{action}: a refused payload must not be receipted as applied (#{i})"
        );
    }
}

#[test]
fn a_product_with_an_unparsable_currency_is_refused_before_any_write() {
    // The arm defaults missing scalar keys, so an empty object reaches the
    // currency parse; "" is not a currency and must fail there rather than be
    // coerced into one.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let err = queue
        .apply_remote_atomic_full(&store, &item("product.created", "{}", "i1"))
        .unwrap_err();

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(count(&conn, "products"), 0);
    assert_eq!(count(&conn, "sync_applied_items"), 0);
}

#[test]
fn an_item_this_terminal_originated_is_skipped_and_receipted() {
    // The duplicate-deduction defect: the tablet's daemons and checkout share
    // one database, so applying our own pull again deducts a second time. The
    // skip writes a receipt because an unreceipted skip is re-delivered on
    // every page forever.
    let conn = kasirmu_core::migrations::fresh_db();
    Settings::set_sync_terminal_id(&conn, "term-1").unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let mut own = item("product.created", &product_payload("SKU1"), "i1");
    own.origin_terminal_id = Some("term-1".to_owned());

    let outcome = queue.apply_remote_atomic_full(&store, &own).unwrap();

    assert!(
        !outcome.applied,
        "a self-originated item must not be applied"
    );
    assert_eq!(
        count(&conn, "products"),
        0,
        "the self-originated product was created"
    );
    assert_eq!(
        count(&conn, "sync_applied_items"),
        1,
        "the skip must be receipted"
    );
}

#[test]
fn an_item_from_another_terminal_is_applied() {
    // The control for the gate above: an origin that is NOT ours must apply
    // normally, or the gate would silently drop every peer's work.
    let conn = kasirmu_core::migrations::fresh_db();
    Settings::set_sync_terminal_id(&conn, "term-1").unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let mut theirs = item("product.created", &product_payload("SKU2"), "i2");
    theirs.origin_terminal_id = Some("term-2".to_owned());

    let outcome = queue.apply_remote_atomic_full(&store, &theirs).unwrap();

    assert!(outcome.applied);
    assert_eq!(count(&conn, "products"), 1);
    assert_eq!(count(&conn, "sync_applied_items"), 1);
}

#[test]
fn a_null_origin_is_applied_because_unknown_is_not_self() {
    // Rows written before the column existed carry NULL. Treating NULL as
    // "self" would suppress a peer's deduction -- silent stock loss, which is
    // worse than a duplicate that can be corrected.
    let conn = kasirmu_core::migrations::fresh_db();
    Settings::set_sync_terminal_id(&conn, "term-1").unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let legacy = item("product.created", &product_payload("SKU3"), "i3");
    assert!(legacy.origin_terminal_id.is_none());

    let outcome = queue.apply_remote_atomic_full(&store, &legacy).unwrap();

    assert!(outcome.applied);
    assert_eq!(count(&conn, "products"), 1);
}

#[test]
fn a_dead_lettered_item_is_not_retried_by_later_pages() {
    // Quarantine is the operator's queue: the retained payload is inspected and
    // requeued deliberately, so the pull path must consult the dead letter
    // before doing anything else.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    // Burn the permanent-failure budget (1 attempt for a Validation error).
    let bad = item("product.created", "{not json", "i1");
    assert!(queue.apply_remote_atomic_full(&store, &bad).is_err());

    // The same item, now dead-lettered: a no-op outcome, not another error.
    let outcome = queue.apply_remote_atomic_full(&store, &bad).unwrap();
    assert!(!outcome.applied);
}
