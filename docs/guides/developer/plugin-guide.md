<!-- Audited — full stamp history: docs/records/audits/guides-developer-plugin-guide-audit-stamps.md -->

# kasir.mu Plugin System

Plugins extend kasir.mu with custom business logic, hardware drivers,
and integrations — all without modifying the core codebase.

## Plugin Manifest (`plugin.toml`)

Every plugin is a directory containing a `plugin.toml` manifest. The manifest
is **validated at load time** (PLG-08): invalid manifests fail loudly with an
actionable error and the plugin is not loaded.

```toml
[plugin]
name = "my-custom-discount"   # kebab-case: lowercase letters/digits/hyphens, 1-64 chars
version = "1.0.0"             # strict SemVer (e.g. "1.2.3-beta.1")
description = "A custom discount rule for Tuesday afternoons"
author = "My Company"
license = "MIT"

[capabilities]
# Scripts that the plugin provides (paths must stay inside the plugin dir)
scripts = ["discount.lua", "validation.lua"]

# Hooks the plugin listens to (informational; lowercase/digits/dot/underscore/hyphen)
hooks = ["sale.before_complete"]

[permissions]
# REQUIRED: at least one permission must be declared, and every permission
# must be recognised — unknown permissions reject the plugin.
# Declaring is not enough: the OPERATOR must also approve each one in
# plugin-grants.json, or the plugin is refused. See "Operator approval" below.
required_permissions = ["cart:read", "cart:write", "system:time", "log:write"]
```

Field names have exactly one spelling: unknown, foreign (e.g. kernel-manifest `database_namespace`), kebab/camel-alias, or case-variant keys refuse the manifest rather than being ignored or mapped; a CRLF `plugin.toml` is accepted.

### Operator approval (`plugin-grants.json`)

A plugin's `required_permissions` list is **self-declared** — the plugin author
writes it. Since 2026-09-29 it is also an **operator grant**: the loader refuses
any plugin whose declared permissions the operator has not approved, and says
so by name in the log.

The approval lives beside the plugins, in the same directory
`PluginManager::new` is given (on the desktop shell, `<app_data_dir>/plugins/`):

```json
{
  "schema_version": 1,
  "grants": {
    "example-discount": ["cart:read", "cart:write", "system:time", "log:write"]
  }
}
```

⚠️ **Upgrading an existing install.** An install that already has plugins will
refuse to load all of them until this file exists, because nothing was ever
approved on the record. That is the intended fail-closed default, not a bug.
The log names the file, the plugin and each missing permission, and prints the
JSON shape to paste. **There is no file = nothing loads.**

A plugin id may appear only once inside `grants`. A repeated id — including
an escaped spelling of the same id — refuses the whole file as invalid,
naming the duplicate key, rather than letting the last entry silently
replace the approval a reviewer read first. The same refusal already
applies to repeated top-level fields.

**What this does and does not buy you.** It turns a self-declaration into an
explicit, auditable approval, and it fails closed by default. It is **not**
tamper resistance on its own: `plugin-grants.json` sits in the plugins
directory, so anyone who can add a plugin can add a grant for it. Tamper
resistance comes from **signing** — see the next section.

### Signing plugins (tamper resistance)

A signature is what makes a plugin's contents verifiable rather than merely
approved. It is **required for every non-bundled plugin**: with no public key
configured, plugins are refused — signed ones because they cannot be
verified, unsigned ones because signing is not optional. The one exception
is explicit **dev mode** for plugin development:
`KASIRMU_PLUGIN_DEV_MODE=1` lets unsigned plugins load (a present-but-bad
signature is still refused). Never set dev mode on a production install.

⚠️ **Upgrading an existing install.** Plugins that loaded unsigned before
will now be refused until each is signed and `KASIRMU_PLUGIN_PUBLIC_KEY` is
set (or dev mode is enabled for development). That is the intended
fail-closed default, not a bug; the log names each refused plugin and both
remedies. An install with no plugins is unaffected.

```bash
# 1. Generate a keypair (once). KEEP THE PRIVATE KEY SECRET.
python3 scripts/release/sign-plugin.py --generate-key --key plugin-signing-key.pem

# 2. Sign a plugin directory. Writes plugin.toml.sig beside plugin.toml.
python3 scripts/release/sign-plugin.py --key plugin-signing-key.pem path/to/plugin

# 3. On the machine that LOADS the plugin, configure the public key:
python3 scripts/release/sign-plugin.py --key plugin-signing-key.pem --print-public-key
#   -> set KASIRMU_PLUGIN_PUBLIC_KEY to that PEM

# Check an existing signature, or re-check after editing:
python3 scripts/release/sign-plugin.py --key plugin-signing-key.pem --check path/to/plugin
```

The algorithm is RSA-2048 PKCS1v15/SHA-256; verification refuses any configured public key below 2048 bits.

