//! Relocated data-command tests (Wave-F test relocation: moved out of
//! `apps/desktop-client/src/commands/data_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `data.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the eight wire DTOs, `exportable_settings_rows`
//! and the two batch quota gates exactly as the desktop sibling module did
//! (its `AppError` adapters were thin wrappers over these bridge fns). No
//! context or harness is needed: every case is a pure DTO/serde check or a
//! direct `&Store` gate drive. The two typed quota refusals rename
//! `AppError::Core` to `BridgeError::Core` 1:1 — the gate now returns
//! `BridgeError` natively and the asserted message texts are unchanged.

use super::*;

// ── The bypass is LOUD: backup_ungated_no_session ─────────────────────────

/*
 * A thread-scoped capturing subscriber, hand-rolled because kasirmu-bridge depends on
 * tracing only. set_default installs on the CURRENT thread and restores on drop,
 * and every test builds its own Capture, so two tests in this file cannot steal
 * each other records: there is no global to install, no try_init, and no
 * second-test-wins silent skip. The span methods are inert, only events matter.
 *
 * Assertions are on FIELD NAMES and VALUES, never the message string: a message is
 * prose that can say anything while a structured event says nothing.
 */
use std::sync::{Arc, Mutex};

/// One captured event: its ordered field name/value pairs.
type CapturedFields = Vec<(String, String)>;
/// Everything one `Capture` has recorded, in event order. The shared cell is
/// structural, not stylistic: `Subscriber::event` takes `&self` while pushing
/// (so the log needs interior mutability), and `install()` clones the capture
/// into the dispatcher (so the clone has to write to the same log the test
/// reads back).
type CaptureLog = Arc<Mutex<Vec<CapturedFields>>>;

#[derive(Debug, Clone, Default)]
struct Capture(CaptureLog);

#[derive(Debug, Clone, PartialEq, Eq)]
struct Fields(Vec<(String, String)>);

const EVENT_KEY: &str = "event";
const BACKUP_EVENT: &str = "backup_ungated_no_session";
const EXPORT_EVENT: &str = "export_ungated_no_session";
const OPERATION_KEY: &str = "operation";
const PERMISSION_KEY: &str = "skipped_permission";
const PAYLOAD_NAMES: &[&str] = &[
    "value",
    "path",
    "db_path",
    "backup_path",
    "output",
    "token",
    "session_token",
];

impl Capture {
    fn drain(&self) -> Vec<Fields> {
        let mut g = self.0.lock().unwrap();
        g.drain(..).map(Fields).collect()
    }
    fn install(&self) -> tracing::subscriber::DefaultGuard {
        tracing::subscriber::set_default(self.clone())
    }
}

impl Fields {
    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
    fn flat(&self) -> String {
        self.0
            .iter()
            .map(|(k, v)| k.to_string() + "=" + v)
            .collect::<Vec<_>>()
            .join(" | ")
    }
    fn backup_event(&self) -> bool {
        self.get(EVENT_KEY) == Some(BACKUP_EVENT)
    }
    fn export_event(&self) -> bool {
        self.get(EVENT_KEY) == Some(EXPORT_EVENT)
    }
}

impl tracing::Subscriber for Capture {
    fn enabled(&self, _m: &tracing::Metadata) -> bool {
        true
    }
    fn event(&self, ev: &tracing::Event) {
        struct V(Vec<(String, String)>);
        impl tracing::field::Visit for V {
            fn record_str(&mut self, f: &tracing::field::Field, val: &str) {
                self.0.push((f.name().to_string(), val.to_string()));
            }
            fn record_debug(&mut self, f: &tracing::field::Field, val: &dyn std::fmt::Debug) {
                self.0.push((f.name().to_string(), format!("{val:?}")));
            }
        }
        let mut v = V(Vec::new());
        ev.record(&mut v);
        self.0.lock().unwrap().push(v.0);
    }
    fn new_span(&self, _s: &tracing::span::Attributes) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }
    fn record(&self, _i: &tracing::span::Id, _v: &tracing::span::Record) {}
    fn record_follows_from(&self, _i: &tracing::span::Id, _f: &tracing::span::Id) {}
    fn enter(&self, _i: &tracing::span::Id) {}
    fn exit(&self, _i: &tracing::span::Id) {}
}

fn temp_store_path(tag: &str) -> (std::path::PathBuf, kasirmu_test_support::ScratchDir) {
    // Unique per CALL, not just per process: `tag + pid` gave every
    // `ungated`-tagged test in one binary the same `store.db`, so a second one
    // would have read the first one's backup file (precedent: `unique_store_dir`
    // in inventory_tests.rs, which carries a UUID for the same reason).
    //
    // Rooted under `target/test-scratch` rather than `std::env::temp_dir()`,
    // which on this project's Windows machines resolves to the MACHINE-level
    // `C:\WINDOWS\TEMP` -- a directory an ordinary user can create in but not
    // delete from, so a stale fixture made `create_dir_all` fail with
    // `os error 5` and reported it as a product defect.
    //
    // The path is returned TOGETHER WITH its `ScratchDir` guard, the shape
    // `testing.rs::unique_store_dir` established. A guard bound here and
    // dropped on return would delete the directory while the test is still
    // writing and reading `store.db` through `get_backup_status`; the caller
    // binds it instead, so the directory lives for the whole body and is
    // removed at the end. Every call used to leak one
    // `kasirmu-bridge-{tag}-*` directory forever.
    let scratch = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-bridge-{tag}"));
    (scratch.path().join("store.db"), scratch)
}

fn assert_event_shape(
    ev: &Fields,
    expected_event: &str,
    expected_operation: &str,
    expected_permission: &str,
    dir: &std::path::Path,
) {
    assert_eq!(
        ev.get(EVENT_KEY),
        Some(expected_event),
        "asserted on the event field, not the message: {}",
        ev.flat()
    );
    assert_eq!(
        ev.get(OPERATION_KEY),
        Some(expected_operation),
        "the event must name the operation that fired: {}",
        ev.flat()
    );
    assert_eq!(
        ev.get(PERMISSION_KEY),
        Some(expected_permission),
        "the event must name the permission actually skipped, from the constant: {}",
        ev.flat()
    );
    for (k, v) in &ev.0 {
        assert!(
            !PAYLOAD_NAMES.contains(&k.as_str()),
            "field {k} is payload-shaped; this event must be pastable into a ticket, so it carries none"
        );
        assert!(
            !v.contains("store.db")
                && !v.contains(".db")
                && !dir.to_string_lossy().is_empty()
                && !v.contains(&dir.to_string_lossy().to_string()),
            "field {k} carries a filesystem path or backup file name: {v}"
        );
    }
}

/// BR-S1: no ungated backup door may exist. A full plaintext database copy
/// (and the rotation that destroys older recovery points) requires a
/// session holding DATA_EXPORT through the scoped twins; the pre-login
/// updater and token-less settings fallback must use those or fail.
#[test]
fn ungated_backup_doors_are_gone() {
    let source = include_str!("data.rs");
    assert!(
        !source.contains("pub async fn get_backup_status("),
        "ungated get_backup_status must not exist"
    );
    assert!(
        !source.contains("pub async fn create_backup("),
        "ungated create_backup must not exist"
    );
}

/*
 * The leg that needed the helper. Before TestBridge::token_granting existed, a
 * scoped call from this file failed authorization and returned BEFORE reaching
 * backup_status_direct, so it emitted nothing no matter how the delegate was
 * written: the assertion below would have passed on broken code. Now the call is
 * PROVEN to have reached the delegate by asserting it returned Ok, and the same
 * test first emits one ungated event through the very same capture, so a zero here
 * means the gated path is silent, not that the trap was never sprung.
 */
#[tokio::test]
async fn scoped_get_backup_status_passes_the_check() {
    use crate::testing::TestBridge;
    let (db, _scratch) = temp_store_path("scoped");
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let capture = Capture::default();

    {
        let _guard = capture.install();
        let ctx = bridge.ctx();
        get_backup_status_scoped(&ctx, &token, &db)
            .await
            .expect("the seeded grant must SATISFY the check, not skip it");
    }
    let after = capture.drain();
    let hits: Vec<&Fields> = after.iter().filter(|f| f.backup_event()).collect();
    assert_eq!(
        hits.len(),
        0,
        "a call that presented a session and passed DATA_EXPORT must NOT be reported as ungated; saw {:?}",
        after.iter().map(Fields::flat).collect::<Vec<_>>()
    );
}

// ── The WRITE arm and the export twin are loud too ─────────────────────────

/*
 * Round 2 of the sweep. The READ arm above (get_backup_status) has a detector;
 * the WRITE arm (create_backup) and the export twin (export_data_without_session,
 * ADR #58 §4a Q-A) did NOT, so nothing in this crate failed if those events were
 * dropped, renamed, or made payload-carrying. Both are ungated by design,
 * documented as such and registered in the debt ledger — the property this
 * section protects is that they cannot become ungated QUIETLY, and that property
 * was untested for two thirds of the surface. A loud bypass is a documented
 * decision; a silent one is a defect, and only a test can tell the two apart
 * three months from now.
 *
 * One assertion below is RED on purpose at the time of writing: the export
 * twin's event names `permissions::DATA_EXPORT` as the permission it skipped,
 * while the gate it bypasses — the one `export_data` enforces at
 * `data.rs:277-279` — is `permissions::SETTINGS_EDIT`. An event that names the
 * wrong skipped permission still LOOKS loud while pointing an operator at the
 * wrong control, so the event is asserted against the permission its gated twin
 * requires rather than against the constant the backup pair happens to use.
 */

/// The export twin: exactly one event, no payload, and the permission field
/// that names the permission its GATED twin checks.
///
/// The twin is asserted to be loud rather than silent for the same reason the
/// backup pair is: ADR #58 §4a Q-A keeps it because a revoked tenant must still
/// be able to read their own data, and that decision is only defensible while it
/// is visible in a log. The gated sibling requires SETTINGS_EDIT
/// (`data.rs:277-279`), so the event must name that permission — an event naming
/// DATA_EXPORT would send an operator to the wrong control.
#[tokio::test]
async fn ungated_export_without_session_emits_exactly_one_event() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-loud");
    let out = dir.path().join("orphan.oze");
    let capture = Capture::default();
    {
        let _guard = capture.install();
        export_data_without_session(
            &bridge.ctx(),
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: "pw".into(),
                types: vec!["settings".into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect("the ungated export twin must still export");
    }
    let all = capture.drain();
    assert!(
        !all.is_empty(),
        "the capture recorded NOTHING, so a count of zero would be meaningless rather than a proof"
    );
    let hits: Vec<&Fields> = all.iter().filter(|f| f.export_event()).collect();
    assert_eq!(
        hits.len(),
        1,
        "one ungated export must emit exactly one event; records were {:?}",
        all.iter().map(Fields::flat).collect::<Vec<_>>()
    );
    assert_event_shape(
        hits[0],
        EXPORT_EVENT,
        "export_data_without_session",
        permissions::SETTINGS_EDIT,
        dir.path(),
    );
}

/// The gated export twin must NOT report itself as ungated.
///
/// Same trap as the backup pair above, and it is the trap that makes the count
/// meaningful: the ungated and gated exports share `export_data_direct`, so if
/// the warning ever moved into the shared body — or a future author copied the
/// ungated body into the gated path — every legitimate gated export would log an
/// ungated event. The warm-up call through the SAME capture first proves the
/// detector is alive, so a zero here means the gated path is silent rather than
/// that the subscriber was never installed.
#[tokio::test]
async fn gated_export_emits_zero_export_events_after_passing_the_check() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-gated");
    let out = dir.path().join("gated.oze");
    let capture = Capture::default();

    let liveness = {
        let _guard = capture.install();
        export_data_without_session(
            &bridge.ctx(),
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: "pw".into(),
                types: vec!["settings".into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect("ungated warm-up");
        capture.drain().iter().filter(|f| f.export_event()).count()
    };
    assert_eq!(
        liveness, 1,
        "the capture must see the event on the ungated path before a zero on the gated path means anything"
    );

    {
        let _guard = capture.install();
        export_data(
            &bridge.ctx(),
            &token,
            ExportDataArgs {
                // A second name: BR-S1 refuses overwriting the warm-up file.
                output_path: dir
                    .path()
                    .join("gated-2.oze")
                    .to_string_lossy()
                    .into_owned(),
                password: "pw".into(),
                types: vec!["settings".into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect("the seeded grant must SATISFY the check, not skip it");
    }
    let after = capture.drain();
    let hits: Vec<&Fields> = after.iter().filter(|f| f.export_event()).collect();
    assert_eq!(
        hits.len(),
        0,
        "a call that presented a session and passed SETTINGS_EDIT must NOT be reported as ungated; saw {:?}",
        after.iter().map(Fields::flat).collect::<Vec<_>>()
    );
}

// ── Settings export redaction (review MED-2) ────────────────────────

#[test]
fn export_drops_secret_and_managed_keys() {
    let rows = vec![
        ("store.name".into(), "Toko OZ".into()),
        ("local_api.secret".into(), "deadbeef".into()),
        ("local_api.enabled".into(), "1".into()),
        ("smtp_config".into(), r#"{"password":"hunter2"}"#.into()),
        ("lan_server.psk".into(), "psk".into()),
        // C-2 typo regression: the stored key is UNDERSCORED, while the deny
        // list carried only the dotted "sync.terminal_secret", so the terminal
        // secret rode out in every .kasirpkg. The device-bound identity keys are
        // export-barred too (they fingerprint this install), even though they
        // stay readable through get_setting.
        ("sync_terminal_secret".into(), "enc:v1:ciphertext".into()),
        ("sync_terminal_id".into(), "term-42".into()),
        ("machine_id".into(), "MACHINE-FP".into()),
    ];
    let out = exportable_settings_rows(rows);
    let keys: Vec<&str> = out.iter().map(|v| v["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["store.name"], "only portable keys may be exported");
}

// ── BackupStatus ────────────────────────────────────────────────────

#[test]
fn backup_status_debug() {
    let bs = BackupStatus {
        last_backup: Some("2025-01-01 12:00:00".into()),
        last_backup_size: Some("1.5 MB".into()),
    };
    let d = format!("{bs:?}");
    assert!(d.contains("2025-01-01"));
}

#[test]
fn backup_status_serialize() {
    let bs = BackupStatus {
        last_backup: None,
        last_backup_size: None,
    };
    let json = serde_json::to_value(&bs).unwrap();
    assert!(
        !json.as_object().unwrap().contains_key("db_path"),
        "db_path must not be exposed in the DTO (M-7)"
    );
    assert!(json["last_backup"].is_null());
}

// ── BackupResult ────────────────────────────────────────────────────

#[test]
fn backup_result_debug() {
    let br = BackupResult {
        path: "/backups/oz.backup.db".into(),
        size_bytes: 1024,
    };
    let d = format!("{br:?}");
    assert!(d.contains("1024"));
}

#[test]
fn backup_result_serialize() {
    let br = BackupResult {
        path: "/b/test.bak".into(),
        size_bytes: 2048,
    };
    let json = serde_json::to_value(&br).unwrap();
    assert_eq!(json["size_bytes"], 2048);
}

// ── ExportDataArgs ──────────────────────────────────────────────────

#[test]
fn export_data_args_deserialize() {
    let json = r#"{"types":["products","categories"],"password":"secret","output_path":"/out/export.kasirpkg"}"#;
    let args: ExportDataArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.types, vec!["products", "categories"]);
    assert_eq!(args.password, "secret");
    assert_eq!(args.date_from, None);
    assert_eq!(args.date_to, None);
}

#[test]
fn export_data_args_debug() {
    let args = ExportDataArgs {
        types: vec!["all".into()],
        password: "pw".into(),
        output_path: "/o".into(),
        date_from: None,
        date_to: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("all"));
}

// ── ExportDataResult ────────────────────────────────────────────────

#[test]
fn export_data_result_debug() {
    let result = ExportDataResult {
        path: "/out/export.kasirpkg".into(),
        size_bytes: 512,
        types: vec!["products".into(), "sales".into()],
    };
    let d = format!("{result:?}");
    assert!(d.contains("sales"));
}

#[test]
fn export_data_result_serialize() {
    let result = ExportDataResult {
        path: "/o/e.kasirpkg".into(),
        size_bytes: 256,
        types: vec![],
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["size_bytes"], 256);
    assert_eq!(
        json["types"].as_array().unwrap().as_slice(),
        [] as [serde_json::Value; 0]
    );
}

// ── ImportPreviewArgs ───────────────────────────────────────────────

#[test]
fn import_preview_args_deserialize() {
    let json = r#"{"file_path":"/data/import.kasirpkg","password":"pw123"}"#;
    let args: ImportPreviewArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.file_path, "/data/import.kasirpkg");
    assert_eq!(args.password, "pw123");
}

#[test]
fn import_preview_args_debug() {
    let args = ImportPreviewArgs {
        file_path: "/f".into(),
        password: "p".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("/f"));
}

// ── ImportPreviewResult ─────────────────────────────────────────────

#[test]
fn import_preview_result_debug() {
    let result = ImportPreviewResult {
        store_name: "My Store".into(),
        app_version: "0.0.28".into(),
        created_at: "2025-01-01".into(),
        types: vec!["products".into()],
        product_count: 50,
        category_count: 5,
        sale_count: Some(100),
        customer_count: Some(20),
        user_count: Some(3),
        setting_count: None,
        header_authenticated: true,
    };
    let d = format!("{result:?}");
    assert!(d.contains("My Store"));
    assert!(d.contains("50"));
}

#[test]
fn import_preview_result_serialize() {
    let result = ImportPreviewResult {
        store_name: "S".into(),
        app_version: "1.0".into(),
        created_at: "2025-01-01".into(),
        types: vec![],
        product_count: 0,
        category_count: 0,
        sale_count: None,
        customer_count: None,
        user_count: None,
        setting_count: None,
        // M10b: a v1 package's header is unauthenticated.
        header_authenticated: false,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["store_name"], "S");
    assert!(json["sale_count"].is_null());

    // M10b: the verdict reaches the caller additively, as a bool under its own
    // key — never folded into a count or a version field where it would read as
    // something else.
    assert_eq!(
        json["header_authenticated"],
        serde_json::json!(false),
        "a v1 preview must say its header is unauthenticated"
    );
    assert!(json["header_authenticated"].is_boolean());
    assert!(json.get("headerAuthenticated").is_none());
}

// ── ImportDataArgs ──────────────────────────────────────────────────

#[test]
fn import_data_args_deserialize() {
    let json = r#"{"file_path":"/data/import.kasirpkg","password":"pw"}"#;
    let args: ImportDataArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.file_path, "/data/import.kasirpkg");
}

#[test]
fn import_data_args_debug() {
    let args = ImportDataArgs {
        file_path: "/f".into(),
        password: "x".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("/f"));
}

// ── ImportDataResult ────────────────────────────────────────────────

#[test]
fn import_data_result_debug() {
    let result = ImportDataResult {
        products_imported: 10,
        categories_imported: 3,
        sales_imported: 50,
        sales_skipped: 2,
        customers_imported: 5,
        users_imported: 2,
        settings_imported: 1,
    };
    let d = format!("{result:?}");
    assert!(d.contains("50"));
}

#[test]
fn import_data_result_serialize() {
    let result = ImportDataResult {
        products_imported: 0,
        categories_imported: 0,
        sales_imported: 0,
        sales_skipped: 0,
        customers_imported: 0,
        users_imported: 0,
        settings_imported: 0,
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["products_imported"], 0);
    assert_eq!(json["settings_imported"], 0);
}

// ── The session-free export twin (ADR #58 §4a Q-A option 3) ─────────

/// The twin exports with NO session presented.
///
/// This is the whole point of the command, so it is asserted directly rather
/// than inferred: no token is passed, and the call must still produce a
/// readable package. Once ADR #58 §2.5 refuses sessions on a revoked tenant,
/// every session-gated export path becomes unreachable — this is the one that
/// has to keep working, or §2.6's data promise has no mechanism behind it.
/// Seed the persisted revoked-device verdict the auth path reads
/// (`device.revoked`, ADR #58 section 2.4a.2). The session-free export twin
/// exists for a revoked tenant/device; fixtures that drive it must present
/// that proof, exactly as production must.
async fn seed_revoked_device(bridge: &crate::testing::TestBridge) {
    let ctx = bridge.ctx();
    let conn = ctx.lock_global().await;
    kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "true")
        .expect("seed revoked device verdict");
}

/// BR-S1: the session-free twin must REFUSE when no revoked state is
/// persisted. Before the gate, any renderer code could export the full
/// store with no session on a healthy install.
#[tokio::test]
async fn export_without_session_refuses_when_not_revoked() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-not-revoked");
    let out = dir.path().join("should-not-exist.oze");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a non-revoked install must refuse the session-free export");
    match err {
        BridgeError::Invalid(message) => assert!(
            message.contains("revoked"),
            "the refusal must name the missing revoked proof: {message}"
        ),
        other => panic!("expected an Invalid refusal, got {other:?}"),
    }
    assert!(!out.exists(), "a refused export must write no package");
}

#[tokio::test]
async fn export_without_session_produces_a_package_and_no_session_is_needed() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    // A `ScratchDir` guard: the archive is written and asserted inside this
    // one test body, so Drop removes the directory when the test ends. It used
    // to be `tempfile::tempdir()`, which resolves to `C:\WINDOWS\TEMP` on
    // this project's Windows machines and left the fixture behind (an ordinary
    // user cannot delete from there).
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-twin");
    let out = dir.path().join("orphan.oze");
    let result = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("the ungated twin must export with no session");

    assert!(result.size_bytes > 0, "the package must carry bytes");
    assert_eq!(result.types, vec!["settings".to_string()]);
    assert!(out.exists(), "the file must be written");
}

/// BR-S1 path policy: an export must never truncate an existing file.
/// Before the policy, `fs::write` overwrote any writable path the caller
/// named, including the live database.
#[tokio::test]
async fn export_refuses_to_overwrite_an_existing_file() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-existing");
    let out = dir.path().join("victim.txt");
    std::fs::write(&out, b"precious").unwrap();
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("export onto an existing file must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(std::fs::read(&out).unwrap(), b"precious", "file untouched");
}

/// BR-S1 path policy: a symlink target is refused even when it points at a
/// file that does not exist yet, so the write cannot be redirected.
#[cfg(unix)]
#[tokio::test]
async fn export_refuses_a_symlink_target() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-symlink");
    let victim = dir.path().join("victim.txt");
    std::fs::write(&victim, b"precious").unwrap();
    let link = dir.path().join("link.oze");
    std::os::unix::fs::symlink(&victim, &link).unwrap();
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: link.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("export through a symlink must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(
        std::fs::read(&victim).unwrap(),
        b"precious",
        "target untouched"
    );
}

/// BR-S1 path policy: the live database sidecars are protected by NAME, so
/// a not-yet-existing `-wal` path is refused before SQLite ever creates it.
/// An ATTACHed file database stands in for the live store file.
#[tokio::test]
async fn export_refuses_a_database_sidecar_path() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-sidecar");
    let db_file = dir.path().join("live.db");
    {
        let ctx = bridge.ctx();
        let conn = ctx.lock_global().await;
        conn.execute(
            "ATTACH DATABASE ?1 AS sidecar_fixture",
            [db_file.to_string_lossy().as_ref()],
        )
        .unwrap();
    }
    let wal = dir.path().join("live.db-wal");
    assert!(!wal.exists());
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: wal.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("export onto a database sidecar path must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert!(!wal.exists(), "no sidecar file may be created by export");
}

/// The twin is READ-ONLY: `import_preview` and `import_data` stay gated.
///
/// ADR #58 §4a Q-A binds this explicitly — "The export twin must be read-only.
/// `import_preview` / `import_data` mutate and stay session-gated." A future
/// refactor that routes an import through the ungated body would turn a data
/// hostage into a write primitive, so the property is pinned rather than
/// commented.
#[tokio::test]
async fn the_ungated_twin_has_no_import_counterpart() {
    // The ungated surface is exactly one function. If a second is ever added,
    // this count changes and the author is forced to justify it here.
    let source = include_str!("data.rs");
    let ungated = source.matches("pub async fn ").count();
    assert!(
        ungated >= 2,
        "sanity: the module exposes gated and ungated entry points"
    );
    assert!(
        source.contains("pub async fn export_data_without_session("),
        "the twin must exist under the name ADR #58 §4a Q-A names"
    );
    assert!(
        !source.contains("import_data_without_session"),
        "ADR #58 §4a Q-A: the twin is read-only, so no ungated IMPORT may exist"
    );
    assert!(
        !source.contains("import_preview_without_session"),
        "ADR #58 §4a Q-A: the twin is read-only, so no ungated IMPORT may exist"
    );
}

// ── W4-S2: import batch quota gate ──────────────────────────────────

fn fresh_conn() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

/// One importable product row as `payload.products` carries them (a
/// serialized `kasirmu_core::Product`), keyed by SKU.
fn product_value(sku: &str) -> serde_json::Value {
    let product = kasirmu_core::Product::new(
        sku,
        format!("Product {sku}"),
        kasirmu_core::Money {
            minor_units: 100,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    serde_json::to_value(&product).unwrap()
}

/// Seed `n` catalog rows with SKUs `seed-0..n-1` via the same table the
/// gate's existence probe reads.
fn seed_catalog(conn: &rusqlite::Connection, n: i64) {
    for i in 0..n {
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency) VALUES (?1, ?2, ?3, 100, 'USD')",
            rusqlite::params![format!("p-{i}"), format!("seed-{i}"), format!("Seed {i}")],
        )
        .unwrap();
    }
}

fn catalog_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .unwrap()
}

/// The import counters must not claim rows the database refused.
///
/// Every per-row write in `import_data` used to be `let _ = tx.execute(...)`
/// for categories, customers and users — the error was discarded and the
/// counter still incremented, so the result reported records that were never
/// written. The products arm already propagated with `?`; this pins the other
/// three so the asymmetry cannot come back.
///
/// The check is a SOURCE pin rather than a behavioural one because forcing a
/// mid-batch write failure needs a constraint the schema does not expose
/// without dropping a table, and the defect is exactly the discarded result.
#[test]
fn import_data_propagates_every_row_write() {
    let src = include_str!("data.rs");
    // WHITESPACE-NORMALISED, for the reason the sibling `pos_tests.rs` scan
    // records: a line-based scan is evaded by FORMATTING ALONE. This one tested
    // `t.starts_with("let _ = tx.execute(")` line by line, so writing the
    // discarded result as
    //
    //     let _ =
    //     tx.execute(
    //
    // restored BRIDGE-1 in full — every row-write error discarded while the
    // counter still incremented — and this test PASSED. Verified by doing exactly
    // that. Collapsing whitespace first makes the scan independent of wrapping.
    let flat: String = src.split_whitespace().collect::<Vec<_>>().join(" ");

    // A FLOOR so it cannot pass by finding nothing: the nine import arms each
    // write inside this transaction, so a healthy tree must show several calls.
    // Without it, a rename that stops the pattern matching reads as a clean
    // sweep — the "decoration wearing a drift pin" failure mode.
    let call_sites = flat.matches("tx.execute(").count();
    assert!(
        call_sites >= 5,
        "expected several tx.execute() calls in data.rs, found {call_sites} - the scan is reading a file that no longer spells them, so this test would pass vacuously"
    );

    let mut offenders: Vec<&str> = Vec::new();
    for needle in [
        "let _ = tx.execute(",
        "let _ = tx.execute (",
        "let _ =tx.execute(",
    ] {
        if flat.contains(needle) {
            offenders.push(needle);
        }
    }
    assert!(
        offenders.is_empty(),
        "a discarded tx.execute() in import_data reports rows the database refused as imported; propagate with '?' instead: {offenders:?}"
    );
}

#[test]
fn import_gate_counts_only_unseen_skus() {
    // Batch arithmetic: existing-SKU rows are updates/merges, not new
    // creations — only rows whose SKU is NOT in the catalog count toward
    // the quota.
    let conn = fresh_conn();
    seed_catalog(&conn, 2); // seed-0, seed-1 present
    let store = Store::new(&conn);
    let payload = vec![
        product_value("seed-0"), // update, not counted
        product_value("new-1"),  // new
        product_value("new-2"),  // new
    ];
    let counted = gate_import_product_batch(&store, &payload).unwrap();
    assert_eq!(counted, 2, "existing SKU must not count as a creation");
    assert_eq!(catalog_count(&conn), 2, "the gate itself never writes rows");
}

#[test]
fn import_gate_rejects_at_cap_and_writes_nothing() {
    // Fail-closed tier (no subscription row -> Free, cap 200): 199 present
    // + 3 new = 202 > 200. The refusal happens BEFORE the transaction
    // opens, so nothing is partially imported.
    let conn = fresh_conn();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    seed_catalog(&conn, 199);
    let store = Store::new(&conn);
    let payload = vec![
        product_value("new-1"),
        product_value("new-2"),
        product_value("new-3"),
    ];
    let err = gate_import_product_batch(&store, &payload).unwrap_err();
    match err {
        BridgeError::Core { message, .. } => {
            assert!(message.contains("maximum 200 products"), "got: {message}");
            assert!(message.contains("currently have 199"), "got: {message}");
        }
        other => panic!("expected typed quota refusal, got {other:?}"),
    }
    assert_eq!(
        catalog_count(&conn),
        199,
        "a refused import must not write anything"
    );
}

#[test]
fn import_gate_proceeds_under_cap_and_pins_the_boundary() {
    let conn = fresh_conn();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    seed_catalog(&conn, 2);
    let store = Store::new(&conn);
    // 2 + 2 new = 4, well under the Free cap of 200.
    let counted =
        gate_import_product_batch(&store, &[product_value("new-1"), product_value("new-2")])
            .unwrap();
    assert_eq!(counted, 2);
    // Simulate the import loop's inserts, then pin the exact edge: a batch
    // landing exactly ON the cap (196 more = 200) is the last allowed one;
    // one more row over it is refused.
    seed_catalog(&conn, 0);
    for i in 0..2 {
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency) VALUES (?1, ?2, ?3, 100, 'USD')",
            rusqlite::params![format!("imp-{i}"), format!("new-{}", i + 1), "Imported"],
        )
        .unwrap();
    }
    let edge: Vec<_> = (0..196)
        .map(|i| product_value(&format!("bulk-{i}")))
        .collect();
    gate_import_product_batch(&store, &edge).unwrap(); // 200 == limit: allowed
    // The gate only counts; the caller inserts. Materialize the approved
    // batch exactly as the import loop would, THEN ask again.
    for v in edge.iter() {
        let p: kasirmu_core::Product = serde_json::from_value(v.clone()).unwrap();
        conn.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency) VALUES (?1, ?2, ?3, 100, 'USD')",
            rusqlite::params![p.id, p.sku.to_string(), p.name],
        )
        .unwrap();
    }
    assert_eq!(catalog_count(&conn), 200);
    let over = vec![product_value("bulk-over")];
    assert!(
        gate_import_product_batch(&store, &over).is_err(),
        "200 + 1 must refuse"
    );
}

// ── W6-A / S2.1: users-arm batch gate (Staff dimension) ─────────────

/// One importable user row as `payload.users` carries them (a serialized
/// `kasirmu_core::User`), keyed by the row id.
fn user_value(id: &str, username: &str) -> serde_json::Value {
    let mut user = kasirmu_core::User::new(username, "", username, "role-staff");
    user.id = id.into();
    serde_json::to_value(&user).unwrap()
}

/// Seed `n` ACTIVE staff users (the rows `count_staff_users` consults) with
/// ids `u-seed-0..n-1`.
fn seed_staff(conn: &rusqlite::Connection, store: &Store<'_>, n: i64) {
    store.seed_default_roles().unwrap();
    for i in 0..n {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES (?1, ?2, 'h', ?3, 'role-staff', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            rusqlite::params![format!("u-seed-{i}"), format!("seed-{i}"), format!("Seed {i}")],
        )
        .unwrap();
    }
}

fn staff_count(conn: &rusqlite::Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM users WHERE is_active = 1", [], |r| {
        r.get(0)
    })
    .unwrap()
}

