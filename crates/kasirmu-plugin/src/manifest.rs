/*
last audited 25-07-26 by RSA-Agent (kasirmu-plugin slice A: manifest deep read)
crate: kasirmu-plugin | status: SAFE | lint: CLEAN
findings: exemplary — PLG-08 deny_unknown_fields on every manifest section (typos fail loudly); typed kebab-case Permission enum with fail-closed permission_from_str; kebab-case name charset/length validation; strict SemVer version check
next: none | perf: N/A
*/
use serde::Deserialize;
use std::io::Read as _;
use std::path::Path;

use crate::error::PluginError;

/// Largest plugin sidecar file (manifest, grants, signature) any reader
/// will buffer, in bytes (256 KiB). Real files are a few hundred bytes to
/// a few KiB; past this the file is padding, refused during the read.
pub(crate) const MAX_PLUGIN_SIDECAR_BYTES: u64 = 256 * 1024;

/// Read a plugin sidecar text file with [`MAX_PLUGIN_SIDECAR_BYTES`]
/// applied during the read. `what` names the file kind for the error;
/// callers map the error into their own variant. Callers for whom an
/// absent file is legitimate (grants, signature) stat first.
pub(crate) fn read_sidecar_bounded(path: &Path, what: &str) -> Result<String, PluginError> {
    let file = open_without_blocking(path)
        .map_err(|e| PluginError::Manifest(format!("cannot read {what} {path:?}: {e}")))?;
    // Refuse non-regular files (FIFO, device, directory) on the opened
    // handle: reading one could block forever (a FIFO with no writer)
    // or stream without bound, and a sidecar is by definition a plain
    // file. The non-blocking open above is what makes this check
    // reachable for a FIFO instead of hanging inside `open`.
    let is_file = file
        .metadata()
        .map(|meta| meta.is_file())
        .map_err(|e| PluginError::Manifest(format!("cannot read {what} {path:?}: {e}")))?;
    if !is_file {
        return Err(PluginError::Manifest(format!(
            "cannot read {what} {path:?}: not a regular file"
        )));
    }
    let mut bytes = Vec::new();
    file.take(MAX_PLUGIN_SIDECAR_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| PluginError::Manifest(format!("cannot read {what} {path:?}: {e}")))?;
    if bytes.len() as u64 > MAX_PLUGIN_SIDECAR_BYTES {
        return Err(PluginError::Manifest(format!(
            "{what} {path:?} exceeds the maximum size ({MAX_PLUGIN_SIDECAR_BYTES} bytes)"
        )));
    }
    String::from_utf8(bytes)
        .map_err(|e| PluginError::Manifest(format!("{what} {path:?} is not valid UTF-8: {e}")))
}

/// Whether a directory entry exists at `path`, judged on the entry
/// itself rather than its target.
///
/// `Path::exists` follows symlinks, so a dangling symlink reads as
/// absent. For plugin trust material that distinction is the whole
/// decision: a broken `plugin.toml` / grants / signature link is a
/// broken install that must refuse loudly, while a genuinely absent
/// entry is the legitimate no-plugin / no-grants / unsigned state
/// each caller handles. Only `NotFound` means absent; any other
/// metadata failure is an error the caller must surface, never a
/// silent "not there".
pub(crate) fn path_entry_present(path: &Path) -> std::io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// Open `path` read-only without ever blocking in `open`.
///
/// On Unix a plain `File::open` of a FIFO waits for a writer, so a
/// non-regular file planted where a plugin sidecar or script belongs
/// would hang plugin load before any refusal could run. `O_NONBLOCK`
/// makes the open return immediately; the caller then refuses
/// anything that is not a regular file on the opened handle, which
/// also closes the stat-then-swap window a pre-open check alone
/// would leave. For regular files the flag has no effect on reads.
/// The flag value is spelled per-OS because this crate carries no
/// `libc` dependency; unlisted Unixes fall back to a plain open and
/// rely on the caller's regular-file check.
pub(crate) fn open_without_blocking(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        #[cfg(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        const O_NONBLOCK: i32 = 0x0004;
        #[cfg(any(target_os = "linux", target_os = "android"))]
        const O_NONBLOCK: i32 = 0o4000;
        #[cfg(not(any(
            target_os = "macos",
            target_os = "ios",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly",
            target_os = "linux",
            target_os = "android"
        )))]
        const O_NONBLOCK: i32 = 0;
        options.custom_flags(O_NONBLOCK);
    }
    options.open(path)
}

