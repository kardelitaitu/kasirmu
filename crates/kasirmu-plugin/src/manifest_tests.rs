use super::*;

#[test]
fn load_valid_manifest() {
    let toml = r#"
[plugin]
name = "test-plugin"
version = "1.0.0"
description = "A test plugin"

[capabilities]
scripts = ["test.lua"]

[permissions]
allow_network = false
allow_filesystem = false
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert_eq!(manifest.plugin.name, "test-plugin");
    assert_eq!(manifest.capabilities.scripts, vec!["test.lua"]);
    assert!(!manifest.permissions.allow_network);
}

#[test]
fn load_invalid_manifest_fails() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, "not: valid: toml").unwrap();
    assert!(PluginManifest::load(&path).is_err());
}

// ── Deserialization edge cases ───────────────────────────────────

#[test]
fn minimal_manifest_only_name_and_version() {
    let toml = "[plugin]\nname = \"minimal\"\nversion = \"0.1.0\"\n";
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert_eq!(manifest.plugin.name, "minimal");
    assert_eq!(manifest.plugin.version, "0.1.0");
    assert!(manifest.plugin.description.is_none());
    assert!(manifest.plugin.author.is_none());
    assert!(manifest.plugin.license.is_none());
    assert_eq!(
        manifest.capabilities.scripts,
        [] as [std::string::String; 0]
    );
    assert_eq!(
        manifest.capabilities.drivers,
        [] as [std::string::String; 0]
    );
    assert_eq!(manifest.capabilities.hooks, [] as [std::string::String; 0]);
    assert!(!manifest.permissions.allow_network);
    assert!(!manifest.permissions.allow_filesystem);
    assert!(!manifest.permissions.allow_http);
}

#[test]
fn manifest_with_all_optional_fields() {
    let toml = r#"
[plugin]
name = "full"
version = "2.0.0"
description = "Fully featured plugin"
author = "Alice"
license = "MIT"

[capabilities]
scripts = ["a.lua", "b.lua"]
hooks = ["on_sale", "on_refund"]

[permissions]
allow_network = false
allow_filesystem = false
allow_http = false
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert_eq!(manifest.plugin.name, "full");
    assert_eq!(manifest.plugin.version, "2.0.0");
    assert_eq!(
        manifest.plugin.description.as_deref(),
        Some("Fully featured plugin")
    );
    assert_eq!(manifest.plugin.author.as_deref(), Some("Alice"));
    assert_eq!(manifest.plugin.license.as_deref(), Some("MIT"));
    assert_eq!(manifest.capabilities.scripts.len(), 2);
    assert!(manifest.capabilities.drivers.is_empty());
    assert_eq!(manifest.capabilities.hooks.len(), 2);
    assert!(!manifest.permissions.allow_network);
    assert!(!manifest.permissions.allow_filesystem);
    assert!(!manifest.permissions.allow_http);
}

// ── C2: unsupported capability flags fail closed ───────────────────

/// Load a manifest that declares `flag = true` beside a valid permission set.
fn load_with_capability_flag(flag: &str) -> Result<PluginManifest, PluginError> {
    let toml = format!(
        "[plugin]\nname = \"capped\"\nversion = \"1.0.0\"\n\n[permissions]\n{flag} = true\nrequired_permissions = [\"cart:read\"]\n",
    );
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    PluginManifest::load(&path)
}

/// The host implements no network, filesystem or HTTP access for plugins, so a
/// manifest declaring one must be rejected rather than loaded with the flag
/// silently ignored: a parsed-and-unenforced knob implies protection that does
/// not exist, which is worse than having no knob at all.
#[test]
fn unsupported_capability_flags_fail_closed() {
    for flag in ["allow_network", "allow_filesystem", "allow_http"] {
        let err = load_with_capability_flag(flag)
            .expect_err("a declared but unenforced capability must not load");
        let msg = err.to_string();
        assert!(
            msg.contains(flag),
            "must name the offending flag {flag}: {msg}"
        );
        assert!(
            msg.contains("unsupported capability flag"),
            "must say the capabilities are unsupported: {msg}"
        );
        assert!(
            msg.contains("network, filesystem or HTTP"),
            "must say what is not implemented: {msg}"
        );
    }
}

/// Declaring a flag explicitly `false` states the plugin needs nothing beyond the
/// sandbox, so it stays valid — only `true` claims a capability the host cannot
/// grant.
#[test]
fn explicitly_false_capability_flags_are_accepted() {
    let toml = r#"
[plugin]
name = "honest"
version = "1.0.0"

[permissions]
allow_network = false
allow_filesystem = false
allow_http = false
required_permissions = ["cart:read"]
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    PluginManifest::load(&path).expect("explicit false must not fail the manifest");
}