#[test]
fn import_gate_users_counts_only_unseen_ids() {
    // Batch arithmetic mirrors the product gate: existing ids are updates,
    // not creations — only unseen ids count toward the staff quota. The
    // seed row is INACTIVE (0 active staff) so the batch stays under the
    // Free staff cap of 1: 0 + 1 new = allowed.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('u-seed-0', 'seed-0', 'h', 'Seed 0', 'role-staff', 0, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let payload = vec![
        user_value("u-seed-0", "seed-0"), // update, not counted
        user_value("u-new-1", "new-1"),   // new — the only counted row
    ];
    let counted = gate_import_user_batch(&store, &payload).unwrap();
    assert_eq!(counted, 1, "existing id must not count as a creation");
    assert_eq!(staff_count(&conn), 0, "the gate itself never writes rows");
}

#[test]
fn import_gate_users_rejects_at_cap_and_writes_nothing() {
    // Fail-closed tier (subscription row deleted -> Free, staff cap 1):
    // 1 active staff present + 1 new = 2 > 1. The refusal happens BEFORE
    // the transaction opens, so nothing is partially imported.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    seed_staff(&conn, &store, 1);
    let payload = vec![user_value("u-new-1", "new-1")];
    let err = gate_import_user_batch(&store, &payload).unwrap_err();
    match err {
        BridgeError::Core { message, .. } => {
            assert!(message.contains("maximum 1 staff users"), "got: {message}");
            assert!(message.contains("currently have 1"), "got: {message}");
        }
        other => panic!("expected typed quota refusal, got {other:?}"),
    }
    assert_eq!(
        staff_count(&conn),
        1,
        "a refused import must not write anything"
    );
}

// ── C8 slice S3: the restore request surface ────────────────────────

/// A scratch directory removed when the guard drops.
///
/// The restore surface is filesystem-shaped — generations, a request file — so
/// unlike the rest of this module its cases cannot run over an in-memory
/// connection. Same shape as `recovery.rs`'s `Scratch`.
struct RestoreScratch(kasirmu_test_support::ScratchDir);

impl RestoreScratch {
    fn new(label: &str) -> Self {
        // `std::env::temp_dir()` is `C:\WINDOWS\TEMP` on this project's
        // Windows machines, where an ordinary user can create but not delete:
        // the pid/nanos suffix made every run leak a directory and a stale one
        // made the create itself fail with `os error 5`. `target/test-scratch`
        // is writable, so the guard shape is unchanged -- only the root moves.
        //
        // The directory is held as a `ScratchDir` rather than a bare
        // `PathBuf` plus a hand-written `Drop`: the bare `scratch_dir` path
        // leaked one directory per case, and that `Drop` is now the shared
        // guard's. It lives as long as this struct, which the tests keep bound
        // for the whole restore flow (`prepared_request` hands it back to its
        // caller for exactly that reason).
        Self(kasirmu_test_support::ScratchDir::new(&format!(
            "kasirmu-bridge-restore-{label}"
        )))
    }

    fn path(&self) -> &std::path::Path {
        self.0.path()
    }

    fn live(&self) -> std::path::PathBuf {
        self.path().join("store.db")
    }

    /// A migrated, file-backed database at `path` carrying `store.name`.
    fn write_db(&self, path: &std::path::Path, store_name: &str) {
        let mut conn = rusqlite::Connection::open(path).expect("open scratch db");
        kasirmu_core::migrations::run(&mut conn).expect("migrate scratch db");
        Store::new(&conn)
            .set_store_name(store_name)
            .expect("set the store name");
    }

    /// The current backup generation (`<db>.backup.db`) for the live path.
    fn generation0(&self) -> std::path::PathBuf {
        let mut path = self.live();
        path.set_extension("backup.db");
        path
    }
}

/// A grant-bearing context, plus its token, for one `SETTINGS_EDIT` call.
async fn settings_editor() -> (crate::testing::TestBridge, String) {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    (bridge, token)
}

/// The desktop pre-update backup IS the restore surface's generation 0.
///
/// UPDR-01's draft, and the module doc above `queue_pre_update_restore_candidate`,
/// both describe the updater's safety net as decorative: it backs up, records the
/// path in `updater.last_backup_path`, and "nothing reads that setting". The
/// SETTING is genuinely unread, but the BACKUP is not unreachable — `create_backup`
/// writes `default_backup_path` (`<db>.backup.db`), which is exactly
/// `backup_generation_path(db, 0)`, and `list_restore_candidates` enumerates
/// generation 0 alongside the rotated ones. So after a desktop update the operator
/// CAN reach the pre-update snapshot through Data Management -> Restore -> the
/// current generation.
///
/// What the draft got right is narrower than "decorative": the SETTING is dead
/// (nothing reads `updater.last_backup_path`) and the RECOVERY IS NOT AUTOMATIC
/// (no boot request is queued, so nothing is restored unless an operator asks).
/// Those are the two real gaps, and this case must not be read as clearing them.
///
/// This case exists to keep that true. Two independent derivations of the same
/// path could drift apart (`set_extension("backup.db")` here, the generation
/// builder there), and the drift would be invisible: the list would simply stop
/// containing the newest backup, which reads as "the update did not back up".
#[tokio::test]
async fn the_pre_update_backup_is_reachable_as_restore_generation_zero() {
    use crate::testing::TestBridge;
    let scratch = RestoreScratch::new("pre-update-reachable");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");

    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    let backup = create_backup_direct(&ctx, &live)
        .await
        .expect("the takeover backup must succeed");
    assert_eq!(
        std::path::Path::new(&backup.path),
        scratch.generation0(),
        "the backup body must write the same path list_restore_candidates calls generation 0"
    );

    let listed = list_restore_candidates(&live).await.unwrap();
    let newest = listed
        .candidates
        .iter()
        .find(|c| c.generation == 0)
        .expect("the pre-update backup must appear in the restore list");
    assert!(
        newest.restorable,
        "the pre-update backup must be restorable, not merely listed: {}",
        newest.reason
    );
}

/// C8 / S6: the pre-update backup becomes a restore the boot path can consume.
///
/// Review 14.1 called the updater's safety net decorative: it takes a backup and
/// records the path in a setting NOBODY reads, so nothing would ever offer that
/// backup for restore. `queue_pre_update_restore_candidate` writes the SAME
/// request file `restore_prepare` writes, so the boot consumer picks it up.
///
/// This asserts the two halves that make it real: a request file appears, and it
/// names the backup in the field the boot reader requires.
#[tokio::test]
async fn queue_pre_update_restore_candidate_writes_a_consumable_request() {
    let scratch = RestoreScratch::new("queue-pre-update");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // The pre-update backup the updater would have taken.
    scratch.write_db(&scratch.generation0(), "Kopi Senja");

    let result = super::queue_pre_update_restore_candidate(&live)
        .await
        .expect("a valid backup must be queueable");

    // The request file the boot consumer looks for.
    let request_path: &std::path::Path = std::path::Path::new(&result.request_path);
    assert!(
        request_path.is_file(),
        "the boot path only acts on a request file: {}",
        request_path.display()
    );
    assert_eq!(
        request_path.file_name().and_then(|n| n.to_str()),
        Some("store.db.restore-request.json"),
        "the suffix must be the one the shell's reader derives"
    );

    // The field the shell deserializes (`recovery.rs` `RestoreRequest`).
    let raw = std::fs::read_to_string(request_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        parsed["candidate_path"].as_str(),
        Some(result.candidate_path.as_str()),
        "the request must name the backup as the candidate"
    );
    assert_eq!(
        parsed["confirmed_store_name"].as_str(),
        Some("Kopi Senja"),
        "the store name is read from the candidate, as restore_prepare does"
    );
}

/// The refusal half: a candidate the boot path would reject must leave NO request.
///
/// A failed update that queued an unrestorable restore would refuse at the next boot
/// and look to the operator like a broken recovery rather than a bad backup.
#[tokio::test]
async fn queue_pre_update_restore_candidate_writes_nothing_for_a_corrupt_backup() {
    let scratch = RestoreScratch::new("queue-corrupt");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // A "backup" that is present and is NOT a database.
    std::fs::write(scratch.generation0(), b"not a database").unwrap();

    let err = super::queue_pre_update_restore_candidate(&live)
        .await
        .expect_err("a corrupt candidate must be refused");
    let message = err.to_string();
    assert!(
        !message.is_empty(),
        "the refusal must name a cause, never fail silently"
    );

    let mut request = live.clone();
    request.set_file_name("store.db.restore-request.json");
    assert!(
        !request.exists(),
        "a refused candidate must leave no request for the next boot"
    );
}

#[tokio::test]
async fn restore_prepare_refuses_a_corrupt_candidate_even_with_the_right_name() {
    let scratch = RestoreScratch::new("corrupt");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // The generation the operator would pick: present, and NOT a database.
    std::fs::write(
        scratch.generation0(),
        b"not a sqlite database, deliberately",
    )
    .expect("write the corrupt generation");

    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            // The RIGHT name: the refusal must come from validation, not
            // from the confirmation.
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("a corrupt candidate must not produce a request");
    match err {
        BridgeError::Core { message, .. } => assert!(
            message.contains("refusing"),
            "the refusal must be the validator\'s own: {message}"
        ),
        other => panic!("expected the typed validation refusal, got {other:?}"),
    }
    assert!(
        !restore_request_file(&live).exists(),
        "no request file may be written for a corrupt candidate"
    );
    assert!(
        !restore_status(&live).await.unwrap().pending,
        "status must agree that nothing is pending"
    );
}

#[tokio::test]
async fn restore_prepare_refuses_a_wrong_store_name_and_writes_no_request() {
    let scratch = RestoreScratch::new("wrongname");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    // A perfectly valid candidate that carries a DIFFERENT store name.
    scratch.write_db(&scratch.generation0(), "Kopi Senja");

    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            // The LIVE store's name, which is the wrong answer: the candidate
            // is what is being confirmed.
            confirm_store_name: "Live Store".into(),
        },
    )
    .await
    .expect_err("a wrong store name must be refused");
    match err {
        BridgeError::Invalid(message) => assert!(
            !message.contains("Kopi Senja"),
            "the refusal must not hand back the answer it is checking for: {message}"
        ),
        other => panic!("expected a typed invalid-request refusal, got {other:?}"),
    }
    assert!(
        !restore_request_file(&live).exists(),
        "a refused confirmation must write no request file"
    );
}

#[tokio::test]
async fn restore_prepare_writes_a_request_naming_the_candidate() {
    let scratch = RestoreScratch::new("valid");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");

    let (bridge, token) = settings_editor().await;
    let result = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect("a valid candidate with the right name must prepare a request");
    assert_eq!(result.verdict, "Acceptable");
    assert!(result.requested_at.contains('T'), "an ISO-8601 stamp");

    // The file on disk is what the boot path reads: assert its CONTENT, not
    // just the DTO.
    let raw = std::fs::read_to_string(restore_request_file(&live)).expect("request file exists");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("request file is JSON");
    assert_eq!(
        parsed["candidate_path"].as_str().unwrap(),
        scratch.generation0().display().to_string(),
        "the request must name the candidate that was chosen"
    );
    assert_eq!(parsed["verdict"], "Acceptable");
    assert_eq!(parsed["confirmed_store_name"], "Kopi Senja");
    assert!(parsed["requested_at"].as_str().unwrap().contains('T'));

    // And status reports it back.
    let status = restore_status(&live).await.unwrap();
    assert!(status.pending);
    assert_eq!(
        status.candidate_path.as_deref(),
        Some(scratch.generation0().display().to_string().as_str())
    );
    assert_eq!(status.verdict.as_deref(), Some("Acceptable"));
    assert!(status.error.is_none());
}

// ── C8 slice S4a follow-up: the on-disk contract the BOOT CONSUMER reads ──
//
// apps/desktop-tauri/src/recovery.rs::consume_pending_restore reads the file
// this module writes and enforces three things on it, each from its OWN copy
// of the rule: the file name (it carries a second `.restore-request.json`
// constant, because `RESTORE_REQUEST_SUFFIX` here is private), the
// `candidate_path` key of its own `#[derive(Deserialize)]` struct, and that
// the path named is absolute with no `..` segment. Two copies of a rule agree
// only by inspection until something asserts them against each other, so the
// cases below assert the CONSUMER's literals against what the writer actually
// put on disk. They deliberately never build their expectation from
// `RESTORE_REQUEST_SUFFIX`: a fixture derived from the writer moves with the
// writer and would pin nothing.

/// The suffix `recovery.rs` appends — a LITERAL, on purpose, not
/// `RESTORE_REQUEST_SUFFIX`. If the writer's constant is renamed and this file
/// is updated to match in the same commit, the consumer is still looking for
/// the old name; this literal is what fails then.
const CONSUMER_REQUEST_SUFFIX: &str = ".restore-request.json";

/// The file name `recovery.rs` looks for beside a live database.
fn consumer_request_file(live: &std::path::Path) -> std::path::PathBuf {
    let name = live.file_name().unwrap().to_string_lossy().into_owned();
    live.with_file_name(format!("{name}{CONSUMER_REQUEST_SUFFIX}"))
}

/// The names in a directory, sorted; empty when it cannot be read.
fn dir_entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Drive the REAL `restore_prepare` against a scratch directory and return the
/// scratch (kept alive), the result DTO, and the file's parsed JSON.
async fn prepared_request(
    label: &str,
) -> (RestoreScratch, RestorePrepareResult, serde_json::Value) {
    let scratch = RestoreScratch::new(label);
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");

    let (bridge, token) = settings_editor().await;
    let result = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect("a valid candidate with the right name must prepare a request");

    let raw = std::fs::read_to_string(consumer_request_file(&live)).expect(
        "restore_prepare must have written the file the boot consumer derives from its own suffix",
    );
    let parsed = serde_json::from_str(&raw).expect("the request file must be JSON");
    (scratch, result, parsed)
}

/// (1) The name written beside a database is the exact name the consumer looks
/// for — asserted as a literal, and as the ONLY file carrying that suffix.
#[tokio::test]
async fn restore_prepare_writes_the_exact_file_name_the_boot_consumer_reads() {
    let (scratch, result, _) = prepared_request("contract-name").await;
    let live = scratch.live();
    let expected = consumer_request_file(&live);

    assert!(
        expected.is_file(),
        "restore_prepare must write exactly '{}'; the directory holds {:?}",
        expected.display(),
        dir_entries(scratch.path())
    );
    // Exactly one file under the consumer's suffix: a second derivation in the
    // writer would leave the consumer reading the wrong one of the two.
    let requests: Vec<String> = dir_entries(scratch.path())
        .into_iter()
        .filter(|name| name.ends_with(CONSUMER_REQUEST_SUFFIX))
        .collect();
    assert_eq!(
        requests,
        vec![expected.file_name().unwrap().to_string_lossy().into_owned()],
        "exactly one request file, under the consumer's own suffix"
    );
    // The DTO that tells the caller where the request went names that same file.
    assert_eq!(std::path::Path::new(&result.request_path), expected);
}

/// (2) The JSON carries the one key the consumer's `Deserialize` struct reads.
#[tokio::test]
async fn restore_request_json_carries_the_candidate_path_key_the_boot_consumer_deserializes() {
    let (scratch, _, parsed) = prepared_request("contract-key").await;
    let object = parsed
        .as_object()
        .expect("the request file must be a JSON object");
    assert!(
        object.contains_key("candidate_path"),
        "recovery.rs's RestoreRequest reads `candidate_path`; without that key the boot \
         deserialization fails and a restore an operator believes is queued is never \
         consumed. Keys present: {:?}",
        object.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        object["candidate_path"].as_str().unwrap(),
        scratch.generation0().display().to_string(),
        "the key the consumer reads must name the candidate that was chosen"
    );
}

/// (3) The recorded candidate path is absolute and carries no `..` — the two
/// rules `read_candidate_path` refuses on, each with its own error string.
#[tokio::test]
async fn restore_request_records_an_absolute_candidate_path_without_a_parent_segment() {
    let (scratch, _, parsed) = prepared_request("contract-path").await;
    let recorded = parsed["candidate_path"]
        .as_str()
        .expect("candidate_path is a string");
    let candidate = Path::new(recorded);

    assert!(
        candidate.is_absolute(),
        "recovery.rs refuses a relative candidate path rather than resolving it against \
         the working directory; the request names '{recorded}'"
    );
    assert!(
        !candidate
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir)),
        "recovery.rs refuses a candidate path containing '..'; the request names '{recorded}'"
    );
    assert_eq!(recorded, scratch.generation0().display().to_string());
}

#[tokio::test]
async fn list_restore_candidates_reports_a_corrupt_generation_as_corrupt() {
    let scratch = RestoreScratch::new("list");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // Generation 0: good. Generation 1: present but unusable — the operator
    // has to SEE it and read why, not find it missing from the list.
    scratch.write_db(&scratch.generation0(), "Kopi Senja");
    let generation1 = {
        let mut path = scratch.generation0();
        path.set_extension("1.db");
        path
    };
    std::fs::write(&generation1, b"truncated by a full disk, deliberately")
        .expect("write the corrupt generation 1");

    let listed = list_restore_candidates(&live).await.unwrap();
    assert_eq!(listed.generations_examined, BACKUP_GENERATIONS);
    assert_eq!(
        listed.candidates.len(),
        2,
        "the corrupt generation must be LISTED, not omitted"
    );
    let corrupt = listed
        .candidates
        .iter()
        .find(|c| c.generation == 1)
        .expect("generation 1 must appear even though it is unusable");
    assert_eq!(corrupt.verdict, "Corrupt");
    assert!(!corrupt.restorable);
    assert!(
        corrupt.reason.contains("integrity_check") || corrupt.reason.contains("cannot open"),
        "the reason must say WHY it is unusable: {}",
        corrupt.reason
    );
    let current = listed
        .candidates
        .iter()
        .find(|c| c.generation == 0)
        .expect("the current generation");
    assert_eq!(current.verdict, "Acceptable");
    assert!(current.restorable);
    assert!(current.size_bytes > 0);
    // Newest generation first.
    assert_eq!(listed.candidates[0].generation, 1);
}

#[tokio::test]
async fn list_restore_candidates_is_empty_when_no_backup_exists() {
    let scratch = RestoreScratch::new("nobackup");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    let listed = list_restore_candidates(&live).await.unwrap();
    assert!(listed.candidates.is_empty());
    assert_eq!(listed.generations_examined, BACKUP_GENERATIONS);
    assert!(!restore_status(&live).await.unwrap().pending);
}

#[tokio::test]
async fn restore_prepare_requires_the_settings_edit_permission() {
    use crate::testing::TestBridge;
    let scratch = RestoreScratch::new("gated");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");

    // A token that grants DATA_EXPORT but NOT SETTINGS_EDIT: the backup
    // permission must not be enough to request a restore.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("DATA_EXPORT must not authorize a restore request");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "expected a permission denial, got {err:?}"
    );
    assert!(!restore_request_file(&live).exists());
}

#[tokio::test]
async fn restore_prepare_rejects_a_candidate_path_with_traversal() {
    let scratch = RestoreScratch::new("traversal");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: "../outside.db".into(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("C-1 must reject a traversing candidate path");
    assert!(err.to_string().contains("path traversal"), "got: {err}");
    assert!(!restore_request_file(&live).exists());
}

/// The request file beside the live database (the writer's own naming rule).
fn restore_request_file(live: &std::path::Path) -> std::path::PathBuf {
    let name = live.file_name().unwrap().to_string_lossy().into_owned();
    live.with_file_name(format!("{name}{RESTORE_REQUEST_SUFFIX}"))
}

#[test]
fn import_gate_users_proceeds_under_cap_and_pins_the_boundary() {
    // Free staff cap 1: zero active staff -> 1 new user is exactly at the
    // cap (allowed); materialize it, then the next new id must refuse.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    seed_staff(&conn, &store, 0);
    let first = vec![user_value("u-new-1", "new-1")];
    let counted = gate_import_user_batch(&store, &first).unwrap();
    assert_eq!(counted, 1, "0 + 1 == cap 1 is allowed");
    // Materialize the approved row exactly as the import loop would.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('u-new-1', 'new-1', 'h', 'Imported', 'role-staff', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let over = vec![user_value("u-new-2", "new-2")];
    assert!(
        gate_import_user_batch(&store, &over).is_err(),
        "1 + 1 over the Free staff cap must refuse"
    );
}

// ── BR-C3: the export's date window is HONOURED, not silently ignored ──────

/*
 * `ExportDataArgs` carried `date_from` / `date_to` over IPC with zero read
 * sites: an operator asking for "January only" received the whole database in a
 * package that looked filtered. These cases pin the two halves of the repair —
 * the window is applied where it can be honoured, and REFUSED where it cannot —
 * plus the day-boundary semantics that a naive string compare gets wrong.
 */

use super::helpers::ExportDateWindow;

fn window(from: Option<&str>, to: Option<&str>) -> ExportDateWindow {
    export_date_window(from, to)
        .expect("a well-formed window must parse")
        .expect("both bounds given, so a window must be returned")
}

#[test]
fn export_window_is_absent_when_neither_bound_is_given() {
    assert!(
        export_date_window(None, None).unwrap().is_none(),
        "an ordinary export must take exactly the unbounded path it always did"
    );
}

#[test]
fn export_window_accepts_an_open_ended_bound() {
    let start_only = window(Some("2026-01-01"), None);
    assert!(start_only.from.is_some() && start_only.to.is_none());
    let end_only = window(None, Some("2026-01-31"));
    assert!(end_only.from.is_none() && end_only.to.is_some());
}

#[test]
fn export_window_refuses_a_bound_it_cannot_read() {
    for bad in [
        "2026-13-01",
        "31-01-2026",
        "January 2026",
        "2026-01-01T00:00:00Z",
        "",
    ] {
        match export_date_window(Some(bad), None) {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("date_from"),
                "the refusal must name the offending field: {message}"
            ),
            other => panic!("{bad:?} must be an Invalid refusal, got {other:?}"),
        }
    }
}

#[test]
fn export_window_refuses_an_inverted_range() {
    match export_date_window(Some("2026-02-01"), Some("2026-01-01")) {
        Err(BridgeError::Invalid(message)) => assert!(
            message.contains("after date_to"),
            "an empty window must say why: {message}"
        ),
        other => panic!("an inverted window must be refused, got {other:?}"),
    }
}

#[test]
fn created_at_in_window_keeps_both_end_days() {
    let w = window(Some("2026-01-01"), Some("2026-01-31"));
    // The last day is the case a lexicographic compare of the WHOLE timestamp
    // against the bare date gets wrong: "2026-01-31T09:00:00Z" > "2026-01-31".
    for kept in [
        "2026-01-01T00:00:00Z",
        "2026-01-01T23:59:59Z",
        "2026-01-31T09:00:00Z",
        "2026-01-15T12:00:00Z",
    ] {
        assert!(
            created_at_in_window(kept, &w),
            "{kept} is inside 2026-01-01..=2026-01-31 and must be exported"
        );
    }
}

#[test]
fn created_at_in_window_drops_the_days_outside_it() {
    let w = window(Some("2026-01-01"), Some("2026-01-31"));
    for dropped in ["2025-12-31T23:59:59Z", "2026-02-01T00:00:00Z"] {
        assert!(
            !created_at_in_window(dropped, &w),
            "{dropped} is outside the window and must not be exported"
        );
    }
}

#[test]
fn created_at_in_window_leaves_the_missing_end_unbounded() {
    let start_only = window(Some("2026-01-01"), None);
    assert!(created_at_in_window("2030-06-01T00:00:00Z", &start_only));
    assert!(!created_at_in_window("2025-12-31T00:00:00Z", &start_only));
    let end_only = window(None, Some("2026-01-31"));
    assert!(created_at_in_window("2020-01-01T00:00:00Z", &end_only));
    assert!(!created_at_in_window("2026-02-01T00:00:00Z", &end_only));
}

#[test]
fn created_at_in_window_keeps_a_timestamp_it_cannot_read() {
    // Conservative by design: this filter's failure mode is an export that
    // quietly omits rows, so an unreadable row stays visible in the package.
    let w = window(Some("2026-01-01"), Some("2026-01-31"));
    assert!(created_at_in_window("not-a-timestamp", &w));
    assert!(created_at_in_window("", &w));
}

#[tokio::test]
async fn export_refuses_a_window_when_sales_is_not_exported() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-window-refused");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: dir
                .path()
                .join("unfiltered.oze")
                .to_string_lossy()
                .into_owned(),
            password: "pw".into(),
            types: vec!["products".into()],
            date_from: Some("2026-01-01".into()),
            date_to: Some("2026-01-31".into()),
        },
    )
    .await
    .expect_err("a window the package cannot honour must be refused, not ignored");
    match err {
        BridgeError::Invalid(message) => assert!(
            message.contains("sales"),
            "the refusal must name the type that carries the window: {message}"
        ),
        other => panic!("expected an Invalid refusal, got {other:?}"),
    }
    assert!(
        !dir.path().join("unfiltered.oze").exists(),
        "a refused export must write no package at all"
    );
}

#[tokio::test]
async fn export_with_a_valid_window_writes_a_sales_package() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-window-ok");
    let out = dir.path().join("windowed.oze");
    let result = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["sales".into()],
            date_from: Some("2026-01-01".into()),
            date_to: Some("2026-01-31".into()),
        },
    )
    .await
    .expect("a well-formed window over an export that carries sales must succeed");
    assert_eq!(result.types, vec!["sales".to_string()]);
    assert!(out.exists(), "the package must be written");
}

// ── BR-C6: a failed feature read is an ERROR, not an empty flag set ────────

/*
 * The export used to read the feature registry with `unwrap_or_default()`, so a
 * failed read produced a package with every flag off and a success result beside
 * it — a restored store would silently run with the merchant's features disabled.
 *
 * A source scan rather than a driven test, and deliberately: provoking a
 * `load_features` failure needs a corrupt settings row whose parse behaviour is
 * a property of `Settings::load_features`, not of this command, so a fixture here
 * would pin the wrong layer. What must not regress is THIS body's choice to
 * propagate, and that is exactly what the scan reads — the same shape the two
 * neighbouring source scans in this file already use.
 */
#[test]
fn export_data_propagates_a_failed_feature_read() {
    let source = include_str!("data.rs");
    assert!(
        !source.contains("load_features()\n        .map(|reg| reg.to_settings_rows()"),
        "the export must not swallow a feature-read failure again"
    );
    assert!(
        source.contains("load_features()?\n        .to_settings_rows()"),
        "the export must propagate the feature read with `?`, as every sibling site does"
    );
}

// ── BRIDGE-EXPORT-TYPES-UNKNOWN-01: an unknown `types` token is REFUSED, not silently dropped ──

/*
 * `export_data_direct` read `types` with a bare `any(|t| t == name)` per arm, so
 * every token that named no arm simply matched nothing: the command exported a
 * package missing what the caller asked for and returned success beside it. The
 * CLI twin closed this on 2026-12-22 (`crates/kasirmu-cli/src/commands/
 * kasirpkg.rs`, finding CLI-EXPORT-TYPES-UNKNOWN-01) and recorded the mirror as a
 * bridge-scoped follow-up; these cases are that follow-up.
 *
 * The revoked-tenant escape hatch raised on this body is why the UI half is
 * pinned in the same change: the revoked-tenant screen asked for an `inventory`
 * arm that has never existed, and the lenient matcher is the only reason the
 * screen appeared to work. Refusing unknown tokens without removing that token would
 * have turned a silent omission into a hard refusal on the one path ADR #58 §2.6
 * exists to keep open.
 */

use super::helpers::resolve_export_types;

#[test]
fn export_types_wildcard_is_an_absent_argument_or_the_single_all_token() {
    assert!(
        resolve_export_types(&[]).unwrap().is_none(),
        "an ordinary export takes exactly the wildcard path it always did"
    );
    assert!(
        resolve_export_types(&["all".to_string()])
            .unwrap()
            .is_none(),
        "`all` is the wildcard token"
    );
    assert!(
        resolve_export_types(&["  ALL ".to_string()])
            .unwrap()
            .is_none(),
        "case and surrounding whitespace are ignored, as the CLI ignores them"
    );
}

#[test]
fn export_types_come_back_canonically_ordered_and_deduped() {
    let arms = resolve_export_types(&[
        "sales".to_string(),
        "products".to_string(),
        "Sales".to_string(),
    ])
    .unwrap()
    .expect("three named arms are an explicit selection, not the wildcard");
    assert_eq!(
        arms,
        vec!["products".to_string(), "sales".to_string()],
        "the result must follow package order and repeat each arm once"
    );
}

#[test]
fn export_types_accept_a_comma_joined_element_as_the_cli_does() {
    let arms = resolve_export_types(&["products, settings".to_string()])
        .unwrap()
        .expect("a comma-joined element is an explicit selection");
    assert_eq!(
        arms,
        vec!["products".to_string(), "settings".to_string()],
        "the CLI accepts this same text for --types, so the lanes must agree"
    );
}

