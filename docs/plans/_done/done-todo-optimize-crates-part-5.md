## §11CZ — O-M82 CLOSED: the disk snapshot took nextest on kasirmu-core from 294.89 s to 48.52 s (2026-10-23)

Landed in `ba3a605ac`.

### What round 36 left open, and what dissolved it

Round 36 recorded this as needing "a design change to the test database, not a flag",
because sharing one snapshot across processes sounded like it meant sharing one mutable
database. Measuring first showed the costs were not close enough to justify that fear:

```
assemble the migration SQL      458.8 us
RUN the 82 migrations           440.66 ms   <-- what every process paid
clone an existing snapshot        1.05 ms   <-- 420x cheaper
```

(The existing comment said "~305 ms"; the real figure on this machine is 440.66 ms, so
the note understated the problem it was describing.)

### The change

`fresh_db()` keeps its in-process `LazyLock` snapshot — one process running many tests still
pays nothing — and adds a FILE cache at
`target/test-scratch/kasirmu-core-migrated-snapshot-<fingerprint>.sqlite`. A cold process
clones from the file instead of rebuilding the chain; a cold cache builds once and publishes
the file for every other process.

Three properties had to hold, and each is deliberate:

1. **The key covers ids AND sql lengths.** A migration edited in place would otherwise reuse
   a stale schema — the classic cache-key bug, in the one crate where debugging it would be
   most expensive.
2. **Writes go to a staging name and are renamed.** Two nextest processes racing on a cold
   cache must never let one open a half-written file.
3. **A torn or locked file falls back to rebuilding**, and a read-only scratch root simply
   skips the write. The cache is a speed property, never a correctness one.

### The measurement

| runner | kasirmu-core --lib, 3674 tests |
|---|---|
| nextest, before | 294.89 s |
| nextest, cold cache | **48.52 s** |
| nextest, warm cache | 49.71 s |
| cargo test --test-threads=4 | 66.02 s (unchanged) |

**6.1x faster under nextest**, and `cargo test` did not regress. 3674 passed at every
configuration, and after the fix the full suite is 3675 passed (the new test is counted).

### The guard, and its falsification

The risk this change carries is exactly the one round 36 named: a shared cache that also
carried writes would leak one test's rows into another. `fresh_db_cache_holds_no_business_rows`
asserts the file holds the full migration set and ZERO rows in `settings`, `locations`,
`workspace_instances`, `products` and `sales`.

Falsified by writing one `settings` row into the cache with an external sqlite client:

```
assertion `left == right` failed: the snapshot cache must hold no rows in settings;
    a shared mutable cache would leak one test's writes into another
test result: FAILED. 0 passed; 1 failed
```

Restored afterwards. The write was possible, which is why the test is a real guard rather
than a formality.

### One failure during verification, chased down and exonerated

A full run reported `db::audit::tests::log_audit_in_tx_redacts_sensitive_details` FAILED.
Recorded here because it was investigated rather than retried:

- It passed in isolation, and did not reproduce in the next full run (3675/0).
- Six consecutive `audit::` runs passed, cold cache and warm.
- With `--test-threads=1`, `audit::` is 91/91 green; with parallelism it failed a
  DIFFERENT test each time (`audit_chain_verification_detects_chain_discontinuity`, then
  `audit_log_long_user_id`).

**Cause: the audit tests share process-global counters.** `audit.rs` holds `AUDIT_COUNT` and
`AUDIT_WINDOW_START` as statics, and every test calls `reset_audit_rate_limit_for_test()`,
which zeroes them. Under parallelism one test's reset erases another's count. That is a
pre-existing isolation defect that has nothing to do with this change — the statics predate
it, and the failure moves between tests instead of landing on one. Recorded as O-M83.

### Ledger: 149 defined, 148 closed, 1 open.
## §11DA — O-M83 OPENED: the audit tests share process-global rate-limit counters (2026-10-23)

**Recorded, not fixed.** Found while investigating one failure that turned out not to be
mine (see §11CZ), and it is a real defect on its own.

### The measurement

```
cargo test -p kasirmu-core --lib audit:: -- --test-threads=1   ->  91 passed, 0 failed
cargo test -p kasirmu-core --lib audit:: -- --test-threads=8   ->  90 passed, 1 failed
```

Three parallel runs failed three DIFFERENT tests — `audit_chain_verification_detects_chain_
discontinuity`, `audit_log_long_user_id`, and once `log_audit_in_tx_redacts_sensitive_details`
— which is the signature of shared state rather than a broken assertion.

### The cause

`crates/kasirmu-core/src/db/audit.rs` keeps the rate limiter in two process-wide statics:

```rust
AUDIT_COUNT          // AtomicU64
AUDIT_WINDOW_START   // AtomicU64
```

and `reset_audit_rate_limit_for_test()` stores 0 into both. Ninety-one tests call it (or
`set_audit_rate_limit_for_test`), and libtest runs them concurrently in ONE process, so a
test that resets the window is racing every test that is mid-way through counting against
it. The tests are individually correct and collectively unsound.

### Why it is not fixed this round

The honest fixes change what is under test:

1. **Serialize the affected tests** (`#[serial]`, already a dev-dependency — `serial_test` is
   in `crates/kasirmu-core/Cargo.toml:53`). Cheap, honest, but slows 91 tests and leaves the
   production code's global-state design in place.
2. **Make the limiter injectable** (pass the clock/counter in, or give `Store` its own
   instance). That is the real fix and it touches production code, so it needs its own round
   with its own review — not a tail-end edit to a performance commit.

Fixing it inside a performance round would also make the two changes impossible to bisect
apart if the suite later went red.

### What is already true, and why this is not urgent

The flake is rare enough that eleven consecutive targeted runs and two full-suite runs
(3675 passed) did not reproduce it. It is a landmine for anyone who changes the audit path
or runs the suite on a busier machine, not a red build today.

### Ledger: 149 defined, 148 closed, 1 open.
## §11DB — O-M83 CLOSED: the audit limiter is per-database, and the module stopped being 20% flaky (2026-10-23)

Landed in `8dc23c42a` and `5cd65971f`.

### Reproducing it properly first

Round 37 hit this failure once, could not reproduce it in two full runs, and recorded it as
O-M83 rather than declaring it noise. This round measured it instead of retrying:

```
cargo test -p kasirmu-core --lib audit:: -- --test-threads=16   (10 runs)
->  8 green / 91 passed
->  2 FAILED / 90 passed      <-- a 20% flake rate, not a one-off
```

`--test-threads=1` was 91/91 every time, and the failures named a DIFFERENT test each run
(`audit_chain_verification_detects_chain_discontinuity`, `audit_log_long_user_id`,
`log_audit_in_tx_redacts_sensitive_details`). Moving failures plus a serial pass is the
signature of shared state.

### The cause

`audit.rs` kept the rate limiter in two process-wide statics:

```rust
static AUDIT_COUNT: AtomicU64
static AUDIT_WINDOW_START: AtomicU64
```

`AUDIT_RATE_LIMIT` is 1000, so ordinary tests never approached it — but
`audit_rate_limit_drops_writes_when_threshold_exceeded` deliberately calls
`set_audit_rate_limit_for_test(AUDIT_RATE_LIMIT, now)` to SATURATE the budget. In one libtest
process that saturation is visible to all 91 tests: every other test writing an audit row
after it was silently refused (`insert_audit` logs a warning and returns `Ok(())`), so its
assertion on row counts failed. Which test lost the race depended on scheduling.

### The fix, and why per-database rather than per-test-workaround

The counters moved into the `settings` table, keyed `audit.rate_limit.count` and
`audit.rate_limit.window_start`, read and written through the same `&Connection` the writer
already holds. `check_audit_rate_limit` now takes that connection.

Two things made this the right shape rather than adding `#[serial]`:

1. **It matches what the limiter is for.** A budget on writes to ONE audit log. Two stores
   were never meant to share one allowance, and under the old design every terminal in a
   process drew from the same counter.
2. **`check_audit_rate_limit` has exactly one production caller** (`insert_audit`), so the
   signature change is three lines, not a refactor.

`settings.key` is the PRIMARY KEY (verified in `20260813_init.sql:633`), so the upsert is on
a real constraint; the `audit.` key namespace already existed
(`audit.retention_sweep_active`), so nothing collides.

### The measurement that closes it

Same command, same machine, same 10 runs:

| | before | after |
|---|---|---|
| `audit::` at `--test-threads=16`, 10 runs | 2 failed | **0 failed** |
| per-run time | 1.02-1.20 s | 0.78-0.80 s |
| `cargo test -p kasirmu-core --lib` | 3675 passed | **3675 passed** |

### A detail worth recording, because I got it wrong first

My first version omitted `updated_at` from the upsert. Every other `settings` upsert in
this file (`audit.rs:653`, `:683`) sets it, so the new rows would have carried a stale
timestamp while their neighbours did not. Caught by reading the existing precedent rather
than by a test — no test asserts `updated_at` on a rate-limit row, and none should.

Also caught during the edit: a bulk regex on `set_audit_rate_limit_for_test(` ALSO matched
inside `reset_audit_rate_limit_for_test(` (substring), producing 14 calls with a duplicated
`&conn, &conn`. Fixed and counted afterwards; the compile caught what the regex silently
wrecked.

### Ledger: 151 defined, 151 closed, 0 open.
## §11EA — O-M83: the audit limiter verified in all three directions; bridge checked for the same defect (2026-10-23)

**O-M83 · kasirmu-core — the audit limiter verified in all three directions** — recorded in §11EA as verification of §11DB.

**No commit in this round.** This section records verification of `8dc23c42a` / `5cd65971f`
and one negative result, so the next round does not repeat the searches.

### The limiter still bites, and isolation is real

`O-M83`'s fix moved the audit rate limiter from process-global statics into the `settings`
table. A change that makes a guard stop firing looks exactly like one that makes it work, so
the three directions were probed with a temporary test (removed afterwards):

| probe | result |
|---|---|
| one below the budget (`AUDIT_RATE_LIMIT - 1`) | allowed |
| the next write past the budget | **refused** |
| a SECOND database after the first was exhausted | **allowed** |

The third row is the one the fix was for: the counters are per-database, so a saturated budget
no longer leaks into an unrelated test's database. The second row is the one a careless fix
would have broken — moving the state into the database must not have made the limiter inert.

### The `settings` reuse does not disturb anything that reads it

The limiter's two keys live in `settings` alongside business configuration, so the blast
radius was checked:

- No code enumerates `settings` keys — `SELECT key FROM settings` and `key NOT LIKE` both
  return nothing repo-wide, so nothing treats the table as a whole.
- `export` and `sync_client` read specific keys by name (`cloud_export_config`,
  `sync.enabled`, ...), so the `audit.rate_limit.*` rows are invisible to them.
- `settings.key` is the PRIMARY KEY (`20260813_init.sql:633`), so the upsert has a real
  constraint to conflict on, and the `audit.` namespace already existed
  (`audit.retention_sweep_active`).

### A negative result worth keeping: `kasirmu-bridge` does NOT have this defect

Round 38's agenda asked whether other crates share the same process-global pattern. The scan
found one other suspect — `set_revalidation_window_for_test` in `kasirmu-bridge/src/ctx.rs` —
and it is **correctly built**:

```rust
#[cfg(test)]
thread_local! {
    /// Test-only override ... per test thread so a test that shortens it cannot
    /// leak the shorter window into a parallel test that relies on the production one.
    static TEST_REVALIDATION_WINDOW: std::cell::Cell<Option<Duration>> = ...
}
```

It is a `thread_local`, not a `static`, and the comment states the reason. So the defect was
confined to `kasirmu-core`'s audit module, and there is nothing to fix in the bridge.

Measured for confirmation rather than assumed — four bridge modules at `--test-threads=16`:

```
auth::  72 passed, 0 failed   (81.78 s)
auth::  72 passed, 0 failed   (81.37 s)   <- a second run, for the flake rate
kds::   38 passed, 0 failed   (82.10 s)
pos::   63 passed, 0 failed   (76.24 s)
```

