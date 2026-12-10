## 0. Scope — "our crates", stated so the fence cannot drift later

**In scope (40 workspace members.** Re-derive with `cargo metadata --no-deps --format-version 1 | jq '.packages | length'`; this read 39 until `platform/instance-guard` landed on 2026-09-29.)** `Cargo.toml` globs `crates/*`, `modules/*`, `platform/*`
and lists `foundation`, `apps/cloud-server`, `apps/desktop-tauri`, `apps/mobile-tauri`
explicitly. Those 39 manifests are the whole subject of this todo.

**Out of scope, explicitly:**

- **Third-party dependencies.** Not this todo. Nothing below measures `Cargo.lock`, and no
  dependency version, feature or profile knob is proposed here. (The `[profile.*]` settings in
  the workspace manifest are third-party-oriented and are therefore *context*, not work items.)
- **The three excluded standalone crates** — `tools/fuzz`, `tools/fuzz/hfuzz`,
  `scripts/updater-compat-check`. Each pins its own graph by design and must not perturb the
  workspace lockfile (`Cargo.toml:29-33`).
- **Non-Rust surfaces** — the Go licence server (`apps/license-server`), the TypeScript UI, the
  Astro website, SQL migrations as such.

**What is not yet decided:** what "optimize" means here — compile time, binary size, dead-code
volume, test wall-clock, or crate-graph hygiene. Round 1 produces the list only. §5 turns the
list into candidate axes; picking one is yours.

---

## 1. The census — 39 crates, measured

`lines` is raw physical `wc -l` over every `*.rs` under each member (blank and comment lines
included) — a size proxy, **not** a complexity measure. `tests` counts `#[test]` +
`#[tokio::test]` attributes found in the tree; it counts attributes, not executed cases, so a
parameterised or macro-generated test may be one attribute and many cases. `t/kl` is test
attributes per 1,000 lines.

| # | package | path | files | lines | % | tests | t/kl |
|---|---|---|---|---|---|---|---|
| 1 | `kasirmu-core` | crates/kasirmu-core | 321 | 151,425 | 33.3 | 3,839 | 25.4 |
| 2 | `kasirmu-bridge` | crates/kasirmu-bridge | 142 | 73,726 | 16.2 | 1,402 | 19.0 |
| 3 | `kasirmu-mobile` | apps/mobile-tauri | 116 | 39,016 | 8.6 | 676 | 17.3 |
| 4 | `kasirmu-cloud` | apps/cloud-server | 65 | 31,071 | 6.8 | 405 | 13.0 |
| 5 | `kasirmu-app` | apps/desktop-tauri | 103 | 26,490 | 5.8 | 199 | 7.5 |
| 6 | `platform-sync` | platform/sync | 34 | 20,005 | 4.4 | 448 | 22.4 |
| 7 | `kasirmu-api` | crates/kasirmu-api | 42 | 18,408 | 4.0 | 329 | 17.9 |
| 8 | `platform-core` | platform/core | 29 | 14,004 | 3.1 | 410 | 29.3 |
| 9 | `kasirmu-hal` | crates/kasirmu-hal | 75 | 11,586 | 2.5 | 357 | 30.8 |
| 10 | `kasirmu-payment` | crates/kasirmu-payment | 32 | 8,262 | 1.8 | 236 | 28.6 |
| 11 | `foundation` | foundation | 20 | 7,198 | 1.6 | 455 | 63.2 |
| 12 | `kasirmu-cli` | crates/kasirmu-cli | 25 | 6,806 | 1.5 | 134 | 19.7 |
| 13 | `kasirmu-plugin` | crates/kasirmu-plugin | 13 | 4,778 | 1.0 | 184 | 38.5 |
| 14 | `kasirmu-lan` | crates/kasirmu-lan | 7 | 4,100 | 0.9 | 70 | 17.1 |
| 15 | `qris-core` | crates/qris-core | 16 | 3,964 | 0.9 | 45 | 11.4 |
| 16 | `platform-kernel` | platform/kernel | 12 | 3,832 | 0.8 | 130 | 33.9 |
| 17 | `platform-startup` | platform/startup | 10 | 3,483 | 0.8 | 81 | 23.3 |
| 18 | `kasirmu-security` | crates/kasirmu-security | 15 | 2,674 | 0.6 | 94 | 35.2 |
| 19 | `modules-inventory` | modules/inventory | 10 | 2,470 | 0.5 | 83 | 33.6 |
| 20 | `modules-currency` | modules/currency | 10 | 2,104 | 0.5 | 88 | 41.8 |
| 21 | `kasirmu-reporting` | crates/kasirmu-reporting | 12 | 2,066 | 0.5 | 81 | 39.2 |
| 22 | `kasirmu-lua` | crates/kasirmu-lua | 6 | 2,007 | 0.4 | 68 | 33.9 |
| 23 | `modules-sales` | modules/sales | 11 | 1,779 | 0.4 | 50 | 28.1 |
| 24 | `kasirmu-notification` | crates/kasirmu-notification | 10 | 1,711 | 0.4 | 33 | 19.3 |
| 25 | `kasirmu-media` | crates/kasirmu-media | 13 | 1,656 | 0.4 | 29 | 17.5 |
| 26 | `kasirmu-local-api` | crates/kasirmu-local-api | 2 | 1,464 | 0.3 | 18 | 12.3 |
| 27 | `kasirmu-logging` | crates/kasirmu-logging | 10 | 1,371 | 0.3 | 50 | 36.5 |
| 28 | `modules-loyalty` | modules/loyalty | 7 | 1,214 | 0.3 | 39 | 32.1 |
| 29 | `modules-tax` | modules/tax | 8 | 1,121 | 0.2 | 62 | 55.3 |
| 30 | `modules-staff` | modules/staff | 7 | 989 | 0.2 | 52 | 52.6 |
| 31 | `modules-reporting` | modules/reporting | 8 | 893 | 0.2 | 26 | 29.1 |
| 32 | `kasirmu-crypto` | crates/kasirmu-crypto | 2 | 795 | 0.2 | 21 | 26.4 |
| 33 | `modules-crm` | modules/crm | 7 | 686 | 0.2 | 27 | 39.4 |
| 34 | `modules-terminal` | modules/terminal | 7 | 667 | 0.1 | 30 | 45.0 |
| 35 | `modules-settings` | modules/settings | 7 | 647 | 0.1 | 21 | 32.5 |
| 36 | `modules-kitchen` | modules/kitchen | 3 | 247 | 0.1 | 8 | 32.4 |
| 37 | `modules-purchasing` | modules/purchasing | 3 | 243 | 0.1 | 9 | 37.0 |
| 38 | `modules-giftcards` | modules/giftcards | 3 | 233 | 0.1 | 8 | 34.3 |
| 39 | `modules-promotions` | modules/promotions | 3 | 230 | 0.1 | 8 | 34.8 |
| | **total** | | **1,223** | **455,174** | **100** | **10,297** | **22.6** |

Reproduce: the command in the appendix. Measured 2026-09-25 on branch `0.0.40`.

### Group totals

| group | crates | files | lines | % | tests |
|---|---|---|---|---|---|
| `crates/*` (incl. `qris-core`) | 17 | 743 | 296,799 | 65.2 | 6,990 |
| `apps/*` (cloud, desktop, mobile) | 3 | 284 | 96,577 | 21.2 | 1,280 |
| `platform/*` (core, kernel, startup, sync) | 4 | 85 | 41,324 | 9.1 | 1,069 |
| `foundation` | 1 | 20 | 7,198 | 1.6 | 455 |
| `modules/*` | 14 | 91 | 13,276 | 2.9 | 503 |

---

## 2. Cross-check against the repo's own counter — and the 3-file gap

`stats.json` (regenerated today, `0e39fc288`) reports Rust at **1,235 files / 455,869 lines**
repo-wide; the walk in §1 totals **1,223 / 455,174**. The three excluded standalone crates
account for **9 files / 568 lines** of that (`tools/fuzz` 7/399,
`scripts/updater-compat-check` 2/169, `tools/fuzz/hfuzz` 0/0).

That leaves **3 files / 127 lines unattributed**. `stats.json` is not stale, so the gap is a
counting-rule difference or a mid-flight edit by a concurrent session in this shared checkout.
**Not chased further** — it is 0.03% of volume and cannot change any ranking below. Flagged so
the two numbers are never quoted as if they were the same instrument.

---

## 3. What the list says — four readings, all from the census alone

**F1 — Volume is concentrated, and one crate is a third of it.** `kasirmu-core` is 33.3% of
our Rust. The top five are 70.7%; the top ten are 86.6%. Any crate-level optimization that
does not touch `kasirmu-core` is working on at most two thirds of the surface, and probably
less: the bottom 29 crates together are 13.4%.

**F2 — Tests are the majority of our Rust, and they own the largest compile units.** 476 files
matching `*_tests.rs` or `*/tests/*.rs` hold **240,257 lines — 52.8%** of everything in §1;
production code is 214,917 lines (47.2%). The nine largest single files in the workspace are
all test files:

| file | lines |
|---|---|
| `crates/kasirmu-core/src/db/sales_tests.rs` | 4,933 |
| `crates/kasirmu-core/src/db/kds_tests.rs` | 3,784 |
| `crates/kasirmu-core/src/migrations_tests.rs` | 3,465 |
| `apps/desktop-tauri/src/commands/topology/topology_command_tests.rs` | 2,895 |
| `apps/cloud-server/src/sync_api_tests.rs` | 2,642 |
| `platform/sync/src/queue_tests.rs` | 2,623 |
| `crates/kasirmu-core/src/db/products_tests.rs` | 2,586 |
| `apps/desktop-tauri/src/commands/registration_gate_tests.rs` | 2,500 |
| `crates/kasirmu-bridge/src/pos_tests.rs` | 2,399 |

Read the consequence plainly: whatever makes the workspace slow to compile is more likely to
be sitting in a test module than in production code. That inverts the usual instinct, which is
to look at `src/` and never at `*_tests.rs`.

**F3 — The largest production files are the obvious split candidates, if splitting is the chosen
axis.** Top of the non-test list:

| file | lines |
|---|---|
| `crates/kasirmu-api/src/pg.rs` | 2,904 |
| `crates/kasirmu-bridge/src/pos.rs` | 2,339 |
| `crates/kasirmu-bridge/src/staff.rs` | 1,692 |
| `platform/sync/src/queue.rs` | 1,563 |
| `apps/mobile-tauri/src/commands/pos.rs` | 1,543 |
| `crates/kasirmu-bridge/src/auth.rs` | 1,527 |
| `apps/desktop-tauri/src/lib.rs` | 1,464 |
| `crates/kasirmu-bridge/src/settings.rs` | 1,450 |
| `crates/kasirmu-core/src/subscription.rs` | 1,309 |
| `crates/kasirmu-bridge/src/data.rs` | 1,270 |

**F4 — The module tier is a rounding error, and four of it are stubs.** All 14 `modules/*`
crates are 2.9% of volume (13,276 lines). Four of them — `kitchen` (247), `purchasing` (243),
`giftcards` (233), `promotions` (230) — share the same shape: three files, ~8 test attributes,
the "planned verticals" stubs the workspace manifest registers ahead of implementation
(`Cargo.toml:76-77`). No crate-level optimization is justified by this tier on size grounds.

**Test density is uneven and worth one look, later.** `foundation` runs 63.2 test attributes per
1k lines; `modules-tax` 55.3, `modules-staff` 52.6. At the other end, `kasirmu-app`
(desktop-tauri) runs **7.5** — 199 attributes across 26,490 lines, the lowest of the ten
largest crates, and roughly a quarter of `kasirmu-core`'s density. That is a coverage signal,
not a performance one, and it does not by itself mean anything is wrong: a Tauri shell is
largely command wiring, which resists unit testing. Noted, not acted on.

---

## 4. What this census does NOT tell us — no instrument was run _(partially closed by §10)_

Everything below is unmeasured. It is listed so that no one mistakes §1 for evidence about it.

