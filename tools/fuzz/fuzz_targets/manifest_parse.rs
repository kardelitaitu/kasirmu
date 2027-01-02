//! Fuzz target for plugin manifest parsing and validation (PLG-08 boundary).
//!
//! Feeds arbitrary UTF-8 as a `plugin.toml` through the same path the
//! loader uses: TOML deserialization into `PluginManifest` followed by
//! `validate()`. The manifest schema rejects unknown fields
//! (`deny_unknown_fields`), unknown permissions, invalid plugin IDs and
//! SemVer versions — and `validate()` additionally refuses unsupported
//! capability flags (`allow_network` / `allow_filesystem` / `allow_http`
//! fail closed), any declared native drivers (nothing in the host loads
//! one, so the declaration fails closed like the flags), over-cap
//! declaration counts, and malformed hook names.
//!
//! The oracle checks the Ok side, not just no-panic: discarding the
//! result would let a parser/validator regression that silently accepts
//! an unsupported capability flag, an over-cap script list, a bad plugin
//! ID, or a non-SemVer version pass this target forever, as long as it
//! never crashed. Every invariant below is one `validate()` documents,
//! plus the permission allowlist the deserializer enforces (each accepted
//! permission must round-trip through `permission_from_str`).
//!
//! The typed invariants alone are blind to one regression class: if
//! `deny_unknown_fields` were dropped from a manifest section, an
//! unknown field would be silently ignored and every typed field
//! would still look valid. The oracle therefore also re-parses the
//! input as a raw `toml::Value` and censuses the keys at every level
//! against the schema allowlist, then asserts raw-vs-typed fidelity
//! (name/version/optional metadata, script/driver/hook lists, allow
//! flags, and the exact declared permission spellings in order) so a
//! deserializer regression that drops, maps, or normalises a declared
//! value is caught even when the typed result looks plausible.
//!
//! Both verdicts are exact, not just the Ok side. An independent
//! reference (`reference_accepts`) re-derives the accept/refuse
//! decision from the raw TOML value alone — schema keys, field
//! types, name/version shape, capability flags, declaration caps,
//! hook shape, permission allowlist — and the target asserts
//! parse+validate agrees with it on every input. The Ok-side
//! invariants above cannot see the two regression classes this
//! closes: over-rejection (a valid manifest refused — e.g. the
//! single-string permission form breaking — returned early and
//! passed forever, corpus seeds included) and silent type-drop
//! (a non-string `description`, a string `allow_network`, a
//! non-table `[capabilities]` coerced or defaulted away leaves
//! every typed field plausible and raw-vs-typed fidelity comparing
//! `None` to `None`).
//!
//! The serde spelling is a twin surface the manifest path itself
//! never exercises: `deserialize_permissions` goes through
//! `permission_from_str`, so a `#[serde(alias = "cart-read")]` (or a
//! rename) on a variant would leave manifest parsing, `Display`, and
//! the reference all green while a second accepted spelling existed
//! for any other serde consumer. The completeness check therefore
//! also pins each variant's serde serialisation to its canonical
//! name, its serde deserialisation back, and refusal of the
//! kebab-case alias by both serde and `permission_from_str`, for
//! every allowlisted name (the corpus seed only spells one alias).
//!
//! The permission allowlist is also checked for completeness, not
//! only for the spellings an input happens to declare: five of the
//! nine canonical permissions appeared in no corpus seed, so a
//! regression dropping one from permission_from_str (while
//! ALL_PERMISSION_NAMES still listed it) passed corpus replay
//! untouched, and blind mutation is unlikely to synthesise the exact
//! spelling. The oracle therefore asserts every listed name is
//! distinct, round-trips, and is accepted in both the single-string
//! and array declaration forms on every run; the count pin forces a
//! new permission to extend the valid-all-permissions seed.
//!
//! The reference verdict only bites on inputs that reach it. A
//! foreign-claim or alias regression — a `database_namespace` field
//! borrowed from the kernel module manifest, kebab/camel spellings
//! of the underscore fields, a kernel-shaped `permissions` array, a
//! foreign permission such as `sales:void` or a wildcard — is
//! refused by the reference, but blind mutation of a seed is
//! unlikely to synthesise the exact foreign spelling inside an
//! otherwise-valid manifest, so the regression would pass corpus
//! replay untouched (the same hole the permission completeness
//! check closes for allowlisted names). Fixed door probes therefore
//! assert refusal of each foreign/alias spelling on every run, and
//! acceptance of a CRLF manifest (a Windows-authored `plugin.toml`
//! is a real input shape no seed spelled; the corpus carries one
//! now, byte-exact under the corpus-local `-text` attribute).
//!
//! Deliberately NOT asserted: script path shape. `validate()` does
//! not check declared script paths — the loader's
//! `resolve_plugin_scripts` rejects absolute/traversal paths when it
//! resolves them (PLG-02) — so a manifest declaring `../evil.lua` is
//! accepted here by design and refused at load. Asserting otherwise
//! would crash on documented behaviour, not on a defect. Driver paths
//! get no such pass: any `drivers` entry at all refuses (see above),
//! whatever its shape — an empty-string entry included. Duplicate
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
use kasirmu_plugin::manifest::{
    ALL_PERMISSION_NAMES, Permission, PluginManifest, permission_from_str,
};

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
            // semver stores core components as u64 and refuses larger
            // numerals; without this bound the oracle would wave
            // through an overflow version if validate() regressed.
            && part.parse::<u64>().is_ok()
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
                // NOTE: no u64 bound here — semver stores
                // prerelease identifiers as strings and accepts
                // numeric ones past u64::MAX (corpus seed
                // valid-version-prerelease-huge-numeric), unlike
                // the u64 core components above.
            })
        {
            return false;
        }
    }
    true
}

