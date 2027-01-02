/*
findings: 2 actual unsafe blocks verified — both `unsafe impl Send/Sync for LuaRuntime` with item-scoped #[allow(unsafe_code)] + documented SAFETY rationale (mlua is Send+Sync; LuaRuntime holds an Arc<Mutex<...>>) — crate root #![deny(unsafe_code)] holds. LUA-3 RESOLVED — removed detect_overwrites(): dead code (never called anywhere) whose overwrite detection was a no-op (counted duplicates in the input list, not VM overwrites). LUA-2 already fixed (percent range at parse site). Sandbox hardening verified: io/loadfile/dofile/require/package/debug removed, os reduced, 10 MiB memory cap, 100K instruction hook, MONEY-05 float hand-off documented. Default::default() .expect() is documented-infallible (LuaRuntime::new cannot fail).
next: none — crate stable | perf: N/A
*/

//! Embedded Lua scripting runtime for kasir.mu.
//!
//! `kasirmu-lua` lets merchants customize business rules, promotions, and
//! order validation at runtime without recompiling the Rust core.
//! The runtime is built on [`mlua`] and exposes a curated surface of
//! cart / line / product data to Lua scripts.
//!
//! # Sandboxing
//!
//! Every script executes in a restricted environment:
//!
//! - **Removed globals**: `io`, `loadfile`, `dofile`, `require`,
//!   `package`, `debug`, `rawget`, `rawset`, `rawequal`, `rawlen`,
//!   `collectgarbage`, `module`, `load`, `print`, `warn` (ungated
//!   stdout/stderr channels — plugin output goes through the
//!   permission-gated `oz.log`), and `coroutine` (removed because
//!   hooks are per-thread and a coroutine would escape the instruction limit)
//! - **Restricted globals**: `os` — `date`, `time`, and `clock` are available
//!   (read-only); `os.execute`, `os.remove`, `os.rename`, `os.exit` are nil
//! - **Removed library functions**: `string.dump` and
//!   `math.randomseed` are nil. With `load` removed, dumped
//!   bytecode cannot be loaded back inside the sandbox — it can
//!   only leave the VM as a precompiled chunk for some other
//!   loader. The RNG behind the shared `math` table is VM-global
//!   state, so one plugin reseeding it rigs or freezes every
//!   other plugin's `math.random` sequence; a plugin that needs
//!   deterministic randomness runs its own PRNG in Lua, isolated
//!   by construction. `math.random` itself stays available.
//! - **Allowed**: safe `math`, `string`, `table`, `pairs`, `ipairs`,
//!   `tonumber`, `tostring`, `type`, `pcall`, `xpcall`, `error`
//! - **Read-only shared libraries**: `string`, `table`, `math`, `utf8`,
//!   and the restricted `os` are read-only proxies. Every plugin
//!   resolves the same library tables through its `_ENV` chain
//!   (PLG-04), so a writable table would let one plugin rewrite
//!   another plugin's standard library. `getmetatable`/`setmetatable`
//!   stay available for plugin-local tables; the string metatable
//!   and each plugin env's metatable are protected.
//! - **Instruction limit**: each invocation (script load or hook call)
//!   is aborted after 100 000 Lua instructions, counted per invocation
//!   so a `pcall`-wrapped retry loop cannot reset the budget by catching
//!   the abort error.
//! - **Wall-clock deadline**: each hook invocation also has a time
//!   budget (loads get a larger one). On breach the VM is poisoned —
//!   every further instruction errors — so the abort unwinds through
//!   any nesting of `pcall` instead of being caught and retried. A
//!   single long-running C call cannot be interrupted mid-call; the
//!   deadline fires on the next instruction after it returns, which
//!   is why the one C call whose cost is exponential in its inputs
//!   is budgeted before it starts (next bullet).
//! - **Pattern work budget**: `string.find`/`match`/`gmatch`/`gsub`
//!   (including method syntax) run through a guard that estimates
//!   matcher work from the subject length and the pattern's
//!   quantifier/back-reference count and refuses — as an ordinary
//!   catchable Lua error — pairs whose estimate exceeds the
//!   sandbox budget. Nested quantifiers over a failing subject
//!   otherwise backtrack exponentially inside one uninterruptible
//!   C call (measured: about 23 s at subject length 28, hours
//!   around 40), freezing checkout despite the budgets above. The
//!   guard also checks the invocation deadline before delegating,
//!   so repeated admitted calls cannot outrun it between
//!   counting-hook firings, and a non-Lua `gsub` replacement
//!   function is wrapped with the same check per match (it runs
//!   once per match inside the one C call, executing no Lua
//!   instructions, so a host binding fed by captures would
//!   otherwise fire unbounded by either budget). Ordinary
//!   patterns (anchored prefixes, captures, plain find) are
//!   unaffected.
//! - **Sort work budget**: `table.sort` is likewise one C call
//!   executing no Lua instructions, and its cost is comparisons
//!   times a memcmp of the compared strings' common prefix — a
//!   table built by `table.move` doubling alternating two
//!   strings that differ only after a 1 MB prefix measured about
//!   2.3 s in one call. A guard estimates comparison work from
//!   the array length and longest string element and refuses
//!   over-budget sorts as a catchable Lua error, checking the
//!   invocation deadline first. Shapes the estimate cannot be
//!   honest about — an array metatable that can lie about length
//!   or elements, a non-Lua comparator or element `__lt` running
//!   per comparison uncounted — refuse the same way. A Lua
//!   element `__lt` can swap itself to a host function on the
//!   first comparison, so a default-comparison sort over such
//!   elements is charged the memory cap per comparison: small
//!   `__lt` sorts stay admitted, large ones refuse before the
//!   swap. Ordinary sorts of plain arrays are unaffected.
//! - **Deadline-checked size-scaled calls**: every stdlib C call
//!   whose cost scales with a plugin-controlled input size
//!   (`string.format`/`rep`/`upper`/`lower`/`reverse`/`sub`/
//!   `byte`/`pack`/`packsize`/`unpack`/`char`,
//!   `utf8.len`/`codepoint`/`offset`/`char`, `os.date`/`time`
//!   (the table form of `os.time` coerces six
//!   plugin-controlled fields through the C number parser),
//!   and the numeric-string coercion doors `tonumber`,
//!   `select`, and
//!   `math.*`, whose C argument parser scans a plugin-sized
//!   digit string) is linear in an
//!   input or output the memory cap bounds, so it needs no work
//!   budget; its door still checks the invocation deadline
//!   before delegating, so a loop of individually
//!   cheap-to-start C calls cannot outrun the deadline between
//!   counting-hook firings (an unguarded `os.date` loop measured
//!   about 2.1 s past a zero budget). `os.date` additionally
//!   budgets its format directive count before delegating: it is
//!   the one door whose single in-flight call measured past the
//!   hook budget (about 320 ms for 1.25M directives) before the
//!   memory cap stopped it. `string.format` likewise budgets the
//!   conversions one call performs: `%s` invokes an argument's
//!   `__tostring` per conversion and every numeric conversion
//!   coerces a string argument through the C number parser, so
//!   repeating one host-`__tostring` table or one megabyte digit
//!   string through `table.unpack` ran thousands of host calls
//!   (about 2.5 s) or about a gigabyte of parsing (about 1.45 s)
//!   inside a single call past a 50 ms budget; over-budget calls
//!   refuse before the first conversion, counting every object
//!   conversion in a call that carries any `__tostring`, since
//!   that conversion's code can arm initially bare objects
//!   sharing a metatable with a host `__tostring` mid-call.
//!   The other variadic doors that coerce every argument the same way
//!   (`string.char`, `utf8.char`, `math.max`/`min`, and
//!   `string.pack`'s numeric options) carry the same summed
//!   coerced-bytes budget.
//! - **Move range budget**: `table.move` copies element by
//!   element in C, nils included, over a range no memory cap
//!   bounds (measured about 310 ms for 10M nils, tens of seconds
//!   around 1e9); a guard refuses ranges over the sandbox budget
//!   as a catchable Lua error, checking the deadline first.
//! - **Plain arrays at table-loop doors**: `table.insert`/
//!   `remove`/`concat`/`unpack`/`move` and the `string.gsub`
//!   replacement table refuse metatable-bearing tables, the
//!   honesty rule `table.sort` already follows. Insert/remove
//!   shift in C over a length taken from `__len`, so a lying
//!   `__len` invents an unbounded shift no memory cap bounds
//!   (measured about 0.6 s for a 20M lie, tens of seconds at
//!   the length cap); and a deep `__index`/`__newindex` table
//!   chain multiplies every element access in the other doors
//!   by the chain depth in uncounted C (measured about 1.55 s
//!   for an admitted 1M-element move into a 90-deep chained
//!   destination). A stateful `__len` can answer a guard and
//!   the real call differently, so no measured length is
//!   honest for a metatable table. Plain arrays stay bounded
//!   by the memory, stack, range, and pattern budgets above.
//! - **Memory limit**: Lua VM is capped at 10 MB to prevent memory
//!   exhaustion from malicious tables or string concatenation.
//! - **No `__gc` finalizers**: `setmetatable` refuses a metatable
//!   carrying a raw `__gc`, as a catchable Lua error. Lua disables
//!   the counting hook while a finalizer executes, and a finalizer
//!   triggered by a host-side GC step between invocations has no
//!   invocation deadline for the guarded doors to check either --
//!   measured, a finalizer looping admitted pattern calls ran
//!   about 9.4 s host-side and a pure host-call loop completed
//!   100,000 calls past the instruction limit, so no budget above
//!   bounds one. Marking for finalization happens at
//!   `setmetatable` time (adding `__gc` to the metatable later
//!   does not mark the table), which makes that call the choke
//!   point. `__close` stays available: it runs as ordinary counted
//!   Lua under both budgets.
//!
//! # Hooks
//!
//! | Lua function | Permission | Signature | Called when |
//! |---|---|---|---|
//! | `apply_discount` | `cart:write` | `(lines_json) → {percent, label} \| nil` | Before sale creation |
//! | `calc_line_tax` | `tax:write` | `(sku, qty, unit_price_minor, currency) → {rate_bps, is_inclusive} \| nil` | During tax computation |
//! | `validate_order` | `cart:read` | `(lines_json, total_minor, currency) → string[]` | Before completion |

// RUST-06: deny at crate root — the only unsafe items are the two
// `unsafe impl Send/Sync` for `LuaRuntime` below, each narrowly scoped
// with `#[allow(unsafe_code)]` and a `// SAFETY:` rationale.
#![deny(unsafe_code)]

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub mod bridge;
mod deadline_guards;
pub mod error;
mod script_file;

#[cfg(test)]
use deadline_guards::MAX_OS_DATE_DIRECTIVES;
use deadline_guards::{check_invocation_deadline, install_deadline_guards, install_poison_hook};
use script_file::read_script_file;
#[cfg(test)]
use script_file::{open_script_file, read_opened_script_file};

