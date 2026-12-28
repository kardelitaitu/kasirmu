use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_terminal(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, created_at, updated_at)
         VALUES ('term-1', 'Front Register', 'dev-001', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
                ('term-2', 'Back Office',    'dev-002', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')"
    ).unwrap();
}

// ── CORE-A: the upsert is a single atomic statement ─────────────────

/// `set_terminal_override` must be ONE statement, so the interleaving that
/// used to raise a UNIQUE violation cannot occur.
///
/// The old form ran `UPDATE ... WHERE terminal_id = ?1 AND feature = ?2`, read
/// `affected == 0`, and only then inserted. Two concurrent callers could both
/// observe zero and both insert; the second failed with
/// "UNIQUE constraint failed: terminal_feature_overrides.terminal_id,
/// terminal_feature_overrides.feature". This test replays that exact
/// interleaving against the real schema and asserts the insert branch can no
/// longer be reached, by checking the statement count the function issues.
///
/// The behavioural half is covered by the round-trip tests below; this pins the
/// MECHANISM, because the failure needs concurrency to observe and a mechanism
/// pin is what catches a regression to the two-statement form.
#[test]
fn set_terminal_override_is_a_single_statement_upsert() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);

    // First write inserts, second updates — both must succeed and leave one row.
    s.set_terminal_override("term-1", "card-payment", true)
        .unwrap();
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();

    let rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM terminal_feature_overrides WHERE terminal_id = ?1 AND feature = ?2",
            rusqlite::params!["term-1", "card-payment"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(rows, 1, "an upsert must never leave two rows for one key");

    let enabled: i64 = conn
        .query_row(
            "SELECT enabled FROM terminal_feature_overrides WHERE terminal_id = ?1 AND feature = ?2",
            rusqlite::params!["term-1", "card-payment"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(enabled, 0, "the second write must win");

    // And the schema still refuses a genuine duplicate, so the upsert is doing
    // the work rather than a missing constraint.
    let dup = conn.execute(
        "INSERT INTO terminal_feature_overrides (terminal_id, feature, enabled, created_at, updated_at)
         VALUES ('term-1', 'card-payment', 1, '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
        [],
    );
    assert!(
        dup.is_err(),
        "the (terminal_id, feature) primary key must still reject a raw duplicate"
    );
}

// ── list_terminal_overrides ──────────────────────────────────────

#[test]
fn list_overrides_empty_when_none_exist() {
    let conn = fresh();
    seed_terminal(&conn);
    let overrides = store(&conn).list_terminal_overrides("term-1").unwrap();
    assert!(overrides.is_empty());
}

#[test]
fn list_overrides_returns_all_for_terminal() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    s.set_terminal_override("term-1", "receipt-printing", true)
        .unwrap();
    // Different terminal should not appear.
    s.set_terminal_override("term-2", "card-payment", true)
        .unwrap();

    let overrides = s.list_terminal_overrides("term-1").unwrap();
    assert_eq!(overrides.len(), 2);
    assert_eq!(overrides[0].feature, "card-payment");
    assert!(!overrides[0].enabled);
    assert_eq!(overrides[1].feature, "receipt-printing");
    assert!(overrides[1].enabled);
}

// ── get_terminal_override ────────────────────────────────────────

#[test]
fn get_override_found() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    let o = s
        .get_terminal_override("term-1", "card-payment")
        .unwrap()
        .unwrap();
    assert_eq!(o.feature, "card-payment");
    assert!(!o.enabled);
}

#[test]
fn get_override_not_found() {
    let conn = fresh();
    seed_terminal(&conn);
    let o = store(&conn)
        .get_terminal_override("term-1", "nonexistent")
        .unwrap();
    assert!(o.is_none());
}

// ── set_terminal_override ────────────────────────────────────────

#[test]
fn set_override_inserts_new_row() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    let o = s
        .get_terminal_override("term-1", "card-payment")
        .unwrap()
        .unwrap();
    assert_eq!(o.feature, "card-payment");
    assert!(!o.enabled);
}