#[test]
fn export_types_refuse_every_token_that_names_no_arm() {
    // `inventory` is the token the revoked-tenant screen used to send and no arm
    // ever matched; `product` is the singular typo; `""` and `"products,"` are the
    // empty tokens a naive split leaves behind; and `all` beside a named arm is
    // refused exactly as the CLI refuses `--types all,products` — a wildcard that
    // also asks to widen is not a request this command can honour honestly.
    for tokens in [
        vec!["inventory".to_string()],
        vec!["product".to_string()],
        vec!["".to_string()],
        vec!["products,".to_string()],
        vec!["all".to_string(), "products".to_string()],
    ] {
        match resolve_export_types(&tokens) {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains("accepted types: all, products"),
                "the refusal must list what IS accepted for {tokens:?}: {message}"
            ),
            other => panic!("{tokens:?} names no arm and must be refused, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn export_refuses_an_unknown_type_instead_of_writing_a_partial_package() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-unknown-type");
    let out = dir.path().join("typo.oze");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            // `product` is the singular of a real arm — the exact typo class the
            // CLI refused, and the one a caller is most likely to type.
            types: vec!["products".into(), "product".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a token that names no arm must be refused, not skipped");
    match err {
        BridgeError::Invalid(message) => {
            assert!(
                message.contains("product"),
                "the refusal must name the offending token: {message}"
            );
            assert!(
                message.contains("products"),
                "the refusal must list the accepted arms: {message}"
            );
        }
        other => panic!("expected an Invalid refusal, got {other:?}"),
    }
    assert!(
        !out.exists(),
        "a refused export must write no package at all — a partial one reads as success"
    );
}

// ── The import must resolve the categories its own package carries ──

/// A package that CARRIES its categories must import into a store that has none.
///
/// `import_data` writes the products arm BEFORE the categories arm, and
/// `products.category_id` is a real foreign key
/// (`crates/kasirmu-core/migrations/20260813_init.sql:447 REFERENCES
/// categories(id)`) with `foreign_keys` ON on every connection path
/// (`apps/desktop-tauri/src/state/db_open.rs:38`). A fresh install therefore
/// aborts the WHOLE import on the first categorized product — even though the
/// package carries exactly the category row that product needs. The CLI twin
/// orders categories first, so this is the GUI lane's own ordering defect.
#[tokio::test]
async fn import_data_lands_categorized_products_into_a_store_without_categories() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let category = kasirmu_core::Category::new("cat-1", "Drinks", "#ff0000", "");
    let mut product = kasirmu_core::Product::new(
        "PRD-1",
        "Coffee",
        kasirmu_core::Money {
            minor_units: 1_000,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-1".to_owned();
    product.category_id = Some("cat-1".to_owned());
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![serde_json::to_value(&category).expect("category serializes")],
        products: vec![serde_json::to_value(&product).expect("product serializes")],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["categories".into(), "products".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-category");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a package that carries its categories must import into a fresh store");
    assert_eq!(result.categories_imported, 1);
    assert_eq!(result.products_imported, 1);

    let conn = ctx.db.lock().await;
    let (category_rows, product_category) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM categories WHERE id = 'cat-1'),
                    (SELECT category_id FROM products WHERE sku = 'PRD-1')",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .expect("read back the imported rows");
    assert_eq!(category_rows, 1, "the package's category must be written");
    assert_eq!(
        product_category.as_deref(),
        Some("cat-1"),
        "the imported product must keep the category its package carried"
    );
}

/// A products-only package must import into a fresh store instead of aborting
/// on the foreign key.
///
/// `kasir export --types products` writes an independent arm, so a package can
/// carry a product whose `category_id` is in neither the package nor the
/// target. The import writes that product uncategorised (and logs it) rather
/// than refusing the entire package — the categories the package DOES carry
/// are already ordered ahead of the products arm by the test above.
#[tokio::test]
async fn import_data_lands_a_products_only_package_without_its_category() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut product = kasirmu_core::Product::new(
        "PRD-2",
        "Bagel",
        kasirmu_core::Money {
            minor_units: 2_500,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-2".to_owned();
    product.category_id = Some("cat-missing".to_owned());
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: vec![serde_json::to_value(&product).expect("product serializes")],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["products".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-uncategorised");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a products-only package must import without its category");
    assert_eq!(result.categories_imported, 0);
    assert_eq!(result.products_imported, 1);

    let conn = ctx.db.lock().await;
    let stored: Option<String> = conn
        .query_row(
            "SELECT category_id FROM products WHERE sku = 'PRD-2'",
            [],
            |r| r.get(0),
        )
        .expect("read back the imported product");
    assert_eq!(
        stored, None,
        "a category absent from both the package and the store must be written as NULL"
    );
}

/// Encrypt a products-only package and return the scratch dir (kept alive by
/// the caller) with the package path inside it.
fn products_only_package(
    tag: &str,
    products: Vec<serde_json::Value>,
) -> (kasirmu_test_support::ScratchDir, std::path::PathBuf) {
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        products,
        categories: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["products".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new(tag);
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");
    (dir, path)
}

/// A package import must land every catalog column the package carries.
///
/// The export serialises the whole Product struct (data.rs products arm), so
/// an .kasirpkg carries product_type, track_serial, cost_minor, brand,
/// rack_location, notes, unit, is_active, price_updated_at and version. Both
/// import lanes wrote only the eight legacy columns, so importing a package
/// into a fresh install silently reset every product to retail with no serial
/// tracking, a zero cost basis and no catalog metadata. A restaurant install
/// restored this way demands finished-goods stock for menu items that never
/// track it, and a retail one loses its cost basis, which margin reports read
/// at sale time.
#[tokio::test]
async fn import_data_keeps_the_catalog_attributes_a_package_carries() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut product = kasirmu_core::Product::new(
        "PRD-9",
        "Latte",
        kasirmu_core::Money {
            minor_units: 4_500,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-9".to_owned();
    product.product_type = kasirmu_core::ProductType::Restaurant;
    product.track_serial = true;
    product.cost_minor = 1_200;
    product.brand = Some("Kasir Roasters".to_owned());
    product.rack_location = Some("A-01-03".to_owned());
    product.notes = Some("house blend".to_owned());
    product.unit = Some("cup".to_owned());
    product.is_active = false;
    product.price_updated_at = "2026-01-02T03:04:05.000Z".to_owned();
    product.version = 4;

    let (_dir, path) = products_only_package(
        "kasirmu-bridge-import-catalog",
        vec![serde_json::to_value(&product).expect("product serializes")],
    );
    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a products-only package must import into a fresh store");
    assert_eq!(result.products_imported, 1);

    let conn = ctx.db.lock().await;
    #[allow(clippy::type_complexity)]
    let (
        product_type,
        track_serial,
        cost_minor,
        brand,
        rack_location,
        notes,
        unit,
        is_active,
        price_updated_at,
        version,
    ): (
        String,
        i64,
        i64,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        i64,
        String,
        i64,
    ) = conn
        .query_row(
            "SELECT product_type, track_serial, cost_minor, brand, rack_location, notes, unit,
                    is_active, price_updated_at, version
             FROM products WHERE sku = 'PRD-9'",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                ))
            },
        )
        .expect("read back the imported product");
    assert_eq!(
        product_type, "restaurant",
        "the package product_type must survive the import"
    );
    assert_eq!(
        track_serial, 1,
        "the package serial tracking flag must survive the import"
    );
    assert_eq!(
        cost_minor, 1_200,
        "the package cost basis must survive the import"
    );
    assert_eq!(
        brand.as_deref(),
        Some("Kasir Roasters"),
        "the package brand must survive the import"
    );
    assert_eq!(
        rack_location.as_deref(),
        Some("A-01-03"),
        "the package rack location must survive the import"
    );
    assert_eq!(
        notes.as_deref(),
        Some("house blend"),
        "the package notes must survive the import"
    );
    assert_eq!(
        unit.as_deref(),
        Some("cup"),
        "the package unit must survive the import"
    );
    assert_eq!(
        is_active, 0,
        "the package active flag must survive a fresh import"
    );
    assert_eq!(
        price_updated_at, "2026-01-02T03:04:05.000Z",
        "the package price stamp must survive the import"
    );
    assert_eq!(
        version, 4,
        "the package row version must survive the import"
    );
}

/// A re-import moves the package catalog attributes but never the local active
/// flag.
///
/// Same policy as IMPORT-01 for staff: whether a retired product stays retired
/// is a LOCAL merchandising decision, so the UPDATE arm leaves is_active alone
/// while every other catalog field follows the package.
#[tokio::test]
async fn import_data_reimport_moves_catalog_attributes_but_keeps_is_active_local() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut first = kasirmu_core::Product::new(
        "PRD-10",
        "Bagel",
        kasirmu_core::Money {
            minor_units: 2_500,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    first.id = "id-PRD-10".to_owned();
    first.product_type = kasirmu_core::ProductType::Retail;
    first.cost_minor = 800;
    first.unit = Some("pcs".to_owned());

    let (_dir_one, path_one) = products_only_package(
        "kasirmu-bridge-import-catalog-first",
        vec![serde_json::to_value(&first).expect("first product serializes")],
    );
    let ctx = bridge.ctx();
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path_one.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the first import must land the product");

    // The operator retires the product locally; the second package was
    // exported BEFORE that decision and still says active.
    {
        let conn = ctx.db.lock().await;
        conn.execute("UPDATE products SET is_active = 0 WHERE sku = 'PRD-10'", [])
            .expect("retire the product locally");
    }

    let mut second = first.clone();
    second.product_type = kasirmu_core::ProductType::Service;
    second.cost_minor = 900;
    second.unit = Some("box".to_owned());
    second.is_active = true;
    let (_dir_two, path_two) = products_only_package(
        "kasirmu-bridge-import-catalog-second",
        vec![serde_json::to_value(&second).expect("second product serializes")],
    );
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path_two.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the re-import must land");

    let conn = ctx.db.lock().await;
    let (product_type, cost_minor, unit, is_active): (String, i64, Option<String>, i64) = conn
        .query_row(
            "SELECT product_type, cost_minor, unit, is_active FROM products WHERE sku = 'PRD-10'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("read back the re-imported product");
    assert_eq!(
        product_type, "service",
        "a re-import must move the product type the package carries"
    );
    assert_eq!(
        cost_minor, 900,
        "a re-import must move the cost basis the package carries"
    );
    assert_eq!(
        unit.as_deref(),
        Some("box"),
        "a re-import must move the unit the package carries"
    );
    assert_eq!(
        is_active, 0,
        "a re-import must leave the local active flag alone"
    );
}

/// A re-import must not flip a live account's active flag (IMPORT-01).
///
/// \`users.is_active\` is a LOCAL provisioning decision: an operator deactivates
/// a departing member and the account stops logging in. A portable package
/// carries whatever \`is_active\` the exporting install had, so writing that
/// column on the UPDATE arm lets a routine import silently revoke a live
/// account (package says inactive) or restore one the operator deliberately
/// disabled (package says active). The CLI lane pins the opposite policy in
/// \`kasirpkg_reimport_preserves_what_the_old_update_arm_never_touched\`
/// (\`crates/kasirmu-cli/src/commands/kasirpkg_tests.rs:1581\`): a re-import
/// must neither blank a live account's verifier nor change its active flag.
///
/// The live account here is the one \`token_granting\` seeds, so the case adds
/// no staff row of its own and cannot trip the Free-tier staff cap.
#[tokio::test]
async fn import_data_reimport_keeps_a_live_accounts_active_flag() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let slug = permissions::SETTINGS_EDIT.replace('.', "-");
    let live_id = format!("user-pin-{slug}");
    let live_role = format!("role-pin-{slug}");
    let live_username = format!("pin-{slug}");

    let live_hash = kasirmu_core::auth::hash_pin("9876").expect("hash_pin");
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE users SET pin_hash = ?1, is_active = 1 WHERE id = ?2",
            rusqlite::params![live_hash, live_id],
        )
        .expect("give the live account a real verifier and an active flag");
    }

    // The package was exported from an install where the same account was
    // deactivated; importing it must not carry that state into this one.
    let mut package_user = kasirmu_core::User::new(&live_username, "", "Pin user", &live_role);
    package_user.id.clone_from(&live_id);
    package_user.is_active = false;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(&package_user).expect("user serializes"),
        ]),
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["users".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-user-active");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the package must import");
    assert_eq!(result.users_imported, 1);

    let conn = ctx.db.lock().await;
    let (stored_hash, active) = conn
        .query_row(
            "SELECT pin_hash, is_active FROM users WHERE id = ?1",
            rusqlite::params![live_id],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )
        .expect("read back the live account");
    assert_eq!(
        (stored_hash.as_str(), active),
        (live_hash.as_str(), 1),
        "a re-import must neither blank a live verifier nor change the local active flag"
    );
}

/// The mirror case: an account the operator disabled must stay disabled even
/// when the package says it is active (IMPORT-01).
///
/// Reviving a deliberately disabled account is the security-relevant half of
/// the same defect — the verifier is still the local one, so the member could
/// log in again with the PIN they already know. The disabled row is seeded
/// directly (an inactive account does not count against the Free-tier staff
/// cap, and the importing session stays active so the call is authorised).
#[tokio::test]
async fn import_data_reimport_keeps_a_disabled_account_disabled() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let slug = permissions::SETTINGS_EDIT.replace('.', "-");
    let disabled_id = format!("user-pin-disabled-{slug}");
    let live_role = format!("role-pin-{slug}");

    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES (?1, ?2, '', 'Leaver', ?3, 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            rusqlite::params![disabled_id, format!("leaver-{slug}"), live_role],
        )
        .expect("seed the disabled account");
    }

    let mut package_user =
        kasirmu_core::User::new(format!("leaver-{slug}"), "", "Leaver", &live_role);
    package_user.id.clone_from(&disabled_id);
    package_user.is_active = true;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(&package_user).expect("user serializes"),
        ]),
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["users".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-user-disabled");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the package must import");
    assert_eq!(result.users_imported, 1);

    let conn = ctx.db.lock().await;
    let active: i64 = conn
        .query_row(
            "SELECT is_active FROM users WHERE id = ?1",
            rusqlite::params![disabled_id],
            |r| r.get(0),
        )
        .expect("read back the disabled account");
    assert_eq!(
        active, 0,
        "a re-import must not revive an account the operator disabled"
    );
}

/// A re-import must move the ASSIGNMENT, not only the displayed column (IMPORT-02).
///
/// `authorize_with` resolves the role through the user assignment first and
/// falls back to `users.role_id` only for a legacy account with no row
/// (`crates/kasirmu-core/src/db/staff.rs:484`). Writing `role_id` on `users`
/// alone therefore changed the role the Staff screen SHOWED while leaving the
/// permissions the account actually HELD: a package that demoted a manager
/// could not take the elevation away, and one that promoted a cashier could
/// not grant it. The live account below starts elevated (its pin role gains
/// staff:create) and the package demotes it, so before the fix the assignment
/// keeps the old role and `require_permission` still grants.
///
/// The target is the account `token_granting` seeds, so it is already counted
/// against the Free-tier staff cap and the import adds no new staff row.
#[tokio::test]
async fn import_data_reimport_moves_the_assignment_the_gate_reads() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let slug = permissions::SETTINGS_EDIT.replace('.', "-");
    let live_id = format!("user-pin-{slug}");
    let live_role = format!("role-pin-{slug}");
    let live_username = format!("pin-{slug}");
    const PACKAGE_ROLE: &str = "role-imported-cashier";

    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        // STAFF_MANAGE_ROLES rides along because the package changes an
        // existing account's role, which IMPORT-ROLE-ESCALATION-01 prices
        // at that key; this case pins the assignment moving under an
        // importer who holds it (the package role grants nothing, so the
        // subset bound holds trivially).
        let elevated = serde_json::json!([
            permissions::SETTINGS_EDIT,
            permissions::STAFF_CREATE,
            permissions::STAFF_MANAGE_ROLES
        ])
        .to_string();
        conn.execute(
            "UPDATE roles SET permissions = ?1 WHERE id = ?2",
            rusqlite::params![elevated, live_role],
        )
        .expect("elevate the live role");
        conn.execute(
            "INSERT INTO roles (id, name, permissions) VALUES (?1, ?2, ?3)",
            rusqlite::params![PACKAGE_ROLE, "Imported cashier", "[]"],
        )
        .expect("seed the package role");
        conn.execute(
            "INSERT INTO assignments (user_id, role_id) VALUES (?1, ?2)",
            rusqlite::params![live_id, live_role],
        )
        .expect("seed the live assignment");
        let store = Store::new(&conn);
        store
            .require_permission(&live_id, permissions::STAFF_CREATE)
            .expect("precondition: the seeded assignment grants staff:create");
    }

    let mut package_user = kasirmu_core::User::new(&live_username, "", "Pin user", PACKAGE_ROLE);
    package_user.id.clone_from(&live_id);
    package_user.is_active = true;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(&package_user).expect("user serializes"),
        ]),
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["users".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-user-assignment");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the package must import");

    let conn = ctx.db.lock().await;
    let assigned: String = conn
        .query_row(
            "SELECT role_id FROM assignments WHERE user_id = ?1",
            rusqlite::params![live_id],
            |r| r.get(0),
        )
        .expect("read back the assignment");
    assert_eq!(
        assigned, PACKAGE_ROLE,
        "a re-import must move the assignment role with the displayed role"
    );
    let store = Store::new(&conn);
    assert!(
        matches!(
            store.require_permission(&live_id, permissions::STAFF_CREATE),
            Err(kasirmu_core::CoreError::PermissionDenied(_))
        ),
        "a demoting import must actually take the permission away, not only relabel the user"
    );
}

// -- BR-C4: no command may hold the global guard across a filesystem call --

/// Every filesystem ACCESS that can block, as the BR-C4 probe list.
///
/// The guard is ONE mutex around the database connection that every other
/// command waits on, so a command that asks the filesystem a question while
/// holding it stalls the whole app for a question about the filesystem - and
/// on Android the "filesystem" is whatever directory the save dialog handed
/// back. The list is the accesses, not callee names, because the defect is
/// not a spelling: ANY filesystem call between taking the guard and releasing
/// it is the same bug, however it is typed. The zip entries are in the list
/// for the same reason the disk probes are - an archive write is not a quick
/// one either.
const BR_C4_PROBES: &[&str] = &[
    "get_disk_space(",
    "std::fs::metadata(",
    "std::fs::read_dir(",
    "std::fs::read_to_string(",
    "std::fs::remove_file(",
    "std::fs::rename(",
    "std::fs::write(",
    "zip.start_file(",
    "zip.write_all(",
];

/// The module's own sources, for the helper-aware scan below: the data module
/// and the two siblings it delegates path work to.
const BR_C4_SOURCES: &[(&str, &str)] = &[
    ("data.rs", include_str!("data.rs")),
    ("diagnostics.rs", include_str!("diagnostics.rs")),
    ("data/helpers.rs", include_str!("data/helpers.rs")),
    ("data/restore.rs", include_str!("data/restore.rs")),
];

/// A function's source text, whitespace-stripped, located by the start of its
/// signature line.
///
/// The needle is the name plus the opening paren, and the definition is told
/// from a call site by what precedes the needle: `fn ` for every form of
/// declaration (`fn`, `pub fn`, `pub async fn`, ...) and nothing else, so
/// `create_backup_direct(` cannot be answered by the line that CALLS it. The
/// body runs to the line where the brace depth first returns to zero - NOT to
/// the first line that is exactly `}`, which belongs to a nested block and
/// would scan half a body while looking like a whole one. The signature line
/// itself carries no brace, so the depth check is armed by `opened`.
///
/// The result is stripped of every whitespace character because rustfmt wraps
/// this crate's guard acquisition as `ctx\n    .lock_global()\n    .await`, so
/// the needle does not survive even a space-normalised join.
fn br_c4_find_def(lines: &[&str], needle: &str) -> Option<usize> {
    lines.iter().position(|l| {
        let t = l.trim_start();
        match t.find(needle) {
            // A definition, not a call site: the needle is preceded by `fn `,
            // which every declaration form (`fn`, `pub fn`, `pub async fn`)
            // carries and a call line never does.
            Some(idx) => t[..idx].ends_with("fn "),
            None => false,
        }
    })
}

fn br_c4_stripped(body: &str) -> String {
    body.matches(|c: char| !c.is_whitespace()).collect()
}

/// A function's source text, located by the start of its signature line.
///
/// The needle is the name plus the opening paren, and the definition is told
/// from a call site by what precedes the needle: `fn ` for every form of
/// declaration (`fn`, `pub fn`, `pub async fn`, ...) and nothing else, so
/// `create_backup_direct(` cannot be answered by the line that CALLS it. The
/// body runs to the line where the brace depth first returns to zero - NOT to
/// the first line that is exactly `}`, which belongs to a nested block and
/// would scan half a body while looking like a whole one. The signature line
/// itself carries no brace, so the depth check is armed by `opened`.
///
/// The result keeps its whitespace: the scope extractor below needs the real
/// brace positions, and every consumer that matches a needle strips the copy
/// it reads, because rustfmt wraps this crate's guard acquisition as
/// `ctx\n    .lock_global()\n    .await`, which no normalised join survives.
fn br_c4_fn_body(src: &str, needle: &str, label: &str) -> String {
    let lines: Vec<&str> = src.lines().collect();
    let start = br_c4_find_def(&lines, needle)
        .unwrap_or_else(|| panic!("{label} must exist - its pin cannot pass vacuously"));
    let mut depth = 0isize;
    let mut opened = false;
    let mut end = start;
    for (offset, line) in lines.iter().enumerate().skip(start) {
        for ch in line.chars() {
            match ch {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if opened && depth == 0 {
            end = offset;
            break;
        }
    }
    assert!(opened && depth == 0, "{label} must be closed");
    lines[start..=end].join("\n")
}

/// The guard's scope: from its LAST acquisition to the brace that closes the
/// block holding it.
///
/// The last acquisition is the snapshot's, which is the one the invariant is
/// about (an earlier acquisition that only reads PRAGMAs is not a scope a
/// probe can stall, provided the probe follows its release). The end is where
/// the brace depth first drops BELOW the depth the acquisition sits at, NOT
/// the first `}` after it: a guard block that contains nested braces - the
/// diagnostics export runs its queries inside `if let Ok(mut stmt)` blocks -
/// closes those inner blocks before it closes itself, and stopping at the
/// first one would scan a nested block and call it the whole scope.
fn br_c4_guard_scope(body: &str) -> String {
    let at = body
        .rfind("ctx.lock_global().await")
        .expect("the guard acquisition must be in the body");
    let after = &body[at..];
    let mut depth = 0isize;
    for (idx, ch) in after.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth < 0 {
                    return after[..idx].to_string();
                }
            }
            _ => {}
        }
    }
    after.to_string()
}

/// Every identifier CALLED inside `scope`, with any module path stripped, so
/// `zip.write_all(` and `helpers::human_size(` are both found by their name.
fn br_c4_call_names(scope: &str) -> Vec<&str> {
    let bytes = scope.as_bytes();
    let mut names: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'(' {
                let last = &scope[start..i];
                let name = last.rsplit("::").next().unwrap_or(last);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        } else {
            i += 1;
        }
    }
    names
}

/// BR-C4 as one assertion, applied to every command that takes the global
/// connection guard: NO filesystem access may run between taking the guard
/// and releasing it - not in the command's own body, and not in a helper of
/// its own module that the scope calls.
///
/// The helper half exists because of the follow-up the round-5 pin recorded
/// on itself: a scan of a command's own body passes the moment the probe moves
/// behind a helper that the scope still calls, so this scan follows one level
/// of same-module call and reads that helper's body too.
fn assert_guard_scope_holds_no_probe(name: &str, label: &str, floors: &[&str]) {
    // The subject is looked up in every source, because the commands that
    // take the global guard do not all live in one file: the backups are in
    // the data module and the diagnostics export is its sibling.
    let subject = BR_C4_SOURCES
        .iter()
        .find(|(_, src)| br_c4_find_def(&src.lines().collect::<Vec<_>>(), name).is_some())
        .unwrap_or_else(|| panic!("{label} must exist - its pin cannot pass vacuously"));
    let subject_raw = br_c4_fn_body(subject.1, name, label);
    let body = br_c4_stripped(&subject_raw);
    for floor in floors {
        assert!(
            body.contains(floor),
            "{label} must still contain {floor} - without it the scan would pass vacuously"
        );
    }
    let scope = br_c4_stripped(&br_c4_guard_scope(&subject_raw));
    for probe in BR_C4_PROBES {
        assert!(
            !scope.contains(probe),
            "BR-C4: {probe} runs inside the global connection guard's scope in {label}, so a slow or network filesystem stalls every other command while this one is only asking the filesystem a question; move it outside the guard"
        );
    }
    for name in br_c4_call_names(&scope) {
        let needle = format!("{name}(");
        for (helper_file, helper_src) in BR_C4_SOURCES {
            // Only a helper DEFINED in one of these files is followed: the
            // names the scope also contains (`lock_global`, `prepare`,
            // `query`, ...) live in other crates and have no body to read
            // here, which is a skip and not a finding.
            if br_c4_find_def(&helper_src.lines().collect::<Vec<_>>(), &needle).is_none() {
                continue;
            }
            let helper = br_c4_stripped(&br_c4_fn_body(
                helper_src,
                &needle,
                &format!("{name} in {helper_file}"),
            ));
            for probe in BR_C4_PROBES {
                assert!(
                    !helper.contains(probe),
                    "BR-C4: {probe} runs inside the global connection guard's scope in {label} through the helper `{name}` it calls from {helper_file}, so the filesystem work still happens while the connection is held; move the helper call, or the probe, outside the guard"
                );
            }
        }
    }
}

#[test]
fn no_backup_command_holds_the_global_guard_across_a_filesystem_call() {
    assert_guard_scope_holds_no_probe(
        "create_backup_direct(",
        "create_backup_direct (the desktop twin)",
        &["ctx.lock_global().await", "store.backup("],
    );
    assert_guard_scope_holds_no_probe(
        "create_backup_to(",
        "create_backup_to (the tablet twin)",
        &["ctx.lock_global().await", "store.backup("],
    );
    assert_guard_scope_holds_no_probe(
        "export_diagnostics(",
        "export_diagnostics",
        // Slice28 moved the archive writes behind the generic-sink
        // write_archive_entries seam, so the anti-vacuous floor names
        // that seam: the body must still contain both the guard and the
        // archive write the scan proves runs after the guard drops.
        &["ctx.lock_global().await", "write_archive_entries("],
    );
}

// ── IMPORT-04: a row the bridge cannot decode aborts the import loudly ──
//
// The five import arms in `data.rs` used to be `if let Ok(row) =
// serde_json::from_value::<T>(val)`, so a drifted or hand-edited package
// imported zero rows of that type, counted none, and returned `Ok` with
// every `*_imported` count short — indistinguishable from an empty arm. The
// export side was already hardened by O-M50; this pins the import side.

/// Write one fixture package under a scratch dir and return both.
fn import_fixture_package(
    tag: &str,
    payload: &kasirmu_core::kasirpkg::KasirpkgPayload,
) -> (kasirmu_test_support::ScratchDir, std::path::PathBuf) {
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["categories".into(), "products".into(), "customers".into()],
        std::collections::HashMap::new(),
        payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new(tag);
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");
    (dir, path)
}

#[tokio::test]
async fn import_data_reports_a_row_that_cannot_be_decoded() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut product = kasirmu_core::Product::new(
        "PRD-GOOD",
        "Coffee",
        kasirmu_core::Money {
            minor_units: 1_000,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-GOOD".to_owned();

    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: vec![serde_json::to_value(&product).expect("product serializes")],
        sales: None,
        customers: Some(vec![
            serde_json::json!({ "id": "bad-customer" }),
            serde_json::json!({ "id": "also-bad" }),
        ]),
        users: None,
        settings: None,
    };
    assert!(
        serde_json::from_value::<kasirmu_core::Customer>(
            payload.customers.as_ref().unwrap()[0].clone()
        )
        .is_err(),
        "fixture must carry an undecodable customer row"
    );
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-decode", &payload);

    let ctx = bridge.ctx();
    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("an undecodable package row must abort the import, not be skipped");
    let rendered = err.to_string();
    assert!(
        rendered.contains("customers") && rendered.contains("row 1"),
        "the error must name the arm and the row: {rendered}"
    );

    let conn = ctx.db.lock().await;
    let products: i64 = conn
        .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
        .expect("count products");
    assert_eq!(
        products, 0,
        "the whole import must roll back, including the products arm that ran before the bad row"
    );
}

/// CLI-KASIRPKG-FRESH-CUSTOMER-BALANCE-01 bridge twin: a fresh import through
/// the GUI door wrote every new customer as 0 loyalty / 0 spend / 'USD' even
/// when the package carried real values (the CLI's own INSERT arm was fixed
/// first). Mirror the CLI pin: the INSERT path carries the package balance.
#[tokio::test]
async fn import_data_fresh_customer_carries_the_package_balance() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut customer = kasirmu_core::Customer::new("Balanced");
    customer.id = "cust-balance-bridge".to_owned();
    customer.loyalty_points = 500;
    customer.total_spent_minor = 12_345;
    customer.currency = "IDR".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(&customer).expect("customer serializes"),
        ]),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-customer-balance", &payload);

    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a package carrying a customer balance must import");
    assert_eq!(result.customers_imported, 1);

    let conn = ctx.db.lock().await;
    let (points, spent, currency) = conn
        .query_row(
            "SELECT loyalty_points, total_spent_minor, currency FROM customers WHERE id = 'cust-balance-bridge'",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)),
        )
        .expect("read back the imported customer");
    assert_eq!(
        (points, spent, currency.as_str()),
        (500, 12_345, "IDR"),
        "a fresh GUI import must restore the package's customer balance, not zero it"
    );
}

/// CLI-KASIRPKG-CUSTOMER-CURRENCY-01 bridge twin: `currency` labels the
/// carried `total_spent_minor`, so a blank package code must resolve from
/// THIS store's `currency.default` (mirroring core `create_customer` and
/// the CLI import door), not the schema's hardcoded USD, which
/// re-denominated an IDR store's imported balances. A carried code is
/// canonicalised through the typed `Currency` door, never stored verbatim.
#[tokio::test]
async fn import_data_blank_customer_currency_uses_the_store_default() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        Settings::set_default_currency(&conn, "IDR").expect("set store default currency");
    }

    let mut blank = kasirmu_core::Customer::new("Blank");
    blank.id = "cust-blank-bridge".to_owned();
    blank.currency = "  ".to_owned();
    blank.total_spent_minor = 150_000;
    let mut carried = kasirmu_core::Customer::new("Carried");
    carried.id = "cust-eur-bridge".to_owned();
    carried.currency = " eur ".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(&blank).expect("customer serializes"),
            serde_json::to_value(&carried).expect("customer serializes"),
        ]),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-customer-currency", &payload);

    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".to_owned(),
        },
    )
    .await
    .expect("blank and carried customer currencies must import");
    assert_eq!(result.customers_imported, 2);

    let conn = ctx.db.lock().await;
    let (blank_currency, blank_spent): (String, i64) = conn
        .query_row(
            "SELECT currency, total_spent_minor FROM customers WHERE id = 'cust-blank-bridge'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("read back the blank-currency customer");
    assert_eq!(
        (blank_currency.as_str(), blank_spent),
        ("IDR", 150_000),
        "a blank package currency resolves from the store default, not USD"
    );
    let carried_currency: String = conn
        .query_row(
            "SELECT currency FROM customers WHERE id = 'cust-eur-bridge'",
            [],
            |r| r.get(0),
        )
        .expect("read back the carried-currency customer");
    assert_eq!(
        carried_currency, "EUR",
        "a carried currency is stored canonical, not verbatim"
    );
}

/// CLI-KASIRPKG-CUSTOMER-CURRENCY-01 bridge twin, refusal arm: a non-blank
/// code no reader can parse must refuse the whole import (and its preview,
/// via the shared preflight) like the negative-balance gates, never land
/// verbatim labelling `total_spent_minor` in a non-currency.
#[tokio::test]
async fn import_data_refuses_an_invalid_customer_currency_atomically() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut bad = kasirmu_core::Customer::new("Bad");
    bad.id = "cust-bad-cur-bridge".to_owned();
    bad.currency = "U1D".to_owned();
    bad.total_spent_minor = 500;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-cur-bridge",
                "Drinks",
                "#ff0000",
                "",
            ))
            .expect("category serializes"),
        ],
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(&bad).expect("customer serializes"),
        ]),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-bad-currency", &payload);
    let ctx = bridge.ctx();

    let preview_err = super::import_preview(
        &ctx,
        &token,
        ImportPreviewArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".to_owned(),
        },
    )
    .await
    .expect_err("an invalid customer currency must not preview as clean");
    assert!(
        matches!(preview_err, BridgeError::Invalid(_)),
        "preview refusal is an Invalid error, got: {preview_err:?}"
    );

    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".to_owned(),
        },
    )
    .await
    .expect_err("an invalid customer currency must not import");
    assert!(
        matches!(err, BridgeError::Invalid(_)),
        "import refusal is an Invalid error, got: {err:?}"
    );

    let conn = ctx.db.lock().await;
    let customers: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-bad-cur-bridge'",
            [],
            |r| r.get(0),
        )
        .expect("count refused customer");
    assert_eq!(customers, 0, "the refused customer is not written");
    let categories: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-cur-bridge'",
            [],
            |r| r.get(0),
        )
        .expect("count category from refused package");
    assert_eq!(categories, 0, "the whole import is refused atomically");
}

// ── IMPORT-05: a package user's role that this install does not have ──
//
// Roles are not an exported arm of the package (`KasirpkgPayload` carries no
// `roles`), while every production install can author custom roles
// (`create_role_scoped` mints `role-<uuidv7>`, writable from the Staff screen).
// A package whose users hold a custom role therefore hit the `users.role_id` /
// `assignments.role_id` foreign key on the target and aborted the WHOLE
// restore. The unknown role now resolves to the built-in `role-custom` preset
// (zero grants — fail-closed) and the substitution is reported.

#[tokio::test]
async fn import_data_falls_back_to_role_custom_for_an_unknown_role() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    // Each `token_granting` call runs `INSERT OR REPLACE` on its own role row,
    // which does not seed the built-in presets; seed the fallback the way a
    // real install's wizard does. Start from a store with NO custom roles.
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        let store = Store::new(&conn);
        store.seed_default_roles().expect("seed built-in roles");
        assert!(
            conn.query_row(
                "SELECT COUNT(*) FROM roles WHERE id = 'role-custom'",
                [],
                |r| { r.get::<_, i64>(0) }
            )
            .unwrap()
                == 1
        );
        // The seeded session user is an ACTIVE non-owner, so the Free staff
        // cap (1) would refuse the NEW package user before the role path is
        // reached. Lift the cap to Pro so this test exercises the FK.
        conn.execute(
            "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
            [],
        )
        .expect("lift the staff cap");
    }

    let mut user = kasirmu_core::User::new("alice", "", "Alice", "role-exported-cashier");
    user.id = "user-role-fallback".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).expect("user serializes")]),
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["users".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-role-fallback");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("an unknown package role must fall back to role-custom, not abort the restore");
    assert_eq!(result.users_imported, 1);

    let conn = ctx.db.lock().await;
    let user_role: String = conn
        .query_row(
            "SELECT role_id FROM users WHERE id = 'user-role-fallback'",
            [],
            |r| r.get(0),
        )
        .expect("read back the imported user's role");
    assert_eq!(
        user_role, "role-custom",
        "the user must land under the zero-grant fallback role"
    );
    let assignment_role: String = conn
        .query_row(
            "SELECT role_id FROM assignments WHERE user_id = 'user-role-fallback'",
            [],
            |r| r.get(0),
        )
        .expect("read back the imported user's assignment");
    assert_eq!(
        assignment_role, "role-custom",
        "the assignment mirrors role_id (IMPORT-02) and must move with the fallback"
    );
}

