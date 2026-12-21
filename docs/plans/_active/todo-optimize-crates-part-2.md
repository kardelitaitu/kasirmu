## 8. Scale-review journal — round 3 (2026-09-25)

**This round runs the pass §7 left open:** the support crates, the 14 `modules/*` verticals and
`foundation`. Four audit agents read the production `.rs` files of their cluster (`*_tests.rs`
and `tests/` skipped unless a production bug was only visible there); I then re-read the cited
lines of every entry I ranked High and of the Medium entries that carry a claim a fix would be
built on. **No crate code has been changed.**

**Provenance legend, same as §7:** ✔ = I re-read the cited lines on this date and the code
matches the entry. ◦ = the entry carries the audit pass's line references; spot-check pending.
Round-3 agent ids (`3A-nn` … `3D-nn`) are kept alongside each journal id so a reviewer can trace
an entry back to the pass that produced it.

### The wiring calibration, stated before the list — it changes what these entries are worth

An audit of unwired code is an audit of intent, not of behaviour. Call-site checks run this
round:

| crate | wired? |
|---|---|
| `kasirmu-notification` | `run_scheduler_loop` **is** wired (`apps/desktop-tauri/src/lib.rs:400-403`); the event handlers are inert, feature-gated off (`lib.rs:12-19`) |
| `modules-currency` | **live** — the only `modules/*` crate referenced outside `modules/` (both shells) |
| `kasirmu-logging` | only `try_init()` is wired (both shells); the file writer, syslog and eventlog paths are unwired |
| `kasirmu-hal`, `-payment`, `-plugin`, `-lan`, `-cli`, `-local-api`, `qris-core`, `-crypto` | production crates, reachable |
| `kasirmu-reporting`, `kasirmu-media` | **no production caller** — own tests only |
| `modules/*` other than `currency` | **no non-test caller**; `InventoryStockHandler`, `ReportingService` and `ReportingRepository` have no subscriber outside their own tests |

So a defect in `kasirmu-reporting` is a defect in a library nobody calls *today*, and one in
`kasirmu-notification`'s scheduler is a defect that runs on every desktop till. Entries below say
which they are. Latent entries are still worth fixing — the four stub verticals instruct future
work to "move tables and queries into `repository.rs`", so this is the code that becomes the
runtime — but they should not outrank live ones when a phase is funded.

### High — likely to bite within months

**O-H23 · kasirmu-notification — the scheduled email report holds the process-wide DB mutex
across ten aggregate queries** — ✅ **PAID 2026-09-27, fixed in place (no separate commit)**
(re-verified at HEAD 2026-10-21: `email_scheduler.rs:70` "Scope 2a" / `:93` "Scope 2b", lock released
before render) — `crates/kasirmu-notification/src/email_scheduler.rs:71-81` ✔
(3C-01) · **LIVE**, wired at `apps/desktop-tauri/src/lib.rs:400-403` ✔
Scope 2 takes `db.lock().await` — the same `Arc<Mutex<Connection>>` every UI command, the sync
daemon and the image-push daemon share — and holds it across
`generate_filtered_report_email`, which runs ten sequential aggregates (`daily_revenue`,
`weekly_revenue`, `monthly_revenue`, `top_products`, `hourly_heatmap`, `category_breakdown`, two
alert lists, `category_popularity`, `category_forecast`) plus HTML and text rendering. Every
other DB consumer on the till stalls for that whole window, and the cost grows with sales
history. *Fix:* run the export on a dedicated connection, or snapshot the rows and drop the lock
before rendering; bound the export by date bucket regardless.

```rust
71      let (report, recipients) = {
72          let conn = db.lock().await;
...
78          let report = email_sender::generate_filtered_report_email(&store, &schedule, &name)
79              .map_err(|e| format!("Report gen: {e}"))?;
```

**O-H24 · kasirmu-payment — processor fallback advances on `Transient`, the double-charge
class** — ✅ **PAID 2026-09-27 in `8c592c58f`** (re-verified at HEAD 2026-10-21) —
`crates/kasirmu-payment/src/registry.rs:100-114` ✔ (3A-06)
`execute_with_fallback` falls through to the next processor on any non-`Terminal` error, and
`ErrorClass::Transient` is precisely the class where the request may have reached the gateway.
The crate states this itself, in `resilience.rs:293-298` ✔: *"a `Transient` error is precisely the
class where the request may have reached the gateway … Retrying it is not resilience; it is
double-billing with a retry's reputation."* A timeout after gateway #1 committed therefore
re-sends the money-moving operation to gateway #2, and the two share no idempotency key. Graded
Medium by the pass; **promoted here**, because the blast radius is money and the crate's own
design doc already rules the behaviour out. *Fix:* fall through only on `Terminal`/
`Unsupported`, or require a caller-supplied gateway key before a `Transient` fall-through.

```rust
104                Err(err) => {
105                    let class = err.classify();
106                    // On terminal decline or bad card, do not silently switch processor
107                    if class == ErrorClass::Terminal && !matches!(err, PaymentError::Unsupported(_))
```

**O-H25 · modules-reporting — daily report hard-codes USD, sums across currencies, and cannot
use an index** — ❌ **MOOT 2026-10-21.** The cited `modules/reporting/src/repository.rs` no
longer exists — the module's `src/` is now `{handlers,lib,lib_tests}.rs`, and `handlers.rs`
(31 lines) carries no `strftime`/`DATE(` call, no `SUM(total_minor)` and no currency
aggregation. The three named defects are not present at HEAD in any file: the module was
reimplemented rather than fixed. Closed as gone, not as repaired.
**✅ CLOSED 2026-10-22** — the closing verb this note already argued for but did not spell, added during
the round-17 census sweep so the High tier stops reading as non-empty.
`modules/reporting/src/repository.rs:31-54` ✔ (3D-05) · **latent**, zero
non-test callers
Three defects in one query. `strftime('%Y-%m-%d', created_at) = ?1` wraps the column in a
function, so any index on `created_at` is unusable and each report is a full scan growing with
history. `SUM(total_minor)` has no `GROUP BY currency`, so a multi-currency day adds IDR to USD.
The result is then stamped `Currency(*b"USD")` unconditionally — an IDR store's revenue is
labelled dollars. *Fix:* sargable half-open range (`created_at >= ?1 AND created_at < ?2`), group
by currency, and resolve the store's currency instead of hard-coding.

**Re-measured 11-10-26:** `modules/reporting/src/repository.rs` NO LONGER EXISTS — the module's `src/` is now `{handlers,lib,lib_tests}.rs`, and `handlers.rs` is 31 lines carrying no `strftime`/`DATE(` call, no `SUM(total_minor)` and no currency aggregation, so this finding's three named defects are not present at HEAD in any file. Read it as a dated reading of a module that has since been reimplemented; do not treat it as a live defect. 
```rust
33               FROM sales WHERE strftime('%Y-%m-%d', created_at) = ?1 AND status = 'completed'",
...
49                  currency: Currency(*b"USD"),
```

### Medium — likely to bite within years

**O-M40 · kasirmu-hal — `probe_all` walks the USB bus four times** —
`crates/kasirmu-hal/src/transport/usb.rs` ✔ **PAID 2026-10-22** (3A-01). Scanners cost two walks
(`CLASS_HID` + `CLASS_VENDOR_SPECIFIC`), scales a third `CLASS_HID` and printers a fourth, and each
walk opened every matching device to read three string descriptors — so the duplicate walks cost far
more than the enumeration itself. `probe_all` now performs ONE walk and partitions in memory.

**The class had to ride along with the record.** The fix is not the `Vec<UsbDeviceInfo>` this entry
suggested, because an interface can expose several settings and `UsbDeviceInfo` does not carry which
class matched — and the HID-versus-vendor-specific split is exactly what must stay exact. `walk_bus`
hands each match back as a `pub(crate) Classified { class, info }`, and the per-category
post-processing (the dedup loop, the re-classify/retain steps, the label fallbacks) was lifted
VERBATIM into `scanners_from`/`printers_from`/`scales_from`.

**The device lists are proved unchanged, not asserted.** `usb_tests.rs` carries a verbatim port of the
OLD three-walk implementation as an oracle, fed the same synthetic enumeration as the new partition and
compared on `(vid, pid, interface, label, category)` IN ORDER — plus an exhaustive sweep of every
VID/PID in all three tables against all three classes, and a fixture covering a dual-class scanner (the
dedup rule), a vendor-only scanner (merged after HID), and unknown devices (dropped).
`every_known_vid_pid_is_classified_identically_by_old_and_new_paths` is the exhaustive one.

**The honest limit:** the walk itself needs libusb and real hardware and is NOT unit-tested. What is
pinned is everything downstream of the enumeration.

**O-M41 · kasirmu-hal — one full bus enumeration per device connect** —
`crates/kasirmu-hal/src/transport/usb.rs` ✔ **PAID 2026-10-22** (3A-02), but NOT by the fix this entry
prescribed. `open_device` built a fresh `rusb::Context` per connect; it now uses a process-wide
`USB_CONTEXT: OnceLock<Context>` shared with the walk.

**A cache of `rusb::Device` handles was considered and rejected, and the reason is the interesting part.**
`DeviceList` owns and frees the list it returns, so any cache outliving a walk must re-derive each
`Device` from the raw pointer — i.e. it still pays a fresh `get_device_list` — while adding a real unplug
hazard: a stale handle turns a clean `NoDevice` into a confusing open failure. The cache buys nothing
and risks the one thing a reconnect path must get right. So nothing about a connection is retained:
`open_device` builds a fresh device list on every call, an unplugged device is simply absent
(`NotFound`), and a replug re-enumerates normally. A miss is a fresh enumeration by construction.

**O-M42 · kasirmu-hal — serial barcode read is one syscall per byte** —
`crates/kasirmu-hal/src/transport/barcode_reader.rs` ✔ **PAID 2026-10-22** (3A-03). A 13-character
barcode cost 13 blocking `read()` calls; both `serial_scanner::poll` and `bt_scanner::poll` now read
64-byte chunks through one shared `BarcodeReader`. The `Ok(n)` arm that looked dead was evidence the
multi-byte read had been intended and narrowed away.

**Bytes arriving AFTER the terminator are RETAINED, not discarded.** They belong to a later barcode, and
retaining them is what makes a barcode split across two reads neither lost nor duplicated. The module
header documents it, `barcode_split_across_two_reads_keeps_every_character` pins it, and
`barcode_split_at_every_offset_is_reassembled` sweeps every split point.

**A bug in the first cut was found by the test that was written to prove the fix.** An `Ok(0)` between
two bites of one code made the first cut hand back the partial prefix; the split test caught it, and the
rule is now: with nothing buffered a poll ends immediately, with a PARTIAL code buffered the partial is
kept and the loop returns to the deadline check — so a barcode split across a would-block still
reassembles. `a_zero_length_read_does_not_end_the_poll_while_a_code_is_pending` pins that.

Pinned end-to-end through the real driver `poll()` on BOTH scanners, including a test that asserts
`read()` count == 1 for a 13-character code. `MAX_BARCODE_LEN` now has one definition (still 1024, still
`bytes`); the driver modules `pub use` it, so `drivers::serial_scanner::MAX_BARCODE_LEN` and its BT twin
still resolve. One existing SOURCE-TEXT guard (`include_str!`, which demanded three literal definitions)
was amended to name the two surviving definitions, with the reason recorded in its doc — the bytes-unit
rule it enforces is unchanged.

`cargo test -p kasirmu-hal --lib` = **428 passed, 0 failed** (up from 361; 67 new tests).

**O-M43 · kasirmu-hal — the Android JNI `VM` mutex is held across blocking connect and read** —
`crates/kasirmu-hal/src/transport/bt_android.rs` ✔ **PAID 2026-10-22 in `fa92db2ab`, UNEXERCISED.** (3A-05).
The guard was taken for `attach_current_thread` *and* the whole closure, which includes
`BtRfcommStream::connect` (multi-second) and `read` (blocks until data) — so one read stalled every
Bluetooth operation in the process.

