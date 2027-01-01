use super::*;
use crate::inventory::{CANONICAL_DEFAULT_LOCATION_UUID, LocationId};
use crate::migrations;
use rusqlite::Connection;

/// A provisioned store database.
///
/// ADR #56 §2.6 stopped the baseline migration seeding the `Default Store`
/// location, the five `default-*` workspaces and the BOOTSTRAP_FREE
/// subscription — `provision_device` creates them now, in one transaction.
/// These tests exercise layers BELOW provisioning, so they run against what
/// provisioning produces. See `migrations::seed_provisioned_baseline`.
fn fresh() -> Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    // Plus a workspace instance whose id is literally `default`: the settlement
    // doors here are called with `None` for `workspace_instance_id`, which becomes
    // this literal (`sales_lifecycle.rs:225`), and `seed_provisioned_baseline` seeds
    // `default-restaurant-pos` and friends but NOT a bare `default`. Without the row
    // the doors used to fall back to the canonical default location on the resulting
    // `NotFound`; they now PROPAGATE it, exactly as the four bridge callers always
    // have, so the fixture must supply the instance the tests actually resolve.
    conn.execute(
        "INSERT INTO workspace_instances (id, type_key, location_id, name, status, last_accessed_at) \
         VALUES ('default', 'store-pos', 'default', 'Default', 'active', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .expect("seed the literal 'default' workspace instance these doors resolve");
    conn
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_pending_and_synced(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at) VALUES
            ('oq-1', 'sale.create', '{\"total\":100}', 'pending', 0, '', '2025-01-01T12:00:00.000Z', ''),
            ('oq-2', 'product.update', '{}', 'pending', 2, 'timeout', '2025-01-01T12:05:00.000Z', ''),
            ('oq-3', 'sale.void', '{\"id\":\"s-1\"}', 'synced', 0, '', '2025-01-01T11:00:00.000Z', '2025-01-01T11:01:00.000Z'),
            ('oq-4', 'sale.create', '{\"total\":200}', 'failed', 3, 'server error', '2025-01-01T10:00:00.000Z', '');"
    ).unwrap();
}

// ── Enqueue ─────────────────────────────────────────────────────

#[test]
fn enqueue_offline_creates_pending_item() {
    let conn = fresh();
    let s = store(&conn);
    let item = s.enqueue_offline("sale.create", "{\"total\":50}").unwrap();
    assert_eq!(item.action, "sale.create");
    assert_eq!(item.payload, "{\"total\":50}");
    assert_eq!(item.status, OfflineQueueStatus::Pending);
    assert_eq!(item.retry_count, 0);
    assert!(!item.id.is_empty());
    assert!(!item.created_at.is_empty());
}

#[test]
fn enqueue_offline_persists_to_db() {
    let conn = fresh();
    let s = store(&conn);
    s.enqueue_offline("sale.create", "{}").unwrap();

    let items = s.list_all_offline().unwrap();
    assert_eq!(items.len(), 1);
}

/// SYNC-10 tablet parity: a local settings write must enqueue a
/// `settings.update` item with the payload shape the sync apply side
/// parses ({key, value, terminal_id}), tenant-scoped at Low priority.
#[test]
fn enqueue_settings_update_superseding_creates_item() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_settings_update_superseding("theme", "dark", "term-1", "store-x")
        .unwrap();

    let pending = s.list_pending_offline_for_tenant("store-x").unwrap();
    assert_eq!(pending.len(), 1);
    let item = &pending[0];
    assert_eq!(item.action, "settings.update");
    assert_eq!(item.priority, SyncPriority::Low);
    let v: serde_json::Value = serde_json::from_str(&item.payload).unwrap();
    assert_eq!(v["key"], "theme");
    assert_eq!(v["value"], "dark");
    assert_eq!(v["terminal_id"], "term-1");
}

/// A second local save of the same key must replace the still-pending
/// item, so a v1→v2→v1 offline sequence pushes the newest value last.
#[test]
fn enqueue_settings_update_superseding_replaces_same_key() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_settings_update_superseding("theme", "dark", "term-1", "store-x")
        .unwrap();
    s.enqueue_settings_update_superseding("theme", "light", "term-1", "store-x")
        .unwrap();

    let pending = s.list_pending_offline_for_tenant("store-x").unwrap();
    assert_eq!(
        pending.len(),
        1,
        "second save must replace the pending item"
    );
    let v: serde_json::Value = serde_json::from_str(&pending[0].payload).unwrap();
    assert_eq!(v["value"], "light");
}

/// Superseding one key must leave pending items for OTHER keys intact.
#[test]
fn enqueue_settings_update_superseding_keeps_other_keys() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_settings_update_superseding("a", "1", "term-1", "store-x")
        .unwrap();
    s.enqueue_settings_update_superseding("b", "2", "term-1", "store-x")
        .unwrap();
    s.enqueue_settings_update_superseding("a", "3", "term-1", "store-x")
        .unwrap();

    let pending = s.list_pending_offline_for_tenant("store-x").unwrap();
    assert_eq!(pending.len(), 2);
    let mut keyed: Vec<(String, String)> = pending
        .iter()
        .map(|i| {
            let v: serde_json::Value = serde_json::from_str(&i.payload).unwrap();
            (
                v["key"].as_str().unwrap().to_string(),
                v["value"].as_str().unwrap().to_string(),
            )
        })
        .collect();
    keyed.sort();
    assert_eq!(
        keyed,
        vec![
            ("a".to_string(), "3".to_string()),
            ("b".to_string(), "2".to_string())
        ]
    );
}

/// Supersede must be tenant-scoped — store-y's save of the same key
/// must not remove store-x's pending item (multi-store isolation).
#[test]
fn enqueue_settings_update_superseding_is_tenant_scoped() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_settings_update_superseding("theme", "dark", "term-1", "store-x")
        .unwrap();
    s.enqueue_settings_update_superseding("theme", "dark", "term-1", "store-y")
        .unwrap();

    let pending = s.list_pending_offline().unwrap();
    assert_eq!(
        pending.len(),
        2,
        "cross-tenant items must not be superseded"
    );
}

/// Supersede must be per-terminal — term-2's pending save of the same
/// key must survive term-1's re-save (version-LWW attributes changes
/// per terminal, so neither terminal may cancel the other's intent).
#[test]
fn enqueue_settings_update_superseding_keeps_other_terminals_items() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_settings_update_superseding("theme", "dark", "term-1", "store-x")
        .unwrap();
    s.enqueue_settings_update_superseding("theme", "dark", "term-2", "store-x")
        .unwrap();
    // term-1 saves the same key again — only ITS older pending item is
    // superseded; term-2's item survives.
    s.enqueue_settings_update_superseding("theme", "light", "term-1", "store-x")
        .unwrap();

    let pending = s.list_pending_offline_for_tenant("store-x").unwrap();
    assert_eq!(pending.len(), 2, "term-2's pending item must survive");
    let terminals: Vec<String> = pending
        .iter()
        .map(|i| {
            let v: serde_json::Value = serde_json::from_str(&i.payload).unwrap();
            v["terminal_id"].as_str().unwrap_or("").to_string()
        })
        .collect();
    assert!(terminals.iter().any(|t| t == "term-1"));
    assert!(terminals.iter().any(|t| t == "term-2"));
}

// ── List pending ────────────────────────────────────────────────

#[test]
fn list_pending_offline_empty() {
    let conn = fresh();
    let items = store(&conn).list_pending_offline().unwrap();
    assert!(items.is_empty());
}

#[test]
fn list_pending_offline_returns_only_pending_oldest_first() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let items = store(&conn).list_pending_offline().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "oq-1");
    assert_eq!(items[1].id, "oq-2");
    assert_eq!(items[0].retry_count, 0);
    assert_eq!(items[1].retry_count, 2);
    assert_eq!(items[1].last_error.as_deref(), Some("timeout"));
}

#[test]
fn list_pending_offline_bounded_respects_limit() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let items = store(&conn).list_pending_offline_bounded(1).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "oq-1");
}

#[test]
fn list_pending_offline_for_tenant_bounded_respects_limit() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);
    let items = s
        .list_pending_offline_for_tenant_bounded("default", 1)
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "oq-1");
}

// ── List all ────────────────────────────────────────────────────

#[test]
fn list_all_offline_returns_all_statuses_most_recent_first() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let items = store(&conn).list_all_offline().unwrap();
    assert_eq!(items.len(), 4);
    // Most recent first (created_at DESC).
    assert_eq!(items[0].id, "oq-2");
    assert_eq!(items[3].id, "oq-4");
}

#[test]
fn get_last_synced_at_returns_max_synced_timestamp() {
    let conn = fresh();
    assert_eq!(store(&conn).get_last_synced_at().unwrap(), None);

    seed_pending_and_synced(&conn);
    let last = store(&conn).get_last_synced_at().unwrap();
    assert!(last.is_some());
}

// ── Mark synced ─────────────────────────────────────────────────

#[test]
fn mark_offline_synced_updates_status() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.mark_offline_synced("oq-1").unwrap();

    let items = s.list_pending_offline().unwrap();
    assert_eq!(items.len(), 1, "only oq-2 should still be pending");
}

#[test]
fn mark_offline_synced_not_found() {
    let conn = fresh();
    let err = store(&conn).mark_offline_synced("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "offline_queue"));
}

#[test]
fn mark_offline_synced_sets_timestamp() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.mark_offline_synced("oq-2").unwrap();

    let all = s.list_all_offline().unwrap();
    let item = all.into_iter().find(|i| i.id == "oq-2").unwrap();
    assert_eq!(item.status, OfflineQueueStatus::Synced);
    assert!(item.synced_at.is_some(), "synced_at should be populated");
}

#[test]
fn mark_offline_synced_batch_marks_all_pending_items() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    let batch = vec!["oq-1".to_string(), "oq-2".to_string()];
    s.mark_offline_synced_batch(&batch).unwrap();

    let all = s.list_all_offline().unwrap();
    let oq1 = all.iter().find(|i| i.id == "oq-1").unwrap();
    let oq2 = all.iter().find(|i| i.id == "oq-2").unwrap();
    assert_eq!(oq1.status, OfflineQueueStatus::Synced);
    assert_eq!(oq2.status, OfflineQueueStatus::Synced);
    assert!(oq1.synced_at.is_some());
    assert!(oq2.synced_at.is_some());
}

// ── Guarded transition (compare-and-set) ────────────────────────

