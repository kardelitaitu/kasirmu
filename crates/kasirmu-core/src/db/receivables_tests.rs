use super::*;
use crate::migrations;
use crate::money::Currency;
use crate::receivable::{NewReceivable, ReceivableStatus};
use rusqlite::Connection;

/// A migrated store whose configured currency is rupiah.
///
/// M9: a receivable's denomination is derived from the store's configured
/// currency, so the fixture must actually trade one. `migrations::fresh_db()`
/// on its own sets no `currency.default` — the "no configured currency" test
/// below uses it directly to pin that case.
fn fresh() -> Connection {
    let conn = migrations::fresh_db();
    crate::Settings::set_default_currency(&conn, "IDR").expect("store default currency");
    conn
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

fn seed_customer(conn: &Connection, id: &str) {
    conn.execute(
        "INSERT INTO customers (id, name, created_at, updated_at)
         VALUES (?1, ?1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![id],
    )
    .unwrap();
}

fn nr(customer: &str, amount: i64, due: Option<&str>) -> NewReceivable {
    NewReceivable {
        tenant_id: "default".into(),
        customer_id: customer.into(),
        sale_id: None,
        source: "pos".into(),
        reference: "INV-1".into(),
        amount: money("IDR", amount),
        due_date: due.map(str::to_string),
        note: String::default(),
    }
}

#[test]
fn create_receivable_starts_open_and_zero_paid() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s
        .create_receivable(&nr("cust-1", 100_000, Some("2026-12-31")))
        .unwrap();
    assert_eq!(r.status, ReceivableStatus::Open);
    assert_eq!(r.amount.minor_units, 100_000);
    assert_eq!(r.paid.minor_units, 0);
    assert_eq!(r.balance_minor(), 100_000);
    assert!(r.settled_at.is_none());
    assert_eq!(r.customer_id, "cust-1");
}

#[test]
fn create_rejects_nonpositive_amount_and_blank_customer() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    assert!(s.create_receivable(&nr("cust-1", 0, None)).is_err());
    assert!(s.create_receivable(&nr("", 100, None)).is_err());
}

#[test]
fn partial_then_full_payment_settles() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 1000, None)).unwrap();

    let (after1, pay1) = s
        .record_receivable_payment(
            "default",
            &r.id,
            money("IDR", 400),
            "cash",
            Some("cashier-1"),
            "first installment",
        )
        .unwrap();
    assert_eq!(after1.status, ReceivableStatus::Partial);
    assert_eq!(after1.paid.minor_units, 400);
    assert_eq!(after1.balance_minor(), 600);
    assert!(after1.settled_at.is_none());
    assert_eq!(pay1.amount.minor_units, 400);
    assert_eq!(pay1.method, "cash");

    let (after2, _pay2) = s
        .record_receivable_payment(
            "default",
            &r.id,
            money("IDR", 600),
            "qris",
            Some("cashier-1"),
            "paid off",
        )
        .unwrap();
    assert_eq!(after2.status, ReceivableStatus::Paid);
    assert_eq!(after2.paid.minor_units, 1000);
    assert_eq!(after2.balance_minor(), 0);
    assert!(after2.settled_at.is_some());

    let history = s.list_receivable_payments("default", &r.id).unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].amount.minor_units, 400);
    assert_eq!(history[1].amount.minor_units, 600);
}

#[test]
fn payment_rejects_overpayment_and_currency_mismatch() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 1000, None)).unwrap();

    // Overpayment
    assert!(
        s.record_receivable_payment("default", &r.id, money("IDR", 1001), "cash", None, "")
            .is_err()
    );
    // Currency mismatch
    assert!(
        s.record_receivable_payment("default", &r.id, money("USD", 500), "cash", None, "")
            .is_err()
    );
}

#[test]
fn write_off_forgives_unsettled_balance() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 1000, None)).unwrap();

    let (after_partial, _) = s
        .record_receivable_payment("default", &r.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    assert_eq!(after_partial.status, ReceivableStatus::Partial);

    let written_off = s.write_off_receivable("default", &r.id).unwrap();
    assert_eq!(written_off.status, ReceivableStatus::WrittenOff);
    assert!(written_off.written_off_at.is_some());
    assert_eq!(written_off.paid.minor_units, 300);
}

#[test]
fn cannot_pay_or_write_off_terminal_receivable() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 500, None)).unwrap();

    let (paid, _) = s
        .record_receivable_payment("default", &r.id, money("IDR", 500), "cash", None, "")
        .unwrap();
    assert_eq!(paid.status, ReceivableStatus::Paid);

    assert!(
        s.record_receivable_payment("default", &r.id, money("IDR", 100), "cash", None, "")
            .is_err()
    );
    assert!(s.write_off_receivable("default", &r.id).is_err());
}