pub use bridge::LuaEventBridge;
pub use error::LuaError;

/// Maximum number of Lua bytecode instructions before the VM is interrupted.
/// Prevents infinite loops and runaway CPU from buggy or malicious scripts.
const INSTRUCTION_LIMIT: u64 = 100_000;

/// Instructions between deadline/counter checks in the VM hook. The
/// interval bounds how far work with no wrappable deadline door can
/// outrun the wall-clock budget between checks -- above all operator
/// coercion of numeric strings, which parses a plugin-sized digit
/// string in C per arithmetic instruction (about 5 ms for 1 MB,
/// about 17 ms for 3 MB, measured). At 1 000 a 200-iteration `-big`
/// loop over a 1 MB digit string never tripped the hook and ran
/// about 1.1 s past a zero budget to completion; at 10 the same loop
/// aborts in about 14 ms (about 33 ms at 3 MB, about 21 ms
/// unrolled). The callback cost stays negligible: a near-cap
/// ~90 000-instruction script measured about 2.3 ms per invocation
/// at this interval against about 0.8 ms at 1 000 -- about 1.5 ms
/// worst case against the 250 ms hook budget.
const HOOK_INTERVAL: u32 = 10;

/// Wall-clock budget for one business-rule hook invocation. Pure Lua is
/// already bounded by [`INSTRUCTION_LIMIT`]; this bounds C-call-heavy
/// scripts that stay under the instruction count while burning time.
const HOOK_BUDGET: Duration = Duration::from_millis(250);

/// Wall-clock budget for one script load (top-level plugin code may do
/// more setup work than a per-sale hook). A `load_dir` call is one
/// load: the whole set shares this budget (and the instruction cap)
/// instead of each file starting a fresh one.
const LOAD_BUDGET: Duration = Duration::from_secs(2);

/// Stable chunk name for plugin code at both load doors. The
/// default mlua chunk name is the Rust caller location, so script
/// errors embedded this crate's source path and line number --
/// meaningless to a plugin author and a build-path leak in any
/// error string a merchant sees. The `=` prefix is Lua's custom
/// chunk-name form, displayed verbatim as `plugin:<line>`; hooks
/// defined by a load inherit it in their tracebacks.
const PLUGIN_CHUNK_NAME: &str = "=plugin";

/// Per-invocation execution budget state shared with the VM hook.
///
/// `depth` makes the guard re-entrant: nested invocations (a load that
/// triggers another load, an event callback that fires an event) share
/// the outermost counter and the tightest deadline, and a poisoned VM
/// stays poisoned until the outermost invocation unwinds — otherwise
/// an inner abort could be caught and the outer script would resume
/// with a fresh budget.
#[derive(Default)]
pub(crate) struct InvocationState {
    depth: usize,
    instructions: u64,
    deadline: Option<Instant>,
    poisoned: bool,
}

/// RAII guard bounding one Lua invocation; see
/// [`LuaRuntime::invocation_guard`].
pub struct InvocationGuard<'a> {
    runtime: &'a LuaRuntime,
}

impl Drop for InvocationGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.runtime.state.lock().unwrap_or_else(|e| e.into_inner());
        state.depth = state.depth.saturating_sub(1);
        if state.depth == 0 {
            state.instructions = 0;
            state.deadline = None;
            if state.poisoned {
                state.poisoned = false;
                drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
                // A failed reinstall leaves the poison hook (or a broken
                // VM) in place; the next `begin_invocation` retries and
                // fails closed before any Lua runs.
                if let Err(e) = install_budget_hook(&self.runtime.lua, &self.runtime.state) {
                    tracing::error!(error = %e, "failed to reinstall Lua budget hook");
                }
            }
        }
    }
}

/// Install the budget hook: every [`HOOK_INTERVAL`] instructions, count
/// against the per-invocation cap and check the wall-clock deadline.
/// On breach, replace the hook with one that errors on *every*
/// instruction. That is what makes the abort uncatchable in effect:
/// a `pcall` can catch the first error, but the very next instruction
/// runs in the caller's scope and errors again, unwinding one `pcall`
/// layer per instruction until the error reaches Rust. Finite nesting
/// therefore always terminates.
fn install_budget_hook(lua: &mlua::Lua, state: &Arc<Mutex<InvocationState>>) -> mlua::Result<()> {
    let state = Arc::clone(state);
    lua.set_hook(
        mlua::HookTriggers::new().every_nth_instruction(HOOK_INTERVAL),
        move |lua, _| {
            let breach = {
                let mut state = state.lock().unwrap_or_else(|e| e.into_inner());
                state.instructions += u64::from(HOOK_INTERVAL);
                if state.poisoned {
                    Some("script aborted: invocation budget exceeded".to_string())
                } else if state.instructions > INSTRUCTION_LIMIT {
                    state.poisoned = true;
                    Some(format!(
                        "script aborted: instruction limit exceeded ({INSTRUCTION_LIMIT})"
                    ))
                } else if state.deadline.is_some_and(|d| Instant::now() >= d) {
                    state.poisoned = true;
                    Some("script aborted: invocation deadline exceeded".to_string())
                } else {
                    None
                }
            };
            match breach {
                None => Ok(mlua::VmState::Continue),
                Some(message) => {
                    install_poison_hook(lua, &message);
                    Err(mlua::Error::RuntimeError(message))
                }
            }
        },
    )
}

/// Budget for one pattern-matching call, in estimated matcher
/// steps (see [`pattern_work_estimate`]). The estimate deliberately
/// over-counts — it charges `(subject + 1)` per quantifier where
/// the real partition count divides by the quantifier factorial —
/// so an admitted call's true matcher work stays in the low
/// millions of simple C steps (tens of milliseconds at most,
/// measured), a small fraction of the 250 ms hook budget. The
/// exponential shapes this refuses estimate in the billions.
/// Legitimate plugin patterns sit far below it: an anchored SKU
/// prefix estimates in single digits, a trim pattern
/// (`^%s*(.-)%s*$`) on a 100-byte subject around a million, an
/// email-shaped pattern on a 30-byte subject under a million.
const MAX_PATTERN_WORK: u64 = 4_000_000;

/// Estimate the matcher work of one pattern call, saturating above
/// [`MAX_PATTERN_WORK`].
///
/// Lua's matcher backtracks over every way the quantified items
/// can partition the subject, so work grows as roughly
/// `(subject_len + 1) ^ k` for `k` quantified items, times another
/// `subject_len` factor when the pattern is unanchored (the matcher
/// retries at every start position; `gsub`/`gmatch` likewise scan).
/// Back-references (`%1`..`%9`) and balanced matches (`%bxy`) each
/// add a subject-length factor of their own and count as
/// quantified items; frontier patterns (`%f[set]`) count too,
/// conservatively, though each check is constant-time. A literal scan term
/// (`subject_len * pattern_len`, or just `pattern_len` when
/// anchored) covers quantifier-free patterns. Plain find is a
/// literal search, so it pays only the scan term. The count is
/// conservative by design: quantifier characters inside `[...]`
/// sets and escaped with `%` are literals and do not count, but a
/// quantifier after a capture group (a literal in Lua patterns)
/// does — refusing a rare odd pattern beats admitting an
/// exponential one.
fn pattern_work_estimate(subject_len: usize, pattern: &[u8], plain: bool) -> u64 {
    let anchored = !plain && pattern.first() == Some(&b'^');
    let mut quantified: u32 = 0;
    if !plain {
        let mut i = 0;
        while i < pattern.len() {
            match pattern[i] {
                b'%' if i + 1 < pattern.len() => {
                    match pattern[i + 1] {
                        // `%bxy` balanced match: scans the subject.
                        b'b' => {
                            quantified += 1;
                            i += 4;
                        }
                        // `%f[set]` frontier: set follows the escape.
                        b'f' => {
                            quantified += 1;
                            i += 2;
                            i = skip_pattern_set(pattern, i);
                        }
                        // Back-reference: compares a captured span.
                        b'1'..=b'9' => {
                            quantified += 1;
                            i += 2;
                        }
                        // Escaped literal or character class (`%d`).
                        _ => i += 2,
                    }
                }
                b'[' => i = skip_pattern_set(pattern, i),
                _ => i += 1,
            }
            // A quantifier binds to the item just consumed.
            if i < pattern.len() && matches!(pattern[i], b'*' | b'+' | b'-' | b'?') {
                quantified += 1;
                i += 1;
            }
        }
    }
    let exponent = quantified + u32::from(!anchored);
    let base = subject_len as u64 + 1;
    let mut work: u64 = 1;
    for _ in 0..exponent {
        work = work.saturating_mul(base);
        if work > MAX_PATTERN_WORK {
            return work;
        }
    }
    let scan = if anchored {
        pattern.len() as u64
    } else {
        (subject_len as u64).saturating_mul(pattern.len() as u64)
    };
    work.saturating_add(scan)
}

/// Index just past the `[...]` set starting at `i` (or past the end
/// of the pattern for an unterminated set, which the real matcher
/// then refuses as malformed).
fn skip_pattern_set(pattern: &[u8], mut i: usize) -> usize {
    if pattern.get(i) != Some(&b'[') {
        return i;
    }
    i += 1;
    if pattern.get(i) == Some(&b'^') {
        i += 1;
    }
    // A `]` immediately after `[` or `[^` is a literal member.
    if pattern.get(i) == Some(&b']') {
        i += 1;
    }
    while i < pattern.len() && pattern[i] != b']' {
        // `%x` inside a set is an escape/class, never the closer.
        i += if pattern[i] == b'%' { 2 } else { 1 };
    }
    i + 1
}

/// Refuse a pattern call whose estimated matcher work exceeds
/// [`MAX_PATTERN_WORK`], as an ordinary Lua error the plugin can
/// `pcall`-catch and fall back from.
fn check_pattern_budget(subject_len: usize, pattern: &[u8], plain: bool) -> mlua::Result<()> {
    if pattern_work_estimate(subject_len, pattern, plain) > MAX_PATTERN_WORK {
        return Err(mlua::Error::RuntimeError(format!(
            "pattern matching refused: estimated matcher work exceeds the sandbox budget ({MAX_PATTERN_WORK} steps); simplify the pattern or shorten the subject"
        )));
    }
    Ok(())
}

/// Byte length of a value the string library would coerce to a
/// string (strings and numbers), or `None` for values the real
/// function refuses instantly with a type error. The coercion is
/// Lua's own (`coerce_string`), not Rust formatting: Lua renders
/// `1e308` as `"1e+308"` (6 bytes) where Rust prints 309 digits,
/// so measuring with Rust formatting refused legitimate pattern
/// calls on numeric subjects, and a numeric pattern's real bytes
/// (quantifier characters included) were never what the estimate
/// counted.
fn coercible_string_len(lua: &mlua::Lua, value: &mlua::Value) -> Option<usize> {
    lua.coerce_string(value.clone())
        .ok()
        .flatten()
        .map(|s| s.as_bytes().len())
}

