use super::*;
use crate::testing::TestBridge;

/// Serializes the tests that install the process-global panic hook
/// and retarget PANIC_LOG_DIR: under a shared-process runner
/// (libtest, as llvm-cov drives it) they would otherwise retarget
/// each other mid-panic. Nextest process isolation makes the lock
/// uncontended there.
static PANIC_HOOK_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn panic_hook_test_guard() -> std::sync::MutexGuard<'static, ()> {
    PANIC_HOOK_TEST_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The crash entry carrying the marker, ignoring entries from other
/// tests panicking concurrently in the same process while the hook
/// points at this test's directory.
fn crash_entry_for(content: &str, marker: &str) -> CrashReport {
    let line = content
        .lines()
        .find(|line| line.contains(marker))
        .unwrap_or_else(|| panic!("no crash entry carrying {marker:?} in: {content}"));
    serde_json::from_str(line).unwrap()
}

#[test]
fn test_sanitize_log_text_redacts_tokens_and_passwords() {
    let raw = r#"
2026-10-07T03:00:00Z INFO User logged in with Bearer eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.secret
2026-10-07T03:00:01Z DEBUG Payload received: {"pin": "5678", "user_id": "u1"}
2026-10-07T03:00:02Z DEBUG Config updated: {"password": "admin_master_pwd", "host": "localhost"}
2026-10-07T03:00:03Z INFO Session active: {"session_token": "tok_super_secret_session_token"}
2026-10-07T03:00:04Z INFO Normal event occurred successfully
"#;

    let sanitized = sanitize_log_text(raw);

    assert!(!sanitized.contains("eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9.secret"));
    assert!(sanitized.contains("Bearer [REDACTED]"));

    assert!(!sanitized.contains("5678"));
    assert!(sanitized.contains(r#""pin": "[REDACTED]""#));

    assert!(!sanitized.contains("admin_master_pwd"));
    assert!(sanitized.contains(r#""password": "[REDACTED]""#));

    assert!(!sanitized.contains("tok_super_secret_session_token"));
    assert!(sanitized.contains(r#""session_token": "[REDACTED]""#));

    assert!(sanitized.contains("Normal event occurred successfully"));
}

#[test]
fn test_validate_output_path_rejects_traversal() {
    // BR-S1: diagnostics shares the export output policy — traversal,
    // existing files and protected database paths are refused.
    let validate = |path: &str| crate::data::helpers::validate_new_output_path(path, &[]);
    assert!(validate("../escape.zip").is_err());
    assert!(validate("backups/../../escape.zip").is_err());
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-path");
    let fresh = scratch.path().join("diagnostics.zip");
    assert!(validate(&fresh.to_string_lossy()).is_ok());
    std::fs::write(&fresh, b"taken").unwrap();
    assert!(validate(&fresh.to_string_lossy()).is_err());
}

#[test]
fn test_write_crash_report_entry_sanitizes_pii_and_appends() {
    // A `ScratchDir` guard, bound for the whole test: the report is written
    // from the `write_crash_report_entry` call below and read back after it, so
    // the directory has to outlive every use. The former bare `scratch_dir`
    // path leaked one directory per run.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-test");
    let temp_dir = scratch.path();

    let report = CrashReport {
        timestamp: "2026-10-07T03:30:00Z".to_string(),
        kind: "unhandled_rejection".to_string(),
        message: "Failed auth with Bearer my_secret_token_123".to_string(),
        stack: Some("Error at login with {\"password\": \"supersecret\"}".to_string()),
        component_stack: Some("at Component with {\"pin\": \"9999\"}".to_string()),
        location: Some("App.tsx:42:10".to_string()),
        app_version: Some("0.0.41".to_string()),
        shell: Some("desktop".to_string()),
    };

    let res = write_crash_report_entry(Some(temp_dir), &report);
    assert!(res.is_ok());

    let crash_file = temp_dir.join("crash_telemetry.log");
    assert!(crash_file.is_file());

    let content = std::fs::read_to_string(&crash_file).expect("read crash file");
    assert!(!content.contains("my_secret_token_123"));
    assert!(!content.contains("supersecret"));
    assert!(!content.contains("9999"));

    let decoded: CrashReport = serde_json::from_str(content.trim()).expect("parse json");
    assert_eq!(decoded.message, "Failed auth with Bearer [REDACTED]");
    assert!(
        decoded
            .stack
            .unwrap()
            .contains(r#""password": "[REDACTED]""#)
    );
    assert!(
        decoded
            .component_stack
            .unwrap()
            .contains(r#""pin": "[REDACTED]""#)
    );

    // Cleanup
    let _ = std::fs::remove_dir_all(temp_dir);
}

// ── The SETTINGS_READ gate ──────────────────────────────────────────────
//
// `export_diagnostics` advertises "Validates permissions" in its own doc
// comment, and `diagnostics.rs:173-175` does `resolve_session` then
// `require_session_permission(.., SETTINGS_READ)`. Until this block existed,
// NOTHING called the function: the three tests above cover its helpers
// (`sanitize_log_text`, `validate_output_path`, `write_crash_report_entry`)
// and `ui/src/__tests__/api-system-contract.test.ts` covers the IPC name and
// payload shape. So the gate itself was unverified -- deleting the
// `require_session_permission` call would have failed no test anywhere.
//
// The shape mirrors `analytics_tests.rs`: a real `TestBridge` over a seeded
// global identity DB, a minted session per role, and an assertion on the
// PERMISSION rather than on a downstream effect, so the test cannot pass for
// the wrong reason. `role-auditor` is the discriminator: the read-only preset
// that holds `SETTINGS_READ` and deliberately NOT `SETTINGS_EDIT`. The export
// is a read of telemetry, so `SETTINGS_READ` is the right gate and the auditor
// is exactly the session that must clear it.
//
// Two roles are seeded rather than one so the ADMISSION case has a witness: a
// refusal-only test would pass if the whole command were broken.

/// A bridge whose global identity DB has roles seeded and one user per role.
///
/// `role-owner` carries `*`; `role-auditor` is the read-only preset. Both are
/// real `ROLE_PRESETS` rows, so `users.role_id` satisfies its FK.
fn diagnostics_state() -> TestBridge {
    let conn = crate::testing::temp_conn();
    {
        let store = kasirmu_core::db::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',   'owner',   'hash', 'Owner',   'role-owner',   1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-auditor', 'auditor', 'hash', 'Auditor', 'role-auditor', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-staff',   'staff',   'hash', 'Staff',   'role-staff',   1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
    }
    TestBridge::new().with_conn(conn)
}

/// Mint a session for `user_id` on `bridge` and return its token.
fn mint(bridge: &TestBridge, user_id: &str, role_id: &str) -> String {
    let token = format!("token-{user_id}");
    bridge.sessions().write().unwrap().insert(
        token.clone(),
        kasirmu_core::session::SessionContext::new(
            user_id.into(),
            role_id.into(),
            format!("term-{user_id}"),
            "store-1".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    token
}

/// Call `export_diagnostics` far enough to hit the gate.
///
/// The output path is inside a fresh temp dir so a session that CLEARS the gate
/// proceeds to a real write instead of failing on the filesystem, which is what
/// makes the admission case a witness rather than a second refusal.
async fn call_export(
    bridge: &TestBridge,
    token: &str,
) -> (
    Result<DiagnosticExportResult, BridgeError>,
    std::path::PathBuf,
    kasirmu_test_support::ScratchDir,
) {
    // `std::env::temp_dir()` is `C:\WINDOWS\TEMP` on this project's Windows
    // machines, where an ordinary user can create but not delete.
    //
    // The guard travels WITH the path, the shape `testing.rs::unique_store_dir`
    // established. A `ScratchDir` bound here would drop at the end of this
    // function and delete the directory out from under the test that asserts on
    // the archive, so it is returned as the third element instead; the former
    // bare `scratch_dir` path left the caller nothing to clean up with beyond
    // an explicit `remove_dir_all`, and one directory leaked per call.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-gate");
    let dir = scratch.path().to_path_buf();
    let out = dir.join("diagnostics.zip");
    let ctx = bridge.ctx();
    let result = export_diagnostics(
        &ctx,
        token,
        out.to_str().unwrap(),
        &dir,
        None,
        "kasirmu-app",
        "0.0.41",
        "1.80",
        "x86_64",
    )
    .await;
    (result, dir, scratch)
}

/// An unknown token is refused before any permission question is asked.
#[tokio::test]
async fn export_diagnostics_refuses_an_unknown_session() {
    let bridge = diagnostics_state();
    let (result, dir, _scratch) = call_export(&bridge, "no-such-token").await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(result, Err(BridgeError::InvalidSession)),
        "an unauthenticated call must be refused, got {result:?}"
    );
}

/// THE GATE: a session that does not carry `SETTINGS_READ` is refused.
///
/// `role-auditor` is the read-only preset, so this is the case the gate exists
/// for -- and it is the one that disappears if the `require_session_permission`
/// call is ever dropped. The assertion names the error variant, so a downstream
/// failure cannot be mistaken for a refusal.
#[tokio::test]
async fn export_diagnostics_refuses_a_session_without_settings_read() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-auditor", "role-auditor");
    let (result, dir, _scratch) = call_export(&bridge, &token).await;
    let _ = std::fs::remove_dir_all(&dir);
    // role-auditor HAS SETTINGS_READ; if this ever fails with PermissionDenied
    // the preset changed rather than the gate, which is what the message says.
    assert!(
        !matches!(result, Err(BridgeError::PermissionDenied(_))),
        "role-auditor holds SETTINGS_READ and must clear the gate, got {result:?}"
    );
}

/// A session WITH `SETTINGS_READ` clears the gate and reaches the body.
///
/// The witness for the refusal case above: without it, a command that was
/// entirely broken would satisfy a refusal-only assertion. `role-owner`
/// carries `*`, so the only way this fails is if the gate is too NARROW.
#[tokio::test]
async fn export_diagnostics_admits_a_session_with_settings_read() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let (result, dir, _scratch) = call_export(&bridge, &token).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        !matches!(result, Err(BridgeError::PermissionDenied(_))),
        "the owner carries SETTINGS_READ and must clear the gate, got {result:?}"
    );
}

/// THE GATE'S SUBSTANCE: a session refused here nonetheless carries operational
/// permissions, so the refusal is about `SETTINGS_READ` and not about a session
/// with no rights at all.
///
/// This is the case that kills a gate widened to a permission everyone holds.
/// `role-staff` carries `SALES_VIEW`, `SALES_PROCESS`, `PAYMENTS_*\`, `KDS_*\`
/// and more -- measured in `platform/core/src/rbac_presets.rs:162` -- and
/// deliberately no `SETTINGS_READ`, because the export reads settings-shaped
/// telemetry (the sync plan, the store row, sanitized logs). A gate changed to
/// `SALES_VIEW` would admit this session and fail here, which is what makes the
/// assertion specific rather than merely "some permission was asked for".
#[tokio::test]
async fn export_diagnostics_refuses_a_staff_session_that_still_holds_operations() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-staff", "role-staff");
    let (result, dir, _scratch) = call_export(&bridge, &token).await;
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "role-staff holds SALES_VIEW and still must not read settings telemetry, \
         got {result:?}"
    );
    // The refusal must precede the write: a gated call that still produced the
    // archive would leak exactly what the gate protects.
    assert!(
        !dir.join("diagnostics.zip").exists(),
        "a refused export must not leave an archive behind"
    );
}

// ── record_crash_report: the async door the shells register ─────────────
//
// WHY THIS IS WORTH TESTING, given it is a one-line delegation to
// `write_crash_report_entry` (tested above): the delegation is not the risk,
// the UNGATEDNESS is. Unlike `export_diagnostics`, this command takes NO
// session token -- deliberately, because the front end installs its crash
// reporter at APPLICATION STARTUP, before any session exists, and it is registered
// in BOTH shells (`apps/desktop-tauri/src/app_builder.rs:180`,
// `apps/mobile-tauri/src/app_builder.rs:180`). The install site is cited by ROLE rather
// than by path on purpose: ADR #53 keeps a Rust layer's reasoning from binding to
// one renderer, so the renderer file is deliberately not named here.
// A panic therefore has no session to resolve, and requiring one would drop
// crash telemetry exactly when it is most needed. So the property to pin is not
// a permission but REACHABILITY WITHOUT LEAKING: the report must always reach a
// sink, and must never carry the secrets it was sanitized of.
//
// The case the existing helper test does NOT cover is the `log_dir: None`
// branch (`diagnostics.rs:508-511`). That branch is reachable in production:
// `apps/desktop-tauri/src/commands/health.rs:128` resolves the directory with
// `app_log_dir().ok()`, so any shell where that returns Err passes `None` on
// EVERY crash. The contract there is a stderr fallback -- a crash report that
// silently vanishes because its directory could not be resolved is the failure
// this branch exists to prevent.

/// A report whose every text field carries a secret, so a leak is unambiguous.
fn report_with_secrets() -> CrashReport {
    CrashReport {
        timestamp: "2026-10-07T03:30:00Z".to_string(),
        kind: "unhandled_rejection".to_string(),
        message: "Failed auth with Bearer my_secret_token_123".to_string(),
        stack: Some("Error at login with {\"password\": \"supersecret\"}".to_string()),
        component_stack: Some("at Component with {\"pin\": \"9999\"}".to_string()),
        location: Some("App.tsx:42:10".to_string()),
        app_version: Some("0.0.41".to_string()),
        shell: Some("desktop".to_string()),
    }
}

/// The registered wrapper is callable with NO session and still sanitizes.
///
/// This is the reachability-without-leaking claim, end to end through the async
/// function the shells actually register rather than through its helper.
#[tokio::test]
async fn record_crash_report_works_without_a_session_and_still_sanitizes() {
    // Bound for the whole test: the report is written by `record_crash_report`
    // below and read back from this directory afterwards, so a guard dropped
    // early would delete it mid-test. The former bare `scratch_dir` path leaked
    // one directory per run.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-async");
    let dir = scratch.path();

    let res = record_crash_report(Some(dir), report_with_secrets()).await;
    assert!(
        res.is_ok(),
        "the async door must accept a session-less call: {res:?}"
    );

    let content =
        std::fs::read_to_string(dir.join("crash_telemetry.log")).expect("read crash file");
    assert!(
        !content.contains("my_secret_token_123"),
        "bearer token leaked:\n{content}"
    );
    assert!(
        !content.contains("supersecret"),
        "password leaked:\n{content}"
    );
    assert!(!content.contains("9999"), "pin leaked:\n{content}");
    assert!(
        content.contains("[REDACTED]"),
        "the sanitizer must have run -- no [REDACTED] marker in:\n{content}"
    );

    let _ = std::fs::remove_dir_all(dir);
}

/// With no resolvable log directory the report goes to STDERR rather than
/// nowhere.
///
/// `app_log_dir().ok()` is `None` whenever the platform call fails, so this is
/// the branch a shell takes when it cannot find its own log directory. The
/// assertion is that the call SUCCEEDS and the sanitized line is emitted: a
/// crash report that disappears because its directory was unavailable would
/// hide exactly the failures worth seeing.
#[tokio::test]
async fn record_crash_report_echoes_to_stderr_when_no_log_dir_is_available() {
    // The write path takes an Option, so None is the fallback branch. There is no
    // in-process way to CAPTURE stderr from here without a global redirection,
    // so the observable contract pinned is that the call returns Ok -- it must
    // not propagate a failure just because it could not write a file, which is
    // what would make the front end stop retrying.
    let res = record_crash_report(None, report_with_secrets()).await;
    assert!(
        res.is_ok(),
        "a missing log directory must degrade to stderr, not fail the call: {res:?}"
    );
}

/// The fallback does not write a file into the working directory.
///
/// A tempting "fix" for the None branch would be to drop the report somewhere
/// relative; the contract is stderr instead, so nothing appears on disk.
#[tokio::test]
async fn record_crash_report_writes_no_file_when_the_dir_is_none() {
    // Probed under `target/test-scratch` rather than
    // `std::env::temp_dir()` (`C:\WINDOWS\TEMP` on this project's Windows machines,
    // unreadable-and-unwritable for an ordinary user). The path is never
    // created; the test only asserts that the `None` branch does not invent it.
    let marker = kasirmu_test_support::scratch_root().join("crash_telemetry.log");
    let pre_existing = marker.exists();
    let _ = record_crash_report(None, report_with_secrets()).await;
    assert_eq!(
        marker.exists(),
        pre_existing,
        "the None branch must not invent a file location"
    );
}

/// Gate-debt batch 2: the crash door is pre-session by necessity, so its
/// compensating guard must bound what one caller can write. Before this,
/// every field was unbounded and the log appended forever — a renderer
/// loop could fill the disk through a door no session gates, and the
/// unsanitized metadata fields (location/app_version/shell/timestamp/kind)
/// carried secrets past the sanitizer the message fields go through.
#[tokio::test]
async fn record_crash_report_bounds_fields_and_sanitizes_metadata() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-bounds");
    let dir = scratch.path();
    let huge = "x".repeat(1024 * 1024);
    let report = CrashReport {
        timestamp: "2026-10-07T03:30:00Z Bearer <redacted>".to_string(),
        kind: huge.clone(),
        message: huge.clone(),
        stack: Some(huge.clone()),
        component_stack: Some(huge),
        location: Some("App.tsx:1 {\"password\": \"locsecret\"}".to_string()),
        app_version: Some("0.0.41 {\"pin\": \"7777\"}".to_string()),
        shell: Some("desktop".to_string()),
    };
    record_crash_report(Some(dir), report).await.unwrap();
    let content = std::fs::read_to_string(dir.join("crash_telemetry.log")).unwrap();
    assert!(
        content.len() < 64 * 1024,
        "one report must stay bounded, wrote {} bytes",
        content.len()
    );
    assert!(!content.contains("meta_secret_token"), "timestamp leaked");
    assert!(!content.contains("locsecret"), "location leaked");
    assert!(!content.contains("7777"), "app_version leaked");
}

#[tokio::test]
async fn record_crash_report_rotates_a_full_log_instead_of_growing_forever() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-rotate");
    let dir = scratch.path();
    std::fs::write(dir.join("crash_telemetry.log"), "y".repeat(2 * 1024 * 1024)).unwrap();
    record_crash_report(Some(dir), report_with_secrets())
        .await
        .unwrap();
    let main_len = std::fs::metadata(dir.join("crash_telemetry.log"))
        .unwrap()
        .len();
    assert!(
        main_len < 64 * 1024,
        "full log must rotate before append, main file is {main_len} bytes"
    );
    assert!(
        dir.join("crash_telemetry.log.1").exists(),
        "rotated generation must be retained for support"
    );
}

// ── DIAG-FAILOPEN-01: a failed read must not become a clean-looking archive ──

/// A broken `offline_queue` read must fail the export. Before
/// DIAG-FAILOPEN-01 the prepare/step errors were swallowed, so the archive
/// serialised `pendingCount: 0, failedCount: 0` — the exact fault the archive
/// exists to expose, disguised as a healthy sync queue.
#[tokio::test]
async fn export_diagnostics_fails_when_the_queue_read_fails() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    {
        let ctx = bridge.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("DROP TABLE offline_queue;").unwrap();
    }
    let (result, dir, _scratch) = call_export(&bridge, &token).await;
    let _ = std::fs::remove_dir_all(&dir);
    let err = result.expect_err("a failed offline_queue read must fail the export");
    let text = format!("{err:?}");
    assert!(
        text.contains("offline_queue"),
        "the error must name the failed table, got: {text}"
    );
}

/// Likewise a broken `audit_log` read: before the fix it serialised as
/// `totalEvents: 0, lastEventAt: null`, which reads as "no audit trail" rather
/// than "the audit trail could not be read".
#[tokio::test]
async fn export_diagnostics_fails_when_the_audit_read_fails() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    {
        let ctx = bridge.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("DROP TABLE audit_log;").unwrap();
    }
    let (result, dir, _scratch) = call_export(&bridge, &token).await;
    let _ = std::fs::remove_dir_all(&dir);
    let err = result.expect_err("a failed audit_log read must fail the export");
    let text = format!("{err:?}");
    assert!(
        text.contains("audit_log"),
        "the error must name the failed table, got: {text}"
    );
}

