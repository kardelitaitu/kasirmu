//! Desktop email shim tests — the three email-report doors.
//!
//! `email.rs` delegates to `kasirmu_bridge::email`, which carries its
//! own suite for recipient parsing and the send loop. Nothing on this
//! shell called any of the three commands, so the wiring each shim
//! exists for was assumed rather than exercised: the save door
//! interleaves the config payload after the session token, the read
//! door gates on `reports:schedule` while save/send gate on
//! `settings:edit` (an asymmetric pair a swapped delegation would
//! silently invert), and the `BridgeError` -> `AppError` mapping must
//! keep PermissionDenied, InvalidSession and Internal distinct at the
//! IPC boundary. These cases drive the REAL commands through a mock
//! Tauri app, following the regional shim suite.
//!
//! The send door is driven only through refusal paths: no SMTP config
//! is ever seeded, so an authorized send refuses before any transport
//! is built and nothing touches the network or a real keyring.

use super::email::{get_report_schedule_scoped, save_report_schedule, send_test_report};
use crate::error::AppError;
use crate::state::AppState;
use kasirmu_core::export::ReportScheduleConfig;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const EDITOR: &str = "tok-email-editor";
const SCHEDULER: &str = "tok-email-scheduler";
const SETTINGS_ONLY: &str = "tok-email-settings-only";
const NEITHER: &str = "tok-email-neither";
const TRASHED: &str = "tok-email-trashed";

