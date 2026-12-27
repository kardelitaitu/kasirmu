//! Tests for `oz credential-deltas`.
//!
//! The one that decides whether this command is safe to ship is
//! `purge_restarts_the_version_sequence_and_the_tracked_writer_tolerates_it`:
//! deleting a key's rows restarts its version at 1, so the command is only
//! defensible if the production writer still succeeds afterwards and
//! allocates from one.

use super::*;
use rusqlite::Connection;
use std::path::PathBuf;

use kasirmu_core::settings::Settings;
use kasirmu_core::settings::keys::{
    SECRET_KEY_DENY_LIST, SMTP_CONFIG, STORE_NAME, STRIPE_API_KEY, SYNC_API_KEY,
    is_secret_setting_key,
};

fn fresh_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

/*
 * A temp directory that is removed even when the test fails.
 *
 * WHY THIS EXISTS, measured rather than theorised. An earlier shape here did
 *     temp_dir().join(format!("oz-cd-missing-{}", process::id()))
 * and cleaned up with a remove_dir_all on the LAST line of the test body. A
 * failing run therefore never cleaned up: the mutation proof of b0242e5e4 left
 * Temp/oz-cd-missing-65752/mistyped.db behind, which is the same path quoted in
 * its own panic text, and it is still there two commits later. process idents are
 * REUSED by Windows, so a later suite run can open a directory seeded by an older
 * failed run, and the stale mistyped.db is exactly what makes the next line — a
 * precondition assert that the path must not exist — flicker red once and green on
 * the retry. Removing the directory in Drop, which unwinds do run, closes the class
 * instead of re-tuning one assert.
 */
struct TempDir(kasirmu_test_support::ScratchDir);

impl TempDir {
    fn new(tag: &str) -> Self {
        // The two problems above are both solved by the shared helper, and its
        // home is different from the one this fixture used: `std::env::temp_dir()`
        // resolves the machine-level TEMP (`C:\WINDOWS\TEMP`), where an ordinary
        // user can create but not delete, so BOTH the cleanup and — once a stale
        // directory is there — the create itself failed there. ScratchDir lives
        // under the gitignored `target/test-scratch/` instead. UUID-unique per
        // call, so the pid-reuse hazard is gone without the clock.
        Self(kasirmu_test_support::ScratchDir::new(&format!(
            "oz-cd-{tag}"
        )))
    }
    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }
}

fn delta_row_count(conn: &Connection, key: &str) -> i64 {
    conn.query_row(
        "SELECT COUNT(*) FROM setting_updated WHERE key = ?1",
        rusqlite::params![key],
        |row| row.get(0),
    )
    .unwrap()
}

fn total_ledger_rows(conn: &Connection) -> i64 {
    conn.query_row("SELECT COUNT(*) FROM setting_updated", [], |row| row.get(0))
        .unwrap()
}

/// THE deciding test: after the purge, a tracked write for the same key must
/// still succeed and allocate a version from one. `smtp_config` is the only
/// deny-listed key the tracked funnel still writes in production (the
/// cleartext-credential exception), so this is the real lane, not a
/// synthetic one.
#[test]
fn purge_restarts_the_version_sequence_and_the_tracked_writer_tolerates_it() {
    let conn = fresh_db();
    for _ in 0..3 {
        Settings::set_tracked(&conn, SMTP_CONFIG, "smtp-blob-1", "term-1").unwrap();
    }
    assert_eq!(
        Settings::get_version(&conn, SMTP_CONFIG, "term-1").unwrap(),
        Some(3),
        "precondition: three deltas, latest version 3"
    );

    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(
        total_rows(&deleted),
        3,
        "the purge must report the rows it deleted"
    );
    assert_eq!(
        Settings::get_version(&conn, SMTP_CONFIG, "term-1").unwrap(),
        None,
        "the key's ledger must be empty after the purge"
    );

    // The writer must tolerate the restarted sequence.
    Settings::set_tracked(&conn, SMTP_CONFIG, "smtp-blob-2", "term-1")
        .expect("a tracked write after the purge must still succeed");
    assert_eq!(
        Settings::get_version(&conn, SMTP_CONFIG, "term-1").unwrap(),
        Some(1),
        "the version sequence restarts at one"
    );
    assert_eq!(
        delta_row_count(&conn, SMTP_CONFIG),
        1,
        "exactly one fresh delta row exists after the post-purge write"
    );
    assert_eq!(
        Settings::get(&conn, SMTP_CONFIG).unwrap().as_deref(),
        Some("smtp-blob-2"),
        "the live settings row is untouched by the purge and updated by the write"
    );
}

/// A second terminal for the same key also restarts cleanly, and the UNIQUE
/// index on (key, terminal_id, version) does not reject the new sequence.
#[test]
fn purge_restarts_every_terminal_pair_independently() {
    let conn = fresh_db();
    for term in ["term-a", "term-b"] {
        for _ in 0..2 {
            Settings::set_tracked(&conn, SMTP_CONFIG, "blob", term).unwrap();
        }
    }
    assert_eq!(total_ledger_rows(&conn), 4);
    purge_credential_deltas(&conn).unwrap();
    assert_eq!(total_ledger_rows(&conn), 0);
    for term in ["term-a", "term-b"] {
        Settings::set_tracked(&conn, SMTP_CONFIG, "blob", term).unwrap();
        assert_eq!(
            Settings::get_version(&conn, SMTP_CONFIG, term).unwrap(),
            Some(1),
            "{term} restarts at one"
        );
    }
}