/// Native drivers are declared in the manifest schema but nothing in
/// the host loads them, and the signature digest does not cover the
/// declaration -- so a signed plugin could gain a `drivers` entry after
/// signing without invalidating its signature, and an operator reading
/// the manifest would believe native code runs when none does. Like the
/// unsupported `allow_*` flags, a non-empty declaration must refuse
/// loudly instead of being silently ignored; an explicit empty list
/// declares nothing and stays valid.
#[test]
fn declared_native_drivers_fail_closed() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(
        &path,
        "[plugin]\nname = \"driverful\"\nversion = \"1.0.0\"\n\n[capabilities]\ndrivers = [\"printer.so\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n",
    )
    .unwrap();
    let err = PluginManifest::load(&path)
        .expect_err("a declared but unimplemented native driver must not load");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
    assert!(
        err.to_string().contains("drivers"),
        "refusal must name the drivers declaration: {err}"
    );

    std::fs::write(
        &path,
        "[plugin]\nname = \"driverless\"\nversion = \"1.0.0\"\n\n[capabilities]\ndrivers = []\n",
    )
    .unwrap();
    PluginManifest::load(&path).expect("explicit empty drivers list must load");
}

#[test]
fn manifest_capabilities_default_to_empty() {
    let toml = "[plugin]\nname = \"no-caps\"\nversion = \"1.0.0\"\n";
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert_eq!(
        manifest.capabilities.scripts,
        [] as [std::string::String; 0]
    );
    assert_eq!(
        manifest.capabilities.drivers,
        [] as [std::string::String; 0]
    );
    assert_eq!(manifest.capabilities.hooks, [] as [std::string::String; 0]);
}

#[test]
fn manifest_permissions_default_to_false() {
    let toml = "[plugin]\nname = \"safe\"\nversion = \"1.0.0\"\n";
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert!(!manifest.permissions.allow_network);
    assert!(!manifest.permissions.allow_filesystem);
    assert!(!manifest.permissions.allow_http);
}

// ── Struct Debug tests ───────────────────────────────────────────

#[test]
fn plugin_meta_debug() {
    let meta = PluginMeta {
        name: "test".into(),
        version: "1.0.0".into(),
        description: Some("desc".into()),
        author: None,
        license: Some("MIT".into()),
    };
    let debug = format!("{meta:?}");
    assert!(debug.contains("test"));
    assert!(debug.contains("desc"));
    assert!(debug.contains("MIT"));
}

#[test]
fn plugin_capabilities_debug() {
    let caps = PluginCapabilities {
        scripts: vec!["s1.lua".into()],
        drivers: vec!["d1.so".into()],
        hooks: vec![],
    };
    let debug = format!("{caps:?}");
    assert!(debug.contains("s1.lua"));
    assert!(debug.contains("d1.so"));
}

#[test]
fn plugin_permissions_debug() {
    let perms = PluginPermissions {
        allow_network: true,
        allow_filesystem: false,
        allow_http: true,
        required_permissions: vec![Permission::CartRead],
    };
    let debug = format!("{perms:?}");
    assert!(debug.contains("true"));
    assert!(debug.contains("CartRead"));
}

// ── PLG-08 schema validation ───────────────────────────────────────

#[test]
fn unknown_permission_is_rejected() {
    let toml = r#"
[plugin]
name = "test-plugin"
version = "1.0.0"

[permissions]
required_permissions = ["cart:read", "super:admin"]
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(err.to_string().contains("super:admin"));
    assert!(err.to_string().contains("unknown permission"));
}

#[test]
fn invalid_plugin_name_format_is_rejected() {
    for bad in ["UPPERCASE", "with space", "with/slash", "has.dot", ""] {
        let toml = format!(
            "[plugin]\nname = \"{bad}\"\nversion = \"1.0.0\"\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
        );
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(&path, toml).unwrap();
        let err = PluginManifest::load(&path).unwrap_err();
        assert!(
            err.to_string().contains("plugin name"),
            "expected name rejection for {bad:?}, got: {err}"
        );
    }
}

#[test]
fn overlong_plugin_name_is_rejected() {
    let long = "a".repeat(65);
    let toml = format!(
        "[plugin]\nname = \"{long}\"\nversion = \"1.0.0\"\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
    );
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    assert!(PluginManifest::load(&path).is_err());
}

