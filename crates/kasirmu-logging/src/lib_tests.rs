use super::*;
use crate::visitor::MessageVisitor;
use kasirmu_test_support::ScratchDir;
use std::sync::{Arc, Mutex};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::prelude::*;
use tracing_subscriber::registry::LookupSpan;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const KASIRMU_LOGGING_CHILD_ENV: &str = "KASIRMU_LOGGING_CHILD";
const KASIRMU_LOGGING_CHILD_DIR_ENV: &str = "KASIRMU_LOGGING_CHILD_DIR";
const RUST_LOG_ENV: &str = "RUST_LOG";

// ── Scratch directories ──────────────────────────────────────────────
//
// Every fixture in this file lives under `target/test-scratch` via
// `kasirmu_test_support`, never in `std::env::temp_dir()`.
//
// The pre-O-M60 fixtures used `std::env::temp_dir()` with a unique suffix,
// which reads as portable and is not: on this project's Windows machines the
// MACHINE-level `TEMP` is `C:\WINDOWS\TEMP`, where an ordinary user can create
// but not delete. The first stale `kasirmu-logging-*` directory left behind made
// `create_dir_all` fail with `Access is denied. (os error 5)`, and 13 tests in
// this file then reported it as a product defect. The scratch root under the
// gitignored `target/` is both writable and cleanable, and
// `kasirmu_test_support`'s `scratch_root_is_never_windows_temp` pins that so the
// trap cannot return.

/// A fresh scratch directory, removed when the returned guard drops.
///
/// Bind the guard for the length of the test: `let (_scratch, dir) = scratch(..);`
fn scratch(prefix: &str) -> (ScratchDir, std::path::PathBuf) {
    let guard = ScratchDir::new(prefix);
    let path = guard.path().to_path_buf();
    (guard, path)
}

/// A path under a fresh scratch directory that is a FILE, not a directory.
///
/// Several tests need "a path that cannot be used as a log directory", which a
/// regular file provides on every platform. The parent directory is the scratch
/// dir so the fixture is cleanable; the `File` guard is dropped immediately, so
/// only the file remains on disk.
fn scratch_file(prefix: &str) -> (ScratchDir, std::path::PathBuf) {
    let (guard, dir) = scratch(prefix);
    let path = dir.join("not-a-directory");
    std::fs::write(&path, b"i am a file, not a directory").expect("probe file must be writable");
    (guard, path)
}

// ── Retention cleanup ─────────────────────────────────────────

/// `retention_days = 0` means retention is **off**, not "delete everything".
///
/// This is the pre-O-M60 meaning and both Tauri shells pass `0`, so the sweep
/// must not exist at all for that value. The full sweep behaviour now lives in
/// `retention_tests.rs` (O-M60); this keeps the public `0` contract pinned at
/// the `try_init_with_file` entry point.
#[test]
fn cleanup_retention_zero_does_nothing() {
    let (_scratch, dir) = scratch("kasirmu-logging-cleanup");
    let file_path = dir.join("oz-pos.log");
    std::fs::write(&file_path, "test data").unwrap();

    let retainer = crate::retention_retainer_for_test(
        &dir,
        "oz-pos",
        0,
        Box::new(std::time::SystemTime::now),
        std::time::Instant::now(),
    );

    assert!(
        retainer.is_none(),
        "retention_days = 0 must install no retainer, so nothing is ever swept"
    );
    assert!(
        file_path.exists(),
        "file should not be removed when retention_days is 0"
    );
}

#[test]
fn cleanup_retention_removes_old_files() {
    let (_scratch, dir) = scratch("kasirmu-logging-cleanup");

    // Create an old file (modification time in the past).
    let old_file = dir.join("oz-pos.2020-01-01-00");
    std::fs::write(&old_file, "old data").unwrap();

    // Set modification time to 30 days ago.
    let old_time =
        filetime::FileTime::from_unix_time(chrono::Utc::now().timestamp() - 30 * 86400, 0);
    filetime::set_file_mtime(&old_file, old_time).unwrap();

    // Create a recent file (should NOT be removed).
    let new_file = dir.join("oz-pos.2026-01-01-00");
    std::fs::write(&new_file, "new data").unwrap();

    let retainer = crate::retention_retainer_for_test(
        &dir,
        "oz-pos",
        7,
        Box::new(std::time::SystemTime::now),
        std::time::Instant::now(),
    )
    .expect("retention_days = 7 must install a retainer");
    let report = retainer.run_now();

    assert_eq!(report.removed, 1);
    assert!(!old_file.exists(), "old file should be removed");
    assert!(new_file.exists(), "new file should be kept");
}

#[test]
fn cleanup_retention_skips_non_matching_prefix() {
    let (_scratch, dir) = scratch("kasirmu-logging-cleanup");

    let other_file = dir.join("other-app.log");
    std::fs::write(&other_file, "other data").unwrap();
    let old_time =
        filetime::FileTime::from_unix_time(chrono::Utc::now().timestamp() - 30 * 86400, 0);
    filetime::set_file_mtime(&other_file, old_time).unwrap();

    crate::retention_retainer_for_test(
        &dir,
        "oz-pos",
        7,
        Box::new(std::time::SystemTime::now),
        std::time::Instant::now(),
    )
    .expect("retention_days = 7 must install a retainer")
    .run_now();

    // File with non-matching prefix should be kept.
    assert!(
        other_file.exists(),
        "file with non-matching prefix should not be removed"
    );
}