/// Matching is by key name against the imported deny list: an ordinary key's
/// rows survive, a deny-listed key's rows are the only ones counted.
#[test]
fn scan_and_purge_touch_only_deny_listed_keys() {
    let conn = fresh_db();
    Settings::set_tracked(&conn, STORE_NAME, "Outlet Kopi", "term-1").unwrap();
    Settings::set_tracked(&conn, STORE_NAME, "Outlet Teh", "term-1").unwrap();
    Settings::write_delta(&conn, SYNC_API_KEY, "plaintext-looking-value", "term-1").unwrap();

    let found = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        found,
        vec![(SYNC_API_KEY, 1usize)],
        "only the deny-listed key is reported"
    );
    for (key, _) in &found {
        assert!(
            is_secret_setting_key(key),
            "reported key {key} must satisfy the shared predicate"
        );
    }

    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(total_rows(&deleted), 1);
    assert_eq!(delta_row_count(&conn, SYNC_API_KEY), 0);
    assert_eq!(
        delta_row_count(&conn, STORE_NAME),
        2,
        "non-credential ledger rows are out of scope and must survive"
    );
    assert_eq!(
        Settings::get(&conn, STORE_NAME).unwrap().as_deref(),
        Some("Outlet Teh"),
        "the live settings table is never touched"
    );
}

/// A bare invocation must not delete: the confirmation flag is the only
/// write door.
#[test]
fn bare_invocation_reports_and_deletes_nothing() {
    let conn = fresh_db();
    Settings::write_delta(&conn, SYNC_API_KEY, "v", "term-1").unwrap();

    run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: false }).unwrap();

    assert_eq!(
        delta_row_count(&conn, SYNC_API_KEY),
        1,
        "without --confirm nothing may be deleted"
    );
}

/// The confirmation path deletes in one transaction and reports per key.
#[test]
fn confirm_invocation_deletes_and_reports_per_key_counts() {
    let conn = fresh_db();
    for _ in 0..2 {
        Settings::write_delta(&conn, SYNC_API_KEY, "v", "term-1").unwrap();
    }
    Settings::write_delta(&conn, SMTP_CONFIG, "v", "term-1").unwrap();

    run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: true }).unwrap();

    assert_eq!(total_ledger_rows(&conn), 0);
    assert!(conn.is_autocommit(), "the purge transaction must be closed");
}

/// No value is ever echoed: not by the per-key lines, not by the help text,
/// not by the notices.
#[test]
fn no_value_is_ever_printed_or_carried_in_the_output_text() {
    let secret = "SHOULD-NEVER-APPEAR-44-chars-base64-lookalike";
    let conn = fresh_db();
    Settings::write_delta(&conn, SYNC_API_KEY, secret, "term-1").unwrap();

    let found = scan_credential_deltas(&conn).unwrap();
    let lines = format_delta_counts(&found);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains(SYNC_API_KEY), "the key name is printed");
    for text in [
        &lines[0],
        SAFETY_BASIS,
        RESTART_WARNING,
        HYGIENE_NOT_REMEDIATION,
        HELP_HEAD,
        HELP_SCOPE,
        LONG_HELP.as_str(),
    ] {
        assert!(
            !text.contains(secret),
            "a ledger value must never reach the output"
        );
    }
    run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: true }).unwrap();
    assert_eq!(total_ledger_rows(&conn), 0);
}

/// THE CRITICAL TEST: the ledger `key` column is bare TEXT under BINARY
/// collation, so a row written as `STRIPE.API_KEY` or `stripe.api_key ` is a
/// distinct row that the deny-list constant matches neither by an SQL
/// comparison nor by a hand-written `deny_key == key.as_str()`. The shared
/// predicate `is_secret_setting_key` DOES match it — so until the tool asks
/// the predicate, it reports zero for exactly the rows that carry cleartext.
#[test]
fn scan_and_purge_reach_variant_spellings_of_a_deny_listed_key() {
    let conn = fresh_db();
    // Two near-miss spellings of one deny-listed key, plus a non-credential
    // row that must survive both passes.
    Settings::write_delta(&conn, "STRIPE.API_KEY", "cleartext-upper", "term-1").unwrap();
    Settings::write_delta(&conn, "stripe.api_key ", "cleartext-padded", "term-1").unwrap();
    Settings::write_delta(&conn, STORE_NAME, "Outlet Kopi", "term-1").unwrap();
    // Fixture repair (was missing, so the "live settings row is untouched"
    // assertion below was vacuous — `write_delta` writes ONLY the ledger, never
    // the `settings` table): seed the live row so "untouched" can be observed.
    Settings::set(&conn, STORE_NAME, "Outlet Kopi").unwrap();
    for key in ["STRIPE.API_KEY", "stripe.api_key "] {
        assert!(
            is_secret_setting_key(key),
            "precondition: the shared predicate must see {key:?}"
        );
    }
    assert_eq!(
        delta_row_count(&conn, STRIPE_API_KEY),
        0,
        "precondition: no row is stored under the exact deny-list spelling"
    );

    let found = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        total_rows(&found),
        2,
        "the scan must count both variant spellings, got {found:?}"
    );
    assert_eq!(
        delta_row_count(&conn, STORE_NAME),
        1,
        "the scan must not have touched the non-credential row"
    );

    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(
        total_rows(&deleted),
        2,
        "the delete must remove both variant spellings, got {deleted:?}"
    );
    assert_eq!(delta_row_count(&conn, "STRIPE.API_KEY"), 0);
    assert_eq!(delta_row_count(&conn, "stripe.api_key "), 0);
    assert_eq!(
        delta_row_count(&conn, STORE_NAME),
        1,
        "a non-credential ledger row survives the purge"
    );
    assert_eq!(
        Settings::get(&conn, STORE_NAME).unwrap().as_deref(),
        Some("Outlet Kopi"),
        "the live settings row is untouched"
    );
}

