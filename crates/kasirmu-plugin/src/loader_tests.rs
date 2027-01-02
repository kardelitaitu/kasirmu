use super::*;

#[test]
fn load_empty_directory() {
    let dir = kasirmu_test_support::tempdir();
    let registry = load_plugins(dir.path()).unwrap();
    assert!(registry.is_empty());
}

#[test]
fn load_single_plugin() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("my-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();

    let manifest = r#"
[plugin]
name = "my-plugin"
version = "1.0.0"

[capabilities]
scripts = ["test.lua"]
"#;
    std::fs::write(plugin_dir.join("plugin.toml"), manifest).unwrap();
    std::fs::write(plugin_dir.join("test.lua"), "-- test script").unwrap();

    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.plugins[0].manifest.plugin.name, "my-plugin");
    assert_eq!(registry.plugins[0].scripts.len(), 1);
}

#[test]
fn skip_directories_without_manifest() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::create_dir_all(dir.path().join("no-manifest")).unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert!(registry.is_empty());
}

// ── PluginRegistry struct tests ──────────────────────────────────

#[test]
fn registry_default_is_empty() {
    let reg = PluginRegistry::default();
    assert!(reg.is_empty());
    assert_eq!(reg.len(), 0);
}

#[test]
fn registry_new_equals_default() {
    let new = PluginRegistry::new();
    let default = PluginRegistry::default();
    assert_eq!(new.len(), default.len());
    assert!(new.is_empty());
    assert!(default.is_empty());
}

#[test]
fn registry_len_reflects_plugins() {
    let dir = kasirmu_test_support::tempdir();
    for i in 1..=3 {
        let plugin_dir = dir.path().join(format!("plugin-{i}"));
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                format!("[plugin]\nname = \"plugin-{i}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = []\n"),
            )
            .unwrap();
    }
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 3);
    assert!(!registry.is_empty());
}

// ── LoadedPlugin struct tests ────────────────────────────────────

#[test]
fn loaded_plugin_debug() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("debug-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "[plugin]\nname = \"debug-plugin\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    let debug = format!("{:?}", registry.plugins[0]);
    assert!(debug.contains("debug-plugin"));
}

#[test]
fn plugin_with_missing_scripts_dir() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("no-scripts");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
            plugin_dir.join("plugin.toml"),
            "[plugin]\nname = \"no-scripts\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"missing.lua\"]\n",
        )
        .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert!(registry.plugins[0].scripts.is_empty());
}

#[test]
fn load_nonexistent_directory() {
    let registry = load_plugins(std::path::Path::new("/nonexistent/path/for/plugins")).unwrap();
    assert!(registry.is_empty());
}

// ── PLG-02: script path confinement ───────────────────────────────

/// Helper: write a plugin dir with the given manifest `scripts` list and
/// return the plugins_root. Scripts that should exist on disk are passed
/// as (name, contents) pairs.
fn write_plugin(dir: &std::path::Path, name: &str, scripts_decl: &[&str], files: &[(&str, &str)]) {
    let plugin_dir = dir.join(name);
    std::fs::create_dir_all(&plugin_dir).unwrap();
    let scripts_list = scripts_decl
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [{scripts_list}]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
            ),
        )
        .unwrap();
    for (file, contents) in files {
        if let Some(parent) = plugin_dir.join(file).parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(plugin_dir.join(file), contents).unwrap();
    }
}

#[test]
fn plugin_with_dotdot_script_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    // Declare a script that escapes the plugin dir via `..`.
    write_plugin(dir.path(), "evil", &["../../escape.lua"], &[]);
    // Plant a file at the target location to prove it would be reachable.
    std::fs::write(dir.path().join("escape.lua"), "-- pwn").unwrap();

    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "plugin declaring a '..' script must be rejected"
    );
}

#[test]
fn plugin_with_absolute_script_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "evil", &["/etc/passwd"], &[]);
    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "plugin declaring an absolute script must be rejected"
    );
}

#[test]
fn plugin_with_directory_as_script_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    // Declare a script that is actually a directory.
    write_plugin(dir.path(), "evil", &["scripts"], &[]);
    std::fs::create_dir_all(dir.path().join("evil/scripts")).unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "plugin whose declared script is a directory must be rejected"
    );
}

