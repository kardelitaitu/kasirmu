# kasirmu-lua

<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · The nil list under-reported the sandbox by two globals. See the dated section at the end. -->

Embedded Lua scripting runtime for kasir.mu — lets merchants customize business
rules, promotions, and order validation at runtime without recompiling the core.

## Status

**Stable.** The runtime is built on `mlua` (Lua 5.4 vendored) with a sandboxed environment that
strips dangerous globals (`io`, `loadfile`, process `os` functions, etc.) and exposes three hooks:

| Hook | Permission | Signature | Purpose |
|------|------------|-----------|---------|
| `apply_discount` | `cart:write` | `(lines_json) → {percent, label} \| nil` | Return a % discount or nil — called before sale creation |
| `calc_line_tax` | `tax:write` | `(sku, qty, unit_price_minor, currency) → {rate_bps, is_inclusive} \| nil` | Override tax rate per line — called during tax computation |
| `validate_order` | `cart:read` | `(lines_json, total_minor, currency) → string[]` | Return validation errors — called before completion |

A plugin without the listed permission is not consulted for that hook at all — defining the
top-level function does not arm it (the legacy hooks are capability doors, gated by the
plugin manager the same way as the `oz` bindings).

`calc_line_tax` verdicts are consumed per SKU, so duplicate entries for one SKU must agree: if two cart lines with the same SKU return different `rate_bps` or `is_inclusive` values, tax computation refuses the sale with a validation error naming the SKU rather than silently taxing every same-SKU line at the first verdict. Identical duplicates — the normal duplicate-SKU cart shape — are accepted.

`validate_order` must return a **plain** table of error strings (empty means valid). A return carrying a metatable — a `__pairs`/`__index` proxy, or even raw entries behind an empty metatable — refuses checkout with `validate_order must return a plain table of error strings, got a table with a metatable`, because the host reads raw entries and cannot honestly see errors a metamethod would yield. Copy proxy results into a plain array before returning.

Example scripts live in `<repo-root>/scripts/examples/` — at the **repository root**, not beside this
crate (seven of them: `discount_bulk.lua`, `tax_overrides.lua`,
`validate_order.lua`, `buy_x_get_y.lua`, `happy_hour.lua`, `loyalty_bonus.lua`, `min_order.lua`), plus a
nested `example-discount/` form.

`LuaRuntime::load_dir(dir)` takes the directory as an argument and sorts by file name before loading each
`.lua` file (extension match is case-insensitive — `.LUA`/`.Lua` load too, never silently skipped behind a successful load; an absent directory loads nothing, while a present-but-broken one — a dangling symlink, an unreadable entry — errors instead of silently loading zero or fewer scripts) — it does not default to a path, so the caller names the directory. In production the caller
is `kasirmu-plugin`'s `PluginManager`, which loads a plugin's scripts through its manifest rather than
from a fixed tree.

## Example

```lua
function apply_discount(lines)
    local total = 0
    for i = 1, #lines do
        total = total + lines[i].qty * lines[i].unit_price_minor
    end
    if total > 5000 then
        return { percent = 5, label = "Volume discount" }
    end
    return nil
end
```

## Sandboxing & Limits

- Script files (`load_file`/`load_file_in_env`/`load_dir`) must be regular files ≤1 MiB (`MAX_SCRIPT_FILE_SIZE`), judged before opening and again on the opened handle; the open is non-blocking where the platform spells the flag, so a FIFO/device swapped in after the first check refuses `LuaError::Load` ("not a regular file") instead of hanging the load, and invalid UTF-8 refuses rather than lossy-decoding. Pinned by `open_script_file_refuses_fifo_swapped_in_after_metadata_check`, `load_file_refuses_fifo_without_blocking`. The string doors (`load_str`/`load_str_in_env`) enforce the same 1 MiB cap on the source before compiling, refusing `LuaError::Load` ("script exceeds maximum script size (1048576 bytes)"); a source exactly at the cap loads. Compilation is one uninterruptible parse the instruction hook cannot budget, so the bound is judged before the VM sees a byte. Pinned by `load_str_refuses_oversized_script_before_executing_it`, `load_str_in_env_refuses_oversized_script_before_executing_it`, `load_str_accepts_script_exactly_at_the_size_cap`.