| claim nobody has earned yet | instrument that would earn it |
|---|---|
| which crates are slow to compile | `cargo build --timings` (per-crate wall clock), or `cargo +nightly -Z timings` |
| which crates cost binary size | `cargo bloat --release` (needs install), or `cargo build --release` + `size` on the artifact |
| how much of our code is unreachable | `cargo-udeps` (nightly) for deps; `#[warn(dead_code)]` counts for our own — not run |
| fan-in / fan-out between our crates | `cargo tree -e normal --invert <crate>` per crate |
| how much is behind feature flags | per-crate `[features]` read + `cargo tree -f` |
| test wall-clock per crate | `cargo test -p <crate> -- --report-time`, or `cargo nextest run` (per-test timing) |
| whether any crate is a dependency cycle | `cargo tree` / a cycle check — not run |

**Updated 2026-09-25 — §10 earned three of these rows and partially earned two.** Fan-in/fan-out
and the cycle check are now measured (there are **zero** cycles); the test wall-clock row has a
measured stated-sleep floor. Compile time, binary size and dead-code volume are still unearned.
See §10C for the row-by-row status and §10D for why no build was run.

Build profiles, for context only — not a work item:
`[profile.release]` is `opt-level = 3`, `lto = "thin"`, `codegen-units = 8`,
`strip = "symbols"`, `overflow-checks = true` (`Cargo.toml:209-214`);
`[profile.release.package.kasirmu-app]` overrides to `codegen-units = 1`, `opt-level = "s"`,
`strip = true` (`:221-224`); `[profile.dev]` is `opt-level = 0`, `incremental = true`,
`codegen-units = 256` with `debug = "line-tables-only"` (`:226-238`, the 413.5 MB Android
debug `.so` measurement is recorded there); `[profile.test]` and `[profile.tdd]` inherit from
dev (`:261-278`).

---

## 5. Candidate axes — unfunded, pick one

Each is stated with the instrument that decides whether it is worth doing. **None is approved.**

| | axis | what it would do | deciding instrument | first thing to measure |
|---|---|---|---|---|
| **A** | **Compile time** | Split or feature-gate the hot compile units (F2, F3) so an incremental build touches less | `cargo build --timings` | per-crate wall clock on a cold then warm build |
| **B** | **Test-suite wall clock** | Attack the 52.8% (F2) — the largest test modules are also the slowest to compile and link | `cargo nextest run` / `-- --report-time` | per-crate test time vs. LOC, to see if size predicts time |
| **C** | **Dead / unreachable code** | Delete unused `pub` items and decide what to do with the four stub modules (F4) | `dead_code` warnings + `cargo-udeps` | warning inventory per crate |
| **D** | **Crate-graph hygiene** | Reduce fan-in to `kasirmu-core`, break cycles, move what does not belong | `cargo tree --invert` | the actual edge list between our 39 crates |
| **E** | **Binary size** | Act on F3 and the release profile for the two Tauri shells | `cargo bloat` | release artifact size per app, before/after |

**My read, offered not imposed:** A and B are the only two with a plausible order-of-magnitude
payoff, because both attack the same 52.8% — tests — from different ends, and F2 says that is
where the mass is. C is cheap and satisfying but the module tier is 2.9%, so its ceiling is low
unless the real dead code is in `kasirmu-core`. D is architectural and slow to verify. E is
bounded by the shells and is the only one with a user-visible number at the end. If you want
the largest measured effect per unit of risk, fund **B first**, with `--timings` run once to
confirm the guess rather than trust it.

---

## 6. Rules for whichever phase gets funded

- **Fence:** not set yet — this round is doc-only, nothing was edited. The funded phase names
  its files explicitly here before any edit, and the fence widens only by a decision recorded
  in this file.
- **Commit prefixes** (one per area touched; a single-crate prefix would misattribute):
  `perf(kasirmu-core):` · `perf(kasirmu-bridge):` · `perf(mobile-tauri):` ·
  `perf(desktop-tauri):` · `perf(cloud-server):` · `perf(platform-sync):` · `test(<crate>):` ·
  `chore(cargo):` for manifest-only edits.
- **Acceptance must be a command that was run**, with its output quoted in the section that
  closes the phase — per the repo rule that `done-todo-*` is earned only when the acceptance
  command ran and passed. "Faster" without a before/after number does not close a phase.
- **Version is locked at 0.0.40.** No manifest edit in this todo touches a version number.

---

## Appendix — reproduce the census

```bash
# per-crate: files, lines, test attributes
for d in crates/* modules/* platform/* foundation apps/cloud-server apps/desktop-tauri apps/mobile-tauri; do
  [ -f "$d/Cargo.toml" ] || continue
  pkg=$(grep -m1 '^name *=' "$d/Cargo.toml" | cut -d'"' -f2)
  n=$(find "$d" -name '*.rs' -type f | wc -l)
  l=$(find "$d" -name '*.rs' -type f | xargs cat | wc -l)
  t=$(grep -rn '#\[test\]\|#\[tokio::test\]' "$d" --include='*.rs' | wc -l)
  echo "$pkg|$d|$n|$l|$t"
done | sort -t'|' -k4 -rn

# largest files, all and production-only
find crates modules platform foundation apps/cloud-server apps/desktop-tauri apps/mobile-tauri \
  -name '*.rs' -type f | xargs wc -l | grep -v ' total$' | sort -rn | head -20

# test volume
find crates modules platform foundation apps/cloud-server apps/desktop-tauri apps/mobile-tauri \
  \( -name '*_tests.rs' -o -path '*/tests/*.rs' \) | xargs cat | wc -l
```

Caveats carried by the numbers: `lines` includes blank and comment lines; `tests` counts
attributes rather than executed cases; both were taken in a shared checkout where another
session may have been editing, so a re-run on a quiet tree can differ by a few hundred lines.

---

## 7. Scale-review journal — round 2 (2026-09-25)

**Method.** Read-only review, one crate cluster at a time, over: `kasirmu-core` (db layer and
non-db logic audited separately), `kasirmu-bridge`, `apps/cloud-server` + `kasirmu-api`, the two
Tauri shells (`apps/desktop-tauri`, `apps/mobile-tauri`), and `platform/*`. Focus classes, as
ordered: algorithmic complexity, unnecessary allocations/clones, blocking or unbatched I/O and
DB queries, missing pagination / unbounded caching, lock contention, error handling,
non-idiomatic Rust.

**Provenance legend.** ✔ = I re-read the cited lines on this date and the code matches the
entry. ◦ = the entry carries line references produced by its audit pass; spot-check pending.
No finding below was written from recollection, and **no crate code has been changed**.

**Coverage gap (stated, not hidden):** the pass over the support crates (`kasirmu-hal`,
`-payment`, `-cli`, `-plugin`, `-lan`, `qris-core`, `-security`, `-reporting`, `-lua`,
`-notification`, `-media`, `-local-api`, `-logging`, `-crypto`), the 14 `modules/*` verticals
and `foundation` **did not run** — the audit agent for that cluster died on an API rate limit
mid-flight. No entry below comes from those crates, and their absence from this journal is not
evidence of cleanliness. That pass is the first open item of round 3.

### High — likely to bite within months as data and users grow

