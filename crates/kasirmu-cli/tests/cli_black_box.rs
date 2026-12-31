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

    fn db_path(&self) -> &Path {
        &self.db
    }

    fn root(&self) -> &Path {
        self.db.parent().expect("scratch db has a parent")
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

/// Damage a page SQLite actually reads, wherever the schema has put it.
///
/// The old fixture flipped 64 bytes at a fixed offset (`2 * 4096 + 100`)
/// on the assumption that they were live payload. Schema growth moved
/// that offset into the unallocated region of an interior index page
/// (one cell, thousands of unused bytes), which `integrity_check`
/// rightly ignores — so `db check` and `backup --verify` both passed
/// over the "damage" and the pins failed on a healthy CLI. A fixed
/// offset will drift again; a located one cannot.
///
/// This walks the `schema_migrations` autoindex b-tree (one entry per
/// applied migration, no foreign keys, untouched by the backup key
/// strip) to its fullest leaf and flips that leaf's cell-pointer
/// array: every pointer then lands outside the page, which the
/// integrity scan must report. The WAL is checkpointed first so the
/// flipped bytes are the ones a reader sees, not a shadowed copy.
fn damage_a_live_index_page(db_path: &Path) {
    let (rootpage, page_size) = {
        let conn = rusqlite::Connection::open(db_path).expect("open scratch store");
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .expect("checkpoint the WAL into the main file");
        let rootpage: i64 = conn
            .query_row(
                "SELECT rootpage FROM sqlite_master \
                 WHERE name = 'sqlite_autoindex_schema_migrations_1'",
                [],
                |row| row.get(0),
            )
            .expect("a migrated store carries the schema_migrations autoindex");
        let page_size: i64 = conn
            .query_row("PRAGMA page_size", [], |row| row.get(0))
            .expect("read page size");
        (rootpage, page_size)
    };
    let page_size = usize::try_from(page_size).expect("page size fits usize");
    let mut bytes = std::fs::read(db_path).unwrap();
    let header = |page: usize| (page - 1) * page_size + if page == 1 { 100 } else { 0 };
    let u16_at = |bytes: &[u8], at: usize| u16::from_be_bytes([bytes[at], bytes[at + 1]]);
    let u32_at = |bytes: &[u8], at: usize| {
        u32::from_be_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    };

    // Interior index pages (0x02) point at child pages from the header's
    // rightmost pointer and from each cell's first four bytes; leaf
    // index pages (0x0a) carry an 8-byte header then the cell-pointer
    // array this fixture damages.
    let mut stack = vec![usize::try_from(rootpage).expect("rootpage fits usize")];
    let mut fullest_leaf: Option<(u16, usize)> = None;
    while let Some(page) = stack.pop() {
        let at = header(page);
        let cells = u16_at(&bytes, at + 3);
        match bytes[at] {
            0x0a => {
                if fullest_leaf.is_none_or(|(fullest, _)| cells > fullest) {
                    fullest_leaf = Some((cells, page));
                }
            }
            0x02 => {
                stack.push(u32_at(&bytes, at + 8) as usize);
                for cell in 0..usize::from(cells) {
                    let pointer = usize::from(u16_at(&bytes, at + 12 + 2 * cell));
                    let child = (page - 1) * page_size + pointer;
                    stack.push(u32_at(&bytes, child) as usize);
                }
            }
            other => panic!("autoindex page {page} has unexpected b-tree type {other:#04x}"),
        }
    }
    let (cells, leaf) = fullest_leaf.expect("the autoindex has a leaf page");
    assert!(
        cells >= 32,
        "the fullest autoindex leaf holds {cells} cells; 32 are needed for a \
         64-byte cell-pointer array to damage"
    );
    let start = header(leaf) + 8;
    for byte in &mut bytes[start..start + 64] {
        *byte ^= 0xFF;
    }
    std::fs::write(db_path, bytes).unwrap();
}

#[test]
fn help_lists_every_subcommand() {
    let out = run_in(Path::new("."), &["--help"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out).to_lowercase();
    for name in [
        "migrate",
        "db",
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
fn usage_errors_are_json_when_json_was_requested() {
    let out = run_in(
        Path::new("."),
        &["--format", "json", "definitely-not-a-command"],
    );
    assert_eq!(code(&out), 2, "stderr: {}", stderr(&out));
    assert!(
        out.stdout.is_empty(),
        "a usage error is not a data document"
    );
    let error: serde_json::Value =
        serde_json::from_slice(&out.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["kind"], "usage", "{error}");
    assert_eq!(error["error"]["code"], 2, "{error}");
    assert!(
        error["error"]["message"]
            .as_str()
            .is_some_and(|m| m.contains("unrecognized subcommand")),
        "{error}"
    );

    let help = run_in(Path::new("."), &["--format", "json", "--help"]);
    assert_eq!(code(&help), 0);
    assert!(
        stdout(&help).contains("Usage"),
        "help stays clap's human rendering on stdout"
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
fn report_margin_validates_the_window_and_emits_one_array() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let empty = store.run(&[
        "--format",
        "json",
        "report",
        "margin",
        "--from",
        "2026-01-01",
        "--to",
        "2026-01-02",
    ]);
    assert_eq!(code(&empty), 0, "stderr: {}", stderr(&empty));
    let rows: serde_json::Value =
        serde_json::from_slice(&empty.stdout).expect("report margin prints a JSON array");
    assert_eq!(rows, serde_json::json!([]));

    let text = store.run(&[
        "report",
        "margin",
        "--from",
        "2026-01-01",
        "--to",
        "2026-01-01",
    ]);
    assert_eq!(code(&text), 0, "stderr: {}", stderr(&text));
    assert!(
        stdout(&text).contains("No completed sale lines"),
        "an empty window says so: {}",
        stdout(&text)
    );

    let inverted = store.run(&[
        "--format",
        "json",
        "report",
        "margin",
        "--from",
        "2026-02-01",
        "--to",
        "2026-01-01",
    ]);
    assert_eq!(code(&inverted), 4, "stderr: {}", stderr(&inverted));
    let error: serde_json::Value =
        serde_json::from_slice(&inverted.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["field"], "from");

    let bad = store.run(&[
        "report",
        "margin",
        "--from",
        "01/02/2026",
        "--to",
        "2026-01-02",
    ]);
    assert_eq!(code(&bad), 4, "stderr: {}", stderr(&bad));
    assert!(
        stderr(&bad).contains("YYYY-MM-DD"),
        "names the expected shape: {}",
        stderr(&bad)
    );
}

#[test]
fn completions_and_man_render_without_a_store() {
    let store = Store::new();

    let bash = store.run(&["completions", "bash"]);
    assert_eq!(code(&bash), 0, "stderr: {}", stderr(&bash));
    assert!(
        stdout(&bash).contains("kasir"),
        "the bash script names the binary: {}",
        stdout(&bash)
    );
    assert!(
        !store.db_path().exists(),
        "rendering a completion script must not create the database"
    );

    for shell in ["zsh", "fish", "powershell", "elvish"] {
        let out = store.run(&["completions", shell]);
        assert_eq!(code(&out), 0, "{shell} stderr: {}", stderr(&out));
        assert!(!out.stdout.is_empty(), "{shell} script is empty");
    }

    let man = store.run(&["man"]);
    assert_eq!(code(&man), 0, "stderr: {}", stderr(&man));
    assert!(
        stdout(&man).contains(".TH kasir 1") && stdout(&man).contains(".SH NAME"),
        "a roff man page carries .TH and .SH NAME: {}",
        stdout(&man)
    );
    assert!(
        !store.db_path().exists(),
        "the man page must not create the database either"
    );

    let unknown = store.run(&["--format", "json", "completions", "tcsh"]);
    assert_eq!(code(&unknown), 4, "stderr: {}", stderr(&unknown));
    let document: serde_json::Value =
        serde_json::from_slice(&unknown.stderr).expect("one JSON error document");
    assert_eq!(document["error"]["kind"], "validation");
    assert_eq!(document["error"]["field"], "shell");
}

/// clap_complete writes straight to the stream it is given and panics on a
/// broken pipe; the script is therefore built in memory and flushed by the
/// broken-pipe-safe writer. The bash script (127 KB) exceeds a pipe buffer, so
/// closing the reader makes a regression panic with exit 101.
#[test]
fn completion_script_survives_a_closed_stdout() {
    let mut child = Command::new(bin())
        .args(["completions", "bash"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("spawn kasir completions");
    drop(child.stdout.take()); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let status = child.wait().expect("wait for kasir completions");
    assert!(
        status.success(),
        "a closed stdout must be a normal end of output, got {status}"
    );
}

#[test]
fn credential_deltas_reports_counts_as_json() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let report = store.run(&["--format", "json", "credential-deltas"]);
    assert_eq!(code(&report), 0, "stderr: {}", stderr(&report));
    let document: serde_json::Value =
        serde_json::from_slice(&report.stdout).expect("one JSON document");
    assert_eq!(document["ok"], true);
    assert_eq!(document["ledger"]["exact_total"], 0);
    assert_eq!(document["settings"]["total"], 0);
    assert!(
        document["deleted"].is_null(),
        "a bare invocation deletes nothing: {document}"
    );
    assert!(
        !stdout(&report).contains("NOTHING DELETED"),
        "the prose report stays out of the JSON document"
    );

    let confirmed = store.run(&["--format", "json", "credential-deltas", "--confirm"]);
    assert_eq!(code(&confirmed), 0, "stderr: {}", stderr(&confirmed));
    let document: serde_json::Value =
        serde_json::from_slice(&confirmed.stdout).expect("one JSON document");
    assert_eq!(document["deleted"]["ledger_rows"], 0);
    assert_eq!(document["ledger"]["exact_total"], 0);
}

/// Seed one exact credential in each population, one near-name in each, and
/// one excluded settings row. Sentinel values/suffixes must never print.
fn seed_credential_deltas(store: &Store) {
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "INSERT INTO setting_updated (key, value, version) VALUES
            ('stripe.api_key', 'ledger-sentinel-one', 1),
            ('stripe.api_key', 'ledger-sentinel-two', 2),
            ('stripe.api_key:tenant-sentinel', 'ledger-near-sentinel', 1),
            ('store.name', 'Corner Shop', 1);
         INSERT INTO settings (key, value) VALUES
            ('stripe.api_key', 'settings-sentinel-value'),
            ('sync_api_key', 'legacy-plain-sentinel'),
            ('smtp_config', '{\"password\":\"smtp-sentinel\"}'),
            ('stripe.api_key:tenant-sentinel', 'settings-near-sentinel');",
    )
    .expect("seed credential populations");
}

#[test]
fn credential_deltas_text_format_reports_both_populations_without_leaking() {
    // The JSON arm is pinned above; the default text report an operator
    // actually reads before deciding on --confirm was not.
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    seed_credential_deltas(&store);

    let out = store.run(&["credential-deltas"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("1 of 2: LEDGER [setting_updated]"),
        "got:\n{text}"
    );
    assert!(
        text.contains("Ledger rows for deny-listed keys: 2 across 1 key(s):")
            && text.contains("key = stripe.api_key"),
        "exact ledger rows are counted under the canonical key, got:\n{text}"
    );
    assert!(
        text.contains("NEAR-NAMES (reported, NOT deleted)")
            && text.contains("base = stripe.api_key")
            && text.contains("stripe.api_key+resembles"),
        "near-names are reported by base plus marker, got:\n{text}"
    );
    assert!(
        text.contains("LEDGER TOTAL: 2 row(s) EXACT + 1 row(s) NEAR-NAME"),
        "got:\n{text}"
    );
    assert!(
        text.contains("2 of 2: LIVE SETTINGS [settings]"),
        "got:\n{text}"
    );
    assert!(
        text.contains("CLEARTEXT HEADLINE: 2 of 3 live settings row(s)"),
        "stripe (unsealable) + sync (legacy) are cleartext, smtp is excluded, got:\n{text}"
    );
    assert!(
        text.contains("SETTINGS TOTAL: 3 row(s)") && text.contains("1 EXCLUDED from that headline"),
        "got:\n{text}"
    );
    assert!(
        text.contains("An EXCLUDED row is listed and NOT asserted"),
        "a non-zero excluded count must carry its explanation, got:\n{text}"
    );
    assert!(
        text.contains("NOTHING DELETED"),
        "a bare invocation must say it deleted nothing, got:\n{text}"
    );
    for sentinel in [
        "ledger-sentinel-one",
        "ledger-near-sentinel",
        "settings-sentinel-value",
        "legacy-plain-sentinel",
        "smtp-sentinel",
        "settings-near-sentinel",
        "tenant-sentinel",
    ] {
        assert!(
            !text.contains(sentinel) && !stderr(&out).contains(sentinel),
            "values and near-name suffixes must never print: {sentinel} leaked"
        );
    }
}

#[test]
fn credential_deltas_text_confirm_deletes_ledger_only_and_then_reports_zero() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    seed_credential_deltas(&store);

    let out = store.run(&["credential-deltas", "--confirm"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Deleted 2 LEDGER row(s) across 1 key(s)"),
        "got:\n{text}"
    );
    assert!(
        text.contains("Deleted 0 row(s) from [settings]"),
        "the settings census is report-only even under --confirm, got:\n{text}"
    );

    let conn = rusqlite::Connection::open(store.db_path()).expect("reopen scratch store");
    let count = |sql: &str| -> i64 {
        conn.query_row(sql, [], |row| row.get(0))
            .expect("count rows")
    };
    assert_eq!(
        count("SELECT COUNT(*) FROM setting_updated WHERE key = 'stripe.api_key'"),
        0,
        "exact ledger rows are gone"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM setting_updated WHERE key LIKE 'stripe.api_key:%'"),
        1,
        "the near-name ledger row survives: reports wide, deletes narrow"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM setting_updated WHERE key = 'store.name'"),
        1,
        "non-credential ledger rows are untouched"
    );
    assert_eq!(
        count("SELECT COUNT(*) FROM settings"),
        4,
        "no settings row is ever deleted by this command"
    );
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let again = store.run(&["credential-deltas", "--confirm"]);
    assert_eq!(code(&again), 0, "stderr: {}", stderr(&again));
    assert!(
        stdout(&again).contains("Deleted 0 LEDGER rows (nothing matched at delete time)."),
        "a second confirm must report the zero arm, got:\n{}",
        stdout(&again)
    );
}

#[test]
fn credential_deltas_text_format_on_a_clean_store_reports_zeroes() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let out = store.run(&["credential-deltas"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("Ledger rows for deny-listed keys: 0 — nothing to delete."),
        "got:\n{text}"
    );
    assert!(
        text.contains("Settings rows for deny-listed keys: 0."),
        "got:\n{text}"
    );
    assert!(
        text.contains("LEDGER TOTAL: 0 row(s) EXACT + 0 row(s) NEAR-NAME"),
        "got:\n{text}"
    );
    assert!(text.contains("NOTHING DELETED"), "got:\n{text}");
    assert!(
        !text.contains("NEAR-NAMES"),
        "no near-name block on a clean store, got:\n{text}"
    );
}

#[test]
fn package_export_and_dry_run_import_report_json() {
    let store = Store::new();
    assert_eq!(
        code(&store.run(&["init-db"])),
        0,
        "stderr: {}",
        stderr(&store.run(&["init-db"]))
    );
    assert_eq!(
        code(&store.run(&["product", "create", "SKU-PKG", "Packaged", "900"])),
        0
    );

    let package = store.root().join("export.kasirpkg");
    let package_arg = package.to_str().expect("scratch path is UTF-8");
    let exported = store.run(&[
        "--format",
        "json",
        "export",
        "--output",
        package_arg,
        "--types",
        "products",
        "--password",
        "correct-horse-battery",
    ]);
    assert_eq!(code(&exported), 0, "stderr: {}", stderr(&exported));
    let document: serde_json::Value =
        serde_json::from_slice(&exported.stdout).expect("export prints one JSON document");
    assert_eq!(document["ok"], true);
    assert_eq!(document["output"], package_arg);
    assert_eq!(document["types"], serde_json::json!(["products"]));
    assert_eq!(document["products"], 1);
    assert!(document["bytes"].as_u64().expect("byte count") > 0);
    assert!(package.exists(), "the package file is written");

    let dry = store.run(&[
        "--format",
        "json",
        "import",
        "--input",
        package_arg,
        "--password",
        "correct-horse-battery",
        "--dry-run",
    ]);
    assert_eq!(code(&dry), 0, "stderr: {}", stderr(&dry));
    let document: serde_json::Value =
        serde_json::from_slice(&dry.stdout).expect("dry-run prints one JSON document");
    assert_eq!(document["ok"], true);
    assert_eq!(document["dry_run"], true);
    assert_eq!(document["products"], 1);
    assert!(
        document["store_name"]
            .as_str()
            .is_some_and(|n| !n.is_empty()),
        "the package names its store: {document}"
    );
    assert!(
        document.get("records_written").is_none(),
        "a dry run writes nothing: {document}"
    );
    assert!(
        !stdout(&dry).contains("Store:      "),
        "metadata prose must not share stdout with the JSON document: {}",
        stdout(&dry)
    );
}

#[test]
fn input_refusals_use_the_validation_exit_code() {
    let store = Store::new();

    let preset = store.run(&["--format", "json", "init-db", "--preset", "nope"]);
    assert_eq!(code(&preset), 4, "stderr: {}", stderr(&preset));
    let error: serde_json::Value =
        serde_json::from_slice(&preset.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["field"], "preset", "{error}");

    let slice = store.run(&["--format", "json", "seed-demo"]);
    assert_eq!(code(&slice), 4, "stderr: {}", stderr(&slice));
    let error: serde_json::Value =
        serde_json::from_slice(&slice.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["field"], "slice", "{error}");

    let days = store.run(&["--format", "json", "seed-demo", "--retail", "--days", "0"]);
    assert_eq!(code(&days), 4, "stderr: {}", stderr(&days));
    let error: serde_json::Value =
        serde_json::from_slice(&days.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["field"], "days", "{error}");

    assert_eq!(code(&store.run(&["init-db"])), 0);
    let output = store.run(&["--format", "json", "backup", "--output", ""]);
    assert_eq!(code(&output), 4, "stderr: {}", stderr(&output));
    let error: serde_json::Value =
        serde_json::from_slice(&output.stderr).expect("one JSON error document");
    assert_eq!(error["error"]["field"], "output", "{error}");
}

#[test]
fn export_type_refusals_are_validation_errors() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let package = store.root().join("refused.kasirpkg");
    let package_arg = package.to_str().expect("scratch path is UTF-8");
    for types in ["bogus", "products,products", "all,products"] {
        let refused = store.run(&[
            "--format",
            "json",
            "export",
            "--output",
            package_arg,
            "--types",
            types,
            "--password",
            "x",
        ]);
        assert_eq!(code(&refused), 4, "{types}: {}", stderr(&refused));
        let error: serde_json::Value =
            serde_json::from_slice(&refused.stderr).expect("a refusal is one JSON error document");
        assert_eq!(error["error"]["kind"], "validation", "{types}: {error}");
        assert_eq!(error["error"]["field"], "types", "{types}: {error}");
        assert!(
            !package.exists(),
            "{types}: a refused export must write no package"
        );
    }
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

/// The read lanes' JSON key sets are a CLI contract: a rename in a core entity
/// must fail here rather than silently change what scripts consume.
#[test]
fn read_lane_key_sets_are_frozen() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let created = store.run(&["category", "create", "CAT-1", "Cat One", "#ff0000"]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));
    let created = store.run(&[
        "product",
        "create",
        "SKU-1",
        "Prod One",
        "500",
        "--category-id",
        "CAT-1",
    ]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));
    let adjusted = store.run(&["inventory", "adjust", "SKU-1", "3"]);
    assert_eq!(code(&adjusted), 0, "stderr: {}", stderr(&adjusted));
    let created = store.run(&["customer", "create", "Cust One", "--email", "a@b.co"]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));

    let keys = |out: &std::process::Output| -> Vec<String> {
        let value: serde_json::Value =
            serde_json::from_slice(&out.stdout).expect("stdout must be JSON");
        let mut keys: Vec<String> = value
            .as_object()
            .expect("one object")
            .keys()
            .cloned()
            .collect();
        keys.sort();
        keys
    };

    let product = store.run(&["product", "get", "SKU-1", "--format", "json"]);
    assert_eq!(
        keys(&product),
        [
            "barcode",
            "brand",
            "category_id",
            "category_name",
            "cost_minor",
            "created_at",
            "default_supplier_id",
            "id",
            "images",
            "is_active",
            "name",
            "notes",
            "popularity_score",
            "price",
            "price_updated_at",
            "product_type",
            "rack_location",
            "sku",
            "stock_qty",
            "track_serial",
            "unit",
            "updated_at",
            "version",
        ]
        .map(String::from)
        .to_vec()
    );

    let category = store.run(&["category", "get", "CAT-1", "--format", "json"]);
    assert_eq!(
        keys(&category),
        ["colour", "icon", "id", "name"].map(String::from).to_vec()
    );

    let customer = store.run(&["customer", "list", "--format", "json"]);
    let customer_rows: serde_json::Value =
        serde_json::from_slice(&customer.stdout).expect("JSON array");
    let mut customer_keys: Vec<String> = customer_rows
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row.as_object())
        .expect("one customer row")
        .keys()
        .cloned()
        .collect();
    customer_keys.sort();
    assert_eq!(
        customer_keys,
        [
            "created_at",
            "currency",
            "email",
            "id",
            "loyalty_points",
            "name",
            "notes",
            "phone",
            "total_spent_minor",
            "updated_at",
        ]
        .map(String::from)
        .to_vec()
    );

    let user = store.run(&["user", "list", "--format", "json"]);
    let user_rows: serde_json::Value = serde_json::from_slice(&user.stdout).expect("JSON array");
    let mut user_keys: Vec<String> = user_rows
        .as_array()
        .and_then(|rows| rows.first())
        .and_then(|row| row.as_object())
        .expect("one user row")
        .keys()
        .cloned()
        .collect();
    user_keys.sort();
    assert_eq!(
        user_keys,
        [
            "created_at",
            "display_name",
            "id",
            "is_active",
            "role_id",
            "updated_at",
            "username",
        ]
        .map(String::from)
        .to_vec()
    );

    let inventory = store.run(&["inventory", "get", "SKU-1", "--format", "json"]);
    assert_eq!(
        keys(&inventory),
        keys(&product),
        "inventory get mirrors product get"
    );
}

#[test]
fn mutation_json_reports_the_result_object() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let created = store.run(&[
        "product", "create", "SKU-M", "Mutated", "750", "--format", "json",
    ]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));
    let value: serde_json::Value = serde_json::from_slice(&created.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["sku"], "SKU-M");
    assert_eq!(value["name"], "Mutated");

    let updated = store.run(&[
        "product",
        "update",
        "SKU-M",
        "Mutated 2",
        "900",
        "--format",
        "json",
    ]);
    assert_eq!(code(&updated), 0, "stderr: {}", stderr(&updated));
    let value: serde_json::Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["name"], "Mutated 2");

    let deleted = store.run(&["product", "delete", "SKU-M", "--format", "json"]);
    assert_eq!(code(&deleted), 0, "stderr: {}", stderr(&deleted));
    let value: serde_json::Value = serde_json::from_slice(&deleted.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["sku"], "SKU-M");

    let gone = store.run(&["product", "get", "SKU-M", "--format", "json"]);
    assert_eq!(code(&gone), 3);
}