/// Every key in a raw TOML table must be a schema field. This is the
/// `deny_unknown_fields` census: dotted keys and inline tables are
/// normalised into nested tables by the raw parse, so no spelling of
/// an unknown field can hide from it.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn assert_keys_subset(table: &toml::Table, allowed: &[&str], what: &str) {
    for key in table.keys() {
        assert!(
            allowed.contains(&key.as_str()),
            "accepted manifest carries unknown {what} field {key:?}"
        );
    }
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
fn raw_str<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
    table.get(key).and_then(|value| value.as_str())
}

/// Raw string-array field, defaulting to empty when absent (matching
/// the `#[serde(default)]` capability lists). A non-string element in
/// an accepted manifest is itself a fidelity violation.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn raw_str_vec(table: &toml::Table, key: &str) -> Vec<String> {
    match table.get(key) {
        None => Vec::new(),
        Some(value) => value
            .as_array()
            .unwrap_or_else(|| panic!("accepted manifest field {key:?} is not an array"))
            .iter()
            .map(|element| {
                element
                    .as_str()
                    .unwrap_or_else(|| {
                        panic!("accepted manifest field {key:?} has a non-string element")
                    })
                    .to_owned()
            })
            .collect(),
    }
}

/// Boolean form of the key census for the reference verdict.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn keys_subset(table: &toml::Table, allowed: &[&str]) -> bool {
    table.keys().all(|key| allowed.contains(&key.as_str()))
}

/// Reference string-array field: absent is the empty list (the
/// `#[serde(default)]` capability lists); present-but-not-an-array
/// or a non-string element is a refusal (`None`).
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_str_vec<'a>(table: &'a toml::Table, key: &str) -> Option<Vec<&'a str>> {
    match table.get(key) {
        None => Some(Vec::new()),
        Some(value) => value
            .as_array()?
            .iter()
            .map(|element| element.as_str())
            .collect(),
    }
}

/// The `[plugin]` table verdict of [`reference_accepts`], extracted
/// for RS-R1000 complexity.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_plugin_accepts(root: &toml::Table) -> bool {
    // [plugin]: required table; name/version required strings;
    // optional metadata absent or a string (a present non-string is
    // a refusal, never a silent drop to `None`).
    let Some(plugin) = root.get("plugin").and_then(|value| value.as_table()) else {
        return false;
    };
    if !keys_subset(
        plugin,
        &["name", "version", "description", "author", "license"],
    ) {
        return false;
    }
    let (Some(name), Some(version)) = (raw_str(plugin, "name"), raw_str(plugin, "version")) else {
        return false;
    };
    for key in ["description", "author", "license"] {
        if let Some(value) = plugin.get(key) {
            if value.as_str().is_none() {
                return false;
            }
        }
    }
    let valid_id = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !valid_id || !is_strict_semver(version) {
        return false;
    }
    true
}

