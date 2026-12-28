//! Refusal-path tests for the local API image directory resolution.

use super::*;
use std::path::PathBuf;

#[test]
fn local_api_image_dir_relative_cache_is_refused() {
    // A relative cache root would make the local API server serve
    // and write product images under the launch CWD instead of the
    // per-user app cache (containment escape).
    for dir in [".", "", "cache", "../cache"] {
        let err = resolve_local_api_image_dir::<&str>(Ok(PathBuf::from(dir)))
            .expect_err("relative app cache dir must be refused");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

#[test]
fn local_api_image_dir_resolution_failure_is_refused() {
    let err = resolve_local_api_image_dir::<&str>(Err("no cache dir"))
        .expect_err("a failed app_cache_dir() must be refused");
    assert!(
        err.contains("no cache dir"),
        "refusal must carry the resolution error, got: {err}"
    );
}

#[test]
fn local_api_image_dir_absolute_cache_joins_images() {
    let dir = std::env::temp_dir().join("kasirmu-local-api-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_local_api_image_dir::<&str>(Ok(dir.clone())),
        Ok(dir.join("images"))
    );
}