**The prescribed fix — "lock only long enough to clone the `JavaVM`" — is not possible as written.**
`jni::JavaVM` is **not `Clone`** on 0.21 (the file's own comment said so). What the crate does offer is
`get_java_vm_pointer() -> *mut sys::JavaVM` and `unsafe JavaVM::from_raw(ptr)`, and `JavaVM` is
`#[repr(transparent)]` over that pointer with no `Drop`. So the fix copies the RAW POINTER out under the
lock, releases it, and re-wraps outside — the conversion `Clone` would have given, expressed as `unsafe`.

**And it needed an invariant change to be sound, which is the part worth keeping.** `set_java_vm` used to
be "last writer wins" (`*guard = Some(vm)`). That would DROP the stored `JavaVM` on a second call and leave
every in-flight caller attaching on a **dangling pointer**. It is now SET-ONCE: the first VM wins, later
calls are ignored and their value dropped outside the lock. Only one call site exists (inside `JNI_OnLoad`,
which ART calls once per library load), so this tightens what was already true in practice — but the
pointer could not cross a lock without it.

`vm_pointer()` is a three-statement function whose only job is lock → read pointer → unlock, so "no blocking
call under the mutex" is checkable by eye rather than asserted in a comment. The only `VM.lock()` sites in
the file are now inside `vm_pointer` and `set_java_vm`. The attach guard still outlives `f`, and the error
mapping is unchanged.

**⚠️ NOTHING EXECUTED THE ANDROID PATH.** `cargo check -p kasirmu-hal --target aarch64-linux-android` fails
BEFORE `kasirmu-hal` is built — `zstd-sys` (via `kasirmu-core`) cannot find `aarch64-linux-android-clang` or
`string.h`, i.e. no NDK sysroot on this host. A grep of that run for `Compiling kasirmu-hal` / `Compiling
jni` / `error[E` returns zero matches. So the file was never type-checked by a target build and no test ran
it. What IS verified: `cargo check -p kasirmu-hal --all-targets` exit 0, `cargo test -p kasirmu-hal --lib`
**428 passed** (unchanged — host cfg excludes this module), `rustfmt --check` clean.

**A false green was available and deliberately not taken:** a host test calling `vm_pointer()` and asserting
the no-VM error would pass while exercising none of the code of interest. The final authority on this file
is an Android build or a review of the two-lock-site claim.
**O-M44 · kasirmu-hal — `discover_all()` per configured USB printer at startup** —
`crates/kasirmu-hal/src/bootstrap.rs:299-302` ✔ **PAID 2026-10-22 in `647a8614f`** (3A-07).
N printers means N complete bus enumerations, each returning the same list, of which only element 0 is kept.
Fixed: hoisted one `discover_all()` above the loop, converting it to an iterator consumed across configured USB printers.

**O-M45 · kasirmu-payment — backoff has no jitter and `max_retries` is uncapped** —
`crates/kasirmu-payment/src/resilience.rs:337-341` ◦ (3A-11) · **PAID 2026-10-22.** Every terminal in a
fleet retried on the same beat, and `1 << (attempt - 1)` with a `u32` config overflow-panics in debug
past 64. Fixed in `resilience.rs`: **full-jitter** backoff (the source draws uniformly from
`[0, initial * 2^(n-1)]` and the draw is clamped to `max_backoff_ms` on the way out) plus
`MAX_RETRIES = 8` clamped at BOTH boundaries — `ResilientProcessorConfig::new` and the new
`retry_budget()` read by the retry loop, because the field is public and a struct literal bypasses the
constructor. `JitterFn` is injectable (`with_jitter`) so tests assert exact sleeps under
`start_paused` instead of tolerating a range.

**A defect I wrote into the first draft, and how the test that should have caught it did not.**
The draft capped the WINDOW before drawing (`min(max, initial * 2^n)` passed to the source) and the
test asserted `bounds == vec![100, 200, 300]` calling that "the window must double per attempt and stop
at max_backoff_ms". 300 is exactly what BOTH theories predict at attempt 3 — `min(400, 300)` and a
frozen window — so the assertion passed under the broken and the correct code alike, and the doubling
was in fact dead past the first cap. Caught in review, not by the suite. The replacement,
`jitter_window_grows_past_the_cap_while_the_sleep_is_capped`, hands the source `|b| b` so the bounds
vector exposes which side the cap is on: correct reads `[100, 200, 400]`, the broken draft reads
`[100, 200, 300]`. It was proven to fail on the re-injected bug before being kept. **The lesson is the
one this journal keeps relearning:** a test that names a property is not a test that pins it, and a
vector where both hypotheses agree distinguishes nothing.

**The shift and the multiply are two traps, not one.** `:1172` says "roughly attempt 58, not 64" — true
of `initial * 2^n` (100 * 2^57 fits `u64`, 100 * 2^58 does not), but `1u64 << 64` traps on its own at
attempt 65 regardless of the multiply. `MAX_RETRIES` keeps `attempt <= 8`, and both sites also
`saturating_mul`/`.min(63)` so the panic is unreachable twice over rather than once.

**O-M46 · kasirmu-local-api — the audit sink writes through the handlers' DB mutex, one**
**unbounded task per event** — `crates/kasirmu-local-api/src/lib.rs` (3B-01). Every mutating request
queued an extra blocking `INSERT` behind the single connection the handlers use, and each `record`
spawned a task that cloned the event and only `warn!`s on failure. *Fix:* dedicated connection or a
bounded channel with one writer; count failures rather than log them.

**⚠️ RESOLVED 2026-10-22 in `3a6a5e829` — see §11BB. It was OPEN and HANGING at HEAD.** Commit `401ddd3da`
("perf(local-api): resolve O-M46 with dedicated audit connection and bounded queue") implemented BOTH
halves — the dedicated connection AND a bounded channel with back-pressure — and its own two tests hang:

- `tests::a_full_channel_blocks_and_still_loses_nothing`
- `tests::audit_writes_do_not_hold_the_handlers_connection`

Measured at `4ef5f14a7`: `cargo test -p kasirmu-local-api --lib` runs 26 tests, reports "has been
running for over 60 seconds" for both, then aborts with `error: test failed` and NO `test result:` line.
With exactly those two skipped, the same suite is **24 passed, 0 failed in 3.12 s**. So the two tests
are the whole problem and everything else in the crate is green.

**The root cause, isolated by the lane that wrote it:** when the writer exits the channel is `Closed`,
and the FULL-path `await_room` spawned `drain_parked_then_send`, which does `tx.send(msg).await` on a
CLOSED channel. Tokio parks a sender once the queue is empty and the receiver is gone, so that send
never resolves; the task waits forever and runtime shutdown then blocks waiting for it. The second test
hangs for the same reason once its own assertion panics and leaves the parked task behind.

**The design conclusion, which is the useful part and cost the most to learn:** `AuditSink::record` is a
SYNCHRONOUS trait method, so "wait for capacity" has **no legitimate expression**. Blocking the caller
stalls a tokio worker; spawning defers to a task nobody awaits; parking in a static leaks. The lane
measured this directly — a gated-writer probe showed `record` had already returned and the queue had
never even filled, because awaiting is enough to let the writer drain. That is the argument, not a guess.

**What a second attempt should take: the dedicated-connection half ONLY.**
`StoreAuditSink::open(path, store_id)` with WAL + `busy_timeout(5s)` + `foreign_keys` is what makes a
second writer safe and is the piece that removes the contention the entry is actually about. Keep the
counted failure (`AtomicU64`, first failure at ERROR then every 100th) and a `flush` bounded by a
timeout so tests wait for durability instead of sleeping. Leave the queue out. Also: do NOT log via a
per-event `tokio::spawn` "for ordering" — `log_audit` reads the previous row's hash, so N concurrent
writers race the chain; serialise through the sink's own `Mutex<Connection>`.

**A trap for whoever writes the tests:** any "N events -> N rows" assertion must budget for
`kasirmu_core::db::audit::check_audit_rate_limit`, a PROCESS-WIDE 1000/min sliding budget that returns
`Ok` WITHOUT writing. A burst above it loses rows by design and looks exactly like sink loss — that
produced the misleading 480-vs-500 counts during this work. `reset_audit_rate_limit_for_test` is
`pub(crate)` in `kasirmu-core` and unreachable from this crate.

Fix or revert `401ddd3da` before anything else: **a suite that hangs is worse than a suite that fails**,
because CI reports a timeout with no test name rather than a red test with one.

```rust
533          tokio::spawn(async move {
...
566              let conn = store.lock().await;
567              if let Err(e) = kasirmu_core::Store::new(&conn).log_audit(&entry) {
568                  tracing::warn!(error = %e, "local API audit write failed");
```

**O-M47 · kasirmu-plugin — `validate_sql` compiles ~16 regexes per statement** —
`crates/kasirmu-plugin/src/db.rs` ✔ **PAID 2026-10-22** (3B-03). `contains_word` built a `format!`
pattern and called `Regex::new` on every invocation, and `validate_sql` invokes it once per
`BLOCKED_KEYWORDS` entry plus PRAGMA plus the two ALTER/TABLE checks — ~16 compilations per plugin
`exec`/`query`, while the ten table patterns a few lines away were already `OnceLock`-cached.

**Option A (cache), not option B (byte-scan), and the reason is that this is a security check.** A
`KeywordRegexes` cache in a `OnceLock` holds one compiled regex per blocked keyword plus PRAGMA, ALTER
and TABLE. The patterns are byte-for-byte the ones the old code built inline, so the matches — and
therefore which statements are rejected — cannot change. The faster-looking option B (`drop the regexes,
word-scan on bytes, drop `to_uppercase()`) rewrites the matching semantics, and `\b` is not trivially a
byte comparison: `_` is a word character, digits and letters are one run, and the regex is `(?i)` whose
Unicode case folding is not the same as `to_uppercase()`. For a change whose only upside is going from
"16 compiles" to "zero compiles" — and where the matching itself was never the cost — rewriting the
rule buys nothing and risks the one thing the function exists to do.

**An unknown keyword panics rather than compiling fresh or reporting absent.** A fresh compile would
quietly restore the per-call cost this cache removes; reporting absent is the fail-OPEN direction the
function's own PLG-B note forbids. So a keyword added to `validate_sql` without being added to
`build_keyword_regexes` fails loudly in the first test that exercises it.

**Two tests pin what a cache keyed on keyword TEXT could most easily lose.**
`cached_keyword_regexes_preserve_word_boundary_semantics` asserts both directions: a blocked keyword
appearing only as a SUBSTRING of a longer identifier stays allowed (`test_pragma_notes`, `test_tableau`,
`test_attached_items`) — a false positive there rejects legitimate plugin SQL with no workaround — while
the bare word is still caught in each surrounding form. `keyword_regex_cache_compiles_and_matches_every_
keyword` is the sibling of `sql_validation_regexes_compile`: a pattern typo or a keyword missed by
`build_keyword_regexes` fails there instead of at the first plugin call in a live process.

`cargo test -p kasirmu-plugin --lib` = **226 passed, 0 failed** (224 before, plus the two above).

**O-M48 · kasirmu-plugin — plugin `query` is unbounded and clones each column name per cell** —
`crates/kasirmu-plugin/src/db.rs` ✔ **PAID 2026-10-22** (3B-04). `query` materialised the whole result
set into `Vec<Value>` and then serialised it to a `String`, so peak memory was ~2x the encoded result,
with no ceiling at all — the only plugin budget in the workspace without a number (the Lua VM has 10
MiB, a script file 1 MiB, a package entry 16 MiB).

**The ceiling, and why that number.** `pub const MAX_QUERY_ROWS: usize = 10_000`, tied to the Lua VM cap
the result actually COMPETES against: the JSON string crosses into the plugin as a Lua string, which the
VM allocates and counts against its 10 MiB. A realistic plugin row encodes to a few hundred bytes, so
10 000 rows is a few MiB — inside that budget with room for the script's own tables, and far past any
legitimate hook, which runs inside a checkout rather than producing a report.

**Excess rows are an ERROR, not a truncation.**
`PluginError::PermissionDenied` carrying the number and the remedy ("add a LIMIT … narrow the WHERE
clause, or page through the data"). Reusing `PermissionDenied` keeps the public error enum unchanged. The
reason truncation was rejected: a discount or tax hook fed a silently-truncated result computes wrong
money and cannot detect it, so the fail-closed direction is the only defensible one at a sandbox
boundary.

**The cap is enforced by COUNTING ROWS AS THEY ARE READ, not by rewriting the SQL.** This matters more
than it looks: `validate_sql` rejects quoted identifiers (PLG-11) and comment-stripping already runs
before extraction, so a rewrite that appends `LIMIT n` would have to survive a trailing semicolon, an
existing LIMIT, and a trailing comment — and getting that wrong in a sandbox is a bypass. The read loop
cannot be defeated that way because no text is appended at all. The check fires on the first EXCESS row
(the 10 001st, before `seen` is incremented), so nothing beyond the cap is ever retained.

`validate_sql` is deliberately UNCHANGED — same keyword set, no new rejection. A plugin `LIMIT 999999`
is not rejected by the validator because the read-loop cap already makes it unreachable, and a second
check that could disagree with the first is worse than one check that cannot.

**The names half: one allocation per distinct name per query, not per cell.** `column_names` is collected
once and an `owned_keys` buffer holds one single-entry map per distinct name; every row clones from that
buffer. A 1,000 x 10 result went from 10 000 name allocations to 10. Output is byte-identical, pinned by
tests over `SELECT *` with NULL/INTEGER/REAL/BLOB(hex, base64)/TEXT, expression columns, aliased columns,
duplicate labels (which still collapse to one key) and the empty result.

A latent abort was removed with it: `row.get_unwrap(i)` became a propagating `row.get(..)`. That unwrap
sat on a path a PLUGIN can drive, so a column-type surprise would have aborted the host process rather
than failing one query.

**Boundary pinned at cap-1, cap and cap+1** — `query_cap_returns_every_row_one_below_the_ceiling`,
`query_cap_allows_exactly_the_ceiling`, `query_cap_rejects_one_row_above_the_ceiling`, plus
`query_cap_counts_engine_rows_not_the_plugins_limit_clause` (`LIMIT 999999` over cap+5 still errors) and
two output-identity tests. The cap is inclusive, so the `LIMIT` the error recommends does not itself trip
it. `cargo test -p kasirmu-plugin --lib` = **233 passed, 0 failed**.

**O-M49 · kasirmu-cli — `kasirpkg` import probes existence per row, per table** —
`crates/kasirmu-cli/src/commands/kasirpkg.rs` ✔ **PAID 2026-10-22** (3B-05). All four arms had the same
shape — `SELECT` probe then a write, 2 recompiled statements per row. Categories, products, customers and
users are now ONE prepared `INSERT … ON CONFLICT … DO UPDATE` per row; a full all-types row went from
**8 statements to 4**. The `Value` deep clone is gone (`for val in payload.X` moves instead of cloning),
and one `Utc::now()` is hoisted for the whole import.

**The conflict targets were verified empirically, and the DDL text lies.** A literal `ON CONFLICT(sku)`
looks right from the migration source and FAILS at prepare time: migration
`20260831_per_tenant_unique_rebuild.sql` rebuilt `products` and `users` without their inline `UNIQUE`,
replacing both with `(tenant_id, …)` composite indexes. The lane established the real constraints with a
throwaway `PRAGMA index_list`/`index_info` probe against `migrations::fresh_db()` rather than trusting the
SQL it was reading — which is the difference between a change that works and one that takes five tests
down with it.

**Re-import UPDATES; it does not skip**, and that was established from the control flow (the INSERT arm
ran only when the probe said absent) then PROVEN by falsification: swapping products to `DO NOTHING` fails
`kasirpkg_reimport_updates_a_stale_local_row` at exactly the products assertion. Each old UPDATE arm's
column list was carried verbatim, including the pre-existing asymmetry where the UPDATE never touched
`pin_hash`/`is_active` — so a re-import has never deactivated a live user, and adding those columns to
`DO UPDATE` breaks `kasirpkg_reimport_preserves_what_the_old_update_arm_never_touched`.

**Two deliberate non-changes, both correct:** the **sales** probe SURVIVES because the write path is
`Store::create_sale_in_tx`, which owns the 22-column INSERT *and* the line-items loop behind a money
validator — an `ON CONFLICT` there would duplicate private core SQL or silently drop lines, and the
semantics are SKIP rather than update. Only the per-row recompile was removed. **sales, customers and
users** keep two column lists for the INSERT and UPDATE paths for the same reason the old code did.

**A gap the lane found in its own work:** the first version of the idempotence tests did NOT catch
`updated_at` being dropped from a `DO UPDATE` list, because the assertion was too narrow. Widened to
assert every updated column, then re-falsified to confirm it now fails.

**No statement-count test exists, and that is stated rather than faked:** rusqlite exposes no
per-statement counter without a `sqlite3_trace_v2` hook the crate does not enable, so the 8→4 numbers are
a measurement, not an assertion.

`cargo test -p kasirmu-cli --lib` = **152 passed, 0 failed**; 5 tests added.

**O-M50 · kasirmu-cli — export deep-clones the payload and `.ok()`s a failure into an empty**
**array** — `crates/kasirmu-cli/src/commands/kasirpkg.rs` ✔ **PAID 2026-10-22** (3B-06).

All SIX export arms ended in
`serde_json::to_value(&rows).ok().and_then(|v| v.as_array().cloned()).unwrap_or_default()`, which has
TWO silent failure modes that both report success: an `Err` becomes an empty `Vec`, and an `Ok(non-array)`
does too. The package was still written, exit was 0, and stderr printed `exported to <path> (N bytes)` —
a store whose rows could not be serialised was indistinguishable from a store with zero rows. The deep
clone is the same expression: `.as_array().cloned()` copied the whole JSON array out of the `Value`.

**The trigger is real, not scaffolded.** `foundation::Currency` hand-writes `Serialize` and returns
`"invalid currency bytes"` when its `[u8;3]` is not UTF-8 (`foundation/src/money.rs:134`). No ordinary DB
read path can produce it — every row mapper goes through `str::from_utf8`/`String` first — which is
precisely why nobody ever saw it: the arm's error contract was enforced by nothing and observed by
nothing.

**Propagate, not warn.** `export_arm<T>(rows, arm)` serialises by REFERENCE, propagates with
`.context("serializing {arm} for export")`, and rejects a non-array `Ok` naming the arm and the JSON kind
(a small `json_kind` helper, so a whole table is never dumped into the terminal). Propagation costs no
plumbing here because the crate's established style is `anyhow::Result` out of `run()` and `main`, so the
failure exits NON-ZERO with a message; warn-and-continue would have produced a silently PARTIAL package —
the same defect wearing a log line.

The serde round-trip stays on purpose: `KasirpkgPayload` holds `Vec<serde_json::Value>` and
`ArrayFromIter::from_iter` is only implemented for `Result<Value, E>`, which cannot express a propagating
serialisation failure. The clone was removed by passing `&[T]`, not by restructuring.

**The test proves the old expression was wrong, not just that the new one works:** it asserts the RETIRED
expression turns the same value into an EMPTY array, then that `export_arm` returns `Err` naming `products`
with serde's `currency` reason. Falsified by restoring the old body, which makes it fail with
"must abort the export, not empty the arm: []". A success-path test pins the JSON byte-identical to what
the retired expression produced. `cargo test -p kasirmu-cli --lib` = **155 passed, 0 failed**.

**O-M51 · kasirmu-lan — replay buffer clones its key on every hit and evicts by full scan** —
`crates/kasirmu-lan/src/replay.rs` ✔ **PAID 2026-10-22** (3B-07). Both halves. The key clone was
`queues.entry(key.clone())`; `ReplayKey` is an enum over `String`, so every push heap-allocated a key
string whether or not the queue already existed. Eviction was `min_by_key(|q| q.front().seq)` over every
queue, plus a `key.clone()` to name the victim.

**Eviction is INSERTION ORDER, and establishing that is what made the swap safe.** The old scan picked the
smallest still-buffered `seq`, and `seq` is `next_seq += 1` under the mutex with every queue FIFO — so the
smallest `seq` IS the globally oldest insertion. There are no timestamps anywhere in `replay.rs`. A
`VecDeque<(seq, key)>` in insertion order is therefore exactly equivalent: same victim for the same
sequence. In a replay buffer that equivalence is not a nicety — a different eviction order changes which
nonces are still remembered.

**The equivalence is proved by an ORACLE, not by argument.** `ScanOracle` reimplements the old full scan
verbatim, and over a 13,000-push adversarial script (bulk fills, per-peer cap flush, single-event
dribbles, re-fills, a second identity, multi-eviction bursts) the test asserts after EVERY push that the
next eviction victim — `(seq, key)`, compared as a pair — matches the scan's choice, plus population and
per-queue content equality at the end. The script deliberately makes seq order and queue iteration order
disagree, because that is the only thing that could differ.

**A single removal path, so index drift is impossible by construction.** `pop_front_event` and
`take_queue` are the ONLY two functions that remove an event, and both maintain `fifo`/`live`/`total`
together. The per-peer cap, the global eviction and `drain` all route through them. That matters because a
`drain` punches a hole the index must learn about, and a structure that is maintained at three call sites
is a structure that will eventually be maintained at two.

The key clone is gone without a `Borrow` hack: `contains_key` borrows, and the owned key is materialised
only on a MISS. A borrowed `ReplayKeyRef` for a two-variant enum over `String` needs `unsafe` or a repr
trick, and that was named and declined rather than contorted into.

**A bug the lane introduced and reverted, worth recording:** its first version enforced the per-peer cap
AFTER the append with `>`. Not equivalent — on the crossing push the queue's own drop pre-empted the
global eviction and let the total sit one over the cap. The original sequence (per-peer `>= cap` check
BEFORE the append, global cap after) was restored, and the equivalence test is what caught it.

**Two escalations I raised were WRONG, and the lane measured that rather than deferring.** A `0xffffffff`
abort I attributed to a spinning eviction loop was its own diagnostic `eprintln!` formatting an
8,192-event buffer into a multi-megabyte string inside an await-free tokio worker. And a `left: 0 right: 1`
I read as "nothing evicted" was its test counting the per-peer drop on the wrong side. The lesson is the
mirror of this journal's recurring one: **a symptom I have seen before is not a diagnosis** — I matched an
abort signature to the previous round's hang and was wrong about the cause both times I did it.

`cargo check -p kasirmu-lan --all-targets` = exit 0, zero warnings (`--all-targets` caught a `dead_code`
warning `--lib` did not — the same "test passed, check failed" trap from §11AY, and the helper was removed
rather than silenced). `cargo test -p kasirmu-lan --lib` = **89 passed, 0 failed** (84 before; 5 new),
all 6 pre-existing tests untouched. One flaky run failed `two_devices_alternating_addresses_do_not_cross_
deliver` on `os error 10013` binding a FIXED port from a pre-existing test — environmental, and it passed
on re-run.

**O-M52 · kasirmu-plugin — `read_entry` fallback is O(n²) with an allocation per entry** —
`crates/kasirmu-plugin/src/package.rs` ✔ **PAID 2026-10-22** (3B-09).

**The O(n²) was in the CALLER, not in `read_entry`, and finding that changed the fix.** One `read_entry`
call was always O(1) on an exact hit and O(n) on a miss. The quadratic came from
`extract_scripts_and_migrations`, which calls `read_entry` once per entry and — crucially — passes the
FILENAME (the last path component) while `entry_contents` is keyed by the FULL stored path. So every NESTED
script missed the exact branch and scanned. A filename index built during parse turns the whole extract
from O(n²) to O(n), and removes two `String` allocations per stored entry per call.

**The miss-reasons were enumerated before the index was trusted, and one was a real regression in the**
**first cut.** Stored names are already sanitised (backslash → slash; absolute, drive, UNC, `.`/`..` and
empty components rejected) and zip normalises a leading `./`, so those forms cannot occur in a key. But a
QUERY containing a backslash (`scripts\a.lua`) must still resolve, and `last_component` alone treats `\`
as an ordinary character — which silently narrowed what was findable. `read_entry` now normalises the
query's separators. The equivalence test caught it, which is what it was for.

**One behaviour changed, deliberately, and it was never well-defined to begin with: the duplicate-name**
**winner.** The old fallback returned whichever entry `HashMap` iteration reached first, and
`entry_contents` is a `std::HashMap` whose iteration order is seeded per process — so **the answer varied
between runs of the same test**. The lane's oracle proved it: one run returned `second/dup.lua`, the next
`first/dup.lua`. Presence and the exact-name-beats-filename rule are unchanged; the winner is now the first
entry in archive read order, i.e. deterministic. Nothing in the tree depended on the arbitrary answer — the
sole caller already collided on the flattened output path regardless of which duplicate won. Recording it
here because "we made an undefined behaviour deterministic" is a behaviour change that deserves to be
findable.

The equivalence proof is `old_read_entry` in the test file: the pre-change body reimplemented verbatim and
compared over 22 query forms (exact, nested-by-filename, full path, backslash, trailing separator, `./`
prefix, empty, `/`, unicode, case variants, absent) — presence and bytes always, winning name wherever the
old lookup is order-independent. The retained fallback scan covers an archive with no index (no such
archive exists today; the branch was kept rather than deleted on a guess).

`cargo check -p kasirmu-plugin --all-targets` = exit 0, zero warnings ·
`cargo test -p kasirmu-plugin --lib` = **239 passed, 0 failed** (232 before; 7 new, no existing test
touched).

**O-M53 · kasirmu-notification — the message is rebuilt per recipient and the SMTP transport
per tick** — `crates/kasirmu-notification/src/email_scheduler.rs` ✔ **PAID 2026-10-22 in `ff01fa5db`** (3C-02).
Fixed: hoisted from address parsing and `SinglePart`/`MultiPart` building above the recipient loop,
eliminating repeated text and HTML body clones across recipients.

**O-M54 · kasirmu-reporting — every predicate is non-sargable and two queries are unbounded** —
`crates/kasirmu-reporting/src/daily_summary.rs:130` ✔ (with `:79-88`, `:124-133`;
`menu_engineering.rs:88-108`; `margin.rs:76-88` ◦) (3C-04) · **latent**, no production caller.
`DATE(s.created_at) BETWEEN ?1 AND ?2` cannot use an index; only `query_top_products` has a
`LIMIT`, so `query_daily_summary`, `query_sales_by_hour` and `query_menu_engineering` materialise
the whole history. *Fix:* half-open range predicates plus paging.
**UPDATE 2026-09-30 — half this item is now moot.** `crates/kasirmu-reporting/src/daily_summary.rs`
was retired under checklist C29, which took `query_daily_summary`, `query_sales_by_hour` and
`query_top_products` with it — so the only query in the set that had a `LIMIT` no longer exists, and
the remaining non-sargable surface is `query_menu_engineering` (`menu_engineering.rs:88-108`) plus
`margin.rs:76-88`. Scope the fix to those two.

**Re-measured 11-10-26:** `crates/kasirmu-reporting/src/daily_summary.rs` NO LONGER EXISTS.

**❌ THAT RE-MEASUREMENT WAS PARTLY FALSE. Corrected and RESOLVED 2026-10-22 — §11BX.**
Two errors in it, both in the direction that made the work look bigger:

1. **`margin.rs` carries NO `DATE(created_at)` predicate at all.** `margin.rs:87-99` is
   `WHERE sl.sale_id = ?1 ORDER BY sl.line_position` — a single-sale, primary-key-keyed lookup. It is
   bounded by construction and was never part of this defect. The claim traced back to the crate's own
   audit header, which files it as R-2 INFO "deliberately NOT scheduled" — the ledger copied a header
   that was itself wrong.
2. **"every predicate is non-sargable"** was false for `menu_engineering` too: `s.status = 'completed'`
   is perfectly sargable. One predicate of two.

**And the central claim — that `DATE(s.created_at)` "cannot use an index" — was ALSO wrong in practice.**
MEASURED with `EXPLAIN QUERY PLAN` over 200 seeded rows: the OLD predicate planned as
`SEARCH s USING INDEX idx_sales_status_created_date (status=? AND <expr>>? AND <expr><?)`. It SOUGHT;
it did not scan. The reason is `crates/kasirmu-core/migrations/20260814_analytics_index.sql:4`:
`CREATE INDEX idx_sales_status_created_date ON sales(status, date(created_at))` — an EXPRESSION index
built (commit `ed76ebc6`) for exactly this shape. The "full table scan growing with history" never
happened on any database carrying that migration.

**Fixed anyway (`e9631cbc5`), for the property that IS real:** the query now uses the half-open range
`s.created_at >= ?1 AND s.created_at < date(?2, '+1 day')`. Measured difference: with the expression
index DROPPED, the old form falls back to `SCAN s USING COVERING INDEX idx_sales_created_at` while the
new form still `SEARCH`es `idx_sales_created_at`. The rewrite removes a DEPENDENCY on one expression
index; it does not remove a scan that was there. `menu_engineering_date_filter_can_use_an_index` and
`the_old_date_predicate_depends_on_the_expression_index` pin both halves, and both were FALSIFIED against
the old predicate before being accepted.

**Still open, unchanged:** `query_menu_engineering` has no `LIMIT` (one row per product × currency over
the range, so it is bounded by the catalog, not by history — lower risk than the entry implies). The
other `DATE(created_at, tz)` report queries are untouched and remain R-2 INFO.
```sql
130           AND s.created_at >= ?1 AND s.created_at < date(?2, '+1 day')
```

**O-M55 · kasirmu-reporting — menu engineering performs five sorts per call** —
`crates/kasirmu-reporting/src/menu_engineering.rs` ✔ **PAID 2026-10-22 in `44a595218`** (3C-05).
Fixed: preserved merge order by dropping the redundant post-merge revenue sort, and replaced full
$O(n \log n)$ vector sorting in `median_of` with $O(n)$ `select_nth_unstable` partitioning and linear max.

**O-M56 · kasirmu-media — `trim_borders` does per-pixel bounds-checked `get_pixel` over four
full-frame passes** — `crates/kasirmu-media/src/crop.rs` ✔ **PAID 2026-10-22 in `7ecc94f4b`** (3C-06).
Fixed: walked `rgb.as_raw()` contiguous byte slices using `chunks_exact(3)`, bounded vertical column
scanning to `top..bottom`, and added immediate early return for solid-colour images.

**O-M57 · kasirmu-logging — syslog layer allocates per field and blocks per record** —
❌ **MOOT — CLOSED 2026-10-21, re-verified 2026-10-22.** The target no longer exists: `crates/kasirmu-logging/src/syslog.rs` was
DELETED by `53dcb73a3` ("refactor(logging): delete the unwired syslog/eventlog sinks (C29/D13)",
2026-09-29), together with the `libc` dependency. `Cargo.toml:20-22` records the removal and
notes the crate "is now pure safe Rust". There is no syslog layer left to make non-blocking —
closed by deletion, not by fixing.
`crates/kasirmu-logging/src/syslog.rs:119-141`, `visitor.rs:27-49` ◦ (3C-07). One `CString` and
one blocking `libc::syslog()` per record on the emitting thread. *Fix:* `non_blocking`, `write!`
into a reused buffer.

**Re-measured 11-10-26:** `crates/kasirmu-logging/src/syslog.rs` and `eventlog.rs` NO LONGER EXIST — the crate's own README (audited 2026-10-11) records that the syslog/eventlog FFI modules were REMOVED, leaving `{error,lib,visitor}.rs`. The finding is retired with the code it described. (It also makes the ledger's O-M57-era claim that a syslog layer installs on deployments a dated reading — see the same-named item in `.agents/reviews/crate-review-ledger-24-09-26.md`.) 
**O-M58 · kasirmu-logging — eventlog layer allocates a `Vec<u16>` and blocks per record** —
❌ **MOOT — CLOSED 2026-10-21, re-verified 2026-10-22.** Same deletion as O-M57: `eventlog.rs` and the `windows-sys` dependency
gone in `53dcb73a3` (C29/D13). No Event Log sink remains.
`crates/kasirmu-logging/src/eventlog.rs:108-115` ◦ (3C-08). *Fix:* thread-local scratch buffer,
worker thread.

**O-M59 · kasirmu-logging — the JSON+file init path skips the writability preflight the text path
has** — `crates/kasirmu-logging/src/lib.rs:307-343` vs `:260` ✔ (3C-09) · **PAID** (`084f5002f`). `ensure_log_dir_writable(log_dir)?` wired into `try_init_json_with_file`, failing fast on unusable directory paths with `LogDirUnusable`. Verified in `lib_tests.rs`.

**O-M60 · kasirmu-logging — retention runs once at init against hourly rotation** —
`crates/kasirmu-logging/src/retention.rs` ✔ **PAID 2026-10-22** (3C-10). Hourly rotation is 24
files/day with no count or size cap, so a process up for weeks never pruned anything, and every
`remove_file` error was discarded with `let _ =`.

**Retention is now continuous, and driven by two independent triggers.** `RetainerWriter` sits in
the writer chain between the non-blocking worker and the rolling appender, checks a deadline on
every write and flush (one relaxed atomic load on the common path), and sweeps only when it is due.
Log lines alone are not enough — an idle till writes nothing for hours — so `spawn_heartbeat` pushes
a sentinel byte through the same channel every 30 minutes; `RetainerWriter` swallows it, so the
appender never sees it. Both the sweep and the directory walk therefore happen on the appender's
worker thread, which is the only thread that already owns the file.

**Two defects the first draft had, both caught by tests rather than by reading.**
`const HEARTBEAT: &[u8] = b"\\x00"` is FOUR ASCII bytes (backslash, x, 0, 0), not a NUL — Rust
byte strings do not process that escape — so the heartbeat would have been appended to the log file
as text, and the whole trigger was silently broken. `the_heartbeat_sentinel_is_exactly_one_nul_byte`
and `a_heartbeat_write_reaches_the_inner_writer_zero_times` now pin the one-byte form and the
swallow. The second was a plain-arithmetic `Duration + interval` in `rearm`, which panics on
overflow; it is `checked_add` with the overflow treated as always-due, and pinned by
`an_absurd_interval_does_not_panic_and_disables_the_periodic_sweep`.

**Deletion failures are reported, not discarded.** `SweepReport { removed, failed }` carries each
path and reason, and `report_sweep_failures` prints them to stderr rather than `tracing::warn!`
because a sweep can run before the subscriber exists.

**`retention_days = 0` still means OFF, not "delete everything".** Both Tauri shells pass 0 today, so
re-reading it as "delete all" would wipe an install's entire log history on the next upgrade exactly
when that history is worth having. `Retainer::new` returns `None` for 0 and installs neither the
writer nor the thread; `retention_days_zero_disables_retention_entirely` pins it.

**A test-infrastructure fix this entry needed.** All 24 new tests and 13 pre-existing ones failed on
this machine at `create_dir_all` with `os error 5`, because every fixture built its directory from
`std::env::temp_dir()`, which resolves to `C:\WINDOWS\TEMP` here (machine-level TEMP). Both
`retention_tests.rs` and the pre-existing `lib_tests.rs` now use `kasirmu_test_support::ScratchDir`
under the gitignored `target/`, guarded so it cleans up. The 13 `lib_tests.rs` failures were
pre-existing, not this change. `cargo test -p kasirmu-logging --lib` = **60 passed, 0 failed**.

**O-M61 · kasirmu-notification — unbounded `tokio::spawn` per event, and `RateLimited` is never
matched** — `crates/kasirmu-notification/src/handlers.rs:98-125`, `:179-212`, `:249-275`;
`lib.rs:60-67` ✔ (3C-11) · **PAID** (`cbc0087c1`). Bounded background notification tasks with 16-permit `Semaphore` and added `send_template_with_retry` with 3-attempt backoff on `RateLimited`. See §11BL.

**O-M62 · modules-currency — the live IPC command ships the entire rate history** —
`modules/currency/src/repository.rs:50-72` ✔ (3D-01) · **PAID** (`a93b0b758`). Added `DEFAULT_MAX_EXCHANGE_RATES = 500` bound to `list_exchange_rates` and added `list_exchange_rates_bounded(limit)` with `LIMIT` pushdown. Verified in `repository_tests.rs`.

**O-M63 · modules-inventory — the DB mutex is held across the whole sale-deduction
transaction** — `modules/inventory/src/handlers.rs:220-241` ✔ (3D-02) · **latent**. Every line,
every BOM ingredient and the `commit()` run under one guard, so a single `sale.completed`
serialises all other access to that connection.

**RE-VERIFIED 2026-10-22 — STILL OPEN but UNDERSTATED, and that cuts the other way.** The guard claim
is exact (`handlers.rs:226-243`: one `self.db.lock()` spans the loop and the `tx.commit()`), but the SAME
file says at `:219-223` that the handler is **"DEAD / test-only (see scripts/handler-classification.json):
this handler is constructed nowhere in production"**. So the true cost is ZERO today — the opposite
direction from an understatement. It is also a `std::sync::Mutex`, so the real risk if it were ever wired
is a poisoned/deadlocked guard, not an in-flight `await`. **✅ CLOSED 2026-10-22 as NOT APPLICABLE (§11BZ)** — dead code cannot hold a lock. The guard shape is recorded
above so that whoever WIRES this handler sees it before shipping: drop the guard before the long work, or move
to a pooled connection. That is a prerequisite for the wiring, not a separate debt item. *Fix:* pool or `spawn_blocking`; scope the guard
to one transaction.

**O-M64 · modules-inventory — the same UPDATE is re-`prepare`d per line and per ingredient** —
`modules/inventory/src/handlers.rs:160`, `:195` ✔ (3D-03) · **PAID** (uncommitted working tree).
A 20-line sale with a 4-ingredient BOM compiled the identical SQL ~100 times. Fixed with
`tx.prepare_cached(...)` at BOTH sites rather than a hoist: the cache is keyed by SQL text on the
`Connection`, and `Transaction` derefs to its `Connection`, so the win is per-connection (spans
the whole handler and every later transaction on that `Arc<Mutex<Connection>>`), not per-transaction
— a hoist would only have deduplicated within one `handle_line` call. Zero call-site churn:
`prepare_cached` returns `CachedStatement`, which the existing `let mut update_stmt` bindings and
`query_row` calls accept via `DerefMut` to `Statement`. Behaviour unchanged — same rows, same
`Some(q) if q >= 0` insufficient-stock arms, same `stock_summary` mirror, same logging, and the
`.ok()` arms were deliberately NOT touched (separate debt class). Pinned by
`handler_deducts_bom_ingredients_when_recipe_exists` (3-ingredient BOM, proves every ingredient is
deducted — no duplicate test added), `handler_mixed_bom_and_simple_products` (both `prepare_cached`
sites in one transaction on a warm cache) and `an_undecodable_recipe_row_refuses_the_sale_rather_than_mis_deducting`.
`cargo check -p modules-inventory` clean; `cargo test -p modules-inventory --lib` 37 passed, 0 failed.

**O-M65 · modules-inventory — two lookups per line, plus one query per ingredient purely for a
log field** — `modules/inventory/src/handlers.rs:69-93`, `:177-184` ✔ (3D-04) · **PAID** (`82ca1df5b`). Folded product ID and product type into single cached query and joined ingredient SKU in recipe query. See §11BM.

**O-M66 · modules-staff / platform-core — every permission check re-parses the grants JSON** —
`platform/core/src/staff.rs:52-60`, `platform/core/src/rbac.rs:259-280` ✔ (3D-06). Fixed (`1428ad443`): zero-alloc check on required domain wildcard (`strip_suffix(":*") == Some(domain)`) avoiding `format!` String allocation, and `check_permissions_json` with borrowed `Cow<str>` avoiding individual String allocations on every permission evaluation.

### Low — harmless today; a senior reviewer would still flag it

**O-L12 · kasirmu-hal — a fresh Java `byte[]` per Bluetooth read** —
`crates/kasirmu-hal/src/transport/bt_android.rs:291-314` (write `:265`) ◦ (3A-08). *Fix:* one
`GlobalRef` per stream. **✅ PAID** (re-verified at HEAD 2026-10-22: `socket`/`input`/`output` are
`GlobalRef` fields on the stream struct at `bt_android.rs:262-264`, so one ref spans the stream instead
of a fresh `byte[]` per read. The entry carried no marker word, so it read as open work.)

**O-L13 · qris-core — a money percentage validated with `parse::<f64>()`** —
`crates/qris-core/src/validate.rs:58-62` ✔ (3A-09). Fixed (`df4d7aa2b`): delegated percentage validation to `is_valid_percent_str` backed by exact integer decimal parser `parse_percent`. Rejects `"1e3"`, `"NaN"`, `"inf"` and eliminates float arithmetic on monetary calculations.

**O-L14 · qris-core — CRC-16 is the bit-by-bit form** — `crates/qris-core/src/crc.rs:11-24` ✔
(3A-10). Fixed (`798211bf3`): replaced bit-by-bit calculation with 256-entry lookup table (`CRC16_TABLE`), cutting inner iteration count from 8 to 1 per byte during QRIS generation and validation. **✅ PAID** (re-verified at HEAD 2026-10-22: `CRC16_TABLE` is live at `crates/qris-core/src/crc.rs:12` and indexed at `:56`; the note lacked a marker word.)

**O-L15 · kasirmu-crypto — `master_key_from_env()` runs per encrypt/decrypt call** —
`crates/kasirmu-crypto/src/lib.rs:139-152` ✔ (3A-12). Fixed (`c656624c2`): cached `master_key_from_env()` with `OnceLock<Option<[u8; 32]>>`, avoiding repeated environment queries, string allocations, and hex decoding on every encryption and decryption invocation.

**O-L16 · kasirmu-hal — `barcode()` truncates the length with `n as u8`** —
`crates/kasirmu-hal/src/drivers/escpos.rs:92-100` ✔ (3A-13). Fixed: clamped input slice to 255 bytes (`slice.len() as u8`) and added test in `escpos_tests.rs` so payload length and GS k header length byte never diverge.
*(Line drifted: the clamp is now at `escpos.rs:106` under a `let n = slice.len() as u8;`, not `:92-100`.
Noted by the round-19 audit; the fix is present, only the citation was stale.)*

**O-L17 · kasirmu-plugin — `fire_event` clones the hook list and linear-scans each owner** —
`crates/kasirmu-plugin/src/manager.rs:499-515` ✔ (3B-08). Fixed (`06894624d`): replaced hook list clone with borrowed iteration, and replaced linear scan over sandboxes with O(1) `plugin_index` map lookup.

**O-L18 · kasirmu-cli — `copy_reference_data` inserts row by row with no transaction** —
`crates/kasirmu-cli/src/seed_demo.rs:218-227` ✔ (3B-10) · **PAID** (`17136eb56`). Wrapped reference data copy in a single unchecked transaction per store database. See §11BO.

**O-L19 · kasirmu-lan — a fresh `String`/`Vec<u8>` per event per peer** —
`crates/kasirmu-lan/src/noise.rs:206-224` ✔ **PAID 2026-10-22 in `09661e572`** (3B-11).
Fixed: reusable write buffer on `PeerTx::Noise`, zero-copy newline writes on `PeerTx::Plain`,
and eliminating intermediate heap allocations in `read_line`.

**O-L20 · kasirmu-reporting — money crosses into `f64` at the median boundary** —
`crates/kasirmu-reporting/src/menu_engineering.rs` ✔ **PAID 2026-10-22** (3C-12). `median_margin`
was a public `f64` and quadrant classification compared `(margin_minor as f64) >= median_margin`.
Both medians are now `i64` minor units end to end and no money value in this crate is a float.

**The interesting part is that the first fix was wrong twice, and both defects were mine.**
An even-length set has no single-element median (`{4, 5}` has median 4.5), so the first version
carried a `MarginMedian { lower, upper }` interval — exact, and a good idea — but then classified
with `value >= self.lower` and published `rounded_away_from_zero()`. Two bugs in one: 4 was called
HIGH although `4 < 4.5`, and the published scalar said 5 while the classifier said 4. That split
mattered because `ui/src/features/reports/MenuEngineeringScreen.tsx:70-71` runs its OWN
`classifyQuadrant` (`margin >= medianMargin`) over `median_margin`, so the screen and the crate
would paint different quadrants for the same row on exactly the boundary this entry exists to make
exact.

**The resolution is an identity rather than a rounding choice.** For an integer `x`,
`x >= (lower+upper)/2.0` ⇔ `x >= ceil((lower+upper)/2)`. `ceil` of an integer mean is an integer,
so the published scalar IS the comparison threshold, and a scalar reader cannot disagree with the
classifier for ANY input. The ceil is computed as `floor(a/2) + floor(b/2) + (a odd || b odd)`
using `>>1` and `&1`, so neither `a+b` nor `b-a` is ever formed — both overflow `i64` on the pair
`(MIN, MAX-1)`, where the old `f64` form was already lossy. The exact bounds stay available via
`MenuEngineeringResult::median_margin_range()` and `classify_quadrant_with_range`.

| set | exact median | published | margin below | margin at |
|---|---|---|---|---|
| `{4, 5}` | 4.5 | 5 | 4 → low | 5 → high |
| `{4, 6}` | 5 | 5 | 4 → low | 5 → high |
| `{-5, -4}` | -4.5 | -4 | -5 → low | -4 → high |

**Not one boundary case moved** against the deleted `f64` code, which
`integer_threshold_reproduces_the_removed_f64_comparison` proves by keeping the old expression as
an oracle and sweeping every pair in -12..12 against every margin in -15..15. The cross-layer pin
is `even_length_odd_sum_median_agrees_with_the_screen_rule`: it transcribes the screen's rule
verbatim (naming the file and lines) and asserts both rows classify identically in Rust and under
that rule. `published_threshold_reproduces_classify_for_every_integer_margin` sweeps 9 median pairs
against margins -20..20.

**A labelling consequence, deliberately left to the UI:** `median_margin` is a *threshold*, not an
average — `{4, 5}` publishes `5`, not `4.5`. That was already true of the compared value under the
old code, but a screen that captions it "median margin" as money is now visibly approximate. The
UI uses it only for the chart domain and axis label, where it stays correct.

**O-L21 · truncating `as` casts on computed numerics** —
`crates/kasirmu-reporting/src/daily_summary.rs:137` ✔ (`hour` i64→u8) — **retired 2026-09-30 with the module (checklist C29)**;
`crates/kasirmu-media/src/thumbnail.rs:94-95` ✔ (3C-13) · **PAID** (`38c8118e7`). Replaced truncating casts in thumbnail dimension math with saturating multiplication and explicit `try_from` clamping. See §11BP.

**O-L22 · modules-sales — status string via a `serde_json` round trip; INSERT re-prepared per
line** — `modules/sales/src/repository.rs` (`create_sale_tx`, `update_sale_status`) ✔ **PAID**
(3D-07). `as_stored_str()` returns `&'static str` for free, so both write sites now store
`sale.status.as_stored_str()` / `status.as_stored_str()` instead of
`serde_json::to_string(..)?.trim_matches('"').to_string()` — an allocation and a fallible
serialization dropped from a persisted-column path. Byte identity with the retired expression is
proved, not asserted, for every variant: `stored_status_string_matches_pre_ol22_serde_path`
rebuilds the old expression as its oracle and compares `.as_bytes()`, with variants generated by
a wildcard-free `match` so a new `SaleStatus` variant fails to compile;
`create_sale_persists_canonical_status_for_every_variant` and
`update_sale_status_persists_canonical_status_for_every_variant` check the value that actually
lands in the `sales.status` column. The second clause (INSERT re-prepared per line) is fixed via
`Namespace::execute_cached`/`prepare_cached` (`crates/kasirmu-core/src/db/namespaced.rs`): the
single-row INSERT runs through `execute_cached`, and the line loop prepares once before the loop
(`ns_own.prepare_cached(..)`, the handle bound to a local because `prepare_cached` borrows it)
and executes per row. **The obvious version was rejected:** `tx.prepare_cached` compiles against
the raw `Connection`, which is not namespace-aware, so it skips `check_statement` and drops the
Phase-3 P3.2 ownership guard on the whole write path — it was written, caught in review, and
reverted, and `Namespace` exposes no other check-then-cache entry point. That is why the cache
had to be added to `Namespace` rather than used around it; the added methods run the check on
**every** call, including a cache hit, because the cache is keyed by SQL text alone and the same
text can be handed to a different owner. Pinned by
`the_cache_does_not_skip_the_ownership_check_on_a_hit` (a foreign owner is refused on SQL text
that is already warm) and by `the_write_path_is_namespace_checked` (both INSERTs refused through a
non-owning handle). Note the coverage gap that let the first attempt pass: the pre-existing
`the_repository_is_scoped_to_its_own_namespace` exercises only the **read** path, so a write path
bypassing `Namespace` entirely was invisible to it. rusqlite 0.31.0 exposes no cache hit/miss flag
and no `Connection::cache_size()`, so the tests assert the refusal property, not a hit count.

**O-L23 · modules-sales — `as i64` casts on the sale write path (lossless; a lint item)** —
`modules/sales/src/models.rs:173`, `:189` (now `foundation/src/sales.rs:179`, `:195`) ✔ (3D-08) · **PAID** (`b27eb17be`). Converted `cart.line_count()` and loop index `i` to `i64::try_from(...).ok()?` on the sale creation path. See §11BQ.

### Cross-cutting reading (round 3)

- **The same three defect classes recur, in crates nobody had looked at.** Per-item work where
  a batch was meant (O-M41, O-M49, O-M64, O-M65), constant-factor re-derivation per call
  (O-M47, O-L15, O-M66), and unbounded reads (O-M48, O-M62, O-M54). §7 said one fix shape covers
  almost all of the first class; round 3 extends that to the support tier and confirms it rather
  than qualifying it.
- **Lock-held-across-work appears once more, and it is the same shape as §7's O-H22.** The global
  DB mutex taken across a long read (O-H23) or a long write (O-M63) is now recorded in four
  places across two rounds: `platform/core` migrations, mobile checkout, the email scheduler, the
  inventory handler. If a second phase is funded after the batching class, this is the candidate
  — it is the only class whose failures are user-visible stalls rather than slowdowns.
- **Two entries are correctness, not scale, and outrank their size:** O-H24 (double charge) and
  O-H25 (currency mislabelled). Both were graded Medium by the pass; I promoted them. Cheap to
  fix, expensive to ship.
- **The module tier is confirmed clean on money.** `foundation/src` and all `modules/*/src`
  production code contain **zero `f32`/`f64`**; all money is `i64` minor units and all rates are
  fixed-point (`rate_millionths`, `rate_bps`, `earn_multiplier_millionths`). The two float-money
  entries in this round (O-L13, O-L20) are both outside that tier, in `qris-core` and
  `kasirmu-reporting`.
- **Stub confirmation, closing the §7 F4 note:** `kitchen`, `purchasing`, `giftcards` and
  `promotions` are each a single `lib.rs` of 82–90 lines — kernel registration plus a dependency
  list and three `info!` lifecycle logs. No repository, service, models or handlers. No findings
  were manufactured for them.
- **Verified-count honesty:** 21 of the 42 round-3 entries carry ✔ — every High (3/3), plus the
  Medium entries a fix would be built on and 2 of the 12 Low. The remaining 21 carry ◦ and the
  audit pass's line references. Nothing in this section was written from recollection.
- **No crate code has been changed.** Fixes are unfunded until entries are picked from this
  journal. §5's axes and §6's rules still stand unchanged.
  - **SUPERSEDED 2026-10-21 — this line used to name O-H23/O-H24/O-H25 as the funding
    candidates. Two of the three are PAID and the third is not a live defect.** O-H23
    (`email_scheduler.rs:70`/`:93` scope split) and O-H24 (`8c592c58f`, gateway-key gate) landed
    2026-09-27. O-H25 was re-measured on 11-10-26 and its target file
    (`modules/reporting/src/repository.rs`) no longer exists — the three named defects are not
    present at HEAD (see the re-measurement note under the entry). §11E already recorded this
    failure mode once; it recurred here and this note is the correction.

---

## 9. Round 4 (2026-09-25) — verification closure, and the first pass over the test mass

**Two jobs, both chosen because they were the largest unclosed gaps rather than the most
interesting ones.**

1. **Close the verification gap.** §7 admitted that of its 72 entries only O-H01–O-H08 had been
   re-read, and §8 that 21 of its 42 were pending. That is **85 entries** carrying line
   references nobody had opened — including 14 ranked High. A journal entry nobody has checked is
   the one most likely to be funded first and least able to survive it.
2. **Audit the 52.8%.** §3/F2 measured test files at 240,257 lines across 476 files, and every
   previous round skipped them by instruction. The largest surface in the repository had never
   been looked at.

**Method.** Four read-only passes (three verification, one audit). I re-read the lines behind
every claim in this section myself; where a count is quoted below that I did not measure, it is
attributed. **No crate code has been changed.**

**Measured this round** (`grep`, branch `0.0.40`, 2026-09-25): **787** `fresh_db()` call sites in
`*_tests.rs` files, and **66** `migrations::run` / `run(&mut conn)` sites in `*_tests.rs` files.

### 9A. Verification result — 85 entries, none rotten

Every one of the 85 pending entries is **confirmed**: the cited file exists and the cited lines do
what the entry says. That is the useful negative result — the journal's references hold, so the
findings can be funded without re-deriving them.

But confirmation is not accuracy. **21 entries carry citation drift, an overstated count, or a
wording that misleads**, and one is materially *understated*. The register below is the
authoritative correction list; four of these (O-M20, O-M34, O-M55, O-L23) have also been patched
into their entries above, because they change what a fixer would do rather than merely where they
would look.

| id | verdict | correction |
|---|---|---|
| O-M08 | confirmed, cite incomplete | the engine is pure (`category_of` is an injected closure, `:47`); the DB lookup is at `crates/kasirmu-core/src/db/promotions.rs:287-292` |
| O-M12 | confirmed, wording misleads | a 30 s TTL **does** exist (`:52`, `:58-60`) — only eviction is missing. Stale entries are skipped, never removed; the sole removal is the wholesale `cache.clear()` at `:81-85` |
| O-M13 | confirmed, cite short | the per-location **name** query is at `:524-530`, outside the cited `:509-521`. Cite `:509-530` |
| O-M14 | confirmed, cite split | linear scans at `:659-668` / `:682-685`; the re-deserialisation is at `:701-713` (`is_revoked_in_cached_crl`), not in the cited range |
| O-M15 | confirmed, lines drifted | parse sites are `subscription.rs:773-781` and `:791-801`; lowercased comparisons at `:807-810`. The cited `:759` is `signed_payload: String::new()` — not a parse site |
| O-M17 | confirmed, title loose | it reads category→rate assignments, not "tax settings". Retitle per-category tax-rate read |
| O-M31 | confirmed, cites off by ±2 | acquisition sites at `auth.rs:635`, `:411`, `:438`, `:468`. "5 and 3 times" softened to four confirmed sites |
| O-M32 | confirmed, mobile cites 9 late | mobile `sync.rs:579`, `:628`; desktop `:434`, `:482` are correct. Note the fix's model, `image_download.rs:180`, is a *shared* client that **also sets no timeout** |
| O-M34 | confirmed, count overstated | **patched above.** One `serde_json::to_vec` per item (`:166`) plus two clones (`:157`, `:175`) |
| O-H09 | confirmed, one word | no explicit `tx.rollback()` — the rollback is implicit on drop |
| O-H12 | confirmed, cite imprecise | `PRODUCT_SELECT` is a const spanning `pg.rs:1032-1041`; `:1038` is the correlated-subquery line inside it |
| O-M24 | confirmed, nuance | the body is a `Vec` growing to `PACK_MAX_BYTES` = 2 MB (`images.rs:51`) from a 1 KB reservation (`:412`) — capped, not always 2 MB |
| O-M30 | confirmed, cite | the clamp is `pos.rs:1646-1647` (fn `checkout_discount_percent` starts at `:1646`) |
| O-H21 | confirmed, tighten | `zip` truncates to the **shorter** iterator, so a short `results` drops the *tail of `pending`* — those items stay pending and are re-pushed — not arbitrary items. `daemon.rs` contains no `results.len()` / `pending.len()` check |
| O-H18 | confirmed, one sub-claim unproven | cursor loop and per-page rebuild verified; "no page cap" was **not** exhaustively proven — four `break`s at `:465/:474/:521/:527` were not read in context |
| O-M52 | confirmed, cite missing | the O(n²) needs the caller: `package.rs:394-412` calls `read_entry` once per entry |
| O-M55 | confirmed, count wrong | **patched above.** Five sorts, not four |
| O-M45 | confirmed, arithmetic | `initial_backoff_ms` is `u64` (`:43`); the *multiply* overflows before the shift — roughly attempt 58 at the 100 ms default, not 64 |
| O-M61 | confirmed, cite add | `RateLimited` is constructed at `whatsapp.rs:270-271` and matched only in `lib_tests.rs:38` |
| O-L23 | confirmed, severity overstated | **patched above.** Both casts are `usize`→`i64`, lossless |
| O-M20 | confirmed, **understated** | promoted — see O-H26 |

**Residual, stated rather than hidden:** three quantitative claims were verified structurally but
not arithmetically — O-H10's "~10 round trips per item", O-M22's "10⁶ comparisons" and O-H18's
"no page cap". The loops and their nesting are confirmed; the constants are the audit pass's.
Everything else in §7 and §8 is now re-read.

**O-H26 · kasirmu-bridge — `blocking_lock()` on a tokio mutex: a guaranteed panic, not a parked
worker** — ✅ **PAID 2026-09-27 in `581f32981`** (took `try_lock`, not `lock().await`;
re-verified at HEAD 2026-10-21: `ctx.rs:434` is `match self.db.try_lock()`) —
`crates/kasirmu-bridge/src/ctx.rs:412-413` ✔ · **LIVE** via `ctx.rs:371`
(`resolve_scope`) and `apps/desktop-tauri/src/state.rs:632`. Promoted from O-M20.
Round 2 recorded this as parking a runtime worker. It is worse. `resolve_restaurant_pos_store` is
a **sync `fn`** calling `self.db.blocking_lock()` where `self.db` is `Arc<tokio::sync::Mutex<…>>`
(`:69`). The crate has already written down what that does, at `audit.rs:257-266` ✔: in tokio
1.49 `blocking_lock` is `future::block_on(self.lock())`, whose first act is
`try_enter_blocking_region().expect(…)` — *"There is NO uncontended fast path … So each call site
was a guaranteed panic on first use."* The code at `ctx.rs:407-408` justifies itself with
*"safe here because the lock is held for a single indexed SELECT (microseconds)"* — the exact
reasoning `audit.rs` exists to rebut. Duration of the critical section is irrelevant; the panic
fires on entry. *Fix:* make it `async` and `lock().await`, as `require_audit_tier` already does
(`audit.rs:270-271`), and delete the stale justification comment.

```rust
407      /// Uses `blocking_lock()` on the tokio Mutex — safe here because the lock
408      /// is held for a single indexed SELECT (microseconds).
...
412      fn resolve_restaurant_pos_store(&self, restaurant_pos_id: &str) -> Result<String, BridgeError> {
413          let db = self.db.blocking_lock();
```

### 9B. The test-file mass — first pass ever (O-T01 … O-T16)

The prefix `O-T` marks these as test-suite findings, the surface §5's axis B would attack.
Coverage honesty: the nine largest test files were read in full for setup helpers, sleeps, loops
and migration calls; the second tier was probed by grep plus reads of each hit. Not all 27,875
lines were read verbatim.

**High — plausibly costs minutes of suite wall-clock**

**O-T01 · desktop topology tests replay the full migration chain ~45 times per run** —
`apps/desktop-tauri/src/commands/topology/topology_tests.rs:16-32` ✔ **ALREADY PAID 2026-10-21** (4A-01).
Verified at `d42a69b09`: `fresh_conn()` IS `migrations::fresh_db()`, and the helper's own comment
records the measurement that drove it — `run` replays all 68 migrations at ~305 ms, `fresh_db` clones
a pre-migrated snapshot at ~3 ms, across 35 calls in the four topology test files. This entry was
**stale when I read it as open**: the ledger still showed the pre-fix source, and the fix had already
landed. Same class as the three O-H23/24/26 findings in round 5 — a plan doc that had not been told.

```rust
21      let mut conn = Connection::open_in_memory().unwrap();
22      migrations::run(&mut conn).unwrap();
```

**O-T02 · `migrations_tests.rs` replays the chain 32 times to assert one row each** —
`crates/kasirmu-core/src/migrations_tests.rs:3-12` ✔ (4A-02)
All 43 tests in the file build an empty in-memory DB and run the full chain, including legs that
only assert a table exists or an id is non-empty. *Fix:* hoist one `LazyLock` migrated connection
for read-only schema assertions; keep the real `run` only in the tests whose subject is `run`.
**✅ RESOLVED 2026-10-22 in `63046f6f6a` (found already done during the round-18 sweep).**
`migrations_tests.rs:26-31` has `static FINAL_SCHEMA: LazyLock<Mutex<Connection>>` applied once and
`:49-53` `final_schema()` clones it (305 ms → ~3 ms). Two tests still `run()` **correctly**, because their
subject IS `run`. **The entry's count was also wrong: the file has 52 `#[test]`, not 43.** One residual
remains, not worth a lane: `:90` `migration_creates_sales_table` still does a full fresh+run to assert one
name in `sqlite_master`.

**Medium**

**O-T03 · `queue_tests.rs` permanently leaks 76 in-memory databases** —
`platform/sync/src/queue_tests.rs:21-23` ✔ **ALREADY PAID 2026-10-21** (4A-03). `setup_store` now takes
`&Connection` and returns `Store<'_>`; the leak is gone and the comment at `:14-20` records what it
cost — `Store<'a>` borrows its connection for any `'a`, so the `'static` was never needed, and the
leak held ~2 MiB alive per call site for the life of the binary. Also stale when I read it as open.

**O-T04 · `fresh_db()` clones under one process-wide mutex, and 1,394 call sites share it** —
`crates/kasirmu-core/src/migrations.rs:710-765` ✔ **MOOT AS WRITTEN 2026-10-22** (4A-04). The
measurement this entry asks for has ALREADY been done and the answer is recorded on the function
itself (`:682-689`): "384 clones spread over N threads get *slower* past two threads — 1.15 s at 1
thread, 0.76 s at 2, 2.18 s at 8, 3.75 s at 32. Replacing this `Mutex` with a per-thread source did not
lift that ceiling; it measured ~15% worse at 4+ threads." So the prescribed fix — "a small per-thread
snapshot pool" — was tried, measured, and found WORSE. Whatever caps parallel DB construction sits
below this function, most likely SQLite's global allocation mutex.

**The call-site count in this entry was also wrong in the direction that mattered.** It said 787; the
true count at `d42a69b09` is **1,394**. An entry that understates its own blast radius by 43% invites
a reader to think of this as a corner case. It is not — it is the single most-used test helper in the
workspace.

**✅ CLOSED 2026-10-22 — MOOT, not repaired.** The prescribed fix was tried and measured WORSE, so
nothing remains to do. Re-verified at HEAD during the round-17 census sweep; the entry carried no closing
verb, so it read as open work in every downstream reading.

The `Mutex` stays. `RwLock` would be worse, not better: `Backup::new` takes a `RefCell` borrow on its
source, so two readers would race it — a data race, not an optimisation.

**O-T05 · `daemon_tests.rs` states ~5.5 s of pure sleep** — `platform/sync/src/daemon_tests.rs:174-181` ✔
(4A-05). 27 sleeps (500 ms + 200 ms after every `daemon.start()`, three more pairs, 600 ms, 300 +
100) waiting on a daemon whose tick is 100 ms — a 5× floor. *Fix:* poll `daemon.status()` under a
1 s `timeout`.
**✅ RESOLVED 2026-10-22 in `dd2f929f7` (found already done during the round-18 sweep).**
`daemon_tests.rs:42-57` is now `wait_for_daemon`, polling `status()` every 10 ms against a 1 s ceiling
with a panic that NAMES the condition and prints the status snapshot — the prescribed fix, done.
`wait_for_first_cycle` wraps it. The cited `:174-181` is now a 10 ms readiness nudge, not a sleep.

**RESIDUAL 2026-10-22 (audit): "every sleep replaced" is OVERSTATED.** `daemon_tests.rs:249-254` keeps a
deliberate `sleep(300ms)` inside a spawned blocker task plus a `sleep(100ms)` on the main thread, in
`daemon_stop_then_immediate_start_yields_running_daemon`. It is **load-bearing**: the blocker holds the DB
lock so the daemon's `spawn_blocking` phase is caught mid-cycle, which is the property under test —
`stop()` must wait for an in-flight cycle. Replacing it with a poll would delete the thing being measured.
Recorded so a future sweep does not "finish the job" and quietly weaken the test.

**O-T06 · `rate_limiter_tests.rs` states 4.2 s of sleep** —
`crates/kasirmu-core/src/rate_limiter_tests.rs` ✔ **PAID 2026-10-22** (4A-06). FIVE sleeps, not the four
this entry listed (`:463`'s 1,100 ms was missed), all removed by back-dating the limiter's own stored
`Instant`s — option (b), following the precedent at `apps/cloud-server/src/rate_limit_tests.rs:25`. No
clock injected, no production API changed, `rate_limiter.rs` untouched: the test module is a child of
the module under test, so `limiter.attempts` is directly reachable.

Two test-only helpers carry it, and the split between them is the point. `backdate_attempts` ages
EVERY attempt for a user; `backdate_first_attempt` ages only `attempts[0]`. In the two tests whose old
sleep sat BETWEEN `record_failure` calls, aging every attempt would have degenerated into "everything
expired" and quietly stopped testing partial pruning — so the second helper exists precisely to keep
those tests honest.

**Assertion strength went UP, which is the real win.** `:242` was
`assert!((8..=10).contains(&err), "retry_after should be ~9")` — a 3-wide window that pinned only the
magnitude and would have passed had the code used the newest attempt or elapsed 0. With time
controlled it is `assert_eq!(err, 9)`. A tolerance window in a test is a signal that the test could not
see what it was naming.

**A documentation defect fell out of it.** `window_expiry_partial_prune`'s comments claimed `t=0` and
`t=0.6s`, but the code's own 600 ms gap made the second attempt land at t=0.6s while the comment
described a 0.6s OFFSET — the prose never matched the code. The rewrite makes them agree.

`cargo test -p kasirmu-core --lib rate_limiter`: **34 passed**, and the body went from **2.00 s to
0.01 s** — the sleeps were the entire cost.

**O-T07 · `kds_tests.rs` pastes the same 24-field `Sale` literal 14 times** —
`crates/kasirmu-core/src/db/kds_tests.rs` ✔ **PAID 2026-10-22** (4A-07). It was **21** literals, not 14,
and 18 of them collapsed into helpers; the file went 4,283 → 3,868 lines.

The work that mattered was the fingerprint, not the edit. Every literal was diffed field by field
BEFORE anything was replaced, and exactly three dimensions varied: `id`; the `created_at`/`updated_at`
pair (cosmetically `now.clone()`/`now` vs `now.clone()`/`now.clone()`, but both always assigned from ONE
`let now` captured per test, so the two strings were always equal); and, at exactly one site each,
`total`/`subtotal`/`line_count` = 1200/1200/1 and `status` = `Active`. Every other field — currency,
payment method, tender, discount, tax, customer, base currency, tender rate, tip, service charge, lines,
version — was identical at every site.

So the helper chain carries those dimensions as PARAMETERS rather than normalising them away:
`test_sale(id)`, `test_sale_with_total(id, total_minor)`, `test_sale_typed(id, status, total_minor)`,
with `line_count` derived from the total so the row stays self-consistent. Collapsing the two odd sites
into the common shape would have silently changed what two tests seeded — the classic refactor failure
this entry could have caused.

16 orphaned `let now` bindings were dropped with it, and one genuine `unused variable` warning at the
e2e site was fixed. `cargo test -p kasirmu-core --lib kds`: **178 passed, 0 failed**.

**O-T08 · a 10,000-iteration fixture to assert two counts** —
`platform/sync/src/pg_daemon_tests.rs` ✔ **PAID 2026-10-22** (4A-08).

**Is 10,000 load-bearing? No, and that had to be established before choosing.** Traced
`Store::enqueue_offline` → `enqueue_offline_with_tenant` → `enqueue_offline_inner`
(`crates/kasirmu-core/src/db/offline/enqueue.rs:191`): per call it does one subscription load, one
settings read and one autocommit INSERT, with no batch detection, threshold or size-dependent branch
anywhere in the chain. The only real batch bound in the system is
`DEFAULT_MAX_OUTBOX_BATCH_ITEMS = 100` (`platform/sync/src/daemon.rs:308`), already pinned by a
separate test in `daemon_tests.rs`.

So the count was kept — it is a scale marker, and renaming the test would lose what its name says —
and the WRITE was made set-based instead: one transaction, one prepared INSERT, 10,000 executes
inside it, same columns and the same `pending`/`default`/priority-1 values the old calls wrote. A
doc comment now records that 10,000 is NOT tied to the batch cap, so no future reader mistakes it for
a production limit.

**1.07 s → 0.55 s** measured over repeated isolated runs. The remaining cost is the 10k-row insert
itself; what went away is the per-row subscription read and the per-row autocommit fsync. The test
needs no Postgres here — it is a plain `#[cfg(test)] mod` with no `#[ignore]`. `cargo test -p
platform-sync --lib pg_daemon`: **55 passed, 0 failed**.

**O-T09 · stress fixtures build 5,000 nodes + 5,000 wires, then verify with 10,000 `format!`s** —
`crates/kasirmu-bridge/src/topology/topology_stress_tests.rs:1738-1744` ✔ (4A-09). Two allocations
and two assertions per iteration to prove a ring. *Fix:* cut to ~500 and assert with `windows(2)`.

**✅ RESOLVED 2026-10-22 — but NOT the prescribed way, because the prescription was wrong.**
"Cut to ~500" would have weakened a genuine stress test: the case is a 5,000-node/5,000-wire graph
round-tripped through the database, and a 500-node version asserts less than the name promises.
The fixture stays at 5,000 and **both assertions stay** (from-edge and to-edge check different things).
What changed is the allocation: one `String` buffer `clear()`ed per side instead of 10,000 throwaway
`format!`s, plus the wire index in each panic message so a ring break names where it broke. The entry's
line reference was also off — the assertion loop is `:1776-1782`, not `:1738-1744` (that range holds
only the builder). Verified: `cargo test -p kasirmu-bridge --lib topology` → **320 passed, 0 failed**,
both 5,000-item tests green.

**O-T10 · `run_sweep()` reads ~224 source files, six times per run** —
`apps/desktop-tauri/src/commands/registration_gate_tests.rs:466-481` ✔ (4A-10). Fixed: memoised via `std::sync::OnceLock<Sweep>`, eliminating 5 redundant 224-file source walks across test assertions.

**Low**

**O-T11 · four rate-limit tests drive ~400 sequential HTTP pushes** —
`apps/cloud-server/src/sync_api_tests.rs` ✔ **PAID 2026-10-22 in `9cb8b3e46`** (4A-11). Requests
**507 → 406** across the six rate-limit tests, with no assertion lost.

**The ledger's suggested fix was already in place, which is why the entry needed re-reading.** "Keep one
101-request burst for the 429 boundary" describes tests that were ALREADY minimal: `..._when_push_limit_
exceeded` sends exactly 101 and `..._includes_retry_after_header` sends 100 + 1. There was nothing to trim
there.

**The real cost was SETUP, not assertion.** `rate_limit_tenant_isolation` and `rate_limit_endpoint_isolation`
each burned a 100-request burst purely to bring one bucket to its cap, then probed a neighbour — 200 of the
507 requests spent getting ready to assert rather than asserting. Because the bucket key is
`"{tenant_id}|{prefix}"` (`rate_limit.rs:242`), the tenant axis and the endpoint axis cannot interfere, so
both neighbours can be probed against the SAME exhausted bucket. The two tests are now one,
`rate_limit_buckets_are_isolated_per_tenant_and_per_endpoint`, with a numbered comment per assertion and a
doc-comment table mapping each back to the original that asserted it: tenant-a/push 429, tenant-b/push 200,
tenant-a/pull 200. Assertion messages kept verbatim.

**The budgets are compile-time constants and no API change was made.** `rate_limit.rs:56-85` is a
`const RATE_LIMITS` table with push at `capacity: 100`; there is no per-test override and no reset hook.
Making the cap injectable to save test time was considered and rejected — a production API change to speed
up a test is a bad trade, and the fold made it unnecessary.

**The honest measurement: the win is in REQUESTS, not seconds.** The subset reports `finished in 0.39s`
before AND after — below the resolution of the change, because the saved round trips are cheap in-process
`oneshot`s and the wall-clock is dominated by 31 × `fresh_db()` migrations. An entry about request count was
resolved by counting requests; claiming a time win would have been a nicer-sounding falsehood.

`cargo check -p kasirmu-cloud --all-targets` exit 0 · `cargo test -p kasirmu-cloud --bin kasirmu-cloud` =
**401 passed, 0 failed**, 43 ignored (402 before — exactly the one fewer test the fold predicts; none
deleted outright).

**O-T12 · env-var tests take a process-wide lock *and* `#[serial]`, and tolerate 12 s** —
`apps/cloud-server/src/db_tests.rs:141-151`, `:333-347` ✔ (4A-12). *Fix:* injectable config;
tighten the bound to the 5 s `wait_timeout` under test.
**✅ RESOLVED 2026-10-22 in `264b008cd` — §11BW.** Both of this entry's line references were STALE:
`:141-151` is the bare-filename CWD test (which had NO lock, the opposite of the complaint) and the 12 s
lives at `db_tests.rs:449` on an `#[ignore]`d pg test, not at `:333-347`. The real env-var pair was
`db_tests.rs:241-279`.

**O-T13 · a test that asserts nothing** — `platform/sync/src/pg_daemon_tests.rs:543-551` ✔
(4A-13). `mark_offline_synced_nonexistent_item` computes a result and `let _ = result;`, with a
comment admitting either outcome is fine — it can only fail on panic, and still pays a snapshot
clone. *Fix:* assert the contract. **✅ RESOLVED — §11BU.**

**O-T14 · four Redis legs are `#[ignore]`d from dev CI** —
`apps/cloud-server/src/redis_backend_tests.rs:96`, `:127`, `:141`, `:61` ✔ (4A-14). TTL/expiry
behaviour is untested in the default run. *Fix:* a fake backend, or record why dev CI cannot.
**✅ RESOLVED 2026-10-22 in `264b008cd` — §11BW.** Three legs un-ignored (the `test_backend()` gate
already handled their skip); the TTL leg polls to a named bound instead of sleeping 2 s. The FIRST
prescribed option — a fake backend — was rejected on evidence: there is NO repo-side TTL logic on the
Redis path (`SETEX`/`GET`, `redis_backend.rs:192-205`/`:160-170`), so a fake would assert only that the
fake expires its own map. **Residual: nothing in this repo sets `OZ_TEST_REDIS_URL`, so expiry is now
covered ON DEMAND, not in CI.** Putting it in CI needs a `redis:7` service container in `dev-ci.yml` —
a workflow change, not done here.

**O-T15 · 300 ms sleeps to hold a lock window open** —
`crates/kasirmu-core/src/db/sales_crud_tests.rs:132-135` ✔ (4A-15), same shape at
`db/shifts_tests.rs:629`, `db/gift_cards_tests.rs:811`/`:877`. *Fix:* drive the release with a
channel the blocked caller can reach. **✅ RESOLVED — §11BU.** (A FOURTH site outside the ledger's
list — `db/sales_lifecycle_tests.rs`, the `void_sale` race — was already red for exactly this
reason and is fixed in the same commit.)

**O-T16 · a 5 ms sleep to separate two timestamps** —
`crates/kasirmu-core/src/db/kds_tests.rs:1566` ✔ (4A-16). *Fix:* insert explicit distinct
`received_at` values. **✅ RESOLVED — §11BU.**

**O-T17 · an interleaving test whose two hypotheses agree** —
`crates/kasirmu-core/src/db/cash_payouts_tests.rs` (`create_cash_payout` race) ✔. Found while
closing O-T15, and it is the SAME defect class as the `void_sale` race: the test asserts
`Validation { field: "status" }`, which both reachable paths produce — the compare-and-set matching
zero rows (the property claimed) and the out-of-transaction fast-path rejection at
`cash_payouts.rs:43` (which never touches the CAS). It cannot fail if the CAS predicate is deleted.
*Fix:* see O-M67 — `create_cash_payout` must begin IMMEDIATE so the test can prove A was inside
the window. **✅ RESOLVED 2026-10-22 in `7dfee57cc` — §11BV.** The test now proves A BLOCKED (a busy
handler) and states in its own doc comment that it exercises the FAST PATH, that the CAS is not reached,
and that deleting the CAS predicate would leave it green. The ambiguity is gone; the arm is named.

**O-M67 · kasirmu-core — `create_cash_payout` reads its guard OUTSIDE a DEFERRED transaction** —
`crates/kasirmu-core/src/db/cash_payouts.rs:37-60` ✔. `create_cash_payout` does what `void_sale`
used to: it reads the shift (`get_shift`) and rejects a closed one *before* opening its
transaction, so the read and the compare-and-set are not atomic. The CAS clause
(`WHERE EXISTS (... AND status = 'open')`) is what actually keeps cash from leaving a closed
drawer, and the deferred transaction gives it nothing to contend with until the INSERT — meaning
the window is as wide as the gap between the two statements, and no test can currently prove the
CAS is what refused the payout (see O-T17: the fast-path rejection produces the identical error).

`void_sale` (`sales_lifecycle.rs:906`) already has the fix — `Transaction::new_unchecked(self.conn,
TransactionBehavior::Immediate)`, recorded at `sales_checkout.rs:241` as "IMMEDIATE contends at BEGIN
where the 5000 ms busy_timeout applies". *Fix:* begin IMMEDIATE (a one-line change, same argument
shape), then rewrite the O-T17 test in the O-T15 shape so a busy handler proves A was inside the
window. Not done in round 17 — it is a production change and the round was a read-only one.
**✅ RESOLVED 2026-10-22 in `7dfee57cc` — §11BV.**

**Clean, and worth saying so:** `db/products_tests.rs` (102 tests) and `db/sales_tests.rs`
(151 tests) use the snapshot helper and contain **zero sleeps**; `sync_api_tests.rs` simulates
cache expiry by back-dating `generated_at` rather than waiting out a TTL; `queue_tests.rs` has no
sleeps or env mutation; `bridge/pos_tests.rs` shares one `TestBridge`. The good pattern already
exists in the repo — O-T01 and O-T02 are simply the files that did not adopt it.

### Cross-cutting reading (round 4)

- **The reference risk in this journal is now closed, and the result is a negative one.** 85 of 85
  entries confirmed, none rotten. That is the outcome worth having: §7 and §8 can be funded
  without re-deriving their line numbers. The cost was 21 corrections, four of them consequential
  enough to patch in place.
- **The one entry verification changed qualitatively is O-H26**, and it is the argument for
  verifying rather than trusting: a "parked worker" entry turned out to be a documented panic on a
  live path in both shells. It is now the sixth High and, with O-H24, one of two that are
  correctness rather than scale.
- **The test mass is where axis B's money is, and it is mostly one defect repeated.** O-T01 and
  O-T02 are the same mistake at two sizes — `migrations::run` where `migrations::fresh_db()`
  existed — against a measured 787 `fresh_db()` and 66 `run` call sites. They are also the only
  two findings here with a one-line fix. Everything else needs either a poll instead of a sleep
  (O-T05, O-T06, O-T15) or a decision about fixture size (O-T08, O-T09, O-T11).
- **O-T04 is the structural one.** `fresh_db()` is the *good* design and is still a global mutex,
  so making the remaining 66 `run` sites use it would concentrate all of them onto one lock. Fix
  O-T04 before O-T01/O-T02, or the cheap fix makes the parallelism worse.
- **No timing in this section was measured.** Every duration quoted (5.5 s, 4.2 s, 300 ms, 5 ms)
  is one the source states. Turning them into wall-clock is `cargo nextest run` with
  `--report-time`, which is axis B's deciding instrument and has still not been run.
- **No crate code has been changed.** §5's axes and §6's rules stand unchanged. If a first phase
  is funded from this journal, the candidates in priority order are: **O-H26** (live panic),
  **O-H24** (double charge), **O-H23** (UI stall), then **O-T04 → O-T01 → O-T02** for suite
  wall-clock.

---

## 10. Round 5 (2026-09-25) — the instrument round

Rounds 1–4 produced 100+ findings and **zero measurements**. Every ranking in §3 and §5 rested on
line counts used as a proxy for cost. This round runs instruments instead. **No crate code has
been changed.**

**Method.** `cargo metadata --offline` for the dependency graph, plus source scans. **No
compilation** — see §10D for why that was deliberate rather than an oversight. All figures below
were measured on branch `0.0.40` on 2026-09-25 in this checkout.

### 10A. The crate graph, measured — and it contradicts §5 axis D

40 workspace members, **154 internal edges** (130 normal, 24 dev-only).

**Zero dependency cycles.** None on normal+build edges, and none even when dev-edges are included.
DFS over both graphs.

| top fan-IN (dependents, normal+build) | | top fan-OUT (sibling deps) | |
|---|---|---|---|
| `foundation` | **27** | `kasirmu-app` (desktop) | 26 |
| `kasirmu-core` | 14 | `kasirmu-mobile` | 20 |
| `platform-core` | 8 | `platform-startup` | 19 |
| `modules-currency` | 6 | `kasirmu-core` | 11 |
| `kasirmu-hal` | 5 | `kasirmu-bridge` | 10 |
| `modules-{crm,inventory,sales,staff,tax,terminal}` | 4 each | `kasirmu-cloud` | 6 |

Six members have nothing depending on them — the genuine entry points:
`kasirmu-app`, `kasirmu-cli`, `kasirmu-cloud`, `kasirmu-media`, `kasirmu-mobile`, `qris-core`.

**Axis D is wrong twice over and cannot be funded as written.** §5 defines it as *"Reduce fan-in
to `kasirmu-core`, break cycles, move what does not belong."* Measured:

1. **There are no cycles to break.** That half of the axis has no subject.
2. **The hub is `foundation`, not `kasirmu-core`** — 27 dependents against 14, nearly double.

Volume misled the earlier rounds here. §3/F1 established `kasirmu-core` as 33.3% of our Rust and
treated that as centrality; by dependency it is second. Normalising by size:

| crate | lines | dependents | dependents per 1,000 lines |
|---|---|---|---|
| `foundation` | 7,198 | **27** | **3.75** |
| `kasirmu-core` | 151,425 | 14 | 0.09 |

`foundation` carries ~40× the coupling per line of `kasirmu-core`. It is 1.6% of the codebase and
the most depended-upon crate in it. Two consequences worth recording: any change to `foundation`
has the widest blast radius per byte of anything in the workspace, and the invariant §8 measured
there — **zero `f32`/`f64`, all money `i64` minor units — is the single most load-bearing
property in the repo**, because 27 crates inherit it. That is a stronger argument for protecting
it than any line count gave us.

If axis D is funded at all, retarget it to `foundation` and drop the cycle half.

### 10B. The test-suite floor, measured (partially)

Scan of every `*_tests.rs` file under the 39 members: **477 files, 221,328 lines, 111 `sleep`
statements, 28,560 ms of stated sleep — a 28.6 s floor.**

| sub-crate | test files | sleeps | stated ms |
|---|---|---|---|
| `platform/sync` | 15 | 44 | **16,600** |
| `crates/kasirmu-core` | 131 | 24 | 5,698 |
| `apps/cloud-server` | 24 | 1 | 2,000 |
| `crates/kasirmu-lan` | 3 | 13 | 1,800 |
| `apps/desktop-tauri` | 15 | 8 | 1,000 |
| `platform/startup` | 4 | 10 | 660 |
| `crates/kasirmu-logging` | 5 | 1 | 300 |
| `crates/kasirmu-bridge` | 72 | 2 | 230 |
| `crates/kasirmu-payment` | 13 | 4 | 150 |
| `crates/kasirmu-local-api` | 1 | 2 | 120 |
| `crates/kasirmu-{notification,security}` | 12 | 2 | 2 |
| all others (16 crates) | — | 0 | 0 |

The floor is **concentrated, not spread**: `platform/sync` alone holds 58% of it (16.6 s), and
three crates hold 85%. `cloud-server`'s entire 2 s is one statement — the Redis TTL wait at
`redis_backend_tests.rs:153` recorded as O-T14.

Two caveats that bound the number, stated rather than buried:

- **28.6 s is a serial sum, not a wall-clock floor.** Under `cargo nextest` test binaries run as
  parallel processes and tests within a binary as parallel threads, so the real floor is nearer
  the worst *binary* — `platform/sync` at 16.6 s — than the 28.6 s sum.
- **The scan is a floor, not a measurement of time.** It counts only `Duration::from_millis` /
  `from_secs` literals on a line containing `sleep(`. It misses sleeps built from variables,
  `Instant`-based polling loops, busy-waits, and the time inside `#[ignore]`d tests. Actual
  wall-clock remains unmeasured.

Note also that 477 / 221,328 differs from §3's 476 / 240,257: §3 counted `*_tests.rs` **and**
`*/tests/*.rs`, this scan counts only `*_tests.rs`. The two are different instruments; do not
quote them as the same one.

### 10C. §4 status — what this round earned, and what it did not

| §4 claim | status after round 5 |
|---|---|
| fan-in / fan-out between our crates | **EARNED** — §10A (154 edges, full table) |
| whether any crate is a dependency cycle | **EARNED — zero**, both graphs (§10A) |
| how much is behind feature flags | **PARTIAL** — 9 of 39 manifests declare `[features]`; no per-feature code volume measured |
| how much of our code is unreachable | **NOT EARNED.** Proxy only: **368** `#[allow(dead_code…)]` / `#[allow(unused…)]` / `#[allow(clippy::…)]` attributes across the 39 members. An `allow` is not evidence of dead code — it is evidence someone silenced a lint. Counting it as dead code would be a category error |
| test wall-clock per crate | **PARTIALLY EARNED** — stated sleep floor measured (§10B); actual wall-clock still not run |
| which crates are slow to compile | **NOT EARNED** — no build run (§10D) |
| which crates cost binary size | **NOT EARNED** — no release build |

Three of seven rows are now earned, two partially. **Compile time remains the largest unmeasured
claim in this journal** — it is also the premise of axis A, which §5 offered as one of only two
axes with order-of-magnitude potential. That guess is still a guess.

### 10F. The FIRST build, run 2026-10-14 — and it REFUTES F2's premise (axis A)

`cargo build --timings` has never been run in this todo's whole life; §10D recorded that as a
decision and prescribed the escape hatch. **Run below, on the prescribed route.** The shared
`target/` lock was avoided with a scratch target dir, so no concurrent session was stalled and
no cache was touched:

```bash
CARGO_TARGET_DIR=/c/tmp-kasirmu-check cargo check --workspace --all-targets --timings
# Finished dev profile in 3m 40s (221s), exit 0
```

Two deliberate choices: **`check`, not `build`** — axis A's question is incremental front-end
latency, and codegen adds a fixed cost that tells you nothing about which crate to split; and
**`--all-targets`** — a plain `cargo build --workspace` compiles *no test code at all*, which
would have made the instrument blind to the very mass F2 is about. The temp-dir path is the
git-bash spelling; the Windows path is `C:/tmp-kasirmu-check`.

**The headline: F2's 52.8% is a LINE SHARE, and it does not carry into compile time.**

| | compile seconds | share |
|---|---|---|
| lib/bin `check` units | **1,509 s** | **81.8 %** |
| **test** `check` units | **337 s** | **18.2 %** |
| total unit-seconds | 1,846 s | wall clock 221 s (8.4x parallel) |

So tests are 52.8% of the lines and **18.2% of the front-end cost** — the split (or
feature-gating) axis A was written to perform would retire at most 18% of the work, and
F2's *"the largest test modules are also the slowest to compile and link"* does not hold:
`sales_tests.rs` is 4,933 lines and its crate's whole test unit is **25.8 s**, while the
**two Tauri shell crates alone are 189 s** — 56% of all test compile time.

**The 10 most expensive units in the workspace, which is the real axis-A target list:**

| # | seconds | unit |
|---|---|---|
| 1 | **135.9** | `kasirmu-mobile` (check-**test**) |
| 2 | **51.1** | `kasirmu-app` (check-**test**) |
| 3 | 38.5 | `windows` (dependency) |
| 4 | 31.9 | `kasirmu-mobile` (check) |
| 5 | 29.3 | `kasirmu-app` (check) |
| 6 | 25.8 | `kasirmu-core` (check-test) |
| 7 | 24.1 | `kasirmu-bridge` (check-test) |
| 8 | 15.0 | `kasirmu-bridge` (check) |
| 9 | 12.6 | `kasirmu-core` (check) |
| 10 | 11.3 | `tauri-utils` (dependency) |

**What this changes about axis A, stated rather than glossed:**
1. **The insight is a ratio, not a total.** If tests are only 18% of front-end time, then
   149 test-file *call sites* of `formatMoney` are irrelevant to compile cost — the number
   that made the earlier receipt-grouping fix look like "a 149-site design decision" was a
   count of *source lines that do not dominate the cost*. The same is true of every
   line-count-driven reluctance in this todo.
2. **Axis A's best target is NOT a test module.** It is the two shell crates, and the
   cheapest intervention is the one §5 already named in passing: **feature-gating**.
   `apps/mobile-tauri` and `apps/desktop-tauri` each compile the whole world because the
   Tauri app is one crate; a `cfg` split on the surface (the same one that would help
   axis E) attacks the top two rows directly.
3. **The dependency tail is 3 of the top 10** (`windows`, `windows-sys`, `tauri-utils`),
   and no axis covers dependencies at all — §0 puts them explicitly out of scope, so they
   are recorded here as a sixth candidate rather than folded into A.
4. **The 8.4x parallelism is worth guarding.** Cold, unthrottled, the workspace's front end
   saturates ~8 cores. Anything that reduces unit count without reducing total work can
   *lengthen* wall clock, so axis-A acceptance must be a wall-clock number, not a
   unit-seconds sum.

**What this does NOT do:** it is one cold run on one host. Per §10D's own caution the numbers
are host-dependent, and per this file's law a quoted figure needs its mechanism named — the
mechanism is `cargo check --workspace --all-targets --timings`, cold, with a scratch
`CARGO_TARGET_DIR`. **Re-run it the same way before acting on any row.**

### 10D. Why no build was run — a decision, not an omission

`cargo build --timings` and `cargo bloat` are the two remaining instruments, and neither was run.
The reason is the checkout, not the cost: this is a **shared working tree** where several sessions
commit concurrently, and a workspace build takes the `target/` lock for its duration — it would
stall anyone else compiling. Worse, timings measured while another session holds that lock are
worthless, so the number would be wrong as well as rude.

Recorded so nobody later mistakes the gap for an oversight. To earn the last two rows, run on a
quiet tree (or a scratch worktree):

```bash
cargo build --timings --workspace            # per-crate wall clock → axis A
cargo nextest run --workspace --report-time  # per-test wall clock  → axis B
cargo bloat --release -p kasirmu-app         # binary size          → axis E
```

### 10G. Axis B, resumed — `pg_daemon_tests` polled, 810ms of floor gone (2026-10-14)

§10E said axis B had *"a measured target instead of a suspicion"* and that O-T05 addressed
its largest single block. **O-T05 converted `daemon_tests.rs` only; its sibling
`pg_daemon_tests.rs` was still on the old fixed start/stop pattern, and that is what this
round did.**

The two files are the same class — a `PgSyncDaemon`/`SyncDaemon` with `status()` and
`start`/`stop` — so the fix is the same fix: a `wait_for_pg_daemon` poller at 10ms with a
1s ceiling, named in the panic. Nine call sites converted:

| site | before | after |
|---|---|---|
| start, wait for the first tick | fixed 80ms | poll `last_sync_at.is_some()` |
| stop, wait for the run loop to exit | fixed 100ms | poll `!running` |
| (9 conversions across 8 tests) | 1,870 ms stated | **1,060 ms stated** |

**Measured, per this file's own law (the figure is a property of the mechanism at the tip
it was read at):** the stated sleep floor of
`platform/sync/src/pg_daemon_tests.rs` went from **1,870 ms to 1,060 ms** — **810 ms removed,
43% of the file**. Against §10B's workspace floor the file's contribution drops
proportionally; the workspace number is not re-quoted here because it must be re-run at the
tip a reader opens.

**One fixed sleep was DELIBERATELY LEFT, and why.** `pg_daemon_tests.rs:812` still sleeps
100ms. It is not a start/stop wait — it yields so a spawned blocker task can take the DB
lock first, and then asserts that `stop()` waits for it. A condition poll cannot express
that, because the property under test is *the race the sleep creates*. Its 300ms sibling is
the blocker itself and stays for the same reason. Recorded so a future sweep does not
"fix" the two sleeps that are load-bearing.

**Verification, and the limit of what this host can prove:** `cargo clippy -p platform-sync
--all-targets` clean and `cargo fmt --check` clean. **The tests could NOT be run here** —
this host cannot link a Rust test binary (`rust-lld: error: could not open 'kernel32.lib'`,
no Windows SDK libs on the linker path), and it fails identically on `kasirmu-crypto`,
a crate this change does not touch, so the failure is pre-existing and environmental.
**The 9 conversions are unverified at runtime on this host** — CI runs them. That is stated
rather than buried because a timing change that only compiles is a change that might race.

### 10E. What the instruments changed

- **Axis D is retargeted or dropped.** No cycles exist; the hub is `foundation` (27 dependents,
  3.75 per 1,000 lines) rather than `kasirmu-core` (14, 0.09). Funding axis D as written would
  send work at the wrong crate to fix a problem that does not exist.
- **Axis B now has a measured target instead of a suspicion.** 28.6 s stated serial floor, 58% of
  it in `platform/sync`. Fixing O-T05 (the `daemon_tests` sleeps) addresses the largest single
  block in the workspace.
- **Axis A is unchanged and still unfunded, but is now the explicit biggest hole.** §5 recommended
  funding B first "with `--timings` run once to confirm the guess rather than trust it". The
  timings have not been run, so that confirmation is still outstanding.
- **A new invariant worth protecting:** `foundation`'s zero-float-money property (§8) is inherited
  by 27 of 39 crates — 69% of the workspace. It is the highest-leverage invariant measured so far,
  and nothing in the journal previously said so.

**No crate code has been changed.** §6's rules stand.

---

## 11. Round 6 (2026-09-28) — O-T05 executed, and the acceptance that could not be run

§10E named O-T05 as "the largest single block in the workspace". It is now done
(`dd2f929f7`). **This round is the first in this journal that changed crate code.**

### 11A. What changed

`platform/sync/src/daemon_tests.rs` slept a fixed **500 ms after every
`daemon.start()`** and **200 ms after every `daemon.stop()`** — seven pairs,
against a daemon whose tick is 100 ms, so a 5× floor paid on each. Those 14
sleeps are replaced by two helpers that poll `daemon.status()` every 10 ms with
a **1 s ceiling**:

- `wait_for_first_cycle` — waits on `last_sync_at.is_some()`, the exact
  condition the following assertion already checked. Strictly equivalent and
  strictly safer: it returns as soon as the condition holds (one tick, ~100 ms)
  and its ceiling is 2× the old allowance.
- `wait_for_stopped` — waits on `!running`. **Not equivalent to what it
  replaced**; called out in §11D.

Deliberately left alone: the 300 ms + 100 ms pair in the stop/start race
regression (they hold a DB lock to block the run loop — they *are* the test), the
10 ms `axum` readiness sleeps, and the existing 10 ms poll loop at `:1858`.

### 11B. The before/after number, on §10B's own instrument

Re-run of the §10B scan (`Duration::from_millis|from_secs` literals on a line
containing `sleep(`, `*_tests.rs` only) — same instrument, same crate:

| | sleeps | stated ms |
|---|---|---|
| platform/sync BEFORE (§10B) | 44 | **16,600** |
| platform/sync AFTER | 32 | **11,620** |

−4,980 ms (−30%). The workspace floor §10B recorded as 28,560 ms → **23,580 ms**.

### 11C. The acceptance that did NOT run — stated rather than buried

§6 requires "a command that was run, with its output quoted". **That was not
possible here**, and the reason is this checkout, not the change:

`cargo test -p platform-sync --lib daemon` → **72 passed / 16 failed**, and
every one of the 16 fails at `tokio::net::TcpListener::bind("localhost:0")` with
`Os { code: 11003 }` — panic column 71, in the `spawn_*_server` helpers
(`test_helpers.rs:18`, `daemon_tests.rs:942` and siblings). Classified rather
than assumed: **0** of the 16 mention this change's `daemon never reached`
panic, and **16 of 16** carry the bind error. The sandbox cannot bind a socket
here; every daemon test that exercises start/stop also needs a mock server, so
none of the seven converted tests can execute in this environment.

**So §11B is a measurement of the stated-sleep floor — the instrument §10B
already used — not of wall-clock.** Wall-clock stays unearned, exactly as §10C
has it. Run on a quiet tree:

```bash
cargo nextest run -p platform-sync --lib daemon --report-time
```

### 11D. The one risk worth naming

`wait_for_stopped` converts an **unasserted** 200 ms sleep into a **panicking**
poll: previously a daemon that never stopped passed silently, now it fails. That
is the file's own idiom (`:1864` panics on a wedged running flag) and it is what
O-T05 asked for, but it is a real behaviour change and it is **unverified** — see
§11C. If CI reddens on it, the bug it surfaces is genuine rather than a flaky
poll; the ceiling (1 s) is 5× the old allowance.

**Axis B is still unfunded as a phase.** This round did one finding, not the
axis. Axis A (compile time) remains the largest unmeasured claim, and §5's
"run `--timings` once to confirm the guess" is still outstanding.

### 11E. The funding-candidate list at §9 is stale — re-verified 2026-09-28

§9's cross-cutting reading closes with an ordered candidate list: *"O-H26 (live
panic), O-H24 (double charge), O-H23 (UI stall), then O-T04 → O-T01 → O-T02."*
**The first three are all paid**, and they landed on 2026-09-27 — two days after
the round that ranked them, and without this journal being told. A lane that
funds from that list as written would rebuild three finished fixes.