**What the signature covers:** the plugin id and version, the **canonicalised**
declared permission set, and every resolved script's relative path and exact
bytes. The scripts are included deliberately — a signature over `plugin.toml`
alone would be decorative, because anyone could rewrite `discount.lua` and leave
a valid manifest signature in place. Scripts are hashed in **manifest declaration order, never sorted**: they execute into one shared environment in that order, so reordering the `scripts` list changes which definition wins and therefore invalidates the signature even when the same files and bytes are present. (Permissions, by contrast, are canonicalised — order and duplicates there cannot change behaviour.) Signatures minted before this rule for plugins whose declaration order differed from path order must be re-signed.

**The rules the loader enforces, and they fail closed:**

| Situation | Result |
|---|---|
| No key configured, no signature | **Refused** — signing is required |
| No key configured, signature present | **Refused** — an install that never checked must not report "fine" |
| Key configured, no signature | **Refused** |
| Key configured (RSA, at least 2048 bits), signature valid | Loads |
| Key configured below 2048 bits | **Refused** — even if the signature verifies; a factorable key proves nothing. Generate a 2048-bit keypair (the signing helper does), re-sign, and configure the new public key |
| Key configured, contents changed after signing | **Refused** |
| Dev mode (`KASIRMU_PLUGIN_DEV_MODE=1`), no signature | Loads, with a warning in the log |
| Dev mode, signature present but invalid/unverifiable | **Refused** — dev mode waives absence, never a bad signature |
| Dev mode, signature is a dangling symlink | **Refused** — a broken link is a present-but-unreadable signature, not absence |

**Not verified by the signature:** `plugin-grants.json` (that is your local
policy, not signed material), and **revocation** — a leaked key cannot be
un-trusted without a new build. Changing the digest framing in
`crates/kasirmu-plugin/src/signature.rs` invalidates every existing signature:
that framing is cross-checked against the Python tool by
`cargo test -p kasirmu-plugin -- --ignored signature_roundtrip`.

### Available permissions

| Permission | Grants |
|------------|--------------------------|
| `cart:read` | `oz.register_hook`, `oz.on`, `oz.off`, legacy `validate_order` hook |
| `cart:write` | `oz.apply_discount`, legacy `apply_discount` hook |
| `tax:read` | *(reserved — tax-rate read access)* |
| `tax:write` | legacy `calc_line_tax` hook (tax-rate override) |
| `inventory:read` | *(reserved — stock read access)* |
| `inventory:write` | *(reserved — stock adjustment)* |
| `reporting:read` | *(reserved — reporting/analytics access)* |
| `system:time` | `oz.get_time` |
| `log:write` | `oz.log` |

Bindings whose permission is not granted simply do not exist in the plugin's
`oz` table, so an unapproved call fails fast in the sandbox. The legacy
top-level hooks are capability doors the same way: a plugin that has not
been granted a hook's permission is not consulted for that hook at all, so
defining the global function does not arm it. In particular, `tax:read`
does not arm `calc_line_tax` — reading tax rates must not let a plugin
override (or zero) them; that takes `tax:write`.

> **Migrating an existing tax plugin:** add `tax:write` to
> `required_permissions` in `plugin.toml` and have the operator grant it in
> `plugin-grants.json`. Because the signature covers the declared
> permission set, a signed plugin must be re-signed after the change.
> Until then its `calc_line_tax` hook is silently not consulted and the
> built-in tax computation applies.

## Plugin Directory Structure

```
plugins/
  my-custom-discount/
    plugin.toml
    discount.lua
    validation.lua
  my-receipt-printer/
    plugin.toml
    printer.lua
```

## Discovery

Plugins are loaded from the `plugins/` directory at startup:

1. kasir.mu scans `plugins/` (relative to the app data directory). If the app data directory cannot be resolved to an absolute path, no plugins are loaded or watched and checkout validation refuses (degraded manager) — plugin code is never loaded relative to the launch working directory.
2. Each subdirectory with a `plugin.toml` is loaded; manifest schema violations
   fail loudly instead of silently skipping
3. Each plugin's Lua scripts load into **its own isolated environment** — plugin
   globals never leak between plugins or into the shared namespace
4. Scripts can register hooks by calling `oz.register_hook(name, function_name)`
5. Plugin IDs must be unique; duplicate IDs are rejected

### Degraded manager

When the plugin root itself is refused before loading can be attempted, the shell installs a degraded manager rather than no manager. A degraded manager fails `validate_order` closed and exposes the reason through `load_error`; pricing hooks fail safe to database rates. This prevents a refused root from bypassing merchant checkout rules.

## Sandbox

Lua scripts run in a hardened sandbox:

- **No filesystem or network access**: `os.execute`, `os.remove`, `os.rename`,
  and `os.exit` are `nil`; read-only `os.date`/`os.time`/`os.clock` remain