/// A plugin manifest (`plugin.toml`).
///
/// `deny_unknown_fields` (PLG-08 tail): a typo'd field name — e.g.
/// `required_permissionss` or `cappabilities` — must fail loudly at load
/// instead of being silently dropped and changing the manifest author's
/// intent without anyone noticing.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginManifest {
    /// Plugin metadata (name, version, etc.).
    pub plugin: PluginMeta,
    /// Declared plugin capabilities.
    #[serde(default)]
    pub capabilities: PluginCapabilities,
    /// Sandbox permission settings.
    #[serde(default)]
    pub permissions: PluginPermissions,
}

/// Metadata section of a plugin manifest.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginMeta {
    /// Plugin name (must be unique).
    pub name: String,
    /// Plugin version (semver string).
    pub version: String,
    /// Optional human-readable description.
    pub description: Option<String>,
    /// Optional plugin author.
    pub author: Option<String>,
    /// Optional license identifier.
    pub license: Option<String>,
}

/// Declared capabilities of a plugin.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginCapabilities {
    /// Script files to load into the Lua sandbox.
    #[serde(default)]
    pub scripts: Vec<String>,
    /// Native driver modules to load.
    #[serde(default)]
    pub drivers: Vec<String>,
    /// Hook names this plugin registers.
    #[serde(default)]
    pub hooks: Vec<String>,
}

/// A typed permission that a plugin can declare.
///
/// See [`PluginPermissions::required_permissions`] for the full list of
/// allowed values. Each permission governs access to a specific POS domain.
/// The serde name of each variant is its canonical `domain:action`
/// permission name -- the same spelling `Display`, [`permission_from_str`],
/// the grants file and the signed digest use. A derived kebab-case name
/// (`cart-read`) would be a second accepted spelling that every other
/// parser refuses, so the names are pinned per variant instead.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Permission {
    /// Read cart contents and prices.
    #[serde(rename = "cart:read")]
    CartRead,
    /// Modify cart totals (apply discounts).
    #[serde(rename = "cart:write")]
    CartWrite,
    /// Read tax rates and configuration.
    #[serde(rename = "tax:read")]
    TaxRead,
    /// Override line tax rates via the legacy `calc_line_tax` hook.
    /// Separate from `tax:read`: reading rates must not arm a plugin to
    /// zero them.
    #[serde(rename = "tax:write")]
    TaxWrite,
    /// Read inventory stock levels.
    #[serde(rename = "inventory:read")]
    InventoryRead,
    /// Write inventory stock levels (adjust stock).
    #[serde(rename = "inventory:write")]
    InventoryWrite,
    /// Read reporting/analytics data.
    #[serde(rename = "reporting:read")]
    ReportingRead,
    /// Access system time (non-sensitive).
    #[serde(rename = "system:time")]
    SystemTime,
    /// Write log entries.
    #[serde(rename = "log:write")]
    LogWrite,
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CartRead => write!(f, "cart:read"),
            Self::CartWrite => write!(f, "cart:write"),
            Self::TaxRead => write!(f, "tax:read"),
            Self::TaxWrite => write!(f, "tax:write"),
            Self::InventoryRead => write!(f, "inventory:read"),
            Self::InventoryWrite => write!(f, "inventory:write"),
            Self::ReportingRead => write!(f, "reporting:read"),
            Self::SystemTime => write!(f, "system:time"),
            Self::LogWrite => write!(f, "log:write"),
        }
    }
}