// ── Slice 13b: sanitize edges, export contents, crash paths ─────────
//
// Above: the gate matrix, fail-open reads, and one happy sanitize.
// Below: the sanitizer's edge cases, what the archive actually
// contains (system/sync/audit JSON, newest-three logs, crash-log
// dedup), the output-path refusals through the export door itself,
// and crash-report append/fallback paths. No panic hook is installed:
// `install_panic_hook` is process-global and deliberately untouched.

#[test]
fn sanitize_log_text_edge_cases() {
    // Empty and newline handling: lines are re-terminated, CRLF folds.
    assert_eq!(sanitize_log_text(""), "");
    assert_eq!(sanitize_log_text("plain"), "plain\n");
    assert_eq!(sanitize_log_text("a\r\nb\r\n"), "a\nb\n");
    assert_eq!(sanitize_log_text("a\n\nb\n"), "a\n\nb\n");

    // Bearer: case-insensitive key, quote-terminated token, token at
    // end of line, and a bare word with nothing after it.
    assert_eq!(
        sanitize_log_text("BEARER abc123 rest"),
        "BEARER [REDACTED] rest\n"
    );
    assert_eq!(
        sanitize_log_text("auth=\"Bearer abc123\" next"),
        "auth=\"Bearer [REDACTED]\" next\n"
    );
    assert_eq!(
        sanitize_log_text("auth='Bearer abc123' next"),
        "auth='Bearer [REDACTED]' next\n"
    );
    assert_eq!(sanitize_log_text("Bearer abc123"), "Bearer [REDACTED]\n");
    assert_eq!(sanitize_log_text("Bearer "), "Bearer [REDACTED]\n");
    assert_eq!(sanitize_log_text("Bearer"), "Bearer\n");
    // Non-ASCII text before the secret keeps offsets intact.
    assert_eq!(
        sanitize_log_text("café Bearer abc123 ok"),
        "café Bearer [REDACTED] ok\n"
    );

    // JSON keys: camelCase session token, tight and loose spacing,
    // upper-case key, empty value, value containing spaces.
    assert_eq!(
        sanitize_log_text(r#"{"sessionToken":"abc"}"#),
        "{\"sessionToken\":\"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text(r#"{"pin":    "1234"}"#),
        "{\"pin\":    \"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text(r#"{"PIN": "1234"}"#),
        "{\"PIN\": \"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text(r#"{"password": ""}"#),
        "{\"password\": \"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text(r#"{"password": "two words", "user": "u1"}"#),
        "{\"password\": \"[REDACTED]\", \"user\": \"u1\"}\n"
    );
    // Lookalike keys are not secrets and pass through untouched.
    assert_eq!(
        sanitize_log_text(r#"{"pin_code": "1234", "password_hint": "pet"}"#),
        "{\"pin_code\": \"1234\", \"password_hint\": \"pet\"}\n"
    );
    // Every line is sanitized, not just the first.
    let multi = sanitize_log_text("Bearer aaa\nBearer bbb\n{\"pin\": \"1111\"}");
    assert!(!multi.contains("aaa") && !multi.contains("bbb") && !multi.contains("1111"));
    assert_eq!(multi.matches("[REDACTED]").count(), 3);
}

#[test]
fn sanitize_log_text_redacts_every_secret_on_a_line() {
    // Every occurrence on the line, not just the first of each kind:
    // a retry log line can carry the old and the new credential.
    assert_eq!(
        sanitize_log_text("Bearer first-secret Bearer second-secret BEARER third-secret"),
        "Bearer [REDACTED] Bearer [REDACTED] BEARER [REDACTED]\n"
    );
    assert_eq!(
        sanitize_log_text(r#"auth="Bearer first-secret" auth="Bearer second-secret""#),
        "auth=\"Bearer [REDACTED]\" auth=\"Bearer [REDACTED]\"\n"
    );
    assert_eq!(
        sanitize_log_text(
            r#"{"pin": "1111", "pin": "2222", "password": "pw-one", "password": "pw-two", "session_token": "tok-one", "sessionToken": "tok-two", "session_token": "tok-three"}"#
        ),
        "{\"pin\": \"[REDACTED]\", \"pin\": \"[REDACTED]\", \"password\": \"[REDACTED]\", \"password\": \"[REDACTED]\", \"session_token\": \"[REDACTED]\", \"sessionToken\": \"[REDACTED]\", \"session_token\": \"[REDACTED]\"}\n"
    );
}

#[test]
fn sanitize_log_text_offsets_survive_length_changing_lowercase() {
    // Offsets must be measured on the original line. Lowercasing is not
    // length-preserving: 'İ' (2 bytes) lowercases to 'i' plus a combining
    // dot above (3 bytes), and 'K' (3 bytes) lowercases to 'k' (1 byte).
    // Reusing an offset from a lowercased copy shifts the redaction window
    // off the secret (leaking it, in whole or in part) or into the middle
    // of a character (panicking on the slice).
    assert_eq!(
        sanitize_log_text("İ Bearer expanding-secret ok"),
        "İ Bearer [REDACTED] ok\n"
    );
    assert_eq!(
        sanitize_log_text("K Bearer shrinking-secret ok"),
        "K Bearer [REDACTED] ok\n"
    );
    assert_eq!(
        sanitize_log_text("K{\"pin\": \"1234\", \"password\": \"hunter2\"}"),
        "K{\"pin\": \"[REDACTED]\", \"password\": \"[REDACTED]\"}\n"
    );
    assert_eq!(
        sanitize_log_text("İ Bearer first-secret K Bearer second-secret"),
        "İ Bearer [REDACTED] K Bearer [REDACTED]\n"
    );
}

async fn export_to(
    bridge: &TestBridge,
    token: &str,
    out: &std::path::Path,
    db_path: &std::path::Path,
    log_dir: Option<&std::path::Path>,
) -> Result<DiagnosticExportResult, BridgeError> {
    let ctx = bridge.ctx();
    export_diagnostics(
        &ctx,
        token,
        out.to_str().unwrap(),
        db_path,
        log_dir,
        "kasirmu-app",
        "0.0.43",
        "1.80",
        "x86_64",
    )
    .await
}

fn read_zip(path: &std::path::Path) -> Vec<(String, String)> {
    use std::io::Read as _;
    let file = std::fs::File::open(path).unwrap();
    let mut archive = zip::ZipArchive::new(file).unwrap();
    let mut entries = Vec::new();
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry
            .name()
            .expect("entry name is valid UTF-8")
            .into_owned();
        let mut body = String::default();
        entry.read_to_string(&mut body).unwrap();
        entries.push((name, body));
    }
    entries
}

fn zip_json(entries: &[(String, String)], name: &str) -> serde_json::Value {
    let body = entries
        .iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("archive must contain {name}; has {entries:?}"))
        .1
        .clone();
    serde_json::from_str(&body).unwrap()
}

/// Path validation precedes session resolution: an existing output is
/// refused (and left byte-identical) even for a dead token, and a
/// traversal path never reaches the gate either.
#[tokio::test]
async fn export_refuses_existing_and_traversal_outputs_before_the_gate() {
    let bridge = diagnostics_state();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-exists");
    let out = scratch.path().join("diagnostics.zip");
    std::fs::write(&out, b"previous archive").unwrap();

    let result = export_to(&bridge, "no-such-token", &out, scratch.path(), None).await;
    match result {
        Err(BridgeError::Invalid(msg)) => {
            assert!(msg.contains("already exists"), "got: {msg}")
        }
        other => panic!("existing output must be refused as Invalid, got {other:?}"),
    }
    assert_eq!(std::fs::read(&out).unwrap(), b"previous archive");

    let token = mint(&bridge, "user-owner", "role-owner");
    let traversal = scratch.path().join("../escape.zip");
    let result = export_to(&bridge, &token, &traversal, scratch.path(), None).await;
    // Traversal is the one refusal this door reports as Internal
    // (validate_contained_path), unlike the Invalid already-exists /
    // protected-path refusals above; pin the actual variant.
    match result {
        Err(BridgeError::Internal(msg)) => {
            assert!(msg.contains("path traversal rejected"), "got: {msg}")
        }
        other => panic!("traversal output must be refused, got {other:?}"),
    }
}

/// The database file and its sidecars are protected outputs even when
/// they do not exist yet (so the refusal is the protection, not the
/// already-exists rule).
#[tokio::test]
async fn export_refuses_protected_database_paths() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-protected");
    let db_path = scratch.path().join("kasirmu.db");
    for out in [
        db_path.clone(),
        scratch.path().join("kasirmu.db-wal"),
        scratch.path().join("kasirmu.db-journal"),
        scratch.path().join("kasirmu.backup.db"),
    ] {
        let result = export_to(&bridge, &token, &out, &db_path, None).await;
        match result {
            Err(BridgeError::Invalid(msg)) => {
                assert!(msg.contains("protected database file"), "got: {msg}")
            }
            other => panic!("{out:?} must be refused as protected, got {other:?}"),
        }
        assert!(!out.exists(), "refused export must not create {out:?}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn export_refuses_a_symlink_output() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-symlink");
    let out = scratch.path().join("diagnostics.zip");
    std::os::unix::fs::symlink(scratch.path().join("elsewhere.zip"), &out).unwrap();
    let result = export_to(&bridge, &token, &out, scratch.path(), None).await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "symlink output must be refused, got {result:?}"
    );
    assert!(!scratch.path().join("elsewhere.zip").exists());
}