| Entry | Status | Evidence |
|---|---|---|
| **O-H26** `blocking_lock` panic | **PAID** | `581f32981` (2026-09-27) *"fix(bridge,desktop): replace panicking blocking_lock with try_lock in the sync scope resolvers (O-H26)"*. `crates/kasirmu-bridge/src/ctx.rs:412` now heads a section titled *"Why this uses `try_lock`, not `blocking_lock`"* carrying the `audit.rs` rebuttal. Note it took `try_lock`, not the `lock().await` this journal suggested — same defect closed, different mechanism. |
| **O-H24** double charge | **PAID** | `8c592c58f` (2026-09-27) *"fix(payment): gate fallback-chain advance on the caller's gateway key (O-H24)"*. `crates/kasirmu-payment/src/registry.rs:96-115` is now a class × key table, and `execute_with_fallback` takes `gateway_key: Option<&str>` (`:119`). This is the journal's own alternative fix — *"require a caller-supplied gateway key"* — chosen over *"fall through only on Terminal"*, and the doc records why: an open breaker classifies `Transient`, so blocking the class would make one unhealthy gateway fatal to its chain. |
| **O-H23** email-scheduler stall | **PAID** | Fixed in place, no separate commit found. `crates/kasirmu-notification/src/email_scheduler.rs:70-91` splits the work into *"Scope 2a: Load the analytics bundle under the lock"* and *"Scope 2b: Render with NO database lock held"*, with a comment citing O-H23 by name. The lock now covers only the queries. |
| **O-T04** `fresh_db()` global mutex | **STILL LIVE** | `crates/kasirmu-core/src/migrations.rs:528` is `static SNAPSHOT: LazyLock<Mutex<rusqlite::Connection>>`; the clone takes `SNAPSHOT.lock()` at `:563` for `Backup::run_to_completion` at `:564-567`. Unchanged. |
| **O-T01** topology `fresh_conn()` | **STILL LIVE** | `apps/desktop-tauri/src/commands/topology/topology_tests.rs:16-22` — `fresh_conn()` still does `migrations::run(&mut conn)`. Plus 9 direct `run` sites in `topology_command_tests.rs` (`:71,106,148,198,231,254,330,369,410`) beside 10 `fresh_db()` calls in the same file. Unchanged. |

