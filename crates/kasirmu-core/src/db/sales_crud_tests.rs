//! Unit tests for the sale CRUD compare-and-set (C18 / P1.1).
//!
//! The subject is `update_sale_status`'s race: the status read and the
//! status write must be one atomic decision, so a transition that lands in
//! between cannot be silently overwritten and the `Conflict` branch is a
//! real outcome rather than decoration. The happy-path and state-machine
//! cases already live in `sales_tests.rs`; these pins are the race.

use super::*;
use crate::migrations;
use crate::{Cart, CartLine, SaleStatus, Sku};
use rusqlite::{Connection, params};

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

/// A migrated file-backed database, so two connections see the same rows
/// (an in-memory database is private per connection, which is exactly what a
/// race test cannot use).
fn fresh_file(dir: &std::path::Path) -> Connection {
    std::fs::create_dir_all(dir).unwrap();
    let path = dir.join("kasir.db");
    let mut file_conn = Connection::open(&path).unwrap();
    {
        let template = migrations::fresh_db();
        let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
        backup
            .run_to_completion(10, std::time::Duration::from_millis(0), None)
            .unwrap();
    }
    migrations::seed_provisioned_baseline(&file_conn);
    file_conn
        .pragma_update(None, "journal_mode", "WAL")
        .unwrap();
    file_conn
        .pragma_update(None, "busy_timeout", "5000")
        .unwrap();
    file_conn
}

/// A pending sale in a file-backed database, and its id.
fn seed_pending_sale(conn: &Connection) -> String {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store(conn).create_sale(&sale).unwrap();
    assert_eq!(sale.status, SaleStatus::Pending);
    sale.id
}

fn stored_status(conn: &Connection, id: &str) -> String {
    conn.query_row("SELECT status FROM sales WHERE id = ?1", params![id], |r| {
        r.get(0)
    })
    .unwrap()
}

// ── C18 / P1.1: the read and the write are one decision ────────────