#[test]
fn list_and_customer_outstanding() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    seed_customer(&conn, "cust-2");
    let s = store(&conn);

    let r1 = s.create_receivable(&nr("cust-1", 100_000, None)).unwrap();
    let _r2 = s.create_receivable(&nr("cust-1", 50_000, None)).unwrap();
    let _r3 = s.create_receivable(&nr("cust-2", 70_000, None)).unwrap();

    // The cross-currency summers are gone (RECEIVABLES-SUMMARY-HARDCODES-IDR-01);
    // the only total is the per-currency map.
    let cust1_totals = s
        .customer_outstanding_totals_by_currency("default", "cust-1")
        .unwrap();
    assert_eq!(cust1_totals.get("IDR"), Some(&150_000));
    assert_eq!(
        s.customer_outstanding_totals_by_currency("default", "cust-2")
            .unwrap()
            .get("IDR"),
        Some(&70_000)
    );

    // Pay part of r1
    let _ = s
        .record_receivable_payment("default", &r1.id, money("IDR", 40_000), "cash", None, "")
        .unwrap();
    assert_eq!(
        s.customer_outstanding_totals_by_currency("default", "cust-1")
            .unwrap()
            .get("IDR"),
        Some(&110_000)
    );

    let cust1_list = s
        .list_receivables_by_customer("default", "cust-1", None)
        .unwrap();
    assert_eq!(cust1_list.len(), 2);
}

#[test]
fn overdue_sweep() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);

    let _past = s
        .create_receivable(&nr("cust-1", 10_000, Some("2026-01-01")))
        .unwrap();
    let _future = s
        .create_receivable(&nr("cust-1", 20_000, Some("2026-12-31")))
        .unwrap();
    let _none = s.create_receivable(&nr("cust-1", 30_000, None)).unwrap();

    let overdue = s.list_overdue_receivables("default", "2026-06-01").unwrap();
    assert_eq!(overdue.len(), 1);
    assert_eq!(overdue[0].amount.minor_units, 10_000);
}

#[test]
fn ar_aging_report_buckets() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    seed_customer(&conn, "cust-2");
    let s = store(&conn);

    let _r1 = s.create_receivable(&nr("cust-1", 100_000, None)).unwrap();
    let r2 = s.create_receivable(&nr("cust-1", 200_000, None)).unwrap();
    let r3 = s.create_receivable(&nr("cust-2", 300_000, None)).unwrap();
    let r4 = s.create_receivable(&nr("cust-2", 400_000, None)).unwrap();

    // Backdate r2 (36 days), r3 (77 days), r4 (123 days) from 2026-10-21
    conn.execute(
        "UPDATE receivables SET created_at = '2026-09-15 00:00:00' WHERE id = ?1",
        params![r2.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE receivables SET created_at = '2026-08-05 00:00:00' WHERE id = ?1",
        params![r3.id],
    )
    .unwrap();
    conn.execute(
        "UPDATE receivables SET created_at = '2026-06-20 00:00:00' WHERE id = ?1",
        params![r4.id],
    )
    .unwrap();

    let report = s
        .get_ar_aging_report("default", Some("2026-10-21"))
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
    assert_eq!(report.customers.len(), 2);
}

#[test]
fn ar_aging_keeps_currencies_apart() {
    // AR-AGING-MIXED-CURRENCY-01: the aging query grouped by customer only and
    // summed `amount_minor - paid_minor` across every currency, then labelled
    // the result with the store default. A customer owing IDR 100 000 and
    // USD 5 000 showed up as one IDR 105 000 row -- a debt that is payable in
    // neither currency, on the report used to chase it.
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);

    // The USD debt is raised against a USD sale: since M9 a receivable is
    // denominated in the sale's currency (or the store's default), so a manual
    // USD row in an IDR store would now be refused — the store cannot owe
    // dollars it never took.
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES ('sale-usd-aging', 5000, 'USD', 1, 'completed',
                 '2026-10-01T00:00:00.000Z', '2026-10-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let idr = nr("cust-1", 100_000, None);
    let mut usd = nr("cust-1", 5_000, None);
    usd.amount = money("USD", 5_000);
    usd.sale_id = Some("sale-usd-aging".into());
    let _ = s.create_receivable(&idr).unwrap();
    let _ = s.create_receivable(&usd).unwrap();

    let report = s
        .get_ar_aging_report("default", Some("2026-10-21"))
        .unwrap();

    assert_eq!(
        report.customers.len(),
        2,
        "one row per (customer, currency)"
    );
    let idr_row = report
        .customers
        .iter()
        .find(|r| r.currency == "IDR")
        .expect("an IDR row");
    let usd_row = report
        .customers
        .iter()
        .find(|r| r.currency == "USD")
        .expect("a USD row");
    assert_eq!(idr_row.total_minor, 100_000);
    assert_eq!(usd_row.total_minor, 5_000);

    assert_eq!(report.summary.len(), 2, "one bucket per currency");
    assert!(
        report
            .summary
            .iter()
            .all(|b| b.total_outstanding_minor != 105_000),
        "no bucket may add rupiah to dollars"
    );
}

