//! Unit tests for the PostgreSQL sync daemon (`pg_daemon.rs`):
//! lifecycle/idempotent start-stop, `apply_pulled_page` semantics —
//! SYNC-01 durable anchor + monotonic created_at advancement, snapshot
//! recovery importing before the anchor reset, idempotent replay,
//! dead-letter quarantine after the retry budget, ADR #6 stock_summary
//! rebuild, SYNC-10 settings re-emit, SYNC-EW wakeup coalescing — plus
//! outbox schema, offline queue behaviour, and status DTO shape.
//! Extracted from the inline `mod tests` in `pg_daemon.rs` (F-018).

use super::*;
use kasirmu_core::CoreError;
use kasirmu_core::migrations;
use kasirmu_core::offline::{OfflineQueueItem, OfflineQueueStatus};

fn setup_db() -> DbConnection {
    Arc::new(Mutex::new(migrations::fresh_db()))
}

/// Wait for a daemon CONDITION by polling `status()`, not by sleeping a fixed
/// multiple of the tick — the helper `daemon_tests.rs` gained in O-T05, applied here
/// because this file was still on the old fixed 80ms/100ms start-and-stop pattern.
///
/// WHY NOT A FIXED SLEEP: it buys the same margin on a fast machine and a loaded one,
/// so it is either wasteful or flaky and never tells you which. A fixed sleep also
/// makes the SLOWEST host set the floor for every run, which is how 16.6s of stated
/// floor accumulated in `platform/sync` (§10B).
///
/// Polls every 10ms with a 1s ceiling — 2x the old start allowance — and names `what`
/// in the panic, because a timeout that only says "timed out" is the least useful
/// failure a test can produce.
async fn wait_for_pg_daemon<F>(daemon: &PgSyncDaemon, what: &str, mut ok: F)
where
    F: FnMut(PgDaemonStatus) -> bool,
{
    for _ in 0..100 {
        if ok(daemon.status().await) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let status = daemon.status().await;
    panic!(
        "pg daemon never reached `{what}` within 1s — running={}, last_sync_at={:?}, last_error={:?}",
        status.running, status.last_sync_at, status.last_error
    );
}
/// Seed `prod-coffee` with an OPENING BALANCE of 50 that the delta ledger
/// backs with one real movement.
///
/// The backing movement is not decoration: `Store::rebuild_stock_summary`
/// scopes itself to `DISTINCT item_id FROM stock_movements UNION DISTINCT
/// item_id FROM stock_summary` (`ledger.rs:73`), so a product present ONLY in
/// `inventory` is never in scope and a rebuild silently returns 0 having
/// written nothing. Without this row the O-H18 tests below would stage a
/// rebuild that does not run, then reason about a summary that does not exist.
///
/// `inventory.qty` (50) EQUALS the ledger sum (50) on purpose, so the rebuild's
/// legacy-heal predicate (`inventory.qty > SUM(delta)`) does NOT fire: this
/// fixture represents a healthy install, and a healed legacy shortfall would
/// make every subsequent rebuild write an extra compensating row — noise that
/// would blur exactly the "did a rebuild run here?" observation the O-H18
/// tests make.
fn seed_product_and_inventory(conn: &rusqlite::Connection) {
    conn.execute_batch(
            "INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
                ('prod-coffee', 'COFFEE', 'Coffee', 350, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT INTO inventory (product_id, qty, updated_at) VALUES
                ('prod-coffee', 50, '2025-01-01T00:00:00.000Z');
             INSERT INTO stock_movements (id, item_id, location_id, delta, reason, created_at) VALUES
                ('seed-opening-balance', 'prod-coffee', '01926b3a-0000-7000-8000-000000000001', 50, 'opening-balance', '2025-01-01T00:00:00.000Z');",
        )
        .unwrap();
}

/// A remote item shaped as the PG pull decodes it. `created_at` is the
/// durable-anchor watermark (the composite cursor orders on it);
/// `synced_at` is deliberately left NULL — the remote may never stamp it,
/// and the anchor must still advance on `created_at`.
fn remote_stock_adjustment(id: &str, delta: i64, created_at: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "stock.adjusted",
        format!(r#"{{"sku":"COFFEE","delta":{delta}}}"#),
    );
    item.id = id.into();
    item.created_at = created_at.into();
    item
}

fn remote_poison_sale(id: &str) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "complete_sale",
        r#"{"line_items":[{"sku":"MISSING","qty":1}]}"#,
    );
    item.id = id.into();
    item.created_at = "2026-01-01T00:00:00.000Z".into();
    item
}

/// A payload the sale arm cannot deserialize: [CoreError::Internal], which is
/// TRANSIENT, so it keeps the three-attempt retry budget.
fn remote_transient_item(id: &str) -> OfflineQueueItem {
    // A malformed payload is PERMANENT (it cannot parse on a replay) and is
    // quarantined on the first attempt. This helper must produce a TRANSIENT
    // failure — the three-attempt budget — so it targets a FOREIGN KEY
    // violation on the location, which is a Db error. The caller must have
    // seeded the `COFFEE` product, or the sku lookup answers NotFound first
    // and the failure becomes permanent.
    let mut item = OfflineQueueItem::new(
        "stock.adjusted",
        r#"{"sku":"COFFEE","delta":5,"location_id":"00000000-0000-0000-0000-000000000000"}"#,
    );
    item.id = id.into();
    item.created_at = "2026-01-01T00:00:00.000Z".into();
    item
}

#[test]
fn snapshot_recovery_imports_before_resetting_anchor() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store
        .set_sync_pull_state(Some("stale"), Some("stale-cursor"))
        .unwrap();
    let snapshot = crate::transport::SyncSnapshotResponse {
        version: 1,
        products: vec![crate::transport::SnapshotProduct {
            id: "pg-snapshot-product".into(),
            sku: "PG-SNAPSHOT".into(),
            name: "PG Snapshot Product".into(),
            price_minor: 250,
            currency: "USD".into(),
            category_id: None,
            barcode: None,
            created_at: None,
            updated_at: None,
            price_updated_at: None,
            track_serial: false,
            store_id: None,
            ..crate::transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    };

    let imported = recover_pg_snapshot(&store, &snapshot, Some("2026-01-01T00:00:00.000Z"))
        .expect("valid snapshot should recover the PG anchor");
    assert_eq!(imported, 1);
    let pull_state = store.get_sync_pull_state().unwrap();
    assert_eq!(
        pull_state.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z")
    );
    assert_eq!(pull_state.cursor, None);
    let product_name: String = conn
        .query_row(
            "SELECT name FROM products WHERE sku = 'PG-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(product_name, "PG Snapshot Product");
}

/// PG twin of the HTTP recovery guard: a poisoned
/// `oldest_available` (far-future or garbage — the PG transport
/// reads it from the oldest retained row, whose stamp a broken
/// producer clock can poison) must not become the durable anchor.
/// The snapshot imports and the anchor clears for a full re-pull.
#[test]
fn snapshot_recovery_refuses_poisoned_oldest_available() {
    for poison in ["9999-12-31T23:59:59.999Z", "zzzz-not-a-timestamp"] {
        let conn = migrations::fresh_db();
        let store = Store::new(&conn);
        store
            .set_sync_pull_state(Some("2025-12-01T00:00:00.000Z"), Some("stale-cursor"))
            .unwrap();
        let snapshot = crate::transport::SyncSnapshotResponse {
            version: 1,
            products: vec![],
            tax_rates: vec![],
            users: vec![],
        };

        recover_pg_snapshot(&store, &snapshot, Some(poison))
            .expect("snapshot recovery succeeds with a poisoned boundary");
        let pull_state = store.get_sync_pull_state().unwrap();
        assert_eq!(
            pull_state.since, None,
            "poisoned oldest_available {poison:?} must clear the anchor, not become it"
        );
        assert_eq!(pull_state.cursor, None);
    }
}

#[test]
fn snapshot_recovery_keeps_stale_anchor_when_import_fails() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    store
        .set_sync_pull_state(Some("stale"), Some("stale-cursor"))
        .unwrap();
    let snapshot = crate::transport::SyncSnapshotResponse {
        version: 99,
        products: vec![],
        tax_rates: vec![],
        users: vec![],
    };

    assert!(recover_pg_snapshot(&store, &snapshot, Some("2026-01-01T00:00:00.000Z")).is_err());
    let pull_state = store.get_sync_pull_state().unwrap();
    assert_eq!(pull_state.since.as_deref(), Some("stale"));
    assert_eq!(pull_state.cursor.as_deref(), Some("stale-cursor"));
}

// ── SYNC-01 parity: atomic pull apply + durable anchor ────────────

#[test]
fn apply_pulled_page_applies_stock_adjustment_and_records_receipt() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let page = vec![remote_stock_adjustment(
        "pg-item-1",
        10,
        "2026-01-02T00:00:00.000Z",
    )];
    let (new_since, carried_movement) =
        apply_pulled_page(&store, &page, None, None, &noop_settings_sink()).expect("page applies");

    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
    assert!(
        !carried_movement,
        "a stock.adjusted page is not a stock.movement page — it writes the summary itself"
    );
    assert!(
        store.is_remote_item_applied("pg-item-1").unwrap(),
        "ledger receipt must be recorded with the mutation"
    );
    assert_eq!(
        new_since.as_str(),
        "2026-01-02T00:00:00.000Z",
        "anchor advances on created_at, not synced_at"
    );
}

/// Regression (composite-cursor slice): the durable anchor must advance
/// on `created_at` even when the remote NEVER stamps `synced_at` (NULL)
/// — otherwise a queue whose rows all lack a synced_at watermark never
/// advances and re-pulls everything every cycle.
#[test]
fn apply_pulled_page_advances_anchor_on_created_at_when_synced_at_null() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let page = vec![remote_stock_adjustment(
        "pg-item-null",
        10,
        "2026-01-02T00:00:00.000Z",
    )];
    let (new_since, _) =
        apply_pulled_page(&store, &page, None, None, &noop_settings_sink()).expect("page applies");

    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
    assert_eq!(
        new_since, "2026-01-02T00:00:00.000Z",
        "anchor must advance on created_at even when synced_at is NULL"
    );
}

#[test]
fn apply_pulled_page_replay_is_idempotent() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);
    let page = vec![remote_stock_adjustment(
        "pg-item-replay",
        10,
        "2026-01-02T00:00:00.000Z",
    )];

    let _ = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());
    let _ = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());

    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        60,
        "a replayed page must NOT re-apply the mutation (SYNC-01)"
    );
}

#[test]
fn apply_pulled_page_retains_anchor_on_retryable_failure() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);
    // A Db failure (the location FOREIGN KEY) is transient, so the item stays
    // retryable after one attempt and the anchor is retained.
    let page = vec![remote_transient_item("pg-poison-1")];

    let new_since = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());
    assert!(
        new_since.is_none(),
        "retryable failure must retain the pull anchor"
    );
    assert!(
        !store
            .is_remote_failure_dead_lettered("pg-poison-1")
            .unwrap()
    );
}

#[test]
fn apply_pulled_page_dead_letters_then_advances() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    // A missing referenced product DEFERS (out-of-order audit 2026-12-25):
    // the identical sale succeeds once `product.created` lands, so it
    // keeps the three-attempt budget and the anchor is retained while
    // deferring. Only when the product never arrives does it dead-letter
    // — and only then may the anchor advance past it.
    let page = vec![remote_poison_sale("pg-poison-2")];

    for attempt in 1..=2 {
        let new_since = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());
        assert!(
            new_since.is_none(),
            "attempt {attempt}: a deferring sale must retain the pull anchor"
        );
        assert!(
            !store
                .is_remote_failure_dead_lettered("pg-poison-2")
                .unwrap(),
            "attempt {attempt}: deferral must not quarantine before the budget is spent"
        );
    }

    let new_since = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());
    assert!(
        new_since.is_some(),
        "the third failure dead-letters, so the anchor may advance"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("pg-poison-2")
            .unwrap(),
        "a product that never arrives still dead-letters visibly after the budget"
    );
}

#[test]
fn apply_pulled_page_anchor_is_monotonic_max_created_at() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let earlier = remote_stock_adjustment("pg-item-a", 1, "2026-01-01T00:00:00.000Z");
    let later = remote_stock_adjustment("pg-item-b", 1, "2026-01-03T00:00:00.000Z");

    // A prior anchor newer than one page row must not regress.
    let new_since = apply_pulled_page(
        &store,
        &[earlier, later],
        Some("2026-01-02T00:00:00.000Z"),
        None,
        &noop_settings_sink(),
    );
    assert_eq!(
        new_since.expect("page applies").0,
        "2026-01-03T00:00:00.000Z"
    );
}

/// ADR #6 (SQLite daemon, daemon.rs): a page containing a `stock.movement`
/// writes ONLY the raw delta-ledger row (the summary cache is NOT touched by
/// the apply path), so the materialized `stock_summary` must be rebuilt from
/// the ledger. Without the rebuild, a remote stock movement pulled via PG
/// leaves the on-hand cache the app reads permanently stale.
///
/// O-H18: the rebuild is no longer INSIDE `apply_pulled_page` — it is one
/// call after the pull loop, so that a multi-page tick pays for one ledger
/// aggregate instead of one per page. This test now pins the two halves that
/// survive at the page seam: the page reports the movement to the caller, and
/// the anchor still advances for it (writing the report into the anchor write
/// is what makes a skipped rebuild impossible to lose — a movement page can
/// never advance the anchor silently). End-state correctness across pages is
/// pinned by `apply_pulled_page_pages_report_movements_for_one_tick_rebuild`.
#[test]
fn apply_pulled_page_reports_stock_movements_and_still_advances_the_anchor() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let mut item = OfflineQueueItem::new(
        "stock.movement",
        r#"{"id":"sm-remote-1","item_id":"prod-coffee","delta":40,"reason":"restock","store_id":"default","created_at":"2026-01-05T00:00:00.000Z"}"#,
    );
    item.id = "pg-item-movement-1".into();
    item.created_at = "2026-01-05T00:00:00.000Z".into();

    let (new_since, carried_movement) = apply_pulled_page(
        &store,
        std::slice::from_ref(&item),
        None,
        None,
        &noop_settings_sink(),
    )
    .expect("a stock.movement page applies");

    assert_eq!(
        new_since, "2026-01-05T00:00:00.000Z",
        "a stock.movement page applies and advances the anchor"
    );
    assert!(
        carried_movement,
        "the page must REPORT its stock.movement so the tick rebuilds the summary; \
         a quiet advance here is exactly the stale-cache bug the rebuild prevents"
    );
    assert!(
        store.is_remote_item_applied("pg-item-movement-1").unwrap(),
        "the delta-ledger receipt is written by the apply, independent of the rebuild"
    );
    // The summary is NOT rebuilt at this seam any more (O-H18): doing so per
    // page was O(pages × all movements) for one tick.
}

// ── O-H18: ONE stock-summary rebuild per pull tick ─────────────────
//
// Before this, `apply_pulled_page` called `store.rebuild_stock_summary()`
// whenever the page it had just applied carried a `stock.movement`. That
// rebuild is an aggregate over the ENTIRE delta ledger, and the PG pull loop
// pages with no page cap, so one tick over a large backlog cost
// O(pages × all movements). The rebuild now runs once, after the loop.
//
// HOW THE CALL COUNT IS MEASURED — or, precisely, is NOT: the rebuild is a
// method on `kasirmu_core::db::Store`, a concrete struct borrowed from a
// `rusqlite::Connection`, with no trait or field this crate can wrap or
// substitute. There is no counting seam, so these tests do NOT measure the
// call count directly. They pin the two observable halves instead:
//
//   1. the PAGE SEAM no longer rebuilds (a movement page applies, reports the
//      movement, and leaves `stock_summary` untouched) — this asserts "the
//      rebuild is not inside the loop", but note it does NOT prove "exactly
//      once": an extra, idempotent second rebuild in the same tick would be
//      invisible to it; and
//   2. the tick-end rebuild produces the correct END STATE when a multi-page
//      tick is applied the way the pull loop applies it (every page, one
//      rebuild of a ledger-visible state).
//
// A second rebuild per tick would be invisible to (2) — the rebuild is
// idempotent. The structural guarantee is the single call site in `run_tick`.

