//! Tests for the data-management path policy moved from kasirmu-bridge.
//!
//! These pin the moved helpers themselves (including which
//! `DataPathError` arm each refusal takes); the bridge tests pin that
//! the wrappers map those arms onto the same-named `BridgeError`
//! variants at the wire.

use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};

/// A unique scratch directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "foundation-data-paths-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn default_backup_path_swaps_the_extension() {
    assert_eq!(
        default_backup_path(Path::new("/data/store.db")),
        "/data/store.backup.db"
    );
    assert_eq!(
        default_backup_path(Path::new("/data/store")),
        "/data/store.backup.db"
    );
    assert_eq!(
        default_backup_path(Path::new("store.db")),
        "store.backup.db"
    );
}

#[test]
fn contained_path_judges_components_and_refuses_as_internal() {
    validate_contained_path("/data/..hidden/package.kasirpkg").unwrap();
    validate_contained_path("package.kasirpkg").unwrap();
    for bad in [
        "../package.kasirpkg",
        "/data/../package.kasirpkg",
        "a/../../b",
    ] {
        let err = validate_contained_path(bad).unwrap_err();
        assert!(
            matches!(&err, DataPathError::Internal(m) if m.contains("path traversal rejected")),
            "{bad}: {err:?}"
        );
    }
}

#[test]
fn protected_db_paths_lists_sidecars_and_every_generation() {
    let protected = protected_db_paths(Path::new("/data/store.db"));
    let names: Vec<String> = protected
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        [
            "store.db",
            "store.db-wal",
            "store.db-shm",
            "store.db-journal",
            "store.backup.db",
            "store.backup.1.db",
            "store.backup.2.db",
        ]
    );
    assert_eq!(BACKUP_GENERATIONS, 3);
}

#[test]
fn new_output_path_refuses_existing_protected_and_traversal() {
    let dir = Scratch::new("new-output");
    let db = dir.path().join("store.db");
    let protected = protected_db_paths(&db);

    // Protected by name even when it does not exist yet.
    let wal = dir.path().join("store.db-wal");
    let err = validate_new_output_path(&wal.to_string_lossy(), &protected).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("protected")),
        "{err:?}"
    );

    // Traversal is the Internal arm, via validate_contained_path.
    let err = validate_new_output_path("../escape.kasirpkg", &protected).unwrap_err();
    assert!(matches!(err, DataPathError::Internal(_)), "{err:?}");

    // A fresh unprotected path passes; once written, it refuses.
    let fresh = dir.path().join("fresh.kasirpkg");
    validate_new_output_path(&fresh.to_string_lossy(), &protected).unwrap();
    write_new_file(&fresh.to_string_lossy(), b"package-bytes").unwrap();
    assert_eq!(std::fs::read(&fresh).unwrap(), b"package-bytes");
    let err = validate_new_output_path(&fresh.to_string_lossy(), &protected).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("already exists")),
        "{err:?}"
    );

    // A dangling symlink counts as existing.
    #[cfg(unix)]
    {
        let dangling = dir.path().join("dangling.db");
        std::os::unix::fs::symlink(dir.path().join("nowhere.db"), &dangling).unwrap();
        let err = validate_new_output_path(&dangling.to_string_lossy(), &[]).unwrap_err();
        assert!(matches!(err, DataPathError::Invalid(_)), "{err:?}");
    }
}

#[test]
fn overwrite_output_path_allows_regular_files_only() {
    let dir = Scratch::new("overwrite");
    let existing = dir.path().join("cache.db");
    std::fs::write(&existing, b"leftover").unwrap();
    validate_overwrite_output_path(&existing.to_string_lossy()).unwrap();
    validate_overwrite_output_path(&dir.path().join("absent.db").to_string_lossy()).unwrap();

    let err = validate_overwrite_output_path("../escape.db").unwrap_err();
    assert!(matches!(err, DataPathError::Internal(_)), "{err:?}");

    #[cfg(unix)]
    {
        let dangling = dir.path().join("dangling.db");
        std::os::unix::fs::symlink(dir.path().join("nowhere.db"), &dangling).unwrap();
        let err = validate_overwrite_output_path(&dangling.to_string_lossy()).unwrap_err();
        assert!(
            matches!(&err, DataPathError::Invalid(m) if m.contains("symlink")),
            "{err:?}"
        );
    }
}