#[test]
fn valid_kebab_case_name_is_accepted() {
    for good in ["my-plugin", "a", "plugin-0", "example-discount"] {
        let toml = format!(
            "[plugin]\nname = \"{good}\"\nversion = \"1.0.0\"\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
        );
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(&path, toml).unwrap();
        PluginManifest::load(&path)
            .unwrap_or_else(|e| panic!("expected {good:?} accepted, got: {e}"));
    }
}

#[test]
fn invalid_semver_is_rejected() {
    for bad in ["1.0", "v1.0.0", "1.0.0.0", "abc", "1.0.0-", ""] {
        let toml = format!(
            "[plugin]\nname = \"my-plugin\"\nversion = \"{bad}\"\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
        );
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(&path, toml).unwrap();
        let err = PluginManifest::load(&path).unwrap_err();
        assert!(
            err.to_string().contains("invalid version"),
            "expected version rejection for {bad:?}, got: {err}"
        );
    }
}

#[test]
fn valid_semver_with_prerelease_is_accepted() {
    for good in ["1.0.0", "0.1.0", "1.2.3-beta.1", "2.0.0+build.5"] {
        let toml = format!(
            "[plugin]\nname = \"my-plugin\"\nversion = \"{good}\"\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
        );
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(&path, toml).unwrap();
        PluginManifest::load(&path)
            .unwrap_or_else(|e| panic!("expected {good:?} accepted, got: {e}"));
    }
}

#[test]
fn invalid_hook_name_is_rejected() {
    let toml = r#"
[plugin]
name = "my-plugin"
version = "1.0.0"

[capabilities]
hooks = ["bad hook name!"]

[permissions]
required_permissions = ["cart:read"]
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(err.to_string().contains("invalid hook name"));
}

// ── PLG-08 tail: unknown-field (typo) rejection ──────────────────

#[test]
fn typo_in_permission_field_name_is_rejected() {
    let toml = r#"
[plugin]
name = "test-plugin"
version = "1.0.0"

[permissions]
required_permissionss = ["cart:read"]
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(
        err.to_string().contains("required_permissionss"),
        "expected the unknown field named in the error, got: {err}"
    );
}

#[test]
fn typo_in_plugin_meta_field_name_is_rejected() {
    let toml = r#"
[plugin]
name = "test-plugin"
versoin = "1.0.0"
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(
        err.to_string().contains("versoin"),
        "expected the unknown field named in the error, got: {err}"
    );
}

#[test]
fn typo_in_capabilities_field_name_is_rejected() {
    let toml = r#"
[plugin]
name = "test-plugin"
version = "1.0.0"

[capabilities]
scritps = ["main.lua"]
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(
        err.to_string().contains("scritps"),
        "expected the unknown field named in the error, got: {err}"
    );
}

#[test]
fn typo_in_permissions_boolean_field_is_rejected() {
    let toml = r#"
[plugin]
name = "test-plugin"
version = "1.0.0"

[permissions]
allow_netwrk = false
"#;
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path).unwrap_err();
    assert!(
        err.to_string().contains("allow_netwrk"),
        "expected the unknown field named in the error, got: {err}"
    );
}

#[test]
fn manifest_debug_output() {
    let toml = "[plugin]\nname = \"debug-manifest\"\nversion = \"1.0.0\"\n";
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    let debug = format!("{manifest:?}");
    assert!(debug.contains("debug-manifest"));
}

#[test]
fn single_string_permission_form_loads_and_unknown_refuses() {
    // deserialize_permissions supports a bare string as well as an array;
    // an unknown bare string refuses with the recognised list.
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(
        &path,
        "[plugin]\nname = \"single-perm\"\nversion = \"1.0.0\"\n\n[permissions]\nrequired_permissions = \"cart:read\"\n",
    )
    .unwrap();
    let manifest = PluginManifest::load(&path).unwrap();
    assert_eq!(
        manifest.permissions.required_permissions,
        vec![Permission::CartRead]
    );

    std::fs::write(
        &path,
        "[plugin]\nname = \"single-perm\"\nversion = \"1.0.0\"\n\n[permissions]\nrequired_permissions = \"cart:everything\"\n",
    )
    .unwrap();
    let err = PluginManifest::load(&path).unwrap_err().to_string();
    assert!(err.contains("unknown permission"), "got: {err}");
}

/// Parser bound: plugin.toml is read with a 256 KiB cap; comment padding
/// past it refuses instead of being buffered whole.
#[test]
fn oversize_manifest_is_refused() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    let mut toml = String::from("[plugin]\nname = \"padded\"\nversion = \"1.0.0\"\n#");
    toml.push_str(&"x".repeat(300 * 1024));
    toml.push('\n');
    std::fs::write(&path, toml).unwrap();
    let err = PluginManifest::load(&path)
        .expect_err("oversize manifest must refuse")
        .to_string();
    assert!(err.contains("exceeds the maximum"), "got: {err}");
}

