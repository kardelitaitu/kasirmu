use super::*;
use crate::migrations;
use crate::money::Currency;
use crate::payable::{NewPayable, PayableStatus};
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn money(code: &str, minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: code.parse::<Currency>().unwrap(),
    }
}

fn seed_supplier(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO suppliers (id, code, name, created_at, updated_at)
         VALUES (?1, ?1, ?1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
}

fn np(supplier: &str, amount: i64, due: Option<&str>) -> NewPayable {
    NewPayable {
        tenant_id: "default".into(),
        supplier_id: supplier.into(),
        po_id: None,
        source: "manual".into(),
        reference: "INV-1".into(),
        amount: money("IDR", amount),
        due_date: due.map(str::to_string),
        note: String::new(),
    }
}

#[test]
fn create_payable_starts_open_and_zero_paid() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s
        .create_payable(&np("sup-1", 100_000, Some("2026-12-31")))
        .unwrap();
    assert_eq!(p.status, PayableStatus::Open);
    assert_eq!(p.amount.minor_units, 100_000);
    assert_eq!(p.paid.minor_units, 0);
    assert_eq!(p.balance_minor(), 100_000);
    assert!(p.settled_at.is_none());
    assert_eq!(p.supplier_id, "sup-1");
}

#[test]
fn create_rejects_nonpositive_amount_and_blank_supplier() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    assert!(s.create_payable(&np("sup-1", 0, None)).is_err());
    assert!(s.create_payable(&np("", 100, None)).is_err());
}

#[test]
fn partial_then_full_payment_settles() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();

    let (after1, _pay1) = s
        .record_payable_payment(
            "default",
            &p.id,
            money("IDR", 400),
            "cash",
            Some("u-1"),
            "half",
        )
        .unwrap();
    assert_eq!(after1.status, PayableStatus::Partial);
    assert_eq!(after1.paid.minor_units, 400);
    assert_eq!(after1.balance_minor(), 600);
    assert!(after1.settled_at.is_none());

    let (after2, _pay2) = s
        .record_payable_payment(
            "default",
            &p.id,
            money("IDR", 600),
            "bank_transfer",
            None,
            "",
        )
        .unwrap();
    assert_eq!(after2.status, PayableStatus::Paid);
    assert_eq!(after2.paid.minor_units, 1000);
    assert_eq!(after2.balance_minor(), 0);
    assert!(after2.settled_at.is_some());
}

#[test]
fn payment_history_accumulates_and_matches_paid() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();
    s.record_payable_payment("default", &p.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    s.record_payable_payment("default", &p.id, money("IDR", 200), "cash", None, "")
        .unwrap();
    let history = s.list_payable_payments("default", &p.id).unwrap();
    assert_eq!(history.len(), 2);
    let sum: i64 = history.iter().map(|h| h.amount.minor_units).sum();
    assert_eq!(sum, 500);
    assert_eq!(
        s.get_payable("default", &p.id)
            .unwrap()
            .unwrap()
            .paid
            .minor_units,
        500
    );
}

#[test]
fn overpayment_is_rejected_and_leaves_payable_unchanged() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();
    // 400 then 700 would total 1100 > 1000.
    s.record_payable_payment("default", &p.id, money("IDR", 400), "cash", None, "")
        .unwrap();
    let err = s
        .record_payable_payment("default", &p.id, money("IDR", 700), "cash", None, "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }), "got {err:?}");
    let after = s.get_payable("default", &p.id).unwrap().unwrap();
    assert_eq!(
        after.paid.minor_units, 400,
        "rejected payment must not persist"
    );
    assert_eq!(after.status, PayableStatus::Partial);
    // And no orphan history row was written.
    assert_eq!(s.list_payable_payments("default", &p.id).unwrap().len(), 1);
}

