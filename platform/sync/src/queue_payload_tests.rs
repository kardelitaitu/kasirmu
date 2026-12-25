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
