use super::*;
use crate::migrations;
use rusqlite::Connection;

fn fresh() -> Connection {
    migrations::fresh_db()
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_audit_entries(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) VALUES
            ('aud-1', 'user-1', 'sale.create',  'sale', 'sale-1', '{\"total\":1000}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-2', 'user-2', 'sale.void',    'sale', 'sale-2', '{\"reason\":\"test\"}', 'success', '2025-01-01T12:05:00.000Z'),
            ('aud-3', 'user-1', 'product.create','product','prod-1','{}','success','2025-01-01T13:00:00.000Z'),
            ('aud-4', 'system', 'user.login',   'user',  'user-1', '{}', 'failure', '2025-01-01T14:00:00.000Z');"
    ).unwrap();
}

// ── log_audit ───────────────────────────────────────────────────

#[test]
fn log_audit_persists_entry() {
    let conn = fresh();
    let s = store(&conn);
    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-99".to_string()),
        Some("{\"total\":500}".to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "sale.create");
    assert_eq!(entries[0].user_id, "user-1");
    assert_eq!(entries[0].target_id.as_deref(), Some("sale-99"));
    assert_eq!(entries[0].outcome, "success");
}

#[test]
fn log_audit_nullable_types() {
    let conn = fresh();
    let s = store(&conn);
    let entry = AuditEntry::new(
        "user-1",
        "test.event",
        None::<String>,
        None::<String>,
        None::<String>,
        "info",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(entries[0].target_type.is_none());
    assert!(entries[0].target_id.is_none());
    assert_eq!(entries[0].details, "{}");
}

#[test]
fn log_audit_multiple_entries() {
    let conn = fresh();
    let s = store(&conn);
    for i in 0..5 {
        let entry = AuditEntry::new(
            "user-1",
            format!("event.{i}"),
            None::<String>,
            None::<String>,
            None::<String>,
            "ok",
        );
        s.log_audit(&entry).unwrap();
    }
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 5);
}

// ── list_audit_entries ──────────────────────────────────────────

#[test]
fn list_audit_entries_empty_db() {
    let conn = fresh();
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn list_audit_entries_returns_all() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 4);
}

#[test]
fn list_audit_entries_ordered_desc() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    // Most recent first.
    assert_eq!(entries[0].id, "aud-4");
    assert_eq!(entries[1].id, "aud-3");
    assert_eq!(entries[2].id, "aud-2");
    assert_eq!(entries[3].id, "aud-1");
}

#[test]
fn list_audit_entries_respects_limit() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(2, 0).unwrap();
    assert_eq!(entries.len(), 2);
}

#[test]
fn list_audit_entries_pagination() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let page1 = store(&conn).list_audit_entries(2, 0).unwrap();
    let page2 = store(&conn).list_audit_entries(2, 2).unwrap();
    assert_eq!(page1.len(), 2);
    assert_eq!(page2.len(), 2);
    assert_ne!(page1[0].id, page2[0].id);
    // Combined should cover all 4.
}

#[test]
fn list_audit_entries_large_offset() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(10, 100).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn list_audit_entries_includes_null_details() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    let login_entry = entries.iter().find(|e| e.action == "user.login").unwrap();
    assert_eq!(login_entry.outcome, "failure");
    assert_eq!(login_entry.details, "{}");
}

#[test]
fn audit_log_with_large_details() {
    let conn = fresh();
    let s = store(&conn);

    let large_details = format!(
        "{{\"payload\":\"{}\",\"metadata\":{{\"count\":{}}}}}",
        "x".repeat(2000),
        42
    );
    assert!(large_details.len() > 2000);

    let entry = AuditEntry::new(
        "user-1",
        "bulk.import",
        Some("product".to_string()),
        Some("batch-99".to_string()),
        Some(large_details.clone()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].details, large_details);
}

#[test]
fn audit_log_multiple_same_action() {
    let conn = fresh();
    let s = store(&conn);

    for i in 0..3 {
        let entry = AuditEntry::new(
            "user-1",
            "inventory.sync",
            Some("inventory".to_string()),
            Some(format!("item-{i}")),
            Some(format!("{{\"qty\":{i}}}")),
            "ok",
        );
        s.log_audit(&entry).unwrap();
    }

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 3);
    // All should have the same action.
    assert!(entries.iter().all(|e| e.action == "inventory.sync"));
    // Should be in reverse chronological order (most recent first).
    assert_eq!(entries[0].target_id.as_deref(), Some("item-2"));
    assert_eq!(entries[1].target_id.as_deref(), Some("item-1"));
    assert_eq!(entries[2].target_id.as_deref(), Some("item-0"));
}

#[test]
fn audit_log_limit_zero_returns_empty() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(0, 0).unwrap();
    assert!(entries.is_empty());
}

#[test]
fn audit_log_exact_limit_matches_total() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let entries = store(&conn).list_audit_entries(4, 0).unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[0].id, "aud-4");
}

#[test]
fn audit_log_very_long_action_name() {
    let conn = fresh();
    let s = store(&conn);

    let long_action = "custom.event.".to_owned() + &"x".repeat(180);
    // "custom.event." = 13 chars, + 180 = 193
    assert_eq!(long_action.len(), 193);

    let entry = AuditEntry::new(
        "admin",
        &long_action,
        Some("test".to_string()),
        None::<String>,
        None::<String>,
        "info",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action.len(), 193);
}

/// ── Additional edge cases (ADR-8 PCI-DSS §10) ───────────────────

#[test]
fn audit_log_duplicate_id_rejected() {
    let conn = fresh();
    let s = store(&conn);

    let entry = AuditEntry::new(
        "user-1",
        "test.dup",
        Some("x".to_string()),
        None::<String>,
        None::<String>,
        "success",
    );
    s.log_audit(&entry).unwrap();

    // Attempt to insert a second entry with the same ID via raw SQL
    let result = conn.execute(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            &entry.id, "user-1", "test.dup", "x", std::option::Option::<&str>::None,
            "{}", "success", &entry.created_at,
        ],
    );
    assert!(
        result.is_err(),
        "duplicate PK should produce SQLITE_CONSTRAINT"
    );
    let err = result.unwrap_err();
    assert!(
        err.to_string().contains("UNIQUE") || err.to_string().contains("constraint"),
        "expected constraint error, got: {err}"
    );

    // Verify only one entry exists
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
}

#[test]
fn audit_log_html_in_details_preserved() {
    let conn = fresh();
    let s = store(&conn);

    // HTML strings should be stored as-is (no sanitization at the DB layer)
    let html_details = r#"{"message":"<script>alert('xss')</script>","input":"<b>bold</b>"}"#;
    let entry = AuditEntry::new(
        "admin",
        "form.submit",
        Some("form".to_string()),
        Some("form-1".to_string()),
        Some(html_details.to_string()),
        "failure",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0].details.contains("<script>"),
        "HTML in details should be stored as-is"
    );
    assert!(entries[0].details.contains("<b>bold</b>"));
}

#[test]
fn audit_log_unicode_in_details() {
    let conn = fresh();
    let s = store(&conn);

    let unicode_details = r#"{"message":"Selamat pagi 🌏","emoji":"✅🚀","cjk":"你好世界"}"#;
    let entry = AuditEntry::new(
        "user-1",
        "i18n.test",
        None::<String>,
        None::<String>,
        Some(unicode_details.to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert!(
        entries[0].details.contains('🌏'),
        "emoji should survive round-trip"
    );
    assert!(
        entries[0].details.contains("你好世界"),
        "CJK should survive round-trip"
    );
}

#[test]
fn audit_log_long_user_id() {
    let conn = fresh();
    let s = store(&conn);

    // 200-char user ID
    let long_user = "user-".to_owned() + &"a".repeat(195);
    assert_eq!(long_user.len(), 200);

    let entry = AuditEntry::new(
        &long_user,
        "bulk.import",
        None::<String>,
        None::<String>,
        None::<String>,
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].user_id.len(), 200);
}

#[test]
fn audit_log_special_chars_target_type() {
    let conn = fresh();
    let s = store(&conn);

    // Dotted namespace path, hyphenated, with numbers
    let entry = AuditEntry::new(
        "system",
        "setting.update",
        Some("oz-pos.settings.v3".to_string()),
        Some("workspace.123".to_string()),
        None::<String>,
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].target_type.as_deref(),
        Some("oz-pos.settings.v3")
    );
    assert_eq!(entries[0].target_id.as_deref(), Some("workspace.123"));
}