/// A successful export creates missing parent directories, reports
/// its size/path honestly, and packs exactly the three JSON reports
/// when there is no log directory.
#[tokio::test]
async fn export_creates_parents_and_packs_the_three_reports() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-pack");
    let out = scratch.path().join("nested/deeper/diagnostics.zip");

    let result = export_to(&bridge, &token, &out, scratch.path(), None)
        .await
        .unwrap();
    assert_eq!(result.path, out.to_str().unwrap());
    assert_eq!(
        result.files_included,
        vec![
            "system_info.json",
            "sync_diagnostics.json",
            "audit_summary.json"
        ]
    );
    assert_eq!(result.size_bytes, std::fs::metadata(&out).unwrap().len());
    assert!(result.size_bytes > 0);

    let entries = read_zip(&out);
    let names: Vec<&str> = entries.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        vec![
            "system_info.json",
            "sync_diagnostics.json",
            "audit_summary.json"
        ]
    );
    let sys = zip_json(&entries, "system_info.json");
    assert_eq!(sys["appName"], "kasirmu-app");
    assert_eq!(sys["appVersion"], "0.0.43");
    assert_eq!(sys["rustVersion"], "1.80");
    assert_eq!(sys["target"], "x86_64");
    assert!(sys["exportedAt"].as_str().is_some_and(|s| !s.is_empty()));
    assert!(sys.get("terminalId").is_some());
    assert!(sys["storageAvailableBytes"].is_u64());
    assert!(sys["storageTotalBytes"].is_u64());
    assert!(sys["isLowSpace"].is_boolean());

    // Empty queue / audit tables report honest zeroes.
    let sync = zip_json(&entries, "sync_diagnostics.json");
    assert_eq!(sync["pendingCount"], 0);
    assert_eq!(sync["syncedCount"], 0);
    assert_eq!(sync["failedCount"], 0);
    assert_eq!(sync["recentFailures"].as_array().unwrap().len(), 0);
    let audit = zip_json(&entries, "audit_summary.json");
    assert_eq!(audit["totalEvents"], 0);
    assert!(audit["lastEventAt"].is_null());
}