#[test]
fn resolve_lexical_canonicalizes_the_parent_when_it_exists() {
    let dir = Scratch::new("lexical");
    let resolved = resolve_lexical(&dir.path().join("out.kasirpkg"));
    assert_eq!(
        resolved,
        std::fs::canonicalize(dir.path())
            .unwrap()
            .join("out.kasirpkg")
    );
    // A missing parent falls back to the lexical absolute form.
    let missing = dir.path().join("no-such-dir").join("out.kasirpkg");
    assert_eq!(resolve_lexical(&missing), missing);
    // The root has neither parent nor file name and stays itself.
    assert_eq!(resolve_lexical(Path::new("/")), PathBuf::from("/"));
}

#[test]
fn resolve_lexical_from_without_a_cwd_keeps_the_relative_form() {
    let unresolved = resolve_lexical_from(
        Path::new("relative.db"),
        Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no cwd")),
    );
    assert_eq!(unresolved, PathBuf::from("relative.db"));

    let dir = Scratch::new("lexical-from");
    let resolved = resolve_lexical_from(Path::new("relative.db"), Ok(dir.path().to_path_buf()));
    assert_eq!(
        resolved,
        std::fs::canonicalize(dir.path())
            .unwrap()
            .join("relative.db")
    );
}

/// A writer whose every write faults, for the mid-write refusal arm.
struct FaultyWriter;

impl Write for FaultyWriter {
    fn write(&mut self, _buf: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(std::io::ErrorKind::StorageFull, "full"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn write_new_file_is_create_new_and_write_faults_are_internal() {
    let dir = Scratch::new("write-new");
    let fresh = dir.path().join("fresh.kasirpkg");
    write_new_file(&fresh.to_string_lossy(), b"bytes").unwrap();
    // The race-free half refuses to truncate what appeared.
    let err = write_new_file(&fresh.to_string_lossy(), b"overwrite").unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("creating output file")),
        "{err:?}"
    );
    assert_eq!(std::fs::read(&fresh).unwrap(), b"bytes");
    // A missing parent is an Invalid create refusal, never a silent
    // create elsewhere.
    let orphan = dir.path().join("no-such-dir").join("x.kasirpkg");
    let err = write_new_file(&orphan.to_string_lossy(), b"x").unwrap_err();
    assert!(matches!(err, DataPathError::Invalid(_)), "{err:?}");
    assert!(!orphan.exists());

    let err = write_new_file_to("out.kasirpkg", FaultyWriter, b"package-bytes").unwrap_err();
    assert!(
        matches!(&err, DataPathError::Internal(m) if m.contains("writing output file")),
        "{err:?}"
    );
    let mut sink: Vec<u8> = Vec::new();
    write_new_file_to("out.kasirpkg", &mut sink, b"package-bytes").unwrap();
    assert_eq!(sink, b"package-bytes");
}

#[test]
fn human_size_unit_boundaries_and_the_gb_ceiling() {
    assert_eq!(human_size(0), "0.0 B");
    assert_eq!(human_size(1023), "1023.0 B");
    assert_eq!(human_size(1024), "1.0 KB");
    assert_eq!(human_size(1536), "1.5 KB");
    assert_eq!(human_size(1024 * 1024), "1.0 MB");
    assert_eq!(human_size(1024 * 1024 * 1024), "1.0 GB");
    assert_eq!(human_size(5 * 1024 * 1024 * 1024), "5.0 GB");
}

#[test]
fn resolve_export_types_wildcard_selection_and_refusals() {
    assert!(resolve_export_types(&[]).unwrap().is_none());
    assert!(
        resolve_export_types(&["all".to_string()])
            .unwrap()
            .is_none()
    );
    assert!(
        resolve_export_types(&["  ALL ".to_string()])
            .unwrap()
            .is_none()
    );
    // Canonical EXPORT_ARMS order, not the caller's spelling; duplicates
    // collapse.
    let arms = resolve_export_types(&["settings".to_string(), "Products, products".to_string()])
        .unwrap()
        .unwrap();
    assert_eq!(arms, ["products", "settings"]);
    assert_eq!(
        resolve_export_types(&["products, settings".to_string()])
            .unwrap()
            .unwrap(),
        ["products", "settings"]
    );
    assert_eq!(EXPORT_ARMS.len(), 6);

    for tokens in [
        vec!["bogus".to_string()],
        vec!["all".to_string(), "products".to_string()],
        vec!["products,".to_string()],
        vec![String::default()],
    ] {
        let err = resolve_export_types(&tokens).unwrap_err();
        assert!(
            matches!(&err, DataPathError::Invalid(m) if m.contains("unknown export type(s)")),
            "{tokens:?}: {err:?}"
        );
    }
    // The empty token is named, not blank.
    let err = resolve_export_types(&["products,".to_string()]).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("<empty>")),
        "{err:?}"
    );
}