/// Parser bound: declared scripts/drivers/hooks/permissions are count-capped
/// so a manifest cannot declare unbounded work for the loader.
#[test]
fn manifest_declaration_counts_are_capped() {
    let cases: Vec<String> = vec![
        format!(
            "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n[capabilities]\nscripts = [{}]\n",
            (0..65)
                .map(|i| format!("\"s{i}.lua\""))
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n[capabilities]\ndrivers = [{}]\n",
            (0..65)
                .map(|i| format!("\"d{i}.so\""))
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n[capabilities]\nhooks = [{}]\n",
            (0..129)
                .map(|i| format!("\"hook_{i}\""))
                .collect::<Vec<_>>()
                .join(",")
        ),
        format!(
            "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n[permissions]\nrequired_permissions = [{}]\n",
            vec!["\"cart:read\""; 65].join(",")
        ),
    ];
    for toml in cases {
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(&path, &toml).unwrap();
        let err = PluginManifest::load(&path)
            .expect_err("over-cap declaration must refuse")
            .to_string();
        assert!(
            err.contains("exceeds the maximum"),
            "got: {err} for {toml:.80}"
        );
    }
}

#[test]
fn wrong_typed_required_permissions_names_expected_shape() {
    // A non-string, non-array required_permissions (e.g. a bare
    // number from a hand-edited manifest) must refuse with a
    // diagnostic naming the two accepted shapes, not a bare serde
    // type error the plugin author cannot act on.
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(
        &path,
        "[plugin]\nname = \"typed-wrong\"\nversion = \"1.0.0\"\n\n\
         [permissions]\nrequired_permissions = 42\n",
    )
    .unwrap();
    let err = PluginManifest::load(&path)
        .expect_err("wrong-typed required_permissions must refuse")
        .to_string();
    assert!(
        err.contains("a permission string or array of permission strings"),
        "refusal must name the expected shape, got: {err}"
    );
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-29) ──────────

/// Every recognised permission name must parse to its OWN variant and
/// render back to the same name: a swapped arm (e.g. `tax:write`
/// parsing as `TaxRead`, or the reverse escalation) must not survive.
#[test]
fn permission_names_round_trip_to_their_own_variant() {
    let expected = [
        ("cart:read", Permission::CartRead),
        ("cart:write", Permission::CartWrite),
        ("tax:read", Permission::TaxRead),
        ("tax:write", Permission::TaxWrite),
        ("inventory:read", Permission::InventoryRead),
        ("inventory:write", Permission::InventoryWrite),
        ("reporting:read", Permission::ReportingRead),
        ("system:time", Permission::SystemTime),
        ("log:write", Permission::LogWrite),
    ];
    assert_eq!(ALL_PERMISSION_NAMES.len(), expected.len());
    for (name, variant) in expected {
        assert!(ALL_PERMISSION_NAMES.contains(&name), "{name} unlisted");
        assert_eq!(permission_from_str(name), Some(variant.clone()), "{name}");
        assert_eq!(variant.to_string(), name);
    }
    assert_eq!(permission_from_str("cart:delete"), None);
}

/// Name boundary: exactly 64 chars is accepted (65 already refused
/// above); underscore and a leading hyphen are refused — the charset
/// and first-character checks each carry weight the other cannot.
#[test]
fn plugin_name_boundary_and_charset_are_pinned() {
    let load_named = |name: &str| {
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(
            &path,
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n\
                 [permissions]\nrequired_permissions = [\"cart:read\"]\n"
            ),
        )
        .unwrap();
        PluginManifest::load(&path)
    };
    assert!(load_named(&"a".repeat(64)).is_ok(), "64-char name accepted");
    for bad in ["my_plugin", "-leading-hyphen"] {
        let err = load_named(bad).expect_err("invalid name must refuse");
        assert!(
            matches!(err, crate::error::PluginError::Manifest(_)),
            "expected Manifest refusal for {bad:?}, got {err:?}"
        );
    }
}