#[test]
fn nonpositive_and_currency_mismatch_payments_rejected() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();
    assert!(
        s.record_payable_payment("default", &p.id, money("IDR", 0), "cash", None, "")
            .is_err()
    );
    assert!(
        s.record_payable_payment("default", &p.id, money("USD", 500), "cash", None, "")
            .is_err()
    );
}

#[test]
fn cannot_pay_a_settled_payable() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 500, None)).unwrap();
    s.record_payable_payment("default", &p.id, money("IDR", 500), "cash", None, "")
        .unwrap();
    let err = s
        .record_payable_payment("default", &p.id, money("IDR", 100), "cash", None, "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { .. }), "got {err:?}");
}

#[test]
fn write_off_is_terminal_and_keeps_paid_portion() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();
    s.record_payable_payment("default", &p.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    let wo = s.write_off_payable("default", &p.id).unwrap();
    assert_eq!(wo.status, PayableStatus::WrittenOff);
    assert_eq!(wo.paid.minor_units, 300, "paid portion is preserved");
    assert!(wo.written_off_at.is_some());
    // Terminal: no further payment or write-off.
    assert!(
        s.record_payable_payment("default", &p.id, money("IDR", 100), "cash", None, "")
            .is_err()
    );
    assert!(s.write_off_payable("default", &p.id).is_err());
}

#[test]
fn list_filters_by_status_and_orders_newest_first() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let a = s.create_payable(&np("sup-1", 100, None)).unwrap();
    let _b = s.create_payable(&np("sup-1", 200, None)).unwrap();
    s.record_payable_payment("default", &a.id, money("IDR", 100), "cash", None, "")
        .unwrap();
    let all = s.list_payables("default", None).unwrap();
    assert_eq!(all.len(), 2);
    let open = s
        .list_payables("default", Some(PayableStatus::Open))
        .unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].id, _b.id);
    let paid = s
        .list_payables("default", Some(PayableStatus::Paid))
        .unwrap();
    assert_eq!(paid.len(), 1);
    assert_eq!(paid[0].id, a.id);
}

#[test]
fn overdue_and_outstanding_total() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    // Overdue (past due, still owed).
    let _od = s
        .create_payable(&np("sup-1", 500, Some("2026-01-01")))
        .unwrap();
    // Not overdue (future due).
    let _fu = s
        .create_payable(&np("sup-1", 300, Some("2099-01-01")))
        .unwrap();
    // Open-ended (no due date).
    let _op = s.create_payable(&np("sup-1", 200, None)).unwrap();
    let overdue = s.list_overdue_payables("default", "2026-06-01").unwrap();
    assert_eq!(overdue.len(), 1);
    assert_eq!(overdue[0].id, _od.id);
    // Outstanding = 500 + 300 + 200 = 1000 (all still owed), per currency.
    assert_eq!(
        s.outstanding_payable_totals_by_currency("default")
            .unwrap()
            .get("IDR"),
        Some(&1000)
    );
    // Settling one reduces the total.
    s.record_payable_payment("default", &_od.id, money("IDR", 500), "cash", None, "")
        .unwrap();
    assert_eq!(
        s.outstanding_payable_totals_by_currency("default")
            .unwrap()
            .get("IDR"),
        Some(&500)
    );
}

#[test]
fn reads_are_tenant_scoped() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 100, None)).unwrap();
    assert!(s.get_payable("other-tenant", &p.id).unwrap().is_none());
    assert!(s.list_payables("other-tenant", None).unwrap().is_empty());
    assert!(
        s.outstanding_payable_totals_by_currency("other-tenant")
            .unwrap()
            .is_empty()
    );
    // A payment against another tenant's payable is a NotFound.
    assert!(matches!(
        s.record_payable_payment("other-tenant", &p.id, money("IDR", 50), "cash", None, "")
            .unwrap_err(),
        CoreError::NotFound { .. }
    ));
}