#[test]
fn validation_matrix_exits_four_and_names_the_field() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let cases: &[(&[&str], &str, &str)] = &[
        (
            &["product", "create", "P-1", "P", "-5"],
            "price",
            "negative price",
        ),
        (
            &["product", "create", "P-2", "P", "100", "--currency", "NOPE"],
            "currency",
            "bad currency",
        ),
        (
            &[
                "product",
                "create",
                "P-3",
                "P",
                "100",
                "--product-type",
                "wizard",
            ],
            "product_type",
            "bad product type",
        ),
        (
            &["customer", "create", "C", "--email", "not-an-email"],
            "email",
            "bad email",
        ),
        (&["inventory", "adjust", "ANY", "0"], "delta", "zero delta"),
        (
            &["sale", "update-status", "any-id", "bogus"],
            "status",
            "bad sale status",
        ),
    ];

    for (args, field, label) in cases {
        let mut argv = vec!["--format", "json"];
        argv.extend_from_slice(args);
        let out = store.run(&argv);
        assert_eq!(code(&out), 4, "{label}: stderr {}", stderr(&out));
        assert!(out.stdout.is_empty(), "{label}: stdout must stay empty");
        let error: serde_json::Value = serde_json::from_slice(&out.stderr)
            .unwrap_or_else(|_| panic!("{label}: stderr must be JSON, got: {}", stderr(&out)));
        assert_eq!(error["error"]["kind"], "validation", "{label}");
        assert_eq!(error["error"]["field"], *field, "{label}");
    }
}