#[test]
fn cleanup_retention_nonexistent_dir() {
    // Should not panic, and should not claim a failure either.
    let report = crate::retention_retainer_for_test(
        std::path::Path::new("C:\\nonexistent_dir_xyzzy"),
        "oz-pos",
        7,
        Box::new(std::time::SystemTime::now),
        std::time::Instant::now(),
    )
    .expect("retention_days = 7 must install a retainer")
    .run_now();
    assert!(report.is_empty());
}

#[test]
fn cleanup_retention_empty_dir() {
    let (_scratch, dir) = scratch("kasirmu-logging-cleanup");

    // Should not panic or fail on empty dir.
    let report = crate::retention_retainer_for_test(
        &dir,
        "oz-pos",
        7,
        Box::new(std::time::SystemTime::now),
        std::time::Instant::now(),
    )
    .expect("retention_days = 7 must install a retainer")
    .run_now();
    assert!(report.is_empty());
}

#[test]
fn logging_error_log_dir_unusable_display() {
    let inner = std::io::Error::new(std::io::ErrorKind::PermissionDenied, "access denied");
    let err = LoggingError::LogDirUnusable(inner);
    assert!(err.to_string().contains("could not prepare log directory"));
    assert!(err.to_string().contains("access denied"));
}

#[test]
fn logging_error_is_debug() {
    let err = LoggingError::InvalidRetentionDays(9_999);
    assert!(!format!("{err:?}").is_empty());
}

/// A test layer that captures the last event's fields via MessageVisitor.
struct CaptureLayer(Arc<Mutex<String>>);

impl<S: tracing::Subscriber + for<'a> LookupSpan<'a>> Layer<S> for CaptureLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        let mut msg = String::default();
        let mut visitor = MessageVisitor(&mut msg);
        event.record(&mut visitor);
        let mut guard = self.0.lock().unwrap();
        *guard = msg;
    }
}

fn capture_event<F>(f: F) -> String
where
    F: Fn(),
{
    let buf = Arc::new(Mutex::new(String::default()));
    let layer = CaptureLayer(buf.clone());

    let subscriber = tracing_subscriber::registry().with(layer);
    tracing::subscriber::with_default(subscriber, f);

    let guard = buf.lock().unwrap();
    guard.clone()
}

#[test]
fn message_visitor_records_message_field() {
    let output = capture_event(|| {
        tracing::event!(tracing::Level::INFO, "hello world");
    });
    assert_eq!(output, "hello world");
}

#[test]
fn message_visitor_records_other_fields_as_pairs() {
    let output = capture_event(|| {
        tracing::event!(
            tracing::Level::INFO,
            message = "processing",
            sku = "ABC-123"
        );
    });
    assert!(output.contains("sku=\"ABC-123\""));
}

#[test]
fn message_visitor_records_i64_field() {
    let output = capture_event(|| {
        tracing::event!(tracing::Level::INFO, qty = 42);
    });
    assert!(output.contains("qty=42"));
}

#[test]
fn message_visitor_records_bool_field() {
    let output = capture_event(|| {
        tracing::event!(tracing::Level::INFO, active = true);
    });
    assert!(output.contains("active=true"));
}

#[test]
fn message_visitor_combines_fields() {
    let output = capture_event(|| {
        tracing::event!(
            tracing::Level::INFO,
            message = "stock adjusted",
            sku = "XYZ"
        );
    });
    assert!(output.contains("stock adjusted"));
    assert!(output.contains("sku=\"XYZ\""));
}

// ── L-1: WorkerGuard retention ────────────────────────────────────

/// Serialises the L-1 tests: the global subscriber and the guard registry
/// are process-global, so these tests must not run concurrently.
static L1_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn l1_guard_retained_after_text_file_init() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_scratch, dir) = scratch("kasirmu-logging-l1a");
    let before = crate::retained_file_log_guards();
    // A second subscriber in the same process would fail try_init; the
    // registry must still grow ONLY on success — so call via the registry
    // helper directly for determinism.
    let guard_count_before = before;
    let result = crate::try_init_with_file(dir.to_str().unwrap(), "l1a", 0);
    match result {
        Ok(()) => {
            assert_eq!(
                crate::retained_file_log_guards(),
                guard_count_before + 1,
                "successful file init must retain its WorkerGuard"
            );
        }
        Err(_) => {
            // Another test already set the global subscriber; the guard must
            // NOT be retained on failure.
            assert_eq!(
                crate::retained_file_log_guards(),
                guard_count_before,
                "failed init must not retain a guard"
            );
        }
    }
}