**O-H01 · kasirmu-core — popularity recomputed per sold line, six queries each** —
✅ **PAID 2026-10-21.** `Store::recompute_popularity_batch` (`db/popularity.rs`), called once
from `complete_sale` (`db/sales_lifecycle.rs:627-636`), replaces the per-line loop.
`crates/kasirmu-core/src/db/sales_lifecycle.rs:602-606` ✔
After every checkout, `complete_sale` walks the sale's lines and calls `recompute_popularity`
per SKU; each call runs six separate queries (`popularity.rs:659-663` — `sale_day_counts`,
`sale_distinct_transactions`, two `activity_day_counts`, plus `sku_means`' reads), each a
`sale_lines ⋈ sales` scan. This is the hottest write path in the product, so cost grows with
cart size on every sale. *Fix:* recompute all affected SKUs in one grouped pass keyed by the
sale's line set, or move the refresh onto a debounced/async queue.

**O-H02 · kasirmu-core — catalog list is unbounded and its image join blows up on placeholder
count** — `crates/kasirmu-core/src/db/products_crud.rs:22-41` ✔ · **PAID** (`91ace97de`). Chunked image lookups in `attach_images` into fixed-size batches of 250, eliminating unbounded SQL string allocation and SQLite variable number overflow on large catalogs. See §11BS.

**O-H03 · kasirmu-core — offline-queue drain pays one fsync per item** —
`crates/kasirmu-core/src/sync_client.rs:86-105` ✔. ✅ **PAID** (re-verified at HEAD 2026-10-21:
`Store::mark_offline_synced_batch` exists at `db/offline.rs:298` with a test at `offline_tests.rs:302`).
Fixed: `apply_sync_outcomes` wraps all outcome transitions into a single transaction in autocommit mode, reducing N disk fsyncs during queue drain to 1. Added `Store::mark_offline_synced_batch`. Verified with unit tests in `offline_tests.rs` and `sync_client_tests.rs`.

**CORRECTION 2026-10-22 (audit): the MECHANISM sentence above names the wrong collaborator.** The fsync
win comes from the OUTER transaction (`sync_client.rs:94-99` opens one `unchecked_transaction` and
commits once), **not** from `mark_offline_synced_batch`. The loop inside still calls the plain
`mark_offline_synced` per item (`sync_client.rs:117`), and `mark_offline_synced_batch` itself has **no
non-test caller outside that wrapping** — `daemon.rs`/`lib.rs` use it, but the path this entry is about
does not. The fix is real and PAID; the credit line was wrong. Worth keeping because a future reader who
"optimises" the loop to call `mark_offline_synced_batch` would change nothing.

**O-H04 · kasirmu-core — a fresh `reqwest::Client` per sync HTTP call** —
`crates/kasirmu-core/src/sync_client.rs:400-420` ✔. ✅ **PAID** (re-verified at HEAD 2026-10-21:
`shared_sync_http_client()` at `sync_client.rs:430`, called from `:449` and `:610`).
Fixed: introduced static pooled `shared_sync_http_client()` via `OnceLock<reqwest::Client>` across `send_items_to_server`, `ack_memo_on_server`, `push_memos_to_server`, `fetch_active_memos_from_server`, `qris_charge_on_server`, and `qris_status_from_server`, retaining keep-alive and connection pool reuse across sync cycles and polls.

**O-H05 · kasirmu-bridge — staff screen costs 2N+2 queries and the whole roster** —
`crates/kasirmu-bridge/src/staff.rs:342-369` ✔. Fixed: added batched accessors `Store::list_user_profiles_map`, `Store::list_assignments_map`, and `Store::list_staff_codes_map`, replacing 3N queries across users with 3 single indexed queries and constant-time in-memory map joins. Verified with `staff_tests.rs` (132/132 passed).

**O-H06 · kasirmu-bridge — catalog import probes existence per row inside one long
transaction** — `crates/kasirmu-bridge/src/data.rs:505-666` ✔. Fixed: pre-fetched `HashSet` of existing SKUs/categories/sales/customers/users via single index queries, hoisted RFC-3339 timestamp `now`, and eliminated `val.clone()` via owned payload iteration in both `gate_import_product_batch`/`gate_import_user_batch` and `import_data`. Verified with `data_tests.rs` (79/79 passed).

**O-H07 · kasirmu-bridge — the whole offline queue goes up in one HTTP call** —
`crates/kasirmu-bridge/src/sync.rs:580` ✔. Fixed: looped push in bounded batches of up to `DEFAULT_MAX_OUTBOX_BATCH_ITEMS` (100) using `Store::list_pending_offline_for_push_bounded` until queue drains, handling auth-token refresh across batches. Verified with unit test `sync_run_scoped_drains_large_backlog_in_bounded_batches` in `sync_tests.rs`.

**O-H08 · kasirmu-bridge — the "batch" track-serial lookup runs a full join per SKU** —
`crates/kasirmu-bridge/src/products.rs:201-222` ✔. ✅ **PAID** (re-verified at HEAD 2026-10-21:
`Store::get_products_track_serial_batch` at `db/products_crud.rs:830`).
Fixed: added `Store::get_product_track_serial` and `Store::get_products_track_serial_batch` in `products_crud.rs` executing direct `SELECT sku, track_serial FROM products WHERE sku IN (...)` without wide 8-table joins, and updated `run_get_product_track_serial_batch` and `get_product_track_serial` in `kasirmu-bridge`. Verified in `products_tests.rs`.

**O-H09 · cloud-server — plan middleware queries the DB on every sync request** —
✅ **PAID 2026-10-21.** `PlanCache` (`sync_store/plan_cache.rs`): 5s TTL, 10k cap with
nearest-expiry eviction, `Ok(None)` cached, **errors never cached and never converted to
`Ok(None)`**. `plan_middleware` reads through `get_or_load`; the 500 arm is byte-identical.
`apps/cloud-server/src/sync_api.rs:236-242` ◦
`plan_middleware` runs on every `/api/sync/*` request; `get_tenant_plan`
(`sync_store/tenant.rs:34-46`) is a pool checkout + transaction + `set_config` GUC + SELECT +
rollback — four round trips per request, uncached, so DB load scales with request rate, not
tenant churn. *Fix:* short-TTL per-tenant plan cache.

**O-H10 · cloud-server — conflict detection does ~10 round trips per pushed item** —
✅ **PAID 2026-10-21.** One detection pass per PAGE: `SyncStore::detect_conflicts` opens one
transaction, sets the RLS GUC once, and answers the whole page with chunked `ANY(...)` reads
and `UNNEST` writes. ~13 round trips/item → **7 per 500-item page**. Decision logic extracted
to one `decide()` shared by both paths.
`apps/cloud-server/src/sync_store.rs:178-200` ◦
Per item, `detect_conflict` (`sync_store/conflicts.rs:239-297`) runs `load_entity_vector` +
`load_entity_payload` + `save_entity_vector`, each with its own pool checkout + transaction +
GUC — one 500-item push ≈ 5,000 round trips. *Fix:* hoist one connection/transaction around
the batch and read/write vectors with `IN (…)` statements.

**O-H11 · kasirmu-api — one product SELECT per sale line inside the sale transaction** —
✅ **PAID 2026-10-21.** One `WHERE tenant_id = $1 AND sku = ANY($2::text[])` at
`pg/sales.rs:146-147` resolves the whole receipt before the loop, which now does a
`HashMap` lookup instead of a `query_opt`.
`crates/kasirmu-api/src/pg/sales.rs:117` ◦ — **RE-ANCHORED 2026-10-21:** the cited
`pg.rs:1712-1727` no longer exists; `pg.rs` was split into a `pg/` directory and the query,
verbatim the one described below, is now at `pg/sales.rs:117`. Re-verified live.
Every sale line issues its own `SELECT … FROM products WHERE tenant_id = $1 AND sku = $2`, so a
30-line receipt costs 30 round trips and holds the pooled connection and row locks
proportionally longer. *Fix:* resolve all SKUs in one `WHERE sku = ANY($2)` before the insert
loop.

**O-H12 · kasirmu-api — the products endpoint is unbounded with a correlated subquery per
row** — ✅ **PAID 2026-10-21, both halves.** `list_products_page` does keyset paging on
`(name, sku)` with `DEFAULT_PRODUCT_PAGE_LIMIT = 100` / `MAX_PRODUCT_PAGE_LIMIT = 500`, and the
reply ALWAYS carries `has_more` + `next_after` (derived by fetching one row PAST the page, not
by `len == limit`). The correlated subquery is replaced by
`LEFT JOIN LATERAL (...) ON TRUE` — a grouped join was deliberately rejected because it has no
`item_id` predicate and would aggregate the whole table per page on a catalogue walk.
`crates/kasirmu-api/src/pg/products.rs:312` ◦ — **RE-ANCHORED 2026-10-21:**
`pg.rs:1332-1345` no longer exists after the `pg/` split; `list_products` is now
`pg/products.rs:312` and still takes no limit/bound parameter, and the file's own comment at
`:181` says so in as many words ("`list_products` has no LIMIT"). Re-verified live.
`GET /api/v1/products` has no LIMIT/OFFSET and `PRODUCT_SELECT` (`pg.rs:1038`) adds a
correlated `SELECT SUM(ss.qty) FROM stock_summary` per row — response body and query cost both
grow linearly with catalog size. *Fix:* keyset pagination; replace the correlated subquery with
a grouped `LEFT JOIN`.

**O-H13 · kasirmu-api — synchronous file I/O inside async handlers** —
✅ **PAID 2026-10-21.** All five blocking sites in `routes/images.rs` converted to `tokio::fs`
(`:87` `store_image_atomic` is now `async fn`, its call site awaited at `:151`; reads at `:368`
and `:458`). `crates/kasirmu-api/src/routes/images.rs:351` ◦
`std::fs::read` in the image route (and `std::fs::write`/`rename` at `:93-94`, read again at
`:441`) blocks a tokio worker; a slow volume stalls every other request on that worker thread.
*Fix:* `tokio::fs` or `spawn_blocking`.

**O-H14 · mobile — product list is an N+1 over tax rates with an unbounded payload** —
**HALF PAID 2026-10-21** — the N+1 is gone; the unbounded payload is NOT.
`apps/mobile-tauri/src/commands/products.rs:129-165` ◦ — **SPLIT 2026-10-21 after re-reading at
HEAD.** `map_products_to_dtos` (`:146`) now does ONE `get_product_tax_rates_batch(&skus)` and
says so in as many words ("PROD-12/O-H14: batch-load tax rates for all products in one query,
replacing the N+1 per-product lookup"). The only surviving per-product call is
`map_pwd_to_dto` (`:225`), which maps a SINGLE product and is correctly one lookup. **So the
N+1 half of this entry is closed and the sentence below is stale for it.** What remains is the
second half: `list_products` (`:107`), `list_products_scoped` (`:401`) and
`list_warehouse_products_scoped` (`:420`) still call unpaged core listers
(`list_products` / `list_warehouse_products` in `db/products_crud.rs:47` / `:108`), so the IPC
payload is still linear in catalog size. Read the rest of this entry as the payload half only.
`map_products_to_dtos` calls `get_product_tax_rates` per product, and its callers
(`list_products`, `list_products_scoped`, `list_warehouse_products_scoped`) load the whole
catalog with no LIMIT — N+1 queries plus one IPC payload linear in catalog size. *Fix:* one
grouped tax-rate query; paginate the list commands.

**O-H15 · mobile — sales history materialises every sale in the tier window** —
`apps/mobile-tauri/src/commands/history.rs:58-82` ✔ · **PAID** (`badd10ee5`). Pushed down `LIMIT` and `OFFSET` pagination to SQLite via `Store::list_sales_with_history_cap_bounded` across core, bridge, and mobile. See §11BR.

**O-H16 · desktop — every KDS transition rebuilds the whole queue snapshot** —
`apps/desktop-tauri/src/commands/kds.rs:112-130` ✔. Fixed: indexed existing active tickets in `refresh_kds_queue_cache` to reuse cached line items and station routing for all unchanged orders, and passed `dirty_order_id` so that only the modified ticket is re-queried during item bumps. Reduced bridge round trips during order transitions and line bumps from $O(\text{active tickets})$ to $O(1)$. Verified with `kds_lan_live` test suite in `kasirmu-app`.

**O-H17 · mobile — every checkout loads the subscription and verifies RSA under the global DB
mutex** — ✅ **PAID 2026-10-21, by releasing the lock rather than caching.** The LOAD stays
under the guard; `verify_signature` + `enforce_pos_writable` now run AFTER it is released, at
both sites. ~197 us of held-mutex time removed per checkout in release (2,563 us in debug) with
**zero change to what is accepted**. A cache was tried and rejected — see §11AO/§11AP.
The behavioural note, stated rather than hidden: a revocation landing in the microseconds
between read and check no longer pre-empts THAT checkout; the next command sees it.
⚠️ **A cache was REJECTED 2026-10-21; see §11AO and §11AP for the corrected reasoning.**
**MY EARLIER "licence bypass" CALL WAS WRONG** and is retracted: the Premium-through-sentinel
result came from a deliberate `#[cfg(debug_assertions)]` short-circuit at
`crates/kasirmu-core/src/license_verification/crl.rs:185-188`, documented at `:178-184`, which
accepts the sentinel for ANY payload in debug builds only. Release rejects a paid sentinel at the
base64 decode (`InvalidSubscriptionSignature`, symbol 95 = the `_` of `BOOTSTRAP_FREE`). The
invariant IS pinned — by `sentinel_does_not_carry_a_paid_tier`
(`subscription_tests.rs:198-213`), whose release arm asserts the rejection and whose debug arm
deliberately asserts the permissive legacy behaviour. Two protecting tests exist
(`license_verification_tests.rs:75` and that one). **The RSA cost stands and is real.**
`apps/mobile-tauri/src/commands/pos.rs:840-846` and
`apps/mobile-tauri/src/commands/pos/checkout.rs:662-669` ◦ — **RE-ANCHORED 2026-10-21:** the cited
`pos.rs:993-1006` no longer exists. The block now sits at TWO sites, both inside
`state.db.lock().await`: the main checkout (`pos/checkout.rs:662-669`) and the shortfall-retry
command (`pos.rs:840-846`). `verify_signature` is `crates/kasirmu-core/src/subscription.rs:274`,
and it performs a real RSA verify except for the `BOOTSTRAP_FREE` sentinel short-circuit at `:291`.
There is NO cache today: `SubscriptionLoader::load_verified_subscription`
(`entitlements.rs:323-355`) loads and verifies on every call. Re-verified live.
Each checkout (and shortfall retry) takes the process-wide DB mutex, loads
`TenantSubscription::load`, and runs `verify_signature` (RSA-2048), then re-acquires the same
mutex for settlement — heavy CPU under the global lock on the hottest path. *Fix:* cache the
verified subscription keyed by row version; settle under one acquisition.

**O-H18 · platform/sync — full stock-summary rebuild per backlog page** —
✅ **PAID 2026-10-21 (hoist only; the page cap is NOT done).** The rebuild is gone from
`apply_pulled_page` and happens once after the pull loop, OR-folding "did ANY page carry a
movement" so an earlier movement page is not lost when the last page has none.
`platform/sync/src/pg_daemon.rs:388-389`, `:844` ◦
The PG pull loop pages with no page cap, and any page containing a `stock.movement` triggers
`rebuild_stock_summary()` over the entire delta ledger — a large backlog costs
O(pages × all movements) inside one tick. *Fix:* cap pages per tick with a persisted cursor and
rebuild once after all pages (or make the rebuild incremental).

**O-H19 · platform/sync — the SQLite daemon push is unbatched** —
✅ **PAID 2026-10-21.** Both call sites route through
`build_batches(&pending, MAX_BATCH_BYTES)` via a new `push_batches`; the 401 retry reuses the
SAME split rather than re-reading the queue (re-reading could push items that arrived mid-tick).
`platform/sync/src/daemon_tick.rs:267` ◦
`transport.push_items(&pending)` POSTs the whole pending vector in one request, while
`SyncEngine` batches at 64 KB — as the queue backs up, body size and the 30 s ceiling are
exceeded, the cycle fails, and the queue grows further. *Fix:* route through
`build_batches(&pending, MAX_BATCH_BYTES)`.

**O-H20 · platform/sync — PG transport does one network round trip per item** —
✅ **PAID 2026-10-21.** One multi-row `INSERT` per 1,000-row chunk inside the SAME
transaction (5,000 items = 5 statements). Along the way this closed a pre-existing DEFECT at
HEAD: the per-item statement emitted `($1,$2,$3,'pending',$4..$7)` with seven binds, so
`retry_count` received the `last_error` value and `origin_terminal_id` was never bound —
PostgreSQL rejects it with "there is no parameter $8". Dead code, no live test ever ran it.
`platform/sync/src/pg_transport.rs:308-336` ◦
Per item, an `INSERT INTO offline_queue …` inside a single transaction — a 5,000-item drain is
5,000 sequential round trips holding the transaction (and its locks) open for minutes. *Fix:*
multi-row `INSERT … VALUES (…), (…)` on a prepared statement.

**O-H21 · platform/sync — apply loop: one autocommitted UPDATE per item while holding the DB
mutex, and `zip` silently drops items** — `platform/sync/src/daemon.rs:214-270`, `lib.rs` ✔ · **PAID** (`a5797e020`). Batched accepted push outcomes into a single transaction via `mark_synced_batch` and preserved length-mismatch diagnostics. See §11BT.

**O-H22 · platform/core — the process-wide store-DB mutex is held across migrations** —
`platform/core/src/database/manager.rs:73-87` ✔. Fixed: scoped global `store_dbs` mutex to map lookup and insert, running `open_or_create_connection` and migrations outside the global lock, and serialized same-store initialization via per-store init locks. Verified with concurrent opening tests in `manager_tests.rs`.

### Medium — likely to bite within years

**O-M01 · kasirmu-core — `recompute_all_popularity` re-plans one UPDATE per SKU** —
`crates/kasirmu-core/src/db/popularity.rs:963-978` ✔. Fixed: hoisted `tx.prepare_cached("UPDATE products SET popularity_score = ?1 WHERE sku = ?2")` above the SKU update loop, eliminating statement recompilation for each catalog item. Verified in `popularity_tests.rs`.

**O-M02 · kasirmu-core — popularity scoring re-reads settings and re-parses JSON per
point** — `crates/kasirmu-core/src/db/popularity.rs:415-434` ✔. Fixed: introduced `all_category_means` helper reading and parsing the `CATEGORY_MEANS` JSON blob once before the points loop into a `HashMap<String, (f64, f64, f64)>`, replacing sequential database reads and JSON parsing per point with constant-time in-memory lookups. Verified in `popularity_tests.rs`.

**O-M03 · kasirmu-core — pending-queue listers are unbounded** —
`crates/kasirmu-core/src/db/offline.rs:572-589` ✔. Fixed: added `Store::list_pending_offline_for_push_bounded` and `Store::list_pending_offline_for_tenant_for_push_bounded` executing `ORDER BY priority ASC, created_at ASC, id ASC LIMIT ?1` directly in SQLite. Replaced whole-table loading and post-hoc truncation in `platform/sync` daemon loops (`daemon.rs`, `pg_daemon.rs`), `kasirmu-bridge` offline sync, and mobile sync commands, ensuring bounded memory consumption and instant priority ordering during large offline backlog drains. Verified in `offline_tests.rs` and `daemon_tests.rs`.

**O-M04 · kasirmu-core — offline idempotency probe substring-scans every payload** —
`crates/kasirmu-core/src/db/offline.rs:561-567` ◦. `instr(payload, …)` over all pending rows,
per sale, on the checkout path. *Fix:* indexed `sale_id` column and equality probe.

**RE-VERIFIED 2026-10-22 — STILL OPEN, but the cited location is WRONG.** The claim lives at
`crates/kasirmu-core/src/db/offline/enqueue.rs:502-515` (`has_pending_outbox_row_for_sale`); the quoted
`offline.rs:551-564` is `delete_offline_item_for_tenant` and has no `instr`. Real caller:
`platform/startup/src/event_handlers.rs:95-97`. **MEASURED query plan:**
`SEARCH offline_queue USING INDEX idx_offline_queue_status (status=?)` — an index RANGE over EVERY
pending row, `instr`-scanning each `payload` in turn. This is worth more than the entry implies: the
cost is proportional to the whole pending backlog, not to the sale, and every settlement pays it.

**✅ CLOSED 2026-10-22 — measured and DECLINED (§11BZ). The plan is real; the cost is not.**

20,000 pending rows at ~400-byte payloads, 100 probes: **1.6955 ms total, ~17 µs per probe.** At any
scale this probe will meet, that is invisible beside the settlement transaction it runs inside. The
prescribed fix (nullable `sale_id` + migration + generated `init.pg.sql` re-sync + backfill + both writers)
would buy microseconds and cost a schema change — and `enqueue.rs:489-501` documents that keying on the
JSON string is DELIBERATE, so two writers with different JSON shapes cannot create a duplicate row. A
`sale_id` column is the better data model, but it is a data-model change, not a performance fix.
**This entry was ranked Medium and read as a live hot-path defect. It is neither hot nor a defect.**

**O-M05 · kasirmu-core — tax-rate validation is a per-id round trip** —
`crates/kasirmu-core/src/db/tax/assignments.rs:26-34` ✔. Fixed: replaced sequential per-id `get_tax_rate` queries with a single batched `IN (...)` validation query in `ensure_active_tax_rate_ids`, and hoisted `prepare_cached` for junction insert loops in `set_product_tax_rates` and `set_category_tax_rates`. Verified in `tax_tests.rs`.

**O-M06 · kasirmu-core — `category_popularity` loads the whole catalog to keep top-N per
category** — `crates/kasirmu-core/src/db/popularity.rs:517-563` ✔. Fixed: replaced whole-catalog materialization with SQL `ROW_NUMBER() OVER (PARTITION BY category_id ORDER BY popularity_score DESC, sku ASC)` filtered by `rn <= ?1`, using the already-computed `cat.product_count` for percentile calculations. Verified in `popularity_tests.rs`.

**O-M07 · kasirmu-core — stock-movement archive commits a transaction per group** —
`crates/kasirmu-core/src/db/products_stock_adjust/movements.rs:93-94` ✔. Fixed: batched item groups into transactions of 50 items (`ARCHIVE_BATCH_SIZE`) and hoisted `prepare_cached` statement preparation across the batch for archive inserts, rollup creations, and live deletions. Verified across all archive tests in `products_tests.rs`.

**O-M08 · kasirmu-core — promotion engine does a per-line DB lookup, twice** —
`crates/kasirmu-core/src/promotion_engine.rs:112-115` and `:167-172` ✔. Fixed: added `Store::get_products_category_batch` in `products_crud.rs` avoiding wide 8-table product joins, batched category resolution for all lines upfront in `compute_checkout_promotions` and `apply_promotion_to_sale`, and memoized category lookups inside `compute_discount` across lines and Buy-X-Get-Y evaluation passes. Verified in `promotions_tests.rs` (44/44 passed).

**O-M09 · kasirmu-core — the embedded RSA public key is re-parsed per verification** —
`crates/kasirmu-core/src/license_verification/crl.rs:86-180` ✔. Fixed: cached parsed RSA public key and `VerifyingKey` with `OnceLock<Result<VerifyingKey<Sha256>, String>>`, eliminating constant PEM re-parsing on every subscription check and CRL verification. Verified with unit tests in `license_verification_tests.rs`.

**O-M10 · kasirmu-core — rate-limiter attempt map grows without bound** —
`crates/kasirmu-core/src/rate_limiter.rs:26`, `:54-61` ✔. Fixed: added `DEFAULT_MAX_TRACKED_USERNAMES` (10,000) capacity ceiling with eviction of oldest unlocked entries under login spray attacks, and replaced unconditional `String` allocation with borrow-keyed lookup (`map.get_mut(username)`) on recurring attempts. Verified with unit tests in `rate_limiter_tests.rs` (34/34 passed).

**O-M11 · kasirmu-core — one `Mutex<redis::Connection>` held across a network round trip** —
`crates/kasirmu-core/src/cache.rs:165`, `:290-294` ◦. All product/inventory cache ops
serialise behind a single blocking Redis call. *Fix:* pooled/multiplexed client.

**RE-VERIFIED 2026-10-22 — STILL OPEN, but DEAD IN THIS BUILD.** The code claim is accurate
(`cache.rs:167` `conn: Mutex<redis::Connection>`, guard held across `cmd("GET").query()` at `:294-295`,
same at `:304-311`), but the entire `redis_cache` module is behind the OPTIONAL `cache-redis` feature and
**nothing in the workspace enables it** — `crates/kasirmu-core/Cargo.toml:41` defines it and no consumer
turns it on. The cost is zero today. **✅ CLOSED 2026-10-22 as NOT APPLICABLE (§11BZ)** — an unfixed defect in
a module no build compiles is not debt; it is a design note. If `cache-redis` is ever enabled this must be
re-opened FIRST, and the pooled-client rewrite done before that feature ships.

**O-M12 · kasirmu-core — location resolver: global mutex per lookup, map never evicted** —
`crates/kasirmu-core/src/location_resolver.rs:48-49`, `:56-58` ✔. Fixed: converted `LOCATION_CACHE` from `Mutex` to `RwLock` to enable non-blocking concurrent reads across threads, and added a capacity ceiling of 1,024 entries (`MAX_CACHED_LOCATIONS`) with TTL eviction on insert. Verified in `location_resolver_tests.rs`.

**O-M13 · kasirmu-core — per-location stock and name queries** —
`crates/kasirmu-core/src/location_resolver.rs:509-521` (also `:275-289`) ✔. Fixed: replaced $2N$ sequential queries in `resolve_location_chain_for_sku` with a single joined query against `stock_summary` and `inventory_locations` over `WHERE id IN (...)`, and batched name lookups in `enrich_bindings`. Verified in `location_resolver_tests.rs`.

**O-M14 · kasirmu-core — CRL re-deserialised and linearly scanned on every gate call** —
`crates/kasirmu-core/src/license_verification.rs:659-668`, `:682-685` ✔. Fixed: introduced pre-indexed `ParsedCrlSets` storing `revoked_tenants`, `revoked_devices`, cleartext `revoked_keys`, and precomputed `revoked_key_hashes` in `HashSet<String>`s with an in-memory `PARSED_CRL_CACHE` (`RwLock<Option<(String, Arc<ParsedCrlSets>)>>`). Replaced repeated JSON deserialization on every gate check with $O(1)$ set lookups. Verified in `license_verification_tests.rs` and `subscription_tests.rs`.

**O-M15 · kasirmu-core — signed payload re-parsed on every entitlement check** —
`crates/kasirmu-core/src/subscription.rs:778-791` (also `:759`) ✔. Fixed: deserialized payload fields (`addons`, `is_trial`, `trial_ends_at`, `features`) via typed target structs avoiding intermediate `serde_json::Value` tree allocations, replaced case-folding `to_lowercase()` String allocations with `eq_ignore_ascii_case`, and parsed `allowed_types_json` via borrowed `Cow<str>`. Verified in `subscription_tests.rs` (155/155 passed).

**O-M16 · kasirmu-bridge — staff role paths are N+1 in three places** —
`crates/kasirmu-bridge/src/staff.rs:915-919` (`role_dto` = 2 queries per role), `:788-792`
(owner gate loads and scans the whole user table to count), `:606-610` (linear role scan per
user) ✔. Fixed: added `Store::all_role_counts_map` in `crates/kasirmu-core/src/db/roles.rs` computing references and holders for all roles in 5 total queries for `list_roles_scoped`, added `Store::count_active_owners` in `crates/kasirmu-core/src/db/staff.rs` eliminating full table materialization in `enforce_role_assignment_policy`, and pre-indexed `role_map` in `list_staff_scoped` replacing linear $O(\text{users} \times \text{roles})$ scanning with $O(1)$ lookups via `to_staff_dto_with_role_name`. Verified across all staff and roles tests in `kasirmu-core` and `kasirmu-bridge`.

**O-M17 · kasirmu-bridge — tax settings read is one query per category** —
`crates/kasirmu-bridge/src/tax.rs:443-450` ✔. Fixed: added `Store::get_category_tax_rates_batch(&category_ids)` in `crates/kasirmu-core/src/db/tax/assignments.rs`, replacing $N$ sequential per-category database queries with a single batched join in `run_list_category_tax_rates`. Verified in `tax_tests.rs` and `tax.rs` tests.

**O-M18 · kasirmu-bridge — KDS chit fan-out is quadratic with per-pair clones** —
`crates/kasirmu-bridge/src/kds.rs:136-147` (dedup via linear scan; `orders.iter().find()` at
`:271`) ✔. Fixed: indexed existing jobs using a `HashSet<(String, String)>` seen set to eliminate $O(N^2)$ linear scanning in `build_kds_chit_jobs`, and indexed orders in a `HashMap<&str, &KdsOrder>` to eliminate per-job linear scans in `try_auto_print_kds_chit_jobs`. Verified in `kds.rs` tests.

**O-M19 · kasirmu-bridge — analytics loads the whole user table for a handful of names** —
`crates/kasirmu-bridge/src/analytics.rs:66-74` ✔. Fixed: added `Store::get_user_display_names_batch(&user_ids)` in `crates/kasirmu-core/src/db/staff.rs`, resolving display names only for active staff members present in the aggregated report rather than materializing the entire global users table into memory. Verified in `analytics.rs` and `staff.rs` tests.

**O-M20 · kasirmu-bridge — `blocking_lock()` on the async session-resolution path** —
`crates/kasirmu-bridge/src/ctx.rs:412-413` ✔ **✅ CLOSED 2026-10-22 — DONE IN PLACE, and re-verified:** `ctx.rs:433-440` now uses `try_lock()` with a named `BridgeError::Invalid` on contention, and `:412-429` is the rewritten "Why this uses `try_lock`, not `blocking_lock`" block the entry asked for. Zero `blocking_lock` CALL SITES remain in `kasirmu-bridge/src`. **PROMOTED TO O-H26 IN §9 — this is a guaranteed
panic, not a parked worker.** Recorded here in round 2 as parking a runtime worker; verification
re-read `audit.rs:257-266` and found the crate documenting the same pattern as a panic on first
use. See §9 for the corrected entry. *Fix:* `lock().await`, and delete the stale justification
at `:407-408`.

**O-M21 · kasirmu-bridge — failed store-DB creation silently discarded** —
`crates/kasirmu-bridge/src/locations.rs` ✔ **PAID 2026-10-22.** `let _ = ctx.db_manager.create_store_db(…)`
with no log at all: a create that could not write the branch's database still returned `Ok` with the
profile row inserted. The merchant got a branch they could see and could not open, and the failure
surfaced one command later in `create_session` as `opening store db: …` — an error naming the OPEN and
nothing about the create that had dropped the real cause.

The result now propagates (`create_store_db(..).map_err(|e| { tracing::error!(..); BridgeError::Internal(..) })?`).
Three properties make the refusal clean, and all three were checked rather than assumed:

- **Ordering.** The create runs BEFORE `create_location_profile`, so a failure leaves no profile row
  behind — the row and the database are not "atomic" in the transaction sense, they are ordered so the
  only partial outcome is the harmless one (a database with no row, which `store_db_exists` reports
  and nothing lists).
- **Ruling R3 (path-free client errors).** The cause carries an absolute path and goes to the log at
  error level; the returned message names the store instead, the way `topology/commands.rs:598` does.
- **No safe fallback.** A memory DB would be a branch whose data vanishes on restart, and `open_store`
  would still try the real path on the next command.

Pinned by `create_location_profile_refuses_when_the_store_db_cannot_be_created`, which asserts the
PAIR — an `Err(Internal)` and `!store_db_exists(id)` — rather than a single expression, because a
fixture that blocks the whole data directory is refused earlier by `resolve_scope` and would let the
test pass for the wrong reason. The premise (`create_store_db` really fails for this manager) is
asserted first, so a green result cannot be a fixture that quietly worked. Measured on the pre-fix
tree: the command answered `Ok`, `list_locations_scoped` returned the new id, and `store_db_exists`
answered `false`.

**A test-infrastructure fix this entry needed.** `TestBridge::new` built its store directory from
`std::env::temp_dir()`, which is `C:\WINDOWS\TEMP` on this machine — create-but-not-delete, so a stale
`kasirmu-bridge-test-*` directory made every harness test in the crate panic with `os error 5`, reading
as a product bug. `testing.rs::unique_store_dir` now delegates to `kasirmu_test_support::scratch_dir`
under the gitignored `target/`.

`cargo test -p kasirmu-bridge --lib locations::` = **12 passed, 0 failed**.

**O-M22 · cloud-server — batch outcome reassembly is O(n²) with item clones** —
`apps/cloud-server/src/sync_api.rs` ✔ **PAID 2026-10-22.** `valid_indexes.iter().position(|&v| v == idx)`
inside the loop over all items made a 1,000-item push do 10⁶ comparisons. It is now a MERGE with one
forward cursor, O(items + valid).

**The justification is the sort order, and it had to be checked rather than assumed.** `valid_indexes`
is strictly ascending because it is filled by a single forward pass that pushes `idx` in increasing
order — so once the cursor has passed an index it can never be needed again, which is what makes one
cursor sufficient. The comment on the loop records that reasoning rather than just asserting a cursor
is faster.

Order is the correctness invariant, not a nicety: the client zips `pending` against `results` by index
(`apply_push_results`), so a reordering marks the WRONG items synced. That was already pinned by
`sync_api::tests::push_outcomes_preserve_request_order_with_mixed_batch` — `[valid, invalid, valid]` must
return `[Accepted, Rejected, Accepted]` — and it passes unchanged against the merge, which is the
evidence that matters. `kasirmu-cloud` = **398 passed, 0 failed**.

**O-M23 · cloud-server — the push payload is re-serialised just to measure its size** —
`apps/cloud-server/src/sync_api.rs` ✔ **PAID 2026-10-22.** `serde_json::to_vec(&items).map(|v| v.len())`
serialised the entire batch a second time, allocating a throwaway buffer the size of the request, purely
to read `.len()` for one histogram observation on the hottest write path.

**This was not only a cost, it was a measurement defect — and that is what settled the design.** The
metric is documented in `metrics.rs` as *"Push request body size in bytes"*: the TRANSPORT size.
`serde_json::to_vec(&items)` is the size of a RE-SERIALISATION, which equals the request body only when
the client formatted its JSON exactly as serde would — no extra whitespace, same key order, same float
formatting. A client sending pretty-printed JSON inflated its own request without the old metric ever
seeing it. The handler now takes `axum::body::Bytes` and observes `body.len()`, which IS the body, so
the metric measures the quantity it names rather than a proxy that drifts with client formatting.

**Two contract details the change had to preserve, and a test caught the second one.** Taking the raw
body moves the parse into the handler, so: (a) `#[tracing::instrument]` had to stop skipping a
parameter named `items` that no longer exists — the span now opens with `body_bytes` and records
`item_count` once the body is parsed, so no field is silently lost; (b) the rejection status had to stay
**400**. Deliberately mirroring `axum::Json`'s content-type status (422) is the obvious-looking choice
and it broke `push_rejects_malformed_json`, which pins 400 — a client-visible contract renegotiated by a
performance change is exactly the class of regression that ships quietly. That test is why it did not.

**O-M24 · kasirmu-api — image pack: global SQLite mutex once per hash, query per hash,**
**2 MB body buffered** — `crates/kasirmu-api/src/routes/images.rs` ✔ **BATCHING PAID 2026-10-22;**
**STREAMING DELIBERATELY DECLINED, with the allocation argument below.**

Measured with temporary instrumentation on the real code paths (then fully reverted, `git grep` clean):
a PACK_MAX_FILES=64 pack went from **64 lock acquisitions and 64 queries to 1 and 1**. The batched
lookup is a new `Store::image_refs_present(tenant_id, &[&str]) -> Vec<bool>` in
`crates/kasirmu-core/src/db/image_refs.rs` rather than SQL in `images.rs`, because it reuses
`missing_hashes`'s existing `IMAGE_REFS_IN_CHUNK`/`SQLITE_MAX_VARIABLES` chunking (an over-long list
degrades to more chunks, never an unscoped sweep), reads every chunk inside ONE transaction so they see
one snapshot, and returns per-hash booleans in CALLER order so frame order needs no side map.

**Why streaming was not taken — the reasoning is the useful part.** The 404/400/fail-closed contract is
only decidable AFTER the spine lookup, which happens before anything is read, so a first-poll-decides
stream forces either a 500 on a whole-pack spine error (a behavioural regression) or emit-zero-frames-
then-error (a silently truncated pack the puller caches as complete). Worse, the reader must know a file
is ABSENT before emitting its frames, so a yielded-but-unreadable file cannot be skipped — it becomes a
truncated frame inside a 200. And pre-sizing is not the escape it looks like: today's resident
`Vec` + `Bytes` is ~2x the 2 MB cap, while `fill_stream` with zero reserves lets the `Vec` double to
4 MB and `Bytes::from` takes the buffer WITHOUT shrinking. **Streaming would have doubled the worst
case.** Removing the 2x for real needs a body that copies into a pre-sized `BytesMut` — new utility
work, not something `Body::from_stream` gives.

**A behaviour change, stated rather than buried:** fail-closed direction is preserved but the blast
radius widened. Before, one hash whose individual query errored was skipped and the other 63 still
served; now one failed batched read skips all 64. A DB that cannot answer one chunked lookup cannot
answer the other 63, so the scope is honest — but it is a change and it is named in a comment and in the
`tracing::warn`.

**Two mutations SURVIVED and that is recorded rather than papered over:** dropping `refcount > 0` from
the batched SQL still passes the API tests (no API path creates a refcount-0 row — `gc_images` deletes
them and gc has no route), and a last-chunk-only accumulator passed because the chunking fixture puts its
present hashes in the SECOND chunk. The widened byte cap DOES turn the ceiling test red, so that one is
real. **No test counts locks or queries:** `AppState.db` is a plain tokio `Mutex` with no counter, so the
64→1 numbers are a measurement, not an assertion — and the round's own lesson is that a measurement
recorded in prose decays while an assertion does not.

The pack endpoint had **no test at all** before this; four were added (batched-vs-per-hash answer across
real frames, empty-body, 400, and both ceilings) plus three for `image_refs_present`. The ledger row at
`:1476` describes the pre-fix `Vec` growth and is left as the verification of record it was, now
grading historical code.

`cargo test -p kasirmu-api --lib images` = **21 passed** ·
`cargo test -p kasirmu-core --lib image_ref` = **19 passed**.

**O-M25 · cloud-server — snapshot cache: one global mutex, full-clone hits, O(tenants)**
**sweep** — `apps/cloud-server/src/sync_api.rs` ✔ **PAID 2026-10-22, both halves.**

Before: `Arc<tokio::sync::Mutex<HashMap<String, Arc<RwLock<Option<SnapshotData>>>>>>` with
`SnapshotData.bytes: Vec<u8>`. A HIT took the global async mutex just to fetch the entry handle and then
**cloned the whole products+tax_rates+users payload** (free + memcpy on every request); a MISS took that
SAME lock a second time for a `retain` over EVERY tenant, with no fail-fast. The `AsyncMutex` also queued
waiters FIFO, so the sweep sat behind every in-flight holder and every new request sat behind the sweep.

After: 16 shards selected by `Hash(tenant_id) % 16`, `bytes::Bytes` instead of `Vec<u8>`, and
`std::sync::Mutex` because the guard is never held across an `.await` (which also removes the async
queueing the single lock caused). A HIT now locks one shard for one map lookup and clones a `Bytes`
handle — a refcount bump, zero payload allocation.

**The sharding was only safe because the sweep could be written as skip-on-busy.** It walks shards one at
a time with `try_lock` and SKIPS a busy one, so two shard locks are never held at once (no lock-ordering
hazard to argue away), a hot tenant is never parked behind the sweep, and the sweep can never be blocked
by a tenant that holds its own shard. Writing the sweep as wait-on-busy is what would have reintroduced
the starvation the entry was warning about.

**Cross-tenant isolation: no leak.** The shard key is the tenant id ALONE — never a pair, never the
request — so a tenant lives in exactly one shard and a hit only ever reads its own key. Pinned by a
32-tenant test with pigeonhole-guaranteed shard collisions.

**And a bug in that very test, which the same test then caught.** The first version matched
`"SKU-SHARD-1"` as a SUBSTRING of `"SKU-SHARD-10"`, which made it falsely fail one tenant and falsely
PASS another — a prefix-based leak assertion gives a false pass on exactly the leak it exists to catch.
It now compares `products[0]["sku"]` as an exact JSON value and asserts `len() == 1`. Worth checking for
this shape in any isolation test: **a containment check on a formatted identifier is a leak test that
cannot see the leak its own naming creates.**

Preserved: served bytes (pinned byte-for-byte AND by ETag), the cache key, the 900 s TTL and its `< TTL`
read check, version revalidation, single-flight, the Redis path, and both `SYNC_PULL_DURATION_MS`
observations. There is no hit/miss metric to preserve — only the duration observation, which survives on
both paths. The Redis hit path also stopped forcing a `to_vec()` copy into the body for free.

`cargo test -p kasirmu-cloud --bin kasirmu-cloud` = **402 passed, 0 failed** (43 ignored); 4 tests added,
existing ones adapted to the new type, none weakened.

**O-M26 · kasirmu-api — memo push issues one INSERT per memo × location × recipient** —
`crates/kasirmu-api/src/pg.rs:2573-2580`, `:2638` ◦, plus a `tenant_id.to_string()` per row.
*Fix:* multi-row INSERT / `unnest`. **✅ PAID in `a3795dccf`, re-verified at HEAD 2026-10-22.** The code has
since moved to `crates/kasirmu-api/src/pg/memos.rs` (`pg.rs:49-56` only re-exports it). Round trips went
from `2N + L + K + 2` to `2N + 2`, and `tenant_id.to_string()` in the push path from `L + K` to **0**.

**This entry's own premise was wrong, and it stood for months.** It describes a
`memo × location × recipient` loop nest — an `L × K` product. Locations and recipients are SIBLINGS,
not a product: the real cost was `L + K`, so the fix is worth far less than the title implies, and
anyone prioritising it by that product would have over-ranked it. The correction is recorded here
rather than tidied away: **a ledger entry is a claim, and a claim can be wrong in the direction that
makes the work look bigger.**

**O-M27 · kasirmu-api — settings endpoint: 8 round trips to read, 3 writes with no**
**transaction** — `crates/kasirmu-api/src/routes/settings.rs` ✔ **PAID 2026-10-22 (the SQLite
half only). The Postgres half is PAID 2026-12-11 in `d07acf533`.**
Transaction: `d635cb6cc`. Batched read: `c9562428f`.

> **CORRECTION 2026-12-11 — the "both halves" this entry carried for two months was
> false, and false in the direction that makes the work look done.** `d635cb6cc`
> changed two files, both on the SQLite path — `routes/settings.rs` and
> `routes/settings_tests.rs` — and the section below describes only that signature
> change. The Postgres arm was never converted: `apply_ops_pg` awaited three
> `apply_op_pg` calls that each took their OWN pooled client and therefore
> autocommitted on their own. It stayed that way until `d07acf533`. The half that
> went unproven was the half production runs (`state.pg` is always set on cloud),
> so the SQLite pin covered the branch nobody deploys. The customer-visible injury
> was the mirror of the one described above: on cloud, a failure on the second or
> third write left the first PERMANENTLY written behind a 500.
>
> `d07acf533` gives `apply_ops_pg` a `&tokio_postgres::Transaction` — the same
> "the signature change is the fix" move the SQLite half made — and adds
> `set_setting_tx_pg` as the transactional twin of the pool-taking
> `set_setting_pg`. The pin pair mirrors the SQLite pair, and is Red-proved by
> mutation: with the defect reintroduced,
> `pg_a_failing_second_op_rolls_back_the_first` reads back
> `Some("Half-Written Name")` where it must read `Some("Seeded Name")`, and
> `pg_a_saving_call_writes_all_three_keys` goes red alongside it — which is the
> point of the second pin, asserting the rollback is not achieved by writing nothing.

**What was verified before the attempt, and it is the valuable part: BOTH backends were non-atomic.** The
ledger names `apply_ops_pg`, but the SQLite path has the same defect and nobody had noticed. At HEAD,
`crates/kasirmu-api/src/routes/settings.rs:469` is:

```rust
let db = state.db.lock().await;
apply_ops_sqlite(&db, tenant, store_op, smtp_op, schedule_op)
```

`db` is a plain `rusqlite::Connection`, NOT a `Transaction`, and `apply_ops_sqlite` makes three `execute`/
`set_setting` calls that each AUTOCOMMIT. So a failure on the second or third write leaves the first
applied on BOTH backends. A merchant saving store name + SMTP + report schedule and hitting an SMTP
failure gets a partially-saved config reported as a failed save — and, per the observed test run, actually
gets **HTTP 200 with all three keys written** even when the second write was meant to fail.

**The concrete fix for the SQLite half:** open a `rusqlite` transaction at that call site and pass `&tx`,
or better, change `apply_ops_sqlite` to take `&Transaction` so the requirement is visible in the signature
and unmissable to a future caller (`Transaction` derefs to `Connection`, so `set_setting` should accept it).
For Postgres, take one `Client` from the pool, `BEGIN`/`COMMIT`, `ROLLBACK` on error — which means
`apply_op_pg` must take a client/transaction reference rather than `&Pool`.

**Two traps found during the attempt, worth carrying forward:**
1. A test that induces the failure must actually induce it. An observed run showed all three keys present
   after a "failed" second write, with the handler returning 200 — either the induced failure did not
   happen, or it did and the rollback did not. Diagnose which BEFORE writing the rollback.
2. Do not let the diagnostic print the settings payload. One attempt dumped an `smtp_config` row including
   its `password` field into test output. A fixture secret, but that is the shape that becomes a real leak.

**The first attempt was reverted** — it left the crate uncompilable (`E0425: cannot find value
`SECRET_KEY_DENY_LIST``) and had begun deleting pre-existing tests.

### What actually landed (`d635cb6cc`)

`write_settings` now opens the transaction at the call site that owns the connection, and
`apply_ops_sqlite` takes `&rusqlite::Transaction<'_>` instead of `&Connection`. **The signature change is the
fix, not a style choice.** It was falsified by trying to reintroduce the bug: passing `&db` where
`&Transaction` is required now fails to COMPILE (`E0308` ×2), so the defect is unrepresentable rather than
merely tested. That is a stronger guarantee than any assertion.

The commit also carries the test the earlier attempt could not make work. Its first version failed to
induce a failure at all (the store accepted the "failing" value), so it proved nothing. The landed version
installs a SQLite TRIGGER that raises on one specific key, which is a genuine database-level failure of the
second op — and it asserts BOTH directions: the first key keeps its PREVIOUS value after the failed save,
and a clean save writes all three (so the rollback is not achieved by writing nothing).

A third assertion pins the MECHANISM rather than the caller: three ops inside a transaction that is DROPPED
without `commit()` must roll back. Without it, the main test would still pass if the caller silently stopped
opening a transaction, because `apply_ops_sqlite` would then never run at all.

`cargo check -p kasirmu-api --all-targets` = exit 0 · `cargo test -p kasirmu-api --lib` = **353 passed,**
**0 failed**, 14 ignored (351 before; 2 new).

### The read half (`c9562428f`)

`read_settings` went from 8 round trips to 1. The 8 is worth spelling out because the old code
SHORT-CIRCUITED: four `get_setting_scoped_pg` calls, each doing the scoped query and then the bare query
only if the scoped one missed — so the range was 4 to 8, and the *worst* case was 8, which is what the
ledger named. Now one `SELECT key, value FROM settings WHERE key = ANY($1::text[])` over all 8 candidate
keys, resolved in memory.

**The SQLite branch had the identical per-key loop and was batched too**, using
`WHERE key IN (SELECT value FROM json_each(?1))` with the key list as ONE bound JSON array — fixed SQL text,
no interpolation, and no dependency on rusqlite's optional `array` feature (this workspace enables only
`bundled` + `backup`, so `rarray` is not compiled in). A `format!`ed `IN (...)` list would have worked too
and would have been the wrong instinct in a file that already documents injection hazards.

