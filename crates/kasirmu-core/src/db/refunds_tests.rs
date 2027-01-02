use super::*;
use crate::migrations;
use crate::{Cart, CartLine, Refund, RefundLine, Sale, Sku};
use rusqlite::Connection;

fn tender(amount_minor: i64) -> Vec<crate::PaymentSplitArg> {
    vec![crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }]
}

fn make_single_line_sale(sku: &str, qty: i64, unit_minor: i64) -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), qty, price(unit_minor)))
        .unwrap();
    Sale::from_cart(&cart).unwrap()
}

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

fn price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

fn seed_completed_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('ref-p1', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('ref-sale-1', 700, 'USD', 2, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"ref-sl-1\",\"sku\":\"COFFEE\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":2}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ref-sl-1', 'ref-sale-1', 'COFFEE', 2, 350, 700, 'USD', 1);"
    ).unwrap();
}

/// Seed a sale with multi-location split deductions for FIFO testing.
/// Loc A gets 2, Loc B gets 3.
fn seed_split_location_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO inventory_locations (id, name, type) VALUES
            ('loc-store', 'Store Inventory', 'store'),
            ('loc-wh-a', 'Warehouse A', 'warehouse');
         INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('p-cho', 'CHO-001', 'Choco Bar', 500, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('split-sale-1', 2500, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"split-sl-1\",\"sku\":\"CHO-001\",\"deductions\":[{\"location_id\":\"loc-store\",\"qty\":2,\"sold_at\":\"2026-07-19T10:00:00Z\"},{\"location_id\":\"loc-wh-a\",\"qty\":3,\"sold_at\":\"2026-07-19T10:00:01Z\"}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('split-sl-1', 'split-sale-1', 'CHO-001', 5, 500, 2500, 'USD', 1);"
    ).unwrap();
}

/// REFUND-AUDIT-UNCHAINED-01: a refund's audit row must join the hash chain.
///
/// `create_refund` hand-rolled its `audit_log` INSERT with the eight legacy
/// columns, so the row was born with `hash = ''` — and `VERIFY_AUDIT_CHAIN_SQL`
/// walks `WHERE hash != ''` (a filter that exists to grandfather pre-chain
/// rows). The refund row was therefore *skipped*, not failed: an operator can
/// edit or delete the audit record of a money refund and `verify_audit_chain`
/// still answers `is_valid: true` with an unchanged `total_checked`. Same
/// family as TOPOLOGY-AUDIT-02, which repaired the publish row by writing it
/// through `Store::log_audit_in_tx`.
#[test]
fn a_refund_audit_row_is_visible_to_the_hash_chain_walk() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    let verification = s.verify_audit_chain().unwrap();
    assert!(verification.is_valid, "the chain itself must be unbroken");

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    let chained: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log WHERE hash != ''", [], |r| {
            r.get(0)
        })
        .unwrap();
    let actions: Vec<String> = conn
        .prepare("SELECT action FROM audit_log ORDER BY action")
        .unwrap()
        .query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(
        rows, chained,
        "every audit row must join the hash chain, but this refund left {actions:?} with \
         hash = '' — those rows are SKIPPED by the walk, so their audit record can be \
         tampered with and verify_audit_chain still reports a clean log"
    );
    assert_eq!(verification.total_checked as i64, chained);
}

#[test]
fn create_refund_persists() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![line],
    );

    s.create_refund(&refund).unwrap();

    let refunds = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].total.minor_units, 700);
    assert_eq!(refunds[0].total.currency, usd());
    assert_eq!(refunds[0].reason, "customer changed mind");
    assert_eq!(refunds[0].processed_by, "user-1");
    assert_eq!(refunds[0].lines.len(), 1);
    assert_eq!(refunds[0].lines[0].sku, "COFFEE");
    assert_eq!(refunds[0].lines[0].qty, 2);
}

#[test]
fn create_refund_nonexistent_sale_fails() {
    let conn = fresh();
    let s = store(&conn);

    let line = RefundLine::new("sl-x", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new("nonexistent", price(350), "test", "", "user-1", vec![line]);

    let result = s.create_refund(&refund);
    assert!(result.is_err());
}

#[test]
fn list_refunds_empty_for_sale() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let refunds = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds, []);
}

#[test]
fn total_refunded_for_sale_no_refunds() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    // No refunds → zero balance (not NotFound — callers use this as a
    // refundable-balance check).
    let result = s.total_refunded_for_sale("ref-sale-1").unwrap();
    assert_eq!(result.minor_units, 0);
    assert_eq!(result.currency, usd());
}

/// RED: a sale must not be refunded for MORE than the original total. The
/// current code applies no over-refund guard — the same completed sale can
/// be refunded unlimited times, and each refund restores stock.
#[test]
fn create_refund_rejects_over_refund() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // First refund: $7 (full amount).
    let line1 = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund1 = Refund::new(
        "ref-sale-1",
        price(700),
        "refund",
        "",
        "user-1",
        vec![line1],
    );
    s.create_refund(&refund1).unwrap();

    // Second refund: $3.50 (partial — total refunded would be $10.50 > $7 sale).
    let line2 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let refund2 = Refund::new(
        "ref-sale-1",
        price(350),
        "over-refund",
        "",
        "user-1",
        vec![line2],
    );
    let err = s.create_refund(&refund2).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "over-refunding a sale must be rejected, got: {err:?}"
    );
}

/// COR-26: the persistence guard must not trust its callers. A refund whose
/// currency differs from the sale's recorded currency must be rejected at
/// `create_refund` — otherwise the over-refund guard (which sums refunds
/// `WHERE currency = <refund currency>`) can be bypassed by refunding the
/// same sale once per currency, and cross-currency minor-unit amounts are
/// compared against the wrong unit entirely.
#[test]
fn create_refund_rejects_currency_mismatch() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let eur: Currency = "EUR".parse().unwrap();
    let line = RefundLine::new(
        "ref-sl-1",
        "COFFEE",
        2,
        Money {
            minor_units: 350,
            currency: eur,
        },
        Money {
            minor_units: 700,
            currency: eur,
        },
    );
    let refund = Refund::new(
        "ref-sale-1",
        Money {
            minor_units: 700,
            currency: eur,
        },
        "wrong currency",
        "",
        "user-1",
        vec![line],
    );

    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::CurrencyMismatch(..)),
        "a refund in a currency other than the sale's must be rejected, got: {err:?}"
    );
}

/// Originator parity with the sync ingest currency audit (2b73d96c5):
/// a prior refund stored under a spelling variant (`usd`, by a legacy
/// or divergent writer) is still money already refunded and must count
/// against the cumulative cap. Exact-match SUM missed it, so a second
/// refund paid out past the sale total.
#[test]
fn create_refund_cap_counts_spelling_variant_prior_refunds() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by, created_at)
         VALUES ('prior-r', 'ref-sale-1', 700, 'usd', 'replayed', 'user-1', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new("ref-sale-1", price(350), "second", "", "user-1", vec![line]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "prior lowercase refund must count against the cap, got: {err:?}"
    );
}

/// A sale row spelled ` usd ` and a refund minted with lowercase
/// `Currency(*b"usd")` bytes (the pub field bypasses `FromStr`
/// normalisation) are the same money: the refund lands and what is
/// STORED is the canonical code exact-match SQL reads back.
#[test]
fn create_refund_accepts_spelling_variants_and_stores_canonical() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET currency = ' usd ' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let lower = |minor: i64| Money {
        minor_units: minor,
        currency: Currency(*b"usd"),
    };
    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, lower(350), lower(350));
    let refund = Refund::new(
        "ref-sale-1",
        lower(350),
        "variant",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();
    let stored: (String, String) = conn
        .query_row(
            "SELECT r.currency, rl.currency FROM refunds r
             JOIN refund_lines rl ON rl.refund_id = r.id WHERE r.sale_id = 'ref-sale-1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(stored, ("USD".to_string(), "USD".to_string()));
}

/// Garbage header bytes are not a currency at all: refuse as
/// Validation on `currency` before anything is written, rather than
/// storing them verbatim or reporting a mismatch against the sale.
#[test]
fn create_refund_rejects_garbage_currency_bytes() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let garbage = Money {
        minor_units: 350,
        currency: Currency(*b"U1D"),
    };
    let refund = Refund::new("ref-sale-1", garbage, "garbage", "", "user-1", vec![]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "garbage currency bytes must refuse as Validation, got: {err:?}"
    );
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

/// A line denominated unlike its header (unit price OR line total)
/// must refuse: the per-line ceiling compares minor units, so a EUR
/// line under a USD header measures foreign units against USD bounds
/// and stores the foreign code verbatim.
#[test]
fn create_refund_rejects_line_currency_unlike_header() {
    let eur: Currency = "EUR".parse().unwrap();
    let eur_money = |minor: i64| Money {
        minor_units: minor,
        currency: eur,
    };
    for (unit, total) in [(eur_money(350), price(350)), (price(350), eur_money(350))] {
        let conn = fresh();
        seed_completed_sale(&conn);
        let s = store(&conn);
        let line = RefundLine::new("ref-sl-1", "COFFEE", 1, unit, total);
        let refund = Refund::new(
            "ref-sale-1",
            price(350),
            "line fx",
            "",
            "user-1",
            vec![line],
        );
        let err = s.create_refund(&refund).unwrap_err();
        assert!(
            matches!(err, CoreError::CurrencyMismatch(..)),
            "line currency unlike header must refuse, got: {err:?}"
        );
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "refused refund must not persist");
    }
}

/// Kasbon spelling variants: an uncollected tender stored `usd` must
/// still count as uncollected (exact-match SUM read it as collected
/// and paid cash for money never received), and a receivable stored
/// `usd` must still shrink when the refund cancels the debt.
#[test]
fn create_refund_kasbon_counts_spelling_variant_payment_and_receivable() {
    // Uncollected tender, no receivable: refund is all cash-out
    // against zero collected, so it must refuse.
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-1', 'ref-sale-1', 'pay_later', 700, 'usd', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new("ref-sale-1", price(700), "kasbon", "", "user-1", vec![]);
    assert!(
        s.create_refund(&refund).is_err(),
        "lowercase uncollected tender must not read as collected cash"
    );

    // Receivable spelled lowercase: the applied half must shrink it.
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-1', 'ref-sale-1', 'pay_later', 700, 'USD', '2025-01-01T00:00:00.000Z');
         INSERT INTO customers (id, name, created_at, updated_at)
           VALUES ('cust-1', 'Kasbon', '2025-01-01', '2025-01-01');
         INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                  amount_minor, paid_minor, currency, status)
           VALUES ('recv-1', 'default', 'cust-1', 'ref-sale-1', 'pos', 'KASBON-1',
                   700, 0, 'usd', 'open');",
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new("ref-sale-1", price(700), "kasbon", "", "user-1", vec![]);
    s.create_refund(&refund).unwrap();
    let status: String = conn
        .query_row(
            "SELECT status FROM receivables WHERE id = 'recv-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "paid", "lowercase receivable must shrink to paid");
}

/// `total_refunded_for_sale` sums spelling variants of the sale's
/// currency, including a padded/lowercase sale row itself.
#[test]
fn total_refunded_for_sale_counts_spelling_variants() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "UPDATE sales SET currency = ' usd ' WHERE id = 'ref-sale-1';
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by, created_at) VALUES
            ('r-a', 'ref-sale-1', 300, 'usd', 'a', 'user-1', '2025-01-01T00:00:00.000Z'),
            ('r-b', 'ref-sale-1', 200, ' USD ', 'b', 'user-1', '2025-01-01T00:00:00.000Z'),
            ('r-c', 'ref-sale-1', 999, 'EUR', 'c', 'user-1', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let s = store(&conn);
    let total = s.total_refunded_for_sale("ref-sale-1").unwrap();
    assert_eq!(total.minor_units, 500);
    assert_eq!(total.currency, usd());
}

/// COR-25: the over-refund guard must fail CLOSED. The cumulative SUM read
/// used `.unwrap_or(0)`, so a read error — e.g. an integer SUM overflowing
/// to float and failing the i64 decode — was silently read as "no refunds
/// yet" and the guard let the refund through. Seed a sale totalling
/// `i64::MAX` with two recorded refunds of `i64::MAX/2 + 1` each (the shape
/// sync replay or a direct write can produce), making the SUM unreadable,
/// then attempt a third refund: it must be rejected, not treated as the
/// first one.
#[test]
fn over_refund_guard_fails_closed_when_cumulative_sum_unreadable() {
    let conn = fresh();
    let half = i64::MAX / 2 + 1; // 4_611_686_018_427_387_904
    conn.execute_batch(&format!(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('ovf-sale', {max}, 'USD', 0, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, processed_by, created_at) VALUES
             ('ovf-r1', 'ovf-sale', {half}, 'USD', 'replayed', 'user-1', '2025-01-01T00:00:00.000Z'),
             ('ovf-r2', 'ovf-sale', {half}, 'USD', 'replayed', 'user-1', '2025-01-01T00:00:00.000Z');",
        max = i64::MAX
    ))
    .unwrap();
    let s = store(&conn);

    let refund = Refund::new("ovf-sale", price(1), "third", "", "user-1", vec![]);
    let result = s.create_refund(&refund);
    assert!(
        result.is_err(),
        "guard must fail closed when the cumulative refunded SUM cannot be read, \
         got Ok — the refund was accepted against an unknown refunded balance"
    );

    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE sale_id = 'ovf-sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 2, "the rejected refund must not be persisted");
}

#[test]
fn multiple_partial_refunds() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // First refund: 1 item.
    let line1 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let r1 = Refund::new(
        "ref-sale-1",
        price(350),
        "partial",
        "",
        "user-1",
        vec![line1],
    );
    s.create_refund(&r1).unwrap();

    // Second refund: 1 item.
    let line2 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let r2 = Refund::new(
        "ref-sale-1",
        price(350),
        "partial",
        "",
        "user-1",
        vec![line2],
    );
    s.create_refund(&r2).unwrap();

    let refunds = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds.len(), 2);
    assert_eq!(refunds[0].total.minor_units, 350);
    assert_eq!(refunds[1].total.minor_units, 350);

    // Verify audit log entries.
    let audit_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.refund' AND target_id = 'ref-sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 2);
}

// ── ADR-19 §5.3 FIFO refund stock restoration tests ─────────────

fn get_stock_at(conn: &Connection, sku: &str, location_id: &str) -> i64 {
    conn.query_row(
        "SELECT COALESCE(qty, 0) FROM stock_summary
         WHERE item_id = (SELECT id FROM products WHERE sku = ?1)
         AND location_id = ?2",
        rusqlite::params![sku, location_id],
        |row| row.get(0),
    )
    .unwrap_or(0)
}

/// Full refund of a split-location sale — stock should be credited
/// forward (oldest deduction first): loc-store gets +2, loc-wh-a gets +3.
#[test]
fn refund_credits_split_location_full_refund_forward_fifo() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    // Initial stock is 0 at both locations.
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-store"), 0);
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-wh-a"), 0);

    // Full refund of all 5 units.
    let line = RefundLine::new("split-sl-1", "CHO-001", 5, price(500), price(2500));
    let refund = Refund::new(
        "split-sale-1",
        price(2500),
        "full refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Stock credited forward: 2 to loc-store, 3 to loc-wh-a.
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-store"),
        2,
        "store gets 2 (oldest deduction first)"
    );
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-wh-a"),
        3,
        "warehouse gets 3 (second deduction)"
    );

    // Verify audit log.
    let audit_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.refund' AND target_id = 'split-sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 1);
}

