//! Startup integration tests for the cloud server binary.
//!
//! These tests spawn the real `kasirmu-cloud` executable as a subprocess
//! and assert on its exit code and stderr. They verify the production-
//! hardening gates that must fail startup *before* the server binds a port —
//! the process has to exit with a clear, actionable error instead of falling
//! back to the hard-coded dev secret or an open token mint.
//!
//! ADR-83 extended the gates that must fire in EVERY environment (the admin
//! key, the PostgreSQL RLS posture) while keeping `OZ_PRODUCTION=1`'s own
//! extra requirements intact; these tests pin both halves.

use std::process::Command;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_ADMIN_KEY_ENV: &str = "OZ_ADMIN_KEY";
const OZ_API_PORT_ENV: &str = "OZ_API_PORT";
const OZ_DB_PATH_ENV: &str = "OZ_DB_PATH";

/// Absolute path to the compiled `kasirmu-cloud` binary.
///
/// Cargo sets `CARGO_BIN_EXE_<name>` at *runtime* for integration tests (not
/// at compile time, so `env!` cannot see it). The name is the bin target name
/// exactly as-is, so it keeps the hyphen.
/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const CARGO_BIN_EXE_ENV: &str = "CARGO_BIN_EXE_kasirmu-cloud";

fn bin_path() -> String {
    std::env::var(CARGO_BIN_EXE_ENV).unwrap_or_else(|_| {
        panic!(
            "{CARGO_BIN_EXE_ENV} must be set; run via `cargo test` so \
             Cargo injects the binary path"
        )
    })
}

/// Every startup-affecting variable, cleared before each spawn so the test is
/// hermetic regardless of the developer's shell.
///
/// The ADR-83 waivers belong here for a reason: a shell that exports
/// `OZ_ALLOW_OPEN_MINT=1` must not let a refusal test boot.
const CLEARED: [&str; 11] = [
    "OZ_PRODUCTION",
    "OZ_API_SECRET",
    "OZ_ADMIN_KEY",
    "OZ_ALLOW_OPEN_MINT",
    "OZ_ALLOW_RLS_UNENFORCED",
    "OZ_ALLOW_INERT_RLS",
    "OZ_REDIRECT_ONLY",
    "OZ_SYNC_REDIRECT_URL",
    "OZ_DB_REQUIRE_TLS",
    "DATABASE_URL",
    "OZ_DB_PATH",
];

/// Boot the binary with `extra` env vars and return `(exit_ok, stderr)`.
fn run(extra: &[(&str, &str)]) -> (bool, String) {
    let mut cmd = Command::new(bin_path());
    for var in CLEARED {
        cmd.env_remove(var);
    }
    for (key, value) in extra {
        cmd.env(key, value);
    }

    let output = cmd.output().expect("failed to spawn cloud server binary");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

/// Boot the binary in production mode (`OZ_PRODUCTION=1`) with the given
/// extra env vars and return `(exit_ok, stderr)`.
fn run_production(extra: &[(&str, &str)]) -> (bool, String) {
    let mut all: Vec<(&str, &str)> = vec![("OZ_PRODUCTION", "1")];
    all.extend_from_slice(extra);
    run(&all)
}

#[test]
fn production_without_api_secret_exits_with_clear_error() {
    let (success, stderr) = run_production(&[("OZ_ADMIN_KEY", "test-admin-key")]);

    assert!(
        !success,
        "server must exit non-zero when OZ_API_SECRET is missing"
    );
    assert!(
        stderr.contains("OZ_PRODUCTION=1 requires OZ_API_SECRET"),
        "expected a clear OZ_API_SECRET error on stderr, got: {stderr}"
    );
}

#[test]
fn production_without_admin_key_exits_with_clear_error() {
    let (success, stderr) = run_production(&[("OZ_API_SECRET", "test-secret")]);

    assert!(
        !success,
        "server must exit non-zero when OZ_ADMIN_KEY is missing"
    );
    assert!(
        stderr.contains("OZ_PRODUCTION=1 requires OZ_ADMIN_KEY"),
        "expected a clear OZ_ADMIN_KEY error on stderr, got: {stderr}"
    );
}

/// ADR-83 D1 — the audit-verified defect, as a test.
///
/// No `OZ_PRODUCTION`, no `OZ_ADMIN_KEY`, no waiver: the exact shape the
/// shipped service ran in. It must refuse to boot, and the error must name
/// BOTH the weakened control and the only escape hatch, because the operator
/// reading a failed deploy needs the flag name in front of them.
#[test]
fn boot_without_production_or_admin_key_exits_naming_the_waiver() {
    let (success, stderr) = run(&[]);

    assert!(
        !success,
        "server must exit non-zero when OZ_ADMIN_KEY is missing, even without OZ_PRODUCTION"
    );
    assert!(
        stderr.contains("OZ_ADMIN_KEY"),
        "expected the error to name the weakened control, got: {stderr}"
    );
    assert!(
        stderr.contains("OZ_ALLOW_OPEN_MINT"),
        "expected the error to name the only waiver, got: {stderr}"
    );
}

/// Redirect-only mode without its URL must refuse before binding: the
/// migration window server has nothing else to serve.
#[test]
fn redirect_only_without_url_exits_with_clear_error() {
    let (success, stderr) = run(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_REDIRECT_ONLY", "1"),
    ]);
    assert!(!success, "redirect-only without URL must exit non-zero");
    assert!(
        stderr.contains("OZ_REDIRECT_ONLY=true requires OZ_SYNC_REDIRECT_URL"),
        "expected redirect URL error, got: {stderr}"
    );
}