/// The same hole on the operator path: a bare invocation must not print
/// "nothing to delete" while two cleartext credential rows sit in the table.
#[test]
fn a_bare_scan_reports_variant_spellings_instead_of_zero() {
    let conn = fresh_db();
    Settings::write_delta(&conn, "STRIPE.API_KEY", "cleartext-upper", "term-1").unwrap();
    Settings::write_delta(&conn, "stripe.api_key ", "cleartext-padded", "term-1").unwrap();
    Settings::write_delta(&conn, STORE_NAME, "Outlet Kopi", "term-1").unwrap();

    run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: false }).unwrap();
    let found = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        total_rows(&found),
        2,
        "the reported count is the thing that can lie"
    );
    assert_eq!(
        total_ledger_rows(&conn),
        3,
        "a bare invocation deletes nothing, variant spellings included"
    );
}

/// The pair can never drift again: one run counts a variant spelling AND
/// deletes it, and the two numbers are the same number. This replaces
/// `delete_path_warning_fires_only_on_a_non_zero_count_and_names_the_lag`,
/// which existed only to warn that the delete lagged the count — the delete now
/// routes through the same shared predicate, so that warning would have been
/// false, and a test asserting a false thing is worse than no test.
#[test]
fn a_counted_variant_spelling_is_deleted_in_the_same_run() {
    let conn = fresh_db();
    // Two variant spellings of one deny-listed key, plus a non-credential row
    // that must survive both passes.
    Settings::write_delta(&conn, "STRIPE.API_KEY", "cleartext-upper", "term-1").unwrap();
    Settings::write_delta(&conn, "stripe.api_key ", "cleartext-padded", "term-1").unwrap();
    Settings::write_delta(&conn, STORE_NAME, "Outlet Kopi", "term-1").unwrap();

    let found = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        found,
        vec![(STRIPE_API_KEY, 2usize)],
        "both spellings fold onto the one canonical key for reporting"
    );

    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(
        total_rows(&deleted),
        total_rows(&found),
        "the delete must remove exactly what the count counted"
    );
    assert_eq!(
        deleted, found,
        "same keys, same per-key counts — the pair cannot drift apart silently"
    );
    assert_eq!(delta_row_count(&conn, "STRIPE.API_KEY"), 0);
    assert_eq!(delta_row_count(&conn, "stripe.api_key "), 0);
    assert_eq!(
        delta_row_count(&conn, STORE_NAME),
        1,
        "a non-credential ledger row is neither counted nor deleted"
    );
    assert_eq!(
        total_rows(&scan_credential_deltas(&conn).unwrap()),
        0,
        "re-scanning after the purge finds nothing left to delete"
    );
}

/// The command must key off the shared constant, not a local copy: every
/// entry of the imported list is a delete candidate.
#[test]
fn every_deny_listed_key_is_a_delete_candidate() {
    let conn = fresh_db();
    for key in SECRET_KEY_DENY_LIST {
        Settings::write_delta(&conn, key, "v", "term-1").unwrap();
    }
    let found = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        found.len(),
        SECRET_KEY_DENY_LIST.len(),
        "the scan must see every deny-listed key"
    );
    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(total_rows(&deleted), SECRET_KEY_DENY_LIST.len());
    assert_eq!(total_ledger_rows(&conn), 0);
}

// -- The live settings census (report-only, never deletable) -----------------

/// A sentinel that no production writer would ever store: if it shows up in the
/// rendered report, a value leaked.
const CENSUS_SENTINEL: &str = "CENSUS-SENTINEL-never-print-44-chars-lookalike";

/// The census answers the question the ledger never could: how many credential
/// rows sit in the table the app actually reads.
#[test]
fn settings_census_counts_a_live_cleartext_row_by_key_and_form() {
    let conn = fresh_db();
    Settings::set(&conn, STRIPE_API_KEY, CENSUS_SENTINEL).unwrap();
    Settings::set(&conn, STORE_NAME, "Outlet Kopi").unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        total_settings_rows(&rows),
        1,
        "only the deny-listed key is censused, got {rows:?}"
    );
    assert_eq!(rows[0].key, STRIPE_API_KEY);
    assert_eq!(
        total_cleartext_rows(&rows),
        1,
        "a key with no crypto family cannot have sealed this row, so it is cleartext"
    );
    let lines = format_setting_counts(&rows);
    assert_eq!(lines.len(), 1);
    assert!(
        lines[0].contains(STRIPE_API_KEY) && lines[0].contains("form ="),
        "the line names the key and carries a form column: {}",
        lines[0]
    );
    for text in &lines {
        assert!(
            !text.contains(CENSUS_SENTINEL),
            "the census printed a value: {text}"
        );
    }
}

