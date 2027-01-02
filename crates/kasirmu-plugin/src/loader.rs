/*
last audited 25-07-26 by RSA-Agent (kasirmu-plugin slice A: loader deep read)
crate: kasirmu-plugin | status: SAFE | lint: CLEAN
findings: exemplary — PLG-02 script resolution: structural rejection of absolute/drive/UNC/dotdot and non-canonical paths, canonical containment check defeats symlink escape (in-directory symlinks permitted as documented), optional scripts tolerated, regular-file check; documented asymmetry: unsafe script path skips only that plugin (loud warn) while a manifest schema violation aborts the whole registry load (fail-closed, PLG-08 rationale: a typo must never look like loaded-and-doing-nothing)
next: none | perf: N/A
*/
use std::io::Read as _;
use std::path::{Path, PathBuf};

use crate::error::PluginError;
use crate::manifest::{PluginManifest, open_without_blocking, path_entry_present};
use crate::package::sanitise_entry_name;

/// Maximum allowable script file size (1 MiB) to guard against runaway allocations.
pub const MAX_SCRIPT_FILE_SIZE: u64 = 1024 * 1024;

/// Maximum plugins in one loaded set. The per-script cap above and
/// the per-manifest declaration caps (64 scripts) bound one plugin,
/// never the set: every script buffer is retained in memory and
/// signature verification runs only after the whole set is read, so
/// an unbounded plugin directory exhausts startup memory before any
/// authenticity gate can refuse it. 128 is far above any plausible
/// merchant rule set while keeping load/hook work bounded.
pub const MAX_PLUGINS: usize = 128;

/// Maximum aggregate script bytes retained across the loaded set,
/// mirroring the `.kasirpkg` total-uncompressed cap. Past it the
/// load refuses whole (degraded manager, checkout validation
/// closed) rather than silently dropping the excess plugins and
/// disarming their rules.
pub const MAX_TOTAL_SCRIPT_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum entries scanned in the plugins directory itself.
/// [`MAX_PLUGINS`] counts only plugins that load: junk entries,
/// manifest-less directories, and plugins skipped for unsafe
/// scripts never increment it, yet each still costs scan work
/// (stat per entry; manifest parse and script reads for skipped
/// plugins) before any signature gate can refuse the set. Without
/// an entry bound that pre-authentication work is unbounded. Past
/// the cap the load refuses whole rather than truncating the
/// scan: iteration order is filesystem order, so truncation could
/// silently drop a real plugin and disarm its rules. 1024 is 8x
/// the plugin cap, leaving ample room for the grants store and
/// stray files beside a full plugin set.
pub const MAX_PLUGIN_DIR_ENTRIES: usize = 1024;

/// One plugin script, read from disk exactly once.
///
/// The loader reads each declared script into `contents` at resolve
/// time, and every later stage — the content fingerprint
/// ([`hash_plugin_set`]), signature verification, and Lua execution —
/// consumes this buffer. Nothing re-reads `path` after the initial
/// read, so swapping the file on disk between verification and
/// execution cannot change what runs: the bytes that execute are the
/// bytes that were verified (loader TOCTOU). `path` is retained for
/// diagnostics only and must never be re-opened by a later stage.
#[derive(Debug, Clone)]
pub struct LoadedScript {
    /// Canonical path the script was read from (diagnostics only —
    /// see the struct docs; do not re-read it).
    pub path: PathBuf,
    /// Path relative to the plugin directory, `/`-separated on every
    /// platform. This is the name the signature digest covers: an
    /// absolute path would embed the install location and make a
    /// signature unverifiable on another machine.
    pub relative_path: String,
    /// The exact script bytes read at load time.
    pub contents: Vec<u8>,
}

/// A loaded plugin with its manifest and scripts.
#[derive(Debug, Clone)]
pub struct LoadedPlugin {
    /// The parsed plugin manifest.
    pub manifest: PluginManifest,
    /// Absolute path to the plugin directory.
    pub directory: PathBuf,
    /// Scripts found on disk that match the manifest, already read
    /// into memory (see [`LoadedScript`]).
    pub scripts: Vec<LoadedScript>,
}

/// A registry of all loaded plugins.
#[derive(Debug, Default)]
pub struct PluginRegistry {
    /// All loaded plugins.
    pub plugins: Vec<LoadedPlugin>,
}

impl PluginRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self { plugins: vec![] }
    }

    /// Returns `true` when no plugins are loaded.
    pub fn is_empty(&self) -> bool {
        self.plugins.is_empty()
    }

    /// Returns the number of loaded plugins.
    pub fn len(&self) -> usize {
        self.plugins.len()
    }
}