/// Two PARTIAL payments of the same amount are both ACCEPTED, and the second overwrites
/// the paid total with a sum derived from a STALE read.
///
/// Not a bug report: recording two partial instalments is legitimate, and this function
/// cannot tell an instalment from a replay. It is recorded because
/// `record_receivable_payment` has no replay guard of its own and is reached from a UI
/// button. It reads the receivable at :242-247, computes `new_paid` at :272-279 and only
/// THEN opens the transaction at :300, so two calls dispatched from one double tap both
/// pass the overpayment check — the status CAS matches 'open'/'partial', which a partial
/// payment leaves unchanged. The protection therefore lives entirely in the caller:
/// `KasbonSettlementModal` holds an atomic ref taken before `setSubmitting(true)`. If a
/// second caller ever appears, this test is the reason it must carry its own guard.
#[test]
fn a_second_partial_payment_is_accepted_not_refused() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 1000, None)).unwrap();

    let (first, _) = s
        .record_receivable_payment("default", &r.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    assert_eq!(first.paid.minor_units, 300);

    // The replay the UI's ref guard now prevents: same arguments, a fresh call.
    let (second, _) = s
        .record_receivable_payment("default", &r.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    assert_eq!(
        second.paid.minor_units, 600,
        "a second partial payment is absorbed, not refused"
    );
    assert_eq!(
        second.status,
        ReceivableStatus::Partial,
        "status stays 'partial', which is why the CAS cannot refuse a partial replay"
    );

    let history = s.list_receivable_payments("default", &r.id).unwrap();
    assert_eq!(
        history.len(),
        2,
        "both payments were recorded; nothing collapsed them"
    );
}

// ── the balance bound lives in the statement, not in a stale read ─────────

/// A delta that would over-collect is REFUSED BY THE DATABASE, even when the
/// caller's snapshot said it was fine.
///
/// This is the stale-read shape `record_payment` is exposed to: `get_receivable`
/// runs outside the transaction, so between its read and the write another
/// collector can move `paid_minor`. The helper is driven directly here with a
/// delta sized against the OLD snapshot (paid = 0), while the row already holds
/// 60_000 of a 100_000 receivable - exactly what the second collector's write
/// sees. The statement must change nothing.
#[test]
fn over_collecting_delta_is_refused_by_the_statement() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 100_000, None)).unwrap();
    conn.execute(
        "UPDATE receivables SET paid_minor = 60000, status = 'partial' WHERE id = ?1",
        params![r.id],
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let changed =
        apply_paid_delta_in_tx(&tx, "default", &r.id, 60_000, "2026-12-22T00:00:00.000Z").unwrap();
    tx.commit().unwrap();

    assert_eq!(changed, 0, "an over-collecting delta must be refused");
    let after = s.get_receivable("default", &r.id).unwrap().unwrap();
    assert_eq!(
        after.paid.minor_units, 60_000,
        "the refused write must not move the total"
    );
    assert_eq!(after.status, ReceivableStatus::Partial);
}

/// The paid total and the payment ledger can never disagree, and a receivable
/// never ends up collected past its amount.
///
/// The pre-fix statement wrote an ABSOLUTE total computed from a pre-transaction
/// read, so two collectors could leave `paid_minor` at the first payment's value
/// while `receivable_payments` held both - the invariant asserted here.
#[test]
fn paid_total_always_equals_the_payment_ledger() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 100_000, None)).unwrap();

    s.record_receivable_payment("default", &r.id, money("IDR", 40_000), "cash", None, "")
        .unwrap();
    let refused =
        s.record_receivable_payment("default", &r.id, money("IDR", 70_000), "cash", None, "");
    assert!(
        refused.is_err(),
        "a payment past the outstanding balance must be refused"
    );
    s.record_receivable_payment("default", &r.id, money("IDR", 60_000), "cash", None, "")
        .unwrap();

    let after = s.get_receivable("default", &r.id).unwrap().unwrap();
    let ledger: i64 = conn
        .query_row(
            "SELECT COALESCE(SUM(amount_minor), 0) FROM receivable_payments WHERE receivable_id = ?1",
            params![r.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ledger, 100_000,
        "the ledger holds exactly the two accepted payments"
    );
    assert_eq!(
        after.paid.minor_units, ledger,
        "the stored total must equal the ledger"
    );
    assert_eq!(after.status, ReceivableStatus::Paid);
}