/// Bytes of a coercible pattern argument; see
/// [`coercible_string_len`].
pub(crate) fn coercible_string_bytes(lua: &mlua::Lua, value: &mlua::Value) -> Option<Vec<u8>> {
    lua.coerce_string(value.clone())
        .ok()
        .flatten()
        .map(|s| s.as_bytes().to_vec())
}

/// Wrap the four pattern functions in the real `string` table with
/// the work-budget and deadline guard, before the read-only proxy
/// is layered over the table — so `string.match(...)` and
/// `subject:match(...)` (which resolves through the same table)
/// both reach the guard, and no plugin can recover the unwrapped
/// originals (`debug` is removed, the proxy and string metatable
/// are protected). Arguments and results pass through untouched,
/// including `gsub` replacement functions/tables and captures;
/// the `gmatch` iterator is wrapped the same way so each step
/// re-checks the deadline.
fn install_pattern_guards(
    lua: &mlua::Lua,
    state: &Arc<Mutex<InvocationState>>,
) -> Result<(), LuaError> {
    let string_tbl: mlua::Table = lua
        .globals()
        .get("string")
        .map_err(|e| LuaError::Init(e.to_string()))?;
    for name in ["find", "match", "gmatch", "gsub"] {
        let original: mlua::Function = string_tbl
            .get(name)
            .map_err(|e| LuaError::Init(e.to_string()))?;
        let state = Arc::clone(state);
        let is_find = name == "find";
        let is_gmatch = name == "gmatch";
        let is_gsub = name == "gsub";
        let wrapper = lua
            .create_function(
                move |lua, args: mlua::Variadic<mlua::Value>| -> mlua::Result<mlua::Variadic<mlua::Value>> {
                    check_invocation_deadline(lua, &state)?;
                    let mut args: Vec<mlua::Value> = args.into_iter().collect();
                    // A metatable replacement table is looked up
                    // once per match in C: a deep `__index` table
                    // chain multiplies that lookup by the chain
                    // depth, uncounted (measured about 263 ms over
                    // a 200k subject, about 2.6 s at the largest
                    // subject the pattern budget admits). A plain
                    // replacement table is one hash lookup per
                    // match, bounded by the subject the budget
                    // already charged for.
                    if is_gsub
                        && let Some(mlua::Value::Table(replacement)) = args.get(2)
                        && replacement.metatable().is_some()
                    {
                        return Err(mlua::Error::RuntimeError(
                            "pattern matching refused: the gsub replacement table has a metatable; use a plain table"
                                .to_string(),
                        ));
                    }
                    // A non-Lua replacement function is called once
                    // per match inside the one C call, executing no
                    // Lua instructions: the entry deadline check
                    // cannot interrupt it, and a host binding fed
                    // by captures (a two-capture pattern into
                    // `oz.log(level, message)`) would fire once per
                    // match, far past the instruction budget that
                    // caps a Lua loop calling the same binding and
                    // far past the deadline. Wrap it with the
                    // per-call deadline check the `gmatch` iterator
                    // already gets; a Lua replacement is
                    // instruction-counted and needs no wrap. This
                    // is the `table.sort` comparator rule applied
                    // by wrapping instead of refusing, so host
                    // replacements inside budget keep working.
                    if is_gsub
                        && let Some(mlua::Value::Function(replacement)) = args.get(2).cloned()
                        && replacement.info().what != "Lua"
                    {
                        let state = Arc::clone(&state);
                        let guarded = lua.create_function(
                            move |lua, args: mlua::Variadic<mlua::Value>| -> mlua::Result<mlua::Variadic<mlua::Value>> {
                                check_invocation_deadline(lua, &state)?;
                                replacement.call(args)
                            },
                        )?;
                        args[2] = mlua::Value::Function(guarded);
                    }
                    if let (Some(subject_len), Some(pattern)) = (
                        args.first().and_then(|v| coercible_string_len(lua, v)),
                        args.get(1).and_then(|v| coercible_string_bytes(lua, v)),
                    ) {
                        // `string.find(s, p, init, plain)`: any truthy
                        // fourth argument makes it a literal search.
                        let plain = is_find
                            && args.get(3).is_some_and(|v| {
                                !matches!(v, mlua::Value::Nil | mlua::Value::Boolean(false))
                            });
                        check_pattern_budget(subject_len, &pattern, plain)?;
                    }
                    let mut results: Vec<mlua::Value> = original
                        .call::<mlua::Variadic<mlua::Value>>(mlua::Variadic::from(args))?
                        .into_iter()
                        .collect();
                    if is_gmatch
                        && let Some(mlua::Value::Function(iterator)) = results.first().cloned()
                    {
                        let state = Arc::clone(&state);
                        let guarded = lua.create_function(
                            move |lua, args: mlua::Variadic<mlua::Value>| -> mlua::Result<mlua::Variadic<mlua::Value>> {
                                check_invocation_deadline(lua, &state)?;
                                iterator.call(args)
                            },
                        )?;
                        results[0] = mlua::Value::Function(guarded);
                    }
                    Ok(mlua::Variadic::from(results))
                },
            )
            .map_err(|e| LuaError::Init(e.to_string()))?;
        string_tbl
            .set(name, wrapper)
            .map_err(|e| LuaError::Init(e.to_string()))?;
    }
    Ok(())
}

/// Budget for one `table.sort` call, in estimated comparison
/// work (see [`sort_work_estimate`]). Calibrated from measurement
/// in the debug test profile: sorting 262k numbers (about 4.7M
/// comparisons) took about 140 ms, and the 4096-entry sort over
/// strings sharing a 1 MB prefix about 2.3 s — roughly 30 ns per
/// comparison plus memcmp at tens of GB/s. This budget admits a
/// worst case around 60 ms of that measured cost, a fraction of
/// the 250 ms hook budget, while ordinary plugin sorts (cart
/// lines, SKUs) estimate orders of magnitude under it.
const MAX_SORT_WORK: u64 = 512_000_000;

/// Per-comparison cost floor in [`sort_work_estimate`], in
/// byte-equivalents: the C sort loop's own per-comparison work
/// (element fetch, type dispatch) costs about as much as memcmp
/// of a few hundred bytes, so number sorts are budgeted by
/// comparison count even though they compare no string bytes.
const SORT_COMPARISON_OVERHEAD: u64 = 256;

/// Estimate the comparison work of one `table.sort` call,
/// saturating above [`MAX_SORT_WORK`]: roughly `n * ceil(log2 n)`
/// comparisons, each costing the overhead plus up to the longest
/// string element's length (a string comparison memcmps the
/// common prefix, which an attacker makes nearly the whole
/// string by alternating two strings that differ only at the
/// end).
fn sort_work_estimate(n: usize, max_string_len: usize) -> u64 {
    if n < 2 {
        return 0;
    }
    let comparisons = (n as u64).saturating_mul(u64::from(usize::BITS - (n - 1).leading_zeros()));
    comparisons.saturating_mul(SORT_COMPARISON_OVERHEAD.saturating_add(max_string_len as u64))
}

/// Refuse a sort whose estimated comparison work exceeds
/// [`MAX_SORT_WORK`], as an ordinary Lua error the plugin can
/// `pcall`-catch and fall back from. The estimate is only honest
/// for a plain array: a metatable can lie about length and
/// elements between this scan and the sort (stateful
/// `__len`/`__index`), and a C comparator or C `__lt` runs per
/// comparison executing no Lua instructions for the hook to
/// count, so those shapes refuse outright. A Lua comparator is
/// instruction-counted and deadline-checked by the hook on every
/// comparison, so it needs no estimate beyond the deadline check
/// the wrapper already did. A Lua element `__lt` in a
/// default-comparison sort is counted only until it swaps the
/// shared metatable's `__lt` to a host function (or swaps in
/// long-string elements): from the first comparison on, the
/// remaining comparisons can run entirely in C/host code, so
/// the estimate charges such a sort the memory cap per
/// comparison instead of the scanned string length. That admits
/// small `__lt` sorts, whose comparison count bounds any
/// swapped-in host work, and refuses large ones before the
/// first comparison can perform the swap.
fn check_sort_budget(table: &mlua::Table, comparator: Option<&mlua::Value>) -> mlua::Result<()> {
    let refuse = |why: &str| {
        Err(mlua::Error::RuntimeError(format!(
            "sorting refused: {why}; sort a plain array of fewer or shorter elements"
        )))
    };
    let has_lua_comparator = match comparator {
        None | Some(mlua::Value::Nil) => false,
        Some(mlua::Value::Function(f)) if f.info().what == "Lua" => true,
        Some(_) => return refuse("the comparator is not a Lua function"),
    };
    if table.metatable().is_some() {
        return refuse("the array has a metatable");
    }
    let n = table.raw_len();
    // The scan below is uninterruptible Rust work after the
    // deadline check at the door, so a refusal the length alone
    // already decides must not pay for it: the estimate only grows
    // with the longest string and the `__lt` charge, so an array
    // whose zero-string estimate exceeds the budget refuses no
    // matter what the scan would find. Measured, scanning 524288
    // references to one metatable-bearing table (a `raw_get`, a
    // metatable lookup, and an `__lt` lookup per element) burned
    // about 700 ms past the door check for a refusal certain from
    // the length -- nearly three hook budgets in one call.
    if sort_work_estimate(n, 0) > MAX_SORT_WORK {
        return refuse("estimated comparison work exceeds the sandbox budget");
    }
    let mut max_string_len = 0usize;
    let mut has_lua_lt = false;
    for i in 1..=n {
        match table.raw_get::<mlua::Value>(i)? {
            mlua::Value::String(s) => {
                max_string_len = max_string_len.max(s.as_bytes().len());
                if sort_work_estimate(n, max_string_len) > MAX_SORT_WORK {
                    return refuse("estimated comparison work exceeds the sandbox budget");
                }
            }
            mlua::Value::Table(element) => {
                if let Some(metatable) = element.metatable() {
                    match metatable.raw_get::<mlua::Value>("__lt")? {
                        mlua::Value::Nil => {}
                        mlua::Value::Function(f) if f.info().what == "Lua" => {
                            has_lua_lt = true;
                            // Same early exit one arm down: without
                            // a Lua comparator the first Lua `__lt`
                            // already charges the memory cap per
                            // comparison (see the effective-length
                            // charge below), so when that charge
                            // alone exceeds the budget the refusal
                            // is certain and the rest of the scan
                            // is the same uninterruptible waste.
                            if !has_lua_comparator
                                && sort_work_estimate(n, MEMORY_LIMIT) > MAX_SORT_WORK
                            {
                                return refuse(
                                    "estimated comparison work exceeds the sandbox budget",
                                );
                            }
                        }
                        _ => return refuse("an element comparison is not a Lua function"),
                    }
                }
            }
            _ => {}
        }
    }
    // With a Lua comparator every comparison re-enters counted
    // Lua code, so a mid-sort swap stays deadline-checked; in a
    // default-comparison sort it does not (see the doc comment),
    // so charge the worst case a swap can install.
    let effective_max_string_len = if has_lua_lt && !has_lua_comparator {
        max_string_len.max(MEMORY_LIMIT)
    } else {
        max_string_len
    };
    if sort_work_estimate(n, effective_max_string_len) > MAX_SORT_WORK {
        return refuse("estimated comparison work exceeds the sandbox budget");
    }
    Ok(())
}

