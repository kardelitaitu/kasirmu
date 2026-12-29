//! Tests for the fiscal/numbering module (slice 5).

use super::*;
use crate::db::Store;
use crate::migrations;

/// The caller owns the connection, so this no longer `Box::leak`s a
/// database per test to manufacture a `'static` (O-T03).
fn store(db: &rusqlite::Connection) -> Store<'_> {
    Store::new(db)
}

const NOW: &str = "2026-09-26T10:15:00.000Z";

fn seed_entity(store: &Store<'_>, entity: &str) {
    store
        .conn
        .execute(
            "INSERT INTO legal_entities (id, tenant_id, name, legal_name,
                    registration_number, tax_id, status, country_code, locale,
                    timezone, currency, created_at, updated_at)
             VALUES (?1, 'default', ?1, '', '', '', 'active', 'ID', '', '', '',
                     '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
            params![entity],
        )
        .unwrap();
}

fn seed_series(store: &Store<'_>, entity: &str) {
    store
        .upsert_document_number_sequence(entity, "receipt", "INV/", ResetPeriod::Monthly, 4, NOW)
        .unwrap();
}

fn seed_location(store: &Store<'_>, location_id: &str, entity: &str) {
    store
        .conn
        .execute(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, locale,
                                    is_primary, legal_entity_id, created_at, updated_at)
             VALUES (?1, ?1, '', '', 'IDR', 'UTC', '', 0, ?2,
                     '2026-09-01T00:00:00.000Z', '2026-09-01T00:00:00.000Z')",
            params![location_id, entity],
        )
        .unwrap();
}

fn seed_sale(store: &Store<'_>, sale_id: &str) {
    store
        .conn
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at)
             VALUES (?1, 1000, 'IDR', 1, 'pending', '2026-09-26T10:00:00.000Z', '2026-09-26T10:00:00.000Z')",
            params![sale_id],
        )
        .unwrap();
}

/// Entity + monthly series + linked location + a sale at that location —
/// the common claim fixture.
fn seed_claim_fixture(store: &Store<'_>, entity: &str, location_id: &str, sale_id: &str) {
    seed_entity(store, entity);
    seed_series(store, entity);
    seed_location(store, location_id, entity);
    seed_sale(store, sale_id);
}

/// Manually open a write transaction and hand its handle to the claim.
fn tx_of<'a>(store: &Store<'a>) -> rusqlite::Transaction<'a> {
    store.conn.unchecked_transaction().unwrap()
}

fn stamped_number(store: &Store<'_>, sale_id: &str) -> Option<String> {
    store
        .conn
        .query_row(
            "SELECT statutory_number FROM sales WHERE id = ?1",
            params![sale_id],
            |row| row.get(0),
        )
        .unwrap()
}

// ── scheme CRUD ──────────────────────────────────────────────────────

#[test]
fn fiscal_scheme_crud_round_trips() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    store
        .conn
        .execute(
            "INSERT INTO fiscal_schemes (id, tenant_id, legal_entity_id, scheme_code, name,
                    parameters, is_active, created_at, updated_at)
             VALUES ('sch-1', 'default', 'ent-1', 'id-faktur-pajak', 'Faktur Pajak',
                     '{\"rate_bps\":1100}', 1, ?1, ?1)",
            params![NOW],
        )
        .unwrap();
    let count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM fiscal_schemes WHERE legal_entity_id = 'ent-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
}

// ── sequence configuration ──────────────────────────────────────────

#[test]
fn upsert_keeps_the_counter_when_policy_is_rewritten() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");
    let tx = tx_of(&store);
    store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    // Policy tweak: new padding, same entity/kind. The counter must survive —
    // a policy change must never reissue numbers already spent.
    store
        .upsert_document_number_sequence("ent-1", "receipt", "INV/", ResetPeriod::Monthly, 6, NOW)
        .unwrap();
    let series = store
        .document_number_sequence("ent-1", "receipt")
        .unwrap()
        .unwrap();
    assert_eq!(series.current_value, 1);
    assert_eq!(series.padding, 6);
}

#[test]
fn upsert_rejects_negative_padding() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    let err = store
        .upsert_document_number_sequence("ent-x", "receipt", "", ResetPeriod::Never, -1, NOW)
        .unwrap_err();
    assert!(
        matches!(
            err,
            CoreError::Validation {
                field: "padding",
                ..
            }
        ),
        "got {err:?}"
    );
}