#[test]
fn plugin_with_symlink_escape_is_rejected() {
    // Symlink creation requires privileges on Windows — skip there.
    #[cfg(unix)]
    {
        let dir = kasirmu_test_support::tempdir();
        // Target file OUTSIDE the plugins root.
        let outside = kasirmu_test_support::tempdir();
        std::fs::write(outside.path().join("secret.lua"), "-- outside").unwrap();

        let plugin_dir = dir.path().join("evil");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                "[plugin]\nname = \"evil\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"link.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n",
            )
            .unwrap();
        // Symlink INSIDE the plugin dir pointing OUTSIDE it.
        std::os::unix::fs::symlink(
            outside.path().join("secret.lua"),
            plugin_dir.join("link.lua"),
        )
        .unwrap();

        let registry = load_plugins(dir.path()).unwrap();
        assert!(
            registry.is_empty(),
            "plugin whose script symlinks outside its dir must be rejected"
        );
    }
}

#[test]
fn plugin_with_legit_scripts_still_loads() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(
        dir.path(),
        "good",
        &["a.lua", "sub/b.lua"],
        &[("a.lua", "-- a"), ("sub/b.lua", "-- b")],
    );
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    let plugin = &registry.plugins[0];
    assert_eq!(plugin.scripts.len(), 2);
    // Scripts are canonicalised and confined to the plugin dir, and
    // their bytes are captured at load time.
    for script in &plugin.scripts {
        let canonical_dir = std::fs::canonicalize(dir.path().join("good")).unwrap();
        assert!(
            script.path.starts_with(&canonical_dir),
            "script {:?} must stay inside the plugin dir",
            script.path
        );
    }
    assert_eq!(plugin.scripts[0].relative_path, "a.lua");
    assert_eq!(plugin.scripts[0].contents, b"-- a");
    assert_eq!(plugin.scripts[1].relative_path, "sub/b.lua");
    assert_eq!(plugin.scripts[1].contents, b"-- b");
}

#[test]
fn plugin_with_missing_script_is_still_tolerated() {
    let dir = kasirmu_test_support::tempdir();
    // Declared script does not exist on disk — tolerated (optional script).
    write_plugin(dir.path(), "sparse", &["missing.lua"], &[]);
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert!(registry.plugins[0].scripts.is_empty());
}

// ── C2: the fingerprint must cover the fields that decide behaviour ──

/// The fingerprint's contract is to cover "every byte that determines
/// behaviour" (see [`hash_plugin_set`]). `required_permissions` is such a byte:
/// `PluginManager::new` builds each plugin's capability-gated `oz` table from
/// exactly this list, so granting `cart:write` instead of `log:write` lets the
/// plugin do something it could not do before — while the plugin id, version
/// and every script byte stay identical.
///
/// This is the regression test for that gap. It is deliberately built from two
/// real `load_plugins` runs over the same directory, so it exercises the
/// shipping loader rather than a hand-built registry.
#[test]
fn fingerprint_covers_declared_permissions() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("perm-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    // Byte-identical script in both runs: the ONLY difference is the manifest's
    // permission set.
    std::fs::write(plugin_dir.join("main.lua"), "-- unchanged bytes").unwrap();
    let manifest = |perms: &str| {
        format!(
            "[plugin]\nname = \"perm-plugin\"\nversion = \"1.0.0\"\n\n\
             [capabilities]\nscripts = [\"main.lua\"]\n\n\
             [permissions]\nrequired_permissions = [{perms}]\n"
        )
    };

    std::fs::write(plugin_dir.join("plugin.toml"), manifest("\"log:write\"")).unwrap();
    let narrow = hash_plugin_set(&load_plugins(dir.path()).unwrap());

    std::fs::write(plugin_dir.join("plugin.toml"), manifest("\"cart:write\"")).unwrap();
    let wide = hash_plugin_set(&load_plugins(dir.path()).unwrap());

    assert_ne!(
        narrow, wide,
        "a permission change alters which `oz` bindings exist, so the fingerprint \
         must change with it — otherwise a privilege escalation on disk reads as an \
         unchanged plugin set"
    );
}