**The precedence rule is `rows.get(scoped).or_else(|| rows.get(bare))` — presence, never truthiness.** The
case that catches a careless rewrite is a scoped key that EXISTS with an EMPTY value: it must return
`Some("")` and must NOT fall through to the bare value. A `.filter(|v| !v.is_empty())` anywhere in that fold
breaks it, and the resulting bug (an operator's deliberately-cleared setting silently reverting to the
legacy value) is invisible until someone reads their config back. Four tests pin the four cases, and the
same five outcomes are re-asserted through the public GET handler so the response SHAPE is pinned too, not
just the helper.

**Verified by execution vs by reading, stated separately:** 10 of the 11 new tests RUN against real
in-memory SQLite. The Postgres `ANY($1::text[])` statement is **compiled only** — there is no Postgres on
this machine and the one pg test is `#[ignore]`d. It is verified by reading and compilation, and that is a
materially weaker claim than the rest of this entry.

**One placement note that killed the earlier attempt:** the first try changed things in the file while
ANOTHER session was committing to the same tree, and the resulting file was neither its version nor HEAD.
If you pick this up, verify `git status` shows only your files before concluding a compile failure is yours.

**O-M28 · cloud-server — quota cooldown map never swept, two `String` allocs per probe** —
`apps/cloud-server/src/quota_detector.rs` ✔ **PAID 2026-10-22 in `311173b3c`**.
Fixed: nested `HashMap<Arc<str>, HashMap<Arc<str>, Instant>>` enabling zero-allocation borrowed `&str` lookups,
with automatic pruning of expired cooldowns across tenants on insert.

