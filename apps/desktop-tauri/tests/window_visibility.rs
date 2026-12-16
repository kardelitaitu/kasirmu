//! Window visibility lifecycle test — verifies the desktop client's
//! window-creation configuration that the show-after-restore pattern
//! in the setup phases depends on.
//!
//! The desktop app starts with `visible: false` in tauri.conf.json to
//! prevent an initial position flash while `window-state` restores the
//! previous position/size. After setup completes, the setup phase calls
//! `app.get_webview_window("main")?.show()`. This test verifies the
//! config contract that code relies on, and that the show call still
//! follows `app.manage(state)` so the restore can read managed state.

use std::fs;
use std::path::PathBuf;

/// The window label used in tauri.conf.json and the setup phases.
const MAIN_WINDOW_LABEL: &str = "main";

/// The show-after-restore marker this test looks for.
const SHOW_MARKER: &str = "get_webview_window(\"main\")";
/// The statement the show must follow, so window-state can read managed state.
const MANAGE_MARKER: &str = "app.manage(state)";

fn manifest_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn tauri_conf_main_window_starts_hidden() {
    let conf_path = manifest_dir().join("tauri.conf.json");
    let raw = fs::read_to_string(&conf_path)
        .unwrap_or_else(|e| panic!("failed to read {conf_path:?}: {e}"));

    let parsed: serde_json::Value =
        serde_json::from_str(&raw).expect("tauri.conf.json should be valid JSON");

    let windows = parsed["app"]["windows"]
        .as_array()
        .expect("app.windows should be an array");
    assert!(
        !windows.is_empty(),
        "should have at least one window defined"
    );

    let main_window = &windows[0];
    assert_eq!(
        main_window["label"].as_str(),
        Some(MAIN_WINDOW_LABEL),
        "main window label must be '{MAIN_WINDOW_LABEL}' — \
         the setup phase calls get_webview_window(\"{MAIN_WINDOW_LABEL}\")?.show()"
    );
    assert_eq!(
        main_window["visible"].as_bool(),
        Some(false),
        "main window must start with visible: false to prevent \
         initial position flash during window-state restore"
    );
}

/// The setup-phase file that performs the show-after-restore.
///
/// The 2026-12-10 SC-3 split moved this block out of `src/lib.rs` into
/// `src/app_setup.rs`. Naming either path would pin the test to one side of
/// that move, so the test asks the tree: walk `src/`, and read whichever
/// production file both shows the window and manages the state. Exactly one
/// such file is required — this is one ordered pair, not two separate facts.
fn setup_file_showing_main_window() -> PathBuf {
    let src_dir = manifest_dir().join("src");
    let mut files = Vec::new();
    collect_rs_files(&src_dir, &mut files);
    files.sort();

    let holders: Vec<PathBuf> = files
        .into_iter()
        .filter(|path| {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default();
            if name.ends_with("_tests.rs") || name == "tests.rs" {
                return false;
            }
            fs::read_to_string(path)
                .is_ok_and(|src| src.contains(SHOW_MARKER) && src.contains(MANAGE_MARKER))
        })
        .collect();

    match holders.as_slice() {
        [] => panic!(
            "no production file under {src_dir:?} both calls {SHOW_MARKER} and contains \
             {MANAGE_MARKER}: the show-after-restore pair was removed or split across files"
        ),
        [one] => one.clone(),
        many => panic!(
            "the show-after-restore pair appears in {} files ({many:?}): the ordering claim \
             below is only measurable when both statements live in one file",
            many.len()
        ),
    }
}

/// Every `.rs` under `dir`, recursively.
fn collect_rs_files(dir: &std::path::Path, out: &mut Vec<PathBuf>) {
    let entries = fs::read_dir(dir).unwrap_or_else(|e| {
        panic!("cannot read {dir:?} ({e}): the shell layout moved, so this test would otherwise pass while asserting nothing")
    });
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

#[test]
fn setup_shows_main_window_after_state_is_managed() {
    // The pattern is: app.manage(state) ... app.get_webview_window("main")?.show()
    // This guards against accidental removal or reordering during refactoring.
    let setup_path = setup_file_showing_main_window();
    let src = fs::read_to_string(&setup_path)
        .unwrap_or_else(|e| panic!("failed to read {setup_path:?}: {e}"));

    // The .show() call must appear AFTER app.manage(state) so window-state
    // can restore position/size before the window becomes visible.
    let manage_pos = src
        .find(MANAGE_MARKER)
        .expect("the setup phase must contain app.manage(state)");
    let show_pos = src
        .find(SHOW_MARKER)
        .expect("the setup phase must call get_webview_window(\"main\")");

    assert!(
        show_pos > manage_pos,
        "{SHOW_MARKER}.show() must be called after {MANAGE_MARKER} — \
         window-state needs managed state for position/size restore before show"
    );
}