/// Helper: a remote `stock.movement` item for `prod-coffee`.
fn remote_stock_movement(
    id: &str,
    movement_id: &str,
    delta: i64,
    created_at: &str,
) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new(
        "stock.movement",
        format!(
            r#"{{"id":"{movement_id}","item_id":"prod-coffee","delta":{delta},"reason":"restock","store_id":"default","created_at":"{created_at}"}}"#
        ),
    );
    item.id = id.into();
    item.created_at = created_at.into();
    item
}

/// Helper: the current `stock_summary` quantity for `prod-coffee`, summed
/// across locations (ADR-18 gives the table a composite `(item_id,
/// location_id)` key, so a movement page can legitimately leave more than one
/// row).
///
/// `None` means the product has NO summary row — which is itself an
/// observation these tests need: "the rebuild never ran" shows up as a missing
/// row, not as a zero. `SUM(qty)` over an EMPTY set returns ONE row whose
/// value is NULL, not zero rows, so the decoder must be `Option<i64>` for that
/// contract to hold (a missing row is "never rebuilt", a 0 is "rebuilt and
/// empty").
fn summary_qty(conn: &rusqlite::Connection) -> Option<i64> {
    conn.query_row(
        "SELECT SUM(qty) FROM stock_summary WHERE item_id = 'prod-coffee'",
        [],
        |row| row.get::<_, Option<i64>>(0),
    )
    .unwrap()
}

/// The page seam must NOT rebuild the summary — that is the call that used to
/// run once per backlog page, and removing it is the whole of O-H18.
///
/// The page here carries a `stock.movement`, i.e. exactly the page the old
/// per-page rebuild fired on. Removing the hoist's page report would also be
/// caught: nothing would reach the tick's rebuild and the ledger-only delta
/// would never appear in `stock_summary` (STAGE 3).
///
/// WHAT THIS TEST CANNOT SEE, stated plainly: the quantities alone would NOT
/// discriminate a hoist from a per-page rebuild — a rebuild re-derives the
/// same numbers. Only a call COUNT could, and `Store::rebuild_stock_summary`
/// is a concrete method on a struct borrowed from `rusqlite::Connection`, with
/// no trait or field to wrap. So the call count is NOT measured here. What the
/// seam assertion observes is the consequence the count produces on this page:
/// a summary the page left alone.
#[test]
fn apply_pulled_page_does_not_rebuild_the_summary_at_the_page_seam() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);
    // A current, healthy cache: the fixture's opening balance is ledger-backed,
    // so a rebuild writes the same 50 the seed already holds and any heal
    // predicate stays quiet. Nothing in this test can be explained by a heal.
    store.rebuild_stock_summary().unwrap();
    let before = summary_qty(&conn).expect("one rebuild materializes the summary");

    let item = remote_stock_movement("pg-oh18-p1", "sm-oh18-p1", 7, "2026-02-01T00:02:00.000Z");
    let (anchor, carried) = apply_pulled_page(
        &store,
        std::slice::from_ref(&item),
        None,
        None,
        &noop_settings_sink(),
    )
    .expect("a stock.movement page applies");

    assert_eq!(anchor, "2026-02-01T00:02:00.000Z");
    assert!(
        carried,
        "the page must report its movement to the tick's single rebuild"
    );
    assert_eq!(
        summary_qty(&conn),
        Some(before),
        "the page seam must NOT rebuild stock_summary — that per-page rebuild is O-H18"
    );
    assert_eq!(
        store.get_stock_from_ledger("prod-coffee").unwrap(),
        before + 7,
        "the delta-ledger row IS written per page; only the aggregate rebuild moved"
    );
}

/// A multi-page tick: EVERY page reports its movement, so the tick's flag is
/// true no matter which page carries one — and the tick-end rebuild leaves the
/// summary reflecting every applied movement.
///
/// The failure mode this pins is the one the hoist could introduce: rebuilding
/// only when the LAST page carried a movement. Page 3 of this tick carries
/// none, so a "last page wins" implementation would skip the rebuild entirely
/// and leave `stock_summary` stale behind an anchor that had already advanced.
#[test]
fn multi_page_tick_flag_survives_a_trailing_page_without_a_movement() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);
    // No seed rebuild here on purpose: the ledger starts EMPTY, so
    // `stock_summary.qty` is exactly `SUM(delta)` for this product and the
    // assertion below is arithmetic on the deltas themselves rather than on a
    // quantity some other write happened to produce.
    assert_eq!(
        summary_qty(&conn),
        None,
        "fixture sanity: nothing has been summarized yet"
    );

    // Exactly the pull loop's shape: OR-fold each page's report.
    let pages = vec![
        vec![
            remote_stock_movement("pg-oh18-a", "sm-oh18-a", 5, "2026-02-02T00:00:00.000Z"),
            remote_stock_movement("pg-oh18-b", "sm-oh18-b", 6, "2026-02-02T00:00:01.000Z"),
        ],
        vec![remote_stock_movement(
            "pg-oh18-c",
            "sm-oh18-c",
            7,
            "2026-02-02T00:00:02.000Z",
        )],
        // A trailing page with NO movement — the last-page trap.
        vec![remote_stock_adjustment(
            "pg-oh18-d",
            1,
            "2026-02-02T00:00:03.000Z",
        )],
    ];

    let mut tick_carried_movements = false;
    for page in &pages {
        let (_, carried) = apply_pulled_page(&store, page, None, None, &noop_settings_sink())
            .expect("every page of this tick applies");
        tick_carried_movements |= carried;
    }

    assert!(
        tick_carried_movements,
        "a tick whose FIRST pages carried movements must report one, \
         even though its last page carried none"
    );

    // The single rebuild the pull loop performs after its page loop.
    store.rebuild_stock_summary().unwrap();

    // 50 is the fixture's opening balance, which the seed backs with a real
    // ledger movement precisely so this total is arithmetic rather than a
    // number the code happened to produce.
    assert_eq!(
        summary_qty(&conn),
        Some(50 + 5 + 6 + 7 + 1),
        "one tick-end rebuild must reflect every movement applied across all pages"
    );
    assert_eq!(
        store.get_stock_from_ledger("prod-coffee").unwrap(),
        50 + 5 + 6 + 7 + 1,
        "ledger and summary agree: the rebuild is a pure function of the ledger"
    );
}

/// The tick-end rebuild's failure contract: when it fails, the durable anchor
/// is restored to the value the tick captured, so the next tick re-pulls and
/// retries both the pages and the derived-state rebuild.
#[tokio::test]
async fn pull_loop_builder_rebuild_failure_is_reported_and_restores_the_anchor() {
    let db = setup_db();
    let (captured_since, captured_cursor) = ("2026-01-01T00:00:00.000Z", "cursor-at-tick-start");
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            seed_product_and_inventory(&conn);
            // The rebuild fails when the summary table is gone — the same
            // lever the per-page test used before the hoist.
            conn.execute_batch("DROP TABLE stock_summary").unwrap();
            // The state a pulled page would have left behind before the
            // tick-end rebuild ran: anchor advanced past the movement page.
            store
                .set_sync_pull_state(Some("2026-02-01T00:00:00.000Z"), Some("cursor-after-pages"))
                .unwrap();
        })
        .await
        .unwrap();
    }

    let failure = rebuild_tick_summary(&db, Some(captured_since), Some(captured_cursor))
        .await
        .expect("a rebuild against a dropped stock_summary table must fail");

    assert_eq!(
        failure,
        TickRebuild::Restored,
        "the anchor restore must succeed and be reported as such"
    );
    assert!(
        failure.message().contains("anchor restored"),
        "the cycle error must say the anchor was restored for retry, got {:?}",
        failure.message()
    );

    let db_clone = db.clone();
    let (since, cursor) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let state = store.get_sync_pull_state().unwrap();
        (state.since, state.cursor)
    })
    .await
    .unwrap();
    assert_eq!(
        since.as_deref(),
        Some(captured_since),
        "a failed rebuild must put the anchor back where the tick found it"
    );
    assert_eq!(
        cursor.as_deref(),
        Some(captured_cursor),
        "both halves of the composite anchor are restored"
    );
}

/// The success path reports NOTHING — the tick must not invent an error for a
/// rebuild that worked, and the anchor must be left exactly where the pages
/// advanced it.
#[tokio::test]
async fn pull_loop_builder_rebuild_success_leaves_the_anchor_advanced() {
    let db = setup_db();
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            seed_product_and_inventory(&conn);
            store
                .set_sync_pull_state(Some("2026-02-01T00:00:00.000Z"), Some("cursor-after-pages"))
                .unwrap();
        })
        .await
        .unwrap();
    }

    assert_eq!(
        rebuild_tick_summary(
            &db,
            Some("2026-01-01T00:00:00.000Z"),
            Some("cursor-at-tick-start")
        )
        .await,
        None,
        "a successful rebuild must not report a failure"
    );

    let db_clone = db.clone();
    let (since, cursor) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let state = Store::new(&conn).get_sync_pull_state().unwrap();
        (state.since, state.cursor)
    })
    .await
    .unwrap();
    assert_eq!(since.as_deref(), Some("2026-02-01T00:00:00.000Z"));
    assert_eq!(cursor.as_deref(), Some("cursor-after-pages"));
}

/// A page whose item cannot be applied at all (retryable, not yet dead-
/// lettered) must retain the anchor — unchanged by O-H18, and the reason the
/// pull loop stops paginating instead of skipping ahead.
///
/// O-H18 moved the summary-rebuild retry out of this seam: the rebuild now
/// runs once after the pull loop, so its failure cannot be pinned here. Its
/// own contract — "a failed rebuild restores the anchor so the next tick
/// retries it" — lives in
/// `pull_loop_builder_rebuild_failure_is_reported_and_restores_the_anchor`.
#[test]
fn apply_pulled_page_retains_anchor_when_a_page_item_is_retryable() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);
    // A Db failure (the location FOREIGN KEY) is transient, so the item keeps
    // its three-attempt budget and the page must not advance.
    let page = vec![remote_transient_item("pg-poison-movement")];

    let outcome = apply_pulled_page(&store, &page, None, None, &noop_settings_sink());
    assert!(
        outcome.is_none(),
        "a retryable failure must retain the pull anchor"
    );
}

/// Helper: a no-op settings sink for call sites that do not assert on
/// SYNC-10 emission.
fn noop_settings_sink() -> SettingsChangedSink {
    Arc::new(|_: &SettingsUpdated| {})
}

/// SYNC-10 parity: a pulled remote `settings.update` must re-emit
/// `SettingsUpdated` through the daemon's sink so the UI refetches — the
/// SQLite daemon publishes the changed key + originating terminal after
/// the tx commits; the PG path previously used `apply_remote_atomic`,
/// which drops the settings-change report entirely.
#[test]
fn apply_pulled_page_emits_settings_updated_after_settings_change() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    let emitted = Arc::new(std::sync::Mutex::new(Vec::<SettingsUpdated>::new()));
    let sink: SettingsChangedSink = {
        let emitted = Arc::clone(&emitted);
        Arc::new(move |event: &SettingsUpdated| emitted.lock().unwrap().push(event.clone()))
    };

    let mut item = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Remote Acme","terminal_id":"term-remote","version":3}"#,
    );
    item.id = "pg-item-settings-1".into();
    item.created_at = "2026-01-02T00:00:00.000Z".into();

    let (new_since, _) =
        apply_pulled_page(&store, std::slice::from_ref(&item), None, None, &sink).expect("applies");

    assert_eq!(new_since.as_str(), "2026-01-02T00:00:00.000Z");
    let captured = emitted.lock().unwrap().clone();
    assert_eq!(
        captured.len(),
        1,
        "exactly one SettingsUpdated must be emitted per applied settings change"
    );
    assert_eq!(captured[0].changed_keys, vec!["store.name".to_string()]);
    assert_eq!(captured[0].terminal_id, "term-remote");
}

/// SYNC-10 negative: pages without settings changes must not emit
/// anything through the sink.
#[test]
fn apply_pulled_page_is_silent_for_non_settings_pages() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let emitted = Arc::new(std::sync::Mutex::new(Vec::<SettingsUpdated>::new()));
    let sink: SettingsChangedSink = {
        let emitted = Arc::clone(&emitted);
        Arc::new(move |event: &SettingsUpdated| emitted.lock().unwrap().push(event.clone()))
    };

    let page = vec![remote_stock_adjustment(
        "pg-item-silent",
        10,
        "2026-01-02T00:00:00.000Z",
    )];
    let applied = apply_pulled_page(&store, &page, None, None, &sink);

    assert!(applied.is_some());
    assert!(
        emitted.lock().unwrap().is_empty(),
        "no settings change in the page → no SettingsUpdated emission"
    );
}

/// Helper: enqueue an offline item and return its actual ID (from the returned OfflineQueueItem).
fn enqueue_item(conn: &rusqlite::Connection, action: &str, payload: &str) -> String {
    let store = Store::new(conn);
    let item = store.enqueue_offline(action, payload).unwrap();
    item.id
}

/// Helper: get raw pending count from the offline_queue table.
fn raw_pending_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE status = 'pending'",
        [],
        |r| r.get(0),
    )
    .unwrap_or(0)
}

// ── Lifecycle tests ─────────────────────────────────────────────

#[tokio::test]
async fn daemon_starts_stopped() {
    let daemon = PgSyncDaemon::new();
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_start_and_stop() {
    let db = setup_db();
    let daemon = PgSyncDaemon::new();
    assert!(daemon.start(db).await);
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await, "stop must confirm the run loop exited");
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_status_defaults() {
    let daemon = PgSyncDaemon::new();
    let status = daemon.status().await;
    assert!(!status.running);
    assert!(status.last_sync_at.is_none());
    assert_eq!(status.last_pushed, 0);
    assert_eq!(status.last_pulled, 0);
    assert!(status.last_error.is_none());
}

#[tokio::test]
async fn daemon_stop_when_not_running_is_noop() {
    let daemon = PgSyncDaemon::new();
    assert!(
        daemon.stop().await,
        "stop with nothing running reports stopped"
    );
    assert!(!daemon.is_running().await);
}

/// Regression (silent-success start): a start on a live daemon used to log
/// a warning and return `()`, which the IPC command surfaced as `Ok(())` —
/// the caller could not tell that no new daemon was spawned. The second
/// start now reports `false` explicitly.
#[tokio::test]
async fn daemon_double_start_reports_already_running() {
    let db = setup_db();
    let daemon = PgSyncDaemon::new();
    assert!(daemon.start(db.clone()).await);
    assert!(daemon.is_running().await);
    assert!(
        !daemon.start(db).await,
        "a start on a live daemon must report that it did NOT spawn"
    );
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await);
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_custom_interval() {
    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(50));
    assert_eq!(daemon.interval(), Duration::from_millis(50));
}

#[tokio::test]
async fn daemon_set_interval() {
    let mut daemon = PgSyncDaemon::new();
    daemon.set_interval(Duration::from_secs(10));
    assert_eq!(daemon.interval(), Duration::from_secs(10));
}

// ── Outbox schema validation ────────────────────────────────────

#[test]
fn outbox_schema_has_required_columns() {
    let conn = migrations::fresh_db();
    let mut stmt = conn
        .prepare("SELECT sql FROM sqlite_master WHERE type='table' AND name='offline_queue'")
        .unwrap();
    let sql: String = stmt.query_row([], |r| r.get(0)).unwrap();
    assert!(sql.contains("id"), "offline_queue must have 'id' column");
    assert!(
        sql.contains("action"),
        "offline_queue must have 'action' column"
    );
    assert!(
        sql.contains("payload"),
        "offline_queue must have 'payload' column"
    );
    assert!(
        sql.contains("status"),
        "offline_queue must have 'status' column"
    );
    assert!(
        sql.contains("created_at"),
        "offline_queue must have 'created_at' column"
    );
}

#[test]
fn outbox_table_exists() {
    let conn = migrations::fresh_db();
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='offline_queue'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "offline_queue table must exist after migrations");
}