/// Partial refund of a split-location line — stock should be credited
/// in REVERSE order (most recent deduction first): loc-wh-a gets credited
/// before loc-store.
#[test]
fn refund_credits_split_location_partial_refund_reverse_order() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    // Refund 2 of 5 units (partial).
    let line = RefundLine::new("split-sl-1", "CHO-001", 2, price(500), price(1000));
    let refund = Refund::new(
        "split-sale-1",
        price(1000),
        "partial refund 2",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Stock credited in reverse: loc-wh-a (most recent) gets 2,
    // loc-store gets 0 (remaining = 0 after warehouse covers it).
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-store"),
        0,
        "store gets 0 (partial refund credits most recent deduction first)"
    );
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-wh-a"),
        2,
        "warehouse gets 2 (most recent deduction credited first)"
    );
}

/// Partial refund that spans two deduction locations — credit crosses
/// from most recent to oldest.
#[test]
fn refund_credits_across_two_locations_partial() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    // Refund 4 of 5 units — should exhaust loc-wh-a (3) and take 1 from loc-store.
    let line = RefundLine::new("split-sl-1", "CHO-001", 4, price(500), price(2000));
    let refund = Refund::new(
        "split-sale-1",
        price(2000),
        "partial refund 4",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-wh-a"),
        3,
        "warehouse gets full 3 (most recent deduction first)"
    );
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-store"),
        1,
        "store gets remaining 1 after warehouse exhausted"
    );
}

/// Refund with qty larger than original deduction should fail.
#[test]
fn refund_qty_exceeds_original_deduction_fails() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("split-sl-1", "CHO-001", 99, price(500), price(49500));
    let refund = Refund::new(
        "split-sale-1",
        price(49500),
        "excessive refund",
        "",
        "user-1",
        vec![line],
    );
    let result = s.create_refund(&refund);
    assert!(result.is_err(), "refund exceeding original qty should fail");
    match result.unwrap_err() {
        // The over-refund (total) guard fires first — the refund amount
        // 49500 exceeds the sale total 2500. The qty guard is the
        // second-line check.
        CoreError::Validation { field, .. } => {
            assert!(
                field == "total" || field == "refund_line.qty",
                "expected total or qty validation, got field: {field}"
            );
        }
        other => panic!("expected Validation error, got: {other:?}"),
    }
}

/// Legacy sale (NULL deduction_locations) falls back to default location.
#[test]
fn refund_legacy_sale_with_null_deduction_locations() {
    let conn = fresh();
    // The default location (01926b3a-...-001) is seeded by migration 078.
    // Use the old seed that sets deduction_locations = NULL explicitly.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('legacy-p1', 'LEGACY', 'Legacy Item', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('legacy-sale-1', 200, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('legacy-sl-1', 'legacy-sale-1', 'LEGACY', 2, 100, 200, 'USD', 1);"
    ).unwrap();
    let s = store(&conn);

    let line = RefundLine::new("legacy-sl-1", "LEGACY", 2, price(100), price(200));
    let refund = Refund::new(
        "legacy-sale-1",
        price(200),
        "legacy refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Stock should be credited to default location.
    assert_eq!(
        get_stock_at(&conn, "LEGACY", "01926b3a-0000-7000-8000-000000000001"),
        2,
        "legacy refund credits to default location"
    );

    // Audit log should have the legacy warning entry (targets the refund,
    // not the sale, to avoid shadowing the primary `sale.refund` entry).
    let warn_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'sale.refund.legacy' AND target_id = ?1",
            params![refund.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        warn_count, 1,
        "legacy fallback should emit a warning audit entry"
    );

    // REFUND-AUDIT-UNCHAINED-01 covers this writer too: the warning row is
    // chained like the primary one, so a deleted or edited legacy-fallback
    // record breaks `verify_audit_chain` instead of vanishing from it.
    let verification = s.verify_audit_chain().unwrap();
    assert!(verification.is_valid, "the chain must be unbroken");
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap();
    let chained: i64 = conn
        .query_row("SELECT COUNT(*) FROM audit_log WHERE hash != ''", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        rows, chained,
        "every audit row written by a refund must join the hash chain"
    );
}

/// Verify that a refund correctly updates the stock_movements ledger.
#[test]
fn refund_creates_positive_stock_movements() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("split-sl-1", "CHO-001", 3, price(500), price(1500));
    let refund = Refund::new(
        "split-sale-1",
        price(1500),
        "partial refund 3",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Check that stock_movements has positive entries with reason 'refund' and location_id set.
    let movement_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements
             WHERE item_id = (SELECT id FROM products WHERE sku = 'CHO-001')
             AND reason = 'refund' AND delta > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        movement_count, 1,
        "should have one positive movement (wh-a gets 3)"
    );

    let total_delta: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(delta), 0) FROM stock_movements
             WHERE item_id = (SELECT id FROM products WHERE sku = 'CHO-001')
             AND reason = 'refund'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        total_delta, 3,
        "total credited delta should match refund qty"
    );
}

// ── Additional edge cases ─────────────────────────────────────

#[test]
fn create_refund_note_persisted() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "defective",
        "Customer reported broken seal",
        "user-2",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    let refunds = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].note.as_str(), "Customer reported broken seal");
    assert_eq!(refunds[0].processed_by, "user-2");
}

#[test]
fn list_refunds_nonexistent_sale_returns_empty() {
    let conn = fresh();
    let s = store(&conn);
    let refunds = s.list_refunds_for_sale("no-such-sale").unwrap();
    assert_eq!(refunds, []);
}

#[test]
fn total_refunded_for_sale_accumulates() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // First refund: 350
    let line1 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let r1 = Refund::new(
        "ref-sale-1",
        price(350),
        "partial",
        "",
        "user-1",
        vec![line1],
    );
    s.create_refund(&r1).unwrap();

    // Second refund: 350
    let line2 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let r2 = Refund::new(
        "ref-sale-1",
        price(350),
        "partial",
        "",
        "user-1",
        vec![line2],
    );
    s.create_refund(&r2).unwrap();

    let total = s.total_refunded_for_sale("ref-sale-1").unwrap();
    assert_eq!(total.minor_units, 700);
}

#[test]
fn refund_line_not_in_deductions_fails() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // A real sale_lines row that this sale's deduction_locations JSON does NOT
    // list. The guard needs that row to exist: a refund line naming no line of
    // the sale at all is refused earlier, for there being no sold quantity to
    // bound it (see create_refund_rejects_unknown_sale_line_id_on_a_legacy_sale),
    // and the JSON lookup below would never run.
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('non-existent-sl', 'ref-sale-1', 'COFFEE', 1, 350, 350, 'USD', 9)",
        [],
    )
    .unwrap();
    let s = store(&conn);

    // Refund line references a sale_line_id that doesn't exist in deduction_locations JSON.
    let line = RefundLine::new("non-existent-sl", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new("ref-sale-1", price(350), "test", "", "user-1", vec![line]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations"));
}

/// A `qty` the bound cannot read must REFUSE where it is read.
///
/// The cumulative bound under the COR-25 comment was
/// `deductions.iter().filter_map(|d| d["qty"].as_i64()).sum()`, which silently
/// dropped any entry whose qty was not an integer, leaving the bound too LOW.
/// `5e287684f` removed it, so the malformed entry is now named instead of skipped.
///
/// This is the WELL-FORMED-input case, and it is the sharper of the two: the JSON
/// parses, the entry carries a real qty of the wrong type (`"2"`, a string), and
/// every earlier shape guard passes -- so the bound is the only reader that can
/// catch it. The sibling at `a_deduction_entry_with_no_qty_understates_the_bound_
/// and_refuses_the_refund` uses a MISSING key instead; both are refused, and both
/// write no stock movement.
#[test]
fn refund_deduction_entry_with_a_non_integer_qty_fails() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('sq-p1', 'SQ', 'String Qty Item', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('sq-sale-1', 200, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"sq-sl-1\",\"sku\":\"SQ\",\"deductions\":[
                {\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":1},
                {\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":\"2\"}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('sq-sl-1', 'sq-sale-1', 'SQ', 2, 100, 200, 'USD', 1);",
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("sq-sl-1", "SQ", 1, price(100), price(100));
    let refund = Refund::new("sq-sale-1", price(100), "test", "", "user-1", vec![line]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations.qty"),
        "a non-integer qty must refuse rather than be dropped from the bound, got: {err:?}"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "and a refusal moves no stock");
}

#[test]
fn refund_malformed_deduction_locations_json_fails() {
    let conn = fresh();
    // Sale with deliberately bad JSON in deduction_locations.
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('bad-p1', 'BAD', 'Bad Item', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('bad-sale-1', 100, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{invalid json}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('bad-sl-1', 'bad-sale-1', 'BAD', 1, 100, 100, 'USD', 1);"
    ).unwrap();
    let s = store(&conn);

    let line = RefundLine::new("bad-sl-1", "BAD", 1, price(100), price(100));
    let refund = Refund::new("bad-sale-1", price(100), "test", "", "user-1", vec![line]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations"));
}

#[test]
fn list_refunds_multiple_sales_isolation() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // Also seed a second sale with a different sale ID.
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('ref-sale-2', 350, 'USD', 1, 'completed', '2025-01-02T00:00:00.000Z', '2025-01-02T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"ref-sl-2\",\"sku\":\"COFFEE\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":1}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ref-sl-2', 'ref-sale-2', 'COFFEE', 1, 350, 350, 'USD', 1);"
    ).unwrap();
    let s = store(&conn);

    // Refund for sale-1
    let line1 = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let r1 = Refund::new(
        "ref-sale-1",
        price(350),
        "partial",
        "",
        "user-1",
        vec![line1],
    );
    s.create_refund(&r1).unwrap();

    // Only refunds for sale-1 should appear
    let refunds1 = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds1.len(), 1);

    // Sale-2 should have zero refunds
    let refunds2 = s.list_refunds_for_sale("ref-sale-2").unwrap();
    assert_eq!(refunds2, []);
}

#[test]
fn total_refunded_for_nonexistent_sale_returns_not_found() {
    let conn = fresh();
    let s = store(&conn);
    let err = s.total_refunded_for_sale("no-such-sale").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

/// A NEGATIVE refund total must not CREDIT the customer's lifetime spend.
///
/// The reversal is `MAX(total_spent_minor - ?1, 0)`, so subtracting a negative
/// increases the column — the opposite of the guarantee "a refund can never drive
/// the lifetime total negative". Nothing upstream refuses a negative total:
/// `Refund::new` accepts any `Money`, and `create_refund`'s guard is
/// `after > sale_total`, an UPPER bound that a negative passes trivially. The sync
/// lane takes `payload.total_minor` straight off the wire, so a corrupt or hostile
/// replicated refund reaches the same arithmetic.
///
/// The existing `reverse_lifetime_spend_clamps_at_zero` covers only the POSITIVE
/// over-refund (`4000` against `1000`), which the clamp already handles; it says
/// nothing about the direction that breaks it. This is the discriminating input,
/// VERIFIED RED with the clamp removed: lifetime spend went 5000 -> 6000.
#[test]
fn a_negative_refund_total_does_not_credit_lifetime_spend() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, total_spent_minor, created_at, updated_at) VALUES
            ('cust-neg', 'Neg', 5000, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         UPDATE sales SET customer_id = 'cust-neg' WHERE id = 'ref-sale-1';",
    )
    .unwrap();

    // A negative total, as a corrupt replicated payload would carry it.
    crate::db::refunds::reverse_customer_spend_on_refund(
        &conn,
        CustomerSpendReversal {
            customer_id: "cust-neg",
            sale_id: "ref-sale-1",
            refund_id: "refund-neg",
            refund_total_minor: -1000,
            sale_total_minor: 700,
            sale_base_total_minor: None,
            at: "2025-02-01T00:00:00.000Z",
        },
    )
    .unwrap();

    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-neg'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        spent, 5000,
        "a negative refund total must not increase lifetime spend"
    );
}

/// The base-currency conversion must not wrap into a CREDIT.
///
/// `reverse_customer_spend_on_refund` prorates the refund into base currency as
/// `refund_total × base_total / sale_total` (half-up in i128), then narrowed the
/// quotient with `as i64`. When the conversion factor is large — a client-supplied
/// `sale_base_total_minor` far above `sale_total_minor`, which no column bounds
/// against the other — the quotient exceeds `i64::MAX` and the cast wraps
/// NEGATIVE, so the clamped `MAX(total_spent_minor - ?, 0)` subtracts a negative
/// and credits the customer. Measured: refund 1000 at base `i64::MAX` against a
/// sale total of 1 wraps to exactly -1000, so spend 500 would become 1500.
///
/// A conversion that cannot be represented means "the whole lifetime spend is
/// refunded", never "the customer gains" — hence the clamp at zero.
#[test]
fn a_base_currency_conversion_cannot_wrap_into_a_credit() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, total_spent_minor, created_at, updated_at) VALUES
            ('cust-wrap', 'Wrap', 500, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();

    crate::db::refunds::reverse_customer_spend_on_refund(
        &conn,
        CustomerSpendReversal {
            customer_id: "cust-wrap",
            sale_id: "ref-sale-1",
            refund_id: "refund-wrap",
            refund_total_minor: 1000,
            sale_total_minor: 1,
            sale_base_total_minor: Some(i64::MAX),
            at: "2025-02-01T00:00:00.000Z",
        },
    )
    .unwrap();

    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-wrap'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        spent, 0,
        "an overflowing conversion must clamp at zero, never credit the customer"
    );
}

#[test]
fn refund_zero_price_line_restores_stock() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // A refund with zero-price line but positive qty should still restore stock.
    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(0), price(0));
    let refund = Refund::new(
        "ref-sale-1",
        price(0),
        "zero price",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Stock should still be restored despite zero monetary value.
    let movement_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_movements WHERE reason = 'refund' AND delta > 0",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        movement_count, 1,
        "zero-price refund should still create stock movement"
    );
}

#[test]
fn refund_empty_lines_vector_persists_refund_header() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // Refund with empty lines vec — still creates the refund header row.
    let refund = Refund::new("ref-sale-1", price(0), "void", "", "user-1", vec![]);
    s.create_refund(&refund).unwrap();

    let refunds = s.list_refunds_for_sale("ref-sale-1").unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].reason, "void");
    assert_eq!(refunds[0].lines.len(), 0);
}

#[test]
fn refund_partial_exact_qty_treated_as_full_forward_fifo() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);

    // Refund qty = total_deducted = 5 (exact match). Code does
    // `if refund_qty >= total_deducted` → forward FIFO path.
    let line = RefundLine::new("split-sl-1", "CHO-001", 5, price(500), price(2500));
    let refund = Refund::new(
        "split-sale-1",
        price(2500),
        "full refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // Forward FIFO: loc-store gets 2, loc-wh-a gets 3.
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-store"), 2);
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-wh-a"), 3);
}

// ── LOY-03 wiring: create_refund reverses loyalty in-tx ────────