/// The race the pre-fix code lost, forced rather than hoped for.
///
/// `update_sale_status` used to read the status in autocommit and then issue
/// an unconditional `UPDATE … WHERE id = ?`, so a transition that landed in
/// that window was silently overwritten and the `rows == 0` branch could
/// never fire for a status race. Here connection B stages its own transition
/// under a held `BEGIN IMMEDIATE` write lock, so the window stays open for as
/// long as this test wants: A reads the pre-B status (WAL readers do not
/// block on a writer) and then blocks on the write. B commits, and A's
/// conditional UPDATE is evaluated against the committed row — which is no
/// longer in the state A validated its transition against, so A must report
/// the conflict and B's status must survive.
///
/// Against the pre-fix statement this test returns `Ok` and the row ends up
/// `active`, silently discarding B's transition.
#[test]
fn a_transition_that_lost_the_race_reports_the_conflict() {
    // The interleaving this test needs is: A reads the status, B commits a
    // move, A writes. A runs on the main thread, so its read lands as soon as
    // B announces its lock; a spawned A could be descheduled past B's commit,
    // which would let A read `completed` and turn the expected conflict into
    // a plain invalid-transition `Validation`.
    //
    // The loop is a safety net for the residual window (a stop-the-world
    // stall longer than B's beat). It cannot mask the bug it guards: the
    // pre-fix unconditional UPDATE returns `Ok` on the first attempt, which
    // panics immediately rather than retrying.
    for _attempt in 0..8 {
        // Every attempt owns its own guarded directory; the guard deletes it
        // when this iteration's scope ends (on the early return too).
        let scratch = kasirmu_test_support::ScratchDir::new("sale-race");
        let dir = scratch.path();
        let conn = fresh_file(dir);
        let sale_id = seed_pending_sale(&conn);
        let db_path = dir.join("kasir.db");

        // B moves the sale forward and then HOLDS the write lock until A says
        // it is blocked on it — no timer (O-T15).
        //
        // The window used to be a fixed 300 ms sleep. That made the test a bet
        // on wall-clock behaviour it does not control: on a stalled host A's
        // read could land after B's commit (the restage loop was the cover for
        // that), and the sleep was paid in full on every attempt even when the
        // window had already been used.
        //
        // What the test needs is not "300 ms" but three ORDERED events:
        //   1. B has taken the write lock and its uncommitted `completed` is
        //      invisible to readers (`locked` — already the case);
        //   2. A has read `pending` and is now blocked on B's lock, so its
        //      write cannot have landed yet (`a_is_waiting` — new);
        //   3. only then does B commit, releasing the lock A waits on.
        // Step 3 is driven by A's own busy handler, which fires exactly when A
        // has done its read and is waiting for the lock — that is the proof A is
        // INSIDE the check-then-act window, and it replaces the 300 ms guess
        // with a fact. A first attempt that never waits (it read after the
        // commit) restages, as before.
        //
        // A cannot signal mid-call, so the handler signals for it: it runs on
        // A's own thread, inside `update_sale_status`, after the status read and
        // before the UPDATE. Running A on the *main* thread is what keeps the
        // read ahead of B's commit.
        static A_IS_WAITING: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        A_IS_WAITING.store(false, std::sync::atomic::Ordering::SeqCst);

        // A's busy handler is a plain `fn` — rusqlite takes a function POINTER,
        // so it cannot capture the sender — so it signals through this mailbox.
        static A_WAITING_TX: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>> =
            std::sync::Mutex::new(None);
        fn note_a_is_waiting(_attempts: i32) -> bool {
            if !A_IS_WAITING.swap(true, std::sync::atomic::Ordering::SeqCst)
                && let Some(tx) = A_WAITING_TX.lock().unwrap().as_ref()
            {
                let _ = tx.send(());
            }
            true
        }

        let (locked_tx, locked_rx) = std::sync::mpsc::channel();
        let (a_waiting_tx, a_waiting_rx) = std::sync::mpsc::channel();
        let mover = {
            let db_path = db_path.clone();
            let sale_id = sale_id.clone();
            std::thread::spawn(move || {
                let mut conn_b = Connection::open(&db_path).unwrap();
                conn_b.pragma_update(None, "busy_timeout", "5000").unwrap();
                let tx = conn_b
                    .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                    .unwrap();
                tx.execute(
                    "UPDATE sales SET status = 'completed', version = version + 1 WHERE id = ?1",
                    params![sale_id],
                )
                .unwrap();
                locked_tx.send(()).unwrap();
                // Block until A's busy handler reports it is waiting on this
                // lock. Bounded (5 s, matching A's own busy_timeout) so a bug
                // that makes A never wait FAILS here rather than hanging.
                let a_waited = a_waiting_rx
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .is_ok();
                // Release anyway: if A never waited, its call has already
                // finished and the outcome is classified below (a `Validation`
                // restages, a `Conflict` cannot happen without a real wait).
                tx.commit().unwrap();
                a_waited
            })
        };
        locked_rx.recv().unwrap();

        // A is the caller that observed `pending` and is mid-transition.
        //
        // The busy handler is a plain `fn` (rusqlite's `busy_handler` takes a
        // function POINTER, so a closure cannot capture the sender). It reports
        // through a `static` mailbox, `A_WAITING_TX`, which is only read here on
        // the connection A owns: the static cannot race because the test binds
        // one connection's events at a time.
        let mut conn_a = Connection::open(&db_path).unwrap();
        conn_a.pragma_update(None, "busy_timeout", "5000").unwrap();
        A_WAITING_TX.lock().unwrap().replace(a_waiting_tx);
        conn_a.busy_handler(Some(note_a_is_waiting)).unwrap();
        let outcome = Store::new(&conn_a).update_sale_status(&sale_id, SaleStatus::Active);
        let a_waited = mover.join().unwrap();

        match outcome {
            // The intended interleaving: A read `pending`, B committed, A's
            // compare-and-set matched nothing.
            Err(CoreError::Conflict { .. }) => {
                // A reached its write and found it could not match, so it must
                // have been blocked on B's lock first — the overlap this test
                // exists to force. Without it the "conflict" would be an
                // ordinary "row moved earlier" refusal, not a lost race.
                assert!(
                    a_waited,
                    "the losing transition must have BLOCKED on B's write lock \
                     before reporting Conflict; it never entered the window"
                );
                // The decisive assertion: B's transition is still on disk.
                let after = Connection::open(&db_path).unwrap();
                assert_eq!(
                    stored_status(&after, &sale_id),
                    "completed",
                    "the losing transition overwrote the winner"
                );
                return;
            }
            // A read too late — B had already committed, so there was no race
            // left to lose. Restage.
            Err(CoreError::Validation { .. }) => {}
            // The pre-fix behaviour: the losing transition succeeded and
            // silently discarded the winner's `completed`.
            Ok(sale) => panic!(
                "a transition that lost the race must not succeed, got status {:?}",
                sale.status
            ),
            Err(other) => panic!("unexpected outcome for a lost race: {other:?}"),
        }
    }
    panic!("could not stage the read-before-commit interleaving in 8 attempts");
}

