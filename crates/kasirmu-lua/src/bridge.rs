/*
last audited 25-07-26 by RSA-Agent (kasirmu-lua slice A: bridge verified)
crate: kasirmu-lua | status: SAFE | lint: CLEAN
findings: clean event bridge — owner-scoped registration and dispatch, no unwrap/panic/unsafe
next: none | perf: N/A
*/
//! Lua event bridge — exposes event subscription callbacks to Lua scripts.
//!
//! Provides the `oz.on()` and `oz.off()` APIs that let Lua plugins subscribe
//! to domain events such as `sale.completed`, `order.fired`, or custom events
//! fired by other plugins or the Rust backend.
//!
//! # Example (Lua)
//!
//! ```lua
//! oz.on("sale.completed", function(event)
//!     oz.log("info", "Sale completed: " .. event.total_minor)
//! end)
//! ```
//!
//! # Example (Rust)
//!
//! ```no_run
//! # use kasirmu_lua::bridge::LuaEventBridge;
//! # use kasirmu_lua::LuaRuntime;
//! # fn example() -> Result<(), Box<dyn std::error::Error>> {
//! let bridge = LuaEventBridge::new();
//! let lua = LuaRuntime::new()?;
//! // Register callbacks from Lua
//! // Fire from Rust
//! bridge.fire(lua.inner(), "sale.completed", mlua::Value::Nil)?;
//! # Ok(())
//! # }
//! ```

use std::collections::HashMap;

use mlua::{Function, Lua, RegistryKey, Value};

/// A single registered callback plus its owning plugin id.
#[derive(Debug)]
struct CallbackEntry {
    /// The plugin id that registered this callback (empty for system callbacks).
    owner: String,
    /// Registry key for the Lua callback function.
    key: RegistryKey,
}

/// Maximum callbacks one owner may register across all events. The
/// 10 MiB VM cap does not bound Rust-side registry growth, so
/// registration itself is capped.
const MAX_CALLBACKS_PER_OWNER: usize = 128;

/// Caps on retained callback-error detail in dispatch aggregation.
/// Owners are uncapped (only callbacks per owner are), and one
/// callback may raise a huge error string, so retaining and joining
/// every error lets many failing plugins amplify into unbounded
/// Rust allocation in the aggregated message -- the same shape the
/// `validate_order` error-list cap guards. The first
/// `MAX_RETAINED_CALLBACK_ERRORS` errors are kept, each truncated
/// to `MAX_CALLBACK_ERROR_BYTES` (16 x 4 KiB = the same 64 KiB
/// diagnostic budget); the rest are counted as omitted. Failure
/// accounting (partial Ok / all-fail count) is unaffected.
const MAX_RETAINED_CALLBACK_ERRORS: usize = 16;
const MAX_CALLBACK_ERROR_BYTES: usize = 4096;

/// Record one dispatch failure: always counted, retained only
/// within the caps above.
fn record_callback_error(errors: &mut Vec<String>, failed: &mut usize, error: String) {
    *failed += 1;
    if errors.len() >= MAX_RETAINED_CALLBACK_ERRORS {
        return;
    }
    if error.len() > MAX_CALLBACK_ERROR_BYTES {
        let mut end = MAX_CALLBACK_ERROR_BYTES;
        while !error.is_char_boundary(end) {
            end -= 1;
        }
        errors.push(format!("{}... [truncated]", &error[..end]));
    } else {
        errors.push(error);
    }
}

/// Deep-copy a Lua value for per-plugin dispatch, so one plugin
/// mutating its sale/event table cannot change what the next plugin
/// sees. Tables are copied recursively with depth/node caps (the
/// copy is Rust-driven allocation the VM cap does not bound);
/// functions/userdata/threads are shared by reference — they are
/// capabilities, not data, and copying them is not meaningful.
pub fn clone_value(lua: &Lua, value: &Value) -> mlua::Result<Value> {
    fn clone_inner(
        lua: &Lua,
        value: &Value,
        depth: usize,
        nodes: &mut usize,
    ) -> mlua::Result<Value> {
        *nodes += 1;
        if *nodes > 4096 || depth > 8 {
            return Err(mlua::Error::RuntimeError(
                "event table too large to copy per plugin".into(),
            ));
        }
        match value {
            Value::Table(tbl) => {
                let copy = lua.create_table()?;
                for pair in tbl.clone().pairs::<Value, Value>() {
                    let (k, v) = pair?;
                    copy.set(
                        clone_inner(lua, &k, depth + 1, nodes)?,
                        clone_inner(lua, &v, depth + 1, nodes)?,
                    )?;
                }
                Ok(Value::Table(copy))
            }
            other => Ok(other.clone()),
        }
    }
    clone_inner(lua, value, 0, &mut 0)
}