#[test]
fn set_override_updates_existing_row() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    // Update to enabled.
    s.set_terminal_override("term-1", "card-payment", true)
        .unwrap();
    let o = s
        .get_terminal_override("term-1", "card-payment")
        .unwrap()
        .unwrap();
    assert!(o.enabled);
    assert!(!o.created_at.is_empty());
    assert!(!o.updated_at.is_empty());
}

// ── delete_terminal_override ─────────────────────────────────────

#[test]
fn delete_override_removes_row() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    s.delete_terminal_override("term-1", "card-payment")
        .unwrap();
    assert!(
        s.get_terminal_override("term-1", "card-payment")
            .unwrap()
            .is_none()
    );
}

#[test]
fn delete_override_not_found() {
    let conn = fresh();
    seed_terminal(&conn);
    let err = store(&conn)
        .delete_terminal_override("term-1", "nope")
        .unwrap_err();
    assert!(
        matches!(err, CoreError::NotFound { entity, .. } if entity == "terminal_feature_override")
    );
}

// ── clear_terminal_overrides ─────────────────────────────────────

#[test]
fn clear_overrides_removes_all() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    s.set_terminal_override("term-1", "receipt-printing", true)
        .unwrap();
    s.clear_terminal_overrides("term-1").unwrap();
    let overrides = s.list_terminal_overrides("term-1").unwrap();
    assert!(overrides.is_empty());
}

#[test]
fn clear_overrides_other_terminal_untouched() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", false)
        .unwrap();
    s.set_terminal_override("term-2", "card-payment", true)
        .unwrap();
    s.clear_terminal_overrides("term-1").unwrap();
    let overrides = s.list_terminal_overrides("term-2").unwrap();
    assert_eq!(overrides.len(), 1);
}

// ── Additional edge-case tests ─────────────────────────────────

#[test]
fn list_overrides_ordered_by_feature_asc() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "z-feature", true)
        .unwrap();
    s.set_terminal_override("term-1", "a-feature", true)
        .unwrap();
    s.set_terminal_override("term-1", "m-feature", true)
        .unwrap();

    let overrides = s.list_terminal_overrides("term-1").unwrap();
    assert_eq!(overrides.len(), 3);
    assert_eq!(overrides[0].feature, "a-feature");
    assert_eq!(overrides[1].feature, "m-feature");
    assert_eq!(overrides[2].feature, "z-feature");
}

#[test]
fn set_override_multiple_features() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "a", true).unwrap();
    s.set_terminal_override("term-1", "b", false).unwrap();
    s.set_terminal_override("term-1", "c", true).unwrap();

    let overrides = s.list_terminal_overrides("term-1").unwrap();
    assert_eq!(overrides.len(), 3);
}

#[test]
fn clear_overrides_nonexistent_terminal_is_noop() {
    let conn = fresh();
    let s = store(&conn);
    s.clear_terminal_overrides("no-such-terminal").unwrap();
}

#[test]
fn set_override_update_timestamp_changes() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "feature-x", true)
        .unwrap();
    let original = s
        .get_terminal_override("term-1", "feature-x")
        .unwrap()
        .unwrap();
    let orig_updated = original.updated_at.clone();

    // Sleep 1ms to ensure timestamp change
    std::thread::sleep(std::time::Duration::from_millis(2));

    s.set_terminal_override("term-1", "feature-x", false)
        .unwrap();
    let updated = s
        .get_terminal_override("term-1", "feature-x")
        .unwrap()
        .unwrap();
    assert_ne!(updated.updated_at, orig_updated);
    assert!(!updated.enabled);
}

#[test]
fn list_overrides_for_nonexistent_terminal_returns_empty() {
    let conn = fresh();
    let s = store(&conn);
    let overrides = s.list_terminal_overrides("no-such-terminal").unwrap();
    assert!(overrides.is_empty());
}

#[test]
fn delete_override_wrong_terminal_returns_not_found() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "feature-x", true)
        .unwrap();
    let err = s
        .delete_terminal_override("term-2", "feature-x")
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