/// Wrap `table.sort` in the real `table` library with the
/// work-budget and deadline guard, before the read-only proxy is
/// layered over the table — the same placement as
/// [`install_pattern_guards`], so no plugin can recover the
/// unwrapped original. Default-comparison sort is the other
/// stdlib C call whose cost is superlinear in its inputs while
/// executing no Lua instructions: comparisons times a memcmp of
/// the common prefix, over a table `table.move` doubling builds
/// inside the instruction and memory budgets (measured about
/// 2.3 s for 4096 entries over a 1 MB shared prefix, scaling
/// with both). Arguments and results pass through untouched; a
/// non-table first argument delegates so the real function raises
/// its own type error.
fn install_sort_guard(
    lua: &mlua::Lua,
    state: &Arc<Mutex<InvocationState>>,
) -> Result<(), LuaError> {
    let table_tbl: mlua::Table = lua
        .globals()
        .get("table")
        .map_err(|e| LuaError::Init(e.to_string()))?;
    let original: mlua::Function = table_tbl
        .get("sort")
        .map_err(|e| LuaError::Init(e.to_string()))?;
    let state = Arc::clone(state);
    let wrapper = lua
        .create_function(
            move |lua,
                  args: mlua::Variadic<mlua::Value>|
                  -> mlua::Result<mlua::Variadic<mlua::Value>> {
                check_invocation_deadline(lua, &state)?;
                if let Some(mlua::Value::Table(table)) = args.first() {
                    check_sort_budget(table, args.get(1))?;
                }
                original.call(args)
            },
        )
        .map_err(|e| LuaError::Init(e.to_string()))?;
    table_tbl
        .set("sort", wrapper)
        .map_err(|e| LuaError::Init(e.to_string()))?;
    Ok(())
}

/// Wrap the global `setmetatable` so a plugin cannot mark a
/// table for finalization: a metatable carrying a raw `__gc` is
/// refused as a catchable Lua error, everything else delegates
/// untouched (including the real function's own type and
/// protected-metatable errors). Lua disables the counting hook
/// while a finalizer runs, and a finalizer triggered host-side
/// between invocations also escapes the deadline the guarded
/// doors check -- measured about 9.4 s for a finalizer looping
/// 5,000 admitted `string.find` calls and 100,000 completed host
/// calls for a pure host-call loop, where the identical loops
/// inside an invocation abort at the budgets. Marking happens
/// when `setmetatable` sees the raw `__gc`: adding `__gc` to the
/// metatable afterwards does not mark the table, and an
/// `__index`-provided `__gc` never finalizes (metamethod lookup
/// is raw), so refusing here leaves no plugin finalizer to run.
/// Installed after the read-only proxy setup, which uses the
/// real `setmetatable` on trusted metatables; no plugin code has
/// run yet, so no unwrapped original is reachable.
fn install_setmetatable_guard(lua: &mlua::Lua) -> Result<(), LuaError> {
    let original: mlua::Function = lua
        .globals()
        .get("setmetatable")
        .map_err(|e| LuaError::Init(e.to_string()))?;
    let wrapper = lua
        .create_function(
            move |_, args: mlua::Variadic<mlua::Value>| -> mlua::Result<mlua::Variadic<mlua::Value>> {
                if let Some(mlua::Value::Table(metatable)) = args.get(1) {
                    let gc: mlua::Value = metatable.raw_get("__gc")?;
                    if !matches!(gc, mlua::Value::Nil) {
                        return Err(mlua::Error::RuntimeError(
                            "setmetatable refused: __gc finalizers are not available in the sandbox (a finalizer runs outside the instruction and deadline budgets)"
                                .to_string(),
                        ));
                    }
                }
                original.call(args)
            },
        )
        .map_err(|e| LuaError::Init(e.to_string()))?;
    lua.globals()
        .set("setmetatable", wrapper)
        .map_err(|e| LuaError::Init(e.to_string()))?;
    Ok(())
}

/// Maximum element range one `table.move` call may copy. The C
/// loop copies element by element, nils included, executing no
/// Lua instructions, and the range is an explicit argument no
/// memory cap bounds: measured about 310 ms moving 10M nils in
/// the debug test profile, so an uncapped range around 1e9
/// freezes checkout for tens of seconds in one call. This cap
/// bounds one call to roughly 30 ms of that measured cost while
/// staying far above any array a plugin can build inside the
/// instruction and memory budgets.
const MAX_MOVE_RANGE: i128 = 1_000_000;

/// Integer value of an argument the table library would accept
/// as an index, or `None` for values the real function refuses
/// instantly with a type error. The coercion is Lua's own
/// (`coerce_integer`): integers, integral floats, AND strings
/// that parse as integers (`"10000000"`, `"1e7"`, `"0x989680"`).
/// Reading only the numeric forms left the move range guard
/// blind to string indices — `table.move(t, "1", "10000000", 2)`
/// ran the same unbounded C loop the guard exists to refuse.
fn coercible_integer(lua: &mlua::Lua, value: &mlua::Value) -> Option<i128> {
    lua.coerce_integer(value.clone())
        .ok()
        .flatten()
        .map(i128::from)
}

/// Wrap the table-library C-loop doors in the real `table`
/// library with the deadline check and the plain-array refusal
/// (plus the range budget for `move`), before the read-only
/// proxy seals it — the same placement as the pattern and sort
/// guards. `insert`/`remove` previously carried the deadline
/// check alone, which bounds only the loop of calls, not the
/// single call in flight: they shift element by element in C
/// over a `__len` length (a 20M lie measured about 0.6 s in one
/// call, scaling to tens of seconds at the length cap), and
/// `concat`/`unpack` read every element through any `__index`
/// chain. For a plain array the work is bounded by what the
/// plugin could build inside the memory cap
/// (insert/remove/concat), by Lua's own stack cap on results
/// (unpack), or by the range cap (move). Arguments and results
/// pass through untouched; a non-table argument delegates so
/// the real function raises its own type error, and an empty
/// move range (`e < f`) is the no-op Lua defines it as.
fn install_table_guards(
    lua: &mlua::Lua,
    state: &Arc<Mutex<InvocationState>>,
) -> Result<(), LuaError> {
    for name in ["move", "insert", "remove", "concat", "unpack"] {
        let table_tbl: mlua::Table = lua
            .globals()
            .get("table")
            .map_err(|e| LuaError::Init(e.to_string()))?;
        let original: mlua::Function = table_tbl
            .get(name)
            .map_err(|e| LuaError::Init(e.to_string()))?;
        let state = Arc::clone(state);
        let wrapper = lua
            .create_function(
                move |lua, args: mlua::Variadic<mlua::Value>| -> mlua::Result<mlua::Variadic<mlua::Value>> {
                    check_invocation_deadline(lua, &state)?;
                    if name != "move" {
                        if let Some(mlua::Value::Table(table)) = args.first() {
                            check_plain_array(table, &format!("table.{name}"))?;
                        }
                        return original.call(args);
                    }
                    // A metatable on either side multiplies every
                    // copied element by its `__index`/`__newindex`
                    // chain depth in uncounted C (measured about
                    // 1.55 s for an admitted 1M-element move into a
                    // 90-deep chained destination), so the range cap
                    // is only honest for plain arrays — the sort
                    // guard's rule. An absent destination is the
                    // source, already checked.
                    for side in [args.first(), args.get(4)] {
                        if let Some(mlua::Value::Table(table)) = side {
                            check_plain_array(table, "move")?;
                        }
                    }
                    if let (Some(first), Some(last)) = (
                        args.get(1).and_then(|v| coercible_integer(lua, v)),
                        args.get(2).and_then(|v| coercible_integer(lua, v)),
                    ) && last - first + 1 > MAX_MOVE_RANGE
                    {
                        return Err(mlua::Error::RuntimeError(format!(
                            "move refused: range exceeds the sandbox budget ({MAX_MOVE_RANGE} elements); move fewer elements"
                        )));
                    }
                    original.call(args)
                },
            )
            .map_err(|e| LuaError::Init(e.to_string()))?;
        table_tbl
            .set(name, wrapper)
            .map_err(|e| LuaError::Init(e.to_string()))?;
    }
    Ok(())
}

/// Refuse a metatable-bearing table at a table-library C-loop
/// door, as an ordinary Lua error the plugin can `pcall`-catch
/// and fall back from. The estimate/budget at each such door is
/// only honest for a plain array: `__len` can lie about (or
/// statefully change) the length insert/remove shift over, and
/// an `__index`/`__newindex` table chain multiplies every
/// element access by the chain depth in C that executes no Lua
/// instructions for the hook to count.
fn check_plain_array(table: &mlua::Table, door: &str) -> mlua::Result<()> {
    if table.metatable().is_some() {
        return Err(mlua::Error::RuntimeError(format!(
            "{door} refused: the array has a metatable; use a plain array"
        )));
    }
    Ok(())
}

/// Maximum memory (in bytes) the Lua VM can allocate before being interrupted.
/// 10 MB — enough for typical discount/tax/validation scripts.
const MEMORY_LIMIT: usize = 10 * 1024 * 1024; // 10 MiB

/// Maximum `calc_line_tax` rate in basis points (1_000_000 bps = 10,000%).
///
/// Mirrors `kasirmu-core`'s TAX-04 `MAX_TAX_RATE_BPS` bound on authored
/// tax rates. Duplicated here rather than imported because this crate
/// must not depend on the core store; the parse site is the only door a
/// plugin rate passes through, so the bound is enforced there. Public
/// so `kasirmu-plugin`'s cross-crate pin test can assert the mirror
/// still equals the authoritative constant.
pub const MAX_TAX_RATE_BPS: i64 = 1_000_000;

/// Maximum script size (1 MiB) every load door will accept: the
/// file doors ([`LuaRuntime::load_file`],
/// [`LuaRuntime::load_file_in_env`], and [`LuaRuntime::load_dir`]
/// through them) refuse to read past it, and the string doors
/// ([`LuaRuntime::load_str`], [`LuaRuntime::load_str_in_env`])
/// refuse a source past it before compiling.
///
/// Mirrors `kasirmu-plugin`'s loader cap of the same name/value:
/// duplicated here rather than imported because this crate must not
/// depend on the plugin manager, and the read site is the door a
/// script file passes through, so the bound is enforced there too.
/// Public so a cross-crate pin test can assert the mirror still
/// equals the loader constant, as with [`MAX_TAX_RATE_BPS`]. The
/// 10 MiB VM cap cannot substitute: an unbounded host read
/// allocates the whole file before the VM sees a byte.
pub const MAX_SCRIPT_FILE_SIZE: u64 = 1024 * 1024;

