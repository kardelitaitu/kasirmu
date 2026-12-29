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

/// Plausible-default audit (2026-12-25): the typed arms' `#[serde(default)]`
/// fields are the same bug family as the `product.created` defaults — a
/// missing field the producer always sends must refuse as drift, not
/// deserialize to a plausible 0/empty and receipt as applied.
#[test]
fn a_complete_sale_without_line_items_refuses_instead_of_deducting_nothing() {
    // Both producers (settlement outbox and SaleSyncEnqueuer) always send
    // `line_items`; absence is drift. Defaulting to an empty vec deducted
    // nothing while the item was receipted as applied — silent stock
    // inflation on every replicated sale that lost the key. An explicitly
    // empty array remains a legitimate zero-line sale.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();

    let err = queue
        .apply_remote_atomic_full(
            &store,
            &item("complete_sale", r#"{"sale_id":"sale-1"}"#, "i1"),
        )
        .unwrap_err();

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(
        count(&conn, "sync_applied_items"),
        0,
        "no receipt for a refusal"
    );
}

#[test]
fn a_refund_without_total_minor_refuses_instead_of_crediting_stock_for_free() {
    // `enqueue_refund_outbox_in_tx` always sends `total_minor`. Defaulting
    // it to 0 passes the money cap trivially while the lines still credit
    // stock — a refund row worth nothing that restocks the goods.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO inventory (product_id, qty, updated_at) VALUES
            ('prod-coffee', 49, '2026-01-01T00:00:00Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor, version)
         VALUES ('sale-1', 1000, 'USD', 1, 'completed', 'CARD', 1000, 0, NULL, 'user-1',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, 1);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position, tax_minor, store_id)
         VALUES ('sl-1', 'sale-1', 'COFFEE', 1, 350, 350, 'USD', 1, 0, NULL);",
    )
    .unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let payload = concat!(
        r#"{"id":"refund-1","sale_id":"sale-1","currency":"USD","reason":"damaged","#,
        r#""note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00Z","#,
        r#""lines":[{"id":"rl-1","sale_line_id":"sl-1","sku":"COFFEE","qty":1,"#,
        r#""unit_minor":350,"line_minor":350,"currency":"USD","#,
        r#""created_at":"2026-01-02T00:00:00Z"}]}"#
    );

    let err = queue
        .apply_remote_atomic_full(&store, &item("refund_sale", payload, "i1"))
        .unwrap_err();

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(count(&conn, "refunds"), 0, "no zero-value refund row");
    assert_eq!(
        count(&conn, "sync_applied_items"),
        0,
        "no receipt for a refusal"
    );
}

#[test]
fn a_refund_without_lines_refuses_instead_of_recording_money_without_stock() {
    // The producer always sends `lines`. Defaulting to an empty vec
    // recorded the refund header (and shrank any receivable) while no
    // stock was credited back.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let payload = concat!(
        r#"{"id":"refund-1","sale_id":"sale-absent","total_minor":350,"currency":"USD","#,
        r#""reason":"damaged","note":"","processed_by":"user-1","#,
        r#""created_at":"2026-01-02T00:00:00Z"}"#
    );

    let err = queue
        .apply_remote_atomic_full(&store, &item("refund_sale", payload, "i1"))
        .unwrap_err();

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(
        count(&conn, "sync_applied_items"),
        0,
        "no receipt for a refusal"
    );
}

#[test]
fn a_payment_without_amount_minor_refuses_instead_of_inserting_a_zero_tender() {
    // `enqueue_payment_recorded_outbox_in_tx` always sends `amount_minor`.
    // Defaulting it to 0 passes the `>= 0` guard and inserts a zero tender
    // the shift close then reads back as money received.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor, version)
         VALUES ('sale-1', 1000, 'USD', 1, 'completed', 'CARD', 1000, 0, NULL, 'user-1',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, 1);",
    )
    .unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let payload = concat!(
        r#"{"id":"pay-1","sale_id":"sale-1","method":"CARD","currency":"USD","#,
        r#""created_at":"2026-01-01T00:00:00Z"}"#
    );

    let err = queue
        .apply_remote_atomic_full(&store, &item("payment.recorded", payload, "i1"))
        .unwrap_err();

    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "payload"),
        other => panic!("expected a Validation error, got {other:?}"),
    }
    assert_eq!(count(&conn, "payments"), 0, "no zero tender row");
    assert_eq!(
        count(&conn, "sync_applied_items"),
        0,
        "no receipt for a refusal"
    );
}