/// The `[capabilities]` table verdict of [`reference_accepts`],
/// extracted for RS-R1000 complexity.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_capabilities_accepts(root: &toml::Table) -> bool {
    // [capabilities]: absent, or a table of string arrays within the
    // declaration caps, hook names in shape. A present non-table
    // (string, array, integer) refuses; it must not default away.
    let empty = toml::Table::new();
    let capabilities = match root.get("capabilities") {
        None => &empty,
        Some(value) => match value.as_table() {
            Some(table) => table,
            None => return false,
        },
    };
    if !keys_subset(capabilities, &["scripts", "drivers", "hooks"]) {
        return false;
    }
    let (Some(scripts), Some(drivers), Some(hooks)) = (
        reference_str_vec(capabilities, "scripts"),
        reference_str_vec(capabilities, "drivers"),
        reference_str_vec(capabilities, "hooks"),
    ) else {
        return false;
    };
    if scripts.len() > 64 || drivers.len() > 64 || hooks.len() > 128 {
        return false;
    }
    // Native drivers fail closed: the host loads no declared driver
    // and the signature digest does not cover the declaration, so
    // `validate()` refuses every non-empty list — an empty-string
    // entry is still an entry. (After the count cap, mirroring
    // production's refusal order; the verdict is the same either way.)
    if !drivers.is_empty() {
        return false;
    }
    if hooks.iter().any(|hook| {
        hook.is_empty()
            || hook.len() > 128
            || !hook.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
            })
    }) {
        return false;
    }
    true
}

/// The `[permissions]` table verdict of [`reference_accepts`],
/// extracted for RS-R1000 complexity.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_permissions_accepts(root: &toml::Table) -> bool {
    let empty = toml::Table::new();
    // [permissions]: absent, or a table; allow flags absent or the
    // boolean `false` (a string/integer spelling refuses, `true`
    // fails closed); required_permissions a single known spelling or
    // an array of known spellings within the cap.
    let permissions = match root.get("permissions") {
        None => &empty,
        Some(value) => match value.as_table() {
            Some(table) => table,
            None => return false,
        },
    };
    if !keys_subset(
        permissions,
        &[
            "allow_network",
            "allow_filesystem",
            "allow_http",
            "required_permissions",
        ],
    ) {
        return false;
    }
    for key in ["allow_network", "allow_filesystem", "allow_http"] {
        if let Some(value) = permissions.get(key) {
            if value.as_bool() != Some(false) {
                return false;
            }
        }
    }
    let declared: Vec<&str> = match permissions.get("required_permissions") {
        None => Vec::new(),
        Some(toml::Value::String(single)) => vec![single.as_str()],
        Some(_) => match reference_str_vec(permissions, "required_permissions") {
            Some(list) => list,
            None => return false,
        },
    };
    declared.len() <= 64
        && declared
            .iter()
            .all(|spelling| ALL_PERMISSION_NAMES.contains(spelling))
}

/// Independent reference verdict, re-derived from the raw TOML value
/// alone (see module docs): `true` iff the loader contract —
/// `toml::from_str::<PluginManifest>` plus `validate()` — must
/// accept this text. Every rule mirrors a documented schema or
/// `validate()` rule; nothing here calls the code under test, so a
/// regression on either side (over- or under-rejection) diverges.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn reference_accepts(text: &str) -> bool {
    let Ok(raw) = toml::from_str::<toml::Value>(text) else {
        return false;
    };
    let Some(root) = raw.as_table() else {
        return false;
    };
    if !keys_subset(root, &["plugin", "capabilities", "permissions"]) {
        return false;
    }
    reference_plugin_accepts(root)
        && reference_capabilities_accepts(root)
        && reference_permissions_accepts(root)
}

