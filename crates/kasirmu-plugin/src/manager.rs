/*
last audited 25-07-26 by RSA-Agent (kasirmu-plugin slice B: manager deep read)
crate: kasirmu-plugin | status: SAFE | lint: CLEAN
findings: exemplary — PLG-03 capability-gated oz table (ungranted bindings absent, fail fast); PLG-04 per-plugin isolated _ENV with __index chaining and _G repointed at the plugin env (no global leak); duplicate-id rejection; mandatory at-least-one-permission opt-in; deterministic id-sorted ordering; P0-5 discount range 0-100; MONEY-05 documented float hand-off avoiding Lua 5.4 integer wrap; mlua RegistryKey drop-before-VM field ordering documented against use-after-free; poisoned locks refuse loudly, except the discount queue read-out doors which recover the queued discounts rather than silently dropping them
next: none | perf: hooks resolved per event via cloned refs
*/
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use chrono::{Datelike, Timelike};
use kasirmu_lua::{
    CartLineData, DiscountResult, LuaError, LuaEventBridge, LuaRuntime, TaxOverride,
};
use mlua::RegistryKey;

use crate::error::PluginError;
use crate::loader::{LoadedPlugin, PluginRegistry, hash_plugin_set, load_plugins};
use crate::manifest::Permission;
use crate::signature::SigningPolicy;

/// A discount queued by a plugin script for later application.
#[derive(Debug, Clone)]
pub struct PendingDiscount {
    /// Plugin that queued this discount (audit/attribution).
    pub plugin_id: String,
    /// Discount target — `"cart"` or `"line:<SKU>"`.
    pub target: String,
    /// Discount percentage (0–100).
    pub percent: i64,
}

/// Maximum bytes in an `oz.apply_discount` target. The queue cap
/// bounds how many discounts Rust retains; this bounds how large
/// each retained target is, so 64 near-VM-limit strings cannot grow
/// the Rust-side queue past anything the VM memory cap bounds (the
/// same class `MAX_HOOK_NAME_BYTES` exists for). A target is
/// `"cart"` or `"line:<SKU>"`, so 256 bytes is generous for any SKU.
const MAX_DISCOUNT_TARGET_BYTES: usize = 256;

/// The target spellings `oz.apply_discount` accepts.
///
/// The published contract is `docs/guides/developer/plugin-guide.md:236` —
/// `"cart"` or `"line:<SKU>"` — and it is validated HERE, at the binding,
/// for the same reason the percent is (P0-5): the only consumer of a queued
/// `target` that can read a value is the checkout, and it reads exactly one
/// spelling. An unvalidated target therefore turned a typo (`"cartt"`,
/// `"line:"`, `""`) into a whole-basket discount with no error anywhere
/// (PLG-QUEUEMONEY-01). Accepting a spelling is not a promise the checkout can
/// honour it — see `line:` and PLG-LINETARGET-01.
pub(crate) fn is_supported_discount_target(target: &str) -> bool {
    target.len() <= MAX_DISCOUNT_TARGET_BYTES
        && (target == "cart"
            || target
                .strip_prefix("line:")
                .is_some_and(|sku| !sku.trim().is_empty()))
}
/// A single loaded plugin's isolated environment and granted capabilities.
#[derive(Debug)]
pub struct PluginSandbox {
    /// Plugin id (manifest `plugin.name`, unique — PLG-04).
    pub id: String,
    /// The effective permission set this plugin was granted (PLG-03).
    pub permissions: Vec<Permission>,
    /// Registry key of the plugin's isolated `_ENV` table in the shared VM.
    env_key: RegistryKey,
}

/// A hook registration owned by one plugin (PLG-04).
#[derive(Debug, Clone)]
struct HookRef {
    plugin_id: String,
    func_name: String,
}

/// Maximum hooks one plugin may register across all events via
/// `oz.register_hook`, mirroring the `oz.on` callback cap in
/// kasirmu-lua: the VM memory limit does not bound Rust-side
/// registry growth.
const MAX_HOOKS_PER_PLUGIN: usize = 128;

/// Maximum bytes in a hook event or function name handed to
/// `oz.register_hook` / `oz.on` / `oz.off`, mirroring the manifest's
/// declared-hook-name cap: the count caps bound how many strings the
/// Rust-side registries retain, this bounds how large each one is
/// (a near-VM-limit string copied into Rust escapes the VM memory
/// cap once the Lua original is collected). Empty names are refused
/// with it — a registration under `""` can never fire, so accepting
/// it would silently disarm the merchant rule it was meant to arm.
const MAX_HOOK_NAME_BYTES: usize = 128;

/// Refuse an empty or over-long hook event/function name at the
/// binding, naming the door that refused it.
fn validate_hook_name(binding: &str, what: &str, value: &str) -> mlua::Result<()> {
    if value.is_empty() || value.len() > MAX_HOOK_NAME_BYTES {
        return Err(mlua::Error::RuntimeError(format!(
            "{binding}: {what} must be 1-{MAX_HOOK_NAME_BYTES} bytes, got {}",
            value.len()
        )));
    }
    Ok(())
}

/// Maximum bytes in an `oz.log` level. The message is capped at
/// 2048 chars for the same reason hook names are capped: the VM
/// memory limit does not bound strings handed to the host. The
/// level was echoed unbounded into the unknown-level log line, so
/// a near-VM-limit level bypassed the message cap entirely. A
/// level is a name token (the guide lists four), so an over-long
/// one is refused at the binding like an over-long hook name;
/// short unknown levels still degrade to info.
const MAX_LOG_LEVEL_BYTES: usize = 128;

/// Environment variable holding the plugin-signing public key (PEM).
///
/// Read once at [`PluginManager::new`]. Signing is required for
/// non-bundled plugins (G8.1): with no key configured, a plugin is
/// refused whether it is unsigned or signed-but-unverifiable. Set this
/// to the PEM printed by `scripts/release/sign-plugin.py
/// --print-public-key` so signed plugins can verify. Named
/// `KASIRMU_`-prefixed to match the house convention for deployment
/// configuration (AGENTS.md §4).
pub const SIGNATURE_PUBLIC_KEY_ENV: &str = "KASIRMU_PLUGIN_PUBLIC_KEY";

/// Environment variable enabling explicit plugin dev mode.
///
/// Read once at [`PluginManager::new`]. Only an affirmative value
/// (`1`, `true`, `on`, `yes`, case-insensitive) enables it; unset, empty
/// or anything else keeps the fail-closed default. Dev mode allows
/// *unsigned* plugins to load for development; a present-but-bad
/// signature is still refused. Never set this on a production install.
pub const DEV_MODE_ENV: &str = "KASIRMU_PLUGIN_DEV_MODE";