// ── Filtered + keyset pagination (AUD-02/AUD-03) ──────────────

#[test]
fn filtered_entries_outcome_filter_matches_db_rows() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let (items, total, has_more) = store(&conn)
        .list_audit_entries_filtered(Some("failure"), None, None, None, 50)
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].action, "user.login");
    assert!(!has_more);
}

#[test]
fn filtered_entries_free_text_query_matches_action_and_target() {
    let conn = fresh();
    seed_audit_entries(&conn);
    // Query matches action (sale) — 2 rows.
    let (items, total, _) = store(&conn)
        .list_audit_entries_filtered(None, Some("sale"), None, None, 50)
        .unwrap();
    assert_eq!(total, 2);
    assert_eq!(items.len(), 2);
    // Query matches target_id (prod-1) — 1 row.
    let (items, total, _) = store(&conn)
        .list_audit_entries_filtered(None, Some("prod-1"), None, None, 50)
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0].id, "aud-3");
}

#[test]
fn filtered_entries_wildcard_query_is_escaped() {
    let conn = fresh();
    let s = store(&conn);
    s.log_audit(&AuditEntry::new(
        "user-1",
        "bulk.import",
        Some("product".to_string()),
        Some("batch-50%".to_string()),
        None::<String>,
        "success",
    ))
    .unwrap();
    // A bare '%' must not match every row — only literal-% rows.
    let (items, total, _) = store(&conn)
        .list_audit_entries_filtered(None, Some("%"), None, None, 50)
        .unwrap();
    assert_eq!(total, 1);
    assert_eq!(items[0].target_id.as_deref(), Some("batch-50%"));
}

#[test]
fn filtered_entries_keyset_cursor_is_stable_and_excludes_prior_rows() {
    let conn = fresh();
    seed_audit_entries(&conn);
    // Page 1: most recent 2 (aud-4, aud-3).
    let (page1, total1, has_more1) = store(&conn)
        .list_audit_entries_filtered(None, None, None, None, 2)
        .unwrap();
    assert_eq!(total1, 4);
    assert_eq!(page1.len(), 2);
    assert_eq!(page1[0].id, "aud-4");
    assert_eq!(page1[1].id, "aud-3");
    assert!(has_more1);

    // Page 2: continue strictly before (created_at, id) of last row.
    let last = &page1[1];
    let (page2, _, has_more2) = store(&conn)
        .list_audit_entries_filtered(None, None, Some(&last.created_at), Some(&last.id), 2)
        .unwrap();
    assert_eq!(page2.len(), 2);
    assert_eq!(page2[0].id, "aud-2");
    assert_eq!(page2[1].id, "aud-1");
    assert!(!has_more2);
}

// ── Export snapshot (AUD-09) ───────────────────────────────────

#[test]
fn export_entries_returns_all_matching_rows_newest_first() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let items = store(&conn).list_audit_entries_export(None, None).unwrap();
    // All 4 rows, newest first (aud-4 … aud-1) — not clamped to a page.
    assert_eq!(items.len(), 4);
    assert_eq!(items[0].id, "aud-4");
    assert_eq!(items[1].id, "aud-3");
    assert_eq!(items[2].id, "aud-2");
    assert_eq!(items[3].id, "aud-1");
}

#[test]
fn export_entries_applies_outcome_and_query_filters() {
    let conn = fresh();
    seed_audit_entries(&conn);
    // Outcome filter only.
    let items = store(&conn)
        .list_audit_entries_export(Some("failure"), None)
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].action, "user.login");
    // Query filter only.
    let items = store(&conn)
        .list_audit_entries_export(None, Some("sale"))
        .unwrap();
    assert_eq!(items.len(), 2);
}

#[test]
fn export_entries_with_no_matches_returns_empty() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let items = store(&conn)
        .list_audit_entries_export(Some("success"), Some("nonexistent-action"))
        .unwrap();
    assert!(items.is_empty());
}

#[test]
fn filtered_entries_limit_clamped_to_200() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let (items, total, _) = store(&conn)
        .list_audit_entries_filtered(None, None, None, None, 10_000)
        .unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(total, 4);
    // 0 clamps to 1 and still returns a row.
    let (items, ..) = store(&conn)
        .list_audit_entries_filtered(None, None, None, None, 0)
        .unwrap();
    assert_eq!(items.len(), 1);
}

// ── Review checkpoints (AUD-04) ────────────────────────────────

fn checkpoint(
    id: &str,
    store: &str,
    reviewer: &str,
    reviewed_at: &str,
) -> crate::AuditReviewCheckpoint {
    crate::AuditReviewCheckpoint {
        id: id.into(),
        store_id: store.into(),
        reviewer_user_id: reviewer.into(),
        reviewed_at: reviewed_at.into(),
        reviewed_through_created_at: "2025-01-01T12:00:00.000Z".into(),
        reviewed_through_id: "aud-1".into(),
    }
}

#[test]
fn save_review_checkpoint_persists_row() {
    let conn = fresh();
    let s = store(&conn);
    let cp = checkpoint("cp-1", "store-a", "user-1", "2025-02-01T00:00:00.000Z");
    s.save_review_checkpoint(&cp).unwrap();

    let latest = s.latest_review_checkpoint().unwrap().unwrap();
    assert_eq!(latest.id, "cp-1");
    assert_eq!(latest.store_id, "store-a");
    assert_eq!(latest.reviewer_user_id, "user-1");
    assert_eq!(latest.reviewed_through_id, "aud-1");
}

#[test]
fn save_review_checkpoint_emits_audit_review_event() {
    let conn = fresh();
    let s = store(&conn);
    let cp = checkpoint("cp-1", "store-a", "user-1", "2025-02-01T00:00:00.000Z");
    s.save_review_checkpoint(&cp).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "audit.review");
    assert_eq!(
        entries[0].target_type.as_deref(),
        Some("audit_review_checkpoint")
    );
    assert_eq!(entries[0].target_id.as_deref(), Some("cp-1"));
    assert!(entries[0].details.contains("reviewed_through_id"));
}

#[test]
fn latest_review_checkpoint_returns_newest() {
    let conn = fresh();
    let s = store(&conn);
    s.save_review_checkpoint(&checkpoint(
        "cp-1",
        "store-a",
        "user-1",
        "2025-02-01T00:00:00.000Z",
    ))
    .unwrap();
    s.save_review_checkpoint(&checkpoint(
        "cp-2",
        "store-a",
        "user-2",
        "2025-03-01T00:00:00.000Z",
    ))
    .unwrap();

    let latest = s.latest_review_checkpoint().unwrap().unwrap();
    assert_eq!(latest.id, "cp-2");
    assert_eq!(latest.reviewer_user_id, "user-2");
}

#[test]
fn latest_review_checkpoint_empty_is_none() {
    let conn = fresh();
    assert!(store(&conn).latest_review_checkpoint().unwrap().is_none());
}
#[test]
fn count_audit_entries_after_counts_full_table() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let s = store(&conn);
    // All 4 rows are after 2024.
    assert_eq!(
        s.count_audit_entries_after("2024-01-01T00:00:00.000Z")
            .unwrap(),
        4
    );
    // Only aud-4 is after 13:30.
    assert_eq!(
        s.count_audit_entries_after("2025-01-01T13:30:00.000Z")
            .unwrap(),
        1
    );
    // Nothing after 2026.
    assert_eq!(
        s.count_audit_entries_after("2026-01-01T00:00:00.000Z")
            .unwrap(),
        0
    );
}

#[test]
fn count_audit_entries_after_cursor_uses_id_tiebreak_and_skips_review_events() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, details, outcome, created_at) VALUES
            ('aud-1', 'user-1', 'sale.create', '{}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-2', 'user-1', 'sale.void', '{}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-3', 'user-1', 'sale.create', '{}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-4', 'user-1', 'audit.review', '{}', 'success', '2025-01-01T13:00:00.000Z'),
            ('aud-5', 'user-1', 'sale.create', '{}', 'success', '2025-01-01T14:00:00.000Z');",
    )
    .unwrap();
    let s = store(&conn);
    // Same timestamp as the mark, later id: still unreviewed. The
    // audit.review meta-event never counts, or zero is unreachable.
    assert_eq!(
        s.count_audit_entries_after_cursor("2025-01-01T12:00:00.000Z", "aud-2")
            .unwrap(),
        2,
        "aud-3 (tie-break) and aud-5; aud-4 is the review itself"
    );
    assert_eq!(
        s.count_audit_entries_after_cursor("2025-01-01T14:00:00.000Z", "aud-5")
            .unwrap(),
        0
    );
    // No-checkpoint form: everything reviewable.
    assert_eq!(
        s.count_audit_entries_after_cursor("1970-01-01T00:00:00.000Z", "")
            .unwrap(),
        4
    );
}