#[test]
fn export_date_window_parses_bounds_and_refuses_bad_ones() {
    assert!(export_date_window(None, None).unwrap().is_none());
    let both = export_date_window(Some("2026-01-01"), Some("2026-01-31"))
        .unwrap()
        .unwrap();
    assert_eq!(both.from.unwrap().to_string(), "2026-01-01");
    assert_eq!(both.to.unwrap().to_string(), "2026-01-31");
    // A single day is a valid, non-empty window.
    assert!(
        export_date_window(Some("2026-01-15"), Some("2026-01-15"))
            .unwrap()
            .is_some()
    );
    let from_only = export_date_window(Some(" 2026-01-01 "), None)
        .unwrap()
        .unwrap();
    assert!(from_only.from.is_some() && from_only.to.is_none());
    let to_only = export_date_window(None, Some("2026-01-31"))
        .unwrap()
        .unwrap();
    assert!(to_only.from.is_none() && to_only.to.is_some());

    let err = export_date_window(Some("2026-13-01"), None).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("date_from must be a calendar date")),
        "{err:?}"
    );
    let err = export_date_window(None, Some("not-a-date")).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("date_to must be a calendar date")),
        "{err:?}"
    );
    let err = export_date_window(Some("2026-02-01"), Some("2026-01-01")).unwrap_err();
    assert!(
        matches!(&err, DataPathError::Invalid(m) if m.contains("export window is empty")),
        "{err:?}"
    );
}

#[test]
fn created_at_in_window_keeps_end_days_and_unreadable_rows() {
    let window = export_date_window(Some("2026-01-01"), Some("2026-01-31"))
        .unwrap()
        .unwrap();
    assert!(created_at_in_window("2026-01-01T00:00:00Z", &window));
    assert!(created_at_in_window("2026-01-31T23:59:59Z", &window));
    assert!(!created_at_in_window("2025-12-31T23:59:59Z", &window));
    assert!(!created_at_in_window("2026-02-01T00:00:00Z", &window));
    // A timestamp too short to carry a day is kept, never silently dropped.
    assert!(created_at_in_window("not-a-timestamp", &window));
    assert!(created_at_in_window("", &window));

    let unbounded = ExportDateWindow {
        from: None,
        to: None,
    };
    assert!(created_at_in_window("2026-01-01T00:00:00Z", &unbounded));
    assert!(created_at_in_window("", &unbounded));

    let start_only = export_date_window(Some("2026-01-01"), None)
        .unwrap()
        .unwrap();
    assert!(created_at_in_window("2030-06-01T00:00:00Z", &start_only));
    assert!(!created_at_in_window("2025-12-31T00:00:00Z", &start_only));
    let end_only = export_date_window(None, Some("2026-01-31"))
        .unwrap()
        .unwrap();
    assert!(created_at_in_window("2020-01-01T00:00:00Z", &end_only));
    assert!(!created_at_in_window("2026-02-01T00:00:00Z", &end_only));
}

#[test]
fn data_path_error_display_names_the_arm() {
    assert_eq!(
        DataPathError::Invalid("nope".to_string()).to_string(),
        "invalid request: nope"
    );
    assert_eq!(
        DataPathError::Internal("boom".to_string()).to_string(),
        "internal error: boom"
    );
}