/// THE CONSERVATISM ASSERTION: a live settings row for a deny-listed key is
/// REPORTED and NOT DELETED even under --confirm, while the ledger rows for the
/// same key do go. Without this, the census reads as a dry run for a purge of
/// the table the app is running on.
#[test]
fn confirm_deletes_the_ledger_rows_and_leaves_every_settings_row_alone() {
    let conn = fresh_db();
    for key in [STRIPE_API_KEY, SYNC_API_KEY] {
        Settings::set(&conn, key, CENSUS_SENTINEL).unwrap();
        Settings::write_delta(&conn, key, CENSUS_SENTINEL, "term-1").unwrap();
    }
    assert_eq!(
        total_settings_rows(&scan_credential_settings(&conn).unwrap()),
        2,
        "precondition: both live rows are reported"
    );

    run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: true }).unwrap();

    for key in [STRIPE_API_KEY, SYNC_API_KEY] {
        assert_eq!(
            Settings::get(&conn, key).unwrap().as_deref(),
            Some(CENSUS_SENTINEL),
            "--confirm must not delete or blank the live settings row for {key}"
        );
        assert_eq!(
            delta_row_count(&conn, key),
            0,
            "the ledger row for {key} is the only thing this command may delete"
        );
    }
    assert_eq!(
        total_settings_rows(&scan_credential_settings(&conn).unwrap()),
        2,
        "the settings census is unchanged by the purge"
    );
}

/// The form column is the point, so it must disagree when the data does: an
/// encrypted row reads encrypted, a legacy plaintext row on a sealed key reads
/// LEGACY-PLAINTEXT, and a hand-authored value that merely LOOKS like
/// ciphertext reads INVALID instead of being resolved into the cleartext
/// headline. Printing the ambiguity is required behaviour.
#[test]
fn the_form_column_separates_encrypted_from_legacy_plaintext_from_ambiguous() {
    let conn = fresh_db();
    Settings::set_sync_api_key(&conn, "sealed-sync-key").unwrap();
    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Encrypted, 1)],
        "a row the family authenticates reads encrypted, got {rows:?}"
    );
    assert_eq!(total_cleartext_rows(&rows), 0);

    Settings::set(&conn, SYNC_API_KEY, "legacy-plaintext-before-2026-08-29").unwrap();
    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        total_cleartext_rows(&rows),
        1,
        "the legacy row on a sealed key is the cleartext this census exists to count: {rows:?}"
    );

    let decoy = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    Settings::set(&conn, SYNC_API_KEY, decoy).unwrap();
    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "ciphertext-shaped but undecryptable must read INVALID, never cleartext: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "the ambiguous row is NOT resolved into the cleartext headline"
    );
    assert!(
        !format_setting_counts(&rows)[0].contains(decoy),
        "the ambiguity is printed as a label, never as the value"
    );
}

