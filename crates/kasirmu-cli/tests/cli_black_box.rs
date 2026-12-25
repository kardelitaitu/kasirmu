//! Black-box contract tests for the `kasir` binary: real argv, real exit
//! status, real files on disk.
//!
//! Phase 0 of `docs/plans/_active/plan-cli-production-readiness.md`. These
//! tests pin behaviour that later phases change deliberately (notably the
//! not-found exit code); when a pin moves, the diff explains why.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use kasirmu_test_support::ScratchDir;

/// The binary under test, built by Cargo for this integration test.
fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_kasir")
}

/// Run the binary in `dir` with `args`.
fn run_in(dir: &Path, args: &[&str]) -> Output {
    Command::new(bin())
        .current_dir(dir)
        .args(args)
        .output()
        .expect("spawn kasir")
}

/// A scratch directory plus the database path inside it.
///
/// The guard removes the directory on drop; every command receives an explicit
/// `--db` so no test can touch the working tree's `var/kasir.db`.
struct Store {
    _dir: ScratchDir,
    db: PathBuf,
}

impl Store {
    fn new() -> Self {
        let dir = ScratchDir::new("cli-black-box");
        let db = dir.path().join("store.db");
        Self { _dir: dir, db }
    }

    fn db(&self) -> &str {
        self.db.to_str().expect("scratch path is UTF-8")
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(bin())
            .arg("--db")
            .arg(self.db())
            .args(args)
            .output()
            .expect("spawn kasir")
    }

    fn migrate(&self) -> Output {
        self.run(&["migrate"])
    }
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn code(out: &Output) -> i32 {
    out.status.code().expect("kasir exits normally")
}

#[test]
fn help_lists_every_subcommand() {
    let out = run_in(Path::new("."), &["--help"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out).to_lowercase();
    for name in [
        "migrate",
        "init-db",
        "product",
        "backup",
        "export-csv",
        "category",
        "inventory",
        "sale",
        "customer",
        "user",
        "restore",
        "export",
        "import",
        "seed-demo",
        "credential-deltas",
        "stock-variance",
        "rekey",
    ] {
        assert!(text.contains(name), "--help does not list {name}:\n{text}");
    }
}

#[test]
fn version_matches_the_workspace_version() {
    let out = run_in(Path::new("."), &["--version"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out).trim(),
        format!("kasir {}", env!("CARGO_PKG_VERSION"))
    );
}

#[test]
fn bare_invocation_prints_help_and_creates_no_database() {
    let dir = ScratchDir::new("cli-black-box-bare");
    let out = run_in(dir.path(), &[]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).contains("Usage"),
        "bare invocation must print usage, got: {}",
        stdout(&out)
    );
    assert!(
        !dir.path().join("var").exists(),
        "bare `kasir` must not create var/kasir.db just to print help"
    );
}

#[test]
fn unknown_subcommand_is_a_usage_error() {
    let out = run_in(Path::new("."), &["definitely-not-a-command"]);
    assert_eq!(code(&out), 2, "stderr: {}", stderr(&out));
    let err = stderr(&out).to_lowercase();
    assert!(
        err.contains("unrecognized subcommand") || err.contains("unexpected argument"),
        "expected a clap usage error, got: {err}"
    );
}

#[test]
fn migrate_is_idempotent_and_says_which_run_it_was() {
    let store = Store::new();

    let first = store.migrate();
    assert_eq!(code(&first), 0, "stderr: {}", stderr(&first));
    assert!(
        stderr(&first).contains("applied"),
        "first migrate must report applied migrations, got: {}",
        stderr(&first)
    );

    let second = store.migrate();
    assert_eq!(code(&second), 0, "stderr: {}", stderr(&second));
    assert!(
        stderr(&second).contains("up to date"),
        "second migrate must report up to date, got: {}",
        stderr(&second)
    );
}

#[test]
fn a_missing_read_lane_database_is_refused_without_creating_it() {
    let dir = ScratchDir::new("cli-black-box-missing");
    let db = dir.path().join("missing.db");
    let out = Command::new(bin())
        .arg("--db")
        .arg(&db)
        .args(["product", "list"])
        .output()
        .expect("spawn kasir");

    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    assert!(
        !db.exists(),
        "a read lane must not create the database it was asked to read"
    );
    assert!(
        stderr(&out).contains("never creates one"),
        "refusal must name the read-lane rule, got: {}",
        stderr(&out)
    );
}

#[test]
fn in_memory_database_paths_are_refused() {
    let out = run_in(Path::new("."), &["--db", ":memory:", "migrate"]);
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).contains("private temporary/in-memory"),
        "refusal must explain why :memory: cannot be used, got: {}",
        stderr(&out)
    );
}