/// Permission-allowlist completeness (see module docs): every name in
/// ALL_PERMISSION_NAMES must be distinct, round-trip through
/// permission_from_str/Display, and be accepted by the real
/// parse+validate path in both declaration forms. Without this, a
/// permission no seed declares could be dropped from the parser
/// while the reference (which trusts the same list) and the corpus
/// both stay green.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn assert_permission_allowlist_complete() {
    assert_eq!(
        ALL_PERMISSION_NAMES.len(),
        9,
        "permission allowlist changed: extend corpus seed valid-all-permissions"
    );
    for (index, name) in ALL_PERMISSION_NAMES.iter().enumerate() {
        assert!(
            !ALL_PERMISSION_NAMES[..index].contains(name),
            "duplicate permission name in allowlist: {name:?}"
        );
        let permission = permission_from_str(name)
            .unwrap_or_else(|| panic!("allowlisted permission does not parse: {name:?}"));
        assert_eq!(
            permission.to_string(),
            *name,
            "allowlisted permission Display diverged: {name:?}"
        );
        // Serde twin (see module docs): canonical spelling only, in
        // both directions, and the kebab-case alias refused by serde
        // and by permission_from_str alike.
        assert_eq!(
            serde_json::to_string(&permission).expect("permission serialises"),
            format!("{name:?}"),
            "allowlisted permission serde spelling diverged: {name:?}"
        );
        assert_eq!(
            serde_json::from_str::<Permission>(&format!("{name:?}"))
                .unwrap_or_else(|error| panic!("canonical permission {name:?} refused: {error}")),
            permission,
            "allowlisted permission serde round-trip diverged: {name:?}"
        );
        let alias = name.replace(':', "-");
        assert!(
            permission_from_str(&alias).is_none(),
            "kebab-case permission alias accepted: {alias:?}"
        );
        assert!(
            serde_json::from_str::<Permission>(&format!("{alias:?}")).is_err(),
            "kebab-case permission alias accepted by serde: {alias:?}"
        );
        let single = format!(
            "[plugin]\nname = \"x\"\nversion = \"1.0.0\"\n[permissions]\nrequired_permissions = {name:?}\n"
        );
        let manifest = toml::from_str::<PluginManifest>(&single)
            .unwrap_or_else(|error| panic!("single-string permission {name:?} refused: {error}"));
        manifest
            .validate()
            .unwrap_or_else(|error| panic!("single-string permission {name:?} invalid: {error}"));
        assert_eq!(
            manifest.permissions.required_permissions,
            [permission],
            "single-string permission {name:?} parsed to a different permission"
        );
    }
    let declared = ALL_PERMISSION_NAMES
        .iter()
        .map(|name| format!("{name:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let array = format!(
        "[plugin]\nname = \"x\"\nversion = \"1.0.0\"\n[permissions]\nrequired_permissions = [{declared}]\n"
    );
    let manifest = toml::from_str::<PluginManifest>(&array)
        .expect("array form declaring every permission must parse");
    manifest
        .validate()
        .expect("array form declaring every permission must validate");
    let parsed: Vec<String> = manifest
        .permissions
        .required_permissions
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        parsed, ALL_PERMISSION_NAMES,
        "array form must preserve every declared permission in order"
    );
}