#[test]
fn create_refund_reverses_loyalty_proportionally() {
    let conn = fresh();
    seed_completed_sale(&conn); // total 700 USD
    conn.execute(
        "INSERT INTO customers (id, name, notes, created_at, updated_at)
         VALUES ('cust-ref', 'Bob', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE sales SET customer_id = 'cust-ref' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    // Bronze: 700 earns 70 points.
    s.earn_points("cust-ref", "ref-sale-1", 700).unwrap();

    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "one of two cups",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    // 350/700 of 70 points = 35 reversed.
    let reversed: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(points), 0) FROM loyalty_transactions WHERE sale_id = 'ref-sale-1' AND txn_type = 'refund_reversal'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reversed, -35);
    let points: i64 = conn
        .query_row(
            "SELECT points FROM loyalty_accounts WHERE customer_id = 'cust-ref'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(points, 35);
}

#[test]
fn create_refund_without_loyalty_still_succeeds() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "changed mind",
        "",
        "user-1",
        vec![line],
    );
    // No earn txn on this sale: reversal is a no-op, refund unaffected.
    s.create_refund(&refund).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM loyalty_transactions", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn create_refund_reduces_customer_lifetime_spend() {
    let conn = fresh();
    seed_completed_sale(&conn); // total 700 USD
    conn.execute(
        "INSERT INTO customers (id, name, notes, total_spent_minor, created_at, updated_at)
         VALUES ('cust-ref', 'Bob', '', 700, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE sales SET customer_id = 'cust-ref' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "half back",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-ref'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 350, "lifetime spend drops by the refunded amount");
}

#[test]
fn create_refund_spend_reversal_floors_at_zero() {
    let conn = fresh();
    seed_completed_sale(&conn); // total 700 USD
    // Legacy customer whose spend was never accrued (projection gap).
    conn.execute(
        "INSERT INTO customers (id, name, notes, total_spent_minor, created_at, updated_at)
         VALUES ('cust-ref', 'Bob', '', 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE sales SET customer_id = 'cust-ref' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "full refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-ref'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 0, "spend floors at zero, never negative");
}

// ── C64: the clamp's reachable set, measured rather than assumed ─────
//
// C64's claim: because the accrual is an increment and the reversal is a
// CLAMPED subtraction, a refund applied before its sale is counted would be
// swallowed by the floor, and a later accrual would then add the full sale on
// top of a base that never absorbed the refund.
//
// INVESTIGATED 2026-09-25, and the arithmetic is exactly as C64 describes —
// the case below shows 0 where a non-clamping subtraction gives -350. But the
// ORDERING IS NOT REACHABLE, and that is the finding:
//
//   1. The product path refuses it. `process_refund` (kasirmu-bridge
//      refunds.rs:109-114) rejects any sale whose status is not Completed, and
//      the accrual runs on the transition TO completed (finalize_sale ->
//      apply_customer_stats_on_completion). A sale is therefore always accrued
//      before it can be refunded.
//   2. The sync path refuses it too, for a different reason. When a refund
//      arrives for a sale this terminal does not have, the applier takes
//      `credit_refund_effect_without_sale`
//      (`platform/sync/src/queue/appliers_refund.rs:682`), which credits STOCK
//      only — its own doc comment says loyalty and customer spend "have nothing
//      to attach to, and this arm never fabricates a sale row".
//
// The ordering is now SAFE BY NETTING rather than by unreachability:
// `apply_customer_stats_on_completion` subtracts the sale's refunds from the
// earn basis (FINALIZE-ACCRUES-THE-REFUNDED-AMOUNT-01), so even with the guard
// bypassed by hand the customer reads 350 — what they actually paid — instead of
// the 700 this case used to record. Kept because it proves the floor is still
// load-bearing for the reversal, and that the accrual no longer depends on the
// caller keeping refunds away from an uncompleted sale.
#[test]
fn a_refund_before_accrual_nets_out_even_with_the_ordering_bypassed() {
    let conn = fresh();
    seed_completed_sale(&conn);

    // Force the ordering C64 describes, bypassing the bridge guard above. If a
    // future refactor removes that guard, this test still passes while the
    // real path starts double-counting — the guard's own tests are what cover
    // that (kasirmu-bridge refunds_tests.rs).
    conn.execute(
        "UPDATE sales SET status = 'pending' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO customers (id, name, notes, total_spent_minor, created_at, updated_at)
         VALUES ('cust-ref', 'Bob', '', 0, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE sales SET customer_id = 'cust-ref' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();

    let s = store(&conn);
    let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "before accrual",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    let spent = |c: &Connection| -> i64 {
        c.query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-ref'",
            [],
            |r| r.get(0),
        )
        .unwrap()
    };

    // The clamp eats the reversal: 0, not -350. FALSIFIED by removing the
    // clamp, which yields -350 — so this asserts the floor is load-bearing.
    assert_eq!(
        spent(&conn),
        0,
        "the clamp swallows a reversal with nothing to reverse"
    );

    // The clamp swallowed the reversal (0, not −350), so the accrual cannot lean on
    // it. What keeps the customer honest here is the netting inside the accrual:
    // 700 gross − 350 refunded = 350.
    s.finalize_sale("ref-sale-1").unwrap();
    assert_eq!(
        spent(&conn),
        350,
        "the accrual nets the refund, so a bypassed ordering no longer double-counts"
    );
}

// ── Cumulative QUANTITY bound ──────────────────────────────────
//
// The sale total bounds VALUE; nothing bounded UNITS per sale line, so one
// line could be refunded again and again — each refund restoring stock — as
// long as each refund stayed inside the money bound. These tests pin the
// quantity bound. The seeded sale also carries a second line, so a rejection
// can be attributed to the quantity guard rather than to the money guard.

/// The canonical default location, seeded by migration 078.
const DEFAULT_LOC: &str = "01926b3a-0000-7000-8000-000000000001";

/// Seed a completed sale whose first line sold 10 units of TEA at 100 (1000)
/// plus a second line of 1 unit of JAM at 500, for a sale total of 1500, with
/// both lines deducted from the default location.
///
/// The 500 of non-TEA value matters: it lets a repeated refund stay inside the
/// cumulative MONEY bound while exceeding the TEA line's sold quantity —
/// exactly the hole the cumulative QUANTITY bound closes.
fn seed_quantity_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('qty-p1', 'TEA', 'Tea', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('qty-p2', 'JAM', 'Jam', 500, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('qty-sale-1', 1500, 'USD', 2, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"qty-sl-1\",\"sku\":\"TEA\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":10}]},{\"sale_line_id\":\"qty-sl-2\",\"sku\":\"JAM\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":1}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('qty-sl-1', 'qty-sale-1', 'TEA', 10, 100, 1000, 'USD', 1),
            ('qty-sl-2', 'qty-sale-1', 'JAM', 1, 500, 500, 'USD', 2);"
    ).unwrap();
}

/// A refund of [qty] units of the 10-unit TEA line, charged at [minor] minor
/// units in the sale's currency.
fn tea_refund(qty: i64, minor: i64) -> Refund {
    let line = RefundLine::new("qty-sl-1", "TEA", qty, price(100), price(minor));
    Refund::new(
        "qty-sale-1",
        price(minor),
        "quantity bound",
        "",
        "user-1",
        vec![line],
    )
}

/// Repeated 60%-of-sold refunds of one line: the FIRST is legitimate, the
/// SECOND already returns 12 of the 10 units sold and must be rejected (and
/// not by the money bound — 600 + 600 is 1200 of a 1500 sale), and nothing
/// after it is accepted for that line.
#[test]
fn create_refund_rejects_repeated_60_percent_quantity_refunds() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    // 60% of the 10 units sold = 6 units.
    s.create_refund(&tea_refund(6, 600)).unwrap();
    assert_eq!(
        get_stock_at(&conn, "TEA", DEFAULT_LOC),
        6,
        "the first 60% refund credits its own units"
    );

    let err = s.create_refund(&tea_refund(6, 600)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "12 cumulative units of a 10-unit line must be rejected by the \
         QUANTITY bound (the money bound cannot fire: 1200 of 1500), got: {err:?}"
    );

    // A third refund of the same line — priced so low that only a quantity
    // guard can object — is still rejected.
    let third = s.create_refund(&tea_refund(6, 100)).unwrap_err();
    assert!(
        matches!(third, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "a third refund of an exhausted line must be rejected, got: {third:?}"
    );

    let refund_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE sale_id = 'qty-sale-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let line_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refund_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(refund_rows, 1, "a rejected refund persists no header row");
    assert_eq!(line_rows, 1, "a rejected refund persists no line row");
    assert_eq!(
        get_stock_at(&conn, "TEA", DEFAULT_LOC),
        6,
        "rejected refunds must not restore a single unit"
    );
}

/// Two legitimate partial refunds that together reach the sold quantity, then a
/// third unit that overshoots: 6 + 4 = 10 accepted, +1 rejected. This is the
/// shape the missing bound allowed — one line refunded several times — stopped
/// exactly at the sold quantity.
#[test]
fn create_refund_accepts_partials_to_full_qty_and_rejects_the_third() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    s.create_refund(&tea_refund(6, 600)).unwrap(); // 60% of sold
    s.create_refund(&tea_refund(4, 400)).unwrap(); // remaining 40%

    assert_eq!(
        get_stock_at(&conn, "TEA", DEFAULT_LOC),
        10,
        "two partial refunds summing to the sold quantity credit all 10 units"
    );

    let err = s.create_refund(&tea_refund(1, 100)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "one unit past the sold quantity must be rejected, got: {err:?}"
    );
    assert_eq!(get_stock_at(&conn, "TEA", DEFAULT_LOC), 10);
    assert_eq!(s.list_refunds_for_sale("qty-sale-1").unwrap().len(), 2);
}

/// A legitimate full-quantity refund — the whole line at full value — must
/// still succeed and must restore the entire quantity. Guards against a bound
/// that rejects the boundary case it exists to allow (prior + requested ==
/// sold).
#[test]
fn create_refund_full_quantity_refund_still_succeeds() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    s.create_refund(&tea_refund(10, 1000)).unwrap();

    let refunds = s.list_refunds_for_sale("qty-sale-1").unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(refunds[0].lines[0].qty, 10);
    assert_eq!(
        get_stock_at(&conn, "TEA", DEFAULT_LOC),
        10,
        "a full-quantity refund credits the whole line back"
    );
    assert_eq!(
        s.total_refunded_for_sale("qty-sale-1").unwrap().minor_units,
        1000
    );
}

/// The bound is per sale line, not per sale: exhausting the TEA line must not
/// block a refund of the JAM line on the same sale.
#[test]
fn create_refund_quantity_bound_is_per_line_not_per_sale() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    s.create_refund(&tea_refund(10, 1000)).unwrap();

    let jam = RefundLine::new("qty-sl-2", "JAM", 1, price(500), price(500));
    let refund = Refund::new(
        "qty-sale-1",
        price(500),
        "other line",
        "",
        "user-1",
        vec![jam],
    );
    s.create_refund(&refund)
        .unwrap_or_else(|e| panic!("a distinct sale line must stay refundable, got: {e:?}"));

    assert_eq!(
        get_stock_at(&conn, "TEA", DEFAULT_LOC),
        10,
        "the exhausted TEA line is credited once, not twice"
    );
    assert_eq!(
        get_stock_at(&conn, "JAM", DEFAULT_LOC),
        1,
        "the second line's refund credits its own unit"
    );
}

// ── The credit path that has no deduction_locations ────────────
//
// Both cumulative bounds are only meaningful if the line they bound against
// exists. refund_lines.sale_line_id carries NO foreign key
// (migrations/20260813_init.sql:537-539), so a bogus id inserts cleanly, and a
// legacy or imported sale — create_sale never writes deduction_locations
// (sales_crud.rs:150-156) — routes restoration to
// credit_refund_to_default_location, which credited refund_line.qty with
// neither a per-line nor a cumulative bound. The money cap cannot see it
// either: it folds the CALLER-SUPPLIED line total, so a refund priced at zero
// passes it with room to spare.

/// Seed a legacy sale: deduction_locations explicitly NULL (the import/CLI
/// shape), one 10-unit line of TEA2 at 100 (1000) inside a 1500 sale, so the
/// money bound keeps a wide margin and only a quantity bound can object.
fn seed_legacy_quantity_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('legx-p1', 'TEA2', 'Tea2', 100, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('legx-sale-1', 1500, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('legx-sl-1', 'legx-sale-1', 'TEA2', 10, 100, 1000, 'USD', 1);"
    ).unwrap();
}

/// A refund of [qty] units of the legacy 10-unit line at [minor] of value.
fn legacy_refund(qty: i64, minor: i64) -> Refund {
    let line = RefundLine::new("legx-sl-1", "TEA2", qty, price(100), price(minor));
    Refund::new(
        "legx-sale-1",
        price(minor),
        "legacy qty",
        "",
        "user-1",
        vec![line],
    )
}

/// THE REPRODUCE, and it FAILS AGAINST HEAD: a legacy (deduction_locations
/// NULL) completed sale, one refund line whose sale_line_id exists in no
/// sale_lines row, qty 10^9, priced at zero so the money cap never engages.
/// HEAD's 0b guard CONTINUED past the missing row and the default-location
/// credit path had no bound at all, so this returned Ok and put a billion
/// phantom units on the shelf. Absence of a row is not a licence to mint
/// stock: it must be rejected, persist nothing, and credit nothing.
#[test]
fn create_refund_rejects_unknown_sale_line_id_on_a_legacy_sale() {
    let conn = fresh();
    seed_legacy_quantity_sale(&conn);
    let s = store(&conn);

    let ghost = RefundLine::new("legx-sl-GHOST", "TEA2", 1_000_000_000, price(0), price(0));
    let refund = Refund::new(
        "legx-sale-1",
        price(0),
        "phantom stock",
        "",
        "user-1",
        vec![ghost],
    );

    let err = s
        .create_refund(&refund)
        .expect_err("a refund line naming no line of this sale must be rejected");
    assert!(
        matches!(&err, CoreError::Validation { field, .. }
            if *field == "refund_line.sale_line_id"),
        "the unknown sale_line_id must be refused by the quantity guard, got: {err:?}"
    );

    let credited: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(delta), 0) FROM stock_movements WHERE reason = 'refund'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        credited, 0,
        "not one unit may reach the shelf for a bogus line"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "the rejected refund persists nothing");
}

/// The cumulative case on the path with no deduction_locations: three partial
/// refunds of a legacy 10-unit line, each individually plausible and each
/// priced so the money cap waves it through. 4 + 4 land, the third 4 is
/// rejected at 12 of 10, and the last 2 units still fit — the bound stops at
/// sold, not before it.
#[test]
fn create_refund_bounds_cumulative_quantity_on_a_legacy_sale_line() {
    let conn = fresh();
    seed_legacy_quantity_sale(&conn);
    let s = store(&conn);

    s.create_refund(&legacy_refund(4, 300)).unwrap();
    s.create_refund(&legacy_refund(4, 300)).unwrap();
    assert_eq!(
        get_stock_at(&conn, "TEA2", DEFAULT_LOC),
        8,
        "two refunds of 4 units credit 8"
    );

    let err = s.create_refund(&legacy_refund(4, 300)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "the third refund takes the line past its 10 sold units, got: {err:?}"
    );
    assert_eq!(
        get_stock_at(&conn, "TEA2", DEFAULT_LOC),
        8,
        "the rejected third refund credits nothing"
    );

    s.create_refund(&legacy_refund(2, 100))
        .unwrap_or_else(|e| panic!("the last 2 units of a 10-unit line must refund, got: {e:?}"));
    assert_eq!(
        get_stock_at(&conn, "TEA2", DEFAULT_LOC),
        10,
        "exactly the sold quantity can come back, no more"
    );
}

/// The credit site's own arithmetic must not wrap. Seed a prior refund that
/// already booked i64::MAX - 1 units against the real line (a corrupt import
/// or a sync replay can), then drive credit_refund_to_default_location
/// DIRECTLY — bypassing create_refund — so this pins the add at the credit
/// site rather than the guard above it. already_credited + refund_line.qty
/// overflows i64 there; it must surface as a rejection, never as a negative
/// sum that slips the comparison and credits stock.
#[test]
fn default_location_credit_rejects_instead_of_wrapping_near_i64_max() {
    let conn = fresh();
    seed_legacy_quantity_sale(&conn);
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('legx-r-prior', 'legx-sale-1', 0, 'USD', 'prior', '', 'user-1',
                 '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('legx-rl-prior', 'legx-r-prior', 'legx-sl-1', 'TEA2', ?1, 0, 0, 'USD',
                 '2025-01-01T00:00:00.000Z')",
        params![i64::MAX - 1],
    )
    .unwrap();
    let s = store(&conn);

    let refund = Refund::new(
        "legx-sale-1",
        price(0),
        "wrap attempt",
        "",
        "user-1",
        vec![RefundLine::new("legx-sl-1", "TEA2", 10, price(0), price(0))],
    );

    let tx = conn.unchecked_transaction().unwrap();
    let outcome = s.credit_refund_to_default_location(&tx, &refund);
    match outcome {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "refund_line.qty", "wrong field: {field}");
            assert!(
                message.contains("overflow") || message.contains("exceeds"),
                "expected an overflow/bound rejection, got: {message}"
            );
        }
        Ok(()) => panic!("a wrapping quantity bound must never credit stock"),
        other => panic!("expected a Validation rejection, got: {other:?}"),
    }
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let credited: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(delta), 0) FROM stock_movements WHERE reason = 'refund'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(credited, 0, "no stock is credited when the bound overflows");
}