/// The marking must JOIN a caller-owned transaction, never open its own.
///
/// SQLite has no nested `BEGIN`, and the semantic is the audit-log one: an
/// action whose transaction rolled back did not happen, so the queue row
/// must not read `synced` afterwards. If `mark_offline_synced` opened (or
/// autocommitted) its own transaction, the rollback below would leave the
/// row `synced` and this test would fail — which is the point.
#[test]
fn mark_offline_synced_joins_caller_transaction() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn).mark_offline_synced("oq-1").unwrap();
    let inside: String = tx
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inside, "synced", "visible inside the caller's transaction");
    tx.rollback().unwrap();

    let after: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        after, "pending",
        "a rolled-back caller must leave the row un-marked"
    );
}

/// A second mark of an already-synced row must not touch it.
///
/// `oq-3` is seeded `synced` with a FIXED `synced_at`. A blind
/// `UPDATE ... WHERE id = ?1` matches the row and rewrites `synced_at` to
/// now, so the timestamp assertion below fails against the pre-CAS code.
#[test]
fn mark_offline_synced_is_noop_for_already_synced_row() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    // Idempotent by contract: `mark_offline_synced_is_idempotent` in
    // platform/sync requires a repeat call to be Ok, not an error.
    store(&conn).mark_offline_synced("oq-3").unwrap();

    let (status, synced_at): (String, String) = conn
        .query_row(
            "SELECT status, synced_at FROM offline_queue WHERE id = 'oq-3'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "synced");
    assert_eq!(
        synced_at, "2025-01-01T11:01:00.000Z",
        "a repeat mark must not re-stamp an already-synced row"
    );
}

/// A dead-lettered row must never be resurrected into `synced`.
///
/// This is the data-losing case: `failed` is terminal (push-side failed
/// items are not requeued), so letting a stale caller flip it to `synced`
/// would erase the only record that the mutation never landed. `oq-4` is
/// seeded `failed` with a retry count and an error; a blind update flips it,
/// so every assertion here fails against the pre-CAS code.
#[test]
fn mark_offline_synced_refuses_to_resurrect_dead_lettered_row() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    store(&conn).mark_offline_synced("oq-4").unwrap();

    let (status, retry_count, last_error, synced_at): (String, i64, String, String) = conn
        .query_row(
            "SELECT status, retry_count, last_error, synced_at FROM offline_queue WHERE id = 'oq-4'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(status, "failed", "a terminal failure must stay terminal");
    assert_eq!(retry_count, 3, "the retry count is part of the record");
    assert_eq!(last_error, "server error");
    assert_eq!(synced_at, "", "no sync timestamp may be invented");
}

/// The TENANT-SCOPED mark must preserve the terminal state exactly as its
/// unscoped sibling does.
///
/// The unscoped variant is a guarded compare-and-set
/// (`WHERE id = ?1 AND status = 'pending'`) and its doc says why: a stale or
/// double caller must not "overwrite a dead-lettered (`failed`) row's terminal
/// state with `synced`". The tenant-scoped variant guards only on `tenant_id`,
/// so it DID resurrect a failed row — proven by probe: a `failed` row with
/// `retry_count = 3` and `last_error = 'server error'` came back as
/// `status = 'synced'` with an invented `synced_at`, while the retry count and
/// the error text stayed behind, i.e. an internally contradictory row. The
/// unscoped call on the same row correctly left it `failed`.
///
/// Nothing else reads `status = 'failed'` — the dead-letter quarantine lives in
/// `sync_remote_failures.dead_lettered`, a different table, and retries are
/// driven from there — so the damage is confined to the queue-status summary
/// (`SUM(retry_count) WHERE status = 'failed'`), which silently stops counting
/// the row. That is the same hidden-failure state COR-20 forbids elsewhere in
/// this module.
#[test]
fn tenant_scoped_mark_synced_refuses_to_resurrect_a_dead_lettered_row() {
    let conn = fresh();
    let s = store(&conn);
    conn.execute_batch(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id)
         VALUES ('oq-f', 'sale.create', '{}', 'failed', 3, 'server error', '2025-01-01T10:00:00.000Z', '', 'tenant-a');"
    )
    .unwrap();

    s.mark_offline_synced_for_tenant("oq-f", "tenant-a")
        .unwrap();

    let (status, retry, last_error, synced_at): (String, i64, String, String) = conn
        .query_row(
            "SELECT status, retry_count, last_error, synced_at FROM offline_queue WHERE id = 'oq-f'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(status, "failed", "a terminal failure must stay terminal");
    assert_eq!(retry, 3, "the retry count is part of the record");
    assert_eq!(last_error, "server error");
    assert_eq!(synced_at, "", "no sync timestamp may be invented");
}

/// The TENANT-SCOPED mark must also join a caller's transaction (C19 slice B).
///
/// Its unscoped sibling pins this contract
/// (`mark_offline_synced_joins_caller_transaction`), and the tenant variant
/// carried the same gap the resolution mark had: it ran a bare
/// `self.conn.execute` and an existence probe against the BARE connection,
/// so the probe could read a state the write never saw, and a rolled-back
/// caller left the row marked. Both are fixed here rather than left to the
/// next reader, because C19 slice A's own doc names this as the reason the
/// wrapper exists ("the existence probe and the write that depends on it are
/// atomic").
#[test]
fn tenant_scoped_mark_synced_joins_caller_transaction() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, last_error, created_at, synced_at, tenant_id)
         VALUES ('oq-tx', 'sale.create', '{}', 'pending', 0, '', '2025-01-01T10:00:00.000Z', '', 'tenant-a');"
    )
    .unwrap();

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn)
        .mark_offline_synced_for_tenant("oq-tx", "tenant-a")
        .unwrap();
    let inside: String = tx
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-tx'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inside, "synced", "visible inside the caller's transaction");
    tx.rollback().unwrap();

    let after: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-tx'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        after, "pending",
        "a rolled-back caller must leave the row un-marked"
    );
}

// ── C19 slice B: mark_offline_resolved ──────────────────────────

/// The conflict-resolution mark must not resurrect a dead-lettered row either.
///
/// `mark_offline_resolved` is the THIRD sibling of this shape and the only one
/// with no guard at all: its UPDATE is `WHERE id = ?2`, with no
/// `status = 'pending'` term, so a stale or double caller flips a
/// `failed` row to `synced` and invents a `synced_at` over a row whose
/// `retry_count` and `last_error` still record the failure — an internally
/// contradictory row that the queue-status summary
/// (`SUM(retry_count) WHERE status = 'failed'`) silently stops counting.
///
/// This is the same data-losing case as
/// `mark_offline_synced_refuses_to_resurrect_dead_lettered_row` and
/// `tenant_scoped_mark_synced_refuses_to_resurrect_a_dead_lettered_row`, which
/// is why the guard belongs here too. Unlike those two, no test covered this
/// sibling at all before this one — verified by grep:
/// `mark_offline_resolved` had ZERO references in this file.
#[test]
fn mark_offline_resolved_refuses_to_resurrect_a_dead_lettered_row() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    // oq-4 is the shared fixture's `failed` row (retry_count 3, last_error
    // 'server error', empty synced_at) — the same one the unscoped mark is
    // pinned against, so the two siblings are compared on identical data.
    store(&conn)
        .mark_offline_resolved("oq-4", "local won")
        .unwrap();

    let (status, retry_count, last_error, synced_at): (String, i64, String, String) = conn
        .query_row(
            "SELECT status, retry_count, last_error, synced_at FROM offline_queue WHERE id = 'oq-4'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(status, "failed", "a terminal failure must stay terminal");
    assert_eq!(retry_count, 3, "the retry count is part of the record");
    assert_eq!(last_error, "server error", "the failure text must survive");
    assert_eq!(synced_at, "", "no sync timestamp may be invented");
}

/// A PENDING row is still resolved normally — the fix must not break the path.
#[test]
fn mark_offline_resolved_still_resolves_a_pending_row() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    store(&conn)
        .mark_offline_resolved("oq-1", "local won")
        .unwrap();

    let (status, last_error): (String, String) = conn
        .query_row(
            "SELECT status, last_error FROM offline_queue WHERE id = 'oq-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(status, "synced");
    assert_eq!(
        last_error, "resolved: conflict (local won)",
        "the resolution marker is how the status summary counts conflicts"
    );
}

/// The resolution mark must JOIN a caller's transaction, not open its own.
///
/// The same contract `mark_offline_synced_joins_caller_transaction` pins
/// for the sibling: a caller that rolls back must leave the row un-marked,
/// because the action the resolution belongs to did not happen. If this
/// function autocommitted, the rollback below would leave the row `synced`.
#[test]
fn mark_offline_resolved_joins_caller_transaction() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    let tx = conn.unchecked_transaction().unwrap();
    store(&conn)
        .mark_offline_resolved("oq-1", "crdt merge")
        .unwrap();
    let inside: String = tx
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(inside, "synced", "visible inside the caller's transaction");
    tx.rollback().unwrap();

    let after: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'oq-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        after, "pending",
        "a rolled-back caller must leave the row un-marked"
    );
}

/// An unknown id is still NotFound, not a silent no-op.
#[test]
fn mark_offline_resolved_still_reports_an_unknown_id() {
    let conn = fresh();
    seed_pending_and_synced(&conn);

    let err = store(&conn)
        .mark_offline_resolved("does-not-exist", "local won")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { .. }),
        "a missing row must stay NotFound; got {err:?}"
    );
}

// ── Mark failed ─────────────────────────────────────────────────

#[test]
fn mark_offline_failed_increments_retry() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.mark_offline_failed("oq-1", "network error").unwrap();

    let all = s.list_all_offline().unwrap();
    let item = all.into_iter().find(|i| i.id == "oq-1").unwrap();
    assert_eq!(item.status, OfflineQueueStatus::Failed);
    assert_eq!(item.retry_count, 1);
    assert_eq!(item.last_error.as_deref(), Some("network error"));
}

#[test]
fn mark_offline_failed_increments_existing_retry() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.mark_offline_failed("oq-2", "another error").unwrap();

    let all = s.list_all_offline().unwrap();
    let item = all.into_iter().find(|i| i.id == "oq-2").unwrap();
    assert_eq!(item.retry_count, 3, "should increment from 2 to 3");
}

// ── Pending count ───────────────────────────────────────────────

#[test]
fn pending_offline_count_zero() {
    let conn = fresh();
    let count = store(&conn).pending_offline_count().unwrap();
    assert_eq!(count, 0);
}

#[test]
fn pending_offline_count_matches() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let count = store(&conn).pending_offline_count().unwrap();
    assert_eq!(count, 2);
}

// ── Delete ──────────────────────────────────────────────────────