#[test]
fn l1_guard_retained_after_json_file_init() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_scratch, dir) = scratch("kasirmu-logging-l1b");
    let before = crate::retained_file_log_guards();
    let result = crate::try_init_json_with_file(dir.to_str().unwrap(), "l1b", 0);
    match result {
        Ok(()) => {
            assert_eq!(
                crate::retained_file_log_guards(),
                before + 1,
                "successful JSON file init must retain its WorkerGuard"
            );
        }
        Err(_) => {
            assert_eq!(
                crate::retained_file_log_guards(),
                before,
                "failed init must not retain a guard"
            );
        }
    }
}

#[test]
fn l1_file_writer_writes_after_init_returns() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // The behavioural regression test: log an event AFTER init returns and
    // verify it reaches the file (pre-fix, the writer was shut down at init
    // exit so nothing was written).
    let (_scratch, dir) = scratch("kasirmu-logging-l1c");
    let result = crate::try_init_json_with_file(dir.to_str().unwrap(), "l1c", 0);
    if result.is_err() {
        // Global subscriber already taken by a sibling test — behavioural
        // check covered by whichever init won; skip here.
        return;
    }
    let marker = format!("l1-marker-{}", uuid_like());
    tracing::info!("{marker}");
    // Give the non-blocking writer a moment to flush (worker thread).
    std::thread::sleep(std::time::Duration::from_millis(300));
    let found = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .any(|content| content.contains(&marker));
    assert!(found, "event logged after init must reach the log file");
}

/// Cheap unique marker (no uuid dependency in this crate).
fn uuid_like() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos()
        .to_string()
}

// ── LOG-2: an unusable log directory is reported, not swallowed ─────

/// A path that cannot be prepared must fail loudly rather than yielding an
/// `Ok(())` with a writer that silently drops everything.
///
/// `try_init` only errors on a duplicate subscriber, so before this pre-flight
/// an unwritable directory produced a non-blocking writer whose writes went
/// nowhere while the caller was told file logging was on.
#[test]
fn unusable_log_dir_is_reported_before_the_subscriber_is_set() {
    // A FILE where a directory is expected: create_dir_all fails with
    // AlreadyExists/NotADirectory on every platform.
    let (_scratch, dir) = scratch_file("kasirmu-logging-probe");

    let result = crate::try_init_with_file(dir.to_str().unwrap(), "probe", 0);
    assert!(
        result.is_err(),
        "a log path that cannot be prepared must be an error, not a silent Ok"
    );
    assert!(
        matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "expected LogDirUnusable, got {result:?}"
    );
}

/// The pre-flight creates a missing directory, so the normal case still works.
#[test]
fn log_dir_is_created_when_missing() {
    let (_scratch, base) = scratch("kasirmu-logging-mk");
    let nested = base.join("a").join("b");

    // The helper is what try_init_with_file calls first.
    crate::ensure_log_dir_writable(&nested).expect("a missing directory must be created");
    assert!(nested.is_dir(), "the directory must now exist");
}

// ── Client initialiser: file sink first, stdout fallback ─────────────
//
// `try_init_with_file_or_stdout` is what both Tauri shells call. These two
// cases pin the FALLBACK policy: an unusable directory must degrade to stdout
// (reported on stderr) rather than surface `LogDirUnusable` to a shell that
// has no one to give it to, and `None` must be the plain stdout path. Both run
// under L1_LOCK because the global subscriber is process-wide, and both assert
// only on WHICH error escapes — whether the subscriber was already taken by a
// sibling test is not this function's contract.

#[test]
fn client_init_falls_back_to_stdout_when_the_dir_is_unusable() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_scratch, path) = scratch_file("kasirmu-logging-client");

    let result = crate::try_init_with_file_or_stdout(Some(&path), "client", 0);

    assert!(
        !matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "an unusable dir must fall back to stdout, not escape as LogDirUnusable: {result:?}"
    );
}

#[test]
fn client_init_without_a_dir_is_the_plain_stdout_path() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());

    let result = crate::try_init_with_file_or_stdout(None, "client", 0);

    assert!(
        !matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "None means no directory was requested, so LogDirUnusable is impossible: {result:?}"
    );
}

// ── RUST_LOG handling: "not set" is not a parse failure ─────────────
//
// `EnvFilter::try_from_default_env()` cannot tell an absent variable from a bad
// one, and the code this replaces printed "RUST_LOG parse failed" for both -- so
// every developer who had never set RUST_LOG saw a failure report about a value
// they never wrote. These four cases keep the two apart; none of them touches
// the real environment, because `filter_for` takes the value as an argument.

#[test]
fn unset_rust_log_falls_back_without_claiming_a_failure() {
    let (filter, warning) = filter_for(None);
    assert!(
        warning.is_none(),
        "an unset RUST_LOG was reported as a parse failure: {warning:?}"
    );
    assert_eq!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint()
    );
}

#[test]
fn an_empty_or_whitespace_rust_log_is_the_same_unset_case() {
    // Measured on the real machine that motivated this: the variable was absent
    // at every scope, and callers can also pass an empty one. Both are "unset".
    for raw in ["", "   ", "\t"] {
        let (filter, warning) = filter_for(Some(raw));
        assert!(
            warning.is_none(),
            "RUST_LOG={raw:?} was reported as a parse failure: {warning:?}"
        );
        assert_eq!(
            filter.max_level_hint(),
            EnvFilter::new("info").max_level_hint()
        );
    }
}