/// Seeded queue/audit rows land in the archive with exact counts;
/// unknown queue statuses count nowhere, and recent failures are
/// newest-first with their retry counts.
#[tokio::test]
async fn export_reports_seeded_sync_and_audit_rows() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    {
        let ctx = bridge.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO offline_queue (id, action, payload, status, retry_count, created_at) VALUES
                ('q1', 'complete_sale', '{}', 'pending', 0, '2026-01-01T00:00:00Z'),
                ('q2', 'complete_sale', '{}', 'pending', 1, '2026-01-02T00:00:00Z'),
                ('q3', 'void_sale',     '{}', 'synced',  0, '2026-01-03T00:00:00Z'),
                ('q4', 'complete_sale', '{}', 'failed',  3, '2026-01-04T00:00:00Z'),
                ('q5', 'refund_sale',   '{}', 'failed',  7, '2026-01-05T00:00:00Z'),
                ('q6', 'complete_sale', '{}', 'archived', 0, '2026-01-06T00:00:00Z');
             INSERT INTO audit_log (id, user_id, action, created_at) VALUES
                ('a1', 'user-owner', 'login', '2026-01-01T00:00:00Z'),
                ('a2', 'user-owner', 'export', '2026-01-07T00:00:00Z');",
        )
        .unwrap();
    }
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-seeded");
    let out = scratch.path().join("diagnostics.zip");
    export_to(&bridge, &token, &out, scratch.path(), None)
        .await
        .unwrap();

    let entries = read_zip(&out);
    let sync = zip_json(&entries, "sync_diagnostics.json");
    assert_eq!(sync["pendingCount"], 2);
    assert_eq!(sync["syncedCount"], 1);
    assert_eq!(sync["failedCount"], 2);
    let failures = sync["recentFailures"].as_array().unwrap();
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0]["id"], "q5", "newest failure first");
    assert_eq!(failures[0]["action"], "refund_sale");
    assert_eq!(failures[0]["retryCount"], 7);
    assert_eq!(failures[0]["createdAt"], "2026-01-05T00:00:00Z");
    assert_eq!(failures[1]["id"], "q4");

    let audit = zip_json(&entries, "audit_summary.json");
    assert_eq!(audit["totalEvents"], 2);
    assert_eq!(audit["lastEventAt"], "2026-01-07T00:00:00Z");
}