#[test]
fn mutations_report_a_missing_target_as_three() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    for (args, entity) in [
        (vec!["product", "update", "NOPE", "N", "100"], "product"),
        (vec!["product", "delete", "NOPE"], "product"),
        (vec!["category", "delete", "NOPE"], "category"),
    ] {
        let mut argv = vec!["--format", "json"];
        argv.extend_from_slice(&args);
        let out = store.run(&argv);
        assert_eq!(code(&out), 3, "stderr: {}", stderr(&out));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "not_found");
        assert_eq!(error["error"]["entity"], entity);
    }
}

#[test]
fn migrate_json_reports_the_applied_counts() {
    let store = Store::new();
    let first = store.run(&["migrate", "--format", "json"]);
    assert_eq!(code(&first), 0, "stderr: {}", stderr(&first));
    let value: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert!(value["after"].as_i64().unwrap() > 0);
    assert_eq!(
        value["applied"],
        value["after"].as_i64().unwrap() - value["before"].as_i64().unwrap()
    );

    let second = store.run(&["migrate", "--format", "json"]);
    assert_eq!(code(&second), 0);
    let value: serde_json::Value = serde_json::from_slice(&second.stdout).unwrap();
    assert_eq!(value["applied"], 0);
    assert_eq!(value["before"], value["after"]);
}

#[test]
fn empty_stock_variance_is_an_empty_json_array() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let out = store.run(&["stock-variance", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value, serde_json::json!([]));
    assert!(stderr(&out).is_empty(), "stderr: {}", stderr(&out));
}