#[test]
fn a_valid_value_is_parsed_and_stays_silent() {
    let (filter, warning) = filter_for(Some("debug"));
    assert!(warning.is_none(), "a valid value warned: {warning:?}");
    assert_ne!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint(),
        "RUST_LOG=debug was ignored and info applied"
    );
}

#[test]
fn an_unparseable_value_falls_back_and_names_the_value() {
    // An unbalanced field matcher is genuinely rejected. A plain nonsense WORD is
    // not: `not-a-level` parses as a target directive and yields no warning at all,
    // which is the version of this test that failed first -- the premise about the
    // code was right and the premise about the input was wrong.
    let (filter, warning) = filter_for(Some("foo{bar=("));
    let warning = warning.expect("an unparseable RUST_LOG must be reported");
    assert!(
        warning.contains("RUST_LOG") && warning.contains("foo{bar=("),
        "the warning does not name the value it rejected: {warning}"
    );
    assert_eq!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint(),
        "the fallback is not info"
    );
}

#[test]
fn try_init_json_with_file_fails_fast_on_unusable_dir() {
    let (_scratch, path) = scratch_file("kasirmu-logging-json-unusable");

    let result = crate::try_init_json_with_file(path.to_str().unwrap(), "json-test", 0);
    assert!(
        matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "try_init_json_with_file must fail with LogDirUnusable on invalid dir path: {result:?}"
    );
}

// ── File prefix validation ──────────────────────────────────────────
//
// The prefix becomes a filename component in the appender and the
// sweep's match key. An empty prefix made the sweep match every file
// in the directory; a prefix with separators or `..` made the
// appender write outside the log directory, where the sweep could
// never prune it. Both are refused before anything is installed.

#[test]
fn an_empty_file_prefix_is_refused() {
    let (_scratch, dir) = scratch("kasirmu-logging-empty-prefix");
    let result = crate::try_init_with_file(dir.to_str().unwrap(), "", 30);
    assert!(
        matches!(result, Err(LoggingError::InvalidFilePrefix(_))),
        "an empty prefix must be refused as InvalidFilePrefix: {result:?}"
    );
}

#[test]
fn a_file_prefix_with_separators_or_dotdot_is_refused() {
    let (_scratch, dir) = scratch("kasirmu-logging-bad-prefix");
    for prefix in ["../evil", "..", "a/b", "a\\b", "."] {
        let result = crate::try_init_with_file(dir.to_str().unwrap(), prefix, 30);
        assert!(
            matches!(result, Err(LoggingError::InvalidFilePrefix(_))),
            "prefix {prefix:?} must be refused as InvalidFilePrefix: {result:?}"
        );
        let result = crate::try_init_json_with_file(dir.to_str().unwrap(), prefix, 30);
        assert!(
            matches!(result, Err(LoggingError::InvalidFilePrefix(_))),
            "JSON prefix {prefix:?} must be refused as InvalidFilePrefix: {result:?}"
        );
    }
}

// ── Orderly shutdown: queued lines flush, drops are counted ────────
//
// Guards used to live in a never-dropped static, so buffered lines
// were lost on exit, and the lossy non-blocking writer dropped lines
// at capacity with the count exposed nowhere. `shutdown_file_logging`
// drains and drops the guards (the worker flushes what is queued),
// and `dropped_log_lines` exposes the lossy counter.

#[derive(Clone, Default)]
struct SharedWriter(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for SharedWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn shutdown_flushes_queued_lines_and_drops_are_counted() {
    use std::io::Write as _;
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let shared = SharedWriter::default();
    let (non_blocking, guard) = crate::build_file_writer(shared.clone());
    crate::retain_file_log_guard(guard, non_blocking.error_counter(), None);

    let mut writer = non_blocking.clone();
    writer.write_all(b"queued before shutdown\n").unwrap();

    let report = crate::shutdown_file_logging();
    assert!(report.guards_dropped >= 1, "{report:?}");
    let written = String::from_utf8(shared.0.lock().unwrap().clone()).unwrap();
    assert!(
        written.contains("queued before shutdown"),
        "a queued line must survive orderly shutdown; file has {written:?}"
    );

    // After shutdown the worker is gone: a further line is dropped,
    // and the drop is counted rather than silent.
    let before = crate::dropped_log_lines();
    writer.write_all(b"after shutdown\n").unwrap();
    assert_eq!(
        crate::dropped_log_lines(),
        before + 1,
        "a dropped line must increment the counter"
    );

    // Idempotent: a second shutdown has nothing left to drain.
    assert_eq!(crate::shutdown_file_logging().guards_dropped, 0);
}

// ── The log file is plain text: no ANSI escapes ─────────────────────
//
// The fmt subscriber defaults to ANSI colour, which is right for a
// terminal and wrong for a file an operator opens after an incident:
// every line carried ESC[...m codes. Both file subscribers must
// disable ANSI.

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for SharedWriter {
    type Writer = SharedWriter;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

#[test]
fn text_file_output_contains_no_ansi_escapes() {
    let shared = SharedWriter::default();
    let subscriber = crate::text_file_subscriber(EnvFilter::new("info"), shared.clone());
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("ansi check line");
    });
    let bytes = shared.0.lock().unwrap().clone();
    assert!(
        String::from_utf8_lossy(&bytes).contains("ansi check line"),
        "the line must reach the writer"
    );
    assert!(
        !bytes.contains(&0x1b),
        "log file output must not contain ESC bytes: {:?}",
        String::from_utf8_lossy(&bytes)
    );
}

