use super::*;
use std::path::Path;

#[test]
fn hardware_profile_base_dir_absolute_db_path_uses_its_directory() {
    // The normal shape: resolve_db_path joins kasir.db onto the
    // absolute app data dir, and the profile file lives beside it.
    let dir = std::env::temp_dir().join("kasirmu-hardware-profile");
    assert!(dir.is_absolute());
    assert_eq!(hardware_profile_base_dir(&dir.join("kasir.db")), Some(dir));
}

#[test]
fn hardware_profile_base_dir_relative_db_path_registers_no_profile() {
    // A relative parent would make load_profile read
    // terminal_profiles/<id>.json relative to the launch directory,
    // where a planted profile could redirect receipts to a printer
    // the operator never configured. Bare "kasir.db" has parent "",
    // "./kasir.db" has parent "." — both are the same hazard as the
    // old explicit "." fallback, so all of them must refuse.
    for db_path in [
        "kasir.db",
        "./kasir.db",
        "data/kasir.db",
        "../kasir.db",
        ":memory:",
    ] {
        assert_eq!(
            hardware_profile_base_dir(Path::new(db_path)),
            None,
            "relative db path {db_path:?} must not yield a profile base dir"
        );
    }
}

#[test]
fn hardware_profile_base_dir_parentless_db_path_registers_no_profile() {
    // No parent at all used to fall back to ".", reading the profile
    // from the launch directory. Refuse instead.
    for db_path in ["", "/"] {
        assert_eq!(
            hardware_profile_base_dir(Path::new(db_path)),
            None,
            "parentless db path {db_path:?} must not yield a profile base dir"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_unregistered_uses_the_unknown_identity() {
    // No terminal bound to this device is the normal single-terminal
    // install, and the bridge hardware doors save/read the operator's
    // profile under the literal "unknown" identity for it. Bootstrap
    // must key by the same identity or the configured printer never
    // registers.
    assert_eq!(
        hardware_profile_terminal_id(None),
        Some("unknown".to_string())
    );
}

#[test]
fn hardware_profile_terminal_id_registered_id_is_used_verbatim() {
    // A registered id keys exactly as the settings doors spelled it,
    // padding included: trimming here would look up a profile row no
    // door ever wrote.
    for id in ["term-1", " term-1 ", "front counter"] {
        assert_eq!(
            hardware_profile_terminal_id(Some(id.to_string())),
            Some(id.to_string()),
            "registered id {id:?} must key verbatim"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_blank_or_garbled_id_registers_no_profile() {
    // A present-but-blank or control-carrying id names no terminal:
    // keying by it would read the shared blank/control profile row
    // (and a "<blank>.json" file) instead of this terminal's, and
    // falling back to "unknown" would register the unregistered
    // profile's printer on a terminal that claims an identity.
    // Refuse: register no profile.
    for id in ["", "   ", "term\u{0}1", "term-1\n", "\tterm-1"] {
        assert_eq!(
            hardware_profile_terminal_id(Some(id.to_string())),
            None,
            "garbled id {id:?} must register no profile"
        );
    }
}

#[test]
fn hardware_profile_terminal_id_path_shaped_id_registers_no_profile() {
    // load_profile falls back to terminal_profiles/<id>.json with the
    // id interpolated unsanitised, so a separator-shaped id escapes
    // the profile directory and could register a planted profile's
    // printer. Minted ids never carry a separator; refuse the shape.
    for id in [
        "../planted",
        "..\\planted",
        "/planted/profile",
        "a/b",
        "a\\b",
    ] {
        assert_eq!(
            hardware_profile_terminal_id(Some(id.to_string())),
            None,
            "path-shaped id {id:?} must register no profile"
        );
    }
}

#[test]
fn a_generated_key_reports_this_boot_and_a_mint() {
    // Nothing installed before: this boot generated the key, which is the
    // one outcome that can strand rows if it is later replaced.
    let notice = classify_at_rest_key_outcome(kasirmu_bridge::security::InstallKeyOutcome::Ready {
        installed_now: true,
        source: kasirmu_bridge::security::InstallKeySource::Generated,
    });
    assert_eq!(
        notice,
        AtRestKeyNotice::Installed {
            installed_now: true,
            generated: true
        }
    );
}

#[test]
fn a_loaded_key_reports_a_prior_boot_and_no_mint() {
    // A previous boot installed it: not an error, and not a new key.
    let notice = classify_at_rest_key_outcome(kasirmu_bridge::security::InstallKeyOutcome::Ready {
        installed_now: false,
        source: kasirmu_bridge::security::InstallKeySource::Loaded,
    });
    assert_eq!(
        notice,
        AtRestKeyNotice::Installed {
            installed_now: false,
            generated: false
        }
    );
}

#[test]
fn a_non_durable_keyring_is_a_refusal_not_a_fallback() {
    // Hazard H3: generating a key the keychain cannot keep would orphan
    // every row written under it, so this outcome must never be reported
    // as an install.
    let notice = classify_at_rest_key_outcome(
        kasirmu_bridge::security::InstallKeyOutcome::RefusedNonDurableKeyring,
    );
    assert_eq!(notice, AtRestKeyNotice::KeyringNotDurable);
}

#[test]
fn an_unreachable_keychain_carries_its_reason() {
    // The reason reaches the log verbatim: on a boot with the at-rest
    // derivation off, that string is the only diagnosis an operator has.
    let notice =
        classify_at_rest_key_outcome(kasirmu_bridge::security::InstallKeyOutcome::Unavailable(
            "keychain locked during boot".to_string(),
        ));
    assert_eq!(
        notice,
        AtRestKeyNotice::KeychainUnavailable("keychain locked during boot".to_string())
    );
}

#[test]
fn every_notice_logs_without_panicking() {
    // The logging half takes every verdict, including the arm for an
    // outcome this build cannot name, and none of them may take the boot
    // down — a machine with no usable keychain must still start.
    log_at_rest_key_notice(AtRestKeyNotice::Installed {
        installed_now: true,
        generated: false,
    });
    log_at_rest_key_notice(AtRestKeyNotice::KeyringNotDurable);
    log_at_rest_key_notice(AtRestKeyNotice::KeychainUnavailable(
        "no secret service on this host".to_string(),
    ));
    log_at_rest_key_notice(AtRestKeyNotice::Unrecognised);
}

// ── boot-time restore seam (round 384) ────────────────────────────────
//
// The restore decision runs before the database is opened, and until
// this round it lived inside a helper that also needed a live tauri App
// just to resolve the path — so the only tests that existed were
// recovery's own, one layer below the shell. These drive the boot-time
// caller itself: the logging wrapper must consume what recovery
// produces, leave every refusal in place, and never fail the boot.

use std::path::PathBuf;

/// The request file name recovery reads beside a live database.
const REQUEST_SUFFIX: &str = ".restore-request.json";

fn restore_scratch(label: &str) -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix(&format!("kasirmu_app_setup_{label}_"))
        .tempdir()
        .expect("create scratch dir")
}

fn request_path(db_path: &Path) -> PathBuf {
    PathBuf::from(format!("{}{REQUEST_SUFFIX}", db_path.display()))
}

#[test]
fn booting_with_no_request_pending_is_a_quiet_no_op() {
    let dir = restore_scratch("nothing_pending");
    let db_path = dir.path().join("kasir.db");
    std::fs::write(&db_path, b"").expect("create the live file");

    consume_pending_restore_logged(&db_path);

    assert!(
        !request_path(&db_path).exists(),
        "the boot must not invent a request file"
    );
    assert_eq!(
        std::fs::read(&db_path).expect("live file survives"),
        b"",
        "nothing pending means the live database is untouched"
    );
}

#[test]
fn a_refused_request_is_left_in_place_for_the_operator() {
    let dir = restore_scratch("refused");
    let db_path = dir.path().join("kasir.db");
    std::fs::write(&db_path, b"").expect("create the live file");
    // A traversing candidate escaping the scratch dir toward a system
    // file: recovery must refuse it on the `..` segment alone, without
    // ever following it. Built from the scratch dir so the fixture
    // names no hardcoded temporary path.
    let escaping = dir.path().join("..").join("etc").join("passwd");
    let request = serde_json::json!({
        "candidate_path": escaping.display().to_string(),
        "requested_at": "2026-01-01T00:00:00.000Z",
        "verdict": "Acceptable",
        "candidate_schema": null,
        "confirmed_store_name": "",
        "candidate_sha256": "",
    });
    let request_file = request_path(&db_path);
    std::fs::write(
        &request_file,
        serde_json::to_vec_pretty(&request).expect("encode request"),
    )
    .expect("write request");

    consume_pending_restore_logged(&db_path);

    assert!(
        request_file.exists(),
        "a refused request must survive the boot, or the operator loses the evidence"
    );
    assert_eq!(
        std::fs::read(&db_path).expect("live file survives"),
        b"",
        "a refusal must not touch the live database"
    );
}

#[test]
fn an_unreadable_request_does_not_fail_the_boot() {
    let dir = restore_scratch("garbage");
    let db_path = dir.path().join("kasir.db");
    std::fs::write(&db_path, b"").expect("create the live file");
    let request_file = request_path(&db_path);
    std::fs::write(&request_file, b"{ not json at all").expect("write garbage");

    consume_pending_restore_logged(&db_path);

    assert!(
        request_file.exists(),
        "an unreadable request is reported, not deleted"
    );
}

/// A second process that already holds the boot lock means "somebody else
/// is consuming this request", not "the request is broken": the boot must
/// leave it alone and carry on. The lock is the same advisory file lock
/// recovery::consume_pending_restore takes, so holding it here stands in
/// for the other process without needing one.
#[test]
fn a_request_another_boot_holds_is_left_alone() {
    let dir = restore_scratch("already_claimed");
    let db_path = dir.path().join("kasir.db");
    std::fs::write(&db_path, b"").expect("create the live file");
    let request_file = request_path(&db_path);
    std::fs::write(&request_file, b"{}").expect("write request");

    let lock_path = std::path::PathBuf::from(format!("{}.restore-boot.lock", db_path.display()));
    let _held =
        platform_instance_guard::try_lock_exclusive(&lock_path).expect("hold the boot lock");

    consume_pending_restore_logged(&db_path);

    assert!(
        request_file.exists(),
        "a request another boot holds must survive for that boot to consume"
    );
    assert_eq!(
        std::fs::read(&db_path).expect("live file survives"),
        b"",
        "holding the lock must not touch the live database"
    );
}

/// Boot rehearsal: the restore request must be consumed BEFORE the database is
/// opened, because the live connection is cloned into daemons that hold no
/// registry — the swap is only safe at that single moment.
///
/// This composes the real stages in the real order (prepare path, consume the
/// pending restore, open + migrate, then read): it is the sequence, not any one
/// stage, that the boot owes.
#[test]
fn the_boot_rehearsal_applies_a_pending_restore_before_opening_the_database() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-boot-rehearsal-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch boot dir");
    let db_path = dir.join("kasir.db");

    // 1. An existing install, prepared the way the boot prepares it.
    {
        let conn = crate::state::open_prepared_db(&db_path).expect("first boot prepares the db");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('rehearsal.marker', 'live')",
            [],
        )
        .expect("plant the live marker");
    }

    // 2. A restore candidate that carries a different marker.
    let candidate = dir.join("restore-candidate.db");
    {
        let conn =
            crate::state::open_prepared_db(&candidate).expect("the candidate is a real database");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('rehearsal.marker', 'restored')",
            [],
        )
        .expect("plant the restored marker");
    }
    let request = serde_json::json!({
        "candidate_path": candidate.display().to_string(),
        "candidate_sha256": kasirmu_core::db::candidate_sha256(&candidate)
            .expect("hash the candidate"),
    });
    std::fs::write(
        dir.join("kasir.db.restore-request.json"),
        request.to_string(),
    )
    .expect("write the pending request");

    // 3. The boot order: the request is consumed BEFORE anything opens the db.
    crate::app_setup::consume_pending_restore_logged(&db_path);
    assert!(
        !dir.join("kasir.db.restore-request.json").exists(),
        "a consumed request must not be left in place"
    );

    // 4. Opening now yields the restored database, not the live one.
    let conn = crate::state::open_prepared_db(&db_path).expect("boot opens the database");
    let marker: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'rehearsal.marker'",
            [],
            |row| row.get(0),
        )
        .expect("the marker survives the swap");
    assert_eq!(
        marker, "restored",
        "the restore must land before the open, not after"
    );

    // 5. A second boot finds nothing pending and keeps the restored data.
    crate::app_setup::consume_pending_restore_logged(&db_path);
    let conn = crate::state::open_prepared_db(&db_path).expect("second boot opens");
    let marker: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'rehearsal.marker'",
            [],
            |row| row.get(0),
        )
        .expect("the marker survives a second boot");
    assert_eq!(marker, "restored");
}