- **Removed library functions**: `string.dump` and `math.randomseed` are
  `nil`. With `load` removed, dumped bytecode cannot be loaded back inside
  the sandbox; the RNG behind the shared `math` table is VM-global, so
  reseeding would rig or freeze every other plugin's `math.random` sequence.
  `math.random` itself remains available — a plugin needing deterministic
  randomness runs its own PRNG in Lua. Pinned by
  `sandbox_removes_string_dump_and_math_randomseed`.
- **Per-invocation budget**: every invocation — hook call or script
  load — runs under a fresh budget of 100 000 Lua instructions **and**
  a wall-clock deadline (250 ms per hook invocation, 2 s per script
  load). The budget is uncatchable: a `pcall`-wrapped retry loop cannot
  reset it by catching the abort, because the VM stays poisoned until
  the outermost invocation unwinds and each subsequent instruction
  errors again. Nested invocations share the outermost counter and the
  tightest deadline.
- **C-call work budgets**: stdlib calls that execute no Lua instructions are budgeted before they start, because neither the instruction hook nor the deadline can interrupt them mid-call. Pattern matching (`string.find`/`match`/`gmatch`/`gsub`, including method syntax) refuses estimated matcher work over 4,000,000 steps; a non-Lua `gsub` replacement function is deadline-checked per match (a Lua replacement is instruction-counted); `table.sort` refuses estimated comparison work over 512,000,000 (and refuses an array metatable or a non-Lua comparator/element `__lt` outright; a Lua element `__lt` in a default-comparison sort is charged the memory cap per comparison because it can swap to a host function mid-sort, so such sorts over 12 elements refuse, while a Lua comparator avoids the charge); `table.move` refuses ranges over 1,000,000 elements. The table-loop doors — `table.insert`/`remove`/`concat`/`unpack`/`move` (both sides) and the `string.gsub` replacement table — refuse any table carrying a metatable, as `table.sort` already did: a `__len` can lie about the length insert/remove shift over, and an `__index`/`__newindex` chain multiplies every element access in uncounted C, so no budget estimate is honest for such tables. Copy metatable-bearing data into a plain array first. These refusals are ordinary catchable Lua errors — a plugin may `pcall` and fall back. `string.rep` and `table.concat` carry no work budget (their output is memory-bounded) but check the invocation deadline before running, as do all the guarded doors; a deadline breach remains uncatchable in effect, poisoning the invocation until it unwinds. `string.format` is conversion-budgeted before the first conversion runs, as a catchable Lua error: at most **8 `%s` conversions of values carrying a `__tostring` metamethod** per call (plain-string and metatable-free `%s` arguments and `%%` consume no budget; format more objects in a Lua loop, where each `tostring` is instruction-counted), and at most **65,536 total bytes of numeric-string arguments** coerced by its numeric conversions (`%a %A %c %d %e %E %f %g %G %i %o %u %x %X`; `%q`/`%s` copy their argument and are not charged). The same summed 65,536-coerced-bytes-per-call budget applies at the other variadic numeric doors — `string.char`, `utf8.char`, `math.max`, `math.min` (every string argument charged) and `string.pack`'s numeric options (`b B h H l L j J T f n d`, `i`/`I`; the string options `c`/`s`/`z` copy bytes to the output and are not charged) — refusing before delegating, with an error naming the door. Exactly 8 conversions / exactly 65,536 bytes pass; short numeric strings stay legitimate in any count. The remaining numeric-string coercion doors — `tonumber`, `select`, and the non-variadic `math.*` functions — check the invocation deadline before delegating, because their C argument parser scans a plugin-sized digit string. Arithmetic operators have no door to wrap, so the counting hook checks the deadline every 10 instructions; ordinary coercion inside budget is unaffected. When any `%s` conversion in a `string.format` call carries `__tostring`, more than 8 table/userdata `%s` conversions in total refuse before the first conversion (that metamethod can arm initially bare objects sharing a metatable mid-call); bare objects in a call with no `__tostring` conversion consume none of this budget.
- **Memory limit**: the Lua VM is capped at 10 MiB (prevents memory exhaustion)
- **No `__gc` finalizers**: `setmetatable` refuses a metatable carrying a raw `__gc` as a catchable Lua error — a finalizer runs outside both the instruction budget and the deadline. Use `__close`, which runs as counted Lua.
- **Hook caps**: one plugin may register at most 128 hooks via
  `oz.register_hook` (across all events) and 128 callbacks via `oz.on`;
  the VM memory limit does not bound these Rust-side registries, so
  registrations past the cap are refused. Re-registering an identical
  `oz.register_hook` (event, function name) pair is an idempotent no-op,
  even at the cap