/// The other half of the same contract: the permission fingerprint must not
/// depend on declaration ORDER. `PluginManager::new` tests each permission with
/// an independent `contains`, so `["cart:read", "cart:write"]` and
/// `["cart:write", "cart:read"]` grant exactly the same bindings. Hashing the
/// declared order would report a behaviour-identical reorder as a change —
/// the same false-positive the id-sort at load time exists to prevent.
#[test]
fn fingerprint_is_stable_across_permission_order() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("order-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("main.lua"), "-- unchanged bytes").unwrap();
    let manifest = |perms: &str| {
        format!(
            "[plugin]\nname = \"order-plugin\"\nversion = \"1.0.0\"\n\n\
             [capabilities]\nscripts = [\"main.lua\"]\n\n\
             [permissions]\nrequired_permissions = [{perms}]\n"
        )
    };

    std::fs::write(
        plugin_dir.join("plugin.toml"),
        manifest("\"cart:read\", \"cart:write\""),
    )
    .unwrap();
    let first = hash_plugin_set(&load_plugins(dir.path()).unwrap());

    std::fs::write(
        plugin_dir.join("plugin.toml"),
        manifest("\"cart:write\", \"cart:read\""),
    )
    .unwrap();
    let second = hash_plugin_set(&load_plugins(dir.path()).unwrap());

    assert_eq!(
        first, second,
        "declaration order of required_permissions does not change the granted \
         bindings, so it must not read as a changed plugin set"
    );
}

#[test]
fn oversized_script_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("giant-plugin");
    std::fs::create_dir_all(&plugin_dir).unwrap();

    let manifest = r#"
[plugin]
name = "giant-plugin"
version = "1.0.0"

[capabilities]
scripts = ["huge.lua"]
"#;
    std::fs::write(plugin_dir.join("plugin.toml"), manifest).unwrap();

    let huge_content = vec![b'-'; (MAX_SCRIPT_FILE_SIZE + 1) as usize];
    std::fs::write(plugin_dir.join("huge.lua"), huge_content).unwrap();

    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "oversized script must cause plugin to be rejected"
    );
}

#[test]
fn fingerprint_and_buffer_ignore_post_load_disk_swap() {
    // Loader TOCTOU: scripts are read exactly once, at resolve time.
    // The fingerprint and the buffer every later stage consumes
    // (signature digest, execution) must describe those bytes even
    // after the file on disk is swapped or deleted — a re-read at
    // hash/verify/execute time would let unsigned swapped code run
    // under a signature verified over the original.
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("hashy");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "[plugin]\nname = \"hashy\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"a.lua\"]\n",
    )
    .unwrap();
    std::fs::write(plugin_dir.join("a.lua"), "-- v1").unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    let loaded = hash_plugin_set(&registry);
    assert_eq!(registry.plugins[0].scripts[0].contents, b"-- v1");

    // Swap, then delete: neither may move the fingerprint or buffer.
    std::fs::write(plugin_dir.join("a.lua"), "-- swapped").unwrap();
    assert_eq!(
        hash_plugin_set(&registry),
        loaded,
        "fingerprint must hash the loaded buffer, not re-read the path"
    );
    assert_eq!(registry.plugins[0].scripts[0].contents, b"-- v1");

    std::fs::remove_file(plugin_dir.join("a.lua")).unwrap();
    assert_eq!(hash_plugin_set(&registry), loaded);
    assert_eq!(registry.plugins[0].scripts[0].contents, b"-- v1");

    // A fresh load of different bytes is a different fingerprint:
    // change detection across restarts still works.
    std::fs::write(plugin_dir.join("a.lua"), "-- v2").unwrap();
    let reloaded = load_plugins(dir.path()).unwrap();
    assert_ne!(hash_plugin_set(&reloaded), loaded);
}

#[test]
fn unsafe_script_path_skips_only_that_plugin() {
    // PLG-02 asymmetry: a traversal script path rejects that plugin loudly
    // but the rest of the registry still loads.
    let dir = kasirmu_test_support::tempdir();
    for (name, script) in [("good-one", "a.lua"), ("bad-one", "../escape.lua")] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"{script}\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("a.lua"), "-- ok").unwrap();
    }
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.plugins[0].manifest.plugin.name, "good-one");
}

// ── Script-resolution error arms ──────────────────────────────────