/// The other half of the same guarantee, without threads: a competing
/// transition that has *already committed* must not be overwritten by a call
/// that is still holding the status it saw before it. The row is moved on a
/// second connection, and the caller's transition is then refused — the
/// write never lands.
///
/// This is the deterministic companion to the staged race above: that one
/// pins the conflict branch (the row moved mid-flight), this one pins the
/// no-overwrite property for the committed case.
#[test]
fn a_committed_competing_transition_is_not_overwritten() {
    // The guard owns the directory and deletes it on drop.
    let scratch = kasirmu_test_support::ScratchDir::new("sale-cas");
    let dir = scratch.path();
    let conn = fresh_file(dir);
    let sale_id = seed_pending_sale(&conn);

    // A second connection, the shape a second terminal or a sync replay
    // would use, moves the sale forward and commits.
    let other = Connection::open(dir.join("kasir.db")).unwrap();
    other.pragma_update(None, "busy_timeout", "5000").unwrap();
    Store::new(&other)
        .update_sale_status(&sale_id, SaleStatus::Active)
        .expect("the first transition must win");
    assert_eq!(stored_status(&other, &sale_id), "active");

    // The caller that still believes the sale is pending must not move it
    // back to active; the state machine refuses, and nothing is written.
    let before: i64 = other
        .query_row(
            "SELECT version FROM sales WHERE id = ?1",
            params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    let err = store(&conn)
        .update_sale_status(&sale_id, SaleStatus::Active)
        .expect_err("a sale that already moved must not be transitioned again");
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "the state machine guard must refuse the repeat, got: {err:?}"
    );

    let after: i64 = other
        .query_row(
            "SELECT version FROM sales WHERE id = ?1",
            params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(after, before, "the refused call still bumped the version");
    assert_eq!(stored_status(&other, &sale_id), "active");
}

// -- a sale header that cannot be read must not map to a plausible default --

/// `row_to_sale_header` read `version` through `.unwrap_or(1)`. The column is
/// `version INTEGER NOT NULL DEFAULT 1`, so the default comes from the SCHEMA and
/// the `unwrap_or` only ever fired on a real read error. That matters more here
/// than elsewhere: `version` is the optimistic-concurrency token the compare-and-
/// set updates key on, so a swallowed failure would have handed the caller a
/// fabricated `version: 1` -- a CAS that either silently matches the wrong row
/// state or refuses a correct write, on money-bearing records.
///
/// The pin projects a sale row supplying every other column and omitting
/// `version`, so the only thing that can fail is the swallowed read.
#[test]
fn a_sale_row_that_cannot_be_read_does_not_default_its_version() {
    let conn = migrations::fresh_db();
    let mut stmt = conn
        .prepare(
            "SELECT 'sale-x' AS id, 100 AS total_minor, 'USD' AS currency, \
                    1 AS line_count, 'pending' AS status, \
                    '2026-01-01' AS created_at, '2026-01-01' AS updated_at, \
                    NULL AS payment_method, NULL AS tendered_minor, \
                    0 AS discount_percent, NULL AS discount_label, NULL AS user_id, \
                    100 AS subtotal_minor, 0 AS tax_total_minor, NULL AS customer_id, \
                    'USD' AS base_currency, 100 AS base_total_minor, \
                    1000000 AS tender_rate_millionths, 0 AS tip_minor, \
                    0 AS service_charge_minor",
        )
        .unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    let err = Store::row_to_sale_header(row).expect_err("a missing version must not default to 1");
    assert!(
        matches!(err, rusqlite::Error::InvalidColumnName(_)),
        "expected the missing column to be named, got {err:?}"
    );
}

// ── the tenant a caller resolved is not flattened at the write ──────────

/// A pending sale written under one specific tenant, and its id.
fn seed_pending_sale_in(conn: &Connection, tenant_id: &str) -> String {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store(conn)
        .create_sale_for_tenant(&sale, tenant_id, SaleOrigin::Legacy)
        .unwrap();
    sale.id
}

/// A sale written under one tenant is not readable by another — and its line
/// rows do not ride along on a header that happens to match.
///
/// The SQLite arm of the kasirmu-api sales routes resolves `tenant_id` from
/// the token claim — the same value the idempotency slot at
/// `crates/kasirmu-api/src/routes/sales.rs` is scoped by — and hands it to
/// `create_sale` / `get_sale`, neither of which carried a tenant parameter.
/// Every sale therefore landed in `sales.tenant_id = 'default'` (the literal
/// the INSERT bound) and every read answered `WHERE id = ?` with no tenant
/// predicate, so one tenant read another's sale by id. The `_for_tenant`
/// doors bind and filter the tenant; this pin holds both halves.
#[test]
fn a_sale_written_for_one_tenant_is_invisible_to_another() {
    let conn = migrations::fresh_db();
    let sale_id = seed_pending_sale_in(&conn, "org-a");

    let read = store(&conn)
        .get_sale_for_tenant("org-b", &sale_id)
        .expect("another tenant's read is a miss, not an error");
    assert!(
        read.is_none(),
        "another tenant's id must resolve to None, not to org-a's sale"
    );

    let mine = store(&conn)
        .get_sale_for_tenant("org-a", &sale_id)
        .expect("the owning tenant's read succeeds")
        .expect("the owning tenant must find its own sale");
    assert_eq!(mine.id, sale_id);
    assert_eq!(mine.lines.len(), 1, "the sale's lines come with it");
}

/// A tenant that cannot read another tenant's sale cannot transition it
/// either.
///
/// The compare-and-set must carry the same tenant predicate its read does,
/// or the write authorises exactly the cross-tenant transition the read
/// refused. Before the fix the SQLite `update_sale_status` resolved
/// `WHERE id = ?1` and updated the row whatever tenant the caller held, so
/// the tenant that got `NotFound` on the read got `Ok` on the write.
#[test]
fn a_sale_written_for_one_tenant_cannot_be_transitioned_by_another() {
    let conn = migrations::fresh_db();
    let sale_id = seed_pending_sale_in(&conn, "org-a");

    let err = store(&conn)
        .update_sale_status_for_tenant("org-b", &sale_id, SaleStatus::Active)
        .expect_err("another tenant must not be able to transition this sale");
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "expected NotFound for another tenant's sale, got {err:?}"
    );
    assert_eq!(
        stored_status(&conn, &sale_id),
        "pending",
        "the refused transition left the row alone"
    );

    let updated = store(&conn)
        .update_sale_status_for_tenant("org-a", &sale_id, SaleStatus::Active)
        .expect("the owning tenant's transition still lands");
    assert_eq!(updated.status, SaleStatus::Active);
}

