use super::*;
use std::path::PathBuf;

fn scratch(name: &str) -> (kasirmu_test_support::ScratchDir, PathBuf) {
    let guard = kasirmu_test_support::ScratchDir::new(name);
    let path = guard.path().to_path_buf();
    (guard, path)
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[cfg(unix)]
#[test]
fn harden_dir_and_file_repair_world_readable_modes() {
    use std::os::unix::fs::PermissionsExt;
    let (_g, dir) = scratch("fh-modes");
    let sub = dir.join("data");
    std::fs::create_dir_all(&sub).unwrap();
    let file = sub.join("kasir.db");
    std::fs::write(&file, b"secret").unwrap();
    std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
    harden_dir(&sub).unwrap();
    harden_file(&file).unwrap();
    assert_eq!(mode(&sub), 0o700);
    assert_eq!(mode(&file), 0o600);
}

#[cfg(unix)]
#[test]
fn harden_db_family_covers_sidecars_and_parent() {
    use std::os::unix::fs::PermissionsExt;
    let (_g, dir) = scratch("fh-family");
    let db = dir.join("kasir.db");
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let p = PathBuf::from(format!("{}{suffix}", db.display()));
        std::fs::write(&p, b"x").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    harden_db_family(&db).unwrap();
    assert_eq!(mode(&dir), 0o700);
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let p = PathBuf::from(format!("{}{suffix}", db.display()));
        assert_eq!(mode(&p), 0o600, "{suffix}");
    }
    // Missing sidecars are fine.
    let lonely = dir.join("lonely.db");
    std::fs::write(&lonely, b"x").unwrap();
    harden_db_family(&lonely).unwrap();
}

#[test]
fn secure_delete_removes_file_and_refuses_symlink() {
    let (_g, dir) = scratch("fh-delete");
    let file = dir.join("old.db");
    std::fs::write(&file, vec![7u8; 8192]).unwrap();
    secure_delete_file(&file).unwrap();
    assert!(!file.exists());
    secure_delete_file(&file).unwrap();
    #[cfg(unix)]
    {
        let target = dir.join("target.db");
        std::fs::write(&target, b"keep").unwrap();
        let link = dir.join("link.db");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        assert!(secure_delete_file(&link).is_err());
        assert_eq!(std::fs::read(&target).unwrap(), b"keep");
    }
}

#[test]
fn migrate_legacy_db_copies_verifies_and_removes_legacy() {
    let (_g, dir) = scratch("fh-migrate");
    let old_dir = dir.join("com.ozpos.app");
    let new_dir = dir.join("mu.kasir.app");
    std::fs::create_dir_all(&old_dir).unwrap();
    let old_db = old_dir.join("oz-pos.db");
    std::fs::write(&old_db, b"legacy-bytes").unwrap();
    std::fs::write(old_dir.join("oz-pos.db-wal"), b"wal").unwrap();
    std::fs::write(old_dir.join("oz-pos.db-shm"), b"shm").unwrap();
    std::fs::write(old_dir.join("oz-pos.db-journal"), b"journal").unwrap();
    let new_db = new_dir.join("kasir.db");
    assert!(migrate_legacy_db(&old_db, &new_db).unwrap());
    assert_eq!(std::fs::read(&new_db).unwrap(), b"legacy-bytes");
    assert!(!old_db.exists(), "legacy copy must not survive migration");
    assert!(!old_dir.join("oz-pos.db-wal").exists());
    assert!(
        !old_dir.join("oz-pos.db-shm").exists(),
        "legacy -shm sidecar must not survive migration"
    );
    assert!(
        !old_dir.join("oz-pos.db-journal").exists(),
        "legacy -journal sidecar must not survive migration"
    );
    #[cfg(unix)]
    {
        assert_eq!(mode(&new_dir), 0o700);
        assert_eq!(mode(&new_db), 0o600);
    }
    // Second run: new exists, legacy untouched.
    std::fs::write(&old_db, b"other").unwrap();
    assert!(!migrate_legacy_db(&old_db, &new_db).unwrap());
    assert_eq!(std::fs::read(&old_db).unwrap(), b"other");
    assert_eq!(std::fs::read(&new_db).unwrap(), b"legacy-bytes");
}

#[cfg(unix)]
#[test]
fn migrate_legacy_db_refuses_symlink_without_creating_destination() {
    let (_g, dir) = scratch("fh-migrate-symlink");
    let old_dir = dir.join("legacy");
    let new_dir = dir.join("new");
    std::fs::create_dir_all(&old_dir).unwrap();
    let target = dir.join("outside.db");
    std::fs::write(&target, b"outside").unwrap();
    let old_db = old_dir.join("oz-pos.db");
    std::os::unix::fs::symlink(&target, &old_db).unwrap();
    let new_db = new_dir.join("kasir.db");

    assert!(migrate_legacy_db(&old_db, &new_db).is_err());
    assert!(
        !new_db.exists(),
        "refused symlink must not leave a copied destination"
    );
    assert_eq!(std::fs::read(&target).unwrap(), b"outside");
    assert!(old_db.exists(), "refused symlink must remain untouched");
}

#[cfg(unix)]
#[test]
fn harden_db_family_refuses_symlink_without_chmodding_target() {
    use std::os::unix::fs::PermissionsExt;
    let (_g, dir) = scratch("fh-family-symlink");
    let target = dir.join("outside.db");
    std::fs::write(&target, b"keep").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o644)).unwrap();
    let link = dir.join("kasir.db");
    std::os::unix::fs::symlink(&target, &link).unwrap();

    let err = harden_db_family(&link).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(
        std::fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn secure_delete_refuses_a_directory_without_touching_it() {
    // The non-regular refusal is what stands between a planted path and
    // the overwrite loop: a directory (or FIFO/device) must be refused
    // up front with InvalidInput, never opened for writing.
    let (_g, dir) = scratch("fh-delete-dir");
    let sub = dir.join("not-a-file.db");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(sub.join("keep.txt"), b"keep").unwrap();
    let err = secure_delete_file(&sub).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::InvalidInput);
    assert_eq!(std::fs::read(sub.join("keep.txt")).unwrap(), b"keep");
}