#[test]
fn resolve_scripts_refuses_uncanonicalisable_plugin_dir() {
    // The plugin directory vanished (or never existed) between the
    // registry scan and script resolution: resolution must refuse
    // loudly, never report "no scripts" for a plugin it cannot see.
    let dir = kasirmu_test_support::tempdir();
    let missing = dir.path().join("gone");
    let err = resolve_plugin_scripts(&missing, &["a.lua".to_string()]).unwrap_err();
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "uncanonicalisable plugin dir must be a manifest refusal, got: {err}"
    );
    assert!(
        err.to_string()
            .contains("cannot canonicalise plugin directory"),
        "got: {err}"
    );
}

#[test]
fn load_plugins_root_that_is_a_file_errors_instead_of_empty_registry() {
    // A missing plugins root is an empty registry (pinned above), but a
    // root that exists and is not a directory is a misconfiguration the
    // operator must see — silently loading zero plugins would look
    // exactly like "no plugins installed".
    let dir = kasirmu_test_support::tempdir();
    let file_root = dir.path().join("plugins");
    std::fs::write(&file_root, "not a directory").unwrap();
    let err = load_plugins(&file_root).unwrap_err();
    assert!(
        matches!(err, PluginError::Io(_)),
        "file-as-plugins-root must surface the read_dir I/O error, got: {err}"
    );
}

#[test]
fn plain_file_in_plugins_root_is_skipped_not_loaded() {
    let dir = kasirmu_test_support::tempdir();
    std::fs::write(dir.path().join("README.txt"), "loose file").unwrap();
    write_plugin(dir.path(), "real-one", &["a.lua"], &[("a.lua", "-- ok")]);
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.plugins[0].manifest.plugin.name, "real-one");
}

#[cfg(unix)]
#[test]
fn unreadable_script_skips_only_that_plugin() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "locked", &["a.lua"], &[("a.lua", "-- secret")]);
    write_plugin(dir.path(), "open-one", &["a.lua"], &[("a.lua", "-- ok")]);
    let locked_script = dir.path().join("locked/a.lua");
    std::fs::set_permissions(&locked_script, std::fs::Permissions::from_mode(0o000)).unwrap();
    // Running as root ignores mode bits; only assert when the file is
    // genuinely unreadable for this process.
    let genuinely_unreadable = std::fs::File::open(&locked_script).is_err();
    let registry = load_plugins(dir.path()).unwrap();
    std::fs::set_permissions(&locked_script, std::fs::Permissions::from_mode(0o644)).unwrap();
    if genuinely_unreadable {
        assert_eq!(
            registry.len(),
            1,
            "a script that cannot be opened must skip its plugin, not load it scriptless"
        );
        assert_eq!(registry.plugins[0].manifest.plugin.name, "open-one");
    }
}

#[cfg(unix)]
#[test]
fn dangling_symlink_script_is_tolerated_like_a_missing_script() {
    // A symlink whose target does not exist resolves to nothing on
    // disk, so it contributes no code — the same optional-script
    // tolerance as a plain missing file, and never a read through
    // the link.
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "dangling", &["link.lua"], &[]);
    std::os::unix::fs::symlink(
        dir.path().join("dangling/no-such-target.lua"),
        dir.path().join("dangling/link.lua"),
    )
    .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert!(registry.plugins[0].scripts.is_empty());
}

#[cfg(unix)]
#[test]
fn in_directory_symlink_script_loads_under_its_canonical_name() {
    // Documented PLG-02 asymmetry: a symlink that stays inside the
    // plugin directory is permitted, and the signature-facing
    // relative path names the canonical target, not the link.
    let dir = kasirmu_test_support::tempdir();
    write_plugin(
        dir.path(),
        "linked",
        &["alias.lua"],
        &[("real/main.lua", "-- real bytes")],
    );
    std::os::unix::fs::symlink(
        dir.path().join("linked/real/main.lua"),
        dir.path().join("linked/alias.lua"),
    )
    .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    let scripts = &registry.plugins[0].scripts;
    assert_eq!(scripts.len(), 1);
    assert_eq!(scripts[0].relative_path, "real/main.lua");
    assert_eq!(scripts[0].contents, b"-- real bytes");
}

// ── Mutation-survivor pins (Coding Agent #3, 2026-12-29) ──────────