// ── the claim ────────────────────────────────────────────────────────

#[test]
fn claim_stamps_the_sale_and_returns_the_number() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");
    let tx = tx_of(&store);
    let number = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    assert_eq!(number.as_deref(), Some("INV/2026-09/0001"));
    assert_eq!(
        stamped_number(&store, "sale-1").as_deref(),
        Some("INV/2026-09/0001")
    );
}

#[test]
fn sequential_claims_within_one_transaction_draw_distinct_numbers() {
    // The supervisor's note-2 sibling: two sales in the SAME transaction
    // window draw DISTINCT numbers. Both claims run on ONE transaction
    // handle — this is the in-tx property, not a two-transaction sequence.
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");
    seed_sale(&store, "sale-2");
    let tx = tx_of(&store);
    let n1 = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    let n2 = store
        .claim_statutory_number_for_sale(&tx, "sale-2", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    assert_ne!(n1, n2);
    assert_eq!(n1.as_deref(), Some("INV/2026-09/0001"));
    assert_eq!(n2.as_deref(), Some("INV/2026-09/0002"));
}

#[test]
fn period_rollover_restarts_at_one() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");
    let tx = tx_of(&store);
    store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    // Next month: the bucket changes, the counter restarts at 1.
    let october = "2026-10-01T09:00:00.000Z";
    seed_sale(&store, "sale-2");
    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-2", "loc-1", "receipt", october)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n.as_deref(), Some("INV/2026-10/0001"));
}

#[test]
fn unconfigured_entity_stamps_nothing() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    // Entity exists but has NO series: the claim is a no-op, the sale is
    // untouched — an unconfigured deployment keeps today's behavior.
    seed_entity(&store, "ent-1");
    seed_location(&store, "loc-1", "ent-1");
    seed_sale(&store, "sale-1");
    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n, None);
    assert_eq!(stamped_number(&store, "sale-1"), None);
}

#[test]
fn unknown_location_stamps_nothing() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-x", "no-such-loc", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n, None);
}

// ── THE KILLER TEST: rollback consumes nothing ──────────────────────

#[test]
fn rollback_of_the_sale_transaction_consumes_no_number() {
    // A failed checkout rolls its transaction back; the claim was made
    // inside that same transaction, so the counter must be untouched and
    // the next successful sale gets the number the failed one "used".
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-fail");

    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-fail", "loc-1", "receipt", NOW)
        .unwrap();
    assert_eq!(n.as_deref(), Some("INV/2026-09/0001"));
    drop(tx); // ROLLBACK — the sale fails after the claim

    let series = store
        .document_number_sequence("ent-1", "receipt")
        .unwrap()
        .unwrap();
    assert_eq!(series.current_value, 0, "rollback must restore the counter");

    // The next successful sale gets 0001 — no gap.
    seed_sale(&store, "sale-ok");
    let tx = tx_of(&store);
    let n2 = store
        .claim_statutory_number_for_sale(&tx, "sale-ok", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n2.as_deref(), Some("INV/2026-09/0001"));
}

#[test]
fn never_reset_series_carry_no_bucket_segment() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    store
        .upsert_document_number_sequence("ent-1", "invoice", "F/", ResetPeriod::Never, 0, NOW)
        .unwrap();
    seed_location(&store, "loc-1", "ent-1");
    seed_sale(&store, "sale-1");
    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "invoice", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n.as_deref(), Some("F/1"));
}

#[test]
fn reset_period_rejects_unknown_keywords() {
    let err = ResetPeriod::parse("weekly");
    assert!(matches!(err, Err(CoreError::Validation { .. })));
}

// ── management readers (W5-A — the D44 gap) ─────────────────────────

fn seed_scheme(store: &Store<'_>, id: &str, entity: &str, code: &str, active: i64) {
    store
        .conn
        .execute(
            "INSERT INTO fiscal_schemes (id, tenant_id, legal_entity_id, scheme_code, name,
                    parameters, is_active, created_at, updated_at)
             VALUES (?1, 'default', ?2, ?3, ?3, '{}', ?4, ?5, ?5)",
            params![id, entity, code, active, NOW],
        )
        .unwrap();
}

#[test]
fn list_sequences_is_empty_before_configuration() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    assert_eq!(store.list_document_number_sequences().unwrap(), []);
    assert_eq!(store.list_fiscal_schemes().unwrap(), []);
}