**So the live head of the funding list is now O-T04 → O-T01 → O-T02.** §9's
sequencing caution still stands and was not overridden: fix O-T04 before
O-T01/O-T02, because `fresh_db()` is the *good* design and is still a global
mutex, so converting the remaining `run` sites concentrates them onto one lock.

**One caveat on that caution, recorded rather than silently applied.** O-T01 is
not merely "66 sites move onto one lock" in the abstract — each `run` replays
the **entire** migration chain, whereas each `fresh_db()` is a Backup copy of a
pre-migrated snapshot. The swap trades a full replay for a copy, which is a win
even while serialized; the caution is about how much of the win is left on the
table, not about whether there is one. That reasoning is unmeasured, and §10C's
"test wall-clock per crate — PARTIALLY EARNED" is why it stays a caveat.

This is the fourth time today that work recommended from a dated plan doc turned
out already paid. The rule worth carrying: **re-read the cited lines before
implementing any entry from a journal more than a day old in a multi-lane
checkout.**

### 11F. O-T04 was funded and came back negative — measured, not argued (2026-09-28)

§11E left O-T04 as the head of the list and repeated §9's sequencing caution.
This round actually ran the instrument. **The premise is wrong.** Every number
below is measured on this checkout, 32 logical CPUs, debug profile.