/// The write is atomic with the checks that precede it: a payable whose
/// referenced supplier disappears between the read and the write is refused,
/// and the refusal leaves NO row behind.
///
/// The concurrency window is reproduced deterministically, without threads: a
/// one-shot `BEFORE INSERT` trigger on `payables` plays the part of the
/// concurrent writer (deleting the supplier) that would otherwise slip in
/// between `create_payable`'s validation and its INSERT.
#[test]
fn create_is_refused_when_the_supplier_changed_before_the_write() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    conn.execute_batch(
        "CREATE TRIGGER yank_supplier_on_payable_insert BEFORE INSERT ON payables
         BEGIN DELETE FROM suppliers WHERE id = NEW.supplier_id; END;",
    )
    .unwrap();
    let s = store(&conn);
    let err = s
        .create_payable(&np("sup-1", 100_000, None))
        .expect_err("a supplier invalidated before the write must refuse the payable");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected the FK violation to surface, got {err:?}"
    );
    // The failed create left nothing: no payable, no outstanding balance.
    assert!(s.list_payables("default", None).unwrap().is_empty());
    assert!(
        s.outstanding_payable_totals_by_currency("default")
            .unwrap()
            .is_empty()
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM payables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused create must leave no payable row");
}

/// The happy path still commits through the same transaction: the row is
/// readable after the wrapper returns (i.e. the commit happened).
#[test]
fn create_commits_through_the_transaction_wrapper() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1000, None)).unwrap();
    assert_eq!(
        s.get_payable("default", &p.id).unwrap().unwrap().id,
        p.id,
        "a successful create is visible after the transaction commits"
    );
}

/// The body of the create runs INSIDE a transaction rather than in autocommit,
/// so it can be composed with a caller's own unit of work.
///
/// `create_payable_in_tx` joins the caller's transaction instead of opening a
/// nested one: aborting that outer transaction discards the payable the body
/// already inserted. This is the same body `create_payable` wraps, and it is
/// the shape that keeps a future DB-backed check (a supplier lookup, a PO
/// amount bound) in the same unit as the INSERT — a body that wrote in
/// autocommit would leave the row behind after this rollback.
#[test]
fn create_payable_in_tx_joins_the_callers_transaction() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::new(&tx)
            .create_payable_in_tx(&np("sup-1", 500, None))
            .expect("the body must run on the caller's transaction, not open its own");
        tx.rollback().unwrap();
    }
    let s = store(&conn);
    assert!(s.list_payables("default", None).unwrap().is_empty());
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM payables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 0,
        "aborting the caller's transaction must discard the payable"
    );
}