/// The JSON row shape the module doc promises is frozen here: a non-empty
/// report must emit exactly the five documented keys per row, with the
/// signed difference (stored - ledger) and rows ordered by absolute
/// difference descending, so the worst disagreement is first in JSON too.
#[test]
fn stock_variance_json_rows_carry_the_frozen_key_set_and_signed_difference() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "INSERT INTO inventory_locations (id, name, type, created_at, updated_at)
             VALUES ('loc-main', 'Main', 'store', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO products (id, sku, name, price_minor, currency, created_at, updated_at) VALUES
             ('item-over', 'SV-OVER', 'Over', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
             ('item-under', 'SV-UNDER', 'Under', 1000, 'USD', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_movements (id, item_id, location_id, delta, reason, created_at) VALUES
             ('mv-1', 'item-over', 'loc-main', 10, 'sale', '2025-01-01T00:00:00.000Z'),
             ('mv-2', 'item-over', 'loc-main', -6, 'sale', '2025-01-01T00:00:00.000Z'),
             ('mv-3', 'item-under', 'loc-main', 7, 'sale', '2025-01-01T00:00:00.000Z');
         INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES
             ('item-over', 'loc-main', 8, '2025-01-01T00:00:00.000Z'),
             ('item-under', 'loc-main', 1, '2025-01-01T00:00:00.000Z');",
    )
    .expect("seed divergent pairs");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let out = store.run(&["stock-variance", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert!(stderr(&out).is_empty(), "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        value,
        serde_json::json!([
            {
                "item_id": "item-under",
                "location_id": "loc-main",
                "stored_qty": 1,
                "ledger_qty": 7,
                "difference": -6
            },
            {
                "item_id": "item-over",
                "location_id": "loc-main",
                "stored_qty": 8,
                "ledger_qty": 4,
                "difference": 4
            }
        ]),
        "exact key set, signed difference, absolute-difference order"
    );
}

#[test]
fn migrate_check_never_creates_the_file_it_inspects() {
    let store = Store::new();
    let missing = store.root().join("nope.db");

    let out = run_in(
        store.root(),
        &["--db", missing.to_str().unwrap(), "migrate", "--check"],
    );
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    assert_eq!(out.stdout, [] as [u8; 0]);
    assert!(
        stderr(&out).contains("no database"),
        "stderr: {}",
        stderr(&out)
    );
    assert!(
        !missing.exists(),
        "migrate --check must not create the file"
    );
}

#[test]
fn migrate_check_is_zero_when_current_and_one_when_pending() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let current = store.run(&["migrate", "--check", "--format", "json"]);
    assert_eq!(code(&current), 0, "stderr: {}", stderr(&current));
    let value: serde_json::Value = serde_json::from_slice(&current.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["pending"], serde_json::json!([]));
    assert!(value["applied"].as_i64().unwrap() > 0);

    // Remove one ledger row: the registry still lists that migration, so the
    // check must report it and exit 1.
    let conn = rusqlite::Connection::open(store.db_path()).unwrap();
    let removed: String = conn
        .query_row("SELECT id FROM schema_migrations LIMIT 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    conn.execute("DELETE FROM schema_migrations WHERE id = ?1", [&removed])
        .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let pending = store.run(&["migrate", "--check", "--format", "json"]);
    assert_eq!(code(&pending), 1, "stderr: {}", stderr(&pending));
    let value: serde_json::Value = serde_json::from_slice(&pending.stdout).unwrap();
    assert_eq!(value["ok"], false);
    assert_eq!(value["pending"], serde_json::json!([removed]));
}

#[test]
fn db_status_reports_the_migration_state() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let out = store.run(&["db", "status", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["database"], store.db());
    assert_eq!(value["migrations"]["pending"], 0);
    assert!(value["migrations"]["applied"].as_i64().unwrap() > 0);
    assert!(
        value["store_name"]
            .as_str()
            .is_some_and(|name| !name.is_empty()),
        "store name must be reported, got {:?}",
        value["store_name"]
    );
    assert!(value["size_bytes"].as_i64().unwrap() > 0);
}

#[test]
fn db_status_applied_never_exceeds_the_registry_total() {
    // A store last migrated by a NEWER build carries ledger ids this
    // build registry does not know. `migrate --check` counts applied as
    // registry-minus-pending; `db status` counted raw ledger rows, so
    // the two diagnostics disagreed and status reported more applied
    // migrations than exist (applied > total, pending 0).
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let conn = rusqlite::Connection::open(store.db_path()).unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (id) VALUES (?1)",
        ["9999_from_a_newer_build"],
    )
    .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let check = store.run(&["migrate", "--check", "--format", "json"]);
    assert_eq!(code(&check), 0, "stderr: {}", stderr(&check));
    let check: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();

    let out = store.run(&["db", "status", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let migrations = &value["migrations"];
    assert_eq!(migrations["pending"], 0);
    assert_eq!(
        migrations["applied"], migrations["total"],
        "applied must not exceed the registry total: {migrations}"
    );
    assert_eq!(
        migrations["applied"], check["applied"],
        "db status and migrate --check must agree on applied"
    );
    assert_eq!(migrations["total"], check["total"]);
}

/// Mutation survivor: `db status` applied is registry-minus-pending. Every
/// other status fixture is fully migrated (pending 0), where a
/// `total + pending` mutant reads identically. Drop two ledger rows so
/// pending is non-zero and the arithmetic is observable; status and
/// `migrate --check` must still agree.
#[test]
fn db_status_applied_is_total_minus_pending_when_migrations_are_pending() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let conn = rusqlite::Connection::open(store.db_path()).unwrap();
    conn.execute(
        "DELETE FROM schema_migrations WHERE id IN (SELECT id FROM schema_migrations LIMIT 2)",
        [],
    )
    .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let check = store.run(&["migrate", "--check", "--format", "json"]);
    assert_eq!(code(&check), 1, "stderr: {}", stderr(&check));
    let check: serde_json::Value = serde_json::from_slice(&check.stdout).unwrap();
    assert_eq!(check["pending"].as_array().unwrap().len(), 2);

    let out = store.run(&["db", "status", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let migrations = &value["migrations"];
    assert_eq!(migrations["pending"], 2);
    assert_eq!(
        migrations["applied"].as_i64().unwrap() + 2,
        migrations["total"].as_i64().unwrap(),
        "applied + pending must equal the registry total: {migrations}"
    );
    assert_eq!(migrations["applied"], check["applied"]);
}

#[test]
fn db_check_is_clean_on_a_migrated_store() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let out = store.run(&["db", "check", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value, serde_json::json!([]));
}

#[test]
fn db_check_reports_foreign_key_violations() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    // Foreign keys are off by default on a fresh rusqlite connection, so this
    // orphan row is exactly the class of damage `foreign_key_check` exists to
    // catch: a sale line whose sale is not in the store.
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF; \
         INSERT INTO sale_lines \
         (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, tax_minor, tenant_id) \
         VALUES ('line-orphan', 'sale-missing', 'SKU', 1, 100, 100, 'USD', 0, 0, 'default');",
    )
    .expect("plant orphan sale line");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let out = store.run(&["db", "check", "--format", "json"]);
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    let findings: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert!(
        findings
            .as_array()
            .unwrap()
            .iter()
            .any(|finding| finding["check"] == "foreign_key"
                && finding["detail"].as_str().unwrap().contains("sale_lines")),
        "expected a sale_lines foreign-key finding, got {findings}"
    );
}

#[test]
fn db_check_reports_a_damaged_page_instead_of_dying() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    // Damage a live index page. Diagnostics open read-only, so the tree
    // walk reaches the damage and reports it; before that, setting WAL
    // on the writable open failed first and `db check` printed a bare
    // runtime error with no findings.
    damage_a_live_index_page(store.db_path());

    let out = store.run(&["db", "check", "--format", "json"]);
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    let findings: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let findings = findings.as_array().expect("findings array");
    assert!(!findings.is_empty(), "damage must not pass as clean");
    assert!(
        findings
            .iter()
            .all(|finding| finding["check"] == "integrity"),
        "expected integrity findings, got {findings:?}"
    );
}

#[test]
fn db_vacuum_is_a_dry_run_until_confirmed() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let before = std::fs::read(store.db_path()).unwrap();

    let dry = store.run(&["db", "vacuum", "--format", "json"]);
    assert_eq!(code(&dry), 0, "stderr: {}", stderr(&dry));
    let value: serde_json::Value = serde_json::from_slice(&dry.stdout).unwrap();
    assert_eq!(value["confirmed"], false);
    assert_eq!(
        std::fs::read(store.db_path()).unwrap(),
        before,
        "dry-run must not touch the file"
    );

    let confirmed = store.run(&["db", "vacuum", "--confirm", "--format", "json"]);
    assert_eq!(code(&confirmed), 0, "stderr: {}", stderr(&confirmed));
    let value: serde_json::Value = serde_json::from_slice(&confirmed.stdout).unwrap();
    assert_eq!(value["confirmed"], true);
    assert!(value["size_after_bytes"].as_i64().unwrap() > 0);
    // Mutation survivor: reclaimed is before-minus-after, never their sum.
    let before_bytes = value["size_before_bytes"].as_i64().unwrap();
    let after_bytes = value["size_after_bytes"].as_i64().unwrap();
    assert_eq!(
        value["reclaimed_bytes"].as_i64().unwrap(),
        before_bytes - after_bytes,
        "reclaimed must be size_before - size_after: {value}"
    );
}

#[test]
fn db_status_text_format_names_the_store_and_migrations() {
    // Every other db black-box test passes --format json; the default text
    // rendering an operator actually reads was unpinned.
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let out = store.run(&["db", "status"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains(&format!("database:      {}", store.db())),
        "status text must name the database path, got:\n{text}"
    );
    assert!(text.contains("journal mode:"), "got:\n{text}");
    assert!(
        text.contains("migrations:") && text.contains("0 pending"),
        "a migrated store must report zero pending migrations, got:\n{text}"
    );
    let store_line = text
        .lines()
        .find(|line| line.starts_with("store name:"))
        .unwrap_or_else(|| panic!("no store name line in:\n{text}"));
    assert!(
        !store_line.contains("(unset)"),
        "init-db names the store, so status must not call it unset: {store_line}"
    );
    assert!(text.contains("currency:"), "got:\n{text}");
}

#[test]
fn db_check_text_format_reports_clean_full_and_quick() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    let full = store.run(&["db", "check"]);
    assert_eq!(code(&full), 0, "stderr: {}", stderr(&full));
    assert!(
        stdout(&full).contains("ok: no full integrity or foreign-key problems"),
        "got: {}",
        stdout(&full)
    );

    let quick = store.run(&["db", "check", "--quick"]);
    assert_eq!(code(&quick), 0, "stderr: {}", stderr(&quick));
    assert!(
        stdout(&quick).contains("ok: no quick integrity or foreign-key problems"),
        "the quick arm must name itself, got: {}",
        stdout(&quick)
    );
}

#[test]
fn db_check_text_format_lists_findings_and_exits_one() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    // Same orphan plant as the JSON foreign-key test: the text rendering
    // must list the finding, not just exit non-zero.
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF; \
         INSERT INTO sale_lines \
         (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, tax_minor, tenant_id) \
         VALUES ('line-orphan', 'sale-missing', 'SKU', 1, 100, 100, 'USD', 0, 0, 'default');",
    )
    .expect("plant orphan sale line");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let out = store.run(&["db", "check"]);
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("foreign_key:") && text.contains("sale_lines"),
        "text findings must name the check and table, got:\n{text}"
    );
    // CliError::Finding is silent by design: the findings document is the
    // report, and a second error shape after it would double-report.
    assert_eq!(
        stderr(&out),
        "",
        "findings must not be followed by a second error report"
    );
}

#[test]
fn db_vacuum_text_format_dry_run_then_confirmed() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let before = std::fs::read(store.db_path()).unwrap();

    let dry = store.run(&["db", "vacuum"]);
    assert_eq!(code(&dry), 0, "stderr: {}", stderr(&dry));
    let text = stdout(&dry);
    assert!(text.contains("reclaimable:"), "got:\n{text}");
    assert!(
        text.contains("dry run") && text.contains("--confirm"),
        "the dry run must say how to confirm, got:\n{text}"
    );
    assert_eq!(
        std::fs::read(store.db_path()).unwrap(),
        before,
        "dry-run must not touch the file"
    );

    let confirmed = store.run(&["db", "vacuum", "--confirm"]);
    assert_eq!(code(&confirmed), 0, "stderr: {}", stderr(&confirmed));
    let text = stdout(&confirmed);
    assert!(
        text.contains(&format!("vacuumed {}", store.db())),
        "the confirmed arm must name the vacuumed file, got:\n{text}"
    );
}

#[test]
fn backup_verify_reports_a_verified_snapshot() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let backup = store.root().join("verified.db");

    let out = store.run(&[
        "backup",
        "--output",
        backup.to_str().unwrap(),
        "--verify",
        "--format",
        "json",
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["verified"], true);
    assert_eq!(value["findings"], serde_json::json!([]));
    assert!(backup.is_file());
}

#[test]
fn list_paging_round_trips_and_notes_truncation() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    for (sku, name) in [("S-A", "Alpha"), ("S-B", "Bravo"), ("S-C", "Charlie")] {
        let out = store.run(&["product", "create", sku, name, "100"]);
        assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    }

    let page_one = store.run(&["product", "list", "--limit", "2", "--format", "json"]);
    assert_eq!(code(&page_one), 0, "stderr: {}", stderr(&page_one));
    let rows: serde_json::Value = serde_json::from_slice(&page_one.stdout).unwrap();
    let names: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha", "Bravo"]);
    assert!(
        stderr(&page_one).contains("truncated to 2 row(s); pass --offset 2 to continue"),
        "a cut page must say so and name the continuation offset: {}",
        stderr(&page_one)
    );

    let unpaged = store.run(&["product", "list", "--format", "json"]);
    assert_eq!(code(&unpaged), 0, "stderr: {}", stderr(&unpaged));
    let rows: serde_json::Value = serde_json::from_slice(&unpaged.stdout).unwrap();
    assert_eq!(
        rows.as_array().unwrap().len(),
        3,
        "an unpaged list returns every row"
    );
    assert!(
        !stderr(&unpaged).contains("truncated"),
        "an unpaged list is not cut: {}",
        stderr(&unpaged)
    );

    let exact = store.run(&["product", "list", "--limit", "3", "--format", "json"]);
    assert_eq!(code(&exact), 0, "stderr: {}", stderr(&exact));
    let rows: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert!(
        !stderr(&exact).contains("truncated"),
        "an exact-fit page is not cut: {}",
        stderr(&exact)
    );

    let page_two = store.run(&[
        "product", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&page_two), 0, "stderr: {}", stderr(&page_two));
    let rows: serde_json::Value = serde_json::from_slice(&page_two.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["name"], "Charlie");
    assert!(
        !stderr(&page_two).contains("truncated"),
        "a short page must not claim truncation: {}",
        stderr(&page_two)
    );
}

#[test]
fn list_paging_validates_the_bounds() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    for (args, field) in [
        (vec!["product", "list", "--limit", "0"], "limit"),
        (vec!["product", "list", "--limit", "1001"], "limit"),
        (vec!["product", "list", "--offset", "-1"], "offset"),
        (vec!["sale", "list", "--limit", "0"], "limit"),
        (vec!["sale", "list", "--offset", "-1"], "offset"),
    ] {
        let mut argv = vec!["--format", "json"];
        argv.extend_from_slice(&args);
        let out = store.run(&argv);
        assert_eq!(code(&out), 4, "{args:?}: stderr {}", stderr(&out));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["error"]["kind"], "validation");
        assert_eq!(error["error"]["field"], field);
    }
}