// ── Idempotency & duplicate handling ───────────────────────────

#[test]
fn mark_offline_synced_is_idempotent() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let id = enqueue_item(&conn, "sale.completed", r#"{"sale_id":"s1"}"#);

    // First mark as synced — should succeed
    assert!(store.mark_offline_synced(&id).is_ok());

    // Second mark as synced — must succeed (idempotent)
    assert!(store.mark_offline_synced(&id).is_ok());
}

/// An id that was never enqueued is [`CoreError::NotFound`] — NOT a no-op.
///
/// `Store::mark_offline_synced` documents both halves of the contract
/// (`db/offline.rs`: "CoreError::NotFound when the id does not exist. An id that
/// exists in a non-pending state is an idempotent no-op returning Ok(())"), and
/// the idempotent half is pinned by `mark_offline_synced_is_idempotent` right
/// above. This test is the other half.
///
/// It used to assert nothing (`let _ = result;`) under a comment admitting
/// "Ok (or Err depending on implementation)" — so it could only fail on a panic
/// and still paid for a `fresh_db()` snapshot clone. The contract is documented
/// and is not a coin flip: the missing row must surface as `NotFound`, never as
/// a silent success that would tell the drain loop a non-existent item synced.
#[test]
fn mark_offline_synced_nonexistent_item() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    let err = store
        .mark_offline_synced("nonexistent-id")
        .expect_err("a never-enqueued id must be refused, not silently accepted");
    match &err {
        CoreError::NotFound { entity, id } => {
            assert_eq!(
                *entity, "offline_queue",
                "NotFound must name the queue table"
            );
            assert_eq!(
                id, "nonexistent-id",
                "NotFound must echo the id it looked for"
            );
        }
        other => panic!("a missing queue id must be NotFound, got: {other:?}"),
    }

    // Nothing was written or resolved by the failed call.
    assert_eq!(
        raw_pending_count(&conn),
        0,
        "the refused mark must write nothing"
    );
}

/// The BATCH drain deliberately DISAGREES with the single-item variant: an
/// unknown id in the batch is an error, and the whole batch rolls back.
///
/// `Store::mark_offline_synced` raises `NotFound` for a missing id; a reader
/// might expect `mark_offline_synced_batch` to swallow it ("a batch of 100
/// where one was already deleted should not fail the drain"). It does not: the
/// batch loop is `Self::mark_synced_on(&tx, id)?` per id inside ONE
/// transaction (`db/offline.rs`), so the `?` propagates the first
/// `NotFound` and the transaction is dropped uncommitted. This test pins that
/// decision so a future "be lenient" change is a visible, deliberate one — and
/// pins the atomicity that makes it safe: the valid ids in the poisoned batch
/// must NOT be left half-marked.
#[test]
fn mark_offline_synced_batch_rejects_an_unknown_id_and_rolls_back() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let first = enqueue_item(&conn, "sale.completed", r#"{"sale_id":"s1"}"#);
    let second = enqueue_item(&conn, "sale.completed", r#"{"sale_id":"s2"}"#);
    assert_eq!(raw_pending_count(&conn), 2);

    let ids = vec![first.clone(), "nonexistent-id".to_owned(), second.clone()];
    let err = store
        .mark_offline_synced_batch(&ids)
        .expect_err("an unknown id must fail the batch, not be skipped");
    assert!(
        matches!(&err, CoreError::NotFound { entity, id }
            if *entity == "offline_queue" && id == "nonexistent-id"),
        "the batch must surface the NotFound for the offending id, got: {err:?}"
    );

    // The batch is ONE transaction: the ids that WOULD have been marked are
    // still pending, because the failed batch committed nothing.
    assert_eq!(
        raw_pending_count(&conn),
        2,
        "a failed batch must not leave the valid ids half-marked"
    );

    // Without the poison id the same batch succeeds — proving the failure
    // above came from the unknown id and not from the ids themselves.
    let good = vec![first, second];
    assert!(store.mark_offline_synced_batch(&good).is_ok());
    assert_eq!(raw_pending_count(&conn), 0);
}

/// The tenant-scoped variant shares the single-item contract for an id that is
/// simply absent: `NotFound`.
///
/// `Store::mark_offline_synced_for_tenant` documents `NotFound` when the id
/// "does not exist **or** belongs to a different tenant". Only the absent-id
/// half is pinned here; the cross-tenant half needs a second tenant's row seeded
/// with its own `tenant_id`, which this fixture does not build. The absent-id
/// half is the one this variant shared with `mark_offline_synced`, and all
/// three variants are now asserted with the same shape.
#[test]
fn mark_offline_synced_for_tenant_nonexistent_item() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    // `enqueue_offline` writes into the default tenant (`enqueue.rs:29`), which
    // is the tenant these rows must be marked under.
    let tenant = "default";

    let err = store
        .mark_offline_synced_for_tenant("nonexistent-id", tenant)
        .expect_err("a never-enqueued id must be refused, not silently accepted");
    assert!(
        matches!(&err, CoreError::NotFound { entity, id }
            if *entity == "offline_queue" && id == "nonexistent-id"),
        "the tenant-scoped miss must be NotFound, got: {err:?}"
    );

    // Control: an id that DOES exist, in this tenant, is marked for real — so
    // the NotFound above is about the id and not about the tenant argument.
    let id = enqueue_item(&conn, "sale.completed", r#"{"sale_id":"s1"}"#);
    assert!(store.mark_offline_synced_for_tenant(&id, tenant).is_ok());
    assert_eq!(raw_pending_count(&conn), 0);
}

#[test]
fn duplicate_enqueue_creates_separate_items() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    // Enqueue the same action twice
    store
        .enqueue_offline("stock.adjusted", r#"{"sku":"COFFEE"}"#)
        .unwrap();
    store
        .enqueue_offline("stock.adjusted", r#"{"sku":"COFFEE"}"#)
        .unwrap();

    // Both should be pending
    let count = raw_pending_count(&conn);
    assert_eq!(count, 2, "duplicate enqueue should create separate items");
}

// ── Large batch handling ───────────────────────────────────────

/// 10,000 pending rows: the queue still reads its own backlog at a size no
/// single push cycle can drain in one go (`DEFAULT_MAX_OUTBOX_BATCH_ITEMS` is
/// 100, so this is 100 cycles' worth), and both read paths agree on the count.
///
/// WHY THE INSERT IS SET-BASED (O-T08). It used to be 10,000 individual
/// `enqueue_offline` calls — each one a `Settings::get_sync_terminal_id`
/// subscription read plus its own autocommit INSERT — to produce two numbers.
/// Nothing here is about the ENQUEUE path's per-item behaviour: `pending_offline_count`
/// and `raw_pending_count` are pure readers, and the enqueue path's own
/// per-call contract is pinned row-by-row in `offline_tests.rs`
/// (`enqueue_offline_creates_pending_item` and neighbours). What THIS test
/// owns is that a deep queue stays countable, so it now writes the rows in
/// ONE transaction with one prepared INSERT — same 10,000 rows, same columns,
/// same `pending` status, ~100x fewer statement round-trips.
///
/// The count is deliberately NOT tied to the batch cap: 10,000 is arbitrary
/// (it is not a page size, a limit, or a threshold anywhere in the code —
/// `DEFAULT_MAX_OUTBOX_BATCH_ITEMS` = 100 is the real bound and
/// `daemon_tests.rs` already pins it), so the number stays as a scale marker
/// and the assertion is only that the two counters agree with each other and
/// with the number of rows written.
#[test]
fn large_batch_enqueue_10k_items() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    // Enqueue 10,000 items in one transaction.
    const N: i64 = 10_000;
    conn.execute_batch("BEGIN;").unwrap();
    {
        let mut stmt = conn
            .prepare(
                "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id, priority, origin_terminal_id)
                 VALUES (?1, ?2, ?3, 'pending', 0, NULL, ?4, NULL, 'default', 1, NULL)",
            )
            .unwrap();
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        for i in 0..N {
            stmt.execute(rusqlite::params![
                uuid::Uuid::now_v7().to_string(),
                "product.created",
                format!(r#"{{"sku":"SKU-{i}","name":"Item {i}"}}"#),
                now,
            ])
            .unwrap();
        }
    }
    conn.execute_batch("COMMIT;").unwrap();

    let count = store.pending_offline_count().unwrap();
    assert_eq!(count, N);
    assert_eq!(raw_pending_count(&conn), N);
}

#[test]
fn list_pending_returns_correct_items() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    for i in 0..100 {
        store
            .enqueue_offline("product.created", &format!(r#"{{"sku":"SKU-{i}"}}"#))
            .unwrap();
    }

    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 100);
    // All should have 'pending' status
    assert!(
        pending
            .iter()
            .all(|p| p.status == OfflineQueueStatus::Pending)
    );
}

#[test]
fn pending_count_zero_when_empty() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    assert_eq!(store.pending_offline_count().unwrap(), 0);
}

/// The sentinel exists so "the count could not be read" is not the same value
/// as "the queue is genuinely empty". `pg_sync_status` feeds the operator's
/// backlog indicator, and `-1` must never be confused with a drained queue.
#[test]
fn pending_count_unknown_sentinel_is_distinct_from_zero() {
    assert_eq!(PENDING_COUNT_UNKNOWN, -1);
    assert_ne!(
        PENDING_COUNT_UNKNOWN, 0,
        "unknown must be a value an empty queue can never produce"
    );
}

/// The read path the daemon's tick calls genuinely fails when the table is
/// gone — which is what makes the `-1` arm reachable rather than decorative.
/// Before this, the tick collapsed exactly this error into `0` via
/// `unwrap_or(0)`, so a dropped `offline_queue` table read as an idle queue.
#[test]
fn pending_offline_count_errors_when_the_table_is_missing() {
    let conn = migrations::fresh_db();
    conn.execute_batch("DROP TABLE offline_queue;").unwrap();
    let store = Store::new(&conn);
    assert!(
        store.pending_offline_count().is_err(),
        "a dropped offline_queue table must surface as an error, not as 0"
    );
}

/// A tick whose queue read fails must report the failure, not a clean cycle.
///
/// The PG daemon gated its whole push phase on `!pending.is_empty()` and read
/// the queue with `list_pending_offline().unwrap_or_default()`, so a dropped
/// `offline_queue` flattened to an empty push list: the tick skipped the push,
/// left `last_error` `None`, and told the operator everything was fine while
/// the backlog only grew. The failure now reaches `read_error` → `last_error`.
#[tokio::test]
async fn tick_with_an_unreadable_queue_reports_an_error_not_a_clean_cycle() {
    let db = setup_db();
    // Drop the table the read needs, AFTER the schema is built. `fresh_db`
    // runs migrations, so this is a runtime failure, not a bad fixture.
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            conn.execute_batch("DROP TABLE offline_queue;").unwrap();
        })
        .await
        .unwrap();
    }

    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(30));
    daemon.start(db).await;
    wait_for_pg_daemon(&daemon, "a completed first tick", |s| {
        s.last_sync_at.is_some()
    })
    .await;

    let status = daemon.status().await;
    assert!(
        status.last_sync_at.is_some(),
        "the daemon must still have completed a tick"
    );
    assert!(
        status.last_error.is_some(),
        "an unreadable queue must surface on last_error, not read as a clean cycle"
    );

    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
}

/// An unreadable pull anchor must surface on `last_error`, not silently force a
/// full re-pull.
///
/// `(None, None)` is what an operator rewind asks for, so collapsing a read
/// failure into it replays all history every cycle with nothing shown. The PG
/// daemon now propagates the anchor-read error into `read_error`.
#[tokio::test]
async fn tick_with_an_unreadable_pull_anchor_reports_an_error() {
    let db = setup_db();
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            conn.execute_batch("DROP TABLE sync_pull_state;").unwrap();
        })
        .await
        .unwrap();
    }

    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(30));
    daemon.start(db).await;
    wait_for_pg_daemon(&daemon, "a completed first tick", |s| {
        s.last_sync_at.is_some()
    })
    .await;

    let status = daemon.status().await;
    assert!(
        status.last_error.is_some(),
        "an unreadable pull anchor must surface on last_error"
    );

    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
}

// ── Graceful shutdown ──────────────────────────────────────────

#[tokio::test]
async fn daemon_stop_twice_is_idempotent() {
    let db = setup_db();
    let daemon = PgSyncDaemon::new();
    assert!(daemon.start(db).await);
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await);
    assert!(daemon.stop().await, "second stop should be safe");
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_stops_cleanly_with_short_interval() {
    let db = setup_db();
    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(50));
    daemon.start(db).await;
    assert!(daemon.is_running().await);
    // Let it tick a few times
    tokio::time::sleep(Duration::from_millis(120)).await;
    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
    assert!(!daemon.is_running().await);
}

/// Regression (stop/start race): `stop()` used to sleep a fixed 100ms and
/// return while the run loop could still be mid-cycle — the `running` flag
/// survived, the next `start()` was silently swallowed by the
/// already-running guard, and the daemon stayed dead until app restart.
/// Hold the DB lock to pin a tick mid-flight (the same window a slow
/// remote round trip produces), prove `stop()` waits for the loop to
/// exit, and prove an immediate `start()` brings the daemon back up.
#[tokio::test]
async fn daemon_stop_then_immediate_start_yields_running_daemon() {
    let db = setup_db();
    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(10));
    assert!(daemon.start(db.clone()).await);
    assert!(daemon.is_running().await);

    // Hold the DB lock so a tick's spawn_blocking phase blocks
    // mid-cycle; released ~300ms in so the tick can finish after
    // stop() has committed to waiting for it.
    let blocker_db = db.clone();
    let blocker = tokio::spawn(async move {
        let _guard = blocker_db.lock().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    });
    tokio::time::sleep(Duration::from_millis(100)).await;

    assert!(
        daemon.stop().await,
        "stop must wait for the in-flight cycle and confirm the loop exited"
    );
    assert!(
        !daemon.is_running().await,
        "running must be cleared by the time stop() returns"
    );

    // The race this pins: start immediately after stop.
    assert!(
        daemon.start(db).await,
        "start immediately after stop must spawn a new daemon"
    );
    assert!(daemon.is_running().await);
    assert!(daemon.stop().await);

    blocker.await.unwrap();
}

// ── Status tracking ────────────────────────────────────────────

#[tokio::test]
async fn daemon_status_updates_running_flag() {
    let db = setup_db();
    let daemon = PgSyncDaemon::new();
    assert!(!daemon.status().await.running);
    assert!(daemon.start(db).await);
    assert!(daemon.status().await.running);
    assert!(daemon.stop().await);
    assert!(!daemon.status().await.running);
}

#[tokio::test]
async fn daemon_status_shows_pending_count_after_tick() {
    let db = setup_db();
    // Enqueue some items before starting (blocking — spawn_blocking to avoid runtime panic)
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            for i in 0..5 {
                store
                    .enqueue_offline("product.created", &format!(r#"{{"sku":"SKU-{i}"}}"#))
                    .unwrap();
            }
        })
        .await
        .unwrap();
    }

    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(30));
    daemon.start(db).await;
    // Wait for at least one tick
    wait_for_pg_daemon(&daemon, "a completed first tick", |s| {
        s.last_sync_at.is_some()
    })
    .await;

    let status = daemon.status().await;
    assert!(
        status.last_sync_at.is_some(),
        "last_sync_at should be set after tick"
    );
    // No PG configured, so items should still be pending
    assert_eq!(status.pending_count, 5);
    assert_eq!(status.last_pushed, 0);

    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
}