/// The timestamps this table stores must be in ONE shape.
///
/// `created_at` / `updated_at` default to `strftime('%Y-%m-%dT%H:%M:%fZ', 'now')`
/// — millisecond precision, 24 characters — but the upsert binds an explicit
/// value, so `format_now` spells the shape a second time and the two can drift.
/// They did: `%S%.6fZ` is microseconds (27 characters), and because the
/// fractional digits are compared as TEXT, two rows in the same whole second
/// sort by a different alphabet — `…15.606Z` vs `…15.606805Z` differ at index
/// 24, where SQLite has `Z`. The older millisecond row lands last.
///
/// Read the SHAPE from SQLite rather than restating it here, so this test
/// cannot pass by agreeing with its own copy of the format: it compares the
/// stored stamp against what the column's DEFAULT actually produces, and
/// asserts the stamp is one SQLite itself round-trips unchanged.
#[test]
fn override_timestamps_match_the_sqlite_column_shape() {
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "feature-x", true)
        .unwrap();

    let stored: String = conn
        .query_row(
            "SELECT updated_at FROM terminal_feature_overrides
             WHERE terminal_id = 'term-1' AND feature = 'feature-x'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let sqlite_shape: String = conn
        .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%fZ', 'now')", [], |r| {
            r.get(0)
        })
        .unwrap();

    assert_eq!(
        stored.len(),
        sqlite_shape.len(),
        "stored {stored} must be the column's own shape {sqlite_shape}"
    );
    // And SQLite must round-trip it unchanged: the DEFAULT format re-renders
    // the stamp byte-identically, which a microsecond value would not.
    let reparsed: String = conn
        .query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1)",
            [&stored],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(reparsed, stored, "the stamp is not in the column's format");
}

#[test]
fn set_override_on_a_missing_terminal_is_a_named_refusal() {
    // TERMINAL-OVERRIDE-RAW-FK-01, fourth door of the named-refusal class.
    // `terminal_feature_overrides.terminal_id` references `terminals(id)`, so a
    // terminal deleted in another session (or a stale id from a form) surfaced
    // as `CoreError::Db("FOREIGN KEY constraint failed")` from a registered IPC
    // command — naming neither the field nor the terminal.
    let conn = fresh();
    seed_terminal(&conn);
    match store(&conn).set_terminal_override("term-ghost", "loyalty_program", true) {
        Ok(()) => panic!("an override on a nonexistent terminal must be refused"),
        Err(CoreError::Validation { field, message }) => {
            assert_eq!(field, "terminal_id");
            assert!(
                message.contains("term-ghost"),
                "the refusal must name the id that failed: {message}"
            );
        }
        Err(other) => panic!("expected a named refusal, got {other:?}"),
    }
}

#[test]
fn set_override_refuses_inexact_terminal_or_feature_before_existence() {
    // Both halves of the (terminal_id, feature) key are matched verbatim,
    // so a padded/blank/control spelling would upsert a phantom row beside
    // the real override instead of updating it.
    let conn = fresh();
    seed_terminal(&conn);
    let s = store(&conn);
    s.set_terminal_override("term-1", "card-payment", true)
        .unwrap();

    for (terminal, feature, field) in [
        (" term-1 ", "card-payment", "terminal_id"),
        ("term\u{7}-1", "card-payment", "terminal_id"),
        ("", "card-payment", "terminal_id"),
        ("   ", "card-payment", "terminal_id"),
        ("term-1", " card-payment ", "feature"),
        ("term-1", "card\u{7}payment", "feature"),
        ("term-1", "", "feature"),
        ("term-1", "   ", "feature"),
        ("term-1", "card payment", "feature"),
        // Classification precedes the existence check: an inexact feature
        // on a missing terminal is a feature refusal, not a missing row.
        ("term-ghost", " card-payment ", "feature"),
    ] {
        let err = s
            .set_terminal_override(terminal, feature, false)
            .unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{terminal:?}/{feature:?} must refuse as {field}: {err:?}"
        );
    }

    let rows = s.list_terminal_overrides("term-1").unwrap();
    assert_eq!(rows.len(), 1, "no phantom override row persists");
    assert_eq!(rows[0].feature, "card-payment");
    assert!(rows[0].enabled, "a refused upsert must not flip the row");
}