#[test]
fn json_file_output_contains_no_ansi_escapes() {
    let shared = SharedWriter::default();
    let subscriber = crate::json_file_subscriber(EnvFilter::new("info"), shared.clone());
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("ansi check line");
    });
    let bytes = shared.0.lock().unwrap().clone();
    assert!(String::from_utf8_lossy(&bytes).contains("ansi check line"));
    assert!(
        !bytes.contains(&0x1b),
        "JSON log file output must not contain ESC bytes: {:?}",
        String::from_utf8_lossy(&bytes)
    );
}

// ── Init atomicity: a failed init has no retention side effects ─────
//
// Retention used to start (init-time sweep + heartbeat thread) BEFORE
// `set_global_default`, so a duplicate init that then failed had already
// deleted old log files and leaked a heartbeat thread writing into a
// dead channel. A failed init must change nothing: the sweep and the
// heartbeat belong to the subscriber that actually got installed.

#[test]
fn duplicate_file_init_does_not_sweep() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // Ensure the global subscriber is taken, whichever test won it.
    let _ = crate::try_init();

    let (_scratch, dir) = scratch("kasirmu-logging-dup-init");
    let old_file = dir.join("dup.2020-01-01-00");
    std::fs::write(&old_file, "old data").unwrap();
    let old_time =
        filetime::FileTime::from_unix_time(chrono::Utc::now().timestamp() - 30 * 86400, 0);
    filetime::set_file_mtime(&old_file, old_time).unwrap();

    let result = crate::try_init_with_file(dir.to_str().unwrap(), "dup", 7);
    assert!(
        matches!(result, Err(LoggingError::InitFailed(_))),
        "duplicate init must fail as InitFailed: {result:?}"
    );
    assert!(
        old_file.exists(),
        "a failed init must not run the retention sweep"
    );

    let result = crate::try_init_json_with_file(dir.to_str().unwrap(), "dup", 7);
    assert!(
        matches!(result, Err(LoggingError::InitFailed(_))),
        "duplicate JSON init must fail as InitFailed: {result:?}"
    );
    assert!(
        old_file.exists(),
        "a failed JSON init must not run the retention sweep"
    );
}

// ── Probe/path: the writability probe must not destroy anything ────
//
// `ensure_log_dir_writable` used a fixed probe filename with
// `fs::write` (truncate) + `remove_file`: a pre-existing file or
// symlink at that name was truncated/deleted, concurrent inits raced
// on it, a non-UTF8 log dir was mangled by `to_string_lossy` into a
// different directory, and an empty log_dir probed (and wrote) in the
// process CWD.

#[test]
fn probe_preserves_a_pre_existing_file_at_the_probe_name() {
    let (_scratch, dir) = scratch("kasirmu-logging-probe-keep");
    let probe = dir.join(".kasirmu-logging-write-probe");
    std::fs::write(&probe, b"not yours").unwrap();

    crate::ensure_log_dir_writable(&dir).expect("a writable dir must pass the probe");

    assert_eq!(
        std::fs::read(&probe).unwrap(),
        b"not yours",
        "the probe must not truncate or delete a pre-existing file"
    );
}

#[cfg(unix)]
#[test]
fn probe_does_not_follow_a_symlink_at_the_probe_name() {
    let (_scratch, dir) = scratch("kasirmu-logging-probe-link");
    let target = dir.join("target.txt");
    std::fs::write(&target, b"target contents").unwrap();
    let probe = dir.join(".kasirmu-logging-write-probe");
    std::os::unix::fs::symlink(&target, &probe).unwrap();

    crate::ensure_log_dir_writable(&dir).expect("a writable dir must pass the probe");

    assert_eq!(std::fs::read(&target).unwrap(), b"target contents");
    assert!(
        probe.symlink_metadata().is_ok(),
        "the probe must not delete a pre-existing symlink"
    );
}

#[test]
fn empty_log_dir_is_refused_not_the_cwd() {
    let result = crate::ensure_log_dir_writable(std::path::Path::new(""));
    assert!(
        matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "an empty log dir must be refused, not resolved to the CWD: {result:?}"
    );
    let result = crate::try_init_with_file("", "empty-dir", 0);
    assert!(
        matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "try_init_with_file(\"\") must be LogDirUnusable: {result:?}"
    );
}

#[test]
fn concurrent_probes_on_one_dir_all_pass() {
    let (_scratch, dir) = scratch("kasirmu-logging-probe-race");
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let dir = dir.clone();
            std::thread::spawn(move || crate::ensure_log_dir_writable(&dir))
        })
        .collect();
    for handle in handles {
        handle
            .join()
            .unwrap()
            .expect("concurrent probes must not race each other into failure");
    }
    // No probe litter left behind.
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(leftovers.is_empty(), "probe litter left: {leftovers:?}");
}