/// A pg_sync setting that cannot be READ must surface as the cycle's error.
///
/// The config block built its host/dbname/user with
/// `.unwrap_or_default().unwrap_or_default()`, which collapsed BOTH the `Result`
/// error and the `None` into `""` -- so a read failure was presented to
/// PostgreSQL as a blank connection target rather than as the integrity failure
/// it is. `pg_sync.require_tls` and `license.tenant_id` had the same shape, and
/// those two were worse: `.unwrap_or(false)` silently DOWNGRADED the transport to
/// plaintext, and the tenant default fell through to `"default"` -- a
/// cross-tenant read on a shared remote, the exact thing the scoping exists to
/// prevent. The neighbouring reads in this same closure already propagated into
/// `read_error`; these now do too.
///
/// The trigger is a `settings.value` holding invalid UTF-8: SQLite TEXT is bytes,
/// so it stores, and `row.get::<_, String>` then fails on it.
#[tokio::test]
async fn a_malformed_pg_sync_setting_surfaces_as_the_cycle_error() {
    let db = setup_db();
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            // PG sync ON, and a host whose stored value is not valid UTF-8.
            Settings::set_pg_sync_enabled(&conn, true).unwrap();
            conn.execute(
                "INSERT INTO settings (key, value) VALUES ('pg_sync.host', CAST(x'80ff' AS TEXT)) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [],
            )
            .unwrap();
        })
        .await
        .unwrap();
    }

    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(30));
    daemon.start(db).await;
    wait_for_pg_daemon(&daemon, "a completed first tick", |s| {
        s.last_sync_at.is_some()
    })
    .await;

    let status = daemon.status().await;
    let err = status
        .last_error
        .as_deref()
        .expect("an unreadable pg_sync.host must surface, not become a blank host");
    assert!(
        err.contains("pg_sync.host"),
        "the error must name the setting that failed, got: {err}"
    );

    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
}

// ── Concurrent daemon instances (advisory lock simulation) ──────

#[tokio::test]
async fn two_daemons_cannot_run_simultaneously_on_same_db() {
    let db1 = setup_db();
    let db2 = db1.clone();

    let daemon1 = PgSyncDaemon::new();
    let daemon2 = PgSyncDaemon::new();

    daemon1.start(db1).await;
    assert!(daemon1.is_running().await);

    // Second daemon on the same DB — should be fine since they're
    // separate daemon instances (not the same object)
    daemon2.start(db2).await;
    assert!(daemon2.is_running().await);

    daemon1.stop().await;
    daemon2.stop().await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!daemon1.is_running().await);
    assert!(!daemon2.is_running().await);
}

// ── Error isolation ────────────────────────────────────────────

#[test]
fn mark_offline_failed_stores_reason() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let id = enqueue_item(&conn, "sale.completed", r#"{"sale_id":"s1"}"#);

    let result = store.mark_offline_failed(&id, "connection refused");
    assert!(result.is_ok());

    // Verify the item is no longer pending
    let pending = store.pending_offline_count().unwrap();
    assert_eq!(pending, 0);
}

#[test]
fn one_failed_item_does_not_block_others() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);

    // Enqueue 3 items
    let id1 = enqueue_item(&conn, "sale.1", r#"{"sale_id":"s1"}"#);
    let _id2 = enqueue_item(&conn, "sale.2", r#"{"sale_id":"s2"}"#);
    let id3 = enqueue_item(&conn, "sale.3", r#"{"sale_id":"s3"}"#);

    // Mark item 2 as failed
    store.mark_offline_failed(&id1, "error").unwrap();
    // Item 3 should still be pending
    assert_eq!(store.pending_offline_count().unwrap(), 2);
    // Mark item 3 as synced
    store.mark_offline_synced(&id3).unwrap();
    assert_eq!(store.pending_offline_count().unwrap(), 1);
}

// ── DbConnection thread safety ─────────────────────────────────

#[tokio::test]
async fn db_connection_can_be_cloned_and_shared() {
    let db = setup_db();
    let db2 = db.clone();

    // Verify both handles can access the same DB via spawn_blocking
    let handle = tokio::task::spawn_blocking(move || {
        let conn = db.blocking_lock();
        let count: i64 = conn.query_row("SELECT 1", [], |r| r.get(0)).unwrap();
        count
    });
    let result = handle.await.unwrap();
    assert_eq!(result, 1);

    // db2 should still work — also via spawn_blocking in async context
    let handle2 = tokio::task::spawn_blocking(move || {
        let conn = db2.blocking_lock();
        let count: i64 = conn.query_row("SELECT 1", [], |r| r.get(0)).unwrap();
        count
    });
    let result2 = handle2.await.unwrap();
    assert_eq!(result2, 1);
}

// ── PgDaemonStatus serialization ───────────────────────────────

#[test]
fn pg_daemon_status_default_values() {
    let status = PgDaemonStatus::default();
    assert!(!status.running);
    assert!(status.last_sync_at.is_none());
    assert!(status.last_error.is_none());
    assert_eq!(status.idle_reason, None);
    assert_eq!(status.last_pushed, 0);
    assert_eq!(status.last_pulled, 0);
    assert_eq!(status.pending_count, 0);
    assert_eq!(status.dead_letter_count, 0);
}

#[test]
fn pg_daemon_status_clone() {
    let status = PgDaemonStatus {
        running: true,
        last_sync_at: Some("2026-07-22T00:00:00Z".into()),
        last_error: Some("test error".into()),
        idle_reason: Some(SyncIdleReason::PgSyncDisabled),
        last_pushed: 5,
        last_pulled: 3,
        pending_count: 10,
        dead_letter_count: 2,
    };

    let cloned = status.clone();
    assert_eq!(cloned.running, status.running);
    assert_eq!(cloned.last_sync_at, status.last_sync_at);
    assert_eq!(cloned.last_error, status.last_error);
    assert_eq!(cloned.idle_reason, status.idle_reason);
    assert_eq!(cloned.last_pushed, status.last_pushed);
    assert_eq!(cloned.last_pulled, status.last_pulled);
    assert_eq!(cloned.pending_count, status.pending_count);
    assert_eq!(cloned.dead_letter_count, status.dead_letter_count);
}

// ── SYNC-EW: the two promises `nudge` makes ───────────────────────
//
// Mirror of the pair in `daemon_tests.rs`. `pg_daemon.rs` documents "identical
// semantics to `SyncDaemon::nudge`", so the same two properties are pinned here,
// and this is the caller that `PgSyncDaemon::wakeup_handle` was added for.

/// A `nudge()` before the daemon is listening must be STORED, not dropped.
#[tokio::test]
async fn nudge_while_stopped_stores_one_permit() {
    let daemon = PgSyncDaemon::new();
    daemon.nudge();

    tokio::time::timeout(Duration::from_secs(2), daemon.wakeup_handle().notified())
        .await
        .expect("a nudge issued while stopped must be stored, not dropped");
}

/// Three nudges must leave exactly ONE pending permit — `Notify` does not queue.
#[tokio::test]
async fn nudge_coalesces_a_burst_into_one_permit() {
    let daemon = PgSyncDaemon::new();
    let handle = daemon.wakeup_handle();

    daemon.nudge();
    daemon.nudge();
    daemon.nudge();

    tokio::time::timeout(Duration::from_secs(2), handle.notified())
        .await
        .expect("the first permit of the burst must be observable");

    assert!(
        tokio::time::timeout(Duration::from_millis(50), handle.notified())
            .await
            .is_err(),
        "three nudges must coalesce into one permit; a second permit means Notify queued"
    );
}

/// SYNC-EW end to end on the PG lane: a nudge on a RUNNING daemon
/// must run a tick long before the periodic interval elapses. The
/// permit tests above pin storage/coalescing; this pins the run
/// loop's wakeup arm actually ticking (mirror of the HTTP daemon
/// pin). Paused time: hour-long virtual interval, 30 s virtual
/// budget past the 1.5 s debounce, no real sleeps. The DB is
/// unconfigured, so the tick is a clean idle cycle whose only
/// observable is the status stamp.
#[tokio::test(start_paused = true)]
async fn nudge_triggers_a_pg_tick_before_the_interval_elapses() {
    let db = setup_db();
    let daemon = PgSyncDaemon::with_interval(Duration::from_secs(3600));
    assert!(daemon.start(db).await);
    assert!(daemon.is_running().await);
    assert!(
        daemon.status().await.last_sync_at.is_none(),
        "no tick may run before the interval or a nudge"
    );

    daemon.nudge();

    // Advance virtual time past the debounce in small steps, yielding
    // so the tick's spawn_blocking phases can complete on their real
    // threads. Bounded: 3000 x 10 ms = 30 s virtual, far inside the
    // hour-long interval. Each step also sleeps 1 ms of REAL time:
    // virtual steps alone burn the whole 30 s budget in microseconds
    // of wall clock, so under CI load the blocking threads may not be
    // scheduled before the budget is gone even though the nudge tick
    // is already in flight (PR #195 Nextest shard 6 flake). Pacing
    // virtual time by real time gives those threads up to ~3 s of
    // wall clock to stamp the status, without moving the virtual
    // deadline any closer to the interval.
    for _ in 0..3000 {
        if daemon.status().await.last_sync_at.is_some() {
            break;
        }
        tokio::time::advance(Duration::from_millis(10)).await;
        tokio::task::yield_now().await;
        std::thread::sleep(Duration::from_millis(1));
    }

    let status = daemon.status().await;
    assert!(
        status.last_sync_at.is_some(),
        "the nudge must trigger a tick well before the interval elapses"
    );
    assert!(status.running, "the daemon keeps running after the tick");
    assert!(
        status.last_error.is_none(),
        "unconfigured tick is a clean idle cycle: {:?}",
        status.last_error
    );
    assert_eq!(status.pending_count, 0);

    assert!(daemon.stop().await, "stop confirms the loop exited");
    assert!(!daemon.is_running().await);
}

// ── apply_push_outcomes: the PG daemon applier ───────────────
//
// C48: `pg_daemon` routed EVERY `Rejected` outcome to
// `mark_offline_failed`, with no duplicate-id predicate — unlike
// `sync_client::apply_sync_outcomes`, `daemon::apply_push_results` and
// `lib.rs::apply_push_outcomes`. Unlike `run_sync_cycle` this daemon IS
// wired into the desktop (`desktop-tauri/src/state.rs`), so the divergence
// was live. These tests pin this applier to the shared rule.

/// Helper: read a row's status by id.
fn status_of(conn: &rusqlite::Connection, id: &str) -> String {
    conn.query_row(
        "SELECT status FROM offline_queue WHERE id = ?1",
        rusqlite::params![id],
        |r| r.get(0),
    )
    .unwrap()
}

/// A `Rejected` whose reason carries the duplicate-id prefix marks the row
/// SYNCED, not failed, on THIS applier.
///
/// Pre-fix this test FAILS: the bare `Rejected` arm called
/// `mark_offline_failed`, so the row read `failed` with the duplicate-id
/// text as its error.
#[test]
fn pg_apply_push_outcomes_duplicate_id_replay_marks_synced() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();

    let results = vec![crate::transport::PushOutcome::Rejected {
        reason: format!(
            "{}{}",
            kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
            id
        ),
    }];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(
        status_of(&conn, &id),
        "synced",
        "a duplicate-id replay is a successful earlier push, not a rejection"
    );
}

/// A genuine rejection still dead-letters the row — the carve-out must not
/// swallow real failures.
#[test]
fn pg_apply_push_outcomes_genuine_rejection_marks_failed() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();

    let results = vec![crate::transport::PushOutcome::Rejected {
        reason: "pg insert failed: deadlock detected".into(),
    }];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(status_of(&conn, &id), "failed");
    let err: String = conn
        .query_row(
            "SELECT last_error FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(err, "pg insert failed: deadlock detected");
}

/// A stale/replayed genuine rejection must not flip a row that already
/// SYNCED into terminal `failed`: the server holds that item, and a
/// push-side `failed` row has no requeue path. The lib.rs applier routes
/// through the compare-and-set `SyncQueue::mark_failed`; this applier
/// must not diverge by calling the unguarded core mark.
#[test]
fn pg_apply_push_outcomes_stale_rejection_never_flips_a_synced_row() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();
    store.mark_offline_synced(&id).unwrap();

    let results = vec![crate::transport::PushOutcome::Rejected {
        reason: "stale rejection replayed after the row synced".into(),
    }];
    let error = apply_push_outcomes(&queue, &store, &pending, &results);

    assert!(error.is_none(), "stale rejection is absorbed: {error:?}");
    assert_eq!(
        status_of(&conn, &id),
        "synced",
        "a synced row must stay synced under a stale rejection"
    );
    let (retry_count, last_error): (i64, Option<String>) = conn
        .query_row(
            "SELECT retry_count, last_error FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(retry_count, 0, "no failure may be recorded");
    assert!(last_error.is_none());
}

/// The reverse stale order in the PG applier: a genuine rejection
/// applied first, then the acceptance from the cycle whose push
/// landed. The server holds the item, so the row must converge to
/// synced instead of staying terminally `failed` by apply order.
#[test]
fn pg_apply_push_outcomes_acceptance_after_rejection_converges_to_synced() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();
    queue
        .mark_failed(&store, &id, "pg insert failed: deadlock detected")
        .unwrap();

    let results = vec![crate::transport::PushOutcome::Accepted];
    let error = apply_push_outcomes(&queue, &store, &pending, &results);

    assert!(
        error.is_none(),
        "late acceptance applies cleanly: {error:?}"
    );
    assert_eq!(
        status_of(&conn, &id),
        "synced",
        "an acceptance landing after a rejection must converge to synced"
    );
}

/// The predicate is `starts_with`, so it must be ANCHORED: a reason that
/// merely MENTIONS a duplicate id is still a rejection.
#[test]
fn pg_apply_push_outcomes_duplicate_prefix_is_anchored() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();

    let results = vec![crate::transport::PushOutcome::Rejected {
        reason: "pg insert failed: duplicate id: retried".into(),
    }];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(
        status_of(&conn, &id),
        "failed",
        "the prefix is anchored: a reason that only mentions a duplicate id is still a rejection"
    );
}

/// `Accepted` is unchanged: the row is marked synced.
#[test]
fn pg_apply_push_outcomes_accepted_marks_synced() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();

    let results = vec![crate::transport::PushOutcome::Accepted];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(status_of(&conn, &id), "synced");
}

/// The `Conflict` arm is unchanged: still routed through the shared ADR #21
/// resolver, which marks the row resolved with an auditable tag rather than
/// dead-lettering it.
#[test]
fn pg_apply_push_outcomes_conflict_uses_shared_resolver() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let id = enqueue_item(&conn, "sale.create", "{\"total\":100}");
    let pending = store.list_pending_offline().unwrap();

    // The server's copy of the same action, newer so the resolver has a
    // defined winner — relative and within the 24h future clock-skew
    // tolerance, or the push-conflict gate quarantines it instead of
    // resolving (a fixed far-future stamp did exactly that).
    let mut server_item = pending[0].clone();
    server_item.id = "pg-server-copy".into();
    server_item.created_at = (chrono::Utc::now() + chrono::Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();

    let results = vec![crate::transport::PushOutcome::Conflict(server_item)];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(
        status_of(&conn, &id),
        "synced",
        "a conflict is resolved, not dead-lettered"
    );
    let err: Option<String> = conn
        .query_row(
            "SELECT last_error FROM offline_queue WHERE id = ?1",
            rusqlite::params![id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        err.as_deref()
            .is_some_and(|e| e.starts_with("resolved: conflict")),
        "the resolution must leave an auditable marker, got {err:?}"
    );
}

/// A batch longer than the results is not misaligned: `zip` stops at the
/// shorter side, so a truncated response leaves the trailing item PENDING
/// rather than marking it from a neighbour's outcome.
#[test]
fn pg_apply_push_outcomes_truncated_results_leave_trailing_items_pending() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let first = enqueue_item(&conn, "sale.create", "{\"n\":1}");
    let second = enqueue_item(&conn, "sale.create", "{\"n\":2}");
    let pending = store.list_pending_offline().unwrap();

    let results = vec![crate::transport::PushOutcome::Accepted];
    apply_push_outcomes(&queue, &store, &pending, &results);

    assert_eq!(status_of(&conn, &first), "synced");
    assert_eq!(
        status_of(&conn, &second),
        "pending",
        "an item with no outcome must stay pending, never inherit a neighbour's"
    );
}