#[test]
fn empty_sale_id_finalize_and_void_refuse_instead_of_silent_success() {
    // Same silent-success class as the empty-SKU product.deleted fix: an
    // empty/whitespace sale_id matches no row, both arms read that as
    // "already satisfied", and the malformed item is receipted as applied.
    // A payload naming no sale is malformed, not satisfied — permanent
    // Validation, no receipt, so it quarantines on first failure.
    for (i, action) in ["finalize_sale", "void_sale"].iter().enumerate() {
        for (j, sale_id) in ["", "   "].iter().enumerate() {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let payload = format!(r#"{{"sale_id":"{sale_id}"}}"#);
            let err = queue
                .apply_remote_atomic_full(&store, &item(action, &payload, &format!("i{i}-{j}")))
                .unwrap_err();
            match err {
                CoreError::Validation { field, .. } => assert_eq!(field, "sale_id"),
                other => panic!("{action} empty sale_id: expected Validation, got {other:?}"),
            }
            assert_eq!(
                count(&conn, "sync_applied_items"),
                0,
                "no receipt for a refusal"
            );
        }
    }
}

#[test]
fn empty_refund_and_payment_identity_refuse_instead_of_silent_success() {
    // Empty-identity audit (follow-up to empty sale_id finalize/void): a
    // refund naming no refund/sale fell into the absent-sale branch and
    // still credited stock; a payment naming no payment/sale fell into
    // the no-sale branch and receipted as applied. Malformed, not
    // satisfied — permanent Validation naming the field, no receipt.
    let refund = |id: &str, sale_id: &str| {
        format!(
            r#"{{"id":"{id}","sale_id":"{sale_id}","total_minor":350,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00Z","lines":[]}}"#
        )
    };
    let payment = |id: &str, sale_id: &str, key: &str| {
        format!(
            r#"{{"id":"{id}","sale_id":"{sale_id}","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":{key}}}"#
        )
    };
    let cases: Vec<(&str, String, &str)> = vec![
        ("refund_sale", refund("", "sale-absent"), "id"),
        ("refund_sale", refund("  ", "sale-absent"), "id"),
        ("refund_sale", refund("refund-1", ""), "sale_id"),
        ("payment.recorded", payment("", "sale-absent", "null"), "id"),
        ("payment.recorded", payment("pay-1", " ", "null"), "sale_id"),
        (
            "payment.recorded",
            payment("pay-1", "sale-absent", r#""""#),
            "idempotency_key",
        ),
    ];
    for (i, (action, payload, want_field)) in cases.iter().enumerate() {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        let err = queue
            .apply_remote_atomic_full(&store, &item(action, payload, &format!("i{i}")))
            .unwrap_err();
        match err {
            CoreError::Validation { field, .. } => assert_eq!(field, *want_field, "{action}"),
            other => panic!("{action} empty {want_field}: expected Validation, got {other:?}"),
        }
        assert_eq!(
            count(&conn, "sync_applied_items"),
            0,
            "no receipt for a refusal"
        );
    }
}

#[test]
fn empty_identity_sweep_refuses_instead_of_silent_success() {
    // Final empty-identity sweep (follow-ups from 47a9761f9): every pull
    // arm identity field that names nothing must refuse permanently,
    // naming the field, with no receipt — never receipt as applied.
    let cases: Vec<(&str, String, &str)> = vec![
        ("settings.update", r#"{"key":"","value":"x","terminal_id":"t1"}"#.to_string(), "key"),
        ("settings.change", r#"{"key":"  ","value":"x","terminal_id":"t1"}"#.to_string(), "key"),
        ("complete_sale", r#"{"sale_id":"sale-1","line_items":[{"sku":"","qty":1}]}"#.to_string(), "sku"),
        ("complete_sale", r#"{"sale_id":"","line_items":[]}"#.to_string(), "sale_id"),
        ("stock.adjusted", r#"{"sku":"","delta":5}"#.to_string(), "sku"),
        ("stock.adjusted", r#"{"sku":"COLA","delta":5,"location_id":""}"#.to_string(), "location_id"),
        ("product.created", r#"{"sku":"COLA","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0,"category_id":""}"#.to_string(), "category_id"),
        ("product.created", r#"{"sku":"COLA","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0,"barcode":" "}"#.to_string(), "barcode"),
    ];
    for (i, (action, payload, want_field)) in cases.iter().enumerate() {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        let err = queue
            .apply_remote_atomic_full(&store, &item(action, payload, &format!("s{i}")))
            .unwrap_err();
        match err {
            CoreError::Validation { field, .. } => {
                assert_eq!(field, *want_field, "{action} payload {payload}")
            }
            other => panic!("{action} empty {want_field}: expected Validation, got {other:?}"),
        }
        assert_eq!(
            count(&conn, "sync_applied_items"),
            0,
            "no receipt for a refusal"
        );
    }
}

#[test]
fn padded_identity_sweep_refuses_instead_of_silent_success() {
    // Padded-identity follow-up to the empty-identity sweep and the
    // padded-tombstone fix: a whitespace-padded identity is not empty,
    // so it passed the shared gate, matched no stored row, and the
    // absent-tolerant arms receipted it as applied -- a padded refund
    // sale_id credits stock against no sale, a padded payment inserts
    // a tender no sale owns, a padded settings key writes a row no
    // reader exact-matches, a padded sku deducts/adjusts nothing.
    // Payload drift, not satisfaction: permanent Validation naming
    // the field, no receipt, on BOTH dispatchers.
    let refund = |id: &str, sale_id: &str| {
        format!(
            r#"{{"id":"{id}","sale_id":"{sale_id}","total_minor":350,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00Z","lines":[]}}"#
        )
    };
    let payment = |id: &str, sale_id: &str, key: &str| {
        format!(
            r#"{{"id":"{id}","sale_id":"{sale_id}","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":{key}}}"#
        )
    };
    let movement = |id: &str, item_id: &str, store_id: &str| {
        format!(
            r#"{{"id":"{id}","item_id":"{item_id}","delta":5,"store_id":"{store_id}","created_at":"2026-01-01T00:00:00Z"}}"#
        )
    };
    let cases: Vec<(&str, String, &str)> = vec![
        (
            "finalize_sale",
            r#"{"sale_id":" sale-1 "}"#.to_string(),
            "sale_id",
        ),
        (
            "void_sale",
            r#"{"sale_id":"sale-1 "}"#.to_string(),
            "sale_id",
        ),
        ("refund_sale", refund(" refund-1", "sale-absent"), "id"),
        (
            "refund_sale",
            refund("refund-1", " sale-absent "),
            "sale_id",
        ),
        (
            "payment.recorded",
            payment(" pay-1", "sale-absent", "null"),
            "id",
        ),
        (
            "payment.recorded",
            payment("pay-1", " sale-absent", "null"),
            "sale_id",
        ),
        (
            "payment.recorded",
            payment("pay-1", "sale-absent", r#"" key-1 ""#),
            "idempotency_key",
        ),
        (
            "settings.update",
            r#"{"key":" store.name ","value":"x","terminal_id":"t1"}"#.to_string(),
            "key",
        ),
        (
            "settings.change",
            r#"{"key":"store.name ","value":"x","terminal_id":"t1"}"#.to_string(),
            "key",
        ),
        (
            "complete_sale",
            r#"{"sale_id":" sale-1","line_items":[]}"#.to_string(),
            "sale_id",
        ),
        (
            "complete_sale",
            r#"{"sale_id":"sale-1","line_items":[{"sku":" COLA ","qty":1}]}"#.to_string(),
            "sku",
        ),
        (
            "stock.adjusted",
            r#"{"sku":" COLA","delta":5}"#.to_string(),
            "sku",
        ),
        (
            "stock.adjusted",
            r#"{"sku":"COLA","delta":5,"location_id":" loc-1 "}"#.to_string(),
            "location_id",
        ),
        (
            "stock.movement",
            movement(" mov-1", "item-1", "store-1"),
            "payload",
        ),
        (
            "stock.movement",
            movement("mov-1", " item-1 ", "store-1"),
            "payload",
        ),
        (
            "stock.movement",
            movement("mov-1", "item-1", "store-1 "),
            "payload",
        ),
    ];
    for (i, (action, payload, want_field)) in cases.iter().enumerate() {
        for legacy in [false, true] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let it = item(action, payload, &format!("p{i}-{legacy}"));
            let result = if legacy {
                #[allow(deprecated)]
                queue.apply_remote(&store, &it).map(|_| ())
            } else {
                queue.apply_remote_atomic_full(&store, &it).map(|_| ())
            };
            match result {
                Err(CoreError::Validation { field, .. }) => assert_eq!(
                    field, *want_field,
                    "{action} payload {payload} (legacy={legacy})"
                ),
                other => panic!(
                    "{action} padded {want_field} (legacy={legacy}): expected Validation, got {other:?}"
                ),
            }
            assert_eq!(
                count(&conn, "sync_applied_items"),
                0,
                "no receipt for a refusal ({action}, legacy={legacy})"
            );
            assert_eq!(
                count(&conn, "payments"),
                0,
                "no tender from a padded identity ({action}, legacy={legacy})"
            );
        }
    }
}

/// The refund identity gate covered only the header (id, sale_id): a
/// blank/padded/control line id, sale_line_id, sku or location_id, or a
/// blank/padded/control processed_by, still applied — crediting stock
/// against a SKU/location no reader exact-matches and booking refund
/// lines under identities nothing can join to. Every identity the
/// payload carries refuses permanently, naming the field, on BOTH
/// dispatchers, with no refund row and no receipt.
#[test]
fn refund_line_and_processor_identities_refuse_blank_padded_or_control() {
    let refund = |processed_by: &str,
                  line_id: &str,
                  sale_line_id: &str,
                  sku: &str,
                  location: &str| {
        format!(
            r#"{{"id":"refund-1","sale_id":"sale-absent","total_minor":100,"currency":"USD","reason":"damaged","note":"","processed_by":"{processed_by}","created_at":"2026-01-02T00:00:00Z","lines":[{{"id":"{line_id}","sale_line_id":"{sale_line_id}","sku":"{sku}","qty":1,"unit_minor":100,"line_minor":100,"currency":"USD","created_at":"2026-01-02T00:00:00Z","location_id":{location}}}]}}"#
        )
    };
    let ok = ("user-1", "rl-1", "sl-1", "COLA", r#""loc-1""#);
    let cases: Vec<(String, &str)> = vec![
        (refund("", ok.1, ok.2, ok.3, ok.4), "processed_by"),
        (refund(" user-1 ", ok.1, ok.2, ok.3, ok.4), "processed_by"),
        (
            refund(r"user\u00011", ok.1, ok.2, ok.3, ok.4),
            "processed_by",
        ),
        (refund(ok.0, "  ", ok.2, ok.3, ok.4), "refund_line.id"),
        (refund(ok.0, " rl-1", ok.2, ok.3, ok.4), "refund_line.id"),
        (
            refund(ok.0, r"rl\u00021", ok.2, ok.3, ok.4),
            "refund_line.id",
        ),
        (
            refund(ok.0, ok.1, "", ok.3, ok.4),
            "refund_line.sale_line_id",
        ),
        (
            refund(ok.0, ok.1, "sl-1 ", ok.3, ok.4),
            "refund_line.sale_line_id",
        ),
        (
            refund(ok.0, ok.1, r"sl\t1", ok.3, ok.4),
            "refund_line.sale_line_id",
        ),
        (refund(ok.0, ok.1, ok.2, " ", ok.4), "refund_line.sku"),
        (refund(ok.0, ok.1, ok.2, " COLA ", ok.4), "refund_line.sku"),
        (
            refund(ok.0, ok.1, ok.2, r"CO\u007fLA", ok.4),
            "refund_line.sku",
        ),
        (
            refund(ok.0, ok.1, ok.2, ok.3, r#""""#),
            "refund_line.location_id",
        ),
        (
            refund(ok.0, ok.1, ok.2, ok.3, r#"" loc-1 ""#),
            "refund_line.location_id",
        ),
        (
            refund(ok.0, ok.1, ok.2, ok.3, r#""loc\u00031""#),
            "refund_line.location_id",
        ),
    ];
    for (i, (payload, want_field)) in cases.iter().enumerate() {
        for legacy in [false, true] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let it = item("refund_sale", payload, &format!("rl{i}-{legacy}"));
            let result = if legacy {
                #[allow(deprecated)]
                queue.apply_remote(&store, &it).map(|_| ())
            } else {
                queue.apply_remote_atomic_full(&store, &it).map(|_| ())
            };
            match result {
                Err(CoreError::Validation { field, .. }) => {
                    assert_eq!(field, *want_field, "payload {payload} (legacy={legacy})")
                }
                other => panic!(
                    "refund {want_field} (legacy={legacy}): expected Validation, got {other:?}"
                ),
            }
            for table in ["refunds", "refund_lines", "sync_applied_items"] {
                assert_eq!(
                    count(&conn, table),
                    0,
                    "no row in {table} for a refused refund identity (legacy={legacy})"
                );
            }
        }
    }
}

/// Mistyped fields must refuse, never coerce: a string/float/bool/null where
/// the producer sends an integer or string is payload drift. Coercing it to
/// a plausible default (0, "Unknown", "USD") creates real rows from garbage
/// and receipts the loss as success. Both dispatchers, every arm shape.
#[test]
fn mistyped_pull_fields_refuse_instead_of_coercing() {
    let cases: Vec<(&str, &str)> = vec![
        // product.created: manual Value parsing in both arms
        (
            "product.created",
            r#"{"sku":"T1","name":"Cola","price_minor":"100","currency":"IDR","initial_stock":0}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T2","name":"Cola","price_minor":10.5,"currency":"IDR","initial_stock":0}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T3","name":42,"price_minor":100,"currency":"IDR","initial_stock":0}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T4","name":"Cola","price_minor":100,"currency":123,"initial_stock":0}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T5","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":"5"}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T6","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":1.5}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T7","name":null,"price_minor":100,"currency":"IDR","initial_stock":0}"#,
        ),
        (
            "product.created",
            r#"{"sku":"T8","name":"Cola","price_minor":true,"currency":"IDR","initial_stock":0}"#,
        ),
        // typed arms: serde must reject, not default
        (
            "complete_sale",
            r#"{"sale_id":"s1","line_items":[{"sku":"COLA","qty":"2"}]}"#,
        ),
        (
            "complete_sale",
            r#"{"sale_id":"s1","line_items":[{"sku":"COLA","qty":1.5}]}"#,
        ),
        (
            "complete_sale",
            r#"{"sale_id":"s1","line_items":{"sku":"COLA","qty":1}}"#,
        ),
        ("stock.adjusted", r#"{"sku":"COLA","delta":"5"}"#),
        ("stock.adjusted", r#"{"sku":"COLA","delta":2.5}"#),
        (
            "settings.update",
            r#"{"key":"store.name","value":42,"terminal_id":"t1"}"#,
        ),
        (
            "settings.update",
            r#"{"key":"store.name","value":"x","terminal_id":null}"#,
        ),
        ("finalize_sale", r#"{"sale_id":42}"#),
        ("void_sale", r#"{"sale_id":null}"#),
    ];
    for (i, (action, payload)) in cases.iter().enumerate() {
        for legacy in [false, true] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let it = item(action, payload, &format!("mt{i}-{legacy}"));
            let result = if legacy {
                #[allow(deprecated)]
                queue.apply_remote(&store, &it).map(|_| ())
            } else {
                queue.apply_remote_atomic_full(&store, &it).map(|_| ())
            };
            assert!(
                result.is_err(),
                "{action} mistyped payload must refuse (legacy={legacy}): {payload} -> {result:?}"
            );
            assert_eq!(
                count(&conn, "products"),
                0,
                "no product from mistyped payload {payload}"
            );
        }
    }
}

/// `created_at` is minted by the originator (RFC3339 millis-Z from
/// `Utc::now().to_rfc3339_opts(Millis, true)`, SQLite
/// `strftime('%Y-%m-%dT%H:%M:%fZ')` defaults, JS `toISOString()`), carried
/// verbatim in the payload, and inserted verbatim here. Garbage no
/// legitimate producer emits must refuse permanently instead of landing
/// as an unorderable ledger/payment/refund row; every producer format
/// must keep applying. Conservative on purpose: RFC3339 with any offset
/// or fractional precision, plus the legacy SQLite space-separated
/// naive form, are accepted.
#[test]
fn garbage_created_at_refuses_and_producer_formats_apply() {
    let movement = |created_at: &str| {
        format!(
            r#"{{"id":"mov-1","item_id":"item-1","delta":5,"store_id":"store-1","created_at":"{created_at}"}}"#
        )
    };
    let refund = |created_at: &str| {
        format!(
            r#"{{"id":"refund-1","sale_id":"sale-absent","total_minor":350,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"{created_at}","lines":[]}}"#
        )
    };
    let payment = |created_at: &str| {
        format!(
            r#"{{"id":"pay-1","sale_id":"sale-absent","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"{created_at}"}}"#
        )
    };
    for garbage in [
        "",
        "not-a-timestamp",
        "2026-13-45T99:99:99Z",
        "2026-01-01",
        "01/02/2026 10:00",
        "1700000000",
    ] {
        for (action, payload) in [
            ("stock.movement", movement(garbage)),
            ("refund_sale", refund(garbage)),
            ("payment.recorded", payment(garbage)),
        ] {
            for legacy in [false, true] {
                let conn = kasirmu_core::migrations::fresh_db();
                let store = Store::new(&conn);
                let queue = SyncQueue::new();
                let it = item(action, &payload, "ts-garbage");
                let result = if legacy {
                    #[allow(deprecated)]
                    queue.apply_remote(&store, &it).map(|_| ())
                } else {
                    queue.apply_remote_atomic_full(&store, &it).map(|_| ())
                };
                match result {
                    Err(CoreError::Validation { field, .. }) => {
                        assert_eq!(field, "created_at", "{action} garbage {garbage:?}")
                    }
                    other => panic!(
                        "{action} garbage created_at {garbage:?} (legacy={legacy}): \
                         expected Validation, got {other:?}"
                    ),
                }
                assert_eq!(
                    count(&conn, "sync_applied_items"),
                    0,
                    "no receipt for a refusal"
                );
            }
        }
    }
    // Producer formats: RFC3339 Z with/without millis, numeric offset,
    // microsecond precision, legacy SQLite naive space form.
    for legit in [
        "2026-01-02T00:00:00Z",
        "2026-01-02T00:00:00.000Z",
        "2026-01-02T07:00:00+07:00",
        "2026-01-02T00:00:00.123456Z",
        "2026-01-02 00:00:00",
        "2026-01-02 00:00:00.123",
    ] {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        queue
            .apply_remote_atomic_full(
                &store,
                &item("stock.movement", &movement(legit), "ts-legit"),
            )
            .unwrap_or_else(|e| panic!("producer format {legit:?} must apply: {e:?}"));
        assert_eq!(count(&conn, "stock_movements"), 1, "{legit}");
    }
}

#[test]
fn replay_sweep_same_delivery_and_reminted_effect_never_double_apply() {
    // Replay/idempotency audit: redelivery (same item id, cursor replay,
    // duplicate page) must not double-apply stock, money, receipts, or
    // settings events on ANY arm; and where the effect carries an
    // originator identity, a re-minted delivery of the same effect must
    // also be a no-op (the C3 effect receipt). stock.adjusted and
    // settings carry no effect identity by design, so their pin is
    // delivery-level only — two distinct deliveries ARE two effects.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('prod-cola', 'COLA', 'Cola', 100, 'USD',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('prod-cola', 50, '2026-01-01T00:00:00Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor, version)
         VALUES ('sale-1', 1000, 'USD', 1, 'completed', 'CARD', 1000, 0, NULL, 'user-1',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 1000, 0, 1);",
    )
    .unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let qty = |conn: &rusqlite::Connection| -> i64 {
        conn.query_row(
            "SELECT qty FROM inventory WHERE product_id = 'prod-cola'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };

    // (action, payload, reminted_is_noop)
    let cases: Vec<(&str, String, bool)> = vec![
        (
            "stock.adjusted",
            r#"{"sku":"COLA","delta":5}"#.to_string(),
            false,
        ),
        (
            "settings.update",
            r#"{"key":"store.name","value":"Replay Store","terminal_id":"t1"}"#.to_string(),
            false,
        ),
        (
            "payment.recorded",
            r#"{"id":"pay-1","sale_id":"sale-1","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"2026-01-01T00:00:00Z","idempotency_key":null}"#.to_string(),
            true,
        ),
        (
            "refund_sale",
            r#"{"id":"refund-1","sale_id":"sale-absent","total_minor":100,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"2026-01-02T00:00:00Z","lines":[{"id":"rl-1","sale_line_id":"sl-1","sku":"COLA","qty":2,"unit_minor":50,"line_minor":100,"currency":"USD","created_at":"2026-01-02T00:00:00Z"}]}"#.to_string(),
            true,
        ),
        ("product.created", product_payload("FANTA"), true),
        (
            "stock.movement",
            r#"{"id":"mov-1","item_id":"prod-cola","delta":3,"store_id":"store-1","created_at":"2026-01-01T00:00:00Z"}"#.to_string(),
            true,
        ),
        (
            "finalize_sale",
            r#"{"sale_id":"sale-1"}"#.to_string(),
            true,
        ),
        (
            "product.deleted",
            r#"{"sku":"FANTA"}"#.to_string(),
            true,
        ),
        (
            "void_sale",
            r#"{"sale_id":"sale-absent"}"#.to_string(),
            true,
        ),
    ];

    for (i, (action, payload, reminted_noop)) in cases.iter().enumerate() {
        let first = queue
            .apply_remote_atomic_full(&store, &item(action, payload, &format!("replay-{i}")))
            .unwrap_or_else(|e| panic!("{action} first apply failed: {e:?}"));
        assert!(first.applied, "{action} first delivery must apply");
        let qty_after_first = qty(&conn);
        let receipts_after_first = count(&conn, "sync_applied_items");
        let payments_after_first = count(&conn, "payments");

        // Same delivery again: receipted skip, nothing moves, and a
        // settings replay must not re-emit its change event.
        let replay = queue
            .apply_remote_atomic_full(&store, &item(action, payload, &format!("replay-{i}")))
            .unwrap_or_else(|e| panic!("{action} replay failed: {e:?}"));
        assert!(!replay.applied, "{action} same-delivery replay re-applied");
        assert!(
            replay.settings_change.is_none(),
            "{action} replay re-emitted a settings event"
        );
        assert_eq!(qty(&conn), qty_after_first, "{action} replay moved stock");
        assert_eq!(
            count(&conn, "payments"),
            payments_after_first,
            "{action} replay moved money"
        );
        assert_eq!(
            count(&conn, "sync_applied_items"),
            receipts_after_first,
            "{action} replay wrote a second receipt"
        );

        // Re-minted delivery (new item id, same effect).
        let reminted = queue
            .apply_remote_atomic_full(&store, &item(action, payload, &format!("remint-{i}")))
            .unwrap_or_else(|e| panic!("{action} reminted apply failed: {e:?}"));
        if *reminted_noop {
            assert!(
                !reminted.applied,
                "{action} re-minted delivery of the same effect re-applied"
            );
            assert_eq!(
                qty(&conn),
                qty_after_first,
                "{action} re-minted delivery moved stock"
            );
            assert_eq!(
                count(&conn, "payments"),
                payments_after_first,
                "{action} re-minted delivery moved money"
            );
        } else {
            // No effect identity by design: a distinct delivery is a
            // distinct effect (documented in remote_effect_key).
            assert!(
                reminted.applied,
                "{action} distinct delivery must remain a distinct effect"
            );
        }
    }
}

/// Clock-skew ingest policy (owner-approved 2026-12-25): legitimate
/// producers mint `now()` (core RFC3339 millis, SQLite `strftime`,
/// JS `toISOString()`), so a `created_at` more than 24h in the
/// future is a broken or hostile clock, not data. Inserted verbatim
/// it wins every `(created_at, id)` ordering / LWW comparison
/// forever. It must refuse permanently (Validation naming
/// `created_at`, dead-lettered on first failure, operator-requeueable
/// after the clock or the bound is fixed) instead of applying.
/// Within tolerance (+23h) and arbitrarily far in the past (-10y)
/// must keep applying: past skew loses LWW on its own and is
/// harmless.
#[test]
fn far_future_created_at_quarantines_and_tolerated_skew_applies() {
    let stamp = |hours: i64| {
        (chrono::Utc::now() + chrono::Duration::hours(hours))
            .format("%Y-%m-%dT%H:%M:%S%.3fZ")
            .to_string()
    };
    let movement = |created_at: &str| {
        format!(
            r#"{{"id":"mov-skew","item_id":"item-1","delta":5,"store_id":"store-1","created_at":"{created_at}"}}"#
        )
    };
    let refund = |created_at: &str| {
        format!(
            r#"{{"id":"refund-skew","sale_id":"sale-absent","total_minor":350,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"{created_at}","lines":[]}}"#
        )
    };
    let payment = |created_at: &str| {
        format!(
            r#"{{"id":"pay-skew","sale_id":"sale-absent","method":"CARD","amount_minor":1000,"currency":"USD","created_at":"{created_at}"}}"#
        )
    };
    // Beyond the bound: +25h and year 9999, every arm, both
    // dispatchers. The atomic path must dead-letter visibly.
    for future in [stamp(25), "9999-12-31T23:59:59.999Z".to_string()] {
        for (action, payload) in [
            ("stock.movement", movement(&future)),
            ("refund_sale", refund(&future)),
            ("payment.recorded", payment(&future)),
        ] {
            for legacy in [false, true] {
                let conn = kasirmu_core::migrations::fresh_db();
                let store = Store::new(&conn);
                let queue = SyncQueue::new();
                let it = item(action, &payload, "ts-skew");
                let result = if legacy {
                    #[allow(deprecated)]
                    queue.apply_remote(&store, &it).map(|_| ())
                } else {
                    queue.apply_remote_atomic_full(&store, &it).map(|_| ())
                };
                match result {
                    Err(CoreError::Validation { field, message }) => {
                        assert_eq!(field, "created_at", "{action} future {future}");
                        assert!(
                            message.contains("future"),
                            "{action} refusal must name the skew: {message}"
                        );
                    }
                    other => panic!(
                        "{action} far-future created_at {future} (legacy={legacy}): \
                         expected Validation, got {other:?}"
                    ),
                }
                assert_eq!(
                    count(&conn, "sync_applied_items"),
                    0,
                    "no receipt for a quarantined item"
                );
                assert_eq!(count(&conn, "stock_movements"), 0, "no ledger row");
                if !legacy {
                    assert!(
                        store.is_remote_failure_dead_lettered("ts-skew").unwrap(),
                        "{action} far-future item must dead-letter on first failure"
                    );
                }
            }
        }
    }
    // A far-future refund LINE refuses even with a legitimate header,
    // before any stock credit moves.
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let payload = format!(
        r#"{{"id":"refund-line-skew","sale_id":"sale-absent","total_minor":100,"currency":"USD","reason":"damaged","note":"","processed_by":"user-1","created_at":"{}","lines":[{{"id":"rl-skew","sale_line_id":"sl-1","sku":"COLA","qty":2,"unit_minor":50,"line_minor":100,"currency":"USD","created_at":"9999-12-31T23:59:59.999Z"}}]}}"#,
        stamp(0)
    );
    match queue.apply_remote_atomic_full(&store, &item("refund_sale", &payload, "ts-line")) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "created_at"),
        other => panic!("far-future refund line: expected Validation, got {other:?}"),
    }
    // Within tolerance and far past: applies on every arm.
    for tolerated in [stamp(23), stamp(-24 * 365 * 10)] {
        for (action, payload) in [
            ("stock.movement", movement(&tolerated)),
            ("refund_sale", refund(&tolerated)),
            ("payment.recorded", payment(&tolerated)),
        ] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            queue
                .apply_remote_atomic_full(&store, &item(action, &payload, "ts-ok"))
                .unwrap_or_else(|e| {
                    panic!("{action} tolerated created_at {tolerated} must apply: {e:?}")
                });
            assert_eq!(
                count(&conn, "sync_applied_items"),
                1,
                "{action} tolerated skew is receipted as applied"
            );
        }
    }
}

/// The settings origin stamp (G3.3) is an LWW comparison: a
/// far-future stamp would win against every legitimate later write
/// forever. It quarantines instead, the stored value stands, and a
/// legitimate write afterwards still lands (the refusal poisons
/// nothing).
#[test]
fn far_future_settings_stamp_quarantines_and_legit_write_still_wins() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let settings_item = |id: &str, value: &str, created_at: String| {
        let mut it = item(
            "settings.update",
            &format!(r#"{{"key":"store.name","value":"{value}","terminal_id":"term-remote"}}"#),
            id,
        );
        it.created_at = created_at;
        it
    };
    let now = chrono::Utc::now();
    let fmt = |t: chrono::DateTime<chrono::Utc>| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();

    queue
        .apply_remote_atomic_full(&store, &settings_item("set-legit", "Legit Store", fmt(now)))
        .unwrap();

    for legacy in [false, true] {
        let skewed = settings_item(
            "set-skewed",
            "Year 9999 Store",
            "9999-12-31T23:59:59.999Z".to_string(),
        );
        let result = if legacy {
            #[allow(deprecated)]
            queue.apply_remote(&store, &skewed).map(|_| ())
        } else {
            queue.apply_remote_atomic_full(&store, &skewed).map(|_| ())
        };
        match result {
            Err(CoreError::Validation { field, .. }) => assert_eq!(field, "created_at"),
            other => panic!(
                "far-future settings stamp (legacy={legacy}): \
                 expected Validation, got {other:?}"
            ),
        }
        assert_eq!(
            kasirmu_core::settings::Settings::get(&conn, "store.name")
                .unwrap()
                .as_deref(),
            Some("Legit Store"),
            "the far-future write must not win LWW"
        );
    }
    assert!(
        store.is_remote_failure_dead_lettered("set-skewed").unwrap(),
        "far-future settings item must dead-letter visibly"
    );

    // Recoverable: a legitimate later write still lands.
    queue
        .apply_remote_atomic_full(
            &store,
            &settings_item(
                "set-after",
                "Recovered Store",
                fmt(now + chrono::Duration::hours(1)),
            ),
        )
        .unwrap();
    assert_eq!(
        kasirmu_core::settings::Settings::get(&conn, "store.name")
            .unwrap()
            .as_deref(),
        Some("Recovered Store")
    );
}

/// The bound itself, pinned at the pure seam (fixed `now`, explicit
/// tolerance — no env mutation, which would race parallel tests):
/// exactly +24h applies, +24h1s refuses, a raised tolerance admits
/// what the default refuses, strict `0` refuses any future stamp,
/// and the config parser defaults on absent/garbage/negative
/// instead of disabling the bound or quarantining everything.
#[test]
fn clock_skew_bound_boundary_and_config_parser_are_pinned() {
    use super::appliers_validation::{
        parse_max_future_skew_hours, refuse_far_future_created_at_at,
    };
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-25T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    // Exactly at the bound applies; one second beyond refuses.
    refuse_far_future_created_at_at("2026-12-26T00:00:00Z", now, 24).unwrap();
    match refuse_far_future_created_at_at("2026-12-26T00:00:01Z", now, 24) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "created_at");
            assert!(
                message.contains("OZ_SYNC_MAX_FUTURE_SKEW_HOURS"),
                "refusal must name the operator knob: {message}"
            );
        }
        other => panic!("+24h1s: expected Validation, got {other:?}"),
    }
    // Offset spellings compare by instant, not wall-clock digits:
    // 2026-12-26T07:00+07:00 is exactly +24h UTC and applies.
    refuse_far_future_created_at_at("2026-12-26T07:00:00+07:00", now, 24).unwrap();
    // Configurable: 48h admits +25h; strict 0 refuses +1h but
    // still admits the arbitrarily distant past.
    refuse_far_future_created_at_at("2026-12-26T01:00:00Z", now, 48).unwrap();
    assert!(refuse_far_future_created_at_at("2026-12-25T01:00:00Z", now, 0).is_err());
    refuse_far_future_created_at_at("2016-12-25T00:00:00Z", now, 0).unwrap();
    // Unparseable is not this gate's refusal.
    refuse_far_future_created_at_at("not-a-timestamp", now, 24).unwrap();

    assert_eq!(parse_max_future_skew_hours(None), 24);
    assert_eq!(parse_max_future_skew_hours(Some("")), 24);
    assert_eq!(parse_max_future_skew_hours(Some("garbage")), 24);
    assert_eq!(parse_max_future_skew_hours(Some("-1")), 24);
    assert_eq!(parse_max_future_skew_hours(Some("0")), 0);
    assert_eq!(parse_max_future_skew_hours(Some(" 48 ")), 48);
}

#[test]
fn padded_product_created_identities_refuse_instead_of_landing_verbatim() {
    // Follow-up to the padded-identity sweep: `product.created` parses
    // its identities out of an untyped payload in both dispatchers, and
    // neither gate refused padding. A padded sku lands as a distinct
    // product no sale, scan, or deletion naming the real sku can ever
    // match (and the real product never arrives, receipted as
    // applied); a padded category_id orphans the product from its
    // category, a padded barcode is a code no scanner read matches,
    // and a padded product_type lands as a type string no
    // tracks-inventory / KDS comparison exact-matches. No producer
    // pads an identity it minted, so padding is payload drift:
    // permanent Validation naming the field, no receipt, no product
    // row, on BOTH dispatchers.
    let base = |extra: &str| {
        format!(
            r#"{{"sku":"COLA","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0{extra}}}"#
        )
    };
    let cases: Vec<(String, &str)> = vec![
        (
            r#"{"sku":" COLA ","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0}"#
                .to_string(),
            "sku",
        ),
        (base(r#","category_id":" cat-1 ""#), "category_id"),
        (
            r#"{"sku":"","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0}"#
                .to_string(),
            "sku",
        ),
        (
            r#"{"name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0}"#.to_string(),
            "sku",
        ),
        (base(r#","barcode":" 8991234 ""#), "barcode"),
        (base(r#","product_type":" retail ""#), "product_type"),
    ];
    for (i, (payload, want_field)) in cases.iter().enumerate() {
        for legacy in [false, true] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let it = item("product.created", payload, &format!("pc{i}-{legacy}"));
            let result = if legacy {
                #[allow(deprecated)]
                queue.apply_remote(&store, &it).map(|_| ())
            } else {
                queue.apply_remote_atomic_full(&store, &it).map(|_| ())
            };
            match result {
                Err(CoreError::Validation { field, .. }) => {
                    assert_eq!(field, *want_field, "payload {payload} (legacy={legacy})")
                }
                other => panic!(
                    "padded {want_field} (legacy={legacy}): expected Validation, got {other:?}"
                ),
            }
            assert_eq!(
                count(&conn, "products"),
                0,
                "no product from a padded identity (legacy={legacy})"
            );
            assert_eq!(
                count(&conn, "sync_applied_items"),
                0,
                "no receipt for a refusal (legacy={legacy})"
            );
        }
    }
    // Control: the same payload unpadded applies on both dispatchers,
    // so the gate refuses padding, not the product.
    for legacy in [false, true] {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        let payload = base(r#","barcode":"8991234","product_type":"retail""#);
        let it = item("product.created", &payload, "pc-clean");
        let result = if legacy {
            #[allow(deprecated)]
            queue.apply_remote(&store, &it).map(|_| ())
        } else {
            queue.apply_remote_atomic_full(&store, &it).map(|_| ())
        };
        result.unwrap_or_else(|e| panic!("clean payload (legacy={legacy}) must apply: {e:?}"));
        assert_eq!(count(&conn, "products"), 1, "legacy={legacy}");
    }
}

#[test]
fn control_bearing_product_created_identities_refuse_instead_of_landing_verbatim() {
    // Twin of the snapshot reference-identity refusal: the queue door
    // refused blank/padded category_id/barcode/product_type (and sku)
    // but let an interior control character through, because the
    // extractors hand-rolled trim checks instead of the shared
    // identity gate every other pull arm uses. A control-bearing
    // category orphans the product, a control-bearing barcode occupies
    // the UNIQUE barcode slot with a code no scanner read can match
    // (blocking the real product), a control-bearing product_type
    // exact-matches no tracks-inventory/KDS comparison, and a
    // control-bearing sku is a distinct product no sale or deletion
    // naming the real sku resolves -- all receipted as applied.
    // Permanent Validation naming the field, no product, no receipt,
    // on BOTH dispatchers.
    let base = |extra: &str| {
        format!(
            r#"{{"sku":"COLA","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0{extra}}}"#
        )
    };
    let cases: Vec<(String, &str)> = vec![
        (base(r#","category_id":"cat\u0001-1""#), "category_id"),
        (base(r#","barcode":"899\n1234""#), "barcode"),
        (base(r#","product_type":"ret\u007fail""#), "product_type"),
        (
            r#"{"sku":"CO\u0001LA","name":"Cola","price_minor":100,"currency":"IDR","initial_stock":0}"#
                .to_string(),
            "sku",
        ),
    ];
    for (i, (payload, want_field)) in cases.iter().enumerate() {
        for legacy in [false, true] {
            let conn = kasirmu_core::migrations::fresh_db();
            let store = Store::new(&conn);
            let queue = SyncQueue::new();
            let it = item("product.created", payload, &format!("pcc{i}-{legacy}"));
            let result = if legacy {
                #[allow(deprecated)]
                queue.apply_remote(&store, &it).map(|_| ())
            } else {
                queue.apply_remote_atomic_full(&store, &it).map(|_| ())
            };
            match result {
                Err(CoreError::Validation { field, message }) => {
                    assert_eq!(field, *want_field, "payload {payload} (legacy={legacy})");
                    assert!(
                        message.contains("control"),
                        "refusal must name the control fault: {message}"
                    );
                }
                other => panic!(
                    "control-bearing {want_field} (legacy={legacy}): expected Validation, got {other:?}"
                ),
            }
            assert_eq!(count(&conn, "products"), 0, "legacy={legacy}");
            assert_eq!(count(&conn, "sync_applied_items"), 0, "legacy={legacy}");
        }
    }
    // Control: an interior space is a producer-mintable spelling (a
    // spaced SKU), so the gate refuses controls, not interior
    // whitespace.
    for legacy in [false, true] {
        let conn = kasirmu_core::migrations::fresh_db();
        let store = Store::new(&conn);
        let queue = SyncQueue::new();
        let payload =
            r#"{"sku":"TEA 1","name":"Tea","price_minor":100,"currency":"IDR","initial_stock":0}"#;
        let it = item("product.created", payload, "pcc-spaced");
        let result = if legacy {
            #[allow(deprecated)]
            queue.apply_remote(&store, &it).map(|_| ())
        } else {
            queue.apply_remote_atomic_full(&store, &it).map(|_| ())
        };
        result.unwrap_or_else(|e| panic!("spaced sku (legacy={legacy}) must apply: {e:?}"));
        assert_eq!(count(&conn, "products"), 1, "legacy={legacy}");
    }
}

/// Message pins for the envelope identity gate after its move onto
/// `foundation::identity::classify_identity`: blank still reads
/// "empty", padding still reads "whitespace-padded", an interior
/// space still reads "contain whitespace", and a non-whitespace
/// control still reads "control characters". A tab is whitespace
/// first in the seam's classification, so an interior tab now reads
/// "contain whitespace" where the hand-rolled order (control check
/// before whitespace check) called it a control character; the
/// refusal, field, and permanence are unchanged.
#[test]
fn envelope_identity_fault_messages_are_pinned() {
    let cases: [(&str, Option<&str>); 9] = [
        ("tenant-1", None),
        ("", Some("sync item tenant_id must not be empty")),
        ("   ", Some("sync item tenant_id must not be empty")),
        ("\t", Some("sync item tenant_id must not be empty")),
        (
            " tenant-1",
            Some("sync item tenant_id must not be whitespace-padded"),
        ),
        (
            "tenant-1\u{a0}",
            Some("sync item tenant_id must not be whitespace-padded"),
        ),
        (
            "ten ant",
            Some("sync item tenant_id must not contain whitespace"),
        ),
        (
            "tenant\t1",
            Some("sync item tenant_id must not contain whitespace"),
        ),
        (
            "tenant\u{1}1",
            Some("sync item tenant_id must not contain control characters"),
        ),
    ];
    for (value, want) in cases {
        match (refuse_malformed_envelope_identity("tenant_id", value), want) {
            (Ok(()), None) => {}
            (Err(CoreError::Validation { field, message }), Some(want_message)) => {
                assert_eq!(field, "tenant_id", "value {value:?}");
                assert_eq!(message, want_message, "value {value:?}");
            }
            (other, _) => panic!("value {value:?}: unexpected result {other:?}"),
        }
    }
}

/// The shared applier identity gate serves fields whose producer
/// values may carry an interior space -- a spaced SKU is mintable at
/// the product door (trimmed, non-blank, interior kept), the settings
/// namespace is open, and an idempotency key is opaque -- so this
/// gate must NOT take the strict classification that refuses every
/// interior whitespace. It keeps its exact truth table through the
/// seam's trimmed verdicts: blank is "empty", padding is
/// "whitespace-padded", an interior control (tab included) is
/// "control characters", and an interior space is accepted verbatim.
#[test]
fn applier_identity_gate_preserves_spaced_values_and_refuses_control() {
    use super::appliers_validation::refuse_empty_identity;

    for ok in ["TEA 1", "store name", "key 1", "COLA"] {
        assert!(
            refuse_empty_identity("sku", ok).is_ok(),
            "{ok:?} must stay accepted verbatim"
        );
    }
    let cases: [(&str, &str); 6] = [
        ("", "sku must not be empty"),
        ("   ", "sku must not be empty"),
        (" TEA", "sku must not be whitespace-padded"),
        ("TEA ", "sku must not be whitespace-padded"),
        ("TEA\t1", "sku must not contain control characters"),
        ("TEA\u{7f}1", "sku must not contain control characters"),
    ];
    for (value, want_message) in cases {
        match refuse_empty_identity("sku", value) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "sku", "value {value:?}");
                assert_eq!(message, want_message, "value {value:?}");
            }
            other => panic!("value {value:?}: expected Validation, got {other:?}"),
        }
    }
}

/// The product SKU extractors share the spaced-SKU rule: a SKU the
/// producer minted with an interior space names a real row and must
/// extract verbatim on both the created and deleted arms, while a
/// missing, blank, non-string, or padded SKU keeps each arm's exact
/// field and message.
#[test]
fn product_sku_extractors_preserve_spaced_sku_and_refuse_padding() {
    let spaced = serde_json::json!({ "sku": "TEA 1" });
    assert_eq!(product_created_sku(&spaced).unwrap(), "TEA 1");
    assert_eq!(product_delete_sku(&spaced).unwrap(), "TEA 1");

    let created_cases: [(serde_json::Value, &str); 4] = [
        (serde_json::json!({}), "sku must not be empty"),
        (serde_json::json!({ "sku": 42 }), "sku must not be empty"),
        (serde_json::json!({ "sku": "  " }), "sku must not be empty"),
        (
            serde_json::json!({ "sku": " TEA " }),
            "sku must not be whitespace-padded",
        ),
    ];
    for (payload, want_message) in created_cases {
        match product_created_sku(&payload) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "sku", "payload {payload}");
                assert_eq!(message, want_message, "payload {payload}");
            }
            other => panic!("payload {payload}: expected Validation, got {other:?}"),
        }
    }

    for payload in [
        serde_json::json!({}),
        serde_json::json!({ "sku": 42 }),
        serde_json::json!({ "sku": "  " }),
        serde_json::json!({ "sku": " TEA " }),
    ] {
        match product_delete_sku(&payload) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "payload", "payload {payload}");
                assert_eq!(
                    message, "invalid pull payload: product.deleted requires a non-empty sku",
                    "payload {payload}"
                );
            }
            other => panic!("payload {payload}: expected Validation, got {other:?}"),
        }
    }
}

/// Tombstone identities carrying an interior control character name
/// no stored row, exactly like the padded spellings: the absent-
/// tolerant call sites would receipt the delivery as already
/// satisfied while the product stayed sellable and the customer
/// stayed unscrubbed. Both extractors must refuse permanently,
/// keeping each arm's exact field and message, while a spaced SKU
/// (producer-mintable) still extracts verbatim.
#[test]
fn tombstone_extractors_refuse_interior_control_identities() {
    for sku in ["TEA\u{1}1", "TEA\t1", "TEA\u{7f}1"] {
        let payload = serde_json::json!({ "sku": sku });
        match product_delete_sku(&payload) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "payload", "sku {sku:?}");
                assert_eq!(
                    message, "invalid pull payload: product.deleted requires a non-empty sku",
                    "sku {sku:?}"
                );
            }
            other => panic!("sku {sku:?}: expected Validation, got {other:?}"),
        }
    }
    let spaced = serde_json::json!({ "sku": "TEA 1" });
    assert_eq!(product_delete_sku(&spaced).unwrap(), "TEA 1");

    let item = OfflineQueueItem::new("customer.erased", "{}");
    for customer_id in ["cust\u{1}1", "cust\t1", "cust\u{7f}1"] {
        let payload = serde_json::json!({
            "customer_id": customer_id,
            "erased_at": "2026-12-26T00:00:00.000Z"
        });
        match customer_erasure_identity(&payload, &item) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "payload", "customer_id {customer_id:?}");
                assert_eq!(
                    message,
                    "invalid pull payload: customer.erased requires a non-empty customer_id",
                    "customer_id {customer_id:?}"
                );
            }
            other => panic!("customer_id {customer_id:?}: expected Validation, got {other:?}"),
        }
    }
}

/// A stock movement's `id`/`item_id`/`store_id` are producer-minted
/// row identities, never spaced values: an interior space or control
/// character names a movement, product, or store no producer minted,
/// exactly like the blank and padded spellings already refused. The
/// strict seam classification now refuses all four shapes with the
/// arm's unchanged field and message.
#[test]
fn stock_movement_identity_refuses_interior_whitespace_and_control() {
    use super::appliers_payloads::StockMovementPayload;

    let movement = |id: &str, item_id: &str, store_id: &str| StockMovementPayload {
        id: id.to_string(),
        item_id: item_id.to_string(),
        delta: 5,
        reason: None,
        source_terminal_id: None,
        source_user_id: None,
        store_id: store_id.to_string(),
        created_at: "2026-01-01T00:00:00Z".to_string(),
    };
    assert!(refuse_empty_stock_movement_identity(&movement("mov-1", "prod-1", "store-a")).is_ok());
    let cases: [(StockMovementPayload, &str); 6] = [
        (movement("mov 1", "prod-1", "store-a"), "id"),
        (movement("mov\t1", "prod-1", "store-a"), "id"),
        (movement("mov-1", "prod 1", "store-a"), "item_id"),
        (movement("mov-1", "prod\u{1}1", "store-a"), "item_id"),
        (movement("mov-1", "prod-1", "store a"), "store_id"),
        (movement("mov-1", "prod-1", "store\u{7f}a"), "store_id"),
    ];
    for (payload, want_field) in cases {
        match refuse_empty_stock_movement_identity(&payload) {
            Err(CoreError::Validation { field, message }) => {
                assert_eq!(field, "payload");
                assert_eq!(
                    message,
                    format!(
                        "invalid pull payload: stock.movement requires a \
                         non-empty, unpadded {want_field}"
                    )
                );
            }
            other => panic!(
                "{want_field} interior whitespace/control: expected Validation, got {other:?}"
            ),
        }
    }
}