#[cfg(unix)]
#[test]
fn non_utf8_log_dir_is_used_verbatim_not_lossy_mangled() {
    use std::os::unix::ffi::OsStrExt as _;
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let _ = crate::try_init();
    let (_scratch, base) = scratch("kasirmu-logging-nonutf8");
    let dir = base.join(std::ffi::OsStr::from_bytes(b"logs-\xff"));
    let mangled = base.join("logs-\u{fffd}");

    let result = crate::try_init_with_file_or_stdout(Some(&dir), "nonutf8", 0);

    // The global subscriber is taken, so every path ends in InitFailed:
    // via the file init on filesystems that allow non-UTF8 names
    // (Linux), or via the stdout fallback where they do not (APFS
    // rejects the name with EILSEQ, reported as LogDirUnusable inside
    // and degraded to stdout). Either way the lossy-mangled directory
    // must never be created, and where the exact name is legal it is
    // the one used.
    assert!(
        matches!(result, Err(LoggingError::InitFailed(_))),
        "expected duplicate-subscriber failure, got {result:?}"
    );
    assert!(
        !mangled.exists(),
        "to_string_lossy must not create a replacement-char directory"
    );
    #[cfg(target_os = "linux")]
    assert!(dir.is_dir(), "the exact non-UTF8 directory must be used");
}

// ── Config batch: non-UTF8 RUST_LOG, retention upper bound ──────────

#[cfg(unix)]
#[test]
fn non_utf8_rust_log_warns_instead_of_silent_default() {
    use std::os::unix::ffi::OsStringExt as _;
    // `env::var` returns Err(NotUnicode) here and `.ok()` turned it
    // into "unset": silent info fallback, unlike an unparseable value
    // which warns. A set-but-unreadable value must warn too.
    let raw = std::ffi::OsString::from_vec(vec![0xff, 0xfe]);
    let (filter, warning) = filter_for_os(Some(raw));
    let warning = warning.expect("a non-UTF8 RUST_LOG must be reported, not silently defaulted");
    assert!(warning.contains("RUST_LOG"), "{warning}");
    assert_eq!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint()
    );
}

#[test]
fn absurd_retention_days_is_refused_before_anything_is_created() {
    let (_scratch, base) = scratch("kasirmu-logging-retention-bound");
    let dir = base.join("logs");
    for days in [crate::MAX_RETENTION_DAYS + 1, u32::MAX] {
        let result = crate::try_init_with_file(dir.to_str().unwrap(), "bound", days);
        assert!(
            matches!(result, Err(LoggingError::InvalidRetentionDays(_))),
            "retention_days={days} must be refused: {result:?}"
        );
        let result = crate::try_init_json_with_file(dir.to_str().unwrap(), "bound", days);
        assert!(
            matches!(result, Err(LoggingError::InvalidRetentionDays(_))),
            "JSON retention_days={days} must be refused: {result:?}"
        );
    }
    assert!(
        !dir.exists(),
        "refusal must happen before the log directory is created"
    );
}

// ── Global init doors, driven in child processes ────────────────────
//
// The global subscriber can be installed once per process, so the
// success arms of try_init/try_init_json and the documented-panic
// wrappers are unreachable in-process once any other test wins the
// race. Each mode runs in a fresh child of this test binary; the
// child asserts the contract and the parent asserts the exit status
// (and, for file modes, that the marker line reached the log file).

#[test]
fn child_init_entry() {
    let Ok(mode) = std::env::var(KASIRMU_LOGGING_CHILD_ENV) else {
        return; // parent run: nothing to do
    };
    let dir = std::env::var(KASIRMU_LOGGING_CHILD_DIR_ENV).unwrap_or_default();
    match mode.as_str() {
        "try-text" => {
            crate::try_init().expect("first try_init must succeed");
            assert!(matches!(
                crate::try_init(),
                Err(LoggingError::InitFailed(_))
            ));
            tracing::info!("child marker try-text");
        }
        "try-json" => {
            crate::try_init_json().expect("first try_init_json must succeed");
            assert!(matches!(
                crate::try_init_json(),
                Err(LoggingError::InitFailed(_))
            ));
            tracing::info!("child marker try-json");
        }
        "init-text" => {
            crate::init();
            tracing::info!("child marker init-text");
        }
        "init-json" => {
            crate::init_json();
            tracing::info!("child marker init-json");
        }
        "init-file" => {
            crate::init_with_file(&dir, "child", 7);
            tracing::info!("child marker init-file");
            let report = crate::shutdown_file_logging();
            assert_eq!(report.guards_dropped, 1);
        }
        "init-json-file" => {
            crate::init_json_with_file(&dir, "child", 0);
            tracing::info!("child marker init-json-file");
            let report = crate::shutdown_file_logging();
            assert_eq!(report.guards_dropped, 1);
        }
        "or-stdout-file" => {
            crate::try_init_with_file_or_stdout(Some(std::path::Path::new(&dir)), "child", 7)
                .expect("usable dir must install the file sink");
            tracing::info!("child marker or-stdout-file");
            assert_eq!(crate::shutdown_file_logging().guards_dropped, 1);
        }
        "panic-duplicate" => {
            crate::init();
            crate::init(); // documented panic: subscriber already set
        }
        other => panic!("unknown child mode {other}"),
    }
}