#[test]
fn list_sequences_orders_and_reports_the_live_counter() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    store
        .upsert_document_number_sequence("ent-1", "receipt", "INV/", ResetPeriod::Monthly, 4, NOW)
        .unwrap();
    store
        .upsert_document_number_sequence("ent-1", "invoice", "F/", ResetPeriod::Never, 0, NOW)
        .unwrap();
    // Simulate an issued ordinal the way a claim would leave the row.
    store
        .conn
        .execute(
            "UPDATE document_number_sequences SET current_value = 41
             WHERE legal_entity_id = 'ent-1' AND document_kind = 'receipt'",
            [],
        )
        .unwrap();
    let list = store.list_document_number_sequences().unwrap();
    assert_eq!(list.len(), 2);
    // Stable (entity, kind) order: invoice sorts before receipt.
    assert_eq!(list[0].document_kind, "invoice");
    assert_eq!(list[1].document_kind, "receipt");
    // current_value is the LIVE counter (never resets on reconfiguration).
    assert_eq!(list[1].current_value, 41);
    assert_eq!(list[1].prefix, "INV/");
    assert_eq!(list[1].padding, 4);
}

#[test]
fn per_entity_reader_isolates_its_entity() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    seed_entity(&store, "ent-2");
    store
        .upsert_document_number_sequence("ent-1", "receipt", "INV/", ResetPeriod::Never, 0, NOW)
        .unwrap();
    store
        .upsert_document_number_sequence("ent-2", "invoice", "B/", ResetPeriod::Yearly, 2, NOW)
        .unwrap();
    let own = store.document_number_sequences_for_entity("ent-1").unwrap();
    assert_eq!(own.len(), 1);
    assert_eq!(own[0].legal_entity_id, "ent-1");
    assert_eq!(own[0].document_kind, "receipt");
    let all = store.list_document_number_sequences().unwrap();
    assert_eq!(all.len(), 2, "tenant-wide list sees both entities");
}

#[test]
fn fiscal_scheme_reader_reports_active_and_inactive() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    seed_scheme(&store, "sch-1", "ent-1", "id-faktur-pajak", 1);
    seed_scheme(&store, "sch-2", "ent-1", "legacy-e-faktur", 0);
    let schemes = store.list_fiscal_schemes().unwrap();
    // The overview shows the FULL configuration surface — inactive schemes
    // included; consumers filter by is_active per their contract.
    assert_eq!(schemes.len(), 2);
    assert_eq!(schemes[0].scheme_code, "id-faktur-pajak");
    assert!(schemes[0].is_active);
    assert_eq!(schemes[1].scheme_code, "legacy-e-faktur");
    assert!(!schemes[1].is_active);
    assert_eq!(schemes[0].legal_entity_id, "ent-1");
}

/// The kinds a series exists for, read straight from the column — deliberately
/// not through a Store reader, so a test about what reached the database cannot
/// be satisfied by a reader that normalises on the way out.
fn stored_kinds(store: &Store<'_>, entity: &str) -> Vec<String> {
    let mut stmt = store
        .conn
        .prepare(
            "SELECT document_kind FROM document_number_sequences
             WHERE legal_entity_id = ?1 ORDER BY document_kind",
        )
        .unwrap();
    stmt.query_map(params![entity], |row| row.get::<_, String>(0))
        .unwrap()
        .map(|row| row.unwrap())
        .collect()
}

#[test]
fn an_unknown_document_kind_is_rejected_instead_of_opening_a_series() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-typo");
    let err = store
        .upsert_document_number_sequence("ent-typo", "reciept", "", ResetPeriod::Never, 0, NOW)
        .unwrap_err();
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "document_kind"),
        other => panic!("expected a typed document_kind rejection, got {other:?}"),
    }
    // The whole point: a typo must not leave a row behind whose counter starts
    // at zero, because that row would then silently issue numbers too.
    assert_eq!(
        stored_kinds(&store, "ent-typo"),
        [] as [std::string::String; 0]
    );
    // A bad kind on the READ side is refused rather than reported as
    // "unconfigured", so None keeps exactly one meaning for the UI.
    assert!(
        store
            .document_number_sequence("ent-typo", "reciept")
            .is_err()
    );
}