/// The deduction_locations path gets the same refusal: a line id absent from
/// sale_lines is rejected before that JSON is consulted (a sale whose JSON
/// lists an id the ledger never sold is exactly as unbounded as the legacy
/// path), and its cumulative bound keeps rejecting the third partial refund.
#[test]
fn deduction_path_rejects_unknown_line_and_still_bounds_cumulative_qty() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    let ghost = RefundLine::new("ghost-not-a-line", "TEA", 3, price(100), price(300));
    let refund = Refund::new(
        "qty-sale-1",
        price(300),
        "ghost line",
        "",
        "user-1",
        vec![ghost],
    );
    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. }
            if field == "refund_line.sale_line_id"),
        "an unknown sale line must be refused on the deduction path too, got: {err:?}"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refund_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused line persists nothing");

    s.create_refund(&tea_refund(6, 600)).unwrap();
    s.create_refund(&tea_refund(4, 400)).unwrap();
    let err = s.create_refund(&tea_refund(6, 300)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "12 cumulative units of a 10-unit line must be rejected, got: {err:?}"
    );
    assert_eq!(get_stock_at(&conn, "TEA", DEFAULT_LOC), 10);
}

/// The shape the shifts drawer test needs: a LEGACY sale (deduction_locations
/// NULL) with exactly one 1-unit line, refunded in full — the money bound at
/// its equality boundary (1000 of 1000) and the quantity bound at its equality
/// boundary (1 of 1 sold). Both must accept it and the unit must come back to
/// the default location. This is the proof that a fixture which names the line
/// it refunds is not blocked by either bound.
#[test]
fn legacy_sale_full_value_single_unit_refund_is_accepted() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at, product_type)
         VALUES ('p-sku', 'SKU', 'Sku', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 'retail');
         INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                            created_at, updated_at, user_id, version, deduction_locations)
         VALUES ('refund-sale-1', 1000, 'USD', 1, 'completed', 'cash',
                 '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', 'user-1', 1, NULL);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('sl-1', 'refund-sale-1', 'SKU', 1, 1000, 1000, 'USD', 1);"
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("sl-1", "SKU", 1, price(1000), price(1000));
    let refund = Refund::new(
        "refund-sale-1",
        price(1000),
        "cash refund",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap_or_else(|e| {
        panic!("a 1-unit line refunded 1 unit at full value must pass both bounds, got: {e:?}")
    });

    assert_eq!(
        get_stock_at(&conn, "SKU", DEFAULT_LOC),
        1,
        "the unit comes back to the default location"
    );
    assert_eq!(
        s.total_refunded_for_sale("refund-sale-1")
            .unwrap()
            .minor_units,
        1000
    );
}

// ── Per-line MONEY ceiling (line_total_minor is a claim, not a fact) ──
//
// refund_lines.line_minor used to be written exactly as the caller sent it.
// The quantity guard now guarantees the named sale line exists, so the booked
// value of that line is always available and the claim can be bounded by it.

/// Seed a sale whose ONE line was sold at an OVERRIDDEN price: 3 units of
/// SYRUP with unit_minor 1000 but line_minor 2400 (3 x 1000 = 3000 != 2400).
/// That mismatch is legitimate - it is what a cashier price override stores -
/// and it is why the ceiling is a pro-rated range and not an equality against
/// unit_minor * qty. deduction_locations is NULL so the legacy credit path is
/// the one under test.
fn seed_overridden_price_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('ovr-p1', 'SYRUP', 'Syrup', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('ovr-p2', 'BUTTER', 'Butter', 600, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('ovr-sale-1', 3000, 'USD', 2, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ovr-sl-1', 'ovr-sale-1', 'SYRUP', 3, 1000, 2400, 'USD', 1),
            ('ovr-sl-2', 'ovr-sale-1', 'BUTTER', 1, 600, 600, 'USD', 2);"
    ).unwrap();
}

/// A refund of [qty] units of the overridden line, CLAIMING [claimed] minor
/// units of value for it. The header total is set to the same figure, and the
/// sale carries 600 of unrelated BUTTER value, so the SALE-level money ceiling
/// (3000) stays out of the way across all three attempts and every rejection
/// below can only have come from the per-line ceiling.
fn syrup_refund(qty: i64, claimed: i64) -> Refund {
    let line = RefundLine::new("ovr-sl-1", "SYRUP", qty, price(1000), price(claimed));
    Refund::new(
        "ovr-sale-1",
        price(claimed),
        "value claim",
        "",
        "user-1",
        vec![line],
    )
}

/// THE REPRODUCE, and it FAILS AGAINST HEAD: one unit of a 3-unit line booked
/// at 2400 may carry at most 801 minor units of refund (2400 / 3 = 800, plus
/// the one-unit tolerance). A caller claiming 900 for that single unit is
/// refunding value the line never held, and HEAD wrote it verbatim and
/// returned Ok. Nothing may be persisted and no unit may move.
#[test]
fn refund_line_total_above_the_derived_ceiling_is_refused() {
    let conn = fresh();
    seed_overridden_price_sale(&conn);
    let s = store(&conn);

    let err = s.create_refund(&syrup_refund(1, 900)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_total"),
        "a claim above the line's pro-rated ceiling must be refused, got: {err:?}"
    );

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    let line_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refund_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (rows, line_rows),
        (0, 0),
        "a refused refund persists nothing"
    );
    let credited: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(delta), 0) FROM stock_movements WHERE reason = 'refund'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(credited, 0, "a refused refund restores no stock");
}

/// The tolerance is the point of the exercise: 800 is the exact ratio and 801
/// is one minor unit above it, and BOTH are legitimate - the UI rounds
/// unitPriceMinor and multiplies back, so it can land either side. 802 is two
/// above and is refused. An equality check would have rejected 801 and broken
/// real refunds; this pins that it does not.
#[test]
fn refund_line_total_within_one_minor_unit_of_the_ratio_is_accepted() {
    let conn = fresh();
    seed_overridden_price_sale(&conn);
    let s = store(&conn);

    // Exact ratio: 2400 * 1 / 3 = 800.
    s.create_refund(&syrup_refund(1, 800)).unwrap();
    // One minor unit above the ratio: still accepted.
    s.create_refund(&syrup_refund(1, 801)).unwrap();
    assert_eq!(
        get_stock_at(&conn, "SYRUP", DEFAULT_LOC),
        2,
        "both accepted refunds restored their unit"
    );

    // Two above the ratio for the remaining unit: refused.
    let err = s.create_refund(&syrup_refund(1, 802)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_total"),
        "one minor unit is the tolerance, not two, got: {err:?}"
    );
    assert_eq!(get_stock_at(&conn, "SYRUP", DEFAULT_LOC), 2);
    assert_eq!(s.list_refunds_for_sale("ovr-sale-1").unwrap().len(), 2);
}

/// A line the SERVER itself sold at a changed price must still refund
/// normally: the whole 3-unit line at its booked 2400 (unit_minor * qty would
/// have said 3000) is accepted, credited, and booked UNCHANGED - the ceiling
/// refuses an over-claim, it never rewrites a receipt.
#[test]
fn overridden_price_line_refunds_at_its_booked_value() {
    let conn = fresh();
    seed_overridden_price_sale(&conn);
    let s = store(&conn);

    s.create_refund(&syrup_refund(3, 2400))
        .unwrap_or_else(|e| panic!("a full refund at the booked line value must pass, got: {e:?}"));

    let refunds = s.list_refunds_for_sale("ovr-sale-1").unwrap();
    assert_eq!(refunds.len(), 1);
    assert_eq!(
        refunds[0].lines[0].line_total.minor_units, 2400,
        "the accepted figure is stored as supplied, not clamped"
    );
    assert_eq!(get_stock_at(&conn, "SYRUP", DEFAULT_LOC), 3);
    assert_eq!(
        s.total_refunded_for_sale("ovr-sale-1").unwrap().minor_units,
        2400
    );
}

// ── Line identity: the claimed sku must be the sku that line sold ──
//
// Both cumulative bounds are measured against the sale line a refund names.
// If the sku on the refund line is free text, the bounds measure one product
// while the credit moves another: the default-location arm credits
// refund_line.sku, so naming TEA's line as GOLD passes quantity 1-of-1 and
// money 0-of-ceiling and mints a unit of GOLD. The deduction arm cannot be
// spoofed this way - it takes the sku from the recorded JSON
// (dl_line["sku"], falling back to the caller only when the JSON omits it) -
// which is exactly why the mint lives on the legacy/imported path.

/// Seed a legacy sale (deduction_locations NULL) with one line of [sku] at
/// [qty] units, priced so the money ceiling is never the binding constraint.
fn seed_identity_sale(conn: &Connection, sale_id: &str, line_id: &str, sku: &str, qty: i64) {
    let pid = format!("{sale_id}-p");
    let unit = 1000;
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES (?1, ?2, ?2, 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        params![pid, sku],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations)
         VALUES (?1, ?2, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z', NULL)",
        params![sale_id, unit * qty],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'USD', 1)",
        params![line_id, sale_id, sku, qty, unit, unit * qty],
    )
    .unwrap();
}

/// THE MINT REPRODUCE, and it FAILS AGAINST HEAD: a legacy sale with one line
/// of TEA, qty 1, refunded through that line id but claiming sku GOLD, with
/// line and header value 0. HEAD's quantity bound saw 1 of 1 and its money
/// ceiling saw 0 of 1001, both passed, and the default-location arm credited a
/// unit of a product that was never sold. Must be refused, persisting nothing
/// and moving no stock for either sku.
#[test]
fn create_refund_rejects_wrong_sku_on_a_legacy_sale_line() {
    let conn = fresh();
    seed_identity_sale(&conn, "idn-sale-1", "idn-sl-1", "TEA", 1);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at)
         VALUES ('idn-gold', 'GOLD', 'Gold bar', 999000, 'USD', '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("idn-sl-1", "GOLD", 1, price(0), price(0));
    let refund = Refund::new("idn-sale-1", price(0), "sku swap", "", "user-1", vec![line]);
    let err = s.create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.sku"),
        "a refund line whose sku is not the line's sku must be refused, got: {err:?}",
    );

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    let line_rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refund_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        (rows, line_rows),
        (0, 0),
        "a refused refund persists nothing"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "no stock moves for a misidentified line");
    assert_eq!(
        get_stock_at(&conn, "GOLD", DEFAULT_LOC),
        0,
        "GOLD is not minted"
    );
    assert_eq!(get_stock_at(&conn, "TEA", DEFAULT_LOC), 0);

    // Two lines naming the SAME sale line with different skus cannot let one
    // satisfy the identity check while the other is credited.
    let pair = vec![
        RefundLine::new("idn-sl-1", "TEA", 1, price(0), price(0)),
        RefundLine::new("idn-sl-1", "GOLD", 1, price(0), price(0)),
    ];
    let err = s
        .create_refund(&Refund::new(
            "idn-sale-1",
            price(0),
            "split claim",
            "",
            "user-1",
            pair,
        ))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.sku"),
        "disagreeing skus on one sale line must be refused, got: {err:?}",
    );
}

/// The happy path, and the rule's edges: naming the recorded sku refunds
/// normally, a padded sku still matches (the domain type trims), and a
/// differently-cased sku does NOT (the domain type does not case-fold). A
/// guard like this breaks real refunds on a case or space difference, so both
/// halves are pinned here.
#[test]
fn create_refund_matches_the_recorded_sku_exactly_after_trimming() {
    let conn = fresh();
    seed_identity_sale(&conn, "idn-sale-2", "idn-sl-2", "TEA3", 3);
    let s = store(&conn);

    let claim = |sku: &str| -> Refund {
        let line = RefundLine::new("idn-sl-2", sku, 1, price(1000), price(1000));
        Refund::new(
            "idn-sale-2",
            price(1000),
            "identity",
            "",
            "user-1",
            vec![line],
        )
    };

    s.create_refund(&claim("TEA3"))
        .unwrap_or_else(|e| panic!("the recorded sku must refund normally, got: {e:?}"));
    s.create_refund(&claim("  TEA3  "))
        .unwrap_or_else(|e| panic!("a padded sku is the same sku after trimming, got: {e:?}"));
    let err = s.create_refund(&claim("tea3")).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.sku"),
        "case is part of the identity - the domain type does not fold it, got: {err:?}",
    );

    assert_eq!(
        get_stock_at(&conn, "TEA3", DEFAULT_LOC),
        2,
        "only the two accepted refunds credited stock"
    );
}

/// The empty-sku rule, chosen and justified: a sale line that records no sku
/// cannot have any refund line identified against it, so the refund is
/// REFUSED rather than falling back to the caller's sku - the fallback is the
/// mint. sale_lines.sku is NOT NULL, so this covers the empty and
/// whitespace-only shapes a legacy or imported row can hold.
#[test]
fn create_refund_refuses_a_line_that_records_no_sku() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations)
         VALUES ('idn-sale-3', 1000, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z',
                 '2025-01-01T00:00:00.000Z', NULL)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('idn-sl-3', 'idn-sale-3', '', 1, 1000, 1000, 'USD', 1)",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("idn-sl-3", "ANYTHING", 1, price(1000), price(1000));
    let err = s
        .create_refund(&Refund::new(
            "idn-sale-3",
            price(1000),
            "no sku",
            "",
            "user-1",
            vec![line],
        ))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.sku"),
        "a line recording no sku must be refused, not trusted, got: {err:?}",
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "the refused refund persists nothing");
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        movements, 0,
        "and mints no stock for an unverifiable identity"
    );
}

// ── the FIFO credit arm must not fall back to the caller's sku ──────

/// Same shape as `seed_completed_sale`, but the `deduction_locations` line
/// carries NO `sku` key — what a partially-written or hand-edited row looks
/// like. `sale_lines` still records the real sku, so the identity guard passes
/// and the refund reaches the credit arm: that is exactly where the old
/// `unwrap_or(&refund_line.sku)` took over.
fn seed_sale_with_sku_less_deduction_locations(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('noslur-p1', 'TEA', 'Tea', 400, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('noslur-sale-1', 800, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"noslur-sl-1\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":2}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('noslur-sl-1', 'noslur-sale-1', 'TEA', 2, 400, 800, 'USD', 1);"
    ).unwrap();
}

/// A deduction_locations entry that names no product cannot have a unit of ANY
/// product returned against it. HEAD fell back to the caller's sku here; the
/// rule now matches the void path over the same json
/// (sales_lifecycle.rs:556-564) and the empty-recorded-sku identity rule.
#[test]
fn refund_is_refused_when_deduction_locations_names_no_sku() {
    let conn = fresh();
    seed_sale_with_sku_less_deduction_locations(&conn);
    let s = store(&conn);

    let refund = Refund::new(
        "noslur-sale-1",
        price(800),
        "returned",
        "",
        "user-1",
        vec![RefundLine::new(
            "noslur-sl-1",
            "TEA",
            2,
            price(400),
            price(800),
        )],
    );
    let err = s.create_refund(&refund).unwrap_err();
    let shown = format!("{err:?}");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations.sku"),
        "expected a deduction_locations.sku rejection, got {shown}"
    );

    assert_eq!(
        s.list_refunds_for_sale("noslur-sale-1").unwrap().len(),
        0,
        "a rejected refund must persist nothing"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "and it must move no stock");
}