/// Refuse a script source past [`MAX_SCRIPT_FILE_SIZE`] before
/// any of it compiles or executes. The file doors bound their
/// read at the same cap, but the string doors took a source of
/// any size: compilation is one uninterruptible C parse the
/// counting hook never observes, so an oversized source burned
/// parse time and parser allocation far past the load deadline
/// before the first instruction could be budgeted. The plugin
/// loader caps its reads at this same bound, so no legitimate
/// script is refused by enforcing it at this boundary too.
fn check_script_size(code: &str) -> Result<(), LuaError> {
    if code.len() as u64 > MAX_SCRIPT_FILE_SIZE {
        return Err(LuaError::Load(format!(
            "script exceeds maximum script size ({MAX_SCRIPT_FILE_SIZE} bytes)"
        )));
    }
    Ok(())
}

/// Aggregate bounds for one [`LuaRuntime::load_dir`] call,
/// mirroring the plugin loader's set caps (`MAX_PLUGIN_DIR_ENTRIES`
/// / `MAX_PLUGINS` / `MAX_TOTAL_SCRIPT_BYTES` in `kasirmu-plugin`,
/// duplicated for the same no-dependency reason as
/// [`MAX_SCRIPT_FILE_SIZE`]). The per-file cap bounds one script,
/// never the set: the scan collected every directory entry into a
/// `Vec`, then read and executed every `.lua` file, each with a
/// fresh load budget, so a directory of N near-cap files cost N
/// MiB of host reads and N load budgets of startup work with no
/// bound at all. Past any cap the load refuses whole rather than
/// truncating: dropping the excess silently would disarm whatever
/// hooks the dropped files define behind an `Ok(())`. The budgets
/// are aggregate too: the call holds one load guard throughout,
/// so the set shares a single instruction cap and deadline.
const MAX_LOAD_DIR_ENTRIES: usize = 1024;
const MAX_LOAD_DIR_FILES: usize = 128;
const MAX_LOAD_DIR_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// Cap on a plugin-raised error message retained in
/// [`LuaError::Script`], enforced where an `mlua` error crosses
/// into Rust. The error string is plugin-controlled: the bridge
/// already caps retained callback errors at 4 KiB and
/// `validate_order` lists at 64 KiB, but the load/hook doors
/// copied the whole message (up to the 10 MiB VM cap), so one
/// buggy or hostile plugin made every load/checkout allocate,
/// log, and surface a multi-MiB string. 4 KiB matches the
/// bridge's per-error budget; the truncation is marked, and the
/// cut lands on a char boundary.
const MAX_SCRIPT_ERROR_BYTES: usize = 4096;

fn script_error(error: mlua::Error) -> LuaError {
    let message = error.to_string();
    if message.len() <= MAX_SCRIPT_ERROR_BYTES {
        return LuaError::Script(message);
    }
    let mut end = MAX_SCRIPT_ERROR_BYTES;
    while !message.is_char_boundary(end) {
        end -= 1;
    }
    LuaError::Script(format!("{}... [truncated]", &message[..end]))
}

/// A line item passed into Lua business-rule hooks.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CartLineData {
    /// Stock-keeping unit code.
    pub sku: String,
    /// Quantity in this line.
    pub qty: i64,
    /// Unit price in minor units.
    pub unit_price_minor: i64,
    /// ISO-4217 currency code.
    pub currency: String,
}

/// Result returned from a Lua `apply_discount` hook.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct DiscountResult {
    /// Discount percentage (0–100).
    pub percent: i64,
    /// Optional human-readable label.
    #[serde(default)]
    pub label: Option<String>,
}

/// Tax-rate override returned from a Lua `calc_line_tax` hook.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct TaxOverride {
    /// Rate in basis points (e.g. 1000 = 10%).
    pub rate_bps: i64,
    /// Whether the tax is inclusive of the displayed price.
    #[serde(default)]
    pub is_inclusive: bool,
}

/// A sandboxed Lua scripting runtime.
///
/// Create one instance per application, then load scripts via
/// [`load_file`](LuaRuntime::load_file) or
/// [`load_dir`](LuaRuntime::load_dir). Business-rule hooks are
/// optional — if no script defines them, the hooks return `Ok(None)`.
pub struct LuaRuntime {
    lua: mlua::Lua,
    state: Arc<Mutex<InvocationState>>,
    hook_budget: Duration,
    load_budget: Duration,
}

// LUA-A/LUA-B: this type deliberately implements NEITHER `Send` nor `Sync`
// by hand. `mlua::Lua` is `Send` (the `send` feature) but is NOT `Sync`,
// because Lua state must not be entered concurrently; the crate used to
// `unsafe impl Sync` here on the strength of a comment claiming "used behind a
// Mutex" — which nothing enforced. `LuaRuntime` is `pub` with a `pub fn new()`,
// so the impl made `Arc<LuaRuntime>` `Send + Sync` and any holder could reach
// the `&self` API from many threads with no lock at all (reproduced:
// STATUS_ACCESS_VIOLATION). Neither impl is needed: every real holder is a
// `tokio::sync::Mutex`, which is `Sync` for a `Send` `T`, and `PluginManager`
// (which owns the runtime) needs only `Send`, which `mlua` supplies.

impl Default for LuaRuntime {
    fn default() -> Self {
        // SAFETY: `Default` must be infallible; creation only fails on VM-init programming errors (memory-limit / hook install).
        Self::create().expect("Failed to initialize LuaRuntime")
    }
}

impl LuaRuntime {
    /// Create a new sandboxed Lua VM.
    ///
    /// Removes dangerous globals, sets memory limits, and sets instruction limit.
    pub fn new() -> Result<Self, LuaError> {
        Self::create()
    }

    fn create() -> Result<Self, LuaError> {
        let lua = mlua::Lua::new();

        // Enforce 10 MiB native memory limit in Lua VM
        lua.set_memory_limit(MEMORY_LIMIT)
            .map_err(|e| LuaError::Init(format!("set memory limit failed: {e}")))?;

        // Invocation budget state first: the pattern guards installed
        // in the sandbox below capture it for their deadline check.
        let state = Arc::new(Mutex::new(InvocationState::default()));

        // Sandbox: strip dangerous globals.
        {
            let globals = lua.globals();

            // Fully remove: these globals are always dangerous.
            let remove = &[
                "io",
                "loadfile",
                "dofile",
                "require",
                "package",
                "debug",
                "rawget",
                "rawset",
                "rawequal",
                "rawlen",
                "collectgarbage",
                "module",
                "load",
                // Ungated output channels: `oz.log` requires the
                // `log:write` permission, so `print` (stdout) and
                // `warn` (stderr) must not let a plugin without that
                // permission write output — or spam it, one call
                // emitting a multi-MiB string the instruction budget
                // barely throttles. No script in this repository
                // uses either.
                "print",
                "warn",
                // LUA-C: Lua hooks are per-thread state, so `coroutine.wrap` runs
                // its body on a NEW Lua thread that the instruction-limit hook
                // below never observes — a coroutine could loop past
                // INSTRUCTION_LIMIT indefinitely (reproduced: 200 000 iterations
                // completed while the identical main-thread loop aborted at 100K).
                // No script or plugin in this repository uses coroutines, so
                // removing the global closes the bypass without taking anything
                // away. The 10 MiB memory cap still applies to coroutines; this
                // restores the CPU bound the doc already promises.
                "coroutine",
            ];
            for name in remove {
                globals
                    .set(*name, mlua::Value::Nil)
                    .map_err(|e| LuaError::Init(e.to_string()))?;
            }

            // Partially remove `os`: keep read-only time functions, strip execution capabilities.
            let safe_os = lua
                .create_table()
                .map_err(|e| LuaError::Init(e.to_string()))?;
            if let Ok(real_os) = globals.get::<mlua::Table>("os") {
                for safe_key in &["date", "time", "clock"] {
                    if let Ok(val) = real_os.get::<mlua::Value>(*safe_key) {
                        safe_os
                            .set(*safe_key, val)
                            .map_err(|e| LuaError::Init(e.to_string()))?;
                    }
                }
            }
            globals
                .set("os", safe_os)
                .map_err(|e| LuaError::Init(e.to_string()))?;

            // Pattern and sort work budgets
            // (LUA-PATTERN-BACKTRACKING-DOS-01 and its table.sort
            // twin): wrap find/match/gmatch/gsub in the real string
            // table and sort in the real table library before the
            // read-only proxy below seals them.
            install_pattern_guards(&lua, &state)?;
            install_sort_guard(&lua, &state)?;
            install_deadline_guards(&lua, &state)?;
            install_table_guards(&lua, &state)?;

            // Removed library functions (see the module doc):
            // `string.dump` has no loader to feed inside the
            // sandbox, and `math.randomseed` reseeds VM-global
            // RNG state shared by every plugin through the
            // read-only `math` proxy below. Nil in the real
            // tables, before the proxies seal them, so method
            // syntax and `pairs` census see the same absence.
            for (library, name) in [("string", "dump"), ("math", "randomseed")] {
                let library_tbl: mlua::Table = globals
                    .get(library)
                    .map_err(|e| LuaError::Init(e.to_string()))?;
                library_tbl
                    .set(name, mlua::Value::Nil)
                    .map_err(|e| LuaError::Init(e.to_string()))?;
            }

            // PLG-04 shared-table hardening. Per-plugin `_ENV`s chain
            // `__index` to these globals, so every plugin resolves
            // `string`/`table`/`math`/`utf8`/`os` to the SAME tables:
            // measured, plugin A assigning `string.format = evil`
            // (or reaching the table via
            // `getmetatable("").__index`) rewrote plugin B's standard
            // library. A `__newindex` guard on the real tables would
            // not stop that — it only fires for ABSENT keys, and
            // `format` already exists — so each library is replaced
            // by an empty read-only proxy whose `__index` is the real
            // table. The proxy metatable is protected
            // (`__metatable`), so `getmetatable` cannot hand back the
            // real table, and `__pairs` iterates through a closure
            // because the stock iterator state IS the real table.
            // The string metatable's `__index` is repointed at the
            // proxy (so `("x"):upper()` still resolves) and protected
            // the same way. `getmetatable`/`setmetatable` themselves
            // stay available: plugin-local tables are a legitimate
            // pattern, and every shared table a plugin can reach is
            // now either a proxy or protected.
            lua.load(
                r#"
                local next, error = next, error
                local setmetatable, getmetatable = setmetatable, getmetatable
                local function readonly(real)
                    local proxy = {}
                    setmetatable(proxy, {
                        __index = real,
                        __newindex = function()
                            error("attempt to modify a read-only sandbox library table")
                        end,
                        __metatable = "protected",
                        __pairs = function()
                            local key
                            return function()
                                local value
                                key, value = next(real, key)
                                return key, value
                            end
                        end,
                    })
                    return proxy
                end
                string = readonly(string)
                table = readonly(table)
                math = readonly(math)
                utf8 = readonly(utf8)
                os = readonly(os)
                local string_mt = getmetatable("")
                string_mt.__index = string
                string_mt.__metatable = "protected"
                "#,
            )
            .exec()
            .map_err(|e| LuaError::Init(e.to_string()))?;

            // No plugin __gc finalizers (see
            // install_setmetatable_guard); after the trusted
            // read-only setup above, before any plugin code runs.
            install_setmetatable_guard(&lua)?;
        }

        install_budget_hook(&lua, &state).map_err(|e| LuaError::Init(e.to_string()))?;

        Ok(Self {
            lua,
            state,
            hook_budget: HOOK_BUDGET,
            load_budget: LOAD_BUDGET,
        })
    }