fn email_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-email-editor', 'Email Editor', '[\"settings:edit\",\"reports:schedule\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-email-scheduler', 'Email Scheduler', '[\"reports:schedule\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-email-settings', 'Email Settings', '[\"settings:edit\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-email-neither', 'Email Neither', '[\"sales:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-email-editor', 'email-editor', 'hash', 'Editor', 'role-email-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-email-scheduler', 'email-scheduler', 'hash', 'Scheduler', 'role-email-scheduler', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-email-settings', 'email-settings', 'hash', 'Settings', 'role-email-settings', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-email-neither', 'email-neither', 'hash', 'Neither', 'role-email-neither', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-email-trashed', 'email-trashed', 'hash', 'Trashed', 'role-email-editor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        // Trashed after login: deleted_at set, is_active still 1. The
        // session below stays in the map exactly as a live login's
        // would until eviction; the permission gate must still refuse
        // on holder liveness, not act on the stale session.
        conn.execute(
            "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' \
             WHERE id = 'user-email-trashed'",
            [],
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (EDITOR, "user-email-editor", "role-email-editor"),
            (SCHEDULER, "user-email-scheduler", "role-email-scheduler"),
            (SETTINGS_ONLY, "user-email-settings", "role-email-settings"),
            (NEITHER, "user-email-neither", "role-email-neither"),
            (TRASHED, "user-email-trashed", "role-email-editor"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-email".to_string(),
                    "store-a".to_string(),
                    "inst-email".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn weekly_config() -> ReportScheduleConfig {
    ReportScheduleConfig {
        enabled: true,
        cadence: "weekly".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["owner@example.com".into()],
        send_at_time: "07:30".into(),
        timezone: "Asia/Jakarta".into(),
        lookback_days: 7,
    }
}

#[tokio::test]
async fn the_editor_saves_and_the_scoped_read_returns_the_same_schedule() {
    let app = email_app();

    // Nothing persisted yet: the scoped read answers the default
    // schedule rather than an error or an invented enabled config.
    let default = get_report_schedule_scoped(EDITOR.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("editor must read the default schedule: {e:?}"));
    assert!(!default.enabled);
    assert_eq!(default.cadence, "daily");
    assert!(default.recipients.is_empty());

    save_report_schedule(EDITOR.into(), app.state(), weekly_config())
        .await
        .unwrap_or_else(|e| panic!("editor must save the schedule: {e:?}"));

    // The write persisted through the shim: the read returns every
    // saved axis, not merely a success echo from the save door.
    let read = get_report_schedule_scoped(EDITOR.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("editor must read the saved schedule: {e:?}"));
    assert!(read.enabled);
    assert_eq!(read.cadence, "weekly");
    assert_eq!(read.report_types, ["daily_revenue"]);
    assert_eq!(read.recipients, ["owner@example.com"]);
    assert_eq!(read.send_at_time, "07:30");
    assert_eq!(read.timezone, "Asia/Jakarta");
    assert_eq!(read.lookback_days, 7);
}

#[tokio::test]
async fn the_read_and_write_gates_are_asymmetric() {
    let app = email_app();
    save_report_schedule(EDITOR.into(), app.state(), weekly_config())
        .await
        .unwrap();

    // reports:schedule alone opens the read door but neither the
    // save door nor the send door, and the refused save persists
    // nothing.
    let read = get_report_schedule_scoped(SCHEDULER.into(), app.state())
        .await
        .unwrap_or_else(|e| panic!("scheduler must read the schedule: {e:?}"));
    assert_eq!(read.cadence, "weekly");
    let mut hijack = weekly_config();
    hijack.cadence = "monthly".into();
    hijack.recipients = vec!["hijack@example.com".into()];
    assert!(matches!(
        save_report_schedule(SCHEDULER.into(), app.state(), hijack).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        send_test_report(SCHEDULER.into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));

    // settings:edit alone is the mirror image: it saves but cannot
    // use the scoped read, so the two gates cannot be one shared key.
    assert!(matches!(
        get_report_schedule_scoped(SETTINGS_ONLY.into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    let mut moved = weekly_config();
    moved.cadence = "monthly".into();
    save_report_schedule(SETTINGS_ONLY.into(), app.state(), moved)
        .await
        .unwrap_or_else(|e| panic!("settings:edit must save the schedule: {e:?}"));

    // Only the authorized save moved the row: the scheduler's refused
    // hijack recipients never landed.
    let read = get_report_schedule_scoped(EDITOR.into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.cadence, "monthly");
    assert_eq!(read.recipients, ["owner@example.com"]);
}

#[tokio::test]
async fn ungranted_and_trashed_holders_are_refused_and_change_nothing() {
    let app = email_app();
    save_report_schedule(EDITOR.into(), app.state(), weekly_config())
        .await
        .unwrap();

    // A session holding neither key, and a trashed-but-active holder
    // whose role grants both keys, are refused at every door as a
    // permission denial — the send door included, before any SMTP
    // config or transport is touched.
    for token in [NEITHER, TRASHED] {
        assert!(
            matches!(
                get_report_schedule_scoped(token.into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "{token} must not read the schedule"
        );
        let mut hijack = weekly_config();
        hijack.cadence = "monthly".into();
        hijack.recipients = vec!["hijack@example.com".into()];
        assert!(
            matches!(
                save_report_schedule(token.into(), app.state(), hijack).await,
                Err(AppError::PermissionDenied(_))
            ),
            "{token} must not save the schedule"
        );
        assert!(
            matches!(
                send_test_report(token.into(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "{token} must not trigger a test report"
        );
    }

    let read = get_report_schedule_scoped(EDITOR.into(), app.state())
        .await
        .unwrap();
    assert_eq!(read.cadence, "weekly", "refused saves must not persist");
    assert_eq!(read.recipients, ["owner@example.com"]);
}

#[tokio::test]
async fn bogus_tokens_refuse_as_invalid_session_and_unconfigured_smtp_refuses_before_transport() {
    let app = email_app();

    // Unknown tokens refuse as InvalidSession on every door — the UI
    // must read these as "log in again", not as a permission denial.
    assert!(matches!(
        get_report_schedule_scoped("bogus-token".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        save_report_schedule("bogus-token".into(), app.state(), weekly_config()).await,
        Err(AppError::InvalidSession)
    ));
    assert!(matches!(
        send_test_report("bogus-token".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));

    // An authorized send with no SMTP config seeded passes the gate
    // and then refuses as Internal naming the missing config, before
    // any transport is built: this fixture never sends mail.
    match send_test_report(EDITOR.into(), app.state()).await {
        Err(AppError::Internal(message)) => {
            assert!(message.contains("SMTP not configured"), "{message}");
        }
        other => panic!("expected SMTP-not-configured refusal, got: {other:?}"),
    }
}