/// CONTROL: the refusal is about the missing identity, not about the FIFO arm
/// being broken. When the json DOES name the sku, the refund still succeeds and
/// still credits the RECORDED location.
#[test]
fn refund_still_credits_the_recorded_location_when_the_sku_is_named() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "returned",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    s.create_refund(&refund).unwrap();

    assert_eq!(s.list_refunds_for_sale("ref-sale-1").unwrap().len(), 1);
    let (delta, loc): (i64, String) = conn
        .query_row(
            "SELECT delta, location_id FROM stock_movements WHERE reason = 'refund'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(delta, 2, "the recorded deduction must be credited back");
    assert_eq!(
        loc, "01926b3a-0000-7000-8000-000000000001",
        "and at the location the json recorded, not a default"
    );
}

// ── the fail-open money read, and the direction of the :589 bound ──────

/// A database error must read as an error, not as "nothing refunded yet".
/// HEAD swallowed the failed SUM with `.unwrap_or(0)`, so a locked row or a
/// disk fault was indistinguishable from an un-refunded sale — the exact shape
/// the in-tx over-refund guard was converted away from. Fails against HEAD.
#[test]
fn total_refunded_for_sale_reports_an_error_instead_of_a_bogus_zero() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    // The honest zero: the sale exists, no refunds exist, so 0 is the truth.
    assert_eq!(
        s.total_refunded_for_sale("ref-sale-1").unwrap().minor_units,
        0,
        "a genuinely un-refunded sale must still read zero, not error"
    );

    // Now make the read itself fail. The SUM query cannot run.
    conn.execute_batch("DROP TABLE refunds").unwrap();
    let shown = format!("{:?}", s.total_refunded_for_sale("ref-sale-1"));
    assert!(
        s.total_refunded_for_sale("ref-sale-1").is_err(),
        "a broken read must not report 0 refunded, got {shown}"
    );
}

/// Seed like `seed_completed_sale` but with a deduction entry that carries NO
/// `qty` key, and a sale line that sold MORE than the counted deductions sum:
/// sold 5, deductions contribute 2. Probes the DIRECTION of the bound's entry
/// reader — the historical `filter_map(..).sum()` that skipped a qty-less entry
/// (leaving the bound too LOW) versus the fail-closed loop that now refuses it
/// at `refunds/credit.rs:84-98`.
///
/// `refunds.rs:589` was this citation when the seed was written; `5e287684f`
/// moved the reader into `refunds/credit.rs`, and this docstring kept pointing
/// at a blank line in the old file (the gate only checks non-blankness, so it
/// passed until a re-point).
fn seed_sale_with_a_qty_less_deduction(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('noqty-p1', 'MILK', 'Milk', 400, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('noqty-sale-1', 2000, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"noqty-sl-1\",\"sku\":\"MILK\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":2},{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\"}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('noqty-sl-1', 'noqty-sale-1', 'MILK', 5, 400, 2000, 'USD', 1);"
    ).unwrap();
}

/// A deduction entry with a MISSING `qty` key must REFUSE where it is read.
///
/// The cumulative bound under the COR-25 comment used to be
/// `deductions.iter().filter_map(|d| d["qty"].as_i64()).sum()`, which silently
/// DROPPED an entry it could not read and so left the bound too LOW — the
/// dangerous direction, since `credit_after > total_deducted` is what stops the
/// credit at the amount actually deducted. `5e287684f` replaced that with the
/// fail-closed loop now in `refunds/credit.rs:84-98`, which NAMES the bad entry
/// instead of skipping it.
///
/// This test asserted the OLD contract — that the entry is dropped and the bound
/// understates, so a 3-unit refund is refused by the bound rather than by the read.
/// It went red when `5e287684f` landed, and stayed red because that commit changed
/// `credit.rs` only: its own message records that the test file carried 68
/// uncommitted lines from another session, so a pathspec commit could not carry
/// the edit with it. The refusal is the same either way; only the field and the
/// point of refusal moved, earlier and more precisely.
///
/// The companion at `refund_deduction_entry_with_a_non_integer_qty_fails` covers
/// the well-formed-input case (a real qty of the wrong type, `"2"`); this one is
/// the missing-key case. Both are refused, and neither moves stock.
#[test]
fn a_deduction_entry_with_no_qty_understates_the_bound_and_refuses_the_refund() {
    let conn = fresh();
    seed_sale_with_a_qty_less_deduction(&conn);
    let s = store(&conn);

    let refund = Refund::new(
        "noqty-sale-1",
        price(1200),
        "returned",
        "",
        "user-1",
        vec![RefundLine::new(
            "noqty-sl-1",
            "MILK",
            3,
            price(400),
            price(1200),
        )],
    );
    let err = s.create_refund(&refund).unwrap_err();
    let shown = format!("{err:?}");
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations.qty"),
        "a qty-less deduction entry must be refused where it is read, not dropped from the bound, got {shown}"
    );
    let movements: i64 = conn
        .query_row("SELECT COUNT(*) FROM stock_movements", [], |r| r.get(0))
        .unwrap();
    assert_eq!(movements, 0, "and a refusal moves no stock");
}

/// The refund ROW must carry the SALE's tenant. `refunds.tenant_id` is
/// RLS-covered in PostgreSQL (scripts/db/generate-pg-migration.py RLS_TABLES), so
/// a refund left at the column DEFAULT is either invisible to its own tenant or
/// visible to another one. The tenant is READ from the sale, never a literal.
#[test]
fn create_refund_stamps_the_sale_tenant_on_the_refund_row() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET tenant_id = 'store-9' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let refund_id = refund.id.clone();
    s.create_refund(&refund).unwrap();

    let stored: String = conn
        .query_row(
            "SELECT tenant_id FROM refunds WHERE id = ?1",
            rusqlite::params![refund_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored, "store-9",
        "the refund row carries the SALE's tenant, not the column DEFAULT"
    );
}

/// The same sale read drives both the refund row and its outbox row: one
/// source, so the row on this terminal and the tenant the queue is filed under
/// cannot disagree.
#[test]
fn the_refund_row_and_its_outbox_row_share_one_tenant() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET tenant_id = 'store-9' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let refund_id = refund.id.clone();
    s.create_refund(&refund).unwrap();

    let (row_tenant, queue_tenant): (String, String) = conn
        .query_row(
            "SELECT (SELECT tenant_id FROM refunds WHERE id = ?1),
                    (SELECT tenant_id FROM offline_queue WHERE action = 'refund_sale')",
            rusqlite::params![refund_id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(row_tenant, "store-9");
    assert_eq!(row_tenant, queue_tenant, "one source, one tenant");
}

// ── C4 S2: the refund producer (transactional outbox) ───────────

/// The queue row for one committed refund, keyed on the refund id the
/// pull-side arm is idempotent on.
fn refund_outbox_rows(conn: &Connection, refund_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE action = 'refund_sale' AND instr(payload, ?1) > 0",
        rusqlite::params![format!("\"id\":\"{refund_id}\"")],
        |r| r.get(0),
    )
    .unwrap()
}

/// A committed refund must leave EXACTLY ONE queue row, carrying the
/// `refund_sale` action, the refund id, the sale id, and the tenant read from
/// the SALE row (the same read now stamps `refunds.tenant_id`; see
/// [create_refund_stamps_the_sale_tenant_on_the_refund_row]). Without this
/// seat the pull-side `refund_sale` arm had no producer at all: a refund made
/// on one terminal was never pushed.
#[test]
fn committed_refund_writes_one_refund_sale_outbox_row() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // The refund is filed under the SALE's tenant, so give the sale a real one.
    conn.execute(
        "UPDATE sales SET tenant_id = 'store-9' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700));
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "note-1",
        "user-1",
        vec![line],
    );
    let refund_id = refund.id.clone();
    s.create_refund(&refund).unwrap();

    assert_eq!(
        refund_outbox_rows(&conn, &refund_id),
        1,
        "a committed refund writes exactly one queue row"
    );
    let (action, payload, tenant, status, priority): (String, String, String, String, i32) = conn
        .query_row(
            "SELECT action, payload, tenant_id, status, priority FROM offline_queue
             WHERE action = 'refund_sale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .unwrap();
    assert_eq!(action, "refund_sale");
    assert_eq!(status, "pending");
    assert_eq!(priority, 0, "Critical: money must propagate first");
    assert_eq!(tenant, "store-9", "tenant read from the sale row");

    // The payload is the shape the pull-side arm parses, and it carries the
    // identity that arm is idempotent on. `origin` is deliberately absent:
    // the enqueue helper stamps the origin column itself.
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["id"], serde_json::json!(refund_id));
    assert_eq!(v["sale_id"], serde_json::json!("ref-sale-1"));
    assert_eq!(v["total_minor"], serde_json::json!(700));
    assert_eq!(v["currency"], serde_json::json!("USD"));
    assert_eq!(v["reason"], serde_json::json!("customer changed mind"));
    assert_eq!(v["note"], serde_json::json!("note-1"));
    assert_eq!(v["processed_by"], serde_json::json!("user-1"));
    assert!(v["created_at"].is_string());
    assert_eq!(v["lines"].as_array().unwrap().len(), 1);
    let line_v = &v["lines"][0];
    assert_eq!(line_v["sale_line_id"], serde_json::json!("ref-sl-1"));
    assert_eq!(line_v["sku"], serde_json::json!("COFFEE"));
    assert_eq!(line_v["qty"], serde_json::json!(2));
    assert_eq!(line_v["unit_minor"], serde_json::json!(350));
    assert_eq!(line_v["line_minor"], serde_json::json!(700));
    assert_eq!(line_v["currency"], serde_json::json!("USD"));
    assert!(line_v["id"].is_string());
    assert!(
        v.get("origin").is_none(),
        "the enqueue helper stamps the origin, the payload must not carry one"
    );
}

/// `fc7ed67f6` canonicalised what `create_refund` compares, sums, and
/// stores, but the outbox producer still copied the caller's currency
/// bytes verbatim: a refund minted `Currency(*b"usd")` stored `USD`
/// locally and pushed `usd` to every other terminal. The payload is
/// the producer's contract, so header and line currencies leave
/// canonical regardless of the spelling they arrived in.
#[test]
fn refund_outbox_payload_carries_canonical_currency() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let spelled = |minor: i64, code: [u8; 3]| Money {
        minor_units: minor,
        currency: Currency(code),
    };
    let line = RefundLine::new(
        "ref-sl-1",
        "COFFEE",
        1,
        spelled(350, *b"UsD"),
        spelled(350, *b"uSd"),
    );
    let refund = Refund::new(
        "ref-sale-1",
        spelled(350, *b"usd"),
        "variant",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund).unwrap();

    let payload: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE action = 'refund_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(
        v["currency"],
        serde_json::json!("USD"),
        "header currency leaves canonical, not as the caller spelled it"
    );
    assert_eq!(
        v["lines"][0]["currency"],
        serde_json::json!("USD"),
        "line currency leaves canonical, not as the caller spelled it"
    );
}

/// The rollback proof, and it is only possible because the enqueue sits BEFORE
/// the stock credit: a refund line absent from `deduction_locations` fails the
/// credit pass, the whole transaction rolls back, and the queue row already
/// written inside it must be gone with the refund. A queue row for a
/// rolled-back refund is a refund the terminal never made, pushed to every
/// other terminal.
#[test]
fn rolled_back_refund_writes_no_outbox_row() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // A real sale_lines row this sale's deduction_locations JSON does NOT
    // list: the quantity/identity guards pass, the credit pass refuses.
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('non-existent-sl', 'ref-sale-1', 'COFFEE', 1, 350, 350, 'USD', 9)",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let line = RefundLine::new("non-existent-sl", "COFFEE", 1, price(350), price(350));
    let refund = Refund::new("ref-sale-1", price(350), "test", "", "user-1", vec![line]);
    let refund_id = refund.id.clone();
    let err = s.create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "deduction_locations"));

    assert_eq!(
        refund_outbox_rows(&conn, &refund_id),
        0,
        "a rolled-back refund must leave no outbox row"
    );
    let refunds: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM refunds WHERE id = ?1",
            rusqlite::params![&refund_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(refunds, 0, "and no refund row - the two die together");
}

/// CRM-06: partial refunds must reverse the accrued BASE-currency lifetime
/// spend exactly in aggregate — the cumulative-share parity the loyalty
/// reversal gained in df3e9963d. Per-refund half-up conversion drifts both
/// ways on a 10_000 base / 100_000_000 charged sale: thirds reverse 9_999
/// (undershoot), sevenths 10_003 (overshoot into spend from other sales,
/// seeded as the extra 500). Rounding the CUMULATIVE refunded share and
/// deducting only the delta telescopes to exactly 10_000 either way.
#[test]
fn partial_refunds_reverse_lifetime_spend_exactly_in_aggregate() {
    let thirds = vec![33_333_333, 33_333_333, 33_333_334];
    let mut sevenths = vec![14_285_714; 6];
    sevenths.push(14_285_716);
    for pieces in [thirds, sevenths] {
        let conn = fresh();
        seed_completed_sale(&conn);
        conn.execute_batch(
            "INSERT INTO customers (id, name, total_spent_minor, created_at, updated_at) VALUES
                ('cust-cum', 'Cum', 10500, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             UPDATE sales SET customer_id = 'cust-cum', total_minor = 100000000,
                base_total_minor = 10000, deduction_locations = NULL WHERE id = 'ref-sale-1';
             UPDATE sale_lines SET qty = 100, unit_minor = 1000000, line_minor = 100000000
                WHERE id = 'ref-sl-1';",
        )
        .unwrap();
        let s = store(&conn);
        for amount in pieces {
            let line = RefundLine::new("ref-sl-1", "COFFEE", 1, price(1), price(1));
            let refund = Refund::new(
                "ref-sale-1",
                price(amount),
                "part",
                "",
                "user-1",
                vec![line],
            );
            s.create_refund(&refund).unwrap();
        }
        let spent: i64 = conn
            .query_row(
                "SELECT total_spent_minor FROM customers WHERE id = 'cust-cum'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            spent, 500,
            "a full refund in pieces reverses exactly the 10000 accrued base"
        );
    }
}

#[test]
fn refund_recipe_sale_restores_ingredient_stock() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "ING-REF-RECIPE-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Flour', 200, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();

    let default_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 50)",
        rusqlite::params![ing_id, default_loc],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-REF-RECIPE-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Pizza', 1500, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 5,
            unit: "pcs".to_string(),
        }],
    )
    .unwrap();

    let sale = make_single_line_sale(dish_sku, 2, 1500);
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(default_loc)],
        &tender(3000),
        "cashier-1",
        None,
        &[],
    )
    .unwrap();

    // Finalize/complete the sale so it can be refunded
    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    // Check ingredient stock deducted: 50 - (2 * 5) = 40
    let ing_stock_before: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ing_stock_before, 40);

    // Refund the full 2 dishes
    let sl_id = &sale.lines[0].id;
    let refund = Refund::new(
        &sale.id,
        price(3000),
        "customer return",
        "",
        "cashier-1",
        vec![RefundLine::new(
            sl_id,
            dish_sku,
            2,
            price(1500),
            price(3000),
        )],
    );
    s.create_refund(&refund).expect("refund must succeed");

    // Verify ingredient stock restored to 50
    let ing_stock_after: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ing_stock_after, 50,
        "all 10 ingredient units must be restored on full refund"
    );

    // Verify restaurant dish itself has no stock movements or summary rows
    let dish_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_summary WHERE item_id = ?1",
            rusqlite::params![dish_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(dish_rows, 0, "restaurant dish should not track stock");
}

