use super::*;
use std::path::PathBuf;

#[test]
fn image_push_cache_dir_resolution_failure_skips_scheduler() {
    // A failed app_cache_dir() must disable image push, never fall back
    // to "." — that reads queued images relative to the launch CWD
    // (possibly the install dir), silently never finding them.
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Err("no cache dir")),
        None
    );
}

#[test]
fn image_push_cache_dir_relative_path_skips_scheduler() {
    for dir in [".", "", "images"] {
        assert_eq!(
            resolve_image_push_cache_dir::<&str>(Ok(PathBuf::from(dir))),
            None,
            "relative cache dir {dir:?} must not start image push"
        );
    }
}

#[test]
fn image_push_cache_dir_absolute_path_starts_scheduler() {
    let dir = std::env::temp_dir().join("kasirmu-image-push-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Ok(dir.clone())),
        Some(dir)
    );
}