#[test]
fn a_capitalised_kind_normalises_instead_of_becoming_a_parallel_series() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-case");
    store
        .upsert_document_number_sequence("ent-case", "RECEIPT", "NO.", ResetPeriod::Never, 4, NOW)
        .unwrap();
    // UNIQUE compares exact strings, so without normalising this would leave
    // two rows for one logical series — each with its own counter.
    assert_eq!(
        stored_kinds(&store, "ent-case"),
        vec!["receipt".to_string()]
    );
    let got = store
        .document_number_sequence("ent-case", "receipt")
        .unwrap()
        .expect("the canonical read must find what the capitalised write stored");
    assert_eq!(got.padding, 4);
}

#[test]
fn the_schema_refuses_a_kind_that_bypasses_core_validation() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-db");
    let err = store
        .conn
        .execute(
            "INSERT INTO document_number_sequences
                 (id, tenant_id, legal_entity_id, document_kind, prefix,
                  current_value, reset_period, period_key, padding, created_at, updated_at)
             VALUES ('kind-db', 'default', 'ent-db', 'credit-note', '', 0,
                     'never', '', 0, ?1, ?1)",
            params![NOW],
        )
        .unwrap_err();
    assert!(
        err.to_string().contains("CHECK"),
        "expected the 20260928 CHECK to refuse the row, got {err}"
    );
}

// ── the statutory claim under real concurrency ───────────────────────

/// Two claims racing on two connections must never observe the same ordinal.
///
/// The invariant is statutory: a document number identifies one document, so
/// a reused ordinal is a legal defect, not a UI glitch. Both production
/// callers run the claim inside an IMMEDIATE transaction
/// (`sales_checkout.rs` / `sales_lifecycle.rs`), so the race is opened here
/// exactly the way production opens it — a file DB, because two connections
/// must see the same rows (an in-memory DB is private per connection).
#[test]
fn concurrent_claims_never_issue_the_same_number() {
    use rusqlite::{Connection, Transaction, TransactionBehavior};

    // The guard owns the directory and deletes it on drop; keep it alive for
    // the whole test, including the spawned claimers that read the file.
    let scratch = kasirmu_test_support::ScratchDir::new("fiscal-race");
    let dir = scratch.path();
    let db_path = dir.join("test.db");

    {
        let mut file_conn = Connection::open(&db_path).unwrap();
        {
            let template = migrations::fresh_db();
            let backup = rusqlite::backup::Backup::new(&template, &mut file_conn).unwrap();
            backup
                .run_to_completion(10, std::time::Duration::from_millis(0), None)
                .unwrap();
        }
        let store = Store::new(&file_conn);
        seed_claim_fixture(&store, "ent-race", "loc-race", "sale-a");
        seed_sale(&store, "sale-b");
    }

    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let spawn = |sale: &'static str| {
        let db_path = db_path.clone();
        let barrier = std::sync::Arc::clone(&barrier);
        std::thread::spawn(move || {
            let conn = Connection::open(&db_path).unwrap();
            conn.pragma_update(None, "busy_timeout", "5000").unwrap();
            let store = Store::new(&conn);
            barrier.wait();
            let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).unwrap();
            let claimed = store
                .claim_statutory_number_for_sale(&tx, sale, "loc-race", "receipt", NOW)
                .unwrap();
            tx.commit().unwrap();
            claimed.expect("a configured series must issue a number")
        })
    };
    let a = spawn("sale-a");
    let b = spawn("sale-b");
    let mut got = vec![a.join().unwrap(), b.join().unwrap()];
    got.sort();
    assert_eq!(
        got,
        vec![
            "INV/2026-09/0001".to_string(),
            "INV/2026-09/0002".to_string()
        ],
        "two concurrent claims must draw DISTINCT sequential ordinals, got {got:?}"
    );

    // And the counter itself must have advanced exactly twice.
    let conn = Connection::open(&db_path).unwrap();
    let counter: i64 = conn
        .query_row(
            "SELECT current_value FROM document_number_sequences
             WHERE legal_entity_id = 'ent-race' AND document_kind = 'receipt'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(counter, 2, "the series must have advanced once per claim");

    drop(conn);
}

// ── issue_tax_invoice_for_sale & sale_statutory_number ───────────────