#[test]
fn partial_refund_recipe_sale_restores_proportional_ingredient_stock() {
    let conn = fresh();
    let s = store(&conn);

    let ing_id = uuid::Uuid::now_v7().to_string();
    let ing_sku = "ING-PARTIAL-REF-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Cheese', 300, 'USD', 'retail')",
        rusqlite::params![ing_id, ing_sku],
    )
    .unwrap();

    let default_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 100)",
        rusqlite::params![ing_id, default_loc],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    let dish_sku = "DISH-PARTIAL-REF-1";
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, ?2, 'Pasta', 2000, 'USD', 'restaurant')",
        rusqlite::params![dish_id, dish_sku],
    )
    .unwrap();

    // 1 dish consumes 10 units of cheese
    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 10,
            unit: "pcs".to_string(),
        }],
    )
    .unwrap();

    // Sell 3 dishes -> deducts 30 units
    let sale = make_single_line_sale(dish_sku, 3, 2000);
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(default_loc)],
        &tender(6000),
        "cashier-1",
        None,
        &[],
    )
    .unwrap();

    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    // Ingredient stock: 100 - 30 = 70
    let ing_stock_before: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ing_stock_before, 70);

    // Partial refund of 1 of the 3 dishes -> restores 10 units
    let sl_id = &sale.lines[0].id;
    let refund = Refund::new(
        &sale.id,
        price(2000),
        "partial return",
        "",
        "cashier-1",
        vec![RefundLine::new(
            sl_id,
            dish_sku,
            1,
            price(2000),
            price(2000),
        )],
    );
    s.create_refund(&refund)
        .expect("partial refund must succeed");

    // Ingredient stock: 70 + 10 = 80
    let ing_stock_after: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![ing_id, default_loc],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ing_stock_after, 80,
        "partial refund of 1 dish must restore exactly 10 ingredient units"
    );
}

// ── Exponent hardening: a 3-exponent currency through the refund guard.
//    The over-refund bound compares MINOR units against the sale's own total,
//    so a rescale anywhere in this path would loosen or tighten it silently.

fn kwd() -> Currency {
    "KWD".parse().unwrap()
}

fn kwd_price(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: kwd(),
    }
}

fn seed_completed_kwd_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('kwd-p1', 'DINAR', 'Dinar', 1234, 'KWD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty) VALUES
            ('kwd-p1', '01926b3a-0000-7000-8000-000000000001', 0)
            ON CONFLICT(item_id, location_id) DO UPDATE SET qty = 0;
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('kwd-sale-1', 1234, 'KWD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"kwd-sl-1\",\"sku\":\"DINAR\",\"deductions\":[{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":1}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('kwd-sl-1', 'kwd-sale-1', 'DINAR', 1, 1234, 1234, 'KWD', 1);",
    )
    .unwrap();
}

#[test]
fn a_three_exponent_refund_stays_in_minor_units_and_credits_stock() {
    let conn = fresh();
    let s = store(&conn);
    seed_completed_kwd_sale(&conn);

    let refund = Refund::new(
        "kwd-sale-1",
        kwd_price(1234),
        "full refund",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            "kwd-sl-1",
            "DINAR",
            1,
            kwd_price(1234),
            kwd_price(1234),
        )],
    );
    s.create_refund(&refund).unwrap();

    let (total, currency): (i64, String) = conn
        .query_row(
            "SELECT total_minor, currency FROM refunds WHERE sale_id = 'kwd-sale-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(total, 1234, "1.234 KWD must be stored as 1234 minor units");
    assert_eq!(currency, "KWD");

    let refunded = s.total_refunded_for_sale("kwd-sale-1").unwrap();
    assert_eq!(refunded.minor_units, 1234);
    assert_eq!(refunded.currency, kwd());
    assert_eq!(
        foundation::money::format_minor(refunded.minor_units, kwd()),
        "1.234"
    );

    let credited: i64 = conn
        .query_row(
            "SELECT qty FROM stock_summary WHERE item_id = 'kwd-p1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(credited, 1, "the refunded unit must return to stock");

    // The over-refund guard is a MINOR-unit bound against the sale total; a
    // second full refund must still be refused in this currency.
    let second = Refund::new(
        "kwd-sale-1",
        kwd_price(1),
        "again",
        "",
        "user-1",
        vec![crate::RefundLine::new(
            "kwd-sl-1",
            "DINAR",
            1,
            kwd_price(1),
            kwd_price(1),
        )],
    );
    assert!(
        s.create_refund(&second).is_err(),
        "a sale refunded in full cannot be refunded again"
    );
}

// ── The partial branch of the recipe credit. The sibling test refunds a full
//    line, which takes the FORWARD loop over every recorded deduction; a
//    partial refund takes the REVERSE branch with `refund_qty × qty_per_unit`
//    and nothing covered it. Also pins the no-phantom-dish property: the
//    deduction JSON records the dish line even when the dish itself was never
//    decremented (`tracks_inventory: false`), and crediting it would invent
//    stock for a product whose stock is its recipe.

#[test]
fn partial_refund_of_a_recipe_sale_credits_only_the_refunded_units() {
    let conn = fresh();
    let s = store(&conn);
    let default_loc = crate::inventory::CANONICAL_DEFAULT_LOCATION_UUID;

    let ing_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'ING-PARTIAL', 'Flour', 200, 'USD', 'retail')",
        rusqlite::params![ing_id],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty) VALUES (?1, ?2, 50)",
        rusqlite::params![ing_id, default_loc],
    )
    .unwrap();

    let dish_id = uuid::Uuid::now_v7().to_string();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type) \
         VALUES (?1, 'DISH-PARTIAL', 'Pizza', 1500, 'USD', 'restaurant')",
        rusqlite::params![dish_id],
    )
    .unwrap();
    s.set_recipe(
        &dish_id,
        &[crate::recipe::RecipeIngredientInput {
            ingredient_product_id: ing_id.clone(),
            quantity_required: 5,
            unit: "pcs".to_string(),
        }],
    )
    .unwrap();

    let sale = make_single_line_sale("DISH-PARTIAL", 2, 1500);
    s.complete_sale_deduction_with_locations(
        &sale,
        None,
        &[crate::inventory::LocationId::from(default_loc)],
        &tender(3000),
        "cashier-1",
        None,
        &[],
    )
    .unwrap();
    conn.execute(
        "UPDATE sales SET status = 'completed' WHERE id = ?1",
        rusqlite::params![sale.id],
    )
    .unwrap();

    let ing_qty = |sku_item: &str| -> i64 {
        conn.query_row(
            "SELECT qty FROM stock_summary WHERE item_id = ?1 AND location_id = ?2",
            rusqlite::params![sku_item, default_loc],
            |r| r.get(0),
        )
        .unwrap()
    };
    assert_eq!(
        ing_qty(&ing_id),
        40,
        "two dishes deduct ten ingredient units"
    );

    // ONE of the two dishes comes back: 5 ingredient units, not 10.
    let refund = Refund::new(
        &sale.id,
        price(1500),
        "one returned",
        "",
        "cashier-1",
        vec![RefundLine::new(
            &sale.lines[0].id,
            "DISH-PARTIAL",
            1,
            price(1500),
            price(1500),
        )],
    );
    s.create_refund(&refund)
        .expect("partial refund must succeed");

    assert_eq!(
        ing_qty(&ing_id),
        45,
        "a one-dish refund credits qty × qty_per_unit (5), not the whole line"
    );

    let dish_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM stock_summary WHERE item_id = ?1",
            rusqlite::params![dish_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        dish_rows, 0,
        "the dish tracks no stock of its own, so a refund must not mint a row for it"
    );
}

/// REFUND-DOES-NOT-REDUCE-KASBON-01: refunding goods bought on credit shrank the
/// sale but left the receivable at its original amount, so the customer kept owing
/// for goods they had returned. The refund transaction is the only place that knows
/// both figures, so it must carry the reduction.
#[test]
fn refunding_a_credit_sale_reduces_the_kasbon_it_was_bought_on() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at)
           VALUES ('cust-k', 'Kasbon Customer', '2025-01-01', '2025-01-01');
         INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                  amount_minor, paid_minor, currency, status)
           VALUES ('recv-k', 'default', 'cust-k', 'qty-sale-1', 'pos', 'KASBON-1',
                   1500, 0, 'USD', 'open');",
    )
    .unwrap();

    s.create_refund(&tea_refund(6, 600)).unwrap();

    let (amount, paid, status): (i64, i64, String) = conn
        .query_row(
            "SELECT amount_minor, paid_minor, status FROM receivables WHERE id = 'recv-k'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        amount, 900,
        "returning 600 of goods must shrink the debt to 900, not leave it at 1500"
    );
    assert_eq!(paid, 0, "the reduction is not a payment");
    assert_eq!(
        status, "open",
        "nothing has been paid, so the debt is still open"
    );
}

/// REFUND-MODAL-NO-CUMULATIVE-CAP-01: the detail door needs the units already
/// refunded per line, so the dialog can cap its selection at what is still
/// refundable instead of the full sold quantity.
#[test]
fn refunded_qty_by_sale_line_reports_units_already_returned() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    let s = store(&conn);

    assert!(
        s.refunded_qty_by_sale_line("qty-sale-1")
            .unwrap()
            .is_empty(),
        "a sale with no refunds reports no returned units"
    );

    s.create_refund(&tea_refund(6, 600)).unwrap();

    let map = s.refunded_qty_by_sale_line("qty-sale-1").unwrap();
    assert_eq!(
        map.get("qty-sl-1"),
        Some(&6),
        "6 of the 10 TEA units are back"
    );
    assert_eq!(map.get("qty-sl-2"), None, "the JAM line was not refunded");
}

/// REFUND-MINTS-STOCK-FOR-AN-UNCOMPLETED-SALE-01: a draft sale has taken no
/// money and deducted no stock, but `create_refund` never read `sales.status`
/// — so refunding an ACTIVE cart credited stock back into locations that never
/// gave it up (phantom inventory) and sent a payment out for a sale nobody had
/// paid for. Every other money door in this crate refuses a non-completed sale.
#[test]
fn a_refund_of_an_uncompleted_sale_is_refused() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    conn.execute(
        "UPDATE sales SET status = 'active' WHERE id = 'qty-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    let err = s.create_refund(&tea_refund(1, 100)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "status"),
        "an active (never finalized) sale must not be refundable, got: {err:?}"
    );
}

/// The positive half of `REFUND-MINTS-STOCK-FOR-AN-UNCOMPLETED-SALE-01`: a sale
/// that reached checkout is written 'pending' (stock deducted, kitchen ticket
/// raised) and only later promoted to 'completed' — both are refundable, and
/// tightening the guard to 'completed' alone would have made every refund of a
/// table still being served impossible.
#[test]
fn a_pending_sale_is_still_refundable() {
    let conn = fresh();
    seed_quantity_sale(&conn);
    conn.execute(
        "UPDATE sales SET status = 'pending' WHERE id = 'qty-sale-1'",
        [],
    )
    .unwrap();
    let s = store(&conn);

    s.create_refund(&tea_refund(1, 100))
        .expect("a pending (in-service) sale must still be refundable");
}

/// A completed sale whose ONLY tender is deferred, i.e. nothing was collected.
fn seed_uncollected_pay_later_sale(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('ref-credit-p1', 'COFFEE', 'Coffee', 500000, 'USD',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('ref-credit-sale', 500000, 'USD', 1, 'completed',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ref-credit-line', 'ref-credit-sale', 'COFFEE', 1, 500000, 500000, 'USD', 1);
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, gateway_status) VALUES
            ('ref-credit-pay', 'ref-credit-sale', 'pay_later', 500000, 'USD',
             '2025-01-01T00:00:00.000Z', 'pending');",
    )
    .unwrap();
}

/// The same sale with the money actually collected.
fn seed_collected_cash_sale(conn: &Connection) {
    seed_uncollected_pay_later_sale(conn);
    conn.execute(
        "UPDATE payments SET method = 'cash', gateway_status = 'settled' WHERE id = 'ref-credit-pay'",
        [],
    )
    .unwrap();
}

#[test]
fn a_refund_cannot_pay_out_money_that_was_never_collected() {
    // REFUND-CEILING-IS-THE-SALE-TOTAL-01. A pay_later sale is recorded at its
    // full value with a `pending` tender and NO money collected. Bounding the
    // refund by `sale_total` let a full refund hand the whole amount back as
    // cash (and, via the receivable shrink, ALSO cancel the debt).
    let conn = fresh();
    seed_uncollected_pay_later_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("ref-credit-line", "COFFEE", 1, price(500000), price(500000));
    let refund = Refund::new(
        "ref-credit-sale",
        price(500000),
        "customer changed mind",
        "",
        "user-1",
        vec![line],
    );
    match s.create_refund(&refund) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "total");
            assert!(
                message.contains("collected") || message.contains('0'),
                "the refusal must say nothing was collected: {message}"
            );
        }
        other => panic!("a refund of uncollected money must be refused, got {other:?}"),
    }
}

#[test]
fn a_refund_of_collected_money_is_still_allowed() {
    let conn = fresh();
    seed_collected_cash_sale(&conn);
    let s = store(&conn);

    let line = RefundLine::new("ref-credit-line", "COFFEE", 1, price(500000), price(500000));
    let refund = Refund::new(
        "ref-credit-sale",
        price(500000),
        "customer changed mind",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund)
        .expect("settled money is refundable");
}

#[test]
fn a_kasbon_return_cancels_the_debt_without_paying_out_cash() {
    // The flip side of the ceiling: refunding goods bought on kasbon must still
    // work when NOTHING was collected — the refund applies to the debt.
    let conn = fresh();
    seed_uncollected_pay_later_sale(&conn);
    let s = store(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at)
           VALUES ('cust-credit', 'Kasbon Customer', '2025-01-01', '2025-01-01');
         INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                  amount_minor, paid_minor, currency, status)
           VALUES ('recv-credit', 'default', 'cust-credit', 'ref-credit-sale', 'pos', 'KASBON-1',
                   500000, 0, 'USD', 'open');",
    )
    .unwrap();

    let line = RefundLine::new("ref-credit-line", "COFFEE", 1, price(500000), price(500000));
    let refund = Refund::new(
        "ref-credit-sale",
        price(500000),
        "returned",
        "",
        "user-1",
        vec![line],
    );
    s.create_refund(&refund)
        .expect("a kasbon return cancels debt instead of paying cash");

    let (amount, status): (i64, String) = conn
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-credit'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(amount, 0, "the returned goods came off the debt");
    assert_eq!(status, "paid", "nothing is owed any more");
}

#[test]
fn a_second_cash_refund_cannot_pay_out_more_than_was_collected() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('ref-cash-p1', 'COFFEE', 'Coffee', 100000, 'USD',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at) VALUES
            ('ref-cash-sale', 400000, 'USD', 4, 'completed',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ref-cash-line', 'ref-cash-sale', 'COFFEE', 4, 100000, 400000, 'USD', 1);
         INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at, gateway_status) VALUES
            ('ref-cash-pay', 'ref-cash-sale', 'cash', 400000, 'USD',
             '2025-01-01T00:00:00.000Z', 'settled');",
    )
    .unwrap();
    let s = store(&conn);

    let refund = |qty: i64, total: i64| {
        Refund::new(
            "ref-cash-sale",
            price(total),
            "returned",
            "",
            "user-1",
            vec![RefundLine::new(
                "ref-cash-line",
                "COFFEE",
                qty,
                price(100000),
                price(total),
            )],
        )
    };
    s.create_refund(&refund(3, 300000))
        .expect("300,000 of the 400,000 collected is payable");

    match s.create_refund(&refund(2, 200000)) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "total");
            assert!(
                message.contains("cash") || message.contains("collected"),
                "the refusal must name the cash ceiling: {message}"
            );
        }
        other => panic!("the second payout must be refused, got {other:?}"),
    }
}

#[test]
fn create_refund_rejects_negative_total_and_non_positive_line_qty() {
    // MONEY-COMPOSITION-02: the over-refund guard is an upper bound, so a
    // negative total passed it and persisted — shrinking SUM(refunds) and
    // manufacturing headroom — and a qty<=0 line was skipped by every
    // bound yet persisted, netting its (negative) line total against a
    // real claim. Both refuse at the door; the honest zero-price line
    // (qty > 0, total 0) stays allowed.
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);

    let negative = Refund::new("ref-sale-1", price(-500), "r", "", "user-1", vec![]);
    assert!(
        matches!(
            s.create_refund(&negative),
            Err(CoreError::Validation { .. })
        ),
        "negative refund total must refuse as Validation, not a DB CHECK"
    );

    let netting = Refund::new(
        "ref-sale-1",
        price(100),
        "r",
        "",
        "user-1",
        vec![
            RefundLine::new("ref-sl-1", "COFFEE", 2, price(350), price(700)),
            RefundLine::new("ref-sl-1", "COFFEE", -1, price(600), price(-600)),
        ],
    );
    assert!(
        matches!(s.create_refund(&netting), Err(CoreError::Validation { .. })),
        "a negative-qty line must not net against a real claim"
    );

    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "refused refunds persist nothing");
}