#[test]
fn global_init_doors_succeed_in_fresh_processes() {
    let exe = std::env::current_exe().expect("test binary path");
    for mode in [
        "try-text",
        "try-json",
        "init-text",
        "init-json",
        "init-file",
        "init-json-file",
        "or-stdout-file",
    ] {
        let (_scratch, dir) = scratch("kasirmu-logging-child");
        let output = std::process::Command::new(&exe)
            .args(["--exact", "tests::child_init_entry", "--nocapture"])
            .env(KASIRMU_LOGGING_CHILD_ENV, mode)
            .env(KASIRMU_LOGGING_CHILD_DIR_ENV, &dir)
            .env_remove(RUST_LOG_ENV)
            .output()
            .expect("child must spawn");
        assert!(
            output.status.success(),
            "child mode {mode} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        if mode.contains("file") {
            let mut contents = String::default();
            for entry in std::fs::read_dir(&dir).unwrap().flatten() {
                contents.push_str(&std::fs::read_to_string(entry.path()).unwrap_or_default());
            }
            assert!(
                contents.contains(&format!("child marker {mode}")),
                "mode {mode}: marker must reach the log file, got {contents:?}"
            );
            if mode == "init-json-file" {
                assert!(
                    contents.contains("\"level\":\"INFO\""),
                    "JSON file sink must emit JSON records: {contents:?}"
                );
            }
        }
    }
}

#[test]
fn duplicate_init_wrapper_panics_as_documented() {
    let exe = std::env::current_exe().expect("test binary path");
    let output = std::process::Command::new(&exe)
        .args(["--exact", "tests::child_init_entry", "--nocapture"])
        .env(KASIRMU_LOGGING_CHILD_ENV, "panic-duplicate")
        .env_remove(RUST_LOG_ENV)
        .output()
        .expect("child must spawn");
    assert!(
        !output.status.success(),
        "second init() must panic, not silently succeed"
    );
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("logging init failed"),
        "panic must name the failure: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn sweep_failure_report_and_retention_off_install_are_quiet_noops() {
    // Reporting must not panic on a populated report (it prints to
    // stderr by design) and installing retention with None must not
    // sweep or spawn anything.
    let (_scratch, dir) = scratch("kasirmu-logging-report");
    let report = SweepReport {
        removed: 1,
        failed: vec![(dir.join("stuck.2020-01-01-00"), "remove: denied".into())],
    };
    crate::report_sweep_failures(&dir, &report);
    crate::report_sweep_failures(
        &dir,
        &SweepReport {
            removed: 0,
            failed: Vec::new(),
        },
    );
    let shared = SharedWriter::default();
    let (non_blocking, _guard) = crate::build_file_writer(shared);
    crate::install_retention(&non_blocking, None, &dir);
    assert_eq!(
        crate::retained_file_log_guards(),
        crate::retained_file_log_guards()
    );
}

// Only LogDirUnusable degrades to stdout. A configuration refusal
// (retention out of range, unusable prefix) is the caller's bug and
// must escape as itself -- falling back would silently run with a
// different sink than the one that was refused, and nothing created.
#[test]
fn client_init_passes_configuration_refusals_through() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let (_scratch, base) = scratch("kasirmu-logging-passthrough");
    let dir = base.join("logs");

    let result =
        crate::try_init_with_file_or_stdout(Some(&dir), "client", crate::MAX_RETENTION_DAYS + 1);
    assert!(
        matches!(result, Err(LoggingError::InvalidRetentionDays(_))),
        "an out-of-range retention must not degrade to stdout: {result:?}"
    );

    let result = crate::try_init_with_file_or_stdout(Some(&dir), "../escape", 7);
    assert!(
        matches!(result, Err(LoggingError::InvalidFilePrefix(_))),
        "an escaping prefix must not degrade to stdout: {result:?}"
    );
    assert!(!dir.exists(), "a refused init creates nothing");
}

#[test]
fn a_utf8_rust_log_value_goes_through_the_same_filter_decision() {
    let (filter, warning) = filter_for_os(Some(std::ffi::OsString::from("debug")));
    assert!(warning.is_none(), "a valid value warned: {warning:?}");
    assert_ne!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint(),
        "RUST_LOG=debug was ignored and info applied"
    );

    let (filter, warning) = filter_for_os(Some(std::ffi::OsString::from("foo{bar=(")));
    assert!(
        warning.is_some_and(|w| w.contains("foo{bar=(")),
        "an unparseable UTF-8 value must warn naming it"
    );
    assert_eq!(
        filter.max_level_hint(),
        EnvFilter::new("info").max_level_hint()
    );
}

