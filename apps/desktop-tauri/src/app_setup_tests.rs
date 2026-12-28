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