/// A mistyped --db is created EMPTY by Connection::open, so the old behaviour
/// was a confident zero about a file that did not exist a moment ago. The run
/// now refuses before it can reassure anyone, and names the path.
#[test]
fn a_database_with_no_settings_table_is_refused_naming_the_path() {
    let dir = TempDir::new("census");
    let path = dir.file("ghost.db");
    let conn = Connection::open(&path).unwrap();

    let err = require_store_database(&conn).expect_err("an empty database must be refused");
    let msg = err.to_string();
    assert!(
        msg.contains("ghost.db") && msg.contains(SETTINGS_TABLE),
        "the refusal must name the path and the missing table, got: {msg}"
    );
    assert!(
        msg.contains("kasir backup"),
        "the refusal must name the way to take a copy, got: {msg}"
    );

    let run_err = run_credential_deltas(&conn, &CredentialDeltasArgs { confirm: true })
        .expect_err("the command must refuse the empty database too");
    assert!(
        run_err.to_string().contains("ghost.db"),
        "the operator must see which path was refused: {run_err}"
    );
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// The two populations stay apart in the text as well as in the code, and the
/// stale count pair must not come back.
#[test]
fn the_report_keeps_ledger_and_settings_totals_apart_and_says_why() {
    let conn = fresh_db();
    Settings::set(&conn, STRIPE_API_KEY, CENSUS_SENTINEL).unwrap();
    for _ in 0..3 {
        Settings::write_delta(&conn, STRIPE_API_KEY, CENSUS_SENTINEL, "term-1").unwrap();
    }

    let ledger = total_rows(&scan_credential_deltas(&conn).unwrap());
    let settings = total_settings_rows(&scan_credential_settings(&conn).unwrap());
    assert_eq!(
        (ledger, settings),
        (3, 1),
        "three historical rows and one row in use: one key, two different questions"
    );
    for text in [
        LEDGER_TOTAL_IS_NOT_A_MACHINE_COUNT,
        SETTINGS_REPORT_ONLY,
        HELP_BYTES_NOT_CONTENT,
        LEGACY_PLAINTEXT_NOTE,
        LONG_HELP.as_str(),
    ] {
        assert!(
            !text.contains(CENSUS_SENTINEL),
            "no notice may carry a stored value"
        );
    }
    assert!(
        HELP_BYTES_NOT_CONTENT.contains("journal_mode=WAL")
            && HELP_BYTES_NOT_CONTENT.contains("kasir backup"),
        "the byte-level caveat must name the pragma and the copy command"
    );
    assert!(
        SETTINGS_REPORT_ONLY.contains("smtp_config")
            && SETTINGS_REPORT_ONLY.to_lowercase().contains("inert"),
        "the report-only line must say WHY settings is never purged"
    );
    assert!(
        !HYGIENE_NOT_REMEDIATION.contains("fourteen")
            && !HYGIENE_NOT_REMEDIATION.contains("nine of"),
        "the rotted count pair must not come back"
    );
}

// -- The first line of defence: refuse a path it would have to create -------

/// THE case that separates the fix from the decoration: the refusal must name
/// the path AND the file must not exist afterwards. Asserting only the message
/// would pass with the ghost database still being written, which is the whole
/// bug. Measured before this guard existed: a mistyped --db left a real file
/// behind and the run reported confident zeroes about it.
#[test]
fn a_missing_db_path_is_refused_and_not_created() {
    let dir = TempDir::new("missing");
    let path = dir.file("mistyped.db");
    // Asserted, not repaired: a per-run directory starts empty by construction, so
    // finding a file here means some earlier run left one behind, which is the
    // stale-state flicker this guard was added to kill. Discarding a remove_file
    // error is what hid it before.
    assert!(
        !path.exists(),
        "a fresh per-run temp dir must not already contain {path:?}"
    );

    let err = crate::commands::open_store_for_credential_deltas(&path.to_string_lossy())
        .expect_err("a path that does not exist must be refused, not opened");
    let msg = err.to_string();
    assert!(
        msg.contains("mistyped.db"),
        "the refusal must name the path: {msg}"
    );
    assert!(
        msg.contains("would have to create"),
        "the refusal must say the create is the reason: {msg}"
    );
    assert!(
        msg.contains("kasir backup"),
        "the refusal must name the way to inspect a live store safely: {msg}"
    );
    assert!(
        msg.contains("Nothing was created"),
        "and what it did not do: {msg}"
    );

    // The load-bearing half: absence, not wording.
    assert!(
        !path.exists(),
        "the refused call must NOT have created {path:?}"
    );
    for sidecar in ["mistyped.db-wal", "mistyped.db-shm"] {
        assert!(
            !dir.file(sidecar).exists(),
            "no sidecar may be created beside a refused path: {sidecar}"
        );
    }
}

/// The two guards are different failures and must read differently: a file that
/// EXISTS but holds no settings table is refused by the second line of defence,
/// which must not claim the file was missing, and the first must not claim a
/// missing table.
#[test]
fn an_existing_file_with_no_tables_is_refused_by_the_second_guard_not_the_first() {
    let dir = TempDir::new("empty");
    let path = dir.file("hollow.db");
    // Make the file EXIST, as a valid empty database: this is exactly the ghost
    // Connection::open leaves behind for a mistyped --db, so the PATH guard cannot
    // be what refuses it here.
    Connection::open(&path)
        .unwrap()
        .execute_batch("PRAGMA user_version = 1;")
        .unwrap();

    let opened = crate::commands::open_store_for_credential_deltas(&path.to_string_lossy());
    assert!(
        opened.is_ok(),
        "an existing path must pass the create-guard and be opened: {opened:?}"
    );
    let conn = opened.unwrap();
    let err = require_store_database(&conn).expect_err("a hollow file is not a store");
    let msg = err.to_string();
    assert!(
        msg.contains("hollow.db"),
        "the second refusal names the path: {msg}"
    );
    assert!(
        msg.contains(SETTINGS_TABLE),
        "and says WHICH failure this is: a missing table, not a missing file: {msg}"
    );
    assert!(
        !msg.contains("would have to create"),
        "the table-guard must not impersonate the path-guard: {msg}"
    );
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}
// -- license.api_key is ASKED: the licence reader carries the machine id -----

/// license.api_key derives from the install/master family through the licence
/// writer (M3c: sealed via portable_key_checked), so a portable classifier can
/// ASK the licence reader instead of labelling the row machine-bound. A row that
/// reader opens is ENCRYPTED — inside the sealed headline — and the blind spot
/// that used to excuse it is gone.
#[test]
fn a_sealed_licence_row_reads_encrypted_and_leaves_the_blind_spot_empty() {
    use kasirmu_core::settings::keys::LICENSE_API_KEY;
    let conn = fresh_db();
    let sealed = kasirmu_core::crypto::encrypt_license_api_key("license-key-never-printed")
        .expect("seal under the portable licence family");
    Settings::set(&conn, LICENSE_API_KEY, &sealed).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(rows.len(), 1, "license.api_key is deny-listed: {rows:?}");
    assert_eq!(rows[0].key, LICENSE_API_KEY);
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Encrypted, 1)],
        "a row the licence reader opens is ENCRYPTED, not untested: {rows:?}"
    );
    assert_eq!(total_cleartext_rows(&rows), 0);
    assert_eq!(
        total_untested_rows(&rows),
        0,
        "the family is classified now; the blind spot must not be re-labelled"
    );
    assert_eq!(
        total_encrypted_rows(&rows),
        1,
        "the row is counted in the sealed bucket, not excluded from both"
    );
    assert_eq!(
        total_excluded_rows(&rows),
        0,
        "an encrypted row is resolved, so nothing is excluded here"
    );
    let line = &format_setting_counts(&rows)[0];
    assert!(
        line.contains(LICENSE_API_KEY) && line.contains("encrypted"),
        "the row is listed with its true form: {line}"
    );
    assert!(
        !line.contains(&sealed) && !line.contains("license-key-never-printed"),
        "and listing it must not print the value or its ciphertext: {line}"
    );
}

/// The other half, and the half that keeps the first test honest: a genuinely
/// plaintext license.api_key row — legal on an install predating the sealing —
/// reaches the headline as LEGACY-plaintext. The licence reader answers this from
/// the value's shape alone, so no fingerprint is read and the row is claimed
/// instead of excused.
#[test]
fn a_plaintext_licence_row_reaches_the_headline_as_legacy_plaintext() {
    use kasirmu_core::settings::keys::LICENSE_API_KEY;
    let conn = fresh_db();
    Settings::set(&conn, LICENSE_API_KEY, "sk_live_handed_in_cleartext").unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::LegacyPlaintext, 1)],
        "plaintext on the licence key must be claimed as legacy plaintext: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        1,
        "legacy plaintext IS cleartext exposure and belongs in the headline"
    );
    assert_eq!(total_untested_rows(&rows), 0);

    // Control: a key with NO family anywhere is still claimed cleartext, so the
    // claim above is the licence reader and not a blanket rule.
    Settings::set(&conn, STRIPE_API_KEY, "sk_live_handed_in_cleartext").unwrap();
    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(total_cleartext_rows(&rows), 2);
    assert_eq!(total_untested_rows(&rows), 0);
}