/// Script-size boundary: exactly the cap loads (one byte over is
/// already refused by `oversized_script_is_rejected` above).
#[test]
fn script_at_exact_size_cap_loads() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "exact", &["main.lua"], &[]);
    std::fs::write(
        dir.path().join("exact/main.lua"),
        vec![b'-'; MAX_SCRIPT_FILE_SIZE as usize],
    )
    .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(
        registry.plugins[0].scripts[0].contents.len() as u64,
        MAX_SCRIPT_FILE_SIZE
    );
}

/// The fingerprint covers the declared version: a version-only change
/// on disk must not read as an unchanged plugin set.
#[test]
fn fingerprint_covers_declared_version() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("versioned");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("main.lua"), "-- unchanged bytes").unwrap();
    let manifest = |version: &str| {
        format!(
            "[plugin]\nname = \"versioned\"\nversion = \"{version}\"\n\n\
             [capabilities]\nscripts = [\"main.lua\"]\n\n\
             [permissions]\nrequired_permissions = [\"cart:read\"]\n"
        )
    };
    std::fs::write(plugin_dir.join("plugin.toml"), manifest("1.0.0")).unwrap();
    let first = hash_plugin_set(&load_plugins(dir.path()).unwrap());
    std::fs::write(plugin_dir.join("plugin.toml"), manifest("1.0.1")).unwrap();
    let second = hash_plugin_set(&load_plugins(dir.path()).unwrap());
    assert_ne!(
        first, second,
        "a version-only change must move the fingerprint"
    );
}

/// A FIFO declared as a script must reject that plugin, not block:
/// opening a FIFO for reading waits for a writer, so without a
/// regular-file check BEFORE the open, one planted FIFO hangs the
/// whole plugin load before signature or grant refusal can run.
/// The healthy sibling plugin still loads.
#[cfg(unix)]
#[test]
fn fifo_script_skips_only_that_plugin_instead_of_blocking() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "good-one", &["a.lua"], &[("a.lua", "-- ok")]);
    write_plugin(dir.path(), "fifo-one", &["pipe.lua"], &[]);
    let status = std::process::Command::new("mkfifo")
        .arg(dir.path().join("fifo-one/pipe.lua"))
        .status()
        .unwrap();
    assert!(status.success(), "mkfifo failed: {status}");
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1, "only the healthy plugin loads");
    assert_eq!(registry.plugins[0].manifest.plugin.name, "good-one");
}

/// A manifest entry that is a dangling symlink is a broken install,
/// not an absent manifest: `Path::exists` follows the link and reads
/// it as "no manifest here", so the plugin silently vanished and
/// checkout proceeded without its merchant rules -- the healthy-empty
/// state a missing directory legitimately produces. Presence must be
/// judged on the directory entry itself, and the broken manifest
/// must fail the load loudly like any other unreadable manifest.
#[cfg(unix)]
#[test]
fn dangling_symlink_manifest_fails_the_load_instead_of_skipping_the_plugin() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("broken-one");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::os::unix::fs::symlink(
        plugin_dir.join("no-such-manifest.toml"),
        plugin_dir.join("plugin.toml"),
    )
    .unwrap();
    let err = load_plugins(dir.path())
        .expect_err("a dangling manifest symlink must refuse, not skip the plugin");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// The same broken-install shape one level up: a plugins root that
/// is a dangling symlink is not a missing directory. Reading it as
/// absent produced a healthy empty registry, indistinguishable from
/// "no plugins installed".
#[cfg(unix)]
#[test]
fn dangling_symlink_plugins_root_errors_instead_of_empty_registry() {
    let dir = kasirmu_test_support::tempdir();
    let root = dir.path().join("plugins");
    std::os::unix::fs::symlink(dir.path().join("no-such-root"), &root).unwrap();
    assert!(
        load_plugins(&root).is_err(),
        "a dangling plugins-root symlink must refuse, not read as no plugins"
    );
}