/// The over-collection bound is the SQL predicate
/// `paid_minor + ?2 <= amount_minor`, and it must hold even when the caller's
/// snapshot is STALE. This drives the private applier directly with a stale
/// expectation (`300` already paid, another `300` offered on a `500`
/// receivable): the row is re-read by the UPDATE, no rows match, and the
/// caller gets `0` instead of a silently over-collected ledger. Proven
/// sensitive: dropping the predicate from the SQL makes this return `1`.
#[test]
fn the_sql_bound_refuses_a_delta_that_would_over_collect_a_stale_snapshot() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s
        .create_receivable(&nr("cust-1", 500, Some("2026-12-31")))
        .unwrap();
    s.record_receivable_payment("default", &r.id, money("IDR", 300), "cash", None, "")
        .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    let changed =
        apply_paid_delta_in_tx(&tx, "default", &r.id, 300, "2026-01-02T00:00:00.000Z").unwrap();
    tx.rollback().unwrap();
    assert_eq!(changed, 0, "a stale over-collection must match no row");

    let after = s.get_receivable("default", &r.id).unwrap().unwrap();
    assert_eq!(after.paid.minor_units, 300);
}

/// Two cashiers collecting against one receivable concurrently must never
/// book more than the amount owed, and `receivables.paid_minor` must equal
/// the sum of the history rows. The bound and the status derivation both live
/// in the UPDATE's WHERE/SET clauses precisely because the read above the
/// transaction may be stale; this test drives two real connections at the
/// same file so the interleaving is the SQLite scheduler's, not the test's.
/// Any interleaving is acceptable EXCEPT over-collection: if both 300
/// payments on a 500 receivable were recorded, `paid_minor` would be 600 and
/// the history would disagree with the aggregate.
#[test]
fn concurrent_payments_never_over_collect() {
    for round in 0..10 {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(format!("receivable-race-{round}.sqlite"));
        {
            let mut conn = Connection::open(&path).unwrap();
            migrations::run(&mut conn).unwrap();
            // M9: a receivable needs a denomination to derive from.
            crate::Settings::set_default_currency(&conn, "IDR").expect("store default");
            seed_customer(&conn, "cust-1");
            store(&conn)
                .create_receivable(&nr("cust-1", 500, Some("2026-12-31")))
                .unwrap();
        }

        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let mut handles = Vec::new();
        for _ in 0..2 {
            let path = path.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let conn = Connection::open(&path).unwrap();
                conn.busy_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
                let store = Store::new(&conn);
                barrier.wait();
                let receivable = store
                    .list_receivables("default", None)
                    .unwrap()
                    .into_iter()
                    .next()
                    .unwrap();
                store.record_receivable_payment(
                    "default",
                    &receivable.id,
                    money("IDR", 300),
                    "cash",
                    None,
                    "",
                )
            }));
        }
        let mut successes = 0;
        for handle in handles {
            match handle.join().unwrap() {
                Ok(_) => successes += 1,
                // Refused either by the bound ("amount") or by the CAS
                // ("status", when the rival's write already filled the row);
                // both are the same guarantee, so accept either.
                Err(CoreError::Validation { field, .. }) => {
                    assert!(
                        field == "amount" || field == "status",
                        "refusal should name the bound or the race, got {field}"
                    );
                }
                Err(CoreError::Db(error)) => panic!("unexpected DB error: {error:?}"),
                Err(other) => panic!("unexpected refusal: {other:?}"),
            }
        }

        let conn = Connection::open(&path).unwrap();
        let store = Store::new(&conn);
        let after = store
            .list_receivables("default", None)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM receivable_payments WHERE receivable_id = ?1",
                params![after.id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            after.paid.minor_units,
            rows * 300,
            "the stored paid total must equal the payment history"
        );
        assert!(
            after.paid.minor_units <= 500,
            "over-collection: paid {} on a 500 receivable",
            after.paid.minor_units
        );
        assert_eq!(i64::from(successes), rows, "a recorded payment per success");
    }
}