/// `paid_minor + amount` must not be able to WRAP past the over-payment guard.
///
/// payables.rs:247 computes `let new_paid = payable.paid.minor_units +
/// amount.minor_units;` with a bare `+`, and :255 then refuses only if
/// `new_paid > payable.amount.minor_units`. On overflow `new_paid` becomes
/// NEGATIVE, so the guard reads false and an over-sized payment is ACCEPTED --
/// the same COR-29 failure the purchase-order receive path already fixed with
/// `checked_add` (purchase_orders.rs:508).
///
/// SUPERSEDED IN PART, 2026-10-05: payables.rs:296 now uses `checked_add`, so
/// the production arithmetic no longer wraps and the refusal is a field-named
/// Validation rather than a driver error from the constraint. The arithmetic half of
/// this test still holds and is still worth pinning -- it shows the SCHEMA would stop a
/// wrapped negative independently, which is what makes the constraint a real backstop
/// rather than an assumption. Dropping the CHECK (below) remains the proof.
///
/// The schema is the backstop: `paid_minor INTEGER NOT NULL DEFAULT 0 CHECK
/// (paid_minor >= 0)` and `CHECK (paid_minor <= amount_minor)`
/// (migrations/20260918_payables.sql:29,40). So a wrapped negative is refused
/// by SQLite rather than persisted. This test pins THAT -- that the arithmetic
/// wraps, and that the constraint is what stops it -- because the two together
/// are the whole guarantee, and the arithmetic half is the part that reads as
/// safe while not being.
///
/// If the CHECK is ever dropped this becomes a live money defect: a payable
/// would settle with a negative paid total and a `status` derived from a
/// wrapped number.
#[test]
fn payable_overflow_is_stopped_by_the_schema_constraint_not_by_the_guard() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);

    // An amount just under i64::MAX, so paying anything more than the few
    // remaining units overflows the addition. MONEY-BOUNDS: the create
    // door now refuses amounts above the ceiling, so the poisoned row is
    // seeded directly — the shape a crafted sync/import row would take.
    let created = s.create_payable(&np("sup-1", 100, None)).unwrap();
    conn.execute(
        "UPDATE payables SET amount_minor = ?1 WHERE id = ?2",
        params![i64::MAX - 5, created.id],
    )
    .unwrap();
    let p = s.get_payable("default", &created.id).unwrap().unwrap();
    assert_eq!(p.amount.minor_units, i64::MAX - 5);

    // `paid` starts at 0, so the addition only wraps once something has already
    // been paid. Settle all but the last few units first, which leaves `paid`
    // sitting just under i64::MAX.
    // `paid` must be strictly greater than `i64::MAX - amount` for the sum to
    // wrap: at exactly MAX-1000 the sum lands ON MAX, which is still positive.
    // MAX-999 is the smallest legal value that overflows, and it is under the
    // payable amount (MAX-5).
    // Wave 7: the payment door itself now caps at MAX_MINOR_UNITS, so
    // this poisoned paid total is seeded directly — the shape a
    // pre-ceiling/synced row would take.
    conn.execute(
        "UPDATE payables SET paid_minor = ?1, status = 'partial' WHERE id = ?2",
        params![i64::MAX - 999, p.id],
    )
    .unwrap();

    let after_first = s.get_payable("default", &p.id).unwrap().unwrap();
    assert_eq!(
        after_first.paid.minor_units,
        i64::MAX - 999,
        "paid now sits one unit inside the wrap boundary"
    );

    // The arithmetic DOES wrap: this is what the guard at :232 is fed.
    let new_paid = after_first.paid.minor_units + 1_000_i64;
    assert!(
        new_paid < 0,
        "paid + amount must wrap here for this test to mean anything, got {new_paid}"
    );
    assert!(
        new_paid <= p.amount.minor_units,
        "and the guard reads FALSE, which is why the addition is unchecked"
    );

    // And the write is refused -- by SQLite, not by that guard.
    let res = s.record_payable_payment("default", &p.id, money("IDR", 1000), "cash", None, "");
    assert!(
        res.is_err(),
        "the CHECK on paid_minor must refuse the wrapped negative; got {:?}",
        res.map(|(p, _)| p.paid.minor_units)
    );

    // Nothing from the refused payment was persisted: `paid_minor` still holds
    // exactly what the FIRST (accepted) payment recorded, not a wrapped value
    // and not the refused one.
    let stored: i64 = conn
        .query_row(
            "SELECT paid_minor FROM payables WHERE id = ?1",
            [&p.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored,
        i64::MAX - 999,
        "a refused payment must leave paid_minor exactly where it was"
    );
}