- Load doors skip what stock Lua's file loader skips: one optional UTF-8 BOM, then one leading `#` (shebang) line, at both string doors (`load_str`/`load_str_in_env`, `strip_chunk_prefix` in `crates/kasirmu-lua/src/lib.rs:1966`) and therefore the file/directory doors that route through them — a script saved by a BOM-writing editor or carrying a shebang loads instead of refusing at the first byte. Exactly one BOM and only a first `#` line are skipped: a second BOM, a BOM after code, or a later `#` line stays a syntax error. The shebang's newline is kept so error line numbers name the script's own lines; a shebang with no trailing newline is an empty chunk; the 1 MiB cap is judged on the source as read, prefix included. Pinned by `load_doors_skip_bom_and_shebang_like_the_lua_file_loader`.
- `load_dir` is aggregate-bounded as a set, mirroring the plugin loader's caps: at most **1,024 scanned directory entries** (non-`.lua` entries count), **128 script files**, and **64 MiB total script bytes** (judged on metadata before any file loads). Past any cap the whole load refuses `LuaError::Load` before anything executes — never truncating the excess behind an `Ok(())`; exactly-at-cap loads. The whole call also shares **one load budget** (100,000-instruction cap and 2 s deadline) across every file, scan included — per-file guards nest inside it rather than resetting it, so 128 files cannot cost 128 budgets of startup work. Pinned by `load_dir_refuses_past_entry_cap_and_loads_nothing`, `load_dir_refuses_past_file_cap_and_loads_nothing`, `load_dir_refuses_past_total_bytes_cap_and_loads_nothing`, `load_dir_caps_mirror_plugin_loader_set_bounds`, `load_dir_shares_one_load_budget_across_files`.
- Native memory limit enforced at **10 MiB** via `lua.set_memory_limit`.
- Plugin-raised error messages retained in `LuaError::Script` cap at **4,096 bytes** at every load and hook door: a longer message is cut on a char boundary and marked `... [truncated]`, so one buggy or hostile plugin cannot make every load or checkout allocate, log, and surface a multi-MiB string (the VM cap alone allowed up to 10 MiB). Exactly 4,096 bytes passes untruncated; the refusal itself is unchanged. Pinned by `huge_plugin_error_strings_are_bounded_at_load_and_hook_doors`.
- Instruction limit enforced at **100,000 instructions** via `lua.set_hook`.
- Budget and deadline aborts are **uncatchable**, unlike the catchable work-budget refusals below: a breach at the counting hook or at any deadline-checked stdlib door poisons the VM, so although `pcall` catches the first error, every subsequent instruction errors again until the outermost invocation unwinds — a hook that catches a deadline-door abort and returns still fails. Pinned by `pcall_caught_deadline_door_breach_still_aborts_the_hook`.
- Script errors name a stable chunk (`plugin:<line>`) at both load doors, never the host source path that loaded the script; hooks defined by a load inherit that name in tracebacks.
- Pattern matching (`string.find`/`match`/`gmatch`/`gsub`, including method syntax) is work-budgeted: a guard estimates matcher work from subject length and pattern quantifier/back-reference count and refuses pairs estimated over **4,000,000** matcher steps as a catchable Lua error, since one pattern C call cannot be interrupted by the instruction hook or deadline. The guard also checks the invocation deadline before each call. A non-Lua `gsub` replacement function is additionally deadline-checked per match (it executes no Lua instructions, so neither budget would otherwise bound it); a Lua replacement is instruction-counted and needs no wrap. Ordinary patterns (anchored prefixes, captures, plain find) are unaffected.
- `table.sort` is work-budgeted the same way: a guard estimates comparison work from the array length and longest string element (default string comparison memcmps the common prefix, so alternating two strings that differ only after a 1 MB prefix measured about 2.3 s in one uninterruptible C call) and refuses sorts estimated over **512,000,000** comparison-work units as a catchable Lua error, checking the invocation deadline first. An array metatable, or a non-Lua comparator or element `__lt`, refuses the same way because the estimate cannot be honest about those shapes. A Lua element `__lt` in a default-comparison sort is charged the 10 MiB memory cap per comparison — it can swap itself to a host function on the first comparison, after which comparisons run uncounted — so such a sort of more than 12 elements always refuses before the first comparison; small `__lt` sorts stay admitted, and with a Lua comparator (every comparison re-enters counted Lua) no such charge applies. Ordinary sorts of plain arrays are unaffected.
- Every stdlib C call whose cost scales with a plugin-controlled input size is deadline-checked at its door: `string.format`/`rep`/`upper`/`lower`/`reverse`/`sub`/`byte`/`pack`/`packsize`/`unpack`/`char`, `table.concat`/`insert`/`remove`/`unpack`, `utf8.len`/`codepoint`/`offset`/`char`, `os.date`/`time` (the table form of `os.time` coerces six plugin-controlled fields through the C number parser), and the numeric-string coercion doors `tonumber`, `select`, and `math.*` (their C argument parser scans a plugin-sized digit string; a 200-call `tonumber` loop over a 1 MB digit string measured about 650 ms past a zero budget). Most are linear in an input or output the memory cap bounds (Lua caps `format` width/precision itself), so they carry no work budget; the exceptions are `os.date`, budgeted at **65,536 conversion directives** per call (literal text is not counted; one call measured past the hook budget before the memory cap stopped it), `string.format`, budgeted at **8 `__tostring` `%s` conversions** and **65,536 coerced numeric-string bytes** per call, and the variadic numeric doors `string.char`, `utf8.char`, `math.max`/`min`, and `string.pack`'s numeric options, which share the summed **65,536 coerced-bytes-per-call** budget — each refusing as a catchable Lua error before the first conversion/coercion, since repeating one host-`__tostring` table or one megabyte digit string through `table.unpack` otherwise runs thousands of host calls or about a gigabyte of C number parsing inside one call past the hook budget while the small output never trips the memory cap. The door check bounds deadline overshoot to the single call in flight, since a loop of cheap-to-start C calls otherwise outruns the instruction hook (an unguarded `os.date` loop measured about 2.1 s past a zero budget). Scalar-cost doors (`os.clock`/`difftime`, `string.len`) and argument-count-bounded doors (`table.pack`) need no check. Arithmetic operators coerce numeric strings the same way inside the VM and have no door to wrap, so the counting hook fires every **10 instructions**: a 200-iteration negation loop over a 1 MB digit string measured about 1.1 s past a zero budget at the old 1,000-instruction interval (it never tripped the hook) and aborts in about 14 ms now, at a measured worst-case callback cost of about 1.5 ms per near-cap invocation against the 250 ms hook budget. The table doors in that list, `table.move` (both sides), and the `string.gsub` replacement table additionally refuse metatable-bearing tables outright, for the same honesty reason `table.sort` does: a lying `__len` or an `__index`/`__newindex` chain makes every element access uncounted C work. When any `%s` conversion in a `string.format` call carries `__tostring`, more than 8 table/userdata `%s` conversions in total refuse before the first conversion (that metamethod can arm initially bare objects sharing a metatable mid-call); bare objects in a call with no `__tostring` conversion consume none of this budget.
- `table.move` is range-budgeted: it copies element by element in C, nils included, over a range no memory cap bounds (about 310 ms for 10M nils measured), so ranges over **1,000,000 elements** refuse as a catchable Lua error, with the invocation deadline checked first. Indices are read with Lua's own coercion, so numeric-string indices (`"10000000"`, `"1e7"`, hex) count toward the range exactly as integer indices do; numeric pattern subjects/patterns are likewise measured as Lua renders them.
- Sixteen globals are set to **nil** by the sandbox: `io`, `loadfile`, `dofile`, `require`,
  `package`, `debug`, `rawget`, `rawset`, `rawequal`, `rawlen`, `collectgarbage`, `module`, `load`,
  `print`, `warn` (ungated stdout/stderr channels; plugin output goes through the
  permission-gated `oz.log`), and `coroutine` (removed because hooks run per-thread and a
  coroutine would escape the instruction limit). Two library functions are likewise **nil**:
  `string.dump` (with `load` removed, dumped bytecode cannot be loaded back inside the
  sandbox — it could only leave the VM as a precompiled chunk for some other loader) and
  `math.randomseed` (the RNG is VM-global state behind the shared `math` table, so one
  plugin reseeding it would rig or freeze every other plugin's `math.random` sequence;
  `math.random` itself stays available, and a plugin needing deterministic randomness runs
  its own PRNG in Lua). The full plugin-visible census (globals plus `string`/`table`/`math`/`utf8`/`os` keys, with types) is pinned exactly by `mutation_pin_sandbox_census_is_exact`: a new key from an mlua/Lua upgrade, a compat flag, or a removal-list typo fails that test and needs a remove/guard/allow decision before the pin moves.