/// The report has to say the excluded count is not zero and what exclusion
/// means, or two totals with a gap between them read as a rounding difference.
#[test]
fn the_report_states_what_an_excluded_row_means() {
    assert!(
        EXCLUDED_ROWS_NOTE.contains("NON-ZERO excluded count is the normal case"),
        "the note must say a non-zero exclusion is expected, not clean"
    );
    assert!(
        EXCLUDED_ROWS_NOTE.contains("saying it cannot tell")
            && EXCLUDED_ROWS_NOTE.contains("NOT the same as saying it is sealed"),
        "and it must say what excluded means: {EXCLUDED_ROWS_NOTE}"
    );
    assert!(
        LONG_HELP.as_str().contains("REPORTED AND NOT PURGED"),
        "the help text carries the same report-only promise the run prints"
    );
}

// -- lan_server.psk is ASKED: one case per form the key can now produce ------

/// A row written by the encrypting setter (platform/core/src/settings/typed.rs:787)
/// must read ENCRYPTED. Before this commit it read "CLEARTEXT(no family can seal
/// this key)" and was COUNTED in the cleartext headline: the over-count this fixes.
#[test]
fn a_sealed_lan_psk_row_reads_encrypted_and_leaves_the_headline() {
    use kasirmu_core::settings::keys::LAN_SERVER_PSK;
    let conn = fresh_db();
    let cipher = kasirmu_core::crypto::encrypt_lan_psk("kafe-lima-0725").unwrap();
    Settings::set(&conn, LAN_SERVER_PSK, &cipher).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(rows.len(), 1, "lan_server.psk is deny-listed: {rows:?}");
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Encrypted, 1)],
        "a sealed psk must read ENCRYPTED, not the false CLEARTEXT label HEAD gave it: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "the number that moved: a sealed row leaves the cleartext headline"
    );
    assert_eq!(total_encrypted_rows(&rows), 1);
    assert_eq!(
        total_excluded_rows(&rows),
        0,
        "resolved-encrypted is ANSWERED, not excluded; the two buckets must not merge"
    );
}

/// The other form this key can genuinely hold: a row written before the sealing,
/// where the WHOLE value is the passphrase. That is exposure, so it must reach the
/// headline rather than being filed as unresolved.
#[test]
fn a_plaintext_lan_psk_row_reaches_the_headline_as_legacy_plaintext() {
    use kasirmu_core::settings::keys::LAN_SERVER_PSK;
    let conn = fresh_db();
    Settings::set(&conn, LAN_SERVER_PSK, "kafe-lima-0725").unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::LegacyPlaintext, 1)],
        "a human passphrase is not base64-shaped, so the honest label is LEGACY-PLAINTEXT: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        1,
        "and it DOES reach the headline: a plaintext PSK is exposure, not hygiene"
    );
    assert_eq!(total_encrypted_rows(&rows), 0);
    assert_eq!(total_excluded_rows(&rows), 0);
}

/// MEASURED, not assumed: every portable family uses the same envelope
/// base64url(nonce || ciphertext || tag) with no prefix, version or key id, so the
/// shapes AGREE and only the key column picks the decryptor. Pinned here to stop
/// anyone later turning the form column into a claim about which family wrote bytes.
#[test]
fn portable_envelopes_agree_so_only_the_key_column_separates_them() {
    use kasirmu_core::settings::keys::LAN_SERVER_PSK;
    let lan = kasirmu_core::crypto::encrypt_lan_psk("kafe-lima-0725").unwrap();
    let sync = kasirmu_core::crypto::encrypt_sync_api_key("kafe-lima-0725").unwrap();
    assert_eq!(
        lan.len(),
        sync.len(),
        "same layout, so length cannot be the discriminator either"
    );
    assert!(
        kasirmu_core::crypto::decrypt_lan_psk(&sync).is_err(),
        "a sync envelope must not open with the lan decryptor: bytes alone do not name the family"
    );

    let conn = fresh_db();
    Settings::set(&conn, LAN_SERVER_PSK, &sync).unwrap();
    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "a foreign portable envelope reads INVALID, never the claim 'this belongs to another key': {rows:?}"
    );
}

/// The one case where asking this key can still UNDER-report, disclosed rather than
/// hidden: a GENERATED psk of 38+ chars in the writer's own base64url-no-pad
/// dialect is plaintext but passes the shape test, so it reads INVALID and is
/// excluded. (A STANDARD-dialect value carrying `=` is provably not our
/// ciphertext since G5.1 delegated the gate, and reads LEGACY-PLAINTEXT.)
/// The report names this case, which is what keeps the count conservative
/// without pretending it is complete.
#[test]
fn a_base64_shaped_plaintext_psk_reads_invalid_and_the_note_says_so() {
    use kasirmu_core::settings::keys::LAN_SERVER_PSK;
    let conn = fresh_db();
    Settings::set(
        &conn,
        LAN_SERVER_PSK,
        "YWJjZGVmZ2hpamtsbW5vcHFyc3R1dnd4eXoxMjM0NTY2",
    )
    .unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "shape cannot separate it, so the tool declines rather than guesses: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "and it is excluded, so here the headline can under-claim"
    );
    assert!(
        EXCLUDED_ROWS_NOTE.contains("a plaintext that merely looks like base64"),
        "the report must disclose exactly this case: {EXCLUDED_ROWS_NOTE}"
    );
}

