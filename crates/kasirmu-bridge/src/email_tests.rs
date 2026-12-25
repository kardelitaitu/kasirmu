//! Relocated email-command tests (Wave-F test relocation: moved out of
//! `apps/desktop-client/src/commands/email_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `email.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the bridge email fns exactly as the desktop
//! sibling module did. The desktop `tauri::test` mock app maps onto the
//! headless `TestBridge`; every assertion is unchanged.

use super::*;
use crate::testing::TestBridge;

// ── get_report_schedule ────────────────────────────────────────────

#[tokio::test]
async fn get_report_schedule_does_not_panic() {
    let tb = TestBridge::new();
    // The function should either return a default or an error — never panic.
    let _ = get_report_schedule(&tb.ctx()).await;
}

// ── send_test_report ──────────────────────────────────────────────

#[tokio::test]
async fn send_test_report_rejects_invalid_token() {
    let tb = TestBridge::new();
    let result = send_test_report(&tb.ctx(), "bogus-token").await;
    // Should fail because the session token is invalid.
    assert!(result.is_err(), "should fail with invalid session token");
}

/// Seed SMTP settings + a report schedule with `recipients` into the
/// bridge DB, returning a session token holding SETTINGS_EDIT.
async fn seed_test_report(tb: &TestBridge, recipients: Vec<String>) -> String {
    let token = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = tb.ctx();
    let conn = ctx.db.lock().await;
    let store = kasirmu_core::Store::new(&conn);
    store
        .save_smtp_config(&kasirmu_core::export::email_report::SmtpConfig {
            host: "127.0.0.1".into(),
            port: 2525,
            from: "sender@example.com".into(),
            ..Default::default()
        })
        .unwrap();
    store
        .save_report_schedule(&kasirmu_core::export::ReportScheduleConfig {
            recipients,
            ..Default::default()
        })
        .unwrap();
    token
}

/// Every recipient is parsed before the first send (f43aacc9d policy):
/// an invalid later address must refuse the whole test report by
/// position, never echoing any recipient address (PII) in the error.
/// The old loop sent to recipient 1 first (here: connection refused
/// on a closed loopback port) and only then discovered recipient 2,
/// embedding its address in the error string.
#[tokio::test]
async fn send_test_report_refuses_invalid_later_recipient_by_position_without_pii() {
    let tb = TestBridge::new();
    let token =
        seed_test_report(&tb, vec!["owner@example.com".into(), "not-an-email".into()]).await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
    assert!(!err.contains("not-an-email"), "{err}");
}

/// A blank later recipient is likewise refused by position before any
/// send, without echoing the earlier recipient's address.
#[tokio::test]
async fn send_test_report_refuses_blank_later_recipient_by_position_without_pii() {
    let tb = TestBridge::new();
    let token = seed_test_report(&tb, vec!["owner@example.com".into(), "  ".into()]).await;
    let err = send_test_report(&tb.ctx(), &token)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("Invalid recipient #2"), "{err}");
    assert!(!err.contains("owner@example.com"), "{err}");
}