**O-M29 · mobile — the "batch" track-serial twin of O-H08** —
`apps/mobile-tauri/src/commands/products.rs:288-306` ✔. Fixed: `run_get_product_track_serial_batch` and `get_product_track_serial_scoped` now use `Store::get_products_track_serial_batch` and `Store::get_product_track_serial`, executing batched `WHERE sku IN (...)` directly against the products table. Verified with `mobile-tauri` tests. **✅ PAID** (re-verified at HEAD 2026-10-22, §11BU-adjacent census repair: the note lacked a marker word, so it read as open work in every downstream reading).

**O-M30 · mobile — `discount_percent as u8` truncates above 255** —
`crates/kasirmu-bridge/src/pos/preview.rs:176` and `crates/kasirmu-bridge/src/pos/checkout.rs` ✔. Fixed: discount percent clamped with `checkout_discount_percent` across both preview and shortfall checkout doors; verified with `preview_and_shortfall_doors_treat_a_high_discount_percent_identically`.

**O-M31 · mobile — org switch / session creation take the global DB mutex 5 and 3 times** —
`apps/mobile-tauri/src/commands/auth.rs` ✔ · **PAID** (`b825483a6`). Collapsed database mutex acquisitions into single scoped locks in `switch_organization` and `create_session`. See §11BN.