    /// Bound one Lua invocation by the hook budget. Every entry point
    /// that calls into Lua (hook doors below, and the plugin manager's
    /// event dispatch) holds this guard for the duration of the call;
    /// see `InvocationState` for the nesting semantics.
    pub fn invocation_guard(&self) -> InvocationGuard<'_> {
        self.begin_invocation(self.hook_budget)
    }

    fn load_guard(&self) -> InvocationGuard<'_> {
        self.begin_invocation(self.load_budget)
    }

    fn begin_invocation(&self, budget: Duration) -> InvocationGuard<'_> {
        let deadline = Instant::now() + budget;
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.depth == 0 {
            state.instructions = 0;
            state.poisoned = false;
            state.deadline = Some(deadline);
            drop(state); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
            // INVARIANT: install failure panics (fail closed) rather than
            // running Lua without the budget hook — that is the one outcome
            // this guard exists to prevent, and install failure is a VM-init
            // programming error (init propagates it as such). A previous
            // invocation may have left the poison hook installed if its
            // guard was forgotten; always start from the counting hook.
            install_budget_hook(&self.lua, &self.state)
                .expect("failed to install Lua invocation budget hook");
            let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
            state.depth = 1;
        } else {
            state.deadline = Some(match state.deadline {
                Some(existing) => existing.min(deadline),
                None => deadline,
            });
            state.depth += 1;
        }
        InvocationGuard { runtime: self }
    }

    /// Test seam: a runtime whose hook budget is `budget`, so deadline
    /// behaviour is testable without waiting out the production budget.
    #[cfg(test)]
    pub(crate) fn with_hook_budget(budget: Duration) -> Result<Self, LuaError> {
        let mut runtime = Self::new()?;
        runtime.hook_budget = budget;
        Ok(runtime)
    }

    /// Load a Lua script from a file path.
    ///
    /// The file must be a regular file of at most
    /// [`MAX_SCRIPT_FILE_SIZE`] bytes; oversized and
    /// non-regular files refuse before anything executes.
    pub fn load_file(&self, path: impl AsRef<Path>) -> Result<(), LuaError> {
        let code = read_script_file(path.as_ref())?;
        self.load_str(&code)
    }

    /// Load a Lua script from a string into the shared globals.
    ///
    /// Atomic w.r.t. top-level definitions: if the script errors
    /// (runtime, instruction limit, syntax), globals are restored to
    /// exactly their pre-load state — keys the script added are
    /// removed, keys it overwrote or deleted are restored. Without
    /// this, a script that defined `validate_order` and then errored
    /// returned `Err` yet left the hook live. The boundary is
    /// top-level keys (plus the globals metatable): mutating a
    /// pre-existing nested table, closure upvalue state, or an
    /// external registration made during the failed load is NOT
    /// rolled back.
    pub fn load_str(&self, code: &str) -> Result<(), LuaError> {
        check_script_size(code)?;
        let code = strip_chunk_prefix(code);
        let _guard = self.load_guard();
        let globals = self.lua.globals();
        // The code loads as the chunk itself, never wrapped in a
        // Lua-level `pcall(function() ... end)` that re-raises via
        // a bare `error(err)` lookup: that lookup resolves in the
        // plugin's own environment after its code ran, so
        // `error = function() end` turned the re-raise into a
        // no-op -- the failed load reported success and its
        // partial definitions stayed live, defeating the rollback
        // below. Loading directly also keeps error line numbers
        // pointing at the plugin's own lines.
        run_atomic(&globals, || {
            self.lua
                .load(code)
                .set_name(PLUGIN_CHUNK_NAME)
                .exec()
                .map_err(script_error)
        })
    }

    /// Load a Lua script from a string into a caller-provided environment.
    ///
    /// Used for per-plugin isolation (PLG-04): each plugin is loaded with its
    /// own `_ENV` table so plugins cannot overwrite one another's globals. The
    /// environment should chain `__index` to the sandboxed globals so standard
    /// libraries still resolve.
    ///
    /// The isolation contract is enforced here, at the crate boundary,
    /// not left to the caller: `_G` is pointed at the plugin's own env
    /// (otherwise `_G` resolves through the `__index` chain to the
    /// shared globals, and `_G.validate_order = ...` hijacks the
    /// global hook), and the env metatable is protected (otherwise
    /// `getmetatable(_ENV).__index` hands the plugin the shared
    /// globals table itself, and `setmetatable(_ENV, ...)` can break
    /// the chain later loads in the same env rely on). Both were
    /// measured escapes before this hardening.
    ///
    /// Atomic w.r.t. top-level definitions, as [`load_str`]: a
    /// failed load (including a failed reload over a working plugin)
    /// leaves `env` exactly as it was — no hook or helper defined
    /// before the error stays live, prior definitions are restored,
    /// and `_G`/the protected env metatable survive a script that
    /// overwrote them before erroring. Nested-table mutation,
    /// closure upvalue state, and external registrations (e.g.
    /// `oz.on` / `oz.register_hook`) made during the failed load are
    /// NOT rolled back; the plugin manager already aborts
    /// construction on a load error, so those never go live through
    /// it.
    ///
    /// [`load_str`]: LuaRuntime::load_str
    pub fn load_str_in_env(&self, code: &str, env: &mlua::Table) -> Result<(), LuaError> {
        check_script_size(code)?;
        let code = strip_chunk_prefix(code);
        let _guard = self.load_guard();
        // The env contract is a metatable chaining `__index` to
        // the sandboxed globals. A bare env cannot resolve any
        // library or global, so refuse fail-closed here rather
        // than letting a hook that happens to touch no global
        // load live and fail only when first called. (This
        // refusal used to fall out of the load wrapper's own
        // `pcall` lookup failing in a bare env; the wrapper is
        // gone, so the check is explicit.) A present `__index`
        // that is neither a table nor a function is the same
        // non-chain: Lua resolves nothing through it, so it
        // refuses identically instead of admitting the hook
        // behind a load that reports success.
        let Some(env_mt) = env.metatable() else {
            return Err(LuaError::Script(
                "plugin environment has no metatable chaining __index to the sandboxed globals"
                    .to_string(),
            ));
        };
        if !matches!(
            env_mt
                .raw_get::<mlua::Value>("__index")
                .map_err(script_error)?,
            mlua::Value::Table(_) | mlua::Value::Function(_)
        ) {
            return Err(LuaError::Script(
                "plugin environment metatable does not chain __index to the sandboxed globals"
                    .to_string(),
            ));
        }
        // Raw writes: a `__newindex` on the env metatable (or on
        // the metatable's own metatable) must not be able to
        // refuse or silently swallow either protection write --
        // a swallowed `_G` pin leaves `_G` resolving to the
        // shared globals through the chain, and a swallowed
        // `__metatable` pin hands the plugin the real env
        // metatable with the globals table in its `__index`.
        // Same bypass `restore_top_level` already uses.
        env.raw_set("_G", env.clone()).map_err(script_error)?;
        env_mt
            .raw_set("__metatable", "protected")
            .map_err(script_error)?;
        // Direct chunk load, as in `load_str`: a Lua-level
        // wrapper's re-raise lookup would resolve in this env.
        run_atomic(env, || {
            self.lua
                .load(code)
                .set_name(PLUGIN_CHUNK_NAME)
                .set_environment(env.clone())
                .exec()
                .map_err(script_error)
        })
    }

    /// Load a Lua script from a file into a caller-provided environment.
    ///
    /// See [`load_str_in_env`](LuaRuntime::load_str_in_env) for isolation notes.
    pub fn load_file_in_env(
        &self,
        path: impl AsRef<Path>,
        env: &mlua::Table,
    ) -> Result<(), LuaError> {
        let code = read_script_file(path.as_ref())?;
        self.load_str_in_env(&code, env)
    }

    /// Access the inner `mlua::Lua` state for advanced operations.
    pub fn inner(&self) -> &mlua::Lua {
        &self.lua
    }

    /// Legacy hook names that new plugins should avoid (use `oz.register_hook` instead).
    #[deprecated(
        since = "0.0.14",
        note = "Use oz.register_hook() instead of global functions"
    )]
    pub const LEGACY_HOOK_NAMES: &[&str] = &["apply_discount", "calc_line_tax", "validate_order"];

    /// Call the Lua `apply_discount(lines)` hook.
    pub fn apply_discount(
        &self,
        lines: &[CartLineData],
    ) -> Result<Option<DiscountResult>, LuaError> {
        let _guard = self.invocation_guard();
        let hook: mlua::Function = {
            let globals = self.lua.globals();
            match globals.get("apply_discount") {
                Ok(f) => f,
                Err(_) => return Ok(None),
            }
        };
        let table = build_lines_table(&self.lua, lines)?;
        let result: mlua::Value = hook.call(table).map_err(script_error)?;
        Ok(parse_discount_result(result))
    }

    /// Call the `apply_discount(lines)` hook defined in a specific environment.
    ///
    /// Used by the plugin manager to invoke each plugin's legacy hook within
    /// its own isolated environment rather than the shared globals (PLG-04).
    /// Lookup is raw: a chained get follows the index chain to globals, so a
    /// global legacy hook would fire for every plugin lacking its own.
    pub fn apply_discount_in_env(
        &self,
        env: &mlua::Table,
        lines: &[CartLineData],
    ) -> Result<Option<DiscountResult>, LuaError> {
        let _guard = self.invocation_guard();
        let hook: mlua::Function = match env.raw_get("apply_discount") {
            Ok(f) => f,
            Err(_) => return Ok(None),
        };
        let table = build_lines_table(&self.lua, lines)?;
        let result: mlua::Value = hook.call(table).map_err(script_error)?;
        Ok(parse_discount_result(result))
    }

    /// Call the Lua `calc_line_tax(sku, qty, unit_price_minor, currency)` hook.
    pub fn calc_line_tax(
        &self,
        sku: &str,
        qty: i64,
        unit_price_minor: i64,
        currency: &str,
    ) -> Result<Option<TaxOverride>, LuaError> {
        let _guard = self.invocation_guard();
        let hook: mlua::Function = {
            let globals = self.lua.globals();
            match globals.get("calc_line_tax") {
                Ok(f) => f,
                Err(_) => return Ok(None),
            }
        };
        // MONEY-05, the same hand-off as `build_lines_table` below: money and qty
        // go to the VM as Lua *floats* so plugin arithmetic such as
        // `qty * unit_price_minor` cannot run as Lua 5.4 integer math and wrap
        // silently. Realistic minor-unit values are exact in f64 (below 2^53).
        let result: mlua::Value = hook
            .call((sku, qty as f64, unit_price_minor as f64, currency))
            .map_err(script_error)?;
        Ok(parse_tax_override(result))
    }

    /// Call the `calc_line_tax` hook defined in a specific environment.
    ///
    /// See [`apply_discount_in_env`](LuaRuntime::apply_discount_in_env).
    pub fn calc_line_tax_in_env(
        &self,
        env: &mlua::Table,
        sku: &str,
        qty: i64,
        unit_price_minor: i64,
        currency: &str,
    ) -> Result<Option<TaxOverride>, LuaError> {
        let _guard = self.invocation_guard();
        let hook: mlua::Function = match env.raw_get("calc_line_tax") {
            Ok(f) => f,
            Err(_) => return Ok(None),
        };
        // MONEY-05, the same hand-off as `build_lines_table` below: money and qty
        // go to the VM as Lua *floats* so plugin arithmetic such as
        // `qty * unit_price_minor` cannot run as Lua 5.4 integer math and wrap
        // silently. Realistic minor-unit values are exact in f64 (below 2^53).
        let result: mlua::Value = hook
            .call((sku, qty as f64, unit_price_minor as f64, currency))
            .map_err(script_error)?;
        Ok(parse_tax_override(result))
    }

    /// Call the Lua `validate_order(lines, total_minor, currency)` hook.
    pub fn validate_order(
        &self,
        lines: &[CartLineData],
        total_minor: i64,
        currency: &str,
    ) -> Result<Vec<String>, LuaError> {
        let _guard = self.invocation_guard();
        let hook = match validation_hook(self.lua.globals().get("validate_order"))? {
            Some(f) => f,
            None => return Ok(Vec::new()),
        };
        let table = build_lines_table(&self.lua, lines)?;
        let result: mlua::Value = hook
            .call((table, total_minor as f64, currency))
            .map_err(script_error)?;
        parse_validation_errors(result)
    }

    /// Call the `validate_order` hook defined in a specific environment.
    ///
    /// See [`apply_discount_in_env`](LuaRuntime::apply_discount_in_env).
    pub fn validate_order_in_env(
        &self,
        env: &mlua::Table,
        lines: &[CartLineData],
        total_minor: i64,
        currency: &str,
    ) -> Result<Vec<String>, LuaError> {
        let _guard = self.invocation_guard();
        let hook = match validation_hook(env.raw_get("validate_order"))? {
            Some(f) => f,
            None => return Ok(Vec::new()),
        };
        let table = build_lines_table(&self.lua, lines)?;
        let result: mlua::Value = hook
            .call((table, total_minor as f64, currency))
            .map_err(script_error)?;
        parse_validation_errors(result)
    }
}