- **Fail-loud bindings**: the `oz` bindings never silently drop a call.
  If an internal registry lock is poisoned (a prior panic while it was
  held), `oz.apply_discount`, `oz.register_hook`, `oz.on` and `oz.off`
  raise a Lua error naming the poisoned lock instead of returning as
  if the discount, hook, callback or unsubscribe had taken effect.
  Dispatch is fail-loud the same way: if the hook registry lock is
  poisoned, firing an event (including `sale.before_complete`, whose
  hooks queue discounts) refuses with a `hook registry lock poisoned`
  error — checkout and preview refuse whole rather than completing
  with every hook silently dropped — and keeps refusing until the
  app restarts. The one exception is reading the discount queue back
  out: if the pending-discount queue lock is poisoned, the host's
  snapshot and drain doors recover the discounts already queued
  (snapshot without clearing, drain clearing exactly once) instead of
  reading an empty queue and silently pricing at full price. Queueing
  a new discount, or opening a fresh discount scope for the next sale,
  still refuses on the poisoned lock — recovery preserves what was
  promised, it does not heal the manager. A single hook whose owning
  plugin, environment, or
  function has vanished is still skipped with a warning while the
  remaining hooks run. Script errors name a stable chunk
  (`plugin:<line>`, counted in the wrapped chunk) at load and in hook
  tracebacks, never the host source path that loaded the script.
  The pending-discount queue behind `oz.apply_discount` is likewise
  bounded: at 64 queued discounts, further calls are refused with a
  "queue is full" error. `oz.log` is bounded the same way: a `level` over **128 bytes** is refused at the binding as a catchable Lua error naming only the size (`oz.log: level must be at most 128 bytes, got N` — the level is never echoed into the error or the log), exactly 128 bytes is accepted, a short unknown level still degrades to info, and the message is capped at 2,048 characters. Plugin error strings the host retains are likewise capped: a load or hook error over 4,096 bytes reaches the host cut on a char boundary with a `... [truncated]` marker, so keep plugin error messages short and put the detail first.
- **Isolated environments**: each plugin loads into its own `_ENV`, with `_G`
  pointed at that environment — a plugin writing `_G.foo = ...` cannot affect
  any other plugin

## `oz` Global Table

Only the following bindings are implemented. Each is capability-gated by the
plugin's declared permissions (see above).

| Function | Permission | Description |
|----------|------------|-------------|
| `oz.log(level, message)` | `log:write` | Log a message (`level`: "info", "warn", "error", "debug"; see caps below) |
| `oz.get_time()` | `system:time` | Current time table: `wday`, `hour`, `min`, `sec`, `month`, `day`, `year` |
| `oz.apply_discount(target, percent)` | `cart:write` | Queue a discount: `"cart"` or `"line:<SKU>"`; `percent` must be 0–100 |
| `oz.register_hook(event, function_name)` | `cart:read` | Register a hook by **function name** (string), resolved in this plugin's environment |
| `oz.on(event, callback)` | `cart:read` | Register an inline callback function |
| `oz.off(event)` | `cart:read` | Unsubscribe this plugin's callbacks for an event (a plugin can only ever remove its own) |

### Legacy top-level hooks

