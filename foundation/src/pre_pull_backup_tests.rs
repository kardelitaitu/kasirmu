//! Tests for the pre-pull backup family moved from kasirmu-bridge.
//!
//! These pin naming, recognition, retention and disposal against a
//! temp directory; the bridge sync tests pin that the pull path
//! disposes of its backup through these helpers.

use super::*;

use std::sync::atomic::{AtomicUsize, Ordering};

/// A unique scratch directory under the system temp dir, removed on drop.
struct Scratch(PathBuf);

impl Scratch {
    fn new(label: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "foundation-pre-pull-{label}-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn touch(&self, name: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, b"backup").unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // A test may have made the directory read-only to stick a file.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn backup_is_named_after_the_store_it_clones() {
    let store = Path::new("/data/store-7.sqlite");
    assert_eq!(
        pre_pull_backup_path(store, "20260908121212"),
        PathBuf::from("/data/store-7.sync-pull-20260908121212.backup.db")
    );
    assert!(is_pre_pull_backup(
        store,
        &pre_pull_backup_path(store, "20260101000000")
    ));
    // Not its own live file, and not another store's family.
    assert!(!is_pre_pull_backup(store, store));
    let other = Path::new("/data/store-8.sqlite");
    assert!(!is_pre_pull_backup(
        store,
        &pre_pull_backup_path(other, "20260101000000")
    ));
    assert!(is_pre_pull_backup(
        other,
        &pre_pull_backup_path(other, "20260101000000")
    ));
}

#[test]
fn name_recognition_matches_the_exact_timestamp_width() {
    assert!(matches_pre_pull_backup_name(
        "store-7",
        "store-7.sync-pull-20260101000000.backup.db"
    ));
    for name in [
        "store-7.sync-pull-2026010100000.backup.db", // 13 digits
        "store-7.sync-pull-202601010000000.backup.db", // 15 digits
        "store-7.sync-pull-2026010100000a.backup.db", // non-digit
        "store-7.sync-pull-20260101000000.backup",   // wrong suffix
        "store-8.sync-pull-20260101000000.backup.db", // wrong stem
        "store-7.backup.db",                         // no infix
    ] {
        assert!(!matches_pre_pull_backup_name("store-7", name), "{name}");
    }
    // A stem that itself contains the infix cannot widen the family.
    let tricky = Path::new("/data/sync-pull-store.sqlite");
    assert!(is_pre_pull_backup(
        tricky,
        &pre_pull_backup_path(tricky, "20260101000000")
    ));
    assert!(!is_pre_pull_backup(
        Path::new("/data/store.sqlite"),
        &pre_pull_backup_path(tricky, "20260101000000")
    ));
    // Ghost scopes: no stem, no file name.
    assert!(!is_pre_pull_backup(Path::new("/"), Path::new("/x.db")));
    assert!(!is_pre_pull_backup(
        Path::new("/data/store.db"),
        Path::new("/")
    ));
}

#[test]
fn prune_keeps_the_newest_and_never_touches_other_files() {
    let dir = Scratch::new("prune");
    let store = dir.path().join("store.db");
    let old = dir.touch("store.sync-pull-20260101000000.backup.db");
    let mid = dir.touch("store.sync-pull-20260102000000.backup.db");
    let new = dir.touch("store.sync-pull-20260103000000.backup.db");
    let bystander = dir.touch("store.backup.db");
    let other_store = dir.touch("other.sync-pull-20260104000000.backup.db");
    // A directory squatting a backup name must not consume the budget.
    let squatter = dir.path().join("store.sync-pull-20260105000000.backup.db");
    std::fs::create_dir(&squatter).unwrap();

    let removed = prune_pre_pull_backups(&store, 1, None);
    assert_eq!(removed.len(), 2);
    assert!(!old.exists() && !mid.exists() && new.exists());
    assert!(bystander.exists() && other_store.exists() && squatter.exists());

    // Budget zero removes the rest of the family.
    let removed = prune_pre_pull_backups(&store, 0, None);
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0], new);
    assert!(!new.exists() && other_store.exists());
}

#[test]
fn prune_protects_the_retained_copy_within_the_budget() {
    let dir = Scratch::new("prune-protect");
    let store = dir.path().join("store.db");
    let current = dir.touch("store.sync-pull-20260101000000.backup.db");
    let skewed = dir.touch("store.sync-pull-20260109000000.backup.db");
    // The protected copy is the single survivor even though a
    // later-timestamped sibling exists.
    let removed = prune_pre_pull_backups(&store, 1, Some(&current));
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0], skewed);
    assert!(current.exists() && !skewed.exists());

    // A protected path that is not on disk reserves no budget.
    let ghost = dir.path().join("store.sync-pull-20260110000000.backup.db");
    let removed = prune_pre_pull_backups(&store, 1, Some(&ghost));
    assert!(removed.is_empty() && current.exists());
}