/// `sale list` is the one list lane over an append-only table: without a
/// bound it loads the whole history. Paging is pushed into SQL and the same
/// stderr truncation note the other lists use.
#[test]
fn sale_list_pages_and_notes_truncation() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let conn = rusqlite::Connection::open(&store.db).unwrap();
    for (id, created) in [
        ("sale-1", "2026-12-24T10:00:00.000Z"),
        ("sale-2", "2026-12-24T11:00:00.000Z"),
        ("sale-3", "2026-12-24T12:00:00.000Z"),
    ] {
        conn.execute(
            "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                                line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES (?1, 'u1', 'completed', 100, 'cash', 'USD', 1, 100, 0, ?2, ?2)",
            rusqlite::params![id, created],
        )
        .unwrap();
    }
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let page = store.run(&["sale", "list", "--limit", "2", "--format", "json"]);
    assert_eq!(code(&page), 0, "stderr: {}", stderr(&page));
    let rows: serde_json::Value = serde_json::from_slice(&page.stdout).unwrap();
    let ids: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["sale-3", "sale-2"]);
    assert!(
        stderr(&page).contains("truncated to 2 row(s)"),
        "stderr: {}",
        stderr(&page)
    );

    let tail = store.run(&[
        "sale", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&tail), 0, "stderr: {}", stderr(&tail));
    let rows: serde_json::Value = serde_json::from_slice(&tail.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], "sale-1");

    let offset_only = store.run(&["sale", "list", "--offset", "2", "--format", "json"]);
    assert_eq!(code(&offset_only), 0, "stderr: {}", stderr(&offset_only));
    let rows: serde_json::Value = serde_json::from_slice(&offset_only.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], "sale-1");

    let all = store.run(&["sale", "list", "--format", "json"]);
    assert_eq!(code(&all), 0, "stderr: {}", stderr(&all));
    let rows: serde_json::Value = serde_json::from_slice(&all.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert!(!stderr(&all).contains("truncated"));
}

/// An exactly-full page is not a truncated page: with precisely `--limit`
/// rows in the store there is nothing behind the cap, so no truncation note
/// may print. (Mutation pin: `>=` in place of `>` on the probe comparison
/// printed the note here, telling the operator to page past the end.)
#[test]
fn sale_list_exactly_full_page_is_not_reported_truncated() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let conn = rusqlite::Connection::open(&store.db).unwrap();
    for (id, created) in [
        ("sale-1", "2026-12-24T10:00:00.000Z"),
        ("sale-2", "2026-12-24T11:00:00.000Z"),
    ] {
        conn.execute(
            "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                                line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES (?1, 'u1', 'completed', 100, 'cash', 'USD', 1, 100, 0, ?2, ?2)",
            rusqlite::params![id, created],
        )
        .unwrap();
    }
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let page = store.run(&["sale", "list", "--limit", "2", "--format", "json"]);
    assert_eq!(code(&page), 0, "stderr: {}", stderr(&page));
    let rows: serde_json::Value = serde_json::from_slice(&page.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(
        !stderr(&page).contains("truncated"),
        "exactly --limit rows exist, so nothing is truncated: {}",
        stderr(&page)
    );
}

/// A full 1000-row page must still learn that more rows exist; the core's
/// probe clamp has one row of headroom for exactly this.
#[test]
fn sale_list_reports_truncation_at_the_maximum_page() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let conn = rusqlite::Connection::open(&store.db).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    for i in 0..1001 {
        tx.execute(
            "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                                line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES (?1, 'u1', 'completed', 100, 'cash', 'USD', 1, 100, 0, ?2, ?2)",
            rusqlite::params![
                format!("sale-{i:04}"),
                format!("2026-12-24T10:{:02}:{:02}.000Z", i / 60, i % 60)
            ],
        )
        .unwrap();
    }
    tx.commit().unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let page = store.run(&["sale", "list", "--limit", "1000", "--format", "json"]);
    assert_eq!(code(&page), 0, "stderr: {}", stderr(&page));
    let rows: serde_json::Value = serde_json::from_slice(&page.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1000);
    assert!(
        stderr(&page).contains("truncated to 1000 row(s)"),
        "stderr: {}",
        stderr(&page)
    );
}

/// `init-db` and `seed-demo` are mutations, so JSON mode must still leave a
/// document on stdout instead of the empty stream they used to produce.
#[test]
fn maintenance_mutations_report_json() {
    let store = Store::new();
    let init = store.run(&["init-db", "--format", "json"]);
    assert_eq!(code(&init), 0, "stderr: {}", stderr(&init));
    let doc: serde_json::Value = serde_json::from_slice(&init.stdout).unwrap();
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["preset"], "simple-retail");

    let seed = store.run(&["seed-demo", "--retail", "--days", "1", "--format", "json"]);
    assert_eq!(code(&seed), 0, "stderr: {}", stderr(&seed));
    let doc: serde_json::Value = serde_json::from_slice(&seed.stdout).unwrap();
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["slices"], serde_json::json!(["retail"]));
    assert_eq!(doc["days"], 1);
}

/// `--quiet` suppresses progress on stderr. The maintenance lanes printed with
/// bare `eprintln!` and ignored the flag; the security warning about the seeded
/// PIN is not progress and stays visible.
#[test]
fn quiet_suppresses_progress_on_maintenance_lanes() {
    let store = Store::new();

    let migrate = store.run(&["migrate", "--quiet"]);
    assert_eq!(code(&migrate), 0, "stderr: {}", stderr(&migrate));
    assert!(!stderr(&migrate).contains("applying migrations..."));
    assert!(stderr(&migrate).contains("applied"));

    let init = store.run(&["init-db", "--quiet"]);
    assert_eq!(code(&init), 0, "stderr: {}", stderr(&init));
    assert!(!stderr(&init).contains("seeding database with preset"));
    assert!(!stderr(&init).contains("seeding currencies"));
    assert!(stderr(&init).contains("one-time admin PIN"));
    assert!(stderr(&init).contains("database initialised successfully"));

    let backup_path = std::path::Path::new(&store.db).with_file_name("quiet-backup.db");
    let backup = store.run(&[
        "backup",
        "--output",
        backup_path.to_str().unwrap(),
        "--quiet",
    ]);
    assert_eq!(code(&backup), 0, "stderr: {}", stderr(&backup));
    assert!(!stderr(&backup).contains("creating backup"));
    assert!(stderr(&backup).contains("backup complete"));

    let seed = store.run(&["seed-demo", "--retail", "--days", "1", "--quiet"]);
    assert_eq!(code(&seed), 0, "stderr: {}", stderr(&seed));
    assert!(!stderr(&seed).contains("Seeding retail"));
    assert!(!stderr(&seed).contains("✅"));
    assert!(!stderr(&seed).contains("day 1 of 1"));
    assert!(stderr(&seed).contains("Done."));
}

/// Package export/import printed progress with bare `eprintln!` too; the
/// export outcome line stays visible so a scripted caller sees where the file
/// went.
#[test]
fn quiet_suppresses_package_progress() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let package = std::path::Path::new(&store.db).with_file_name("quiet.kasirpkg");

    let export = store.run(&[
        "export",
        "--output",
        package.to_str().unwrap(),
        "--password",
        "pw12345678",
        "--quiet",
    ]);
    assert_eq!(code(&export), 0, "stderr: {}", stderr(&export));
    assert!(!stderr(&export).contains("exporting data..."));
    assert!(!stderr(&export).contains("encrypting"));
    assert!(stderr(&export).contains("exported to"));

    let import = store.run(&[
        "import",
        "--input",
        package.to_str().unwrap(),
        "--password",
        "pw12345678",
        "--dry-run",
        "--quiet",
    ]);
    assert_eq!(code(&import), 0, "stderr: {}", stderr(&import));
    assert!(!stderr(&import).contains("reading"));
    assert!(!stderr(&import).contains("decrypting"));
}

#[test]
fn every_list_family_pages() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    assert_eq!(code(&store.run(&["init-db"])), 0);
    for (id, name) in [("C-1", "Alpha"), ("C-2", "Bravo"), ("C-3", "Charlie")] {
        let out = store.run(&["category", "create", id, name, "#000000"]);
        assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    }
    for name in ["Alpha", "Bravo", "Charlie"] {
        let out = store.run(&["customer", "create", name]);
        assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    }

    let category = store.run(&[
        "category", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&category), 0, "stderr: {}", stderr(&category));
    let rows: serde_json::Value = serde_json::from_slice(&category.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["name"], "Charlie");

    let customer = store.run(&[
        "customer", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&customer), 0, "stderr: {}", stderr(&customer));
    let rows: serde_json::Value = serde_json::from_slice(&customer.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["name"], "Charlie");

    let users = store.run(&["user", "list", "--limit", "1", "--format", "json"]);
    assert_eq!(code(&users), 0, "stderr: {}", stderr(&users));
    let rows: serde_json::Value = serde_json::from_slice(&users.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
}

/// Customer paging notes truncation like the product/sale lanes: a cut
/// page says so on stderr (stdout stays a clean JSON document), the
/// continuation page returns the remainder with no note, and an exact-fit
/// page is not reported as truncated.
#[test]
fn customer_list_pages_and_notes_truncation() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    for name in ["Alpha", "Bravo", "Charlie"] {
        let out = store.run(&["customer", "create", name]);
        assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    }

    let page_one = store.run(&["customer", "list", "--limit", "2", "--format", "json"]);
    assert_eq!(code(&page_one), 0, "stderr: {}", stderr(&page_one));
    let rows: serde_json::Value = serde_json::from_slice(&page_one.stdout).unwrap();
    let names: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Alpha", "Bravo"]);
    assert!(
        stderr(&page_one).contains("truncated to 2 row(s); pass --offset 2 to continue"),
        "a cut page must say so: {}",
        stderr(&page_one)
    );

    let page_two = store.run(&[
        "customer", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&page_two), 0, "stderr: {}", stderr(&page_two));
    let rows: serde_json::Value = serde_json::from_slice(&page_two.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["name"], "Charlie");
    assert!(
        !stderr(&page_two).contains("truncated"),
        "the remainder page is not cut: {}",
        stderr(&page_two)
    );

    let exact = store.run(&["customer", "list", "--limit", "3", "--format", "json"]);
    assert_eq!(code(&exact), 0, "stderr: {}", stderr(&exact));
    let rows: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 3);
    assert!(
        !stderr(&exact).contains("truncated"),
        "an exact-fit page is not cut: {}",
        stderr(&exact)
    );
}