/// RECEIVABLE-PAID-BUT-CREDIT-STILL-CONSUMED-01: collecting the last rupiah of a
/// kasbon marks the RECEIVABLE `paid`, but the credit-limit check at checkout reads
/// `payments.settled_at` (`sales_checkout.rs:395-408`). Nothing settled that row, so
/// a customer who paid in full stayed at their ceiling forever.
#[test]
fn paying_a_kasbon_in_full_releases_the_sales_credit_consumption() {
    let conn = fresh();
    seed_customer(&conn, "cust-k");
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id,
                            created_at, updated_at, subtotal_minor, tax_total_minor)
         VALUES ('sale-k', 50000, 'IDR', 1, 'completed', 'cust-k',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 50000, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
         VALUES ('pay-k', 'sale-k', 'credit', 50000, 'IDR', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let mut new = nr("cust-k", 50_000, None);
    new.sale_id = Some("sale-k".into());
    let s = store(&conn);
    let receivable = s.create_receivable(&new).unwrap();

    let (updated, _payment) = s
        .record_receivable_payment(
            "default",
            &receivable.id,
            money("IDR", 50_000),
            "cash",
            Some("u1"),
            "",
        )
        .unwrap();
    assert_eq!(updated.status, ReceivableStatus::Paid);

    let settled: Option<String> = conn
        .query_row(
            "SELECT settled_at FROM payments WHERE id = 'pay-k'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        settled.is_some(),
        "a fully paid kasbon must release the sale's credit row"
    );
}

/// AR-AGING-ACCEPTS-A-NON-DATE-01: `as_of_date` arrives over IPC as a string, and
/// `julianday('2026-13-45')` is NULL in SQLite — every bucket then summed to zero
/// and the shop was shown "nothing overdue" instead of a refusal.
#[test]
fn aging_refuses_an_as_of_date_that_is_not_a_date() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    s.create_receivable(&nr("cust-1", 100_000, Some("2026-12-31")))
        .unwrap();

    let err = s
        .get_ar_aging_report("default", Some("2026-13-45"))
        .expect_err("a non-date must not silently report an empty book");
    assert!(err.to_string().contains("as_of_date"), "got: {err}");

    // A real date still works and sees the receivable.
    let ok = s
        .get_ar_aging_report("default", Some("2026-12-31"))
        .unwrap();
    assert_eq!(ok.customers.len(), 1);
}

/// The consequence the removed cross-currency summers made unrepresentable: a
/// customer owing 100 USD and 100,000 IDR must read as TWO buckets. A single
/// `i64` total cannot express it, which is why the only total left is the map.
#[test]
fn a_mixed_currency_customer_reads_as_separate_buckets() {
    let conn = fresh();
    seed_customer(&conn, "cust-mixed");
    let s = store(&conn);

    conn.execute(
        "INSERT INTO receivables (id, tenant_id, customer_id, source, reference, amount_minor,
                                  paid_minor, currency, status, created_at, updated_at)
         VALUES ('rec-usd', 'default', 'cust-mixed', 'pos', 'INV-U', 100, 0, 'USD', 'open',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('rec-idr', 'default', 'cust-mixed', 'pos', 'INV-I', 100000, 0, 'IDR', 'open',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let totals = s
        .customer_outstanding_totals_by_currency("default", "cust-mixed")
        .unwrap();
    assert_eq!(
        totals.len(),
        2,
        "two currencies must never collapse into one bucket"
    );
    assert_eq!(totals.get("USD"), Some(&100));
    assert_eq!(totals.get("IDR"), Some(&100_000));
}

/// `write_off_receivable_scoped`'s doc comment promises "terminal and
/// audited"; before this pin nothing wrote an `audit_log` row (the payables
/// twin had the same hole, `PAYABLE-WRITEOFF-UNAUDITED-01`). The row is written
/// inside the write-off transaction and carries the forgiven amount.
#[test]
fn write_off_records_the_forgiveness_in_the_audit_chain() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s.create_receivable(&nr("cust-1", 900, None)).unwrap();
    s.record_receivable_payment("default", &r.id, money("IDR", 300), "cash", None, "")
        .unwrap();
    let off = s
        .write_off_receivable_audited("default", &r.id, "user-9", "uncollectable")
        .unwrap();
    assert_eq!(off.status, ReceivableStatus::WrittenOff);

    let details: String = conn
        .query_row(
            "SELECT details FROM audit_log
             WHERE action = 'receivable.write_off' AND target_id = ?1",
            params![r.id],
            |row| row.get(0),
        )
        .expect("a write-off must leave an audit row");
    assert!(details.contains("\"forgiven_minor\":600"), "got {details}");
    assert!(details.contains("uncollectable"), "got {details}");
    let hash: String = conn
        .query_row(
            "SELECT hash FROM audit_log WHERE action = 'receivable.write_off' AND target_id = ?1",
            params![r.id],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!hash.is_empty(), "the audit row must be chained");
}

#[test]
fn a_sale_raises_exactly_one_receivable_however_often_it_is_asked() {
    // The settlement transaction writes the debt; the POS still posts its own
    // create afterwards. Before the sale-scoped probe the second call inserted a
    // duplicate, so the Kasbon screen showed the same sale twice.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO customers (id, name, created_at, updated_at)
           VALUES ('cust-dup', 'Dup Customer', '2025-01-01', '2025-01-01');
         INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
           VALUES ('sale-dup', 1000, 'IDR', 1, 'completed', '2025-01-01', '2025-01-01');",
    )
    .unwrap();
    let s = store(&conn);
    let input = NewReceivable {
        tenant_id: "default".into(),
        customer_id: "cust-dup".into(),
        sale_id: Some("sale-dup".into()),
        source: "pos".into(),
        reference: "SALE-DUP".into(),
        amount: Money {
            minor_units: 1000,
            currency: "IDR".parse().unwrap(),
        },
        due_date: None,
        note: String::default(),
    };
    let first = s.create_receivable(&input).unwrap();
    let second = s.create_receivable(&input).unwrap();
    assert_eq!(first.id, second.id, "the same sale cannot owe twice");
    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM receivables WHERE sale_id = 'sale-dup'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1);
}
// ── M9: the currency is derived, never supplied ─────────────────────────────
//
// RECEIVABLE-CURRENCY-FROM-CALLER-01. `create_receivable_in_tx` used to store
// `input.amount.currency` verbatim, so a caller denominated a debt in any
// currency it liked: one the store does not trade, or one that differs from the
// sale the debt cites. Downstream the credit ceiling, the settlement and the AR
// aging then compared — and the old summary summed — amounts that are not
// commensurable. The row is now denominated in the sale's currency (when one is
// cited) or the store's configured currency, and the caller's value is only a
// cross-check.