#[test]
fn sale_statutory_number_reads_stamped_number() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-read", "loc-read", "sale-read");

    // Initially none
    assert_eq!(store.sale_statutory_number("sale-read").unwrap(), None);

    // After claim
    let tx = tx_of(&store);
    store
        .claim_statutory_number_for_sale(&tx, "sale-read", "loc-read", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    assert_eq!(
        store.sale_statutory_number("sale-read").unwrap().as_deref(),
        Some("INV/2026-09/0001")
    );
}

#[test]
fn issue_tax_invoice_for_sale_claims_number_and_is_idempotent() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-inv");
    seed_location(&store, "loc-inv", "ent-inv");
    seed_sale(&store, "sale-inv-1");

    store
        .upsert_document_number_sequence(
            "ent-inv",
            "invoice",
            "TAX-INV/",
            ResetPeriod::Never,
            5,
            NOW,
        )
        .unwrap();

    // 1. Issue invoice for sale-inv-1
    let inv1 = store
        .issue_tax_invoice_for_sale("sale-inv-1", "loc-inv", NOW)
        .unwrap();
    assert_eq!(inv1, "TAX-INV/00001");
    assert_eq!(
        store
            .sale_statutory_number("sale-inv-1")
            .unwrap()
            .as_deref(),
        Some("TAX-INV/00001")
    );

    // 2. Idempotent re-issue returns the same number without consuming another counter
    let inv1_again = store
        .issue_tax_invoice_for_sale("sale-inv-1", "loc-inv", NOW)
        .unwrap();
    assert_eq!(inv1_again, "TAX-INV/00001");

    let seq = store
        .document_number_sequence("ent-inv", "invoice")
        .unwrap()
        .unwrap();
    assert_eq!(
        seq.current_value, 1,
        "counter must not have advanced for idempotent call"
    );

    // 3. Issue for a second sale advances counter
    seed_sale(&store, "sale-inv-2");
    let inv2 = store
        .issue_tax_invoice_for_sale("sale-inv-2", "loc-inv", NOW)
        .unwrap();
    assert_eq!(inv2, "TAX-INV/00002");
}

#[test]
fn issue_tax_invoice_rejects_voided_sale() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-void");
    seed_location(&store, "loc-void", "ent-void");
    seed_sale(&store, "sale-void");

    store
        .upsert_document_number_sequence("ent-void", "invoice", "TI/", ResetPeriod::Never, 0, NOW)
        .unwrap();

    store
        .conn
        .execute(
            "UPDATE sales SET status = 'voided' WHERE id = 'sale-void'",
            [],
        )
        .unwrap();

    let err = store
        .issue_tax_invoice_for_sale("sale-void", "loc-void", NOW)
        .unwrap_err();
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "sale_status"),
        other => panic!("expected Validation error on sale_status, got {other:?}"),
    }
}

#[test]
fn issue_tax_invoice_rejects_when_sequence_unconfigured() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-unconf");
    seed_location(&store, "loc-unconf", "ent-unconf");
    seed_sale(&store, "sale-unconf");

    // Entity exists, but NO invoice sequence is configured
    let err = store
        .issue_tax_invoice_for_sale("sale-unconf", "loc-unconf", NOW)
        .unwrap_err();
    match err {
        CoreError::Validation { field, .. } => assert_eq!(field, "document_number_sequences"),
        other => panic!("expected Validation on document_number_sequences, got {other:?}"),
    }
}

/// `FISCAL-CLAIM-BURNS-NUMBER-ON-MISSING-SALE-01`. The claim increments
/// `document_number_sequences.current_value` first and stamps
/// `sales.statutory_number` afterwards, without looking at the sale at all. A claim for
/// a sale row that does not exist (a stale id, a rolled-back create, a mistyped id)
/// therefore consumed a statutory ordinal and returned it to a caller that has no
/// document to print it on — a permanent gap in a sequence whose whole purpose is to
/// have none.
#[test]
fn a_claim_for_a_missing_sale_does_not_burn_a_number() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");

    let tx = tx_of(&store);
    let refused = store.claim_statutory_number_for_sale(&tx, "sale-ghost", "loc-1", "receipt", NOW);
    tx.commit().unwrap();

    assert!(
        refused.is_err(),
        "a claim against a sale that does not exist must fail, got {refused:?}"
    );
    let after = store
        .document_number_sequence("ent-1", "receipt")
        .unwrap()
        .unwrap();
    assert_eq!(after.current_value, 0, "no ordinal may have been consumed");

    // The next real claim still gets 0001, not 0002.
    let tx = tx_of(&store);
    let n = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(n.as_deref(), Some("INV/2026-09/0001"));
}