// ── Sensitive-detail sanitisation (AUD-06) ─────────────────────

#[test]
fn log_audit_redacts_sensitive_keys() {
    let conn = fresh();
    let s = store(&conn);
    let entry = AuditEntry::new(
        "user-1",
        "login",
        None::<String>,
        None::<String>,
        Some(
            "{\"user\":\"admin\",\"password\":\"hunter2\",\"api_key\":\"sk-123\",\"pin\":\"4321\"}"
                .to_string(),
        ),
        "failure",
    );
    s.log_audit(&entry).unwrap();
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert!(!entries[0].details.contains("hunter2"));
    assert!(!entries[0].details.contains("sk-123"));
    assert!(!entries[0].details.contains("4321"));
    assert!(entries[0].details.contains("[REDACTED]"));
    // Non-sensitive values survive.
    assert!(entries[0].details.contains("admin"));
}

#[test]
fn log_audit_redacts_nested_sensitive_keys() {
    let conn = fresh();
    let s = store(&conn);
    let entry = AuditEntry::new(
        "user-1",
        "sale.refund",
        None::<String>,
        None::<String>,
        Some("{\"reason\":\"ok\",\"card\":{\"card_number\":\"4242\",\"cvv\":\"123\"}}".to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert!(!entries[0].details.contains("4242"));
    assert!(!entries[0].details.contains("\"123\""));
    assert!(entries[0].details.contains("[REDACTED]"));
    assert!(entries[0].details.contains("\"reason\":\"ok\""));
}

#[test]
fn log_audit_truncates_oversized_details() {
    let conn = fresh();
    let s = store(&conn);
    let big = format!("{{\"payload\":\"{}\"}}", "x".repeat(10_000));
    let entry = AuditEntry::new(
        "user-1",
        "bulk.import",
        None::<String>,
        None::<String>,
        Some(big.clone()),
        "success",
    );
    s.log_audit(&entry).unwrap();
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert!(entries[0].details.len() < big.len());
    assert!(entries[0].details.ends_with("[truncated]"));
}

#[test]
fn log_audit_keeps_non_secret_json_intact() {
    let conn = fresh();
    let s = store(&conn);
    let details = "{\"total_minor\":1000,\"reason\":\"test\"}";
    let entry = AuditEntry::new(
        "user-1",
        "sale.void",
        None::<String>,
        None::<String>,
        Some(details.to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert!(entries[0].details.contains("1000"));
    assert!(!entries[0].details.contains("[REDACTED]"));
}

// ── Tier audit retention sweep (todo-global-saas-2.md P1) ───────

use crate::subscription::SubscriptionTier;

/// Insert an audit row with an explicit RFC3339 timestamp and id.
fn insert_audit_at(conn: &Connection, id: &str, created_at: &str) {
    conn.execute(
        "INSERT INTO audit_log (id, user_id, action, details, outcome, created_at)
         VALUES (?1, 'sweeper-test', 'sale.void', '{}', 'success', ?2)",
        rusqlite::params![id, created_at],
    )
    .unwrap();
}

/// Count rows in audit_log.
fn audit_count(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
        .unwrap()
}

/// The sweep must leave the trigger marker disarmed after every path.
fn marker_count(conn: &Connection) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM settings WHERE key = 'audit.retention_sweep_active'",
        [],
        |r| r.get(0),
    )
    .unwrap()
}

#[test]
fn audit_retention_row_inside_window_survives() {
    let conn = fresh();
    let s = store(&conn);
    // Plus = 90 days. `now` is far in the future of the seeded timestamps;
    // a row 10 days old is inside the window.
    let now = "2100-01-01T00:00:00.000Z";
    insert_audit_at(&conn, "aud-win", "2099-12-22T00:00:00.000Z");
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Plus, now)
        .unwrap();
    assert_eq!(deleted, 0, "nothing is past the Plus window");
    assert_eq!(audit_count(&conn), 1);
    assert_eq!(marker_count(&conn), 0, "marker must not linger");
}

#[test]
fn audit_retention_row_outside_window_is_swept() {
    let conn = fresh();
    let s = store(&conn);
    // Plus = 90 days: a row 91 days old is out, a row 89 days old is in.
    let now = "2100-01-01T00:00:00.000Z";
    insert_audit_at(&conn, "aud-old", "2099-10-02T00:00:00.000Z");
    insert_audit_at(&conn, "aud-new", "2099-10-04T00:00:00.000Z");
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Plus, now)
        .unwrap();
    assert_eq!(deleted, 1, "only the 91-day-old row is past the window");
    assert_eq!(audit_count(&conn), 1);
    let remaining = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(remaining[0].id, "aud-new");
    assert_eq!(marker_count(&conn), 0);
}

#[test]
fn audit_retention_window_is_measured_from_event_timestamp() {
    // The schedule is measured from the EVENT timestamp, not from row
    // insertion order: insert the IN-WINDOW row first and the EXPIRED row
    // second (higher rowid, newer in the table) — only the expired one
    // goes, despite being the most recently inserted.
    let conn = fresh();
    let s = store(&conn);
    let now = "2100-01-01T00:00:00.000Z";
    insert_audit_at(&conn, "aud-in-window", "2099-12-22T00:00:00.000Z");
    insert_audit_at(&conn, "aud-expired-but-late", "2099-01-01T00:00:00.000Z");
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Plus, now)
        .unwrap();
    assert_eq!(deleted, 1, "event timestamp, not insertion order, decides");
    let remaining = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "aud-in-window");
    assert_eq!(marker_count(&conn), 0);
}

#[test]
fn audit_retention_per_tier_windows() {
    // One row exactly N days + 1ms old is expired for every tier with a
    // shorter window and survives for every tier with a longer one.
    let cases: &[(SubscriptionTier, &str, usize)] = &[
        // 200 days old: Plus(90) and Pro(180) sweep it;
        // Premium(365)/Enterprise(1095) keep it.
        (SubscriptionTier::Plus, "2099-06-15T00:00:00.000Z", 1),
        (SubscriptionTier::Pro, "2099-06-15T00:00:00.000Z", 1),
        (SubscriptionTier::Premium, "2099-06-15T00:00:00.000Z", 0),
        (SubscriptionTier::Enterprise, "2099-06-15T00:00:00.000Z", 0),
    ];
    for (tier, ts, expected) in cases {
        let conn = fresh();
        let s = store(&conn);
        insert_audit_at(&conn, "aud-tier", ts);
        let deleted = s
            .sweep_audit_retention(tier, "2100-01-01T00:00:00.000Z")
            .unwrap();
        assert_eq!(
            deleted, *expected,
            "tier {tier:?} swept {deleted} rows, expected {expected}"
        );
        assert_eq!(marker_count(&conn), 0);
    }
}

#[test]
fn audit_retention_free_purges_everything() {
    // Free has NO retention entitlement: every row goes, regardless of
    // age ("Free has no tenant-facing audit logs").
    let conn = fresh();
    let s = store(&conn);
    let now = "2100-01-01T00:00:00.000Z";
    insert_audit_at(&conn, "aud-fresh", now); // brand new — still purged
    insert_audit_at(&conn, "aud-ancient", "2019-01-01T00:00:00.000Z");
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Free, now)
        .unwrap();
    assert_eq!(deleted, 2);
    assert_eq!(audit_count(&conn), 0);
    assert_eq!(marker_count(&conn), 0);
}

#[test]
fn audit_retention_sweep_is_noop_when_nothing_expired() {
    let conn = fresh();
    let s = store(&conn);
    // Empty-table fast path (paid tier, nothing at all).
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Enterprise, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(deleted, 0);
    // Free on an empty table also fast-paths (no transaction, no marker).
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Free, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(deleted, 0);

    // Non-empty table, nothing past the cutoff (paid tier): the row 1ms
    // inside the Enterprise window survives.
    insert_audit_at(&conn, "aud-live", "2099-12-31T23:59:59.999Z");
    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Enterprise, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(deleted, 0);
    assert_eq!(audit_count(&conn), 1);
    assert_eq!(marker_count(&conn), 0, "no sweep left a marker behind");
}