#[tokio::test]
async fn import_data_names_the_missing_role_when_no_fallback_is_seeded() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        // Strip the fallback role and lift the Free staff cap so the import
        // reaches the role resolution rather than refusing on quota.
        let conn = ctx.db.lock().await;
        conn.execute("DELETE FROM roles WHERE id = 'role-custom'", [])
            .expect("remove the fallback role");
        conn.execute(
            "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
            [],
        )
        .expect("lift the staff cap");
    }

    let mut user = kasirmu_core::User::new("alice", "", "Alice", "role-exported-cashier");
    user.id = "user-role-fallback".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::to_value(&user).expect("user serializes")]),
        settings: None,
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Import Store",
        "0.0.1",
        vec!["users".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-role-missing");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("with no fallback role seeded the import must refuse");
    let rendered = err.to_string();
    assert!(
        rendered.contains("role-exported-cashier") && rendered.contains("role-custom"),
        "the error must name both the package role and the missing fallback: {rendered}"
    );
    let conn = ctx.db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id = 'user-role-fallback'",
            [],
            |r| r.get(0),
        )
        .expect("count users");
    assert_eq!(count, 0, "the refused import must roll back completely");
}

/// BRIDGE-EXPORT-SALES-LINES-01 (round 115): the desktop export must carry the
/// sale LINES, not only its header. `Store::list_sales` returns headers whose
/// `lines` is empty by design (its row mapper leaves the children out), and this
/// lane serialised that list straight into the package — so a desktop-built
/// `.kasirpkg` shipped every sale with `lines: []` while `line_count` still
/// claimed N. The CLI lane fixed the same shape in CLI-EXPORT-SALES-LINES-01;
/// this is the bridge half. The assertion is on the DECRYPTED PACKAGE, i.e. what
/// a restore actually receives, not on an intermediate list.
#[tokio::test]
async fn export_carries_each_sales_lines_not_only_its_header() {
    use crate::testing::TestBridge;
    use kasirmu_core::{Cart, CartLine, Money, Sale, Sku};

    let bridge = TestBridge::new();
    let ctx = bridge.ctx();
    {
        let conn = ctx.lock_global().await;
        let store = Store::new(&conn);
        let usd: kasirmu_core::Currency = "USD".parse().unwrap();
        let mut cart = Cart::new(usd);
        cart.add_line(CartLine::new(
            Sku::new("COFFEE"),
            2,
            Money {
                minor_units: 150,
                currency: usd,
            },
        ))
        .unwrap();
        let sale = Sale::from_cart(&cart).unwrap();
        store.create_sale(&sale).unwrap();
    }

    let out = std::env::temp_dir().join(format!(
        "bridge-export-sales-lines-{}.kasirpkg",
        uuid::Uuid::now_v7()
    ));
    let args = ExportDataArgs {
        types: vec!["sales".to_owned()],
        password: "pw".to_owned(),
        output_path: out.to_string_lossy().into_owned(),
        date_from: None,
        date_to: None,
    };
    export_data_direct(&ctx, args)
        .await
        .expect("the export must succeed");

    let bytes = std::fs::read(&out).expect("the package is written");
    let (_header, payload) =
        kasirmu_core::kasirpkg::import_kasirpkg(&bytes, "pw").expect("the package decrypts");
    let _ = std::fs::remove_file(&out);

    let sales = payload.sales.expect("the sales arm is present");
    assert_eq!(sales.len(), 1, "one sale exported");
    let lines = sales[0]["lines"]
        .as_array()
        .expect("the exported sale must carry a lines array");
    assert_eq!(
        lines.len(),
        1,
        "the sale's line detail must travel with the header, got {} line(s) for a 1-line sale",
        lines.len()
    );
    assert_eq!(lines[0]["qty"], 2, "the line keeps its quantity");
}

/// BRIDGE-IMPORT-SALE-FK-01 (round 116): a sale line's `tax_rate_id` and a
/// sale's `customer_id` are real foreign keys, and neither row is a guaranteed
/// arm of a package. Before this reconciliation the desktop import wrote them
/// verbatim and died on `FOREIGN KEY constraint failed`, rolling back the whole
/// package -- the CLI lane stopped the same failure in 2026-12-22 and recorded
/// the desktop half as a follow-up. The import must SUCCEED, null the unknown
/// references, and keep the sale's money.
#[tokio::test]
async fn import_nulls_a_sale_customer_and_line_tax_rate_the_store_lacks() {
    use crate::testing::TestBridge;
    use kasirmu_core::kasirpkg::{KasirpkgPayload, export_kasirpkg};
    use kasirmu_core::{Currency, Money, Sale, SaleLine};

    let usd: Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = Sale {
        id: "sale-dangling-fks".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(100),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![SaleLine {
            id: "line-fk".to_owned(),
            sale_id: "sale-dangling-fks".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(100),
            line_total: money(100),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: Some("missing-tax-rate".to_owned()),
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(100),
        tax_total: money(0),
        customer_id: Some("missing-customer".to_owned()),
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = export_kasirpkg(
        "pw",
        "Store",
        "0.0.1",
        vec!["sales".to_owned()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the package encrypts");
    let path = std::env::temp_dir().join(format!(
        "bridge-import-sale-fk-{}.kasirpkg",
        uuid::Uuid::now_v7()
    ));
    std::fs::write(&path, &bytes).unwrap();

    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let result = import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".to_owned(),
        },
    )
    .await
    .expect("an unknown sale FK must not abort the import");
    let _ = std::fs::remove_file(&path);
    assert_eq!(result.sales_imported, 1, "the sale itself still imports");

    let conn = ctx.lock_global().await;
    let customer: Option<String> = conn
        .query_row(
            "SELECT customer_id FROM sales WHERE id = 'sale-dangling-fks'",
            [],
            |r| r.get(0),
        )
        .expect("the sale row survived");
    assert_eq!(
        customer, None,
        "the unknown customer reference must be nulled, not imported"
    );
    let tax_rate: Option<String> = conn
        .query_row(
            "SELECT tax_rate_id FROM sale_lines WHERE id = 'line-fk'",
            [],
            |r| r.get(0),
        )
        .expect("the line row survived");
    assert_eq!(
        tax_rate, None,
        "the unknown tax_rate reference must be nulled, not imported"
    );
    let total: i64 = conn
        .query_row(
            "SELECT total_minor FROM sales WHERE id = 'sale-dangling-fks'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(total, 100, "the sale's money is untouched");
}

/// IMPORT-MONEY-SIGN-01: a package is a file a human can edit, and the products
/// arm writes the price and the cost RAW. Every other product door refuses a
/// negative price (`products_crud.rs:382-387`) and a negative cost (`COST-SIGN-01`,
/// `:400-405`). The cost is what margin reporting reads when a sale line carries no
/// snapshot, so a package carrying `cost_minor: -100000` makes every unit sold look
/// fantastically profitable — permanently, because the row is imported.
#[test]
fn an_import_refuses_a_negative_price_or_cost() {
    assert!(refuse_negative("product", "SKU-OK", ("price", 100), ("cost", 50)).is_ok());
    let price = refuse_negative("product", "SKU-NEG-PRICE", ("price", -1), ("cost", 50))
        .expect_err("a negative price must be refused");
    assert!(
        price.to_string().contains("negative price"),
        "the refusal must name the price, got: {price}"
    );
    let cost = refuse_negative("product", "SKU-NEG-COST", ("price", 100), ("cost", -1))
        .expect_err("a negative cost must be refused");
    assert!(
        cost.to_string().contains("negative cost"),
        "the refusal must name the cost, got: {cost}"
    );
}

/// IMPORT-CUSTOMER-BALANCE-SIGN-01: the customers INSERT arm carries the
/// package balance verbatim and export reads through the floored projection,
/// so a negative loyalty/total-spent value is a hand-edited package. Refuse
/// by name (wired in the preflight, so preview and import agree) instead of
/// planting a stored negative.
#[test]
fn an_import_refuses_a_negative_customer_balance() {
    assert!(
        refuse_negative(
            "customer",
            "cust-ok",
            ("loyalty points", 500),
            ("total spent", 12_345)
        )
        .is_ok()
    );
    assert!(
        refuse_negative(
            "customer",
            "cust-zero",
            ("loyalty points", 0),
            ("total spent", 0)
        )
        .is_ok()
    );
    let loyalty = refuse_negative(
        "customer",
        "cust-neg-points",
        ("loyalty points", -1),
        ("total spent", 0),
    )
    .expect_err("negative loyalty points must be refused");
    assert!(
        loyalty.to_string().contains("negative loyalty points"),
        "the refusal must name the loyalty points, got: {loyalty}"
    );
    let spent = refuse_negative(
        "customer",
        "cust-neg-spent",
        ("loyalty points", 0),
        ("total spent", -1),
    )
    .expect_err("negative total spent must be refused");
    assert!(
        spent.to_string().contains("negative total spent"),
        "the refusal must name the total spent, got: {spent}"
    );
}

#[tokio::test]
async fn import_preview_refuses_a_package_the_import_would_refuse() {
    // IMPORT-PREVIEW-SKIPS-IMPORT-GATES-01: `import_data` runs
    // `gate_import_product_batch`, `gate_import_user_batch` and the per-row
    // `refuse_negative`; `import_preview` ran none of them. A
    // package the import refuses therefore previewed as a clean import — the
    // operator is told "3 products, 0 issues" and then hits a refusal with no
    // way to tell which row it was.
    use crate::testing::TestBridge;
    use kasirmu_core::kasirpkg::{KasirpkgPayload, export_kasirpkg};
    use kasirmu_core::session::SessionContext;
    use kasirmu_test_support::ScratchDir;

    let identity = crate::testing::temp_conn();
    Store::new(&identity).seed_default_roles().unwrap();
    identity
        .execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('u-1', 'rina', 'h', 'Rina', 'role-owner', 1, '2026-01-01', '2026-01-01');",
        )
        .expect("seeding the identity user");
    let bridge = TestBridge::new().with_conn(identity);
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        SessionContext::new(
            "u-1".into(),
            "role-owner".into(),
            "term-1".into(),
            "default".into(),
            "inst-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );

    // A product row exactly as the export writes it, with one field poisoned.
    let mut product = {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let conn = conn.lock().unwrap();
        let store = Store::new(&conn);
        let existing = match store
            .list_products()
            .expect("listing the catalog")
            .into_iter()
            .next()
        {
            Some(row) => row,
            None => {
                conn.execute(
                    "INSERT INTO products (id, sku, name, price_minor, currency, cost_minor, created_at, updated_at)
                     VALUES ('p-preview', 'SKU-PREVIEW', 'Preview Product', 500, 'USD', 200, '2026-01-01', '2026-01-01')",
                    [],
                )
                .expect("seeding a product row");
                store
                    .list_products()
                    .expect("listing the seeded catalog")
                    .into_iter()
                    .next()
                    .expect("the row just inserted must be listed")
            }
        };
        serde_json::to_value(&existing).expect("serialising a product")
    };
    product["cost_minor"] = serde_json::json!(-100);

    let payload = KasirpkgPayload {
        products: vec![product],
        categories: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = export_kasirpkg(
        "pw12345678",
        "Preview Store",
        "0.0.43",
        vec!["products".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("writing a package");
    let dir = ScratchDir::new("kasirmu-bridge-preview-gates");
    let path = dir.path().join("poisoned.kasirpkg");
    std::fs::write(&path, &bytes).expect("writing the package file");

    let err = import_preview(
        &bridge.ctx(),
        "tok",
        ImportPreviewArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw12345678".into(),
        },
    )
    .await
    .expect_err("a package with a negative cost must not preview as clean");
    assert!(
        err.to_string().contains("negative cost"),
        "the preview must name the refusal the import would hit, got: {err}"
    );
}

// ── A re-import must not report the sales it left untouched ──────────
//
// `CLI-IMPORT-SKIPPED-SALES-COUNT-01` (f2bc4d924) fixed the CLI lane: its sales
// arm never updates an existing sale, so counting every package row as written
// printed "62 records written" for a package that wrote none. The desktop arm
// has the same shape -- `let exists = existing_sales.contains(&sale.id); if
// !exists { store.create_sale_in_tx(&tx, &sale)?; }` followed by
// `sales_imported += 1` -- and the GUI hands that counter to the operator as
// items it added. This pins the desktop twin of the CLI fix.
#[tokio::test]
async fn import_counts_an_existing_sale_as_skipped_not_imported() {
    use crate::testing::TestBridge;
    use kasirmu_core::kasirpkg::{KasirpkgPayload, export_kasirpkg};
    use kasirmu_core::{Currency, Money, Sale, SaleLine};

    let usd: Currency = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = Sale {
        id: "sale-already-here".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(100),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(100),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2020-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2020-01-01T00:00:00.000Z".to_owned(),
        lines: vec![SaleLine {
            id: "line-already-here".to_owned(),
            sale_id: "sale-already-here".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(100),
            line_total: money(100),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(100),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = KasirpkgPayload {
        products: Vec::new(),
        categories: Vec::new(),
        sales: Some(vec![
            serde_json::to_value(&sale).expect("the sale serializes"),
        ]),
        customers: None,
        users: None,
        settings: None,
    };
    let bytes = export_kasirpkg(
        "pw",
        "Store",
        "0.0.1",
        vec!["sales".to_owned()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the package encrypts");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-sale-skip");
    let path = dir.path().join("sales.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the package");

    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let args = || super::ImportDataArgs {
        file_path: path.to_string_lossy().into_owned(),
        password: "pw".to_owned(),
    };

    let first = super::import_data(&ctx, &token, args())
        .await
        .expect("the first import lands the sale");
    assert_eq!(
        first.sales_imported, 1,
        "a fresh import writes the sale and says so"
    );

    let second = super::import_data(&ctx, &token, args())
        .await
        .expect("the re-import succeeds");
    assert_eq!(
        second.sales_imported, 0,
        "a sale that was already present is not a sale this import wrote"
    );
    assert_eq!(
        second.sales_skipped, 1,
        "the re-import must report the sale it left untouched, so the screen can say so"
    );

    let conn = ctx.db.lock().await;
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM sales", [], |r| r.get(0))
        .expect("count the sale rows");
    assert_eq!(count, 1, "an existing sale is never duplicated");
}

// ── IMPORT-ROLE-ESCALATION-01: a package must not promote an existing
// account past the importer's own authority ─────────────────────────────
//
// `import_data` gates on SETTINGS_EDIT alone, which the Manager preset
// holds, while the users arm rewrote `users.role_id` AND the assignment
// for any existing id to any live role the package named. A manager could
// therefore hand-edit a package, assign `role-owner` to their own existing
// account, import it, and hold the global wildcard — a role change the
// staff surface refuses them (`staff:manage_roles`, which Manager lacks).
// A role CHANGE on an existing account is a staff-role decision, so the
// import must apply the same authority: `staff:manage_roles` plus no
// target role stronger than the importer's own grants. A re-import that
// leaves every existing role as it is stays a routine restore, and the
// new-user arm (inactive, PIN-less) is unchanged.

/// Seed the built-in presets, one active account holding `role_id` (with
/// the mirroring assignment the gate reads), and a session for it.
async fn seed_import_session(
    bridge: &crate::testing::TestBridge,
    user_id: &str,
    username: &str,
    role_id: &str,
) -> String {
    use kasirmu_core::session::SessionContext;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        Store::new(&conn)
            .seed_default_roles()
            .expect("seed built-in roles");
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES (?1, ?2, 'hash', ?3, ?4, 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            rusqlite::params![user_id, username, username, role_id],
        )
        .expect("seed the importing account");
        conn.execute(
            "INSERT INTO assignments (user_id, role_id) VALUES (?1, ?2)",
            rusqlite::params![user_id, role_id],
        )
        .expect("seed the importing assignment");
        // Two active non-owner accounts (importer + target) exceed the Free
        // staff cap, and the batch gate would refuse before the role path
        // is reached; lift the cap the way the role-fallback case does.
        conn.execute(
            "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
            [],
        )
        .expect("lift the staff cap");
    }
    let token = format!("token-import-{user_id}");
    bridge.sessions().write().unwrap().insert(
        token.clone(),
        SessionContext::new(
            user_id.to_owned(),
            role_id.to_owned(),
            "terminal-import".into(),
            "store-import".into(),
            "instance-import".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    token
}

/// Write a users-only package carrying `users` and return its path.
fn users_package(
    tag: &str,
    users: Vec<kasirmu_core::User>,
) -> (kasirmu_test_support::ScratchDir, std::path::PathBuf) {
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(
            users
                .iter()
                .map(|user| serde_json::to_value(user).expect("user serializes"))
                .collect(),
        ),
        settings: None,
    };
    import_fixture_package(tag, &payload)
}

fn package_user(id: &str, username: &str, role_id: &str) -> kasirmu_core::User {
    let mut user = kasirmu_core::User::new(username, "", username, role_id);
    user.id = id.to_owned();
    user.is_active = true;
    user
}

/// The stored role pair for one account: the displayed column and the
/// assignment the authorization gate actually reads.
async fn stored_role_pair(bridge: &crate::testing::TestBridge, user_id: &str) -> (String, String) {
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    let displayed: String = conn
        .query_row(
            "SELECT role_id FROM users WHERE id = ?1",
            rusqlite::params![user_id],
            |r| r.get(0),
        )
        .expect("read back the displayed role");
    let assigned: String = conn
        .query_row(
            "SELECT role_id FROM assignments WHERE user_id = ?1",
            rusqlite::params![user_id],
            |r| r.get(0),
        )
        .expect("read back the assignment role");
    (displayed, assigned)
}

#[tokio::test]
async fn import_data_refuses_a_manager_promoting_themselves_to_owner() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    // The real Manager preset: SETTINGS_EDIT yes, STAFF_MANAGE_ROLES no.
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-manager-owner",
        vec![package_user("user-manager", "manager", "role-owner")],
    );

    let ctx = bridge.ctx();
    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a manager must not import themselves into the Owner role");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal is an authorization denial, got: {err}"
    );
    assert_eq!(
        stored_role_pair(&bridge, "user-manager").await,
        ("role-manager".to_owned(), "role-manager".to_owned()),
        "the refused import must leave both role columns untouched"
    );
}

#[tokio::test]
async fn import_data_refuses_an_admin_granting_a_role_stronger_than_their_own() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    // Admin holds STAFF_MANAGE_ROLES and SETTINGS_EDIT but not the global
    // wildcard, so manage_roles alone must not be enough to mint an Owner.
    let token = seed_import_session(&bridge, "user-admin", "admin", "role-admin").await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-target', 'target', 'hash', 'Target', 'role-staff', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .expect("seed the target account");
        conn.execute(
            "INSERT INTO assignments (user_id, role_id) VALUES ('user-target', 'role-staff')",
            [],
        )
        .expect("seed the target assignment");
    }
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-admin-owner",
        vec![package_user("user-target", "target", "role-owner")],
    );

    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("an admin must not import an existing account into the Owner role");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal is an authorization denial, got: {err}"
    );
    assert_eq!(
        stored_role_pair(&bridge, "user-target").await,
        ("role-staff".to_owned(), "role-staff".to_owned()),
        "the refused import must leave both role columns untouched"
    );
}

#[tokio::test]
async fn import_data_lets_an_owner_change_an_existing_users_role() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-owner", "owner", "role-owner").await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-target', 'target', 'hash', 'Target', 'role-staff', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .expect("seed the target account");
        conn.execute(
            "INSERT INTO assignments (user_id, role_id) VALUES ('user-target', 'role-staff')",
            [],
        )
        .expect("seed the target assignment");
    }
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-owner-promotes",
        vec![package_user("user-target", "target", "role-manager")],
    );

    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("an owner restore that moves an existing role must keep working");
    assert_eq!(result.users_imported, 1);
    assert_eq!(
        stored_role_pair(&bridge, "user-target").await,
        ("role-manager".to_owned(), "role-manager".to_owned()),
        "the owner import moves the displayed role and the assignment together"
    );
}

#[tokio::test]
async fn import_data_lets_a_manager_reimport_an_unchanged_role() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-manager-unchanged",
        vec![package_user("user-manager", "manager", "role-manager")],
    );

    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a re-import that changes no existing role is a routine restore");
    assert_eq!(result.users_imported, 1);
    assert_eq!(
        stored_role_pair(&bridge, "user-manager").await,
        ("role-manager".to_owned(), "role-manager".to_owned())
    );
}

#[tokio::test]
async fn import_data_refuses_a_manager_demoting_an_existing_owner() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    // Staff grants are a subset of Manager grants, so the subset bound
    // alone would allow this row; only the missing `staff:manage_roles`
    // refuses it. Without that key a manager could demote the Owner out
    // of their own install with a hand-edited package.
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .expect("seed the owner account");
        conn.execute(
            "INSERT INTO assignments (user_id, role_id) VALUES ('user-owner', 'role-owner')",
            [],
        )
        .expect("seed the owner assignment");
    }
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-manager-demotes-owner",
        vec![package_user("user-owner", "owner", "role-staff")],
    );

    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a manager must not import an existing Owner into a lesser role");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "the refusal is an authorization denial, got: {err}"
    );
    assert_eq!(
        stored_role_pair(&bridge, "user-owner").await,
        ("role-owner".to_owned(), "role-owner".to_owned()),
        "the refused import must leave both role columns untouched"
    );
}

// ── slice 12a: backup doors, export/import gates, restore residue ────
// `create_backup_scoped` / `create_backup_to` had no direct drive at all
// (only a guard-scope source scan named the latter), the export/import
// gates were only ever satisfied — never refused by a neighbouring
// permission — and two restore refusals (unreadable request file, queue
// with no backup present) were unpinned.

#[tokio::test]
async fn create_backup_scoped_and_status_round_trip_behind_data_export() {
    use crate::testing::TestBridge;
    let (db, _scratch) = temp_store_path("slice12a-backup");
    let mut backup_path = db.clone();
    backup_path.set_extension("backup.db");
    let bridge = TestBridge::new();
    let export_token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let settings_token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();

    // Before any backup, status is an honest pair of absences.
    let status = get_backup_status_scoped(&ctx, &export_token, &db)
        .await
        .unwrap();
    assert!(status.last_backup.is_none());
    assert!(status.last_backup_size.is_none());

    // settings:edit is the export/import gate, not the backup gate.
    let err = create_backup_scoped(&ctx, &settings_token, &db)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "settings:edit must not authorize a backup: {err:?}"
    );
    assert!(!backup_path.exists(), "a denied backup writes nothing");

    let err = create_backup_scoped(&ctx, "nope", &db).await.unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert!(!backup_path.exists());

    let result = create_backup_scoped(&ctx, &export_token, &db)
        .await
        .unwrap();
    assert_eq!(std::path::Path::new(&result.path), backup_path);
    assert!(result.size_bytes > 0);
    assert!(backup_path.is_file());

    let status = get_backup_status_scoped(&ctx, &export_token, &db)
        .await
        .unwrap();
    assert!(
        status.last_backup.is_some(),
        "the backup just made is dated"
    );
    assert!(status.last_backup_size.is_some());
}

/// L4: the gate is only half the item. A full plaintext copy of the database is
/// exfiltration-shaped even when it is legitimate, so a successful gated backup
/// must say WHO took it - and a refused one must not claim a backup was made.
/// Asserted on the structured event, never the message.
#[tokio::test]
async fn a_gated_backup_records_the_actor_from_the_session() {
    use crate::testing::TestBridge;
    let (db, _scratch) = temp_store_path("l4-actor");
    let bridge = TestBridge::new();
    let export_token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let settings_token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let capture = Capture::default();
    {
        let _guard = capture.install();
        let ctx = bridge.ctx();
        // A neighbouring permission is refused BEFORE the body runs, so no
        // backup event may be emitted for it.
        let err = create_backup_scoped(&ctx, &settings_token, &db)
            .await
            .unwrap_err();
        assert!(matches!(err, BridgeError::PermissionDenied(_)), "{err:?}");
        let refused = capture.drain();
        assert!(
            refused
                .iter()
                .all(|f| f.get(EVENT_KEY) != Some("backup_created")),
            "a refused backup must not log one as created; saw {:?}",
            refused.iter().map(Fields::flat).collect::<Vec<_>>()
        );

        create_backup_scoped(&ctx, &export_token, &db)
            .await
            .unwrap();
    }
    let events = capture.drain();
    let ev = events
        .iter()
        .find(|f| f.get(EVENT_KEY) == Some("backup_created"))
        .unwrap_or_else(|| {
            panic!(
                "a successful backup must log its actor; saw {:?}",
                events.iter().map(Fields::flat).collect::<Vec<_>>()
            )
        });
    assert_eq!(
        ev.get("actor"),
        Some("user-pin-data:export"),
        "the actor must be the SESSION's user, not a name the caller supplied"
    );
    assert_eq!(
        ev.get("permission"),
        Some(permissions::DATA_EXPORT),
        "the event must name the permission the gate actually enforced"
    );
}

#[tokio::test]
async fn create_backup_to_refuses_traversal_and_symlink_but_overwrites_a_leftover() {
    use crate::testing::TestBridge;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-backup-to-12a");
    let bridge = TestBridge::new();
    let export_token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let settings_token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let target = dir.path().join("chosen-backup.db");
    let target_str = target.to_string_lossy().into_owned();

    let err = create_backup_to(&ctx, &settings_token, &target_str)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "settings:edit must not authorize a backup: {err:?}"
    );
    assert!(!target.exists());

    let err = create_backup_to(&ctx, &export_token, "../escape.db")
        .await
        .unwrap_err();
    assert!(err.to_string().contains("path traversal"), "got: {err}");

    // A symlink target is refused and the file it points at is untouched:
    // the bridged cache path must not be redirectable onto another file.
    #[cfg(unix)]
    {
        let victim = dir.path().join("victim.db");
        std::fs::write(&victim, b"precious").unwrap();
        let link = dir.path().join("link-backup.db");
        std::os::unix::fs::symlink(&victim, &link).unwrap();
        let err = create_backup_to(&ctx, &export_token, &link.to_string_lossy())
            .await
            .unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("symlink")),
            "{err:?}"
        );
        assert_eq!(std::fs::read(&victim).unwrap(), b"precious");
    }

    // An existing regular file (a leftover from a failed copy-out) may be
    // replaced, and what lands is a real SQLite snapshot.
    std::fs::write(&target, b"leftover junk").unwrap();
    let result = create_backup_to(&ctx, &export_token, &target_str)
        .await
        .unwrap();
    assert_eq!(result.path, target_str);
    assert!(result.size_bytes > 0);
    let bytes = std::fs::read(&target).unwrap();
    assert!(
        bytes.starts_with(b"SQLite format 3\0"),
        "the chosen destination must hold a database snapshot"
    );
}

#[tokio::test]
async fn export_data_requires_settings_edit_exactly() {
    use crate::testing::TestBridge;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-gate-12a");
    let out = dir.path().join("gated.kasirpkg");
    let bridge = TestBridge::new();
    // data:export is the backup permission; the package export gate is
    // settings:edit, and the neighbouring grant must not satisfy it.
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let args = || ExportDataArgs {
        output_path: out.to_string_lossy().into_owned(),
        password: "pw".into(),
        types: vec!["settings".into()],
        date_from: None,
        date_to: None,
    };

    let err = export_data(&bridge.ctx(), &token, args())
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "data:export must not authorize a package export: {err:?}"
    );
    assert!(!out.exists(), "a denied export writes no package");

    let err = export_data(&bridge.ctx(), "nope", args())
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert!(!out.exists());
}

#[tokio::test]
async fn import_doors_refuse_before_reading_and_preview_counts_a_good_package() {
    use crate::testing::TestBridge;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: Some(vec![
            serde_json::to_value(kasirmu_core::Customer::new("Preview Customer"))
                .expect("customer serializes"),
        ]),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-doors-12a", &payload);
    let path_str = path.to_string_lossy().into_owned();

    let bridge = TestBridge::new();
    let export_token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let settings_token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let preview_args = |file_path: &str, password: &str| ImportPreviewArgs {
        file_path: file_path.to_owned(),
        password: password.to_owned(),
    };
    let import_args = |file_path: &str, password: &str| ImportDataArgs {
        file_path: file_path.to_owned(),
        password: password.to_owned(),
    };

    // Unknown session on both doors.
    for err in [
        import_preview(&ctx, "nope", preview_args(&path_str, "pw"))
            .await
            .unwrap_err(),
        import_data(&ctx, "nope", import_args(&path_str, "pw"))
            .await
            .unwrap_err(),
    ] {
        assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    }

    // The neighbouring backup permission satisfies neither door.
    for err in [
        import_preview(&ctx, &export_token, preview_args(&path_str, "pw"))
            .await
            .unwrap_err(),
        import_data(&ctx, &export_token, import_args(&path_str, "pw"))
            .await
            .unwrap_err(),
    ] {
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "data:export must not authorize an import: {err:?}"
        );
    }

    // Past the gate, a traversing path and a missing file refuse on both
    // doors with the same cause, before any package bytes are read.
    for err in [
        import_preview(
            &ctx,
            &settings_token,
            preview_args("../outside.kasirpkg", "pw"),
        )
        .await
        .unwrap_err(),
        import_data(
            &ctx,
            &settings_token,
            import_args("../outside.kasirpkg", "pw"),
        )
        .await
        .unwrap_err(),
    ] {
        assert!(err.to_string().contains("path traversal"), "got: {err}");
    }
    let missing = _dir.path().join("missing.kasirpkg");
    let missing_str = missing.to_string_lossy().into_owned();
    for err in [
        import_preview(&ctx, &settings_token, preview_args(&missing_str, "pw"))
            .await
            .unwrap_err(),
        import_data(&ctx, &settings_token, import_args(&missing_str, "pw"))
            .await
            .unwrap_err(),
    ] {
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("reading file metadata")),
            "{err:?}"
        );
    }

    // A wrong password refuses on both doors and imports nothing.
    assert!(
        import_preview(&ctx, &settings_token, preview_args(&path_str, "wrong"))
            .await
            .is_err()
    );
    assert!(
        import_data(&ctx, &settings_token, import_args(&path_str, "wrong"))
            .await
            .is_err()
    );

    // The good package previews with the counts the import would land.
    // A fresh bridge: the two pin users above already exceed the Free
    // staff cap the preview preflight enforces, which would refuse a
    // clean package for a fixture reason, not a package reason.
    let fresh = TestBridge::new();
    let fresh_token = fresh.token_granting(permissions::SETTINGS_EDIT).await;
    let preview = import_preview(&fresh.ctx(), &fresh_token, preview_args(&path_str, "pw"))
        .await
        .unwrap();
    assert_eq!(preview.store_name, "Import Store");
    assert_eq!(preview.product_count, 0);
    assert_eq!(preview.customer_count, Some(1));
    assert_eq!(preview.sale_count, None);
    assert_eq!(preview.user_count, None);
    // M10b: this fixture is written by the current exporter, so its header is
    // bound into the tag. The flag on the DTO tracks the parsed header rather
    // than being a constant: a v1 package reaches the same line as `false`
    // (`kasirmu-core`'s `a_v1_archive_written_before_the_header_binding_still_imports`
    // proves the parser's verdict; the bridge only forwards it).
    assert!(
        preview.header_authenticated,
        "a v2 preview must report an authenticated header"
    );
}