#[test]
fn create_refund_rejects_overflowing_aggregated_line_qty() {
    // Two lines for one sale line aggregate before the quantity bound;
    // the aggregation must be checked, not wrap/panic.
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(0),
        "r",
        "",
        "user-1",
        vec![
            RefundLine::new("ref-sl-1", "COFFEE", i64::MAX, price(0), price(0)),
            RefundLine::new("ref-sl-1", "COFFEE", i64::MAX, price(0), price(0)),
        ],
    );
    assert!(
        matches!(s.create_refund(&refund), Err(CoreError::Validation { .. })),
        "aggregated qty overflow must refuse as Validation before any write"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

// ── VALUATION-COMPOSITION-01: partial credits must telescope to full ──
// A partial refund walks deductions in REVERSE. The walk must CONTINUE
// where prior partials stopped (offset by already-credited units), not
// restart at the most-recent deduction every time: restarting credits
// the last location beyond what it ever deducted and starves the first,
// so a sequence of partials summing to the full qty does NOT reproduce
// the full-refund per-location credit. Total units were right; the
// per-location composition (what stock valuation/availability reads)
// drifted.

#[test]
fn partial_refunds_telescope_to_the_full_split_location_credit() {
    let conn = fresh();
    seed_split_location_sale(&conn); // loc-store 2, loc-wh-a 3, qty 5
    let s = store(&conn);
    for (qty, total) in [(2, 1000), (2, 1000), (1, 500)] {
        let refund = Refund::new(
            "split-sale-1",
            price(total),
            "partial",
            "",
            "user-1",
            vec![RefundLine::new(
                "split-sl-1",
                "CHO-001",
                qty,
                price(500),
                price(total),
            )],
        );
        s.create_refund(&refund).unwrap();
        if qty == 2 && total == 1000 && get_stock_at(&conn, "CHO-001", "loc-wh-a") == 2 {
            // after first partial: reverse walk credits warehouse only
            assert_eq!(get_stock_at(&conn, "CHO-001", "loc-store"), 0);
        }
    }
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-wh-a"),
        3,
        "partials 2+2+1 must credit warehouse exactly its deducted 3"
    );
    assert_eq!(
        get_stock_at(&conn, "CHO-001", "loc-store"),
        2,
        "partials 2+2+1 must credit store exactly its deducted 2"
    );
}

#[test]
fn one_refund_with_two_lines_for_one_sale_line_telescopes() {
    let conn = fresh();
    seed_split_location_sale(&conn);
    let s = store(&conn);
    // Same sale line claimed twice in ONE refund (2+2): the quantity
    // bound aggregates, so the credit walk must aggregate too.
    let refund = Refund::new(
        "split-sale-1",
        price(2000),
        "split claim",
        "",
        "user-1",
        vec![
            RefundLine::new("split-sl-1", "CHO-001", 2, price(500), price(1000)),
            RefundLine::new("split-sl-1", "CHO-001", 2, price(500), price(1000)),
        ],
    );
    s.create_refund(&refund).unwrap();
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-wh-a"), 3);
    assert_eq!(get_stock_at(&conn, "CHO-001", "loc-store"), 1);
}

#[test]
fn partial_recipe_refunds_telescope_ingredient_credit_per_location() {
    let conn = fresh();
    // Dish qty 5, qty_per_unit 2, ingredient deducted loc-store 6 +
    // loc-wh-a 4 (=10). Partials 2+2+1 dishes credit 4+4+2 ingredient
    // units and must land wh-a 4 / store 6, not wh-a 10 / store 0.
    conn.execute_batch(
        "INSERT INTO inventory_locations (id, name, type) VALUES
            ('loc-store', 'Store Inventory', 'store'),
            ('loc-wh-a', 'Warehouse A', 'warehouse');
         INSERT INTO products (id, sku, name, price_minor, currency, product_type, created_at, updated_at) VALUES
            ('p-dish', 'DISH-VAL', 'Dish', 1000, 'USD', 'restaurant', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('p-ing', 'ING-VAL', 'Ingredient', 100, 'USD', 'retail', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('dish-sale-1', 5000, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{\"version\":1,\"lines\":[{\"sale_line_id\":\"dish-sl-1\",\"sku\":\"DISH-VAL\",\"tracks_inventory\":false,\"deductions\":[{\"location_id\":\"loc-store\",\"qty\":5}],\"ingredients\":[{\"sku\":\"ING-VAL\",\"qty_per_unit\":2,\"deductions\":[{\"location_id\":\"loc-store\",\"qty\":6},{\"location_id\":\"loc-wh-a\",\"qty\":4}]}]}]}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('dish-sl-1', 'dish-sale-1', 'DISH-VAL', 5, 1000, 5000, 'USD', 1);",
    )
    .unwrap();
    let s = store(&conn);
    for (qty, total) in [(2, 2000), (2, 2000), (1, 1000)] {
        let refund = Refund::new(
            "dish-sale-1",
            price(total),
            "partial",
            "",
            "user-1",
            vec![RefundLine::new(
                "dish-sl-1",
                "DISH-VAL",
                qty,
                price(1000),
                price(total),
            )],
        );
        s.create_refund(&refund).unwrap();
    }
    assert_eq!(
        get_stock_at(&conn, "ING-VAL", "loc-wh-a"),
        4,
        "ingredient partials must credit warehouse exactly its deducted 4"
    );
    assert_eq!(
        get_stock_at(&conn, "ING-VAL", "loc-store"),
        6,
        "ingredient partials must credit store exactly its deducted 6"
    );
    assert_eq!(get_stock_at(&conn, "DISH-VAL", "loc-store"), 0);
}

// ── Wave-2 money-cluster refusals: overflow, corrupt rows, rollback ──

fn refund_row_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM refunds", [], |r| r.get(0))
        .unwrap()
}

fn seed_prior_refund(conn: &Connection, id: &str, total_minor: i64) {
    conn.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES (?1, 'ref-sale-1', ?2, 'USD', '', '', 'user-1', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![id, total_minor],
    )
    .unwrap();
}

#[test]
fn create_refund_refuses_when_cumulative_refunded_total_overflows() {
    let conn = fresh();
    seed_completed_sale(&conn);
    seed_prior_refund(&conn, "prior-max", i64::MAX);
    let refund = Refund::new(
        "ref-sale-1",
        price(1),
        "overflow",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "total", .. }),
        "expected Validation[total], got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 1, "no new refund row may persist");
}

#[test]
fn create_refund_refuses_when_claimed_line_totals_overflow() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // Two lines for the same sale line, each claiming i64::MAX minor units:
    // the aggregated claimed value must refuse, not wrap under the ceiling.
    let lines = vec![
        RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(i64::MAX)),
        RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(i64::MAX)),
    ];
    let refund = Refund::new("ref-sale-1", price(700), "overflow", "", "user-1", lines);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "refund_line.line_total",
                ..
            }
        ),
        "expected Validation[refund_line.line_total], got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 0);
}

#[test]
fn create_refund_refuses_when_cumulative_refunded_qty_overflows() {
    let conn = fresh();
    seed_completed_sale(&conn);
    seed_prior_refund(&conn, "prior-qty", 0);
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('prior-rl', 'prior-qty', 'ref-sl-1', 'COFFEE', ?1, 350, 0, 'USD', '2025-01-01T00:00:00.000Z')",
        rusqlite::params![i64::MAX],
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(0),
        "overflow",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "refund_line.qty",
                ..
            }
        ),
        "expected Validation[refund_line.qty], got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 1);
}

#[test]
fn create_refund_refuses_when_uncollected_exceeds_the_sale_total() {
    let conn = fresh();
    seed_completed_sale(&conn); // total 700
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-over', 'ref-sale-1', 'pay_later', 701, 'USD', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let refund = Refund::new("ref-sale-1", price(700), "kasbon", "", "user-1", vec![]);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "total", .. }),
        "a corrupt deferred>total pair must fail closed, got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 0);
}

#[test]
fn create_refund_refuses_when_collected_computation_overflows() {
    let conn = fresh();
    seed_completed_sale(&conn);
    // Corrupt sale total at the i64 floor plus any uncollected tender makes
    // `sale_total - uncollected` overflow; that must refuse, not wrap into
    // a huge positive cash ceiling.
    conn.execute(
        "UPDATE sales SET total_minor = ?1 WHERE id = 'ref-sale-1'",
        rusqlite::params![i64::MIN],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-1', 'ref-sale-1', 'pay_later', 1, 'USD', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let refund = Refund::new("ref-sale-1", price(0), "corrupt", "", "user-1", vec![]);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field: "total", .. }),
        "expected Validation[total], got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 0);
}

#[test]
fn full_refund_of_a_line_less_legacy_sale_uses_the_money_comparison() {
    let conn = fresh();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('legacy-1', 700, 'USD', 0, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new("legacy-1", price(700), "full", "", "user-1", vec![]);
    s.create_refund(&refund).unwrap();
    assert_eq!(
        s.total_refunded_for_sale("legacy-1").unwrap().minor_units,
        700
    );
    assert_eq!(s.list_refunds_for_sale("legacy-1").unwrap().len(), 1);
}

#[test]
fn total_refunded_for_sale_refuses_an_invalid_sale_currency() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET currency = 'U1D' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let err = store(&conn)
        .total_refunded_for_sale("ref-sale-1")
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "currency",
                ..
            }
        ),
        "expected Validation[currency], got {err:?}"
    );
}

#[test]
fn total_refunded_for_sale_surfaces_a_corrupt_sale_row_as_db_error() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET total_minor = x'deadbeef' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let err = store(&conn)
        .total_refunded_for_sale("ref-sale-1")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "a corrupt row is a Db error, not NotFound/zero, got {err:?}"
    );
}

#[test]
fn create_refund_surfaces_a_corrupt_sale_row_as_db_error() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET total_minor = x'deadbeef' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "corrupt",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(refund_row_count(&conn), 0);
}

#[test]
fn create_refund_with_a_duplicate_refund_id_rolls_back() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "dup",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    seed_prior_refund(&conn, &refund.id.clone(), 0);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    let lines: i64 = conn
        .query_row("SELECT COUNT(*) FROM refund_lines", [], |r| r.get(0))
        .unwrap();
    assert_eq!(lines, 0, "no refund line may persist");
    assert_eq!(
        get_stock_at(&conn, "COFFEE", "01926b3a-0000-7000-8000-000000000001"),
        0,
        "no stock may be credited"
    );
}

#[test]
fn create_refund_with_duplicate_line_ids_rolls_back() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let mut line_a = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    let line_b = RefundLine::new("ref-sl-1", "COFFEE", 1, price(350), price(350));
    line_a.id.clone_from(&line_b.id);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "dup lines",
        "",
        "user-1",
        vec![line_a, line_b],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(refund_row_count(&conn), 0, "the header must roll back too");
    assert_eq!(
        get_stock_at(&conn, "COFFEE", "01926b3a-0000-7000-8000-000000000001"),
        0
    );
}

#[test]
fn create_refund_fails_closed_when_prior_refunded_qty_is_corrupt() {
    let conn = fresh();
    seed_completed_sale(&conn);
    seed_prior_refund(&conn, "prior-corrupt", 0);
    conn.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor, line_minor, currency, created_at)
         VALUES ('prior-rl', 'prior-corrupt', 'ref-sl-1', 'COFFEE', x'deadbeef', 350, 0, 'USD', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "corrupt prior",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(
        matches!(err, CoreError::Db(_)),
        "an unreadable cumulative qty must abort, not read as zero, got {err:?}"
    );
    assert_eq!(refund_row_count(&conn), 1);
}

#[test]
fn create_refund_rolls_back_when_deduction_locations_is_corrupt() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "UPDATE sales SET deduction_locations = x'deadbeef' WHERE id = 'ref-sale-1'",
        [],
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "corrupt",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(
        refund_row_count(&conn),
        0,
        "refund rows written before the credit read must roll back"
    );
}

#[test]
fn loyalty_reversal_failure_does_not_block_the_refund() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, notes, created_at, updated_at)
         VALUES ('cust-loy', 'Bob', '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         UPDATE sales SET customer_id = 'cust-loy' WHERE id = 'ref-sale-1';",
    )
    .unwrap();
    let s = store(&conn);
    s.earn_points("cust-loy", "ref-sale-1", 700).unwrap();
    // Corrupt the earn row so the reversal read fails inside the refund tx.
    conn.execute(
        "UPDATE loyalty_transactions SET points = x'deadbeef'
         WHERE sale_id = 'ref-sale-1' AND txn_type = 'earn'",
        [],
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "half",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    s.create_refund(&refund)
        .expect("a loyalty failure is non-fatal by policy");
    assert_eq!(refund_row_count(&conn), 1);
    assert_eq!(
        s.total_refunded_for_sale("ref-sale-1").unwrap().minor_units,
        350
    );
}

#[test]
fn customer_spend_reversal_failure_does_not_block_the_refund() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, total_spent_minor, created_at, updated_at)
         VALUES ('cust-spend', 'Bob', 700, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         UPDATE sales SET customer_id = 'cust-spend' WHERE id = 'ref-sale-1';
         CREATE TRIGGER fail_customer_update BEFORE UPDATE ON customers
         BEGIN SELECT RAISE(ABORT, 'customers unavailable'); END;",
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "half",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    s.create_refund(&refund)
        .expect("a spend-reversal failure is non-fatal by policy");
    assert_eq!(refund_row_count(&conn), 1);
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-spend'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 700, "the failed reversal must not half-apply");
}

#[test]
fn refund_audit_write_failure_rolls_the_whole_refund_back() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "CREATE TRIGGER fail_refund_audit BEFORE INSERT ON audit_log
         WHEN NEW.action = 'sale.refund'
         BEGIN SELECT RAISE(ABORT, 'audit unavailable'); END;",
    )
    .unwrap();
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "audit",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(refund_row_count(&conn), 0);
    assert_eq!(
        get_stock_at(&conn, "COFFEE", "01926b3a-0000-7000-8000-000000000001"),
        0,
        "credited stock must roll back with the audit write"
    );
}

fn seed_kasbon_sale(conn: &Connection, payment_method: &str) {
    seed_completed_sale(conn);
    conn.execute_batch(&format!(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-k', 'ref-sale-1', '{payment_method}', 700, 'USD', '2025-01-01T00:00:00.000Z');
         INSERT INTO customers (id, name, created_at, updated_at)
           VALUES ('cust-k', 'Kasbon', '2025-01-01', '2025-01-01');
         INSERT INTO receivables (id, tenant_id, customer_id, sale_id, source, reference,
                                  amount_minor, paid_minor, currency, status)
           VALUES ('recv-k2', 'default', 'cust-k', 'ref-sale-1', 'pos', 'KASBON-2',
                   700, 0, 'USD', 'open');"
    ))
    .unwrap();
}