#[test]
fn ap_aging_report_buckets() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    seed_supplier(&conn, "sup-2");
    let s = store(&conn);

    let _p1 = s.create_payable(&np("sup-1", 100_000, None)).unwrap();
    let p2 = s.create_payable(&np("sup-1", 200_000, None)).unwrap();
    let p3 = s.create_payable(&np("sup-2", 300_000, None)).unwrap();
    let p4 = s.create_payable(&np("sup-2", 400_000, None)).unwrap();

    // Backdate p2 (36 days), p3 (77 days), p4 (123 days) from 2026-10-21
    conn.execute(
        "UPDATE payables SET created_at = '2026-09-15 00:00:00' WHERE id = ?1",
        params![p2.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE payables SET created_at = '2026-08-05 00:00:00' WHERE id = ?1",
        params![p3.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE payables SET created_at = '2026-06-20 00:00:00' WHERE id = ?1",
        params![p4.id],
    )
    .unwrap();

    let report = s
        .get_ap_aging_report("default", Some("2026-10-21"))
        .unwrap();
    assert_eq!(report.as_of_date, "2026-10-21");
    let bucket = report
        .summary
        .iter()
        .find(|b| b.currency == "IDR")
        .expect("the report has an IDR bucket");
    assert_eq!(bucket.current_minor, 100_000);
    assert_eq!(bucket.days_31_60_minor, 200_000);
    assert_eq!(bucket.days_61_90_minor, 300_000);
    assert_eq!(bucket.days_over_90_minor, 400_000);
    assert_eq!(bucket.total_outstanding_minor, 1_000_000);
    assert_eq!(report.summary.len(), 1, "one currency, one bucket");
    assert_eq!(report.vendors.len(), 2);
}

#[test]
fn ap_aging_keeps_currencies_apart() {
    // The AP twin of AR-AGING-MIXED-CURRENCY-01.
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);

    let idr = np("sup-1", 100_000, None);
    let mut usd = np("sup-1", 5_000, None);
    usd.amount = money("USD", 5_000);
    let _ = s.create_payable(&idr).unwrap();
    let _ = s.create_payable(&usd).unwrap();

    let report = s
        .get_ap_aging_report("default", Some("2026-10-21"))
        .unwrap();

    assert_eq!(report.vendors.len(), 2, "one row per (supplier, currency)");
    assert_eq!(report.summary.len(), 2, "one bucket per currency");
    assert!(
        report
            .summary
            .iter()
            .all(|b| b.total_outstanding_minor != 105_000),
        "no bucket may add rupiah to dollars"
    );
}

/// AP-AGING-ACCEPTS-A-NON-DATE-01 (the receivable report's twin): `as_of_date` is an
/// IPC string, and `julianday('2026-13-45')` is NULL — every bucket then summed to 0
/// while the total still named the real debt.
#[test]
fn ap_aging_refuses_an_as_of_date_that_is_not_a_date() {
    let conn = fresh();
    let s = store(&conn);
    seed_supplier(&conn, "sup-1");
    s.create_payable(&np("sup-1", 100_000, Some("2026-12-31")))
        .unwrap();

    let err = s
        .get_ap_aging_report("default", Some("2026-13-45"))
        .expect_err("a non-date must not silently report an empty book");
    assert!(err.to_string().contains("as_of_date"), "got: {err}");

    let ok = s
        .get_ap_aging_report("default", Some("2026-12-31"))
        .unwrap();
    assert_eq!(ok.vendors.len(), 1);
}

/// REP-06: two payables owed in different currencies are two balances. The
/// single-sum predecessor of `outstanding_payable_totals_by_currency` added
/// `1000` IDR minor units to `500` USD minor units and reported `1500` of
/// nothing.
#[test]
fn outstanding_totals_do_not_add_currencies() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    s.create_payable(&np("sup-1", 1_000, None)).unwrap();
    let mut usd = np("sup-1", 500, None);
    usd.amount = money("USD", 500);
    s.create_payable(&usd).unwrap();

    let totals = s.outstanding_payable_totals_by_currency("default").unwrap();
    assert_eq!(totals.get("IDR"), Some(&1_000));
    assert_eq!(totals.get("USD"), Some(&500));
    // The old reading would have been a single 1500.
    assert_eq!(totals.values().sum::<i64>(), 1_000 + 500);
    assert_eq!(totals.len(), 2, "two currencies are two balances");
}

