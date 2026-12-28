//! Desktop branding command tests: the app-data resolution seam
//! for the scoped logo door.

use super::*;

/// A non-absolute app data dir must refuse the scoped logo write:
/// the bridge validator canonicalises both sides, so `.` or a
/// relative dir would resolve under the launch CWD and containment
/// would widen to that subtree instead of app-private storage.
#[test]
fn logo_app_data_refuses_a_non_absolute_dir() {
    for dir in ["", ".", "data", "../data"] {
        let err = logo_app_data(Some(Ok(PathBuf::from(dir))))
            .expect("a resolved dir stays present")
            .expect_err("a non-absolute app data dir must refuse");
        assert!(
            err.contains("not absolute"),
            "refusal for {dir:?} must name the cause, got: {err}"
        );
    }
}

/// The accepted shapes stay accepted: an absolute dir is kept, a
/// failed resolution keeps its verbatim cause for the bridge to
/// prefix, and no handle stays absent so the bridge fail-closed
/// refusal (and the empty-path clear) still governs.
#[test]
fn logo_app_data_keeps_absolute_error_and_absent() {
    let dir = std::env::temp_dir().join("kasirmu-branding-app-data");
    assert!(dir.is_absolute());
    assert_eq!(logo_app_data(Some(Ok(dir.clone()))), Some(Ok(dir)));
    assert_eq!(
        logo_app_data(Some(Err("no dir".to_string()))),
        Some(Err("no dir".to_string()))
    );
    assert_eq!(logo_app_data(None), None);
}