/// The write binds the tenant on the sale header AND on every line row.
///
/// Both columns are real (`20260814_sales_tenant.sql`,
/// `20260814_sale_lines_tenant.sql`) and both were filled with `'default'`:
/// the header by a literal in the INSERT, the lines by the column default
/// because the INSERT never named the column. A tenant-filtered read of
/// `sale_lines` — which `20260910_memo_child_tenant_id.sql` records as the
/// repo-wide reason the column exists at all ("isolation that rests on every
/// read joining back to the parent is not isolation") — therefore saw none
/// of a non-default tenant's lines, so the rows the tenant DID own were
/// indistinguishable from another tenant's.
#[test]
fn a_sale_created_for_a_tenant_stores_that_tenant_on_the_header_and_every_line() {
    let conn = migrations::fresh_db();
    let sale_id = seed_pending_sale_in(&conn, "org-a");

    let header: String = conn
        .query_row(
            "SELECT tenant_id FROM sales WHERE id = ?1",
            params![sale_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        header, "org-a",
        "the header carries the tenant it was written for"
    );

    let line_tenants: Vec<String> = {
        let mut stmt = conn
            .prepare("SELECT tenant_id FROM sale_lines WHERE sale_id = ?1 ORDER BY line_position")
            .unwrap();
        let rows = stmt
            .query_map(params![sale_id], |r| r.get::<_, String>(0))
            .unwrap();
        rows.map(|r| r.unwrap()).collect()
    };
    assert_eq!(
        line_tenants,
        vec!["org-a"],
        "every line row carries the sale's tenant, not the column default"
    );
}

/// CUR-02 trust boundary: the tender-currency triple (`base_currency`,
/// `base_total_minor`, `tender_rate_millionths`) is caller-supplied, and before
/// 2026-12-23 the door wrote it verbatim — a sale could record a base total
/// that disagrees with its own rate, and base-currency reporting reads that
/// column. The three fields are all-or-nothing and must agree.
#[test]
fn a_sale_cannot_record_a_base_total_its_own_rate_does_not_produce() {
    let conn = migrations::fresh_db();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.base_currency = Some("EUR".into());
    sale.tender_rate_millionths = Some(1_000_000); // 1 EUR = 1 USD
    sale.base_total_minor = Some(1); // 700 minor is what the rate produces

    let err = store(&conn)
        .create_sale(&sale)
        .expect_err("an inconsistent base total must not reach the sales row");
    let message = format!("{err:?}");
    assert!(
        message.contains("base_total_minor") && message.contains("700"),
        "the refusal must name the field and the expected amount: got {message}"
    );
}

/// The other side of the gate: a COMPLETE triple whose currencies have
/// different exponents is accepted when it is coherent. USD base (exp 2) against
/// an IDR sale (exp 0) is a 10^2 gap — the check must apply it, or every real
/// USD-base / IDR-sale row would be refused.
#[test]
fn a_cross_exponent_conversion_is_accepted_when_it_agrees_with_its_rate() {
    let conn = migrations::fresh_db();
    let idr: Currency = "IDR".parse().unwrap();
    let mut cart = Cart::new(idr);
    cart.add_line(CartLine::new(
        Sku::new("COFFEE"),
        1,
        Money {
            minor_units: 112_000,
            currency: idr,
        },
    ))
    .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.base_currency = Some("USD".into());
    sale.tender_rate_millionths = Some(16_000_000_000); // 1 USD = 16 000 IDR
    sale.base_total_minor = Some(700); // USD 7.00 → IDR 112 000
    store(&conn)
        .create_sale(&sale)
        .expect("a coherent cross-exponent conversion must be accepted");
}

/// TENDER-CONVERSION-PARTIAL-01: `base_currency`, `base_total_minor` and
/// `tender_rate_millionths` describe ONE conversion. The consistency gate used to
/// treat an INCOMPLETE set as "no conversion" (`let (Some, Some, Some) = ... else
/// return Ok(())`), so a caller could ship a base total without the rate that
/// proves it. `sales_lifecycle.rs` awards loyalty points from
/// `base_total_minor` when it is positive, so an unproven base total mints
/// redeemable balance — repeated at 100% of each sale, that is a discount channel.
#[test]
fn a_partial_tender_conversion_triple_is_refused() {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let usd: crate::Currency = "USD".parse().unwrap();
    let sale = crate::Sale {
        id: "sale-partial".into(),
        status: crate::SaleStatus::Pending,
        total: crate::Money {
            minor_units: 1000,
            currency: usd,
        },
        currency: usd,
        line_count: 1,
        payment_method: Some("cash".into()),
        tendered_minor: Some(1000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: crate::Money {
            minor_units: 1000,
            currency: usd,
        },
        tax_total: crate::Money {
            minor_units: 0,
            currency: usd,
        },
        customer_id: None,
        base_currency: Some("USD".into()),
        base_total_minor: Some(i64::MAX - 1),
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![],
    };
    let err = foundation::sales::validate_tender_currency_metadata(&sale)
        .expect_err("a base total without its rate must not be accepted");
    assert!(
        err.to_string().contains("all three"),
        "the refusal must name the incomplete triple, got: {err}"
    );
}

/// A paginated read must be DETERMINISTIC when the sort key ties.
///
/// `list_sales_for_customer` pages with `LIMIT/OFFSET` ordered by
/// `created_at DESC` alone. Two sales written in the same millisecond — a bulk
/// import, a seeded demo tenant, a retried checkout — tie on that key, and
/// SQLite is then free to return them in any physical order. Between two page
/// reads that order can differ, so the same sale can appear on page 1 AND
/// page 2 while another never appears at all: the history view skips rows.
///
/// The fix is a total order (`created_at DESC, id DESC`), which makes every
/// page boundary land in the same place twice in a row. This test forces the
/// tie and walks both pages.
#[test]
fn customer_history_pages_are_stable_when_created_at_ties() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let customer = store
        .create_customer("Tied Pages", None, None, None)
        .unwrap();

    let mut ids = Vec::new();
    for sku in ["COFFEE", "TEA", "CAKE"] {
        let mut cart = Cart::new(usd());
        cart.add_line(CartLine::new(Sku::new(sku), 1, price(100)))
            .unwrap();
        let mut sale = Sale::from_cart(&cart).unwrap();
        sale.customer_id = Some(customer.id.clone());
        store.create_sale(&sale).unwrap();
        ids.push(sale.id);
    }
    // One identical timestamp for all three, which is the whole subject, and
    // ids whose sort order is the OPPOSITE of insertion order, so a physical
    // scan and a `id DESC` tiebreak cannot coincidentally agree.
    // Renaming a sale id trips the sale_lines FK, so the renames run with the
    // pragma off — this test is about ordering, not referential integrity.
    conn.pragma_update(None, "foreign_keys", "OFF").unwrap();
    for (id, sale_id) in ["s-zzz", "s-mmm", "s-aaa"].iter().zip(ids.iter()) {
        conn.execute(
            "UPDATE sales SET created_at = '2026-12-24T00:00:00.000Z', id = ?1 WHERE id = ?2",
            params![id, sale_id],
        )
        .unwrap();
    }
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    let ids: Vec<String> = ["s-zzz", "s-mmm", "s-aaa"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

    let (page1, total) = store.list_sales_for_customer(&customer.id, 2, 0).unwrap();
    let (page2, total2) = store.list_sales_for_customer(&customer.id, 2, 2).unwrap();
    assert_eq!(total, 3);
    assert_eq!(total2, 3);

    let seen: Vec<&str> = page1
        .iter()
        .chain(page2.iter())
        .map(|s| s.id.as_str())
        .collect();
    let mut sorted_seen = seen.clone();
    sorted_seen.sort_unstable();
    let mut expected: Vec<&str> = ids.iter().map(std::string::String::as_str).collect();
    expected.sort_unstable();
    assert_eq!(
        sorted_seen, expected,
        "every sale must appear exactly once across the two pages"
    );

    let mut id_desc = ids.clone();
    id_desc.sort();
    id_desc.reverse();
    assert_eq!(
        seen,
        id_desc
            .iter()
            .map(std::string::String::as_str)
            .collect::<Vec<_>>(),
        "ties must be broken by id descending, so the order is a total one"
    );
}

/// CLI-SALE-TRANSITION-SPELLING-02: a refused transition must name the
/// statuses in the stored spelling (`pending`, `completed`) that the list and
/// export print, not the enum's Debug spelling (`Pending`, `Completed`) the
/// engine happened to format. The state machine's validation message is user
/// visible (CLI stderr, API 422 body), and it disagreed with every read lane.
#[test]
fn invalid_transition_message_uses_the_stored_status_spelling() {
    let conn = migrations::fresh_db();
    let sale_id = seed_pending_sale(&conn);

    let err = store(&conn)
        .update_sale_status(&sale_id, SaleStatus::Completed)
        .expect_err("pending -> completed is not a legal transition");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "status",
                ..
            }
        ),
        "expected a status validation error, got {err:?}"
    );
    let msg = err.to_string();
    assert!(
        msg.contains("from pending to completed"),
        "the message must use the stored spelling, got: {msg}"
    );
    assert!(
        !msg.contains("Pending") && !msg.contains("Completed"),
        "the Debug spelling must not leak into the message, got: {msg}"
    );
}