/// Hook-name boundary: exactly 128 chars is accepted, 129 refused.
#[test]
fn hook_name_at_max_length_is_accepted() {
    let load_hook = |hook: &str| {
        let dir = kasirmu_test_support::tempdir();
        let path = dir.path().join("plugin.toml");
        std::fs::write(
            &path,
            format!(
                "[plugin]\nname = \"hooky\"\nversion = \"1.0.0\"\n\n\
                 [capabilities]\nhooks = [\"{hook}\"]\n\n\
                 [permissions]\nrequired_permissions = [\"cart:read\"]\n"
            ),
        )
        .unwrap();
        PluginManifest::load(&path)
    };
    assert!(
        load_hook(&"h".repeat(128)).is_ok(),
        "128-char hook accepted"
    );
    let err = load_hook(&"h".repeat(129)).expect_err("129-char hook must refuse");
    assert!(matches!(err, crate::error::PluginError::Manifest(_)));
}

/// Sidecar boundary: a manifest of exactly the byte cap is accepted
/// (one byte over is already refused by the oversize pin above).
#[test]
fn manifest_at_exact_sidecar_cap_is_accepted() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    let mut toml = String::from("[plugin]\nname = \"padded\"\nversion = \"1.0.0\"\n#");
    let pad = MAX_PLUGIN_SIDECAR_BYTES as usize - toml.len() - 1;
    toml.push_str(&"x".repeat(pad));
    toml.push('\n');
    assert_eq!(toml.len() as u64, MAX_PLUGIN_SIDECAR_BYTES);
    std::fs::write(&path, toml).unwrap();
    PluginManifest::load(&path).expect("manifest at exactly the cap loads");
}

/// A FIFO where `plugin.toml` should be must refuse, not block:
/// opening a FIFO for reading waits for a writer, so a non-regular
/// sidecar would hang plugin load (and with it startup) before any
/// refusal could be reported. The same bounded reader serves the
/// grants and signature sidecars.
#[cfg(unix)]
#[test]
fn fifo_manifest_is_refused_instead_of_blocking() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    let status = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
    let err = PluginManifest::load(&path).expect_err("FIFO manifest must refuse");
    assert!(
        matches!(err, crate::error::PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// Twin parity: the serde spelling of a permission must be the canonical
/// `domain:action` name every other surface uses (Display,
/// `permission_from_str`, the grants file, the signed digest). A second
/// accepted spelling (`cart-read` via kebab-case) is an alternate name
/// one parser honours and the others refuse -- the smuggling shape the
/// duplicate-key and unknown-field refusals exist to close.
#[test]
fn permission_serde_spelling_is_the_canonical_name() {
    for name in ALL_PERMISSION_NAMES {
        let variant = permission_from_str(name).expect("canonical name parses");
        assert_eq!(
            serde_json::to_string(&variant).unwrap(),
            format!("\"{name}\""),
            "{name} must serialise as itself"
        );
        let back: Permission =
            serde_json::from_str(&format!("\"{name}\"")).expect("canonical name deserialises");
        assert_eq!(back, variant, "{name}");
    }
    for alias in ["cart-read", "tax-write", "system-time"] {
        assert!(
            serde_json::from_str::<Permission>(&format!("\"{alias}\"")).is_err(),
            "alternate spelling {alias} must refuse"
        );
    }
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-30) ──────────

/// The declaration caps refuse one PAST the cap (pinned above); the
/// boundary itself is legitimate for every capped list, including
/// `required_permissions`. A cap tightened by one must not silently
/// refuse a manifest the documented limits allow.
#[test]
fn manifest_declarations_at_exact_caps_are_accepted() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    let toml = format!(
        "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n\
         [capabilities]\nscripts = [{}]\nhooks = [{}]\n\
         [permissions]\nrequired_permissions = [{}]\n",
        (0..64)
            .map(|i| format!("\"s{i}.lua\""))
            .collect::<Vec<_>>()
            .join(","),
        (0..128)
            .map(|i| format!("\"hook_{i}\""))
            .collect::<Vec<_>>()
            .join(","),
        vec!["\"cart:read\""; 64].join(","),
    );
    std::fs::write(&path, toml).unwrap();
    let manifest = PluginManifest::load(&path).expect("at-cap declarations must load");
    assert_eq!(manifest.capabilities.scripts.len(), 64);
    assert!(manifest.capabilities.drivers.is_empty());
    assert_eq!(manifest.capabilities.hooks.len(), 128);
    assert_eq!(manifest.permissions.required_permissions.len(), 64);
}

/// An empty hook name names nothing the loader can dispatch to; it
/// must refuse rather than register a hook under the empty string.
#[test]
fn empty_hook_name_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    let path = dir.path().join("plugin.toml");
    std::fs::write(
        &path,
        "[plugin]\nname = \"p\"\nversion = \"1.0.0\"\n[capabilities]\nhooks = [\"\"]\n",
    )
    .unwrap();
    let err = PluginManifest::load(&path).expect_err("empty hook name must refuse");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}