#[test]
fn a_missing_get_exits_three_without_a_data_document() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let out = store.run(&["product", "get", "NOPE"]);
    assert_eq!(code(&out), 3, "stderr: {}", stderr(&out));
    assert!(
        stdout(&out).is_empty(),
        "a failed lookup must print no data document: {}",
        stdout(&out)
    );
    assert!(
        stderr(&out).contains("Product not found: NOPE"),
        "stderr must name the missing entity, got: {}",
        stderr(&out)
    );
}

#[test]
fn validation_failures_exit_four() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let out = store.run(&["product", "create", "SKU-NEG", "Negative", "-5"]);
    assert_eq!(code(&out), 4, "stderr: {}", stderr(&out));
    assert!(
        stderr(&out).to_ascii_lowercase().contains("price"),
        "validation refusal must name the field, got: {}",
        stderr(&out)
    );
}

#[test]
fn duplicate_state_exits_five() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let created = store.run(&["product", "create", "SKU-DUP", "First", "100"]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));

    let duplicate = store.run(&["product", "create", "SKU-DUP", "Second", "200"]);
    assert_eq!(code(&duplicate), 5, "stderr: {}", stderr(&duplicate));
    assert!(
        stderr(&duplicate).contains("Conflict:"),
        "stderr must name the conflict, got: {}",
        stderr(&duplicate)
    );
}

#[test]
fn json_mode_emits_one_document_and_keeps_stderr_clean() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let empty = store.run(&["product", "list", "--format", "json"]);
    assert_eq!(code(&empty), 0, "stderr: {}", stderr(&empty));
    let document: serde_json::Value =
        serde_json::from_slice(&empty.stdout).expect("stdout must be one JSON document");
    assert_eq!(document, serde_json::json!([]));

    let created = store.run(&["product", "create", "SKU-JSON", "Json Product", "1250"]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));

    let listed = store.run(&["product", "list", "--format", "json"]);
    assert_eq!(code(&listed), 0, "stderr: {}", stderr(&listed));
    let rows: serde_json::Value =
        serde_json::from_slice(&listed.stdout).expect("list must be a JSON array");
    let row = rows.as_array().expect("array").first().expect("one row");
    // `ProductWithDetails` flattens the product fields and adds
    // `category_name` / `stock_qty`, so `sku` is top-level on the row.
    assert_eq!(row["sku"], "SKU-JSON");
    assert_eq!(row["name"], "Json Product");
    assert_eq!(row["price"]["minor_units"], 1250);

    let got = store.run(&["product", "get", "SKU-JSON", "--format", "json"]);
    assert_eq!(code(&got), 0, "stderr: {}", stderr(&got));
    let entity: serde_json::Value =
        serde_json::from_slice(&got.stdout).expect("get must be one JSON object");
    assert_eq!(entity["sku"], "SKU-JSON");
    assert_eq!(entity["price"]["currency"], "USD");
}

#[test]
fn json_errors_land_on_stderr_as_one_document() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let out = store.run(&["--format", "json", "product", "get", "NOPE"]);
    assert_eq!(code(&out), 3, "stderr: {}", stderr(&out));
    assert!(out.stdout.is_empty(), "an error is not a data document");
    let error: serde_json::Value =
        serde_json::from_slice(&out.stderr).expect("stderr must be one JSON error document");
    assert_eq!(error["error"]["kind"], "not_found");
    assert_eq!(error["error"]["code"], 3);
    assert_eq!(error["error"]["entity"], "product");
    assert_eq!(error["error"]["id"], "NOPE");
}

#[test]
fn user_json_never_carries_the_pin_hash() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let seeded = store.run(&["init-db", "--preset", "simple-retail"]);
    assert_eq!(code(&seeded), 0, "stderr: {}", stderr(&seeded));

    let out = store.run(&["user", "list", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        !text.contains("pin_hash"),
        "pin_hash leaked into JSON: {text}"
    );
    assert!(
        !text.contains("$argon2"),
        "a verifier leaked into JSON: {text}"
    );
    let rows: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON array");
    assert!(rows.as_array().is_some_and(|rows| !rows.is_empty()));
}

#[test]
fn quiet_suppresses_progress_but_not_the_outcome() {
    let store = Store::new();

    let loud = store.migrate();
    assert_eq!(code(&loud), 0);
    assert!(stderr(&loud).contains("applying migrations..."));

    let store = Store::new();
    let quiet = store.run(&["--quiet", "migrate"]);
    assert_eq!(code(&quiet), 0);
    assert!(
        !stderr(&quiet).contains("applying migrations..."),
        "--quiet must suppress progress, got: {}",
        stderr(&quiet)
    );
    assert!(
        stderr(&quiet).contains("applied"),
        "--quiet must keep the outcome line, got: {}",
        stderr(&quiet)
    );
}
