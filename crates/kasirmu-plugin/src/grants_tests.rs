use super::*;

use crate::manager::PluginManager;
use crate::signature::SigningPolicy;

/// Write a plugin directory containing one plugin with the given declared
/// permissions, plus an optional grants file body. Mirrors the fixture helper
/// used by `manager_tests.rs` / `loader_tests.rs`.
fn plugin_dir(declared: &[&str], grants_json: Option<&str>) -> tempfile::TempDir {
    let dir = kasirmu_test_support::tempdir();
    let plugin = dir.path().join("p");
    std::fs::create_dir_all(&plugin).unwrap();
    std::fs::write(
        plugin.join("plugin.toml"),
        format!(
            "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"a.lua\"]\n\n[permissions]\nrequired_permissions = [{}]\n",
            declared
                .iter()
                .map(|p| format!("\"{p}\""))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    )
    .unwrap();
    std::fs::write(plugin.join("a.lua"), "return true\n").unwrap();
    if let Some(json) = grants_json {
        std::fs::write(dir.path().join(GRANTS_FILE_NAME), json).unwrap();
    }
    dir
}

// ── load() ──────────────────────────────────────────────────────────

#[test]
fn absent_grants_file_is_empty_not_an_error() {
    let dir = kasirmu_test_support::tempdir();
    let grants = load(dir.path()).unwrap();
    assert!(grants.is_empty());
    assert_eq!(grants.granted_for("anything"), []);
}

#[test]
fn parses_a_well_formed_grants_file() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":1,"grants":{"p":["cart:read","log:write"]}}"#,
    )
    .unwrap();

    let grants = load(dir.path()).unwrap();
    assert!(!grants.is_empty());
    assert_eq!(
        grants.granted_for("p"),
        &[Permission::CartRead, Permission::LogWrite]
    );
    assert_eq!(grants.granted_for("other"), []);
}

#[test]
fn malformed_json_is_an_error_naming_the_file() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(dir.path().join(GRANTS_FILE_NAME), "{ not json").unwrap();

    let err = load(dir.path()).unwrap_err().to_string();
    assert!(
        err.contains(GRANTS_FILE_NAME),
        "the error must name the file, got: {err}"
    );
}

#[test]
fn unknown_permission_in_a_grant_is_rejected_by_name() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":1,"grants":{"p":["cart:read","cart:DELETE"]}}"#,
    )
    .unwrap();

    let err = load(dir.path()).unwrap_err().to_string();
    assert!(
        err.contains("cart:DELETE"),
        "the error must name the offending value, got: {err}"
    );
    // The remedy lists the legal set, so the operator does not have to guess.
    assert!(
        err.contains("cart:read"),
        "the error must list known permissions, got: {err}"
    );
}

#[test]
fn unknown_top_level_field_is_rejected_rather_than_ignored() {
    // A typo in the KEY ("grant" for "grants") must not read as "no approvals"
    // — that would silently disable the gate on every plugin at once.
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":1,"grant":{"p":["cart:read"]}}"#,
    )
    .unwrap();

    assert!(load(dir.path()).is_err(), "a typo'd key must fail closed");
}

#[test]
fn duplicate_keys_are_rejected_rather_than_last_wins() {
    // Twin of the kasirpkg manifest.json duplicate-key refusal: a
    // grants file repeating a plugin id would arm the LAST list
    // (here cart:write) while a reviewer reading the first entry
    // sees only cart:read approved. Ambiguous approval must fail
    // closed, including the unicode-escaped spelling of the same id
    // and a repeated top-level key.
    for (label, body) in [
        (
            "duplicate plugin id",
            r#"{"schema_version":1,"grants":{"p":["cart:read"],"p":["cart:write"]}}"#,
        ),
        (
            "escaped duplicate plugin id",
            r#"{"schema_version":1,"grants":{"p":["cart:read"],"\u0070":["cart:write"]}}"#,
        ),
        (
            "duplicate top-level grants",
            r#"{"schema_version":1,"grants":{},"grants":{"p":["cart:write"]}}"#,
        ),
    ] {
        let dir = kasirmu_test_support::tempdir();
        std::fs::write(dir.path().join(GRANTS_FILE_NAME), body).unwrap();

        let err = load(dir.path())
            .expect_err("duplicate grants key must refuse")
            .to_string();
        assert!(
            err.contains("duplicate") && err.contains(GRANTS_FILE_NAME),
            "{label}: refusal must name the duplicate key and file, got: {err}"
        );
    }
}