**What a database actually costs to build**

| Quantity | Measured |
|---|---|
| Migrations in `ALL` | **68** |
| `migrations::run()` — the whole chain | **305–322 ms** (3 runs: 315.6, 304.6, 304.1; a later run 322.6, 322.1, 313.4) |
| `fresh_db()` — one clone | **2.47–3.00 ms** |
| `Connection::open_in_memory()` alone | **40 µs** |
| Snapshot size | **506 pages × 4096 B = 2024 KiB** |

So §9's qualitative claim — that a clone beats a replay — is confirmed and is
now quantified at ~100×. That part of O-T01/O-T02 is real money.

**What parallelism actually does to it** (384 clones, total work held constant)

| Threads | Wall | Per clone | vs 1 thread |
|---|---|---|---|
| 1 | 1.151 s | 2.996 ms | 1.00× |
| 2 | 0.757 s | 1.971 ms | **1.52×** |
| 4 | 1.029 s | 2.680 ms | 1.12× |
| 8 | 2.178 s | 5.672 ms | 0.53× |
| 16 | 3.343 s | 8.706 ms | 0.34× |
| 32 | 3.754 s | 9.776 ms | 0.31× |

DB construction does not parallelise. It improves to two threads and then
degrades super-linearly. 32 threads is **3.3× slower than one**.