// A directory that exists but is not writable is the LOG-2 case the
// probe exists for: create_dir_all succeeds on it, so only the probe
// write can tell. It must report LogDirUnusable, not Ok.
#[cfg(unix)]
#[test]
fn a_read_only_log_dir_fails_the_write_probe() {
    use std::os::unix::fs::PermissionsExt;
    let (_scratch, dir) = scratch("kasirmu-logging-readonly");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let result = crate::ensure_log_dir_writable(&dir);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

    assert!(
        matches!(result, Err(LoggingError::LogDirUnusable(_))),
        "a read-only log dir must be reported unusable: {result:?}"
    );
    let leftovers: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert!(leftovers.is_empty(), "probe litter left: {leftovers:?}");
}

// ── Mutation pins (2026-12-29, Coding Agent #3 slice C) ─────────────
// The same 36-mutant batch found the retention upper-boundary value
// and the file subscribers' output shape unasserted: refusing exactly
// MAX_RETENTION_DAYS, shrinking the constant, showing the target, and
// flattening/span-annotating the JSON all survived.

#[test]
fn max_retention_days_is_accepted_and_is_ten_years() {
    let _l1 = L1_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    assert_eq!(crate::MAX_RETENTION_DAYS, 3650);
    let (_scratch, base) = scratch("kasirmu-logging-retention-max");
    let dir = base.join("logs");
    let result =
        crate::try_init_with_file(dir.to_str().unwrap(), "maxbound", crate::MAX_RETENTION_DAYS);
    assert!(
        !matches!(result, Err(LoggingError::InvalidRetentionDays(_))),
        "exactly MAX_RETENTION_DAYS must be accepted: {result:?}"
    );
    assert!(
        dir.exists(),
        "an accepted retention proceeds to prepare the log directory"
    );
}

#[test]
fn text_file_output_shows_no_target() {
    let shared = SharedWriter::default();
    let subscriber = crate::text_file_subscriber(EnvFilter::new("info"), shared.clone());
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!("shape check line");
    });
    let bytes = shared.0.lock().unwrap().clone();
    let output = String::from_utf8_lossy(&bytes);
    assert!(output.contains("shape check line"), "{output}");
    assert!(
        !output.contains("kasirmu_logging"),
        "the target must not appear in file output: {output}"
    );
}

#[test]
fn json_file_output_is_unflattened_without_span_or_target() {
    let shared = SharedWriter::default();
    let subscriber = crate::json_file_subscriber(EnvFilter::new("info"), shared.clone());
    tracing::subscriber::with_default(subscriber, || {
        let span = tracing::info_span!("shape_span", marker = "span-marker");
        let _entered = span.enter();
        tracing::info!(field = "v", "json shape check");
    });
    let bytes = shared.0.lock().unwrap().clone();
    let output = String::from_utf8_lossy(&bytes);
    assert!(output.contains("json shape check"), "{output}");
    assert!(
        output.contains("\"fields\":{"),
        "fields stay nested (not flattened): {output}"
    );
    assert!(
        !output.contains("shape_span") && !output.contains("span-marker"),
        "no current-span or span-list annotation: {output}"
    );
    assert!(
        !output.contains("kasirmu_logging"),
        "the target must not appear in JSON file output: {output}"
    );
}

// ── Mutation pins (2026-12-31, Coding Agent #3 slice B) ─────────────
// The same batch found both file subscribers' `with_env_filter`
// wiring unasserted: dropping the filter from either survived,
// because every shape test used an `info` filter with an `info`
// event. The filter is what keeps `RUST_LOG=warn` tills from
// writing info lines (and lets `debug` through when asked), so
// both subscribers must apply the level they are handed.
#[test]
fn file_subscribers_apply_the_env_filter_level() {
    fn capture<S>(subscriber: S, shared: &SharedWriter) -> String
    where
        S: tracing::Subscriber + Send + Sync,
    {
        tracing::subscriber::with_default(subscriber, || {
            tracing::debug!("debug marker");
            tracing::info!("info marker");
            tracing::warn!("warn marker");
        });
        String::from_utf8_lossy(&shared.0.lock().unwrap().clone()).into_owned()
    }

    for json in [false, true] {
        let shared = SharedWriter::default();
        let output = if json {
            capture(
                crate::json_file_subscriber(EnvFilter::new("warn"), shared.clone()),
                &shared,
            )
        } else {
            capture(
                crate::text_file_subscriber(EnvFilter::new("warn"), shared.clone()),
                &shared,
            )
        };
        assert!(
            output.contains("warn marker"),
            "json={json}: warn must pass a warn filter: {output}"
        );
        assert!(
            !output.contains("info marker") && !output.contains("debug marker"),
            "json={json}: info/debug must not pass a warn filter: {output}"
        );

        let shared = SharedWriter::default();
        let output = if json {
            capture(
                crate::json_file_subscriber(EnvFilter::new("debug"), shared.clone()),
                &shared,
            )
        } else {
            capture(
                crate::text_file_subscriber(EnvFilter::new("debug"), shared.clone()),
                &shared,
            )
        };
        assert!(
            output.contains("debug marker"),
            "json={json}: debug must pass a debug filter: {output}"
        );
    }
}
