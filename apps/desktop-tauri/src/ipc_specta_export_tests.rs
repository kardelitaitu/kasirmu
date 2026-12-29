//! Sibling tests for the Specta bindings export.
//!
//! The transform is the guard that keeps generated bindings off the raw
//! Tauri invoke path, so each refusal arm is pinned here rather than left
//! to the codegen script to discover.

use super::*;

#[test]
fn a_raw_invoke_import_is_rewritten_to_logged_invoke() {
    let generated = "import { invoke } from \"@tauri-apps/api/core\";\n\
                     export const ping = () => invoke(\"ping\");\n";
    let routed = route_through_logged_invoke(generated).expect("the file is routeable");
    assert!(
        routed.contains("import { loggedInvoke as __TAURI_INVOKE }"),
        "{routed}"
    );
    assert!(
        !routed.contains("import { invoke }"),
        "the raw import is gone"
    );
    assert!(routed.contains("export const ping"), "the body survives");
    assert!(
        routed.starts_with("// @generated"),
        "the header is prepended"
    );
}

#[test]
fn a_file_without_an_invoke_import_is_refused() {
    // Written by hand or by a changed generator: routing nothing means the
    // caller would silently keep a raw-invoke import elsewhere.
    let err = route_through_logged_invoke("export const x = 1;\n").expect_err("refused");
    assert!(err.contains("no Tauri invoke import"), "{err}");
}

#[test]
fn a_second_raw_reference_to_the_core_module_is_refused() {
    let generated = "import { invoke } from \"@tauri-apps/api/core\";\n\
                     import { Channel } from \"@tauri-apps/api/core\";\n\
                     export const x = 1;\n";
    let err = route_through_logged_invoke(generated).expect_err("refused");
    assert!(err.contains("still reference raw Tauri invoke"), "{err}");
}

#[test]
fn a_type_only_import_from_the_core_module_is_allowed_through() {
    let generated = "import type { InvokeOptions } from \"@tauri-apps/api/core\";\n\
                     import { invoke } from \"@tauri-apps/api/core\";\n\
                     export const x = (o: InvokeOptions) => invoke(\"x\", o);\n";
    let routed = route_through_logged_invoke(generated).expect("types are not a leak");
    assert!(
        routed.contains("import type { InvokeOptions } from \"@tauri-apps/api/core\";"),
        "the type-only import is kept: {routed}"
    );
    assert!(routed.contains("import { loggedInvoke as __TAURI_INVOKE }"));
}

#[test]
fn export_bindings_writes_a_routed_file_and_refuses_a_bad_directory() {
    let dir = std::env::temp_dir().join("kasirmu-specta-export-test");
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("bindings.ts");

    export_bindings(&path).expect("the pilot export succeeds");
    let written = std::fs::read_to_string(&path).expect("the file is readable");
    assert!(
        written.contains("import { loggedInvoke as __TAURI_INVOKE }"),
        "the written file routes through loggedInvoke"
    );
    assert!(written.contains("// @generated"));

    // A missing parent directory is CREATED rather than refused: the export
    // is what provisions the generated tree on a fresh checkout.
    let nested = dir.join("no-such-dir").join("bindings.ts");
    export_bindings(&nested).expect("a missing parent is created");
    assert!(
        std::fs::read_to_string(&nested)
            .expect("the nested file is readable")
            .contains("import { loggedInvoke as __TAURI_INVOKE }")
    );

    let _ = std::fs::remove_file(&path);
}