#[test]
fn audit_retention_sweep_is_idempotent() {
    let conn = fresh();
    let s = store(&conn);
    insert_audit_at(&conn, "aud-x", "2099-01-01T00:00:00.000Z");
    let first = s
        .sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
        .unwrap();
    let second = s
        .sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(first, 1);
    assert_eq!(second, 0, "second sweep finds nothing to do");
}

#[test]
fn audit_retention_trigger_still_blocks_direct_delete() {
    // The carve-out is transaction-scoped: a plain DELETE outside a live
    // sweep must still hit the immutability trigger.
    let conn = fresh();
    insert_audit_at(&conn, "aud-locked", "2019-01-01T00:00:00.000Z");
    let err = conn
        .execute("DELETE FROM audit_log WHERE id = 'aud-locked'", [])
        .unwrap_err();
    assert!(
        err.to_string().contains("immutable"),
        "expected the immutability trigger, got: {err}"
    );
}

#[test]
fn audit_retention_update_remains_absolutely_immutable() {
    // Deletion is the implemented retention policy; UPDATE stays blocked
    // with NO carve-out (migration 20260920 touches only the DELETE
    // trigger).
    let conn = fresh();
    insert_audit_at(&conn, "aud-frozen", "2019-01-01T00:00:00.000Z");
    let err = conn
        .execute(
            "UPDATE audit_log SET details = '{}' WHERE id = 'aud-frozen'",
            [],
        )
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "got: {err}");
}

#[test]
fn audit_retention_bad_now_timestamp_fails_closed() {
    let conn = fresh();
    let s = store(&conn);
    insert_audit_at(&conn, "aud-badts", "2099-01-01T00:00:00.000Z");
    let err = s
        .sweep_audit_retention(&SubscriptionTier::Plus, "not-a-timestamp")
        .unwrap_err();
    assert!(
        err.to_string().contains("bad `now` timestamp"),
        "got: {err}"
    );
    assert_eq!(audit_count(&conn), 1, "nothing deleted on error");
    assert_eq!(marker_count(&conn), 0);
}

#[test]
fn audit_chain_verification_survives_a_retention_sweep() {
    // The retention sweep deletes a PREFIX of the hash chain by design, so
    // the first surviving row names a predecessor that no longer exists.
    // Verification must not read a sanctioned sweep as tampering: the sweep
    // records the deleted tail as a re-anchor and verification starts there.
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let mut ids = Vec::new();
    for created_at in [
        "2099-10-01T00:00:00.000Z", // 92 days before `now`: swept
        "2099-10-02T00:00:00.000Z", // 91 days before `now`: swept
        "2099-10-05T00:00:00.000Z", // 88 days before `now`: kept
    ] {
        let mut entry = AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some("sale-1"),
            Some("{}"),
            "success",
        );
        entry.created_at = created_at.to_string();
        s.log_audit(&entry).unwrap();
        ids.push(entry.id);
    }

    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(deleted, 2, "the two rows past the Plus window are swept");

    let res = s.verify_audit_chain().unwrap();
    assert!(
        res.is_valid,
        "a sanctioned retention sweep must not be reported as tampering; broken at {:?}",
        res.broken_at_id
    );
    assert_eq!(res.total_checked, 1);
    assert_eq!(
        s.list_audit_entries(10, 0).unwrap()[0].id,
        ids[2],
        "the in-window row survives"
    );
}

#[test]
fn audit_chain_verification_still_detects_a_prefix_deletion_after_a_sweep() {
    // The re-anchor must not become a licence to delete: the anchor names the
    // exact row the sweep removed, so deleting the NEXT oldest row out of band
    // still breaks continuity.
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let mut ids = Vec::new();
    for created_at in [
        "2099-10-01T00:00:00.000Z", // swept
        "2099-10-05T00:00:00.000Z", // becomes the chain head
        "2099-10-06T00:00:00.000Z",
    ] {
        let mut entry = AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some("sale-1"),
            Some("{}"),
            "success",
        );
        entry.created_at = created_at.to_string();
        s.log_audit(&entry).unwrap();
        ids.push(entry.id);
    }

    let deleted = s
        .sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
        .unwrap();
    assert_eq!(deleted, 1, "only the row past the Plus window is swept");
    assert!(
        s.verify_audit_chain().unwrap().is_valid,
        "the sweep itself re-anchors the surviving chain"
    );

    conn.execute_batch(&format!(
        "DROP TRIGGER audit_log_immutable_delete;
         DELETE FROM audit_log WHERE id = '{}';",
        ids[1]
    ))
    .unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(
        !res.is_valid,
        "an out-of-band prefix deletion stays detectable"
    );
    assert_eq!(res.broken_at_id.as_deref(), Some(ids[2].as_str()));
}

#[test]
fn audit_chain_verification_is_clean_after_a_free_purge_then_a_new_entry() {
    // Free purges the WHOLE log, which must clear the re-anchor as well: the
    // first entry written afterwards has a NULL previous_hash (the table was
    // empty), so a leftover anchor would fail continuity forever.
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let mut old = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-1"),
        Some("{}"),
        "success",
    );
    old.created_at = "2099-10-01T00:00:00.000Z".to_string();
    s.log_audit(&old).unwrap();
    let mut kept = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-2"),
        Some("{}"),
        "success",
    );
    kept.created_at = "2099-12-30T00:00:00.000Z".to_string();
    s.log_audit(&kept).unwrap();
    assert_eq!(
        s.sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
            .unwrap(),
        1,
        "a partial sweep leaves a re-anchor behind"
    );

    assert_eq!(
        s.sweep_audit_retention(&SubscriptionTier::Free, "2100-01-01T00:00:00.000Z")
            .unwrap(),
        1,
        "Free purges the surviving row"
    );
    assert_eq!(audit_count(&conn), 0);

    let mut restarted = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-3"),
        Some("{}"),
        "success",
    );
    restarted.created_at = "2100-01-02T00:00:00.000Z".to_string();
    s.log_audit(&restarted).unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(
        res.is_valid,
        "a purged-then-restarted log must verify clean; broken at {:?}",
        res.broken_at_id
    );
    assert_eq!(res.total_checked, 1);
}

#[test]
fn audit_chain_verification_is_clean_after_a_partial_sweep_that_removes_every_chained_row() {
    // A tier sweep can remove the WHOLE chain without being the purge: every
    // row simply predates the window. The re-anchor must then be cleared like
    // a purge does — otherwise the next entry, whose previous_hash is NULL
    // because the table was empty, fails continuity forever.
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    for (created_at, target) in [
        ("2099-10-01T00:00:00.000Z", "sale-1"),
        ("2099-10-02T00:00:00.000Z", "sale-2"),
    ] {
        let mut entry = AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some(target),
            Some("{}"),
            "success",
        );
        entry.created_at = created_at.to_string();
        s.log_audit(&entry).unwrap();
    }

    assert_eq!(
        s.sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
            .unwrap(),
        2,
        "every row predates the Plus window"
    );
    assert_eq!(audit_count(&conn), 0);

    let mut restarted = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-3"),
        Some("{}"),
        "success",
    );
    restarted.created_at = "2100-01-02T00:00:00.000Z".to_string();
    s.log_audit(&restarted).unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(
        res.is_valid,
        "a chain that was swept empty must restart clean; broken at {:?}",
        res.broken_at_id
    );
    assert_eq!(res.total_checked, 1);
}

// ── Filtered export (security-event export, owner ruling D61-7) ──

#[test]
fn filtered_export_actions_allowlist_restricts_rows() {
    let conn = fresh();
    seed_audit_entries(&conn);
    // Restricted to the two sale actions.
    let items = store(&conn)
        .list_audit_entries_export_filtered(
            Some(&["sale.create", "sale.void"]),
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "aud-2");
    assert_eq!(items[1].id, "aud-1");
    // Empty allow-list fails CLOSED: a caller that forgets to populate
    // its allow-list must not be rewarded with every audit row (the
    // shared WHERE builder's rule, carried into the export).
    let items = store(&conn)
        .list_audit_entries_export_filtered(Some(&[]), None, None, None, None, None)
        .unwrap();
    assert!(items.is_empty());
}