// -- local_api.secret is ASKED as of C14a: one case per form it can produce ----

/// A row written by C14a's encrypting setter (`Settings::set_local_api_secret`)
/// must read ENCRYPTED. Before C14a this key sat in `sealed_in_another_lane`, so
/// its row read "undeterminable(cannot be opened here)" — a label that named no
/// bytes and left a live credential out of BOTH the encrypted and the cleartext
/// headline. That is the false negative this move closes.
#[test]
fn a_sealed_local_api_secret_row_reads_encrypted_and_leaves_the_headline() {
    use kasirmu_core::settings::keys::LOCAL_API_SECRET;
    let conn = fresh_db();
    let cipher = kasirmu_core::crypto::encrypt_local_api_secret(
        "3f2a91c4e07b5d6812ab34cd56ef7890a1b2c3d4e5f60718293a4b5c6d7e8f90",
    )
    .unwrap();
    Settings::set(&conn, LOCAL_API_SECRET, &cipher).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(rows.len(), 1, "local_api.secret is deny-listed: {rows:?}");
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Encrypted, 1)],
        "a C14a-sealed secret must read ENCRYPTED, not the Indeterminate it used to get: {rows:?}"
    );
    assert_eq!(total_cleartext_rows(&rows), 0);
    assert_eq!(total_encrypted_rows(&rows), 1);
    assert_eq!(
        total_excluded_rows(&rows),
        0,
        "resolved-encrypted is ANSWERED, not excluded; the two buckets must not merge"
    );
}

/// The legacy form of this key is 64 lowercase hex characters (`new_secret`: 32
/// random bytes, hex-encoded), which IS base64-shaped — so WITHOUT the positive
/// discriminator it would read INVALID-CIPHERTEXT and VANISH from the cleartext
/// headline. Unlike the generated-PSK case above, the tool CAN tell here, so it
/// must count the row rather than decline it.
#[test]
fn a_legacy_hex_local_api_secret_reaches_the_headline_not_invalid() {
    use kasirmu_core::settings::keys::LOCAL_API_SECRET;
    let conn = fresh_db();
    let legacy = "3f2a91c4e07b5d6812ab34cd56ef7890a1b2c3d4e5f60718293a4b5c6d7e8f90";
    assert_eq!(
        legacy.len(),
        64,
        "the fixture must be the real legacy shape"
    );
    Settings::set(&conn, LOCAL_API_SECRET, legacy).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::LegacyPlaintext, 1)],
        "a pre-C14a hex secret is cleartext exposure and must be labelled so, NOT INVALID: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        1,
        "and it MUST reach the cleartext headline — that is the whole point of C14a's census move"
    );
    assert_eq!(total_encrypted_rows(&rows), 0);
    assert_eq!(total_excluded_rows(&rows), 0);
}

/// The control that keeps the two cases above honest: a value that is base64-shaped
/// and 64 chars long but NOT all-hex is a corrupt row, and must still read INVALID.
/// Without this, `legacy_plaintext_shape` could be widened to "any 64 chars" and both
/// cases above would stay green while the discriminator stopped discriminating.
#[test]
fn a_ciphertext_shaped_local_api_secret_that_is_not_hex_still_reads_invalid() {
    use kasirmu_core::settings::keys::LOCAL_API_SECRET;
    let conn = fresh_db();
    // 64 chars, inside the base64 alphabet ('Z'), outside [0-9a-f]: undecryptable junk.
    let corrupt = "ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ";
    assert_eq!(corrupt.len(), 64);
    Settings::set(&conn, LOCAL_API_SECRET, corrupt).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "base64-shaped, undecryptable and non-hex is INVALID, never cleartext: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "the ambiguity is not resolved into the cleartext headline"
    );
}

// ── The census sees a scoped name without aborting, and still deletes narrow ──

/// The resolver is TOTAL: no stored spelling can make the walk fail, and the three
/// verdicts stay apart. Exact identity still comes from credential_base alone.
#[test]
fn resolve_credential_name_is_total_and_never_returns_the_stored_spelling() {
    assert_eq!(
        resolve_credential_name("  STRIPE.API_KEY "),
        CredentialName::Exact {
            base: STRIPE_API_KEY
        },
        "a folded exact match is still EXACT"
    );
    assert_eq!(
        resolve_credential_name("stripe.api_key:acme-corp"),
        CredentialName::Resembles {
            base: STRIPE_API_KEY,
            marker: SCOPE_MARKER
        },
        "colon-suffixed: reported as a near-name"
    );
    assert_eq!(
        resolve_credential_name("SMTP_CONFIG.tenant-7"),
        CredentialName::Resembles {
            base: SMTP_CONFIG,
            marker: SCOPE_MARKER
        },
        "dot-suffixed too, folded"
    );
    assert_eq!(
        resolve_credential_name("store.name"),
        CredentialName::Unrelated
    );
    assert_eq!(
        resolve_credential_name("currency.default"),
        CredentialName::Unrelated,
        "a dotted NON-credential key must not be flagged, or the bucket is noise"
    );
}

