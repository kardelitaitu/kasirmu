//! Unit tests for `terminal_profile`.
//!
//! Moved out of `terminal_profile.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `terminal_profile.rs` with:
//!   `#[cfg(test)] #[path = "terminal_profile_tests.rs"] mod tests;`

use super::*;

fn temp_dir() -> tempfile::TempDir {
    kasirmu_test_support::tempdir()
}

#[test]
fn default_profile_has_sensible_values() {
    let p = TerminalProfile::default();
    assert_eq!(p.printer_connection, "auto");
    assert_eq!(p.printer_device_path, "");
    assert_eq!(p.printer_paper_size, "80");
    assert_eq!(p.scanner_device_id, "");
    assert_eq!(p.scanner_input_mode, "auto");
    // Scale defaults
    assert_eq!(p.scale_connection, "none");
    assert_eq!(p.scale_device_path, "");
    assert_eq!(p.scale_baud_rate, 9600);
    assert!(!p.scale_zero_on_boot);
    // Kitchen printer defaults
    assert_eq!(p.kitchen_printer_connection, "disabled");
    assert_eq!(p.kitchen_printer_device_path, "");
    // Schema version
    assert_eq!(p.schema_version, 1);
    // Local-prefs defaults
    assert_eq!(p.sound_volume, 80);
    assert!(!p.dark_mode);
    assert!(p.scale_auto_zero);
}

#[test]
fn save_and_load_roundtrip() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "term-001");

    let profile = TerminalProfile {
        printer_connection: "network".into(),
        printer_device_path: "192.168.1.100".into(),
        printer_paper_size: "58".into(),
        scanner_device_id: "scanner-001".into(),
        scanner_input_mode: "serial".into(),
        scale_connection: "serial".into(),
        scale_device_path: "COM3".into(),
        scale_baud_rate: 115200,
        scale_zero_on_boot: true,
        kitchen_printer_connection: "network".into(),
        kitchen_printer_device_path: "192.168.1.51".into(),
        schema_version: 1,
        sound_volume: 60,
        dark_mode: true,
        scale_auto_zero: false,
    };

    profile.save(&path).unwrap();
    assert!(path.exists());

    let loaded = TerminalProfile::load(&path).unwrap().unwrap();
    assert_eq!(loaded, profile);
}

#[test]
fn load_returns_none_for_missing_file() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "nonexistent");
    assert!(TerminalProfile::load(&path).unwrap().is_none());
}

#[cfg(unix)]
#[test]
fn save_refuses_symlinked_profile_directory() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir();
    let external = temp_dir();
    let profiles = dir.path().join("terminal_profiles");
    symlink(external.path(), &profiles).unwrap();
    let path = TerminalProfile::profile_path(dir.path(), "linked-parent");

    let result = TerminalProfile::default().save(&path);

    assert!(
        result.is_err(),
        "profile save must refuse a symlinked parent directory"
    );
    assert!(!external.path().join("linked-parent.json").exists());
}

#[cfg(unix)]
#[test]
fn save_refuses_symlinked_profile_base_directory() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir();
    let external = temp_dir();
    let base = dir.path().join("app-data");
    symlink(external.path(), &base).unwrap();
    let path = TerminalProfile::profile_path(&base, "linked-base");

    let result = TerminalProfile::default().save(&path);

    assert!(
        result.is_err(),
        "profile save must refuse a symlinked base directory"
    );
    assert!(
        !external
            .path()
            .join("terminal_profiles/linked-base.json")
            .exists()
    );
}

#[test]
fn load_refuses_symlinked_profile_path() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir();
    let target = dir.path().join("outside.json");
    let path = TerminalProfile::profile_path(dir.path(), "linked");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    TerminalProfile::default().save(&target).unwrap();
    symlink(&target, &path).unwrap();

    let result = TerminalProfile::load(&path);
    assert!(
        result.is_err(),
        "symlinked terminal profiles must be refused"
    );
    assert!(path.is_symlink(), "refused symlink must remain untouched");
}

#[test]
fn profile_path_uses_terminal_id() {
    let path = TerminalProfile::profile_path(Path::new("/data"), "reg-42");
    assert_eq!(path, PathBuf::from("/data/terminal_profiles/reg-42.json"));
}