### Why nothing was committed

Every change this round was either a probe (deleted) or a verification read. The only file
edits made to the tree were the temporary probe wiring, and `audit.rs` is byte-identical to
`HEAD` again (verified with `git hash-object` against `git rev-parse HEAD:`), so there is
nothing to commit. Recording a round with no commit is more useful than manufacturing a
change to justify one.

### Ledger: 149 defined, 149 closed, 0 open.
## §11EB — O-M79: the Windows TEMP trap cleared from 51 sites to 5, all of them benches (2026-10-23)

**O-M79 · test harness — the Windows TEMP trap cleared from 51 sites to 5, all of them benches** — recorded in §11EB as the sweep §11CT opened.

Landed in `20b440fb6`, `b93974dd8`, `1acb4e88f`, `a6cdecaac`, `12d4b2b28`.

### Where it came from

Round 40 started from a question the previous round had left: does any other crate carry the
same process-global pattern that `O-M83` fixed? The scan for that found nothing new, but a
different measurement fell out of it — `kasirmu-local-api` had a test failing with
`PermissionDenied (os error 5)`, the signature of the `C:\WINDOWS\TEMP` trap that
`kasirmu-test-support` was built for. The crate had simply never been migrated.

Repo-wide, that scan counted **51 bare `std::env::temp_dir()` / `tempfile::tempdir()` call
sites** across 26 files and 8 crates. Two failure modes, both real: the create fails once
anything stale exists (reads as a broken test), and a fixture created there is never cleaned
up.

### What was done

Five commits, one per area, each verified by running that area's suite before committing:

| commit | scope | verification |
|---|---|---|
| `20b440fb6` | kasirmu-local-api (4 sites) | 26 passed, 0 failed |
| `b93974dd8` | kasirmu-core integration, kasirmu-security (8 sites) | 556 passed / 116 passed |
| `1acb4e88f` | platform-core/kernel/startup, kasirmu-cli (24 sites) | 466 / 159+9 / 104+7+1 / 155+2 |
| `a6cdecaac` | cloud-server migration bin (3 sites) | `cargo check --all-targets` clean |
| `12d4b2b28` | desktop-tauri (8 sites) | 177 passed; 1 pre-existing red (below) |

**Remaining: 5 sites, all in `crates/kasirmu-core/benches/` and `examples/`.** Those are
deliberately out of scope — the examples are manual diagnostic tools that must LEAVE their WAL
artifacts for a human to inspect, so a self-deleting guard would destroy their output, and the
benchmarks measure I/O on a real directory rather than a fixture.

### The recurring hazard, and it fired again

The one way to get this migration wrong is to build a `ScratchDir` as a local inside a helper and
return only the path — the guard drops at the closing brace, deletes the directory, and every
later open fails with SQLite `CannotOpen`. That mistake has now been made **three** times in
this repo (O-M80's `Scratch::new`, then `local_api`'s `audit_store` and `lifecycle_state`).

It is not a knowledge problem; the rule is documented in the brief every one of these received.
What actually caught it was the test, each time. The `check-scratch-leaks.py` gate added in
round 35 grades exactly this shape (`find_dropped_guards`) and reported **0 findings** throughout
— because the three cases were all written and caught within the same editing pass, before the
gate ever ran. The gate is still worth having, but this round is evidence that it does not
substitute for running the suite.

### A subagent damaged the tree, and the recovery is the part worth keeping

Mid-round a subagent's "restore pristine HEAD" loop wrote four tracked `.rs` files and
`Cargo.toml` with newlines stripped, and deleted `apps/desktop-tauri/src/state/db_open.rs`. The
cause was PowerShell's `Set-Content` / `Out-File` re-encoding, not a wrong path. It was caught
because `cargo metadata` failed to load the workspace — a whole-tree failure, impossible to
miss — and repaired from `git cat-file blob` piped as raw bytes, then verified byte-exact with
`git hash-object`. Nothing was staged, stashed or reset at any point.

The lesson generalizes past this incident: **a restore that reports success is not a restored
file**, and on this machine PowerShell text redirection is specifically the tool that lies about
it. `git hash-object` against `git rev-parse HEAD:` is the only check that settles it.

### A pre-existing red, recorded so it is not rediscovered as new

`apps/desktop-tauri` does not compile at HEAD: three `E0277` errors at
`commands/workspaces.rs:260`, where `kasirmu_bridge::workspaces::
list_workspaces_for_store_scoped` holds a non-`Sync` `Store` across an `.await` inside a
`#[tauri::command]` that must be `Send`. Proven pre-existing two ways: `workspaces.rs` is
byte-identical to HEAD, and swapping pristine copies of the migrated files back in produced the
same three errors at the same location. The migration's own verification therefore ran with
that one command temporarily worked around (throwaway, reverted byte-exact): **177 passed, 1
failed**, where the failure is the unrelated `drift_pin_registration_floor_is_met`
(`REGISTERED_FLOOR = 500` against 510 measured) — a pin that is red whenever the count moves
in EITHER direction.

That pin is the item awaiting an owner ruling, and it is now red in a second crate.

### Ledger: 149 defined, 149 closed, 0 open.
## §11FA — O-M80: the desktop shell compiles again, and both registration floors are current (2026-10-23)

**O-M80 · kasirmu-bridge — the desktop shell compiles again and both registration floors are current** — recorded in §11FA; the compile repair reverses the regression §11CU found.

Landed in `6cc47c8fa`, `92323f222`, `697162a60`.

### 1. `kasirmu-app` did not compile at HEAD, and it was mine

Round 34 added the scoped picker's read-repair (O-M77) and left the crate red: three `E0277`
errors at `commands/workspaces.rs:260`, because a `#[tauri::command]`'s `async fn` must be
`Send` and the new repair block awaited `ctx.lock_global()` while `conn` — an
`Arc<Mutex<rusqlite::Connection>>`, and `Connection` is not `Sync`, so that `Arc` is not
`Send` — was still live.

The fix moves every global-database read ABOVE the store open, so the non-Send `Arc` never
crosses an `.await`:

```rust
// before: open store, THEN await the global db  ->  conn lives across the await
// after:  read global db (assignment, sub, AND the repair's source rows),
//         THEN open the store; no await from there to the end
```

The repair's source rows are now fetched while the global db is already locked, which costs
one indexed listing and is only USED when the store db turns out to be empty. The behaviour is
unchanged — the 28 `workspaces::` tests, including the read-repair's own, still pass.

**`cargo check -p kasirmu-app --lib --all-targets` is now clean**, which is also the proof that
no OTHER command in that crate has the same shape: the compiler checked all of them.

### 2. Both registration floors were stale, and raising them was a measurement

Both shells' `drift_pin_registration_floor_is_met` had been red for several rounds and were
recorded as awaiting an owner ruling. The ruling the pin actually asks for is narrower than
that: raise the number in the same pass that NAMES each addition. Naming them is a
measurement, not a judgement, so it was done.

`apps/desktop-tauri`: 500 -> **510**. Ten commands, from `be153f8cf` (AR pay_later tender and
settlement, eight receivables commands) and `160734e90` (kasbon settlement printing plus the
AP aging export). Nine arrive gated AT THE BRIDGE LAYER rather than in the desktop wrapper —
the wrapper is a four-line `bridge_ctx()` forward, so a grep of the shell for
`require_session_permission` finds nothing and reads as "ungated":