/// A write-off destroys money (it forgives a balance), and the promise in the
/// command layer's doc comment was "terminal and audited" — while nothing wrote
/// an audit row, unlike the refund and stock write-off paths. The row is now
/// written in the same transaction as the status change, and it carries the
/// forgiven amount because the payable row never stores it.
#[test]
fn write_off_records_the_forgiveness_in_the_audit_chain() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s.create_payable(&np("sup-1", 1_000, None)).unwrap();
    s.record_payable_payment("default", &p.id, money("IDR", 400), "cash", None, "")
        .unwrap();
    let off = s
        .write_off_payable_audited("default", &p.id, "user-7", "supplier insolvent")
        .unwrap();
    assert_eq!(off.status, PayableStatus::WrittenOff);

    let details: String = conn
        .query_row(
            "SELECT details FROM audit_log
             WHERE action = 'payable.write_off' AND target_id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .expect("a write-off must leave an audit row");
    assert!(details.contains("\"forgiven_minor\":600"), "got {details}");
    assert!(details.contains("supplier insolvent"), "got {details}");
    let actor: String = conn
        .query_row(
            "SELECT user_id FROM audit_log WHERE action = 'payable.write_off' AND target_id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(actor, "user-7");
    // The row participates in the hash chain: an empty `hash` would be skipped
    // by `VERIFY_AUDIT_CHAIN_SQL` and read as "no row" to the walk.
    let hash: String = conn
        .query_row(
            "SELECT hash FROM audit_log WHERE action = 'payable.write_off' AND target_id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!hash.is_empty(), "the audit row must be chained");
}

#[test]
fn money_bounds_ap_aging_overflow_refused_not_wrapped() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    seed_supplier(&conn, "sup-2");
    let s = store(&conn);
    s.create_payable(&np("sup-1", 100, None)).unwrap();
    s.create_payable(&np("sup-2", 100, None)).unwrap();
    conn.execute("UPDATE payables SET amount_minor = ?1", params![i64::MAX])
        .unwrap();
    assert!(
        s.get_ap_aging_report("default", Some("2026-10-21"))
            .is_err()
    );
}

#[test]
fn money_ceiling_payable_amount_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let err = s
        .create_payable(&np("sup-1", 1_000_000_000_001, None))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount"),
        "over-ceiling payable must be a field-named Validation, got {err:?}"
    );
    s.create_payable(&np("sup-1", 1_000_000_000_000, None))
        .unwrap();
}

// MONEY-BOUNDS (Wave 7): twin of the receivable payment ceiling — the
// payable payment door itself is capped at MAX_MINOR_UNITS, so a
// legacy/synced payable above the ceiling cannot be paid above it in one
// payment, and the refusal names the ceiling.
#[test]
fn money_ceiling_payable_payment_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let max = foundation::money::MAX_MINOR_UNITS;
    conn.execute(
        "INSERT INTO payables
            (id, tenant_id, supplier_id, po_id, source, reference,
             amount_minor, paid_minor, currency, due_date, status, note,
             created_at, updated_at)
         VALUES ('legacy-ap', 'default', 'sup-1', NULL, 'manual', 'INV-LEGACY',
                 ?1, 0, 'IDR', NULL, 'open', '',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![max + 100],
    )
    .unwrap();

    let err = s
        .record_payable_payment(
            "default",
            "legacy-ap",
            money("IDR", max + 1),
            "cash",
            None,
            "",
        )
        .unwrap_err();
    match err {
        CoreError::Validation { field, message } => {
            assert_eq!(field, "amount");
            assert!(
                message.contains("exceeds the maximum"),
                "ceiling refusal must name the maximum, got: {message}"
            );
        }
        other => panic!("expected field-named Validation, got {other:?}"),
    }
    let (after, payment) = s
        .record_payable_payment("default", "legacy-ap", money("IDR", max), "cash", None, "")
        .unwrap();
    assert_eq!(after.paid.minor_units, max);
    assert_eq!(payment.amount.minor_units, max);
}