#[test]
fn delete_offline_item_removes() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.delete_offline_item("oq-1").unwrap();

    let all = s.list_all_offline().unwrap();
    assert_eq!(all.len(), 3);
    assert!(all.into_iter().all(|i| i.id != "oq-1"));
}

#[test]
fn delete_offline_item_nonexistent_does_not_error() {
    let conn = fresh();
    let s = store(&conn);
    // Deleting a non-existent item should succeed (no error).
    s.delete_offline_item("nonexistent").unwrap();
}

// ── Additional edge cases ─────────────────────────────────────

#[test]
fn enqueue_offline_with_tenant_sets_tenant_id() {
    let conn = fresh();
    let s = store(&conn);
    let item = s
        .enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();
    assert_eq!(item.tenant_id, "tenant-a");
    assert_eq!(item.action, "sale.create");
}

#[test]
fn enqueue_offline_preserving_item_keeps_identity_and_forces_pending() {
    // The re-enqueue seam the CRDT merge path uses (platform/sync/src/queue.rs
    // apply_resolution). It must persist the caller's identity verbatim — id,
    // tenant, retry_count, priority, origin — and only override the fields that
    // hand the row back to the push loop.
    let conn = fresh();
    let s = store(&conn);

    let mut winner = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":10}"#);
    winner.id = "winner-1".into();
    winner.tenant_id = "store-a".into();
    winner.retry_count = 4;
    winner.priority = SyncPriority::Critical;
    winner.origin_terminal_id = Some("term-9".into());
    // A consumed/failed state must NOT survive the re-enqueue.
    winner.status = OfflineQueueStatus::Failed;
    winner.synced_at = Some("2025-01-01T00:00:00.000Z".into());

    let stored = s.enqueue_offline_preserving_item(&winner).unwrap();

    assert_eq!(
        stored.id, "winner-1",
        "the caller's uuid is reused, not re-minted"
    );
    assert_eq!(
        stored.tenant_id, "store-a",
        "the delta's own tenant is preserved"
    );
    assert_eq!(
        stored.retry_count, 4,
        "the retry ceiling rides through, so the bound engages"
    );
    assert_eq!(stored.priority, SyncPriority::Critical);
    assert_eq!(stored.origin_terminal_id.as_deref(), Some("term-9"));
    assert_eq!(
        stored.status,
        OfflineQueueStatus::Pending,
        "a re-enqueued winner must be pushable"
    );
    assert!(
        stored.synced_at.is_none(),
        "synced_at is cleared for the new attempt"
    );

    // Read it back to prove the row (not just the returned struct) kept them.
    let loaded = s
        .list_pending_offline_for_tenant("store-a")
        .unwrap()
        .into_iter()
        .find(|i| i.id == "winner-1")
        .expect("the winner is pending under its own tenant");
    assert_eq!(loaded.retry_count, 4);
    assert_eq!(loaded.priority, SyncPriority::Critical);

    // And the default tenant never sees it: identity follows the row, not a literal.
    assert!(
        s.list_pending_offline_for_tenant("default")
            .unwrap()
            .is_empty()
    );
}

#[test]
fn enqueue_offline_preserving_item_refuses_a_different_uuid_for_the_same_row() {
    // Re-enqueue is an INSERT, not an upsert: persisting a SECOND item whose id
    // already exists is a primary-key violation, not a silent overwrite. That is
    // what keeps the row's identity single-valued on the wire.
    let conn = fresh();
    let s = store(&conn);

    let first = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":1}"#);
    s.enqueue_offline_preserving_item(&first).unwrap();

    let second = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","delta":2}"#);
    let dup = OfflineQueueItem {
        id: first.id.clone(),
        ..second
    };
    assert!(
        s.enqueue_offline_preserving_item(&dup).is_err(),
        "a duplicate row id is refused, so a replay cannot clone an identity"
    );
}

#[test]
fn enqueue_offline_priority_roundtrip() {
    let conn = fresh();
    let s = store(&conn);
    let item = s
        .enqueue_offline_priority("payment.sync", "{}", SyncPriority::Critical)
        .unwrap();
    assert_eq!(item.priority, SyncPriority::Critical);
    let item = s
        .enqueue_offline_priority("audit.log", "{}", SyncPriority::Low)
        .unwrap();
    assert_eq!(item.priority, SyncPriority::Low);
    // Default is Normal.
    let item = s
        .enqueue_offline_priority("default", "{}", SyncPriority::Normal)
        .unwrap();
    assert_eq!(item.priority, SyncPriority::Normal);
}

#[test]
fn list_pending_offline_for_tenant_filters() {
    let conn = fresh();
    let s = store(&conn);

    // Enqueue items for different tenants.
    s.enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();
    s.enqueue_offline_with_tenant("product.update", "{}", "tenant-b")
        .unwrap();
    s.enqueue_offline_with_tenant("sale.void", "{}", "tenant-a")
        .unwrap();

    let a_items = s.list_pending_offline_for_tenant("tenant-a").unwrap();
    assert_eq!(a_items.len(), 2);
    assert!(a_items.iter().all(|i| i.tenant_id == "tenant-a"));

    let b_items = s.list_pending_offline_for_tenant("tenant-b").unwrap();
    assert_eq!(b_items.len(), 1);
}

#[test]
fn enqueue_offline_scoped_combines_tenant_and_priority() {
    // OFF-09: the combined tenant + priority entry point the command
    // boundary uses must persist both fields on the same row.
    let conn = fresh();
    let s = store(&conn);
    let item = s
        .enqueue_offline_scoped("complete_sale", "{}", "store-a", SyncPriority::Critical)
        .unwrap();
    assert_eq!(item.tenant_id, "store-a");
    assert_eq!(item.priority, SyncPriority::Critical);

    let loaded = s.list_pending_offline_for_tenant("store-a").unwrap();
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].priority, SyncPriority::Critical);

    // A different tenant never sees it.
    let other = s.list_pending_offline_for_tenant("store-b").unwrap();
    assert!(other.is_empty());
}

#[test]
fn pending_batch_orders_critical_before_normal_before_low() {
    // C49: the retry commands order the batch through the ONE shared rule
    // (`crate::offline::order_for_push`), so Critical items always transmit
    // first. Pins the ordering contract on the raw items returned by the store.
    let conn = fresh();
    let s = store(&conn);
    s.enqueue_offline_scoped("settings.change", "{}", "default", SyncPriority::Low)
        .unwrap();
    s.enqueue_offline_scoped("complete_sale", "{}", "default", SyncPriority::Critical)
        .unwrap();
    s.enqueue_offline_scoped("product.update", "{}", "default", SyncPriority::Normal)
        .unwrap();

    let mut batch = s.list_pending_offline().unwrap();
    crate::offline::order_for_push(&mut batch);
    assert_eq!(batch.len(), 3);
    assert_eq!(batch[0].priority, SyncPriority::Critical);
    assert_eq!(batch[1].priority, SyncPriority::Normal);
    assert_eq!(batch[2].priority, SyncPriority::Low);
}

#[test]
fn list_pending_offline_for_tenant_empty() {
    let conn = fresh();
    let s = store(&conn);
    let items = s.list_pending_offline_for_tenant("no-such-tenant").unwrap();
    assert!(items.is_empty());
}

// ── SYNC-07: two-tenant boundary through the client queue ────────

#[test]
fn tenant_scoped_count_isolates_tenants() {
    let conn = fresh();
    let s = store(&conn);

    s.enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();
    s.enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();
    s.enqueue_offline_with_tenant("product.update", "{}", "tenant-b")
        .unwrap();

    assert_eq!(s.pending_offline_count_for_tenant("tenant-a").unwrap(), 2);
    assert_eq!(s.pending_offline_count_for_tenant("tenant-b").unwrap(), 1);
    assert_eq!(s.pending_offline_count_for_tenant("tenant-c").unwrap(), 0);
}

#[test]
fn tenant_scoped_mark_synced_refuses_cross_tenant() {
    let conn = fresh();
    let s = store(&conn);

    let item = s
        .enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();

    // Correct tenant: succeeds.
    s.mark_offline_synced_for_tenant(&item.id, "tenant-a")
        .unwrap();
    assert_eq!(s.pending_offline_count().unwrap(), 0);

    // Cross-tenant (re-insert, then attempt from tenant-b): NotFound,
    // and the row stays untouched (still pending).
    let item2 = s
        .enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();
    let err = s
        .mark_offline_synced_for_tenant(&item2.id, "tenant-b")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "offline_queue"));
    assert_eq!(s.pending_offline_count_for_tenant("tenant-a").unwrap(), 1);
}

#[test]
fn tenant_scoped_mark_failed_does_not_touch_other_tenant() {
    let conn = fresh();
    let s = store(&conn);

    let item = s
        .enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();

    // Cross-tenant mark-failed is a no-op: status stays pending.
    s.mark_offline_failed_for_tenant(&item.id, "tenant-b", "boom")
        .unwrap();
    let all = s.list_all_offline().unwrap();
    let row = all.into_iter().find(|i| i.id == item.id).unwrap();
    assert_eq!(row.status, OfflineQueueStatus::Pending);
    assert_eq!(row.retry_count, 0);

    // Correct tenant: marks failed + increments retry.
    s.mark_offline_failed_for_tenant(&item.id, "tenant-a", "boom")
        .unwrap();
    let all = s.list_all_offline().unwrap();
    let row = all.into_iter().find(|i| i.id == item.id).unwrap();
    assert_eq!(row.status, OfflineQueueStatus::Failed);
    assert_eq!(row.retry_count, 1);
}

#[test]
fn tenant_scoped_delete_does_not_touch_other_tenant() {
    let conn = fresh();
    let s = store(&conn);

    let item = s
        .enqueue_offline_with_tenant("sale.create", "{}", "tenant-a")
        .unwrap();

    // Cross-tenant delete is a no-op: row survives.
    s.delete_offline_item_for_tenant(&item.id, "tenant-b")
        .unwrap();
    assert_eq!(s.pending_offline_count().unwrap(), 1);

    // Correct tenant: row removed.
    s.delete_offline_item_for_tenant(&item.id, "tenant-a")
        .unwrap();
    assert_eq!(s.pending_offline_count().unwrap(), 0);
}

// ── SYNC-01: durable pull anchor + idempotency ledger ────────────

#[test]
fn sync_pull_state_defaults_to_none() {
    let conn = fresh();
    let st = store(&conn).get_sync_pull_state().unwrap();
    assert!(st.since.is_none());
    assert!(st.cursor.is_none());
}