/// Manages Lua event callbacks registered via `oz.on()`.
///
/// Callbacks are stored as `RegistryKey`s in the Lua registry so they
/// survive garbage collection between script loads. The bridge is
/// designed to be shared between the `PluginManager` and the Lua runtime.
#[derive(Debug, Default)]
pub struct LuaEventBridge {
    /// Registry keys for callback functions, indexed by event name.
    callbacks: HashMap<String, Vec<CallbackEntry>>,
}

impl LuaEventBridge {
    /// Create a new empty event bridge.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a Lua callback for an event (called by `oz.on()`).
    ///
    /// The callback function is stored in the Lua registry so it persists
    /// across script reloads and survives GC. The callback is tagged with an
    /// empty owner (system-level); plugins should use
    /// [`register_for`](LuaEventBridge::register_for) so their callbacks can
    /// be removed when the plugin is disabled or reloaded.
    pub fn register(&mut self, lua: &Lua, event: String, callback: Function) -> mlua::Result<()> {
        self.register_for(String::default(), lua, event, callback)
    }

    /// Register a Lua callback for an event, tagged with the owning plugin id.
    ///
    /// All callbacks registered by one plugin can be removed with a single
    /// [`remove_owner`](LuaEventBridge::remove_owner) call when the plugin is
    /// disabled, reloaded, or fails to load.
    ///
    /// Registering the exact same function (identical Lua closure object)
    /// again for the same event and owner is an idempotent no-op returning
    /// `Ok(())`: a named handler passed to `oz.on` twice must not
    /// double-fire its side effects. Distinct closures for the same
    /// event/owner, and the same function under a different owner or event,
    /// are separate registrations and each fires.
    pub fn register_for(
        &mut self,
        owner: String,
        lua: &Lua,
        event: String,
        callback: Function,
    ) -> mlua::Result<()> {
        // Dedupe before creating a registry key, so the duplicate path
        // neither stores nor leaks one. `Function` equality is Lua
        // `rawequal` identity, not body comparison.
        if let Some(entries) = self.callbacks.get(&event) {
            for entry in entries.iter().filter(|e| e.owner == owner) {
                if let Ok(existing) = lua.registry_value::<Function>(&entry.key)
                    && existing == callback
                {
                    return Ok(());
                }
            }
        }
        let owned = self
            .callbacks
            .values()
            .flat_map(|entries| entries.iter())
            .filter(|e| e.owner == owner)
            .count();
        if owned >= MAX_CALLBACKS_PER_OWNER {
            return Err(mlua::Error::RuntimeError(format!(
                "oz.on: callback limit ({MAX_CALLBACKS_PER_OWNER}) reached for this plugin"
            )));
        }
        let key = lua.create_registry_value(callback)?;
        self.callbacks
            .entry(event)
            .or_default()
            .push(CallbackEntry { owner, key });
        Ok(())
    }

    /// Snapshot the callbacks registered for `event`, resolved to Lua
    /// functions, in registration order.
    ///
    /// Callers that hold the bridge behind a lock MUST snapshot under the
    /// lock and dispatch via [`fire_snapshot`](LuaEventBridge::fire_snapshot)
    /// after dropping it: a callback may itself call `oz.on`/`oz.off`,
    /// which takes the same lock, so holding it across dispatch deadlocks.
    /// Retrieval failures are kept as `Err` entries so dispatch preserves
    /// the partial-failure / all-fail accounting of [`fire`](LuaEventBridge::fire).
    ///
    /// Snapshot semantics: dispatch runs exactly this list. A callback
    /// removed mid-dispatch still fires for the current event (the cloned
    /// `Function` keeps it alive); one registered mid-dispatch applies
    /// from the next event.
    pub fn snapshot_callbacks(&self, lua: &Lua, event: &str) -> Vec<Result<Function, String>> {
        let Some(entries) = self.callbacks.get(event) else {
            return Vec::new();
        };
        entries
            .iter()
            .map(|entry| {
                lua.registry_value(&entry.key)
                    .map_err(|e| format!("failed to retrieve callback for '{event}': {e}"))
            })
            .collect()
    }

    /// Fire an event: call all registered Lua callbacks with the given args.
    ///
    /// Returns `Ok(())` even if individual callbacks error — errors are
    /// collected and returned as a single joined error string only if ALL
    /// callbacks fail. If at least one succeeds, the result is `Ok(())` and
    /// any partial failures are logged as warnings for observability.
    ///
    /// Dispatch uses a snapshot (see
    /// [`snapshot_callbacks`](LuaEventBridge::snapshot_callbacks)): removals
    /// mid-dispatch still fire this event, registrations apply next event.
    /// Callers holding the bridge behind a lock must snapshot under the
    /// lock and call [`fire_snapshot`](LuaEventBridge::fire_snapshot)
    /// unlocked instead of calling this with the lock held.
    pub fn fire(&self, lua: &Lua, event: &str, args: Value) -> Result<(), crate::LuaError> {
        Self::fire_snapshot(lua, event, self.snapshot_callbacks(lua, event), args)
    }