- Restricted `os` table retains read-only time access (`os.date`, `os.time`, `os.clock`) while stripping execution capabilities.
- Safe libraries preserved: `math`, `string`, `table`, `pairs`, `ipairs`, `tonumber`, `tostring`, `type`, `pcall`, `xpcall`, `error`.
- Shared library tables (`string`, `table`, `math`, `utf8`, restricted `os`) are read-only
  proxies and the string/plugin-env metatables are protected — the `_G` pin and `__metatable` protection are raw writes, so a swallowing or refusing `__newindex` on the env or its metatable cannot unpin either (pinned by `load_str_in_env_protection_survives_swallowing_newindex`) — so one plugin cannot rewrite
  another plugin's standard library or hooks through shared tables (PLG-04);
  `getmetatable`/`setmetatable` remain available for plugin-local tables, except that `setmetatable` refuses a metatable carrying a raw `__gc` as a catchable Lua error: finalizers run outside the instruction and deadline budgets (Lua disables the counting hook inside one), so no budget bounds them. Use `__close` instead — it runs as ordinary counted Lua. Adding `__gc` to a metatable after `setmetatable` does not mark the table for finalization.
- Loads are atomic w.r.t. top-level definitions: a script (or `load_dir` batch) that errors
  leaves globals / the plugin env exactly as before — hooks defined before the error do not
  stay live and a failed reload restores prior definitions. Mutating pre-existing nested
  tables or external registrations during a failed load is not rolled back. A successful
  script may shadow a removed name with its own value (`io = 1`); that grants no
  capability — the sandbox contract is exact at construction and after any failed load,
  not after a successful one. Rollback is linear in the existing top-level key count (hash-set membership), so a failed reload over an env with tens of thousands of globals cannot freeze past every VM budget. Shadowing the global `error` (in the failing script, its plugin env, or an earlier successful load) cannot mask a failed load or defeat rollback, and load errors name the plugin's own line numbers. `load_str_in_env` refuses an env whose metatable does not chain `__index` to the sandboxed globals (including a present `__index` that is neither a table nor a function, which resolves nothing), defining nothing. Pinned by `failed_load_cannot_be_masked_by_shadowing_error`, `load_dir_loads_case_variant_lua_extensions`, `load_str_in_env_without_an_index_chain_refuses_and_defines_nothing`, `load_str_in_env_with_non_chain_index_refuses_and_defines_nothing`.