/// A negative `unit_price` under a positive `line_total` is not a discount:
/// no till can charge it, yet `validate_sale_money` sign-checked qty,
/// line_total and tax_amount while `validate_sale_charges` only capped
/// unit_price at the +/- ceiling — so the import door (`create_sale` /
/// `create_sale_in_tx`) stored the negative price verbatim for receipts and
/// per-unit reports to read back. The CLI kasirpkg arm grew its own guard;
/// the durable refusal belongs in the shared core validation every door
/// passes. A zero unit price (a comped item) stays legal.
#[test]
fn create_sale_refuses_a_negative_unit_price_and_stores_nothing() {
    let conn = migrations::fresh_db();
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, price(350)))
        .unwrap();
    let mut sale = Sale::from_cart(&cart).unwrap();
    sale.lines[0].unit_price = price(-100);
    assert!(sale.lines[0].line_total.minor_units > 0);

    let err = store(&conn)
        .create_sale(&sale)
        .expect_err("a negative unit price must be refused");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "unit_price",
                ..
            }
        ),
        "expected a unit_price validation error, got {err:?}"
    );
    let stored: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, 0, "the refused sale must not be stored");

    // The settlement doors call only `validate_sale_charges`, so the guard
    // must live where they pass too, not only behind `create_sale`.
    let err = crate::validate_sale_charges(&sale)
        .expect_err("the shared charge validation must refuse it too");
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "unit_price",
                ..
            }
        ),
        "expected a unit_price validation error, got {err:?}"
    );

    sale.lines[0].unit_price = price(0);
    store(&conn)
        .create_sale(&sale)
        .expect("a zero unit price is a comped item and stays legal");
}