/// Insert a minimal sale row so a receivable can cite one.
fn seed_sale(conn: &Connection, id: &str, currency: &str, total_minor: i64) {
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
         VALUES (?1, ?2, ?3, 1, 'completed', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![id, total_minor, currency],
    )
    .unwrap();
}

#[test]
fn a_declared_currency_that_differs_from_the_stores_is_refused() {
    let conn = fresh(); // store currency: IDR
    seed_customer(&conn, "cust-1");
    let s = store(&conn);

    let mut input = nr("cust-1", 1_000, None);
    input.amount = money("USD", 1_000);
    match s.create_receivable(&input) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "currency", "the refusal must name the field");
            assert!(
                message.contains("store's configured currency"),
                "the refusal must say which authority the currency came from, got: {message}"
            );
        }
        other => panic!("a caller-chosen currency must be refused, got {other:?}"),
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM receivables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused create writes no row");
}

#[test]
fn the_receivable_is_denominated_in_the_store_currency_and_normalised() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    // Lowercase on purpose: the row stores the canonical uppercase code, which is
    // what every downstream comparison (payments, aging, credit) reads.
    crate::Settings::set_default_currency(&conn, "eur").expect("store default");
    let s = store(&conn);

    let mut input = nr("cust-1", 1_000, None);
    input.amount = money("EUR", 1_000);
    let r = s.create_receivable(&input).unwrap();
    assert_eq!(r.amount.currency.to_string(), "EUR");
    assert_eq!(r.paid.currency, r.amount.currency);

    let stored: String = conn
        .query_row(
            "SELECT currency FROM receivables WHERE id = ?1",
            params![r.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, "EUR", "the row carries the store's currency");
}

#[test]
fn a_store_without_a_configured_currency_refuses_rather_than_taking_the_callers() {
    // No store currency is configured here (fresh_db() alone seeds none), so
    // there is no authority to derive from. Falling back to the caller's code is
    // exactly the defect; the create is refused, naming the field.
    let conn = migrations::fresh_db();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);

    match s.create_receivable(&nr("cust-1", 1_000, None)) {
        Err(CoreError::Validation { field, .. }) => assert_eq!(field, "currency"),
        other => panic!("an unconfigured store currency must refuse, got {other:?}"),
    }
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM receivables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn a_sale_linked_receivable_must_match_the_sales_currency() {
    let conn = fresh(); // store default: IDR
    seed_customer(&conn, "cust-usd");
    seed_sale(&conn, "sale-usd", "USD", 5_000);
    let s = store(&conn);

    // The sale row is the authority: 5 000 of a USD sale is 5 000 USD, whatever
    // the request says. A mislabelled row would make the debt 100x the takings.
    let mut mismatched = nr("cust-usd", 5_000, None);
    mismatched.sale_id = Some("sale-usd".into());
    match s.create_receivable(&mismatched) {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "currency");
            assert!(
                message.contains("sale's currency"),
                "the refusal must name the sale as the authority, got: {message}"
            );
        }
        other => panic!(
            "a receivable in a different currency from its sale must be refused, got {other:?}"
        ),
    }

    // The same request with the sale's own currency is the valid path.
    let mut agreed = mismatched.clone();
    agreed.amount = money("USD", 5_000);
    let r = s.create_receivable(&agreed).unwrap();
    assert_eq!(r.amount.currency.to_string(), "USD");
    assert_eq!(r.sale_id.as_deref(), Some("sale-usd"));
}