#[test]
fn wrong_schema_version_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":99,"grants":{"p":["cart:read"]}}"#,
    )
    .unwrap();

    let err = load(dir.path()).unwrap_err().to_string();
    assert!(
        err.contains("99"),
        "the error must name the version it found, got: {err}"
    );
}

// ── ungranted() — the decision function ─────────────────────────────

#[test]
fn ungranted_is_order_independent() {
    assert_eq!(
        ungranted(
            &[Permission::CartWrite, Permission::CartRead],
            &[Permission::CartRead, Permission::CartWrite],
        ),
        []
    );
    assert_eq!(
        ungranted(
            &[Permission::CartRead, Permission::CartWrite],
            &[Permission::CartWrite, Permission::CartRead],
        ),
        []
    );
}

#[test]
fn ungranted_reports_exactly_the_difference() {
    let missing = ungranted(
        &[
            Permission::CartRead,
            Permission::CartWrite,
            Permission::LogWrite,
        ],
        &[Permission::CartRead],
    );
    assert_eq!(missing, vec![Permission::CartWrite, Permission::LogWrite]);
}

#[test]
fn a_superset_grant_still_leaves_the_omitted_one_ungranted() {
    // Guards against comparing counts instead of sets: granting MORE than
    // declared must not excuse a declared permission that was left out.
    let missing = ungranted(&[Permission::CartRead], &[Permission::LogWrite]);
    assert_eq!(missing, vec![Permission::CartRead]);
}

// ── the manager gate (the security-critical assertions) ─────────────

#[test]
fn a_fully_granted_plugin_loads() {
    let dir = plugin_dir(
        &["cart:read", "cart:write"],
        Some(r#"{"schema_version":1,"grants":{"p":["cart:read","cart:write"]}}"#),
    );
    assert!(
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .is_ok(),
        "a fully granted plugin must load"
    );
}

#[test]
fn an_ungranted_permission_refuses_the_plugin_and_names_both() {
    let dir = plugin_dir(
        &["cart:read", "cart:write"],
        Some(r#"{"schema_version":1,"grants":{"p":["cart:read"]}}"#),
    );

    let err =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .expect_err("a plugin with an ungranted permission must be refused")
            .to_string();

    assert!(
        err.contains("'p'"),
        "the refusal must name the plugin, got: {err}"
    );
    assert!(
        err.contains("cart:write"),
        "the refusal must name the missing permission, got: {err}"
    );
    // It must point at the file to edit, and show the shape.
    assert!(
        err.contains(GRANTS_FILE_NAME),
        "the refusal must name the grants file, got: {err}"
    );
    assert!(
        err.contains("schema_version"),
        "the refusal must show the JSON shape, got: {err}"
    );
    // The granted permission must NOT be reported as missing.
    assert!(
        !err.contains("cart:read"),
        "only the ungranted permission should appear, got: {err}"
    );
}

#[test]
fn a_plugin_with_no_grant_at_all_is_refused() {
    // The fail-closed default: installing this change must not silently arm
    // every already-present plugin.
    let dir = plugin_dir(&["cart:write"], None);

    let err =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .expect_err("a plugin with no recorded grant must be refused")
            .to_string();
    assert!(err.contains("cart:write"), "got: {err}");
}

#[test]
fn the_shipped_example_plugin_is_granted_and_loads() {
    // The in-repo example ships with its own grants file so that copying the
    // directory wholesale still yields a loadable plugin. If a permission is
    // added to the example manifest without updating its grants file, this
    // fails — which is the point.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let example = root.join("scripts/examples/example-discount");
    assert!(
        example.join(GRANTS_FILE_NAME).exists(),
        "the shipped example expects a grants file at {}",
        example.join(GRANTS_FILE_NAME).display()
    );

    // Build a plugins dir whose single entry is the example, and load it.
    let dir = kasirmu_test_support::tempdir();
    let plugin = dir.path().join("example-discount");
    std::fs::create_dir_all(&plugin).unwrap();
    for entry in std::fs::read_dir(&example).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), plugin.join(entry.file_name())).unwrap();
    }
    std::fs::copy(
        example.join(GRANTS_FILE_NAME),
        dir.path().join(GRANTS_FILE_NAME),
    )
    .unwrap();

    // The shipped example is unsigned (it is a development fixture, not a
    // bundled/signed plugin), so it loads under explicit dev mode (G8.1).
    assert!(
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .is_ok(),
        "the shipped example must load with its own grants file"
    );
}

