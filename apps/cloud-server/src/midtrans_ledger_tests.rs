use super::*;

fn fresh_db() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

fn ledger() -> LedgerDb {
    LedgerDb {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: None,
    }
}

#[tokio::test]
async fn record_and_lookup_roundtrip() {
    let l = ledger();
    l.record_issue("QRIS-o1", "tenant-A", "sale-1", 15000, "IDR")
        .await
        .unwrap();
    let e = l.lookup("QRIS-o1").await.unwrap().expect("row present");
    assert_eq!(e.tenant_id, "tenant-A");
    assert_eq!(e.sale_id, "sale-1");
    assert_eq!(e.amount_minor, 15000);
    assert_eq!(e.status, "issued");
}

#[tokio::test]
async fn lookup_unknown_order_is_none() {
    assert!(ledger().lookup("QRIS-nope").await.unwrap().is_none());
}

/// A query FAILURE is not a missing row. The pair with the test above is the
/// rule: `None` means "this order is not ours", and the webhook turns that into
/// `{status: ignored, reason: unmatched_order_id}`; `Err` means "we could not
/// find out", which is the only honest answer when the read itself broke.
///
/// **The consequence is money-shaped and sender-visible.** `lookup` had one
/// SQLite arm that ended in `.ok()` and handed back `Ok(None)` for BOTH outcomes,
/// while the Postgres arm in the same function already propagated the same
/// failure as `Err`. So a broken table, a column mismatch, a corrupt page or a
/// locked database told Midtrans "we do not know this order" about a row that
/// exists — and the settlement it describes was never applied, with no signal
/// anywhere that anything had gone wrong.
///
/// The failure is manufactured by dropping the table AFTER the row is written, so
/// the test cannot be satisfied by an order id that simply was never recorded.
#[tokio::test]
async fn a_broken_query_is_an_error_not_a_missing_row() {
    let l = ledger();
    l.record_issue("QRIS-broken", "tenant-A", "sale-broken", 15000, "IDR")
        .await
        .unwrap();
    // The row is real, so "no ledger row" is not available as an explanation.
    assert!(
        l.lookup("QRIS-broken").await.unwrap().is_some(),
        "the row must exist before the schema is broken, or this case passes for
        the wrong reason"
    );

    {
        let conn = l.db.lock().await;
        conn.execute("DROP TABLE midtrans_transactions", [])
            .expect("drop the ledger table");
    }

    let outcome = l.lookup("QRIS-broken").await;
    assert!(
        outcome.is_err(),
        "a failed read must not be reported as an absent row: the caller answers
        Midtrans with unmatched_order_id and silently drops the settlement"
    );
    let msg = outcome.unwrap_err();
    assert!(
        msg.starts_with("ledger lookup:"),
        "the error must be attributed to the lookup, as the Postgres arm already
        does, so a failure is traceable: got {msg:?}"
    );
}