/// The seeded admin, as the CLI itself reports it.
fn seeded_admin(store: &Store) -> serde_json::Value {
    let out = store.run(&["user", "list", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let rows: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    rows.as_array()
        .expect("user list array")
        .first()
        .expect("init-db seeds an admin")
        .clone()
}

/// Mutation survivor: the user lane's truncation probe is `rows > limit`.
/// Product and sale exact-fit pages were pinned, the user twin was not, so
/// a `>=` mutant reported an exactly-full user page as truncated.
#[test]
fn user_list_exactly_full_page_is_not_reported_truncated() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);

    // init-db seeds exactly one user: --limit 1 is an exact fit.
    let exact = store.run(&["user", "list", "--limit", "1", "--format", "json"]);
    assert_eq!(code(&exact), 0, "stderr: {}", stderr(&exact));
    let rows: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert!(
        !stderr(&exact).contains("truncated"),
        "exactly --limit users exist, so nothing is truncated: {}",
        stderr(&exact)
    );

    let conn = rusqlite::Connection::open(store.db_path()).unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id) \
         SELECT 'user-second', 'second', pin_hash, 'Second', role_id FROM users LIMIT 1",
        [],
    )
    .unwrap();
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let cut = store.run(&["user", "list", "--limit", "1", "--format", "json"]);
    assert_eq!(code(&cut), 0, "stderr: {}", stderr(&cut));
    let rows: serde_json::Value = serde_json::from_slice(&cut.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert!(
        stderr(&cut).contains("truncated to 1 row(s); pass --offset 1 to continue"),
        "a cut user page must say so: {}",
        stderr(&cut)
    );
}

#[test]
fn user_update_keeps_omitted_fields_and_can_deactivate() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let admin = seeded_admin(&store);
    let id = admin["id"].as_str().unwrap();

    let out = store.run(&[
        "user",
        "update",
        id,
        "--display-name",
        "Operator",
        "--active",
        "false",
        "--format",
        "json",
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["user"]["display_name"], "Operator");
    assert_eq!(value["user"]["is_active"], false);
    assert_eq!(
        value["user"]["username"], admin["username"],
        "the omitted username must survive"
    );
    assert_eq!(value["user"]["role_id"], admin["role_id"]);

    let get = store.run(&["user", "get", id, "--format", "json"]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    let fetched: serde_json::Value = serde_json::from_slice(&get.stdout).unwrap();
    assert_eq!(fetched["display_name"], "Operator");
    assert_eq!(fetched["is_active"], false);
}

#[test]
fn user_update_unknown_user_exits_three() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let out = store.run(&[
        "user",
        "update",
        "user-missing",
        "--display-name",
        "Ghost",
        "--format",
        "json",
    ]);
    assert_eq!(code(&out), 3, "stderr: {}", stderr(&out));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "not_found");
}

#[test]
fn user_set_pin_never_echoes_the_plaintext() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let admin = seeded_admin(&store);
    let id = admin["id"].as_str().unwrap();

    let out = store.run(&["user", "set-pin", id, "--pin", "9999", "--format", "json"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("9999"),
        "the PIN must never be printed: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert!(
        value["user"].get("pin_hash").is_none(),
        "no credential verifier in the result: {value}"
    );

    // The read lanes must not expose it either.
    let get = store.run(&["user", "get", id, "--format", "json"]);
    let fetched: serde_json::Value = serde_json::from_slice(&get.stdout).unwrap();
    assert!(fetched.get("pin_hash").is_none());
    assert!(!String::from_utf8_lossy(&get.stdout).contains("argon2"));
}

#[test]
fn user_set_pin_refuses_a_short_pin() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let admin = seeded_admin(&store);
    let id = admin["id"].as_str().unwrap();

    let out = store.run(&["user", "set-pin", id, "--pin", "123", "--format", "json"]);
    assert_eq!(code(&out), 4, "stderr: {}", stderr(&out));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "validation");
    assert_eq!(error["error"]["field"], "pin");
}

#[test]
fn settings_set_get_and_list_redact_credentials() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let set = store.run(&[
        "settings",
        "set",
        "store.name",
        "Warung Test",
        "--format",
        "json",
    ]);
    assert_eq!(code(&set), 0, "stderr: {}", stderr(&set));
    let value: serde_json::Value = serde_json::from_slice(&set.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["key"], "store.name");
    assert_eq!(value["value"], "Warung Test");

    let get = store.run(&["settings", "get", "store.name", "--format", "json"]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    let value: serde_json::Value = serde_json::from_slice(&get.stdout).unwrap();
    assert_eq!(value["value"], "Warung Test");
    assert_eq!(value["redacted"], false);

    // Plant a credential row directly: the CLI must never print its value.
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute(
        "INSERT OR REPLACE INTO settings (key, value) VALUES ('sync_api_key', 'sk-live-secret')",
        [],
    )
    .expect("plant credential row");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let list = store.run(&["settings", "list", "--format", "json"]);
    assert_eq!(code(&list), 0, "stderr: {}", stderr(&list));
    assert!(
        !String::from_utf8_lossy(&list.stdout).contains("sk-live-secret"),
        "the credential value must not reach stdout"
    );
    let rows: serde_json::Value = serde_json::from_slice(&list.stdout).unwrap();
    let credential = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == "sync_api_key")
        .expect("the planted row is listed");
    assert_eq!(credential["redacted"], true);
    assert!(credential["value"].is_null());

    let text = store.run(&["settings", "list"]);
    assert_eq!(code(&text), 0, "stderr: {}", stderr(&text));
    assert!(String::from_utf8_lossy(&text.stdout).contains("sync_api_key = <redacted>"));
}

#[test]
fn settings_set_refuses_unknown_and_credential_keys() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);

    let typo = store.run(&["settings", "set", "store.nmae", "typo", "--format", "json"]);
    assert_eq!(code(&typo), 4, "stderr: {}", stderr(&typo));
    let error: serde_json::Value = serde_json::from_slice(&typo.stderr).unwrap();
    assert_eq!(error["error"]["field"], "key");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("store.name")
    );

    let credential = store.run(&[
        "settings",
        "set",
        "sync_api_key",
        "sk-live",
        "--format",
        "json",
    ]);
    assert_eq!(code(&credential), 4, "stderr: {}", stderr(&credential));
    let error: serde_json::Value = serde_json::from_slice(&credential.stderr).unwrap();
    assert_eq!(error["error"]["field"], "key");

    let get = store.run(&["settings", "get", "sync_api_key", "--format", "json"]);
    assert_eq!(code(&get), 4, "stderr: {}", stderr(&get));
}

#[test]
fn settings_get_missing_exits_three() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["migrate"])), 0);
    let out = store.run(&["settings", "get", "store.name", "--format", "json"]);
    assert_eq!(code(&out), 3, "stderr: {}", stderr(&out));
    let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
    assert_eq!(error["error"]["kind"], "not_found");
    assert_eq!(error["error"]["entity"], "setting");
}

fn seed_audit_rows(store: &Store) {
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) VALUES
            ('aud-1', 'user-1', 'sale.create',   'sale',   'sale-1', '{\"total\":1000}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-2', 'user-2', 'sale.void',     'sale',   'sale-2', '{}', 'success', '2025-01-01T12:05:00.000Z'),
            ('aud-3', 'user-1', 'product.create','product','prod-1', '{}', 'success', '2025-01-01T13:00:00.000Z'),
            ('aud-4', 'system', 'user.login',    'user',   'user-1', '{}', 'failure', '2025-01-01T14:00:00.000Z');",
    )
    .expect("seed audit rows");
}

#[test]
fn audit_list_filters_window_actor_action_and_outcome() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    seed_audit_rows(&store);

    let since = store.run(&[
        "audit",
        "list",
        "--since",
        "2025-01-01T12:03:00Z",
        "--format",
        "json",
    ]);
    assert_eq!(code(&since), 0, "stderr: {}", stderr(&since));
    let rows: serde_json::Value = serde_json::from_slice(&since.stdout).unwrap();
    let ids: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["aud-4", "aud-3", "aud-2"]);
    assert_eq!(rows[1]["details"], serde_json::json!({}));

    let actor = store.run(&["audit", "list", "--actor", "user-1", "--format", "json"]);
    let rows: serde_json::Value = serde_json::from_slice(&actor.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert_eq!(rows[0]["id"], "aud-3");

    let action = store.run(&["audit", "list", "--action", "void", "--format", "json"]);
    let rows: serde_json::Value = serde_json::from_slice(&action.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], "aud-2");

    let failure = store.run(&["audit", "list", "--outcome", "failure", "--format", "json"]);
    let rows: serde_json::Value = serde_json::from_slice(&failure.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 1);
    assert_eq!(rows[0]["id"], "aud-4");

    // Mutation survivor: the probe fetches limit + 1 rows, so a cut page
    // notes the truncation and an exact-fit page does not. Dropping the
    // +1 kept every row assertion green while the note never fired.
    let cut = store.run(&["audit", "list", "--limit", "2", "--format", "json"]);
    assert_eq!(code(&cut), 0, "stderr: {}", stderr(&cut));
    let rows: serde_json::Value = serde_json::from_slice(&cut.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2);
    assert!(
        stderr(&cut).contains("truncated to 2 row(s); pass --offset 2 to continue"),
        "a cut audit page must say so: {}",
        stderr(&cut)
    );

    let exact = store.run(&["audit", "list", "--limit", "4", "--format", "json"]);
    assert_eq!(code(&exact), 0, "stderr: {}", stderr(&exact));
    let rows: serde_json::Value = serde_json::from_slice(&exact.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 4);
    assert!(
        !stderr(&exact).contains("truncated"),
        "an exact-fit audit page is not cut: {}",
        stderr(&exact)
    );

    let page = store.run(&[
        "audit", "list", "--limit", "2", "--offset", "2", "--format", "json",
    ]);
    assert_eq!(code(&page), 0, "stderr: {}", stderr(&page));
    let rows: serde_json::Value = serde_json::from_slice(&page.stdout).unwrap();
    let ids: Vec<&str> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec!["aud-2", "aud-1"]);
}

#[test]
fn audit_list_rejects_bad_filters() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    for (args, field) in [
        (vec!["audit", "list", "--since", "yesterday"], "since"),
        (vec!["audit", "list", "--outcome", "ok"], "outcome"),
        (vec!["audit", "list", "--limit", "0"], "limit"),
        (vec!["audit", "list", "--limit", "201"], "limit"),
        (vec!["audit", "list", "--offset", "-1"], "offset"),
    ] {
        let mut argv = args.clone();
        argv.extend_from_slice(&["--format", "json"]);
        let out = store.run(&argv);
        assert_eq!(code(&out), 4, "{args:?}: stderr {}", stderr(&out));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["error"]["field"], field, "{args:?}");
    }
}