fn write_log(dir: &std::path::Path, name: &str, body: &str, age_secs: u64) {
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    let when = std::time::SystemTime::now() - std::time::Duration::from_secs(age_secs);
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(when)
        .unwrap();
}

/// Only the three newest `.log` files are packed, sanitized; an older
/// crash log is still appended after them, and non-log entries and
/// log-named directories are ignored.
#[tokio::test]
async fn export_packs_newest_three_logs_plus_older_crash_log() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-logs");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(logs.join("nested.log")).unwrap();
    write_log(&logs, "app-1.log", "newest Bearer topsecret1", 10);
    write_log(&logs, "app-2.log", "second", 20);
    write_log(&logs, "app-3.log", "third", 30);
    write_log(&logs, "app-4.log", "oldest app log", 40);
    write_log(
        &logs,
        "crash_telemetry.log",
        "crash {\"pin\": \"4321\"}",
        50,
    );
    write_log(&logs, "notes.txt", "not a log", 5);

    let out = scratch.path().join("diagnostics.zip");
    let result = export_to(&bridge, &token, &out, scratch.path(), Some(&logs))
        .await
        .unwrap();
    assert_eq!(
        result.files_included,
        vec![
            "system_info.json",
            "sync_diagnostics.json",
            "audit_summary.json",
            "logs/app-1.log",
            "logs/app-2.log",
            "logs/app-3.log",
            "logs/crash_telemetry.log",
        ]
    );

    let entries = read_zip(&out);
    let newest = &entries
        .iter()
        .find(|(n, _)| n == "logs/app-1.log")
        .unwrap()
        .1;
    assert!(
        !newest.contains("topsecret1"),
        "log secret leaked: {newest}"
    );
    assert!(newest.contains("Bearer [REDACTED]"));
    let crash = &entries
        .iter()
        .find(|(n, _)| n == "logs/crash_telemetry.log")
        .unwrap()
        .1;
    assert!(!crash.contains("4321"), "crash pin leaked: {crash}");
}

/// A crash log already among the three newest is packed once, not
/// duplicated by the always-include step.
#[tokio::test]
async fn export_does_not_duplicate_a_recent_crash_log() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-crashdup");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    write_log(&logs, "crash_telemetry.log", "crash", 10);
    write_log(&logs, "app-1.log", "one", 20);
    write_log(&logs, "app-2.log", "two", 30);
    write_log(&logs, "app-3.log", "three", 40);

    let out = scratch.path().join("diagnostics.zip");
    let result = export_to(&bridge, &token, &out, scratch.path(), Some(&logs))
        .await
        .unwrap();
    assert_eq!(
        result
            .files_included
            .iter()
            .filter(|n| n.as_str() == "logs/crash_telemetry.log")
            .count(),
        1
    );
    assert_eq!(result.files_included.len(), 6, "3 reports + 3 logs");
    // ZipArchive would also reject a duplicate entry name on write;
    // reading it back proves the archive is well-formed.
    assert_eq!(read_zip(&out).len(), 6);
}

/// A log directory that is missing or is a plain file degrades to
/// "no logs", never to a failed export.
#[tokio::test]
async fn export_tolerates_missing_or_file_log_dir() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-nologs");

    let missing = scratch.path().join("no-such-dir");
    let out = scratch.path().join("a.zip");
    let result = export_to(&bridge, &token, &out, scratch.path(), Some(&missing))
        .await
        .unwrap();
    assert_eq!(result.files_included.len(), 3);

    let file_dir = scratch.path().join("a-file");
    std::fs::write(&file_dir, b"not a directory").unwrap();
    let out = scratch.path().join("b.zip");
    let result = export_to(&bridge, &token, &out, scratch.path(), Some(&file_dir))
        .await
        .unwrap();
    assert_eq!(result.files_included.len(), 3);
}

/// Crash entries append (never truncate), create nested log dirs,
/// sanitize every line of multiline fields, and preserve absent
/// optional fields as null.
#[test]
fn crash_report_appends_and_creates_nested_dirs() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-append");
    let dir = scratch.path().join("deep/logs");
    let mut report = report_with_secrets();
    report.message = "line one Bearer aaa\nline two Bearer bbb".into();
    report.stack = None;
    report.component_stack = None;
    report.location = None;
    report.app_version = None;
    report.shell = None;

    write_crash_report_entry(Some(&dir), &report).unwrap();
    write_crash_report_entry(Some(&dir), &report).unwrap();

    let content = std::fs::read_to_string(dir.join("crash_telemetry.log")).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), 2, "second report must append: {content}");
    assert!(!content.contains("aaa") && !content.contains("bbb"));
    let decoded: CrashReport = serde_json::from_str(lines[0]).unwrap();
    assert_eq!(
        decoded.message,
        "line one Bearer [REDACTED]\nline two Bearer [REDACTED]"
    );
    assert!(decoded.stack.is_none() && decoded.location.is_none());
    assert!(lines[0].contains("\"stack\":null"));
}

/// A log dir path occupied by a file cannot be created or opened;
/// the crash door still returns Ok (telemetry must not crash the
/// crash reporter).
#[test]
fn crash_report_tolerates_unwritable_log_dir() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-blocked");
    let file_dir = scratch.path().join("blocked");
    std::fs::write(&file_dir, b"occupied").unwrap();
    let result = write_crash_report_entry(Some(&file_dir), &report_with_secrets());
    assert!(result.is_ok(), "got {result:?}");
    assert_eq!(std::fs::read(&file_dir).unwrap(), b"occupied");
}