/// Sanity-check that a string value is a known permission name.
/// Returns `None` for unrecognised values. Callers must treat `None` as a
/// hard rejection (PLG-08): the manifest deserialiser errors out with the
/// unknown value so intent is never silently changed.
pub fn permission_from_str(s: &str) -> Option<Permission> {
    match s {
        "cart:read" => Some(Permission::CartRead),
        "cart:write" => Some(Permission::CartWrite),
        "tax:read" => Some(Permission::TaxRead),
        "tax:write" => Some(Permission::TaxWrite),
        "inventory:read" => Some(Permission::InventoryRead),
        "inventory:write" => Some(Permission::InventoryWrite),
        "reporting:read" => Some(Permission::ReportingRead),
        "system:time" => Some(Permission::SystemTime),
        "log:write" => Some(Permission::LogWrite),
        _ => None,
    }
}

/// All recognised permission names, used for actionable error diagnostics.
pub const ALL_PERMISSION_NAMES: &[&str] = &[
    "cart:read",
    "cart:write",
    "tax:read",
    "tax:write",
    "inventory:read",
    "inventory:write",
    "reporting:read",
    "system:time",
    "log:write",
];

/// Deserialize a single permission or a list of permissions from TOML.
/// Supports both single-string and array-of-strings forms.
fn deserialize_permissions<'de, D>(deserializer: D) -> Result<Vec<Permission>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de;

    // Try array first, then single string.
    struct PermVisitor;

    impl PermVisitor {
        fn unknown<E: de::Error>(v: &str) -> E {
            de::Error::custom(format!(
                "unknown permission '{v}' — recognised permissions: {}",
                ALL_PERMISSION_NAMES.join(", ")
            ))
        }
    }

    impl<'de> de::Visitor<'de> for PermVisitor {
        type Value = Vec<Permission>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a permission string or array of permission strings")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Vec<Permission>, E> {
            permission_from_str(v)
                .map(|p| vec![p])
                .ok_or_else(|| Self::unknown(v))
        }

        fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Vec<Permission>, A::Error> {
            let mut perms = Vec::new();
            while let Some(val) = seq.next_element::<String>()? {
                match permission_from_str(&val) {
                    Some(p) => perms.push(p),
                    None => return Err(Self::unknown(&val)),
                }
            }
            Ok(perms)
        }
    }

    deserializer.deserialize_any(PermVisitor)
}

/// Sandbox permissions for a plugin.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginPermissions {
    /// Whether the plugin may make network requests.
    #[serde(default)]
    pub allow_network: bool,
    /// Whether the plugin may access the filesystem.
    #[serde(default)]
    pub allow_filesystem: bool,
    /// Whether the plugin may send HTTP requests.
    #[serde(default)]
    pub allow_http: bool,
    /// Declared permissions this plugin needs (e.g., `["cart:read", "cart:write"]`).
    /// Deserialisation fails with an actionable error if any permission is
    /// not recognised (PLG-08) — unknown intent is never silently dropped.
    #[serde(default, deserialize_with = "deserialize_permissions")]
    pub required_permissions: Vec<Permission>,
}

impl PluginManifest {
    /// Load a manifest from a `plugin.toml` file, validating the schema
    /// (PLG-08): plugin ID format, strict SemVer, and hook-name shape.
    pub fn load(path: &Path) -> Result<Self, PluginError> {
        let content = read_sidecar_bounded(path, "plugin manifest")?;
        let manifest: Self = toml::from_str(&content)
            .map_err(|e| PluginError::Manifest(format!("invalid manifest {path:?}: {e}")))?;
        manifest.validate()?;
        Ok(manifest)
    }