/// A typo'd sync version floor refuses boot rather than silently
/// permitting (or blocking) every client.
#[test]
fn invalid_sync_min_app_version_exits_with_clear_error() {
    let (success, stderr) = run(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_SYNC_MIN_APP_VERSION", "not-a-version"),
    ]);
    assert!(!success, "invalid version floor must exit non-zero");
    assert!(
        stderr.contains("OZ_SYNC_MIN_APP_VERSION must be a dotted numeric version"),
        "expected version floor error, got: {stderr}"
    );
}

/// An empty admin key (docker compose absent-variable shape) is unset,
/// not a credential: boot refuses exactly as if it were missing.
#[test]
fn empty_admin_key_is_treated_as_unset_and_refused() {
    let (success, stderr) = run(&[("OZ_ADMIN_KEY", "")]);
    assert!(!success, "empty admin key must not boot");
    assert!(
        stderr.contains("OZ_ALLOW_OPEN_MINT"),
        "expected waiver naming, got: {stderr}"
    );
}

/// Waiver spellings that mean "no" must not waive: `0`/`false`/garbage
/// keep the mandatory admin-key gate closed.
#[test]
fn non_affirmative_waiver_values_do_not_waive_admin_key() {
    for value in ["0", "false", "yes", ""] {
        let (success, stderr) = run(&[("OZ_ALLOW_OPEN_MINT", value)]);
        assert!(
            !success,
            "OZ_ALLOW_OPEN_MINT={value:?} must not waive the admin key; stderr: {stderr}"
        );
    }
}

/// `--validate-config` with a bad port exits 1 naming the key, without
/// starting the server.
#[test]
fn validate_config_flag_rejects_bad_port() {
    let mut cmd = Command::new(bin_path());
    for var in CLEARED {
        cmd.env_remove(var);
    }
    let output = cmd
        .env(OZ_ADMIN_KEY_ENV, "test-admin-key")
        .env(OZ_API_PORT_ENV, "0")
        .arg("--validate-config")
        .output()
        .expect("spawn");
    assert!(!output.status.success(), "bad port must fail validation");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("OZ_API_PORT"),
        "expected port error, got: {stderr}"
    );
}

/// `--validate-config` with a clean environment exits 0.
#[test]
fn validate_config_flag_accepts_clean_env() {
    let mut cmd = Command::new(bin_path());
    for var in CLEARED {
        cmd.env_remove(var);
    }
    let output = cmd
        .env(OZ_ADMIN_KEY_ENV, "test-admin-key")
        .env(OZ_API_PORT_ENV, "3099")
        .arg("--validate-config")
        .output()
        .expect("spawn");
    assert!(
        output.status.success(),
        "clean env must validate; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// An unwritable SQLite path refuses boot with a database error instead
/// of serving against a fallback.
#[test]
fn unwritable_db_path_exits_with_database_error() {
    let (success, stderr) = run(&[
        ("OZ_ADMIN_KEY", "test-admin-key"),
        ("OZ_DB_PATH", "/nonexistent-dir-xyz/kasir.db"),
    ]);
    assert!(!success, "unwritable DB path must exit non-zero");
    assert!(
        stderr.to_lowercase().contains("database"),
        "expected database error, got: {stderr}"
    );
}

/// Full boot door: with an admin key and a writable temp DB the binary
/// binds, answers /health, and dies when killed — the SQLite serve path
/// end to end, not just its refusals.
#[test]
fn boot_with_admin_key_serves_health() {
    use std::io::{Read, Write};
    let dir = tempfile::tempdir().expect("tempdir");
    let db = dir.path().join("kasir.db");
    // Reserve-then-release a free port for the child.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind probe")
        .local_addr()
        .expect("addr")
        .port();
    let mut cmd = Command::new(bin_path());
    for var in CLEARED {
        cmd.env_remove(var);
    }
    let mut child = cmd
        .env(OZ_ADMIN_KEY_ENV, "test-admin-key")
        .env(OZ_DB_PATH_ENV, &db)
        .env(OZ_API_PORT_ENV, port.to_string())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn server");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    let mut body = String::default();
    while std::time::Instant::now() < deadline {
        if let Ok(mut stream) = std::net::TcpStream::connect(("127.0.0.1", port)) {
            let _ = stream
                .write_all(b"GET /health HTTP/1.1\r\nhost: localhost\r\nconnection: close\r\n\r\n");
            if stream.read_to_string(&mut body).is_ok() && body.contains("200") {
                break;
            }
            body.clear();
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        body.contains("\"status\":\"ok\"") || body.contains("\"status\": \"ok\""),
        "expected healthy /health body, got: {body}"
    );
    assert!(
        body.contains("posture_ok"),
        "health must report posture, got: {body}"
    );
}