#[test]
fn filtered_export_actor_is_exact_user_id_match() {
    let conn = fresh();
    seed_audit_entries(&conn);
    conn.execute(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
         VALUES ('aud-5', 'user-10', 'sale.create', 'sale', 'sale-10', '{}', 'success', '2025-01-01T15:00:00.000Z')",
        [],
    )
    .unwrap();
    // EXACT match (journal D84 ruling 2): user-1 must not pick up the
    // user-10 row the way a LIKE filter would.
    let items = store(&conn)
        .list_audit_entries_export_filtered(None, Some("user-1"), None, None, None, None)
        .unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|e| e.user_id == "user-1"));
    // 'system' resolves the SYSTEM_ACTOR rows naturally — the column
    // literal is the value.
    let items = store(&conn)
        .list_audit_entries_export_filtered(None, Some("system"), None, None, None, None)
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "aud-4");
}

#[test]
fn filtered_export_date_bounds_inclusive_after_exclusive_before() {
    let conn = fresh();
    seed_audit_entries(&conn);
    // created_after is INCLUSIVE: aud-3 sits exactly at 13:00 and IS returned.
    let items = store(&conn)
        .list_audit_entries_export_filtered(
            None,
            None,
            Some("2025-01-01T13:00:00.000Z".into()),
            None,
            None,
            None,
        )
        .unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].id, "aud-4");
    assert_eq!(items[1].id, "aud-3");
    // created_before is EXCLUSIVE: aud-4 sits exactly at 14:00 and is NOT.
    let items = store(&conn)
        .list_audit_entries_export_filtered(
            None,
            None,
            None,
            Some("2025-01-01T14:00:00.000Z".into()),
            None,
            None,
        )
        .unwrap();
    assert_eq!(items.len(), 3);
    assert!(items.iter().all(|e| e.id != "aud-4"));
    // Fixed-width strftime values sort lexicographically == chronologically.
    let items = store(&conn)
        .list_audit_entries_export_filtered(
            None,
            None,
            Some("2025-01-01T12:05:00.000Z".into()),
            Some("2025-01-01T13:00:00.000Z".into()),
            None,
            None,
        )
        .unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "aud-2");
}

#[test]
fn filtered_export_combined_filters() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let items = store(&conn)
        .list_audit_entries_export_filtered(
            Some(&["sale.create", "product.create"]),
            Some("user-1"),
            Some("2025-01-01T12:05:00.000Z".into()),
            None,
            None,
            None,
        )
        .unwrap();
    // sale.create falls before the `after` bound; product.create survives
    // actions + actor + date together.
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].id, "aud-3");
}

// ── In-transaction audit writer (log_audit_in_tx / has_audit_row_for) ──
//
// Shared primitive for the settlement doors: write the audit row inside
// the SAME transaction as the rows it describes (the pattern refunds.rs
// already uses by hand), and probe it idempotently, so the sale.completed
// audit row can no longer be lost to a crash between commit and publish
// on the handler's separate connection.
//
// HEAD-failure status, for the whole block: explicitly NOT measured.
// log_audit_in_tx and has_audit_row_for are introduced by this change, so
// this file does not compile against HEAD — a missing-symbol compile
// failure by construction, not a behavioural one. No HEAD run of these
// tests exists or can exist.

/// HEAD-failure: not measurable — the function under test does not exist
/// at HEAD (compile failure by construction).
///
/// The success path of the door contract: the audit row enters the
/// caller's transaction and becomes visible exactly when that transaction
/// commits, together with whatever else it carried.
#[test]
fn log_audit_in_tx_row_persists_after_commit() {
    let mut conn = fresh();
    let entry = AuditEntry::new(
        "", // system-initiated, handler-shaped
        "sale.completed",
        Some("sale"),
        Some("sale-c1"),
        Some("{\"total_minor\":1500}"),
        "success",
    );
    let tx = conn.transaction().unwrap();
    Store::log_audit_in_tx(&tx, &entry).unwrap();
    tx.commit().unwrap();

    assert_eq!(audit_count(&conn), 1);
    let stored = store(&conn).list_audit_entries(10, 0).unwrap();
    assert_eq!(stored[0].action, "sale.completed");
    assert_eq!(stored[0].user_id, "");
    assert_eq!(stored[0].target_id.as_deref(), Some("sale-c1"));
    assert_eq!(stored[0].outcome, "success");
}

/// HEAD-failure: not measurable — the function under test does not exist
/// at HEAD (compile failure by construction).
///
/// The atomicity half of the door contract: log_audit_in_tx never writes
/// outside the caller's transaction. rusqlite rolls a Transaction BACK
/// when it is dropped without commit, so a settlement that dies mid-way
/// (panic, error return, crash) leaves no half-written audit row behind.
/// This is the dropped-transaction case stated honestly: a dropped tx
/// MUST NOT leave the row visible — a row that survived a dropped
/// transaction would mean the writer had bypassed the transaction.
#[test]
fn log_audit_in_tx_row_vanishes_on_drop_without_commit() {
    let mut conn = fresh();
    let entry = AuditEntry::new(
        "",
        "sale.completed",
        Some("sale"),
        Some("sale-d1"),
        Some("{}"),
        "success",
    );
    {
        let tx = conn.transaction().unwrap();
        Store::log_audit_in_tx(&tx, &entry).unwrap();
        // Scope ends with no commit and no rollback: plain drop.
    }
    assert_eq!(audit_count(&conn), 0);
}

/// HEAD-failure: not measurable — the function under test does not exist
/// at HEAD (compile failure by construction).
///
/// The explicit-rollback twin of the drop test: a settlement that rolls
/// back deliberately (validation failure after the audit write seat)
/// takes the audit row down with it.
#[test]
fn log_audit_in_tx_row_vanishes_on_explicit_rollback() {
    let mut conn = fresh();
    let entry = AuditEntry::new(
        "",
        "sale.completed",
        Some("sale"),
        Some("sale-r0"),
        Some("{}"),
        "success",
    );
    let tx = conn.transaction().unwrap();
    Store::log_audit_in_tx(&tx, &entry).unwrap();
    tx.rollback().unwrap();
    assert_eq!(audit_count(&conn), 0);
}

/// HEAD-failure: not measurable — the function under test does not exist
/// at HEAD (compile failure by construction).
///
/// AUD-06 through the second writer: details that would leak secrets are
/// redacted before persistence, exactly as the standalone log_audit
/// redacts. A door-written row must not become a redaction bypass.
#[test]
fn log_audit_in_tx_redacts_sensitive_details() {
    let mut conn = fresh();
    let leaky =
        "{\"sale_id\":\"sale-r1\",\"api_key\":\"sk-live-secret\",\"session_token\":\"tok-123\"}";
    let entry = AuditEntry::new(
        "",
        "sale.completed",
        Some("sale"),
        Some("sale-r1"),
        Some(leaky),
        "success",
    );
    let tx = conn.transaction().unwrap();
    Store::log_audit_in_tx(&tx, &entry).unwrap();
    tx.commit().unwrap();

    let stored = store(&conn).list_audit_entries(10, 0).unwrap();
    let details = &stored[0].details;
    assert!(
        !details.contains("sk-live-secret"),
        "api_key leaked: {details}"
    );
    assert!(
        !details.contains("tok-123"),
        "session_token leaked: {details}"
    );
    assert!(details.contains("[REDACTED]"), "marker missing: {details}");
    assert!(
        details.contains("sale-r1"),
        "non-secret field lost: {details}"
    );
}