/// THE PAIR THAT IS THE WHOLE POINT: one exact row and one near-name row. The walk
/// reports both, in separate buckets, names the base the near-name resembles without
/// its suffix, and then purge deletes the exact one and leaves the near-name alone.
#[test]
fn a_near_name_is_reported_bucketed_and_never_deleted_while_its_exact_twin_is() {
    let conn = fresh_db();
    let sentinel = "SENTINEL-TENANT-DO-NOT-ECHO-4197";
    let near_key = format!("{STRIPE_API_KEY}:{sentinel}");
    conn.execute(
        "INSERT INTO setting_updated (key, value, version) VALUES (?1, ?2, 1)",
        rusqlite::params![STRIPE_API_KEY, "sk-live-one"],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO setting_updated (key, value, version) VALUES (?1, ?2, 1)",
        rusqlite::params![&near_key, "sk-live-two"],
    )
    .unwrap();

    let exact = scan_credential_deltas(&conn).unwrap();
    assert_eq!(
        exact,
        vec![(STRIPE_API_KEY, 1usize)],
        "the exact bucket counts ONLY the exact row: {exact:?}"
    );
    let near = scan_resembling_names(&conn, LEDGER_TABLE).unwrap();
    assert_eq!(
        near,
        vec![(STRIPE_API_KEY, 1usize)],
        "the near-name is its own bucket, keyed by the base it resembles: {near:?}"
    );
    let line = format_resembling_names(&near)[0].clone();
    assert!(
        line.contains(STRIPE_API_KEY) && line.contains(SCOPE_MARKER),
        "line must name the base and the marker: {line}"
    );
    assert!(
        !line.contains(sentinel),
        "THE LEAK ASSERTION: the tenant suffix must not appear in a returned line: {line}"
    );

    let deleted = purge_credential_deltas(&conn).unwrap();
    assert_eq!(
        deleted,
        vec![(STRIPE_API_KEY, 1usize)],
        "purge reports only what it deleted"
    );
    assert_eq!(
        delta_row_count(&conn, STRIPE_API_KEY),
        0,
        "the exact row is gone"
    );
    let left: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM setting_updated WHERE key = ?1",
            rusqlite::params![&near_key],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        left, 1,
        "the near-name SURVIVES the purge: reports wide, deletes narrow"
    );
}

// ── CLI-HELP-LEGACY-OZ-NAME-01: the operator-facing help still named the
//    retired `oz` binary for `credential-deltas` and `rekey`.
#[test]
fn operator_help_names_the_kasir_binary_not_oz() {
    assert!(
        HELP_BYTES_NOT_CONTENT.contains("kasir credential-deltas --db <copy.db>"),
        "the credential-deltas help must name the shipped `kasir` binary"
    );
    assert!(
        !HELP_BYTES_NOT_CONTENT.contains("oz credential-deltas"),
        "the help must not point at a binary that is not built"
    );
}

// -- Census forms no earlier fixture reached ---------------------------------
// Duplicate spellings of one key in the same form, a JSON envelope stored
// under a portable-family key, and a ciphertext-shaped licence row: each
// decides whether a row lands in the cleartext headline, so each is pinned
// by its headline effect, not just its label.

#[test]
fn settings_census_counts_duplicate_spellings_of_one_key_in_one_form() {
    let conn = fresh_db();
    // BINARY collation makes these two distinct rows naming one canonical
    // key; the census must count both, in one form entry, and say x2.
    for key in ["stripe.api_key", "STRIPE.API_KEY"] {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)",
            rusqlite::params![key, CENSUS_SENTINEL],
        )
        .unwrap();
    }

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(rows.len(), 1, "one canonical key, got {rows:?}");
    assert_eq!(rows[0].key, STRIPE_API_KEY);
    assert_eq!(rows[0].rows, 2, "both spellings are live rows: {rows:?}");
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::UnsealableCleartext, 2)],
        "same form collapses to one counted entry: {rows:?}"
    );
    assert_eq!(total_cleartext_rows(&rows), 2);
    let line = &format_setting_counts(&rows)[0];
    assert!(
        line.contains("x2"),
        "the printed form carries the multiplicity: {line}"
    );
    assert!(
        !line.contains(CENSUS_SENTINEL),
        "the census printed a value: {line}"
    );
}

#[test]
fn settings_census_reads_a_json_envelope_under_a_sealed_key_as_undeterminable() {
    let conn = fresh_db();
    // Only one field of a JSON envelope can be sealed, so the whole row is
    // neither encrypted nor cleartext evidence either way.
    Settings::set(
        &conn,
        SYNC_API_KEY,
        "{\"password\":\"sealed-field\",\"host\":\"example.invalid\"}",
    )
    .unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Indeterminate, 1)],
        "a JSON row under a sealed key is undeterminable: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "undeterminable must not inflate the cleartext headline"
    );
    assert_eq!(total_encrypted_rows(&rows), 0);
    assert_eq!(total_excluded_rows(&rows), 1);
    assert!(
        !format_setting_counts(&rows)[0].contains("sealed-field"),
        "the census printed a value"
    );
}

#[test]
fn settings_census_reads_a_ciphertext_shaped_licence_row_as_invalid_not_cleartext() {
    use kasirmu_core::settings::keys::LICENSE_API_KEY;
    let conn = fresh_db();
    let decoy = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    Settings::set(&conn, LICENSE_API_KEY, decoy).unwrap();

    let rows = scan_credential_settings(&conn).unwrap();
    assert_eq!(rows[0].key, LICENSE_API_KEY);
    assert_eq!(
        rows[0].forms,
        vec![(StoredForm::Invalid, 1)],
        "ciphertext-shaped but unauthenticated is INVALID: {rows:?}"
    );
    assert_eq!(
        total_cleartext_rows(&rows),
        0,
        "an ambiguous licence row is not resolved into the headline"
    );
    assert_eq!(total_excluded_rows(&rows), 1);
    assert!(
        !format_setting_counts(&rows)[0].contains(decoy),
        "the census printed a value"
    );
}