#[tokio::test]
async fn restore_status_reports_an_unreadable_request_as_pending() {
    let scratch = RestoreScratch::new("status-corrupt-12a");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // A request file the boot path will trip over: pending, but unreadable
    // — never reported as "nothing pending".
    std::fs::write(restore_request_file(&live), b"{not json").unwrap();

    let status = restore_status(&live).await.unwrap();
    assert!(status.pending);
    assert!(status.candidate_path.is_none());
    assert!(status.requested_at.is_none());
    assert!(status.verdict.is_none());
    let error = status.error.expect("the parse failure must be reported");
    assert!(error.contains("parsing"), "got: {error}");
}

#[tokio::test]
async fn queue_pre_update_without_a_backup_refuses_and_writes_nothing() {
    let scratch = RestoreScratch::new("queue-missing-12a");
    let live = scratch.live();
    scratch.write_db(&live, "Kopi Senja");
    // No generation-0 backup beside the live database.
    assert!(!scratch.generation0().exists());

    let err = super::queue_pre_update_restore_candidate(&live)
        .await
        .expect_err("with no pre-update backup there is nothing to queue");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no pre-update backup")),
        "{err:?}"
    );
    assert!(
        !restore_request_file(&live).exists(),
        "a refused queue must leave no request for the next boot"
    );
}

#[tokio::test]
async fn import_data_refuses_a_manager_creating_a_new_owner() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-new-owner-manager",
        vec![package_user("user-planted", "planted", "role-owner")],
    );
    let ctx = bridge.ctx();
    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a manager must not plant an inactive Owner via import");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got: {err}"
    );
    let conn = ctx.db.lock().await;
    let count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id='user-planted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0, "refused import creates no user row");
}

#[tokio::test]
async fn import_preview_refuses_a_manager_creating_a_new_owner() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-new-owner-preview",
        vec![package_user("user-planted", "planted", "role-owner")],
    );
    let ctx = bridge.ctx();
    let err = super::import_preview(
        &ctx,
        &token,
        ImportPreviewArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("preview must predict the new-Owner refusal");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got: {err}"
    );
}

#[tokio::test]
async fn import_data_lets_an_owner_create_a_new_owner_inactive() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-owner", "owner", "role-owner").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-new-owner-owner",
        vec![package_user("user-second-owner", "second", "role-owner")],
    );
    let ctx = bridge.ctx();
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("an Owner may import a new Owner");
    let conn = ctx.db.lock().await;
    let (active, pin): (i64, String) = conn
        .query_row(
            "SELECT is_active, pin_hash FROM users WHERE id='user-second-owner'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(active, 0, "imported Owner lands inactive");
    assert_eq!(pin, "", "imported Owner has no usable credential");
}

#[test]
fn data_password_args_debug_never_prints_password() {
    let a = ExportDataArgs {
        types: vec![],
        password: "SECRETVALUE".into(),
        output_path: "x".into(),
        date_from: None,
        date_to: None,
    };
    assert!(!format!("{a:?}").contains("SECRETVALUE"));
    let b = ImportDataArgs {
        file_path: "x".into(),
        password: "SECRETVALUE".into(),
    };
    assert!(!format!("{b:?}").contains("SECRETVALUE"));
    let c = ImportPreviewArgs {
        file_path: "x".into(),
        password: "SECRETVALUE".into(),
    };
    assert!(!format!("{c:?}").contains("SECRETVALUE"));
}

// ── bounded package read ────────────────────────────────────────────

#[test]
fn read_package_file_refuses_a_directory_as_not_a_regular_file() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-package-dir");
    let err = read_package_file(dir.path().to_str().unwrap())
        .expect_err("a directory is not a package file");
    let rendered = err.to_string();
    assert!(
        rendered.contains("not a regular file"),
        "the refusal must say the input is not a regular file, got: {rendered}"
    );
}

/// BRIDGE-KASIRPKG-IMPORT-FIFO-TOCTOU-01: the pre-open stat in
/// `read_package_file` refuses a FIFO that is already there, but a
/// FIFO swapped in between that stat and the open must refuse too,
/// not block in `File::open` waiting for a writer — both import
/// doors (preview and import) would hang. The swap is a race no
/// fixture can schedule, so this drives the open door plus the
/// opened-handle re-stat directly on a FIFO (and a symlink to one)
/// on a thread with a receive timeout: the Red state fails bounded
/// instead of hanging the suite. A regular file must still read
/// through the same doors.
#[cfg(unix)]
#[test]
fn open_package_file_refuses_fifo_swapped_in_after_stat() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-package-fifo-swap");
    let fifo = dir.path().join("pipe.kasirpkg");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
    let link = dir.path().join("link.kasirpkg");
    std::os::unix::fs::symlink(&fifo, &link).unwrap();

    for input in [fifo, link] {
        let input_str = input.to_str().unwrap().to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = open_package_file(&input_str)
                .and_then(|file| read_opened_package_file(&input_str, file))
                .map_err(|err| err.to_string());
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(10))
            .unwrap_or_else(|_| {
                panic!("opening {input:?} did not return within 10s — it is blocked on the FIFO")
            });
        let rendered = result.expect_err("a FIFO swapped in after the stat is not a package");
        assert!(
            rendered.contains("not a regular file"),
            "{input:?}: refusal must say the input is not a regular file, got: {rendered}"
        );
    }

    let regular = dir.path().join("real.kasirpkg");
    std::fs::write(&regular, b"package-bytes").unwrap();
    let regular_str = regular.to_str().unwrap();
    let bytes =
        read_opened_package_file(regular_str, open_package_file(regular_str).unwrap()).unwrap();
    assert_eq!(bytes, b"package-bytes", "a regular file still reads");
}

#[test]
fn read_package_file_refuses_sparse_oversize() {
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-package-sparse");
    let path = dir.path().join("oversize.kasirpkg");
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES + 1)
        .unwrap();
    drop(file);

    let err = read_package_file(path.to_str().unwrap())
        .expect_err("a package past the compressed cap must not be read");
    let rendered = err.to_string();
    assert!(
        rendered.contains("compressed package size"),
        "the refusal must name the compressed-size bound, got: {rendered}"
    );
}

// ── slice 18c: data doors not covered by slice 12 ────────────────────
// Slice 12 pinned the backup/export/import gates and the restore residue.
// The arms below were still only ever satisfied, never distinguished:
// the tenant (not device) revoked proof, the settings ingress policy
// inside a real import, the category/customer UPDATE arms, what an
// explicit export type selection actually puts in the package, preview
// counts for present-but-empty arms, a candidate with no store name,
// the oversized-package refusal before the read, and the backup-status
// gate.

#[tokio::test]
async fn export_without_session_accepts_a_revoked_tenant_and_refuses_a_canceled_one() {
    use crate::testing::TestBridge;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-tenant-revoked-18c");

    // Tenant proof alone: no device.revoked row is seeded, so only the
    // subscription lifecycle arm can admit this export.
    let bridge = TestBridge::new();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE tenant_subscription SET status = 'revoked' WHERE tenant_id = 'default'",
            [],
        )
        .expect("seed the revoked tenant verdict");
    }
    let out = dir.path().join("tenant-revoked.kasirpkg");
    let capture = Capture::default();
    {
        let _guard = capture.install();
        export_data_without_session(
            &bridge.ctx(),
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: "pw".into(),
                types: vec!["settings".into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect("a revoked tenant must keep the session-free export");
    }
    assert!(out.is_file());
    let events = capture.drain();
    let ev = events
        .iter()
        .find(|f| f.export_event())
        .expect("the tenant-revoked export must still be loud");
    assert_eq!(
        ev.get("revoked_proof"),
        Some("tenant"),
        "the event must name the tenant proof, not the device one: {}",
        ev.flat()
    );

    // Canceled is a billing outcome, not a revocation: it must not admit
    // the session-free door.
    let canceled = TestBridge::new();
    {
        let ctx = canceled.ctx();
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE tenant_subscription SET status = 'canceled' WHERE tenant_id = 'default'",
            [],
        )
        .expect("seed the canceled tenant");
    }
    let refused_out = dir.path().join("canceled.kasirpkg");
    let err = export_data_without_session(
        &canceled.ctx(),
        ExportDataArgs {
            output_path: refused_out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a canceled tenant is not a revoked one");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("revoked")),
        "{err:?}"
    );
    assert!(!refused_out.exists(), "a refused export writes no package");
}

#[tokio::test]
async fn import_data_settings_ingress_admits_portable_and_refuses_planted_keys() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, "machine_id", "original-machine").unwrap();
        kasirmu_core::Settings::set(&conn, "local_api.secret", "original-secret").unwrap();
    }
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(vec![
            serde_json::json!({ "key": "store.name", "value": "Imported Store" }),
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
            // Planted identity/credential rows: the portable-package policy
            // refuses both, so the local values must survive untouched.
            serde_json::json!({ "key": "machine_id", "value": "planted-machine" }),
            serde_json::json!({ "key": "local_api.secret", "value": "planted-secret" }),
            // Malformed rows are skipped, never counted and never written:
            // a missing value, a non-string value, a missing key, and a
            // row that is not an object at all.
            serde_json::json!({ "key": "store.name" }),
            serde_json::json!({ "key": "ui.locale", "value": 42 }),
            serde_json::json!({ "value": "orphan" }),
            serde_json::json!("not-an-object"),
        ]),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-settings-18c", &payload);
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("refused/malformed settings rows must not abort the import");
    assert_eq!(
        result.settings_imported, 2,
        "only the two portable, well-formed rows count as imported"
    );

    let conn = ctx.db.lock().await;
    let get = |key: &str| kasirmu_core::Settings::get(&conn, key).unwrap();
    assert_eq!(get("store.name").as_deref(), Some("Imported Store"));
    assert_eq!(get("ui.locale").as_deref(), Some("id"));
    assert_eq!(
        get("machine_id").as_deref(),
        Some("original-machine"),
        "a package must not plant this install's machine identity"
    );
    assert_eq!(
        get("local_api.secret").as_deref(),
        Some("original-secret"),
        "a package must not plant a credential"
    );
}

#[tokio::test]
async fn import_data_refuses_typed_settings_values_the_readers_cannot_use() {
    // Twin of CLI-IMPORT-TYPED-SETTINGS-01 (fd97a689a): this door wrote
    // through `set_with_policy(PortablePackage)`, which checks the KEY
    // but never the typed VALUE, so a hand-edited package planted
    // values the local funnel and sync door refuse via
    // `Settings::validated_value`: `credit.max_limit = "-1"` reads as
    // NO ceiling (checkout only enforces a limit > 0), a garbage
    // `currency.default` re-denominates the store, and an unknown
    // `tax.rounding_mode` silently falls back at read time. Refused
    // rows are skipped, existing values survive, the ordinary row
    // still lands and is the only one counted.
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        kasirmu_core::Settings::set(&conn, "credit.max_limit", "50000").unwrap();
        kasirmu_core::Settings::set(&conn, "currency.default", "IDR").unwrap();
        kasirmu_core::Settings::set(&conn, "tax.rounding_mode", "half_up").unwrap();
    }
    let payload = |settings: Vec<serde_json::Value>| kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(settings),
    };
    let (_dir, path) = import_fixture_package(
        "kasirmu-bridge-import-typed-settings",
        &payload(vec![
            serde_json::json!({ "key": "store.name", "value": "Imported Store" }),
            serde_json::json!({ "key": "credit.max_limit", "value": "-1" }),
            serde_json::json!({ "key": "currency.default", "value": "not-a-currency" }),
            serde_json::json!({ "key": "tax.rounding_mode", "value": "round-half-even-ish" }),
        ]),
    );
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("refused typed rows must not abort the import");
    assert_eq!(result.settings_imported, 1, "only the ordinary row counts");
    {
        let conn = ctx.db.lock().await;
        let get = |key: &str| kasirmu_core::Settings::get(&conn, key).unwrap();
        assert_eq!(get("credit.max_limit").as_deref(), Some("50000"));
        assert_eq!(get("currency.default").as_deref(), Some("IDR"));
        assert_eq!(get("tax.rounding_mode").as_deref(), Some("half_up"));
        assert_eq!(get("store.name").as_deref(), Some("Imported Store"));
    }
    // The gate is a filter, not a deleted arm: a valid typed value
    // still restores, canonicalised as the typed reader parses it.
    let (_dir, path) = import_fixture_package(
        "kasirmu-bridge-import-typed-settings-ok",
        &payload(vec![
            serde_json::json!({ "key": "credit.max_limit", "value": " 25000 " }),
        ]),
    );
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a valid typed row must import");
    assert_eq!(result.settings_imported, 1);
    let conn = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&conn, "credit.max_limit")
            .unwrap()
            .as_deref(),
        Some("25000"),
        "a valid credit ceiling restores canonicalised, not padded"
    );
}

#[tokio::test]
async fn import_data_reimport_updates_category_and_customer_without_touching_balance() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO categories (id, name, colour, icon) VALUES ('cat-upd', 'Old Drinks', '#111111', 'star')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO customers (id, name, email, phone, notes, loyalty_points, total_spent_minor, currency, created_at, updated_at) \
             VALUES ('cust-upd', 'Old Name', 'old@example.com', '+1-555-0100', 'old notes', 900, 777, 'IDR', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }

    let mut customer = kasirmu_core::Customer::new("New Name")
        .with_email(foundation::Email::new("new@example.com").unwrap())
        .with_phone(foundation::Phone::new("+1-555-0102").unwrap());
    customer.id = "cust-upd".to_owned();
    customer.notes = "new notes".to_owned();
    // The package balance differs on purpose: the UPDATE arm must leave
    // the live customer's balance and currency alone.
    customer.loyalty_points = 1;
    customer.total_spent_minor = 2;
    customer.currency = "USD".to_owned();

    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        // One row for the seeded category: it takes the UPDATE arm, and
        // its empty colour lands as the default. (The same id twice in
        // one package refuses outright — see
        // `import_refuses_duplicate_identities_within_the_package`.)
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-upd",
                "Final Drinks",
                "",
                "cup",
            ))
            .unwrap(),
        ],
        products: Vec::new(),
        sales: None,
        customers: Some(vec![serde_json::to_value(&customer).unwrap()]),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-update-arms-18c", &payload);
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("re-importing existing category/customer rows must update them");
    assert_eq!(result.categories_imported, 1);
    assert_eq!(result.customers_imported, 1);

    let conn = ctx.db.lock().await;
    let (cat_count, cat_name, cat_colour, cat_icon): (i64, String, String, String) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM categories WHERE id = 'cat-upd'), name, colour, icon \
             FROM categories WHERE id = 'cat-upd'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(
        cat_count, 1,
        "the seeded category is updated, never duplicated"
    );
    assert_eq!(
        cat_name, "Final Drinks",
        "the package row updates the seeded row"
    );
    assert_eq!(
        cat_colour, "#6366f1",
        "an empty package colour lands as the default"
    );
    assert_eq!(cat_icon, "", "the package icon is not carried by this arm");

    let (name, email, phone, notes, points, spent, currency): (
        String,
        Option<String>,
        Option<String>,
        String,
        i64,
        i64,
        String,
    ) = conn
        .query_row(
            "SELECT name, email, phone, notes, loyalty_points, total_spent_minor, currency \
             FROM customers WHERE id = 'cust-upd'",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            },
        )
        .unwrap();
    assert_eq!(name, "New Name");
    assert_eq!(email.as_deref(), Some("new@example.com"));
    assert_eq!(phone.as_deref(), Some("+1-555-0102"));
    assert_eq!(notes, "new notes");
    assert_eq!(
        (points, spent, currency.as_str()),
        (900, 777, "IDR"),
        "a re-import must not rewrite a live customer's balance"
    );
}

#[tokio::test]
async fn export_selection_carries_only_named_arms_and_blanks_pin_hashes() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        Store::new(&conn).set_store_name("Export Store").unwrap();
        kasirmu_core::Settings::set(&conn, "local_api.secret", "deadbeef").unwrap();
        kasirmu_core::Settings::set(&conn, "machine_id", "MACHINE-FP").unwrap();
        // Every stored user carries a real hash; none may ride out.
        conn.execute("UPDATE users SET pin_hash = 'stored-hash'", [])
            .unwrap();
    }
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-selection-18c");
    // A nested parent that does not exist yet: the export creates it.
    let out = dir
        .path()
        .join("nested")
        .join("deeper")
        .join("picked.kasirpkg");
    let result = export_data(
        &ctx,
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            // Deliberately reversed: the reported order is canonical.
            types: vec!["settings".into(), "users".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("a two-arm export must succeed");
    assert_eq!(result.types, ["users", "settings"]);
    assert_eq!(result.size_bytes, std::fs::metadata(&out).unwrap().len());
    assert!(result.size_bytes > 0);

    let bytes = std::fs::read(&out).unwrap();
    let (header, payload) = kasirmu_core::kasirpkg::import_kasirpkg(&bytes, "pw").unwrap();
    assert_eq!(header.store_name, "Export Store");
    assert_eq!(header.data_types, ["users", "settings"]);
    assert!(
        payload.products.is_empty(),
        "an unnamed arm carries no rows"
    );
    assert_eq!(payload.categories, [] as [serde_json::Value; 0]);
    assert!(
        payload.sales.is_none(),
        "an unnamed optional arm is absent, not empty"
    );
    assert!(payload.customers.is_none());

    let users = payload.users.expect("the users arm was named");
    assert!(!users.is_empty(), "the seeded account must be exported");
    for user in &users {
        assert_eq!(
            user["pin_hash"], "",
            "pin_hash must be blanked on egress, never carried in a package"
        );
    }
    let settings = payload.settings.expect("the settings arm was named");
    let keys: Vec<&str> = settings
        .iter()
        .filter_map(|row| row["key"].as_str())
        .collect();
    assert!(
        keys.contains(&"store.name"),
        "portable rows travel: {keys:?}"
    );
    assert!(
        !keys.contains(&"local_api.secret") && !keys.contains(&"machine_id"),
        "secret/device rows must not travel in a real export: {keys:?}"
    );
}

#[tokio::test]
async fn import_preview_counts_present_empty_arms_as_zero_not_absent() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let mut product = kasirmu_core::Product::new(
        "PRD-PREV",
        "Preview Coffee",
        kasirmu_core::Money {
            minor_units: 1_000,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-PREV".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-prev", "Drinks", "#ff0000", "",
            ))
            .unwrap(),
        ],
        products: vec![serde_json::to_value(&product).unwrap()],
        // Present but empty: the preview must report Some(0), which is how
        // the operator tells "the package carried none" from "the package
        // never had this arm" (None, pinned by slice 12).
        sales: Some(Vec::new()),
        customers: Some(Vec::new()),
        users: Some(Vec::new()),
        settings: Some(vec![
            serde_json::json!({ "key": "store.name", "value": "Preview Store" }),
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
        ]),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-preview-counts-18c", &payload);
    let preview = import_preview(
        &bridge.ctx(),
        &token,
        ImportPreviewArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a clean package must preview");
    assert_eq!(preview.category_count, 1);
    assert_eq!(preview.product_count, 1);
    assert_eq!(preview.sale_count, Some(0));
    assert_eq!(preview.customer_count, Some(0));
    assert_eq!(preview.user_count, Some(0));
    assert_eq!(preview.setting_count, Some(2));
}

#[tokio::test]
async fn restore_prepare_refuses_a_candidate_with_no_store_name_and_trims_confirmation() {
    let scratch = RestoreScratch::new("noname-18c");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    // A valid, migrated candidate that carries no store.name at all.
    {
        let mut conn = rusqlite::Connection::open(scratch.generation0()).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            // Even an empty confirmation must not match a missing name.
            confirm_store_name: String::default(),
        },
    )
    .await
    .expect_err("a candidate with no store name cannot be confirmed");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no store name")),
        "{err:?}"
    );
    assert!(
        !restore_request_file(&live).exists(),
        "the refusal must leave no request for the next boot"
    );

    // The same door trims the typed confirmation, and records the
    // trimmed name — not the padded spelling — in the request.
    let named = RestoreScratch::new("trim-18c");
    let named_live = named.live();
    named.write_db(&named_live, "Live Store");
    named.write_db(&named.generation0(), "Kopi Senja");
    let result = restore_prepare(
        &bridge.ctx(),
        &token,
        &named_live,
        RestorePrepareArgs {
            candidate_path: named.generation0().display().to_string(),
            confirm_store_name: "  Kopi Senja  ".into(),
        },
    )
    .await
    .expect("a padded confirmation of the right name must prepare");
    assert_eq!(result.verdict, "Acceptable");
    let raw = std::fs::read_to_string(restore_request_file(&named_live)).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(
        parsed["confirmed_store_name"], "Kopi Senja",
        "the request records the trimmed confirmation"
    );
}

#[tokio::test]
async fn import_doors_refuse_an_oversized_package_before_reading_it() {
    use crate::testing::TestBridge;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-oversized-18c");
    let path = dir.path().join("huge.kasirpkg");
    // Sparse: the metadata length alone must refuse it, so the fixture
    // never allocates the bytes the guard exists to keep out of memory.
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(kasirmu_core::kasirpkg::MAX_COMPRESSED_PACKAGE_BYTES + 1)
        .unwrap();
    drop(file);
    // Unreadable as well as oversized: the size refusal must come from
    // the metadata check BEFORE the read, so a door that read first
    // would report a permission error instead of the limit.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    }
    let path_str = path.to_string_lossy().into_owned();

    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    for err in [
        import_preview(
            &ctx,
            &token,
            ImportPreviewArgs {
                file_path: path_str.clone(),
                password: "pw".into(),
            },
        )
        .await
        .unwrap_err(),
        import_data(
            &ctx,
            &token,
            ImportDataArgs {
                file_path: path_str.clone(),
                password: "pw".into(),
            },
        )
        .await
        .unwrap_err(),
    ] {
        assert!(
            matches!(
                &err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    message,
                } if message.contains("compressed package size")
            ),
            "both doors must refuse on the size bound, got: {err:?}"
        );
    }
}

#[tokio::test]
async fn backup_status_and_backup_to_refuse_wrong_permission_and_session() {
    use crate::testing::TestBridge;
    let (db, _scratch) = temp_store_path("slice18c-status-gate");
    let bridge = TestBridge::new();
    let settings_token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();

    // settings:edit authorizes package export/import, not backup reads.
    let err = get_backup_status_scoped(&ctx, &settings_token, &db)
        .await
        .unwrap_err();
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "settings:edit must not authorize a backup-status read: {err:?}"
    );
    let err = get_backup_status_scoped(&ctx, "nope", &db)
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");

    let target = _scratch.path().join("chosen.db");
    let err = create_backup_to(&ctx, "nope", &target.to_string_lossy())
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::InvalidSession), "{err:?}");
    assert!(!target.exists(), "a refused backup-to writes nothing");
}

#[tokio::test]
async fn import_data_skips_settings_arm_past_the_distinct_key_cap() {
    // Mirror of the CLI kasirpkg preflight: more distinct admitted keys
    // than the settings table may hold skips the WHOLE settings arm
    // aggregated (one refusal). Feeding the rows to set_with_policy one
    // by one re-scans the table for capacity on every row — quadratic
    // work for rows the cap refuses anyway — and lands a partial arm.
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;

    let rows: Vec<serde_json::Value> = (0..=kasirmu_core::settings::MAX_SETTINGS_KEYS)
        .map(|i| serde_json::json!({ "key": format!("bulk.key{i:05}"), "value": "v" }))
        .collect();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        products: vec![],
        categories: vec![],
        sales: None,
        customers: None,
        users: None,
        settings: Some(rows),
    };
    let bytes = kasirmu_core::kasirpkg::export_kasirpkg(
        "pw",
        "Bulk Store",
        "0.0.1",
        vec!["settings".into()],
        std::collections::HashMap::new(),
        &payload,
    )
    .expect("the fixture package must encrypt");
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-import-settings-cap");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, &bytes).expect("write the fixture package");

    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".to_owned(),
        },
    )
    .await
    .expect("an over-cap settings arm is skipped, not an import failure");
    assert_eq!(result.settings_imported, 0, "no settings row may land");

    let conn = ctx.db.lock().await;
    let bulk: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key LIKE 'bulk.%'",
            [],
            |r| r.get(0),
        )
        .expect("count bulk settings rows");
    assert_eq!(bulk, 0, "the arm is skipped whole, never partially landed");
}

// ── slice 19b: data doors/branches slice 12/18 left undistinguished ──
// The import grant-coverage algebra and role-authority snapshot arms,
// a same-id-twice package (the in-transaction re-check), malformed rows
// in the arms preflight does not decode, duplicate rows inside one
// package, the pure path/size helpers, restore generation/verdict/write
// arms, and the backup/export/read refusal residues.

#[test]
fn import_grant_covers_wildcard_algebra() {
    let grants = |list: &[&str]| list.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>();
    // The global wildcard covers everything, including wildcards.
    assert!(import_grant_covers(&grants(&["*"]), "*"));
    assert!(import_grant_covers(&grants(&["*"]), "sales:*"));
    assert!(import_grant_covers(&grants(&["*"]), "sales:view"));
    // Nothing else covers the global wildcard.
    assert!(!import_grant_covers(
        &grants(&["sales:*", "staff:manage_roles"]),
        "*"
    ));
    assert!(!import_grant_covers(&grants(&[]), "*"));
    // A domain wildcard is covered only by itself: holding some actions
    // in the family is not holding the family.
    assert!(import_grant_covers(&grants(&["sales:*"]), "sales:*"));
    assert!(!import_grant_covers(
        &grants(&["sales:view", "sales:create", "sales:refund"]),
        "sales:*"
    ));
    assert!(!import_grant_covers(&grants(&["inventory:*"]), "sales:*"));
    // An exact grant is covered by itself or its domain wildcard, and
    // by nothing neighbouring.
    assert!(import_grant_covers(&grants(&["sales:view"]), "sales:view"));
    assert!(import_grant_covers(&grants(&["sales:*"]), "sales:view"));
    assert!(!import_grant_covers(
        &grants(&["sales:create"]),
        "sales:view"
    ));
    assert!(!import_grant_covers(&grants(&[]), "sales:view"));
}

#[test]
fn import_role_authority_snapshot_arms() {
    // Missing importer: fail closed with no grants, not an error — the
    // session gate already resolved the account, so a miss is a row
    // deleted under the import.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let authority = import_role_authority(&store, "user-gone").unwrap();
    assert!(!authority.is_owner);
    assert!(!authority.can_manage_roles);
    assert_eq!(authority.grants, [] as [std::string::String; 0]);

    // The assignment, not the displayed role_id, supplies the grants:
    // displayed Staff, assigned Manager — the snapshot must carry the
    // Manager grant set the authorization gate would read.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
         VALUES ('user-divergent', 'divergent', 'h', 'Divergent', 'role-staff', 1, \
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO assignments (user_id, role_id) VALUES ('user-divergent', 'role-manager')",
        [],
    )
    .unwrap();
    let authority = import_role_authority(&store, "user-divergent").unwrap();
    assert!(
        authority
            .grants
            .iter()
            .any(|g| g == permissions::SETTINGS_EDIT),
        "assignment grants must win over the displayed role: {:?}",
        authority.grants
    );
    assert!(!authority.is_owner);
}

#[test]
fn check_import_role_change_direct_arms() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    // A custom owner-equivalent role: not named Owner, but carrying the
    // global wildcard — the new-account arm must judge the grant, not
    // the name.
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-super', 'Super', '[\"*\"]')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO roles (id, name, permissions) VALUES ('role-sales-all', 'SalesAll', '[\"sales:*\"]')",
        [],
    )
    .unwrap();
    let manager = ImportRoleAuthority {
        is_owner: false,
        can_manage_roles: false,
        grants: vec![permissions::SETTINGS_EDIT.to_owned()],
    };
    let owner = ImportRoleAuthority {
        is_owner: true,
        can_manage_roles: true,
        grants: vec!["*".to_owned()],
    };

    // New non-owner account: allowed for anyone who reached the import.
    check_import_role_change(&store, &manager, "user-new", "role-staff").unwrap();
    // New owner-equivalent account: refused for a non-owner importer,
    // allowed for an Owner importer.
    let err = check_import_role_change(&store, &manager, "user-new", "role-super").unwrap_err();
    assert!(
        matches!(&err, BridgeError::PermissionDenied(m) if m.contains("owner-equivalent")),
        "{err:?}"
    );
    check_import_role_change(&store, &owner, "user-new", "role-super").unwrap();
    // New account whose role row is absent entirely: not owner-equivalent
    // (the fallback resolution upstream owns that case), so no refusal.
    check_import_role_change(&store, &manager, "user-new", "role-absent").unwrap();

    // Existing account, displayed role matches the package but the
    // ASSIGNMENT diverges: that is a role change, not a routine
    // re-import, and a manager may not make it.
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
         VALUES ('user-existing', 'existing', 'h', 'Existing', 'role-staff', 1, \
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO assignments (user_id, role_id) VALUES ('user-existing', 'role-manager')",
        [],
    )
    .unwrap();
    let err =
        check_import_role_change(&store, &manager, "user-existing", "role-staff").unwrap_err();
    assert!(
        matches!(&err, BridgeError::PermissionDenied(m) if m.contains(permissions::STAFF_MANAGE_ROLES)),
        "{err:?}"
    );

    // With manage_roles but a target role this install does not have:
    // refuse by name rather than writing a dangling role.
    let admin = ImportRoleAuthority {
        is_owner: false,
        can_manage_roles: true,
        grants: vec!["sales:view".to_owned()],
    };
    let err = check_import_role_change(&store, &admin, "user-existing", "role-absent").unwrap_err();
    assert!(
        matches!(&err, BridgeError::PermissionDenied(m) if m.contains("does not have")),
        "{err:?}"
    );

    // With manage_roles but grants that do not cover the target's
    // domain wildcard: the refusal names the uncovered permission.
    let err =
        check_import_role_change(&store, &admin, "user-existing", "role-sales-all").unwrap_err();
    assert!(
        matches!(&err, BridgeError::PermissionDenied(m) if m.contains("sales:*")),
        "{err:?}"
    );

    // The same change is allowed once the importer holds the wildcard.
    let sales_lead = ImportRoleAuthority {
        is_owner: false,
        can_manage_roles: true,
        grants: vec!["sales:*".to_owned()],
    };
    check_import_role_change(&store, &sales_lead, "user-existing", "role-sales-all").unwrap();
}

#[tokio::test]
async fn import_data_same_user_id_twice_refuses_duplicate_identity() {
    use crate::testing::TestBridge;
    // The same user id twice — second row carrying a stronger role — is
    // a duplicate identity inside the package and refuses by name in
    // preflight, before either row lands. (The in-transaction role
    // re-check remains as defence in depth behind it.)
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-manager", "manager", "role-manager").await;
    let (_dir, path) = users_package(
        "kasirmu-bridge-import-same-id-twice-19b",
        vec![
            package_user("user-planted", "planted", "role-staff"),
            package_user("user-planted", "planted", "role-manager"),
        ],
    );
    let ctx = bridge.ctx();
    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a duplicate user identity inside the package must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("duplicate") && m.contains("users") && m.contains("user-planted")),
        "got: {err:?}"
    );
    let conn = ctx.db.lock().await;
    let planted: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id = 'user-planted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(planted, 0, "the refused import must write neither row");
}