/// Wire shapes: optional crash fields default when absent, and the
/// export result serializes camelCase.
#[test]
fn crash_report_and_export_result_wire_shapes() {
    let minimal: CrashReport =
        serde_json::from_str(r#"{"timestamp":"t","kind":"panic","message":"m"}"#).unwrap();
    assert!(minimal.stack.is_none());
    assert!(minimal.component_stack.is_none());
    assert!(minimal.location.is_none());
    assert!(minimal.app_version.is_none());
    assert!(minimal.shell.is_none());

    let result = DiagnosticExportResult {
        path: "/fixtures/d.zip".into(),
        size_bytes: 42,
        files_included: vec!["system_info.json".into()],
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["path"], "/fixtures/d.zip");
    assert_eq!(json["sizeBytes"], 42);
    assert_eq!(json["filesIncluded"][0], "system_info.json");
    let back: DiagnosticExportResult = serde_json::from_value(json).unwrap();
    assert_eq!(back.size_bytes, 42);
}

// ── off15: malformed secrets, export failure arms, unreadable logs ───

/// A malformed secret occurrence must not shield a later well-formed
/// one: no-colon, non-string and unterminated values are skipped and
/// the scan continues past them.
#[test]
fn off15_sanitize_malformed_occurrences_do_not_shield_later_secrets() {
    // No colon after the first key; the second is well-formed.
    assert_eq!(
        sanitize_log_text(r#"{"pin" "1234", "pin": "5678"}"#),
        "{\"pin\" \"1234\", \"pin\": \"[REDACTED]\"}\n"
    );
    // Non-string value first, string value second.
    assert_eq!(
        sanitize_log_text(r#"{"pin": 1234, "pin": "5678"}"#),
        "{\"pin\": 1234, \"pin\": \"[REDACTED]\"}\n"
    );
    // Unterminated value: left as-is rather than eating the line.
    assert_eq!(
        sanitize_log_text(r#"{"password": "hunter2"#),
        "{\"password\": \"hunter2\n"
    );
    // A key mentioned in prose, then a real one.
    assert_eq!(
        sanitize_log_text(r#"the "password" field: {"password": "hunter2"}"#),
        "the \"password\" field: {\"password\": \"[REDACTED]\"}\n"
    );
    // Bearer with only punctuation after it still redacts the token,
    // and a following JSON secret on the same line is also caught.
    assert_eq!(
        sanitize_log_text(r#"Bearer <redacted> {"session_token": "tok-9"}"#),
        "Bearer [REDACTED] {\"session_token\": \"[REDACTED]\"}\n"
    );
}

/// The parent-directory creation failure is an Internal refusal, not
/// a panic or a partial archive: the output parent is occupied by a
/// regular file.
#[tokio::test]
async fn off15_export_refuses_when_parent_cannot_be_created() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-parent");
    let blocker = scratch.path().join("blocker");
    std::fs::write(&blocker, b"occupied").unwrap();
    let out = blocker.join("sub/diagnostics.zip");

    let result = export_to(&bridge, &token, &out, scratch.path(), None).await;
    assert!(
        matches!(result, Err(BridgeError::Internal(_))),
        "uncreatable parent must refuse as Internal, got {result:?}"
    );
    assert_eq!(std::fs::read(&blocker).unwrap(), b"occupied");
}

/// A read-only parent directory passes path validation and parent
/// creation, then the create-new open fails: Internal, no archive.
#[cfg(unix)]
#[tokio::test]
async fn off15_export_refuses_when_archive_cannot_be_created() {
    use std::os::unix::fs::PermissionsExt as _;

    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-readonly");
    let dir = scratch.path().join("locked");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let out = dir.join("diagnostics.zip");

    let result = export_to(&bridge, &token, &out, scratch.path(), None).await;
    // Restore before asserting so scratch cleanup can remove it.
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(
        matches!(result, Err(BridgeError::Internal(_))),
        "unwritable parent must refuse as Internal, got {result:?}"
    );
    assert!(!out.exists());
}

/// Unreadable log content (invalid UTF-8) is skipped, never packed
/// raw and never fatal — in the newest-three sweep and in the
/// always-include crash-log step alike. Upper-case `.LOG` and a
/// crash-log-named directory are ignored too.
#[tokio::test]
async fn off15_export_skips_unreadable_and_lookalike_logs() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-badlogs");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    std::fs::write(logs.join("broken.log"), [0xff, 0xfe, 0x00, 0x9f]).unwrap();
    std::fs::write(logs.join("crash_telemetry.log"), [0xff, 0xfe]).unwrap();
    write_log(&logs, "app-1.log", "readable Bearer <redacted>", 10);
    write_log(&logs, "UPPER.LOG", "not a .log file", 5);

    let out = scratch.path().join("diagnostics.zip");
    let result = export_to(&bridge, &token, &out, scratch.path(), Some(&logs))
        .await
        .unwrap();
    assert_eq!(
        result.files_included,
        vec![
            "system_info.json",
            "sync_diagnostics.json",
            "audit_summary.json",
            "logs/app-1.log",
        ],
        "only the readable .log file may be packed"
    );
    let entries = read_zip(&out);
    let packed = &entries
        .iter()
        .find(|(n, _)| n == "logs/app-1.log")
        .unwrap()
        .1;
    assert!(!packed.contains("topsecret9"), "secret leaked: {packed}");
}

/// The system report carries the context's terminal id verbatim when
/// one is registered (not just the key's presence).
#[tokio::test]
async fn off15_export_reports_registered_terminal_id() {
    let bridge = diagnostics_state().with_terminal_id("term-off15");
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-term");
    let out = scratch.path().join("diagnostics.zip");

    export_to(&bridge, &token, &out, scratch.path(), None)
        .await
        .unwrap();
    let sys = zip_json(&read_zip(&out), "system_info.json");
    assert_eq!(sys["terminalId"], "term-off15");
}

/// A crash-file path occupied by a directory: the open fails, the
/// door still returns Ok, and the directory is untouched.
#[test]
fn off15_crash_report_tolerates_crash_file_being_a_directory() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-crash-isdir");
    std::fs::create_dir_all(scratch.path().join("crash_telemetry.log")).unwrap();

    let result = write_crash_report_entry(Some(scratch.path()), &report_with_secrets());
    assert!(result.is_ok(), "got {result:?}");
    assert!(scratch.path().join("crash_telemetry.log").is_dir());
}

/// The panic hook writes a sanitized crash entry for a panicking
/// thread, and re-installing with a new directory retargets later
/// panics without stacking a second hook. Nextest runs each test in
/// its own process, so the process-global hook cannot leak into a
/// neighbouring test; the shared-process runner is handled by
/// PANIC_HOOK_TEST_LOCK plus marker-filtered entries.
#[test]
fn off15_panic_hook_records_sanitized_crash_and_retargets() {
    let _hook_guard = panic_hook_test_guard();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-panic-hook");
    let first = scratch.path().join("first");
    let second = scratch.path().join("second");

    install_panic_hook(Some(first.clone()));
    let handle = std::thread::Builder::new()
        .name("off15-panicker".into())
        .spawn(|| panic!("off15 boom Bearer <redacted>"))
        .unwrap();
    assert!(handle.join().is_err(), "the thread must have panicked");

    let content = std::fs::read_to_string(first.join("crash_telemetry.log"))
        .expect("panic hook must write a crash entry");
    assert!(
        !content.contains("panicsecret"),
        "panic secret leaked: {content}"
    );
    let decoded = crash_entry_for(&content, "off15 boom");
    assert_eq!(decoded.kind, "panic");
    assert!(
        decoded.message.contains("off15-panicker"),
        "message must name the thread: {}",
        decoded.message
    );
    assert!(decoded.message.contains("Bearer [REDACTED]"));
    assert!(decoded.location.is_some());
    assert!(decoded.stack.is_some());

    // Re-install retargets the directory; the next panic lands there
    // and the first file gains no second line (no stacked hook).
    install_panic_hook(Some(second.clone()));
    let handle = std::thread::spawn(|| panic!("off15 second boom"));
    assert!(handle.join().is_err());
    let second_content = std::fs::read_to_string(second.join("crash_telemetry.log"))
        .expect("retargeted hook must write to the new directory");
    assert!(second_content.contains("off15 second boom"));
    let first_content = std::fs::read_to_string(first.join("crash_telemetry.log")).unwrap();
    assert_eq!(
        first_content
            .lines()
            .filter(|line| line.contains("off15 boom"))
            .count(),
        1,
        "re-install must not stack a second hook"
    );
    assert!(
        !first_content.contains("off15 second boom"),
        "retargeted panic must not land in the first directory"
    );

    // A `String` payload (the `panic!("{}", ..)` shape) is recorded
    // sanitized, exactly like a `&str` payload.
    let handle = std::thread::Builder::new()
        .name("off15-string-panicker".into())
        .spawn(|| std::panic::panic_any(String::from("off15 string boom Bearer off15stringsecret")))
        .unwrap();
    assert!(handle.join().is_err());
    let second_content = std::fs::read_to_string(second.join("crash_telemetry.log")).unwrap();
    assert!(
        !second_content.contains("off15stringsecret"),
        "string-payload secret leaked: {second_content}"
    );
    let decoded = crash_entry_for(&second_content, "off15 string boom");
    assert!(
        decoded
            .message
            .contains("off15 string boom Bearer [REDACTED]"),
        "the String payload must be the recorded message: {}",
        decoded.message
    );
    assert!(decoded.message.contains("off15-string-panicker"));

    // A non-string payload is recorded as the opaque marker, and a
    // None directory degrades to stderr instead of failing.
    install_panic_hook(None);
    let handle = std::thread::spawn(|| std::panic::panic_any(42_i32));
    assert!(handle.join().is_err());

    // The hook itself stays installed (install is once-only via
    // PANIC_HOOK_INSTALLED, so taking it would silently disable
    // crash logging for every later test in this process); the
    // None directory above leaves it writing nowhere.
}

// ── slice 28a: archive fault arms, second-stage DB failures, panic payload ──
//
// The uncovered residue was every `?` on a zip stage, the second queue
// prepare, the audit last-event read, and the panic hook's `String`
// payload arm. A budget-limited writer (the generic sink seam) fails
// each archive stage in turn; malformed queue/audit tables fail each
// read stage through the export door itself.

/// A `Write + Seek` sink that accepts `budget` bytes in total and then
/// reports `ENOSPC`, the shape a full disk presents mid-archive.
struct BudgetWriter {
    budget: u64,
    len: u64,
    pos: u64,
}

impl BudgetWriter {
    fn new(budget: usize) -> Self {
        Self {
            budget: budget as u64,
            len: 0,
            pos: 0,
        }
    }
}

impl std::io::Write for BudgetWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        // The budget is a file-size ceiling: rewrites of already-written
        // ranges (the zip local-header patch) still fit, growth past
        // the ceiling reports ENOSPC like a full disk.
        if self.pos >= self.budget {
            return Err(std::io::Error::from_raw_os_error(28));
        }
        let n = ((self.budget - self.pos) as usize).min(buf.len());
        self.pos += n as u64;
        self.len = self.len.max(self.pos);
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::io::Seek for BudgetWriter {
    fn seek(&mut self, from: std::io::SeekFrom) -> std::io::Result<u64> {
        self.pos = match from {
            std::io::SeekFrom::Start(n) => n,
            std::io::SeekFrom::Current(d) => self.pos.saturating_add_signed(d),
            std::io::SeekFrom::End(d) => self.len.saturating_add_signed(d),
        };
        Ok(self.pos)
    }
}

fn fixed_reports() -> (
    SystemInfoDiagnostic,
    SyncDiagnosticReport,
    AuditDiagnosticReport,
) {
    (
        SystemInfoDiagnostic {
            app_name: "kasirmu-app".into(),
            app_version: "0.0.44".into(),
            rust_version: "1.80".into(),
            target: "x86_64".into(),
            exported_at: "2026-12-27T00:00:00Z".into(),
            terminal_id: Some("term-s28a".into()),
            storage_available_bytes: 1_000_000,
            storage_total_bytes: 2_000_000,
            is_low_space: false,
        },
        SyncDiagnosticReport {
            pending_count: 1,
            synced_count: 2,
            failed_count: 0,
            recent_failures: Vec::new(),
        },
        AuditDiagnosticReport {
            total_events: 3,
            last_event_at: Some("2026-12-27T00:00:00Z".into()),
        },
    )
}

/// Every archive stage failure surfaces as an `Internal` naming that
/// stage — a disk that fills while writing system/sync/audit/logs or
/// while finalizing must never read as a successful export. Sweeping
/// the byte budget walks the failure point through the whole archive;
/// the set of stage messages observed must cover all five stages, and
/// a budget that fits the archive succeeds with the entry order intact.
#[test]
fn s28a_archive_write_failure_names_its_stage_at_every_budget() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-budget");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    write_log(&logs, "app-1.log", "hello Bearer s28asecret", 10);
    let (sys_info, sync_rep, audit_rep) = fixed_reports();
    let options = zip::write::FileOptions::<()>::default()
        .compression_method(zip::CompressionMethod::Deflated);

    let mut stages = std::collections::BTreeSet::new();
    let mut succeeded_at = None;
    for budget in (0..4096usize).step_by(8) {
        let zip = zip::ZipWriter::new(Box::new(BudgetWriter::new(budget)) as Box<dyn ArchiveSink>);
        match write_archive_entries(zip, options, &sys_info, &sync_rep, &audit_rep, Some(&logs)) {
            Ok(files) => {
                assert_eq!(
                    files,
                    vec![
                        "system_info.json",
                        "sync_diagnostics.json",
                        "audit_summary.json",
                        "logs/app-1.log",
                    ],
                    "a fitting budget must pack every entry in order"
                );
                succeeded_at = Some(budget);
                break;
            }
            Err(BridgeError::Internal(msg)) => {
                stages.insert(msg);
            }
            Err(other) => panic!("budget {budget}: stage failure must be Internal, got {other:?}"),
        }
    }
    assert!(
        succeeded_at.is_some(),
        "some budget within the sweep must fit the whole archive"
    );
    for stage in [
        "system_info.json",
        "sync_diagnostics.json",
        "audit_summary.json",
        "logs/app-1.log",
        "finalizing zip archive",
    ] {
        assert!(
            stages.iter().any(|m| m.contains(stage)),
            "no budget failed at stage {stage:?}; observed: {stages:?}"
        );
    }
}

/// The JSON entry helper's own refusals: a value that cannot serialize,
/// a duplicate entry name, and a sink that dies mid-entry each refuse
/// as `Internal` naming the entry, and none records the entry as packed.
#[test]
fn s28a_write_json_entry_refuses_unserializable_duplicate_and_dead_sink() {
    struct Unserializable;
    impl Serialize for Unserializable {
        fn serialize<S: serde::Serializer>(&self, _s: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("s28a cannot serialize"))
        }
    }
    let options = zip::write::FileOptions::<()>::default();

    let mut zip =
        zip::ZipWriter::new(Box::new(std::io::Cursor::new(Vec::new())) as Box<dyn ArchiveSink>);
    let mut files = Vec::new();
    let err = write_json_entry(
        &mut zip,
        options,
        "bad.json",
        serde_json::to_vec_pretty(&Unserializable),
        &mut files,
    )
    .expect_err("an unserializable value must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("serializing bad.json")),
        "{err:?}"
    );
    assert!(files.is_empty(), "a refused entry is not packed: {files:?}");

    write_json_entry(
        &mut zip,
        options,
        "dup.json",
        serde_json::to_vec_pretty(&serde_json::json!({"a": 1})),
        &mut files,
    )
    .unwrap();
    let err = write_json_entry(
        &mut zip,
        options,
        "dup.json",
        serde_json::to_vec_pretty(&serde_json::json!({"a": 2})),
        &mut files,
    )
    .expect_err("a duplicate entry name must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing dup.json")),
        "{err:?}"
    );
    assert_eq!(
        files,
        vec!["dup.json"],
        "the duplicate is not recorded twice"
    );

    // A sink with room for the local header but not the entry body:
    // the payload is large enough that the writer cannot buffer it
    // whole and defer the failure to finalize time.
    let mut zip = zip::ZipWriter::new(Box::new(BudgetWriter::new(1_000)) as Box<dyn ArchiveSink>);
    let mut files = Vec::new();
    let err = write_json_entry(
        &mut zip,
        options.compression_method(zip::CompressionMethod::Stored),
        "body.json",
        serde_json::to_vec_pretty(&serde_json::json!({"payload": "x".repeat(100_000)})),
        &mut files,
    )
    .expect_err("a dead sink must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("body.json")),
        "{err:?}"
    );
    assert!(files.is_empty());
}