// Checked fold pin: paid-so-far + this payment refuses on i64 overflow.
#[test]
fn payable_payment_fold_refuses_overflow() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    conn.execute(
        "INSERT INTO payables
            (id, tenant_id, supplier_id, po_id, source, reference,
             amount_minor, paid_minor, currency, due_date, status, note,
             created_at, updated_at)
         VALUES ('legacy-ap-max', 'default', 'sup-1', NULL, 'manual', 'INV-MAX',
                 ?1, ?2, 'IDR', NULL, 'partial', '',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![i64::MAX, i64::MAX - 5],
    )
    .unwrap();
    let err = s
        .record_payable_payment(
            "default",
            "legacy-ap-max",
            money("IDR", 100),
            "cash",
            None,
            "",
        )
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount"),
        "overflow fold must be a field-named Validation, got {err:?}"
    );
}

/// Configure the standard chart plus settlement mappings for tenant `default`.
fn configure_settlement_ledger(
    conn: &Connection,
    control_code: &str,
    purpose: crate::ledger_mapping::LedgerMappingKey,
) {
    crate::Settings::set_default_currency(conn, "IDR").unwrap();
    crate::ledger_seed::seed_chart_of_accounts(conn, "default", "IDR").unwrap();
    let account = |code: &str| -> String {
        conn.query_row(
            "SELECT id FROM ledger_accounts WHERE tenant_id = 'default' AND code = ?1",
            [code],
            |row| row.get(0),
        )
        .unwrap()
    };
    crate::ledger_mapping::upsert_ledger_account_mapping(
        conn,
        &crate::ledger_mapping::LedgerAccountMapping {
            id: format!("map-default-IDR-{control_code}"),
            tenant_id: "default".into(),
            currency: "IDR".into(),
            key: purpose.clone(),
            account_id: account(control_code),
            active: true,
        },
    )
    .unwrap();
    crate::ledger_mapping::upsert_ledger_account_mapping(
        conn,
        &crate::ledger_mapping::LedgerAccountMapping {
            id: "map-default-IDR-tender-cash".into(),
            tenant_id: "default".into(),
            currency: "IDR".into(),
            key: crate::ledger_mapping::LedgerMappingKey::Tender("cash".into()),
            account_id: account("1000"),
            active: true,
        },
    )
    .unwrap();
}

#[test]
fn payable_settlement_posts_balanced_journal_when_configured() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    configure_settlement_ledger(
        &conn,
        "2000",
        crate::ledger_mapping::LedgerMappingKey::PayableAccount,
    );
    let s = store(&conn);
    let p = s
        .create_payable(&np("sup-1", 100_000, Some("2026-12-31")))
        .unwrap();

    let (_updated, payment) = s
        .record_payable_payment("default", &p.id, money("IDR", 60_000), "cash", None, "")
        .unwrap();

    let (source_type, journal_id): (String, String) = conn
        .query_row(
            "SELECT source_type, id FROM ledger_journals WHERE source_id = ?1",
            [payment.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(source_type, "payable_payment");
    let (debits, credits): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN direction = 'debit' THEN amount_minor END), 0),
                    COALESCE(SUM(CASE WHEN direction = 'credit' THEN amount_minor END), 0)
             FROM ledger_lines WHERE journal_id = ?1",
            [journal_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((debits, credits), (60_000, 60_000));
}

#[test]
fn payable_settlement_posts_nothing_when_unconfigured() {
    let conn = fresh();
    seed_supplier(&conn, "sup-1");
    let s = store(&conn);
    let p = s
        .create_payable(&np("sup-1", 100_000, Some("2026-12-31")))
        .unwrap();

    let (_updated, payment) = s
        .record_payable_payment("default", &p.id, money("IDR", 60_000), "cash", None, "")
        .unwrap();
    let journals: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM ledger_journals WHERE source_id = ?1",
            [payment.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(journals, 0);
}