#[test]
fn receivable_shrink_failure_rolls_the_refund_back() {
    let conn = fresh();
    seed_kasbon_sale(&conn, "pay_later");
    conn.execute_batch(
        "CREATE TRIGGER fail_receivable_update BEFORE UPDATE ON receivables
         BEGIN SELECT RAISE(ABORT, 'receivables unavailable'); END;",
    )
    .unwrap();
    let refund = Refund::new("ref-sale-1", price(700), "kasbon", "", "user-1", vec![]);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(refund_row_count(&conn), 0);
    let (amount, status): (i64, String) = conn
        .query_row(
            "SELECT amount_minor, status FROM receivables WHERE id = 'recv-k2'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!((amount, status.as_str()), (700, "open"));
}

#[test]
fn credit_tender_settle_failure_rolls_the_refund_back() {
    let conn = fresh();
    seed_kasbon_sale(&conn, "credit");
    // Closing the receivable settles the credit tender; if that write
    // fails the debt cancellation must not survive without it.
    conn.execute_batch(
        "CREATE TRIGGER fail_payment_settle BEFORE UPDATE ON payments
         WHEN NEW.settled_at IS NOT NULL
         BEGIN SELECT RAISE(ABORT, 'payments unavailable'); END;",
    )
    .unwrap();
    let refund = Refund::new("ref-sale-1", price(700), "kasbon", "", "user-1", vec![]);
    let err = store(&conn).create_refund(&refund).unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    assert_eq!(refund_row_count(&conn), 0);
    let status: String = conn
        .query_row(
            "SELECT status FROM receivables WHERE id = 'recv-k2'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(status, "open", "the shrink must roll back too");
}

#[test]
fn refunded_qty_by_sale_line_surfaces_a_missing_table_as_db_error() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch("DROP TABLE refund_lines").unwrap();
    let err = store(&conn)
        .refunded_qty_by_sale_line("ref-sale-1")
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
}

#[test]
fn list_refunds_surfaces_missing_tables_as_db_errors() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch("DROP TABLE refunds").unwrap();
    let err = store(&conn)
        .list_refunds_for_sale("ref-sale-1")
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");

    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "full",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    s.create_refund(&refund).unwrap();
    conn.execute_batch("DROP TABLE refund_lines").unwrap();
    let err = s.list_refunds_for_sale("ref-sale-1").unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
}

#[test]
fn reverse_customer_spend_surfaces_a_corrupt_refunds_sum_as_db_error() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO customers (id, name, total_spent_minor, created_at, updated_at)
         VALUES ('cust-rev', 'Bob', 700, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    seed_prior_refund(&conn, "prior-blob", 0);
    conn.execute(
        "UPDATE refunds SET total_minor = x'deadbeef' WHERE id = 'prior-blob'",
        [],
    )
    .unwrap();
    let err = reverse_customer_spend_on_refund(
        &conn,
        CustomerSpendReversal {
            customer_id: "cust-rev",
            sale_id: "ref-sale-1",
            refund_id: "new-refund",
            refund_total_minor: 350,
            sale_total_minor: 700,
            sale_base_total_minor: None,
            at: "2025-01-01T00:00:00.000Z",
        },
    )
    .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "got {err:?}");
    let spent: i64 = conn
        .query_row(
            "SELECT total_spent_minor FROM customers WHERE id = 'cust-rev'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(spent, 700);
}

// MONEY-BOUNDS (Wave 7): refund create caps every caller-supplied money
// figure at MAX_MINOR_UNITS — header total, each line's unit price and
// line total — with field-named refusals, instead of relying on the
// sale total (a legacy/synced sale above the ceiling would otherwise
// admit a refund above it). Boundary MAX is accepted end to end.
#[test]
fn money_ceiling_refund_total_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    let max = foundation::money::MAX_MINOR_UNITS;
    // Legacy sale booked just above the ceiling, written directly.
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('ref-max-p1', 'GOLD', 'Gold', {max}, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('ref-max-sale', {}, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z',
             '{{\"version\":1,\"lines\":[{{\"sale_line_id\":\"ref-max-sl\",\"sku\":\"GOLD\",\"deductions\":[{{\"location_id\":\"01926b3a-0000-7000-8000-000000000001\",\"qty\":1}}]}}]}}');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('ref-max-sl', 'ref-max-sale', 'GOLD', 1, {}, {}, 'USD', 1);",
        max + 1,
        max + 1,
        max + 1
    ))
    .unwrap();
    let s = store(&conn);

    let over = Refund::new(
        "ref-max-sale",
        price(max + 1),
        "over ceiling",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-max-sl",
            "GOLD",
            1,
            price(max),
            price(max),
        )],
    );
    let err = s.create_refund(&over).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "total");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }

    // Boundary: total, unit price and line total all exactly MAX.
    let at_max = Refund::new(
        "ref-max-sale",
        price(max),
        "at ceiling",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-max-sl",
            "GOLD",
            1,
            price(max),
            price(max),
        )],
    );
    s.create_refund(&at_max).unwrap();
    let refunds = s.list_refunds_for_sale("ref-max-sale").unwrap();
    assert_eq!(refunds.len(), 1, "only the boundary refund persisted");
    assert_eq!(refunds[0].total.minor_units, max);
}

#[test]
fn money_ceiling_refund_line_figures_above_ceiling_refused() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let max = foundation::money::MAX_MINOR_UNITS;

    let over_unit = Refund::new(
        "ref-sale-1",
        price(700),
        "over ceiling unit",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(max + 1),
            price(350),
        )],
    );
    let err = s.create_refund(&over_unit).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "refund_line.unit_price");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }

    let over_line = Refund::new(
        "ref-sale-1",
        price(700),
        "over ceiling line",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            1,
            price(350),
            price(max + 1),
        )],
    );
    let err = s.create_refund(&over_line).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "refund_line.line_total");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }
}

// Checked fold: the sum of refund line totals across DIFFERENT sale lines
// must refuse on i64 overflow at the door (the per-sale-line claimed-value
// fold cannot see this sum), never wrap.
#[test]
fn refund_line_totals_fold_refuses_overflow() {
    let conn = fresh();
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(0),
        "overflow fold",
        "",
        "user-1",
        vec![
            RefundLine::new("sl-a", "COFFEE", 1, price(0), price(i64::MAX)),
            RefundLine::new("sl-b", "COFFEE", 1, price(0), price(i64::MAX)),
        ],
    );
    let err = s.create_refund(&refund).unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "refund_line.line_total");
            assert!(
                message.contains("overflow"),
                "fold refusal must name the overflow, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }
}

/// A refund line whose caller-supplied `refund_id` names a DIFFERENT
/// sale's refund must not escape the cumulative quantity bound: that
/// bound joins refund_lines through refunds.sale_id, so a line filed
/// under a foreign refund is invisible to it, and a zero-total refund
/// of the full sold quantity could repeat forever, minting stock each
/// time while the money bound sees 0. `Refund::new` stamps the lines,
/// but the fields are pub and deserialisable, so the seam must file
/// each line under its own header, never the caller's claim.
#[test]
fn refund_line_filed_under_a_foreign_refund_still_counts_against_the_qty_bound() {
    let conn = fresh();
    seed_legacy_quantity_sale(&conn);
    conn.execute_batch(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('other-sale-1', 0, 'USD', 0, 'completed',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note, processed_by, created_at)
         VALUES ('foreign-refund-1', 'other-sale-1', 0, 'USD', 'other', '', 'user-1',
                 '2025-01-01T00:00:00.000Z');",
    )
    .unwrap();
    let s = store(&conn);

    let mut first = legacy_refund(10, 0);
    first.lines[0].refund_id = "foreign-refund-1".into();
    let first_id = first.id.clone();
    s.create_refund(&first).unwrap();
    assert_eq!(get_stock_at(&conn, "TEA2", DEFAULT_LOC), 10);
    let filed_under: String = conn
        .query_row(
            "SELECT refund_id FROM refund_lines WHERE sale_line_id = 'legx-sl-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        filed_under, first_id,
        "the line must be filed under its own refund header, not the caller's claim"
    );

    let mut second = legacy_refund(10, 0);
    second.lines[0].refund_id = "foreign-refund-1".into();
    let err = s.create_refund(&second).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.qty"),
        "the repeat full-quantity refund must hit the cumulative qty bound, got: {err:?}"
    );
    assert_eq!(
        get_stock_at(&conn, "TEA2", DEFAULT_LOC),
        10,
        "no second stock credit may mint units past the 10 sold"
    );
}

// ── Cumulative per-line money conservation ──────────────────────────
//
// The per-refund ceiling above grants its one-minor-unit rounding
// tolerance on EVERY refund. Split one line into many small refunds,
// each claiming ceiling = floor(booked * qty / sold) + 1, and the
// tolerance is harvested once per split: a line booked at 10 minor
// units over 10 units refunds 2 per unit, 20 in total, in
// refund_lines — double the value the line ever held, while the
// header bound stays satisfied by pricing each header at its claim
// against a sale whose other value keeps the cash ceiling away.
// Conservation must hold over the SEQUENCE, not per refund: the sum
// of refund_lines.line_minor for one sale line may exceed its booked
// value by at most the single tolerance unit, however the refund is
// split. The final refund absorbs the residual.

fn seed_conservation_sale(conn: &Connection, booked: i64, sold_qty: i64) {
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
            ('cons-p1', 'CONS', 'Conservation', 1, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at,
                            deduction_locations) VALUES
            ('cons-sale-1', 1000000, 'USD', 1, 'completed', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', NULL);
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position) VALUES
            ('cons-sl-1', 'cons-sale-1', 'CONS', {sold_qty}, 1, {booked}, 'USD', 1);"
    ))
    .unwrap();
}

fn conservation_refund(qty: i64, claimed: i64) -> Refund {
    let line = RefundLine::new("cons-sl-1", "CONS", qty, price(1), price(claimed));
    Refund::new(
        "cons-sale-1",
        price(claimed),
        "split claim",
        "",
        "user-1",
        vec![line],
    )
}

fn cumulative_line_value(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COALESCE(SUM(line_minor), 0) FROM refund_lines WHERE sale_line_id = 'cons-sl-1'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

/// Exhaustive split table: for each (booked, sold) pair, refund one
/// unit at a time always claiming the per-refund ceiling maximum.
/// Every accepted prefix must conserve (cumulative <= booked + 1),
/// and the sequence must end by refusal or by exhausting the sold
/// quantity — never by quietly booking more than the line held.
#[test]
fn split_refunds_conserve_cumulative_line_value() {
    for (booked, sold_qty) in [
        (10_i64, 10_i64),
        (100, 100),
        (101, 3),
        (2400, 3),
        (1, 7),
        (0, 4),
    ] {
        let conn = fresh();
        seed_conservation_sale(&conn, booked, sold_qty);
        let s = store(&conn);
        let per_refund_ceiling = booked / sold_qty + 1;
        let mut accepted = 0_i64;
        loop {
            match s.create_refund(&conservation_refund(1, per_refund_ceiling)) {
                Ok(()) => {
                    accepted += 1;
                    assert!(
                        cumulative_line_value(&conn) <= booked + 1,
                        "booked {booked} over {sold_qty} units: cumulative {} exceeds booked + 1 after {accepted} split refunds",
                        cumulative_line_value(&conn)
                    );
                    assert!(accepted <= sold_qty, "quantity bound must also hold");
                    if accepted == sold_qty {
                        break;
                    }
                }
                Err(err) => {
                    assert!(
                        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_total"),
                        "booked {booked} over {sold_qty}: split sequence must end on the line-value bound, got: {err:?}"
                    );
                    break;
                }
            }
        }
        assert!(accepted >= 1, "the first split refund is legitimate");
    }
}

/// The single tolerance unit is still available exactly once across
/// the whole sequence, and the residual is claimable: booked 10 over
/// 10 units accepts five claims of 2, refuses a sixth 2 (would book
/// 12), then accepts 1 (books 11 = booked + tolerance) and refuses
/// any further positive claim. Stock follows accepted units only.
#[test]
fn cumulative_line_tolerance_is_granted_once_and_residual_is_claimable() {
    let conn = fresh();
    seed_conservation_sale(&conn, 10, 10);
    let s = store(&conn);

    for _ in 0..5 {
        s.create_refund(&conservation_refund(1, 2)).unwrap();
    }
    assert_eq!(cumulative_line_value(&conn), 10);

    let err = s.create_refund(&conservation_refund(1, 2)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_total"),
        "a sixth claim of 2 would book 12 against a line that held 10, got: {err:?}"
    );
    assert_eq!(cumulative_line_value(&conn), 10, "refusal persists nothing");
    assert_eq!(get_stock_at(&conn, "CONS", DEFAULT_LOC), 5);

    s.create_refund(&conservation_refund(1, 1)).unwrap();
    assert_eq!(cumulative_line_value(&conn), 11);
    let err = s.create_refund(&conservation_refund(1, 1)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "refund_line.line_total"),
        "the tolerance is spent; a further positive claim must refuse, got: {err:?}"
    );
    assert_eq!(get_stock_at(&conn, "CONS", DEFAULT_LOC), 6);
}

// ── ADR-89 capture seat (refund) ────────────────────────────────

fn webhook_event_count(conn: &Connection, event_type: &str, entity_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM webhook_events WHERE type = ?1 AND entity_id = ?2",
        rusqlite::params![event_type, entity_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn create_refund_captures_refund_created_once() {
    let conn = fresh();
    seed_completed_sale(&conn);
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let refund_id = refund.id.clone();
    s.create_refund(&refund).unwrap();
    assert_eq!(webhook_event_count(&conn, "refund.created", &refund_id), 1);
    let body: String = conn
        .query_row(
            "SELECT body FROM webhook_events WHERE type = 'refund.created' AND entity_id = ?1",
            rusqlite::params![refund_id],
            |r| r.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["data"]["sale_id"], "ref-sale-1");
    assert_eq!(v["data"]["total_minor"], 700);
}

/// Stock-credit failure after the capture seat rolls the event back.
#[test]
fn rolled_back_refund_leaves_no_webhook_event() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
         VALUES ('wh-non-existent-sl', 'ref-sale-1', 'COFFEE', 1, 350, 350, 'USD', 9)",
        [],
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(350),
        "test",
        "",
        "user-1",
        vec![RefundLine::new(
            "wh-non-existent-sl",
            "COFFEE",
            1,
            price(350),
            price(350),
        )],
    );
    let refund_id = refund.id.clone();
    assert!(s.create_refund(&refund).is_err());
    assert_eq!(webhook_event_count(&conn, "refund.created", &refund_id), 0);
}

#[test]
fn create_refund_with_mapped_ledger_rolls_back_when_mapping_is_missing() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('refund-returns', 'default', '4100', 'Refund returns', 'revenue', 'USD');",
    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "missing mapping",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let tenders = vec![crate::ledger::SaleTender {
        method: "cash".into(),
        amount_minor: 700,
    }];
    let error = s
        .create_refund_with_mapped_ledger(&refund, &tenders)
        .unwrap_err();
    assert!(matches!(error, CoreError::Validation { field, .. } if field == "ledger"));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM refunds", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn create_refund_with_mapped_ledger_posts_refund_journal_atomically() {
    let conn = fresh();
    seed_completed_sale(&conn);
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('refund-cash', 'default', '1100', 'Refund cash', 'asset', 'USD'),
            ('refund-returns', 'default', '4100', 'Refund returns', 'revenue', 'USD');",
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id, active) VALUES
            ('map-refund-returns', 'default', 'USD', 'returns', '', 'refund-returns', 1),
            ('map-refund-cash', 'default', 'USD', 'tender', 'cash', 'refund-cash', 1);",

    )
    .unwrap();
    let s = store(&conn);
    let refund = Refund::new(
        "ref-sale-1",
        price(700),
        "customer changed mind",
        "",
        "user-1",
        vec![RefundLine::new(
            "ref-sl-1",
            "COFFEE",
            2,
            price(350),
            price(700),
        )],
    );
    let tenders = vec![crate::ledger::SaleTender {
        method: "cash".into(),
        amount_minor: 700,
    }];
    s.create_refund_with_mapped_ledger(&refund, &tenders)
        .unwrap();
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM refunds", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row(
            "SELECT source_type, source_id FROM ledger_journals",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )
        .unwrap(),
        ("refund".to_owned(), refund.id.clone())
    );
    assert_eq!(
        conn.query_row(
            "SELECT account_id, direction, amount_minor FROM ledger_lines WHERE direction = 'credit'",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?)),
        )
        .unwrap(),
        ("refund-cash".to_owned(), "credit".to_owned(), 700)
    );
}