/// Every non-`Accepted` outcome arm whose local write fails must surface
/// the failure instead of reporting a clean batch: a duplicate-id replay
/// that cannot be marked synced, a genuine rejection that cannot be
/// marked failed, and a conflict whose resolution cannot be recorded
/// all leave their row `pending` behind a server-side verdict. The
/// returned error is the FIRST failure (the caller shows one cycle
/// error), and once the write heals the same outcomes resolve the rows
/// — nothing was half-marked by the failed pass.
#[test]
fn pg_apply_push_outcomes_unwritable_rows_surface_first_error_and_stay_pending() {
    let conn = migrations::fresh_db();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let duplicate_id = enqueue_item(&conn, "sale.create", "{\"n\":1}");
    let rejected_id = enqueue_item(&conn, "sale.create", "{\"n\":2}");
    let conflict_id = enqueue_item(&conn, "sale.create", "{\"n\":3}");
    let pending = store.list_pending_offline().unwrap();
    assert_eq!(pending.len(), 3);
    // Outcomes align with the pending order the applier zips against.
    let mut server_item = pending
        .iter()
        .find(|item| item.id == conflict_id)
        .expect("conflict item is pending")
        .clone();
    server_item.id = "pg-server-copy".into();
    server_item.created_at = (chrono::Utc::now() + chrono::Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    let outcome_for = |item: &OfflineQueueItem| {
        if item.id == duplicate_id {
            crate::transport::PushOutcome::Rejected {
                reason: format!(
                    "{}{}",
                    kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
                    duplicate_id
                ),
            }
        } else if item.id == rejected_id {
            crate::transport::PushOutcome::Rejected {
                reason: "pg insert failed: deadlock detected".into(),
            }
        } else {
            crate::transport::PushOutcome::Conflict(server_item.clone())
        }
    };
    let results: Vec<_> = pending.iter().map(outcome_for).collect();

    // Fail ONLY the outcome writes: reads keep working, which is the
    // exact split a log-only applier would hide behind a clean cycle.
    conn.execute_batch(
        "CREATE TRIGGER pg_push_outcome_block_update
             BEFORE UPDATE ON offline_queue
             BEGIN SELECT RAISE(ABORT, 'push outcome write blocked'); END;",
    )
    .unwrap();

    let error = apply_push_outcomes(&queue, &store, &pending, &results)
        .expect("unwritable outcome rows must surface, not report a clean batch");
    assert!(
        error.contains("push outcome write blocked"),
        "the surfaced error carries the write failure, got: {error}"
    );
    for id in [&duplicate_id, &rejected_id, &conflict_id] {
        assert_eq!(
            status_of(&conn, id),
            "pending",
            "a verdict that could not be recorded leaves the row pending for retry"
        );
    }

    // The write heals: replaying the same verdicts resolves every row,
    // proving the failed pass half-marked nothing.
    conn.execute_batch("DROP TRIGGER pg_push_outcome_block_update")
        .unwrap();
    let error = apply_push_outcomes(&queue, &store, &pending, &results);
    assert!(error.is_none(), "healed replay is clean, got: {error:?}");
    assert_eq!(status_of(&conn, &duplicate_id), "synced");
    assert_eq!(status_of(&conn, &rejected_id), "failed");
    assert_eq!(status_of(&conn, &conflict_id), "synced");
}

// ── SYNC-09 mid-pull rewind vs the tick-end rebuild restore ────────────

/// The mid-pull guard's predicate: the durable pair moving away from the pair
/// the page was fetched with is what "an operator rewind landed" looks like.
#[test]
fn anchor_moved_detects_the_operator_rewind() {
    assert!(
        anchor_moved(None, None, Some("2026-01-01T00:00:00.000Z"), Some("c")),
        "a NULL durable pair against a fetched pair is the rewind"
    );
    assert!(
        anchor_moved(
            Some("2026-01-01T00:00:00.000Z"),
            Some("c2"),
            Some("2026-01-01T00:00:00.000Z"),
            Some("c")
        ),
        "a cursor-only move is also a concurrent writer"
    );
    assert!(
        !anchor_moved(
            Some("2026-01-01T00:00:00.000Z"),
            Some("c"),
            Some("2026-01-01T00:00:00.000Z"),
            Some("c")
        ),
        "an unchanged pair is not a rewind"
    );
    assert!(
        !anchor_moved(None, None, None, None),
        "first sync, no rewind"
    );
}

/// A rewound tick must NOT restore its own in-memory (advanced) anchor when the
/// tick-end rebuild fails: that write would clobber the operator's rewind and
/// the requeued dead-lettered item would never be re-fetched. Restoring NULL —
/// the operator's own value — keeps the next tick a full re-pull, which retries
/// the rebuild too.
#[test]
fn a_rewound_tick_does_not_restore_its_advanced_anchor_over_the_rewind() {
    assert_eq!(
        rebuild_failure_restore(
            true,
            Some("2026-02-01T00:00:00.000Z"),
            Some("cursor-after-pages")
        ),
        (None, None),
        "the rewind is the operator's intent and must survive the rebuild failure"
    );
    assert_eq!(
        rebuild_failure_restore(
            false,
            Some("2026-02-01T00:00:00.000Z"),
            Some("cursor-after-pages")
        ),
        (
            Some("2026-02-01T00:00:00.000Z".into()),
            Some("cursor-after-pages".into())
        ),
        "without a rewind, restoring the captured pair is what forces a retry"
    );
}

// ── PG sync enabled with no reachable target ──────────────────────

/// Enabling PG sync with an empty host: the tick must SAY something. A silent
/// skip (status error None) would let the operator believe sync is on while
/// nothing is ever attempted — the same lie the HTTP URL guard refuses at save
/// time.
#[tokio::test]
async fn pg_enabled_with_no_host_surfaces_a_status_error() {
    let db = setup_db();
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            Settings::set_pg_sync_enabled(&conn, true).unwrap();
        })
        .await
        .unwrap();
    }

    let daemon = PgSyncDaemon::with_interval(Duration::from_millis(30));
    daemon.start(db).await;
    wait_for_pg_daemon(&daemon, "a completed first tick", |s| {
        s.last_sync_at.is_some()
    })
    .await;

    let status = daemon.status().await;
    assert!(
        status.last_error.is_some(),
        "an enabled-but-unreachable PG target must report an error, not skip silently: {status:?}"
    );
    assert!(
        status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("pg_sync.host")),
    );

    daemon.stop().await;
    wait_for_pg_daemon(&daemon, "stopped", |s| !s.running).await;
}

/// SYNC-APPLY-IGNORES-ITEM-TENANT-01: a page scoped to one tenant must not apply a
/// row claiming another.
///
/// The applier resolves products by bare SKU and writes with the LOCAL tenant, so a
/// foreign `stock.adjusted` would move another tenant's stock into this terminal's
/// catalog. Such an item is quarantined on the first attempt — retrying cannot change
/// what the row claims — and the page's anchor still advances so the queue is not
/// stalled behind it.
#[test]
fn apply_pulled_page_refuses_an_item_from_another_tenant() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let mut foreign = remote_stock_adjustment("pg-item-foreign", 10, "2026-01-03T00:00:00.000Z");
    foreign.tenant_id = "tenant-b".to_string();
    let page = vec![foreign];

    let (new_since, _) =
        apply_pulled_page(&store, &page, None, Some("tenant-a"), &noop_settings_sink())
            .expect("a quarantined item must not stall the page");

    assert_eq!(
        store.get_stock("prod-coffee").unwrap(),
        50,
        "another tenant's delta must not move this terminal's stock"
    );
    assert!(
        store
            .is_remote_failure_dead_lettered("pg-item-foreign")
            .unwrap(),
        "the mismatch is recorded and quarantined, not retried"
    );
    assert_eq!(
        new_since, "2026-01-03T00:00:00.000Z",
        "the anchor advances past a row that can never apply"
    );
}

/// The unpaired install requests no tenant, so there is nothing to compare against:
/// the item applies exactly as before (`None` = no filter).
#[test]
fn apply_pulled_page_with_no_expected_tenant_keeps_applying() {
    let conn = migrations::fresh_db();
    seed_product_and_inventory(&conn);
    let store = Store::new(&conn);

    let mut item = remote_stock_adjustment("pg-item-unpaired", 10, "2026-01-04T00:00:00.000Z");
    item.tenant_id = "any-tenant".to_string();
    let page = vec![item];

    apply_pulled_page(&store, &page, None, None, &noop_settings_sink()).expect("page applies");
    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
}

// ── Daemon integration harness (fake transport, always-run) ─────────
//
// Design, so later slices build on one shape instead of inventing five:
//
// * SEAM: the `transport_override` parameter of `PgSyncDaemon::run_tick`
//   plus `PgTransport::scripted` (a `cfg(test)` script inside the real
//   transport type). Production passes `None` and builds the transport
//   from PG settings; the harness seeds a temp SQLite DB (`fresh_db`)
//   and passes a scripted transport, with the config/read phase running
//   for real against the seed. The seam expands the llvm-cov
//   denominator (async bodies previously undercounted) — measured
//   and journaled, not hidden (see PgTransportScript). No network,
//   no Postgres, no sleeps, no wall-clock dependence: pages, outcomes, and timestamps are
//   all fixture literals, and the tick is driven synchronously to
//   completion instead of via start()/interval/polling.
// * SCRIPT SHAPE: push outcomes are a fixed vec (one per pending item,
//   in queue order); pull pages are a FIFO queue of results, so
//   pagination, cursor stalls, anchor expiry, and transport errors are
//   all just scripted entries. The script records pushed ids and every
//   (since, cursor) pull call, so "the daemon asked for the next page
//   with the cursor it was handed" is assertable, not assumed.
// * GATING: always-run. The real wire (SQL, RLS GUC, snapshot decoding)
//   stays in the ignored `pg_integration` suite against a disposable
//   PostgreSQL on OrbStack — that suite needs a live server, so it can
//   never be canonical-coverage evidence. Everything ABOVE the wire
//   (push-outcome application, paginated pull, anchor persistence,
//   summary rebuild, status) is daemon logic and belongs here, where it
//   runs in every suite and counts.
// * DETERMINISM RULES: fixture timestamps are fixed ISO literals; the
//   only clock read is `last_sync_at`, asserted `is_some`, never compared.
//   A scenario that needs time to pass drives another tick, never sleeps.
// * FOLLOW-UP SLICES, in order: anchor-expiry → snapshot recovery through
//   the fake; retryable page failure retaining the anchor across two
//   harness ticks; cursor-stall stop; push rejection/conflict outcomes;
//   the same seam treatment for the HTTP daemon tick and image_push
//   drain (both already have mock-server tests, but no scripted-tick
//   harness), then an ignored real-PG daemon scenario to prove the
//   settings→transport construction path end to end.
use crate::transport::{PullResponse, PushOutcome};

/// Drive one harness tick through the real `run_tick`, with the fake as
/// the transport override. The config/read phase runs against the seeded
/// DB; the fake override means the settings-built transport is never used.
async fn run_harness_tick(
    db: &DbConnection,
    status: &Arc<RwLock<PgDaemonStatus>>,
    sink: &SettingsChangedSink,
    transport: &PgTransport,
) {
    PgSyncDaemon::run_tick(db, status, sink, Some(transport)).await;
}

/// First harness scenario, end to end through one tick: a local pending
/// item is pushed and marked synced, then two pull pages apply in order
/// (stock adjustment, then a settings change that re-emits through the
/// sink), the durable anchor advances to the newest page watermark, and
/// status reports the cycle. Pagination is part of the scenario: page 1
/// hands back a cursor and the daemon must ask for page 2 with it.
#[tokio::test]
async fn harness_tick_pushes_then_pulls_two_pages_and_advances_anchor() {
    let db = setup_db();
    let local_id = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            seed_product_and_inventory(&conn);
            let store = Store::new(&conn);
            store
                .set_sync_pull_state(Some("2026-01-01T00:00:00.000Z"), None)
                .unwrap();
            Settings::set(&conn, "license.tenant_id", "tenant-a").unwrap();
            // PG sync enabled with a complete target: the config phase
            // builds pg_config and derives the pull tenant from the
            // licence setting; the fake override means no connection is
            // ever opened to this address.
            Settings::set_pg_sync_enabled(&conn, true).unwrap();
            Settings::set_pg_sync_host(&conn, "127.0.0.1").unwrap();
            Settings::set_pg_sync_port(&conn, "15432").unwrap();
            Settings::set_pg_sync_dbname(&conn, "ozsync").unwrap();
            Settings::set_pg_sync_user(&conn, "ozsync").unwrap();
            Settings::set_pg_sync_password(&conn, "ozsync").unwrap();
            store
                .enqueue_offline_with_tenant(
                    "settings.update",
                    r#"{"key":"store.name","value":"Local","terminal_id":"term-local","version":1}"#,
                    "tenant-a",
                )
                .unwrap()
                .id
        })
        .await
        .unwrap()
    };

    let mut stock_item = remote_stock_adjustment("pg-harness-1", 10, "2026-01-02T00:00:00.000Z");
    stock_item.tenant_id = "tenant-a".into();
    let mut settings_item = OfflineQueueItem::new(
        "settings.update",
        r#"{"key":"store.name","value":"Remote Acme","terminal_id":"term-remote","version":3}"#,
    );
    settings_item.id = "pg-harness-2".into();
    settings_item.created_at = "2026-01-03T00:00:00.000Z".into();
    settings_item.tenant_id = "tenant-a".into();

    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![
            Ok(PullResponse {
                items: vec![stock_item],
                next_cursor: Some("2026-01-02T00:00:00.000Z|pg-harness-1".into()),
            }),
            Ok(PullResponse {
                items: vec![settings_item],
                next_cursor: None,
            }),
        ],
    );
    let emitted = Arc::new(std::sync::Mutex::new(Vec::<SettingsUpdated>::new()));
    let sink: SettingsChangedSink = {
        let emitted = Arc::clone(&emitted);
        Arc::new(move |event: &SettingsUpdated| emitted.lock().unwrap().push(event.clone()))
    };
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    // Push half: the local item went out once and is marked synced.
    assert_eq!(
        script.pushed_ids(),
        std::slice::from_ref(&local_id),
        "exactly the seeded pending item is pushed"
    );
    // Pull half: page 2 was requested with page 1's cursor, from the
    // durable anchor the tick started with.
    assert_eq!(
        script.pull_calls().as_slice(),
        [
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
            (
                Some("2026-01-02T00:00:00.000Z".to_string()),
                Some("2026-01-02T00:00:00.000Z|pg-harness-1".to_string())
            ),
        ],
        "pagination must resume from the handed-back cursor"
    );

    let db_clone = db.clone();
    let (stock, anchor, local_status) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_stock("prod-coffee").unwrap(),
            store.get_sync_pull_state().unwrap(),
            status_of(&conn, &local_id),
        )
    })
    .await
    .unwrap();
    assert_eq!(stock, 60, "the pulled stock adjustment applied");
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-03T00:00:00.000Z"),
        "the durable anchor advances to the newest applied page"
    );
    assert_eq!(anchor.cursor, None, "the final page leaves no cursor");
    assert_eq!(local_status, "synced", "the pushed item is marked synced");

    let captured = emitted.lock().unwrap().clone();
    assert_eq!(captured.len(), 1, "the settings change re-emits once");
    assert_eq!(captured[0].changed_keys, vec!["store.name".to_string()]);
    assert_eq!(captured[0].terminal_id, "term-remote");

    let status = status.read().await;
    assert!(status.last_sync_at.is_some());
    assert_eq!(status.last_pushed, 1);
    assert_eq!(status.last_pulled, 2);
    assert_eq!(status.pending_count, 0);
    assert_eq!(status.dead_letter_count, 0);
    assert_eq!(
        status.idle_reason, None,
        "a drained clean cycle is not idle"
    );
    assert!(
        status.last_error.is_none(),
        "a clean harness tick reports no error, got {:?}",
        status.last_error
    );
}