/// A plugins-root entry that is a dangling symlink is a broken
/// install, not a non-plugin file to skip: `Path::is_dir` follows
/// the link, so a plugin directory link whose target was moved or
/// deleted read as "not a directory" and the plugin silently
/// vanished, leaving a healthy registry without its merchant
/// rules. Regular files in the root (the grants store) and links
/// to them still skip; only a link whose target cannot be resolved
/// at all refuses.
#[cfg(unix)]
#[test]
fn dangling_symlink_plugin_entry_fails_the_load_instead_of_vanishing() {
    let dir = kasirmu_test_support::tempdir();
    std::os::unix::fs::symlink(
        dir.path().join("moved-away-plugin"),
        dir.path().join("broken-one"),
    )
    .unwrap();
    let err = load_plugins(dir.path())
        .expect_err("a dangling plugin-entry symlink must refuse, not skip the plugin");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// The healthy neighbours of the dangling-entry refusal: a root
/// symlink to a regular file (the shape of a linked grants store)
/// is not a plugin directory and still skips quietly.
#[cfg(unix)]
#[test]
fn symlink_to_regular_file_in_plugins_root_still_skips() {
    let dir = kasirmu_test_support::tempdir();
    let grants = dir.path().join("elsewhere.json");
    std::fs::write(&grants, "{}").unwrap();
    std::os::unix::fs::symlink(&grants, dir.path().join("plugin-grants.json")).unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert!(registry.is_empty());
}

/// The fingerprint hashes the permission SET, canonicalised: the
/// manager tests each permission independently, so reordering or
/// duplicating a declaration cannot change the granted bindings and
/// must not read as a changed plugin set (mutation pin: removing
/// the dedup in `hash_plugin_set` passed the whole suite).
#[test]
fn fingerprint_ignores_permission_order_and_duplicates() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("canonical");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(plugin_dir.join("main.lua"), "-- unchanged bytes").unwrap();
    let manifest = |perms: &str| {
        format!(
            "[plugin]\nname = \"canonical\"\nversion = \"1.0.0\"\n\n\
             [capabilities]\nscripts = [\"main.lua\"]\n\n\
             [permissions]\nrequired_permissions = [{perms}]\n"
        )
    };
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        manifest("\"cart:read\", \"cart:write\""),
    )
    .unwrap();
    let first = hash_plugin_set(&load_plugins(dir.path()).unwrap());
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        manifest("\"cart:write\", \"cart:read\", \"cart:write\""),
    )
    .unwrap();
    let second = hash_plugin_set(&load_plugins(dir.path()).unwrap());
    assert_eq!(
        first, second,
        "a reordered/duplicated permission declaration is the same granted set"
    );
}

/// The fingerprint identifies the plugin SET, not where it happens to
/// be installed or the order the directory walk returned it in: the
/// manager logs it for an operator to compare across restarts, and
/// the signature digest already names scripts by plugin-relative
/// path for exactly this reproducibility. Hashing the canonical
/// absolute script path (and registry order) made a moved install --
/// same ids, versions, permissions and script bytes -- read as a
/// changed set. Script identity still counts: renaming a script
/// (same bytes, new relative name) must move the fingerprint.
#[test]
fn fingerprint_is_stable_across_install_location_and_registry_order() {
    let first_root = kasirmu_test_support::tempdir();
    write_plugin(
        first_root.path(),
        "alpha",
        &["main.lua"],
        &[("main.lua", "-- alpha bytes")],
    );
    write_plugin(
        first_root.path(),
        "beta",
        &["rules/discount.lua"],
        &[("rules/discount.lua", "-- beta bytes")],
    );
    let mut first = load_plugins(first_root.path()).unwrap();
    assert_eq!(first.len(), 2);
    let installed = hash_plugin_set(&first);

    // Registry order is directory-iteration order, not behaviour:
    // the manager id-sorts before executing hooks.
    first.plugins.reverse();
    assert_eq!(
        hash_plugin_set(&first),
        installed,
        "registry order must not move the fingerprint"
    );

    // The identical set under a different root is the same set.
    let second_root = kasirmu_test_support::tempdir();
    write_plugin(
        second_root.path(),
        "alpha",
        &["main.lua"],
        &[("main.lua", "-- alpha bytes")],
    );
    write_plugin(
        second_root.path(),
        "beta",
        &["rules/discount.lua"],
        &[("rules/discount.lua", "-- beta bytes")],
    );
    let moved = load_plugins(second_root.path()).unwrap();
    assert_eq!(
        hash_plugin_set(&moved),
        installed,
        "install location must not move the fingerprint"
    );

    // A renamed script is a different declared set even with the
    // same bytes: the relative name is part of the identity the
    // signature covers, so it stays in the fingerprint.
    let renamed_root = kasirmu_test_support::tempdir();
    write_plugin(
        renamed_root.path(),
        "alpha",
        &["renamed.lua"],
        &[("renamed.lua", "-- alpha bytes")],
    );
    write_plugin(
        renamed_root.path(),
        "beta",
        &["rules/discount.lua"],
        &[("rules/discount.lua", "-- beta bytes")],
    );
    let renamed = load_plugins(renamed_root.path()).unwrap();
    assert_ne!(
        hash_plugin_set(&renamed),
        installed,
        "renaming a script must move the fingerprint"
    );
}