#[test]
fn sync_pull_state_roundtrip() {
    let conn = fresh();
    let s = store(&conn);
    s.set_sync_pull_state(Some("2026-01-01T00:00:00Z"), None)
        .unwrap();
    let st = s.get_sync_pull_state().unwrap();
    assert_eq!(st.since.as_deref(), Some("2026-01-01T00:00:00Z"));
    assert!(st.cursor.is_none());

    // Single-row guard: overwrite, never insert a second row.
    s.set_sync_pull_state(
        Some("2026-02-01T00:00:00Z"),
        Some("2026-02-01T00:00:00Z|abc"),
    )
    .unwrap();
    let st = s.get_sync_pull_state().unwrap();
    assert_eq!(st.since.as_deref(), Some("2026-02-01T00:00:00Z"));
    assert_eq!(st.cursor.as_deref(), Some("2026-02-01T00:00:00Z|abc"));

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_pull_state", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1, "sync_pull_state must stay a single row");
}

#[test]
fn sync_applied_items_tracks_ids() {
    let conn = fresh();
    let s = store(&conn);
    assert!(!s.is_remote_item_applied("item-1").unwrap());

    s.mark_remote_item_applied("item-1", "stock.adjusted")
        .unwrap();
    assert!(s.is_remote_item_applied("item-1").unwrap());

    // INSERT OR IGNORE — replay is a no-op.
    s.mark_remote_item_applied("item-1", "stock.adjusted")
        .unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sync_applied_items", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        count, 1,
        "re-applying the same item must not duplicate the ledger row"
    );
}

#[test]
fn mark_offline_failed_nonexistent_noop() {
    let conn = fresh();
    let s = store(&conn);
    // mark_offline_failed doesn't check affected rows, so this should be a no-op.
    s.mark_offline_failed("nonexistent", "test error").unwrap();
    // Verify state unchanged.
    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 0);
}

// ── requeue_remote_failure (dead-letter requeue workflow) ────────

#[test]
fn requeue_remote_failure_clears_quarantine_and_rewinds_anchor() {
    let conn = fresh();
    let s = store(&conn);

    // Drive a remote item to the dead letter (3 failed attempts).
    let mut dead_lettered = false;
    for _ in 0..3 {
        dead_lettered = s
            .record_remote_failure(
                "remote-item-1",
                "complete_sale",
                "{}",
                "permanent failure",
                3,
            )
            .unwrap();
    }
    assert!(dead_lettered, "third attempt must dead-letter the item");
    assert!(s.is_remote_failure_dead_lettered("remote-item-1").unwrap());

    // The daemon had already advanced the durable pull anchor past the
    // item (the anchor is what let it skip the quarantine).
    s.set_sync_pull_state(Some("2026-06-01T00:00:00Z"), Some("cursor-1"))
        .unwrap();

    s.requeue_remote_failure("remote-item-1").unwrap();

    // Quarantine cleared: no failure row remains.
    assert!(!s.is_remote_failure_dead_lettered("remote-item-1").unwrap());
    assert!(s.list_remote_failures().unwrap().is_empty());

    // Anchor rewound so the next pull re-fetches the requeued item. A
    // full re-pull is safe: the idempotency ledger skips every
    // already-applied item, and only the requeued item mutates.
    let st = s.get_sync_pull_state().unwrap();
    assert!(st.since.is_none(), "anchor must rewind to a full re-pull");
    assert!(
        st.cursor.is_none(),
        "cursor must be cleared with the anchor"
    );
}

#[test]
fn count_dead_lettered_remote_failures_reflects_quarantine_state() {
    let conn = fresh();
    let s = store(&conn);

    assert_eq!(s.count_dead_lettered_remote_failures().unwrap(), 0);

    // Record a failure with max_retries = 3 (attempt 1 of 3: transient, not dead-lettered)
    let dead_lettered = s
        .record_remote_failure("item-transient", "sale", "{}", "err", 3)
        .unwrap();
    assert!(!dead_lettered);
    assert_eq!(s.count_dead_lettered_remote_failures().unwrap(), 0);

    // Record a failure with max_retries = 1 (attempt 1 of 1: immediately dead-lettered)
    let dead_lettered = s
        .record_remote_failure("item-quarantined", "sale", "{}", "err", 1)
        .unwrap();
    assert!(dead_lettered);
    assert_eq!(s.count_dead_lettered_remote_failures().unwrap(), 1);

    // Requeueing the quarantined item deletes the failure row and clears count to 0
    s.requeue_remote_failure("item-quarantined").unwrap();
    assert_eq!(s.count_dead_lettered_remote_failures().unwrap(), 0);
}

#[test]
fn requeue_remote_failure_refuses_non_dead_lettered() {
    let conn = fresh();
    let s = store(&conn);

    // A retryable failure (not yet quarantined) cannot be requeued —
    // the daemon is already retrying it and the anchor is retained.
    s.record_remote_failure("remote-item-2", "complete_sale", "{}", "transient", 3)
        .unwrap();
    assert!(!s.is_remote_failure_dead_lettered("remote-item-2").unwrap());

    let err = s.requeue_remote_failure("remote-item-2").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "sync_remote_failures"));

    // An id that was never recorded is likewise NotFound.
    let err = s.requeue_remote_failure("never-seen").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "sync_remote_failures"));
}

// ── Dedup tests ───────────────────────────────────────────────────

#[test]
fn enqueue_dedup_first_call_inserts() {
    let conn = fresh();
    let s = store(&conn);
    let result = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(result.is_some(), "first call should enqueue");
    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 1);
}

#[test]
fn enqueue_dedup_second_call_skips() {
    let conn = fresh();
    let s = store(&conn);

    // First call — inserts
    let first = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(first.is_some());

    // Second call — dedup skips
    let second = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(second.is_none(), "duplicate should be deduped");

    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 1, "only one item should be pending");
}

#[test]
fn enqueue_dedup_same_action_different_payload_passes() {
    let conn = fresh();
    let s = store(&conn);

    let first = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(first.is_some());

    // Different sale_id — should insert
    let second = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-2"}"#)
        .unwrap();
    assert!(second.is_some(), "different payload should not be deduped");

    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 2);
}

#[test]
fn enqueue_dedup_different_action_same_payload_passes() {
    let conn = fresh();
    let s = store(&conn);

    let first = s
        .enqueue_offline_dedup("complete_sale", r#"{"id":"x"}"#)
        .unwrap();
    assert!(first.is_some());

    // Different action — should insert
    let second = s
        .enqueue_offline_dedup("void_sale", r#"{"id":"x"}"#)
        .unwrap();
    assert!(second.is_some(), "different action should not be deduped");

    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 2);
}

#[test]
fn enqueue_dedup_synced_item_does_not_block() {
    let conn = fresh();
    let s = store(&conn);

    // Enqueue, mark synced, then try to enqueue same again
    let first = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    assert!(first.is_some());
    let id = first.as_ref().unwrap().id.clone();
    s.mark_offline_synced(&id).unwrap();

    // Same action+payload — but the original is synced, not pending
    let second = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1"}"#)
        .unwrap();
    // The original item is synced so this should be treated as a new item.
    // (We only dedup against items still pending.)
    assert!(second.is_some(), "synced item should not block re-enqueue");
}

#[test]
fn enqueue_dedup_cross_terminal_scenario() {
    // Simulate: Terminal A enqueues sale, Terminal B receives it via
    // sync and tries to re-enqueue. The dedup should prevent the
    // duplicate if the payload is byte-identical.
    let conn = fresh();
    let s = store(&conn);

    // Terminal A completes the sale
    let payload = r#"{"sale_id":"s-A-1","items":[{"sku":"COFFEE","qty":2}]}"#;
    let result = s.enqueue_offline_dedup("complete_sale", payload).unwrap();
    assert!(result.is_some(), "Terminal A: first enqueue should succeed");

    // Same sale arrives from Terminal B via sync (byte-identical payload)
    let result = s.enqueue_offline_dedup("complete_sale", payload).unwrap();
    assert!(result.is_none(), "Terminal B: duplicate should be deduped");

    let count = s.pending_offline_count().unwrap();
    assert_eq!(count, 1, "only one pending item after cross-terminal dedup");
}

#[test]
fn list_all_offline_empty_db() {
    let conn = fresh();
    let items = store(&conn).list_all_offline().unwrap();
    assert!(items.is_empty());
}

#[test]
fn delete_offline_item_only_removes_target() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);

    s.delete_offline_item("oq-1").unwrap();
    let remaining = s.list_all_offline().unwrap();
    assert_eq!(remaining.len(), 3);
    assert!(remaining.iter().all(|i| i.id != "oq-1"));
    // oq-2, oq-3, oq-4 should still be present.
    assert!(remaining.iter().any(|i| i.id == "oq-2"));
    assert!(remaining.iter().any(|i| i.id == "oq-3"));
    assert!(remaining.iter().any(|i| i.id == "oq-4"));
}

// ── P1-6: SyncStatusSummary tests ────────────────────────────────

#[test]
fn status_summary_empty_db() {
    let conn = fresh();
    let s = store(&conn);
    let summary = s.offline_queue_status_summary().unwrap();
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.synced_count, 0);
    assert_eq!(summary.failed_count, 0);
    assert_eq!(summary.total_retry_count, 0);
    assert!(summary.last_synced_at.is_none());
    assert!(summary.oldest_pending_at.is_none());
}

#[test]
fn status_summary_with_seeded_data() {
    let conn = fresh();
    seed_pending_and_synced(&conn);
    let s = store(&conn);
    let summary = s.offline_queue_status_summary().unwrap();

    // oq-1 (pending), oq-2 (pending), oq-3 (synced), oq-4 (failed)
    assert_eq!(summary.pending_count, 2);
    assert_eq!(summary.synced_count, 1);
    assert_eq!(summary.failed_count, 1);
    // oq-4 has retry_count = 3
    assert_eq!(summary.total_retry_count, 3);

    // oq-3 is synced at '2025-01-01T11:01:00.000Z'
    assert_eq!(
        summary.last_synced_at.as_deref(),
        Some("2025-01-01T11:01:00.000Z")
    );

    // oq-1 is the oldest pending at '2025-01-01T12:00:00.000Z'
    assert_eq!(
        summary.oldest_pending_at.as_deref(),
        Some("2025-01-01T12:00:00.000Z")
    );
}

#[test]
fn status_summary_updates_after_operations() {
    let conn = fresh();
    let s = store(&conn);

    // Empty
    let summary = s.offline_queue_status_summary().unwrap();
    assert_eq!(summary.pending_count, 0);

    // Enqueue an item
    let item = s.enqueue_offline("test", "{}").unwrap();
    let summary = s.offline_queue_status_summary().unwrap();
    assert_eq!(summary.pending_count, 1);
    assert_eq!(summary.synced_count, 0);
    assert!(summary.oldest_pending_at.is_some());

    // Mark it synced
    s.mark_offline_synced(&item.id).unwrap();
    let summary = s.offline_queue_status_summary().unwrap();
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.synced_count, 1);
    assert!(summary.last_synced_at.is_some());
}