// ── Parsers ──────────────────────────────────────────────────────────────

/// Resolve the `validate_order` hook value to a callable, failing closed.
///
/// Absent or nil is legitimately "no hook" (`Ok(None)`). A DEFINED
/// non-function is a plugin bug and must refuse (`Err`), exactly as a
/// non-table return does in [`parse_validation_errors`]: the old
/// `get::<Function>` shape mapped both to "no hook", so
/// `validate_order = true` silently skipped validation. A lookup error
/// (e.g. a hostile `__index` metamethod on a plugin environment) is
/// likewise a refusal, not an absence. The pricing hooks deliberately
/// keep the opposite default — a non-function there is fail-safe
/// `None`, falling back to DB pricing.
fn validation_hook(value: mlua::Result<mlua::Value>) -> Result<Option<mlua::Function>, LuaError> {
    match value {
        Ok(mlua::Value::Nil) => Ok(None),
        Ok(mlua::Value::Function(f)) => Ok(Some(f)),
        Ok(other) => Err(LuaError::Script(format!(
            "validate_order must be a function, got {}",
            other.type_name()
        ))),
        Err(e) => Err(script_error(e)),
    }
}

/// Caps on a `validate_order` error list, enforced at the parse
/// site before any entry is copied to Rust. The VM memory cap does
/// not bound that copy: a table of many references to one large Lua
/// string is cheap inside the VM, yet each entry becomes a fresh
/// Rust `String`, so an uncapped list amplifies a few MiB of Lua
/// state into unbounded host allocation at checkout. 128 messages
/// / 64 KiB total is far beyond any cashier-facing rule list; past
/// it the hook is buggy or hostile and the parse refuses
/// fail-closed, as for a raising hook.
const MAX_VALIDATION_ERRORS: usize = 128;
const MAX_VALIDATION_ERROR_BYTES: usize = 64 * 1024;

/// Parse a `validate_order` hook return into its error list.
///
/// The documented contract is `string[]` — unlike `apply_discount` and
/// `calc_line_tax`, nil is not a documented "nothing" return; an empty
/// table is how a hook says the order is valid. A non-table return is
/// therefore a plugin bug, and it must fail CLOSED: treating it as an
/// empty list (the old shape) read garbage — a stray string, a boolean,
/// a forgotten return — as "order is valid" and let checkout proceed,
/// which is a validation bypass for exactly the hooks (age gates, house
/// rules) merchants rely on to refuse a sale.
///
/// `Err(LuaError::Script)` is the shape callers already honour: the
/// plugin manager propagates it with `?` and the bridge refuses the
/// sale, as for a hook that raises. A synthetic validation entry would
/// present a plugin bug to the cashier as a merchant rule instead.
/// Non-string entries inside a table already error the same way via the
/// typed `pairs()` read below.
fn parse_validation_errors(val: mlua::Value) -> Result<Vec<String>, LuaError> {
    match val {
        // A metatable-bearing table must fail closed the same way:
        // the raw-pairs read below cannot see errors a `__pairs`
        // or `__index` proxy yields in Lua, so such a return read
        // as an empty list -- "order is valid" -- while the hook
        // was reporting errors (measured). The contract is a plain
        // `string[]`; refusing is the plain-array rule the
        // table-library doors already follow, and no measured
        // length or iterator answer from a stateful metamethod
        // would be honest to parse instead.
        mlua::Value::Table(tbl) if tbl.metatable().is_some() => Err(LuaError::Script(
            "validate_order must return a plain table of error strings, got a table with a metatable"
                .to_string(),
        )),
        mlua::Value::Table(tbl) => {
            let mut errors = Vec::new();
            let mut total_bytes = 0usize;
            for pair in tbl.pairs() {
                // Strict: typed String read coerces 42 to "42"; a
                // non-string entry is a plugin bug, fail closed.
                let (_, val): (mlua::Value, mlua::Value) = pair.map_err(script_error)?;
                match val {
                    mlua::Value::String(s) => {
                        if errors.len() >= MAX_VALIDATION_ERRORS {
                            return Err(LuaError::Script(format!(
                                "validate_order returned too many errors (max {MAX_VALIDATION_ERRORS})"
                            )));
                        }
                        let text = s.to_str().map_err(script_error)?;
                        total_bytes += text.len();
                        if total_bytes > MAX_VALIDATION_ERROR_BYTES {
                            return Err(LuaError::Script(format!(
                                "validate_order errors exceed {MAX_VALIDATION_ERROR_BYTES} bytes in total"
                            )));
                        }
                        errors.push(text.to_string());
                    }
                    other => {
                        return Err(LuaError::Script(format!(
                            "validate_order entries must be strings, got {}",
                            other.type_name()
                        )));
                    }
                }
            }
            Ok(errors)
        }
        other => Err(LuaError::Script(format!(
            "validate_order must return a table of error strings, got {}",
            other.type_name()
        ))),
    }
}

/// Read a required integer field with NO mlua coercion.
///
/// `tbl.get::<i64>(key)` coerces: `"100"` reads as 100 and `99.9`
/// truncates to 99 (both measured), so a plugin bug silently became a
/// money value at the parse site. Only a Lua integer, or a float with
/// an integral value (Lua division yields floats — `100 / 10` is
/// `10.0` — and plugins compute percents/rates that way), counts;
/// strings, booleans, non-integral floats, and absence are `None`,
/// dropping the whole pricing result fail-safe.
fn strict_i64_field(tbl: &mlua::Table, key: &str) -> Option<i64> {
    match tbl.get::<mlua::Value>(key).ok()? {
        mlua::Value::Integer(i) => Some(i),
        mlua::Value::Number(f)
            if f.is_finite()
                && f.fract() == 0.0
                && f >= i64::MIN as f64
                && f < 9.223_372_036_854_776e18 =>
        {
            Some(f as i64)
        }
        _ => None,
    }
}

/// Cap on a script-supplied discount `label`, enforced at the
/// parse site before the string is copied to Rust. The VM memory
/// cap alone bounds it only at 10 MiB: `string.rep('x', 5000000)`
/// is a one-line script, yet the label is persisted per sale
/// (`discount_label`) and carried into history and reports, so a
/// tiny script would amplify into megabytes of stored output on
/// every sale. 256 bytes is far beyond any cashier-facing label
/// (a receipt line); past it the result is half-formed and drops
/// fail-safe, as for a mistyped label. Bytes, not chars:
/// allocation and storage are byte-shaped.
const MAX_DISCOUNT_LABEL_BYTES: usize = 256;