/// Parse the dev-mode env value. Pure, so the policy table is testable
/// without mutating process env; anything but an explicit affirmative
/// is `false` (fail closed on typos like `KASIRMU_PLUGIN_DEV_MODE=flase`
/// is not the risk — `=0`/`=false` being read as "set, therefore on" is).
fn dev_mode_enabled(value: Option<&str>) -> bool {
    value.is_some_and(|v| {
        matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes"
        )
    })
}

/// The signing policy the environment asks for. Pure twin of the env
/// read in [`PluginManager::new`], for the same testability reason as
/// [`dev_mode_enabled`].
fn signing_policy_from_env(dev_mode: Option<&str>) -> SigningPolicy {
    if dev_mode_enabled(dev_mode) {
        SigningPolicy::AllowUnsignedDevMode
    } else {
        SigningPolicy::Required
    }
}

/// Normalise the configured signing key: an empty or whitespace-only
/// value is "not configured", not a key — otherwise `KEY=` in a unit
/// file would produce a PEM parse error that names neither remedy.
fn signing_key_from_env(value: Option<String>) -> Option<String> {
    value.filter(|v| !v.trim().is_empty())
}

/// Read a loaded plugin's scripts as (relative path, bytes) pairs for signing.
///
/// Relative to the plugin directory, never absolute: an absolute path embeds the
/// install location, so a plugin signed on one machine would fail to verify on
/// another. An unreadable script yields its path with empty bytes rather than
/// being skipped, so a script that disappears after being resolved cannot
/// silently drop out of the digest and leave a signature that still matches.
///
/// # Why both sides are canonicalised before the strip
///
/// `LoadedPlugin.scripts` holds **canonicalised** paths (see
/// `resolve_plugin_scripts`), while `LoadedPlugin.directory` holds the path as
/// the directory walk produced it. On Windows `canonicalize` returns a `\\?\`
/// verbatim-prefixed path, so stripping the raw directory off a canonical script
/// path **fails**, and the old `unwrap_or(path)` fallback silently emitted an
/// absolute path instead. The effect was Windows-only and invisible to the unit
/// tests — which build their own relative names — but it made every signature
/// machine-specific, so a plugin signed on one install could never verify on
/// another. Canonicalising both sides makes the strip succeed and the name
/// verify on another.
fn signing_scripts(plugin: &LoadedPlugin) -> Vec<(String, Vec<u8>)> {
    plugin
        .scripts
        .iter()
        .map(|script| (script.relative_path.clone(), script.contents.clone()))
        .collect()
}

/// Runtime manager for Lua plugin scripts.
///
/// Manages the Lua sandbox, plugin lifecycle, hook registration,
/// discount accumulation, and event dispatching. Each plugin is loaded into
/// its own isolated environment with a capability-gated `oz` table (PLG-03,
/// PLG-04): plugins can never see or overwrite one another's globals, and
/// every hook/callback is owned by the plugin that registered it.
pub struct PluginManager {
    /// Loaded plugins in deterministic (id-sorted) order.
    plugins: Vec<PluginSandbox>,
    /// Event → hook references, each tagged with its owning plugin id.
    hook_names: Arc<Mutex<HashMap<String, Vec<HookRef>>>>,
    pending_discounts: Arc<Mutex<Vec<PendingDiscount>>>,
    bridge: Arc<Mutex<LuaEventBridge>>,
    /// Content hash of the plugin set this runtime was built from (C2).
    /// Recorded at load time; see [`Self::content_hash`].
    content_hash: u64,
    /// Map from plugin id to index in `plugins` for O(1) sandbox lookup (O-L17).
    plugin_index: HashMap<String, usize>,
    /// Why the plugin set failed to load, when this manager is the
    /// degraded stand-in built by
    /// [`PluginManager::load_or_degraded`]. `None` on a healthy load
    /// (including the empty/missing-dir no-plugin case).
    load_error: Option<String>,
    /// Shared Lua VM. Declared LAST so it drops AFTER the per-plugin env
    /// `RegistryKey`s above: mlua 0.9's `RegistryKey::drop` touches the Lua
    /// state, so freeing the VM before the keys would be a use-after-free.
    runtime: LuaRuntime,
}

impl std::fmt::Debug for PluginManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginManager").finish_non_exhaustive()
    }
}

