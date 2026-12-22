//! The sync-applied refund must leave a CHAINED audit row.
//!
//! `apply_refund_with_sale_in_tx` is the arm that replays an accepted refund on
//! every other terminal. Until 2026-12-22 it wrote its `sale.refund` audit row
//! with a hand-rolled eight-column INSERT, which leaves `hash = ''` — the same
//! shape `REFUND-AUDIT-UNCHAINED-01` repaired on the originator (`create_refund`)
//! in `e3de27e8a`. `VERIFY_AUDIT_CHAIN_SQL` walks `WHERE hash != ''`, so those
//! rows were SKIPPED by the verifier rather than failing it: on any peer
//! terminal the audit record of a money refund could be edited and
//! `verify_audit_chain` still answered `is_valid: true`.
//!
//! These tests drive the PUBLIC path (`SyncQueue::apply_remote`) rather than the
//! applier, because the applier is `pub(super)` and a test that reaches it
//! directly would prove a writer the dispatch might stop calling.

use kasirmu_core::{Store, migrations};
use platform_sync::queue::SyncQueue;

const REFUND_PAYLOAD: &str = r#"{"id":"ref-1","sale_id":"sale-1","total_minor":1000,"currency":"IDR","reason":"customer returned one unit","note":"","processed_by":"u1","created_at":"2026-12-22T11:00:00Z","lines":[]}"#;

/// A migrated in-memory DB with one completed sale to refund.
fn setup() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    conn.execute(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('sale-1','u1','completed',1000,'cash','IDR',1,1000,0,'2026-12-22T10:00:00Z','2026-12-22T10:00:00Z')",
        [],
    )
    .unwrap();
    conn
}

/// Apply the refund through the real sync dispatch.
fn apply(conn: &rusqlite::Connection) -> Store<'_> {
    let store = Store::new(conn);
    let queue = SyncQueue::new();
    queue
        .enqueue(&store, "refund_sale", REFUND_PAYLOAD)
        .unwrap();
    let item = queue.list_pending(&store).unwrap().remove(0);
    queue.apply_remote(&store, &item).unwrap();
    store
}

#[test]
fn applied_refund_audit_row_carries_a_chain_hash() {
    let conn = setup();
    let store = apply(&conn);

    let (rows, hash): (i64, String) = conn
        .query_row(
            "SELECT COUNT(*), MAX(hash) FROM audit_log WHERE action = 'sale.refund'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(
        rows, 1,
        "the applied refund must leave exactly one audit row"
    );
    assert!(
        !hash.is_empty(),
        "REFUND-AUDIT-UNCHAINED-01 in the sync half: the applied refund's audit \
         row has hash = '' , so verify_audit_chain's `WHERE hash != ''` walk \
         never checks it"
    );

    // The shipped payload must carry the chain link too, or a receiving
    // terminal re-chains the row against nothing.
    let shipped: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE action = 'audit.ship'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&shipped).unwrap();
    assert!(
        v["hash"].as_str().is_some_and(|h| !h.is_empty()),
        "audit.ship payload must carry the entry hash, got {v}"
    );
}

#[test]
fn chain_verification_counts_the_applied_refund_row() {
    let conn = setup();
    let store = apply(&conn);

    let total_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    let chained_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log WHERE hash != ''", [], |r| {
            r.get(0)
        })
        .unwrap();

    let v = store.verify_audit_chain().unwrap();
    assert!(
        v.is_valid,
        "a freshly applied refund must not read as tampered"
    );
    assert_eq!(
        v.total_checked,
        u64::try_from(chained_rows).unwrap(),
        "the verifier's own coverage must equal the chained population"
    );
    assert_eq!(
        chained_rows, total_rows,
        "every audit row a refund leaves must be chained; {total_rows} rows, \
         {chained_rows} chained — the unchained ones are invisible to the walk"
    );
}

#[test]
fn an_edited_applied_refund_row_is_caught_by_the_chain() {
    // The triggers block SQL-level edits, so the realistic tamper is a file
    // rewrite or a restored backup — simulate it by dropping the UPDATE guard
    // (direct-write tools bypass triggers the same way), then editing `details`.
    // A chained row fails the walk; an unchained one was skipped and the log
    // still read as valid.
    let conn = setup();
    let store = apply(&conn);
    conn.execute_batch("DROP TRIGGER audit_log_immutable_update;")
        .unwrap();
    conn.execute(
        "UPDATE audit_log SET details = '{\"refund_id\":\"ref-1\",\"total_minor\":1}' WHERE action = 'sale.refund'",
        [],
    )
    .unwrap();
    let v = store.verify_audit_chain().unwrap();
    assert!(
        !v.is_valid,
        "an edited refund audit row must break the chain; the walk checked {} rows",
        v.total_checked
    );
    assert_eq!(
        v.broken_at_id.as_deref().map(|id| !id.is_empty()),
        Some(true),
        "the walk must name the row it broke at"
    );
}