/// Content hash of a loaded plugin set (C2).
///
/// Covers the fields that determine behaviour: each plugin's id and declared
/// version, the granted permission set, and the contents of each script it
/// resolved. Recorded beside the runtime at load time so a later on-disk change
/// is detectable — see [`crate::manager::PluginManager::content_hash`].
///
/// The permission set is part of the fingerprint because it is the one field
/// that decides which `oz` bindings exist: `PluginManager::new` builds each
/// plugin's capability-gated `oz` table from exactly this list, so widening
/// `log:write` to `cart:write` changes what the plugin can do while leaving the
/// id, the version and every script byte identical. Hashing only the latter
/// three would report that escalation as an unchanged set.
///
/// It is hashed as a canonical **set** — sorted and deduplicated — because the
/// manager tests each permission independently, so the declared order and any
/// duplicate cannot change the granted bindings. Hashing the declared order
/// would report a behaviour-identical reorder as a change, the same false
/// positive the id-sort below exists to prevent.
///
/// Deliberately a non-cryptographic fingerprint, not a digest: its only job is
/// to detect that the bytes changed, never to authenticate them (signature
/// verification is out of scope for this step). Keeping it dependency-free
/// matters more than its collision resistance.
///
/// It is canonical over everything that is not behaviour, because the
/// manager logs it for comparison across restarts: plugins are hashed in
/// id order (registry order is directory-iteration order; the manager
/// id-sorts before executing hooks), and each script is named by its
/// plugin-relative path — the same name the signature digest covers —
/// never its canonical absolute path, which embeds the install location
/// and would read a moved-but-identical set as changed. Script order
/// within a plugin is NOT canonicalised: scripts execute into one shared
/// environment in declaration order, so reordering them is behaviour.
pub fn hash_plugin_set(registry: &PluginRegistry) -> u64 {
    use std::hash::{Hash, Hasher};

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    let mut plugins: Vec<&LoadedPlugin> = registry.plugins.iter().collect();
    plugins.sort_by(|a, b| {
        a.manifest
            .plugin
            .name
            .cmp(&b.manifest.plugin.name)
            .then_with(|| a.manifest.plugin.version.cmp(&b.manifest.plugin.version))
    });
    for plugin in plugins {
        plugin.manifest.plugin.name.hash(&mut hasher);
        plugin.manifest.plugin.version.hash(&mut hasher);

        // The granted permission set, canonicalised (see the doc comment).
        let mut granted: Vec<String> = plugin
            .manifest
            .permissions
            .required_permissions
            .iter()
            .map(ToString::to_string)
            .collect();
        granted.sort();
        granted.dedup();
        granted.hash(&mut hasher);

        for script in &plugin.scripts {
            script.relative_path.hash(&mut hasher);
            // The in-memory buffer, never a re-read: the fingerprint
            // identifies the bytes this runtime verified and executes,
            // so a later on-disk swap cannot make the recorded hash
            // describe different code than the code that ran.
            script.contents.hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Resolve and validate a plugin's declared script paths (PLG-02).
///
/// Every declared script is confined to its plugin directory:
///
/// - Structurally unsafe paths (absolute, drive/UNC prefixes, `..` components)
///   are rejected outright and fail the plugin. A redundant `./` prefix is
///   likewise rejected as a non-canonical path.
/// - Declared scripts that do not exist are tolerated (optional scripts, so a
///   missing file silently contributes nothing — matches prior behaviour).
/// - Existing entries must be regular files whose canonical path resolves
///   *inside* the canonical plugin directory. Symlinks/hardlinks that escape
///   the plugin directory fail the plugin; a symlink that stays inside the
///   plugin directory is permitted because the canonical containment check is
///   the authoritative boundary.
/// - One file may be declared only once, under any spelling:
///   the manager executes every resolved script, and re-running a chunk
///   creates a distinct closure, so a duplicated declaration (or a
///   symlink or hard-link alias of an already-declared script) would
///   register its `oz.on` handlers twice and fire them -- discount
///   included -- twice per event. That is an author error, refused
///   like a duplicate plugin id, not silently deduplicated: a signed
///   plugin's digest covers the declared list, so quietly dropping an
///   entry would surface as an unexplained signature failure instead.
///   Identity is the canonical path plus, on Unix, the file itself
///   (device/inode): hard-linked names have distinct canonical paths
///   for one inode, so path identity alone resolves both. (Windows
///   has no stable std file identity; the canonical-path check is
///   the residual there, as with the extraction hard-link refusal.)
///
/// Returns the resolved scripts — canonical path, plugin-relative
/// name, and the bytes read exactly once — on success, or an error
/// that should cause the whole plugin to be rejected.
fn resolve_plugin_scripts(
    plugin_dir: &Path,
    scripts: &[String],
) -> Result<Vec<LoadedScript>, PluginError> {
    let canonical_dir = std::fs::canonicalize(plugin_dir).map_err(|e| {
        PluginError::Manifest(format!(
            "cannot canonicalise plugin directory {}: {e}",
            plugin_dir.display()
        ))
    })?;

    let mut resolved: Vec<LoadedScript> = Vec::new();
    // File identities already declared, for the hard-link alias
    // shape the canonical-path check below cannot see.
    #[cfg(unix)]
    let mut seen_identities: Vec<(u64, u64)> = Vec::new();
    for script in scripts {
        // Structural check first: reject traversal / absolute / drive / UNC.
        let safe = sanitise_entry_name(script)
            .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;

        let joined = plugin_dir.join(&safe);
        if !joined.exists() {
            // Optional script — tolerated (contributes nothing).
            continue;
        }

        // Canonicalise and verify containment BEFORE reading: a symlink
        // pointing outside the plugin directory is rejected rather
        // than followed, and its target is never even opened.
        let canonical = std::fs::canonicalize(&joined)
            .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;
        if !canonical.starts_with(&canonical_dir) {
            return Err(PluginError::Manifest(format!(
                "script '{script}' resolves outside the plugin directory (symlink?)"
            )));
        }
        // Duplicate identity is the canonical path and (Unix) the
        // file itself, so an exact repeat, a symlink alias and a
        // hard-link alias of an already-declared script refuse alike
        // (see the fn docs: executing one file twice doubles its
        // handler registrations). Checked before the read so the
        // duplicate bytes are never retained.
        if resolved.iter().any(|loaded| loaded.path == canonical) {
            return Err(PluginError::Manifest(format!(
                "script '{script}' duplicates an earlier declaration of the same file \
                 — each script may be declared only once"
            )));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let meta = std::fs::metadata(&canonical)
                .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;
            let identity = (meta.dev(), meta.ino());
            if seen_identities.contains(&identity) {
                return Err(PluginError::Manifest(format!(
                    "script '{script}' duplicates an earlier declaration of the same file \
                     — each script may be declared only once"
                )));
            }
            seen_identities.push(identity);
        }
        let relative_path = canonical
            .strip_prefix(&canonical_dir)
            .map(|rel| rel.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| script.clone());

        // Read the script exactly once, through this handle, bounded
        // during the read. The buffer returned here is the single
        // source every later stage consumes (fingerprint, signature
        // digest, execution) — see `LoadedScript`.
        let contents = read_script_once(&canonical, script)?;

        resolved.push(LoadedScript {
            path: canonical,
            relative_path,
            contents,
        });
    }
    Ok(resolved)
}

/// Open `canonical` (already containment-checked) and read it once,
/// enforcing the regular-file and size bounds on the opened handle.
///
/// The size cap is applied during the read (`take(MAX + 1)`), not
/// from a prior `metadata` call, so a file that grows between a stat
/// and the read cannot exceed the bound. On Unix the opened handle's
/// device/inode are pinned against the canonical path's, closing the
/// swap window between canonicalisation and open: if the path was
/// replaced (e.g. with a symlink escaping the plugin directory) in
/// between, the identities differ and the script is refused rather
/// than read through the replacement.
fn read_script_once(canonical: &Path, script: &str) -> Result<Vec<u8>, PluginError> {
    #[cfg(unix)]
    let pinned = {
        use std::os::unix::fs::MetadataExt as _;
        std::fs::metadata(canonical)
            .map(|meta| (meta.dev(), meta.ino()))
            .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?
    };

    // Non-blocking open: a FIFO swapped in after canonicalisation
    // must reach the regular-file refusal below, not hang `open`
    // waiting for a writer (see `open_without_blocking`).
    let file = open_without_blocking(canonical)
        .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;
    let meta = file
        .metadata()
        .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;
    if !meta.is_file() {
        return Err(PluginError::Manifest(format!(
            "script '{script}' is not a regular file"
        )));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        if (meta.dev(), meta.ino()) != pinned {
            return Err(PluginError::Manifest(format!(
                "script '{script}' changed while it was being opened — refused"
            )));
        }
    }
    if meta.len() > MAX_SCRIPT_FILE_SIZE {
        return Err(PluginError::Manifest(format!(
            "script '{script}' exceeds maximum script file size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }

    let mut contents = Vec::new();
    file.take(MAX_SCRIPT_FILE_SIZE + 1)
        .read_to_end(&mut contents)
        .map_err(|e| PluginError::Manifest(format!("script '{script}': {e}")))?;
    if contents.len() as u64 > MAX_SCRIPT_FILE_SIZE {
        return Err(PluginError::Manifest(format!(
            "script '{script}' exceeds maximum script file size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }
    Ok(contents)
}

/// Scan a directory for plugin manifests and load them.
pub fn load_plugins(plugins_dir: &Path) -> Result<PluginRegistry, PluginError> {
    load_plugins_capped(
        plugins_dir,
        MAX_PLUGINS,
        MAX_TOTAL_SCRIPT_BYTES,
        MAX_PLUGIN_DIR_ENTRIES,
    )
}

/// [`load_plugins`] with the aggregate caps injected, so the byte
/// boundary is testable without writing 64 MiB of scripts.
fn load_plugins_capped(
    plugins_dir: &Path,
    max_plugins: usize,
    max_total_script_bytes: u64,
    max_dir_entries: usize,
) -> Result<PluginRegistry, PluginError> {
    let mut registry = PluginRegistry::new();
    let mut total_script_bytes: u64 = 0;

    // Absent root is a healthy no-plugin install; a dangling-symlink
    // root is a broken install and must not read as absent (see
    // `path_entry_present`). A present-but-unreadable root errors
    // from `read_dir` below.
    if !path_entry_present(plugins_dir)? {
        return Ok(registry);
    }

    let mut dir_entries: usize = 0;
    for entry in std::fs::read_dir(plugins_dir)? {
        // Entry cap (see MAX_PLUGIN_DIR_ENTRIES): every entry
        // counts, plugin or not, checked before any per-entry
        // work so the excess entry is never even stat'ed.
        dir_entries += 1;
        if dir_entries > max_dir_entries {
            return Err(PluginError::Manifest(format!(
                "plugins directory exceeds the maximum of {max_dir_entries} entries — refused"
            )));
        }
        let entry = entry?;
        let path = entry.path();
        // Judge the entry itself before following it: `Path::is_dir`
        // follows symlinks, so a plugin-directory link whose target
        // was moved or deleted read as "not a directory" and the
        // plugin silently vanished -- the broken-install shape the
        // root and manifest checks above refuse. Regular files in
        // the root (the grants store) and links to them still skip;
        // only a link whose target cannot be resolved at all, or an
        // entry that cannot even be stat'ed, refuses the load.
        let entry_meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            // Listed a moment ago, gone now: nothing to load or refuse.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                return Err(PluginError::Manifest(format!(
                    "cannot inspect plugin entry {}: {e}",
                    path.display()
                )));
            }
        };
        if entry_meta.file_type().is_symlink() {
            match std::fs::metadata(&path) {
                Ok(target) if target.is_dir() => {}
                Ok(_) => continue,
                Err(e) => {
                    return Err(PluginError::Manifest(format!(
                        "plugin entry {} is a broken symlink: {e}",
                        path.display()
                    )));
                }
            }
        } else if !entry_meta.is_dir() {
            continue;
        }

        let manifest_path = path.join("plugin.toml");
        // A dangling manifest symlink is a broken plugin, not a
        // directory without a manifest: attempt the load so it
        // refuses loudly instead of silently dropping the plugin.
        if !path_entry_present(&manifest_path)? {
            continue;
        }
        // Aggregate count cap (see MAX_PLUGINS): checked before
        // parsing/reading the excess plugin, and refusing the whole
        // load — silently skipping it would disarm its rules while
        // the rest of the set looks healthy.
        if registry.plugins.len() >= max_plugins {
            return Err(PluginError::Manifest(format!(
                "plugin set exceeds the maximum of {max_plugins} plugins — refused"
            )));
        }

        match PluginManifest::load(&manifest_path) {
            Ok(manifest) => match resolve_plugin_scripts(&path, &manifest.capabilities.scripts) {
                Ok(scripts) => {
                    // Aggregate retained-bytes cap (see
                    // MAX_TOTAL_SCRIPT_BYTES), same whole-load
                    // refusal as the count cap.
                    let plugin_bytes: u64 = scripts.iter().map(|s| s.contents.len() as u64).sum();
                    total_script_bytes = total_script_bytes
                        .checked_add(plugin_bytes)
                        .filter(|total| *total <= max_total_script_bytes)
                        .ok_or_else(|| {
                            PluginError::Manifest(format!(
                                "plugin set script bytes exceed the maximum of \
                                 {max_total_script_bytes} bytes — refused"
                            ))
                        })?;
                    let plugin = LoadedPlugin {
                        manifest,
                        directory: path,
                        scripts,
                    };
                    tracing::info!(name = %plugin.manifest.plugin.name, "plugin loaded");
                    registry.plugins.push(plugin);
                }
                Err(e) => {
                    // Unsafe script path (PLG-02): reject just this plugin but
                    // keep the rest of the registry — the plugin is skipped
                    // loudly in the log rather than loaded unsafely.
                    tracing::warn!(
                        dir = %path.display(),
                        error = %e,
                        "failed to load plugin (unsafe script path)"
                    );
                }
            },
            Err(e) => {
                // Manifest schema violation (PLG-08): fail loudly instead of
                // silently skipping — a typo'd manifest must never appear as
                // "loaded and doing nothing".
                return Err(e);
            }
        }
    }

    Ok(registry)
}

#[cfg(test)]
#[path = "loader_tests.rs"]
mod tests;