/// Foreign-claim and alias door probes (see module docs): spellings
/// from the kernel module manifest (`database_namespace`, `id`,
/// `dependencies`, array-shaped `capabilities`/`permissions`,
/// foreign permissions), kebab/camel aliases of the underscore
/// fields, case-variant keys, and host-version claims must all
/// refuse — never be silently ignored or mapped onto a real field.
/// Each probe is an otherwise-valid manifest, so acceptance can
/// only mean the foreign spelling itself was honoured. The CRLF
/// probe pins the other direction: line-ending shape alone must
/// not refuse a valid manifest.
#[cfg(feature = "kasirmu-plugin-fuzz")]
fn assert_manifest_door_probes() {
    const BASE: &str = "[plugin]\nname = \"x\"\nversion = \"1.0.0\"\n";
    let refused: &[(&str, String)] = &[
        (
            "top database_namespace",
            format!("database_namespace = \"plugin_x_\"\n{BASE}"),
        ),
        (
            "plugin database_namespace",
            format!("{BASE}database_namespace = \"plugin_x_\"\n"),
        ),
        (
            "capabilities database_namespace",
            format!("{BASE}[capabilities]\ndatabase_namespace = \"plugin_x_\"\n"),
        ),
        (
            "permissions database_namespace",
            format!("{BASE}[permissions]\ndatabase_namespace = \"plugin_x_\"\n"),
        ),
        ("top id", format!("id = \"x\"\n{BASE}")),
        (
            "top dependencies",
            format!("dependencies = [\"sales\"]\n{BASE}"),
        ),
        (
            "kernel capabilities array",
            format!("capabilities = [\"read:inventory\"]\n{BASE}"),
        ),
        (
            "kernel permissions array",
            format!("permissions = [\"sales:void\"]\n{BASE}"),
        ),
        (
            "foreign permission",
            format!("{BASE}[permissions]\nrequired_permissions = [\"sales:void\"]\n"),
        ),
        (
            "foreign permission single",
            format!("{BASE}[permissions]\nrequired_permissions = \"sales:void\"\n"),
        ),
        (
            "wildcard permission",
            format!("{BASE}[permissions]\nrequired_permissions = [\"cart:*\"]\n"),
        ),
        (
            "star permission",
            format!("{BASE}[permissions]\nrequired_permissions = [\"*\"]\n"),
        ),
        (
            "kebab required-permissions",
            format!("{BASE}[permissions]\nrequired-permissions = [\"cart:read\"]\n"),
        ),
        (
            "camel requiredPermissions",
            format!("{BASE}[permissions]\nrequiredPermissions = [\"cart:read\"]\n"),
        ),
        (
            "kebab allow-network",
            format!("{BASE}[permissions]\nallow-network = false\n"),
        ),
        (
            "camel allowNetwork",
            format!("{BASE}[permissions]\nallowNetwork = false\n"),
        ),
        (
            "kebab allow-filesystem",
            format!("{BASE}[permissions]\nallow-filesystem = false\n"),
        ),
        (
            "kebab allow-http",
            format!("{BASE}[permissions]\nallow-http = false\n"),
        ),
        (
            "case-variant section",
            "[Plugin]\nname = \"x\"\nversion = \"1.0.0\"\n".to_owned(),
        ),
        (
            "case-variant name key",
            "[plugin]\nName = \"x\"\nversion = \"1.0.0\"\n".to_owned(),
        ),
        (
            "case-variant allow flag",
            format!("{BASE}[permissions]\nALLOW_NETWORK = true\n"),
        ),
        (
            "declared native driver",
            format!("{BASE}[capabilities]\ndrivers = [\"printer.so\"]\n"),
        ),
        (
            "empty-string native driver",
            format!("{BASE}[capabilities]\ndrivers = [\"\"]\n"),
        ),
        ("api_version claim", format!("{BASE}api_version = 1\n")),
        (
            "min_host_version claim",
            format!("{BASE}min_host_version = \"1.0.0\"\n"),
        ),
    ];
    for (label, text) in refused {
        assert!(
            !reference_accepts(text),
            "reference accepts foreign/alias probe {label}: {text:?}"
        );
        let accepted = toml::from_str::<PluginManifest>(text)
            .is_ok_and(|manifest| manifest.validate().is_ok());
        assert!(!accepted, "foreign/alias probe accepted: {label}: {text:?}");
    }
    let crlf = BASE.replace('\n', "\r\n");
    assert!(reference_accepts(&crlf), "reference refuses CRLF manifest");
    let manifest = toml::from_str::<PluginManifest>(&crlf).expect("CRLF manifest must parse");
    manifest.validate().expect("CRLF manifest must validate");
    assert_eq!(manifest.plugin.name, "x");
}