#[test]
fn profile_path_keeps_distinct_ids_in_distinct_files() {
    let base = Path::new("/data");
    let slash = TerminalProfile::profile_path(base, "a/b");
    let underscore = TerminalProfile::profile_path(base, "a_b");
    assert_ne!(slash, underscore, "distinct terminal IDs must not collide");
}

#[test]
fn profile_path_keeps_traversal_ids_inside_profile_directory() {
    let dir = temp_dir();
    let base = dir.path();
    let path = TerminalProfile::profile_path(base, "../outside");
    TerminalProfile::default().save(&path).unwrap();
    assert!(
        !base.join("outside.json").exists(),
        "terminal profile path escaped its directory: {}",
        path.display()
    );
}

#[test]
fn ensure_default_recovers_a_lone_backup_instead_of_overwriting_it() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "recover-term");
    let backup = path.with_extension("bak");
    let previous = TerminalProfile {
        printer_connection: "usb".into(),
        ..Default::default()
    };
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&backup, serde_json::to_string_pretty(&previous).unwrap()).unwrap();

    assert!(!TerminalProfile::ensure_default(dir.path(), "recover-term").unwrap());
    assert_eq!(TerminalProfile::load(&path).unwrap(), Some(previous));
    assert!(!backup.exists(), "recovery consumes the restored backup");
}

#[cfg(unix)]
#[test]
fn ensure_default_refuses_symlinked_profile_path() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir();
    let external = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "linked-default");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let target = external.path().join("outside.json");
    TerminalProfile::default().save(&target).unwrap();
    symlink(&target, &path).unwrap();

    let result = TerminalProfile::ensure_default(dir.path(), "linked-default");

    assert!(
        result.is_err(),
        "ensure_default must refuse a symlinked profile path"
    );
    assert!(
        path.is_symlink(),
        "the refused symlink must remain untouched"
    );
}

#[test]
fn ensure_default_creates_profile() {
    let dir = temp_dir();
    let created = TerminalProfile::ensure_default(dir.path(), "new-term").unwrap();
    assert!(created);

    let path = TerminalProfile::profile_path(dir.path(), "new-term");
    assert!(path.exists());

    let loaded = TerminalProfile::load(&path).unwrap().unwrap();
    assert_eq!(loaded, TerminalProfile::default());
}

#[test]
fn ensure_default_is_idempotent() {
    let dir = temp_dir();
    assert!(TerminalProfile::ensure_default(dir.path(), "term").unwrap());
    assert!(!TerminalProfile::ensure_default(dir.path(), "term").unwrap());
}

#[test]
fn save_overwrites_existing() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "term");

    let p1 = TerminalProfile {
        printer_connection: "usb".into(),
        ..TerminalProfile::default()
    };
    p1.save(&path).unwrap();

    let p2 = TerminalProfile {
        printer_connection: "network".into(),
        ..TerminalProfile::default()
    };
    p2.save(&path).unwrap();

    let loaded = TerminalProfile::load(&path).unwrap().unwrap();
    assert_eq!(loaded.printer_connection, "network");
}

#[test]
fn three_phase_commit_no_leftover_tmp_or_bak() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "term");

    let profile = TerminalProfile::default();
    profile.save(&path).unwrap();

    assert!(!path.with_extension("tmp").exists());
    assert!(!path.with_extension("bak").exists());
    assert!(path.exists());

    // The overwrite path is the one that creates a .bak (phase 2 renames
    // the existing profile aside); phase 4 must remove it, so a second
    // save leaves no stale backup beside the live profile.
    let updated = TerminalProfile {
        printer_connection: "usb".into(),
        ..TerminalProfile::default()
    };
    updated.save(&path).unwrap();
    assert!(!path.with_extension("tmp").exists());
    assert!(
        !path.with_extension("bak").exists(),
        "overwrite save must clean up its .bak"
    );
    assert_eq!(
        TerminalProfile::load(&path)
            .unwrap()
            .unwrap()
            .printer_connection,
        "usb"
    );
}

