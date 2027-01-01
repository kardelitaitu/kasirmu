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

#[test]
fn a_refused_routing_never_touches_the_existing_bindings_file() {
    // The export's contract is "refusing to write a file that still
    // references raw Tauri invoke". If the generator's shape changes
    // and routing refuses, the previous bindings at the destination
    // must survive byte-for-byte: replacing them with the raw
    // generated file and then reporting failure would leave raw
    // invoke in the tree for the next build to pick up.
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-specta-refusal-test-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("bindings.ts");
    std::fs::write(&path, "previous good bindings\n").expect("seed previous bindings");

    let err = publish_routed("export const x = 1;\n", &path).expect_err("routing refuses");

    assert!(err.contains("no Tauri invoke import"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).expect("the previous file is still there"),
        "previous good bindings\n",
        "a refused routing must not clobber the existing bindings"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