In addition to `oz.register_hook`, the runtime still recognises these
**top-level functions** defined in a plugin script (each resolved in the
plugin's own environment):

| Lua function | Permission | Signature | Called when |
|---|---|---|---|
| `apply_discount` | `cart:write` | `(lines_json) → {percent, label} \| nil` | Before sale creation |
| `calc_line_tax` | `tax:write` | `(sku, qty, unit_price_minor, currency) → {rate_bps, is_inclusive} \| nil` | During tax computation |
| `validate_order` | `cart:read` | `(lines_json, total_minor, currency) → string[]` | Before completion |

A plugin without the listed permission is skipped for that hook — it is
never called, and no error is raised.

`calc_line_tax` verdicts are consumed per SKU, so duplicate entries for one SKU must agree: if two cart lines with the same SKU return different `rate_bps` or `is_inclusive` values, tax computation refuses the sale with a validation error naming the SKU rather than silently taxing every same-SKU line at the first verdict. Identical duplicates — the normal duplicate-SKU cart shape — are accepted.

`validate_order` must return a **plain** table of error strings (empty means valid). A return carrying a metatable — a `__pairs`/`__index` proxy, or even raw entries behind an empty metatable — refuses checkout with `validate_order must return a plain table of error strings, got a table with a metatable`, because the host reads raw entries and cannot honestly see errors a metamethod would yield. Copy proxy results into a plain array before returning.

> **Money & quantity values are Lua numbers (floats).** The runtime hands
> `qty`, `unit_price_minor`, and `total_minor` to every hook as Lua numbers
> (floats), not integers. Lua 5.4 executes `qty * unit_price_minor` in
> **integer** arithmetic when both operands are integers — and integer
> overflow wraps silently. The float hand-off (MONEY-05) removes that wrap
> class: realistic minor-unit values are exact in f64 (below 2^53), so
> normal plugin math and comparisons (`total_minor >= 5000`, `qty == 2`)
> behave identically. Only values above 2^53 lose exactness, and integer-only
> Lua operations (e.g. bitwise `qty & 1`) error on floats — avoid them in
> plugin scripts.

## Example: Custom Discount

```lua
-- plugins/tuesday-discount/discount.lua
function apply_tuesday_discount(sale)
  local now = oz.get_time()
  if now.wday == 3 then  -- Tuesday
    oz.log("info", "Tuesday 10% discount applied")
    oz.apply_discount("cart", 10)  -- 10% off entire cart
  end
end

-- register_hook takes the function NAME as a string
oz.register_hook("sale.before_complete", "apply_tuesday_discount")
```

Requires `required_permissions = ["cart:read", "cart:write", "system:time", "log:write"]`
in `plugin.toml` (see `scripts/examples/example-discount/` for a complete example).

## HAL Driver API Surface

Third-party hardware drivers implement the traits defined in `crates/kasirmu-hal/`.

### Available Driver Traits

`crates/kasirmu-hal/src/traits/` declares **six** public traits; the seventh, `ProtocolCodec`, lives under `drivers/edc/protocol/` (`crates/kasirmu-hal/src/drivers/edc/protocol/mod.rs:71`), as the table below already states. This table listed four
until 08-09-26 — the two device traits that shipped later (weight scale, EDC payment
terminal) were never added, even though both have a mock driver in
`crates/kasirmu-hal/src/drivers/mock.rs` (`MockWeightScale`, `MockEdcTerminal`) and a real
one (`drivers/scale.rs`, `drivers/edc/`), which is what the "v1.0" heading concealed.

| Trait | Where | Description |
|-------|-------|-------------|
| `BarcodeScanner` | `kasirmu-hal` | Connect, poll for scans, cancel pending reads |
| `ReceiptPrinter` | `kasirmu-hal` | Print receipts, barcodes, QR codes, cash drawer kick |
| `CashDrawer` | `kasirmu-hal` | Open drawer, detect drawer state |
| `CustomerDisplay` | `kasirmu-hal` | Show/hide messages, update totals |
| `WeightScale` | `traits/weight_scale.rs:27` | USB HID weight scale; a reading carries a `stable` flag so the caller can wait for the item to settle |
| `EdcTerminal` | `traits/edc.rs:99` | Card-present payment terminal. `authorize` and `capture` are **separate** because a terminal can hold a funds authorisation without taking the money; `sale` covers the common case in one call |
| `ProtocolCodec` | `drivers/edc/protocol/mod.rs:71` | **PLANNED — do not implement against it.** Encodes/decodes a vendor-specific EDC protocol, and every method currently returns `HalError::Unsupported` until a real vendor protocol lands |

Printer status is tri-state. A driver with no status channel reports the default `PaperStatus::Unknown`: `is_ready()` is false, but it is not a proven fault (`has_fault()` is false), so callers may warn and still print — never fabricate paper-ok. `cover_open`/`drawer_open` false means "no open reported", not proven closed; an open drawer is neither a print fault nor a readiness blocker, and never conflates with cover state. The default `cut()` refuses with `HalError::Unsupported` rather than claiming a cut that did not happen. `PrinterKickCashDrawer`'s pin is a selector — `0` = pin 2, `1` = pin 5 — and any other value (including the physical pin number `2`) refuses with `HalError::Unsupported` and kicks nothing, rather than falling through to pin 5.

### Implementing a Custom Driver

See `crates/kasirmu-hal/examples/custom_barcode_scanner.rs` for a complete,
tested example of implementing the `BarcodeScanner` trait for custom hardware.

Key requirements:
1. Implement the trait methods (`connect`, `poll`, `cancel`, `device_info`)
2. Return `kasirmu_hal::HalError` for all error paths

> **Note:** Native driver loading from `plugin.toml` is not wired into the host, and declaring one refuses the plugin: a non-empty `capabilities.drivers` fails manifest validation (`PluginError::Manifest`, naming the declared drivers) instead of being ignored, since nothing loads it and the signature digest does not cover the declaration. Drivers are implemented in Rust against the `kasirmu-hal` traits; remove `drivers` from `[capabilities]` until a loader exists.

## Security

- Plugin SQL may reference only tables carrying the length-prefixed `plugin_<id_len>_<plugin_id>_` prefix (plugin `my-plugin` owns `plugin_9_my_plugin_*`), so hyphen-extended ids stay disjoint (`shop` cannot reach `shop-pro` tables). Tables created under the former `plugin_<plugin_id>_` prefix are unreachable under the new scheme and must be renamed by the operator/host — no automatic migration ships, and plugin SQL cannot rename them itself (`ALTER TABLE` is refused). A CTE name is exempt from the prefix rule only as a real, in-scope CTE: defined in a `WITH` list and referenced inside that definition's scope. A CTE-shaped string literal, a generated column, a CTE defined inside a subquery, or a name from an earlier statement in a batch exempts nothing, and a foreign-key `REFERENCES` parent is always prefix-checked — naming a core table in any of those shapes is refused, not laundered. Legitimate CTEs (recursive, materialized, column lists) stay allowed. Transaction control is host state, not plugin SQL: a statement beginning with `BEGIN`, `COMMIT`, `END`, `ROLLBACK`, `SAVEPOINT`, or `RELEASE` (any statement in a batch, case-insensitive) is refused as permission-denied naming the verb, since it would publish, discard, or capture the host connection's transaction. The same words as column names, `CASE … END` syntax, or string literals are unaffected. Host-reaching SQL functions are refused the same way: a call to `load_extension`, `readfile`, `writefile`, or `fts3_tokenizer` (whole identifier plus `(`, case-insensitive, comments stripped) refuses `PermissionDenied` naming the function, while the same words as column/alias/longer identifiers (`readfile2`) or inside string literals stay legal. Pinned by `validate_sql_rejects_host_reaching_function_calls` and `host_reaching_function_calls_refuse_at_every_door`. String-literal content is data, not SQL: keywords, DDL, and table names inside a literal (`'PRAGMA'`, `'FROM sales'`, `'x; DROP TABLE sales'`, with `''` as an escaped quote) neither refuse the statement nor exempt a real table named outside the literal. The table prefix anchors case-insensitively, matching SQLite identifiers (`PLUGIN_4_TEST_ITEMS` is plugin `test`'s own table; `SALES` stays core in any case). `UPDATE OR IGNORE|REPLACE|ABORT|FAIL|ROLLBACK <table>` is prefix-checked on the table after the conflict clause. Table-name extraction follows SQLite's identifier grammar, including non-ASCII-start names and `$` continuations, so a non-ASCII table outside the prefix refuses like any other (pinned by `validate_sql_refuses_non_ascii_start_table_names`). Plugin `query` results are capped at 10,000 rows and 8 MiB of encoded JSON (`MAX_QUERY_ROWS`/`MAX_QUERY_RESULT_BYTES`), charged cumulatively as rows are read; exceeding either refuses with `PermissionDenied` instead of truncating — select fewer/narrower columns, add `LIMIT`, or page. The engine itself is bounded on the plugin connection, not just the query door: any single string/BLOB value (or table row, record header included — so a stored cell beside other columns must sit below the cap) over 8 MiB (`MAX_VALUE_BYTES`, via `SQLITE_LIMIT_LENGTH`) refuses as `PermissionDenied` storing nothing, on writes as well as reads (`zeroblob(…)`/doubling updates included); a tighter host-set limit is preserved. Statement width is likewise capped at 2,000 columns (`MAX_STATEMENT_COLUMNS`, via `SQLITE_LIMIT_COLUMN`, only ever lowered) across result sets, table definitions, and value rows; exceeding it refuses `PermissionDenied` naming the cap — select or define fewer columns. Every statement door (`exec`, `query`, and one `execute` batch as a whole) also carries a 10,000,000 SQLite VM-operation budget (`MAX_STATEMENT_VM_OPS`, progress-handler enforced): a statement that never yields a row (unbounded recursive aggregate/INSERT) aborts as `PermissionDenied` instead of running forever, a single aborted write stores nothing, and the connection answers the next statement normally — narrow the statement, add `LIMIT`, or page. `exec`/`query` are single-statement doors: a second statement refuses whole as `PermissionDenied` before either statement runs (a trailing semicolon, or one inside a string literal/comment, stays one statement); `execute` remains the batch door. An `execute` batch is atomic: it runs inside a host savepoint, so a failure part-way through (a constraint refusal, a budget abort) rolls back every earlier statement in the batch, DDL included — a retry re-applies the whole batch, never the tail of it. The error keeps its usual classification (`Internal` for engine failures, `PermissionDenied` for budget refusals). Pinned by `failed_execute_batch_rolls_back_earlier_statements`. Pinned by `single_statement_doors_refuse_a_second_statement_whole`. Pinned by `write_value_over_cap_is_refused_and_nothing_is_stored` and `statement_over_vm_budget_aborts_and_connection_recovers`. Parenthesis nesting is capped at 512 levels (`MAX_SQL_NESTING_DEPTH`, counted on literal-blanked text so parentheses inside string literals never count); deeper statements refuse `PermissionDenied` naming the cap instead of overflowing the host stack — flatten the statement. Pinned by `deeply_parenthesised_table_operand_is_refused_not_a_crash`. Statement text itself is capped at 16 MiB (`MAX_SQL_TEXT_BYTES`, the package-entry ceiling, so no deliverable statement or migration batch is affected); longer text — one `execute` batch counts whole — refuses `PermissionDenied` naming the cap before validation copies it; split the statement or batch. Pinned by `sql_text_over_cap_is_refused_and_at_cap_still_validates`.

- Lua scripts run in a sandbox with no filesystem or network access
- CPU time and memory are limited per invocation (100 000 instructions and 250 ms per hook, 2 s per script load, uncatchable via `pcall` / 10 MiB); a `load_dir` set is one load — all its files (scan included) share that single 100,000-instruction / 2 s budget, on top of the 1,024-entry / 128-file / 64 MiB aggregate caps, past which the whole set refuses before anything executes
- Each plugin loads into its own isolated environment; hooks are owner-tagged
- Plugins can only ever unsubscribe their own hooks/callbacks
- Manifests are validated: kebab-case plugin IDs, strict SemVer, recognised
  permissions only, unique IDs, and script paths confined to the plugin
  directory (no `..`, absolute paths, or symlink escapes)
- At most 128 plugins load, retaining at most 64 MiB of script bytes in total; a larger set refuses the whole load (degraded manager, checkout validation closed) rather than dropping the excess plugins. The `plugins/` directory may hold at most 1,024 entries in total (stray files and the grants store included); more than that refuses the whole plugin load rather than skipping entries.
- `.kasirpkg` archives are parsed with path-traversal and zip-bomb protections, and entry identity is unambiguous or the archive is refused at open: a second entry repeating an earlier normalised name, any second `manifest.json` at any depth, full paths colliding under case folding, a case-variant manifest lookalike (`Manifest.json`, refused even alone), `.lua`/`.sql` basenames differing only by case across directories (flattening would overwrite on a case-insensitive filesystem); script/migration extensions match in any ASCII case (`Main.LUA`, `x.SQL` classify and extract as script/migration, never silently as other files, and a case-variant pair flattening to one name refuses like the lowercase pair — pinned by `case_variant_script_and_migration_extensions_classify_and_extract`), decomposed (NFD) entry names — recompose to NFC, as macOS tooling often emits NFD — entry names carrying a Windows-illegal character (`< > " | ? *`), a control character (C0, DEL, or C1), or a bidi-formatting override (U+202A–U+202E, U+2066–U+2069), refused naming the entry (the first cannot be created on Windows at all, so extraction would fail part-way leaving a half-extracted plugin; the second is log/terminal injection the moment the name is printed; the third makes the displayed name differ from the stored identity), components ending in a dot or space or containing a colon (alternate data streams), and file/directory ancestor pairs (`scripts` beside `scripts/<name>.lua`, checked case-folded), and duplicate keys inside `manifest.json` itself — the same key twice in one object at any depth (two `id` or nested permission fields), refused as invalid `manifest.json` naming the key, since last-wins parsing would validate a different plugin than a first-wins reader sees; the same key name in different objects stays legal. The manifest body must also carry a usable identity or the archive is refused at open: a JSON object (not `null`, an array, or a scalar) whose `id`, `name`, and `version` are each present, a string, and non-blank — refused as invalid `manifest.json` naming the defect (`manifest must be a JSON object`, `manifest is missing required field '<field>'`, `manifest field '<field>' must be a string`, or `manifest field '<field>' must not be blank`). Extra sections stay legal, and this door pins identity shape only: it does not by itself validate `id`/`version` format. Reserved Windows device names in any component (`CON`, `PRN`, `AUX`, `NUL`, `CONIN$`, `CONOUT$`, `COM0`–`COM9`, `LPT0`–`LPT9`, `COM¹`–`COM³`, `LPT¹`–`LPT³`, with or without an extension), entry components over 255 UTF-8 bytes (counted in bytes, not chars — a multibyte component under 255 chars can still be uncreatable; refused at open rather than failing part-way through extraction), directory entries whose names fail the same sanitisation (a traversal or reserved directory name refuses the archive even though directories are otherwise skipped), entries recording a non-regular unix file type (symlink, FIFO, device, socket — permission-bits-only entries stay legal), and entries whose exact compression ratio exceeds 100× (100.9× refuses; the cap is not integer-divided) are likewise refused. Archive limits: at most 512 entries (directories included), 8 MiB compressed / 16 MiB uncompressed per entry, 64 MiB total uncompressed. Exact duplicate central-directory entries still collapse last-wins in the zip reader, exact duplicate flattened basenames keep first-wins, and a mere string prefix (`scripts.lua`) stays legal

- Plugin files must be regular files: `plugin.toml`, `plugin-grants.json`, `plugin.toml.sig`, each declared script, and a `.kasirpkg` archive passed to `KasirpkArchive::open` are opened without blocking and refused if they are not regular files (a FIFO, device, or directory) instead of hanging plugin load or archive open. A refused script skips only that plugin; a refused manifest fails discovery loudly. A refused grants or signature file likewise aborts plugin-manager construction. Sidecar files are capped at 256 KiB and scripts at 1 MiB. Script load doors skip one optional UTF-8 BOM then one leading `#` (shebang) line, like the stock Lua file loader; a second BOM or a later `#` line stays a syntax error, and error line numbers name the script's own lines. Presence of plugin trust material is judged on the directory entry itself, not its target: a dangling symlink at the plugins root, a plugin's `plugin.toml`, `plugin-grants.json`, or `plugin.toml.sig` is a broken install, not an absent file, and refuses loudly (a dangling manifest fails discovery; a dangling grants or signature file aborts plugin-manager construction; dev mode does not waive a dangling signature link) instead of reading as no plugins / no grants / unsigned. Only a genuinely absent entry takes the absent path (empty registry, empty grants, the signing-policy question), and any other metadata failure is surfaced as an error, never read as "not there". Fix or remove the broken link to proceed. The same rule applies one level down: a dangling symlink where a plugin directory should be — a link inside the plugins root whose target was moved or deleted — refuses the whole plugin load naming the entry, instead of that plugin silently vanishing; links to real plugin directories load normally, and regular files in the root (such as the grants store) are still skipped. Extraction is judged the same way at the destination: if a `.kasirpkg` entry would land on a pre-existing symlink or non-regular file (a FIFO, device, or directory) in the destination, extraction refuses naming the entry instead of following the link or blocking on the pipe, and the opened file is re-checked as regular before anything is written. A parent component of the entry path — including the flattened `scripts/`/`migrations/` subdirectory — is judged before anything is created beneath it: a pre-planted symlink that resolves outside the destination (or is dangling, or names a non-directory) refuses naming the entry and creates nothing beneath it, so a refused extraction never leaves directories outside the destination; a symlink resolving to a directory inside the destination stays traversable, and a non-directory parent component refuses naming the entry.
- On Unix, extraction likewise refuses a pre-existing hard-linked (multi-link) regular file at an entry's target, judged on the opened file before anything is truncated and naming the entry — truncating it would rewrite the same inode under its other name, inside or outside the destination; a single-link file left by a prior extraction extracts over normally, and Windows has no equivalent link-count check.

- A script declared twice in `scripts` — exact repeat, symlink alias, or hard-link alias on Unix — refuses that plugin rather than registering its handlers twice.

## Creating a Plugin

1. Create a directory in `plugins/`
2. Write your `plugin.toml` (including at least one `required_permissions`)
3. Write your Lua scripts
4. **Approve the permissions** in `plugins/plugin-grants.json` (see
   "Operator approval" above) — without this the plugin is refused
5. **Sign the plugin** (see "Signing plugins" above) — required on every
   install that is not in explicit dev mode
6. Restart kasir.mu to load the plugin
7. Check the logs for any load errors. Also check for `plugin watcher FAILED to start` (and `plugin_watcher_failed=true` on the `AppState initialised` line): the loaded plugins keep running unchanged, but later on-disk plugin changes will go unobserved — neither refused nor counted — until the cause is fixed. A healthy watcher reports `plugin_watcher_failed=false`, including on a fresh install: when the plugins root resolves, the directory is created at boot if absent and watched from then on, so a plugin dropped into it later is counted as a refused change (restart to load it) rather than going unobserved. Only a refused plugins root watches nothing while still reporting `false`; a directory that cannot be created (a regular file in its place, a read-only data directory) reports `true`, like a watch-registration failure

## Testing Plugins

The `kasirmu-plugin` crate includes an integration test that loads the real
`scripts/examples/example-discount` plugin end-to-end:

```bash
cargo test -p kasirmu-plugin --lib
```

## Troubleshooting

| Symptom | Likely Cause |
|---------|-------------|
| Plugin not loaded, "invalid manifest" | Missing/invalid `plugin.toml`; unknown permission; bad name or version format |
| Plugin not loaded, "unsafe script path" | A declared script escapes the plugin directory |
| Plugin not loaded, "duplicate plugin id" | Two plugins declare the same `plugin.name` |
| Lua errors on startup | Syntax error in script — check logs |
| `attempt to call a nil value` on `oz.*` | The plugin lacks the permission for that binding |
| Hook not firing | `oz.register_hook` needs `cart:read`; check the event name and function name |
| Legacy hook never called | The plugin lacks the hook's permission (`validate_order`: `cart:read`, `apply_discount`: `cart:write`, `calc_line_tax`: `tax:write` — `tax:read` is not enough); declare it and have the operator grant it |

> last audited 27-12-26 by docs-auditor

