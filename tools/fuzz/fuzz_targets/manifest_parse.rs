//! Fuzz target for plugin manifest parsing and validation (PLG-08 boundary).
//!
//! Feeds arbitrary UTF-8 as a `plugin.toml` through the same path the
//! loader uses: TOML deserialization into `PluginManifest` followed by
//! `validate()`. The manifest schema rejects unknown fields
//! (`deny_unknown_fields`), unknown permissions, invalid plugin IDs and
//! SemVer versions — and `validate()` additionally refuses unsupported
//! capability flags (`allow_network` / `allow_filesystem` / `allow_http`
//! fail closed), over-cap declaration counts, and malformed hook names.
//!
//! The oracle checks the Ok side, not just no-panic: discarding the
//! result would let a parser/validator regression that silently accepts
//! an unsupported capability flag, an over-cap script list, a bad plugin
//! ID, or a non-SemVer version pass this target forever, as long as it
//! never crashed. Every invariant below is one `validate()` documents,
//! plus the permission allowlist the deserializer enforces (each accepted
//! permission must round-trip through `permission_from_str`).
//!
//! Deliberately NOT asserted: script/driver path shape. `validate()`
//! does not check declared script paths — the loader's
//! `resolve_plugin_scripts` rejects absolute/traversal paths when it
//! resolves them (PLG-02) — so a manifest declaring `../evil.lua` is
//! accepted here by design and refused at load. Asserting otherwise
//! would crash on documented behaviour, not on a defect. Duplicate
//! declarations (same permission/hook/script twice) are likewise
//! accepted by design and harmless downstream.
//!
//! Input is capped at 256 KiB, the loader's sidecar bound
//! (`MAX_PLUGIN_SIDECAR_BYTES`): larger manifests are refused during
//! the read and never reach the parser in production.
//!
//! This target requires the `kasirmu-plugin-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-plugin-fuzz manifest_parse`
//! Seed corpus: `corpus/manifest_parse/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

// When kasirmu-plugin-fuzz feature is not enabled, compile a no-op stub so the
// binary still links cleanly without pulling in kasirmu-plugin's C deps.
#[cfg(feature = "kasirmu-plugin-fuzz")]
use kasirmu_plugin::manifest::{ALL_PERMISSION_NAMES, PluginManifest, permission_from_str};

/// Strict SemVer shape, mirroring what `semver::Version::parse` accepts:
/// three numeric core components without leading zeros, optional
/// dot-separated prerelease identifiers (`[0-9A-Za-z-]`, numeric ones
/// without leading zeros), optional dot-separated build identifiers
/// (`[0-9A-Za-z-]`). Written out here because the fuzz crate does not
/// depend on `semver`; it must accept everything the real parser
/// accepts, or the oracle would crash on a valid version.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn is_strict_semver(version: &str) -> bool {
    let (core_and_pre, build) = match version.split_once('+') {
        Some((head, build)) => (head, Some(build)),
        None => (version, None),
    };
    if let Some(build) = build {
        if build.is_empty()
            || !build.split('.').all(|ident| {
                !ident.is_empty() && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            })
        {
            return false;
        }
    }
    let (core, prerelease) = match core_and_pre.split_once('-') {
        Some((core, pre)) => (core, Some(pre)),
        None => (core_and_pre, None),
    };
    let core_parts: Vec<&str> = core.split('.').collect();
    if core_parts.len() != 3
        || !core_parts.iter().all(|part| {
            !part.is_empty()
                && part.chars().all(|c| c.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
    {
        return false;
    }
    if let Some(pre) = prerelease {
        if pre.is_empty()
            || !pre.split('.').all(|ident| {
                !ident.is_empty()
                    && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                    && !(ident.len() > 1
                        && ident.starts_with('0')
                        && ident.chars().all(|c| c.is_ascii_digit()))
            })
        {
            return false;
        }
    }
    true
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
fuzz_target!(|data: &[u8]| {
    if data.len() > 256 * 1024 {
        return;
    }
    // Manifests are TOML text; non-UTF-8 bytes are simply not manifests.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(manifest) = toml::from_str::<PluginManifest>(text) else {
        // Malformed TOML, duplicate keys/tables, unknown fields,
        // unknown permissions, bad shapes: expected rejections.
        return;
    };
    if manifest.validate().is_err() {
        // Parseable but schema-invalid (bad ID/version, unsupported
        // capability flag, over-cap declarations, bad hook name):
        // also an expected rejection.
        return;
    }

    // Accepted manifest: every documented invariant must hold. A
    // violation here means parse+validate accepted a manifest the
    // loader contract says must be refused.
    let name = &manifest.plugin.name;
    assert!(
        !name.is_empty() && name.len() <= 64,
        "accepted plugin name length out of range: {name:?}"
    );
    assert!(
        name.chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        "accepted plugin name must start lowercase/digit: {name:?}"
    );
    assert!(
        name.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
        "accepted plugin name charset violated: {name:?}"
    );
    assert!(
        is_strict_semver(&manifest.plugin.version),
        "accepted plugin version is not strict SemVer: {:?}",
        manifest.plugin.version
    );

    // Unsupported capability flags fail closed: an accepted manifest
    // never declares network/filesystem/HTTP access the host cannot
    // honour.
    assert!(
        !manifest.permissions.allow_network,
        "accepted manifest declares allow_network"
    );
    assert!(
        !manifest.permissions.allow_filesystem,
        "accepted manifest declares allow_filesystem"
    );
    assert!(
        !manifest.permissions.allow_http,
        "accepted manifest declares allow_http"
    );

    // Declaration-count caps (loader work bound).
    assert!(
        manifest.capabilities.scripts.len() <= 64,
        "accepted manifest over scripts cap"
    );
    assert!(
        manifest.capabilities.drivers.len() <= 64,
        "accepted manifest over drivers cap"
    );
    assert!(
        manifest.capabilities.hooks.len() <= 128,
        "accepted manifest over hooks cap"
    );
    assert!(
        manifest.permissions.required_permissions.len() <= 64,
        "accepted manifest over required_permissions cap"
    );

    for hook in &manifest.capabilities.hooks {
        assert!(
            !hook.is_empty()
                && hook.len() <= 128
                && hook.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
                }),
            "accepted manifest declares invalid hook name: {hook:?}"
        );
    }

    // Every accepted permission is a recognised one and round-trips:
    // an unknown spelling must have been refused at deserialization,
    // never silently mapped or dropped.
    for permission in &manifest.permissions.required_permissions {
        let spelled = permission.to_string();
        assert!(
            ALL_PERMISSION_NAMES.contains(&spelled.as_str()),
            "accepted manifest carries unrecognised permission: {spelled:?}"
        );
        assert_eq!(
            permission_from_str(&spelled).as_ref(),
            Some(permission),
            "accepted permission does not round-trip: {spelled:?}"
        );
    }
});

#[cfg(not(feature = "kasirmu-plugin-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-plugin-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-plugin-fuzz manifest_parse
});