**Why that is not the `Mutex` — the A/B**

O-T04 was implemented as §9 prescribed: a per-thread snapshot source, so no call
takes a process-wide lock. `Connection` is `Send` but not `Sync`, and
`Backup::new` takes a `RefCell` borrow on its source
(`from.db.borrow_mut()`, rusqlite 0.31 `backup.rs:213`) — which also rules out
the tempting `Mutex` → `RwLock` "fix", since two readers would race that
`RefCell`.

| Threads | `Mutex` (HEAD) | Per-thread source |
|---|---|---|
| 1 | 2.985 ms | 2.996 ms |
| 2 | 2.059 ms | 1.971 ms |
| 4 | **2.298 ms** | 2.680 ms |
| 8 | **4.629 ms** | 5.672 ms |
| 16 | **7.476 ms** | 8.706 ms |

Removing the lock changed nothing at 1–2 threads and made 4+ threads
consistently ~15–20% *worse*. **The change was reverted.** `migrations.rs` at
HEAD is unchanged in behaviour; what landed is a comment recording both the
measured curve and the `RwLock` hazard, so the next lane neither re-funds this
nor "simplifies" the `Mutex` into a race.

**Where the ceiling actually is.** Not in this crate. The curve's shape — a
little scaling, then super-linear collapse — plus the fact that removing our
lock did not move it, points below `fresh_db()`: the likely candidate is
SQLite's global allocation mutex, which every page copy contends on. That is a
hypothesis, not a measurement, and is recorded as such.