#[test]
fn export_csv_window_writes_a_file_and_reports_rows() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let report = store.root().join("reports").join("daily.csv");

    let out = store.run(&[
        "export-csv",
        "daily-summary",
        "--from",
        "2000-01-01",
        "--to",
        "2000-01-02",
        "--output",
        report.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(value["ok"], true);
    assert_eq!(value["kind"], "daily-summary");
    assert_eq!(value["from"], "2000-01-01");
    assert_eq!(value["to"], "2000-01-02");
    assert_eq!(value["rows"], 0);

    let written = std::fs::read_to_string(&report).expect("report file exists");
    assert_eq!(
        written, "sale_id,total_minor,currency,line_count,status,created_at\n",
        "an empty window still writes the header"
    );
}

#[test]
fn export_csv_rejects_bad_windows() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);

    for (args, field) in [
        (
            vec!["export-csv", "daily-summary", "--from", "2026-01-01"],
            "from",
        ),
        (
            vec![
                "export-csv",
                "daily-summary",
                "--from",
                "2026-01-02",
                "--to",
                "2026-01-01",
            ],
            "from",
        ),
        (
            vec![
                "export-csv",
                "daily-summary",
                "--from",
                "01/02/2026",
                "--to",
                "2026-01-03",
            ],
            "from",
        ),
    ] {
        let mut argv = args.clone();
        argv.extend_from_slice(&["--format", "json"]);
        let out = store.run(&argv);
        assert_eq!(code(&out), 4, "{args:?}: stderr {}", stderr(&out));
        let error: serde_json::Value = serde_json::from_slice(&out.stderr).unwrap();
        assert_eq!(error["error"]["field"], field, "{args:?}");
    }
}