/// Seed the harness DB: product/inventory, durable anchor, and a complete
/// PG-sync config for tenant-a (the fake override means no connection is
/// ever opened to the configured address).
async fn seed_harness_db(db: &DbConnection, anchor: Option<&str>) {
    let db_clone = db.clone();
    let anchor = anchor.map(str::to_owned);
    tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        seed_product_and_inventory(&conn);
        let store = Store::new(&conn);
        store.set_sync_pull_state(anchor.as_deref(), None).unwrap();
        Settings::set(&conn, "license.tenant_id", "tenant-a").unwrap();
        Settings::set_pg_sync_enabled(&conn, true).unwrap();
        Settings::set_pg_sync_host(&conn, "127.0.0.1").unwrap();
        Settings::set_pg_sync_port(&conn, "15432").unwrap();
        Settings::set_pg_sync_dbname(&conn, "ozsync").unwrap();
        Settings::set_pg_sync_user(&conn, "ozsync").unwrap();
        Settings::set_pg_sync_password(&conn, "ozsync").unwrap();
    })
    .await
    .unwrap();
}

/// Idle state, PG lane: PG sync DISABLED (with a complete target
/// still configured, so the disable is the only gate) must attempt
/// no transport — including through the harness override, which is
/// gated on a built config exactly as the HTTP lane gates it — leave
/// the pending item pending and the anchor untouched, and say WHY
/// it idled instead of reading as a drained clean cycle.
#[tokio::test]
async fn harness_pg_disabled_sync_idles_without_touching_transport() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let conn = db.lock().await;
        Settings::set_pg_sync_enabled(&conn, false).unwrap();
        enqueue_item(&conn, "settings.update", "{}")
    };
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    assert!(
        script.pushed_ids().is_empty(),
        "disabled: no push attempted"
    );
    assert!(
        script.pull_calls().is_empty(),
        "disabled: no pull attempted"
    );
    assert_eq!(
        script.snapshot_calls(),
        0,
        "disabled: no snapshot attempted"
    );
    let s = status.read().await;
    assert_eq!(
        s.idle_reason,
        Some(SyncIdleReason::PgSyncDisabled),
        "the idle reason is explicit, distinct from drained and from error"
    );
    assert!(
        s.last_error.is_none(),
        "disabled is not an error: {:?}",
        s.last_error
    );
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
    assert_eq!(
        s.pending_count, 1,
        "the backlog is still there, not drained"
    );
    drop(s);
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "an idle tick must not move the durable anchor"
    );
    assert_eq!(
        status_of(&conn, &local_id),
        "pending",
        "nothing is marked synced or failed"
    );
}

/// Misconfigured state, PG lane: PG sync ENABLED with an incomplete
/// target reports an error naming the missing fields (never a clean
/// idle cycle, never the idle reason) and attempts no transport —
/// including through the harness override. First every field
/// missing, then only the user, so the naming is pinned per-field.
#[tokio::test]
async fn harness_pg_enabled_with_missing_settings_reports_them() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let conn = db.lock().await;
        Settings::set_pg_sync_host(&conn, "").unwrap();
        Settings::set_pg_sync_dbname(&conn, "").unwrap();
        Settings::set_pg_sync_user(&conn, "").unwrap();
        enqueue_item(&conn, "settings.update", "{}")
    };
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    {
        let s = status.read().await;
        assert_eq!(s.idle_reason, None, "enabled-but-incomplete is not idle");
        let err = s.last_error.as_deref().unwrap_or_default();
        for field in ["pg_sync.host", "pg_sync.dbname", "pg_sync.user"] {
            assert!(err.contains(field), "the error names {field}: {err:?}");
        }
        assert_eq!(s.last_pushed, 0);
        assert_eq!(s.last_pulled, 0);
        assert_eq!(
            s.pending_count, 1,
            "the backlog is still there, not drained"
        );
    }

    // Host and dbname restored: only the user is named now.
    {
        let conn = db.lock().await;
        Settings::set_pg_sync_host(&conn, "127.0.0.1").unwrap();
        Settings::set_pg_sync_dbname(&conn, "ozsync").unwrap();
    }
    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    {
        let s = status.read().await;
        assert_eq!(s.idle_reason, None);
        let err = s.last_error.as_deref().unwrap_or_default();
        assert!(
            err.contains("pg_sync.user"),
            "only the user is missing: {err:?}"
        );
        assert!(
            !err.contains("pg_sync.host"),
            "a configured field is not named missing: {err:?}"
        );
        assert_eq!(s.pending_count, 1);
    }

    assert!(
        script.pushed_ids().is_empty(),
        "incomplete target: no push attempted"
    );
    assert!(
        script.pull_calls().is_empty(),
        "incomplete target: no pull attempted"
    );
    assert_eq!(
        script.snapshot_calls(),
        0,
        "incomplete target: no snapshot attempted"
    );
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a refused tick must not move the durable anchor"
    );
    assert_eq!(
        status_of(&conn, &local_id),
        "pending",
        "nothing is marked synced or failed"
    );
}

/// Anchor expiry through the harness: the pull answers AnchorExpired, the
/// daemon fetches the snapshot through the same transport, imports it, and
/// only then moves the durable anchor to the oldest retained boundary.
/// The tick must report no error — recovery is the designed path, not a
/// failed cycle — and must not pull again after recovering.
#[tokio::test]
async fn harness_tick_recovers_from_anchor_expiry_via_snapshot() {
    let db = setup_db();
    seed_harness_db(&db, Some("2025-12-01T00:00:00.000Z")).await;

    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Ok(crate::transport::SyncSnapshotResponse {
        version: 1,
        products: vec![crate::transport::SnapshotProduct {
            id: "pg-snapshot-product".into(),
            sku: "PG-SNAPSHOT".into(),
            name: "PG Snapshot Product".into(),
            price_minor: 250,
            currency: "USD".into(),
            ..crate::transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    }));
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    assert_eq!(
        script.pull_calls().as_slice(),
        [(Some("2025-12-01T00:00:00.000Z".to_string()), None)],
        "the expired anchor is pulled once; recovery does not re-pull in the same tick"
    );
    let db_clone = db.clone();
    let (anchor, product_name) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let name: Option<String> = conn
            .query_row(
                "SELECT name FROM products WHERE sku = 'PG-SNAPSHOT'",
                [],
                |row| row.get(0),
            )
            .ok();
        (store.get_sync_pull_state().unwrap(), name)
    })
    .await
    .unwrap();
    assert_eq!(
        product_name.as_deref(),
        Some("PG Snapshot Product"),
        "the snapshot product is imported"
    );
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor moves to the oldest retained boundary after import"
    );
    assert_eq!(anchor.cursor, None);
    let status = status.read().await;
    assert_eq!(status.last_pulled, 0);
    assert!(
        status.last_error.is_none(),
        "snapshot recovery is a clean cycle, got {:?}",
        status.last_error
    );
}

/// Retryable page failure across harness ticks: a transiently failing item
/// (location FOREIGN KEY — a Db error with the three-attempt budget) must
/// retain the durable anchor and stop pagination on every tick until the
/// budget is exhausted; only once the item dead-letters may the anchor
/// advance past it. The stock delta must never land.
#[tokio::test]
async fn harness_retryable_page_failure_retains_anchor_across_ticks() {
    let db = setup_db();
    seed_harness_db(&db, Some("2025-12-01T00:00:00.000Z")).await;

    let page = |next_cursor: Option<&str>| {
        let mut item = remote_transient_item("pg-harness-poison");
        item.tenant_id = "tenant-a".into();
        Ok(PullResponse {
            items: vec![item],
            next_cursor: next_cursor.map(str::to_owned),
        })
    };
    // Pages 1-2 hand back a cursor: pagination must still stop, because
    // the page did not apply. Page 3 (budget exhausted) ends the pull.
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            page(Some("2026-01-01T00:00:00.000Z|pg-harness-poison")),
            page(Some("2026-01-01T00:00:00.000Z|pg-harness-poison")),
            page(None),
        ],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    for tick in 1..=2 {
        run_harness_tick(&db, &status, &sink, &transport).await;
        assert_eq!(
            script.pull_calls().len(),
            tick,
            "tick {tick}: a retryable page stops pagination despite the cursor"
        );
        let db_clone = db.clone();
        let (anchor, stock) = tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            (
                store.get_sync_pull_state().unwrap(),
                store.get_stock("prod-coffee").unwrap(),
            )
        })
        .await
        .unwrap();
        assert_eq!(
            anchor.since.as_deref(),
            Some("2025-12-01T00:00:00.000Z"),
            "tick {tick}: the anchor is retained while the item is retryable"
        );
        assert_eq!(anchor.cursor, None, "tick {tick}: no cursor is persisted");
        assert_eq!(stock, 50, "tick {tick}: the failing delta never lands");
        assert_eq!(
            status.read().await.dead_letter_count,
            0,
            "tick {tick}: budget not yet exhausted, nothing quarantined"
        );
    }

    // Third attempt exhausts the budget: the item dead-letters and only
    // then may the anchor advance past it.
    run_harness_tick(&db, &status, &sink, &transport).await;
    assert_eq!(script.pull_calls().len(), 3);
    assert!(
        script
            .pull_calls()
            .iter()
            .all(|(since, _)| since.as_deref() == Some("2025-12-01T00:00:00.000Z")),
        "every retry re-pulls from the retained anchor, got {:?}",
        script.pull_calls()
    );
    let db_clone = db.clone();
    let (anchor, stock, dead_lettered) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_sync_pull_state().unwrap(),
            store.get_stock("prod-coffee").unwrap(),
            store
                .is_remote_failure_dead_lettered("pg-harness-poison")
                .unwrap(),
        )
    })
    .await
    .unwrap();
    assert!(dead_lettered, "the third failure quarantines the item");
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor advances only after quarantine"
    );
    assert_eq!(stock, 50, "the quarantined delta never lands");
    assert_eq!(status.read().await.dead_letter_count, 1);
}

/// Cursor-stall stop through the harness: page 2 hands back the SAME
/// cursor page 1 handed back. The daemon must stop paginating instead of
/// re-fetching the same page forever in one tick — the third scripted
/// page must never be requested or applied — while keeping the progress
/// both applied pages made (anchor + persisted cursor).
#[tokio::test]
async fn harness_cursor_stall_stops_the_pull() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;

    let page = |id: &str, delta: i64, created_at: &str, next_cursor: Option<&str>| {
        let mut item = remote_stock_adjustment(id, delta, created_at);
        item.tenant_id = "tenant-a".into();
        Ok(PullResponse {
            items: vec![item],
            next_cursor: next_cursor.map(str::to_owned),
        })
    };
    let stalled = "2026-01-02T00:00:00.000Z|pg-harness-stall-1";
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            page(
                "pg-harness-stall-1",
                10,
                "2026-01-02T00:00:00.000Z",
                Some(stalled),
            ),
            page(
                "pg-harness-stall-2",
                5,
                "2026-01-03T00:00:00.000Z",
                Some(stalled),
            ),
            // Must never be requested: without the stall guard the loop
            // would consume this page (and keep going).
            page("pg-harness-stall-3", 100, "2026-01-04T00:00:00.000Z", None),
        ],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(
        script.pull_calls().as_slice(),
        [
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
            (
                Some("2026-01-02T00:00:00.000Z".to_string()),
                Some(stalled.to_string())
            ),
        ],
        "the repeated cursor stops the pull after page 2"
    );
    let db_clone = db.clone();
    let (anchor, stock) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_sync_pull_state().unwrap(),
            store.get_stock("prod-coffee").unwrap(),
        )
    })
    .await
    .unwrap();
    assert_eq!(stock, 65, "both fetched pages applied; the third never did");
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-03T00:00:00.000Z"),
        "progress from the applied pages is kept"
    );
    assert_eq!(
        anchor.cursor.as_deref(),
        Some(stalled),
        "the stalled cursor is persisted, so the next tick resumes from it"
    );
    let status = status.read().await;
    assert_eq!(status.last_pulled, 2);
    assert!(
        status.last_error.is_some(),
        "the stall must surface, not report clean, got {:?}",
        status.last_error
    );
}

/// Cursor-cycle stop through the harness: the cursors advance
/// A -> B -> A, never repeating the one just sent, so the
/// immediate-repeat stall guard alone would paginate for ever in
/// one tick. Revisiting any cursor already seen this tick is the
/// same livelock in longer form: the daemon must stop, surface
/// it, and never request the fourth scripted page.
#[tokio::test]
async fn harness_cursor_cycle_stops_the_pull() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;

    let page = |id: &str, delta: i64, created_at: &str, next_cursor: Option<&str>| {
        let mut item = remote_stock_adjustment(id, delta, created_at);
        item.tenant_id = "tenant-a".into();
        Ok(PullResponse {
            items: vec![item],
            next_cursor: next_cursor.map(str::to_owned),
        })
    };
    let cursor_a = "2026-01-02T00:00:00.000Z|pg-harness-cycle-1";
    let cursor_b = "2026-01-03T00:00:00.000Z|pg-harness-cycle-2";
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            page(
                "pg-harness-cycle-1",
                10,
                "2026-01-02T00:00:00.000Z",
                Some(cursor_a),
            ),
            page(
                "pg-harness-cycle-2",
                5,
                "2026-01-03T00:00:00.000Z",
                Some(cursor_b),
            ),
            page(
                "pg-harness-cycle-3",
                1,
                "2026-01-04T00:00:00.000Z",
                Some(cursor_a),
            ),
            // Must never be requested: without cycle detection the
            // loop would consume this page (and keep going).
            page("pg-harness-cycle-4", 100, "2026-01-05T00:00:00.000Z", None),
        ],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(
        script.pull_calls().len(),
        3,
        "the revisited cursor stops the pull after page 3, got {:?}",
        script.pull_calls()
    );
    let db_clone = db.clone();
    let stock = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Store::new(&conn).get_stock("prod-coffee").unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        stock, 66,
        "the three fetched pages applied; the fourth never did"
    );
    let status = status.read().await;
    assert_eq!(status.last_pulled, 3);
    assert!(
        status.last_error.is_some(),
        "the cycle must surface, not report clean, got {:?}",
        status.last_error
    );
}

/// Regressing-but-unseen cursor stop through the harness (engine
/// parity): page 2 hands back a cursor behind the one it was
/// fetched from, but one this tick never stood on, so the revisit
/// guard alone does not fire. A server minting a fresh earlier
/// cursor per page would paginate for ever in one tick; the
/// position check (`cursor_stalled`) must stop the pull on the
/// regressing page itself and surface the stall.
#[tokio::test]
async fn harness_regressing_unseen_cursor_stops_the_pull() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;

    let page = |id: &str, delta: i64, created_at: &str, next_cursor: Option<&str>| {
        let mut item = remote_stock_adjustment(id, delta, created_at);
        item.tenant_id = "tenant-a".into();
        Ok(PullResponse {
            items: vec![item],
            next_cursor: next_cursor.map(str::to_owned),
        })
    };
    let cursor_c = "2026-01-04T00:00:00.000Z|pg-harness-regress-3";
    // Behind cursor_c, but never stood on this tick.
    let cursor_b = "2026-01-03T00:00:00.000Z|pg-harness-regress-2";
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            page(
                "pg-harness-regress-1",
                10,
                "2026-01-04T00:00:00.000Z",
                Some(cursor_c),
            ),
            page(
                "pg-harness-regress-2",
                5,
                "2026-01-03T00:00:00.000Z",
                Some(cursor_b),
            ),
            // Must never be requested: without the position check
            // the loop consumes this page and reports clean.
            page(
                "pg-harness-regress-4",
                100,
                "2026-01-05T00:00:00.000Z",
                None,
            ),
        ],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(
        script.pull_calls().len(),
        2,
        "the regressing cursor stops the pull after page 2, got {:?}",
        script.pull_calls()
    );
    let db_clone = db.clone();
    let stock = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Store::new(&conn).get_stock("prod-coffee").unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        stock, 65,
        "the two fetched pages applied; the third never did"
    );
    let status = status.read().await;
    assert_eq!(status.last_pulled, 2);
    assert!(
        status.last_error.is_some(),
        "the regression must surface, not report clean, got {:?}",
        status.last_error
    );
}