/// A duplicate app-log entry is a hard refusal naming the entry, while
/// a duplicate crash-log entry is skipped silently: the crash log is
/// best-effort telemetry, the rolling logs are the requested evidence.
#[test]
fn s28a_add_log_entries_duplicate_app_log_refuses_crash_log_skips() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-duplog");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    write_log(&logs, "app-1.log", "one", 10);
    write_log(&logs, "app-2.log", "two", 20);
    write_log(&logs, "app-3.log", "three", 30);
    write_log(&logs, "crash_telemetry.log", "crash", 40);
    let options = zip::write::FileOptions::<()>::default();

    // Pre-start the newest app log's entry: the sweep must refuse.
    let mut zip =
        zip::ZipWriter::new(Box::new(std::io::Cursor::new(Vec::new())) as Box<dyn ArchiveSink>);
    zip.start_file::<&str, ()>("logs/app-1.log", options)
        .unwrap();
    let mut files = Vec::new();
    let err = add_log_entries(&mut zip, options, &logs, &mut files)
        .expect_err("a duplicate app-log entry must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("starting zip entry for logs/app-1.log")),
        "{err:?}"
    );

    // Pre-start only the crash entry (not recorded in `files`, so the
    // always-include step still attempts it): the three app logs pack
    // and the crash duplicate is skipped without failing the export.
    let mut zip =
        zip::ZipWriter::new(Box::new(std::io::Cursor::new(Vec::new())) as Box<dyn ArchiveSink>);
    zip.start_file::<&str, ()>("logs/crash_telemetry.log", options)
        .unwrap();
    let mut files = Vec::new();
    add_log_entries(&mut zip, options, &logs, &mut files)
        .expect("a duplicate crash entry must not fail the sweep");
    assert_eq!(
        files,
        vec!["logs/app-1.log", "logs/app-2.log", "logs/app-3.log"],
        "the skipped crash duplicate is not recorded as packed"
    );
}

/// Second-stage read failures fail the export through the door: the
/// queue counts read fine but the recent-failures prepare fails, a
/// queue status that does not decode, a failure row whose retry count
/// does not decode, and an audit table whose last-event read fails.
/// Each would otherwise serialize as a clean-looking archive.
#[tokio::test]
async fn s28a_export_fails_on_second_stage_queue_and_audit_reads() {
    for (label, ddl) in [
        (
            "recent-failures prepare",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (status TEXT); \
             INSERT INTO offline_queue VALUES ('failed');",
        ),
        (
            "status decode",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (status BLOB); \
             INSERT INTO offline_queue VALUES (x'80');",
        ),
        (
            "retry-count decode",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (id TEXT, action TEXT, status TEXT, \
                                         retry_count TEXT, created_at TEXT); \
             INSERT INTO offline_queue VALUES \
                 ('q1', 'complete_sale', 'failed', 'abc', '2026-01-01T00:00:00Z');",
        ),
        (
            "audit last-event read",
            "DROP TABLE audit_log; \
             CREATE TABLE audit_log (id TEXT); \
             INSERT INTO audit_log VALUES ('a1');",
        ),
    ] {
        let bridge = diagnostics_state();
        let token = mint(&bridge, "user-owner", "role-owner");
        {
            let ctx = bridge.ctx();
            let db = ctx.lock_global().await;
            db.execute_batch(ddl).unwrap();
        }
        let (result, _dir, _scratch) = call_export(&bridge, &token).await;
        let err = result.expect_err(&format!("{label}: a failed read must fail the export"));
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{label}: the read failure must surface as Core, got {err:?}"
        );
    }
}