/// HEAD-failure: not measurable — the function under test does not exist
/// at HEAD (compile failure by construction).
///
/// The guard contract the doors will rely on: inside ONE transaction the
/// probe answers false before the write and true after, so the check and
/// the insert see the same snapshot. Outcome is irrelevant to the probe
/// (a failure row counts), and a different action or target does not
/// collide. After commit the same probe, handed the bare connection,
/// still answers true.
#[test]
fn has_audit_row_for_false_before_true_after_in_same_tx() {
    let mut conn = fresh();
    let tx = conn.transaction().unwrap();

    assert!(!Store::has_audit_row_for(&tx, "sale.completed", "sale-p1").unwrap());

    let ok = AuditEntry::new(
        "",
        "sale.completed",
        Some("sale"),
        Some("sale-p1"),
        Some("{}"),
        "success",
    );
    Store::log_audit_in_tx(&tx, &ok).unwrap();
    assert!(Store::has_audit_row_for(&tx, "sale.completed", "sale-p1").unwrap());

    // Outcome is irrelevant: a failure-outcome row satisfies the probe.
    let failed = AuditEntry::new(
        "",
        "sale.completed",
        Some("sale"),
        Some("sale-p2"),
        Some("{}"),
        "failure",
    );
    Store::log_audit_in_tx(&tx, &failed).unwrap();
    assert!(Store::has_audit_row_for(&tx, "sale.completed", "sale-p2").unwrap());

    // Other action, other target: no collision.
    assert!(!Store::has_audit_row_for(&tx, "sale.refund", "sale-p1").unwrap());
    assert!(!Store::has_audit_row_for(&tx, "sale.completed", "sale-p3").unwrap());

    tx.commit().unwrap();
    assert!(Store::has_audit_row_for(&conn, "sale.completed", "sale-p1").unwrap());
}

// ── log_audit: the transaction states (C8-adjacent audit recipe) ─────

/*
 * HONESTY NOTE, part of the acceptance: NONE of these four tests can
 * discriminate pre-fix from post-fix on its own. The bare
 * `self.conn.execute(...)` this replaced was already atomic in autocommit and
 * already JOINED an open transaction, so it passes all four unchanged. The
 * discriminating test is `log_audit_inside_open_tx_does_not_error` run against
 * the NAIVE WRAP (an unconditional `unchecked_transaction()`), which fails with
 * "cannot start a transaction within a transaction" — that is what the branch
 * buys, and it is why the branch exists.
 */

/// One audit entry keyed by `target_id` (the id is generated by `new`).
fn entry_for(target: &str) -> AuditEntry {
    AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some(target.to_string()),
        Some("{\"total\":500}".to_string()),
        "success",
    )
}

#[test]
fn log_audit_standalone_writes_exactly_one_committed_row() {
    let conn = fresh();
    let s = store(&conn);
    s.log_audit(&entry_for("sale-standalone")).unwrap();
    assert_eq!(audit_count(&conn), 1, "one call, one row");
    assert!(
        conn.is_autocommit(),
        "log_audit must not leave a transaction open on the caller's connection: the next write on this handle would silently join it"
    );
}

#[test]
fn log_audit_inside_open_tx_does_not_error() {
    let mut conn = fresh();
    let tx = conn.transaction().unwrap();
    let s = Store::new(&tx);
    let result = s.log_audit(&entry_for("sale-in-tx"));
    assert!(
        result.is_ok(),
        "log_audit must JOIN the caller's transaction, never open a nested BEGIN — SQLite has no nested BEGIN, so an unconditional unchecked_transaction() fails with \"cannot start a transaction within a transaction\"; got {:?}",
        result.err()
    );
    // The row is visible INSIDE the transaction, from the same connection.
    assert_eq!(audit_count(&tx), 1, "the row joins the open transaction");
    drop(tx); // skipcq: RS-E1011 -- rollback
    assert_eq!(
        audit_count(&conn),
        0,
        "the joined row dies with the transaction it joined"
    );
}

#[test]
fn log_audit_inside_open_tx_is_lost_on_caller_rollback() {
    // The deliberate semantic, stated as a test: an action whose transaction
    // rolled back did NOT happen, so an audit row for it would be a phantom —
    // a record of an event that never occurred. A caller that needs a row to
    // survive its own rollback writes on its own connection after committing.
    let mut conn = fresh();
    // Short-lived Store handles: `conn.transaction()` needs the mutable
    // borrow, so no Store may stay alive across it.
    store(&conn)
        .log_audit(&entry_for("sale-committed"))
        .unwrap();
    assert_eq!(audit_count(&conn), 1);

    let tx = conn.transaction().unwrap();
    Store::new(&tx)
        .log_audit(&entry_for("sale-rolled-back"))
        .unwrap();
    assert_eq!(audit_count(&tx), 2, "both rows are visible inside the tx");
    tx.rollback().unwrap();

    assert_eq!(
        audit_count(&conn),
        1,
        "the rolled-back action leaves no audit trail, and the committed row is untouched"
    );
    let rows = store(&conn).list_audit_entries(10, 0).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].target_id.as_deref(), Some("sale-committed"));
}

#[test]
fn log_audit_never_writes_two_rows_for_one_call() {
    let conn = fresh();
    let s = store(&conn);
    s.log_audit(&entry_for("sale-once")).unwrap();
    assert_eq!(audit_count(&conn), 1, "one call must write exactly one row");
    // A second, SEPARATE call is a second row — the assertion above is about
    // one call, not about a de-duplicating writer.
    s.log_audit(&entry_for("sale-twice")).unwrap();
    assert_eq!(audit_count(&conn), 2);
}
/// MSL-17: the immutability carve-out is keyed on a SETTINGS ROW, and every
/// lane — including the two untrusted ones — may write that row.
///
/// `audit_log_immutable_delete` (migration 20260920) raises UNLESS
/// `settings['audit.retention_sweep_active']` exists. The sweep holds that
/// marker only inside its own transaction, which stops another connection
/// seeing it COINCIDENTALLY. It does not stop anyone writing the key on their
/// own connection and leaving it there — and `IngestPolicy::admits` returns
/// `true` for this key in ALL THREE lanes, so a `.kasirpkg` import or a
/// remote-sync payload can forge it.
#[test]
fn a_forged_sweep_marker_defeats_audit_immutability() {
    let conn = fresh();
    insert_audit_at(&conn, "aud-plain", "2019-01-01T00:00:00.000Z");

    // Baseline: without the marker the trigger holds (the existing pin).
    let err = conn
        .execute("DELETE FROM audit_log WHERE id = 'aud-plain'", [])
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "got: {err}");

    // Now write the key the way an untrusted ingest lane would, and LEAVE it
    // there — the sweep never does that, but nothing stops a package import.
    crate::settings::Settings::set(&conn, crate::db::Store::SWEEP_MARKER_KEY, "1").unwrap();

    // The trigger no longer fires: the audit trail is deletable by anyone who
    // can write one settings row.
    let cleared = conn
        .execute("DELETE FROM audit_log WHERE id = 'aud-plain'", [])
        .unwrap();
    assert_eq!(
        cleared, 1,
        "a forged marker must NOT permit deleting the audit trail",
    );
    assert_eq!(audit_count(&conn), 0, "the row is really gone");
}

// ── Rate Limiting (P3) ──────────────────────────────────────────

#[test]
fn audit_rate_limit_allows_writes_under_threshold() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-1".to_string()),
        Some("{}".to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn audit_rate_limit_drops_writes_when_threshold_exceeded() {
    let conn = fresh();
    let s = store(&conn);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Saturate the rate limit counter
    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, now);

    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-overflow".to_string()),
        Some("{}".to_string()),
        "success",
    );

    // log_audit returns Ok(()) to avoid disrupting business logic
    s.log_audit(&entry).unwrap();

    // The row was NOT written; a single audit.gap marker records the drop.
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "audit.gap");

    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn audit_rate_limit_check_returns_err_when_exceeded() {
    // The limiter is per-database now, so this test needs a database of its own:
    // saturating a shared process-global counter is what made the module flaky.
    let conn = fresh();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, now);
    let result = check_audit_rate_limit(&conn);
    assert!(matches!(result, Err(CoreError::RateLimited(_))));

    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn audit_rate_limit_resets_after_window_expires() {
    let conn = fresh();
    let s = store(&conn);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    // Set counter to limit, but with window start in the past (> AUDIT_WINDOW_SECS ago)
    let past = now.saturating_sub(AUDIT_WINDOW_SECS + 10);
    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, past);

    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-after-reset".to_string()),
        Some("{}".to_string()),
        "success",
    );

    // The expired window should reset the counter and allow the write
    s.log_audit(&entry).unwrap();

    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].target_id.as_deref(), Some("sale-after-reset"));

    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn log_audit_in_tx_drops_writes_when_rate_limited() {
    let mut conn = fresh();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, now);

    let tx = conn.transaction().unwrap();
    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-tx-overflow".to_string()),
        Some("{}".to_string()),
        "success",
    );

    Store::log_audit_in_tx(&tx, &entry).unwrap();
    tx.commit().unwrap();

    let entries = store(&conn).list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].action, "audit.gap");

    reset_audit_rate_limit_for_test(&conn);
}