impl PluginManager {
    /// Whitelist of all recognised plugin permissions.
    /// Plugins that declare permissions outside this set are rejected at load time.
    const ALLOWED_PERMISSIONS: &'static [Permission] = &[
        Permission::CartRead,
        Permission::CartWrite,
        Permission::TaxRead,
        Permission::TaxWrite,
        Permission::InventoryRead,
        Permission::InventoryWrite,
        Permission::ReportingRead,
        Permission::SystemTime,
        Permission::LogWrite,
    ];

    /// Load plugins, or return a degraded manager recording why the
    /// load failed.
    ///
    /// The shell used to map a load error to `None` — indistinguishable
    /// from "no plugins installed" — so one broken plugin silently
    /// disabled every merchant rule and checkout proceeded
    /// unvalidated. The degraded manager keeps the failure
    /// operator-visible ([`Self::load_error`], plus an error log) and
    /// fails [`Self::validate_order`] closed, while pricing hooks
    /// fail safe to DB rates. An empty or missing `plugins_dir` is a
    /// healthy no-plugin load, not a failure.
    pub fn load_or_degraded(plugins_dir: &Path) -> Self {
        let policy = signing_policy_from_env(std::env::var(DEV_MODE_ENV).ok().as_deref());
        Self::load_or_degraded_with_signing_policy(plugins_dir, policy)
    }

    /// [`Self::load_or_degraded`] with an explicit signing policy.
    pub fn load_or_degraded_with_signing_policy(plugins_dir: &Path, policy: SigningPolicy) -> Self {
        match Self::new_with_signing_policy(plugins_dir, policy) {
            Ok(manager) => manager,
            Err(e) => {
                tracing::error!(
                    error = %e,
                    plugins_dir = %plugins_dir.display(),
                    "plugin load failed — checkout validation will refuse                      until the plugin set is fixed or removed"
                );
                Self::degraded(e.to_string())
            }
        }
    }

    /// A degraded manager recording why no plugin set could be
    /// loaded, for shells whose plugin root itself was refused
    /// (unresolvable or non-absolute app data dir) before any load
    /// could be attempted.
    ///
    /// This is deliberately NOT the same state as a healthy empty
    /// load or an absent manager: bridge checkout/preview doors skip
    /// `validate_order` entirely when no manager is installed, so
    /// mapping a refused root to "no manager" would let checkout
    /// proceed without the merchant rules a loaded set would
    /// enforce. The degraded manager fails [`Self::validate_order`]
    /// closed and keeps `reason` operator-visible via
    /// [`Self::load_error`], while pricing hooks fail safe to DB
    /// rates exactly as on a failed load.
    pub fn degraded(reason: impl Into<String>) -> Self {
        Self {
            plugins: Vec::new(),
            plugin_index: HashMap::new(),
            hook_names: Arc::new(Mutex::new(HashMap::new())),
            pending_discounts: Arc::new(Mutex::new(Vec::new())),
            bridge: Arc::new(Mutex::new(LuaEventBridge::new())),
            content_hash: 0,
            load_error: Some(reason.into()),
            // A fresh VM with no plugins loaded; construction
            // only fails on VM-init programming errors.
            runtime: LuaRuntime::default(),
        }
    }

    /// Why the plugin set failed to load, if this manager is degraded.
    pub fn load_error(&self) -> Option<&str> {
        self.load_error.as_deref()
    }

    /// Id-sort the registry and reject duplicate plugin ids (PLG-04).
    fn sort_and_reject_duplicates(registry: &mut PluginRegistry) -> Result<(), PluginError> {
        // ── Deterministic ordering + duplicate-id rejection (PLG-04) ──
        // Plugins load in id-sorted order so hook execution order is
        // reproducible regardless of directory iteration order.
        registry
            .plugins
            .sort_by(|a, b| a.manifest.plugin.name.cmp(&b.manifest.plugin.name));
        let mut seen_ids = HashSet::new();
        for plugin in &registry.plugins {
            if !seen_ids.insert(plugin.manifest.plugin.name.clone()) {
                return Err(PluginError::Manifest(format!(
                    "duplicate plugin id '{}' — plugin ids must be unique",
                    plugin.manifest.plugin.name,
                )));
            }
        }

        Ok(())
    }

    /// Verify every plugin signature under `policy` (C2 / D7).
    fn verify_plugin_signatures(
        registry: &PluginRegistry,
        policy: SigningPolicy,
        signing_key: Option<String>,
    ) -> Result<(), PluginError> {
        // ── Verify plugin signatures (C2 / D7) ──────────────────────
        // The grant gate below answers "did the operator approve this plugin's
        // permissions?"; it cannot answer "is this the plugin they approved?",
        // because `plugin-grants.json` sits in the same directory an attacker
        // who can add a plugin can write to. This is the authenticity half.
        //
        // Env-configured key rather than a parameter: `PluginManager::new`
        // is called from both shells and from tests, and threading a key
        // through every caller would be a larger change than the gate
        // itself. Signing is required by default (G8.1): no key configured
        // refuses every plugin present, signed or not, because an install
        // that never configured verification must not silently run
        // unauthenticated code. Unsigned loads only under explicit dev
        // mode — see `crate::signature`.
        match policy {
            SigningPolicy::AllowUnsignedDevMode => {
                tracing::warn!(
                    "plugin dev mode is ON ({DEV_MODE_ENV} or explicit policy) — \
                 unsigned plugins will load; never enable this in production"
                );
            }
            SigningPolicy::Required if signing_key.is_none() && !registry.plugins.is_empty() => {
                tracing::warn!(
                    "no {SIGNATURE_PUBLIC_KEY_ENV} configured — signed plugins cannot \
                 verify and unsigned plugins are refused; set the key, or enable \
                 {DEV_MODE_ENV}=1 for development only"
                );
            }
            SigningPolicy::Required => {}
        }
        let mut unverified: Vec<(String, String)> = Vec::new();
        for plugin in &registry.plugins {
            let id = &plugin.manifest.plugin.name;
            let declared: Vec<String> = plugin
                .manifest
                .permissions
                .required_permissions
                .iter()
                .map(ToString::to_string)
                .collect();
            let scripts = signing_scripts(plugin);
            match crate::signature::verify_plugin(
                &plugin.directory,
                id,
                &plugin.manifest.plugin.version,
                &declared,
                &scripts,
                signing_key.as_deref(),
                policy,
            ) {
                Ok(true) => {
                    tracing::info!(plugin = %id, "plugin signature verified");
                }
                Ok(false) => {
                    // Only reachable in dev mode (see verify_plugin).
                    tracing::warn!(
                        plugin = %id,
                        "unsigned plugin loaded under explicit dev mode"
                    );
                }
                Err(e) => unverified.push((id.clone(), e.to_string())),
            }
        }
        if !unverified.is_empty() {
            let detail = unverified
                .iter()
                .map(|(id, why)| format!("'{id}': {why}"))
                .collect::<Vec<_>>()
                .join("; ");
            return Err(PluginError::Signature(format!(
                "plugin signature verification failed — refused. {detail}. \
             Sign each plugin and set {SIGNATURE_PUBLIC_KEY_ENV} to the \
             signing public key, or set {DEV_MODE_ENV}=1 to load unsigned \
             plugins for development only"
            )));
        }

        Ok(())
    }

    /// Whitelist + at-least-one-permission enforcement.
    fn enforce_plugin_permissions(registry: &PluginRegistry) -> Result<(), PluginError> {
        // ── Enforce plugin permissions ──────────────────────────────
        for plugin in &registry.plugins {
            // Check that all declared permissions are in the whitelist.
            for perm in &plugin.manifest.permissions.required_permissions {
                if !Self::ALLOWED_PERMISSIONS.contains(perm) {
                    return Err(PluginError::Manifest(format!(
                        "plugin '{}' declares unknown permission '{}' — rejected",
                        plugin.manifest.plugin.name, perm,
                    )));
                }
            }
            // Require at minimum: at least one permission must be declared.
            // Plugins with zero declared permissions are rejected to force
            // explicit opt-in.
            if plugin.manifest.permissions.required_permissions.is_empty() {
                return Err(PluginError::Manifest(format!(
                    "plugin '{}' declares no required_permissions — \
                 at least one permission must be declared (e.g. [\"cart:read\"])",
                    plugin.manifest.plugin.name,
                )));
            }
        }

        Ok(())
    }

    /// Operator grant gate: declared permissions must be granted (D7).
    fn enforce_operator_grants(
        registry: &PluginRegistry,
        plugins_dir: &Path,
    ) -> Result<(), PluginError> {
        // ── Operator grant gate (C2 / D7) ───────────────────────────
        // The whitelist above answers "is this a real permission?"; it cannot
        // answer "did the operator approve it for THIS plugin?", because the
        // list is written by the plugin author. Without the gate below a
        // plugin shipping `required_permissions = ["cart:write"]` receives the
        // discount bindings with no human in the loop — the self-declaration
        // D7 rules must become an operator grant.
        //
        // Loaded AFTER the whitelist so a malformed grants file cannot mask an
        // invalid manifest: the more specific diagnosis wins.
        let grants = crate::grants::load(plugins_dir)?;
        let grants_path = crate::grants::PluginGrants::path_in(plugins_dir);
        let mut ungranted_any: Vec<(String, Vec<String>)> = Vec::new();
        for plugin in &registry.plugins {
            let id = &plugin.manifest.plugin.name;
            let missing = crate::grants::ungranted(
                &plugin.manifest.permissions.required_permissions,
                grants.granted_for(id),
            );
            if !missing.is_empty() {
                ungranted_any.push((
                    id.clone(),
                    missing.iter().map(ToString::to_string).collect(),
                ));
            }
        }
        if !ungranted_any.is_empty() {
            // Fail closed, and name the remedy concretely: the operator has to
            // be able to paste the fix, not go hunting for the file's shape.
            let detail = ungranted_any
                .iter()
                .map(|(id, perms)| {
                    format!(
                        "'{id}' needs [{}]",
                        perms
                            .iter()
                            .map(|p| format!("\"{p}\""))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            return Err(PluginError::Manifest(format!(
                "plugin permissions were not granted by the operator — refused. {detail}. \
             Record the approval in {} as: \
             {{ \"schema_version\": {}, \"grants\": {{ \"<plugin-id>\": [\"<permission>\"] }} }}",
                grants_path.display(),
                crate::grants::SUPPORTED_SCHEMA_VERSION_PUBLIC,
            )));
        }
        // Every plugin that reached here has granted == declared, so the
        // capability-gated `oz` table built below from `required_permissions`
        // IS the granted set. The gate is deliberately single-source: adding a
        // second filter over that table would let the two disagree, and the
        // rejection above is the only place the decision is made.
        tracing::debug!(
            plugins = registry.plugins.len(),
            grants_file = %grants_path.display(),
            "plugin permission grants verified"
        );

        Ok(())
    }

    /// Shared `oz` binding implementations, cloned into each gated table.
    /// `apply_discount` is deliberately NOT shared: it is built per plugin
    /// in [`Self::gated_oz_table`] so queued discounts carry their owner.
    fn shared_oz_bindings(
        lua: &mlua::Lua,
    ) -> Result<(mlua::Function, mlua::Function), PluginError> {
        // ── Shared binding implementations (cloned into each gated oz table) ──
        let get_time_fn: mlua::Function = lua
            .create_function(|ctx, ()| {
                let now = chrono::Utc::now();
                let tbl = ctx.create_table()?;
                // Lua `os.date` convention (Sunday = 1), matching the
                // plugin guide and the shipped example plugin, which
                // test `wday == 3` for Tuesday. ISO `%u` (Monday = 1)
                // made that example fire on Wednesday.
                tbl.set("wday", now.weekday().num_days_from_sunday() + 1)?;
                tbl.set("hour", now.hour())?;
                tbl.set("min", now.minute())?;
                tbl.set("sec", now.second())?;
                tbl.set("month", now.month())?;
                tbl.set("day", now.day())?;
                tbl.set("year", now.year())?;
                Ok(tbl)
            })
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        let log_fn: mlua::Function = lua
            .create_function(|_, (level, message): (String, String)| {
                if level.len() > MAX_LOG_LEVEL_BYTES {
                    // Name only the size: echoing the level would
                    // copy the over-long string into the error and
                    // every log that prints it.
                    return Err(mlua::Error::RuntimeError(format!(
                        "oz.log: level must be at most {MAX_LOG_LEVEL_BYTES} bytes, got {}",
                        level.len()
                    )));
                }
                // Cap Rust-side log allocation: the VM memory limit
                // does not bound strings handed to the host.
                let message: String = message.chars().take(2048).collect();
                match level.as_str() {
                    "error" => tracing::error!(target: "plugin", "{message}"),
                    "warn" => tracing::warn!(target: "plugin", "{message}"),
                    "info" => tracing::info!(target: "plugin", "{message}"),
                    "debug" => tracing::debug!(target: "plugin", "{message}"),
                    _ => tracing::info!(target: "plugin", "[{level}] {message}"),
                }
                Ok(())
            })
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        Ok((get_time_fn, log_fn))
    }

    /// Capability-gated `oz` table (PLG-03): only granted bindings.
    #[allow(clippy::too_many_arguments)]
    fn gated_oz_table(
        lua: &mlua::Lua,
        plugin_id: &str,
        perms: &[Permission],
        get_time_fn: &mlua::Function,
        log_fn: &mlua::Function,
        pending_discounts: &Arc<Mutex<Vec<PendingDiscount>>>,
        hook_names: &Arc<Mutex<HashMap<String, Vec<HookRef>>>>,
        bridge: &Arc<Mutex<LuaEventBridge>>,
    ) -> Result<mlua::Table, PluginError> {
        // Capability-gated `oz` table (PLG-03): only bindings whose
        // permission is granted are exposed. Missing bindings resolve to
        // nil, so an unapproved call fails fast in the sandbox.
        let oz = lua
            .create_table()
            .map_err(|e| PluginError::Lua(e.to_string()))?;

        if perms.contains(&Permission::SystemTime) {
            oz.set("get_time", get_time_fn.clone())
                .map_err(|e| PluginError::Lua(e.to_string()))?;
        }
        if perms.contains(&Permission::LogWrite) {
            oz.set("log", log_fn.clone())
                .map_err(|e| PluginError::Lua(e.to_string()))?;
        }
        if perms.contains(&Permission::CartWrite) {
            // Per-plugin closure so queued discounts carry their
            // owner; the queue is capped because the VM memory
            // limit does not bound Rust-side growth.
            let pd = Arc::clone(pending_discounts);
            let owner = plugin_id.to_owned();
            let apply_discount_fn = lua
                .create_function(move |_, (target, percent): (String, i64)| {
                    // P0 Finding #5: Validate discount percentage is in 0-100 range.
                    // A malicious or buggy plugin could otherwise give 1000% discounts
                    // or negative prices.
                    if !(0..=100).contains(&percent) {
                        return Err(mlua::Error::RuntimeError(format!(
                            "oz.apply_discount: percent must be between 0 and 100, got {percent}"
                        )));
                    }
                    // PLG-QUEUEMONEY-01: validate the target spelling
                    // at the binding (see is_supported_discount_target).
                    if !is_supported_discount_target(&target) {
                        // Echo only a bounded prefix: the refusal for an
                        // over-long target must not itself copy the whole
                        // string into the error and every log that prints it.
                        let shown: String = target.chars().take(64).collect();
                        return Err(mlua::Error::RuntimeError(format!(
                            "oz.apply_discount: target must be \"cart\" or \"line:<SKU>\" \
                             (at most {MAX_DISCOUNT_TARGET_BYTES} bytes), got {shown:?} \
                             ({} bytes)",
                            target.len()
                        )));
                    }
                    // A poisoned queue must refuse loudly: silently
                    // dropping the discount loses money the plugin
                    // believes it queued.
                    let mut guard = pd.lock().map_err(|_| {
                        mlua::Error::RuntimeError(
                            "oz.apply_discount: pending discount queue lock poisoned \
                             — discount refused"
                                .to_string(),
                        )
                    })?;
                    if guard.len() >= 64 {
                        return Err(mlua::Error::RuntimeError(
                            "oz.apply_discount: pending discount queue is full".to_string(),
                        ));
                    }
                    guard.push(PendingDiscount {
                        plugin_id: owner.clone(),
                        target,
                        percent,
                    });
                    Ok(())
                })
                .map_err(|e| PluginError::Lua(e.to_string()))?;
            oz.set("apply_discount", apply_discount_fn)
                .map_err(|e| PluginError::Lua(e.to_string()))?;
        }
        if perms.contains(&Permission::CartRead) {
            // oz.register_hook — owner-scoped (PLG-04). Registering the
            // identical (event, plugin, func_name) again is an
            // idempotent no-op, mirroring the oz.on bridge dedupe:
            // otherwise one event fires the handler twice (e.g. its
            // discount applied twice). Distinct func_names, other
            // plugins using the same name, and other events are
            // separate registrations and all fire.
            let hn = Arc::clone(hook_names);
            let owner = plugin_id.to_owned();
            let register_hook_fn = lua
                .create_function(move |_, (event, func_name): (String, String)| {
                    validate_hook_name("oz.register_hook", "event", &event)?;
                    validate_hook_name("oz.register_hook", "function name", &func_name)?;
                    // A poisoned registry must refuse loudly: a silently
                    // dropped registration disarms a merchant rule.
                    let mut guard = hn.lock().map_err(|_| {
                        mlua::Error::RuntimeError(
                            "oz.register_hook: hook registry lock poisoned \
                             — registration refused"
                                .to_string(),
                        )
                    })?;
                    let duplicate = guard.get(&event).is_some_and(|hooks| {
                        hooks
                            .iter()
                            .any(|hook| hook.plugin_id == owner && hook.func_name == func_name)
                    });
                    if !duplicate {
                        // Cap per plugin across all events, mirroring
                        // the oz.on callback cap: the VM memory limit
                        // does not bound Rust-side registry growth, so
                        // a script looping over distinct pairs could
                        // otherwise grow this map without bound.
                        // Duplicates are checked first so re-registering
                        // at the cap stays an idempotent no-op.
                        let owned = guard
                            .values()
                            .flat_map(|hooks| hooks.iter())
                            .filter(|hook| hook.plugin_id == owner)
                            .count();
                        if owned >= MAX_HOOKS_PER_PLUGIN {
                            return Err(mlua::Error::RuntimeError(format!(
                                "oz.register_hook: hook limit ({MAX_HOOKS_PER_PLUGIN}) \
                                 reached for this plugin"
                            )));
                        }
                        guard.entry(event).or_default().push(HookRef {
                            plugin_id: owner.clone(),
                            func_name,
                        });
                    }
                    Ok(())
                })
                .map_err(|e| PluginError::Lua(e.to_string()))?;
            oz.set("register_hook", register_hook_fn)
                .map_err(|e| PluginError::Lua(e.to_string()))?;

            // oz.on / oz.off — owner-scoped (PLG-04)
            let br = Arc::clone(bridge);
            let owner = plugin_id.to_owned();
            let on_fn = lua
                .create_function(move |lua, (event, callback): (String, mlua::Function)| {
                    validate_hook_name("oz.on", "event", &event)?;
                    // A poisoned bridge must refuse loudly, matching
                    // fire_bridge_event: a silently dropped callback
                    // disarms a merchant rule.
                    let mut guard = br.lock().map_err(|_| {
                        mlua::Error::RuntimeError(
                            "oz.on: bridge lock poisoned — callback refused".to_string(),
                        )
                    })?;
                    guard
                        .register_for(owner.clone(), lua, event, callback)
                        .map_err(|e| mlua::Error::RuntimeError(format!("oz.on error: {e}")))?;
                    Ok(())
                })
                .map_err(|e| PluginError::Lua(e.to_string()))?;
            oz.set("on", on_fn)
                .map_err(|e| PluginError::Lua(e.to_string()))?;

            let br_off = Arc::clone(bridge);
            let owner = plugin_id.to_owned();
            let off_fn = lua
                .create_function(move |_, event: String| {
                    validate_hook_name("oz.off", "event", &event)?;
                    // A poisoned bridge must refuse loudly: a silently
                    // dropped unsubscribe leaves a callback firing that
                    // the plugin believes it removed.
                    let mut guard = br_off.lock().map_err(|_| {
                        mlua::Error::RuntimeError(
                            "oz.off: bridge lock poisoned — unsubscribe refused".to_string(),
                        )
                    })?;
                    // A plugin can only ever unsubscribe its own callbacks.
                    guard.off_for(&owner, &event);
                    Ok(())
                })
                .map_err(|e| PluginError::Lua(e.to_string()))?;
            oz.set("off", off_fn)
                .map_err(|e| PluginError::Lua(e.to_string()))?;
        }

        Ok(oz)
    }

    /// Load one plugin into its isolated, gated environment.
    #[allow(clippy::too_many_arguments)]
    fn load_one_plugin(
        runtime: &LuaRuntime,
        plugin: &LoadedPlugin,
        get_time_fn: &mlua::Function,
        log_fn: &mlua::Function,
        pending_discounts: &Arc<Mutex<Vec<PendingDiscount>>>,
        hook_names: &Arc<Mutex<HashMap<String, Vec<HookRef>>>>,
        bridge: &Arc<Mutex<LuaEventBridge>>,
    ) -> Result<PluginSandbox, PluginError> {
        let lua = runtime.inner();
        let plugin_id = plugin.manifest.plugin.name.clone();
        let perms = &plugin.manifest.permissions.required_permissions;

        // Isolated `_ENV` chaining `__index` to the sandboxed globals so
        // standard libraries resolve but plugin globals never leak between
        // plugins (PLG-04).
        let env = lua
            .create_table()
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        let env_mt = lua
            .create_table()
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        env_mt
            .set("__index", lua.globals())
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        env.set_metatable(Some(env_mt))
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        // Harden the boundary: point `_G` at the plugin's own env so a
        // plugin writing `_G.foo = ...` cannot leak into the shared global
        // table that every other plugin sees through `__index` (PLG-04).
        env.set("_G", env.clone())
            .map_err(|e| PluginError::Lua(e.to_string()))?;

        let oz = Self::gated_oz_table(
            lua,
            &plugin_id,
            perms,
            get_time_fn,
            log_fn,
            pending_discounts,
            hook_names,
            bridge,
        )?;

        env.set("oz", oz)
            .map_err(|e| PluginError::Lua(e.to_string()))?;

        // Load every declared script into THIS plugin's environment,
        // from the buffer the loader read once and the signature
        // verified over — never by re-reading the path, which an
        // attacker could have swapped after verification (loader
        // TOCTOU). `script.path` is diagnostics only here.
        for script in &plugin.scripts {
            let code = std::str::from_utf8(&script.contents).map_err(|e| {
                PluginError::Lua(format!(
                    "{}: script is not valid UTF-8: {e}",
                    script.path.display()
                ))
            })?;
            runtime
                .load_str_in_env(code, &env)
                .map_err(|e| PluginError::Lua(format!("{}: {e}", script.path.display())))?;
            tracing::info!(
                plugin = %plugin_id,
                script = %script.path.display(),
                "plugin script loaded"
            );
        }

        let env_key = lua
            .create_registry_value(env)
            .map_err(|e| PluginError::Lua(e.to_string()))?;
        Ok(PluginSandbox {
            id: plugin_id,
            permissions: perms.clone(),
            env_key,
        })
    }

    /// Load every plugin into its own isolated, gated environment.
    fn load_plugin_sandboxes(
        runtime: &LuaRuntime,
        registry: &PluginRegistry,
        hook_names: &Arc<Mutex<HashMap<String, Vec<HookRef>>>>,
        pending_discounts: &Arc<Mutex<Vec<PendingDiscount>>>,
        bridge: &Arc<Mutex<LuaEventBridge>>,
    ) -> Result<Vec<PluginSandbox>, PluginError> {
        let lua = runtime.inner();
        let (get_time_fn, log_fn) = Self::shared_oz_bindings(lua)?;

        // ── Load every plugin into its own isolated, gated environment ──
        let mut plugins = Vec::with_capacity(registry.plugins.len());

        for plugin in &registry.plugins {
            plugins.push(Self::load_one_plugin(
                runtime,
                plugin,
                &get_time_fn,
                &log_fn,
                pending_discounts,
                hook_names,
                bridge,
            )?);
        }

        // The shared binding handles borrow the VM (`'lua`); they go out
        // of scope here so the borrow ends before `runtime` is moved into
        // `Self`. The underlying functions survive in each plugin's gated
        // `oz` table (via `env_key`).
        Ok(plugins)
    }

    /// Create a new `PluginManager`, loading all plugins from `plugins_dir`.
    ///
    /// Signing is required (G8.1): every plugin found must carry a
    /// signature verifying against [`SIGNATURE_PUBLIC_KEY_ENV`], unless
    /// explicit dev mode is enabled via [`DEV_MODE_ENV`]. An empty or
    /// missing `plugins_dir` still loads — there is nothing to refuse.
    pub fn new(plugins_dir: &Path) -> Result<Self, PluginError> {
        let policy = signing_policy_from_env(std::env::var(DEV_MODE_ENV).ok().as_deref());
        Self::new_with_signing_policy(plugins_dir, policy)
    }

    /// Create a new `PluginManager` with an explicit signing policy.
    ///
    /// The flag form of [`DEV_MODE_ENV`], for callers (tests, dev
    /// tooling) that must state the choice in code rather than inherit
    /// it from the environment. The signing key still comes from
    /// [`SIGNATURE_PUBLIC_KEY_ENV`]. Production shells use
    /// [`PluginManager::new`]; passing
    /// [`SigningPolicy::AllowUnsignedDevMode`] from production code
    /// disables the authenticity gate for unsigned plugins.
    pub fn new_with_signing_policy(
        plugins_dir: &Path,
        policy: SigningPolicy,
    ) -> Result<Self, PluginError> {
        let signing_key = signing_key_from_env(std::env::var(SIGNATURE_PUBLIC_KEY_ENV).ok());
        Self::new_with_signing_policy_inner(plugins_dir, policy, signing_key, &|| {})
    }

    /// [`Self::new_with_signing_policy`] with the signing key and a
    /// post-verification hook injected.
    ///
    /// The hook runs after every plugin's signature has verified and
    /// before any script executes. It exists so a test can simulate an
    /// attacker swapping a script on disk in exactly that window (the
    /// loader TOCTOU): whatever the hook writes to the plugin directory
    /// must not change what executes, because execution must consume the
    /// same in-memory buffer the signature was verified over.
    fn new_with_signing_policy_inner(
        plugins_dir: &Path,
        policy: SigningPolicy,
        signing_key: Option<String>,
        after_signature_verification: &dyn Fn(),
    ) -> Result<Self, PluginError> {
        let mut registry = load_plugins(plugins_dir)?;

        Self::sort_and_reject_duplicates(&mut registry)?;

        // ── Record the content hash of this set (C2) ────────────────
        // Taken here, after the id-sort above, so the value is stable across
        // directory-iteration order. It identifies the exact bytes loaded;
        // the signature gate below authenticates them, and this fingerprint
        // additionally detects a changed on-disk set across restarts.
        let content_hash = hash_plugin_set(&registry);

        // Surface the fingerprint. This is the only production consumer of the
        // value, and it is what makes the record-only fingerprint observable:
        // the shell never swaps the live set, so without this line a changed
        // plugin set is indistinguishable in the log from an unchanged one.
        // An operator comparing the fingerprint across restarts can see that
        // the set moved — the detection half of C2, with no trust model chosen.
        tracing::info!(
            fingerprint = format!("{content_hash:016x}"),
            plugins = registry.plugins.len(),
            ids = ?registry
                .plugins
                .iter()
                .map(|p| p.manifest.plugin.name.as_str())
                .collect::<Vec<_>>(),
            "plugin set fingerprint recorded — a changed set is refused until restart"
        );

        Self::verify_plugin_signatures(&registry, policy, signing_key)?;

        // Test seam (see `new_with_signing_policy_inner`): signatures are
        // verified at this point; nothing has executed yet.
        after_signature_verification();

        Self::enforce_plugin_permissions(&registry)?;

        Self::enforce_operator_grants(&registry, plugins_dir)?;

        let runtime = LuaRuntime::new().map_err(|e| PluginError::Lua(e.to_string()))?;

        let hook_names: Arc<Mutex<HashMap<String, Vec<HookRef>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let pending_discounts: Arc<Mutex<Vec<PendingDiscount>>> = Arc::new(Mutex::new(Vec::new()));
        let bridge: Arc<Mutex<LuaEventBridge>> = Arc::new(Mutex::new(LuaEventBridge::new()));

        let plugins = Self::load_plugin_sandboxes(
            &runtime,
            &registry,
            &hook_names,
            &pending_discounts,
            &bridge,
        )?;

        let plugin_index: HashMap<String, usize> = plugins
            .iter()
            .enumerate()
            .map(|(idx, p)| (p.id.clone(), idx))
            .collect();

        Ok(Self {
            plugins,
            plugin_index,
            hook_names,
            pending_discounts,
            bridge,
            content_hash,
            load_error: None,
            runtime,
        })
    }

    /// Resolve a loaded plugin's isolated environment, failing closed.
    ///
    /// A plugin that loaded but whose environment can no longer be
    /// resolved from the VM registry is a merchant rule that cannot be
    /// evaluated — the same class as a raising hook. The legacy doors
    /// must refuse loudly rather than silently skip the plugin:
    /// skipping in `validate_order` would pass checkout unvalidated,
    /// and skipping in the pricing doors would silently drop the
    /// discount or tax override. (`fire_event` keeps warn-and-skip
    /// for a single hook whose owner/env vanished, but a poisoned
    /// hook registry refuses: every hook is then unknown, and
    /// sale.before_complete hooks queue discounts.)
    fn plugin_env(lua: &mlua::Lua, sandbox: &PluginSandbox) -> Result<mlua::Table, LuaError> {
        lua.registry_value::<mlua::Table>(&sandbox.env_key)
            .map_err(|e| {
                LuaError::Script(format!(
                    "plugin '{}' environment is missing from the VM registry — \
                     refusing to evaluate checkout without its rules: {e}",
                    sandbox.id
                ))
            })
    }

    /// Validate the order through every plugin's legacy `validate_order` hook.
    ///
    /// Each plugin's hook is looked up in that plugin's own environment
    /// (PLG-04); errors from every plugin are aggregated in deterministic
    /// (id-sorted) order. Only plugins granted `cart:read` are consulted:
    /// the hook receives the cart and can block the sale, so a plugin
    /// granted only e.g. `log:write` must not arm it by defining the
    /// global (legacy hooks are capability doors like the `oz`
    /// bindings).
    pub fn validate_order(
        &self,
        lines: &[CartLineData],
        total_minor: i64,
        currency: &str,
    ) -> Result<Vec<String>, LuaError> {
        if let Some(error) = &self.load_error {
            return Err(LuaError::Script(format!(
                "plugins failed to load, refusing to validate checkout                  without merchant rules: {error}"
            )));
        }
        let lua = self.runtime.inner();
        let mut errors = Vec::new();
        for sandbox in &self.plugins {
            if !sandbox.permissions.contains(&Permission::CartRead) {
                continue;
            }
            let env = Self::plugin_env(lua, sandbox)?;
            errors.extend(self.runtime.validate_order_in_env(
                &env,
                lines,
                total_minor,
                currency,
            )?);
        }
        Ok(errors)
    }

    /// Apply the first plugin's legacy `apply_discount` hook that returns a result.
    ///
    /// Plugins are consulted in deterministic (id-sorted) order, each within
    /// its own environment (PLG-04). Only plugins granted `cart:write`
    /// are consulted, matching the `oz.apply_discount` binding gate.
    pub fn apply_discount(
        &self,
        lines: &[CartLineData],
    ) -> Result<Option<DiscountResult>, LuaError> {
        // Open a fresh discount scope for this sale/preview: both
        // checkout doors and the preview evaluate the legacy hook
        // before firing sale.before_complete and draining the queue,
        // so anything queued earlier (load time, a previous sale's
        // events) is stale and must not leak into this sale.
        // A poisoned queue cannot open a fresh scope; proceeding
        // would evaluate the hook against a queue whose state is
        // unknown, so refuse loudly instead of reading as no discount.
        match self.pending_discounts.lock() {
            Ok(mut guard) => guard.clear(),
            Err(_) => {
                return Err(LuaError::Script(
                    "pending discount queue lock poisoned — refusing to price \
                     without a fresh discount scope"
                        .into(),
                ));
            }
        }
        let lua = self.runtime.inner();
        for sandbox in &self.plugins {
            if !sandbox.permissions.contains(&Permission::CartWrite) {
                continue;
            }
            let env = Self::plugin_env(lua, sandbox)?;
            if let Some(result) = self.runtime.apply_discount_in_env(&env, lines)? {
                return Ok(Some(result));
            }
        }
        Ok(None)
    }

    /// Apply the first plugin's legacy `calc_line_tax` hook that returns a result.
    ///
    /// Plugins are consulted in deterministic (id-sorted) order, each within
    /// its own environment (PLG-04). Only plugins granted `tax:write`
    /// are consulted: the hook overrides the tax rate, so `tax:read`
    /// must not arm it.
    pub fn calc_line_tax(
        &self,
        sku: &str,
        qty: i64,
        unit_price_minor: i64,
        currency: &str,
    ) -> Result<Option<TaxOverride>, LuaError> {
        let lua = self.runtime.inner();
        for sandbox in &self.plugins {
            if !sandbox.permissions.contains(&Permission::TaxWrite) {
                continue;
            }
            let env = Self::plugin_env(lua, sandbox)?;
            if let Some(result) =
                self.runtime
                    .calc_line_tax_in_env(&env, sku, qty, unit_price_minor, currency)?
            {
                return Ok(Some(result));
            }
        }
        Ok(None)
    }

    /// Content hash of the plugin set this runtime was built from (C2).
    ///
    /// Stable for the lifetime of the runtime: changing it requires loading a
    /// new set, which is an explicit operator action — the desktop shell no
    /// longer swaps the live manager automatically.
    pub fn content_hash(&self) -> u64 {
        self.content_hash
    }

    /// Snapshot the queued discounts WITHOUT clearing the queue.
    ///
    /// PREVIEW-SKIPS-PLUGIN-DISCOUNT-01: a read-only preview must see exactly the
    /// discount the checkout will drain, but it must not consume it — draining
    /// here would leave the checkout with nothing to apply and the customer with
    /// a silent discount. This is the peek the preview door uses.
    #[must_use]
    pub fn pending_discounts_snapshot(&self) -> Vec<PendingDiscount> {
        // Recover a poisoned queue instead of reading empty: these
        // read-out doors are infallible, so an empty vec would
        // silently drop discounts a plugin already queued and price
        // the sale at full price with no signal. The queue is a
        // plain Vec mutated only by push/clear/take, so its contents
        // stay valid across a panic; the next apply_discount scope
        // still refuses the poisoned lock loudly.
        match self.pending_discounts.lock() {
            Ok(guard) => guard.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    /// Drain all queued discounts, returning them and clearing the queue.
    ///
    /// A poisoned queue is recovered, not read as empty, for the
    /// same reason as `pending_discounts_snapshot`: the queued
    /// discounts are money already promised to this sale.
    pub fn drain_pending_discounts(&self) -> Vec<PendingDiscount> {
        match self.pending_discounts.lock() {
            Ok(mut guard) => std::mem::take(&mut *guard),
            Err(poisoned) => std::mem::take(&mut *poisoned.into_inner()),
        }
    }

    /// Build a sale table and fire the `sale.before_complete` event.
    ///
    /// The table passed to Lua hooks contains:
    /// ```lua
    /// { total_minor, currency, user_id, lines = { { sku, qty, unit_price_minor, currency }, ... } }
    /// ```
    pub fn fire_sale_before_complete(
        &self,
        lines: &[CartLineData],
        total_minor: i64,
        currency: &str,
        user_id: &str,
    ) -> Result<(), LuaError> {
        let lua = self.runtime.inner();
        let tbl = lua
            .create_table()
            .map_err(|e| LuaError::Script(e.to_string()))?;
        // MONEY-05: hand money/qty values to the VM as Lua *floats* (see
        // kasirmu-lua build_lines_table). Plugin arithmetic such as
        // `qty * unit_price_minor` otherwise runs as Lua 5.4 integer math,
        // which wraps silently on overflow.
        tbl.set("total_minor", total_minor as f64)
            .map_err(|e| LuaError::Script(e.to_string()))?;
        tbl.set("currency", currency)
            .map_err(|e| LuaError::Script(e.to_string()))?;
        tbl.set("user_id", user_id)
            .map_err(|e| LuaError::Script(e.to_string()))?;

        let lines_tbl = lua
            .create_table()
            .map_err(|e| LuaError::Script(e.to_string()))?;
        for (i, line) in lines.iter().enumerate() {
            let row = lua
                .create_table()
                .map_err(|e| LuaError::Script(e.to_string()))?;
            row.set("sku", line.sku.as_str())
                .map_err(|e| LuaError::Script(e.to_string()))?;
            row.set("qty", line.qty as f64)
                .map_err(|e| LuaError::Script(e.to_string()))?;
            row.set("unit_price_minor", line.unit_price_minor as f64)
                .map_err(|e| LuaError::Script(e.to_string()))?;
            row.set("currency", line.currency.as_str())
                .map_err(|e| LuaError::Script(e.to_string()))?;
            lines_tbl
                .set(i + 1, row)
                .map_err(|e| LuaError::Script(e.to_string()))?;
        }
        tbl.set("lines", lines_tbl)
            .map_err(|e| LuaError::Script(e.to_string()))?;

        self.fire_event("sale.before_complete", mlua::Value::Table(tbl))
    }

    /// Fire an event to all Lua callbacks registered via `oz.on()`.
    ///
    /// This calls the `LuaEventBridge` to dispatch the event to all
    /// registered Lua function callbacks.
    pub fn fire_bridge_event(&self, event: &str, args: mlua::Value) -> Result<(), LuaError> {
        let _guard = self.runtime.invocation_guard();
        // Snapshot the callbacks and drop the bridge lock BEFORE calling
        // Lua: a callback may itself call oz.on/oz.off, which takes the
        // same lock, so holding it across dispatch deadlocks the till
        // (same class as fire_event). Snapshot semantics: a callback
        // removed mid-dispatch still fires this event; one registered
        // mid-dispatch applies from the next event.
        let callbacks = match self.bridge.lock() {
            Ok(guard) => guard.snapshot_callbacks(self.runtime.inner(), event),
            Err(_) => return Err(LuaError::Script("bridge lock poisoned".into())),
        };
        LuaEventBridge::fire_snapshot(self.runtime.inner(), event, callbacks, args)
    }

    /// Fire an event to all registered hook functions, resolved in the
    /// environment of the plugin that registered them (PLG-04).
    ///
    /// Hook execution order is the registration order, which is deterministic
    /// because plugins load in id-sorted order. A hook whose owning plugin is
    /// no longer loaded, or whose function no longer exists, is skipped with a
    /// warning rather than aborting the event.
    pub fn fire_event(&self, event: &str, args: mlua::Value) -> Result<(), LuaError> {
        let _guard = self.runtime.invocation_guard();
        // Clone the hook list and drop the registry lock BEFORE calling Lua:
        // a hook may itself call oz.register_hook, which takes the same lock,
        // so holding it across the call deadlocks the till. Registrations made
        // during this dispatch apply from the next event, not this one.
        let hooks = match self.hook_names.lock() {
            Ok(guard) => match guard.get(event) {
                Some(hooks) => hooks.clone(),
                None => return Ok(()),
            },
            // A poisoned registry refuses loudly, matching
            // fire_bridge_event: the hook list is unknown, and
            // sale.before_complete hooks queue discounts, so a
            // silent no-op would price the sale at full price
            // with every merchant hook dropped and no signal.
            Err(_) => return Err(LuaError::Script("hook registry lock poisoned".into())),
        };

        let lua = self.runtime.inner();
        for hook in &hooks {
            let Some(&sandbox_idx) = self.plugin_index.get(&hook.plugin_id) else {
                tracing::warn!(
                    event,
                    plugin = %hook.plugin_id,
                    "hook owner plugin not loaded — skipping"
                );
                continue;
            };
            let sandbox = &self.plugins[sandbox_idx];
            let Ok(env) = lua.registry_value::<mlua::Table>(&sandbox.env_key) else {
                tracing::warn!(
                    event,
                    plugin = %hook.plugin_id,
                    "hook owner environment missing — skipping"
                );
                continue;
            };
            // Raw lookup: env.get follows __index into shared globals, so a
            // hook name that only exists globally (a stdlib function, a legacy
            // global) would resolve and fire for this plugin. Hooks live in
            // the owner's own environment or not at all.
            let func: mlua::Function = match env.raw_get(hook.func_name.as_str()) {
                Ok(f) => f,
                Err(_) => {
                    tracing::warn!(
                        event,
                        func = %hook.func_name,
                        "hook function not found in owner environment"
                    );
                    continue;
                }
            };
            // Per-plugin copy of table args (see bridge::clone_value):
            // mutating the sale table must not contaminate the next
            // plugin's view.
            let owned_args = kasirmu_lua::bridge::clone_value(lua, &args).map_err(|e| {
                LuaError::Script(format!(
                    "hook {event}/{}/{}: {e}",
                    hook.plugin_id, hook.func_name
                ))
            })?;
            func.call::<()>(owned_args).map_err(|e| {
                LuaError::Script(format!(
                    "hook {event}/{}/{}: {e}",
                    hook.plugin_id, hook.func_name
                ))
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