#[test]
fn grants_file_that_is_a_directory_refuses() {
    // Present but unreadable must not read as "no grants": the error names
    // the file so the operator can fix it.
    let dir = kasirmu_test_support::tempdir();
    std::fs::create_dir_all(dir.path().join(GRANTS_FILE_NAME)).unwrap();
    let err = load(dir.path()).unwrap_err().to_string();
    assert!(err.contains("cannot read plugin grants file"), "got: {err}");
}

/// Parser bound: plugin-grants.json is read with a 256 KiB cap.
#[test]
fn oversize_grants_file_is_refused() {
    let dir = kasirmu_test_support::tempdir();
    let mut body = String::from("{ \"schema_version\": 1, \"grants\": {} }");
    body.push_str(&" ".repeat(300 * 1024));
    std::fs::write(dir.path().join(GRANTS_FILE_NAME), body).unwrap();
    let err = load(dir.path())
        .expect_err("oversize grants must refuse")
        .to_string();
    assert!(err.contains("exceeds the maximum"), "got: {err}");
}

/// Parser bounds: the grants file may name at most 1024 plugins. The
/// boundary itself is legitimate; one past it refuses naming the count,
/// so a bloated/hostile grants file cannot grow the in-memory grant map
/// without bound.
#[test]
fn grants_plugin_count_cap_boundary() {
    let write_grants = |count: usize| {
        let dir = kasirmu_test_support::tempdir();
        let entries: Vec<String> = (0..count)
            .map(|i| format!("\"plugin-{i}\":[\"cart:read\"]"))
            .collect();
        std::fs::write(
            dir.path().join(GRANTS_FILE_NAME),
            format!(
                "{{\"schema_version\":1,\"grants\":{{{}}}}}",
                entries.join(",")
            ),
        )
        .unwrap();
        dir
    };

    let at_cap = write_grants(1024);
    assert!(
        load(at_cap.path()).is_ok(),
        "exactly 1024 granted plugins must load"
    );

    let over_cap = write_grants(1025);
    let err = load(over_cap.path())
        .expect_err("1025 granted plugins must refuse")
        .to_string();
    assert!(
        err.contains("1025"),
        "error must name the count, got: {err}"
    );
    assert!(
        err.contains("maximum of 1024"),
        "error must name the cap, got: {err}"
    );
}