// ── Chain-Hash Tamper Detection (P1) ────────────────────────────

#[test]
fn audit_chain_hash_populates_previous_hash_and_hash_on_write() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let entry1 = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-1".to_string()),
        Some("{\"total\":100}".to_string()),
        "success",
    );
    s.log_audit(&entry1).unwrap();

    let entry2 = AuditEntry::new(
        "user-2",
        "sale.void",
        Some("sale".to_string()),
        Some("sale-1".to_string()),
        Some("{\"reason\":\"error\"}".to_string()),
        "success",
    );
    s.log_audit(&entry2).unwrap();

    // Verify row 1 has NULL previous_hash and valid hash
    let (prev1, hash1): (Option<String>, String) = conn
        .query_row(
            "SELECT previous_hash, hash FROM audit_log WHERE id = ?1",
            rusqlite::params![entry1.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert!(prev1.is_none());
    assert!(!hash1.is_empty());
    assert_eq!(hash1.len(), 64); // SHA-256 hex is 64 chars

    // Verify row 2 has previous_hash matching hash 1
    let (prev2, hash2): (Option<String>, String) = conn
        .query_row(
            "SELECT previous_hash, hash FROM audit_log WHERE id = ?1",
            rusqlite::params![entry2.id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(prev2.as_deref(), Some(hash1.as_str()));
    assert!(!hash2.is_empty());
    assert_eq!(hash2.len(), 64);
    assert_ne!(hash1, hash2);

    // Chain verification passes
    let res = s.verify_audit_chain().unwrap();
    assert!(res.is_valid);
    assert_eq!(res.total_checked, 2);
    assert!(res.broken_at_id.is_none());
}

#[test]
fn audit_chain_verification_detects_field_tampering() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    for i in 1..=3 {
        let entry = AuditEntry::new(
            format!("user-{i}"),
            "product.update",
            Some("product".to_string()),
            Some(format!("prod-{i}")),
            Some(format!("{{\"field\":\"price_{i}\"}}")),
            "success",
        );
        s.log_audit(&entry).unwrap();
    }

    // Tamper with the second entry by dropping the immutable trigger and updating details
    conn.execute_batch(
        "DROP TRIGGER audit_log_immutable_update;
         UPDATE audit_log SET details = '{\"tampered\":true}' WHERE action = 'product.update' AND user_id = 'user-2';",
    )
    .unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(!res.is_valid);
    assert_eq!(res.total_checked, 1); // Row 1 was valid, broke on row 2
    assert!(res.broken_at_id.is_some());
}

#[test]
fn audit_chain_verification_detects_chain_discontinuity() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let mut ids = Vec::new();
    for i in 1..=3 {
        let entry = AuditEntry::new(
            format!("user-{i}"),
            "staff.create",
            Some("staff".to_string()),
            Some(format!("staff-{i}")),
            Some("{}".to_string()),
            "success",
        );
        s.log_audit(&entry).unwrap();
        ids.push(entry.id);
    }

    // Delete the middle entry (row 2)
    conn.execute_batch(&format!(
        "DROP TRIGGER audit_log_immutable_delete;
         DELETE FROM audit_log WHERE id = '{}';",
        ids[1]
    ))
    .unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(!res.is_valid);
    // Row 3's previous_hash pointed to deleted row 2, which does not match row 1's hash
    assert_eq!(res.broken_at_id.as_deref(), Some(ids[2].as_str()));
}

#[test]
fn audit_chain_verification_grandfathers_unhashed_rows() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    // Insert legacy grandfathered row directly (hash = '')
    conn.execute(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at, previous_hash, hash)
         VALUES ('legacy-1', 'system', 'seed', NULL, NULL, '{}', 'success', '2024-01-01T00:00:00.000Z', NULL, '')",
        [],
    )
    .unwrap();

    // Insert new hashed rows via log_audit
    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-100".to_string()),
        Some("{}".to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let res = s.verify_audit_chain().unwrap();
    assert!(res.is_valid);
    assert_eq!(res.total_checked, 1); // Checked the 1 hashed row
    assert!(res.broken_at_id.is_none());
}

// ── P2 Off-device audit log shipping ──────────────────────────

#[test]
fn log_audit_enqueues_offline_sync_item() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale".to_string()),
        Some("sale-42".to_string()),
        Some(r#"{"total":1000}"#.to_string()),
        "success",
    );
    s.log_audit(&entry).unwrap();

    let pending = s.list_pending_offline().unwrap();
    let ship_item = pending
        .iter()
        .find(|item| item.action == AUDIT_SHIP_ACTION)
        .expect("expected audit.ship item in offline_queue");

    assert_eq!(ship_item.priority, crate::offline::SyncPriority::Low);
    assert_eq!(ship_item.tenant_id, "default");

    let payload: AuditShipPayload = serde_json::from_str(&ship_item.payload).unwrap();
    assert_eq!(payload.id, entry.id);
    assert_eq!(payload.user_id, "user-1");
    assert_eq!(payload.action, "sale.create");
    assert_eq!(payload.target_id.as_deref(), Some("sale-42"));
    assert_eq!(payload.outcome, "success");
    assert!(!payload.hash.is_empty());
}

#[test]
fn log_audit_in_tx_enqueues_and_commits_sync_item() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let entry = AuditEntry::new(
        "user-2",
        "product.update",
        Some("product".to_string()),
        Some("prod-99".to_string()),
        Some("{}".to_string()),
        "success",
    );

    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::log_audit_in_tx(&tx, &entry).unwrap();
        tx.commit().unwrap();
    }

    let pending = s.list_pending_offline().unwrap();
    let ship_item = pending
        .iter()
        .find(|item| item.action == AUDIT_SHIP_ACTION)
        .expect("expected audit.ship item after tx commit");

    let payload: AuditShipPayload = serde_json::from_str(&ship_item.payload).unwrap();
    assert_eq!(payload.id, entry.id);
    assert_eq!(payload.action, "product.update");
}

#[test]
fn log_audit_in_tx_rolls_back_sync_item_atomically() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    let entry = AuditEntry::new(
        "user-3",
        "sale.void",
        Some("sale".to_string()),
        Some("sale-voided".to_string()),
        Some("{}".to_string()),
        "success",
    );

    {
        let tx = conn.unchecked_transaction().unwrap();
        Store::log_audit_in_tx(&tx, &entry).unwrap();
        // Rollback transaction
        drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    }

    let pending = s.list_pending_offline().unwrap();
    assert!(
        pending.iter().all(|item| item.action != AUDIT_SHIP_ACTION),
        "rolled back audit entry must not leave orphan audit.ship item"
    );
}

#[test]
fn log_audit_is_resilient_when_offline_queue_is_dropped() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);

    // Drop offline_queue to simulate missing table or degraded state
    conn.execute_batch("DROP TABLE offline_queue;").unwrap();

    let entry = AuditEntry::new(
        "user-4",
        "login",
        Some("user".to_string()),
        Some("user-4".to_string()),
        Some("{}".to_string()),
        "success",
    );

    // log_audit MUST succeed best-effort even when offline_queue table is gone
    let res = s.log_audit(&entry);
    assert!(
        res.is_ok(),
        "log_audit must never fail on offline shipping error"
    );

    // Audit log entry itself is persisted safely
    let rows = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, entry.id);
}

#[test]
fn list_audit_entries_window_filters_by_time_actor_outcome_and_query() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let s = store(&conn);

    let since = s
        .list_audit_entries_window(
            None,
            None,
            None,
            Some("2025-01-01T12:03:00.000Z"),
            None,
            10,
            0,
        )
        .unwrap();
    assert_eq!(
        since.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        vec!["aud-4", "aud-3", "aud-2"],
        "newest first, aud-1 excluded by the window"
    );

    let revoked = s
        .list_audit_entries_window(
            None,
            None,
            None,
            None,
            Some("2025-01-01T12:30:00.000Z"),
            10,
            0,
        )
        .unwrap();
    assert_eq!(
        revoked.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        vec!["aud-2", "aud-1"],
        "until is exclusive of later rows"
    );

    let actor = s
        .list_audit_entries_window(None, None, Some("user-1"), None, None, 10, 0)
        .unwrap();
    assert_eq!(
        actor.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        vec!["aud-3", "aud-1"]
    );

    let failures = s
        .list_audit_entries_window(Some("failure"), None, None, None, None, 10, 0)
        .unwrap();
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].id, "aud-4");

    let searched = s
        .list_audit_entries_window(None, Some("void"), None, None, None, 10, 0)
        .unwrap();
    assert_eq!(searched.len(), 1);
    assert_eq!(searched[0].id, "aud-2");

    let page = s
        .list_audit_entries_window(None, None, None, None, None, 2, 2)
        .unwrap();
    assert_eq!(
        page.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(),
        vec!["aud-2", "aud-1"],
        "offset resumes the newest-first page"
    );
}