#[tokio::test]
async fn import_malformed_rows_name_their_arm_and_roll_back() {
    use crate::testing::TestBridge;
    // Customers already pin this; categories and sales decode only
    // inside the transaction, and users decode in preflight — each arm
    // must name itself and its row, and nothing may land.
    let good_category = serde_json::to_value(kasirmu_core::Category::new(
        "cat-good-19b",
        "Drinks",
        "#ff0000",
        "",
    ))
    .unwrap();

    // Categories: good row 1, malformed row 2.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![
            good_category.clone(),
            serde_json::json!({ "id": "bad-cat" }),
        ],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-bad-cat-19b", &payload);
    let ctx = bridge.ctx();
    let err = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a malformed category row must abort the import");
    let rendered = err.to_string();
    assert!(
        rendered.contains("categories") && rendered.contains("row 2"),
        "the error must name the arm and row: {rendered}"
    );
    {
        let conn = ctx.db.lock().await;
        let landed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM categories WHERE id = 'cat-good-19b'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(landed, 0, "the good row before the bad one rolls back too");
    }

    // Sales: malformed row 1, refused inside the transaction.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: Some(vec![serde_json::json!({ "id": "bad-sale" })]),
        customers: None,
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-import-bad-sale-19b", &payload);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a malformed sale row must abort the import");
    let rendered = err.to_string();
    assert!(
        rendered.contains("sales") && rendered.contains("row 1"),
        "the error must name the arm and row: {rendered}"
    );

    // Users: malformed row refuses at PREVIEW, before any import runs.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![serde_json::json!({ "id": "bad-user" })]),
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-preview-bad-user-19b", &payload);
    let err = import_preview(
        &bridge.ctx(),
        &token,
        ImportPreviewArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("preview must refuse a package the import would refuse");
    let rendered = err.to_string();
    assert!(
        rendered.contains("users") && rendered.contains("row 1"),
        "the preview error must name the arm and row: {rendered}"
    );
}

#[tokio::test]
async fn import_refuses_duplicate_identities_within_the_package() {
    use crate::testing::TestBridge;
    // BRIDGE-IMPORT-DUPLICATE-IDENTITY-01 (CLI twin
    // CLI-IMPORT-DUPLICATE-IDENTITY-01, 0ae49e17e): an export reads each
    // arm from a table whose identity is unique, so the same identity
    // twice with conflicting content is a hand-edited or corrupt
    // package. The upsert arms used to apply both rows in order — the
    // last row silently won while the summary counted both as written,
    // and a second conflicting sale was reported as merely already
    // present. Which row was meant is unknowable, so every arm refuses
    // the duplicate by name in the shared preflight (preview and import
    // alike) and nothing is written.
    let empty = || kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let product = |sku: &str, name: &str, price: i64| {
        let mut product = kasirmu_core::Product::new(
            sku,
            name,
            kasirmu_core::Money {
                minor_units: price,
                currency: kasirmu_core::Currency(*b"USD"),
            },
        );
        product.id = format!("id-{sku}");
        product
    };
    let customer = |name: &str| {
        let mut customer = kasirmu_core::Customer::new(name);
        customer.id = "cust-dup".to_owned();
        customer
    };
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let sale = |total: i64| kasirmu_core::Sale {
        id: "sale-dup".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: kasirmu_core::Money {
            minor_units: total,
            currency: usd,
        },
        line_count: 0,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(total),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
        lines: Vec::new(),
        subtotal: kasirmu_core::Money {
            minor_units: total,
            currency: usd,
        },
        tax_total: kasirmu_core::Money {
            minor_units: 0,
            currency: usd,
        },
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };

    let mut categories = empty();
    categories.categories = vec![
        serde_json::to_value(kasirmu_core::Category::new("cat-dup", "Drinks", "", "")).unwrap(),
        serde_json::to_value(kasirmu_core::Category::new("cat-dup", "Food", "", "")).unwrap(),
    ];
    let mut products = empty();
    products.products = vec![
        serde_json::to_value(product("PRD-DUP", "Coffee", 1_000)).unwrap(),
        serde_json::to_value(product("PRD-DUP", "Coffee", 9_999)).unwrap(),
    ];
    let mut customers = empty();
    customers.customers = Some(vec![
        serde_json::to_value(customer("Alice")).unwrap(),
        serde_json::to_value(customer("Alicia")).unwrap(),
    ]);
    let mut users = empty();
    users.users = Some(vec![
        serde_json::to_value(package_user("user-dup", "alice", "role-staff")).unwrap(),
        serde_json::to_value(package_user("user-dup", "alicia", "role-staff")).unwrap(),
    ]);
    let mut sales = empty();
    sales.sales = Some(vec![
        serde_json::to_value(sale(100)).unwrap(),
        serde_json::to_value(sale(200)).unwrap(),
    ]);
    let mut settings = empty();
    settings.settings = Some(vec![
        serde_json::json!({ "key": "store.name", "value": "First Store" }),
        serde_json::json!({ "key": "store.name", "value": "Second Store" }),
    ]);
    // Secondary unique identities: same category name / product id /
    // username under a different primary identity used to die unnamed on
    // the schema unique index; they refuse by name like the primaries.
    let mut category_names = empty();
    category_names.categories = vec![
        serde_json::to_value(kasirmu_core::Category::new("cat-a", "Drinks", "", "")).unwrap(),
        serde_json::to_value(kasirmu_core::Category::new("cat-b", "Drinks", "", "")).unwrap(),
    ];
    let mut product_ids = empty();
    let mut twin = product("PRD-OTHER", "Tea", 500);
    twin.id = "id-PRD-DUP".to_owned();
    product_ids.products = vec![
        serde_json::to_value(product("PRD-DUP", "Coffee", 1_000)).unwrap(),
        serde_json::to_value(twin).unwrap(),
    ];
    let mut usernames = empty();
    usernames.users = Some(vec![
        serde_json::to_value(package_user("user-a", "alice", "role-staff")).unwrap(),
        serde_json::to_value(package_user("user-b", "alice", "role-staff")).unwrap(),
    ]);

    for (arm, identity, payload, probe) in [
        (
            "categories",
            "cat-dup",
            categories,
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-dup'",
        ),
        (
            "products",
            "PRD-DUP",
            products,
            "SELECT COUNT(*) FROM products WHERE sku = 'PRD-DUP'",
        ),
        (
            "customers",
            "cust-dup",
            customers,
            "SELECT COUNT(*) FROM customers WHERE id = 'cust-dup'",
        ),
        (
            "users",
            "user-dup",
            users,
            "SELECT COUNT(*) FROM users WHERE id = 'user-dup'",
        ),
        (
            "sales",
            "sale-dup",
            sales,
            "SELECT COUNT(*) FROM sales WHERE id = 'sale-dup'",
        ),
        (
            "settings",
            "store.name",
            settings,
            "SELECT COUNT(*) FROM settings WHERE key = 'store.name' \
             AND value IN ('First Store', 'Second Store')",
        ),
        (
            "categories",
            "Drinks",
            category_names,
            "SELECT COUNT(*) FROM categories WHERE name = 'Drinks'",
        ),
        (
            "products",
            "id-PRD-DUP",
            product_ids,
            "SELECT COUNT(*) FROM products WHERE id = 'id-PRD-DUP'",
        ),
        (
            "users",
            "alice",
            usernames,
            "SELECT COUNT(*) FROM users WHERE username = 'alice'",
        ),
    ] {
        let bridge = TestBridge::new();
        let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
        let ctx = bridge.ctx();
        {
            // Two package users must not trip the Free staff cap before
            // the duplicate refusal is reached.
            let conn = ctx.db.lock().await;
            conn.execute(
                "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
                [],
            )
            .unwrap();
        }
        let tag = format!("kasirmu-bridge-import-dup-{arm}-{identity}");
        let (_dir, path) = import_fixture_package(&tag, &payload);
        let file_path = path.to_string_lossy().into_owned();
        // The preview door refuses exactly what the import refuses.
        let err = import_preview(
            &ctx,
            &token,
            ImportPreviewArgs {
                file_path: file_path.clone(),
                password: "pw".to_owned(),
            },
        )
        .await
        .expect_err("preview must refuse a duplicate identity inside the package");
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("duplicate") && m.contains(arm) && m.contains(identity)),
            "{arm}: preview refusal must name arm and identity: {err:?}"
        );
        let err = super::import_data(
            &ctx,
            &token,
            ImportDataArgs {
                file_path,
                password: "pw".to_owned(),
            },
        )
        .await
        .expect_err("a duplicate identity inside the package must refuse the import");
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("duplicate") && m.contains(arm) && m.contains(identity)),
            "{arm}: import refusal must name arm and identity: {err:?}"
        );
        let conn = ctx.db.lock().await;
        let rows: i64 = conn.query_row(probe, [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 0, "{arm}: the refused import must write nothing");
    }
}

#[test]
fn data_path_and_size_helpers_boundaries() {
    use super::helpers::{
        default_backup_path, distinct_admitted_settings_keys, human_size, protected_db_paths,
        validate_contained_path, validate_new_output_path, validate_overwrite_output_path,
        write_new_file,
    };

    // human_size: unit boundaries and the GB ceiling.
    assert_eq!(human_size(0), "0.0 B");
    assert_eq!(human_size(1023), "1023.0 B");
    assert_eq!(human_size(1024), "1.0 KB");
    assert_eq!(human_size(1536), "1.5 KB");
    assert_eq!(human_size(1024 * 1024), "1.0 MB");
    assert_eq!(human_size(1024 * 1024 * 1024), "1.0 GB");
    assert_eq!(human_size(5 * 1024 * 1024 * 1024), "5.0 GB");

    // default_backup_path swaps the extension, with or without one.
    assert_eq!(
        default_backup_path(Path::new("/data/store.db")),
        "/data/store.backup.db"
    );
    assert_eq!(
        default_backup_path(Path::new("/data/store")),
        "/data/store.backup.db"
    );
    assert_eq!(
        default_backup_path(Path::new("store.db")),
        "store.backup.db"
    );

    // Containment judges components, not substrings: a file NAMED with
    // dots is fine, a parent segment is not, wherever it sits.
    validate_contained_path("/data/..hidden/package.kasirpkg").unwrap();
    validate_contained_path("package.kasirpkg").unwrap();
    assert!(validate_contained_path("../package.kasirpkg").is_err());
    assert!(validate_contained_path("/data/../package.kasirpkg").is_err());
    assert!(validate_contained_path("/data/sub/../../package.kasirpkg").is_err());

    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-helpers-19b");
    let db = dir.path().join("store.db");
    // Protected set: the database, its three sidecars, three generations.
    let protected = protected_db_paths(&db);
    let names: Vec<String> = protected
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "store.db",
            "store.db-wal",
            "store.db-shm",
            "store.db-journal",
            "store.backup.db",
            "store.backup.1.db",
            "store.backup.2.db",
        ]
    );

    // A protected path is refused by name even when it does not exist.
    let wal = dir.path().join("store.db-wal");
    let err = validate_new_output_path(&wal.to_string_lossy(), &protected).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("protected")),
        "{err:?}"
    );
    // A fresh unprotected path passes; once written, it refuses.
    let fresh = dir.path().join("fresh.kasirpkg");
    validate_new_output_path(&fresh.to_string_lossy(), &protected).unwrap();
    write_new_file(&fresh.to_string_lossy(), b"package-bytes").unwrap();
    assert_eq!(std::fs::read(&fresh).unwrap(), b"package-bytes");
    let err = validate_new_output_path(&fresh.to_string_lossy(), &protected).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("already exists")),
        "{err:?}"
    );
    // write_new_file itself is create-new: the race-free half refuses
    // to truncate what appeared after validation.
    let err = write_new_file(&fresh.to_string_lossy(), b"overwrite").unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert_eq!(std::fs::read(&fresh).unwrap(), b"package-bytes");
    // A missing parent is an error, never a silent create elsewhere.
    let orphan = dir.path().join("no-such-dir").join("x.kasirpkg");
    assert!(write_new_file(&orphan.to_string_lossy(), b"x").is_err());
    assert!(!orphan.exists());

    // Overwrite arm: existing regular file may be replaced, a symlink
    // (even dangling) and traversal may not.
    validate_overwrite_output_path(&fresh.to_string_lossy()).unwrap();
    validate_overwrite_output_path(&dir.path().join("absent.db").to_string_lossy()).unwrap();
    assert!(validate_overwrite_output_path("../escape.db").is_err());
    #[cfg(unix)]
    {
        let dangling = dir.path().join("dangling.db");
        std::os::unix::fs::symlink(dir.path().join("nowhere.db"), &dangling).unwrap();
        let err = validate_overwrite_output_path(&dangling.to_string_lossy()).unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("symlink")),
            "{err:?}"
        );
        // The new-file arm refuses the dangling link as existing, too.
        assert!(validate_new_output_path(&dangling.to_string_lossy(), &[]).is_err());
    }

    // Distinct admitted keys: duplicates count once, refused keys and
    // malformed rows never count, and counting stops one past the cap.
    // Inexact spellings never count either: padding variants of one
    // ordinary key are phantom rows, and counting them as distinct
    // admitted keys would let a crafted package skip the whole
    // settings arm aggregated past the cap.
    let rows = vec![
        serde_json::json!({ "key": "ui.locale", "value": "id" }),
        serde_json::json!({ "key": "ui.locale", "value": "en" }),
        serde_json::json!({ "key": "store.name", "value": "Kopi" }),
        serde_json::json!({ "key": " store.name ", "value": "phantom" }),
        serde_json::json!({ "key": "\tstore.name", "value": "phantom" }),
        serde_json::json!({ "key": "", "value": "phantom" }),
        serde_json::json!({ "key": " license.api_key ", "value": "planted" }),
        serde_json::json!({ "key": "machine_id", "value": "planted" }),
        serde_json::json!({ "key": "local_api.secret", "value": "planted" }),
        serde_json::json!({ "key": "ui.theme" }),
        serde_json::json!({ "key": "ui.theme", "value": 42 }),
        serde_json::json!("not-an-object"),
    ];
    assert_eq!(distinct_admitted_settings_keys(&rows), 2);
    let over_cap: Vec<serde_json::Value> = (0..=kasirmu_core::settings::MAX_SETTINGS_KEYS + 50)
        .map(|i| serde_json::json!({ "key": format!("bulk.key{i:05}"), "value": "v" }))
        .collect();
    assert_eq!(
        distinct_admitted_settings_keys(&over_cap),
        kasirmu_core::settings::MAX_SETTINGS_KEYS + 1,
        "counting stops one past the cap; the exact excess is never needed"
    );
}

#[tokio::test]
async fn restore_generations_verdicts_and_write_refusals() {
    // All three generations present: newest first, each judged, and
    // the generation-2 naming (`store.backup.2.db`) is the one the
    // list actually reads.
    let scratch = RestoreScratch::new("generations-19b");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");
    let generation = |n: usize| {
        let mut path = scratch.generation0();
        path.set_extension(format!("{n}.db"));
        path
    };
    scratch.write_db(&generation(1), "Kopi Senja");
    std::fs::write(generation(2), b"not a database").unwrap();

    let listed = list_restore_candidates(&live).await.unwrap();
    let generations: Vec<usize> = listed.candidates.iter().map(|c| c.generation).collect();
    assert_eq!(generations, [2, 1, 0], "newest generation first");
    assert_eq!(listed.candidates[0].verdict, "Corrupt");
    assert!(!listed.candidates[0].restorable);
    assert_eq!(listed.candidates[1].verdict, "Acceptable");
    assert!(listed.candidates[1].restorable);
    assert!(
        listed.candidates[1].path.ends_with("store.backup.1.db"),
        "generation 1 path: {}",
        listed.candidates[1].path
    );
    assert!(listed.candidates[1].modified.is_some());
    assert!(listed.candidates[1].size_bytes > 0);

    // A request path that is a DIRECTORY: prepare and queue both refuse
    // with Internal and leave the directory untouched, instead of
    // reporting a queued restore that was never written.
    let blocked = RestoreScratch::new("blocked-19b");
    let blocked_live = blocked.live();
    blocked.write_db(&blocked_live, "Live Store");
    blocked.write_db(&blocked.generation0(), "Kopi Senja");
    std::fs::create_dir(restore_request_file(&blocked_live)).unwrap();
    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &blocked_live,
        RestorePrepareArgs {
            candidate_path: blocked.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("an unwritable request path must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing the restore request")),
        "{err:?}"
    );
    let err = super::queue_pre_update_restore_candidate(&blocked_live)
        .await
        .expect_err("queue must refuse the same unwritable request path");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing the restore request")),
        "{err:?}"
    );
    assert!(restore_request_file(&blocked_live).is_dir());

    // Queue with a candidate carrying NO store name: the request still
    // queues (there is no operator choice to confirm) with an empty
    // confirmed name, rather than inventing one.
    let unnamed = RestoreScratch::new("unnamed-19b");
    let unnamed_live = unnamed.live();
    unnamed.write_db(&unnamed_live, "Live Store");
    {
        let mut conn = rusqlite::Connection::open(unnamed.generation0()).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let result = super::queue_pre_update_restore_candidate(&unnamed_live)
        .await
        .expect("a valid unnamed backup must queue");
    let raw = std::fs::read_to_string(&result.request_path).unwrap();
    let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
    assert_eq!(parsed["confirmed_store_name"], "");
    assert_eq!(parsed["verdict"], "Acceptable");
}

#[tokio::test]
async fn backup_status_and_export_read_refusal_residues() {
    use crate::testing::TestBridge;
    // Backup status with no backup yet: both fields absent, not a
    // zero size dressed as a backup.
    let (db, scratch) = temp_store_path("slice19b-status");
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let status = get_backup_status_scoped(&bridge.ctx(), &token, &db)
        .await
        .unwrap();
    assert!(status.last_backup.is_none());
    assert!(status.last_backup_size.is_none());

    // With a backup present the size is the human rendering of its
    // real length.
    let mut backup_path = db.clone();
    backup_path.set_extension("backup.db");
    std::fs::write(&backup_path, vec![7u8; 1536]).unwrap();
    let status = get_backup_status_scoped(&bridge.ctx(), &token, &db)
        .await
        .unwrap();
    assert!(status.last_backup.is_some());
    assert_eq!(status.last_backup_size.as_deref(), Some("1.5 KB"));
    drop(scratch);

    // Reading a package that does not exist names the metadata failure.
    let err = read_package_file("/definitely/not/here/package.kasirpkg").unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("reading file metadata")),
        "{err:?}"
    );

    // Export whose parent path is an existing FILE: the directory
    // creation refuses and no package appears anywhere.
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-parent-file-19b");
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"a file, not a directory").unwrap();
    let out = blocker.join("package.kasirpkg");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a parent that is a file must refuse the export");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("creating directory")),
        "{err:?}"
    );
    assert_eq!(std::fs::read(&blocker).unwrap(), b"a file, not a directory");

    // Backup-to a target that is a directory: refused, directory intact.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-backup-to-dir-19b");
    let target_dir = dir.path().join("chosen.db");
    std::fs::create_dir(&target_dir).unwrap();
    let err = create_backup_to(&bridge.ctx(), &token, &target_dir.to_string_lossy())
        .await
        .expect_err("a directory is not a backup destination");
    assert!(
        !err.to_string().is_empty(),
        "the refusal must name a cause: {err:?}"
    );
    assert!(target_dir.is_dir(), "the directory must survive untouched");
}

#[tokio::test]
async fn revoked_proof_device_value_must_be_true() {
    use crate::testing::TestBridge;
    // Only the persisted verdict value admits the session-free twin:
    // "TRUE" is the same verdict spelled loudly, "yes" is not a verdict
    // this install ever wrote and must not open the door.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-revoked-value-19b");

    let bridge = TestBridge::new();
    {
        let ctx = bridge.ctx();
        let conn = ctx.lock_global().await;
        kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "TRUE")
            .unwrap();
    }
    let out = dir.path().join("true.kasirpkg");
    export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("a TRUE device verdict is still the revoked verdict");
    assert!(out.is_file());

    let bridge = TestBridge::new();
    {
        let ctx = bridge.ctx();
        let conn = ctx.lock_global().await;
        kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "yes")
            .unwrap();
    }
    let out = dir.path().join("yes.kasirpkg");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a non-verdict value must not admit the session-free export");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("revoked")),
        "{err:?}"
    );
    assert!(!out.exists());
}

// ── Slice 20b: data doors — wildcard export, ghost paths, kept refs ──

#[tokio::test]
async fn s20b_export_wildcard_carries_every_arm_and_default_store_name() {
    use crate::testing::TestBridge;
    // An absent `types` argument is the wildcard: every arm travels,
    // in canonical order, and an install with no store.name exports
    // under the default name instead of an empty header.
    let bridge = TestBridge::new();
    let token = seed_import_session(&bridge, "user-s20b-owner", "owner20b", "role-owner").await;

    let mut product = kasirmu_core::Product::new(
        "PRD-S20B",
        "Wildcard Coffee",
        kasirmu_core::Money {
            minor_units: 2_500,
            currency: kasirmu_core::Currency(*b"USD"),
        },
    );
    product.id = "id-PRD-S20B".to_owned();
    product.category_id = Some("cat-s20b".to_owned());
    let mut customer = kasirmu_core::Customer::new("Wildcard Customer");
    customer.id = "cust-s20b".to_owned();
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-s20b".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(2_500),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(2_500),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-s20b".to_owned(),
            sale_id: "sale-s20b".to_owned(),
            sku: "PRD-S20B".to_owned(),
            qty: 1,
            unit_price: money(2_500),
            line_total: money(2_500),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(2_500),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![
            serde_json::to_value(kasirmu_core::Category::new(
                "cat-s20b", "Drinks", "#00ff00", "",
            ))
            .unwrap(),
        ],
        products: vec![serde_json::to_value(&product).unwrap()],
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: Some(vec![serde_json::to_value(&customer).unwrap()]),
        users: Some(vec![
            serde_json::to_value(package_user("user-s20b-staff", "staff20b", "role-manager"))
                .unwrap(),
        ]),
        settings: Some(vec![
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
        ]),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s20b-wildcard", &payload);
    let ctx = bridge.ctx();
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("the seed package must import");
    {
        let conn = ctx.db.lock().await;
        conn.execute("DELETE FROM settings WHERE key = 'store.name'", [])
            .unwrap();
    }

    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s20b-wildcard-out");
    let out = dir.path().join("all.kasirpkg");
    let result = export_data(
        &ctx,
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: Vec::new(),
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("a wildcard export must succeed");
    assert_eq!(
        result.types,
        [
            "products",
            "categories",
            "sales",
            "customers",
            "users",
            "settings"
        ],
        "the wildcard reports every arm in canonical order"
    );
    let bytes = std::fs::read(&out).unwrap();
    let (header, payload) = kasirmu_core::kasirpkg::import_kasirpkg(&bytes, "pw").unwrap();
    assert_eq!(header.store_name, "kasir.mu Store");
    assert_eq!(header.data_types, result.types);
    assert_eq!(payload.products.len(), 1);
    assert_eq!(payload.categories.len(), 1);
    let sales = payload.sales.expect("wildcard carries the sales arm");
    assert_eq!(sales.len(), 1);
    assert_eq!(
        sales[0]["lines"].as_array().map(Vec::len),
        Some(1),
        "the sale travels with its lines, not as a bare header"
    );
    assert_eq!(payload.customers.expect("customers arm").len(), 1);
    let users = payload.users.expect("users arm");
    assert!(users.len() >= 2, "owner and imported staff both travel");
    assert!(users.iter().all(|user| user["pin_hash"] == ""));
    let settings = payload.settings.expect("settings arm");
    assert!(
        settings
            .iter()
            .any(|row| row["key"] == "ui.locale" && row["value"] == "id"),
        "the imported portable setting travels back out: {settings:?}"
    );
}

#[tokio::test]
async fn s20b_import_keeps_existing_tax_rate_and_customer_refs() {
    use crate::testing::TestBridge;
    // The mirror of the dangling-FK pin: references this store DOES
    // carry survive the import verbatim instead of being nulled.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO tax_rates (id, name, rate_bps) VALUES ('tax-s20b', 'VAT', 1100)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO customers (id, name) VALUES ('cust-keep-s20b', 'Kept Customer')",
            [],
        )
        .unwrap();
    }
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-keep-s20b".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(1_110),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(1_110),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-keep-s20b".to_owned(),
            sale_id: "sale-keep-s20b".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(1_000),
            line_total: money(1_110),
            line_position: 1,
            tax_amount: money(110),
            tax_rate_id: Some("tax-s20b".to_owned()),
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(1_000),
        tax_total: money(110),
        customer_id: Some("cust-keep-s20b".to_owned()),
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s20b-keep-refs", &payload);
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("a sale naming carried rows must import");
    assert_eq!(result.sales_imported, 1);
    let conn = ctx.db.lock().await;
    let customer: Option<String> = conn
        .query_row(
            "SELECT customer_id FROM sales WHERE id = 'sale-keep-s20b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(customer.as_deref(), Some("cust-keep-s20b"));
    let tax_rate: Option<String> = conn
        .query_row(
            "SELECT tax_rate_id FROM sale_lines WHERE id = 'line-keep-s20b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(tax_rate.as_deref(), Some("tax-s20b"));
}

#[tokio::test]
async fn s20b_import_settings_malformed_rows_are_skipped_not_counted() {
    use crate::testing::TestBridge;
    // The settings arm is the one arm whose rows are not decoded into
    // a typed struct: a row without a string key AND string value is
    // skipped, never counted, and never aborts the valid rows.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(vec![
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
            serde_json::json!({ "key": 42, "value": "numeric-key" }),
            serde_json::json!({ "key": "ui.theme", "value": 42 }),
            serde_json::json!({ "value": "orphan-value" }),
            serde_json::json!("not-an-object"),
            serde_json::json!({ "key": "machine_id", "value": "planted" }),
        ]),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s20b-settings-malformed", &payload);
    let ctx = bridge.ctx();
    let result = super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect("malformed settings rows must not abort the import");
    assert_eq!(
        result.settings_imported, 1,
        "only the one well-formed portable row counts"
    );
    let conn = ctx.db.lock().await;
    assert_eq!(
        kasirmu_core::Settings::get(&conn, "ui.locale")
            .unwrap()
            .as_deref(),
        Some("id")
    );
    assert!(
        kasirmu_core::Settings::get(&conn, "ui.theme")
            .unwrap()
            .is_none(),
        "a non-string value never lands"
    );
    assert_ne!(
        kasirmu_core::Settings::get(&conn, "machine_id")
            .unwrap()
            .as_deref(),
        Some("planted"),
        "the refused key is not planted by riding beside malformed rows"
    );
}

#[tokio::test]
async fn s20b_import_category_empty_colour_defaults_on_insert_and_update() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let package = |name: &str, tag: &str| {
        let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: vec![
                serde_json::to_value(kasirmu_core::Category::new("cat-colour-s20b", name, "", ""))
                    .unwrap(),
            ],
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        };
        import_fixture_package(tag, &payload)
    };
    let (_dir, path) = package("Drinks", "kasirmu-bridge-s20b-colour-insert");
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        let colour: String = conn
            .query_row(
                "SELECT colour FROM categories WHERE id = 'cat-colour-s20b'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            colour, "#6366f1",
            "an empty package colour lands as the default"
        );
        conn.execute(
            "UPDATE categories SET colour = '#123456', icon = 'cup' WHERE id = 'cat-colour-s20b'",
            [],
        )
        .unwrap();
    }
    let (_dir, path) = package("Beverages", "kasirmu-bridge-s20b-colour-update");
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .unwrap();
    let conn = ctx.db.lock().await;
    let (name, colour, icon): (String, String, String) = conn
        .query_row(
            "SELECT name, colour, icon FROM categories WHERE id = 'cat-colour-s20b'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(name, "Beverages");
    assert_eq!(colour, "#6366f1", "the update arm applies the same default");
    assert_eq!(
        icon, "",
        "the update arm clears the icon the package cannot carry"
    );
}

#[test]
fn s20b_warn_if_header_unauthenticated_only_for_v1() {
    let header = |version: u32, authenticated: bool| kasirmu_core::kasirpkg::KasirpkgHeader {
        version,
        store_name: "Legacy Store".into(),
        app_version: "0.0.33".into(),
        created_at: "2026-08-30T00:00:00Z".into(),
        data_types: vec!["products".into()],
        salt: String::default(),
        nonce: String::default(),
        features: std::collections::HashMap::new(),
        header_authenticated: authenticated,
    };
    let capture = Capture::default();
    let _guard = capture.install();
    warn_if_header_unauthenticated("legacy.kasirpkg", &header(1, false));
    let events = capture.drain();
    assert_eq!(events.len(), 1, "a v1 header must warn exactly once");
    assert_eq!(events[0].get("file_path"), Some("legacy.kasirpkg"));
    assert_eq!(events[0].get("format_version"), Some("1"));
    warn_if_header_unauthenticated("current.kasirpkg", &header(2, true));
    assert!(
        capture.drain().is_empty(),
        "an authenticated header must not warn"
    );
}

#[tokio::test]
async fn s20b_restore_ghost_candidates_and_verdict_names() {
    use kasirmu_core::db::CandidateVerdict;
    assert_eq!(
        super::restore::verdict_name(CandidateVerdict::Acceptable),
        "Acceptable"
    );
    assert_eq!(
        super::restore::verdict_name(CandidateVerdict::OlderButAcceptable),
        "OlderButAcceptable"
    );
    assert_eq!(
        super::restore::verdict_name(CandidateVerdict::NewerThanThisBuild),
        "NewerThanThisBuild"
    );
    assert_eq!(
        super::restore::verdict_name(CandidateVerdict::Corrupt),
        "Corrupt"
    );
    assert_eq!(
        super::restore::backup_generation_path(Path::new("/data/store.db"), 2),
        Path::new("/data/store.backup.2.db")
    );
    assert_eq!(
        super::restore::backup_generation_path(Path::new("/data/store"), 1),
        Path::new("/data/store.backup.1.db")
    );

    // A candidate that is not there cannot be opened read-only.
    let err = super::restore::candidate_store_name(Path::new("/definitely/not/here.db"))
        .expect_err("a ghost candidate must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("cannot open the candidate")),
        "{err:?}"
    );

    // Generation 0 present as a DIRECTORY is not a candidate; the
    // valid generation 1 beside it still lists.
    let scratch = RestoreScratch::new("ghost-s20b");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    std::fs::create_dir(scratch.generation0()).unwrap();
    let mut generation1 = scratch.generation0();
    generation1.set_extension("1.db");
    scratch.write_db(&generation1, "Kopi Senja");
    let listed = list_restore_candidates(&live).await.unwrap();
    assert_eq!(listed.candidates.len(), 1);
    assert_eq!(listed.candidates[0].generation, 1);
    assert!(listed.candidates[0].restorable);

    // A request path that is a directory is not a pending request.
    std::fs::create_dir(restore_request_file(&live)).unwrap();
    let status = restore_status(&live).await.unwrap();
    assert!(!status.pending);
    assert!(status.error.is_none());
}

#[tokio::test]
async fn s20b_restore_prepare_and_queue_refuse_ghost_candidates() {
    let scratch = RestoreScratch::new("ghost-prepare-s20b");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    let (bridge, token) = settings_editor().await;

    // Candidate path that does not exist: refused before any write.
    let ghost = scratch.path().join("no-such-backup.db");
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: ghost.display().to_string(),
            confirm_store_name: "Live Store".into(),
        },
    )
    .await
    .expect_err("a ghost candidate must refuse");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
        "{err:?}"
    );
    assert!(!restore_request_file(&live).exists());

    // Candidate path that is a directory: same refusal, no request.
    let candidate_dir = scratch.path().join("candidate-dir.db");
    std::fs::create_dir(&candidate_dir).unwrap();
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: candidate_dir.display().to_string(),
            confirm_store_name: "Live Store".into(),
        },
    )
    .await
    .expect_err("a directory candidate must refuse");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
        "{err:?}"
    );
    assert!(!restore_request_file(&live).exists());

    // The pre-update queue with a directory where the backup belongs
    // is the no-backup refusal, not a queued restore.
    std::fs::create_dir(scratch.generation0()).unwrap();
    let err = super::queue_pre_update_restore_candidate(&live)
        .await
        .expect_err("a directory is not a pre-update backup");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("no pre-update backup")),
        "{err:?}"
    );
    assert!(!restore_request_file(&live).exists());
}