/// A restore request is untrusted input written beside the database. A crafted
/// or half-written one must leave the install exactly as it was and must never
/// stop the boot: the operator fixes the request, not the app.
#[test]
fn the_boot_rehearsal_refuses_a_poisoned_restore_request_and_keeps_the_install() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-boot-poison-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch boot dir");
    let db_path = dir.join("kasir.db");
    let request_path = dir.join("kasir.db.restore-request.json");
    {
        let conn = crate::state::open_prepared_db(&db_path).expect("first boot prepares the db");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('rehearsal.marker', 'live')",
            [],
        )
        .expect("plant the live marker");
    }

    // A well-formed request naming a real candidate but with NO hash pin: the
    // shape an older build wrote, which this build refuses outright.
    let candidate = dir.join("candidate.db");
    {
        let conn = crate::state::open_prepared_db(&candidate).expect("the candidate is a real db");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('rehearsal.marker', 'restored')",
            [],
        )
        .expect("plant the restored marker");
    }
    std::fs::write(
        &request_path,
        serde_json::json!({ "candidate_path": candidate.display().to_string() }).to_string(),
    )
    .expect("write the unpinned request");

    crate::app_setup::consume_pending_restore_logged(&db_path);
    assert!(
        request_path.is_file(),
        "a refused request stays on disk for the operator to inspect"
    );
    let conn = crate::state::open_prepared_db(&db_path).expect("the boot still opens the db");
    let marker: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'rehearsal.marker'",
            [],
            |row| row.get(0),
        )
        .expect("the install keeps its data");
    assert_eq!(
        marker, "live",
        "a refused restore must not touch the install"
    );
    drop(conn); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // A request that is not even JSON takes the same road.
    std::fs::write(&request_path, b"{ not json").expect("write the garbage request");
    crate::app_setup::consume_pending_restore_logged(&db_path);
    let conn = crate::state::open_prepared_db(&db_path).expect("the boot still opens the db");
    let marker: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'rehearsal.marker'",
            [],
            |row| row.get(0),
        )
        .expect("the install keeps its data after garbage");
    assert_eq!(marker, "live");
    assert!(request_path.is_file());
}