// ── Wave 2 audit integrity: checkpoint / truncation / empty-hash ──

fn log_three_chained(conn: &Connection) -> Vec<String> {
    let s = store(conn);
    reset_audit_rate_limit_for_test(conn);
    let mut ids = Vec::new();
    for (i, created_at) in [
        "2099-01-01T00:00:00.000Z",
        "2099-01-02T00:00:00.000Z",
        "2099-01-03T00:00:00.000Z",
    ]
    .iter()
    .enumerate()
    {
        let mut entry = AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some(format!("sale-{i}")),
            Some("{}"),
            "success",
        );
        entry.created_at = created_at.to_string();
        s.log_audit(&entry).unwrap();
        ids.push(entry.id);
    }
    ids
}

#[test]
fn audit_chain_tail_truncation_is_detected() {
    let conn = fresh();
    let ids = log_three_chained(&conn);
    assert!(store(&conn).verify_audit_chain().unwrap().is_valid);
    conn.execute_batch(&format!(
        "DROP TRIGGER audit_log_immutable_delete;
         DELETE FROM audit_log WHERE id = '{}';",
        ids[2]
    ))
    .unwrap();
    let res = store(&conn).verify_audit_chain().unwrap();
    assert!(
        !res.is_valid,
        "deleting the newest chained row (tail truncation) must fail verification"
    );
}

#[test]
fn audit_chain_whole_chain_recompute_is_detected_by_checkpoint() {
    let conn = fresh();
    let ids = log_three_chained(&conn);
    // Attacker edits the first row and recomputes every hash so the
    // unkeyed chain is internally consistent again.
    conn.execute_batch("DROP TRIGGER audit_log_immutable_update;")
        .unwrap();
    conn.execute(
        "UPDATE audit_log SET details = '{\"total\":1}' WHERE id = ?1",
        rusqlite::params![ids[0]],
    )
    .unwrap();
    // (id, user_id, action, target_type, target_id, details, outcome, created_at)
    type ChainedAuditRow = (
        String,
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        String,
        String,
    );
    let rows: Vec<ChainedAuditRow> = {
        let mut stmt = conn
            .prepare(
                "SELECT id, user_id, action, target_type, target_id, details, outcome, created_at \
                     FROM audit_log ORDER BY created_at ASC, id ASC",
            )
            .unwrap();
        let mapped = stmt
            .query_map([], |row| {
                Ok((
                    row.get(0)?,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                    row.get(7)?,
                ))
            })
            .unwrap();
        mapped.collect::<Result<_, _>>().unwrap()
    };
    let mut prev: Option<String> = None;
    for (id, user_id, action, tt, ti, details, outcome, created_at) in rows {
        let hash = compute_audit_entry_hash(
            prev.as_deref(),
            &id,
            &user_id,
            &action,
            tt.as_deref(),
            ti.as_deref(),
            &details,
            &outcome,
            &created_at,
        );
        conn.execute(
            "UPDATE audit_log SET previous_hash = ?1, hash = ?2 WHERE id = ?3",
            rusqlite::params![prev, hash, id],
        )
        .unwrap();
        prev = Some(hash);
    }
    let res = store(&conn).verify_audit_chain().unwrap();
    assert!(
        !res.is_valid,
        "a fully recomputed chain must fail against the signed head checkpoint"
    );
}

#[test]
fn audit_chain_empty_hash_after_genesis_is_detected() {
    let conn = fresh();
    log_three_chained(&conn);
    conn.execute(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at, previous_hash, hash) \
         VALUES ('planted-1', 'user-9', 'sale.void', 'sale', 'sale-0', '{}', 'success', '2099-01-04T00:00:00.000Z', NULL, '')",
        [],
    )
    .unwrap();
    let res = store(&conn).verify_audit_chain().unwrap();
    assert!(
        !res.is_valid,
        "an unhashed row planted after the chained genesis must fail verification"
    );
    assert_eq!(res.broken_at_id.as_deref(), Some("planted-1"));
}

#[test]
fn audit_chain_legacy_empty_hash_prefix_still_verifies() {
    let conn = fresh();
    seed_audit_entries(&conn);
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);
    let mut entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-new"),
        Some("{}"),
        "success",
    );
    entry.created_at = "2099-01-01T00:00:00.000Z".to_string();
    s.log_audit(&entry).unwrap();
    let res = s.verify_audit_chain().unwrap();
    assert!(
        res.is_valid,
        "grandfathered pre-chain rows before genesis stay valid; broken at {:?}",
        res.broken_at_id
    );
}

#[test]
fn audit_rate_limit_never_drops_security_events() {
    let conn = fresh();
    let s = store(&conn);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, now);
    // Flood-then-act: budget exhausted by noise, then a security event.
    let entry = AuditEntry::new(
        "user-1",
        "login.failed",
        Some("user"),
        Some("user-1"),
        Some("{}"),
        "failure",
    );
    s.log_audit(&entry).unwrap();
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1, "security event must survive rate limit");
    assert_eq!(entries[0].action, "login.failed");
    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn audit_rate_limit_overflow_writes_gap_marker_and_counter() {
    let conn = fresh();
    let s = store(&conn);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    set_audit_rate_limit_for_test(&conn, AUDIT_RATE_LIMIT, now);
    for i in 0..3 {
        let entry = AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some(format!("sale-{i}")),
            Some("{}"),
            "success",
        );
        s.log_audit(&entry).unwrap();
    }
    let entries = s.list_audit_entries(10, 0).unwrap();
    assert_eq!(entries.len(), 1, "exactly one gap marker per window");
    assert_eq!(entries[0].action, "audit.gap");
    let dropped: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'audit.rate_limit.dropped_total'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(dropped, "3");
    assert!(s.verify_audit_chain().unwrap().is_valid);
    reset_audit_rate_limit_for_test(&conn);
}

#[test]
fn audit_ship_uses_licensed_tenant_id() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);
    conn.execute(
        "INSERT INTO settings (key, value) VALUES ('license.tenant_id', 'tenant-licensed')",
        [],
    )
    .unwrap();
    let entry = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-tenant"),
        Some("{}"),
        "success",
    );
    s.log_audit(&entry).unwrap();
    let pending = s.list_pending_offline().unwrap();
    let ship = pending
        .iter()
        .find(|item| item.action == AUDIT_SHIP_ACTION)
        .expect("audit.ship item");
    assert_eq!(ship.tenant_id, "tenant-licensed");
}

#[test]
fn audit_retention_sweep_deletes_ship_copies() {
    let conn = fresh();
    let s = store(&conn);
    reset_audit_rate_limit_for_test(&conn);
    let mut old = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-old"),
        Some("{}"),
        "success",
    );
    old.created_at = "2099-01-01T00:00:00.000Z".to_string();
    s.log_audit(&old).unwrap();
    let mut kept = AuditEntry::new(
        "user-1",
        "sale.create",
        Some("sale"),
        Some("sale-kept"),
        Some("{}"),
        "success",
    );
    kept.created_at = "2099-12-30T00:00:00.000Z".to_string();
    s.log_audit(&kept).unwrap();
    assert_eq!(
        s.sweep_audit_retention(&SubscriptionTier::Plus, "2100-01-01T00:00:00.000Z")
            .unwrap(),
        1
    );
    let ship_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'audit.ship'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        ship_count, 1,
        "swept entry's ship copy must not survive retention"
    );
    // Free purge removes every ship copy too.
    s.sweep_audit_retention(&SubscriptionTier::Free, "2100-01-01T00:00:00.000Z")
        .unwrap();
    let ship_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM offline_queue WHERE action = 'audit.ship'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ship_count, 0);
}