## Tests

```bash
cargo test -p kasirmu-lua
```

## Re-verified 2026-12-09

**Re-anchored 2026-12-28, corrected 2026-12-29:** the sandbox now nils **sixteen** globals (the Sandboxing list above is current) and the module doc lists them all, resolving the FLAGGED item below. The dated findings stand as written.

**Re-anchored 2026-12-30:** the `mlua` dependency is now 0.12 with
`lua54` + `vendored` + `send` (`Cargo.toml:187`, consumed at
`crates/kasirmu-lua/Cargo.toml:20`); the 0.9 / `Cargo.toml:180` reading
below is the 2026-12-09 one.

**Repaired (1 minor).** The Sandboxing list named eleven globals set to nil; the sandbox sets
**thirteen** (fifteen since `print`/`warn` were added). The two missing ones are `rawequal` and `rawlen`, both in the removal array at
`crates/kasirmu-lua/src/lib.rs:1083` and `:1084`, between `rawset` and `collectgarbage`. A reader
auditing this sandbox from the page would have concluded that the raw-comparison and raw-length
builtins were reachable from a merchant's script.

**Re-verified, unchanged:** the `mlua` dependency is still 0.9 with `lua54` + `vendored` + `send`
(`mlua` at `Cargo.toml:180`, consumed at `crates/kasirmu-lua/Cargo.toml:20`); the memory cap is still
`MEMORY_LIMIT: usize = 10 * 1024 * 1024` at `crates/kasirmu-lua/src/lib.rs:897`, applied via
`lua.set_memory_limit` at `crates/kasirmu-lua/src/lib.rs:1062`; the instruction cap is still
`INSTRUCTION_LIMIT: u64 = 100_000` at `crates/kasirmu-lua/src/lib.rs:197`, applied through
`lua.set_hook` at `crates/kasirmu-lua/src/lib.rs:287`; the three hook names are still
`LEGACY_HOOK_NAMES` at `crates/kasirmu-lua/src/lib.rs:1430`, and the signature table still matches the
`apply_discount` row of the hook table at `crates/kasirmu-lua/src/lib.rs:166`; the seven example
scripts are still
directly under `scripts/examples/` (`buy_x_get_y.lua`, `discount_bulk.lua`, `happy_hour.lua`,
`loyalty_bonus.lua`, `min_order.lua`, `tax_overrides.lua`, `validate_order.lua`) beside the nested
`example-discount/` directory; the restricted `os` table still keeps `date`/`time`/`clock` and drops
`execute`/`remove`/`rename`/`exit` (`crates/kasirmu-lua/src/lib.rs:24-25`).