**O-M32 · shells — conflict commands build a fresh `reqwest::Client`, no timeout** —
`apps/mobile-tauri/src/commands/sync.rs`, `apps/desktop-tauri/src/commands/sync.rs` ✔ **PAID 2026-10-22 in `010ad308f`**.
Fixed: shared `reqwest::Client` in `OnceLock` singleton with 10s connect / 30s request timeouts,
reusing TLS contexts and connection pools across conflict list/resolve calls.

**O-M33 · mobile — image-cache missing-set computed by one sequential stat per file per
cycle** — `apps/mobile-tauri/src/image_download.rs` ✔ **PAID 2026-10-22 in `b651fe4cc`**.
Fixed: scanned `images/` directory once with `read_dir` into a `HashSet<String>` and diffed in memory,
eliminating sequential per-file `try_exists` stat syscalls and per-file path allocations.

**O-M34 · platform/sync — one full JSON serialisation of the backlog per item, plus two copies** —
✅ **PAID 2026-10-21.** `estimate_item_bytes` replaces the per-item `to_vec`, and the pre-sort
backlog clone is gone (indexes are sorted with the shared `compare_for_push`, now `pub`). The
estimate multiplies payload by **6** — the `\u00XX` control-character worst case — not the 2x I
suggested; 2x would still have under-counted 4480 control chars (27,107 actual vs 8,960).
`platform/sync/src/lib.rs:157-177` ◦. Corrected in §9: the round-2 wording said "~3 full JSON
serialisations", which overstates it. What the loop does is clone the backlog for sort (`:157`),
`serde_json::to_vec(item)` **once** per item to measure size (`:166`), then clone each item into
its batch (`:175`). *Fix:* estimate from `payload.len()`; batch references; reuse bytes.

**O-M35 · platform/sync — every daemon tick loads the entire pending queue** —
`platform/sync/src/daemon.rs:140` ✔. Fixed: bounded `DEFAULT_MAX_OUTBOX_BATCH_ITEMS = 100` page per tick in `daemon.rs` and `pg_daemon.rs` with priority ordering (`order_for_push`) preserved.

**O-M36 · platform/sync — `last_synced_at` loads every offline-queue row ever written** —
`platform/sync/src/queue.rs:881` ✔. Fixed: indexed `SELECT MAX(synced_at) …` in `Store::get_last_synced_at` instead of loading all historical rows.