/// The default (text) customer read lanes: a populated list renders its
/// table (absent contacts as `-`), and `get` renders every field, with
/// absent contacts as `(none)` and lifetime spend in major units. The JSON
/// lanes are pinned elsewhere; the text lanes had no success-path pin.
#[test]
fn customer_default_text_list_and_get_render_rows_and_absent_contacts() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let created = store.run(&[
        "customer",
        "create",
        "Cust One",
        "--email",
        "a@b.co",
        "--phone",
        "081234567890",
        "--notes",
        "vip",
    ]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));
    assert!(
        stdout(&created).contains("Created customer: Cust One ("),
        "text create names the customer: {}",
        stdout(&created)
    );
    let created = store.run(&["customer", "create", "Cust Two"]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));

    let list = store.run(&["customer", "list"]);
    assert_eq!(code(&list), 0, "stderr: {}", stderr(&list));
    let text = stdout(&list);
    for needle in [
        "ID",
        "Name",
        "Email",
        "Phone",
        "Cust One",
        "a@b.co",
        "081234567890",
        "Cust Two",
    ] {
        assert!(
            text.contains(needle),
            "text list must contain {needle:?}:\n{text}"
        );
    }
    let two_row = text
        .lines()
        .find(|line| line.contains("Cust Two"))
        .expect("Cust Two row in text list");
    assert!(
        two_row.trim_end().ends_with('-'),
        "absent contacts render as '-' in the list: {two_row:?}"
    );

    // Resolve ids through the JSON lane, then plant spend/points so the
    // text detail has non-default values to render.
    let json = store.run(&["customer", "list", "--format", "json"]);
    let rows: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    let id_of = |name: &str| {
        rows.as_array()
            .unwrap()
            .iter()
            .find(|row| row["name"] == name)
            .unwrap_or_else(|| panic!("{name} in JSON list: {rows}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let one = id_of("Cust One");
    let two = id_of("Cust Two");
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute(
        "UPDATE customers SET loyalty_points = 7, total_spent_minor = 12345, currency = 'USD' WHERE id = ?1",
        rusqlite::params![one],
    )
    .expect("plant spend");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let get = store.run(&["customer", "get", &one]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    let text = stdout(&get);
    for needle in [
        "Name:    Cust One",
        "Email:   a@b.co",
        "Phone:   081234567890",
        "Points:  7",
        "Spent:   123.45 USD",
        "Notes:   vip",
        "Created: ",
        "Updated: ",
    ] {
        assert!(
            text.contains(needle),
            "text get must contain {needle:?}:\n{text}"
        );
    }

    let get = store.run(&["customer", "get", &two]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    let text = stdout(&get);
    assert!(text.contains("Email:   (none)"), "absent email:\n{text}");
    assert!(text.contains("Phone:   (none)"), "absent phone:\n{text}");
}

/// The default (text) user lanes: list/get render the seeded admin without
/// any credential material, create/update report in text, and deactivation
/// flips the rendered Active flag from yes to no.
#[test]
fn user_default_text_list_get_create_and_update_render_without_credentials() {
    let store = Store::new();
    assert_eq!(code(&store.run(&["init-db"])), 0);
    let admin = seeded_admin(&store);
    let id = admin["id"].as_str().unwrap().to_owned();
    let username = admin["username"].as_str().unwrap().to_owned();
    let display_name = admin["display_name"].as_str().unwrap().to_owned();
    let role_id = admin["role_id"].as_str().unwrap().to_owned();

    let list = store.run(&["user", "list"]);
    assert_eq!(code(&list), 0, "stderr: {}", stderr(&list));
    let text = stdout(&list);
    for needle in [
        "Username",
        "Display Name",
        "Role",
        "Active",
        &username,
        &display_name,
        &role_id,
    ] {
        assert!(
            text.contains(needle),
            "text list must contain {needle:?}:\n{text}"
        );
    }
    assert!(!text.contains("argon2"), "no credential verifier:\n{text}");

    let get = store.run(&["user", "get", &id]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    let text = stdout(&get);
    for needle in [
        format!("Username: {username}"),
        format!("Name:     {display_name}"),
        format!("Role:     {role_id}"),
        "Active:   yes".to_owned(),
        "Created:  ".to_owned(),
        "Updated:  ".to_owned(),
    ] {
        assert!(
            text.contains(&needle),
            "text get must contain {needle:?}:\n{text}"
        );
    }
    assert!(!text.contains("argon2"), "no credential verifier:\n{text}");
    assert!(!text.contains("pin_hash"), "no credential field:\n{text}");

    // Create a second user in text mode, reusing the admin's stored PHC
    // hash as the --pin-hash argument (the value itself is never printed).
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    let pin_hash: String = conn
        .query_row(
            "SELECT pin_hash FROM users WHERE id = ?1",
            rusqlite::params![id],
            |row| row.get(0),
        )
        .expect("admin hash");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let created = store.run(&["user", "create", "bob", &pin_hash, "Bob", &role_id]);
    assert_eq!(code(&created), 0, "stderr: {}", stderr(&created));
    assert_eq!(stdout(&created).trim(), "Created user: Bob (bob)");

    let updated = store.run(&["user", "update", &id, "--active", "false"]);
    assert_eq!(code(&updated), 0, "stderr: {}", stderr(&updated));
    assert_eq!(
        stdout(&updated).trim(),
        format!("Updated user: {display_name} ({username})")
    );

    let get = store.run(&["user", "get", &id]);
    assert_eq!(code(&get), 0, "stderr: {}", stderr(&get));
    assert!(
        stdout(&get).contains("Active:   no"),
        "deactivation must render as no:\n{}",
        stdout(&get)
    );
}

/// `export-csv --output` without a window exports today's report; the
/// reported row count must be the rows actually written, not a hardcoded
/// zero. A script (or operator) reading `wrote 0 row(s)` / `"rows": 0`
/// for a file that contains a sale would conclude the day was empty.
#[test]
fn export_csv_output_without_window_reports_the_rows_written() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
         VALUES ('sale-today', 'u1', 'completed', 1150, 'cash', 'USD', 1, 1150, 0,
                 strftime('%Y-%m-%dT%H:%M:%fZ','now'), strftime('%Y-%m-%dT%H:%M:%fZ','now'));",
    )
    .expect("seed today's sale");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let report = store.root().join("today.csv");
    let out = store.run(&[
        "export-csv",
        "daily-summary",
        "--output",
        report.to_str().unwrap(),
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert_eq!(
        stdout(&out).trim(),
        format!("wrote 1 row(s) to {}", report.display()),
        "the text report must count the row it wrote"
    );
    let written = std::fs::read_to_string(&report).expect("report file exists");
    assert!(
        written.contains("sale-today"),
        "the sale is in the file:\n{written}"
    );

    let out = store.run(&[
        "export-csv",
        "daily-summary",
        "--output",
        report.to_str().unwrap(),
        "--format",
        "json",
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        value["rows"], 1,
        "the JSON report must count the row: {value}"
    );
    assert!(value["from"].is_null() && value["to"].is_null(), "{value}");
}

/// Default-text backup verification reports on stderr (stdout stays empty
/// for piping), creating a missing output parent; `export-csv` without
/// `--output` writes the CSV itself to stdout, windowed or today-only.
#[test]
fn backup_verify_text_and_export_csv_stdout_arms() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let backup = store.root().join("nested").join("verified.db");
    let out = store.run(&["backup", "--output", backup.to_str().unwrap(), "--verify"]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert!(out.stdout.is_empty(), "backup text stays off stdout");
    let err = stderr(&out);
    assert!(
        err.contains(&format!("creating backup -> {}...", backup.display())),
        "stderr names the destination:\n{err}"
    );
    assert!(err.contains("backup complete"), "{err}");
    assert!(
        err.contains("backup verified: integrity check passed"),
        "a verified snapshot says so in text mode:\n{err}"
    );
    assert!(backup.is_file(), "the missing parent was created");

    let today = store.run(&["export-csv", "daily-summary"]);
    assert_eq!(code(&today), 0, "stderr: {}", stderr(&today));
    assert_eq!(
        stdout(&today),
        "sale_id,total_minor,currency,line_count,status,created_at\n",
        "today-only export is the header on an empty store"
    );

    let windowed = store.run(&[
        "export-csv",
        "sales-by-hour",
        "--from",
        "2000-01-01",
        "--to",
        "2000-01-02",
    ]);
    assert_eq!(code(&windowed), 0, "stderr: {}", stderr(&windowed));
    assert_eq!(
        stdout(&windowed),
        "hour,currency,total_minor,sale_count\n",
        "a window without --output still writes CSV to stdout"
    );
}

/// The populated default-text margin table: only the empty window and the
/// JSON array were pinned, so the header, the money rendering, the
/// unparseable-currency fallback (raw minor units, never a guessed
/// exponent) and the completed-only filter were unexecuted at the binary
/// seam an operator actually reads.
#[test]
fn report_margin_text_table_renders_rows_and_raw_currency_fallback() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    let conn = rusqlite::Connection::open(store.db_path()).expect("open scratch store");
    conn.execute_batch(
        "INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency, \
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at) \
         VALUES ('sale-usd', 'u1', 'completed', 2000, 'cash', 'USD', 1, 2000, 0, \
                 '2026-01-01T12:00:00.000Z', '2026-01-01T12:00:00.000Z'), \
                ('sale-raw', 'u1', 'completed', 500, 'cash', 'US', 1, 500, 0, \
                 '2026-01-01T12:00:00.000Z', '2026-01-01T12:00:00.000Z'), \
                ('sale-pending', 'u1', 'pending', 9999, 'cash', 'USD', 1, 9999, 0, \
                 '2026-01-01T12:00:00.000Z', '2026-01-01T12:00:00.000Z'); \
         INSERT INTO sale_lines \
           (id, sale_id, sku, product_name, qty, unit_minor, line_minor, currency, \
            line_position, cost_minor) \
         VALUES ('line-usd', 'sale-usd', 'SKU-MARGIN', 'Margin Item', 2, 1000, 2000, \
                 'USD', 0, 400), \
                ('line-raw', 'sale-raw', 'SKU-RAW', 'Raw Item', 1, 500, 500, \
                 'US', 0, 700), \
                ('line-pending', 'sale-pending', 'SKU-PENDING', 'Pending Item', 1, \
                 9999, 9999, 'USD', 0, 1);",
    )
    .expect("seed margin sales");
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let out = store.run(&[
        "report",
        "margin",
        "--from",
        "2026-01-01",
        "--to",
        "2026-01-01",
    ]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let text = stdout(&out);
    let mut lines = text.lines();
    let header = lines.next().expect("header line");
    for column in [
        "SKU", "Name", "Qty", "Revenue", "Cost", "Margin", "Margin %",
    ] {
        assert!(header.contains(column), "header names {column}:\n{text}");
    }
    let usd = lines.next().expect("most profitable row first");
    assert!(
        usd.contains("SKU-MARGIN") && usd.contains("Margin Item"),
        "{usd}"
    );
    assert!(
        usd.contains("20.00 USD"),
        "revenue renders major units: {usd}"
    );
    assert!(
        usd.contains("8.00 USD"),
        "cost is per-unit cost times qty: {usd}"
    );
    assert!(usd.contains("12.00 USD"), "margin renders: {usd}");
    assert!(usd.contains("60.00%"), "margin percent renders: {usd}");

    let raw = lines.next().expect("raw-currency row second");
    assert!(raw.contains("SKU-RAW"), "{raw}");
    assert!(
        raw.contains("500 US") && raw.contains("700 US") && raw.contains("-200 US"),
        "an unparseable currency falls back to raw minor units: {raw}"
    );
    assert!(raw.contains("-40.00%"), "negative margin percent: {raw}");
    assert!(
        !text.contains("SKU-PENDING"),
        "only completed sales enter the margin report:\n{text}"
    );

    let json = store.run(&[
        "--format",
        "json",
        "report",
        "margin",
        "--from",
        "2026-01-01",
        "--to",
        "2026-01-01",
    ]);
    assert_eq!(code(&json), 0, "stderr: {}", stderr(&json));
    let rows: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(rows.as_array().unwrap().len(), 2, "{rows}");
    assert_eq!(rows[0]["sku"], "SKU-MARGIN");
    assert_eq!(rows[0]["revenue_minor"], 2000);
    assert_eq!(rows[0]["margin_minor"], 1200);
    assert_eq!(rows[1]["currency"], "US");
}

/// The operator-facing restore notes at the binary seam: unit tests pin
/// `restore_database`'s flag and the swap, but nothing pinned what
/// `kasir restore` tells the operator — a fresh destination must say no
/// pre-restore snapshot was taken (and leave none), a live destination
/// must name the snapshot it kept, and JSON mode must carry the result
/// object on stdout instead of the human sentence.
#[test]
fn restore_notes_name_the_snapshot_only_when_one_was_kept() {
    let source = Store::new();
    assert_eq!(code(&source.migrate()), 0);
    let candidate = source.root().join("candidate.db");
    let out = source.run(&["backup", "--output", candidate.to_str().unwrap()]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let candidate = candidate.to_str().unwrap().to_string();

    // Fresh destination: nothing existed to preserve.
    let fresh = Store::new();
    assert!(
        !fresh.db_path().exists(),
        "precondition: no destination yet"
    );
    let out = fresh.run(&["restore", "--input", &candidate]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    assert!(out.stdout.is_empty(), "restore text stays off stdout");
    let err = stderr(&out);
    assert!(err.contains("candidate accepted:"), "{err}");
    assert!(
        err.contains("pre-restore snapshot: none"),
        "a fresh destination must not announce a snapshot:\n{err}"
    );
    assert!(err.contains("restore complete"), "{err}");
    assert!(
        !err.contains("migration(s)"),
        "a current candidate needs no migration note:\n{err}"
    );
    let snapshot = fresh.root().join("store.db.pre-restore.db");
    assert!(
        !snapshot.exists(),
        "no empty snapshot may be left at {}",
        snapshot.display()
    );

    // Live destination: the replaced store is kept and named.
    let live = Store::new();
    assert_eq!(code(&live.migrate()), 0);
    let out = live.run(&["restore", "--input", &candidate]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let err = stderr(&out);
    let snapshot = live.root().join("store.db.pre-restore.db");
    assert!(
        err.contains(&format!("pre-restore snapshot: {}", snapshot.display())),
        "a live destination names its recovery point:\n{err}"
    );
    assert!(snapshot.is_file(), "the named snapshot must exist");
    assert!(err.contains("restore complete"), "{err}");

    // JSON mode: one result object on stdout, no human sentence there.
    let json_store = Store::new();
    let out = json_store.run(&["--format", "json", "restore", "--input", &candidate]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("restore prints one JSON object");
    assert_eq!(value["ok"], true);
    assert_eq!(value["input"], candidate);
    assert_eq!(value["migrated"], 0);
}

/// Restoring an older candidate reports how many migrations brought it
/// forward: the current-candidate pin above only ever sees `migrated: 0`,
/// so a swapped subtraction (a negative count, and the migration note
/// suppressed) survived mutation testing. The candidate here is the
/// oldest genuine snapshot — init-migration tables, no ledger yet.
#[test]
fn restore_of_an_older_candidate_reports_the_migrations_applied() {
    let source = Store::new();
    let candidate = source.root().join("older.db");
    {
        let conn = rusqlite::Connection::open(&candidate).unwrap();
        let init = kasirmu_core::migrations::ALL
            .first()
            .expect("the migration registry starts with the init migration");
        conn.execute_batch(init.sql).unwrap();
    }
    let candidate = candidate.to_str().unwrap().to_string();

    let store = Store::new();
    let out = store.run(&["--format", "json", "restore", "--input", &candidate]);
    assert_eq!(code(&out), 0, "stderr: {}", stderr(&out));
    let value: serde_json::Value =
        serde_json::from_slice(&out.stdout).expect("restore prints one JSON object");
    assert_eq!(value["ok"], true);
    let migrated = value["migrated"].as_i64().expect("migrated is a count");
    assert!(
        migrated > 0,
        "an older candidate is brought forward by migrations, got {migrated}"
    );
}

/// A corrupt source must not produce a "backup" an operator could trust:
/// the core snapshot verifies itself before promotion, so
/// `backup --verify` over a damaged page fails loudly, keeps no output
/// file, and never prints the completion line. (This is also why the
/// CLI findings list is a second belt: core refuses first.)
#[test]
fn backup_verify_over_a_damaged_store_keeps_no_output() {
    let store = Store::new();
    assert_eq!(code(&store.migrate()), 0);
    // Same damaged-page shape as the db-check pin.
    damage_a_live_index_page(store.db_path());

    let output = store.root().join("should-not-exist.db");
    let out = store.run(&["backup", "--output", output.to_str().unwrap(), "--verify"]);
    assert_eq!(code(&out), 1, "stderr: {}", stderr(&out));
    let err = stderr(&out);
    assert!(
        err.contains("failed to verify the backup snapshot"),
        "the refusal names the snapshot verification:\n{err}"
    );
    assert!(
        !err.contains("backup complete"),
        "a refused backup must not claim completion:\n{err}"
    );
    assert!(
        !output.exists(),
        "no unverified snapshot may be promoted to {}",
        output.display()
    );
}

/// A committed (non-dry-run) import in JSON mode prints one document that
/// carries the write outcome — `records_written` and `sales_skipped` — on
/// top of the package summary, and the imported product is really in the
/// target store afterwards. Only the dry-run JSON shape was pinned before.
#[test]
fn committed_import_reports_json_write_outcome_and_lands_the_product() {
    let source = Store::new();
    assert_eq!(
        code(&source.run(&["init-db"])),
        0,
        "stderr: {}",
        stderr(&source.run(&["init-db"]))
    );
    assert_eq!(
        code(&source.run(&["product", "create", "SKU-IMP", "Imported", "1250"])),
        0
    );
    let package = source.root().join("import.kasirpkg");
    let package_arg = package.to_str().expect("scratch path is UTF-8");
    let exported = source.run(&[
        "export",
        "--output",
        package_arg,
        "--types",
        "products",
        "--password",
        "correct-horse-battery",
    ]);
    assert_eq!(code(&exported), 0, "stderr: {}", stderr(&exported));

    let target = Store::new();
    assert_eq!(code(&target.run(&["init-db"])), 0);
    let imported = target.run(&[
        "--format",
        "json",
        "import",
        "--input",
        package_arg,
        "--password",
        "correct-horse-battery",
    ]);
    assert_eq!(code(&imported), 0, "stderr: {}", stderr(&imported));
    let document: serde_json::Value =
        serde_json::from_slice(&imported.stdout).expect("import prints one JSON document");
    assert_eq!(document["ok"], true, "{document}");
    assert_eq!(document["dry_run"], false, "{document}");
    assert_eq!(document["products"], 1, "{document}");
    assert!(
        document["records_written"]
            .as_u64()
            .is_some_and(|written| written >= 1),
        "a committed import reports what it wrote: {document}"
    );
    assert_eq!(document["sales_skipped"], 0, "{document}");
    assert!(
        !stdout(&imported).contains("Store:      "),
        "metadata prose must not share stdout with the JSON document: {}",
        stdout(&imported)
    );

    let listed = target.run(&["product", "list"]);
    assert_eq!(code(&listed), 0, "stderr: {}", stderr(&listed));
    assert!(
        stdout(&listed).contains("SKU-IMP"),
        "the imported product is in the target store: {}",
        stdout(&listed)
    );
}