#[test]
fn prune_of_a_missing_or_unreadable_parent_is_empty() {
    assert_eq!(
        prune_pre_pull_backups(Path::new("/"), 0, None),
        [] as [PathBuf; 0]
    );
    let dir = Scratch::new("prune-missing");
    let nowhere = dir.path().join("no-such-dir").join("store.db");
    assert_eq!(
        prune_pre_pull_backups(&nowhere, 1, None),
        [] as [PathBuf; 0]
    );
    // A parent that is a file cannot be listed either.
    let file_parent = dir.touch("not-a-dir").join("store.db");
    assert_eq!(
        prune_pre_pull_backups(&file_parent, 1, None),
        [] as [PathBuf; 0]
    );
}

#[test]
fn successful_pull_removes_its_backup_and_sweeps_the_legacy_family() {
    let dir = Scratch::new("dispose-ok");
    let main_db = dir.path().join("main.db");
    let store = dir.path().join("store.db");
    let backup = dir.touch("store.sync-pull-20260101000000.backup.db");
    let stale = dir.touch("store.sync-pull-20251201000000.backup.db");
    let legacy = dir.touch("main.sync-pull-20260101000000.backup.db");
    let legacy_older = dir.touch("main.sync-pull-20251201000000.backup.db");

    dispose_pre_pull_backup(&main_db, &store, &backup, true);
    assert!(!backup.exists(), "own copy removed after a successful pull");
    assert!(stale.exists(), "the newest orphan is the one kept copy");
    assert!(
        !legacy.exists() && !legacy_older.exists(),
        "legacy family swept outright"
    );
}

#[test]
fn failed_pull_retains_its_backup_as_the_single_survivor() {
    let dir = Scratch::new("dispose-fail");
    let main_db = dir.path().join("main.db");
    let store = dir.path().join("store.db");
    let backup = dir.touch("store.sync-pull-20260101000000.backup.db");
    let skewed = dir.touch("store.sync-pull-20260109000000.backup.db");
    let legacy = dir.touch("main.sync-pull-20260101000000.backup.db");

    dispose_pre_pull_backup(&main_db, &store, &backup, false);
    assert!(backup.exists(), "recovery point retained");
    assert!(!skewed.exists(), "older siblings rotated away");
    assert!(!legacy.exists(), "legacy family still swept");
}

#[test]
fn dispose_with_coinciding_stems_never_eats_the_live_family() {
    let dir = Scratch::new("dispose-same-stem");
    let db = dir.path().join("store.db");
    let backup = dir.touch("store.sync-pull-20260101000000.backup.db");
    // Main and store are the same file: the legacy sweep is skipped,
    // so the retained copy survives a failed pull.
    dispose_pre_pull_backup(&db, &db, &backup, false);
    assert!(backup.exists());
    dispose_pre_pull_backup(&db, &db, &backup, true);
    assert!(!backup.exists());
}

#[test]
fn dispose_of_a_missing_backup_is_not_an_error() {
    let dir = Scratch::new("dispose-missing");
    let main_db = dir.path().join("main.db");
    let store = dir.path().join("store.db");
    let gone = pre_pull_backup_path(&store, "20260101000000");
    dispose_pre_pull_backup(&main_db, &store, &gone, true);
    dispose_pre_pull_backup(&main_db, &store, &gone, false);
    let nowhere = Path::new("/no-such-dir/store.db");
    dispose_pre_pull_backup(
        nowhere,
        nowhere,
        &pre_pull_backup_path(nowhere, "20260101000000"),
        true,
    );
}

#[cfg(unix)]
#[test]
fn a_stuck_backup_warns_instead_of_failing_the_pull() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Scratch::new("dispose-stuck");
    let main_db = dir.path().join("main.db");
    let store = dir.path().join("store.db");
    let backup = dir.touch("store.sync-pull-20260101000000.backup.db");
    let stale = dir.touch("store.sync-pull-20251201000000.backup.db");
    // Read-only directory: unlink refuses, both in dispose's own
    // removal and in rotation. Neither is fatal.
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o555)).unwrap();
    dispose_pre_pull_backup(&main_db, &store, &backup, true);
    assert!(backup.exists() && stale.exists());
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
}