/// Parser bounds: one plugin may be granted at most 64 permission
/// entries. The boundary itself is legitimate; one past it refuses
/// naming the plugin and the count.
#[test]
fn grants_per_plugin_permission_cap_boundary() {
    let write_grants = |count: usize| {
        let dir = kasirmu_test_support::tempdir();
        let names: Vec<&str> = vec!["\"cart:read\""; count];
        std::fs::write(
            dir.path().join(GRANTS_FILE_NAME),
            format!(
                "{{\"schema_version\":1,\"grants\":{{\"p\":[{}]}}}}",
                names.join(",")
            ),
        )
        .unwrap();
        dir
    };

    let at_cap = write_grants(64);
    assert!(
        load(at_cap.path()).is_ok(),
        "exactly 64 granted permission entries must load"
    );

    let over_cap = write_grants(65);
    let err = load(over_cap.path())
        .expect_err("65 granted permission entries must refuse")
        .to_string();
    assert!(
        err.contains("\"p\""),
        "error must name the plugin, got: {err}"
    );
    assert!(err.contains("65"), "error must name the count, got: {err}");
    assert!(
        err.contains("maximum of 64"),
        "error must name the cap, got: {err}"
    );
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-30) ──────────

/// An unknown top-level field ALONGSIDE the valid fields must refuse:
/// the typo'd-key test above is also caught by the missing `grants`
/// field, so it cannot prove `deny_unknown_fields` on its own. A
/// grants file carrying an extra key is a document this build does
/// not fully understand, and the approval store must fail closed
/// rather than arm the subset it recognises.
#[test]
fn unknown_extra_top_level_field_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":1,"grants":{"p":["cart:read"]},"extra":true}"#,
    )
    .unwrap();

    let err = load(dir.path()).expect_err("extra top-level field must refuse");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// A grants entry that is a dangling symlink is a broken approval
/// store, not an absent one: reading it as "no grants recorded"
/// refuses every declared plugin with a misleading not-granted
/// diagnosis instead of naming the unreadable file the operator
/// must fix.
#[cfg(unix)]
#[test]
fn dangling_symlink_grants_file_is_an_error_not_empty_grants() {
    let dir = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(
        dir.path().join("no-such-grants.json"),
        dir.path().join(GRANTS_FILE_NAME),
    )
    .unwrap();
    let err =
        load(dir.path()).expect_err("a dangling grants symlink must refuse, not read as empty");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// A schema version BELOW the supported one refuses too, not only a
/// future one: version 0 names no format this build ever defined, so
/// reading it as the current shape would arm approvals from a file
/// whose meaning was never agreed (mutation pin: `!=` weakened to
/// `>` passed the whole suite, which only tested version 99).
#[test]
fn schema_version_below_supported_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(
        dir.path().join(GRANTS_FILE_NAME),
        r#"{"schema_version":0,"grants":{"p":["cart:read"]}}"#,
    )
    .unwrap();

    let err = load(dir.path()).expect_err("schema_version 0 must refuse, not load as current");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

#[test]
fn grants_value_that_is_not_an_object_is_refused() {
    // `grants` as a list or scalar is not "no approvals" — it is a
    // malformed approval store and must fail closed naming the file.
    for body in [
        r#"{"schema_version":1,"grants":[]}"#,
        r#"{"schema_version":1,"grants":"cart:read"}"#,
        r#"{"schema_version":1,"grants":42}"#,
    ] {
        let dir = kasirmu_test_support::tempdir();
        std::fs::write(dir.path().join(GRANTS_FILE_NAME), body).unwrap();
        let err = load(dir.path())
            .expect_err("non-object grants must refuse")
            .to_string();
        assert!(
            err.contains(GRANTS_FILE_NAME),
            "refusal must name the file, got: {err}"
        );
    }
}

#[test]
fn non_utf8_grants_file_is_refused_not_read_as_empty() {
    // Invalid UTF-8 in the approval store is a broken store, never an
    // absent one: it must refuse rather than load as no grants.
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(dir.path().join(GRANTS_FILE_NAME), [0xff, 0xfe, b'{']).unwrap();
    let err = load(dir.path())
        .expect_err("non-UTF-8 grants must refuse")
        .to_string();
    assert!(
        err.contains("UTF-8"),
        "refusal must name the encoding problem, got: {err}"
    );
}
