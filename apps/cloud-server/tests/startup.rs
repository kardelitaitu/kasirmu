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

/// Absolute path to the compiled `kasirmu-cloud` binary.
///
/// Cargo sets `CARGO_BIN_EXE_<name>` at *runtime* for integration tests (not
/// at compile time, so `env!` cannot see it). The name is the bin target name
/// exactly as-is, so it keeps the hyphen.
fn bin_path() -> String {
    std::env::var("CARGO_BIN_EXE_kasirmu-cloud").expect(
        "CARGO_BIN_EXE_kasirmu-cloud must be set; run via `cargo test` so \
         Cargo injects the binary path",
    )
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