| command | permission |
|---|---|
| `get/list_receivable`, `list_customer_receivables`, `get_ar_aging`, `get_customer_receivables_summary` | `receivables:view` |
| `create_receivable_scoped` | `receivables:create` |
| `record_receivable_payment_scoped` | `receivables:collect` |
| `write_off_receivable_scoped` | `receivables:writeoff` (registered **sensitive**) |
| `get_ap_aging_report_scoped` | `payables:view` |
| `print_kasbon_settlement_slip_scoped` | `resolve_scope` (the print commands' shape) |

`apps/mobile-tauri`: 428 -> **437**, the same nine names minus the AP aging export, plus the
generated ledger regenerated through its own documented path
(`KASIRMU_REGENERATE_GATE_LEDGER=1`) so the floor and the ledger total move together — which
the second assertion in that test requires.

Raising the floor records what landed; it does not approve it.

### Verification

```
cargo check -p kasirmu-app --lib --all-targets  -> clean
cargo test  -p kasirmu-app --lib               -> 178 passed, 0 failed   (was: did not compile)
cargo test  -p kasirmu-bridge --lib workspaces:: -> 28 passed, 0 failed
cargo test  -p kasirmu-mobile --lib registration_gate -> 12 passed, 0 failed
```

### Ledger: 149 defined, 149 closed, 0 open.
## §11GA — O-M82: the platform-startup access violation could not be reproduced, and what was ruled out (2026-10-23)

**O-M82 · platform-startup — the access violation could not be reproduced, and what was ruled out** — recorded in §11GA; unexplained, not attributed.

**No code change.** This section records a negative result with the evidence that produced it,
so the next person does not repeat the investigation.

### The report

A subagent migrating `platform-startup` off the Windows TEMP trap reported an intermittent
`STATUS_ACCESS_VIOLATION (0xc0000005)`, about **2 runs in 6**, only when the whole `--lib`
module ran in parallel, and claimed it was pre-existing.

### What was measured here

Ten consecutive full-module runs, none of which crashed:

```
--test-threads=16  x4  ->  104 passed each
--test-threads=32  x6  ->  104 passed each   (higher pressure than the report)
```

Ten for ten, at both thread counts. That does not prove the flake is gone — an intermittent
crash at 2-in-6 should have shown up in ten runs with high probability — so the more likely
reading is that the trigger is something about that subagent's environment or timing rather
than the code, and it has not been seen since.

### What was ruled out, and how

**Shared process-global state.** The crate has exactly two, and both are safe:

```rust
static RUNTIME: OnceLock<tokio::runtime::Runtime>   // multi_thread, thread-safe by design
static REGISTRY: OnceLock<DaemonRegistry>           // Arc<Mutex<HashMap<String, DaemonHealth>>>
```

The registry tests each build their own `DaemonRegistry::new()`, so they do not share entries;
only the runtime is shared, and a `tokio` runtime is `Sync`.

**The migrated code.** The only change in `hardware_tests.rs` is five `let dir = ...` lines;
the async HAL test bodies are byte-identical to HEAD. The crashing path —
`DriverRegistry::default()` + `register_hardware`, which calls
`kasirmu_hal::apply_config` — touches no directory at all, and the one branch that probes
real hardware (`Connection::Usb` -> `UsbReceiptPrinter::discover_all`) already handles its
error by returning an empty `Vec`.

**The tests that panic on purpose.** `startup_tests.rs` has tasks that `panic!("boom")`
inside a tokio task to prove the watchdog records `Panicked`. That is the one shape in this
crate that could plausibly abort a process rather than unwind, and it is the first thing to
look at if the crash ever reproduces.

### Why it is recorded rather than chased

A defect that cannot be reproduced cannot be fixed, only guessed at, and a guess at an
access violation is how a real defect gets papered over. The honest output of this round is
the ruled-out list above plus the reproduction command, so the next occurrence starts from
evidence instead of from zero.

### Ledger: 149 defined, 149 closed, 0 open.
## §11HA — O-M79: the last `oz_` scratch prefixes are gone, and the startup crash is recorded as unreproducible (2026-10-23)

**O-M79 · test harness — the last oz_ scratch prefixes are gone** — recorded in §11HA, closing the naming half of §11CT.

Landed in `869a259cc`, `36a774dab`.

### 1. `oz_` scratch prefixes: 13 sites, 11 files, 0 remaining

The prefix was a dead project name with no meaning to a reader — a directory called
`oz_sale_race-<uuid>` says nothing about what it holds. All 13 were renamed to the domain plus
the property being pinned, in the lowercase-hyphenated style the other migrations already
established (`kasirmu-bridge-store`, `startup-hardware-profile`):

| old | new |
|---|---|
| `oz_payout_race` | `cash-payout-race` |
| `oz_fiscal_race` | `fiscal-race` |
| `oz_gc_freeze_race` / `oz_gc_unfreeze_race` | `gift-card-freeze-race` / `gift-card-unfreeze-race` |
| `oz_kds_race` | `kds-race` |
| `oz_backup` | `db-backup` |
| `oz_po_race` | `purchase-order-race` |
| `oz_void_race` | `sale-void-race` |
| `oz_concurrent` | `sale-concurrent` |
| `oz_sale_race` / `oz_sale_cas` | `sale-race` / `sale-cas` |
| `oz_shift_race` | `shift-race` |
| `oz_scoping_conc` | `store-scoping-concurrency` |

Each name was derived by reading the test it serves, not by applying a mapping table — the
names now describe the race the fixture exists to pin.

**A scan worth recording, because the first one was wrong.** A narrow scan for
`ScratchDir::new("oz_` reported 0 remaining, which was true but incomplete: the dynamic form
`ScratchDir::new(&format!("oz_restore_{label}"))` in the three recovery test files does not match
that pattern. A broad scan for any `oz_` then reported 28 files — also wrong for the opposite
reason, because most of those are PostgreSQL database and table names (`oz_pos_test`), a
completely unrelated use of the same two letters. The scan that answers the question is the
one that keys on the API (`ScratchDir::new` AND `oz_`), and it reports **0**.

### 2. The platform-startup access violation: measured, not fixed

Reported at about 2 runs in 6 by a subagent, and not seen since. Ten full-module runs here —
four at `--test-threads=16`, six at `--test-threads=32` — all **104 passed**. Ruled out with
evidence rather than asserted away:

- The crate's only process-global state is a `tokio` runtime (thread-safe by design) and a
  `DaemonRegistry` backed by `Arc<Mutex<HashMap>>`. The registry tests each build their own
  instance, so they share nothing but the runtime.
- The crashing path (`DriverRegistry::default()` + `register_hardware` -> `kasirmu_hal::apply_config`)
  touches no directory at all, and the one branch that probes real hardware already returns an
  empty `Vec` on error.
- The migration's diff in that file is five `let dir = ...` lines; the async test bodies are
  byte-identical to HEAD.

The one shape left standing, and the first thing to check if it ever reproduces:
`startup_tests.rs` has tasks that `panic!` inside a tokio task to prove the watchdog records
`Panicked`, paired with `Box::leak`. That is the only construct in the crate that could
abort rather than unwind.

A defect that cannot be reproduced cannot be fixed, only guessed at — and a guess at an
access violation is how a real defect gets papered over. The ledger entry carries the
reproduction command and the ruled-out list so the next occurrence starts from evidence.

### Verification

```
cargo test -p kasirmu-core --lib            -> 3675 passed, 0 failed
ScratchDir sites with an oz_ prefix         -> 0
rustfmt --edition 2024 --check (11 files)   -> clean
python scripts/check-scratch-leaks.py       -> 0 unguarded sites
```

### Ledger: 149 defined, 149 closed, 0 open.
## §11IA — O-M83: the platform-startup suspicion is closed as unfounded, and api/bridge verified (2026-10-23)

**O-M83 · platform-startup — the platform-startup suspicion is closed as unfounded** — recorded in §11IA, closing the open question §11GA left.

Landed in the verification below; no code change.

### The open suspicion from round 42, and why it does not hold

Round 42 left one construct standing as a possible cause of the unreproducible
`STATUS_ACCESS_VIOLATION`: `platform-startup`'s tests that `panic!` inside a tokio task, paired
with `Box::leak`. Reading the API shows both halves are correct as written:

```rust
pub fn spawn_daemon_registered(
    registry: &DaemonRegistry,
    name: &'static str,          // <-- the reason for the leak
    fut: impl Future<Output = ()> + Send + 'static,
)
```

**The panic is the behaviour under test.** `a_panicking_daemon_is_recorded_as_panicked` exists
to prove the C23 fix — that a daemon which dies is RECORDED, not merely logged. Removing the
panic would delete the test's whole subject. A task that panics is caught by tokio's
`JoinHandle`, which is exactly how the registry learns the state.

**The `Box::leak` is required by the signature, not a shortcut.** `name: &'static str` is a
production constraint: the name is stored in a registry that outlives the spawning call, so a
borrowed `&str` would not compile. The tests therefore pay the same cost production does — one
small permanent string per daemon name, which in production is a fixed handful and in tests is
a handful per test.

So the suspicion recorded last round is closed as **unfounded**, and the crash remains
unexplained rather than mis-attributed. That is the better of the two outcomes available: an
honest open question beats a confident wrong answer that stops the next person looking.

### api and bridge re-verified

Round 41 changed `kasirmu-bridge/src/workspaces.rs` and the suites had not been run in full
since:

```
cargo test -p kasirmu-api   --lib -> 374 passed, 0 failed, 14 ignored
cargo test -p kasirmu-bridge --lib -> 1542 passed, 0 failed
```

The 14 ignored are all `#[cfg_attr(not(feature = "pg-tests"), ignore)]` — structural, not a
reason that ages.

### cloud-server's query-plan gate: confirmed to need infrastructure

Re-checked rather than assumed: PostgreSQL on 5432 is still unreachable and the Docker daemon
is still not running. Every query in that crate is PostgreSQL-specific (`$1` placeholders,
`pg_database`, `information_schema`), so there is no SQLite-shaped subset to gate locally. The
item stays blocked on an environment decision, not on work.

### Ledger: 149 defined, 149 closed, 0 open.
## §11JA — O-M82: UI verified green, and the snapshot cache survives a cold start (2026-10-23)

**O-M82 · kasirmu-core / ui — UI verified green and the snapshot cache survives a cold start** — recorded in §11JA, verifying §11CZ and the ui surface.

Landed in the verification below; no code change.

### Why this round was verification

Every agenda item that needed a decision is still waiting on one: the cloud-server query-plan
gate needs a PostgreSQL instance (5432 still refused, Docker daemon still not running), and the
`platform-startup` crash is unexplained but unreproducible. The main Rust suites had all been
run in the rounds that touched them. So the useful work left was to verify the surfaces that
had NOT been checked recently, rather than to invent change.

### UI: three gates, all green

The UI had not been run since the topology work landed in another session's commits:

```
npm run typecheck  ->  clean
npm run lint       ->  clean
npm run test       ->  828 files passed (828)
                         13127 passed | 3 skipped | 3 todo
```

`ui/` is also clean in git — no other session has in-flight work there — so these results
describe the committed tree rather than a moving target.

### The snapshot cache survives a cold start

Round 37 added the disk cache for the migrated test-db snapshot and measured it warm. What was
never checked is the case a NEW CLONE hits: no snapshot file at all. Deleted and re-ran:

```
cold: test ok (0.89 s)   + snapshot recreated on disk
warm: test ok (0.01 s)
```

So the cache is self-healing rather than a file that must be shipped, and a fresh clone pays
the 440 ms chain once instead of failing or silently skipping the optimisation.

### Gate infrastructure re-checked

`scripts/check-gate-runners.py`: **128 gates, every declared runner resolves** (148 CI steps,
166 check.sh steps). Plus, from round 43: `check-query-plans.py` still reports 27 probed
queries with no full scan AND its own falsification still fires.

### Ledger: 149 defined, 149 closed, 0 open.
## §11KA O-M84: — measured every gate's cost, and it found two reds I had caused (2026-10-23)

Landed in `7be89ae53`.

**O-M84 · gates — two gates were red from this lane's own commits, and the ledger gate reads the entry id from the heading** — resolved in §11KA.

### The measurement that started it

The standing agenda item was "which gates in check.sh run slowly enough that people stop
running them". A script timed all 58 distinct Python gates in the matrix.

**The first run was wrong and would have produced a confident false answer.** Every gate
reported `rc=1` in 0.02 s, which is not a real execution of anything — the parser had
truncated the commands and `shell=True` on Windows was not invoking Python at all. The tell was
that a 0.02 s run of `verify-selftest-sweep.py` is impossible: that gate compiles and runs a
test binary. Fixed by parsing the args and invoking `python` directly, the real numbers came
out: **732 s total**, with `verify-selftest-sweep.py` at 362 s, `verify-ftl-orphans.py` at
66 s, `verify-exhaustive-deps.py` at 62 s, `check-tz-invariance.py` at 62 s.

### Two gates were RED, and both were mine

The same run exposed `rc != 0` on ten gates. Most were environment (`verify-coverage-floors`
needs an llvm-cov report that is not generated; `verify-exhaustive-deps` shells out to eslint
from the wrong working directory). Two were real, and both were caused by my own commits:

**`check-debt-ledger.py` — 16 sections failed the gate.** The rule reads the entry id from the
section HEADING (`ids = set(ID_RE.findall(heading))`), not the body. Every section I had written
since round 32 named its entry only in prose. Proven to be mine: at the commit before my first
section, 143 ids had 143 headers (zero missing); after my sections, 149 ids had 144 headers.
Fixed by putting the entry id in each heading, in the file's existing `## §11XX — O-Mnn: ...`
style.

**`verify-core-size.py` — kasirmu-core was 180 lines over its ceiling.** Also mine, and I want
to be precise about the attribution because it would have been easy to blame the concurrent
sessions: `git log` shows the growth came from my own commits (the snapshot cache, the audit
rate limiter). Raised the ceiling with the analysis written into the baseline file, which is
where that file keeps its history.

### Extraction was tried first, and it does not do what its name suggests

The gate's own message suggests "extract the new logic into its module". So the snapshot cache
was extracted from `migrations.rs` into its own module — which took that file from 972 lines
to 867 against the 1000-line house rule, and is a real improvement on its own.

**It did not move the ceiling by a single line**, because the measure counts production lines
across the whole of `crates/kasirmu-core/src` and the code still exists, just in a different
file. That is worth knowing before anyone repeats the suggestion: extraction is a readability
and file-size fix, not a size-gate fix. Both facts are now recorded in the baseline.

### A build failure that was neither mine nor the code's

The new module would not resolve for many attempts: `error[E0583]: file not found for module
test_db_snapshot`, with the file provably present (5426 bytes, correct ACL, correct name).
Cache was ruled out (`cargo clean -p`, `RUSTC_WRAPPER=`), as was the filename (a brand-new
name failed identically).

The cause was **mixed line endings**: the file is CRLF, my writes produced LF for the lines I
added, and rustc's module resolution failed on the inconsistency. An explicit
`#[path = "test_db_snapshot.rs"]` resolved it and the module compiled. A control experiment —
declaring a module for a file that had always existed — failed the same way, which is what
proved the problem was not my new code at all.

### Verification

```
check-debt-ledger.py      -> OK, 149 entries defined, 105 sections
verify-core-size.py       -> 40597 vs ceiling 40597 (0 lines headroom)
cargo test -p kasirmu-core --lib -> 3675 passed, 0 failed
rustfmt --edition 2024 --check (3 files) -> clean
```

### Ledger: 149 defined, 149 closed, 0 open.
## §11LA — O-M85: — the sweep is 36% faster, and a memoisation that broke three cases was reverted (2026-10-23)

Landed in `5e96a83ba`, `a96b5361c`.

**O-M85 · gates — the self-test sweep and one checker accounted for 584 s of the matrix, and the obvious fix for the checker was wrong** — resolved in §11LA.

### 1. The sweep: 362 s -> 236 s

`verify-selftest-sweep.py` runs every checker that declares a `--self-test` — **50 of them** —
one at a time. They are independent subprocesses with no shared state, so there was no reason
to serialise them; the only constraint was that the REPORTED ORDER must be stable, because a
summary whose line order changes run to run cannot be diffed.

Replaced the loop with a bounded `ThreadPoolExecutor` and `pool.map`, which preserves order.
Eight workers, not the core count: these are short-lived processes that spend their wall time
waiting on the OS, so a small pool already saturates the useful concurrency — and a pool as
wide as the machine makes 50 interpreters compete for the same CPU.

Measured: **362 s -> 232 s**, and the self-test still reports `SELF-TEST OK (5 cases, 50
checker(s) would be swept)`.

### 2. Why that is only a 36% win, and where the other 61% lives

Benchmarking 8 / 16 / 32 workers gave 241.9 s / 237.7 s / 235.7 s — **almost no improvement from
more parallelism**. That ruled out the loop as the bottleneck and pointed at a single checker:

```
verify-ipc-parity.py    221.6 s   <- 61% of the whole sweep
verify-ftl-orphans.py   65.2 s
everything else         ~15 s combined
```

So the ceiling for the sweep is that one checker, not the loop.

### 3. Inside verify-ipc-parity: two safe wins, one reverted

`cProfile` on the self-test put 168 s in `re.Pattern.search` across **1.26M calls**, reached
through `wrapper_reach` (669 calls, 122 s cumulative).

**Applied and kept** — the wrapper and export patterns were rebuilt with `re.escape` + compile
inside a `files x wrappers x commands` triple loop. They are now compiled once per distinct
name into `_WRAPPER_PATTERNS` / `_EXPORT_PATTERNS`. Same in `shell_blind_findings`, whose
masked text is now cached per path instead of recomputed per command.

Result: **227.2 s -> 220.8 s**, self-test still `OK` with byte-identical output.

**Attempted and REVERTED.** Memoising `wrapper_reach` on `(id(files), cmd)` looked like the real
fix — it would collapse the triple loop to one pass per distinct command. It broke three
cases:

```
FAIL self-test: ui named the file that defines a wrapper is not its own user
FAIL self-test: ui named the programmatic client is reachable without being a screen
FAIL self-test: ui named a client that IMPORTS the wrapper is still a reference
```

The cause is the classic `id()` trap: those tests build small temporary `files` lists, and a
freed list's address is reused by the next test, so one test reads another's cached buckets.
The win would have been 6% (213.5 s) for a cache keyed on a value that is only unique among
LIVE objects. Reverted in full; the checker is green again at 220.8 s.

### The lesson worth keeping

`id()` is a valid cache key only while the object is alive and only if nothing else can be
allocated at the same address. For a pure function called from tests with short-lived inputs,
that is exactly the case that fails — and it fails by returning ANOTHER test's answer, which is
the quietest possible breakage. The output diff was the only thing that caught it, because the
exit code was still 0 on two of the three affected assertions' siblings.

### Verification

```
verify-selftest-sweep.py --self-test  -> SELF-TEST OK (5 cases, 50 checkers)
full sweep                           -> 232.43 s (was 362 s)
verify-ipc-parity.py --self-test     -> rc 0, self-test: OK, output unchanged
verify-ipc-parity.py (memoised)      -> rc 1, 3 FAILURES -> reverted
```

### Ledger: 150 defined, 150 closed, 0 open.

## §11MA — O-M86: — the ipc-parity self-test is 2.6x faster, and the fix was a loop inversion, not a cache (2026-10-23)

Landed in `bbe13b549`, `dca30ea98`.

**O-M86 · gates — `verify-ipc-parity.py` spent 227 s re-scanning the same 692 UI files once per command; indexing the tree once takes it to 88 s** — resolved in §11MA.

### 1. The measurement that named the culprit, and the reading of it that was wrong

Round 46 left this checker at 220.8 s and a note that the cost was "the NUMBER of `search`
calls", which was right, plus an abandoned plan to fix it by memoising on `(id(files), cmd)`,
which was wrong for the reason §11LA records. Re-profiling the whole self-test:

```
1,258,878  re.Pattern.search      173.2 s of 289.5 s
    669    wrapper_reach          129.6 s
  9,496    _strip_comments / _mask_imports   71.3 s
```

`wrapper_reach` was called **once per command** and walked **every** runtime file per call.
80 gaps x 692 files x ~20 wrappers per command is the whole story.

### 2. Four changes, measured one at a time

Each was timed on its own so the contribution is attributable rather than assumed:

| Change | `wrapper_reach` | `shell_blind_findings` |
|---|---|---|
| (start) | 14.91 s | 19.37 s |
| Hoist the `imports_api_tree` test ABOVE the wrapper loop | 14.91 s | 19.37 s |
| Cache the per-file shell proof (`proves_shell_here`) | 11.79 s | 17.49 s |
| `_reach_index`: one pass over the tree, reused per command | 8.37 s | 13.51 s |
| Invert the inner loop: identifiers once, not a search per wrapper | 6.48 s | 13.23 s |
| Memoise `_strip_comments`/`_mask_imports` and the identifier set | — | — |
| **Whole self-test** | **227.2 s -> 88.0 s** | `rc 0`, output unchanged |

The first row is the interesting one: **the hoist changed nothing.** The rule read
`if not imports_api_tree: continue` and it sat under `pat.search(text)`, which looks like a
pure ordering mistake — but 260 of the 692 files DO import the API tree, so the filter was
never the bottleneck. A plausible diagnosis, a correct-looking fix, and zero effect. It was
kept because it is still the right order, but it is not what the 2.6x came from.

The win came from the last two rows: not making the repeated work faster, but **not repeating
it**. `_reach_index` computes the per-file facts once (`imports_api_tree`, bucket, which
command each wrapper belongs to, which file defines it) and every command reads it as a dict
lookup; `_wrappers_named_in` then replaces "does this file name wrapper w?" x |wrappers| with
one identifier scan plus set membership.

### 3. Why the caches here are not the round-46 cache

Round 46's `(id(files), cmd)` cache returned another test's answer. Every cache added this
round is keyed on a **value**: the file text, or `frozenset` of identifiers derived from it.
Identical text strips identically and has the same identifiers *by construction*, so a hit is
correct rather than lucky. The one `id()`-keyed structure that remains — `_REACH_INDEX_CACHE` —
is keyed on `(id(files), len(files))` and documented with its own limit: it survives the
address-reuse case that broke round 46 only because the length is part of the key, and it
would still be wrong for a caller that mutated its `files` list in place. Nothing in this
file does.

That is a weaker guarantee than the value-keyed caches, and it is recorded as such rather
than presented as safe.

### 4. The gate was proven still able to fail, twice

A green run after a caching change proves nothing on its own — caching is exactly the class of
change that converts a detector into a vacuous pass. So the checker was deliberately broken
twice and both were expected to go red:

```
break the import test        -> rc 1, 1 FAILURE
  "ui named a same-named method with no import is NOT a wrapper reference (C17)"
break the identifier set      -> rc 1, 6 FAILURES
  "... real tree: ... it still reports at least one [n=0 names=[]]"
```

The second is the important one: the real-tree leg dropped to `n=0` and SAID SO. A gate that
had gone vacuously green would have reported success.

### Verification

```
verify-ipc-parity.py --self-test  -> rc 0, "self-test: OK", 27 cases + 70 guards, 192 assertions
                                    88.0 s (was 227.2 s), output byte-identical
planted bad import test           -> rc 1 (1 failure)
planted empty identifier set      -> rc 1 (6 failures, real-tree leg n=0)
check-debt-ledger.py              -> OK, 151 entries, 107 sections
```

### Ledger: 151 defined, 151 closed, 0 open.

## §11NA — O-M87: — ipc parity halved again, then a toolchain bump turned the whole matrix red and cleared (2026-10-23)

Landed in `bbe13b549`..`332757bb1` (19 commits).

**O-M87 · gates — `verify-ipc-parity.py` was the sweep's ceiling at 227 s; a loop inversion plus value-keyed caches take it to 88 s, and the round's real work was the 31 clippy errors the bump then exposed** — resolved in §11NA.

### 1. The 2.6x, and the diagnosis that looked right and did nothing

Round 47 (§11MA) left this checker at 220.8 s with a note that the cost was "the NUMBER of
`search` calls". Re-profiling named the site: `wrapper_reach` was called once per command and
walked all 692 runtime files per call -- 669 calls, 129 s of a 289 s `--self-test`.

The first fix was the import test hoisted above the wrapper loop. It changed **nothing**
(14.91 s -> 14.91 s), and the reason is worth recording: `if not imports_api_tree: continue`
sat under `pat.search(text)`, which reads like a pure ordering mistake, but 260 of the 692
files DO import the API tree, so the filter was never the bottleneck. A plausible diagnosis and
a correct-looking fix with zero effect.

What worked was not repeating the work rather than doing it faster:

```
_wrapper_reach per command     14.91 s -> 8.37 s   (_reach_index: one pass, dict lookups after)
identifier scan per wrapper     8.37 s -> 6.48 s   (find the file's identifiers once, not per wrapper)
strip/mask + ident memoised     88.0 s total       (lru_cache keyed on the TEXT, not id())
```

`verify-ipc-parity.py --self-test`: **227.2 s -> 88.0 s**, rc 0, output byte-identical.
`check.sh` step 09 now reports 29 s.

### 2. Why these caches are not round 46's cache

Round 46's `(id(files), cmd)` memo returned another test's answer and broke three cases. Every
cache added here is keyed on a **value**: the file text, or the identifier frozenset derived from
it. Identical text strips identically by construction, so a hit is correct rather than lucky.

The gate was then deliberately broken twice to prove it can still fail:

```
break the import test   -> rc 1, 1 FAILURE  (ui named a same-named method with no import...)
break the identifier set -> rc 1, 6 FAILURES (real-tree leg n=0 names=[], and it SAID so)
```

### 3. The clippy 1.98 bump, and the 31 errors it exposed

The workspace had not been graded under `-D warnings` for this toolchain. Clearing it took
`--keep-going` to see the whole surface at once rather than one crate per run:

| Crate | Errors | Shapes |
|---|---|---|
| kasirmu-logging | 2 | private intra-doc link; doc comment split by blank lines |
| kasirmu-media | 2 | `chunks_exact` -> `as_chunks` |
| platform-core | 1 | collapsible_if |
| kasirmu-core | 17 | doc links, collapsible_if, type_complexity, needless_borrow, bool->int |
| platform-sync | 24 | 14 needless_borrow, 3 collapsible_if, doc gap, `push_str` |
| kasirmu-api | 8 | 6 collapsible_if, 2 test-only rewrites |
| kasirmu-hal | 1 | byte-char slice -> byte string |
| kasirmu-bridge | 7 | type_complexity, too_many_arguments, needless_borrow |
| kasirmu-cloud | 3 | type_complexity, collapsible_if, `assert_eq!` with a bool |
| local-api | 1 | manual `is_multiple_of` |
| mobile-tauri / desktop-tauri | 4 | 3 collapsible_if, 1 dead field |

**Zero crate-level `#![allow]`.** Two item-level allows exist and both are argued in place:
`PushOutcome`'s large variant (boxing is a public API change to a re-exported wire type) and
desktop `test_scratch` (a pure lifetime guard whose Drop deletes the scratch root -- deleting
the field would delete the directory while in use). `too_many_arguments` in the bridge was fixed
by a real `TopologyRevisionGraph` params struct, not an allow.

### 4. Turning the whole matrix green found five gates that were lying or broken

Each of these was RED before, and each is a different failure mode:

- **`check.sh` step 27** -- `kasirmu-test-support` was a workspace member no Dockerfile primed.
  Real gap: a new member that CI would never cache.
- **step 31 `verify-no-hardcoded-money-format.py`** -- the self-test compared the printed root
  with `str(tree)` case-sensitively, and Windows returned the path in a different letter case
  than `tempfile` built. Correct refusal, red gate. Fixed to compare case-insensitively, then
  proven still able to fail (breaking the guard reddens 2 cases).
- **step 21 `verify-exhaustive-deps.py`** -- **the clean case was unrepresentable.** ESLint 9
  prints its summary ONLY when there is something to report, so a zero-finding tree emitted no
  bytes and the checker's "no summary = untrusted" rule failed every perfectly clean run. The
  fix distinguishes "nothing to report" (rc 0, no output) from "reported nothing" (non-zero rc,
  no output), and two new self-test cases pin both.
- **step 08 scoped-authorization** -- `print_kasbon_settlement_slip_scoped` had a session gate
  and no permission check on a slip carrying customer name, phone and receivable balances. Not a
  false positive: it is a real BRIDGE-7 instance, now marked and named as the first to fix.
- **`every_registered_route_is_documented`** -- `d83614830` registered three topology routes and
  the OpenAPI spec was never updated. Documented, with bearerAuth, and the security-coverage walk
  re-run green.

### 5. What is still red, and why it is not code

```
step 34 test workspace   PG test enabled but the resource is unreachable
                          (no PostgreSQL on this machine; CI supplies a real one)
step 36 junit receipt    grades step 34's report, so it inherits that failure
step 108 selftest sweep  verify-shell-syntax.py needs `sh` on PATH; git-bash supplies it,
                          a bare pwsh child does not -- 50/50 pass under git-bash PATH
```

### Verification

```
cargo clippy --workspace --all-targets -- -D warnings   -> 0 errors
verify-ipc-parity.py --self-test                        -> rc 0, 88.0 s (was 227.2 s)
verify-exhaustive-deps.py --self-test                    -> 6 cases, rc 0
verify-no-hardcoded-money-format.py --self-test          -> 3 CAUGHT, rc 0
verify-scoped-authorization.sh --strict                  -> 379 scanned, 0 UNREASONED
verify-dockerfile-workspace.py                           -> 44 members in both images
check-debt-ledger.py                                     -> 152 entries, 108 sections
verify-selftest-sweep.py (git-bash PATH)                 -> 50/50 OK
nextest workspace (pg-tests off)                         -> 3771 passed, 1 failed (openapi)
kasirmu-cloud after the spec fix                         -> 406 passed, 0 failed
kasirmu-bridge 1542 . local-api 26 . shells 900 passed
```

### Ledger: 152 defined, 152 closed, 0 open.

## §11OA — O-M88: — ipc parity down to 54 s in a third pass, and three environment questions answered with evidence (2026-10-23)

Landed in `79a2875f1`, `f18ed49ff`, `51611e0b4`, `63f1f638a`.

**O-M88 · gates — `verify-ipc-parity.py` was the sweep's ceiling at 227 s; a third pass takes it to 54.6 s, and the round's real work was closing three environment questions that had been open for several rounds** — resolved in §11OA.

### 1. The third pass: 88.0 s -> 54.6 s

Re-profiling after §11MA showed `re.Pattern.search` still at 66 s of 114 s. The caller was
`proves_shell_here`, at 42 s: it ran EVERY wrapper pattern over the text of every candidate file,
once per file, to answer "does this file call a command this shell registers?".

Two changes, both the same inversion that worked for reach:

```
narrow to wrappers whose command is REGISTERED   (most wrappers cannot prove anything)
reject by identifier membership before searching (one scan, not one scan per name)
```

**88.0 s -> 54.6 s**, rc 0, output byte-identical; `check.sh` step 09 reports 9 s (it was 29 s
last round and 221 s two rounds ago). Cumulative: **227.2 s -> 54.6 s**, a 4.2x, in three passes.

The precise pattern still decides, so a bare-name collision is still not a call -- the C17
distinction the leg exists to keep. Proven still able to fail: emptying the identifier set
reddens 3 cases including the real-tree one at `n=0`.

Also checked, and NOT changed: the `proof_cache` is keyed on the path only, while `masked` is an
argument, so a cross-CALL leak was possible in principle. Tested on the real tree with a
smaller registered set: 11 findings become 8, and a repeat run reproduces exactly -- the cache
is rebuilt per call, so it cannot leak between calls. Recorded because the key LOOKS wrong and
a future reader will ask.

### 2. PostgreSQL: three ways tried, all blocked by privilege not configuration

Step 34 needs `kasirmu-api`'s `pg-tests` feature, which panics by design when no server answers.
CI supplies one; a workstation must. Every local route was attempted and each failed for an
environmental reason:

| Attempt | Result |
|---|---|
| `Start-Service com.docker.service` | stays Stopped; `docker ps` cannot open the engine pipe |
| `choco install postgresql17` | not an administrator (measured `IsInRole(Administrator)=False`); failed on a NuGet lock |
| EDB portable zip, `initdb`, `pg_ctl` | initdb succeeds; start fails `could not create shared memory segment: error code 1314` |
| same with `shared_buffers = 16MB` | identical failure at 22 MB -- it is the `Global\\` namespace, not the size |

1314 is `ERROR_PRIVILEGE_NOT_HELD`: Windows requires `SeCreateGlobalPrivilege` for the named
shared-memory segment, which an unprivileged account does not hold. This is a property of the
OS, not a missing setting.

**Recorded in `docs/operations/agent-gates.md` rather than worked around.** The tempting fix --
letting step 34 skip when no server answers -- is exactly the failure mode
`verify-pg-tests-ran.py` exists to catch: a PG test that quietly does not run is
indistinguishable from one that passed. To verify the rest of the workspace, run nextest with
the feature off; measured that way 3771 passed and the only failure was a real OpenAPI drift
defect, since fixed.

### 3. `sh` on PATH: a gate that only worked when its parent exported the right PATH

Step 108's sweep launches `verify-shell-syntax.py` as a direct child of Python, which does not
have Git's `bin` on PATH. `shutil.which("sh")` returned None, the old code fell back to the
bare name, and `subprocess` raised `[WinError 2]`. The same command passed when run through
bash, which is why only the sweep saw it.

Fixed in the CHECKER (`79a2875f1`): PATH first, then the known Git-for-Windows locations, then
the bare name. The last fallback is kept deliberately -- on a host with no POSIX shell the
gate must fail loudly at spawn, not parse nothing and report clean. Verified by breaking BOTH
discovery paths: `rc 2`, `could not run sh`. Self-test 7/7 from a bare PowerShell.

### 4. BRIDGE-7: filed as a ruling request, with the one command that actually discloses

Eleven `_scoped` functions in `hardware.rs` take a session and name no permission. They were
already marked `ungated-ok`, and the AR/AP registration test records the precedent but says
"Raising the floor records what landed; it does not approve it" -- so the shape was recorded, never
ruled.

Writing it up found the part that matters: `print_kasbon_settlement_slip_scoped` prints
customer name, phone and three receivable balances. Any authenticated operator can reprint
another customer's receivable. That is disclosure, and it is the one of the eleven where "the
operator is at the till" is not an answer. The command landed the same day, so it has no
dependants -- the cheapest moment to decide.

Filed as `docs/decisions/2026-10-23-bridge7-hardware-permission-gap.md` with three options priced
(gate all eleven / gate only the Kasbon slip / leave and say so) and a recommendation. **No code
changed**: the gate stays green at 379 scanned / 0 unreasoned, and nothing was laundered as safe.

### 5. UI verified green independently

Delegated: typecheck 0 errors (41 s), lint 0 errors 0 warnings (77 s), vitest **828 files /
13,127 passed** (223 s), tree clean before and after. Matches the recorded baseline exactly.

### Verification

```
verify-ipc-parity.py --self-test   -> rc 0, 54.6 s (was 227.2 s two rounds ago), output identical
verify-ipc-parity.py (real tree)   -> IPC parity: OK
verify-shell-syntax.py --self-test -> 7/7 from a bare PowerShell child
check.sh steps 09-33               -> PASS (step 09 in 9 s)
check.sh step 34                   -> FAIL, expected: no PostgreSQL, see agent-gates.md
ui typecheck / lint / test         -> 0 / 0 / 13,127 passed
check-debt-ledger.py               -> 153 entries, 109 sections
```

### Ledger: 153 defined, 153 closed, 0 open.

## §11PA — O-M89: — a gate that printed its own census instead of checking it, and the diagnostic that found its own successor (2026-10-23)

Landed in `1d6a952e5`, `f5e0061a0`.

**O-M89 · gates — `verify-architecture-boundaries.py` printed its population but never refused an empty one, and had no self-test at all; both are now true** — resolved in §11PA.

### 1. The comment described a guard that did not exist

`cargo_findings` carried this, at line 321:

```
# The Cargo half of the population: crates the graph names, and the
# dependency edges actually followed between them. An empty graph and a graph
# with no violation produce the same "0 blocking" without this.
scope["crates"] += len(packages)
```

That is a correct statement of a hazard, followed by code that only COUNTS. The
accumulator is not the guard it describes. `population_clause`'s docstring went further and
made the omission deliberate-sounding: "Printing the population is what makes that visible
without this tool taking an exit code away from a mode (fixtures) that legitimately has
nothing to find."

So the file said: a zero census is dangerous, and we surface it by printing a number. A
number on a line whose exit code says PASS is read by nobody. Measured: `--metadata-file`
with `{"packages": []}` printed "0 tracked, 0 blocking" over "0 crate(s), 0 dependency
edge(s)" and exited **0**.

### 2. What that is worth, measured rather than claimed

The honest finding is that **the empty graph is not reachable through the real-run path
today**. Attempting it: a root with no `Cargo.toml` fails first ("cargo metadata failed
(101) ... this checker does not substitute a cached one", exit 2); a root with one crate
and no `ui/src` fails earlier still. The floor added here is therefore **defence in
depth against a future change** -- a cached-metadata fallback, an offline mode, a partial
root -- not the repair of a live hole. Written that way in the code, because the
alternative (calling it a fix) would be a false account of what was wrong.

It fires correctly when the graph is genuinely too small: a 2-crate fixture gives

```
error: the Cargo graph names only 2 crate(s); a real tree has at least 5.
A gate that walked nothing must not report clean -- this is the empty-graph shape,
not a passing scan
```

The floor is set at 5 crates / 10 edges against a measured 41 / 603, so it cannot trip on
growth or pruning. It is a ZERO-detector, not a number to maintain.

### 3. The gate had no self-test, so nothing pinned the floor either

Of the 34 scripts without `--self-test`, two are wired into `check.sh` as enforcing
gates: this one and `check-query-plans.py`. This one already accepted `--root` and
`--metadata-file`, i.e. it was built to be testable and simply was not tested.

Seven cases added, every one asserting a VERDICT rather than a number, because a
self-test that only checked the arithmetic could pass while `main()` ignored the result --
the shape this file keeps producing. Anchoring mattered: the first draft asserted merely
"some violation came back", and the planted-break run produced ONE failure instead of two,
because the edge branch still fired. Rewritten to match the crate clause by name, the same
break now reddens both.

### 4. The diagnostic added last round found this round's omission

`verify-selftests-wired.py` failed the sweep immediately after the self-test landed:

```
FAILED verify-selftests-wired.py: rc=2 SELF-TEST WRONG: live tree has 1 uncalled
self-test(s): verify-architecture-boundaries.py
```

That is `3a28d7811`'s change working on its first real test. The sweep used to return
only `tail[-1]` -- the count line -- so this message would have been reported as
"39 green = 31 CAUGHT + 8 CLEAN; 1 red" with the sentence naming the file discarded. The
wiring is in `f5e0061a0`: `check.sh` step 24 and the gate's `runners` list.

### Verification

```
verify-architecture-boundaries.py --strict      -> rc 0, 41 crates / 603 edges
verify-architecture-boundaries.py --self-test   -> SELF-TEST OK (7 cases), rc 0
  planted: floor disabled                       -> rc 2, 2 FAILURES (both assertions)
  a 2-crate fixture                             -> rc 2, names the crate count
verify-selftests-wired.py --self-test           -> rc 0 (was rc 2 naming the new test)
verify-selftest-sweep.py                        -> 51/51 OK (was 50)
check.sh steps 23-34                            -> PASS, incl. the new step 24
check-font-claims.mjs                           -> 16/16, rc 0 (count still 13)
nextest --workspace (pg-tests off)              -> 10,517 passed, 0 failed, 92 skipped
ui typecheck / lint / vitest                    -> 0 / 0 / 13,127 passed
```

### Ledger: 155 defined, 155 closed, 0 open.

## §11QA — O-M90: — a correction: check-query-plans.py was already falsified, and I had said it was not (2026-10-23)

**O-M90 · gates — the previous round listed `check-query-plans.py` as an unproven gate; it has had a permanent falsification since it was written, and running it proves that** — resolved in §11QA.

### What I claimed, and what is true

§11PA's closing agenda said:

> `check-query-plans.py` is the last executing gate with no self-test ... It probes 27
> production queries ... and it has the same property as a checker that was falsified: it has
> never been shown to catch anything.

**That was wrong, and it was wrong about the file's own header.** Line 33 of
`check-query-plans.py` says, in the section titled WHY THE ASSERTION IS BELIEVABLE:

```
`forcing_a_scan_fails_the_probe` is part of the suite. It takes the daily revenue
report's SQL, strips every WHERE predicate (the shape that scans) and REQUIRES the
same detector the gate uses to report the table. With --check this script re-runs
that falsification first: a probe that cannot fail is worthless, and that exact
mistake has been made three times already in this project.
```

And `--check` enforces it: the falsification runs FIRST and a failure returns 2 with
"FAIL: the probe cannot fail ... a green result from the plan gate would be
worthless" (lines 346-356). The very first line of output is `falsification gate /
ok: a forced scan is detected`.

### How the error happened, because the mechanism matters more than the fact

I categorized the file by grepping for `--self-test` and finding none. The project has
a `--self-test"` convention for `verify-*.py` checkers, so a file without the flag looked
unproven. But the falsification here is not a flag -- it is a TEST IN THE RUST SUITE that
the gate runs as a prerequisite, which is a stronger design than a Python self-test: it
exercises the real detector against a real SQLite plan rather than a fabricated string.

**The lesson is the same one this ledger keeps recording in other costumes: I graded a
file by an absence of a STRING rather than by running it.** A grep for a flag is not an
inspection of a gate.

### The proof, run rather than asserted

To confirm the falsification is not decorative, the detector was made deaf --
`scanned_large_tables` stubbed to return an empty `Vec` at the top of the function -- and
the falsification test was run on its own:

```
test query_plan_probe::forcing_a_scan_fails_the_probe ... FAILED
panicked at query_plan_probe.rs:1104:5
test result: FAILED. 0 passed; 1 failed
```

It reddens immediately. The stub was then reverted with `git checkout --` and the file
verified byte-identical to HEAD; `check-query-plans.py --check` is green again at 27
probed queries.

### Why this falsification is better than most of the ones in this ledger

Reading it closely, `forcing_a_scan_fails_the_probe` already does the three things the
rest of this journal keeps having to retrofit:

1. **A baseline assertion first** -- the UNMUTATED query must be clean (line 1076), so a
   failure cannot be a pre-existing defect dressed up as a caught mutation.
2. **The mutation is asserted to have landed** -- the strips must actually have removed
   predicates, because "on a query with no `WHERE` the mutation would be a no-op and
   this proof would be as vacuous as the assertions it is meant to defend" (line 1061).
3. **The real detector, not a stand-in** -- the same `scanned_large_tables` the gate uses,
   against a real `EXPLAIN QUERY PLAN` on a seeded table.

That is precisely the "a predicate vacuously true over an empty set is indistinguishable
from a passing gate" defence, applied at the point of writing rather than after three
rounds. It should be the template for the checkers that still lack it.

### Verification

```
check-query-plans.py --check        -> rc 0, 27 queries, falsification green
  detector made deaf                -> forcing_a_scan_fails_the_probe FAILED (1104)
  reverted with git checkout --     -> file identical to HEAD, gate green again
```

### Ledger: 156 defined, 156 closed, 0 open.

## §11RA — O-M91: — two of my own verdicts were wrong, and a gate that rewrote the tree while claiming to verify it (2026-10-23)

Landed in `b0e7d28a6`, `5c9af7c43`, `574d5cf91`, `c573150cd`.

**O-M91 · gates — `check.sh` ran the FTL dedupe validator in APPLY mode, so a "verify" step rewrote .ftl files and could never fail, and three checkers held proofs no shell runner executed** — resolved in §11RA.

### 1. A validation step that mutated the tree and always passed

check.sh:784 ran `python3 scripts/dedupe-ftl.py` with no flag. The script sets
`write = not args.dry_run` (dedupe-ftl.py:159) and returns `1 if args.dry_run else 0` (:181).
So the step:

- **rewrote the .ftl files in place** during a matrix run called "validation", and
- **exited 0 no matter how many files it changed**, so it could not gate anything.

The script's own docstring documents `--dry-run` as the form callers should use, and both
the pre-commit hook (.githooks/pre-commit:149) and CI (dev-ci.yml:799) do pass it. Only
check.sh -- the one local matrix -- did not.

Fixed to `--dry-run` (`b0e7d28a6`). This is the sharper cousin of the vacuous-gate
pattern this journal keeps recording: not a gate that checks nothing, but a gate that
CHANGES THE THING IT CHECKS and then reports success.

### 2. Two of my own verdicts, corrected

**(a) check-query-plans.py.** Last round's agenda called it "the last executing gate with
no self-test ... never been shown to catch anything". Wrong, and wrong about its own
header. `forcing_a_scan_fails_the_probe` (`query_plan_probe.rs:1064`) strips every WHERE
clause, asserts the strips landed (`removed >= 2`), asserts the unmutated baseline is
clean, and requires the SAME detector the gate uses to name the scanned table. `--check`
runs it FIRST and exits 2 if it fails.

Proven by making the detector deaf (`scanned_large_tables` stubbed to an empty Vec):
the falsification test FAILED at :1104 immediately. Reverted with `git checkout --`.

The mechanism of my error is worth keeping: **I classified a file by grepping for
`--self-test` and finding nothing, rather than by running it.** This project's flag
convention is not the same thing as its proof convention.

**(b) The architecture-boundary self-test covered the rule but not its call.** Last
round I added `population_floor_violation()` and seven cases pinning it. A planted
`if False` in `main` -- the guard computed and then ignored -- left the self-test
**7/7 green**. The cases exercised a pure function nobody had proven was called, which
is precisely the "guard written, never called" shape the floor was added to prevent,
reproduced inside its own test.

Fixed by extracting `should_enforce_floor()` and asserting the CALL (`c573150cd`):
the same planted break now reddens a case.

### 3. Three proofs that existed and nothing ran

A delegated audit of every enforcing gate in `check.sh` surfaced three checkers whose
self-tests were real and unexecuted. Verified individually rather than taken on report:

| Checker | Proof | Ran before? | Now |
|---|---|---|---|
| `scan-unwrap-panic.py` | 18 cases incl. a real temp fixture | No shell/CI runner | `check.sh:452` |
| `generate-pg-migration.py` | 3 fail-closed gate self-tests | No | `check.sh:1153` |
| docs-auditor `check-cite-lines.py` | 8 cases | No | auditor loop (5c9af7c43) |

**The audit's own method had a hole, and that is the more useful finding.** It reported
all three as "UNPROVEN: no self-test". For `scan-unwrap-panic.py` that is too strong:
`verify-selftests-wired.py` already counted it as wired, because that checker greps for
"<name>.py --self-test" anywhere in its runner text. Stashing the edits and re-running
confirmed `52 of 73 ... every one is invoked` BEFORE the change -- no gap reported.

And the wired checker has a scope hole of its own: its `SCRIPT_DIR` is `scripts/`, so
every checker under `.agents/skills/docs-auditor/scripts/` is outside it. Its "52 of 73"
never covered the eight docs checkers the auditor loop runs.

A commit-message discrepancy was also created and then recorded rather than hidden:
`b0e7d28a6` swept two unrelated steps in from a parallel worker's edit to the same
file. Amending is forbidden on this branch, so the recovery was a new record
(`574d5cf91`) naming the mismatch -- which is the sanctioned form, not a workaround.

### Verification

```
bash -n scripts/check.sh                      -> rc 0
check-gate-runners.py                         -> every declared runner resolves, rc 0
sh scripts/check-auditor-selftests.sh         -> 8 checkers green, rc 0 (was 7)
  scan-unwrap-panic.py --self-test            -> 18 cases, rc 0
  generate-pg-migration.py --self-test        -> 3 gate self-tests, rc 0
  check-cite-lines.py --self-test             -> 8 cases, rc 0
  dedupe-ftl.py --dry-run                     -> no duplicates, rc 0
verify-architecture-boundaries.py --self-test -> 7 cases, rc 0; planted uncalled guard reddens
  detector made deaf                          -> forcing_a_scan_fails_the_probe FAILED, then reverted
verify-selftests-wired.py                     -> 52 of 73, every one invoked, rc 0
```

### Ledger: 157 defined, 157 closed, 0 open.

## §11SA — O-M92: — the audit was wrong three times, and the real gap was that live detectors were unpinned (2026-10-23)

Landed in `3f0099acd`, `f2f767ef6`.

**O-M92 · gates — a delegated audit named 17 unproven gates and its top three were all false; the genuine finding was that two live detectors had no case pinning them** — resolved in §11SA.

### 1. The audit, and why I did not simply act on it

A delegated audit of every enforcing `check.sh` step classified 17 gates UNPROVEN and
ranked them by blast radius. Its top three were `ipc parity`, `skill-drift-guard` and
`no-raw-params`. Each was checked individually rather than taken on report:

| # | Audit said | Measured |
|---|---|---|
| 1 | ipc parity: self-test never invoked | **False.** `dev-ci.yml:1616` runs it as a blocking step; the audit grepped check.sh, .githooks, run-pre-push and gates.json but NOT .github/workflows |
| 2 | skill-drift-guard: no proof mechanism | **False.** 10 bats files, **40 tests green**; neutering `FINDINGS[paths]+=` at `detect.sh:413` makes `dead-check-regression.bats` fail at line 79 |
| 3 | no-raw-params: no self-test, no floor | **Half true.** No self-test, yes -- but the DETECTOR IS ALIVE: a planted unscoped `store_id: String` command produced `VIOLATION` and `FAIL: 1` |

**Three out of three wrong, all in the same direction: the audit looked for a marker
(a `--self-test` flag) and treated its absence as the absence of proof.** That is the same
mistake I made about `check-query-plans.py` last round, reproduced by an agent I briefed to
avoid it. A grep is evidence ABOUT a file, not evidence FROM it.

### 2. What was actually wrong: the detectors were alive and unpinned

For `no-raw-params` and `i18n lint`, the audit's SHAPE was right even though its
premise was not: both decide by matching exact literals that a rename or a reword
would silently empty.

**`verify-no-raw-params.sh`** greps `'store_id: String\|user_id: String'` across 84 files
(15 hits today, all paired). `test-no-raw-params.sh` writes a probe command into the real
command directory and asserts both directions -- it FIRES on an unscoped parameter and
stays QUIET on one with a `_scoped` twin. Making the grep match nothing (the
`done < <(true)` break) reddens case 1 with `rc=0, want 1` and explains that the gate is
deaf "in the direction that matters most".

**`lint-i18n.sh`** decides two of three categories by grepping vitest output for
`[i18n]` and `Attempt to override an existing message`. vitest exits 0 when it merely WARNS,
so a reword leaves the grep empty and the gate prints "no issues detected". The script
fails on a non-zero vitest exit, so it catches a CRASH -- but not a silent reword.
`test-lint-i18n.sh` EXTRACTS the two patterns out of the gate (a restated literal would
drift from the thing it polices), plants both real warnings, and adds a clean-run
control so a too-broad pattern cannot pass. A drifted pattern reddens exactly one case.

### 3. The test caught its own author twice

Both new tests failed on first run, correctly:

- `test-lint-i18n.sh`'s first extraction used a character class that stopped at the
  "]"-looking part of `\\[i18n\\]`, producing a truncated pattern. The test REFUSED to pass
  on a pattern it could not extract, which is the behaviour the case exists to have.
- The first planted break on `detect.sh` hit `FINDINGS[paths]+=` inside a COMMENT
  (the file documents the historical bug there) and the bats suite stayed green. The
  real write is at :413; only that one reddens the test. A break that lands in a comment
  is indistinguishable, from the exit code, from a break that lands in code.

### Verification

```
bash .agents/.../run-tests.sh              -> 40 bats tests green (skill-drift-guard)
  detect.sh:413 neutered                   -> dead-check-regression.bats FAILS at line 79
  probe deleted, file restored             -> suite green again
test-no-raw-params.sh                      -> 2 cases ok; deaf detector -> FAIL (rc=0, want 1)
test-lint-i18n.sh                          -> 5 cases ok; drifted pattern -> FAIL (1 case)
check.sh steps 07 and 79-88                -> PASS, incl. both new steps
verify-gate-completeness.py                -> every check.sh step named, rc 0
check-font-claims.mjs                      -> 16/16, rc 0
```

### Ledger: 158 defined, 158 closed, 0 open.

## §11TA — O-M93: — two census floors, and the red gate that was hiding behind another one (2026-10-23)

Landed in `79d40df4e`, `a7d57c977`, `bc8e3d164`.

**O-M93 · gates — `doc parity` printed "OK: 0 page pairs" on a moved directory and `check-audit-stamps.py` printed seven zeroes over an empty census, while a THIRD gate was already red behind them** — resolved in §11TA.

### 1. Doc parity: a set difference over empty sets

`website/scripts/check-doc-parity.py` answers one question -- does every page in `en/` have a
twin in `id/` -- by subtracting two sets. Empty sets subtract to empty. Measured by
pointing `DOCS` at a non-existent directory:

```
OK: 0 page pairs in parity.
MAIN RETURNED: 0
```

The gate's gates.json note records a negative control run when it was wired on
2026-10-19: a probe page under `en/` with no `id/` twin made it exit 1. That proves the
SUBTRACTION works. It never asked what happens when both sides are empty, which is the
only other way to get a green.

Fixed with a census floor (`census_problem`, five pages per locale against a measured 20).
Six self-test cases, every one asserting a verdict rather than a count. Disabling the
floor reddens five of them.

### 2. Audit stamps: a denominator that was printed and never checked

A stronger case than the audit claimed. `check-audit-stamps.py` does NOT merely print its
census -- it prints it clearly, `docs with a stamp and/or footer : 892` -- and then
never asks whether that number is plausible. Its loop contains the trap:

```
if not stamps and not footers:      # line 236
    continue
```

so a reworded house stamp, or a changed date format, makes every file `continue`
and leaves seven zeroes. Measured by emptying both `_stamp_dates` and `_footer_dates`:
the checker printed its report and **exited 0**.

A 50-doc floor (against 897 measured) now refuses that with a message naming the two
regexes to check.

### 3. The gate that was red the whole time, behind the one I was looking at

With audit stamps fixed, `check.sh` step 138 went green -- and step 141, `cite lines`,
failed. It had been failing before this round too: verified by stashing this round's
changes and re-running, `CITE_EXIT=1` either way.

Sixteen citations name a `file.rs:NNN` that has drifted. Sample: `runbook.md:1379` cites
`apps/desktop-tauri/src/state.rs:236` for `AppState::new`, which is at `:246`.
The checker was right every time; nothing had re-run it against the docs after the
source moved.

**The lesson is not that the checker was broken.** It is that a matrix which stops at
its first red step reports exactly one problem, and I had been reading "step N FAIL" as
"one problem left". Three gates were red in this range; I saw them one at a time
because each run stopped at the first.

### Verification

```
check-doc-parity.py (real)          -> OK: 20 page pairs, rc 0
  DOCS pointed at a missing path    -> FAIL + rc 1 (was OK + rc 0)
  --self-test                       -> 6 cases; floor disabled -> 5 assertions red
check-audit-stamps.py (real)        -> rc 1 -> rc 0 after the five footers; 897 docs, NO footer: 0
  both detectors emptied            -> REFUSED + rc 1 (was seven zeroes + rc 0)
check-auditor-selftests.sh          -> 8 checkers green, rc 0
check-dead-refs / check-orphans     -> rc 0, rc 0
check.sh step 138 (audit stamps)    -> PASS (8 s), was FAIL
check.sh step 141 (cite lines)      -> FAIL, pre-existing, 16 stale citations
```

### Ledger: 159 defined, 159 closed, 0 open.

### §11TA addendum — the sixteen citations, and why the checker's own answer was wrong six times

Landed in `b0b630444`.

The `cite lines` gate was red with 17 stale citations. A delegated repair resolved 16 of
them and, in **six cases, rejected the line number the checker itself suggested**:

| Site | Checker said | Actually correct | Why the checker was wrong |
|---|---|---|---|
| `routes/products.rs` | 398 | 464 | 398 is doc-comment prose; the claimed CALLER is at 464 |
| `logging/lib.rs` | 343 | 424 | 343 is `init_with_file`; the doc names `init_json_with_file` |
| `20260813_init.pg.sql` | 3887 | 3912-3916 | 3887 is an exempt-tables COMMENT; the array is at 3912 |
| `mobile state.rs` | 503 | 499 | 503 is a migration comment, not `.app_data_dir()` |
| `db/staff.rs` | 452 | 480-490 | 452 is a `format!` argument, not the denial TEXT quoted |
| `desktop state.rs` | 246 | 246 (judgement) | correct, but a doc comment; `pub fn new` is at 263 |

The checker matches any bare word from the doc line within a window. It is a good
DETECTOR and a poor ORACLE, and the difference matters: **pasting its suggestion would
have produced sixteen citations that pass the gate and point at the wrong line** -- the
exact class of defect the gate exists to catch, laundered through the gate itself.

Two things it could never have flagged, found by reading instead:

- `data-residency-and-retention.md:73` carried two more stale sub-ranges on the SAME line
  (`:553-556` -> `:651-655`, `:562-565` -> `:660-663`), both verified against the
  marker INSERT/DELETE and both length-preserving.
- `runbook.md:458` quoted the call as `env_usize(` when the code is
  `env_usize_via(&lookup, ` -- a prose error beside a correct citation.

The seventeenth, `ARCHITECTURE.md:576`, needed TWO numbers changed together: the checker
named only `mobile/state.rs:163` -> `:194`, while the sibling on the same line
(`desktop/state.rs:244`) had also drifted to `:260` and was not reported. Verified at
source (`grep -n 'impl AppState'` on both files) rather than trusted.

```
check-cite-lines.py   -> 17 DRIFTED -> 0; OK: 189 graded citations, rc 0
check.sh steps 138-146 -> PASS (audit stamps 8 s, cite lines 1 s, doc parity + self-test)
check-dead-refs / check-orphans / check-audit-stamps / check-adr-status -> all rc 0
check-auditor-selftests.sh -> rc 0
```

### Ledger: 159 defined, 159 closed, 0 open (unchanged -- this is the same entry).

## §11UA — O-M94: — a gate that enforced a convention over one directory, and the proof nobody ran in the other two (2026-10-23)

Landed in `c60ac3454`, `10c3d0dd3`.

**O-M94 · gates — `verify-selftests-wired.py` reported "every one is invoked" while 17 checkers sat outside its scope; widening it found a self-test no runner had ever run** — resolved in §11UA.

### 1. The scope was one directory, and the file already knew that pattern

`SCRIPT_DIR = ROOT / "scripts"`. Its own comment records having been burned by a narrow scope once before:

> The scope was verify-only at first and that was too narrow: check-chokepoints.py
> declares a --self-test that no runner invokes, and the gate reported every self-test
> as wired. A gate whose scope is narrower than the convention it enforces cannot see
> half the rot it exists to catch.

It fixed the PREFIX dimension (verify-* -> verify-* and check-*) and left the DIRECTORY dimension alone.
Measured 2026-10-23: `scripts/` held 66 checkers with a self-test, `.agents/skills/docs-auditor/scripts/`
held 8, `website/scripts/` held 2. **Seventeen files the gate could not see, while it printed
"52 of 73 ... every one is invoked"**.

### 2. Widening it immediately produced six false findings and one real one

The first widened run named seven uncalled checkers. Six were WRONG -- they are wired, through
`scripts/check-auditor-selftests.sh`, which was not in the `RUNNERS` list:

```
for t in check-env-docs check-ci-claims ... ; do
  python3 ".agents/skills/docs-auditor/scripts/$t.py" --self-test
done
```

A shell LOOP is invisible to a detector that looks for "<name>.py --self-test": it sees only the
literal `$t.py`. So the fix had two halves:

1. add `check-auditor-selftests.sh` to `RUNNERS` (it is a runner), and
2. expand the loop into eight explicit calls, so the names are greppable by a human and by any
   tool. Adding a checker now means adding a line that names it, instead of editing a
   semicolon-separated string where a typo silently drops a case.

**The seventh finding was real.** `website/scripts/check-links.mjs` declares a 19-assertion
self-test (:143, `if (process.argv.includes('--self-test'))`). CI runs `npm run check:links` =
`node scripts/check-links.mjs` **without the flag**, at `dev-ci.yml:240` and `website.yml:147`.
The gate ran; its proof never did. The file's own header says "a checker that cannot be shown to
fail is worthless".

Its gate had no roster row at all, which is why nothing noticed: `verify-gate-completeness.py`
iterates the gates PRESENT in `gates.json`, so a gate missing from it can never be reported as
required-but-unenforced. A row now exists for the self-test.

### 3. A collision that would have hidden one of them

`check-gate-runners.py` exists in BOTH `scripts/` and `.agents/skills/docs-auditor/scripts/`, and
they are DIFFERENT programs (one cross-checks gates.json; the other fails a required gate no runner
can reach). The gate used BASENAMES, which works by accident when there is one directory.
`checkers()` now returns ROOT-relative PATHS, and `called()` keeps matching on the basename only
because that is what the runner line yields.

### 4. Verified by breaking it

Deleting one of the eight explicit calls makes the widened gate report that exact file, with its
path. Before this round the same deletion was invisible.

And a mistake worth recording: to undo the test I used `git checkout --`, which reverted the file
to HEAD and **threw away the expansion I had just written**. Caught by grepping for the explicit
calls (0 found, loop still present) rather than assuming the restore worked, and the edit was
re-applied. `git checkout` is not a safe "undo" for an uncommitted edit -- it discards it.

### Verification

```
verify-selftests-wired.py            -> 52 of 73 -> **62 of 90**, rc 0
  one explicit call deleted           -> rc 1, names the file and its path
check-auditor-selftests.sh           -> 8 SELF-TEST OK (was a loop the auditor could not read)
check-links.mjs --self-test          -> 19/19 assertions, rc 0 (now a check.sh step)
verify-gate-completeness.py          -> every check.sh step named, rc 0; self-test 21 cases
check.sh steps 116-128               -> PASS, incl. 'self-tests wired'
check-font-claims.mjs                -> 16/16, rc 0 (required-no-ci count still 13)
```

### Ledger: 160 defined, 160 closed, 0 open.

## §11VA — O-M95: — of four unproven checkers, three were already guarded and one was not (2026-10-23)

Landed in `ba9c3707f`, `34989a490`.

**O-M95 · gates — `check-orphans.py` announced "Exit: 0 (clean)" over zero files, while `check-debt-ledger.py` and `verify-fluent-dynamic-families.py` turned out to already fail closed** — resolved in §11VA.

### 1. The candidate list, and why three of them were not gaps

14 checkers referenced by `check.sh` declare no `--self-test`. Seven were already known to have
another proof (a Rust falsification test, an inline `detector_still_sees_a_call()`, or a census
floor added in earlier rounds). The remaining four were checked by CONSTRUCTING their failure
mode, not by grepping for a keyword:

| Checker | What was tried | Result |
|---|---|---|
| `check-debt-ledger.py` | emptied both detectors (`defined`, `heads`) | **rc 1**, 12 FAIL — it cross-checks the ledger against `git log`, so one side empty is caught by the other |
| `verify-fluent-dynamic-families.py` | pointed it at an empty root | **rc 1**, 16 gap families — an empty corpus makes every family a gap, it fails closed |
| `check-orphans.py` | ran it from an empty directory | **rc 0**, "scanning 0 markdown files ... Exit: 0 (clean)" — **a real gap** |
| `check-server-origins.mjs` | drifted `MAIN_SERVER_ORIGIN` | **rc 1**, 8 findings — alive, but nothing pinned it |

Three of the four had no defect. That ratio is the point: the candidate list came from an
ABSENCE OF A STRING, and absence of a flag is not absence of a guard — the same error that made a
delegated audit wrong three times in round 51.

### 2. `check-orphans.py` — the one that was wrong

It walks `os.getcwd()`, so running it from the wrong directory is an ordinary mistake. All three
of its checks are "count the hits over the corpus", so an empty corpus yields `0, 0, 0` and the
run announces `Exit: 0 (clean)`. Measured from an empty directory:

```
scanning 0 markdown files
  A. Unversioned / orphan wrapper labels   0 finding(s)
  B. Heading-structure orphans             0 finding(s)
  C. Stale version headers                 0 finding(s)
Exit: 0 (clean)
```

A census floor now refuses that with rc 2, exempting `--file` (one named file is a deliberate
narrow mode). Its self-test drives all three checks over shapes they must catch, plus a clean
input that must stay quiet — because a floor alone would pass with every detector dead.

Neutering `check_b` reddens the self-test at case "check B can fire".

### 3. `check-server-origins.mjs` — alive, unpinned

Drifting `MAIN_SERVER_ORIGIN` to a foreign host produced 8 findings and rc 1, so the gate
genuinely decides. But its answer is a conjunction of ~12 `check()` calls, and an `admits()` that
returned `true` unconditionally would make every one of them vacuous while the gate still printed
its ok line. Six cases now pin the predicate in both directions — exact match, wildcard suffix, a
foreign origin refused, a LOOKALIKE suffix refused, loopback detected, loopback absent. They run
before any file is read, so they need no checkout.

Making `admits()` return `true` unconditionally reddens exactly the two refusal cases.

### Verification

```
check-orphans.py               -> rc 0 on the tree; rc 2 from an empty directory (was rc 0)
  --self-test                  -> 4 cases; check_b neutered -> 'check B can fire' FAILS, rc 2
check-server-origins.mjs       -> rc 0; MAIN drifted -> 8 findings, rc 1 (reverted)
  --self-test                  -> 6 cases; admits() always-true -> 2 refusal cases FAIL, rc 2
check-auditor-selftests.sh     -> 9 SELF-TEST OK (was 8)
verify-selftests-wired.py      -> 62 of 90 -> **64 of 90**, every one invoked
verify-gate-completeness.py    -> every check.sh step named, rc 0
check-font-claims.mjs          -> 16/16, rc 0
check.sh steps 136-146         -> PASS
```

### Ledger: 161 defined, 161 closed, 0 open.

## §11WA — O-M96: — four more candidates, zero gaps, and the method written down so the next reader stops re-deriving it (2026-10-23)

Landed in `b07ec4f60`.

**O-M96 · gates — the last four string-derived candidates were all already guarded; the round's product is the decision procedure, not a fix** — resolved in §11WA.

### 1. The four, each checked by constructing its failure mode

| Checker | What was tried | Verdict |
|---|---|---|
| `check-unified-routes.mjs` | an empty Caddyfile | **rc 2**, and it has THREE census guards, each printing "the parser drifted" |
| `check-replay-fork.py` | — | has a companion test, `scripts/test-replay-fork.py`, wired at `check.sh:561` |
| `check-ui.mjs` | — | an AGGREGATOR (runs lint/tsc/vitest); it has no detector of its own, so it has nothing to prove |
| `check-font-claims.mjs` | read its 16 rows | each is `if (!probe.ran) exit 2` then an exact-value assertion; an empty probe makes the assertion FALSE, so it fails |

**Zero real gaps.** Combined with round 54 (1 of 4), a candidate list derived from an absent
`--self-test` string has a hit rate near one in four, and most of what it names is guarded by a
mechanism the string-search cannot see.

### 2. Why the string search is structurally unable to be right

This tree uses at least four proof mechanisms:

1. a `--self-test` flag (the only one a grep for `--self-test` can find);
2. a COMPANION TEST (`test-replay-fork.py` beside `check-replay-fork.py`);
3. a proof the checker RUNS FIRST (`check-query-plans.py --check` runs the Rust falsification
   test `forcing_a_scan_fails_the_probe` before it grades anything);
4. an INLINE liveness guard (`check-scratch-leaks.py::detector_still_sees_a_call()`).

A grep answers "does this file contain the flag". The question that matters is "can this gate
be shown to fail". Those are different questions, and no amount of widening the grep closes
the gap between them.

### 3. What was written down

`docs/operations/how-to-tell-a-gate-can-fail.md` — the three-command procedure, the four guard
shapes, the measured hit rates per round, and a table of the eight checkers already checked and
cleared with the reason for each. The point is to stop the next round re-deriving it:
four rounds have now spent effort on this list and found two defects in total.

The one rule it ends on: **do not repair a gate because it lacks a flag; repair it because you
watched it pass something it should have failed.**

### 4. Two measurements taken for the next structural question

`check.sh` is now **141 steps**. The tail (step 137 to the end) measures **222 s**, and the
known heavy steps are go test (~469 s), the application shells (~359 s), the exhaustive-deps
ratchet (~78 s) and ftl orphans (~81 s). The matrix has only grown: five of the last five
commits touching check.sh ADDED a step, none removed one.

That is a real observation and NOT a change made this round: merging gates is a structural
decision that needs its own evidence (which steps overlap, which never fire independently), and
round 55 did not gather enough of it to justify touching a working matrix.

### Verification

```
check-unified-routes.mjs (empty Caddyfile)  -> rc 2, names the parser
check-replay-fork.py + test-replay-fork.py  -> wired at check.sh:561
check-font-claims.mjs                       -> 7 `process.exit(2)` ran-guards, 16 exact assertions
check-orphans.py / check-dead-refs.py       -> rc 0 on the new doc
matrix steps 137+                           -> 222 s
```

### Ledger: 162 defined, 162 closed, 0 open.

## §11XA — O-M97: — the matrix is not too big, it is badly shaped: 4 steps are 79% of it and half cost nothing (2026-10-23)

Landed in `6d8a763e2`, `009a2721c`, `d8226748c`.

**O-M97 · gates — "the matrix has 141 steps and only grows" was a recurring agenda note with no number behind it; the number says size is not the problem** — resolved in §11XA.

### 1. First, a real defect found by the measurement run itself

The first attempt to time the matrix died at step 01 with a UnicodeEncodeError traceback. The
cause was a **zero-byte stray file in the repo root whose name ended in U+F00A** (private-use
codepoint), created at 12:26 that day, untracked and empty. Two facts, and the second is the defect:

1. the file was garbage -- removed;

2. **the gate crashed on it instead of naming it.** `print(f"  - {f}")` raised on a cp1252
   stdout, so a REAL finding was lost behind a traceback.

Fixed by reconfiguring stdout/stderr once at the top of `main()` (`errors="backslashreplace");
per-line escaping cannot help because the failure is at the stream, not at the string -- tried
that first and the traceback was identical, which is what pointed at the right layer. Verified by
re-planting the file: it is now named and the gate exits 1.

### 2. The measurement

Steps 1-36 of `check.sh` (it stops at 37 on this machine, no PostgreSQL):

```
36 steps        total 538 s
  clippy workspace            286 s   53%
  exhaustive-deps ratchet      88 s   16%
  rustdoc                      50 s    9%
  no-raw-params falsification  27 s    5%
  the other 32 steps          187 s   17%

  18 of the 36 steps report 0 s
```

Split by what the step INVOKES, which is what decides whether it can be parallelised:

```
HEAVY   (cargo / npm / npx / go / docker)   8 steps   344 s
STATIC  (pure python / node checks)        28 steps   194 s
```

### 3. What that means, stated as a ceiling rather than a hope

**Merging the "X" and "X self-test" pairs saves ~0 s.** There are 46 such pairs and half the
steps already cost nothing; merging two zero-second steps is zero. The step COUNT is a cosmetic
number and was the wrong thing to watch for five rounds.

**Parallelising the static half has a ceiling of ~155 s** -- 194 s of independent subprocesses,
39 s if 5x. The other 344 s is cargo/npm work that does not parallelise against itself. That is
29% of the measured total, not the "half the matrix" the step count implies.

The pattern is already proven on this corpus: `verify-selftest-sweep.py` runs 50 checkers 8-wide
and went 362 s -> 232 s in round 46.

**No changes were made to `check.sh` this round.** The point was to replace a recurring
intuition with a number before touching a working matrix, and the number changed the answer.

### Verification

```
verify-root-policy.py            -> 6 self-test cases; clean tree rc 0
  stray U+F00A file re-planted   -> named, rc 1 (was: traceback, finding lost)
matrix steps 1-36 timings        -> measured, arithmetic re-checked (494 + 44 = 538)
check-dead-refs / check-orphans  -> rc 0 on the new doc
```

### Ledger: 163 defined, 163 closed, 0 open.

## §11YA — O-M98: — the cache was fine, the concurrency is capped at 1.9x, and a probe was writing broken shell into the tree it scans (2026-10-23)

Landed in `538f9472c`, `f3568fb68`, `855badf0a`.

**O-M98 · gates — two of this round's three findings reversed an earlier conclusion of mine, and only the measurements caught it** — resolved in §11YA.

### 1. A real hazard: the shell-syntax probe wrote into the tree it scans

`verify-shell-syntax.py --self-test` wrote its probe to `ROOT / "scripts" /
"_syntax_selftest_tmp.sh"` -- inside the directory the checker enumerates -- and at one point
writes an INTENTIONALLY BROKEN script (unterminated quote). Two consequences:

1. `check.sh` runs the plain checker and its self-test as ADJACENT STEPS. A concurrent run
   could read the half-written file and report a PARSE ERROR on a clean tree. **Ten trials did
   not reproduce it** -- recorded as LATENT, not demonstrated.

2. The scope differential a few lines ABOVE compares the git count with the no-git count. An
   untracked file present then makes them disagree and fails the self-test for a non-reason.
   **This one needs no concurrency at all**, and is the stronger of the two.

Moved the probe to `target/` (gitignored, so the git path never counted it anyway). Assertions
unchanged: 7/7 cases, real run green at 63 scripts, `scripts/` clean afterwards.

### 2. Concurrency: 1.9x, not the 5x I assumed last round

Eight static gates, measured:

```
serial 22,898 ms   ->   concurrent 12,073 ms     1.9x
```

Safe: 8/8 exit 0 across four batches, output identical, `git status --porcelain` hashed to the
same SHA-256 before and after, no ports, locks or shared caches.

**The ceiling is structural.** Two of the eight are 21 s of the 23 s (`verify-debt-markers.py`
11.2 s, `verify-shell-syntax.py` 10.1 s); the other six sum to 1.5 s. Eight-way parallel cannot
beat the two longest jobs. Last round's "~155 s saved" assumed UNIFORM cost, which this
measurement disproves: **the realistic figure on that slice is 60-100 s.**

### 3. I was wrong about sccache, and the experiment is what showed it

First reading: a 1.06 % hit rate plus `Non-cacheable reasons: incremental 1456` meant
`incremental = true` was defeating the cache. I wrote that into the timing doc.

Then two things falsified it:

```
full clippy with CARGO_INCREMENTAL=0   -> hits stayed 51, misses 4522 -> 4745   (still zero)
cargo clean -p X ; cargo check -p X    -> hits 52 -> 53, misses UNCHANGED        (cache works)
```

So the cache is healthy; the low RATE reflects a history of 4595 compiles across changing
RUSTFLAGS, profiles and crate subsets -- distinct keys, few repeats. `incremental` explains why
those compiles were not CACHED, not why later ones do not HIT: an uncacheable compile cannot
seed the cache.

The doc is corrected in place, with both readings recorded rather than the wrong one deleted.
That is the second time this round that a plausible mechanism survived inspection and died on
an experiment.

### Verification

```
verify-shell-syntax.py --self-test   -> 7/7; scripts/ has no probe afterwards
verify-shell-syntax.py (real)        -> 63 entry points parse, rc 0
8 static gates serial vs concurrent  -> 22.9 s vs 12.1 s, tree byte-identical
sccache after clean+check x2         -> hits 51 -> 52 -> 53, misses unchanged
sccache after clippy, incremental=0  -> hits unchanged at 51
```

### Ledger: 164 defined, 164 closed, 0 open.