// ── ADR-89 origin-gated capture (create_sale_for_tenant) ────────

fn webhook_event_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap()
}

fn pending_sale(sku: &str) -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new(sku), 1, price(1000)))
        .unwrap();
    Sale::from_cart(&cart).unwrap()
}

/// The API door is an originator: it captures sale.completed inside
/// the insert transaction, carrying the stored status string.
#[test]
fn api_origin_create_sale_for_tenant_captures_sale_completed() {
    let conn = migrations::fresh_db();
    let sale = pending_sale("WH-API-ORIGIN");
    store(&conn)
        .create_sale_for_tenant(&sale, "org-a", SaleOrigin::Api)
        .unwrap();
    assert_eq!(webhook_event_count(&conn), 1);
    let (event_type, entity_id, body): (String, String, String) = conn
        .query_row(
            "SELECT type, entity_id, body FROM webhook_events",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(event_type, "sale.completed");
    assert_eq!(entity_id, sale.id);
    let v: serde_json::Value = serde_json::from_str(&body).unwrap();
    assert_eq!(v["data"]["status"], sale.status.as_stored_str());
}

/// Legacy origin, the create_sale wrapper, and the import door
/// (create_sale_in_tx) capture nothing: no capturing default exists.
#[test]
fn legacy_wrapper_and_import_doors_capture_nothing() {
    let conn = migrations::fresh_db();
    let s = store(&conn);
    s.create_sale_for_tenant(&pending_sale("WH-LEGACY"), "org-a", SaleOrigin::Legacy)
        .unwrap();
    s.create_sale(&pending_sale("WH-WRAPPER")).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    s.create_sale_in_tx(&tx, &pending_sale("WH-IMPORT"))
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(webhook_event_count(&conn), 0);
}