#[test]
fn a_multi_currency_store_accepts_each_currency_it_trades_and_refuses_one_it_does_not() {
    let conn = fresh();
    seed_customer(&conn, "cust-multi");
    crate::Settings::set_default_currency(&conn, "USD").expect("store default");
    seed_sale(&conn, "sale-idr", "IDR", 40_000);
    let s = store(&conn);

    // USD: the store's configured currency.
    let mut usd_input = nr("cust-multi", 1_000, None);
    usd_input.amount = money("USD", 1_000);
    let usd = s.create_receivable(&usd_input).unwrap();
    assert_eq!(usd.amount.currency.to_string(), "USD");

    // IDR: the currency of the sale the debt belongs to, so the store does take
    // rupiah — the debt follows its sale.
    let mut linked = nr("cust-multi", 40_000, None);
    linked.sale_id = Some("sale-idr".into());
    let idr = s.create_receivable(&linked).unwrap();
    assert_eq!(idr.amount.currency.to_string(), "IDR");
    assert_eq!(idr.amount.minor_units, 40_000);

    // EUR: this store is neither configured in it nor holding a sale in it.
    let mut eur = nr("cust-multi", 1_000, None);
    eur.amount = money("EUR", 1_000);
    assert!(
        matches!(
            s.create_receivable(&eur),
            Err(CoreError::Validation {
                field: "currency",
                ..
            })
        ),
        "a currency the store does not trade must be refused"
    );

    // Both denominations coexist in the book, each in its own bucket.
    let totals = s
        .customer_outstanding_totals_by_currency("default", "cust-multi")
        .unwrap();
    assert_eq!(totals.get("USD"), Some(&1_000));
    assert_eq!(totals.get("IDR"), Some(&40_000));
}

#[test]
fn a_receivable_cannot_cite_a_sale_that_does_not_exist() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);

    let mut input = nr("cust-1", 1_000, None);
    input.sale_id = Some("sale-that-never-happened".into());
    match s.create_receivable(&input) {
        Err(CoreError::NotFound { entity, id }) => {
            assert_eq!(entity, "sale");
            assert_eq!(id, "sale-that-never-happened");
        }
        other => panic!("a debt citing a missing sale must be refused, got {other:?}"),
    }
}

#[test]
fn money_bounds_ar_aging_overflow_refused_not_wrapped() {
    // Poisoned rows (crafted sync/import writing amount_minor directly):
    // each customer row fits i64, their bucket sum does not. The report must
    // refuse, never wrap to a negative outstanding total.
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    seed_customer(&conn, "cust-2");
    let s = store(&conn);
    s.create_receivable(&nr("cust-1", 100, None)).unwrap();
    s.create_receivable(&nr("cust-2", 100, None)).unwrap();
    conn.execute(
        "UPDATE receivables SET amount_minor = ?1",
        params![i64::MAX],
    )
    .unwrap();
    assert!(
        s.get_ar_aging_report("default", Some("2026-10-21"))
            .is_err()
    );
}

#[test]
fn money_ceiling_receivable_amount_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let err = s
        .create_receivable(&nr("cust-1", 1_000_000_000_001, None))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "amount"),
        "over-ceiling receivable must be a field-named Validation, got {err:?}"
    );
    s.create_receivable(&nr("cust-1", 1_000_000_000_000, None))
        .unwrap();
}