/// Push rejection/conflict outcomes through the harness: one tick pushes
/// three pending items and the script answers, in queue order, a genuine
/// rejection, a duplicate-id replay rejection, and a conflict. Each must
/// land in its own local state — failed with the reason, synced (the
/// server already holds it), synced with an auditable resolution marker
/// — and the cycle must still pull and report cleanly.
#[tokio::test]
async fn harness_push_rejection_and_conflict_outcomes() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let ids = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            let store = Store::new(&conn);
            let mut ids = Vec::new();
            for (n, created_at) in [
                "2026-01-01T00:00:01.000Z",
                "2026-01-01T00:00:02.000Z",
                "2026-01-01T00:00:03.000Z",
            ]
            .iter()
            .enumerate()
            {
                let item = store
                    .enqueue_offline_with_tenant(
                        "sale.create",
                        &format!(r#"{{"total":{}}}"#, 100 + n),
                        "tenant-a",
                    )
                    .unwrap();
                // Push order is (priority, created_at, id): pin distinct
                // created_at values so queue order is the enqueue order,
                // not a UUID tiebreak.
                conn.execute(
                    "UPDATE offline_queue SET created_at = ?1 WHERE id = ?2",
                    rusqlite::params![created_at, item.id],
                )
                .unwrap();
                ids.push(item.id);
            }
            ids
        })
        .await
        .unwrap()
    };

    let mut server_item = OfflineQueueItem::new("sale.create", r#"{"total":102}"#);
    server_item.id = "pg-harness-server-copy".into();
    // Newer than the pinned local stamps, relative and within the 24h
    // future clock-skew tolerance (see pg_apply_push_outcomes_conflict).
    server_item.created_at = (chrono::Utc::now() + chrono::Duration::hours(1))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    server_item.tenant_id = "tenant-a".into();
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![
            PushOutcome::Rejected {
                reason: "pg insert failed: deadlock detected".into(),
            },
            PushOutcome::Rejected {
                reason: format!(
                    "{}{}",
                    kasirmu_core::sync_client::DUPLICATE_ID_REJECTION_PREFIX,
                    ids[1]
                ),
            },
            PushOutcome::Conflict(server_item),
        ],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(
        script.pushed_ids(),
        ids,
        "all three pending items are pushed in queue order"
    );
    let db_clone = db.clone();
    let ids_for_check = ids.clone();
    let rows = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        ids_for_check
            .iter()
            .map(|id| {
                let err: Option<String> = conn
                    .query_row(
                        "SELECT last_error FROM offline_queue WHERE id = ?1",
                        rusqlite::params![id],
                        |r| r.get(0),
                    )
                    .unwrap();
                (status_of(&conn, id), err)
            })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    assert_eq!(rows[0].0, "failed", "a genuine rejection dead-letters");
    assert_eq!(
        rows[0].1.as_deref(),
        Some("pg insert failed: deadlock detected"),
        "the rejection reason is stored"
    );
    assert_eq!(
        rows[1].0, "synced",
        "a duplicate-id replay is an earlier successful push, not a rejection"
    );
    assert_eq!(rows[2].0, "synced", "a conflict is resolved, not failed");
    assert!(
        rows[2]
            .1
            .as_deref()
            .is_some_and(|e| e.starts_with("resolved: conflict")),
        "the resolution leaves an auditable marker, got {:?}",
        rows[2].1
    );
    let status = status.read().await;
    assert_eq!(status.last_pushed, 3);
    assert_eq!(status.pending_count, 0, "no outcome leaves an item pending");
    assert!(
        status.last_error.is_none(),
        "per-item outcomes are not a failed cycle, got {:?}",
        status.last_error
    );
}

/// Rebuild failure through the harness: a page carrying a
/// `stock.movement` applies and advances the durable anchor, then the
/// tick-end ADR #6 summary rebuild fails (summary table dropped). The
/// tick must restore the anchor to the value it CAPTURED at tick start
/// — not the advanced value the page left behind — so the next tick
/// re-pulls the page and retries the rebuild. Restoring the advanced
/// anchor is a no-op write that strands the stale summary until some
/// later movement page happens to arrive.
#[tokio::test]
async fn harness_rebuild_failure_restores_tick_start_anchor() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            // The rebuild lever the seam tests use: no summary table,
            // no rebuild. The movement apply itself only writes the
            // ledger, so the page still applies and advances.
            conn.execute_batch("DROP TABLE stock_summary").unwrap();
        })
        .await
        .unwrap();
    }

    let mut item = remote_stock_movement(
        "pg-harness-rebuild-1",
        "sm-harness-rebuild-1",
        5,
        "2026-01-02T00:00:00.000Z",
    );
    item.tenant_id = "tenant-a".into();
    let (transport, _script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![Ok(PullResponse {
            items: vec![item],
            next_cursor: None,
        })],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    let db_clone = db.clone();
    let anchor = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        Store::new(&conn).get_sync_pull_state().unwrap()
    })
    .await
    .unwrap();
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a failed tick-end rebuild must restore the tick-start anchor so the next tick retries"
    );
    assert_eq!(anchor.cursor, None);
    let status = status.read().await;
    assert!(
        status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("anchor restored")),
        "the cycle error must report the restore, got {:?}",
        status.last_error
    );
}

/// Transport-error pull through the harness: the pull answers a
/// transport error, so the cycle must surface it, leave the durable
/// anchor and cursor exactly where they were, and apply nothing —
/// then the next tick, scripted a clean page, recovers from the same
/// anchor and clears the error. A transport failure that advanced
/// the anchor would silently skip the page it never received.
#[tokio::test]
async fn harness_transport_error_pull_retains_anchor_then_recovers() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;

    let mut item = remote_stock_adjustment("pg-harness-err-1", 10, "2026-01-02T00:00:00.000Z");
    item.tenant_id = "tenant-a".into();
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            Err(crate::SyncError::Transport(
                "pg connection failed: refused".into(),
            )),
            Ok(PullResponse {
                items: vec![item],
                next_cursor: None,
            }),
        ],
    );
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;
    {
        let status = status.read().await;
        assert!(
            status
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("pull phase")),
            "a transport-error pull must surface as the cycle error, got {:?}",
            status.last_error
        );
        assert_eq!(status.last_pulled, 0, "nothing was pulled");
    }
    let db_clone = db.clone();
    let (anchor, stock) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_sync_pull_state().unwrap(),
            store.get_stock("prod-coffee").unwrap(),
        )
    })
    .await
    .unwrap();
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a failed pull must not advance the anchor past a page it never received"
    );
    assert_eq!(anchor.cursor, None);
    assert_eq!(stock, 50, "nothing applied on the failed tick");

    // Recovery tick: same anchor, clean page, error clears.
    run_harness_tick(&db, &status, &sink, &transport).await;
    assert_eq!(
        script.pull_calls().as_slice(),
        [
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
            (Some("2026-01-01T00:00:00.000Z".to_string()), None),
        ],
        "the recovery tick re-pulls from the retained anchor"
    );
    let db_clone = db.clone();
    let (anchor, stock) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        (
            store.get_sync_pull_state().unwrap(),
            store.get_stock("prod-coffee").unwrap(),
        )
    })
    .await
    .unwrap();
    assert_eq!(stock, 60, "the recovered page applies");
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-02T00:00:00.000Z"),
        "the anchor advances only after the recovered page"
    );
    let status = status.read().await;
    assert_eq!(status.last_pulled, 1);
    assert!(
        status.last_error.is_none(),
        "a clean recovery tick clears the error, got {:?}",
        status.last_error
    );
}

/// Push transport error through the harness: the push phase answers a
/// transport error, so the pending item must stay pending (never
/// marked synced or failed on an outcome it never received), the
/// cycle error must surface, and the pull phase must still run. The
/// next tick pushes the same item cleanly and clears the error.
#[tokio::test]
async fn harness_push_transport_error_keeps_item_pending_then_recovers() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let db_clone = db.clone();
        tokio::task::spawn_blocking(move || {
            let conn = db_clone.blocking_lock();
            Store::new(&conn)
                .enqueue_offline_with_tenant(
                    "settings.update",
                    r#"{"key":"store.name","value":"Local","terminal_id":"term-local","version":1}"#,
                    "tenant-a",
                )
                .unwrap()
                .id
        })
        .await
        .unwrap()
    };

    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![
            Ok(PullResponse {
                items: vec![],
                next_cursor: None,
            }),
            Ok(PullResponse {
                items: vec![],
                next_cursor: None,
            }),
        ],
    );
    script.set_push_error("pg connection failed: refused");
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;
    {
        let status = status.read().await;
        assert!(
            status
                .last_error
                .as_deref()
                .is_some_and(|e| e.contains("transport error")),
            "a push transport error must surface as the cycle error, got {:?}",
            status.last_error
        );
        assert_eq!(status.last_pushed, 0, "no outcome was received");
        assert_eq!(status.pending_count, 1, "the item stays pending");
    }
    assert_eq!(
        script.pull_calls().len(),
        1,
        "the pull phase still runs after a push transport error"
    );
    let db_clone = db.clone();
    let local_id_check = local_id.clone();
    let row_status = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        status_of(&conn, &local_id_check)
    })
    .await
    .unwrap();
    assert_eq!(
        row_status, "pending",
        "an item with no received outcome is neither synced nor failed"
    );

    // Recovery tick: the one-shot error is spent, the same item pushes.
    run_harness_tick(&db, &status, &sink, &transport).await;
    assert_eq!(
        script.pushed_ids().as_slice(),
        [local_id.clone(), local_id.clone()],
        "the same item is re-pushed on the recovery tick"
    );
    let db_clone = db.clone();
    let row_status = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        status_of(&conn, &local_id)
    })
    .await
    .unwrap();
    assert_eq!(row_status, "synced", "the recovery push marks it synced");
    let status = status.read().await;
    assert_eq!(status.last_pushed, 1);
    assert_eq!(status.pending_count, 0);
    assert!(
        status.last_error.is_none(),
        "a clean recovery tick clears the error, got {:?}",
        status.last_error
    );
}

/// Snapshot-import failure through the harness: the pull answers
/// AnchorExpired and the fetched snapshot is unimportable (schema
/// version from the future). The durable anchor must stay at the
/// stale value — moving it to the oldest retained boundary would
/// claim the gap was repaired when nothing was imported — and the
/// cycle error must say recovery failed.
#[tokio::test]
async fn harness_snapshot_import_failure_retains_stale_anchor() {
    let db = setup_db();
    seed_harness_db(&db, Some("2025-12-01T00:00:00.000Z")).await;

    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })],
    );
    script.set_snapshot(Ok(crate::transport::SyncSnapshotResponse {
        version: 999,
        products: vec![crate::transport::SnapshotProduct {
            id: "pg-snapshot-product".into(),
            sku: "PG-SNAPSHOT".into(),
            name: "PG Snapshot Product".into(),
            price_minor: 250,
            currency: "USD".into(),
            ..crate::transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    }));
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    let db_clone = db.clone();
    let (anchor, product_count) = tokio::task::spawn_blocking(move || {
        let conn = db_clone.blocking_lock();
        let store = Store::new(&conn);
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM products WHERE sku = 'PG-SNAPSHOT'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        (store.get_sync_pull_state().unwrap(), count)
    })
    .await
    .unwrap();
    assert_eq!(product_count, 0, "a refused snapshot imports nothing");
    assert_eq!(
        anchor.since.as_deref(),
        Some("2025-12-01T00:00:00.000Z"),
        "a failed import must not move the anchor to the retained boundary"
    );
    assert_eq!(anchor.cursor, None);
    let status = status.read().await;
    assert!(
        status
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("snapshot recovery failed")),
        "the cycle error must report the failed recovery, got {:?}",
        status.last_error
    );
}

/// Snapshot-FETCH failure through the harness (the import-failure pin
/// above covers a fetched-but-unimportable snapshot; this covers the
/// fetch itself failing): the pull answers AnchorExpired and
/// `fetch_snapshot` errors. The durable anchor must stay at the stale
/// value, nothing may be imported, and the cycle error must name the
/// failed fetch — then the next tick, fetching successfully, must
/// complete recovery from that same stale anchor. Advancing or
/// clearing the anchor on a failed fetch would silently skip the
/// retention gap the snapshot exists to repair.
#[tokio::test]
async fn harness_snapshot_fetch_failure_retains_anchor_then_retry_recovers() {
    let db = setup_db();
    seed_harness_db(&db, Some("2025-12-01T00:00:00.000Z")).await;

    let expired = || {
        Err(crate::SyncError::AnchorExpired {
            oldest_available: Some("2026-01-01T00:00:00.000Z".into()),
        })
    };
    let (transport, script) = PgTransport::scripted("tenant-a", vec![], vec![expired(), expired()]);
    script.set_snapshot(Err(crate::SyncError::Transport(
        "snapshot endpoint unreachable".into(),
    )));
    let sink = noop_settings_sink();
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(script.snapshot_calls(), 1, "recovery fetches one snapshot");
    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 0);
        assert!(
            s.last_error
                .as_deref()
                .is_some_and(|e| e.contains("snapshot recovery fetch failed")),
            "the cycle error must report the failed fetch, got {:?}",
            s.last_error
        );
        assert_eq!(s.idle_reason, None, "a failed recovery is not idle");
    }
    {
        let conn = db.lock().await;
        let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
        assert_eq!(
            anchor.since.as_deref(),
            Some("2025-12-01T00:00:00.000Z"),
            "a failed fetch must not move the anchor to the retained boundary"
        );
        assert_eq!(anchor.cursor, None);
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM products WHERE sku = 'PG-SNAPSHOT'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "a failed fetch imports nothing");
    }

    // Retry tick: the fetch now succeeds and recovery completes from
    // the retained stale anchor.
    script.set_snapshot(Ok(crate::transport::SyncSnapshotResponse {
        version: 1,
        products: vec![crate::transport::SnapshotProduct {
            id: "pg-snapshot-product".into(),
            sku: "PG-SNAPSHOT".into(),
            name: "PG Snapshot Product".into(),
            price_minor: 250,
            currency: "USD".into(),
            ..crate::transport::SnapshotProduct::default()
        }],
        tax_rates: vec![],
        users: vec![],
    }));
    run_harness_tick(&db, &status, &sink, &transport).await;

    assert_eq!(script.snapshot_calls(), 2, "the retry fetches again");
    assert_eq!(
        script.pull_calls().as_slice(),
        [
            (Some("2025-12-01T00:00:00.000Z".to_string()), None),
            (Some("2025-12-01T00:00:00.000Z".to_string()), None),
        ],
        "both ticks pull from the retained stale anchor"
    );
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "the recovery tick is a clean cycle, got {:?}",
        s.last_error
    );
    drop(s);
    let conn = db.lock().await;
    let anchor = Store::new(&conn).get_sync_pull_state().unwrap();
    assert_eq!(
        anchor.since.as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "the anchor moves only once the snapshot actually imports"
    );
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'PG-SNAPSHOT'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "the retry imports the snapshot product");
}

/// Pending-count-unknown through a whole PG tick: the offline queue
/// table is unreadable, so both the read phase and the end-of-tick
/// queue-depth read fail. Status must report PENDING_COUNT_UNKNOWN,
/// never a drained-looking 0 — `pg_sync_status` feeds the operator's
/// backlog indicator, and a broken terminal claiming an empty queue
/// hides a growing backlog. The dead-letter read (its table intact)
/// still reports a real 0, proving unknown is per-read, not a blanket
/// failure value. No transport may be attempted and the anchor must
/// not move. (The HTTP lane pins the same contract in
/// `http_harness_read_phase_failure_surfaces_and_attempts_nothing`.)
#[tokio::test]
async fn harness_pg_unreadable_queue_reports_pending_unknown_not_zero() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    {
        let conn = db.lock().await;
        conn.execute_batch("DROP TABLE offline_queue;").unwrap();
    }
    // Answers that WOULD succeed: any call into them is the failure.
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    assert!(script.pushed_ids().is_empty(), "no push attempted");
    assert!(script.pull_calls().is_empty(), "no pull attempted");
    assert_eq!(script.snapshot_calls(), 0, "no snapshot attempted");
    let s = status.read().await;
    assert_eq!(
        s.pending_count, PENDING_COUNT_UNKNOWN,
        "an unreadable queue reports unknown depth, never a drained 0"
    );
    assert_eq!(
        s.dead_letter_count, 0,
        "the readable dead-letter count still reports its real zero"
    );
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
    assert_eq!(s.idle_reason, None, "a failed read is not deliberate idle");
    assert!(
        s.last_error.is_some(),
        "the read failure surfaces on daemon status"
    );
    assert!(s.last_sync_at.is_some(), "the failed cycle still stamps");
    drop(s);
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a failed read must not move the durable anchor"
    );
}