**FLAGGED, not patched (code):** the crate's own module doc lists nine removed globals and omits
`rawequal`, `rawlen`, `collectgarbage`, `module` and `load` — the same under-report this page had,
in the source. That list opens
at `crates/kasirmu-lua/src/lib.rs:17` (`loadfile`). The code is right; the comment above it is not.

**NOT re-measured:** the sandbox's runtime effectiveness against a hostile script, and the
plugin-manifest loading path end to end.

### Superseded stamps (evidence, not current)

```
Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · First re-audit since 2026-07-24. MAJOR: the scripts path was wrong — the page said scripts live in scripts/ loaded via load_dir(), but the tree holds ZERO .lua files directly in scripts/; the seven examples are under scripts/examples/ (plus a nested example-discount/ form), and LuaRuntime::load_dir(dir) TAKES THE DIRECTORY AS AN ARGUMENT and sorts by name before loading — it does not default to a path. In production the caller is kasirmu-plugin's PluginManager, which loads a plugin's scripts through its manifest rather than from a fixed tree. MINOR 1: the hook-signature table named lines_table where the crate's own module doc (src/lib.rs:35-37) says lines_json, and it omitted the unit_price_minor spelling and the call site of each hook. MINOR 2: coroutine is a removed global per the crate doc (src/lib.rs:20-21, removed because hooks run per-thread and a coroutine would escape the instruction limit) and the README's nil list omitted it. VERIFIED UNCHANGED: mlua 0.9 with lua54+vendored+send matches the workspace dependency (Cargo.toml:168); the 10 MiB memory cap and 100,000-instruction hook are the crate's own constants (src/lib.rs:54,58); the three hooks are the real LEGACY_HOOK_NAMES set (src/lib.rs:275); the sandbox removal list matches src/lib.rs:19-25. The 2026-07-24 stamp's mlua-0.9 claim is still correct and is preserved below as the original evidence. NOT re-measured: the sandbox's runtime effectiveness against a hostile script, and the plugin-manifest loading path end to end. · Superseded 2026-07-24 body follows as plain quoted text:

Audit stamp: 2026-07-24 · Antigravity · status: ACCURATE · Migrated to mlua 0.9 (Lua 5.4 vendored). Memory limit (10 MiB) natively enforced via set_memory_limit.
```
> last audited 09-12-26 by docs-auditor