#[test]
fn status_summary_total_retry_across_multiple_failed() {
    let conn = fresh();
    let s = store(&conn);

    // Insert two failed items with retry counts
    s.enqueue_offline("a", "{}").unwrap();
    let b = s.enqueue_offline("b", "{}").unwrap();
    s.mark_offline_failed(&b.id, "err").unwrap();
    s.mark_offline_failed(&b.id, "err").unwrap();

    let summary = s.offline_queue_status_summary().unwrap();
    assert_eq!(summary.failed_count, 1);
    assert_eq!(summary.total_retry_count, 2);
}

#[test]
fn status_summary_serde_roundtrip() {
    let summary = SyncStatusSummary {
        pending_count: 5,
        synced_count: 10,
        failed_count: 2,
        total_retry_count: 7,
        last_synced_at: Some("2025-06-01T12:00:00Z".into()),
        oldest_pending_at: None,
        conflict_count: 0,
    };
    let json = serde_json::to_string(&summary).unwrap();
    let rt: SyncStatusSummary = serde_json::from_str(&json).unwrap();
    assert_eq!(rt.pending_count, 5);
    assert_eq!(rt.synced_count, 10);
    assert_eq!(rt.failed_count, 2);
    assert_eq!(rt.total_retry_count, 7);
}

#[test]
fn status_summary_debug_output() {
    let summary = SyncStatusSummary {
        pending_count: 1,
        synced_count: 2,
        failed_count: 0,
        total_retry_count: 0,
        last_synced_at: None,
        oldest_pending_at: None,
        conflict_count: 0,
    };
    let debug = format!("{summary:?}");
    assert!(debug.contains("pending_count: 1"));
    assert!(debug.contains("synced_count: 2"));
}

// ── COR-20 degradation visibility (2026-09-06) ─────────────────────

#[test]
fn query_or_none_passes_through_a_real_value() {
    let got = query_or_none("test", Ok("2026-09-06T00:00:00Z".into()));
    assert_eq!(got.as_deref(), Some("2026-09-06T00:00:00Z"));
}

#[test]
fn query_or_none_treats_empty_result_as_silent_none() {
    // The normal "no rows" answer must NOT be logged as a degradation —
    // an empty queue is the expected common case for last_synced_at and
    // oldest_pending_at.
    let got = query_or_none("test", Err(rusqlite::Error::QueryReturnedNoRows));
    assert_eq!(got, None);
}

#[test]
fn query_or_none_degrades_real_db_errors_to_none() {
    // Same observable result as the empty case (None) but the log path —
    // a real failure must not be silently indistinguishable in the log.
    let err = rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(1), Some("boom".into()));
    let got = query_or_none("test", Err(err));
    assert_eq!(got, None);
}

#[test]
fn status_summary_empty_db_returns_defaults_not_error() {
    // Regression pin for the QueryReturnedNoRows separation: with no rows at all,
    // the summary must still return Ok with zeros/None (the pre-fix .ok()
    // did this by conflation; the fix must not turn empty into Err).
    let conn = fresh();
    let s = store(&conn);
    let summary = s
        .offline_queue_status_summary()
        .expect("empty summary must be Ok");
    assert_eq!(summary.pending_count, 0);
    assert_eq!(summary.synced_count, 0);
    assert_eq!(summary.failed_count, 0);
    assert_eq!(summary.total_retry_count, 0);
    assert_eq!(summary.last_synced_at, None);
    assert_eq!(summary.oldest_pending_at, None);
    assert_eq!(summary.conflict_count, 0);
}

#[test]
fn status_summary_timestamps_survive_after_mark_synced() {
    // The Ok path of query_or_none must still surface real timestamps —
    // guarding against the separation accidentally dropping values.
    let conn = fresh();
    let s = store(&conn);
    let item = s.enqueue_offline("sale.create", "{}").unwrap();
    assert!(
        s.offline_queue_status_summary()
            .unwrap()
            .oldest_pending_at
            .is_some()
    );
    s.mark_offline_synced(&item.id).unwrap();
    let summary = s.offline_queue_status_summary().unwrap();
    assert!(
        summary.last_synced_at.is_some(),
        "synced_at must surface via query_or_none Ok path"
    );
    assert_eq!(summary.oldest_pending_at, None, "no pending items left");
}

#[test]
fn test_enqueue_offline_fails_when_subscription_read_only() {
    let conn = fresh();
    let s = store(&conn);

    // Update the seeded bootstrap subscription to Plus, expiring 30 days ago (past the 14-day offline grace period).
    let past_expiry = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET
            tier_key = 'plus', status = 'active', expires_at = ?1
         WHERE tenant_id = 'default'",
        rusqlite::params![past_expiry],
    )
    .unwrap();

    let err = s.enqueue_offline("sale.create", "{}").unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionReadOnly(_)),
        "expected SubscriptionReadOnly error, got: {err:?}"
    );

    // Verify queue remains empty.
    let items = s.list_all_offline().unwrap();
    assert_eq!(
        items.len(),
        0,
        "no offline items may be enqueued when POS is read-only"
    );
}

// ── Transactional outbox primitive ──────────────────────────────

/// The row written by `enqueue_offline_in_tx` must live or die with the
/// caller's transaction - that IS the fix for the commit-then-enqueue loss
/// window. Rolled back: no queue row, so a settlement that never happened
/// can never be pushed.
#[test]
fn enqueue_offline_in_tx_rolls_back_with_its_transaction() {
    let conn = fresh();
    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::enqueue_offline_in_tx(
            &tx,
            "complete_sale",
            "{\"sale_id\":\"s-9\"}",
            "store-7",
            SyncPriority::Critical,
        )
        .unwrap();
        // Visible inside the same transaction, and only there.
        let inside: i64 = tx
            .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
            .unwrap();
        assert_eq!(inside, 1);
        drop(tx); // rusqlite rolls back a dropped transaction
    }
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        after, 0,
        "a rolled-back settlement must leave no outbox row"
    );
}