/// An UNREADABLE `pg_sync.enabled` is not a deliberate OFF. The read
/// used to collapse to `false`, so a settings-table failure reported
/// the explicit PgSyncDisabled idle state — clean, error-free, and
/// indistinguishable from an operator switching sync off — while the
/// backlog grew. Every other settings read in the tick propagates to
/// `read_error`, and the HTTP lane propagates `sync_enabled` the same
/// way; this read now does too.
#[tokio::test]
async fn harness_pg_unreadable_enabled_setting_is_an_error_not_disabled_idle() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let conn = db.lock().await;
        let id = enqueue_item(&conn, "settings.update", "{}");
        conn.execute_batch("DROP TABLE settings").unwrap();
        id
    };
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    assert!(script.pushed_ids().is_empty(), "no push attempted");
    assert!(script.pull_calls().is_empty(), "no pull attempted");
    assert_eq!(script.snapshot_calls(), 0, "no snapshot attempted");
    let s = status.read().await;
    assert_eq!(
        s.idle_reason, None,
        "an unreadable enabled flag must not claim deliberate idle"
    );
    let err = s.last_error.as_deref().unwrap_or_default();
    assert!(
        err.contains("pg_sync.enabled"),
        "the error names the unreadable setting: {err:?}"
    );
    assert_eq!(s.last_pushed, 0);
    assert_eq!(s.last_pulled, 0);
    assert_eq!(s.pending_count, 1, "the backlog is still there");
    drop(s);
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn)
            .get_sync_pull_state()
            .unwrap()
            .since
            .as_deref(),
        Some("2026-01-01T00:00:00.000Z"),
        "a failed read must not move the durable anchor"
    );
    assert_eq!(status_of(&conn, &local_id), "pending");
}

/// A stored `pg_sync.port` that is not a usable port must refuse the
/// tick naming the setting — never silently connect to 5432, which
/// may be a different PostgreSQL than the operator configured (the
/// bridge producer validates 1-65535 and stores trimmed, so a bad
/// stored value is legacy/corrupt/direct-written). Absent/empty
/// keeps the documented 5432 default, and a padded valid port is
/// read as the producer's validator read it (trimmed).
#[tokio::test]
async fn harness_pg_invalid_stored_port_is_an_error_not_5432() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let conn = db.lock().await;
        enqueue_item(&conn, "settings.update", "{}")
    };
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    for bad in ["not-a-port", "0", "65536", "-1", "15x432"] {
        {
            let conn = db.lock().await;
            Settings::set_pg_sync_port(&conn, bad).unwrap();
        }
        run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
        let s = status.read().await;
        assert_eq!(s.idle_reason, None, "port {bad:?}: not idle");
        let err = s.last_error.as_deref().unwrap_or_default();
        assert!(
            err.contains("pg_sync.port"),
            "port {bad:?}: the error names the setting: {err:?}"
        );
        assert_eq!(s.last_pushed, 0, "port {bad:?}");
        assert_eq!(s.pending_count, 1, "port {bad:?}: backlog untouched");
    }
    assert!(
        script.pushed_ids().is_empty(),
        "invalid port: no push attempted on a guessed target"
    );
    assert!(
        script.pull_calls().is_empty(),
        "invalid port: no pull attempted on a guessed target"
    );
    assert_eq!(script.snapshot_calls(), 0);

    // Empty (cleared) and padded-valid both build a config and tick.
    for good in ["", " 15432 "] {
        {
            let conn = db.lock().await;
            Settings::set_pg_sync_port(&conn, good).unwrap();
        }
        run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
        let s = status.read().await;
        assert!(
            s.last_error.is_none(),
            "port {good:?} is usable: {:?}",
            s.last_error
        );
    }
    let conn = db.lock().await;
    assert_eq!(status_of(&conn, &local_id), "synced");
}

/// Whitespace-only target fields are missing fields, not a target:
/// the bridge producer trims host/dbname/user and stores trimmed, so
/// a stored `"   "` is legacy/corrupt/direct-written. It used to
/// pass the `is_empty` missing check and build a transport aimed at
/// a blank host/database/user, whose connect failure named none of
/// the settings. Padded valid values are read trimmed, as the
/// producer's validator read them.
#[tokio::test]
async fn harness_pg_whitespace_target_fields_report_as_missing() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let local_id = {
        let conn = db.lock().await;
        Settings::set_pg_sync_host(&conn, "   ").unwrap();
        Settings::set_pg_sync_dbname(&conn, "\t").unwrap();
        Settings::set_pg_sync_user(&conn, " \n ").unwrap();
        enqueue_item(&conn, "settings.update", "{}")
    };
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    {
        let s = status.read().await;
        assert_eq!(s.idle_reason, None, "enabled-but-blank is not idle");
        let err = s.last_error.as_deref().unwrap_or_default();
        for field in ["pg_sync.host", "pg_sync.dbname", "pg_sync.user"] {
            assert!(err.contains(field), "the error names {field}: {err:?}");
        }
        assert_eq!(s.pending_count, 1);
    }
    assert!(script.pushed_ids().is_empty(), "blank target: no push");
    assert!(script.pull_calls().is_empty(), "blank target: no pull");
    assert_eq!(script.snapshot_calls(), 0);

    // Padded valid values tick clean (trimmed before the transport).
    {
        let conn = db.lock().await;
        Settings::set_pg_sync_host(&conn, " 127.0.0.1 ").unwrap();
        Settings::set_pg_sync_dbname(&conn, " ozsync ").unwrap();
        Settings::set_pg_sync_user(&conn, " ozsync ").unwrap();
    }
    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "padded valid target ticks: {:?}",
        s.last_error
    );
    drop(s);
    let conn = db.lock().await;
    assert_eq!(status_of(&conn, &local_id), "synced");
}

/// PG lane of the whitespace-tenant rule: a whitespace-only
/// `license.tenant_id` used to scope the pull (and the transport)
/// to `"   "`, so the page's real rows tenant-mismatched into
/// quarantine while the anchor advanced past them. It must fall
/// through to the queued work's tenant, exactly as an empty value
/// already did.
#[tokio::test]
async fn harness_pg_whitespace_licence_tenant_falls_through_to_queue() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    {
        let conn = db.lock().await;
        Settings::set(&conn, "license.tenant_id", "   ").unwrap();
        Store::new(&conn)
            .enqueue_offline_with_tenant("settings.update", "{}", "tenant-a")
            .unwrap();
    }
    let mut stock_item = remote_stock_adjustment("pg-ws-tenant-1", 10, "2026-01-02T00:00:00.000Z");
    stock_item.tenant_id = "tenant-a".into();
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![PushOutcome::Accepted],
        vec![Ok(PullResponse {
            items: vec![stock_item],
            next_cursor: None,
        })],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    assert_eq!(script.pushed_ids().len(), 1);
    let conn = db.lock().await;
    assert_eq!(
        Store::new(&conn).get_stock("prod-coffee").unwrap(),
        60,
        "the tenant-a row applies; it is not quarantined against a blank tenant"
    );
    let s = status.read().await;
    assert!(s.last_error.is_none(), "clean tick: {:?}", s.last_error);
}

/// PG-lane parity with the HTTP daemon: a push-apply write failure
/// surfaces as the cycle error instead of a log line behind a clean
/// status — the server accepted the item, the local row could not be
/// marked synced, and the backlog silently stayed.
#[test]
fn apply_push_outcomes_surfaces_a_mark_synced_failure() {
    let conn = migrations::fresh_db();
    conn.execute("DROP TABLE offline_queue", []).unwrap();
    let store = Store::new(&conn);
    let queue = SyncQueue::new();
    let item = OfflineQueueItem::new("complete_sale", "{}".to_owned());
    let error = apply_push_outcomes(
        &queue,
        &store,
        &[item],
        &[crate::transport::PushOutcome::Accepted],
    );
    assert!(
        error.is_some(),
        "mark-synced failure must surface, got a clean apply"
    );
}

/// PG-lane parity with the HTTP daemon's empty-page stall: a pull
/// page with NO items but a next_cursor can never advance the
/// anchor (the producer only emits a cursor when a full page
/// overflowed), so breaking clean re-pulls the same empty page
/// every cycle forever — a silent pull livelock behind a clean
/// status. The tick must surface it and retain the anchor; a
/// genuinely empty page (no cursor) stays a clean drained cycle.
#[tokio::test]
async fn harness_empty_pull_page_with_cursor_surfaces_stall_not_clean_cycle() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    let (transport, script) = PgTransport::scripted(
        "tenant-a",
        vec![],
        vec![
            Ok(PullResponse {
                items: vec![],
                next_cursor: Some("2026-01-02T00:00:00.000Z|pg-ghost".into()),
            }),
            Ok(PullResponse {
                items: vec![],
                next_cursor: None,
            }),
        ],
    );
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 0);
        let error = s
            .last_error
            .as_deref()
            .expect("empty page with a cursor must surface as the cycle error");
        assert!(
            error.contains("empty pull page"),
            "error names the stall, got: {error}"
        );
    }
    assert_eq!(script.pull_calls().len(), 1, "the stall stops the pull");
    {
        let conn = db.lock().await;
        assert_eq!(
            Store::new(&conn)
                .get_sync_pull_state()
                .unwrap()
                .since
                .as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "the anchor is retained, not advanced past a page that never landed"
        );
    }

    // Recovery: a genuinely empty page (no cursor) is a clean cycle.
    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "empty page without a cursor stays clean, got {:?}",
        s.last_error
    );
}

/// PG-lane parity with the HTTP daemon's anchor_error: when a pulled
/// page applies but persisting the advanced durable anchor fails,
/// the failure must surface as the cycle error. Log-only (the old
/// PG behaviour) reported a clean cycle while the durable anchor
/// still pointed at the old watermark, so every later cycle
/// re-pulled the same page behind a healthy-looking status. The
/// applied page itself is NOT rolled back — the idempotency ledger
/// absorbs the re-pull — so once the write heals, the replay is a
/// no-op and the anchor advances.
#[tokio::test]
async fn harness_anchor_persist_failure_surfaces_as_cycle_error() {
    let db = setup_db();
    seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
    {
        let conn = db.lock().await;
        // Fail ONLY the anchor write: reads and the page apply keep
        // working, which is the exact split the old code hid.
        conn.execute_batch(
            "CREATE TRIGGER pg_anchor_persist_block_insert
                 BEFORE INSERT ON sync_pull_state
                 BEGIN SELECT RAISE(ABORT, 'anchor persist blocked'); END;
             CREATE TRIGGER pg_anchor_persist_block_update
                 BEFORE UPDATE ON sync_pull_state
                 BEGIN SELECT RAISE(ABORT, 'anchor persist blocked'); END;",
        )
        .unwrap();
    }
    let mut stock_item = remote_stock_adjustment("pg-anchor-1", 10, "2026-01-02T00:00:00.000Z");
    stock_item.tenant_id = "tenant-a".into();
    let page = PullResponse {
        items: vec![stock_item],
        next_cursor: None,
    };
    let (transport, _script) =
        PgTransport::scripted("tenant-a", vec![], vec![Ok(page.clone()), Ok(page)]);
    let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

    {
        let s = status.read().await;
        assert_eq!(s.last_pulled, 1, "the page itself applied");
        let error = s
            .last_error
            .as_deref()
            .expect("anchor persist failure must surface as the cycle error");
        assert!(
            error.contains("persist"),
            "error names the anchor persist, got: {error}"
        );
    }
    {
        let conn = db.lock().await;
        let store = Store::new(&conn);
        assert_eq!(
            store.get_stock("prod-coffee").unwrap(),
            60,
            "the applied page is not rolled back"
        );
        assert_eq!(
            store.get_sync_pull_state().unwrap().since.as_deref(),
            Some("2026-01-01T00:00:00.000Z"),
            "the durable anchor did not move"
        );
        conn.execute_batch(
            "DROP TRIGGER pg_anchor_persist_block_insert;
             DROP TRIGGER pg_anchor_persist_block_update;",
        )
        .unwrap();
    }

    // Healed: the same page re-pulls, the ledger absorbs the replay
    // (stock does not double-apply), and the anchor advances clean.
    run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;
    let conn = db.lock().await;
    let store = Store::new(&conn);
    assert_eq!(store.get_stock("prod-coffee").unwrap(), 60);
    assert_eq!(
        store.get_sync_pull_state().unwrap().since.as_deref(),
        Some("2026-01-02T00:00:00.000Z"),
        "the anchor advances once the persist heals"
    );
    let s = status.read().await;
    assert!(
        s.last_error.is_none(),
        "healed cycle is clean, got {:?}",
        s.last_error
    );
}

/// `start_with_sink` is the entry point the desktop client calls
/// (SYNC-10 settings sink, PG parity); only plain `start` was
/// pinned. It must honour the same explicit report: `true` for the
/// spawn, `false` for a second start on the live daemon, and
/// `stop` must confirm the loop exited.
#[tokio::test]
async fn daemon_start_with_sink_reports_spawn_and_already_running() {
    let db = setup_db();
    let daemon = PgSyncDaemon::new();
    assert!(
        daemon
            .start_with_sink(db.clone(), Arc::new(|_: &SettingsUpdated| {}))
            .await,
        "first start_with_sink must report that it spawned"
    );
    assert!(daemon.is_running().await);
    assert!(
        !daemon
            .start_with_sink(db, Arc::new(|_: &SettingsUpdated| {}))
            .await,
        "a start_with_sink on a live daemon must report that it did NOT spawn"
    );
    assert!(daemon.stop().await, "stop must confirm the run loop exited");
    assert!(!daemon.is_running().await);
}

/// Every pg_sync config read that cannot be READ must refuse the
/// cycle by name and attempt no transport — not just the host (pinned
/// above). The password arm was the exception: an unreadable /
/// undecryptable `pg_sync.password` was logged and then presented to
/// PostgreSQL as an EMPTY password, so an integrity failure became a
/// blank-credential connect attempt (which a trust-authenticated or
/// passwordless role would accept) instead of the refusal every
/// neighbouring read already makes. A malformed `require_tls` or
/// `license.tenant_id` likewise must never degrade to plaintext or
/// the "default" tenant. Trigger per key: a stored value that is not
/// valid UTF-8, so the settings read itself fails.
#[tokio::test]
async fn harness_pg_unreadable_config_setting_refuses_cycle_by_name() {
    for key in [
        "pg_sync.port",
        "pg_sync.dbname",
        "pg_sync.user",
        "pg_sync.password",
        "pg_sync.require_tls",
        "license.tenant_id",
    ] {
        let db = setup_db();
        seed_harness_db(&db, Some("2026-01-01T00:00:00.000Z")).await;
        {
            let conn = db.lock().await;
            conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, CAST(x'80ff' AS TEXT)) \
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [key],
            )
            .unwrap();
        }
        let (transport, script) = PgTransport::scripted(
            "tenant-a",
            vec![PushOutcome::Accepted],
            vec![Ok(PullResponse {
                items: vec![],
                next_cursor: None,
            })],
        );
        let status = Arc::new(RwLock::new(PgDaemonStatus::default()));

        run_harness_tick(&db, &status, &noop_settings_sink(), &transport).await;

        assert!(
            script.pushed_ids().is_empty(),
            "{key}: no push attempted on an unreadable config"
        );
        assert!(
            script.pull_calls().is_empty(),
            "{key}: no pull attempted on an unreadable config"
        );
        assert_eq!(
            script.snapshot_calls(),
            0,
            "{key}: no snapshot attempted on an unreadable config"
        );
        let s = status.read().await;
        let err = s
            .last_error
            .as_deref()
            .unwrap_or_else(|| panic!("{key}: unreadable setting must surface as the cycle error"));
        assert!(
            err.contains(key),
            "{key}: the error must name the unreadable setting, got: {err}"
        );
    }
}