    /// Validate the manifest against the documented plugin schema (PLG-08).
    ///
    /// Checks plugin ID format (kebab-case, 1–64 chars), strict SemVer, and
    /// hook-name shape. Unknown permissions are already rejected during
    /// deserialisation with an actionable diagnostic.
    pub fn validate(&self) -> Result<(), PluginError> {
        let name = &self.plugin.name;

        // Plugin ID: lowercase letters/digits/hyphens, must start with a
        // lowercase letter or digit, max 64 chars (kebab-case convention).
        let valid_id = !name.is_empty()
            && name.len() <= 64
            && name
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if !valid_id {
            return Err(PluginError::Manifest(format!(
                "plugin name '{name}' is invalid — use lowercase letters, digits \
                 and hyphens (kebab-case, max 64 chars)"
            )));
        }

        // Version: strict SemVer (e.g. `1.0.0`, `1.2.3-beta.1`).
        semver::Version::parse(&self.plugin.version).map_err(|e| {
            PluginError::Manifest(format!(
                "plugin '{name}' has invalid version '{}': {e}",
                self.plugin.version
            ))
        })?;

        // ── Unsupported capability flags fail closed (C2) ──────────────
        // allow_network / allow_filesystem / allow_http are deserialised but
        // nothing in the runtime enforces them, so a manifest setting one is
        // declaring an intent the host cannot honour. Accepting it silently
        // would imply a protection that does not exist — reject the plugin
        // instead, naming the flags so the author can remove them.
        let unsupported: Vec<&str> = [
            ("allow_network", self.permissions.allow_network),
            ("allow_filesystem", self.permissions.allow_filesystem),
            ("allow_http", self.permissions.allow_http),
        ]
        .into_iter()
        .filter(|(_, declared)| *declared)
        .map(|(flag, _)| flag)
        .collect();
        if !unsupported.is_empty() {
            return Err(PluginError::Manifest(format!(
                concat!(
                    "plugin '{name}' declares unsupported capability flag(s): {} — the host does ",
                    "not implement network, filesystem or HTTP access, so they cannot be granted. ",
                    "Remove them from [permissions]."
                ),
                unsupported.join(", "),
                name = name,
            )));
        }

        // Declaration counts are capped: a manifest is untrusted input and
        // each declared script/driver/hook/permission becomes loader work.
        for (what, count, cap) in [
            ("scripts", self.capabilities.scripts.len(), 64usize),
            ("drivers", self.capabilities.drivers.len(), 64),
            ("hooks", self.capabilities.hooks.len(), 128),
            (
                "required_permissions",
                self.permissions.required_permissions.len(),
                64,
            ),
        ] {
            if count > cap {
                return Err(PluginError::Manifest(format!(
                    "plugin '{name}' declares {count} {what}, which exceeds the maximum of {cap}"
                )));
            }
        }

        // Native drivers fail closed, like the unsupported flags above:
        // nothing in the host loads a declared driver, and the signature
        // digest does not cover the declaration, so accepting it would
        // both imply native code runs when none does and let a signed
        // plugin gain a drivers entry after signing. Refuse until a
        // loader exists and the digest covers it. (After the count caps
        // so an over-cap list still reports the cap.)
        if !self.capabilities.drivers.is_empty() {
            return Err(PluginError::Manifest(format!(
                "plugin '{name}' declares native drivers ({}), which the host does not \
                 load — remove drivers from [capabilities]",
                self.capabilities.drivers.join(", ")
            )));
        }

        // Hook names: non-empty, safe identifier characters.
        for hook in &self.capabilities.hooks {
            let valid_hook = !hook.is_empty()
                && hook.len() <= 128
                && hook.chars().all(|c| {
                    c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '_' | '-')
                });
            if !valid_hook {
                return Err(PluginError::Manifest(format!(
                    "plugin '{name}' declares invalid hook name '{hook}' — use lowercase \
                     letters, digits, dots, underscores or hyphens"
                )));
            }
        }

        Ok(())
    }
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