**O-M37 · platform/sync — full CRL downloaded and signature-verified on every tick of every
terminal** — `platform/sync/src/daemon_tick.rs:585-589` ✔. Fixed: gated CRL poll by 15-minute TTL cache (`DEFAULT_CRL_POLL_INTERVAL_SECS = 900`) and unchanged cached-payload bypass, avoiding continuous network requests, RSA signature verification, and DB writes on short sync ticks.

**O-M38 · platform/sync — the settings sink fires while the blocking DB lock is held** —
`platform/sync/src/daemon_tick.rs:369-380`, `:696` ✔. Fixed: events collected in blocking phase, emitted through `settings_sink` after dropping the DB connection lock.

**O-M39 · platform/sync — image-push client has no timeout; DB mutex re-taken per missing
file** — `platform/sync/src/image_push.rs:75`, `:176-178` ✔. Fixed: client bounded by timeout; missing files accumulated into `missing_files: Vec<String>` and marked failed under a single lock hold.

**O-M68 · kasirmu-core — the popularity recompute traverses the whole `product_activity` index** —
`crates/kasirmu-core/src/db/popularity.rs:1056-1061` ✔ · **PAID 2026-10-22 in migration `20261025_product_activity_created_at.sql` (§11CE)**.
Option B implemented: added covering range index `idx_product_activity_created_at` on `product_activity(created_at, sku, event_type)`. `recompute_all_popularity`'s unrestricted window query now plans `SEARCH product_activity USING COVERING INDEX idx_product_activity_created_at (created_at>?)`, reading 0 table pages. Verified in `popularity_tests.rs`.

**✅ RESOLVED 2026-10-22 in `f49038c50` — migration `20261025_product_activity_created_at.sql`.**
`CREATE INDEX idx_product_activity_created_at ON product_activity(created_at, sku, event_type)` — option B
from §11CC. Measured: with the index the aggregate plans `SEARCH product_activity USING COVERING INDEX
idx_product_activity_created_at (created_at>?)`; with the index DROPPED it degrades back to
`SCAN product_activity USING INDEX idx_product_activity_sku`. Falsified by dropping, restored, re-passed.

**SCOPE CORRECTED 2026-10-22 (already, before anyone acted on it): this is NOT on the per-sale path.**
The scan lives in `recompute_all_popularity` (`popularity.rs:1010`), which its own doc says runs **"at store
open"** — while the per-sale path calls `recompute_popularity_batch` (`sales_lifecycle.rs:635`), which
filters `sl.sku IN (...)` and therefore plans `SEARCH` on the good index. So the cost is paid ONCE per store
open against the whole activity ledger, not per sale. That is a materially smaller problem than the first
draft of this entry implied, and it moves the decision toward EITHER a cheap index OR leaving it alone
until a store's activity table is measured at a size where a once-per-open scan is actually felt.

**O-M69 · kasirmu-core — the audit-log `outcome` filter scans the whole log** —
`crates/kasirmu-core/src/db/audit.rs:191-247` (builder) called from
`list_audit_entries_page` (`:755`) / `list_audit_entries_export_filtered` ◦. `build_audit_where` appends
`outcome = ?N` when the caller filters, but `audit_log` carries indexes only on `action`, `created_at`,
`(target_type, target_id)` and `user_id` (`20260813_init.sql:1093-1099`) — **no index leads with
`outcome`**. MEASURED over 2,000 seeded rows + `ANALYZE`, on the paging query
`... WHERE outcome = ? ORDER BY created_at DESC, id DESC LIMIT 51`:

    FIRST page + outcome -> SCAN audit_log | USE TEMP B-TREE FOR ORDER BY
    cursor page + outcome -> SEARCH audit_log USING INDEX idx_audit_log_created_at
    no filter            -> SCAN audit_log USING INDEX idx_audit_log_created_at

**Adding an `outcome` filter makes the FIRST page worse than no filter at all**: it drops the index-only
walk for a full table scan plus a temp B-tree sort. The KEYSET pages are fine — the `created_at < ?` cursor
clause gives the planner a range — so the defect hits exactly the page every user lands on.

*(Corrected 2026-10-22 while fixing: my first reading said the cursor query also scanned. It does not.
The original test I wrote asserted only the cursor shape and would have passed on a broken build; the
falsification run is what exposed it.)*

*Fix (measured):* `CREATE INDEX idx_audit_log_outcome_created ON audit_log(outcome, created_at DESC, id DESC)`.
With it, the same query plans `SEARCH audit_log USING COVERING INDEX (outcome=?)` and the temp B-tree
disappears — for BOTH values of `outcome`, and for both the first page and the keyset pages.

**✅ RESOLVED 2026-10-22 — migration `20261027_audit_log_outcome_created.sql`.** Measured before and
after, both shapes, both outcome values. Falsified: unregistering the migration makes
`audit_page_filtered_by_outcome_seeks_instead_of_scanning` fail on the FIRST page with
`SCAN audit_log USING INDEX idx_audit_log_created_at`; re-registering makes it pass.

**O-M70 · kasirmu-core — the legacy outbox probe reads each candidate's table row** —
`crates/kasirmu-core/src/db/offline/enqueue.rs:529-537` ◦. The `sale_id IS NULL` branch
(the only route to any row written before `20261023`) probes with
`WHERE sale_id IS NULL AND status = 'pending' AND action = ?1 AND instr(payload, ?2) > 0`.

**CORRECTED TWICE while fixing; recording both, because the first two readings were wrong:**
- First I measured `SCAN offline_queue` — but that was over an EMPTY/small table where no index served.
- Then, with a realistically seeded table, the falsification showed the branch already plans
  `SEARCH offline_queue USING INDEX idx_offline_queue_status_action (status=? AND action=?)`.
  So it has NEVER been a full table scan on a database carrying `20261023`.

The residual cost is narrower than either earlier reading: `idx_offline_queue_status_action` is
`(status, action)` — **not covering** — so every candidate row is fetched from the TABLE just to run
`instr(payload, ?)`. The number of table fetches is the number of pending rows sharing that
`(status, action)` pair, not the whole backlog.

*Fix (measured):* `CREATE INDEX idx_offline_queue_legacy_sale_probe ON offline_queue(action, status,
payload) WHERE sale_id IS NULL` turns the plan into
`SEARCH offline_queue USING INDEX idx_offline_queue_legacy_sale_probe (action=? AND status=?)`,
evaluating `instr` from the INDEX entry with no table fetch. It is PARTIAL on `sale_id IS NULL`, so it
costs nothing for the rows the fast path already serves. Applied in
`20261028_offline_queue_legacy_sale_probe.sql`.

**✅ RESOLVED 2026-10-22.** Falsified: unregistering that migration makes
`has_pending_outbox_row_uses_sale_id_index_and_falls_back_for_legacy_rows` fail, naming
`idx_offline_queue_legacy_sale_probe` and quoting the fallback plan.

**The lesson is about measurement order.** I called this a table scan because I planned it against a
table with no data shaping the choice, then called the table-scan reading a finding. The falsification —
which I only ran because the fix needed proving — showed the pre-fix plan already SEEKED. **A plan measured
on an unseeded table is not evidence about production**, which is the same rule that made the earlier
gift-card and audit "scans" turn out to be fixture artefacts.

**O-M71 · kasirmu-core — `list_gift_cards` search and balance filters cannot use an index** —
`crates/kasirmu-core/src/db/gift_cards.rs:182-232` ◦. Four of six filter shapes read the whole table.
**Measured over 3,000 seeded cards + `ANALYZE`:**

| Shape | Plan |
|---|---|
| `status = ?` (even a 2.5%-selective one) | `SEARCH g USING INDEX idx_gift_cards_status` |
| `card_number LIKE 'GC-0001%'` (PREFIX) | `SCAN g` |
| `card_number LIKE '%0001%'` (INFIX) | `SCAN g` |
| `current_balance_minor >= ?` | `SCAN g` |
| no filter | `SCAN g` |

**CLOSED AS NOT-ACTIONABLE 2026-10-22 — no index can fix three of these, and the fourth should not have one.**
- The `search` and `issued_to` filters build `LIKE '%<escaped>%'` — a LEADING wildcard, which no B-tree can
  serve. (Even the prefix form scans: SQLite only uses an index for `LIKE` when the column is indexed with
  `COLLATE NOCASE` or `PRAGMA case_sensitive_like` is on, and this schema does neither.) Fixing it would mean
  FTS or a trigram index — a different storage decision, not a missing index.
- `min_balance` is a RANGE on a value that changes on every redemption, so an index would be maintained on
  a hot write path to serve a rarely-used filter.
- The unfiltered shape is the default page; it scans by definition and is bounded by cards issued, not by
  transaction volume — **it is not the O-M69 growth class.**

So the entry is closed with the measurement rather than an index, and the probe's pin at 4 stays: it now
fails both if a shape regresses AND if someone later adds an index, forcing a deliberate re-measurement.

**O-M72 · ui — the ESLint autofix for `consistent-type-imports` deletes `eslint-disable` guards** —
`ui/eslint.config.js` (`consistent-type-imports: 'warn'`) ◦. 44 findings remain, all inline `import()` type
annotations. Running `npx eslint . --fix` with a `--rule` override REPLACED
`/* eslint-disable react-refresh/only-export-components */` with a single space in **13 files**, because the
override made the disable comment itself look fixable. That silently reactivates a rule on 67 call sites.
Reverted byte-for-byte. *Fix:* convert the 44 by hand, or run `--fix` with ONLY that rule enabled and diff
every touched file; never with a `--rule` override that disables a rule whose suppressions are in the tree.

**✅ RESOLVED 2026-10-22 in `de504492e` — UI lint is now 0 warnings, not just 0 of this rule.**

**The rule was flagging two shapes, and NEITHER was the one this entry assumed.** There was no
`import('@/api/settings').SettingsDto` among them:
- **9 e2e specs (10 warnings)**: `page: import('@playwright/test').Page` → `import type { Page } from
  '@playwright/test'`. `Page` is a real named export.
- **18 unit/a11y tests (34 warnings)**: `typeof import('m')` as the TYPE ARGUMENT of
  `importOriginal<T>()` / `vi.importActual<T>()` — a MODULE NAMESPACE type. None of the 16 modules has an
  `export default`, so `import type { X }` was impossible without inventing a name. The correct rewrite is
  `import type * as SettingsApi from '@/api/settings'` + `importOriginal<typeof SettingsApi>()`.

The lane deliberately avoided eslint's preferred `import { type X }` shape: TypeScript elides it, but a
chokidar-driven transform inside vitest's module graph might not, which would turn a type-only import into a
real side-effect import and reorder the `vi.mock` graph. `import type * as` is runtime-erased by any
transform. **That is a correctness argument, not a style preference, and it is the right call.**

Procedure: one file at a time, `tsc --noEmit` after EVERY file (27 runs, all exit 0), eslint per filename
every 5. `git diff | grep eslint-disable` returns nothing — **no suppression comment was touched**, which is
the precise damage the two earlier attempts did.

**O-M73 · kasirmu-core — the `sale_id` column was never backfilled, so every legacy row pays the slow probe** —
`crates/kasirmu-core/migrations/20261023_offline_queue_sale_id.sql:19` ◦. The migration ADDED the column and
the partial covering index, and wrote no `UPDATE` — confirmed by `grep -c 'UPDATE'` returning 0 on that file
and `git grep 'UPDATE offline_queue'` returning nothing anywhere in `migrations/`.

Consequence: every row written before `20261023` keeps `sale_id = NULL` FOREVER, **even though almost all of
them already carry the sale id in `payload`**, so the fast indexed branch of
`has_pending_outbox_row_for_sale` can never serve them. They take the legacy branch on every settlement for
the life of the database. O-M04's win applied only to rows written after the migration.

*Fix:* measure first (5,000 legacy rows backfilled in **9.2 ms**), then a GUARDED statement:

```sql
UPDATE offline_queue
   SET sale_id = substr(payload, instr(payload, '"sale_id":"') + 11, 36)
 WHERE sale_id IS NULL
   AND instr(payload, '"sale_id":"') > 0
   AND substr(payload, instr(payload, '"sale_id":"') + 47, 1) = '"';
```