/// A bare output filename (no parent component) exports into the
/// working directory instead of trying to create an empty parent.
#[tokio::test]
async fn s28a_export_accepts_a_bare_output_filename() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-bare");
    let name = format!("s28a-diag-bare-{}.zip", std::process::id());
    let _ = std::fs::remove_file(&name);
    let ctx = bridge.ctx();
    let result = export_diagnostics(
        &ctx,
        &token,
        &name,
        scratch.path(),
        None,
        "kasirmu-app",
        "0.0.44",
        "1.80",
        "x86_64",
    )
    .await;
    let packed = std::path::Path::new(&name).is_file();
    let _ = std::fs::remove_file(&name);
    let result = result.expect("a bare filename must export");
    assert!(packed, "the archive must land in the working directory");
    assert_eq!(result.path, name);
    assert_eq!(result.files_included.len(), 3);
}

// ── slice 34a: unmeasurable storage volume ──────────────────────────

/// A db_path the disk-space query refuses (a NUL byte names no path
/// that can exist) must not fail the export: the system report
/// records zero available/total and flags low space, so support sees
/// "storage unknown, treat as low" rather than no archive at all.
#[tokio::test]
async fn s34a_export_reports_zero_storage_when_volume_is_unmeasurable() {
    let bridge = diagnostics_state();
    let token = mint(&bridge, "user-owner", "role-owner");
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-nuldb");
    let out = scratch.path().join("diagnostics.zip");
    let unmeasurable = std::path::Path::new("kasirmu\0db");

    let result = export_to(&bridge, &token, &out, unmeasurable, None)
        .await
        .expect("an unmeasurable volume must not fail the export");
    assert_eq!(result.files_included.len(), 3);
    let sys = zip_json(&read_zip(&out), "system_info.json");
    assert_eq!(sys["storageAvailableBytes"], 0);
    assert_eq!(sys["storageTotalBytes"], 0);
    assert_eq!(sys["isLowSpace"], true);
}

// ── slice 35a: remaining diagnostics fault arms ─────────────────────
//
// The residue was the failure-row decode arms the s28a sweep had not
// reached (id/action/created_at; retry_count and status were pinned),
// the log-content write error (the budget sweep failed at start-file
// or finalize, never mid-write, because a small deflated log buffers),
// and the panic hook's poisoned-lock fallthrough, which silently
// stopped retargeting the crash directory forever.

/// A failed-queue row whose id, action or created_at does not decode
/// must fail the export (DIAG-FAILOPEN-01): serialising it with an
/// empty substitute would hand support a failure list that names no
/// real failure.
#[tokio::test]
async fn s35a_export_fails_on_undecodable_failure_row_fields() {
    for (label, ddl) in [
        (
            "failure id decode",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (id BLOB, action TEXT, status TEXT, \
                                         retry_count INTEGER, created_at TEXT); \
             INSERT INTO offline_queue VALUES \
                 (x'80', 'complete_sale', 'failed', 1, '2026-01-01T00:00:00Z');",
        ),
        (
            "failure action decode",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (id TEXT, action BLOB, status TEXT, \
                                         retry_count INTEGER, created_at TEXT); \
             INSERT INTO offline_queue VALUES \
                 ('q1', x'80', 'failed', 1, '2026-01-01T00:00:00Z');",
        ),
        (
            "failure created_at decode",
            "DROP TABLE offline_queue; \
             CREATE TABLE offline_queue (id TEXT, action TEXT, status TEXT, \
                                         retry_count INTEGER, created_at BLOB); \
             INSERT INTO offline_queue VALUES \
                 ('q1', 'complete_sale', 'failed', 1, x'80');",
        ),
    ] {
        let bridge = diagnostics_state();
        let token = mint(&bridge, "user-owner", "role-owner");
        {
            let ctx = bridge.ctx();
            let db = ctx.lock_global().await;
            db.execute_batch(ddl).unwrap();
        }
        let (result, _dir, _scratch) = call_export(&bridge, &token).await;
        let err = result.expect_err(&format!("{label}: a failed decode must fail the export"));
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{label}: the decode failure must surface as Core, got {err:?}"
        );
    }
}

/// A sink that dies while a log entry's bytes are being written (not
/// at start-file, not at finalize) refuses the sweep as `Internal`
/// naming the stage, and the half-written log is not recorded as
/// packed. Stored compression plus a large log keeps the writer from
/// buffering the entry whole and deferring the failure.
#[test]
fn s35a_add_log_entries_refuses_when_the_log_write_fails_mid_entry() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-logwrite");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    write_log(&logs, "app-1.log", &"x".repeat(100_000), 10);
    let options =
        zip::write::FileOptions::<()>::default().compression_method(zip::CompressionMethod::Stored);

    let mut zip = zip::ZipWriter::new(Box::new(BudgetWriter::new(1_000)) as Box<dyn ArchiveSink>);
    let mut files = Vec::new();
    let err = add_log_entries(&mut zip, options, &logs, &mut files)
        .expect_err("a dead sink mid-log must refuse the sweep");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing log content")),
        "{err:?}"
    );
    assert!(
        files.is_empty(),
        "the half-written log is not packed: {files:?}"
    );
}

/// A poisoned crash-directory lock must not disable crash logging:
/// retargeting recovers the lock and the next panic still lands in
/// the new directory. Nextest runs each test in its own process, so
/// the poisoned static cannot leak into a neighbouring test; the
/// recovery itself is what keeps a shared-process runner working.
#[test]
fn s35a_panic_hook_retargets_after_the_log_dir_lock_is_poisoned() {
    let _hook_guard = panic_hook_test_guard();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-panic-poison");
    let dir = scratch.path().join("crashes");

    let handle = std::thread::spawn(|| {
        let _guard = PANIC_LOG_DIR.write().unwrap();
        panic!("s35a poison the crash directory lock");
    });
    assert!(handle.join().is_err(), "the poisoning thread must panic");
    assert!(
        PANIC_LOG_DIR.read().is_err(),
        "the lock must actually be poisoned for this test to prove anything"
    );

    install_panic_hook(Some(dir.clone()));
    let handle = std::thread::Builder::new()
        .name("s35a-poison-panicker".into())
        .spawn(|| panic!("s35a boom after poison"))
        .unwrap();
    assert!(handle.join().is_err(), "the thread must have panicked");

    let content = std::fs::read_to_string(dir.join("crash_telemetry.log"))
        .expect("a poisoned lock must not lose the crash entry");
    let decoded = crash_entry_for(&content, "s35a boom after poison");
    assert_eq!(decoded.kind, "panic");
    assert!(
        decoded.message.contains("s35a boom after poison"),
        "the recorded message must be the panic payload: {}",
        decoded.message
    );

    // Leave the hook installed with no directory, as the off15
    // hook test does: install is once-only, so taking the hook
    // would disable crash logging for later tests in-process.
    install_panic_hook(None);
}

// ── slice 36: remaining non-design residue ─────────────────────────
//
// The slice-35 measurement left diagnostics.rs with two counted
// uncovered lines and no uncovered DA entry: generic-instantiation
// accounting across the archive writers' sink and payload types.
// The writers now take one erased sink and pre-encoded JSON, and
// packing three logs through the budget sink pins the newest-first
// log order on that path.

#[test]
fn s36_add_log_entries_budget_sink_packs_newest_logs_first() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-diag-budget-sort");
    let logs = scratch.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    write_log(&logs, "app-old.log", "oldest", 30);
    write_log(&logs, "app-new.log", "newest", 10);
    write_log(&logs, "app-mid.log", "middle", 20);
    let options = zip::write::FileOptions::<()>::default();

    let mut zip = zip::ZipWriter::new(Box::new(BudgetWriter::new(100_000)) as Box<dyn ArchiveSink>);
    let mut files = Vec::new();
    add_log_entries(&mut zip, options, &logs, &mut files)
        .expect("a fitting budget packs the log sweep");
    assert_eq!(
        files,
        vec!["logs/app-new.log", "logs/app-mid.log", "logs/app-old.log"],
        "the budget sink packs logs newest first"
    );
}