#[test]
fn serde_roundtrip_preserves_all_fields() {
    let json = r#"{
        "printer_connection": "serial",
        "printer_device_path": "/dev/ttyUSB0",
        "printer_paper_size": "a4",
        "scanner_device_id": "scan-42",
        "scanner_input_mode": "keyboard"
    }"#;

    let profile: TerminalProfile = serde_json::from_str(json).unwrap();
    assert_eq!(profile.printer_connection, "serial");
    assert_eq!(profile.printer_device_path, "/dev/ttyUSB0");
    assert_eq!(profile.printer_paper_size, "a4");
    assert_eq!(profile.scanner_device_id, "scan-42");
    assert_eq!(profile.scanner_input_mode, "keyboard");
    // New fields get defaults (backward compatible)
    assert_eq!(profile.scale_connection, "none");
    assert_eq!(profile.sound_volume, 80);

    let out = serde_json::to_string_pretty(&profile).unwrap();
    let roundtrip: TerminalProfile = serde_json::from_str(&out).unwrap();
    assert_eq!(roundtrip, profile);
}

#[test]
fn missing_fields_get_defaults() {
    let json = r#"{"printer_connection": "usb"}"#;
    let profile: TerminalProfile = serde_json::from_str(json).unwrap();
    assert_eq!(profile.printer_connection, "usb");
    assert_eq!(profile.printer_paper_size, "80"); // default
    assert_eq!(profile.scanner_input_mode, "auto"); // default
    assert_eq!(profile.scale_connection, "none"); // new default
    assert!(!profile.dark_mode); // new default
}

#[test]
fn multiple_terminals_have_separate_profiles() {
    let dir = temp_dir();

    let p_a = TerminalProfile {
        printer_connection: "usb".into(),
        ..TerminalProfile::default()
    };
    p_a.save(&TerminalProfile::profile_path(dir.path(), "term-a"))
        .unwrap();

    let p_b = TerminalProfile {
        printer_connection: "network".into(),
        ..TerminalProfile::default()
    };
    p_b.save(&TerminalProfile::profile_path(dir.path(), "term-b"))
        .unwrap();

    let loaded_a = TerminalProfile::load(&TerminalProfile::profile_path(dir.path(), "term-a"))
        .unwrap()
        .unwrap();
    let loaded_b = TerminalProfile::load(&TerminalProfile::profile_path(dir.path(), "term-b"))
        .unwrap()
        .unwrap();

    assert_eq!(loaded_a.printer_connection, "usb");
    assert_eq!(loaded_b.printer_connection, "network");
}

// ── PC4 pins: corrupt/unreadable profiles and serde edges ────────

#[test]
fn load_recovers_previous_profile_after_interrupted_save() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "interrupted");
    let previous = TerminalProfile {
        printer_connection: "usb".into(),
        ..Default::default()
    };
    previous.save(&path).unwrap();

    let backup = path.with_extension("bak");
    std::fs::rename(&path, &backup).unwrap();
    std::fs::write(&path, b"{ truncated replacement").unwrap();

    let loaded = TerminalProfile::load(&path).unwrap().unwrap();
    assert_eq!(loaded, previous);
    assert!(path.exists(), "recovery restores the usable profile");
    assert!(!backup.exists(), "recovery consumes the stale backup");
}

#[test]
fn pc4_load_corrupt_json_is_err_not_none() {
    // Missing is Ok(None) (caller uses defaults); present-but-corrupt
    // is Err, so a damaged profile is never silently replaced by
    // defaults at load time.
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "corrupt");
    assert!(TerminalProfile::load(&path).unwrap().is_none());

    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for corrupt in [
        "{ not json",
        "",
        "null",
        "[]",
        "\"profile\"",
        "{\"printer_connection\":",
    ] {
        std::fs::write(&path, corrupt).unwrap();
        assert!(
            TerminalProfile::load(&path).is_err(),
            "corrupt profile {corrupt:?} must be Err, not None/default"
        );
    }
}

#[test]
fn pc4_load_directory_is_err_and_ensure_default_leaves_it() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "dir-term");
    std::fs::create_dir_all(&path).unwrap();
    // A directory is not NotFound and not parseable: Err.
    assert!(TerminalProfile::load(&path).is_err());
    // ensure_default must reject a non-regular existing path rather than
    // treating it as an initialized profile.
    assert!(TerminalProfile::ensure_default(dir.path(), "dir-term").is_err());
    assert!(path.is_dir());
}

#[test]
fn save_refuses_a_directory_at_the_profile_path() {
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "directory-profile");
    std::fs::create_dir_all(&path).unwrap();
    std::fs::write(path.join("sentinel"), b"keep").unwrap();

    let result = TerminalProfile::default().save(&path);

    assert!(
        result.is_err(),
        "save must refuse a non-file final profile path"
    );
    assert!(path.is_dir(), "the existing directory must remain in place");
    assert!(
        path.join("sentinel").exists(),
        "refused save must not move the directory"
    );
    assert!(
        !path.with_extension("bak").exists(),
        "refused save must not leave a backup"
    );
}