/// A collision is still REFUSED — the invariant the replay case must not have
/// relaxed.
///
/// **Read with the test below, because the pair is the rule.** `record_issue`
/// became idempotent for a RETRY under R9(a) (2026-09-25), and the risk of that
/// change is exactly that "idempotent" quietly becomes "overwrite": two different
/// charges claiming one `order_id` must never merge, or one sale's settlement is
/// attributed to another. This case supplies DIFFERENT tenant, sale and amount for
/// the same key, which is the collision, and it must still fail. The case below
/// supplies IDENTICAL facts, which is the replay, and it must succeed. A future
/// edit that makes both succeed, or both fail, breaks one of the two and is caught
/// here.
#[tokio::test]
async fn duplicate_order_id_is_rejected_not_merged() {
    let l = ledger();
    l.record_issue("QRIS-dup", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap();
    assert!(
        l.record_issue("QRIS-dup", "tenant-B", "sale-2", 9999, "IDR")
            .await
            .is_err(),
        "a different charge under the same order_id must not be merged into it"
    );
    let e = l.lookup("QRIS-dup").await.unwrap().unwrap();
    assert_eq!(
        e.tenant_id, "tenant-A",
        "the first charge must be untouched"
    );
    assert_eq!(e.sale_id, "sale-1");
    assert_eq!(e.amount_minor, 1000);
}

/// A RETRY of the same charge is absorbed, not reported as a failure.
///
/// **This is the case R9(a) turned from a 500 into a success.** Once the gateway
/// key is derived from `sale_id`, a timeout-plus-retry reaches the server with the
/// SAME `order_id` — and before this change the ledger's bare INSERT answered
/// `UNIQUE constraint failed`, so the endpoint replied
/// `500 charge issued but not journaled` for a charge that was live AND correctly
/// journaled. The caller was told to reconcile manually a row that was already
/// right.
///
/// Same four facts, twice: the second call must be a no-op success, and the stored
/// row must be the one the first call wrote.
#[tokio::test]
async fn identical_retry_is_absorbed_as_a_replay() {
    let l = ledger();
    l.record_issue("QRIS-replay", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap();
    l.record_issue("QRIS-replay", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .expect("a replay of the same charge must succeed, not collide");
    let e = l.lookup("QRIS-replay").await.unwrap().unwrap();
    assert_eq!(e.tenant_id, "tenant-A");
    assert_eq!(e.sale_id, "sale-1");
    assert_eq!(e.amount_minor, 1000);
    assert_eq!(
        e.status, "issued",
        "a replay must not move the row's status"
    );
}

#[tokio::test]
async fn mark_status_records_non_terminal() {
    let l = ledger();
    l.record_issue("QRIS-o2", "tenant-A", "sale-2", 2000, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-o2", "tenant-A", "expire")
        .await
        .unwrap();
    assert_eq!(l.lookup("QRIS-o2").await.unwrap().unwrap().status, "expire");
}

#[tokio::test]
async fn settled_row_never_downgrades() {
    // Notifications can arrive out of order; settlement must win over a
    // late expire/cancel so the anomaly is observable, not destructive.
    let l = ledger();
    l.record_issue("QRIS-o3", "tenant-A", "sale-3", 3000, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-o3", "tenant-A", "settlement")
        .await
        .unwrap();
    l.mark_status("QRIS-o3", "tenant-A", "expire")
        .await
        .unwrap();
    assert_eq!(
        l.lookup("QRIS-o3").await.unwrap().unwrap().status,
        "settlement"
    );
}

#[tokio::test]
async fn mark_status_scoped_by_order_id_only() {
    let l = ledger();
    l.record_issue("QRIS-x", "tenant-A", "sale-x", 10, "IDR")
        .await
        .unwrap();
    l.record_issue("QRIS-y", "tenant-B", "sale-y", 20, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-x", "tenant-A", "capture")
        .await
        .unwrap();
    assert_eq!(l.lookup("QRIS-y").await.unwrap().unwrap().status, "issued");
}

/// An `amount_mismatch` row is NOT overwritten by a later notification.
///
/// **This pins a discrepancy the code carries and the tests do not cover.**
/// `webhooks/midtrans.rs:352-354` treats THREE statuses as terminal when deciding
/// whether a redelivery is "already processed": `settlement`, `capture`, **and**
/// `amount_mismatch`. But `MarkStatus`'s SQL guard protects only two of them
/// (`midtrans_ledger.rs:335`, `:352`: `status NOT IN ('settlement', 'capture')`).
///
/// **The consequence is money-shaped.** `amount_mismatch` is the flag that says *a
/// correctly-signed settlement disagreed with what we charged*. A later notification
/// — Midtrans redelivers, and a `pending` or `expire` follow-up is ordinary —
/// overwrites the row, and the incident stops being visible to anyone reading the
/// ledger. The discrepancy does not disappear; only the record of it does.
///
/// The test drives the LEDGER directly rather than the webhook, because the guard
/// is `mark_status`'s: routing through the webhook would also exercise the
/// already-processed short-circuit, and a test that fails for the wrong reason is
/// not a test of the guard.
#[tokio::test]
async fn amount_mismatch_is_never_overwritten_by_a_later_status() {
    let l = ledger();
    l.record_issue("QRIS-mm", "tenant-A", "sale-mm", 15000, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-mm", "tenant-A", "amount_mismatch")
        .await
        .unwrap();
    assert_eq!(
        l.lookup("QRIS-mm").await.unwrap().unwrap().status,
        "amount_mismatch",
        "the mismatch must be recorded"
    );

    // A later, ordinary lifecycle notification. It must NOT erase the incident.
    l.mark_status("QRIS-mm", "tenant-A", "expire")
        .await
        .unwrap();
    assert_eq!(
        l.lookup("QRIS-mm").await.unwrap().unwrap().status,
        "amount_mismatch",
        "an amount mismatch is terminal: a later notification must not erase the record of a signed-amount discrepancy"
    );
}

// ── The terminal set is defined twice and must stay one set ────────────

/// The ledger guard and the webhook's already-processed check list the SAME
/// terminal statuses.
///
/// **This is the guard for `16a2f454c`, written because the defect it fixed was a
/// DRIFT, not a mistake.** The terminal set has two definitions in two files:
/// `mark_status`'s SQL guard (which protects a row from being overwritten) and the
/// webhook's `already_processed` check (which decides a redelivery needs no work).
/// They were `settlement`/`capture` and `settlement`/`capture`/`amount_mismatch` —
/// so a mismatch row was overwritable by any later notification, erasing the record
/// of a signed-amount discrepancy while the discrepancy itself remained.
///
/// The two sites are correct now, and neither test in this file would notice if one
/// drifted again: each exercises its OWN site. So the agreement itself is asserted
/// here, by reading both definitions out of source. Read rather than exercised,
/// because the property is *"these two lists are the same list"* and no single
/// runtime path can observe both.
///
/// If this fails after a deliberate change, update BOTH sites — and check the two
/// module docs (`midtrans_ledger.rs`, `webhooks/midtrans.rs`), which state the set
/// in prose as well.
#[test]
fn the_terminal_status_set_is_defined_once_in_effect() {
    // Paths are relative to THIS file, which sits in `src/` beside the ledger
    // module and above `webhooks/`.
    let ledger = include_str!("midtrans_ledger.rs");
    let webhook = include_str!("webhooks/midtrans.rs");

    // Every quoted status in the ledger's SQL guards.
    const GUARD: &str = "status NOT IN (";
    let mut guard_sets: Vec<&str> = Vec::new();
    let mut rest = ledger;
    while let Some(i) = rest.find(GUARD) {
        let after = &rest[i + GUARD.len()..];
        let end = after.find(')').expect("guard list must close");
        guard_sets.push(&after[..end]);
        rest = &after[end..];
    }
    assert_eq!(
        guard_sets.len(),
        2,
        "expected exactly two SQL guard arms (Postgres + SQLite); found {}. If a third was added, keep it in step with the others and update this count.",
        guard_sets.len()
    );
    // Both arms must agree with each other first — the PG/SQLite split is itself a
    // place where they could diverge.
    assert_eq!(
        guard_sets[0], guard_sets[1],
        "the Postgres and SQLite arms of the ledger guard disagree"
    );

    // The statuses the webhook treats as already-processed.
    let webhook_set = [
        "settlement",
        "capture",
        "amount_mismatch",
        "refund",
        "partial_refund",
        "chargeback",
        "partial_chargeback",
        "void",
    ];
    for status in webhook_set {
        assert!(
            guard_sets[0].contains(&format!("'{status}'")),
            "the webhook treats `{status}` as terminal but the ledger guard does not, so a row in that status can be overwritten. Guard reads: {}",
            guard_sets[0]
        );
    }
    // And the guard must not protect something the webhook does not know about —
    // the other direction, which would mean a row that can never be updated.
    for quoted in guard_sets[0].split(',') {
        let name = quoted.trim().trim_matches('\'');
        assert!(
            webhook_set.contains(&name),
            "the ledger guard protects `{name}`, which the webhook's already-processed check does not list. Add it there or remove it here."
        );
    }
    // The webhook's own comparison must actually name all three. It goes
    // through `is_terminal_ledger_status` now (extracted from the handler
    // for complexity), so pin the call site AND the helper's definition:
    // the helper must compose the settled pair with `amount_mismatch`,
    // and the settled pair must still be named literally.
    assert!(
        webhook.contains("is_terminal_ledger_status(&entry.status)"),
        "the webhook no longer gates already-processed on the terminal set"
    );
    let terminal_fn = webhook
        .split("fn is_terminal_ledger_status")
        .nth(1)
        .expect("terminal-status helper must exist");
    assert!(
        terminal_fn.contains("is_settlement_status(status)"),
        "the terminal set no longer includes the settled statuses"
    );
    assert!(
        terminal_fn.contains("status == \"amount_mismatch\""),
        "the terminal set no longer includes `amount_mismatch`"
    );
    for status in [
        "refund",
        "partial_refund",
        "chargeback",
        "partial_chargeback",
        "void",
    ] {
        assert!(
            terminal_fn.contains(&format!("status == \"{status}\"")),
            "the terminal set no longer includes `{status}`: a settlement \
             delivered after a money-back notification would finalize a \
             sale whose payment was returned"
        );
    }
    let settlement_fn = webhook
        .split("fn is_settlement_status")
        .nth(1)
        .expect("settlement-status helper must exist")
        .split("\n}\n")
        .next()
        .expect("settlement-status helper body");
    for status in ["settlement", "capture"] {
        assert!(
            settlement_fn.contains(&format!("status == \"{status}\"")),
            "the webhook no longer compares against `{status}`"
        );
    }
}

// ── State pins: replay matrix, terminal transitions, error doors ──

/// Each replay field is load-bearing on its own: a collision in
/// ANY ONE of tenant/sale/amount/currency refuses, not only when
/// several differ at once. A field dropped from the comparison
/// would silently re-point a settlement.
#[tokio::test]
async fn single_field_collisions_each_refuse() {
    for (tenant, sale, amount, currency) in [
        ("tenant-B", "sale-1", 1000, "IDR"),
        ("tenant-A", "sale-2", 1000, "IDR"),
        ("tenant-A", "sale-1", 1001, "IDR"),
        ("tenant-A", "sale-1", 1000, "USD"),
    ] {
        let l = ledger();
        l.record_issue("QRIS-one", "tenant-A", "sale-1", 1000, "IDR")
            .await
            .unwrap();
        let err = l
            .record_issue("QRIS-one", tenant, sale, amount, currency)
            .await
            .unwrap_err();
        assert!(
            err.contains("collision"),
            "({tenant},{sale},{amount},{currency}) must collide: {err}"
        );
        let e = l.lookup("QRIS-one").await.unwrap().unwrap();
        assert_eq!(e.tenant_id, "tenant-A");
        assert_eq!(e.amount_minor, 1000);
        assert_eq!(e.currency, "IDR");
    }
}

/// A replay arriving AFTER settlement (the retry that timed out
/// twice) must not reset the row to `issued`: the money already
/// arrived and the status is the already-processed gate.
#[tokio::test]
async fn replay_after_settlement_keeps_terminal_status() {
    let l = ledger();
    l.record_issue("QRIS-late", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-late", "tenant-A", "settlement")
        .await
        .unwrap();
    l.record_issue("QRIS-late", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .expect("identical replay still succeeds");
    assert_eq!(
        l.lookup("QRIS-late").await.unwrap().unwrap().status,
        "settlement",
        "a replay must never resurrect a settled row to issued"
    );
}

/// `capture` is terminal too, and terminal-vs-terminal does not
/// move: the first terminal verdict stands.
#[tokio::test]
async fn capture_is_terminal_against_later_settlement() {
    let l = ledger();
    l.record_issue("QRIS-cap", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap();
    l.mark_status("QRIS-cap", "tenant-A", "capture")
        .await
        .unwrap();
    l.mark_status("QRIS-cap", "tenant-A", "settlement")
        .await
        .unwrap();
    l.mark_status("QRIS-cap", "tenant-A", "pending")
        .await
        .unwrap();
    assert_eq!(
        l.lookup("QRIS-cap").await.unwrap().unwrap().status,
        "capture"
    );
}

/// Non-terminal transitions are free in both directions (pending
/// after expire is a redelivery order Midtrans really sends), and
/// the last one wins until a terminal status lands.
#[tokio::test]
async fn non_terminal_statuses_move_freely_until_terminal() {
    let l = ledger();
    l.record_issue("QRIS-move", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap();
    for status in ["pending", "expire", "pending", "deny"] {
        l.mark_status("QRIS-move", "tenant-A", status)
            .await
            .unwrap();
        assert_eq!(l.lookup("QRIS-move").await.unwrap().unwrap().status, status);
    }
}

/// mark_status on an order this server never issued is a no-op
/// success that creates nothing: the webhook gates on lookup
/// first, and a stray mark must not fabricate a ledger row.
#[tokio::test]
async fn mark_status_unknown_order_creates_nothing() {
    let l = ledger();
    l.mark_status("QRIS-ghost", "tenant-A", "settlement")
        .await
        .unwrap();
    assert!(l.lookup("QRIS-ghost").await.unwrap().is_none());
}

/// Write doors on a broken schema error with attribution, like
/// the lookup door: record_issue and mark_status must not report
/// success for writes that never landed.
#[tokio::test]
async fn write_doors_on_broken_schema_error() {
    let l = ledger();
    {
        let conn = l.db.lock().await;
        conn.execute("DROP TABLE midtrans_transactions", [])
            .unwrap();
    }
    let err = l
        .record_issue("QRIS-x", "tenant-A", "sale-1", 1000, "IDR")
        .await
        .unwrap_err();
    assert!(err.starts_with("ledger insert:"), "attributed: {err}");
    let err = l
        .mark_status("QRIS-x", "tenant-A", "pending")
        .await
        .unwrap_err();
    assert!(err.starts_with("ledger mark:"), "attributed: {err}");
}

/// check_replay's vanished-row arm: a row that disappears between
/// the insert conflict and the replay read is a collision, never
/// a success for a write that is not there.
#[test]
fn check_replay_vanished_row_is_a_collision() {
    let err = check_replay(None, "QRIS-gone", "tenant-A", "sale-1", 1000, "IDR").unwrap_err();
    assert!(err.contains("disappeared"), "named: {err}");
    assert!(
        check_replay(
            Some(("tenant-A".into(), "sale-1".into(), 1000, "IDR".into())),
            "QRIS-ok",
            "tenant-A",
            "sale-1",
            1000,
            "IDR",
        )
        .is_ok()
    );
}

/// Lookup returns every recorded field verbatim, including the
/// order_id and currency the roundtrip test does not assert.
#[tokio::test]
async fn lookup_returns_all_fields_verbatim() {
    let l = ledger();
    l.record_issue("QRIS-full", "tenant-A", "sale-9", 42, "IDR")
        .await
        .unwrap();
    let e = l.lookup("QRIS-full").await.unwrap().unwrap();
    assert_eq!(e.order_id, "QRIS-full");
    assert_eq!(e.currency, "IDR");
    assert_eq!(e.amount_minor, 42);
}

// ── PostgreSQL arms ─────────────────────────────────────────────────────
//
// Every test above exercises the SQLite arm (`pg: None`). The Postgres
// arms of `record_issue` / `lookup` / `mark_status` are the production
// money path on a PG deployment and had no executed coverage: the
// replay-vs-collision verdict, the resolver-scoped pre-tenant lookup and
// the three-status terminal guard were only ever proven against SQLite,
// so a PG-only divergence (RLS scoping, `ON CONFLICT` shape, parameter
// typing) would ship silently. These mirror the SQLite pins against a
// real Postgres, following the crate's established skip pattern: ignored
// without the `pg-tests` feature, loud failure with it when the resource
// is unreachable.

/// Build a `LedgerDb` on the Postgres arm, or `None` when Postgres is
/// unreachable (the caller then returns, per the skip pattern).
/// Env var naming the Postgres test database (see the skip pattern above).
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn pg_ledger() -> Option<LedgerDb> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 4, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(crate::db::DbPool::Sqlite(_)) => {
            eprintln!("PG integration test skipped: OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(not(feature = "pg-tests"))]
            return None;
        }
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            return None;
        }
    };
    Some(LedgerDb {
        db: Arc::new(Mutex::new(fresh_db())),
        pg: Some(pool),
    })
}

/// Order/tenant ids unique to this process and test, so parallel tests
/// sharing one database never collide on the ledger primary key.
fn pg_ids(tag: &str) -> (String, String) {
    let pid = std::process::id();
    (
        format!("QRIS-pg-{tag}-{pid}"),
        format!("tenant-pg-{tag}-{pid}"),
    )
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_record_and_lookup_roundtrip() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("roundtrip");
    l.record_issue(&order, &tenant, "sale-pg-1", 27500, "IDR")
        .await
        .unwrap();
    let e = l.lookup(&order).await.unwrap().expect("row present");
    assert_eq!(e.order_id, order);
    assert_eq!(e.tenant_id, tenant);
    assert_eq!(e.sale_id, "sale-pg-1");
    assert_eq!(e.amount_minor, 27500);
    assert_eq!(e.currency, "IDR");
    assert_eq!(e.status, "issued");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_lookup_unknown_order_is_none() {
    let Some(l) = pg_ledger().await else { return };
    let (order, _tenant) = pg_ids("unknown");
    assert!(l.lookup(&order).await.unwrap().is_none());
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_identical_retry_is_absorbed_as_a_replay() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("replay");
    l.record_issue(&order, &tenant, "sale-pg-2", 15000, "IDR")
        .await
        .unwrap();
    // The timeout-plus-retry shape: same order_id, same facts.
    l.record_issue(&order, &tenant, "sale-pg-2", 15000, "IDR")
        .await
        .expect("identical retry is a replay, not an error");
    let e = l.lookup(&order).await.unwrap().expect("row present");
    assert_eq!(e.amount_minor, 15000);
    assert_eq!(e.status, "issued");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_replay_after_settlement_keeps_terminal_status() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("replay-settled");
    l.record_issue(&order, &tenant, "sale-pg-3", 15000, "IDR")
        .await
        .unwrap();
    l.mark_status(&order, &tenant, "settlement").await.unwrap();
    l.record_issue(&order, &tenant, "sale-pg-3", 15000, "IDR")
        .await
        .expect("replay after settlement is still absorbed");
    let e = l.lookup(&order).await.unwrap().expect("row present");
    assert_eq!(e.status, "settlement", "replay must not reset the row");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_collision_is_refused_and_original_row_unchanged() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("collision");
    l.record_issue(&order, &tenant, "sale-pg-4", 15000, "IDR")
        .await
        .unwrap();
    // Same order_id, different amount: a second charge claiming the key.
    let err = l
        .record_issue(&order, &tenant, "sale-pg-4", 99999, "IDR")
        .await
        .expect_err("differing amount on the same order_id must refuse");
    assert!(
        err.contains("collision") || err.contains("disappeared"),
        "refusal names the collision, got: {err}"
    );
    // Same order_id, different tenant: re-pointing across tenants refuses.
    let other_tenant = format!("{tenant}-other");
    assert!(
        l.record_issue(&order, &other_tenant, "sale-pg-4", 15000, "IDR")
            .await
            .is_err(),
        "cross-tenant re-point must refuse"
    );
    let e = l.lookup(&order).await.unwrap().expect("row present");
    assert_eq!(e.tenant_id, tenant);
    assert_eq!(e.amount_minor, 15000);
    assert_eq!(e.status, "issued");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_mark_status_terminal_guard() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("terminal");
    l.record_issue(&order, &tenant, "sale-pg-5", 15000, "IDR")
        .await
        .unwrap();
    // Non-terminal statuses move freely.
    l.mark_status(&order, &tenant, "pending").await.unwrap();
    assert_eq!(l.lookup(&order).await.unwrap().unwrap().status, "pending");
    // Settlement is terminal: a later expire must not downgrade it.
    l.mark_status(&order, &tenant, "settlement").await.unwrap();
    l.mark_status(&order, &tenant, "expire").await.unwrap();
    assert_eq!(
        l.lookup(&order).await.unwrap().unwrap().status,
        "settlement",
        "settled row never downgrades"
    );
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_amount_mismatch_is_never_overwritten() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("mismatch");
    l.record_issue(&order, &tenant, "sale-pg-6", 15000, "IDR")
        .await
        .unwrap();
    l.mark_status(&order, &tenant, "amount_mismatch")
        .await
        .unwrap();
    // A redelivered settlement must not erase the incident record.
    l.mark_status(&order, &tenant, "settlement").await.unwrap();
    assert_eq!(
        l.lookup(&order).await.unwrap().unwrap().status,
        "amount_mismatch",
        "incident status is terminal on the PG arm too"
    );
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_capture_is_terminal_against_later_settlement() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("capture");
    l.record_issue(&order, &tenant, "sale-pg-7", 15000, "IDR")
        .await
        .unwrap();
    l.mark_status(&order, &tenant, "capture").await.unwrap();
    l.mark_status(&order, &tenant, "settlement").await.unwrap();
    assert_eq!(l.lookup(&order).await.unwrap().unwrap().status, "capture");
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_mark_status_unknown_order_creates_nothing() {
    let Some(l) = pg_ledger().await else { return };
    let (order, tenant) = pg_ids("mark-unknown");
    l.mark_status(&order, &tenant, "settlement").await.unwrap();
    assert!(
        l.lookup(&order).await.unwrap().is_none(),
        "marking an unknown order must not fabricate a row"
    );
}