/// `FISCAL-CLAIM-OVERWRITES-STATUTORY-NUMBER-01`. A statutory number is issued once
/// and printed on a document that exists outside the database; re-claiming bumps the
/// counter again and REPLACES the number on the sale, so the printed paper and the row
/// disagree and the intervening ordinal is lost. The second claim must return the
/// number already issued, without touching the counter.
#[test]
fn a_second_claim_returns_the_number_already_issued() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");

    let tx = tx_of(&store);
    let first = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(first.as_deref(), Some("INV/2026-09/0001"));

    let tx = tx_of(&store);
    let second = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();

    assert_eq!(
        second, first,
        "an issued statutory number is immutable; the re-claim must return it"
    );
    assert_eq!(
        stamped_number(&store, "sale-1").as_deref(),
        Some("INV/2026-09/0001")
    );
    let series = store
        .document_number_sequence("ent-1", "receipt")
        .unwrap()
        .unwrap();
    assert_eq!(
        series.current_value, 1,
        "the counter must not advance twice"
    );
}

/// `FISCAL-CLAIM-CROSS-KIND-NUMBER-COLLISION-01`. `sales.statutory_number` holds ONE
/// number, but the claim takes a `document_kind` — and the immutability fix (round 88)
/// made an existing number win unconditionally. So a sale that had been issued a
/// receipt number and was then asked for an INVOICE number received the receipt's
/// number back: the caller believed the invoice was issued, the invoice series never
/// advanced, and `statutory_number` still held the receipt's value. The number and the
/// document it certifies would disagree on every print.
#[test]
fn a_claim_for_a_second_document_kind_does_not_return_the_first_kind_number() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_claim_fixture(&store, "ent-1", "loc-1", "sale-1");
    // A second series for the same entity, with its own prefix.
    store
        .upsert_document_number_sequence("ent-1", "invoice", "FAK/", ResetPeriod::Monthly, 4, NOW)
        .unwrap();

    let tx = tx_of(&store);
    let receipt = store
        .claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "receipt", NOW)
        .unwrap();
    tx.commit().unwrap();
    assert_eq!(receipt.as_deref(), Some("INV/2026-09/0001"));

    let tx = tx_of(&store);
    let as_invoice = store.claim_statutory_number_for_sale(&tx, "sale-1", "loc-1", "invoice", NOW);
    tx.commit().unwrap();

    match &as_invoice {
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(&field[..], "statutory_number");
            assert!(
                message.contains("INV/2026-09/0001"),
                "the refusal must name the number already held, got: {message}"
            );
        }
        other => panic!(
            "a sale that already carries a receipt number must not be handed it back as \
             an invoice number, got {other:?}"
        ),
    }
}

/// A stored fiscal-scheme `is_active` outside {0, 1} must refuse on the
/// list door, never read as active: CHECKed since 20261229, and a
/// tampered/restored 2 / -1 row used to project as `is_active: true`
/// through `list_fiscal_schemes`' `!= 0`, and consumers filter by
/// `is_active` per their own contract.
#[test]
fn non_boolean_fiscal_scheme_is_active_refuses_on_list_door() {
    let store_db = migrations::fresh_db();
    let store = store(&store_db);
    seed_entity(&store, "ent-1");
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    store
        .conn
        .execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2_i64, -1] {
        seed_scheme(
            &store,
            &format!("scheme-{bad}"),
            "ent-1",
            &format!("code-{bad}"),
            bad,
        );
        let err = store.list_fiscal_schemes().unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "is_active"),
            "stored is_active={bad} list must refuse, got {err:?}"
        );
        store
            .conn
            .execute(
                "DELETE FROM fiscal_schemes WHERE id = ?1",
                params![format!("scheme-{bad}")],
            )
            .unwrap();
    }
    store
        .conn
        .execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    // Exact booleans still project, both ways.
    seed_scheme(&store, "scheme-on", "ent-1", "code-on", 1);
    seed_scheme(&store, "scheme-off", "ent-1", "code-off", 0);
    let schemes = store.list_fiscal_schemes().unwrap();
    assert_eq!(schemes.len(), 2);
    assert!(schemes.iter().any(|s| s.id == "scheme-on" && s.is_active));
    assert!(schemes.iter().any(|s| s.id == "scheme-off" && !s.is_active));
}