/// A candidate can be swapped after prepare time; the pin then matches a file
/// that is no database at all. The boot re-validates and refuses, keeping the
/// live install — the check that makes the request file safe to leave lying around.
#[test]
fn the_boot_rehearsal_refuses_a_pinned_candidate_that_is_not_a_database() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-boot-notadb-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("scratch boot dir");
    let db_path = dir.join("kasir.db");
    {
        let conn = crate::state::open_prepared_db(&db_path).expect("first boot prepares the db");
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('rehearsal.marker', 'live')",
            [],
        )
        .expect("plant the live marker");
    }

    let candidate = dir.join("not-a-database.db");
    std::fs::write(&candidate, b"this is not sqlite").expect("write the impostor");
    std::fs::write(
        dir.join("kasir.db.restore-request.json"),
        serde_json::json!({
            "candidate_path": candidate.display().to_string(),
            "candidate_sha256": kasirmu_core::db::candidate_sha256(&candidate)
                .expect("hash the impostor"),
        })
        .to_string(),
    )
    .expect("write the pinned request");

    crate::app_setup::consume_pending_restore_logged(&db_path);
    assert!(
        dir.join("kasir.db.restore-request.json").is_file(),
        "a refused request stays on disk"
    );
    let conn = crate::state::open_prepared_db(&db_path).expect("the boot still opens the db");
    let marker: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'rehearsal.marker'",
            [],
            |row| row.get(0),
        )
        .expect("the install keeps its data");
    assert_eq!(
        marker, "live",
        "an impostor candidate must never replace the install"
    );
}