#[cfg(feature = "kasirmu-plugin-fuzz")]
fuzz_target!(|data: &[u8]| {
    assert_permission_allowlist_complete();
    assert_manifest_door_probes();
    if data.len() > 256 * 1024 {
        return;
    }
    // Manifests are TOML text; non-UTF-8 bytes are simply not manifests.
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    // Exact verdict, both ways (see module docs): the reference
    // re-derives accept/refuse from the raw value, so an
    // over-rejection of a valid manifest and a silent type-drop
    // acceptance both crash here instead of returning early.
    let expected = reference_accepts(text);
    let manifest = match toml::from_str::<PluginManifest>(text) {
        Ok(manifest) if manifest.validate().is_ok() => manifest,
        _ => {
            assert!(
                !expected,
                "reference accepts but parse+validate refused: {text:?}"
            );
            return;
        }
    };
    assert!(
        expected,
        "parse+validate accepted but reference refuses: {text:?}"
    );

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
    // Native drivers fail closed (see module docs): an accepted
    // manifest declares none, whatever the entry's shape.
    assert!(
        manifest.capabilities.drivers.is_empty(),
        "accepted manifest declares native drivers: {:?}",
        manifest.capabilities.drivers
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

    // Raw-vs-typed fidelity and the unknown-field census (see module
    // docs). The typed manifest alone cannot show a silently dropped
    // unknown field or a dropped/normalised declared value.
    let raw: toml::Value =
        toml::from_str(text).expect("accepted manifest must re-parse as a raw TOML value");
    let root = raw
        .as_table()
        .expect("accepted manifest root must be a TOML table");
    assert_keys_subset(
        root,
        &["plugin", "capabilities", "permissions"],
        "top-level",
    );

    let plugin = root
        .get("plugin")
        .and_then(|value| value.as_table())
        .expect("accepted manifest must carry a [plugin] table");
    assert_keys_subset(
        plugin,
        &["name", "version", "description", "author", "license"],
        "plugin",
    );
    assert_eq!(raw_str(plugin, "name"), Some(name.as_str()));
    assert_eq!(
        raw_str(plugin, "version"),
        Some(manifest.plugin.version.as_str())
    );
    assert_eq!(
        raw_str(plugin, "description"),
        manifest.plugin.description.as_deref()
    );
    assert_eq!(raw_str(plugin, "author"), manifest.plugin.author.as_deref());
    assert_eq!(
        raw_str(plugin, "license"),
        manifest.plugin.license.as_deref()
    );

    let empty = toml::Table::new();
    let capabilities = root
        .get("capabilities")
        .and_then(|value| value.as_table())
        .unwrap_or(&empty);
    assert_keys_subset(
        capabilities,
        &["scripts", "drivers", "hooks"],
        "capabilities",
    );
    assert_eq!(
        raw_str_vec(capabilities, "scripts"),
        manifest.capabilities.scripts
    );
    assert_eq!(
        raw_str_vec(capabilities, "drivers"),
        manifest.capabilities.drivers
    );
    assert_eq!(
        raw_str_vec(capabilities, "hooks"),
        manifest.capabilities.hooks
    );

    let permissions = root
        .get("permissions")
        .and_then(|value| value.as_table())
        .unwrap_or(&empty);
    assert_keys_subset(
        permissions,
        &[
            "allow_network",
            "allow_filesystem",
            "allow_http",
            "required_permissions",
        ],
        "permissions",
    );
    for (key, typed) in [
        ("allow_network", manifest.permissions.allow_network),
        ("allow_filesystem", manifest.permissions.allow_filesystem),
        ("allow_http", manifest.permissions.allow_http),
    ] {
        assert_eq!(
            permissions
                .get(key)
                .and_then(|value| value.as_bool())
                .unwrap_or(false),
            typed,
            "accepted manifest allow flag {key} diverged from raw input"
        );
    }
    // Declared permission spellings, in order, exactly as written:
    // a deserializer that silently dropped an unknown spelling (or
    // mapped it to a known one) diverges here even though every
    // surviving typed permission round-trips.
    let raw_permissions: Vec<String> = match permissions.get("required_permissions") {
        None => Vec::new(),
        Some(toml::Value::String(single)) => vec![single.clone()],
        Some(_) => raw_str_vec(permissions, "required_permissions"),
    };
    let typed_permissions: Vec<String> = manifest
        .permissions
        .required_permissions
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        raw_permissions, typed_permissions,
        "accepted manifest permissions diverged from declared spellings"
    );
});

#[cfg(not(feature = "kasirmu-plugin-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-plugin-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-plugin-fuzz manifest_parse
});