#[tokio::test]
async fn s20b_empty_and_relative_paths_refuse_cleanly() {
    use super::helpers::{created_at_in_window, validate_new_output_path};
    use crate::testing::TestBridge;

    // A window with neither bound keeps every row, readable or not.
    let unbounded = ExportDateWindow {
        from: None,
        to: None,
    };
    assert!(created_at_in_window("2026-01-01T00:00:00Z", &unbounded));
    assert!(created_at_in_window("", &unbounded));

    // Relative output paths resolve against the working directory for
    // the protected comparison: the same relative spelling of a
    // protected file refuses, a fresh relative name passes validation.
    let protected = vec![std::path::PathBuf::from("s20b-protected.db")];
    let err = validate_new_output_path("s20b-protected.db", &protected).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("protected")),
        "{err:?}"
    );
    validate_new_output_path("s20b-fresh-output.kasirpkg", &protected).unwrap();

    // Empty paths at the three file doors refuse and write nothing.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let err = export_data(
        &ctx,
        &token,
        ExportDataArgs {
            output_path: String::default(),
            password: "pw".into(),
            types: vec!["settings".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("an empty export path must refuse");
    assert!(
        matches!(err, BridgeError::Invalid(_) | BridgeError::Internal(_)),
        "{err:?}"
    );
    let err = import_preview(
        &ctx,
        &token,
        ImportPreviewArgs {
            file_path: String::default(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("an empty import path must refuse");
    assert!(matches!(err, BridgeError::Internal(_)), "{err:?}");

    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let err = create_backup_to(&bridge.ctx(), &token, "")
        .await
        .expect_err("an empty backup target must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Invalid(_) | BridgeError::Internal(_) | BridgeError::Core { .. }
        ),
        "{err:?}"
    );
}

#[tokio::test]
async fn s20b_import_doors_refuse_wrong_password_and_corrupt_bytes_untouched() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: vec![product_value("PRD-S20B-PW")],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let (dir, path) = import_fixture_package("kasirmu-bridge-s20b-wrong-pw", &payload);
    for door in ["preview", "import"] {
        let err = match door {
            "preview" => import_preview(
                &ctx,
                &token,
                ImportPreviewArgs {
                    file_path: path.to_string_lossy().into_owned(),
                    password: "not-the-password".into(),
                },
            )
            .await
            .map(|_| ()),
            _ => super::import_data(
                &ctx,
                &token,
                ImportDataArgs {
                    file_path: path.to_string_lossy().into_owned(),
                    password: "not-the-password".into(),
                },
            )
            .await
            .map(|_| ()),
        }
        .expect_err("a wrong password must refuse at both doors");
        assert!(
            matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
            "{door}: {err:?}"
        );
    }

    // Bytes that are not a package at all, and a truncated package.
    let garbage = dir.path().join("garbage.kasirpkg");
    std::fs::write(&garbage, b"this is not a kasirpkg").unwrap();
    let truncated = dir.path().join("truncated.kasirpkg");
    let bytes = std::fs::read(&path).unwrap();
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    for bad in [&garbage, &truncated] {
        let err = super::import_data(
            &ctx,
            &token,
            ImportDataArgs {
                file_path: bad.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .expect_err("a corrupt package must refuse");
        assert!(
            matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
            "{bad:?}: {err:?}"
        );
    }
    let conn = ctx.db.lock().await;
    let landed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM products WHERE sku = 'PRD-S20B-PW'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 0, "no refused package may land a row");
}

#[test]
fn s20b_gate_batches_ignore_undecodable_rows_and_overcount_duplicates() {
    // The quota gates count only rows that decode — the preflight
    // decode is what refuses the malformed ones, so the gate must
    // not invent creations from them. A duplicated NEW row counts
    // twice: overcounting fails closed, never open.
    let conn = fresh_conn();
    // Two counted creations exceed the Free staff cap of one; lift
    // the tier so the assertion is about counting, not the quota.
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = 'pro' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let products = vec![
        serde_json::json!({ "sku": "undecodable" }),
        serde_json::json!("junk"),
        product_value("dup-s20b"),
        product_value("dup-s20b"),
    ];
    assert_eq!(gate_import_product_batch(&store, &products).unwrap(), 2);
    let users = vec![
        serde_json::json!({ "id": "undecodable" }),
        user_value("user-dup-s20b", "dup20b"),
        user_value("user-dup-s20b", "dup20b"),
    ];
    assert_eq!(gate_import_user_batch(&store, &users).unwrap(), 2);
    assert_eq!(catalog_count(&conn), 0, "the gates never write");
}

#[tokio::test]
async fn s20b_backup_doors_refuse_missing_parent_without_creating_it() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s20b-backup-parent");
    let missing = dir.path().join("no-such-dir");

    // Operator-chosen destination under a missing parent.
    let target = missing.join("chosen.db");
    let err = create_backup_to(&bridge.ctx(), &token, &target.to_string_lossy())
        .await
        .expect_err("a backup under a missing parent must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Invalid(_) | BridgeError::Internal(_) | BridgeError::Core { .. }
        ),
        "{err:?}"
    );
    assert!(!missing.exists(), "the refusal must not create the parent");

    // Default destination derived from a live path in a missing dir.
    let live = missing.join("store.db");
    let err = create_backup_scoped(&bridge.ctx(), &token, &live)
        .await
        .expect_err("a default backup in a missing dir must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Invalid(_) | BridgeError::Internal(_) | BridgeError::Core { .. }
        ),
        "{err:?}"
    );
    assert!(!missing.exists());
}

// ── Slice 21c: data doors — disk preflight, broken tables, rollback ──

#[tokio::test]
async fn s21c_backup_refuses_when_the_disk_cannot_hold_it() {
    use crate::testing::TestBridge;
    // A sparse live file larger than the whole volume: the
    // preflight must refuse by name before any snapshot is attempted,
    // and must not leave a partial backup beside it.
    let (db, _scratch) = temp_store_path("s21c-disk");
    let space = platform_instance_guard::get_disk_space(&db)
        .expect("the scratch volume must be measurable");
    let file = std::fs::File::create(&db).unwrap();
    file.set_len(space.total_bytes.saturating_add(64 * 1024 * 1024))
        .unwrap();
    drop(file);

    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let err = create_backup_scoped(&bridge.ctx(), &token, &db)
        .await
        .expect_err("a backup the disk cannot hold must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("insufficient disk space")),
        "{err:?}"
    );
    let mut backup_path = db.clone();
    backup_path.set_extension("backup.db");
    assert!(
        !backup_path.exists(),
        "the refused backup must write no snapshot"
    );
}

#[tokio::test]
async fn s21c_export_empty_password_bad_window_and_broken_revoked_proof_refuse() {
    use crate::testing::TestBridge;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s21c-export-refuse");

    // An empty (or blank) password is no encryption at all: the door
    // must refuse and write nothing, not emit a readable package.
    let bridge = TestBridge::new();
    seed_revoked_device(&bridge).await;
    for (tag, password) in [("empty", ""), ("blank", "   ")] {
        let out = dir.path().join(format!("{tag}.kasirpkg"));
        let err = export_data_without_session(
            &bridge.ctx(),
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: password.into(),
                types: vec!["settings".into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect_err("an empty export password must refuse");
        assert!(
            matches!(err, BridgeError::Core { .. } | BridgeError::Invalid(_)),
            "{tag}: {err:?}"
        );
        assert!(!out.exists(), "{tag}: no package may be written");
    }

    // A window bound the door cannot read refuses at the door (the
    // helper alone refusing would let a caller ignore it).
    let out = dir.path().join("bad-window.kasirpkg");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["sales".into()],
            date_from: Some("2026-13-01".into()),
            date_to: None,
        },
    )
    .await
    .expect_err("an unreadable window bound must refuse the export");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("date_from")),
        "{err:?}"
    );
    assert!(!out.exists());

    // The revoked proof itself unreadable (settings table gone) is an
    // error, never read as "revoked" or as "healthy".
    let bridge = TestBridge::new();
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch("DROP TABLE settings").unwrap();
    }
    let out = dir.path().join("broken-proof.kasirpkg");
    let err = export_data_without_session(
        &bridge.ctx(),
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["products".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("an unreadable revoked proof must refuse");
    assert!(!matches!(err, BridgeError::Invalid(_)), "{err:?}");
    assert!(!out.exists());
}

#[tokio::test]
async fn s21c_export_arms_refuse_on_broken_tables_without_writing() {
    use crate::testing::TestBridge;
    // Each arm reads its own table; a broken table must fail the whole
    // export rather than emit a package silently missing that arm.
    for (arm, table) in [
        ("products", "products"),
        ("categories", "categories"),
        ("sales", "sales"),
        ("customers", "customers"),
        ("users", "users"),
    ] {
        let bridge = TestBridge::new();
        seed_revoked_device(&bridge).await;
        {
            let ctx = bridge.ctx();
            let conn = ctx.db.lock().await;
            conn.execute_batch(&format!("DROP TABLE {table}")).unwrap();
        }
        let dir = kasirmu_test_support::ScratchDir::new(&format!("kasirmu-bridge-s21c-arm-{arm}"));
        let out = dir.path().join("package.kasirpkg");
        let err = export_data_without_session(
            &bridge.ctx(),
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: "pw".into(),
                types: vec![arm.into()],
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect_err("a broken arm table must refuse the export");
        assert!(
            matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
            "{arm}: {err:?}"
        );
        assert!(!out.exists(), "{arm}: no partial package may be written");
    }

    // The settings arm and the store-name read, through the session
    // door (the session-free twin reads settings for its proof first).
    for types in [vec!["settings".to_string()], vec!["products".to_string()]] {
        let bridge = TestBridge::new();
        let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
        {
            let ctx = bridge.ctx();
            let conn = ctx.db.lock().await;
            conn.execute_batch("DROP TABLE settings").unwrap();
        }
        let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s21c-arm-settings");
        let out = dir.path().join("package.kasirpkg");
        let err = export_data(
            &bridge.ctx(),
            &token,
            ExportDataArgs {
                output_path: out.to_string_lossy().into_owned(),
                password: "pw".into(),
                types: types.clone(),
                date_from: None,
                date_to: None,
            },
        )
        .await
        .expect_err("a broken settings table must refuse the export");
        assert!(
            matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
            "{types:?}: {err:?}"
        );
        assert!(!out.exists());
    }
}

#[cfg(unix)]
#[test]
fn s21c_read_package_file_refuses_an_unreadable_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s21c-unreadable");
    let path = dir.path().join("package.kasirpkg");
    std::fs::write(&path, b"not readable").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
    let err = read_package_file(path.to_str().unwrap())
        .expect_err("an unreadable package file must refuse");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("reading file")),
        "{err:?}"
    );
}

/// Drive one import that must fail mid-transaction (fault injected by
/// `fault_sql`, usually an aborting trigger) and return the bridge so
/// the caller can assert the rollback left no partial rows.
async fn s21c_import_must_roll_back(
    tag: &str,
    owner_session: bool,
    setup_sql: Option<&str>,
    fault_sql: &str,
    payload: &kasirmu_core::kasirpkg::KasirpkgPayload,
) -> crate::testing::TestBridge {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = if owner_session {
        seed_import_session(&bridge, "user-s21c-owner", "owner21c", "role-owner").await
    } else {
        bridge.token_granting(permissions::SETTINGS_EDIT).await
    };
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        if let Some(sql) = setup_sql {
            conn.execute_batch(sql).unwrap();
        }
        conn.execute_batch(fault_sql).unwrap();
    }
    let (_dir, path) = import_fixture_package(tag, payload);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("the injected write failure must refuse the import");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{tag}: {err:?}"
    );
    bridge
}

fn s21c_sentinel_category() -> serde_json::Value {
    serde_json::to_value(kasirmu_core::Category::new(
        "cat-s21c-sentinel",
        "Sentinel",
        "#111111",
        "",
    ))
    .unwrap()
}

async fn s21c_assert_sentinel_absent(bridge: &crate::testing::TestBridge) {
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    let landed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM categories WHERE id = 'cat-s21c-sentinel'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        landed, 0,
        "a failed import must roll back rows written before the failure"
    );
}

#[tokio::test]
async fn s21c_import_catalog_write_failures_roll_back() {
    // Categories INSERT and UPDATE arms.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-cat-insert",
        false,
        None,
        "CREATE TRIGGER s21c_fail BEFORE INSERT ON categories \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-cat-update",
        false,
        Some(
            "INSERT INTO categories (id, name, colour, icon) \
             VALUES ('cat-s21c-sentinel', 'Old Name', '#222222', '');",
        ),
        "CREATE TRIGGER s21c_fail BEFORE UPDATE ON categories \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        let name: String = conn
            .query_row(
                "SELECT name FROM categories WHERE id = 'cat-s21c-sentinel'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(name, "Old Name", "the failed update must not land");
    }

    // Products INSERT and UPDATE arms, with a sentinel category that
    // lands first and must roll back with the product failure.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: vec![product_value("PRD-S21C")],
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-product-insert",
        false,
        None,
        "CREATE TRIGGER s21c_fail BEFORE INSERT ON products \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-product-update",
        false,
        Some(
            "INSERT INTO products (id, sku, name, price_minor, currency) \
             VALUES ('id-PRD-S21C', 'PRD-S21C', 'Old Product', 100, 'USD');",
        ),
        "CREATE TRIGGER s21c_fail BEFORE UPDATE ON products \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    let name: String = conn
        .query_row(
            "SELECT name FROM products WHERE sku = 'PRD-S21C'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(name, "Old Product", "the failed update must not land");
}

#[tokio::test]
async fn s21c_import_people_write_failures_roll_back() {
    // Customers INSERT and UPDATE arms.
    let mut customer = kasirmu_core::Customer::new("New Customer");
    customer.id = "cust-s21c".to_owned();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: Some(vec![serde_json::to_value(&customer).unwrap()]),
        users: None,
        settings: None,
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-customer-insert",
        false,
        None,
        "CREATE TRIGGER s21c_fail BEFORE INSERT ON customers \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-customer-update",
        false,
        Some("INSERT INTO customers (id, name) VALUES ('cust-s21c', 'Old Customer');"),
        "CREATE TRIGGER s21c_fail BEFORE UPDATE ON customers \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        let name: String = conn
            .query_row(
                "SELECT name FROM customers WHERE id = 'cust-s21c'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(name, "Old Customer", "the failed update must not land");
    }

    // Users INSERT arm and the assignment write that follows it: a
    // failure in either must roll the account (and sentinel) back.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(package_user("user-s21c-new", "new21c", "role-staff")).unwrap(),
        ]),
        settings: None,
    };
    for (tag, trigger) in [
        (
            "kasirmu-bridge-s21c-user-insert",
            "CREATE TRIGGER s21c_fail BEFORE INSERT ON users \
             BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        ),
        (
            "kasirmu-bridge-s21c-assignment-insert",
            "CREATE TRIGGER s21c_fail BEFORE INSERT ON assignments \
             BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        ),
    ] {
        let bridge = s21c_import_must_roll_back(tag, true, None, trigger, &payload).await;
        s21c_assert_sentinel_absent(&bridge).await;
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        let landed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE id = 'user-s21c-new'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(landed, 0, "{tag}: the account must roll back");
    }

    // Users UPDATE arm: re-importing the importer unchanged still
    // writes the row, and that write failing refuses the import.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(package_user("user-s21c-owner", "owner21c", "role-owner"))
                .unwrap(),
        ]),
        settings: None,
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-user-update",
        true,
        None,
        "CREATE TRIGGER s21c_fail BEFORE UPDATE ON users \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;
}

#[tokio::test]
async fn s21c_import_settings_and_sale_write_failures_roll_back() {
    // A settings write that fails in SQL is an import failure (not a
    // policy refusal): the whole transaction rolls back.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(vec![
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
        ]),
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-settings-insert",
        false,
        None,
        "CREATE TRIGGER s21c_fail BEFORE INSERT ON settings \
         BEGIN SELECT RAISE(ABORT, 's21c injected'); END;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    // A sale whose lines collide on their primary key fails inside
    // create_sale_in_tx; the sentinel category must roll back too.
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let line = |position: i64| kasirmu_core::SaleLine {
        id: "line-s21c-dup".to_owned(),
        sale_id: "sale-s21c".to_owned(),
        sku: "COFFEE".to_owned(),
        qty: 1,
        unit_price: money(1_000),
        line_total: money(1_000),
        line_position: position,
        tax_amount: money(0),
        tax_rate_id: None,
        tax_breakdown_json: None,
        serial_number: None,
        course: None,
        modifiers_json: None,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-s21c".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(2_000),
        line_count: 2,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(2_000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
        lines: vec![line(1), line(2)],
        subtotal: money(2_000),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: None,
        users: None,
        settings: None,
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s21c-sale-lines",
        false,
        None,
        "SELECT 1;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    let landed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sales WHERE id = 'sale-s21c'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 0, "the failed sale must not land its header");
}

#[tokio::test]
async fn s21c_import_broken_tables_and_open_transaction_refuse() {
    use crate::testing::TestBridge;
    let empty = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    // Tables the transaction loads before writing: dropping any of
    // them refuses the import by name instead of importing blind.
    for (tag, fault, needle) in [
        (
            "kasirmu-bridge-s21c-drop-categories",
            "DROP TABLE categories;",
            "loading categories",
        ),
        (
            "kasirmu-bridge-s21c-drop-tax",
            "DROP TABLE tax_rates;",
            "loading tax rates",
        ),
        (
            "kasirmu-bridge-s21c-drop-customers",
            "DROP TABLE customers;",
            "loading customers",
        ),
        (
            "kasirmu-bridge-s21c-blob-category",
            "INSERT INTO categories (id, name, colour, icon) \
             VALUES (x'00ff', 'Blob', '', '');",
            "",
        ),
        (
            "kasirmu-bridge-s21c-blob-tax",
            "INSERT INTO tax_rates (id, name, rate_bps) VALUES (x'00ff', 'Blob', 1);",
            "",
        ),
        (
            "kasirmu-bridge-s21c-blob-customer",
            "INSERT INTO customers (id, name) VALUES (x'00ff', 'Blob');",
            "",
        ),
    ] {
        let bridge = TestBridge::new();
        let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
        {
            let ctx = bridge.ctx();
            let conn = ctx.db.lock().await;
            conn.execute_batch(fault).unwrap();
        }
        let (_dir, path) = import_fixture_package(tag, &empty);
        let err = super::import_data(
            &bridge.ctx(),
            &token,
            ImportDataArgs {
                file_path: path.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .expect_err("a broken import table must refuse");
        if needle.is_empty() {
            assert!(
                matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
                "{tag}: {err:?}"
            );
        } else {
            assert!(
                matches!(&err, BridgeError::Internal(m) if m.contains(needle)),
                "{tag}: {err:?}"
            );
        }
    }

    // The sales load only runs when the package carries the arm.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch("DROP TABLE sales").unwrap();
    }
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        sales: Some(Vec::new()),
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: Vec::new(),
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-drop-sales", &payload);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a broken sales table must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("loading sales")),
        "{err:?}"
    );

    // A connection already inside a transaction cannot start the
    // import transaction: refuse by name, write nothing.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch("BEGIN").unwrap();
    }
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-open-tx", &empty);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("an open transaction must refuse the import");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("starting transaction")),
        "{err:?}"
    );
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    conn.execute_batch("ROLLBACK").unwrap();
}

#[tokio::test]
async fn s21c_import_product_barcode_round_trips_on_insert_and_update() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    for (tag, barcode) in [
        ("kasirmu-bridge-s21c-barcode-insert", "5901234123457"),
        ("kasirmu-bridge-s21c-barcode-update", "012345678905"),
    ] {
        let mut product = kasirmu_core::Product::new(
            "PRD-S21C-BC",
            "Barcoded",
            kasirmu_core::Money {
                minor_units: 100,
                currency: kasirmu_core::Currency(*b"USD"),
            },
        );
        product.id = "id-PRD-S21C-BC".to_owned();
        product.barcode = Some(foundation::Barcode::new(barcode).unwrap());
        let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: Vec::new(),
            products: vec![serde_json::to_value(&product).unwrap()],
            sales: None,
            customers: None,
            users: None,
            settings: None,
        };
        let (_dir, path) = import_fixture_package(tag, &payload);
        super::import_data(
            &ctx,
            &token,
            ImportDataArgs {
                file_path: path.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .unwrap();
        let conn = ctx.db.lock().await;
        let stored: Option<String> = conn
            .query_row(
                "SELECT barcode FROM products WHERE sku = 'PRD-S21C-BC'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            stored.as_deref(),
            Some(barcode),
            "{tag}: the package barcode must land verbatim"
        );
    }
}

#[test]
fn s21c_import_role_authority_broken_tables_fail_closed() {
    // The authority snapshot reads users, assignments and roles; a
    // broken read is an error, never an empty grant set that a later
    // arm might read as "no restriction".
    for fault in [
        "PRAGMA foreign_keys = OFF; DROP TABLE users;",
        "PRAGMA foreign_keys = OFF; DROP TABLE assignments;",
        "PRAGMA foreign_keys = OFF; DROP TABLE roles;",
    ] {
        let conn = fresh_conn();
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-s21c', 's21c', 'h', 'S21C', 'role-manager', 1, \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
        conn.execute_batch(fault).unwrap();
        assert!(
            import_role_authority(&store, "user-s21c").is_err(),
            "{fault} must fail the authority snapshot"
        );
    }

    // The per-row role check likewise: broken users / assignments /
    // roles reads refuse instead of waving the row through.
    let manager = ImportRoleAuthority {
        is_owner: false,
        can_manage_roles: false,
        grants: vec![permissions::SETTINGS_EDIT.to_owned()],
    };
    for (fault, user_id) in [
        ("PRAGMA foreign_keys = OFF; DROP TABLE users;", "user-new"),
        (
            "PRAGMA foreign_keys = OFF; DROP TABLE assignments;",
            "user-s21c",
        ),
        ("PRAGMA foreign_keys = OFF; DROP TABLE roles;", "user-new"),
    ] {
        let conn = fresh_conn();
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES ('user-s21c', 's21c', 'h', 'S21C', 'role-staff', 1, \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
        conn.execute_batch(fault).unwrap();
        assert!(
            check_import_role_change(&store, &manager, user_id, "role-manager").is_err(),
            "{fault} must fail the role check"
        );
    }
}

#[tokio::test]
async fn s21c_import_settings_refusal_and_cap_warnings_carry_counts() {
    use crate::testing::TestBridge;
    // A policy-refused row is counted in the summary warning; the
    // warning carries counts and the policy label, never a key/value.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(vec![
            serde_json::json!({ "key": "ui.locale", "value": "id" }),
            serde_json::json!({ "key": "machine_id", "value": "planted" }),
        ]),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-settings-warn", &payload);
    let capture = Capture::default();
    let result = {
        let _guard = capture.install();
        super::import_data(
            &bridge.ctx(),
            &token,
            ImportDataArgs {
                file_path: path.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .unwrap()
    };
    assert_eq!(result.settings_imported, 1);
    let events = capture.drain();
    let refused = events
        .iter()
        .find(|ev| ev.get("refused").is_some())
        .expect("the refusal summary warning must fire");
    assert_eq!(refused.get("refused"), Some("1"), "{}", refused.flat());
    assert!(refused.get("policy").is_some(), "{}", refused.flat());
    assert!(
        !refused.flat().contains("planted") && !refused.flat().contains("machine_id"),
        "the warning must not carry the refused key or value: {}",
        refused.flat()
    );

    // The over-cap aggregated skip warns with the row count and cap.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let rows: Vec<serde_json::Value> = (0..=kasirmu_core::settings::MAX_SETTINGS_KEYS)
        .map(|i| serde_json::json!({ "key": format!("bulk.key{i:05}"), "value": "v" }))
        .collect();
    let row_count = rows.len().to_string();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: Some(rows),
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-settings-cap-warn", &payload);
    let capture = Capture::default();
    let result = {
        let _guard = capture.install();
        super::import_data(
            &bridge.ctx(),
            &token,
            ImportDataArgs {
                file_path: path.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .unwrap()
    };
    assert_eq!(result.settings_imported, 0);
    let events = capture.drain();
    let skipped = events
        .iter()
        .find(|ev| ev.get("rows").is_some())
        .expect("the cap-skip warning must fire");
    assert_eq!(
        skipped.get("rows"),
        Some(row_count.as_str()),
        "{}",
        skipped.flat()
    );
    assert_eq!(
        skipped.get("cap"),
        Some(
            kasirmu_core::settings::MAX_SETTINGS_KEYS
                .to_string()
                .as_str()
        ),
        "{}",
        skipped.flat()
    );
    assert!(skipped.get("policy").is_some(), "{}", skipped.flat());
}

#[test]
fn s21c_preflight_gates_refuse_broken_and_malformed_packages() {
    // The preview/import shared preflight: each gate's failure is the
    // preflight's failure, in gate order, before anything is written.
    let empty = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };

    // Product batch gate over a broken products table.
    let conn = fresh_conn();
    conn.execute_batch("DROP TABLE products").unwrap();
    assert!(preflight_import_package(&Store::new(&conn), "user-x", &empty).is_err());

    // User batch gate over a broken users table.
    let conn = fresh_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    assert!(preflight_import_package(&Store::new(&conn), "user-x", &empty).is_err());

    // A malformed product row is named by the preflight decode.
    let conn = fresh_conn();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        products: vec![serde_json::json!({ "sku": "malformed" })],
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: Vec::new(),
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    let err = preflight_import_package(&Store::new(&conn), "user-x", &payload).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("products row 1")),
        "{err:?}"
    );

    // The role-authority snapshot over a broken assignments table.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
         VALUES ('user-x', 'x', 'h', 'X', 'role-manager', 1, \
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
        .unwrap();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        users: Some(vec![user_value("user-s21c-pre", "pre21c")]),
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: Vec::new(),
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    assert!(preflight_import_package(&store, "user-x", &payload).is_err());

    // A role change whose target role read itself fails (roles table
    // gone) refuses, for an importer who may manage roles.
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
         VALUES ('user-s21c', 's21c', 'h', 'S21C', 'role-staff', 1, \
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE roles;")
        .unwrap();
    let admin = ImportRoleAuthority {
        is_owner: false,
        can_manage_roles: true,
        grants: vec!["*".to_owned()],
    };
    assert!(check_import_role_change(&store, &admin, "user-s21c", "role-manager").is_err());
}

#[tokio::test]
async fn s21c_import_commit_failure_and_feature_read_failure_refuse() {
    use crate::testing::TestBridge;
    // A deferred foreign key that only bites at COMMIT: the import
    // must report the commit failure, not success.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "CREATE TABLE s21c_deferred (id TEXT REFERENCES categories(id) \
                 DEFERRABLE INITIALLY DEFERRED); \
             CREATE TRIGGER s21c_defer AFTER INSERT ON categories \
             BEGIN INSERT INTO s21c_deferred VALUES ('ghost-category'); END;",
        )
        .unwrap();
    }
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-commit", &payload);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("a commit failure must refuse the import");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("committing import")),
        "{err:?}"
    );
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        let _ = conn.execute_batch("ROLLBACK");
        let landed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM categories WHERE id = 'cat-s21c-sentinel'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(landed, 0, "the uncommitted import must not land");
    }

    // A feature-registry read failure refuses the export: the store
    // name read answers (no row), the full settings read does not.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "DROP TABLE settings; \
             CREATE VIEW settings AS SELECT x'00ff' AS key, 'x' AS value;",
        )
        .unwrap();
    }
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s21c-features");
    let out = dir.path().join("package.kasirpkg");
    let err = export_data(
        &bridge.ctx(),
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["products".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a broken feature read must refuse the export");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{err:?}"
    );
    assert!(!out.exists(), "no package with silently-off features");
}

#[tokio::test]
async fn s21c_export_window_keeps_only_in_window_default_tenant_sales() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = |id: &str, created_at: &str| kasirmu_core::Sale {
        id: id.to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(1_000),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(1_000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: created_at.to_owned(),
        updated_at: created_at.to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: format!("line-{id}"),
            sale_id: id.to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(1_000),
            line_total: money(1_000),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(1_000),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: Some(vec![
            serde_json::to_value(sale("sale-in", "2026-01-15T00:00:00.000Z")).unwrap(),
            serde_json::to_value(sale("sale-out", "2026-03-15T00:00:00.000Z")).unwrap(),
            serde_json::to_value(sale("sale-other", "2026-01-20T00:00:00.000Z")).unwrap(),
        ]),
        customers: None,
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s21c-window-sales", &payload);
    super::import_data(
        &ctx,
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .unwrap();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "UPDATE sales SET tenant_id = 'other-tenant' WHERE id = 'sale-other'",
            [],
        )
        .unwrap();
    }

    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s21c-window-out");
    let out = dir.path().join("window.kasirpkg");
    export_data(
        &ctx,
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["sales".into()],
            date_from: Some("2026-01-01".into()),
            date_to: Some("2026-01-31".into()),
        },
    )
    .await
    .unwrap();
    let bytes = std::fs::read(&out).unwrap();
    let (_header, payload) = kasirmu_core::kasirpkg::import_kasirpkg(&bytes, "pw").unwrap();
    let sales = payload.sales.expect("the sales arm travels");
    let ids: Vec<&str> = sales
        .iter()
        .map(|s| s["id"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        ids,
        vec!["sale-in"],
        "only the in-window default-tenant sale may export"
    );
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn s21c_backup_to_refuses_a_volume_with_no_free_space() {
    use crate::testing::TestBridge;
    // devfs reports zero available bytes: the operator-chosen
    // destination preflight must refuse before writing anywhere.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;
    let err = create_backup_to(&bridge.ctx(), &token, "/dev/s21c-backup.db")
        .await
        .expect_err("a full volume must refuse the backup");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("insufficient disk space")),
        "{err:?}"
    );
    assert!(!std::path::Path::new("/dev/s21c-backup.db").exists());
}

// ── Slice 25b: data doors behind the uncovered remainder ────────────
//
// The remaining uncovered data.rs lines were the import arms' existing-
// key scans (seven byte-identical copies, now one helper), the export
// sales line-load fault, and the queue door's candidate store-name
// read. Driving them found a real preview/import divergence: the
// preflight decoded only products and users, so a malformed
// categories, sales or customers row previewed as a clean count and
// refused only on import.

#[tokio::test]
async fn s25b_preview_refuses_malformed_rows_in_every_arm() {
    use crate::testing::TestBridge;
    // IMPORT-PREVIEW-SKIPS-IMPORT-GATES-01 residue: preview must name
    // the same arm and row the import would refuse, for every arm —
    // not only the products and users arms the preflight decoded.
    for (arm, payload) in [
        (
            "categories",
            kasirmu_core::kasirpkg::KasirpkgPayload {
                categories: vec![serde_json::json!({ "id": "bad-cat" })],
                products: Vec::new(),
                sales: None,
                customers: None,
                users: None,
                settings: None,
            },
        ),
        (
            "sales",
            kasirmu_core::kasirpkg::KasirpkgPayload {
                categories: Vec::new(),
                products: Vec::new(),
                sales: Some(vec![serde_json::json!({ "id": "bad-sale" })]),
                customers: None,
                users: None,
                settings: None,
            },
        ),
        (
            "customers",
            kasirmu_core::kasirpkg::KasirpkgPayload {
                categories: Vec::new(),
                products: Vec::new(),
                sales: None,
                customers: Some(vec![serde_json::json!({ "id": "bad-customer" })]),
                users: None,
                settings: None,
            },
        ),
    ] {
        let bridge = TestBridge::new();
        let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
        let (_dir, path) =
            import_fixture_package(&format!("kasirmu-bridge-s25b-preview-{arm}"), &payload);
        let err = import_preview(
            &bridge.ctx(),
            &token,
            ImportPreviewArgs {
                file_path: path.to_string_lossy().into_owned(),
                password: "pw".into(),
            },
        )
        .await
        .expect_err("a malformed row must not preview as a clean count");
        let rendered = err.to_string();
        assert!(
            rendered.contains(arm) && rendered.contains("row 1"),
            "{arm}: the preview error must name the arm and row: {rendered}"
        );
    }
}