    /// Dispatch a callback snapshot taken by
    /// [`snapshot_callbacks`](LuaEventBridge::snapshot_callbacks), with the
    /// same partial-failure / all-fail contract as
    /// [`fire`](LuaEventBridge::fire). Retained error detail in the
    /// all-fail message is capped (see
    /// `MAX_RETAINED_CALLBACK_ERRORS`); the failure count is exact.
    pub fn fire_snapshot(
        lua: &Lua,
        event: &str,
        callbacks: Vec<Result<Function, String>>,
        args: Value,
    ) -> Result<(), crate::LuaError> {
        if callbacks.is_empty() {
            return Ok(());
        }

        let mut errors: Vec<String> = Vec::new();
        let mut failed_count = 0usize;
        let mut success_count = 0usize;

        for callback in callbacks {
            let callback: Function = match callback {
                Ok(f) => f,
                Err(e) => {
                    record_callback_error(&mut errors, &mut failed_count, e);
                    continue;
                }
            };

            // Each callback gets its own copy of table args: a plugin
            // mutating its event table must not contaminate the next
            // plugin's view of the same event.
            let owned_args = match clone_value(lua, &args) {
                Ok(v) => v,
                Err(e) => {
                    record_callback_error(
                        &mut errors,
                        &mut failed_count,
                        format!("callback for '{event}' failed: {e}"),
                    );
                    continue;
                }
            };
            match callback.call::<()>(owned_args) {
                Ok(()) => success_count += 1,
                Err(e) => record_callback_error(
                    &mut errors,
                    &mut failed_count,
                    format!("callback for '{event}' failed: {e}"),
                ),
            }
        }

        // Documented contract: Ok unless EVERY callback failed.
        if success_count > 0 {
            if failed_count > 0 {
                tracing::warn!(
                    event,
                    failed = failed_count,
                    succeeded = success_count,
                    "partial callback failures for event"
                );
            }
            return Ok(());
        }

        if failed_count == 0 {
            return Ok(());
        }

        let omitted = failed_count - errors.len();
        let omitted_note = if omitted > 0 {
            format!("; ... and {omitted} more error(s) omitted")
        } else {
            String::default()
        };
        Err(crate::LuaError::Script(format!(
            "all {failed_count} callbacks for '{event}' failed: {}{omitted_note}",
            errors.join("; ")
        )))
    }

    /// Remove all callbacks for a specific event.
    ///
    /// This drops the registry keys, allowing the Lua GC to collect
    /// the callback functions.
    pub fn off(&mut self, event: &str) {
        // RegistryKeys are dropped here, which removes them from the
        // Lua registry.
        let _entries: Option<Vec<CallbackEntry>> = self.callbacks.remove(event);
    }

    /// Remove every callback registered by `owner` across all events.
    ///
    /// Used when a plugin is disabled or reloaded so stale callbacks from a
    /// removed plugin can never fire again.
    pub fn remove_owner(&mut self, owner: &str) {
        if owner.is_empty() {
            return;
        }
        self.callbacks.retain(|_, entries| {
            entries.retain(|e| e.owner != owner);
            !entries.is_empty()
        });
    }

    /// Remove every callback registered by `owner` for a single event.
    ///
    /// Backs the plugin-side `oz.off(event)` so one plugin can only ever
    /// unsubscribe its own callbacks, never another plugin's (PLG-04).
    pub fn off_for(&mut self, owner: &str, event: &str) {
        if owner.is_empty() {
            return;
        }
        if let Some(entries) = self.callbacks.get_mut(event) {
            entries.retain(|e| e.owner != owner);
            if entries.is_empty() {
                self.callbacks.remove(event);
            }
        }
    }

    /// Remove all callbacks for all events.
    pub fn clear(&mut self) {
        self.callbacks.clear();
    }

    /// Returns the number of events that have registered callbacks.
    pub fn event_count(&self) -> usize {
        self.callbacks.len()
    }

    /// Returns the total number of registered callbacks across all events.
    pub fn callback_count(&self) -> usize {
        self.callbacks.values().map(|v| v.len()).sum()
    }

    /// Check if any callbacks are registered for an event.
    pub fn has_callbacks(&self, event: &str) -> bool {
        self.callbacks.get(event).is_some_and(|v| !v.is_empty())
    }
}

#[cfg(test)]
#[path = "bridge_tests.rs"]
mod tests;