/// Aggregate bounds: per-script (1 MiB) and per-manifest (64 scripts)
/// caps do not bound the SET. `load_plugins` retains every script
/// buffer in memory and the manager verifies signatures only after
/// the whole set is read, so an unbounded plugin directory (many
/// plugins, each with many near-cap scripts) is retained whole
/// before any authenticity gate can refuse it — startup memory
/// exhaustion from the plugin root alone. The set must refuse
/// loudly past a plugin-count cap instead of loading without bound.
#[test]
fn plugin_count_over_cap_refuses_loudly() {
    let dir = kasirmu_test_support::tempdir();
    for i in 0..129 {
        let plugin_dir = dir.path().join(format!("plugin-{i}"));
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"plugin-{i}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = []\n"
            ),
        )
        .unwrap();
    }
    let err = load_plugins(dir.path())
        .expect_err("129 plugins must refuse past the aggregate cap, not load unbounded");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// The count cap boundary itself stays legal: exactly MAX_PLUGINS
/// plugins load (kills an off-by-one tightening of the cap).
#[test]
fn plugin_count_at_cap_still_loads() {
    let dir = kasirmu_test_support::tempdir();
    for i in 0..MAX_PLUGINS {
        let plugin_dir = dir.path().join(format!("plugin-{i}"));
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"plugin-{i}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = []\n"
            ),
        )
        .unwrap();
    }
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), MAX_PLUGINS);
}

/// Aggregate script-bytes cap: two plugins whose retained scripts
/// sum past the cap refuse the whole load; exactly at the cap loads.
#[test]
fn total_script_bytes_over_cap_refuses_at_cap_loads() {
    let dir = kasirmu_test_support::tempdir();
    for name in ["alpha", "beta"] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"main.lua\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("main.lua"), "0123456789").unwrap();
    }
    let err = load_plugins_capped(dir.path(), MAX_PLUGINS, 19, MAX_PLUGIN_DIR_ENTRIES)
        .expect_err("20 retained script bytes must refuse past a 19-byte cap");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
    let registry =
        load_plugins_capped(dir.path(), MAX_PLUGINS, 20, MAX_PLUGIN_DIR_ENTRIES).unwrap();
    assert_eq!(registry.len(), 2, "exactly at the byte cap stays legal");
}

/// A script declared twice must not execute twice. The manager runs
/// every resolved script in order, and re-running a chunk creates a
/// *distinct* closure, so an `oz.on` handler registered by the second
/// run is not the bridge's identical-function duplicate: one event
/// fires it twice and a handler that queues a discount queues it
/// twice. Duplicate declarations are an author error, refused like
/// duplicate plugin ids / archive entries -- and, like other unsafe
/// script resolutions, only that plugin is skipped.
#[test]
fn duplicate_script_declaration_refuses_only_that_plugin() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(
        dir.path(),
        "dup",
        &["main.lua", "main.lua"],
        &[("main.lua", "-- runs twice today")],
    );
    write_plugin(
        dir.path(),
        "good",
        &["main.lua"],
        &[("main.lua", "-- runs once")],
    );
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1, "the duplicated plugin must be refused");
    assert_eq!(registry.plugins[0].manifest.plugin.name, "good");
    assert_eq!(registry.plugins[0].scripts.len(), 1);
}