/// Committed: the row is there, with the tenant it was given and the
/// priority tier the sale lane needs. The tenant is the part worth pinning -
/// `enqueue_offline_priority` hardcodes "default", so a helper that silently
/// did the same would reintroduce the multi-store bug this one avoids.
#[test]
fn enqueue_offline_in_tx_commits_with_its_transaction_and_keeps_the_tenant() {
    let conn = fresh();
    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::enqueue_offline_in_tx(
            &tx,
            "complete_sale",
            "{\"sale_id\":\"s-8\"}",
            "store-7",
            SyncPriority::Critical,
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let (tenant, priority, status): (String, i32, String) = conn
        .query_row(
            "SELECT tenant_id, priority, status FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        tenant, "store-7",
        "the real tenant, not a hardcoded default"
    );
    assert_eq!(priority, SyncPriority::Critical as i32);
    assert_eq!(status, "pending");
}

// ── Wired settlement doors write the outbox row in-transaction ──

fn money(minor: i64) -> crate::Money {
    crate::Money {
        minor_units: minor,
        currency: "USD".parse().unwrap(),
    }
}

fn seed_item(conn: &Connection, sku: &str, stock: i64) {
    let s = store(conn);
    s.create_product(sku, sku, money(500), None, None, 0, Some("retail"))
        .unwrap();
    if stock > 0 {
        // adjust_stock is deprecated (single-column path); the canonical
        // successor needs a tx + location, same shape as the products_tests
        // shim. Seed data uses the canonical default location.
        let tx = conn.unchecked_transaction().unwrap();
        let loc = LocationId::from(CANONICAL_DEFAULT_LOCATION_UUID);
        s.adjust_stock_at_location_with_reason(&tx, sku, stock, &loc, None, None, None, None)
            .unwrap();
        tx.commit().unwrap();
    }
}

fn sale_with_one_line(sku: &str, qty: i64, unit_minor: i64) -> crate::Sale {
    let id = uuid::Uuid::now_v7().to_string();
    let line_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let total = unit_minor * qty;
    crate::Sale {
        id: id.clone(),
        status: crate::SaleStatus::Pending,
        total: money(total),
        currency: "USD".parse().unwrap(),
        line_count: 1,
        payment_method: Some("cash".into()),
        tendered_minor: Some(total),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: money(total),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![crate::SaleLine {
            id: line_id,
            sale_id: id,
            sku: sku.into(),
            qty,
            unit_price: money(unit_minor),
            line_total: money(total),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    }
}

fn split(amount: i64, key: Option<&str>) -> crate::PaymentSplitArg {
    crate::PaymentSplitArg {
        method: "cash".into(),
        amount_minor: amount,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: key.map(str::to_string),
    }
}

fn outbox_rows(conn: &Connection, sale_id: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM offline_queue WHERE action = 'complete_sale' AND instr(payload, ?1) > 0",
        rusqlite::params![format!("\"sale_id\":\"{sale_id}\"")],
        |r| r.get(0),
    )
    .unwrap()
}

/// A committed settlement through the main checkout door must leave EXACTLY
/// ONE queue row - the in-transaction one - and the handler's probe must see
/// it, which is what stops the second row. Two rows would push the sale twice.
#[test]
fn wired_settlement_leaves_exactly_one_outbox_row() {
    let conn = fresh();
    seed_item(&conn, "OUTBOX-A", 5);
    let s = store(&conn);
    let sale = sale_with_one_line("OUTBOX-A", 2, 500);
    let id = sale.id.clone();

    s.complete_sale_deduction(&sale, None, &[split(1000, None)], "user-a", None)
        .unwrap();

    assert_eq!(outbox_rows(&conn, &id), 1, "the settlement wrote one row");
    assert!(
        s.has_pending_outbox_row_for_sale("complete_sale", &id)
            .unwrap()
    );
    let (tenant, priority): (String, i32) = conn
        .query_row(
            "SELECT tenant_id, priority FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(tenant, "default", "tenant read from the sale row");
    assert_eq!(priority, SyncPriority::Critical as i32);

    // The handler's guarded path, run after the commit as the bus does:
    // it must add nothing.
    if !s
        .has_pending_outbox_row_for_sale("complete_sale", &id)
        .unwrap()
    {
        s.enqueue_offline_priority(
            "complete_sale",
            &format!("{{\"sale_id\":\"{id}\"}}"),
            SyncPriority::Critical,
        )
        .unwrap();
    }
    assert_eq!(
        outbox_rows(&conn, &id),
        1,
        "the handler must not add a second row for a wired lane"
    );
}

/// ARCH-01 D-A: the settlement outbox payload is ENRICHED — the cloud
/// materializer gets the sale's own subtotal/tax/discount/tip/service,
/// payment method and `created_at`, and the money identity re-derives
/// exactly (`total == subtotal + tax - discount + tip + service`).
/// `discount_minor` is the residual reduction (cart/promo discounts plus
/// any inclusive tax already embedded in the subtotal), the only
/// discount figure the `Sale` struct can prove at enqueue time.
#[test]
fn settlement_outbox_payload_is_enriched_and_exact() {
    let conn = fresh();
    seed_item(&conn, "OUTBOX-ENRICHED", 5);
    let s = store(&conn);
    let mut sale = sale_with_one_line("OUTBOX-ENRICHED", 2, 500);
    sale.created_at = "2026-12-25T04:00:00.000Z".into();
    sale.subtotal = money(1000);
    sale.tax_total = money(100);
    sale.lines[0].tax_amount = money(100);
    sale.tip_minor = 50;
    sale.service_charge_minor = 25;
    // 1000 + 100 - 75 + 50 + 25 = 1100.
    sale.total = money(1100);
    let id = sale.id.clone();

    s.complete_sale_deduction(&sale, None, &[split(1100, None)], "user-a", None)
        .unwrap();

    let payload: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(parsed["sale_id"], id);
    assert_eq!(parsed["total_minor"], 1100);
    assert_eq!(parsed["subtotal_minor"], 1000);
    assert_eq!(parsed["tax_total_minor"], 100);
    assert_eq!(parsed["discount_minor"], 75);
    assert_eq!(parsed["tip_minor"], 50);
    assert_eq!(parsed["service_minor"], 25);
    assert_eq!(parsed["payment_method"], "cash");
    assert_eq!(parsed["created_at"], "2026-12-25T04:00:00.000Z");
    // Key-set pin (market_profile is the one genuinely optional key):
    // producer drift must fail here and in the cloud fixture together.
    parsed.as_object_mut().unwrap().remove("market_profile");
    let mut keys: Vec<&str> = parsed
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "created_at",
            "currency",
            "customer_id",
            "discount_minor",
            "line_items",
            "payment_method",
            "sale_id",
            "service_minor",
            "subtotal_minor",
            "tax_total_minor",
            "tip_minor",
            "total_minor",
        ]
    );
}

/// The rollback proof, and it is only possible because the enqueue sits
/// BEFORE the payment inserts: two splits sharing one idempotency key collide
/// on the UNIQUE index, the whole transaction rolls back, and the outbox row
/// that had already been written inside it must be gone with the sale.
#[test]
fn rolled_back_settlement_enqueues_nothing() {
    let conn = fresh();
    seed_item(&conn, "OUTBOX-B", 5);
    let s = store(&conn);
    let sale = sale_with_one_line("OUTBOX-B", 2, 500);
    let id = sale.id.clone();

    let err = s
        .complete_sale_deduction(
            &sale,
            None,
            &[split(500, Some("dup-key")), split(500, Some("dup-key"))],
            "user-a",
            None,
        )
        .unwrap_err();
    assert!(matches!(err, CoreError::Db(_)), "{err:?}");

    assert_eq!(
        outbox_rows(&conn, &id),
        0,
        "a rolled-back settlement must leave no outbox row"
    );
    let sales: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sales WHERE id = ?1",
            rusqlite::params![&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(sales, 0, "and no sale - the row and the sale die together");
    assert!(
        !s.has_pending_outbox_row_for_sale("complete_sale", &id)
            .unwrap()
    );
}

#[test]
fn has_pending_outbox_row_uses_sale_id_index_and_falls_back_for_legacy_rows() {
    let conn = fresh();
    seed_item(&conn, "OUTBOX-OM04", 10);
    let s = store(&conn);

    // 1. Check query plan uses the covering index idx_offline_queue_sale_pending
    let mut stmt = conn
        .prepare("EXPLAIN QUERY PLAN SELECT 1 FROM offline_queue WHERE sale_id = ?1 AND status = 'pending' AND action = ?2")
        .unwrap();
    let plan: String = stmt
        .query_map(params!["sale-plan-test", "complete_sale"], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join("\n");
    assert!(
        plan.contains("idx_offline_queue_sale_pending"),
        "expected query to use idx_offline_queue_sale_pending, got:\n{plan}"
    );

    // 2. Wired sale populates sale_id and is found via point probe
    let sale = sale_with_one_line("OUTBOX-OM04", 1, 100);
    let id = sale.id.clone();
    s.complete_sale_deduction(&sale, None, &[split(100, None)], "user-om04", None)
        .unwrap();

    let recorded_sale_id: Option<String> = conn
        .query_row(
            "SELECT sale_id FROM offline_queue WHERE action = 'complete_sale' AND sale_id = ?1",
            params![&id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(recorded_sale_id, Some(id.clone()));
    assert!(
        s.has_pending_outbox_row_for_sale("complete_sale", &id)
            .unwrap()
    );

    // 2b. The legacy branch must SEEK, not scan. `20261023` added `sale_id` WITHOUT
    //     backfilling, so every pre-migration row is NULL forever and reachable only
    //     through this branch. Before `20261028` it planned `SCAN offline_queue`,
    //     which meant the O-M04 win applied to new rows while the historical backlog
    //     kept its full scan. Measured over 3,000 rows (95% new, 5% legacy) + ANALYZE.
    //     The seed order matters: this must run against a database large enough for
    //     the planner to weigh a scan at all.
    let legacy_plan = {
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN
                 SELECT EXISTS(SELECT 1 FROM offline_queue
                   WHERE sale_id IS NULL AND status = 'pending' AND action = ?1
                     AND instr(payload, ?2) > 0)",
            )
            .unwrap();
        stmt.query_map(params!["complete_sale", "\"sale_id\":\"legacy\""], |r| {
            r.get::<_, String>(3)
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join("\n")
    };
    assert!(
        legacy_plan.contains("idx_offline_queue_legacy_sale_probe"),
        "the legacy `sale_id IS NULL` branch must seek via idx_offline_queue_legacy_sale_probe; \
         without it every pre-20261023 row is reachable only by scanning the whole queue. \
         plan:\n{legacy_plan}"
    );
    assert!(
        !legacy_plan
            .lines()
            .any(|l| l.trim() == "SCAN offline_queue"),
        "the legacy branch must not scan offline_queue; plan:\n{legacy_plan}"
    );
    // 3. Backward compatibility: legacy row with sale_id NULL is found via fallback
    let legacy_id = "legacy-sale-999";
    conn.execute(
        "INSERT INTO offline_queue (id, action, payload, status, retry_count, tenant_id, priority, sale_id)
         VALUES (?1, 'complete_sale', ?2, 'pending', 0, 'default', 1, NULL)",
        params!["queue-legacy-1", format!("{{\"sale_id\":\"{legacy_id}\"}}")],
    )
    .unwrap();
    assert!(
        s.has_pending_outbox_row_for_sale("complete_sale", legacy_id)
            .unwrap()
    );
    assert!(
        !s.has_pending_outbox_row_for_sale("complete_sale", "non-existent-sale")
            .unwrap()
    );
}
// ── C3 S2: the origin terminal and the effect key ───────────────

/// The origin must survive the local round trip: enqueued into the row and
/// read back by every SELECT shape, including the receipt writers.
///
/// The whole point of slice S2 is that the value is not merely held in the
/// struct — a dropped column in any INSERT/SELECT pair would make it
/// round-trip locally and vanish at the next hop.
#[test]
fn offline_item_origin_round_trips_through_the_row() {
    let conn = fresh();
    let s = store(&conn);

    let mut item = s.enqueue_offline("complete_sale", "{}").unwrap();
    // A fresh item has no recorded origin — None, never a default.
    assert_eq!(item.origin_terminal_id, None);

    item.origin_terminal_id = Some("terminal-abc".into());
    conn.execute(
        "UPDATE offline_queue SET origin_terminal_id = ?1 WHERE id = ?2",
        params!["terminal-abc", item.id],
    )
    .unwrap();

    // Read back through the tenant-scoped pending list the push path uses.
    let read = s.list_pending_offline_for_tenant("default").unwrap();
    assert_eq!(read.len(), 1);
    assert_eq!(read[0].origin_terminal_id.as_deref(), Some("terminal-abc"));

    // And through the all-items list, the other SELECT shape.
    let all = s.list_all_offline().unwrap();
    assert_eq!(all[0].origin_terminal_id.as_deref(), Some("terminal-abc"));
}

/// An item whose origin is never set must come back `None`, and the column
/// must be SQL NULL — not an empty string, and not a default.
#[test]
fn offline_item_without_origin_reads_back_none_and_stays_null() {
    let conn = fresh();
    let s = store(&conn);
    let item = s.enqueue_offline("complete_sale", "{}").unwrap();
    assert_eq!(item.origin_terminal_id, None);

    let read = s.list_pending_offline_for_tenant("default").unwrap();
    assert_eq!(read[0].origin_terminal_id, None);

    // The stored value is NULL, not "". A default or an empty string here
    // would defeat the future reader, which must tell "unknown" from a
    // terminal id that happens to be blank.
    let stored: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE id = ?1",
            params![item.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, None, "an unset origin must be SQL NULL");
}

/// C3 S5a — THE PRODUCER SIDE. With a paired terminal, an enqueue stamps
/// THIS install's id, which is the only thing that makes the skip gate in
/// `platform/sync/src/queue.rs` fire. Without this, that gate is dormant and
/// a terminal re-applies its own pushed sale — the double deduction.
#[test]
fn enqueue_stamps_the_paired_terminal_id_as_origin() {
    let conn = fresh();
    let s = store(&conn);
    crate::settings::Settings::set_sync_terminal_id(&conn, "term-42").unwrap();

    let item = s.enqueue_offline("complete_sale", "{}").unwrap();
    assert_eq!(
        item.origin_terminal_id.as_deref(),
        Some("term-42"),
        "the enqueued item carries this install's terminal id"
    );

    // The ROW's value, not merely the struct's — a column dropped from the
    // INSERT would round-trip in memory and vanish at the next hop.
    let stored: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE id = ?1",
            params![item.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored.as_deref(), Some("term-42"));
}

/// The sale settlement writes through `enqueue_offline_in_tx`, so the stamp
/// must reach THAT INSERT too: a miss here would leave the gate dormant for
/// exactly the mutation the double deduction was observed on.
#[test]
fn enqueue_in_tx_stamps_the_paired_terminal_id_as_origin() {
    let conn = fresh();
    crate::settings::Settings::set_sync_terminal_id(&conn, "term-tx").unwrap();
    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::enqueue_offline_in_tx(
            &tx,
            "complete_sale",
            "{\"sale_id\":\"s-1\"}",
            "store-7",
            SyncPriority::Critical,
        )
        .unwrap();
        tx.commit().unwrap();
    }
    let stored: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored.as_deref(), Some("term-tx"));
}

/// The whole point, end to end on the real settlement door: the outbox row a
/// completed sale leaves behind must name the terminal that produced it.
#[test]
fn settled_sale_outbox_row_carries_this_install_as_origin() {
    let conn = fresh();
    seed_item(&conn, "ORIGIN-A", 5);
    crate::settings::Settings::set_sync_terminal_id(&conn, "term-door").unwrap();
    let s = store(&conn);
    let sale = sale_with_one_line("ORIGIN-A", 1, 500);

    s.complete_sale_deduction(&sale, None, &[split(500, None)], "user-a", None)
        .unwrap();

    let stored: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        stored.as_deref(),
        Some("term-door"),
        "the outbox row names the terminal that produced the sale"
    );
}

#[test]
fn settled_sale_outbox_row_carries_market_profile_snapshot() {
    let conn = fresh();
    seed_item(&conn, "ITEM-PROFILE", 5);
    conn.execute(
        "INSERT OR IGNORE INTO legal_entities (id, tenant_id, name, legal_name, country_code)
         VALUES ('ent-snap', 'default', 'Snap Entity', 'Snap Entity', 'ID')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE locations SET legal_entity_id = 'ent-snap', currency = 'IDR', timezone = 'Asia/Jakarta', locale = 'id-ID' WHERE is_primary = 1",
        [],
    )
    .unwrap();

    let s = store(&conn);
    let mut sale = sale_with_one_line("ITEM-PROFILE", 1, 500);
    sale.currency = std::str::FromStr::from_str("IDR").unwrap();

    s.complete_sale_deduction(&sale, None, &[split(500, None)], "user-a", None)
        .unwrap();

    let payload: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE action = 'complete_sale'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert!(
        parsed.get("market_profile").is_some(),
        "payload must carry market_profile: {payload}"
    );
    let profile = parsed["market_profile"].as_object().unwrap();
    assert_eq!(profile["country_code"], "ID");
    assert_eq!(profile["tax_regime"], "PB1");
    assert_eq!(profile["currency"], "IDR");
}

/// An UNPAIRED install must behave exactly as it does today: no id, no stamp,
/// SQL NULL. A guess here would make the gate suppress a legitimate deduction.
#[test]
fn enqueue_without_a_paired_terminal_leaves_the_origin_null() {
    let conn = fresh();
    let s = store(&conn);

    let item = s.enqueue_offline("complete_sale", "{}").unwrap();
    assert_eq!(item.origin_terminal_id, None);

    let stored: Option<String> = conn
        .query_row(
            "SELECT origin_terminal_id FROM offline_queue WHERE id = ?1",
            params![item.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, None, "an unpaired install writes SQL NULL");
}

/// The receipt writers must carry the effect key through the same
/// INSERT/SELECT pair, and an absent effect must stay NULL.
#[test]
fn applied_receipt_records_the_effect_key() {
    let conn = fresh();
    let s = store(&conn);

    // A caller that knows the effect records it.
    s.mark_remote_item_applied_with_effect("item-1", "complete_sale", Some("effect-1"))
        .unwrap();
    // A caller that does not passes None — and that must be NULL, which the
    // PARTIAL index deliberately ignores so these rows cannot collide.
    s.mark_remote_item_applied("item-2", "complete_sale")
        .unwrap();

    let key: Option<String> = conn
        .query_row(
            "SELECT effect_key FROM sync_applied_items WHERE item_id = ?1",
            params!["item-1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(key.as_deref(), Some("effect-1"));

    let absent: Option<String> = conn
        .query_row(
            "SELECT effect_key FROM sync_applied_items WHERE item_id = ?1",
            params!["item-2"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(absent, None, "an unrecorded effect must be SQL NULL");

    // The effect is constrained once by the PARTIAL unique index. The writer
    // is `INSERT OR IGNORE`, so a repeated effect key is absorbed (Ok) rather
    // than raised — what must hold is that no second row lands.
    s.mark_remote_item_applied_with_effect("item-3", "complete_sale", Some("effect-1"))
        .unwrap();
    let effect_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE effect_key = ?1",
            params!["effect-1"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(effect_rows, 1, "one effect must be recorded exactly once");

    // The NULL effect keys are deliberately NOT constrained by the partial
    // index, so a second caller that records no effect still lands.
    s.mark_remote_item_applied("item-4", "complete_sale")
        .unwrap();
    let null_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_applied_items WHERE effect_key IS NULL",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        null_rows, 2,
        "NULL effects must not collide with each other"
    );
}

/// `20261029` backfills `sale_id` for rows that predate the column, and must never
/// write a WRONG id while doing it.
///
/// `20261023` added the column without populating it, so every pre-migration row kept
/// `sale_id = NULL` forever and could only ever reach the legacy substring branch.
/// The naive backfill was measured to write GARBAGE for a payload whose first
/// `sale_id` is empty and which nests another one. A wrong id is worse than a NULL,
/// because the fast branch then compares for equality and silently never matches.
/// This test pins BOTH directions.
#[test]
fn the_sale_id_backfill_fills_only_well_formed_ids_and_never_garbage() {
    let conn = fresh();
    let cases: [(&str, &str); 6] = [
        (
            "well-formed",
            "{\"sale_id\":\"0190a4b2-7c1e-7a33-9df2-9f2f1b2c3d4e\",\"total_minor\":100}",
        ),
        ("key absent", "{\"total_minor\":100}"),
        ("truncated value", "{\"sale_id\":\"abc"),
        ("JSON null", "{\"sale_id\":null}"),
        (
            "empty then nested",
            "{\"sale_id\":\"\",\"inner\":{\"sale_id\":\"NOT-THIS-ONE-AT-ALL-000000000000\"}}",
        ),
        (
            "space after colon",
            "{\"sale_id\": \"0190a4b2-7c1e-7a33-9df2-9f2f1b2c3d4e\"}",
        ),
    ];
    for (i, (_, payload)) in cases.iter().enumerate() {
        conn.execute(
            "INSERT INTO offline_queue (id, action, payload, status, tenant_id, priority, sale_id) VALUES (?1, 'complete_sale', ?2, 'pending', 'default', 1, NULL)",
            params![format!("backfill-{i}"), payload],
        )
        .unwrap();
    }

    // The statement from 20261029, re-run here so the assertion is about the shipped SQL.
    conn.execute(
        "UPDATE offline_queue SET sale_id = substr(payload, instr(payload, '\"sale_id\":\"') + 11, 36) WHERE sale_id IS NULL AND instr(payload, '\"sale_id\":\"') > 0 AND substr(payload, instr(payload, '\"sale_id\":\"') + 47, 1) = '\"'",
        [],
    )
    .unwrap();

    let read = |i: usize| -> Option<String> {
        conn.query_row(
            "SELECT sale_id FROM offline_queue WHERE id = ?1",
            params![format!("backfill-{i}")],
            |r| r.get(0),
        )
        .unwrap()
    };

    assert_eq!(
        read(0),
        Some("0190a4b2-7c1e-7a33-9df2-9f2f1b2c3d4e".to_owned()),
        "the well-formed payload must be backfilled"
    );
    for (i, (name, _)) in cases.iter().enumerate().skip(1) {
        assert_eq!(
            read(i),
            None,
            "{name}: a value that is not a clean quoted 36-char id must stay NULL -- a WRONG id is worse than a NULL, because the fast branch then compares for equality and silently never matches"
        );
    }
}

// ── LAN CRDT delta replication ─────────────────────────────────

fn crdt_item(id: &str, priority: SyncPriority) -> OfflineQueueItem {
    let mut item = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE","qty_delta":-2}"#);
    item.id = id.into();
    item.tenant_id = "store-a".into();
    item.created_at = "2026-12-22T10:00:00Z".into();
    item.priority = priority;
    item.origin_terminal_id = Some("tablet-a".into());
    item.sale_id = Some("sale-9".into());
    item
}

#[test]
fn apply_crdt_delta_batch_persists_numeric_priority_and_source_identity() {
    let conn = fresh();
    let s = store(&conn);

    let critical = crdt_item("crdt-1", SyncPriority::Critical);
    let low = crdt_item("crdt-2", SyncPriority::Low);
    let inserted = s
        .apply_crdt_delta_batch(&[critical.clone(), low.clone()])
        .expect("the batch applies");
    assert_eq!(inserted, 2, "two new rows are inserted");

    // The stored column is the integer tier every other writer uses, not the
    // lowercase string the old inline shells bound: SQLite would keep that as
    // TEXT and the queue order (priority ASC) would put it after every number.
    let stored: i32 = conn
        .query_row(
            "SELECT priority FROM offline_queue WHERE id = 'crdt-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored, SyncPriority::Critical as i32);

    let pending = s.list_pending_offline().unwrap();
    let critical_row = pending.iter().find(|i| i.id == "crdt-1").unwrap();
    assert_eq!(critical_row.priority, SyncPriority::Critical);
    assert_eq!(critical_row.tenant_id, "store-a");
    assert_eq!(critical_row.origin_terminal_id.as_deref(), Some("tablet-a"));
    assert_eq!(critical_row.sale_id.as_deref(), Some("sale-9"));
    assert_eq!(critical_row.status, OfflineQueueStatus::Pending);
    assert_eq!(critical_row.retry_count, 0);

    // A Critical replicated row must sort ahead of a lower-priority one.
    assert_eq!(
        s.list_pending_offline_for_push_bounded(10).unwrap()[0].id,
        "crdt-1"
    );
}

#[test]
fn apply_crdt_delta_batch_is_idempotent_on_replay_and_does_not_clobber() {
    let conn = fresh();
    let s = store(&conn);
    let item = crdt_item("crdt-replay", SyncPriority::Normal);
    assert_eq!(
        s.apply_crdt_delta_batch(std::slice::from_ref(&item))
            .unwrap(),
        1
    );

    // The local row syncs in between replays.
    s.enqueue_offline(&item.action, &item.payload).unwrap();
    conn.execute(
        "UPDATE offline_queue SET status = 'synced', synced_at = '2026-12-22T10:05:00Z' WHERE id = 'crdt-replay'",
        [],
    )
    .unwrap();

    let replayed = s.apply_crdt_delta_batch(&[item]).unwrap();
    assert_eq!(replayed, 0, "a replayed id is ignored, not re-pended");
    let status: String = conn
        .query_row(
            "SELECT status FROM offline_queue WHERE id = 'crdt-replay'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "synced");
}

#[test]
fn apply_crdt_delta_batch_rolls_back_and_reports_a_failed_insert() {
    let conn = fresh();
    let s = store(&conn);
    // A trigger that fails for one id is the cleanest way to make the second
    // row of a batch fail after the first was inserted.
    conn.execute_batch(
        "CREATE TRIGGER fail_on_boom BEFORE INSERT ON offline_queue
         WHEN NEW.id = 'crdt-boom'
         BEGIN SELECT RAISE(ABORT, 'boom'); END;",
    )
    .unwrap();

    let ok = crdt_item("crdt-ok", SyncPriority::Normal);
    let boom = crdt_item("crdt-boom", SyncPriority::Normal);
    let err = s
        .apply_crdt_delta_batch(&[ok, boom])
        .expect_err("a failed insert must be reported, not discarded");
    assert!(err.to_string().contains("boom"), "unexpected error: {err}");

    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        remaining, 0,
        "the whole batch rolls back, no partial replica"
    );
}

#[test]
fn apply_crdt_delta_batch_reports_and_rolls_back_a_failed_commit() {
    let conn = fresh();
    let s = store(&conn);
    // A deferred foreign key makes the INSERT succeed and the COMMIT fail: the
    // old inline arms discarded the commit result, so this batch would have
    // been reported as applied while SQLite rolled it back.
    conn.execute_batch(
        "PRAGMA foreign_keys = ON;
         CREATE TABLE crdt_fk_probe (pid TEXT NOT NULL REFERENCES offline_queue(id)
             DEFERRABLE INITIALLY DEFERRED);
         CREATE TRIGGER crdt_fk_probe_ins AFTER INSERT ON offline_queue
         BEGIN INSERT INTO crdt_fk_probe(pid) VALUES (NEW.id || '-missing'); END;",
    )
    .unwrap();

    let err = s
        .apply_crdt_delta_batch(&[crdt_item("crdt-fk", SyncPriority::Normal)])
        .expect_err("a failed commit must be reported");
    assert!(
        err.to_string().to_lowercase().contains("foreign key"),
        "unexpected error: {err}"
    );
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(remaining, 0, "a failed commit leaves no replica behind");
}

// ── Enqueue-door validation (core mirror of the sync queue doors) ──
//
// The sync-side doors (`SyncQueue::enqueue*`, 6e5578a82) refuse a
// whitespace-padded/empty action, a non-object payload, and an
// empty/padded tenant, because such a row rides to the server, is
// rejected there, and strands in push-side `failed` with no requeue
// path — or, for a bad tenant, is listed by no tenant push at all.
// The core doors below are the ones the real producers call
// (event-handler enqueuers, the bridge scoped command, the in-tx
// outbox writers), so the same refusal must live here. Every
// production producer writes a bare action name and a `json!`
// object; nothing legitimate is refused.

fn assert_validation_field<T: std::fmt::Debug>(result: Result<T, CoreError>, field: &'static str) {
    match result {
        Err(CoreError::Validation { field: got, .. }) => {
            assert_eq!(got, field, "refusal must name the offending field");
        }
        other => panic!("expected Validation on {field}, got {other:?}"),
    }
}

#[test]
fn enqueue_doors_refuse_garbage_action_and_payload() {
    let conn = fresh();
    let s = store(&conn);

    for action in [
        "",
        " complete_sale",
        "complete_sale ",
        "complete sale",
        ".sale",
    ] {
        assert_validation_field(s.enqueue_offline(action, "{}"), "action");
        assert_validation_field(
            s.enqueue_offline_priority(action, "{}", SyncPriority::Low),
            "action",
        );
        assert_validation_field(s.enqueue_offline_dedup(action, "{}"), "action");
    }
    for payload in ["", "not json", "42", "\"sale\"", "[1,2]", "null", "true"] {
        assert_validation_field(s.enqueue_offline("complete_sale", payload), "payload");
        assert_validation_field(
            s.enqueue_offline_scoped("complete_sale", payload, "store-a", SyncPriority::Low),
            "payload",
        );
        assert_validation_field(s.enqueue_offline_dedup("complete_sale", payload), "payload");
    }
    assert_eq!(
        s.pending_offline_count().unwrap(),
        0,
        "a refused enqueue queues nothing"
    );
}

#[test]
fn enqueue_doors_refuse_empty_or_padded_tenant() {
    let conn = fresh();
    let s = store(&conn);

    // Interior whitespace/control included: the tenant stamp is matched
    // verbatim at push time, so "store a" strands exactly like a padded
    // spelling and is refused at enqueue.
    for tenant in [
        "",
        " store-a",
        "store-a ",
        "store\ta",
        "store a",
        "store\u{1}a",
    ] {
        assert_validation_field(
            s.enqueue_offline_with_tenant("complete_sale", "{}", tenant),
            "tenant_id",
        );
        assert_validation_field(
            s.enqueue_offline_scoped("complete_sale", "{}", tenant, SyncPriority::Low),
            "tenant_id",
        );
        assert_validation_field(
            s.enqueue_settings_update_superseding("theme", "dark", "term-1", tenant),
            "tenant_id",
        );
    }
    assert_eq!(s.pending_offline_count().unwrap(), 0);
}

#[test]
fn enqueue_stores_payload_canonicalised() {
    let conn = fresh();
    let s = store(&conn);

    let item = s
        .enqueue_offline(
            "complete_sale",
            r#"{"b":{"z":1,"a":2},"a":[{"y":1,"x":2}]}"#,
        )
        .unwrap();
    assert_eq!(
        item.payload, r#"{"a":[{"x":2,"y":1}],"b":{"a":2,"z":1}}"#,
        "object keys sorted at every depth, array order preserved"
    );
    let stored: String = conn
        .query_row(
            "SELECT payload FROM offline_queue WHERE id = ?1",
            [&item.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stored, item.payload);
}

#[test]
fn enqueue_dedup_matches_rebuilt_payload_semantically() {
    let conn = fresh();
    let s = store(&conn);

    let first = s
        .enqueue_offline_dedup("complete_sale", r#"{"sale_id":"s-1","total":50}"#)
        .unwrap();
    assert!(first.is_some());
    // Same effect, rebuilt in another key order with padding: the
    // canonicalised store makes the probe see one effect, not two.
    let second = s
        .enqueue_offline_dedup("complete_sale", r#"{ "total" : 50, "sale_id" : "s-1" }"#)
        .unwrap();
    assert!(second.is_none(), "rebuilt payload must dedup");
    assert_eq!(s.pending_offline_count().unwrap(), 1);
}

#[test]
fn enqueue_dedup_matches_respelled_numbers() {
    let conn = fresh();
    let s = store(&conn);

    // Numeric spelling is serialisation, not identity (twin of the
    // sync-side merged-stock effect key): a producer or relay that
    // respells 50 as 50.0 / 1e2 / -0.0 names the same effect, so the
    // canonical stored bytes must fold integral floats to the integer
    // they equal or the dedup probe queues the effect twice.
    let first = s
        .enqueue_offline_dedup(
            "complete_sale",
            r#"{"sale_id":"s-1","total":50,"adjust":-0.0,"nested":{"qty":1e2},"ratio":2.50}"#,
        )
        .unwrap()
        .expect("first enqueue queues");
    assert_eq!(
        first.payload,
        r#"{"adjust":0,"nested":{"qty":100},"ratio":2.5,"sale_id":"s-1","total":50}"#
    );
    let second = s
        .enqueue_offline_dedup(
            "complete_sale",
            r#"{"total":50.0,"sale_id":"s-1","ratio":2.5,"nested":{"qty":100.0},"adjust":0}"#,
        )
        .unwrap();
    assert!(second.is_none(), "respelled numbers must dedup");
    assert_eq!(s.pending_offline_count().unwrap(), 1);

    // Folding must not collide distinct values: a large integer and
    // the nearest float are different numbers, so both queue.
    for seq in ["9007199254740993", "9007199254740992.0"] {
        let queued = s
            .enqueue_offline_dedup(
                "complete_sale",
                &format!(r#"{{"sale_id":"s-2","seq":{seq}}}"#),
            )
            .unwrap();
        assert!(queued.is_some(), "seq {seq} is a distinct effect");
    }
    assert_eq!(s.pending_offline_count().unwrap(), 3);
}

#[test]
fn enqueue_in_tx_refuses_garbage_and_bad_tenant() {
    let conn = fresh();
    let tx = conn.unchecked_transaction().unwrap();

    assert_validation_field(
        Store::enqueue_offline_in_tx(
            &tx,
            " complete_sale",
            "{}",
            "store-7",
            SyncPriority::Critical,
        ),
        "action",
    );
    assert_validation_field(
        Store::enqueue_offline_in_tx(
            &tx,
            "complete_sale",
            "[1]",
            "store-7",
            SyncPriority::Critical,
        ),
        "payload",
    );
    assert_validation_field(
        Store::enqueue_offline_in_tx(&tx, "complete_sale", "{}", "", SyncPriority::Critical),
        "tenant_id",
    );
    assert_validation_field(
        Store::enqueue_offline_in_tx_with_sale_id(
            &tx,
            "complete_sale",
            "{}",
            " store-7",
            SyncPriority::Critical,
            Some("s-1"),
        ),
        "tenant_id",
    );
    let inside: i64 = tx
        .query_row("SELECT COUNT(*) FROM offline_queue", [], |r| r.get(0))
        .unwrap();
    assert_eq!(inside, 0, "refusals write no outbox row");
    drop(tx);
}

#[test]
fn enqueue_preserving_item_refuses_garbage_and_bad_tenant() {
    let conn = fresh();
    let s = store(&conn);

    let mut item = OfflineQueueItem::new(" stock.adjusted", r#"{"sku":"COFFEE"}"#);
    item.tenant_id = "store-a".into();
    assert_validation_field(s.enqueue_offline_preserving_item(&item), "action");

    let mut item = OfflineQueueItem::new("stock.adjusted", "42");
    item.tenant_id = "store-a".into();
    assert_validation_field(s.enqueue_offline_preserving_item(&item), "payload");

    let mut item = OfflineQueueItem::new("stock.adjusted", r#"{"sku":"COFFEE"}"#);
    item.tenant_id = " store-a".into();
    assert_validation_field(s.enqueue_offline_preserving_item(&item), "tenant_id");

    assert_eq!(s.pending_offline_count().unwrap(), 0);
}