#[cfg(unix)]
#[test]
fn save_refuses_a_symlinked_temp_path() {
    use std::os::unix::fs::symlink;

    let dir = temp_dir();
    let external = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "temp-link");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let temp_path = path.with_extension("tmp");
    let outside = external.path().join("redirected.json");
    std::fs::write(&outside, b"sentinel").unwrap();
    symlink(&outside, &temp_path).unwrap();

    let result = TerminalProfile::default().save(&path);

    assert!(result.is_err(), "save must refuse a symlinked temp path");
    assert_eq!(std::fs::read(&outside).unwrap(), b"sentinel");
    assert!(
        !path.exists(),
        "refused save must not create the final profile"
    );
}

#[test]
fn pc4_save_under_a_file_parent_is_err() {
    // The parent chain runs through a regular file, so the profile
    // directory cannot be created: save must report Err (never a
    // silent Ok) and leave the blocking file untouched.
    let dir = temp_dir();
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a directory").unwrap();
    let path = blocker.join("sub").join("term.json");
    assert!(TerminalProfile::default().save(&path).is_err());
    assert_eq!(std::fs::read(&blocker).unwrap(), b"not a directory");
    assert!(!path.exists());
}

#[test]
fn pc4_ensure_default_leaves_corrupt_profile_untouched() {
    // An existing corrupt profile is still an existing profile:
    // ensure_default reports false and the bytes survive verbatim for
    // diagnosis/repair instead of being overwritten with defaults.
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "broken");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, b"{ corrupt bytes").unwrap();
    assert!(!TerminalProfile::ensure_default(dir.path(), "broken").unwrap());
    assert_eq!(std::fs::read(&path).unwrap(), b"{ corrupt bytes");
}

#[test]
fn pc4_load_ignores_unknown_fields_and_drops_them_on_save() {
    // Forward compatibility: fields this build does not know are
    // ignored on load (known fields still land), and are not
    // preserved across a save.
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "future");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(
        &path,
        r#"{"printer_connection":"usb","future_field":{"nested":true},"sound_volume":42}"#,
    )
    .unwrap();
    let loaded = TerminalProfile::load(&path).unwrap().unwrap();
    assert_eq!(loaded.printer_connection, "usb");
    assert_eq!(loaded.sound_volume, 42);
    assert_eq!(loaded.printer_paper_size, "80");

    loaded.save(&path).unwrap();
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(
        !saved.contains("future_field"),
        "unknown field must drop: {saved}"
    );
    assert_eq!(TerminalProfile::load(&path).unwrap().unwrap(), loaded);
}

#[test]
fn pc4_load_wrong_field_types_is_err() {
    // A known field with the wrong JSON type is corruption, not a
    // default: each must be Err rather than a partially-defaulted
    // profile.
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "typed");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    for wrong in [
        r#"{"sound_volume":"loud"}"#,
        r#"{"dark_mode":"yes"}"#,
        r#"{"scale_baud_rate":-1}"#,
        r#"{"printer_connection":42}"#,
        r#"{"schema_version":1.5}"#,
    ] {
        std::fs::write(&path, wrong).unwrap();
        assert!(
            TerminalProfile::load(&path).is_err(),
            "wrong-typed profile {wrong} must be Err"
        );
    }
}

#[test]
fn pc4_sound_volume_above_100_is_not_clamped() {
    // Pin current behaviour: the field documents 0-100, but this
    // layer applies no clamp on load or save, so an out-of-range
    // value round-trips verbatim. Adding a clamp later must be a
    // deliberate change to this pin, not a silent side effect.
    let dir = temp_dir();
    let path = TerminalProfile::profile_path(dir.path(), "loud");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, r#"{"sound_volume":250}"#).unwrap();
    assert_eq!(
        TerminalProfile::load(&path).unwrap().unwrap().sound_volume,
        250
    );

    let profile = TerminalProfile {
        sound_volume: 1000,
        ..TerminalProfile::default()
    };
    profile.save(&path).unwrap();
    assert_eq!(
        TerminalProfile::load(&path).unwrap().unwrap().sound_volume,
        1000
    );
}