**What this does to the funding list.** §9's caution — *"fix O-T04 before
O-T01/O-T02, or the cheap fix makes the parallelism worse"* — is **void**. The
lock is not what caps throughput, so converting `run` sites to `fresh_db()`
needs no prerequisite. Each conversion still trades ~305 ms for ~3 ms. **The
live head is now O-T01 → O-T02.**

### 11G. O-T01 funded and paid — and the "66 run sites" census was wrong (2026-09-28)

With §9's sequencing caution void (§11F), O-T01 went first. `apps/desktop-tauri/
src/commands/topology/topology_tests.rs` `fresh_conn()` now returns
`migrations::fresh_db()` instead of opening an in-memory connection and calling
`migrations::run(&mut conn)`.

**Measured, A/B against HEAD** (`cargo test -p kasirmu-app --lib topology`,
62 tests, same tree, immediate back-to-back runs):

| Version | Passed | Failed | Wall |
|---|---|---|---|
| HEAD — `migrations::run(&mut conn)` | 45 | 17 | **53.24 s** |
| `migrations::fresh_db()` | 45 | 17 | **9.77 s** (re-run 8.90 s) |

**−43.5 s, −81.7%**, with an identical pass/fail split. The 17 failures are
pre-existing and environmental, not a consequence of the change: every one dies
in `AppState::for_test()` on `PermissionDenied` creating
`C:\WINDOWS\TEMP\.tmpXXXXXX` — the same sandbox temp-path failure that already
accounts for the platform-startup failures. They fail identically on HEAD. They
could not be used to verify anything about class C below.

**The census correction matters more than the fix.** §9 asserts *"O-T01 and
O-T02 are the same mistake at two sizes"* against *"66 `run` call sites"* and
calls them *"the only two findings here with a one-line fix."* Measured today
with `git grep -n 'migrations::run(' -- '*.rs'`: **53 call sites** outside
`migrations.rs`, of which **38 are in test files**. Those 38 split three ways,
and only one third is a one-line fix:

| Class | Count | What it is | Convertible? |
|---|---|---|---|
| **A** | **12** | `Connection::open_in_memory()` then `run` | **Yes — `fresh_db()` is a drop-in.** All 12 converted in §11H. *(This read "11 remain" when written; the 12 above was already counted **after** O-T01 landed, so 12 remained, not 11. Corrected by §11H.)* |
| **C** | **9** | `run` on a connection the test does not own (`state.db.lock().await`) | **No.** `fresh_db()` *returns* a new connection; these tests need the one `AppState` already holds. |
| **D** | **16** | `Connection::open(&path)` — on-disk databases | **No, and correctly so.** the backup/restore test — now `crates/kasirmu-core/tests/integration/backup_restore.rs:45` after the consolidation that moved every top-level test into `tests/integration/` — already says why: *"`fresh_db()` creates an in-memory DB… For file-based DBs, we run migrations manually."* Includes both `recovery_tests.rs` files and `migrate_sqlite_to_pg_tests.rs`, which exist to exercise on-disk and WAL behaviour. |

Remaining class A, all with the same one-line fix:
`crates/kasirmu-core/src/db/inventory_tests.rs:12`, `settings_tests.rs:7`,
`sync_client_tests.rs:9`, `user_preferences_tests.rs:8`,
`tests/gift_card_integration.rs:15`, `tests/loyalty_integration.rs:16`,
`tests/purchase_order_integration.rs:17`, `tests/stock_count_integration.rs:17`,
`tests/stock_transfer_integration.rs:27`, `tests/supplier_integration.rs:15`,
`modules/inventory/src/handlers_tests.rs:17`,
`platform/sync/src/crdt/clock_store_tests.rs:10`.

**Class C is not merely a different shape — a naive snapshot copy is wrong
there.** These nine sites (`apps/desktop-tauri/src/commands/topology/
topology_command_tests.rs:71,106,148,198,231,254,330,369,410`) migrate a
database that may be **on disk**, and `run` ends by setting
`journal_mode = WAL` (`migrations.rs:455`). A `Backup` copy of the snapshot
carries the *pages*, not the per-connection PRAGMAs, so copying the snapshot
into a file-backed connection silently drops WAL — exactly the setting the
recovery-adjacent tests depend on. Fixing class C means adding something like
`migrations::apply_snapshot(conn)` that copies the snapshot *and* re-applies
WAL. Worth ~2.7 s; **not funded here**, because the only tests that exercise it
are the 17 that cannot run in this sandbox.

**O-T02 is the remaining live entry** from §9's list.

### 11H. The rest of class A paid — 115 s off six test binaries (2026-09-28)

All 12 remaining class-A sites converted (`migrations::run` on a freshly opened
in-memory connection → `migrations::fresh_db()`): `crates/kasirmu-core/src/db/
inventory_tests.rs`, `settings_tests.rs`, `sync_client_tests.rs`,
`user_preferences_tests.rs`, `tests/gift_card_integration.rs`,
`tests/loyalty_integration.rs`, `tests/purchase_order_integration.rs`,
`tests/stock_count_integration.rs`, `tests/stock_transfer_integration.rs`,
`tests/supplier_integration.rs`, `modules/inventory/src/handlers_tests.rs`,
`platform/sync/src/crdt/clock_store_tests.rs`.

`tests/stock_count_integration.rs` also dropped a `journal_mode = WAL` pragma
that was dead code — an in-memory database cannot use WAL whatever the caller
asks for, which is exactly why `fresh_db` does not set it.

**Measured A/B** — the six `kasirmu-core` integration binaries, baseline taken
by `git stash`-ing only those six files and running immediately after (98 tests):

| Binary | Tests | `migrations::run` | `fresh_db()` |
|---|---|---|---|
| `gift_card_integration` | 21 | 27.00 s | 0.81 s |
| `loyalty_integration` | 20 | 25.40 s | 0.56 s |
| `purchase_order_integration` | 14 | 15.26 s | 0.45 s |
| `stock_count_integration` | 14 | 15.23 s | 0.43 s |
| `stock_transfer_integration` | 14 | 17.10 s | 0.44 s |
| `supplier_integration` | 15 | 17.95 s | 0.42 s |
| **Total** | **98** | **117.94 s** | **3.11 s** |

**−114.8 s, −97.4%.** With O-T01's −43.5 s (§11G), this line of work has taken
**~158 s** out of the dev-CI test wall.

**Why the win is ~4× the naive projection.** 218 helper invocations × 305 ms
predicts ~65 s; measured 115 s. The multiplier is §11F's own finding turned
around on `run`: under `cargo test`'s 32 threads a *replay* costs ~1.2 s, not
305 ms (27 s / 22 calls in `gift_card_integration`), because replays do not
parallelise either and contend on the same allocator. So the single-threaded
microbenchmark understates the parallel cost of `run` by roughly 4×, and any
future estimate of "how much is this `run` site costing" must not use the 305 ms
single-thread figure.

**Verification, and the failures that are not mine.** `db::inventory_tests` 49
passed; `db::settings` 35 passed / 1 failed; `sync_client` 52 passed / 3 failed;
`user_preferences_tests` 7 passed; `modules-inventory` lib 90 passed;
`platform-sync --lib crdt` 72 passed / 1 failed. Every failure is the sandbox,
not the change: `backup_creates_snapshot_file` cannot create
`C:\WINDOWS\TEMP\oz-test-backup-…db.tmp-…`; three `sync_client` tests die on
`Os { code: 10106 }` in mock-server setup; the `daemon_crdt_…` test on
`Os { code: 11003 }` at `daemon_tests.rs:1377`; and `boundary_contract`'s
`manifest_id_matches_module_trait_id` on `OS Error 5` reading
`modules/inventory/manifest.json`. All are the same temp-path / socket / file
failures already attributed three times today.

**Class A is now empty.** Remaining: class C 9 (needs a WAL-aware snapshot
helper — §11G), class D 16 (on-disk, correct as-is), production 15 (must stay).

### 11I. O-T02 re-scoped: the premise was aimed at the wrong 90% (2026-09-28)

§9's O-T02 reads *"`migrations_tests.rs` replays the chain 32 times to assert one
row each"* at `:3-12`, with the fix *"hoist one `LazyLock` migrated connection
for read-only schema assertions."* Both halves are wrong on the file as it
stands.

- **`fresh()` (`:3-6`) does not run migrations at all.** It opens an in-memory
  connection and sets `foreign_keys = ON`. The file's subject *is* migrations,
  so the tests that call `run` do so deliberately.
- **Of 26 `platform_core::database::run` calls, only 7 apply the full chain**
  (`run(&mut conn, ALL)`). 15 are *partial* — `&ALL[..split]` / `&ALL[split..]`
  — which is the upgrade-path contract and cannot be served from a snapshot.
- **The 43 tests cost 75.85 s, and ~70 s of that is two of them.**
  `every_migration_re_applies_against_the_final_schema` and
  `cosmetic_edit_to_any_migration_re_applies_cleanly` each sweep all 68
  migrations. Hoisting a `LazyLock` for the read-only legs would have bought
  about a second of 75.85.

**What was actually funded.** `every_migration_re_applies_against_the_final_schema`
applied the *whole registry* on each of its 68 iterations. That first apply is
byte-identical every time — same pages, same `schema_migrations` rows, same
stored checksums, which is precisely what the drift assertions read — so it now
clones one cached apply via `Backup` (~3 ms) instead of replaying it (~305 ms).
New `final_schema()` / `FINAL_SCHEMA` helpers in `migrations_tests.rs`.

Two details that make it safe, and one that makes it loud if it is not:
- A `Backup` page copy preserves the `schema_migrations` **checksums**, so
  `stored_checksum` and the drift verdict are unchanged. (Note `fresh_db()` is
  *not* usable here for exactly this reason — it inserts ids with no checksum.)
- `foreign_keys = ON` is re-applied on every clone: it is per-connection, so
  `Backup` does not carry it, and `fresh()` sets it. Without it a migration that
  violates a foreign key would succeed and silently weaken every verdict.
- If any of that were wrong the test fails loudly — it asserts an exact
  `NOT_REAPPLIABLE_AGAINST_FINAL_SCHEMA` set — rather than passing vacuously.

**STATUS was PENDING and is now VERIFIED.** The change could not be run when it
was written: `cargo check -p kasirmu-core --lib --tests` was failing on another
lane's in-flight currency refactor (`create_exchange_rate` / `list_exchange_rates`
/ `get_currency_symbol_position` no longer on `Store`, across
`db/settings_tests.rs`, `currency_integration`, `settings_integration`). Zero of
those errors referenced `migrations_tests.rs`. Their tree went green about five
minutes later and the verification ran:

| Test | Baseline | After |
|---|---|---|
| `every_migration_re_applies_against_the_final_schema` (alone) | **25.86 s** | **1.40 s** |
| `cosmetic_edit_to_any_migration_re_applies_cleanly` (alone, untouched) | 14.03 s | 11.72 s |
| whole `migrations` module, 43 tests | 75.85 s | 61.58 s |

−24.5 s, −94.6% on the targeted test, **43 passed / 0 failed** — so the clone
does preserve the drift verdict, which is the one thing that could have been
wrong. The two sweeps now cost 17.08 s combined when run alone.

**The other sweep cannot be optimised this way, and the attempt is worth
recording.** `cosmetic_edit_to_any_migration_re_applies_cleanly` cannot use one
snapshot — its prefix `&ALL[..=index]` grows per iteration — so the design was to
hold one master connection, apply `ALL[index]` to it incrementally, and clone per
iteration: a sum-of-prefixes (~10 s) becomes one chain plus 68 clones (~0.5 s).
**It was implemented and it fails immediately**, on the second-listed migration:

> `internal error: 1 recorded migration(s) are newer than this build knows (e.g.
> 20260815_tenant_unique_indexes.sql; this build's newest is 20260814_*.sql), so
> this database was migrated by a later release. Refusing to run: its schema may
> already have been renamed or dropped by migrations this binary cannot see…`

`platform_core::database::run` treats the slice it is handed as *"the registry
this build knows"*, so a one-element sub-slice makes every already-recorded
migration look like it came from a later release. `ALL` is also not in lexical id
order, which is why it trips on the first step. **That guard is deliberate and
correct — it must not be weakened to make a test cheaper.** Reverted, with the
reasoning pinned in a comment at the bottom of `migrations_tests.rs` so it is not
retried. That sweep keeps its ~15 s.

### 11J. O-T03 transformed, swept onto the branch by another lane, reverted (2026-09-28)

§9: *"`queue_tests.rs` permanently leaks 76 in-memory databases … `Box::leak` on
every one of ~77 tests, to buy a `'static` lifetime nothing needs."* The
diagnosis is right. Measured today: **77 call sites** of `setup_store()`, all
uniformly `let store = setup_store();`, each leaking one `fresh_db()` — and the
snapshot is 2 024 KiB (§11F), so the binary held **~156 MiB of SQLite it never
released**. The same `Box::leak(Box::new(migrations::fresh_db()))` line appears
in five siblings: `platform/sync/src/sync_client_divergence_tests.rs:31`,
`tests/adversarial_paths.rs:55`, `tests/convergence_replay.rs:58`,
`tests/integration_test.rs:119`, `tests/stock_readings.rs:50`.

`Store<'a>` (`crates/kasirmu-core/src/db/mod.rs:204`) holds `pub conn: &'a
Connection` and `Store::new` takes `&'a Connection`, so nothing in these tests
needs `'static` — the leak existed purely to satisfy a return type. The fix is
`fn setup_store(conn: &Connection) -> Store<'_>` plus one `let store_conn =
migrations::fresh_db();` per call site.

**STATUS: landed and verified — `cfb1325bd`.** `cargo test -p platform-sync
--lib -- queue::tests` → **79 passed, 0 failed**, 1.74 s. The five sibling files
listed above are untouched and still leak.

The path there was messier than the fix. Written to the tree and, before it could
be compiled, swept into `8301eef0f` (*"refactor(mobile): split the COR-7 checkout
out of the POS command layer"*) — another lane's commit picked up my uncommitted
working-tree change. `cargo check -p platform-sync --lib --tests` could not be
run: `target/debug/.cargo-build-lock` was held exclusively (fails `r+b` *and*
`a+b`) for ~25 minutes. Rather than leave an uncompiled 77-site change on a
shared branch while going idle — a compile error there blocks every lane — it
was restored to the original (`e96f53b1b`). The lock freed ~15 minutes later and
the re-applied patch passed first time.

Two `image_push::tests` failures show up under a bare `-- queue` filter because
"en**queue**s" matches; they are `Os { code: 5 }` at `image_push_tests.rs:74`,
the same `C:\WINDOWS\TEMP` file-create failure, and are unrelated to this change.

Note the count: 77 `setup_store()` call sites but 79 tests in `queue::tests` —
two tests build their `Store` without the helper.

**Process lesson, and it is §7.3's rule biting.** Uncommitted work in a shared
checkout is not private. `AGENTS.md` forbids `git add` for exactly this reason —
the index is a single racing object — and I used `git add` for most of this
session before reading it. From here: one-line `git commit -m "..." -- <path>`,
no staging, and **do not leave a large unverified edit in the tree**. Baselines
for A/B measurement must be taken by copying the file outside the repo and
restoring it, never with `git stash`, which §7.3 also forbids.

**The number that actually dominates axis B, and that nobody has scoped.** Under
`cargo nextest run` (dev-ci.yml:552 — process-per-test), each test process builds
the snapshot from scratch and pays the **full 305 ms**, not the 3 ms clone. With
874 `fresh_db()` call sites that is ~266 s of CPU per full run before a single
assertion executes. The `Mutex` was never going to touch that. Per-migration
profiling says it is not one bad file either — the top 10 of 68 migrations are
65.6% of the build, led by three whole-table rebuilds
(`20260906_rename_store_to_location` 50.2 ms,
`20261014_kds_drop_pairing_tokens` 43.5 ms,
`20260831_per_tenant_unique_rebuild` 37.8 ms), which is the unavoidable price of
68 migrations of history. Any real axis-B win has to come from not rebuilding
per process, not from making the rebuild parallel.

---

## §11K — O-T03 finished: every `Box::leak`ed database is gone (2026-09-28)

The five sibling files §11J left open turned out to understate the defect. A
full census (`Box::leak` over the workspace, filtered to leaks whose payload is
a `Connection` or a `Store` holder) found **21 sites across 19 files, ~368 call
sites**, not five. All 21 are now repaired, in three commits:

| commit | scope | shape |
|---|---|---|
| `608ca5c9e` | 14 `kasirmu-core` test files, ~328 call sites | helper returns `Store<'_>`, takes `&Connection` |
| `9c4a32854` | 5 `platform/sync` files, 24 call sites | as above, **plus** two `Device` structs (below) |
| `89e083ad5` | 2 criterion benches, 6 call sites | as above, and `migrations::run` → `fresh_db()` |

Census after: **zero** database leaks. The `Box::leak` calls that remain in the
tree are all `&'static str` / `Vec<Migration>` manufacturing for **compile-time**
constants (`migrations_tests.rs:253/351/440`, `startup_tests.rs:371…493`,
`platform/core/src/database/manager_tests.rs:23`). Those need a `'static`
*value*, not a lifetime the caller could own, and are not this defect.

### The one shape that was not mechanical

`convergence_replay.rs` and `adversarial_paths.rs` stored a `Store` **inside**
`Device`:

```rust
struct Device { store: Store<'static>, outbound: Vec<OfflineQueueItem>, … }
```

A struct cannot hold a borrow of a field it also owns — that is precisely what
the `Box::leak` was buying. The repair inverts the ownership:

```rust
struct Device { db: rusqlite::Connection, outbound: Vec<OfflineQueueItem>, … }
impl Device { fn store(&self) -> Store<'_> { Store::new(&self.db) } }
```

and every `self.store` becomes `self.store()`. 13 call sites between the two
files; `&self.store()` passed to `apply_remote_atomic` works because the
temporary lives to the end of the statement.

`fiscal_tests.rs` had a second-order instance: `fn tx_of(store: &Store<'static>)`
forced every caller to hold a `'static`. It is now
`fn tx_of<'a>(store: &Store<'a>) -> rusqlite::Transaction<'a>` — the
`Transaction` borrows the connection through the `Store`, so it never needed
`'static` either. This produced the only compile errors in the sweep: 8 ×
`E0597: 'store_db' does not live long enough`, all from that one signature.

### Verification, and the part that is *not* verified

- `cargo check -p kasirmu-core --lib --tests` — clean.
- `cargo check -p kasirmu-core --benches` — clean.
- `cargo check -p platform-sync --lib` — clean.
- Scoped `cargo test -p kasirmu-core --lib` over the 14 touched modules:
  **368 passed, 4 failed**. All four environmental and pre-existing in kind:
  three `Os { code: 10106 }` socket binds in `sync_client`, one
  `create_dir_all` under `std::env::temp_dir()` in
  `db::fiscal::tests::concurrent_claims_never_issue_the_same_number`.
- **`cargo check -p platform-sync --tests` never ran.** Its dev-dependency
  closure needs the `serde_core` and `num-traits` build scripts, and both panic
  with `Os { code: 5 }` on `fs::write` into `OUT_DIR`. Four attempts over ~20
  minutes — sandboxed and not, Bash and PowerShell — including one with the
  `out` directory pre-created by hand.

That last failure is worth its own note, because it explains a whole class of
"test failures" collected this session. **A Rust binary compiled in this session
cannot create a file at all.** Proven with a bare `rustc` probe — no cargo, no
repo code, no `target` directory involved:

```
$ rustc --edition 2024 fs_write.rs && OUT_DIR=<any writable dir> ./fs_write.exe
WRITE FAILS -> … : OS Error 5 (FormatMessageW() returned error 15100)
```

`rustc` itself can write (it just emitted that `.exe`); Python can write the
same path. Only executables produced by `rustc` are denied. So the 17 desktop
topology `PermissionDenied` temp-dir failures, the `db::fiscal` one above, and
the `modules-inventory` `manifest.json` read are one machine-level fact, not 19
unrelated flakes.

Because `platform/sync`'s test targets could not be compiled, the one new shape
was proven indirectly instead: `Store`, `rusqlite::Connection` and
`migrations::fresh_db` are all reachable from `kasirmu-core`, so the `Device`
pattern (struct owns the connection, `Store` built on demand, `&self.store()`
passed by reference, and a `|d: &Device| d.store().conn()…` closure) was
compiled and run there as a throwaway integration test. **1 passed, 0 failed**,
then deleted. All five files are additionally rustfmt-clean, which at least
proves they parse. The gap is written into `9c4a32854` rather than papered over.

### Line endings

The first sweep's script wrote with Python's default newline translation and
turned 12 files CRLF. `.gitattributes` pins the working tree to LF
(`* text=auto eol=lf`) specifically to stop that noise, so they were normalised
before committing. Diff sizes are unchanged by the normalisation — 849/470
across the 21 files — confirming no whole-file churn rode along.

### What this does *not* win

Removing a leak removes a leak; it does not make anything faster. The wall-clock
wins were O-T01 and O-T02, and they came from `fresh_db()` replacing
`migrations::run`, not from the borrow change. The only timing effect here is
the two benches, which drop a ~305 ms replay from setup. The number that still
dominates axis B is the one at the end of §11J: under `cargo nextest` each
process rebuilds the 305 ms snapshot from scratch, ~266 s of CPU per full run
across 874 `fresh_db()` call sites.

---