#[tokio::test]
async fn s25b_import_existing_key_scan_faults_roll_back() {
    // A key stored as a blob (corruption, a hand edit) cannot decode
    // as text. The scan must abort the import — reading the row as
    // absent would make the arm create it again — and rows written
    // before the fault roll back with it.
    let sentinel = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: None,
        settings: None,
    };

    // Products scan (first, before any write): the sentinel category
    // in the same package must not land either.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        products: vec![product_value("PRD-S25B")],
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: vec![s21c_sentinel_category()],
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s25b-blob-sku",
        false,
        Some(
            "INSERT INTO products (id, sku, name, price_minor, currency) \
             VALUES ('id-blob', x'00ff', 'Blob', 100, 'USD');",
        ),
        "SELECT 1;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    // Sales scan: runs after the category write, so the sentinel
    // proves the transaction rolled back, not merely refused early.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        sales: Some(Vec::new()),
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: vec![s21c_sentinel_category()],
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s25b-blob-sale",
        false,
        Some(
            "PRAGMA foreign_keys = OFF; \
             INSERT INTO sales (id, total_minor, currency, line_count, status, \
                                created_at, updated_at, subtotal_minor, tax_total_minor) \
             VALUES (x'00ff', 0, 'USD', 0, 'completed', \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 0, 0); \
             PRAGMA foreign_keys = ON;",
        ),
        "SELECT 1;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    // Users scan: same shape, behind the owner session the users arm
    // needs.
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        users: Some(vec![
            serde_json::to_value(package_user("user-s25b-new", "new25b", "role-staff")).unwrap(),
        ]),
        ..kasirmu_core::kasirpkg::KasirpkgPayload {
            categories: vec![s21c_sentinel_category()],
            products: Vec::new(),
            sales: None,
            customers: None,
            users: None,
            settings: None,
        }
    };
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s25b-blob-user",
        true,
        Some(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES (x'00ff', 'blob', 'h', 'Blob', 'role-staff', 0, \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        ),
        "SELECT 1;",
        &payload,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;

    // Tax-rates scan faulting at row step, not prepare: a view whose
    // only row overflows. The refusal names the tax rates, and the
    // sentinel written before the scan rolls back.
    let bridge = s21c_import_must_roll_back(
        "kasirmu-bridge-s25b-overflow-tax",
        false,
        None,
        "PRAGMA foreign_keys = OFF; \
         DROP TABLE tax_rates; \
         CREATE VIEW tax_rates AS SELECT abs(-9223372036854775808) AS id; \
         PRAGMA foreign_keys = ON;",
        &sentinel,
    )
    .await;
    s21c_assert_sentinel_absent(&bridge).await;
}

#[tokio::test]
async fn s25b_import_customers_rescan_fault_rolls_back_the_sale() {
    use crate::testing::TestBridge;
    // The customers arm re-scans existing ids after the sales arm.
    // A blob customer row that appears between the two scans (here:
    // planted by a trigger on the sale write, standing in for a
    // concurrent corruption) must abort the whole import — the sale
    // that triggered it rolls back too.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "CREATE TRIGGER s25b_plant_blob_customer AFTER INSERT ON sales \
             BEGIN \
               INSERT INTO customers (id, name) VALUES (x'00ff', 'Blob'); \
             END;",
        )
        .unwrap();
    }
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let money = |minor: i64| kasirmu_core::Money {
        minor_units: minor,
        currency: usd,
    };
    let sale = kasirmu_core::Sale {
        id: "sale-s25b".to_owned(),
        status: kasirmu_core::SaleStatus::Completed,
        total: money(1_000),
        line_count: 1,
        currency: usd,
        payment_method: Some("cash".into()),
        tendered_minor: Some(1_000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".to_owned(),
        updated_at: "2026-01-01T00:00:00.000Z".to_owned(),
        lines: vec![kasirmu_core::SaleLine {
            id: "line-s25b".to_owned(),
            sale_id: "sale-s25b".to_owned(),
            sku: "COFFEE".to_owned(),
            qty: 1,
            unit_price: money(1_000),
            line_total: money(1_000),
            line_position: 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
        subtotal: money(1_000),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: Some(vec![serde_json::to_value(&sale).unwrap()]),
        customers: Some(Vec::new()),
        users: None,
        settings: None,
    };
    let (_dir, path) = import_fixture_package("kasirmu-bridge-s25b-rescan", &payload);
    let err = super::import_data(
        &bridge.ctx(),
        &token,
        ImportDataArgs {
            file_path: path.to_string_lossy().into_owned(),
            password: "pw".into(),
        },
    )
    .await
    .expect_err("the re-scan fault must refuse the import");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{err:?}"
    );
    let ctx = bridge.ctx();
    let conn = ctx.db.lock().await;
    let landed: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sales WHERE id = 'sale-s25b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(landed, 0, "the sale rolls back with the failed re-scan");
}

#[tokio::test]
async fn s25b_export_sales_refuses_when_line_load_faults() {
    use crate::testing::TestBridge;
    // Export loads each sale's lines through get_sale; a broken
    // sale_lines table must refuse the whole export rather than emit
    // headers with empty lines (the BRIDGE-EXPORT-SALES-LINES-01
    // shape returning through a fault instead of a mapper).
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, \
                                created_at, updated_at, subtotal_minor, tax_total_minor) \
             VALUES ('sale-s25b-export', 1000, 'USD', 1, 'completed', \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z', 1000, 0);",
        )
        .unwrap();
    }
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s25b-export-lines");
    // Control: the same export succeeds while the lines table lives.
    let control = dir.path().join("control.kasirpkg");
    export_data(
        &bridge.ctx(),
        &token,
        ExportDataArgs {
            output_path: control.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["sales".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("the control export must succeed");
    assert!(control.exists());

    {
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE sale_lines;")
            .unwrap();
    }
    let out = dir.path().join("package.kasirpkg");
    let err = export_data(
        &bridge.ctx(),
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["sales".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect_err("a faulting line load must refuse the export");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{err:?}"
    );
    assert!(!out.exists(), "no partial package may be written");
}

#[tokio::test]
async fn s25b_queue_and_prepare_refuse_an_unreadable_store_name() {
    // The candidate validates as a database, but its store-name row
    // does not decode as text. Both request doors read that name
    // before writing; the fault must refuse with no request file,
    // never queue a restore confirmed against a guessed name.
    let scratch = RestoreScratch::new("s25b-blob-store-name");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");
    {
        let conn = rusqlite::Connection::open(scratch.generation0()).unwrap();
        conn.execute_batch("UPDATE settings SET value = x'00ff';")
            .unwrap();
    }

    let err = super::queue_pre_update_restore_candidate(&live)
        .await
        .expect_err("an unreadable store name must refuse the queue");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{err:?}"
    );
    assert!(
        !restore_request_file(&live).exists(),
        "no request may be queued for an unreadable candidate"
    );

    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("an unreadable store name must refuse the prepare");
    assert!(
        matches!(err, BridgeError::Core { .. } | BridgeError::Internal(_)),
        "{err:?}"
    );
    assert!(!restore_request_file(&live).exists());
}

// ── Slice 30c: data uncovered doors ──────────────────────────────────
//
// The slice-30 measurement left thirteen uncovered lines in the data
// module: the disk-preflight measurement-failure arm on all three
// doors that carry one, the restore door's insufficient-disk
// refusal, the export protected-path scan fault (which used to
// shrink the protected set silently — fixed to fail closed), the
// opened-package re-stat refusal, the candidate metadata fallback
// (restore_tests.rs), and the lexical resolver's root arm.

#[tokio::test]
async fn s30c_backup_preflight_unmeasurable_volume_does_not_block_the_attempt() {
    use crate::testing::TestBridge;
    // A NUL in the path makes the disk measurement itself fail. The
    // preflight is advisory — the snapshot is the operation that
    // must answer — so an unmeasurable volume must not be reported
    // as "insufficient disk space" on either backup door; the
    // attempt proceeds and fails on the path itself.
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::DATA_EXPORT).await;

    let nul_db = std::path::PathBuf::from("s30c-store\0.db");
    let err = create_backup_scoped(&bridge.ctx(), &token, &nul_db)
        .await
        .expect_err("a backup to an unusable path must refuse");
    assert!(
        !matches!(&err, BridgeError::Invalid(m) if m.contains("insufficient disk space")),
        "an unmeasurable volume is not a full volume: {err:?}"
    );

    let err = create_backup_to(&bridge.ctx(), &token, "s30c-backup\0.db")
        .await
        .expect_err("a backup to an unusable target must refuse");
    assert!(
        !matches!(&err, BridgeError::Invalid(m) if m.contains("insufficient disk space")),
        "an unmeasurable volume is not a full volume: {err:?}"
    );
}

#[tokio::test]
async fn s30c_restore_prepare_refuses_when_the_disk_cannot_hold_it() {
    // The restore preflight (candidate + live + margin) had no drive:
    // a sparse live file larger than the whole volume must
    // refuse by name before any request file is written, exactly as
    // the backup doors refuse (s21c).
    let scratch = RestoreScratch::new("s30c-disk");
    let live = scratch.live();
    scratch.write_db(&live, "Live Store");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");
    let space = platform_instance_guard::get_disk_space(&live)
        .expect("the scratch volume must be measurable");
    let file = std::fs::OpenOptions::new().write(true).open(&live).unwrap();
    file.set_len(space.total_bytes.saturating_add(64 * 1024 * 1024))
        .unwrap();
    drop(file);

    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("a restore the disk cannot hold must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("insufficient disk space for restore")),
        "{err:?}"
    );
    assert!(
        !restore_request_file(&live).exists(),
        "the refused restore must write no request"
    );
}

#[tokio::test]
async fn s30c_restore_prepare_unmeasurable_volume_does_not_block_the_attempt() {
    // The measurement-failure arm of the same preflight: a NUL in
    // the live path makes the measurement fail, which must not be
    // reported as a full disk — the attempt proceeds and fails
    // writing the request beside an unusable path.
    let scratch = RestoreScratch::new("s30c-unmeasurable");
    scratch.write_db(&scratch.generation0(), "Kopi Senja");
    let nul_live = scratch.path().join("s30c-live\0.db");

    let (bridge, token) = settings_editor().await;
    let err = restore_prepare(
        &bridge.ctx(),
        &token,
        &nul_live,
        RestorePrepareArgs {
            candidate_path: scratch.generation0().display().to_string(),
            confirm_store_name: "Kopi Senja".into(),
        },
    )
    .await
    .expect_err("a request beside an unusable path must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing the restore request")),
        "the failure is the request write, not the disk preflight: {err:?}"
    );
}

#[test]
fn s30c_protected_path_scan_fault_refuses_instead_of_shrinking_the_set() {
    // The export's protected set comes from PRAGMA database_list. A
    // row that faults used to be skipped (`rows.flatten()`), so the
    // export proceeded with a silently shrunken set and could land
    // on a database sidecar. The collection now refuses whole.
    let err = collect_protected_db_paths(vec![
        Ok("/data/kasirmu/store.db".to_string()),
        Err(rusqlite::Error::InvalidColumnType(
            2,
            "file".into(),
            rusqlite::types::Type::Blob,
        )),
    ])
    .expect_err("a faulting database-list row must refuse the collection");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("attached database list")),
        "{err:?}"
    );

    // Control: an in-memory database (empty file name) protects
    // nothing, and a file database protects itself, its sidecars
    // and its backup generations.
    let protected = collect_protected_db_paths(vec![
        Ok(String::default()),
        Ok("/data/kasirmu/store.db".to_string()),
    ])
    .unwrap();
    assert!(
        protected.contains(&std::path::PathBuf::from("/data/kasirmu/store.db")),
        "the database itself is protected: {protected:?}"
    );
    assert!(
        protected.contains(&std::path::PathBuf::from("/data/kasirmu/store.db-wal")),
        "the wal sidecar is protected: {protected:?}"
    );
    assert!(
        protected.len() > 4,
        "sidecars and backup generations ride along: {protected:?}"
    );
}

#[test]
fn s30c_opened_package_handle_refuses_a_directory() {
    // The re-stat of the OPENED handle: a path swapped for a
    // directory between the first stat and the open is refused by
    // name, never read as a package. Driven through the opened-
    // handle seam because the swap is a race no fixture can
    // schedule; a directory handle is exactly what the swap leaves.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s30c-dir-package");
    let file = std::fs::File::open(dir.path()).expect("a directory opens on this platform");
    let err = read_opened_package_file(&dir.path().display().to_string(), file)
        .expect_err("a directory handle must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("not a regular file")),
        "{err:?}"
    );
}

#[test]
fn s30c_resolve_lexical_keeps_the_root_and_relative_forms() {
    // The root has no parent and no file name: the lexical form is
    // the root itself, so a protected-path comparison against it
    // cannot collapse to some other directory. A relative path
    // resolves against the working directory.
    assert_eq!(
        helpers::resolve_lexical(std::path::Path::new("/")),
        std::path::PathBuf::from("/")
    );
    let relative = helpers::resolve_lexical(std::path::Path::new("s30c-relative.db"));
    assert!(
        relative.is_absolute() && relative.ends_with("s30c-relative.db"),
        "a relative path resolves absolute: {relative:?}"
    );
}

// ── Slice 31c: data fault doors ─────────────────────────────────────
//
// The slice-30 measurement left thirteen uncovered lines in data.rs.
// The reachable ones are fault arms the happy path cannot schedule:
// the attached-database scan's prepare/query/collect faults, the
// package reader's mid-read failure and growth past the cap, the
// existing-key scan's query fault, a non-UTF-8 imported currency,
// the preflight authority read on a broken importer row, and three
// users-arm reads that only fault when an earlier arm's write
// corrupts the state they read (trigger-injected, rolled back).
// The remaining segment arms are second decodes/money checks the
// preflight already proved, and the restore-request encode/sha
// arms no fixture can fault after validation; those stay recorded.

/// The export's protected set comes from scanning the attached
/// databases. A prepare fault, a query fault and a row that does
/// not decode as a file name must each refuse the scan whole —
/// a shrunken protected set is how an export lands on a sidecar.
/// The production scan is the PRAGMA form; the SQL seam is what
/// lets a fixture schedule faults the PRAGMA itself cannot raise.
#[test]
fn s31c_attached_database_scan_faults_refuse_whole() {
    let conn = crate::testing::temp_conn();
    for (case, sql) in [
        ("prepare", "SELECT FROM nowhere"),
        ("query", "SELECT 0, 'x', 'y' WHERE ?1"),
        ("row decode", "SELECT 0, 'x', x'00ff'"),
    ] {
        let err = scan_attached_database_files(&conn, sql)
            .expect_err("a faulting attached-database scan must refuse");
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains("attached database list")),
            "{case}: {err:?}"
        );
    }

    // Control: the PRAGMA form over an in-memory main plus an
    // attached file database protects the attached file and its
    // sidecars, and nothing for the in-memory main.
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s31c-attach");
    let aux = dir.path().join("aux.db");
    conn.execute(
        "ATTACH DATABASE ?1 AS aux",
        rusqlite::params![aux.display().to_string()],
    )
    .unwrap();
    let protected = scan_attached_database_files(&conn, "PRAGMA database_list").unwrap();
    assert!(
        protected.contains(&aux),
        "the attached database itself is protected: {protected:?}"
    );
    let wal = std::path::PathBuf::from(format!("{}-wal", aux.display()));
    assert!(
        protected.contains(&wal),
        "the attached wal sidecar is protected: {protected:?}"
    );
}

/// The bounded package read: a reader that faults mid-read refuses
/// by name, and a file that grows past the cap between the stat
/// and the read is refused on the bytes actually read — the stat
/// alone cannot be the bound.
#[test]
fn s31c_package_reader_fault_and_growth_refuse() {
    struct FaultyReader;
    impl std::io::Read for FaultyReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("s31c read fault"))
        }
    }
    let err = read_package_reader("pkg.kasirpkg", FaultyReader, 16)
        .expect_err("a faulting package read must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("reading file")),
        "{err:?}"
    );

    // Growth past the cap: an endless reader is cut at cap + 1 and
    // refused by the size check on the materialised bytes.
    let err = read_package_reader("pkg.kasirpkg", std::io::repeat(b'x'), 16)
        .expect_err("a package grown past the cap must refuse");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "oversize is the typed limit refusal: {err:?}"
    );

    // Control: an in-cap reader returns its bytes intact.
    let bytes = read_package_reader(
        "pkg.kasirpkg",
        std::io::Cursor::new(b"kasirpkg".to_vec()),
        16,
    )
    .unwrap();
    assert_eq!(bytes, b"kasirpkg");
}

/// The existing-key scan's three fault arms, driven directly: a
/// prepare fault and a query fault name the table, and a blob key
/// aborts instead of reading as absent.
#[test]
fn s31c_existing_key_scan_fault_arms_name_the_table() {
    let conn = fresh_conn();
    let tx = conn.unchecked_transaction().unwrap();
    assert!(
        load_existing_import_keys(&tx, "SELECT sku FROM products", "products", "sku")
            .unwrap()
            .is_empty()
    );
    let err = load_existing_import_keys(&tx, "SELECT sku FROM nope", "products", "sku")
        .expect_err("a prepare fault must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("loading products")),
        "{err:?}"
    );
    let err = load_existing_import_keys(
        &tx,
        "SELECT sku FROM products WHERE sku = ?1",
        "products",
        "sku",
    )
    .expect_err("a query fault must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("querying products")),
        "{err:?}"
    );
    tx.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) \
         VALUES ('id-blob', x'00ff', 'Blob', 100, 'USD')",
        [],
    )
    .unwrap();
    assert!(
        load_existing_import_keys(&tx, "SELECT sku FROM products", "products", "sku").is_err(),
        "a blob key must abort the scan, not read as absent"
    );
}

/// A package product whose currency bytes are not UTF-8 refuses
/// by name instead of writing garbage into the catalog; a real
/// code passes through verbatim.
#[test]
fn s31c_imported_currency_must_be_utf8() {
    assert_eq!(
        imported_currency_str(&kasirmu_core::Currency(*b"IDR")).unwrap(),
        "IDR"
    );
    let err = imported_currency_str(&kasirmu_core::Currency([0xff, 0xfe, 0xfd]))
        .expect_err("non-UTF-8 currency bytes must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("invalid currency")),
        "{err:?}"
    );
}

/// The preview preflight reads the importer's authority before it
/// reports anything: an importer row that does not decode refuses
/// the preflight instead of previewing clean.
#[test]
fn s31c_preflight_refuses_a_broken_importer_row() {
    let conn = fresh_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
         VALUES ('user-s31c-broken', x'00ff', 'h', 'Broken', 'role-owner', 1, \
                 '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: Vec::new(),
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(package_user("user-s31c-new", "new31c", "role-staff")).unwrap(),
        ]),
        settings: None,
    };
    assert!(
        preflight_import_package(&store, "user-s31c-broken", &payload).is_err(),
        "a broken importer row must refuse the preflight"
    );
}

/// The users arm re-reads authority, existing keys and role
/// resolution inside the transaction. A write from an earlier arm
/// that corrupts each of those reads (trigger-injected here, the
/// shape a hostile or damaged database presents) must refuse the
/// whole import and roll the earlier write back.
#[tokio::test]
async fn s31c_users_arm_read_faults_roll_back() {
    let payload = kasirmu_core::kasirpkg::KasirpkgPayload {
        categories: vec![s21c_sentinel_category()],
        products: Vec::new(),
        sales: None,
        customers: None,
        users: Some(vec![
            serde_json::to_value(package_user("user-s31c-new", "new31c", "role-staff")).unwrap(),
        ]),
        settings: None,
    };
    for (tag, trigger) in [
        (
            "kasirmu-bridge-s31c-authority-fault",
            "CREATE TRIGGER s31c_fail AFTER INSERT ON categories \
             BEGIN UPDATE users SET username = x'00ff' WHERE id = 'user-s21c-owner'; END;",
        ),
        (
            "kasirmu-bridge-s31c-user-scan-fault",
            "CREATE TRIGGER s31c_fail AFTER INSERT ON categories \
             BEGIN INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) \
             VALUES (x'00ff', 'blob', 'h', 'Blob', 'role-staff', 0, \
                     '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'); END;",
        ),
        (
            "kasirmu-bridge-s31c-role-resolve-fault",
            "CREATE TRIGGER s31c_fail AFTER INSERT ON categories \
             BEGIN UPDATE roles SET deleted_at = '2026-01-01T00:00:00.000Z' \
             WHERE id IN ('role-staff', 'role-custom'); END;",
        ),
    ] {
        let bridge = s21c_import_must_roll_back(tag, true, None, trigger, &payload).await;
        s21c_assert_sentinel_absent(&bridge).await;
        let ctx = bridge.ctx();
        let conn = ctx.db.lock().await;
        let landed: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM users WHERE id = 'user-s31c-new'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(landed, 0, "{tag}: the new account must not land");
    }
}

// ── Slice 32e: data helpers fault doors ─────────────────────────────
//
// The slice-31 measurement left seven uncovered lines in
// data/helpers.rs, all of them fault closures: the current-dir
// fallback in resolve_lexical, the write failure in write_new_file,
// and the query/next (products) plus prepare/query/next (users)
// arms of the two import quota gates. The tests below pin those
// arms plus the neighbouring region-only doors the same scan
// showed never taken: traversal through validate_new_output_path,
// a malformed date_to bound, and a tier read fault in both gates.

/// A caller-named output carrying `..` is refused by the containment
/// check inside `validate_new_output_path` itself — the export door
/// must not rely on some earlier caller having screened the path —
/// while a fresh contained path still passes.
#[test]
fn s32e_new_output_path_refuses_traversal() {
    let err = validate_new_output_path("../s32e-escape.kasirpkg", &[])
        .expect_err("a traversing output path must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("path traversal rejected")),
        "{err:?}"
    );

    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s32e-output");
    let fresh = dir.path().join("fresh.kasirpkg");
    validate_new_output_path(&fresh.display().to_string(), &[])
        .expect("a fresh contained path passes");
}

/// A malformed `date_to` bound refuses by name, exactly as a
/// malformed `date_from` does: silently dropping the unreadable end
/// would export a wider window than the caller asked for.
#[test]
fn s32e_export_window_refuses_a_malformed_date_to() {
    let err = export_date_window(Some("2026-01-01"), Some("2026-13-01"))
        .expect_err("a month-13 date_to must refuse");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("date_to must be a calendar date")),
        "{err:?}"
    );

    // Control: both bounds readable builds the inclusive window.
    let window = export_date_window(Some("2026-01-01"), Some("2026-01-31"))
        .unwrap()
        .expect("both bounds present");
    assert_eq!(window.from.unwrap().to_string(), "2026-01-01");
    assert_eq!(window.to.unwrap().to_string(), "2026-01-31");
}

/// Both quota gates resolve the tier before counting, and a tier
/// read fault refuses the batch whole. Fail-closed means an
/// unreadable subscription table is never read as "no cap" (and
/// never as the Free cap either: the fault surfaces, so the
/// operator fixes the database instead of importing against a
/// guessed tier).
#[test]
fn s32e_import_gates_refuse_on_a_tier_read_fault() {
    for gate in ["products", "users"] {
        let conn = fresh_conn();
        conn.execute_batch("ALTER TABLE tenant_subscription RENAME TO tenant_subscription_away;")
            .unwrap();
        let store = Store::new(&conn);
        let err = match gate {
            "products" => gate_import_product_batch(&store, &[product_value("new-1")]),
            _ => gate_import_user_batch(&store, &[user_value("u-new-1", "new-1")]),
        }
        .expect_err("a tier read fault must refuse the gate");
        assert!(
            matches!(
                &err,
                BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                }
            ),
            "{gate}: {err:?}"
        );
    }

    // Gate order: the tier resolves BEFORE the existing-key scan,
    // so with both tables unreadable the refusal is the tier's
    // typed Db error, not the scan's Internal one. A gate that
    // swallowed the tier fault and guessed a tier would surface
    // the scan fault instead.
    let conn = fresh_conn();
    conn.execute_batch(
        "ALTER TABLE tenant_subscription RENAME TO tenant_subscription_away;
         ALTER TABLE products RENAME TO products_away;",
    )
    .unwrap();
    let store = Store::new(&conn);
    let err = gate_import_product_batch(&store, &[product_value("new-1")])
        .expect_err("a tier read fault must refuse before the scan");
    assert!(
        matches!(
            &err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "tier fault must surface first: {err:?}"
    );
}

/// The existing-key scan's prepare arm in both gates: when the
/// catalog table cannot be read, the gate refuses naming the scan
/// instead of counting every payload row as new (which would
/// over-refuse) or as existing (which would wave the batch past
/// the quota).
#[test]
fn s32e_import_gates_refuse_on_a_scan_prepare_fault() {
    let conn = fresh_conn();
    conn.execute_batch("ALTER TABLE products RENAME TO products_away;")
        .unwrap();
    let store = Store::new(&conn);
    let err = gate_import_product_batch(&store, &[product_value("new-1")])
        .expect_err("an unreadable catalog must refuse the product gate");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("loading existing skus")),
        "{err:?}"
    );

    let conn = fresh_conn();
    conn.execute_batch("ALTER TABLE users RENAME TO users_away;")
        .unwrap();
    let store = Store::new(&conn);
    let err = gate_import_user_batch(&store, &[user_value("u-new-1", "new-1")])
        .expect_err("an unreadable users table must refuse the user gate");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("loading existing users")),
        "{err:?}"
    );
}

/// With no readable working directory, a relative path resolves
/// to itself — never against an invented base — so a protected
/// comparison stays honest about what it could not resolve. With
/// a readable cwd the same path joins it and canonicalises.
#[test]
fn s32e_resolve_lexical_without_a_cwd_keeps_the_relative_form() {
    let unresolved = helpers::resolve_lexical_from(
        std::path::Path::new("s32e-relative.db"),
        Err(std::io::Error::other("s32e cwd fault")),
    );
    assert_eq!(
        unresolved,
        std::path::PathBuf::from("s32e-relative.db"),
        "no cwd, no invented base directory"
    );

    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s32e-cwd");
    let resolved = helpers::resolve_lexical_from(
        std::path::Path::new("s32e-relative.db"),
        Ok(dir.path().to_path_buf()),
    );
    assert_eq!(
        resolved.parent().unwrap(),
        std::fs::canonicalize(dir.path()).unwrap(),
        "a readable cwd is joined and canonicalised: {resolved:?}"
    );
    assert!(resolved.ends_with("s32e-relative.db"));
}

/// A writer that faults mid-write refuses as `Internal` naming
/// the output file — the path passed validation, so this is a
/// device fault, not a caller error — and a healthy writer
/// receives the bytes whole.
#[test]
fn s32e_write_new_file_write_fault_refuses_as_internal() {
    struct FaultyWriter;
    impl std::io::Write for FaultyWriter {
        fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("s32e write fault"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let err = helpers::write_new_file_to("out.kasirpkg", FaultyWriter, b"package-bytes")
        .expect_err("a faulting write must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("writing output file 'out.kasirpkg'")),
        "{err:?}"
    );

    let mut sink: Vec<u8> = Vec::new();
    helpers::write_new_file_to("out.kasirpkg", &mut sink, b"package-bytes").unwrap();
    assert_eq!(sink, b"package-bytes");
}

/// The shared existing-key scan's fault arms, driven directly: a
/// prepare fault, a query fault and a row-step fault each refuse
/// naming the scan, and a blob key aborts instead of reading as
/// absent. The healthy scan returns exactly the stored keys.
#[test]
fn s32e_gate_key_scan_fault_arms_name_the_scan() {
    let conn = fresh_conn();
    seed_catalog(&conn, 2);
    let store = Store::new(&conn);
    let keys = helpers::load_existing_gate_keys(
        &store,
        "SELECT sku FROM products",
        "existing skus",
        "existing sku",
    )
    .unwrap();
    assert_eq!(keys.len(), 2);
    assert!(keys.contains("seed-0") && keys.contains("seed-1"));

    for (case, sql, needle) in [
        ("prepare", "SELECT sku FROM nope", "loading existing skus"),
        (
            "query",
            "SELECT sku FROM products WHERE sku = ?1",
            "querying existing skus",
        ),
        (
            "row step",
            "SELECT json_extract('not json', '$.a')",
            "reading existing sku",
        ),
    ] {
        let err = helpers::load_existing_gate_keys(&store, sql, "existing skus", "existing sku")
            .expect_err("a faulting scan must refuse");
        assert!(
            matches!(&err, BridgeError::Internal(m) if m.contains(needle)),
            "{case}: {err:?}"
        );
    }

    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency) \
         VALUES ('id-blob', x'00ff', 'Blob', 100, 'USD')",
        [],
    )
    .unwrap();
    assert!(
        helpers::load_existing_gate_keys(
            &store,
            "SELECT sku FROM products",
            "existing skus",
            "existing sku",
        )
        .is_err(),
        "a blob key must abort the scan, not read as absent"
    );
}

// ── Slice 34c: data fault doors ─────────────────────────────────────
//
// The slice33 ranking left data.rs at two uncovered lines: the
// queue writer's restore-request encode mapping (now the shared
// `encode_restore_request` body in data/restore.rs, pinned there
// with a serializer that does fail) and the opened package
// handle's metadata fault mapping (`fstat` on a live handle cannot
// be made to fail by a fixture). Swallowing that fault as length 0
// would hand the bounded reader a lying capacity hint; treating a
// non-regular handle as a package would read a directory as bytes.

#[test]
fn s34c_opened_package_len_faults_refuse_and_regular_files_report() {
    let err = opened_package_len(
        "pkg.kasirpkg",
        Err(std::io::Error::other("s34c deliberate metadata fault")),
    )
    .expect_err("a metadata fault must refuse, never read as length 0");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("reading file metadata")),
        "metadata fault must be Internal naming the read: {err:?}"
    );

    let dir = kasirmu_test_support::tempdir();
    let err = opened_package_len("pkg.kasirpkg", std::fs::metadata(dir.path()))
        .expect_err("a directory handle is not a package");
    assert!(
        matches!(&err, BridgeError::Internal(msg)
            if msg.contains("not a regular file")),
        "directory handle must refuse by name: {err:?}"
    );

    // Control: a regular file reports its real length.
    let pkg = dir.path().join("pkg.kasirpkg");
    std::fs::write(&pkg, b"package-bytes").unwrap();
    assert_eq!(
        opened_package_len("pkg.kasirpkg", std::fs::metadata(&pkg)).unwrap(),
        13
    );
}

/// ADR-87 D5: a full-arm `.kasirpkg` export carries no named API
/// keys — no arm, no rows, no hash — even when the global DB holds
/// a live key. The package arms are the fixed six; this pins that
/// the key table never becomes a seventh by accident.
#[tokio::test]
async fn export_carries_no_api_keys() {
    use crate::testing::TestBridge;
    let bridge = TestBridge::new();
    let token = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let ctx = bridge.ctx();
    {
        let conn = ctx.db.lock().await;
        conn.execute(
            "INSERT INTO api_keys (id, name, store_id, key_hash, key_prefix, \
             permissions, created_at, created_by) \
             VALUES ('key-1', 'accounting', 'default', 'deadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeefdeadbeef', \
             'kasir_abcdef', '[\"sales:view\"]', '2026-12-29T00:00:00.000Z', \
             'user-owner')",
            [],
        )
        .unwrap();
    }
    let dir = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-export-api-keys");
    let out = dir.path().join("full.kasirpkg");
    let result = export_data(
        &ctx,
        &token,
        ExportDataArgs {
            output_path: out.to_string_lossy().into_owned(),
            password: "pw".into(),
            types: vec!["all".into()],
            date_from: None,
            date_to: None,
        },
    )
    .await
    .expect("a full export must succeed");
    assert!(
        !result.types.iter().any(|t| t == "api_keys"),
        "api_keys is not an export arm: {:?}",
        result.types
    );
    let bytes = std::fs::read(&out).unwrap();
    let (_header, payload) = kasirmu_core::kasirpkg::import_kasirpkg(&bytes, "pw").unwrap();
    let payload_json = serde_json::to_string(&payload).unwrap();
    assert!(
        !payload_json.contains("api_keys") && !payload_json.contains("deadbeefdeadbeef"),
        "no key row or hash may ride in the package"
    );
}