fn parse_discount_result(val: mlua::Value) -> Option<DiscountResult> {
    match val {
        mlua::Value::Table(tbl) => {
            let percent: i64 = strict_i64_field(&tbl, "percent")?;
            // LUA-2 fix: validate the 0–100 range at the parse site so
            // every caller (legacy global hook, per-env hook) shares the
            // contract the kasirmu-plugin manager already enforced (P0-5).
            // Out-of-range results are treated as "no discount" (None),
            // matching how a nil return is handled.
            if !(0..=100).contains(&percent) {
                return None;
            }
            // `label` is optional, but when present it must be a
            // string: mlua coerces `label = 42` to `"42"`, and a
            // bool/table label previously degraded to no label while
            // the discount still priced. A mistyped field means the
            // plugin's result is half-formed, so — as with `percent`
            // above — the whole result drops fail-safe. Absent and
            // explicit nil both read as nil and stay legitimate.
            //
            // ⚠️ A required BOOL cannot be guarded by `.ok()?` the way a required
            // number can: a missing Lua key reads as `nil`, `nil -> i64` FAILS
            // (so `.ok()?` detects it), but `nil -> bool` SUCCEEDS as `false`
            // (measured), so `.ok()?` silently yields the wrong answer. A required
            // bool must be tested with `Table::contains_key` — see
            // `parse_tax_override`.
            let label: Option<String> = match tbl.get::<mlua::Value>("label").ok()? {
                mlua::Value::Nil => None,
                // Length is checked on the raw bytes before any
                // copy: an over-cap label never allocates host-side.
                mlua::Value::String(s) if s.as_bytes().len() <= MAX_DISCOUNT_LABEL_BYTES => {
                    Some(s.to_str().ok()?.to_string())
                }
                _ => return None,
            };
            Some(DiscountResult { percent, label })
        }
        _ => None,
    }
}

fn parse_tax_override(val: mlua::Value) -> Option<TaxOverride> {
    match val {
        mlua::Value::Table(tbl) => {
            let rate_bps: i64 = strict_i64_field(&tbl, "rate_bps")?;
            // TAX-04 bound at the parse site, mirroring the discount
            // percent range above: a rate outside `0..=MAX_TAX_RATE_BPS`
            // is "no override" (None), so the line falls back to the
            // DB-resolved rate. A negative rate would otherwise price
            // negative tax (`-10_000` inclusive zeroes the
            // `10_000 + rate_bps` divisor), and neither the plugin
            // manager nor the bridge re-checks the range.
            if !(0..=MAX_TAX_RATE_BPS).contains(&rate_bps) {
                return None;
            }
            // `is_inclusive` is REQUIRED. The key's PRESENCE is tested explicitly,
            // which is the only test that works here -- and the reason a first
            // attempt at this fix was a silent no-op.
            //
            // `.get::<bool>("is_inclusive")` CANNOT detect the absence: a missing
            // Lua key reads as `nil`, and `nil -> bool` is a SUCCESSFUL conversion
            // in mlua (measured: `Ok(false)`), so `.ok()?` never fails and an
            // absent key silently becomes `false` again. `.ok()?` works two lines
            // up for `rate_bps` only because `nil -> i64` DOES fail
            // (`FromLuaConversionError`), which is why the asymmetry was invisible
            // in the code shape.
            //
            // `false` is a money VALUE on this path, not an absence:
            // `compute_line_tax` divides by `10_000` when exclusive but by
            // `10_000 + rate_bps` when inclusive (`db/sales.rs:953-972`), so a
            // hook that omitted the key priced every line differently, and the
            // exclusive branch also accumulated it into `exclusive_tax`
            // (`db/sales_tax.rs:244-253`), which is added to the sale total
            // (`db/sales_tax.rs:370-377`).
            //
            // The documented shape is `{rate_bps, is_inclusive}` or `nil`
            // (`lib.rs:155`, `docs/guides/developer/plugin-guide.md:262`,
            // `crates/kasirmu-lua/README.md:16`), with `nil` as the way to return nothing, so `None`
            // is the contract-conformant answer for a half-formed table -- and the
            // fail-SAFE one: the override is dropped and the line falls back to the
            // DB-resolved rate rather than being priced by a flag never stated.
            // Strictly a boolean, for the same coercion reason as
            // `strict_i64_field`: `get::<bool>` reads `"false"` and `0`
            // as `true` (Lua truthiness, measured), flipping the tax
            // divisor to the opposite of what the plugin stated. The
            // explicit Value match also subsumes the presence test
            // above: absent reads as nil, which is not a boolean.
            let is_inclusive: bool = match tbl.get::<mlua::Value>("is_inclusive").ok()? {
                mlua::Value::Boolean(b) => b,
                _ => return None,
            };
            Some(TaxOverride {
                rate_bps,
                is_inclusive,
            })
        }
        _ => None,
    }
}

// ── Helpers ──────────────────────────────────────────────────────────────

/// Build an mlua table from CartLineData.
fn build_lines_table(lua: &mlua::Lua, lines: &[CartLineData]) -> Result<mlua::Table, LuaError> {
    let table = lua.create_table().map_err(script_error)?;
    for (i, line) in lines.iter().enumerate() {
        let row = lua.create_table().map_err(script_error)?;
        row.set("sku", line.sku.as_str()).map_err(script_error)?;
        // MONEY-05: hand qty / money values to the VM as Lua *floats*.
        // Plugin arithmetic such as `qty * unit_price_minor` otherwise runs as
        // Lua 5.4 integer math, which wraps silently on overflow (confirmed by
        // apply_discount_with_overflow_scale_qty_runs_cleanly). Realistic
        // minor-unit values are exact in f64 (below 2^53), so this removes the
        // wrap class without changing normal plugin behavior.
        row.set("qty", line.qty as f64).map_err(script_error)?;
        row.set("unit_price_minor", line.unit_price_minor as f64)
            .map_err(script_error)?;
        row.set("currency", line.currency.as_str())
            .map_err(script_error)?;
        table.set(i + 1, row).map_err(script_error)?;
    }
    Ok(table)
}

/// Snapshot of a table's own top-level entries plus its metatable,
/// taken before a load so a failed load can be rolled back.
///
/// Snapshot-and-restore, not a staging env merged on success:
/// functions defined by the script capture their `_ENV` as an
/// upvalue, so merging definitions out of a staging table would
/// leave every hook resolving globals/helpers in the staging table
/// instead of the real env/globals. Running in the real target and
/// restoring its top level on error keeps `_ENV` identity intact.
struct TopLevelSnapshot {
    entries: Vec<(mlua::Value, mlua::Value)>,
    metatable: Option<mlua::Table>,
}

fn snapshot_top_level(table: &mlua::Table) -> Result<TopLevelSnapshot, LuaError> {
    let mut entries = Vec::new();
    // `for_each` is raw `lua_next`: own keys only, never the
    // `__index` chain a plugin env resolves libraries through.
    table
        .for_each(|key: mlua::Value, value: mlua::Value| {
            entries.push((key, value));
            Ok(())
        })
        .map_err(script_error)?;
    Ok(TopLevelSnapshot {
        entries,
        metatable: table.metatable(),
    })
}

/// Hashable identity of a top-level key, for the rollback set in
/// [`restore_top_level`]. Strings key by content (Lua table keys
/// do, long strings included); reference types key by object
/// identity, which is their table-key semantics and stays exact
/// while the snapshot and the table hold the objects alive.
/// Integral float keys are stored and yielded as integers by Lua,
/// so a `Number` key here is never the float spelling of an
/// `Integer` key. `None` is a value that cannot be a table key
/// (nil, a Rust-side error); the caller falls back to a linear
/// comparison for those, which iteration never yields.
#[derive(PartialEq, Eq, Hash)]
enum SnapshotKey {
    Boolean(bool),
    Integer(i64),
    Number(u64),
    String(Vec<u8>),
    /// Type tag plus object identity (`Value::to_pointer`).
    Reference(u8, usize),
}

fn snapshot_key(value: &mlua::Value) -> Option<SnapshotKey> {
    let reference = |tag: u8| Some(SnapshotKey::Reference(tag, value.to_pointer() as usize));
    match value {
        mlua::Value::Boolean(b) => Some(SnapshotKey::Boolean(*b)),
        mlua::Value::Integer(i) => Some(SnapshotKey::Integer(*i)),
        mlua::Value::Number(f) => Some(SnapshotKey::Number(f.to_bits())),
        mlua::Value::String(s) => Some(SnapshotKey::String(s.as_bytes().to_vec())),
        mlua::Value::LightUserData(_) => reference(1),
        mlua::Value::Table(_) => reference(2),
        mlua::Value::Function(_) => reference(3),
        mlua::Value::Thread(_) => reference(4),
        mlua::Value::UserData(_) => reference(5),
        mlua::Value::Other(_) => reference(6),
        _ => None,
    }
}

fn restore_top_level(table: &mlua::Table, snapshot: TopLevelSnapshot) {
    // Remove keys added since the snapshot. Collect first: mutating
    // a table while iterating it is undefined in Lua. Membership
    // is a hash-set lookup, never a scan of the snapshot per key:
    // the scan made rollback quadratic in the existing key count,
    // and a plugin env that had accumulated 30 000 globals across
    // earlier loads froze for ~34 s in this uninterruptible Rust
    // loop on the next failed reload, past every VM budget.
    let saved_keys: HashSet<SnapshotKey> = snapshot
        .entries
        .iter()
        .filter_map(|(key, _)| snapshot_key(key))
        .collect();
    let mut current_keys = Vec::new();
    let _ = table.for_each(|key: mlua::Value, _: mlua::Value| {
        current_keys.push(key);
        Ok(())
    });
    for key in current_keys {
        let was_saved = match snapshot_key(&key) {
            Some(id) => saved_keys.contains(&id),
            None => snapshot.entries.iter().any(|(saved, _)| *saved == key),
        };
        if !was_saved {
            let _ = table.raw_set(key, mlua::Value::Nil);
        }
    }
    // Restore overwritten/deleted keys. `raw_set` bypasses any
    // `__newindex` the failed script installed; best-effort — the
    // load error being reported is the primary failure.
    for (key, value) in snapshot.entries {
        let _ = table.raw_set(key, value);
    }
    let _ = table.set_metatable(snapshot.metatable);
}

/// Run `load` against `target`, restoring its top level on error.
fn run_atomic<F: FnOnce() -> Result<(), LuaError>>(
    target: &mlua::Table,
    load: F,
) -> Result<(), LuaError> {
    let snapshot = snapshot_top_level(target)?;
    match load() {
        Ok(()) => Ok(()),
        Err(e) => {
            restore_top_level(target, snapshot);
            Err(e)
        }
    }
}

/// Skip what stock Lua's file loader (`luaL_loadfile`) skips at
/// the head of a chunk: one optional UTF-8 BOM, then one leading
/// `#` line (a shebang). The string loader mlua calls skips
/// neither, and these doors read script files into a `String`
/// before loading, so without this a script saved by an editor
/// that writes a BOM -- or carrying a shebang -- refused with a
/// syntax error at the first byte even though the same file
/// loads under stock Lua. Exactly one BOM and only a first `#`
/// line are skipped, as in `luaL_loadfile`: a second BOM, a BOM
/// after code, or a later `#` line stays the syntax error the
/// lexer raises. The shebang's newline is kept, so error line
/// numbers still name the script's own lines; a shebang with no
/// trailing newline is an empty chunk.
fn strip_chunk_prefix(code: &str) -> &str {
    let code = code.strip_prefix('\u{feff}').unwrap_or(code);
    if !code.starts_with('#') {
        return code;
    }
    match code.find('\n') {
        Some(newline) => &code[newline..],
        None => "",
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