/// The alias spelling of the same defect: declaring a script and an
/// in-directory symlink to it resolves both declarations to one
/// canonical file, which would likewise execute twice. Identity is
/// the canonical path, not the declared spelling.
#[cfg(unix)]
#[test]
fn script_declared_via_symlink_alias_refuses_the_plugin() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(
        dir.path(),
        "aliased",
        &["main.lua", "alias.lua"],
        &[("main.lua", "-- one file, two declarations")],
    );
    std::os::unix::fs::symlink(
        dir.path().join("aliased/main.lua"),
        dir.path().join("aliased/alias.lua"),
    )
    .unwrap();
    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "a script declared under two names resolving to one file must be refused"
    );
}

/// The hard-link spelling of the same defect: two declared names
/// for one inode have distinct canonical paths, so a path-only
/// identity check resolves both and the manager executes the chunk
/// twice -- distinct `oz.on` closures, one event firing both, a
/// queued discount queued twice. Identity is the file itself, not
/// any one of its names.
#[cfg(unix)]
#[test]
fn script_declared_via_hard_link_alias_refuses_the_plugin() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(
        dir.path(),
        "hardlinked",
        &["main.lua", "alias.lua"],
        &[("main.lua", "-- one inode, two declarations")],
    );
    std::fs::hard_link(
        dir.path().join("hardlinked/main.lua"),
        dir.path().join("hardlinked/alias.lua"),
    )
    .unwrap();
    // Healthy neighbour: a distinct copy carrying identical bytes
    // is a second script the author declared, not an alias -- it
    // loads and both declarations resolve.
    write_plugin(
        dir.path(),
        "copied",
        &["main.lua", "alias.lua"],
        &[
            ("main.lua", "-- one inode, two declarations"),
            ("alias.lua", "-- one inode, two declarations"),
        ],
    );
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(
        registry.len(),
        1,
        "the hard-linked plugin must be refused, the copied one kept"
    );
    assert_eq!(registry.plugins[0].manifest.plugin.name, "copied");
    assert_eq!(registry.plugins[0].scripts.len(), 2);
}

/// Directory-entry cap: entries that never become plugins (junk
/// files/dirs, manifest-less dirs, plugins skipped for unsafe
/// scripts) never count toward MAX_PLUGINS, so without an entry
/// bound the startup scan -- stat per entry, manifest parse and
/// script reads for skipped plugins -- is unbounded work done
/// before any signature gate can refuse the set. Past the cap the
/// whole load refuses: truncating the scan could silently drop a
/// real plugin (iteration order is filesystem order) and disarm
/// its rules while the rest looks healthy.
#[test]
fn plugin_dir_entries_over_cap_refuse_whole_load() {
    let dir = kasirmu_test_support::tempdir();
    for i in 0..=MAX_PLUGIN_DIR_ENTRIES {
        std::fs::create_dir(dir.path().join(format!("junk-{i}"))).unwrap();
    }
    let err = load_plugins(dir.path())
        .expect_err("entries past the entry cap must refuse the whole load");
    assert!(
        matches!(err, PluginError::Manifest(_)),
        "expected Manifest refusal, got {err:?}"
    );
}

/// The entry cap boundary itself stays legal: exactly
/// MAX_PLUGIN_DIR_ENTRIES entries (one real plugin among junk)
/// still load (kills an off-by-one tightening of the cap).
#[test]
fn plugin_dir_entries_at_cap_still_load() {
    let dir = kasirmu_test_support::tempdir();
    write_plugin(dir.path(), "good", &["main.lua"], &[("main.lua", "-- ok")]);
    for i in 1..MAX_PLUGIN_DIR_ENTRIES {
        std::fs::create_dir(dir.path().join(format!("junk-{i}"))).unwrap();
    }
    let registry = load_plugins(dir.path()).unwrap();
    assert_eq!(registry.len(), 1);
    assert_eq!(registry.plugins[0].manifest.plugin.name, "good");
}

#[test]
fn plugin_with_traversal_script_path_is_skipped_not_loaded() {
    // A manifest declaring a script outside its own directory fails
    // that plugin only: the registry stays empty and load_plugins
    // itself does not error, so one bad plugin cannot take down the
    // whole plugin set — but it must never load either.
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("evil");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "[plugin]\nname = \"evil\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"../evil.lua\"]\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("evil.lua"), "-- outside\n").unwrap();

    let registry = load_plugins(dir.path()).unwrap();
    assert!(
        registry.is_empty(),
        "traversal script plugin must be skipped, got {} plugins",
        registry.len()
    );
}