// MONEY-BOUNDS (Wave 7): the payment door itself is capped, not merely
// bounded indirectly by the receivable's amount. A legacy/synced receivable
// above the ceiling must not let a single payment above MAX_MINOR_UNITS
// through, and the refusal must name the ceiling (not "overpayment").
#[test]
fn money_ceiling_receivable_payment_above_ceiling_refused_boundary_accepted() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let max = foundation::money::MAX_MINOR_UNITS;
    // Legacy row above the ceiling, written directly (create refuses it).
    conn.execute(
        "INSERT INTO receivables
            (id, tenant_id, customer_id, sale_id, source, reference,
             amount_minor, paid_minor, currency, due_date, status, note,
             created_at, updated_at)
         VALUES ('legacy-ar', 'default', 'cust-1', NULL, 'pos', 'INV-LEGACY',
                 ?1, 0, 'IDR', NULL, 'open', '',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![max + 100],
    )
    .unwrap();

    let err = s
        .record_receivable_payment(
            "default",
            "legacy-ar",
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
    // Boundary: exactly MAX is accepted against the same legacy row.
    let (after, payment) = s
        .record_receivable_payment("default", "legacy-ar", money("IDR", max), "cash", None, "")
        .unwrap();
    assert_eq!(after.paid.minor_units, max);
    assert_eq!(payment.amount.minor_units, max);
}

// Checked fold pin: paid-so-far + this payment must refuse on i64 overflow
// (field-named), never wrap into a small/negative paid total.
#[test]
fn receivable_payment_fold_refuses_overflow() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    conn.execute(
        "INSERT INTO receivables
            (id, tenant_id, customer_id, sale_id, source, reference,
             amount_minor, paid_minor, currency, due_date, status, note,
             created_at, updated_at)
         VALUES ('legacy-ar-max', 'default', 'cust-1', NULL, 'pos', 'INV-MAX',
                 ?1, ?2, 'IDR', NULL, 'partial', '',
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        params![i64::MAX, i64::MAX - 5],
    )
    .unwrap();
    let err = s
        .record_receivable_payment(
            "default",
            "legacy-ar-max",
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

/// An erased customer is a tombstone kept for the ledger, not a person
/// who can owe new money: raising a receivable for one (directly, or via
/// a credit checkout whose settlement raises it in the sale transaction)
/// books uncollectable debt against nobody and resurrects the erased
/// relationship in the AR book.
#[test]
fn create_receivable_refuses_an_erased_customer() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    s.erase_customer("cust-1").unwrap();
    let err = s.create_receivable(&nr("cust-1", 1000, None)).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "customer_id"),
        "receivable for erased customer is a typed refusal: {err:?}"
    );
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM receivables", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "erased receivable was booked");
}

/// Configure the standard chart plus settlement mappings for tenant `default`.
fn configure_settlement_ledger(
    conn: &Connection,
    control_code: &str,
    purpose: crate::ledger_mapping::LedgerMappingKey,
) {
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
fn receivable_collection_posts_balanced_journal_when_configured() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s
        .create_receivable(&nr("cust-1", 100_000, Some("2026-12-31")))
        .unwrap();
    configure_settlement_ledger(
        &conn,
        "1100",
        crate::ledger_mapping::LedgerMappingKey::ReceivableAccount,
    );

    let (_updated, payment) = s
        .record_receivable_payment("default", &r.id, money("IDR", 40_000), "cash", None, "")
        .unwrap();

    let (source_type, journal_id): (String, String) = conn
        .query_row(
            "SELECT source_type, id FROM ledger_journals WHERE source_id = ?1",
            [payment.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(source_type, "receivable_payment");
    let (debits, credits): (i64, i64) = conn
        .query_row(
            "SELECT COALESCE(SUM(CASE WHEN direction = 'debit' THEN amount_minor END), 0),
                    COALESCE(SUM(CASE WHEN direction = 'credit' THEN amount_minor END), 0)
             FROM ledger_lines WHERE journal_id = ?1",
            [journal_id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((debits, credits), (40_000, 40_000));
}

#[test]
fn receivable_collection_posts_nothing_when_unconfigured() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s
        .create_receivable(&nr("cust-1", 100_000, Some("2026-12-31")))
        .unwrap();

    let (_updated, payment) = s
        .record_receivable_payment("default", &r.id, money("IDR", 40_000), "cash", None, "")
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

#[test]
fn receivable_collection_rolls_back_when_control_mapping_lacks_tender() {
    let conn = fresh();
    seed_customer(&conn, "cust-1");
    let s = store(&conn);
    let r = s
        .create_receivable(&nr("cust-1", 100_000, Some("2026-12-31")))
        .unwrap();
    crate::ledger_seed::seed_chart_of_accounts(&conn, "default", "IDR").unwrap();
    let receivable_id: String = conn
        .query_row(
            "SELECT id FROM ledger_accounts WHERE tenant_id = 'default' AND code = '1100'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    crate::ledger_mapping::upsert_ledger_account_mapping(
        &conn,
        &crate::ledger_mapping::LedgerAccountMapping {
            id: "map-only-receivable".into(),
            tenant_id: "default".into(),
            currency: "IDR".into(),
            key: crate::ledger_mapping::LedgerMappingKey::ReceivableAccount,
            account_id: receivable_id,
            active: true,
        },
    )
    .unwrap();

    // Configured store, missing tender mapping: the collection must not be
    // recorded at all, because debt relief without its cash side is wrong.
    let err = s
        .record_receivable_payment("default", &r.id, money("IDR", 40_000), "cash", None, "")
        .unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "ledger"));
    let paid: i64 = conn
        .query_row(
            "SELECT paid_minor FROM receivables WHERE id = ?1",
            [r.id.as_str()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(paid, 0);
}
