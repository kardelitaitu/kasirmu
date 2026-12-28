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