**The `+47` closing-quote check is the whole point, and it was measured, not assumed.** The naive form
(without it) writes GARBAGE on real-ish payloads — measured against six deliberately awkward inputs:

| Payload | naive | guarded |
|---|---|---|
| clean uuid | filled | filled |
| key absent | NULL | NULL |
| `{"sale_id":"abc` (truncated) | **`"abc"`** | NULL |
| `{"sale_id":null}` | NULL | NULL |
| `{"sale_id":"","inner":{"sale_id":"NOT-THIS..."}}` | **`","inner":{"sale_id":"NOT-THIS-ONE-A`** | NULL |
| `{"sale_id": "<uuid>"}` (space) | NULL | NULL (left to the runtime fallback) |

**A wrong id is worse than a NULL**: the fast branch compares for equality, so a garbage value silently
never matches and the row is invisible to the probe. Anything left NULL is not a regression — the legacy
substring branch still finds those rows exactly as before.

**✅ RESOLVED 2026-10-22 in `d3d85ff6b`.** Falsified: removing the `+47` guard makes
`the_sale_id_backfill_fills_only_well_formed_ids_and_never_garbage` fail with `left: Some("abc")`,
`right: None`. Restored, it passes.

**O-M74 · kasirmu-bridge — the workspace picker repair reported success and persisted nothing** —
`crates/kasirmu-bridge/src/workspaces.rs:176-188` ◦. `list_workspaces` repairs an empty store DB from the
global one by inserting the missing `workspace_instances` rows. Every insert was rejected and the error was
discarded, so the picker showed the right rows while the store DB stayed empty and the repair re-ran on every
boot.

**TWO independent causes, and the second was only found by making the first visible:**

1. `let _ = db.execute(...)` **swallowed the error**, and `if let Ok(db)` swallowed a poisoned lock. Nothing
   anywhere reported that the write had failed.
2. With the error surfaced, the real message was `no such table: store_profiles`.
   `20260906_rename_store_to_location.sql:14-17` renamed `store_profiles` → `locations` and
   `workspace_instances.store_id` → `location_id` **in the store database**, while the GLOBAL database the
   repair reads still uses the old names. The repair was writing global names into a store schema that had
   moved on.

*Fix:* resolve the names the target DB actually has (`table_exists`) instead of assuming, seed the parent row
before the instances, and `tracing::warn!` every failure. The listing result is unchanged, so this cannot
regress the caller.

**✅ RESOLVED 2026-10-22 in `63becfd75`.** The test that had been `#[ignore]`d since the defect was measured —
`list_workspaces_repairs_from_global_when_the_store_db_is_empty` — now passes and is **un-ignored**.
`kasirmu-bridge` is 1,542 passed / 0 failed / **0 ignored**.

**Still open, deliberately:** the sibling `list_workspaces_for_store_scoped` (`workspaces.rs:736`) has **no
repair at all**, so the terminal-management screen's cross-store picker still shows an empty grid in the same
situation. That is a feature decision rather than a defect in this function, and it is recorded on the entry
rather than silently fixed.

**O-M75 · kasirmu-plugin — a test ignored for a REASON THAT WAS FALSE, plus 77 fixtures in the wrong temp root** —
`crates/kasirmu-plugin/tests/signature_roundtrip.rs:84` and `src/*_tests.rs` (6 files) ◦.

The `#[ignore]` said *"needs python3 + the cryptography package"*. **Both are installed on this machine**
(`python3` resolves via the cargo bin shim, `cryptography` is 50.0.0), so the reason described a environment
that did not exist. Run un-ignored, the test PASSED in 1.57 s. It had been skipped for no reason.

That is the second time in two rounds that an `#[ignore]`'d test turned out to be hiding something — the
previous one (O-M74) was hiding a live defect. **An `#[ignore]` reason is a claim about the environment, and
nobody re-checks it.**

Un-ignoring it then surfaced a REAL problem: `tempfile::tempdir()` resolves through `TEMP`, which on this
machine is `C:\WINDOWS\TEMP` — a user can create there but cannot delete, so a stale directory makes the
create fail with `PermissionDenied`. `crates/kasirmu-test-support`'s own module docs describe this exact trap
and name it as having broken **144 tests at once** in `mobile-tauri`.

*Fix:* `tempfile::tempdir()` → `kasirmu_test_support::tempdir()` at **77 sites across 6 files**, which roots
every fixture under `<workspace>/target/test-scratch/` (gitignored, per-call UUID, auto-deleting). Added the
`kasirmu-test-support` dev-dependency to `kasirmu-plugin`.

**✅ RESOLVED 2026-10-22 in `094d0ce0d`.** `kasirmu-plugin`: 239 lib + 1 + 2 tests, **0 failed, 0 ignored**.

**The generalisable part:** the fixture-location trap is invisible unless the directory has already been
polluted. `tempfile::tempdir()` passing today is not evidence it will pass when another session's stale
fixture is sitting in `C:\WINDOWS\TEMP` — which is also why my own build recipe masks it, since it overrides
`TEMP` to `target/mstmp` before running cargo. That masking made this look like a repository bug in one run
and a non-issue in the next, and both readings were wrong.

**O-M76 · kasirmu-api — read gate passed topology replication pull route through unchecked** —
`crates/kasirmu-api/src/read_tiers.rs:125` and `crates/kasirmu-api/src/read_tiers_tests.rs:297` ✔ · **PAID** (`2907a50e4`).
`/api/v1/topology/revisions/pull` was registered on the protected router but omitted from `READ_KEY_MAP`.
The allow-by-omission design passed it through without verifying permissions.
Fixed: mapped to `topology:write` with `pii: false`. See §11CQ.

**O-M77 · kasirmu-bridge — cross-store workspace picker has no read-repair** —
`crates/kasirmu-bridge/src/workspaces.rs:799` and `crates/kasirmu-bridge/src/workspaces_tests.rs:360` ◦.
`list_workspaces` gained read-repair from the global database, but the sibling `list_workspaces_for_store_scoped` has no such repair.
Left open deliberately as a product/data-ownership decision. See §11CR.

### Low — harmless today; a senior reviewer would still flag it

**O-L01 · kasirmu-core — INSERT re-planned per row in the legacy ledger loop** —
`crates/kasirmu-core/src/db/products_stock_adjust/ledger.rs:199-201` ✔ · **PAID** (`3746ef544`). Hoisted `prepare_cached` for per-row shortfall INSERT above loop. See §11BA.

**O-L02 · kasirmu-core — failed `ROLLBACK` discarded silently** —
`crates/kasirmu-core/src/db/stock_counts.rs:166-173` (same shape `downgrade.rs:126-131`) ✔ · **PAID** (`1227b88f7`). Rollback failures logged instead of discarded. See §11BA.

**O-L03 · kasirmu-core — `Store` fields are `pub`, exposing the raw connection** —
`crates/kasirmu-core/src/db/mod.rs:206-214` ✔ **PAID 2026-10-22**.
Callers can bypass the repository layer and the documented transaction contract.
Fixed: privatised `conn`, `cache`, and `terminal_id` behind `conn(&self) -> &'a Connection`,
`cache(&self)`, and `terminal_id(&self)` accessors across all crates.

**O-L04 · kasirmu-core — CSV export builds the whole file in memory** —
`crates/kasirmu-core/src/export/mod.rs:270-272`, `:321+` ✔ **PAID 2026-10-22 in `cc392c433`**.
Memory scales with total history. Fixed: write rows into a `BufWriter<File>` with zero-alloc cell escaping.

**O-L05 · kasirmu-core — `format!` per endpoint comparison; linear pairing scan** —
`crates/kasirmu-core/src/topology.rs:195-197`, `:215-237` ✔ **PAID 2026-10-22 in `2be048411`**.
Fixed: `strip_prefix`; index pairings once in `OnceLock<HashMap>`.

**O-L06 · kasirmu-api — JWT cache key allocates two Strings per request; eviction is a full
O(n) sweep** — `crates/kasirmu-api/src/auth.rs:250-276` ✔ · **PAID** (`a79a5b31d`). `Arc<str>` JWT cache keys and incremental eviction. See §11BA.

**O-L07 · kasirmu-api — a refcount-write failure is reported as a 400** —
`crates/kasirmu-api/src/routes/images.rs:141-146` ✔ · **PAID** (`d9bc56f7b`). Internal storage and refcount errors reported as 500 rather than swallowed. See §11BA.

**O-L08 · mobile — quadratic `Vec::contains` in the feature-toggle diff** —
`apps/mobile-tauri/src/commands/features.rs:171-175` ✔ · **PAID** (`824974af0`). `HashSet` snapshot for feature-toggle diffs. See §11BA.

**O-L09 · mobile — dead `Store::new` and `drop` of a borrowed guard** —
`apps/mobile-tauri/src/commands/products.rs:379-382` ✔ · **PAID** (`824974af0`). Dropped real DB guard, removed `dropping_references`. See §11BA.

**O-L10 · platform/sync — refund lines re-parse the same SQL per row** —
`platform/sync/src/queue.rs:517-533` ✔ · **PAID** (`4ef5f14a7`). Refund-line statement prepared once above loop. See §11BA.

**O-L11 · platform/sync — `VersionVector::iter` returns `(&String, &Counter)`** —
`platform/sync/src/crdt/version_vector.rs` ✔ **PAID 2026-10-22 in `224b6a7b2`, but it broke the**
**workspace build and nobody noticed for a round.** `iter` now yields `(&str, &Counter)`, which is the
right signature — and it broke `apps/cloud-server/src/conflict_resolution.rs:405-406`, one crate away:
`let keys_a: Vec<String> = a.iter().map(|(k, _)| k.clone()).collect();`

The failure mode is worth recording because it reads as correct: **`k.clone()` on a `&str` yields `&str`,**
not `String`, so the call compiled when `iter` returned `&String` and stopped compiling the moment it
returned `&str`. The error text even explains it ("this method call is cloning the reference `&str`") —
but only if someone runs the check.

**`cargo check -p platform-sync` passes.** The break is in a DIFFERENT crate, so a per-crate check cannot
see it, and the O-L11 commit touched only `platform/sync`. Fixed in `1005a2caf` by collecting `Vec<&str>`,
which is not a workaround but the better answer: those two vectors are only ever COMPARED, never returned,
so the `String` collection was allocating twice per element to compare keys already alive for the whole
call.

**The methodological point:** narrowing a public return type is an API change with fallout outside the
crate, and the only gate that sees it is `cargo check --workspace --all-targets`. That gate now runs at
`WS=0` with zero warnings, and it should be run after any change that narrows a type used across crates.
(`224b6a7b2` also claimed O-L11 without a ledger section — see §11BA.)

### Cross-cutting reading (round 2)

- **The dominant defect class is per-item work where a batch was meant:** per-SKU popularity
  (O-H01), per-item fsync (O-H03, O-H21), per-item HTTP round trips (O-H10, O-H20), per-row
  SELECTs inside hot transactions (O-H05, O-H06, O-H08, O-H11, O-H14). One fix shape covers
  almost all of it, and it sits on the checkout and sync paths — if a single class is funded,
  fund this one.
- **Unbounded reads are the second class** (O-H02, O-H07, O-H12, O-H15, O-M03, O-M35). These
  fail as hard errors, not slowdowns: oversized payloads, `SQLITE_MAX_VARIABLE_NUMBER`,
  transport timeouts on a queue that then grows further.
- **Constant-factor re-derivation per call is the third** (O-H04, O-M09, O-M15, O-M23, O-M32):
  fresh clients and re-parsed keys/payloads per request or tick. Cheapest to fix, wins on every
  tick across the fleet.
- **Verified-count honesty:** 8 of the 22 High entries (O-H01–O-H08) were re-read line-by-line
  this round; the remaining 14 High entries carry the audit pass's own line references and are
  pending spot-check. Nothing below High has been re-read yet.
  *(Superseded 2026-09-25 by §9A, which verified all 85 pending entries from §7 and §8: none
  rotten, 21 corrections, one promotion to O-H26. Read §9A alongside this section.)*
- **No crate code has been changed.** This section is the journal-first record the pass was
  asked for; fixes are unfunded until entries are picked from it.

---

