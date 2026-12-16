## §11L — O-M59 and O-M62 resolved: logging preflight parity and exchange rates bounded (2026-10-08)

Two medium findings closed with focused tests:

1. **O-M59 · `kasirmu-logging` JSON writability preflight (`084f5002f`)**:
   - `crates/kasirmu-logging/src/lib.rs`: Added `ensure_log_dir_writable(log_dir)?` to `try_init_json_with_file`.
   - Prevents silent dropped logs when `log_dir` is unwritable, mirroring the preflight in `try_init_with_file`.
   - Verified with unit test `try_init_json_with_file_fails_fast_on_unusable_dir`. All 41 logging tests green.

2. **O-M62 · `modules-currency` bounded exchange rates query (`a93b0b758`)**:
   - `modules/currency/src/repository.rs`: Added `DEFAULT_MAX_EXCHANGE_RATES = 500` and `list_exchange_rates_bounded(limit)` with SQL `LIMIT` pushdown.
   - Prevents memory explosions on long-lived store deployments with thousands of historical rate entries.
   - Verified with unit test `list_exchange_rates_bounded_respects_limit`. All 84 currency tests green.

---

## §11M — O-L13, O-L15, and O-M66 resolved: QRIS decimal validation, crypto OnceLock, and RBAC zero-alloc grants (2026-10-08)

Three findings closed across crypto, payments, and authorization subsystems:

1. **O-L13 · `qris-core` exact decimal percentage validation (`df4d7aa2b`)**:
   - `crates/qris-core/src/validate.rs`: Eliminated float parsing `parse::<f64>()` in favor of `is_valid_percent_str` backed by exact decimal integer math `parse_percent`.
   - Prevents exponential notation (`"1e3"`), `"inf"`, and `"NaN"` from bypassing validation, guaranteeing money type-safety.
   - Verified with unit test `percentage_tip_scientific_notation_or_nan_fails_validation`. All 35 unit, 9 integration, and 13 doctests green.

2. **O-L15 · `kasirmu-crypto` master key environment caching (`c656624c2`)**:
   - `crates/kasirmu-crypto/src/lib.rs`: Cached `master_key_from_env()` with `static CACHED: OnceLock<Option<[u8; 32]>>`.
   - Eliminates repetitive environment variable queries, string allocations, and hex decoding on every encryption and decryption operation.
   - Verified across all 42 unit tests and 1 integration test in `kasirmu-crypto`.

3. **O-M66 · `platform-core` / `modules-staff` zero-alloc RBAC evaluation (`1428ad443`)**:
   - `platform/core/src/rbac.rs` & `platform/core/src/staff.rs`: Optimized `has_permission` to avoid heap allocations (`format!("{domain}:*")`) via `strip_suffix(":*") == Some(domain)`.
   - Replaced redundant string allocations in `Role::has_permission` with `check_permissions_json`, using borrowed `Cow<str>` to parse grants in-place with short-circuiting.
   - Verified across all 71 RBAC tests and 35 staff tests in `platform-core`, plus 23 tests and 1 doctest in `modules-staff`.

---

## §11N — O-L14 and O-L17 resolved: QRIS table CRC and plugin event O(1) dispatch (2026-10-08)

Two low-severity performance findings resolved:

1. **O-L14 · `qris-core` table-driven CRC-16/CCITT (`798211bf3`)**:
   - `crates/qris-core/src/crc.rs`: Replaced 8-iteration bitwise loop with 256-entry lookup table `CRC16_TABLE`.
   - Eliminates 8x inner loop branching per byte across QRIS payload creation and signature validation.
   - Verified across all 35 unit tests, 9 integration tests, and 13 doctests in `qris-core`.

2. **O-L17 · `kasirmu-plugin` zero-clone O(1) hook dispatch (`06894624d`)**:
   - `crates/kasirmu-plugin/src/manager.rs`: Added `plugin_index: HashMap<String, usize>` built at load time to enable O(1) index lookup into `self.plugins`.
   - Replaced `.cloned()` on `hook_names` with borrowed slice iteration, eliminating heap allocation on every hook dispatch.
   - Verified across all 224 tests in `kasirmu-plugin`.

---

## §11O — O-T10 resolved: memoize `run_sweep()` in desktop registration gate tests (2026-10-15)

One test performance finding resolved in desktop shell:

1. **O-T10 · `kasirmu-app` memoize `run_sweep()` (`registration_gate_tests.rs`)**:
   - `apps/desktop-tauri/src/commands/registration_gate_tests.rs`: Memoized `run_sweep()` using `static SWEEP: std::sync::OnceLock<Sweep> = std::sync::OnceLock::new()`.
   - Replaced repeating the disk walk and char-scan of ~224 source files (82 in `src/commands` + 142 in `kasirmu-bridge`) across test assertions with a single cached evaluation.
   - Verified across all 14 tests in `registration_gate_tests.rs`, finishing in 0.50s.

---

## §11P — O-H06 resolved: batched pre-fetch and zero-clone catalog import (2026-10-15)

One High performance finding resolved in bridge data commands:

1. **O-H06 · `kasirmu-bridge` catalog import existence checks & timestamp hoisting (`data.rs`, `helpers.rs`)**:
   - `crates/kasirmu-bridge/src/data/helpers.rs`: Replaced row-by-row `SELECT 1 FROM ... WHERE ... = ?1` in `gate_import_product_batch` and `gate_import_user_batch` with single pre-fetched `HashSet` indexed queries.
   - `crates/kasirmu-bridge/src/data.rs`: Pre-fetched existing SKUs, categories, sales, customers, and users into `HashSet`s before the loops, eliminating N round-trips under the exclusive write lock; hoisted RFC-3339 timestamp `now` once; eliminated redundant `val.clone()` allocations by consuming owned `payload` vectors.
   - Verified across all 79 tests in `kasirmu-bridge` data module (`data_tests.rs`).

---

## §11Q — O-H05 resolved: batched staff roster accessors (2026-10-15)

One High performance finding resolved in staff roster queries:

1. **O-H05 · `kasirmu-bridge` staff roster N+1 queries eliminated (`staff.rs`, `db/staff.rs`, `db/assignments.rs`, `db/profile/user.rs`)**:
   - Added batched core accessors `Store::list_user_profiles_map`, `Store::list_assignments_map`, and `Store::list_staff_codes_map`.
   - Replaced $3N$ sequential database queries inside `list_staff_scoped` with 3 indexed set queries, assembling complete `StaffMemberDto` records in-memory via $O(1)$ hash map lookups while preserving fail-closed error propagation.
   - Verified across all 132 tests in `kasirmu-bridge` staff module and 123 tests in `kasirmu-core`.

---

## §11R — O-M01, O-M02, O-M05, and O-M06 resolved: popularity statement hoisting, means cache pre-parse, window ranking, and batched tax validation (2026-10-15)

Four Medium performance findings resolved across core database modules:

1. **O-M01 · `kasirmu-core` popularity UPDATE prepared statement hoisting (`db/popularity.rs`)**:
   - Hoisted `tx.prepare_cached("UPDATE products SET popularity_score = ?1 WHERE sku = ?2")` above the SKU update loop, eliminating SQL string parsing and query compilation for each catalog product during full popularity recalculation passes.

2. **O-M02 · `kasirmu-core` pre-parsed category means cache for trend calculation (`db/popularity.rs`)**:
   - Introduced `all_category_means` helper reading and parsing the `CATEGORY_MEANS` JSON blob once before the trend points loop into a `HashMap<String, (f64, f64, f64)>`. Replaced repeated per-point database reads of `settings` and JSON string parsing with constant-time in-memory lookups.

3. **O-M06 · `kasirmu-core` partitioned ranking via window function (`db/popularity.rs`)**:
   - Replaced materializing the entire catalog into memory with SQL `ROW_NUMBER() OVER (PARTITION BY category_id ORDER BY popularity_score DESC, sku ASC)` filtered by `rn <= ?1`. Leveraged the existing category product counts for exact percentile calculations without extra scans.

4. **O-M05 · `kasirmu-core` batched active tax rate validation and cached inserts (`db/tax/assignments.rs`)**:
   - Replaced sequential per-id `get_tax_rate` queries with a single batched `SELECT id FROM tax_rates WHERE is_active = 1 AND id IN (...)` validation in `ensure_active_tax_rate_ids`.
   - Hoisted `prepare_cached` for junction insert loops in `set_product_tax_rates` and `set_category_tax_rates`.
   - Verified across all 82 tax tests in `tax_tests.rs` and 20 popularity tests in `popularity_tests.rs`.

---

## §11S — O-M08, O-M10, and O-M15 resolved: promotion category batching, rate-limiter spray ceiling, and subscription zero-alloc payload parsing (2026-10-21)

Three Medium performance and memory findings resolved across core domain engines:

1. **O-M08 · `kasirmu-core` batched category resolution and memoized promotion discounts (`db/promotions.rs`, `db/products_crud.rs`, `promotion_engine.rs`)**:
   - Added `Store::get_products_category_batch(&skus)` executing lightweight `SELECT sku, category_id, price_minor FROM products WHERE sku IN (...)` in 200-item chunks, avoiding wide 8-table joins across tax rates, barcodes, and inventory.
   - Hoisted and pre-fetched all line categories upfront in `compute_checkout_promotions` and `apply_promotion_to_sale` across the cart instead of N individual `get_product` queries per line per promotion.
   - Memoized SKU $\to$ category evaluations inside `compute_discount` across lines and Buy-X-Get-Y evaluation passes.
   - Verified across all 44 unit tests in `promotions_tests.rs`.

2. **O-M10 · `kasirmu-core` rate-limiter spray ceiling and borrow-keyed lookup (`rate_limiter.rs`)**:
   - Introduced `DEFAULT_MAX_TRACKED_USERNAMES` (10,000) capacity ceiling with eviction of the oldest unlocked entries when capacity is exceeded, eliminating unbounded memory growth during unauthenticated login spray attacks.
   - Implemented borrow-keyed lookup (`map.get_mut(username)`) on recurring attempts, eliminating unconditional heap `String` allocation on repeated failures.
   - Verified across all 34 unit tests in `rate_limiter_tests.rs`.

3. **O-M15 · `kasirmu-core` zero-alloc payload parsing and case-insensitive matching (`subscription.rs`)**:
   - Extracted `addons`, `is_trial`, `trial_ends_at`, and `features` directly into typed targets, eliminating untyped `serde_json::Value` AST tree generation and cloning.
   - Replaced `.to_lowercase()` String allocations with zero-allocation `a.eq_ignore_ascii_case(addon)` in `has_addon`.
   - Parsed `allowed_types_json` using borrowed `Cow<str>` to avoid String allocation on workspace type checks.
   - Verified across all 155 unit tests in `subscription_tests.rs`.

---

## §11T — O-M17, O-M18, and O-M19 resolved: category tax batching, KDS indexing, and targeted analytics user queries (2026-10-21)

Three Medium performance findings resolved across bridge operational handlers:

1. **O-M17 · `kasirmu-bridge` batched category tax rate resolution (`tax.rs`, `db/tax/assignments.rs`)**:
   - Added `Store::get_category_tax_rates_batch(&category_ids)` chunked at 200 items in `kasirmu-core`.
   - Updated `run_list_category_tax_rates` to issue one batched lookup instead of $N$ sequential round trips across categories.
   - Verified in `tax_tests.rs` and `tax.rs`.

2. **O-M18 · `kasirmu-bridge` KDS chit generation deduplication and order indexing (`kds.rs`)**:
   - Replaced linear searching across existing jobs with a `HashSet<(String, String)>` seen set in `build_kds_chit_jobs`, eliminating $O(N^2)$ algorithmic complexity during order chit generation.
   - Indexed orders in a `HashMap<&str, &KdsOrder>` in `try_auto_print_kds_chit_jobs`, eliminating repeated linear order traversals per job.
   - Verified in `kds.rs` test suite.

3. **O-M19 · `kasirmu-bridge` scoped staff analytics display name resolution (`analytics.rs`, `db/staff.rs`)**:
   - Added `Store::get_user_display_names_batch(&user_ids)` to query only staff IDs actually present in the report aggregation.
   - Replaced loading and deserializing all global user rows in `get_staff_analytics_scoped` with the targeted batch query.
   - Verified in `analytics.rs` and `staff.rs`.

---

## §11U — O-M14 resolved: pre-indexed CRL sets and in-memory revocation cache (2026-10-21)

One Medium performance and scalability finding resolved in license verification:

1. **O-M14 · `kasirmu-core` pre-indexed CRL sets and in-memory cache (`license_verification/crl.rs`, `license_verification.rs`)**:
   - Introduced `ParsedCrlSets` storing `revoked_tenants`, `revoked_devices`, cleartext `revoked_keys`, and precomputed `revoked_key_hashes` in pre-indexed `HashSet<String>`s.
   - Added in-memory `PARSED_CRL_CACHE` (`RwLock<Option<(String, Arc<ParsedCrlSets>)>>`) to avoid repeated JSON deserialization and linear scans during entitlement and subscription verification calls.
   - Replaced linear $O(N)$ scanning with $O(1)$ set lookups in `is_revoked_in_cached_crl` and `apply_crl_to_cache`.
   - Verified across 34 tests in `license_verification_tests.rs` and 155 tests in `subscription_tests.rs`.

---

## §11V — O-M07 resolved: batched transactions for stock movement archiving (2026-10-21)

One Medium performance finding resolved in inventory and stock movement compaction:

1. **O-M07 · `kasirmu-core` batched transaction execution and prepared statement caching (`db/products_stock_adjust/movements.rs`)**:
   - Grouped item movement archiving into transactions of 50 items (`ARCHIVE_BATCH_SIZE`) instead of individual per-item write transactions, reducing disk fsyncs and lock acquisition cycles by up to 50x.
   - Hoisted `prepare_cached` for archive insertion, rollup creation, and movement deletion queries across each transaction batch.
   - Verified across all 10 unit tests in `products_tests.rs` (`archive_movements_*`).

---

## §11W — O-M16 resolved: batched role counts, active owner query, and roster role indexing (2026-10-21)

One Medium performance and scalability finding resolved across staff and role management:

1. **O-M16 · `kasirmu-bridge` batched role counts, count_active_owners, and staff role lookup (`staff.rs`, `db/roles.rs`, `db/staff.rs`)**:
   - Added `Store::all_role_counts_map` in `crates/kasirmu-core/src/db/roles.rs`, querying references and holder counts for all roles in 5 total queries instead of $5N$ sequential queries during `list_roles_scoped`.
   - Added `Store::count_active_owners` in `crates/kasirmu-core/src/db/staff.rs`, eliminating full `users` table loading into memory in `enforce_role_assignment_policy`.
   - Pre-indexed `role_map` in `list_staff_scoped` via `to_staff_dto_with_role_name`, reducing linear scanning of roles per user from $O(\text{users} \times \text{roles})$ to $O(1)$.
   - Verified across 49 roles tests and 98 staff tests in `kasirmu-core`, and 132 tests in `kasirmu-bridge`.

---

## §11X — O-M03 resolved: bounded offline queue queries and push ordering (2026-10-21)

One Medium performance and memory finding resolved in offline queue drain paths:

1. **O-M03 · `kasirmu-core` bounded offline queue push queries (`db/offline.rs`, `sync_client.rs`, `platform/sync`)**:
   - Introduced `Store::list_pending_offline_for_push_bounded` and `Store::list_pending_offline_for_tenant_for_push_bounded` executing `ORDER BY priority ASC, created_at ASC, id ASC LIMIT ?1` directly in SQLite.
   - Replaced unbounded full-table materialization in `platform/sync` daemons (`daemon.rs`, `pg_daemon.rs`), `kasirmu-bridge` (`sync_pending_offline_scoped`), `kasirmu-core` (`sync_client`), and mobile commands with bounded 100-item batch fetches (`DEFAULT_MAX_OUTBOX_BATCH_ITEMS`).
   - Eliminated potential Android/daemon OOM crashes during large backlog reconnections and ensured immediate Critical item priority transmission.
   - Verified across 119 tests in `kasirmu-core`, 105 tests in `platform-sync`, and 10 tests in `kasirmu-bridge`.

---

## §11Y — O-M12 and O-M13 resolved: concurrent location resolution cache and batched shortfall queries (2026-10-21)

Two Medium performance findings resolved in location and inventory resolution:

1. **O-M12 · `kasirmu-core` concurrent location resolution cache with capacity ceiling (`location_resolver.rs`)**:
   - Replaced `Mutex` with `RwLock` for `LOCATION_CACHE`, unlocking non-blocking concurrent reads during cart updates and checkouts across worker threads.
   - Introduced a capacity ceiling of 1,024 entries (`MAX_CACHED_LOCATIONS`) with expired TTL pruning upon cache insertion to eliminate unbounded memory growth.
   - Verified in `location_resolver_tests.rs`.

2. **O-M13 · `kasirmu-core` batched shortfall inventory and location queries (`location_resolver.rs`)**:
   - Replaced $2N$ sequential queries per candidate location in `resolve_location_chain_for_sku` with a single joined query against `stock_summary` and `inventory_locations` over `WHERE s.location_id IN (...) AND s.qty > 0`.
   - Batched name resolution in `enrich_bindings` via `WHERE id IN (...)`, eliminating per-binding database round trips.
   - Preserved exact greedy-fill priority ordering and availability semantics.
   - Verified across all 29 unit tests in `location_resolver_tests.rs`.

---

## §11Z — O-H16 resolved: delta refresh of KDS queue snapshot with cached line item and station reuse (2026-10-21)

> **RESTORED 2026-10-21.** This section's body was deleted by `49a304b97` (another lane's
> O-H22 commit), which replaced it with a bare `---`. The CODE was never affected —
> `dirty_order_id` is still at `apps/desktop-tauri/src/commands/kds.rs:104` — but the record
> was gone, which is worse than it sounds: a future reader would have re-derived O-H16 as
> open work from its entry, exactly the rot this journal keeps documenting. Text restored
> verbatim from `a53ee8092`, the commit that earned it.

One High performance finding resolved in desktop KDS command and LAN sync handling:

1. **O-H16 · `kasirmu-app` incremental KDS queue snapshot refresh (`apps/desktop-tauri/src/commands/kds.rs`)**:
   - Converted `refresh_kds_queue_cache` to index existing active tickets by order ID from the in-memory `cache.read()` snapshot.
   - Reused already-resolved `line_items` and `stations` for all unchanged orders, avoiding $2N$ sequential bridge queries on every keystroke or order status transition.
   - Added `dirty_order_id: Option<&str>` parameter so that line-item bump events only re-query the single order whose lines changed, while order status updates reuse lines and stations completely.
   - Verified across all 5 end-to-end multi-terminal tests in `commands::kds::kds_lan_live_tests`.

---

## §11AA — O-H22 resolved: per-store initialization locks during store DB migrations (2026-10-21)

> **WRITTEN RETROSPECTIVELY 2026-10-21.** `49a304b97` landed the fix and touched this file,
> but added no §11 section and no PAID marker, so every census read O-H22 as open work.
> Re-verified at HEAD before writing this: `StoreDatabaseManager.init_locks` is
> `Arc<Mutex<HashMap<String, Arc<Mutex<()>>>>>` (`platform/core/src/database/manager.rs:47`),
> the per-store guard is taken at `:97-108`, and released entries are reaped at `:138-140`.

One High finding resolved in `platform/core`'s store database manager:

1. **O-H22 · `platform-core` per-store init locks (`platform/core/src/database/manager.rs`)**:
   - Replaced the process-wide store-DB mutex held across migrations with a per-store lock map, so two stores opening concurrently no longer serialize behind each other's migration chain.
   - The outer map is held only long enough to resolve the inner `Arc<Mutex<()>>` for one store; the actual migration work happens under that store's own lock.
   - Entries whose `Arc::strong_count` drops back to 2 are removed, so the map does not grow without bound as stores are opened and closed over a long-running process.
   - Verified in `platform/core/src/database/manager_tests.rs`.

---

## §11AB — O-H07 resolved: bounded batch draining for offline queue sync (2026-10-21)

One High performance and network resilience finding resolved in bridge offline sync:

1. **O-H07 · `kasirmu-bridge` bounded batch offline queue push (`crates/kasirmu-bridge/src/sync.rs`)**:
   - Replaced unbounded `store.list_pending_offline()` and single HTTP upload with a batching loop fetching up to `DEFAULT_MAX_OUTBOX_BATCH_ITEMS` (100) items via `store.list_pending_offline_for_push_bounded`.
   - Prevents memory spikes and HTTP 30-second transport ceiling timeouts on merchants reconnecting after multi-day offline operations with large backlogs.
   - Retained auth refresh handling on 401 across batches and accumulated outcomes correctly.
   - Added unit test `sync_run_scoped_drains_large_backlog_in_bounded_batches` in `sync_tests.rs`.

---

## §11AC — O-H01 resolved: batched popularity recompute on the checkout path (2026-10-21)

One High finding resolved in the product's hottest write path.

**The cost, measured from the source rather than the entry.** `recompute_popularity` runs
five queries — `sale_day_counts`, `sale_distinct_transactions`, two `activity_day_counts`,
and `sku_means` — plus one UPDATE. `sku_means` is the expensive one: it resolves the
product's category with its own query, then calls `category_means` → `all_category_means`,
which **re-reads and re-parses the entire cached category-means JSON per SKU**.
`complete_sale` called it once per sold LINE, so an N-line cart paid 6N round trips and N
JSON parses after the money had already committed.

**The fix keeps the per-SKU semantics and changes only the round-trip count.**
`recompute_popularity_batch(&[String])` collapses duplicate SKUs (a cart can legitimately
hold the same product on two lines — recomputing it twice is the waste this removes),
runs four `IN (...)`-scoped grouped queries regardless of line count, reads the means cache
**once**, applies the same `get(cat).or_else(get(""))` fallback per SKU, and writes every
score in one `BEGIN IMMEDIATE` transaction with a cached prepared statement. Placeholders are
built from the SKU count, never from SKU text.

**The test worth recording is the one that did not work the first time.**
`recompute_popularity_batch_matches_single_sku_recompute` computes every score both ways and
asserts equality. The first version PASSED — and kept passing when I deliberately mangled the
batch to ignore per-category means entirely. **It was vacuous**: no category means were seeded,
so both paths fell through to the same global fallback and the mutation was invisible.
Seeding a category whose means (50/40/30) differ sharply from the global (1/1/1), and moving
two products into it, made the mutation bite — re-running it then failed with exactly the
intended message. Without that second pass this fix would have shipped with a green test that
could not have caught the one thing most likely to break.

**One behaviour change, recorded rather than glossed:** the old loop warned once per failed
SKU; the batch warns once per sale with the line count. The SKUs are still attributable from
the error, and a failed recompute has never blocked the sale itself.

**Verification.** `cargo test -p kasirmu-core` — 3,650 + 550 + 3 passed, 0 failed. The 41
popularity tests and all 48 `complete_sale` tests green, including the two new ones.

> **Machine note, not a code defect.** `concurrent_complete_sale_serialized_by_begin_immediate`
> fails on THIS box with `PermissionDenied` at `sales_tests.rs:3569` — its `create_dir_all`
> into `C:\WINDOWS\TEMP` is fine but the directory cannot be removed or reused. Proven
> environmental, not by my change: with `TEMP` pointed at a writable path the same test passes
> (1 passed). It is the temp-dir failure already recorded at this journal's :1665 and :1972,
> now with a reproduction.

---

## §11AD — O-H01 verification, part 2: the temp-dir "test failure" was a machine setting (2026-10-21)

While verifying O-H01, `concurrent_complete_sale_serialized_by_begin_immediate` failed
deterministically with `Os { code: 5, PermissionDenied }` at its first line. It was NOT the
popularity change, and proving that took three measurements rather than one assertion:

| measurement | result |
|---|---|
| what the test actually does first | `create_dir_all` into `std::env::temp_dir()` — before any SQL |
| can this user delete a subdir of that path? | creating it succeeds; **removing it is Access denied** |
| same test with `TEMP` pointed at a writable dir | **1 passed** |

**The root cause.** `TEMP`/`TMP` are set to `C:\WINDOWS\TEMP` at the MACHINE level
(`HKLM\...\Session Manager\Environment`), while the USER-level value is the correct
`C:\Users\<user>\AppData\Local\Temp`. A user can create inside `C:\WINDOWS\TEMP` but not
remove, so any test that makes a scratch directory there can never clean up, and on a box where
a stale directory already exists the create itself fails — reading as a test failure while being
nothing of the sort.

**The fix is structural, not per-test.** `migrations::test_scratch_dir(prefix)` resolves the
workspace root by walking up for `Cargo.lock` + `target/` (from `CARGO_MANIFEST_DIR`, so it does
not depend on the process CWD), and creates `target/test-scratch/<prefix>_<uuid>/`. `target/` is
already gitignored at `.gitignore:2`, so nothing can be committed by accident, and the per-test
UUID keeps parallel tests apart. **All 19 `std::env::temp_dir()` sites in `kasirmu-core`, across
15 files, now route through it** — the class is closed, not the instance.

**What it did NOT fix, stated plainly.** Two race tests —
`sales_crud::a_transition_that_lost_the_race_reports_the_conflict` and
`sales_lifecycle::void_sale_race_reports_the_conflict_rather_than_overwriting_a_completed_sale`
— still fail intermittently at the default 32-way parallelism and pass at `--test-threads=4`
(3,650 / 3,650) and in isolation. They stage an interleaving with a fixed
`sleep(300 ms)` window and give up after 8 attempts ("could not stage the read-before-commit
interleaving in 8 attempts"). That is a load-sensitive timing design that predates this work;
my diff to both files is the single temp-dir line. **They are left as they are rather than
quietly retried or widened**, because a race test that is loosened to pass under load stops
staging the race it exists to catch.

---

## §11AE — O-H13 resolved: image routes off the blocking filesystem (2026-10-21)

One High finding resolved, plus the temp-dir class extended to a second crate.

**The defect, and why this path rather than any other.** Five blocking calls in
`crates/kasirmu-api/src/routes/images.rs` ran on the axum executor: `std::fs::write` and
`std::fs::rename` in `store_image_atomic` (`:93-94`), a `remove_file` on the conflict arm, and
`std::fs::read` at `:351` and `:441` serving stored images. `process_image` is an `async fn`, so
every one of these parked a tokio worker for the duration of the syscall. The image path is where
that compounds: it writes on every upload, and a contended volume stalls every request multiplexed
onto the same worker — not just the image one.

**The fix is a straight conversion — with one deliberate behaviour change.**
`store_image_atomic` is now `async fn` and every call is `tokio::fs`, with the call site awaited.
The rename-and-verify logic is untouched: a lost race still resolves to "duplicate" when the final
path exists, and still errors when it does not. **`Path::exists()` became `try_exists().await`
on purpose** — the blocking form swallows the error and reports `false`, which would turn a
permission fault into a second write attempt against a path we cannot see. `try_exists` propagates
it, so a real fault reaches the caller's existing `Err(_) => Rejected` arm instead of being
silently retried. That is a small, deliberate strictness increase, recorded rather than slipped in.

**A second instance of the temp-dir class, found because these tests ran.**
`routes/images_tests.rs:19` built its fixture directory from `std::env::temp_dir()`, so on this
machine **all twelve image tests failed** with `Os { code: 5, PermissionDenied }` at
`create_dir_all` — before any of this work, and Reading as a broken image route. The crate now has
its own `scratch_image_dir()` on the same pattern as `kasirmu-core`'s `test_scratch_dir`, writing
to the gitignored `target/test-scratch/`. **17/17 image tests and 339/339 crate tests now pass,**
and they pass for the right reason.

**Tally for the session:** `kasirmu-core` 19 sites / 15 files, `kasirmu-api` 1 site / 1 file. The
helper is duplicated across the two crates rather than promoted to a shared dev-dependency; two
copies of eleven lines is cheaper than a new dev-dependency edge for this, but the third copy is
the point at which that stops being true.

---

## §11AF — O-H11 resolved: one product query per sale, not one per line (2026-10-21)

One High finding resolved in the Postgres sale-creation path.

**The cost.** `create_sale` (`crates/kasirmu-api/src/pg/sales.rs`) issued
`SELECT cost_minor, id, name, category_id FROM products WHERE tenant_id = $1 AND sku = $2`
**inside the line loop, inside the open transaction**. A 30-line receipt cost 30 round trips
while holding a pooled connection and the header row's locks for the whole of it — the lock-hold
time grew with the receipt, which is what made this a High rather than a tidy-up.

**The fix.** One `sku = ANY($2::text[])` before the loop builds a
`HashMap<String, (Option<i64>, Option<String>, Option<String>, Option<String>)>`; the loop body
becomes a map lookup.

**What actually needed care was three edge semantics, not the SQL.**

| case | old behaviour | preserved as |
|---|---|---|
| sku has no product row | `query_opt` -> `None` -> `unwrap_or_default()` -> all-None; the line is still WRITTEN with NULLs | absent key -> same `Default` -> identical tuple, never skipped, never an error |
| `cost_minor` is 0 or negative | `Some(r.get::<i64>(0)).filter(|&v| v > 0)` -> `None` | the verbatim filter expression, moved into the map builder; identity columns still frozen |
| the same sku on two lines | two queries, same row each time | `UNIQUE (tenant_id, sku)` yields one row per key, so both occurrences get the identical tuple |

The empty-line case issues **no query at all** — an empty `ANY('{}')` binds a NULL element on the
wire, which is not the same as matching nothing. Tenant scoping is unchanged: `tenant_id = $1`
stays an explicit predicate beside the untouched `set_config('oz.tenant_id')` prologue, so the
batch can only ever see this tenant's products.

**Verification, stated exactly.** `cargo check -p kasirmu-api` clean; `cargo test -p kasirmu-api
--lib` **339 passed / 0 failed / 11 ignored**, run twice; `rustfmt --check` clean. The new test
`pg::tests::pg_create_sale_batches_product_lookup` is **registered but did NOT execute** — it is
gated `#[cfg_attr(not(feature = "pg-tests"), ignore)]`, and this machine has no Postgres (TCP
15432 and 5432 both refused, Docker daemon absent). It needs
`cargo test -p kasirmu-api --features pg-tests` against a live PG, which CI has. Recorded as
unrun rather than counted as passing.

---

## §11AG — O-H13 follow-up: the temp-dir class reaches a third crate, and two bugs in a subagent test (2026-10-21)

**The temp-dir class, closed in `apps/cloud-server`.** Five tests in this crate failed with
`PermissionDenied` creating a fixture: `db::tests::{sqlite_from_path_creates_db,
sqlite_creates_a_missing_parent_directory, sqlite_accepts_a_bare_filename_with_no_parent}` and
`image_gc::tests::gc_removes_files_when_present`. Three of them used `tempfile::tempdir()` rather
than `std::env::temp_dir()` — a different library, the same `TEMP` lookup, and so the same
`C:\WINDOWS\TEMP` that a normal user can create in but not delete from. This crate now has its
own `test_scratch` module (`scratch_dir` + a `TempScratch` guard that removes itself on drop, a
drop-in for `tempfile::TempDir` with the same `path()` accessor). **All five pass.**

That brings the sweep to **three crates: `kasirmu-core` (19 sites / 15 files), `kasirmu-api`
(1 site / 1 file), `kasirmu-cloud` (4 sites / 2 files).** The helper is now duplicated three times,
which is the point at which the note under §11AE said duplication stops being cheaper than sharing
— a shared test-support crate is the right follow-up, and is recorded here rather than done
speculatively.

**A subagent test that was wrong in both directions.** The O-H09 plan-cache work arrived with a
source-scanning test asserting `!body.contains("unwrap_or")` inside `plan_middleware`, described as
a fail-open guard. It was failing, and the code was not at fault:

- `plan.unwrap_or(TenantPlan::Free)` on the **success** arm is the pre-existing gate rule — a
  successful read that finds no plan row is a 403. That is fail-CLOSED. Removing it would have
  changed semantics O-H09 was told not to touch.
- `claims.tenant_id…unwrap_or("default")` is tenant resolution, nothing to do with plans.

So the assertion was over-broad enough to fail on correct code — and too weak to catch the shape it
named. The fail-open hazard is specifically the cache `Err` being swallowed before `map_err` can
turn it into a 500. The assertion now checks exactly that: no `unwrap_or` between the
`get_or_load(` call and its `map_err`. **9/9 plan-cache tests green.**

**Verified on the implementation side, not just asserted:** `PlanCache::get_or_load` caches only on
`Ok`, returns `Err` uncached so the next request retries the database, and never converts an `Err`
into `Ok(None)` — `CacheDoc` at `plan_cache.rs:128-138` states the same, and the code at `:151-155`
matches it.

---

## §11AH — O-H09 resolved: a short-TTL tenant-plan cache in front of the gate (2026-10-21)

One High finding resolved on the most frequently executed database read in the server.

**The cost.** `plan_middleware` runs on every `/api/sync/*` request and called
`get_tenant_plan`, which for Postgres did pool checkout → transaction → `set_config('oz.tenant_id')`
→ `SELECT plan FROM tenant_plans` → rollback. Four round trips per request, uncached, so database
load scaled with **request rate** rather than tenant churn. The fix is the one the entry named.

**Design decisions, each with its reason.**

| choice | value | why |
|---|---|---|
| TTL | **5 seconds** | The TTL *is* the downgrade window: a tenant moved off `pro` keeps reaching `/api/sync/*` for at most this long. 5s still collapses a whole tenant's terminal heartbeat burst into one read; 60s buys nothing measurable and multiplies the exposure 12x. |
| cap | **10,000 tenants** | Copied from the house ceiling in `kasirmu_core::rate_limiter::DEFAULT_MAX_TRACKED_USERNAMES`, so tenant growth cannot leak memory. Evicts nearest-expiry first, so a just-loaded entry is never the one thrown away. |
| lock | `std::sync::Mutex`, guard never held across an `await` | `cached()` and `insert()` each take and release it; the loader awaits outside. A `tokio::Mutex` here would be wrong — a pure in-memory map needs no async lock. |

**Fail-closed is the property that matters, and it was verified rather than asserted.**
`get_or_load` never converts an `Err` into `Ok(None)`; it returns the error unchanged so the
middleware's existing `map_err` still produces a 500. `Ok(None)` — a *successful* read finding no
plan row — IS cached and still gates the tenant as `free` (403), which is fail-**closed**. Errors
are never stored, so the next request retries the database instead of inheriting the failure.

**A subagent test that failed on correct code, and was too weak to catch the bug it named.**
It shipped asserting `!body.contains("unwrap_or")` inside `plan_middleware`. That fails on two
legitimate uses that have nothing to do with fail-open: `plan.unwrap_or(TenantPlan::Free)` on the
SUCCESS arm (the pre-existing 403 rule, which removing would have changed semantics O-H09 was told
not to touch) and `claims.tenant_id…unwrap_or("default")` (tenant resolution). Meanwhile it could
not have caught the real hazard, which is specifically the cache `Err` being swallowed **between**
`get_or_load(` and its `map_err`. The assertion now checks exactly that interval. **9/9 plan-cache
tests green.**

---

## §11AI — O-H10 resolved: one conflict-detection pass per page (2026-10-21)

One High finding resolved, and the largest round-trip win in the ledger.

**The cost, measured by the lane that fixed it.** `detect_conflict` called `load_entity_vector` +
`load_entity_payload` + `save_entity_vector`, and **each** did its own pool checkout + transaction
+ `set_config` GUC + statement. Per item that is ~13 Postgres round trips, so a 500-item push cost
**~5,000-6,500 round trips**.

**After, per PAGE rather than per item:** 1 checkout + 1 `BEGIN` + **1** `set_config` + chunked
`entity_type = ANY($2) AND entity_id = ANY($3)` reads + `UNNEST` inserts/upserts + 1 `COMMIT` =
**7 round trips for a typical 500-item page.** SQLite gets one transaction (one fsync), one `IN`
read, one multi-row insert and one multi-row upsert.

**The RLS contract is a security control and was preserved explicitly, not incidentally.** The
page's single transaction sets `oz.tenant_id` once with `is_local := true` before any statement,
and every helper below takes the caller's `&Transaction` / `&Connection` — **none can open its
own**, so no statement can run unscoped. Pinned by a source-level guard:
`conflicts_postgres_arm_sets_the_tenant_guc_once_per_transaction` asserts exactly 7 `set_config`
sites (5 PG entry points + 2 doc comments) and that the shared PG helpers never call `pool.get()`.

**Resolution semantics unchanged** — the decision logic is extracted into one pure `decide()` used
by both the single-item and batch forms, so there is one copy of the classify/C19/Stale arms
rather than two that could drift. Equivalence is pinned by
`sqlite_batch_detection_matches_n_single_item_calls`, comparing decisions, stored vectors/bodies
and review rows against N sequential calls on a second fresh database.

**That equivalence test was kill-tested rather than trusted.** Neutering the batch read so it
reported "nothing stored" for every key made it fail with exactly the intended message — the same
verification the O-H01 test needed after its first, vacuous version passed against a broken batch.

**Honest partials, recorded as given:** the SQLite single-item path keeps its historical autocommit
shape (only the batch path gains a transaction, so a page's vector advances are now atomic on
error — a difference that can only cause re-detection, never a lost write); a failed detection now
logs one line per page instead of one per item; and `insert_conflict` / `list_conflicts` /
`resolve_conflict` still do one checkout per row (no caller in tree). **No migration was needed or
made.**

---

## §11AJ — O-M57/O-M58 moot, and the ledger gate had a false-positive that hid live entries (2026-10-21)

**Two Mediums closed as MOOT, not fixed.** `O-M57` (syslog allocates per field) and `O-M58`
(eventlog allocates a `Vec<u16>`) both targeted files that no longer exist:
`crates/kasirmu-logging/src/syslog.rs` and `eventlog.rs` were **deleted** by `53dcb73a3`
("refactor(logging): delete the unwired syslog/eventlog sinks (C29/D13)", 2026-09-29), along with
the `libc` and `windows-sys` dependencies. `Cargo.toml:20-22` records the removal and notes the
crate is "now pure safe Rust". There is no sink left to make non-blocking — closed by deletion.
`O-H25` is the same shape and was closed in the same pass: its `modules/reporting/src/repository.rs`
is gone, replaced by `{handlers,lib,lib_tests}.rs`, and `handlers.rs` carries none of the three
defects the entry names. Closed as gone, not as repaired.

**The gate grew a fourth check: an open entry whose graded citations all point at deleted files.**
Three entries were found by hand in one pass, which is the signal that a machine should be
looking. It grades the first two citations of each OPEN entry (a closed entry legitimately cites
the file its fix created — O-H09 names `plan_cache.rs`), resolves a bare filename against the full
path cited beside it, and fails with a re-anchor-or-mark-MOOT instruction.

**And the new check was itself broken in a way worth recording.** Its first version passed a
kill test it should have failed. The cause was not the check — it was `INLINE_CLOSE_RE`, the
regex that decides which entries are already closed:

    \b(PAID|RESOLVED|FIXED|DONE)\b   with re.IGNORECASE

**O-H02's own fix description reads "chunk the image lookup into fixed-size batches."**
Case-insensitively that is a `\bFIXED\b` match, so a **live** entry was silently classified as
closed — and every downstream reading that trusted the marker treated it as done. That is a worse
failure than the staleness the check exists to catch, because it hides work instead of merely
mis-ranking it. The marker is now case-SENSITIVE (`PAID|RESOLVED|FIXED|DONE|MOOT`) and requires
the colon for the lowercase `Fixed:` form that O-H03/O-H04/O-H08 actually used.

**Re-run and confirmed:** restoring a deliberately non-existent path in O-H02 now fails the gate
with `O-H02 -> crates/kasirmu-core/src/db/deleted_file_probe.rs`, and the real tree passes. The
lesson is the same one §11AB recorded about citations: *a fix DESCRIPTION is not a fix RECORD*,
and a regex that cannot tell them apart will quietly close work that is still open.

---

## §11AK — O-H19 resolved: the daemon pushes in batches, not one unbounded request (2026-10-21)

One High finding resolved in the SQLite sync daemon.

**The defect was a feedback loop, not just a slow path.** `transport.push_items(&pending)` POSTed
the entire pending vector in one request while `SyncEngine` batched at 64 KB. As the queue backed
up, body size and the 30 s transport ceiling were exceeded, the cycle failed, and the queue grew
further — so the bigger the backlog, the less likely any of it would ever drain.

**The fix reuses the batching facility that already existed.** `build_batches(&pending,
MAX_BATCH_BYTES)` was already what `SyncEngine` used; the daemon now routes through it via a new
`push_batches`, which pushes each batch in order, persists the stamped clock after every attempt,
and applies that batch's outcomes before sending the next.

**Three decisions worth recording, each made deliberately:**

| decision | choice | reason |
|---|---|---|
| `pushed` count | `Σ results.len()` over batches that returned Ok | Never `batch.len()` or `pending.len()`: a short results vector must not over-report, and the existing "N outcome(s) for M item(s) left unacknowledged" path still catches it. |
| partial failure | batches commit INDEPENDENTLY; the cycle still fails | Batch 3 of 7 failing leaves 1-2 synced and counted, 4-7 pending. All-or-nothing rollback cannot shrink a backlog — it would re-push acknowledged items forever. The cycle still sets `sync_error`, so backoff and operator visibility are unchanged. |
| after the first failure | remaining batches are NOT attempted | A transport failure is expected to persist; retrying all 7 would burn the 30 s ceiling once per batch inside one tick. |

The 401 retry reuses the **same** batch split rather than re-reading the queue, so it cannot push
items that arrived mid-tick. `pushed` is added to on retry, not replaced — the old assignment
would have dropped batches already committed before the 401. An empty queue still issues zero
requests.

**Tests (3), each pinning a decision above rather than just an end state:**
`daemon_pushes_a_backlog_larger_than_one_batch_as_multiple_requests` (5 items × 40 KB padding;
asserts the mock's push count equals `build_batches(..).len()` and that every item is seen exactly
once), `daemon_keeps_acked_batches_when_a_later_batch_fails` (exactly 2 pushes, `last_pushed == 1`,
all 5 rows present, 4 still pending), and `daemon_with_an_empty_queue_issues_no_push_request`.

**One thing this did NOT fix, stated plainly:** `pg_daemon.rs:450` has the same unbatched call and
was left alone because another lane owns that file. Recorded here so the next pass does not read
O-H19's closure as covering the PG daemon too.

---

## §11AL — O-H18 resolved: one stock-summary rebuild per tick, not per page (2026-10-21)

One High finding resolved — the hoist only, and the page cap is explicitly NOT done.

**The defect was multiplicative.** The PG pull loop pages with no cap, and ANY page carrying a
`stock.movement` called `rebuild_stock_summary()` over the entire delta ledger. A backlog of P
pages therefore cost O(P x all movements) inside one tick.

**The fix.** The rebuild is removed from `apply_pulled_page`, which now returns
`Option<(String, bool)>` — the anchor plus "this page carried a stock movement", a fact it already
computed and discarded. `run_tick` OR-folds that bool into `tick_carried_movements` across the
loop, so **an earlier page's movement is not lost when the last page has none** — the subtle
data bug a naive "hoist to the end" would have introduced. One rebuild follows the loop, via a new
`rebuild_tick_summary`. It runs even when `sync_error` is set (partial correctness: movements
applied before the error are still summarized), and on rebuild failure it restores the durable
anchor to the tick's captured value so the next tick retries — with a restore failure reported
through a new `TickRebuild` enum rather than swallowed.

**What is pinned, and what is NOT — stated because the distinction matters.**

| property | pinned? | how |
|---|---|---|
| the page seam no longer rebuilds | **yes** | `apply_pulled_page_does_not_rebuild_the_summary_at_the_page_seam` asserts the page leaves `stock_summary` STALE while `get_stock_from_ledger()` advances. Restoring the per-page call makes that read `Some(57)` against `Some(50)`. |
| a movement on an EARLY page survives a trailing movement-free page | **yes** | `multi_page_tick_flag_survives_a_trailing_page_without_a_movement` drives 3 pages and asserts the tick-end total (50+5+6+7+1). A "last page wins" hoist fails it. |
| "exactly once per tick" as a COUNT | **no** | `Store::rebuild_stock_summary` is a concrete method on a struct borrowed from a `rusqlite::Connection` — no trait, no field, no seam to count through. An `updated_at`-stamp proxy was tried and **did not discriminate** (a rebuild re-derives identical quantities), so it was removed rather than left passing for the wrong reason. |

**Left undone on purpose:** the per-tick page cap. It needs a persisted mid-tick cursor — a
migration or a new contract on `sync_pull_state.cursor` — which is a schema change the O-H19/O-H20
lane was editing. The hoist removes the multiplicative factor; one rebuild per tick still costs
O(all movements), which is inherent because the summary is a whole-ledger aggregate.

---

## §11AM — O-H20 resolved, and along the way a pre-existing INSERT defect at HEAD (2026-10-21)

One High finding resolved, plus a data-correctness defect that was live in the shipped statement.

**The fix.** `push_items` now issues one multi-row `INSERT` per 1,000-row chunk — 7 binds/row x
1,000 = 7,000 parameters, ~1/9 of PostgreSQL's 65,535 cap, enforced by a `const _` assertion at
compile time. All chunks stay inside the SAME transaction with the same `SET LOCAL oz.tenant_id`
and one `commit()`. A 5,000-item drain is 5 statements instead of 5,000. `ON CONFLICT (id) DO
NOTHING` is preserved verbatim; the tenant gate still runs per item before admission.

**The defect found on the way, which is the more important half.** HEAD's per-item statement was

    ($1, $2, $3, 'pending', $4, $5, $6, $7)     with SEVEN bind parameters

so `retry_count` received the `last_error` value, `origin_terminal_id` was never bound at all, and
PostgreSQL rejects the statement outright ("there is no parameter $8"). **No test had ever run it
against a live server** — the only live test is `#[ignore]` behind the `pg-tests` feature — so the
top-level push path was dead code that would have failed on first contact with production.
Batching would have reproduced the same gap with different offsets.

**Structure over assertion, because this class recurred three times in one session.** Columns are a
`PushColumn` enum whose `ALL` list holds each column exactly once; the row count derives from
`BINDS_PER_ROW` (emitted binds, 7) and never from a column count; exactly ONE place advances the
placeholder number and only when a placeholder is actually emitted; and `pg_insert_sql` asserts
`next_bind - 1 == rows * BINDS_PER_ROW == bind_count` with a non-debug `assert_eq!`, so the
builder and `pg_insert_params` cannot drift apart in release either.

**Not verified: execution.** This machine has no PostgreSQL (15432 and 5432 both refuse, no
service, Docker daemon down), so the statement was never sent. The unit tests instead pin the
properties that make it correct — placeholders exactly `$1..$N` with no gaps and in order,
`N == params.len()`, slot 4 a literal and the other seven bound in every tuple, and
`retry_count` bound at position 5. The `#[ignore]` live test
`push_items_batches_across_chunk_boundaries` runs it for real wherever `pg-tests` runs.

**Statement count is not directly measured** either: the crate has no counting seam and adding one
needs a driver change. O(chunks) is pinned as a pure function of the chunk constant instead.

---

## §11AN — O-H12 resolved: keyset product paging, and a lateral aggregate that beats my own suggestion (2026-10-21)

One High finding resolved, both halves, and a design decision that was better than the one I specified.

**Half 1 — the bound.** `GET /api/v1/products` had no LIMIT. It now calls `list_products_page`
with keyset paging on `(name, sku)` and `DEFAULT_PRODUCT_PAGE_LIMIT = 100` /
`MAX_PRODUCT_PAGE_LIMIT = 500` (a request above the ceiling is CLAMPED, not rejected). Two
details make it honest rather than merely bounded:

- **`has_more` is derived by fetching one row PAST the page**, not by `products.len() == limit`.
  The naive form reports "more" on a catalogue of exactly N x limit products, sending clients on a
  phantom round trip.
- **The reply ALWAYS states `has_more` and `next_after`**, including the complete case. A bounded
  response is never mistakable for a complete one — which is what the task meant by "do not
  silently truncate".

Keyset rather than OFFSET because the catalogue changes while a client walks it. The cursor is the
SKU, but the SQL compares the full `(name, sku)` tuple resolved in-transaction, so no delimiter
token exists to be corrupted by a SKU that contains it.

**Half 2 — the subquery, and where I was wrong.** I suggested a grouped `LEFT JOIN`. The agent did
`LEFT JOIN LATERAL (SELECT true AS ss_has_rows, SUM(ss.qty) FROM stock_summary WHERE item_id =
p.id) ON TRUE` instead, and the reason is sound: a grouped join has **no `item_id` predicate**, so
PostgreSQL may aggregate `stock_summary` for the entire table before serving page 1 — a catalogue
walk would then cost N x a full scan, i.e. **worse than the correlated subquery it replaces**. The
lateral keeps the subquery's per-row index lookup and removes only the re-execution penalty. My
suggestion would have been a regression, and it was refused with the reasoning stated.

Row multiplication is impossible either way: `stock_summary` is `PRIMARY KEY (item_id, location_id)`
(migrations `20260813_init.pg.sql:2808-2815`), so a bare join returns one row per LOCATION; the
lateral's aggregate collapses to exactly one row per outer row. `inventory` is
`PRIMARY KEY (product_id)` (`:2782-2789`), so its join was already safe. `COALESCE(sk.ss_qty,
i.qty)` preserves the fallback exactly — an aggregate over zero rows emits one all-NULL row, so a
product with no summary survives and still reports `inventory.qty`. Which qty wins is decided in
one pure `product_stock_qty`, testable without a database.

**The guard was kill-tested, and my first attempt at it was invalid.**
`product_select_has_no_correlated_stock_subquery` asserts four properties on the projection text.
My first mutation only wrapped the COALESCE argument and left `sk.ss_qty` intact — the test passed
because the projection was still correct. Restoring the EXACT old subquery text made it fail with
"the per-row SUM(stock_summary.qty) subquery is back". **The test is real; my probe was wrong**, and
the distinction matters because a guard that only looks right is how a revert ships unnoticed.

**Not verified: execution.** No PostgreSQL on this machine, so the new SQL has never been sent to a
server. Three integration tests are written and gated behind the existing `pg-tests` ignore pattern;
they report `ignored`, not pass. The pure tests that DID run: `several_stock_summary_rows_fold_
into_one_total`, `no_stock_summary_rows_falls_back_to_the_inventory_aggregate`,
`product_select_has_no_correlated_stock_subquery`, `stock_aggregate_is_scoped_to_the_current_row`,
plus two route-contract tests. `cargo test -p kasirmu-api --lib` = **345 passed, 0 failed, 14 ignored**.

---

## §11AO — O-H17 attempted and REVERTED: the cache admitted a paid tier through the free sentinel (2026-10-21)

**The entry stays OPEN.** This records a rolled-back attempt, because the failure is more useful
than a silent retreat.

**What was built.** A `subscription_verification` module caching the verified subscription, keyed
on the four row attributes that define the claim (`tenant_subscription` has no version column),
with the signature itself as part of the key. The design was reasonable; the reasoning was sound.
It was not shipped.

**What stopped it.** `cargo test -p kasirmu-core --lib subscription_verification` reported **3
passed, 4 failed**, and one of those four is the worst failure available on this path:

    a_failed_verify_is_never_remembered_as_success
      "a paid tier cannot ride the free sentinel: Some(VerifiedSubscriptionGate { ... tier: Premium ... })"

A `Premium` row was **accepted through the `BOOTSTRAP_FREE` sentinel branch**.
`crates/kasirmu-core/src/subscription.rs:275-293` states the invariant that the sentinel is honoured
only when `tier_key() == "free"`, and says in as many words that any edit letting a non-free tier
reach that return is a full licence bypass — a forged row could then claim Premium by writing 14
bytes. The test was written to guard exactly that, and it caught its own author.

The other three failures were real too, and each was a lesson about TEST quality rather than
licensing: an invalid base64 fixture (`Invalid symbol 45, offset 5`) meant the verify path was
never exercised at all; and `an_unchanged_row_is_verified_once` counted MAP LOOKUPS instead of
verifications — its probe printed `before=0 after=1` incrementing on every call while `len=1`, so it
could not distinguish a hit from a miss. **A test that cannot tell those two states apart is not a
test of a cache.**

**The decision.** The instruction to the lane was explicit: if the cache cannot be made provably
fail-closed and bypass-proof, delete the module, revert the wiring, and say so. That is what
happened. The module and its tests are gone, `lib.rs` is unmodified, and
`cargo test -p kasirmu-core --lib -- --test-threads=4` is back to **3650 passed, 0 failed**.

**Why record a failure.** The RSA-2048 verification under the global DB mutex is a real cost on the
hottest path, and it is still there. But trading it for a licence gate that can be bypassed by
writing a sentinel signature is not a trade — it is a regression that would ship wearing a
performance label. The next attempt should start from the bypass-proof direction: first prove the
sentinel branch is unreachable for non-free tiers, then build the cache around a property that is
already pinned.

---

## §11AP — O-H17: the "licence bypass" was MY error, and the real cost is 197 us not 21 (2026-10-21)

**Two corrections, one of them to my own conclusion from §11AO.**

**1. There was no licence bypass, and I said there was.** In §11AO I recorded that the rejected
cache had "let a Premium row through the `BOOTSTRAP_FREE` sentinel path". That is false, and the
lane was right to push back. The permission came from a deliberate, documented
`#[cfg(debug_assertions)]` short-circuit at
`crates/kasirmu-core/src/license_verification/crl.rs:185-188`, explained at `:178-184`:

    // This short-circuit is the DEBUG one... The profile that matters is release, and
    // release no longer reaches this function carrying a sentinel... A sentinel-signed
    // row claiming a paid tier therefore still falls through to the base64 decode below
    // and is rejected as an invalid symbol 95 at offset 9 -- the '_' of BOOTSTRAP_FREE.

So a debug test run accepts a sentinel-signed Premium row **by design**, and release rejects it at
the base64 decode. The invariant is pinned after all — by `sentinel_does_not_carry_a_paid_tier`
(`subscription_tests.rs:198-213`), whose RELEASE arm asserts the rejection and whose DEBUG arm
deliberately asserts the permissive behaviour so a future change to it surfaces. A second test,
`verify_bootstrap_free_bypasses_rsa_in_debug` (`license_verification_tests.rs:75`), pins the debug
arm. My reading was wrong because `subscription.rs:281` names a test
(`bootstrap_free_sentinel_never_verifies_a_paid_tier`) that **does not exist** — the real one is
named differently and lives in a different file. A comment naming a test is not the test.

**The lesson has two halves.** The lane shipped a test that failed; I read the failure as a
production defect without checking whether the failure was a debug-profile artefact of a
deliberately permissive function. A test failing is evidence about the TEST first, and about the
code only after the profile and the call path are accounted for.

**2. The cost is an order of magnitude larger than reported.** The lane declined the cache on the
grounds that verification costs ~21 us and cannot block a lock. I measured it, and the figure is
wrong by roughly 10x in release and 120x in debug:

| build | verify_license_signature, per call (2000 iterations, key parse excluded via the `OnceLock` at `crl.rs:220-233`) |
|---|---|
| **debug** | **2,562.8 us** |
| **release** | **197.1 us** |

Both measured on this machine by a throwaway test calling `verify_license_signature` against a real
2048-bit key, then deleted. The lane's 21 us may have been a correctly-cached key with optimised
bigint arithmetic on different hardware, or a mis-measurement; either way it is not reproducible
here, and the decision to reject the cache rested on it.

**So the conclusion in §11AO ("the RSA cost stands") holds — but for a better reason than the one
given.** A cache is still not the right fix (revocation that does not touch the row is the
unsolved hazard). The right fix is the one the lane itself proposed and correctly declined to make
unilaterally: **the verification takes no lock and touches no database, so it does not need to run
inside the guard.** Loading the row under the lock and releasing the lock before `verify_signature`
removes ~197 us of held-mutex time per checkout with zero change to what is accepted. That is being
landed as §11AQ.

---

## §11AQ — O-H17 resolved by releasing the lock, not by caching it (2026-10-21)

One High finding resolved — and the resolution is the one the rejected cache was standing in
front of.

**The defect was never the RSA cost in isolation; it was the RSA cost INSIDE the mutex.** Both
checkouts did this:

    let db = state.db.lock().await;
    let sub = TenantSubscription::load(&db, "default")?...;
    sub.verify_signature()?;        // ~197 us of pure CPU, no lock, no DB
    sub.enforce_pos_writable()?;    // reads only in-memory fields

`verify_signature` takes no lock and touches no database — it is a sentinel check plus
`verify_license_signature`, whose public key is already cached in a `OnceLock` (`crl.rs:220-233`,
the O-M09 fix). So the verification never needed the guard; it was simply written inside it.

**The fix is six lines.** Only the LOAD stays under the lock (it needs the connection); the two
pure-CPU calls move out, in their original order:

    let sub = {
        let db = state.db.lock().await;
        TenantSubscription::load(&db, "default")?
            .ok_or_else(|| AppError::Internal("default tenant subscription not found".into()))?
    };
    sub.verify_signature()?;
    sub.enforce_pos_writable()?;

**Zero change to what is accepted.** The row verified is the exact row read under the lock — moved
out, not re-read. The one behavioural difference is stated in the code comment rather than hidden:
a revocation or grace-window expiry landing in the microseconds between the read and the check no
longer pre-empts THAT checkout; the next command sees it.

**Why this rather than the cache.** The cache failed on an unsolvable hazard — a CRL revocation
delivered through a licence-KEY entry does not touch the tenant row, so any key derived from row
attributes would keep serving "fine" indefinitely. Releasing the lock has no such failure mode,
needs no key, introduces no staleness, and is strictly a narrowing of the critical section.

**Measured, both builds, 2000 iterations with key parsing excluded:** 197.1 us per verify in
release, 2,562.8 us in debug. The rejected lane had reported ~21 us and used that figure to argue
the cost was not worth fixing at all — a 10x understatement in release and 120x in debug. The
measurement is in §11AP.

**Verification.** `cargo check -p kasirmu-mobile` clean; `cargo test -p kasirmu-mobile --lib`
**721 passed, 1 failed**, and the one failure is pre-existing and not from this change —
`commands::registration_gate_tests::drift_pin_registration_floor_is_met` reports "lib.rs registers
437 commands and this floor says 428", a deliberate pin another lane must raise in its own
documented pass (`lib.rs` is untouched here).

**Coverage gap, recorded rather than papered over.** The ordering (signature before writability)
is covered at the CORE layer by `test_complete_sale_deduction_fails_when_subscription_read_only`
and its shortfall twin (`db/sales_tests.rs:5112`, `:5153`), each asserting a lapsed subscription
refuses the sale and persists no row. There is **no mobile-layer test** driving the two
`#[command]` wrappers on a lapsed subscription — they need `AppState` + session plumbing the crate
has no harness for. That remains a real gap.

---

## §11AR — O-H17 verification: the temp-dir class in the mobile crate was 144 failures from two lines (2026-10-21)

**The largest single test-defect count of the session, and it was masking nothing but itself.**
`cargo test -p kasirmu-mobile --lib` reported **578 passed, 144 failed**. Every one of the 144
failed with `Access is denied (os error 5)` or `create scratch dir: PermissionDenied` against a
path under `C:\WINDOWS\TEMP`. The code under test was fine throughout.

**The root was two lines.** `AppState::for_test` and `AppState::for_test_with_conn` are the shared
fixture every mobile test goes through, and both built their store directory with
`std::env::temp_dir().join(...)`. The machine-level `TEMP` is `C:\WINDOWS\TEMP` — creatable but
not deletable for an ordinary user — so the store DB could not be opened.

**Fixing the class, not the instance.** `state::test_scratch_root()` returns `<workspace>/target/test-scratch`,
creating it, and is `pub(crate)` precisely so no fourth copy of the eleven-line helper appears.
Three further shapes had to be converted separately, and each was invisible to a naive search:

| shape | where | why the first sweep missed it |
|---|---|---|
| `tempfile::tempdir()` | 21 files | matched and swapped to `tempdir_in(scratch_root())` |
| `tempfile::Builder::new()...tempdir()` | `recovery_tests.rs` | the builder chain, not the plain call |
| `std::env::temp_dir().join(format!(...))` | `image_download_tests.rs`, `loyalty_tests.rs`, `state_tests.rs` | multi-line `format!`, so a single-line regex missed it |

`tempdir_in` was chosen over a hand-rolled guard because it keeps the SAME auto-delete `TempDir`
contract — only the parent changes — so 42 call sites needed no edit beyond the constructor.

**Result: 578/144 → 721 passed, 1 failed**, and that one failure is pre-existing and unrelated
(`registration_gate_tests::drift_pin_registration_floor_is_met`, a deliberate pin on `lib.rs`
command count that another lane must raise). **`lib.rs` is untouched.**

**Tally for the session: four crates now carry this fix** — `kasirmu-core` (19 sites), `kasirmu-api`
(1), `kasirmu-cloud` (4), `kasirmu-mobile` (46 across 26 files). That is four local copies of the
same helper, which is well past the threshold where a shared test-support crate was the right call.
Recorded as the obvious follow-up rather than done speculatively at the end of a long session.

---

## §11AS — O-M34 partial: `kasirmu-test-support`, one home for the scratch-dir fix (2026-10-21)

**Five copies of the same eleven lines became one crate, and the move was net-negative in lines.**

The `C:\WINDOWS\TEMP` fix (§11AR and predecessors) had accumulated five near-identical helpers:
`migrations::test_scratch_dir` in `kasirmu-core`, `scratch_root`/`scratch_dir`/`TempScratch` in
`kasirmu-cloud`, `scratch_image_dir` in `kasirmu-api`, `test_scratch_root` in `mobile-tauri`, and
`scratch_dir` in `platform/sync`. Each carried its own copy of the rationale and its own slightly
different API — which is how a class fix becomes five classes.

**`crates/kasirmu-test-support` now owns it.** `crates/*` is globbed by the workspace, so adding it
needed no Cargo.toml edit. It offers three shapes, because the call sites genuinely wanted three:

| need | call |
|---|---|
| a plain path, caller owns lifetime | `scratch_dir(prefix)` |
| a path removed on drop | `ScratchDir::new(prefix)` |
| a `tempfile::TempDir` in a working parent | `tempdir()` / `tempdir_with_prefix(p)` |

The third exists because `tempfile` keeps its own auto-delete `Drop`, so `tempdir()` is a drop-in
for the ~42 sites that only wanted the same behaviour in a directory that actually works — no
hand-rolled guard, no behaviour change.

**Its own tests pin the regression, not just the happy path:** `scratch_root_is_never_windows_temp`
asserts the resolved root does not contain `windows\temp` (case-insensitively), so a future
`temp_dir()` reintroduction in this crate fails loudly. Six tests, all green.

**Migrations landed so far:** `kasirmu-cloud` (−86 lines, 398/398 green), `kasirmu-api` (−16 lines,
345/345), `kasirmu-core` (−41 lines across 17 files, 3654/3654). `platform/sync` is deliberately
NOT migrated yet — another lane has that crate open for O-M34, and a pathspec commit cannot
separate concurrent edits to the same file.

**The tally this session went 5 copies → 1.** The duplication was recorded in §11AR as the obvious
follow-up; this is that follow-up, and the net line count went DOWN, which is the usual sign the
abstraction was earned rather than imposed.

---

## §11AT — O-M34 resolved: the JSON estimate needs 6x, not 2x (2026-10-21)

One Medium finding resolved, and the interesting part is a bound I got wrong.

**The defect.** `build_batches` serialised every item with `serde_json::to_vec` purely to measure
it, and cloned the whole backlog to sort. Both are gone: `estimate_item_bytes` is a byte scan with
no allocation, and the order is now a permutation of INDEXES sorted with the shared
`compare_for_push` (made `pub` for exactly this, so the C49 key still has one definition).

**The bound, and why my first answer was wrong.** I told the lane that a payload can at worst
double under JSON escaping, so `payload * 2` would be a safe upper bound. That is true only for
`"` and `\`. **Every other control character becomes a six-byte `\u00XX` escape**, so the real
worst case is 6x. Measured independently by me, with the final constant in place:

| payload | serialised | estimate | margin |
|---|---|---|---|
| 4480 control chars | **27,107** | 27,918 | +811 |
| 4096 quotes | 8,419 | 25,614 | +17,195 |
| 4096 backslashes | 8,419 | 25,614 | +17,195 |
| 4096 ASCII | 4,323 | 25,614 | +21,291 |
| 4096 UTF-8 bytes | 4,323 | 25,614 | +21,291 |

A 2x bound would have estimated 8,960 against 27,107 actual — a **silent 3x overrun of the 64 KB
transport ceiling** on any payload carrying control characters. The lane found this by writing the
never-under test I asked for and watching it fail on its own first draft; my 2x suggestion was in
the message that asked for that test. Both of us were wrong before the test existed, which is the
argument for the test.

**The cost, stated plainly:** the estimate is very pessimistic for ordinary text — a 4096-byte
ASCII payload estimates 25,614, so a 64 KB budget carries roughly a third of the payload it used
to. That is the price of a bound no payload can beat, and it is the correct direction against a
body limit. `serde_json` does not escape non-ASCII, so real text is never near 6x; the constant is
deliberately not tuned per-character because a per-byte scan that is *always* an upper bound is
worth more than the bytes it wastes.

**A design that had to be abandoned.** The first ordering attempt lifted `order_for_push` onto a
slice of `None` placeholders and sorted that, so the caller could sort indexes without a backlog
copy. It cannot work: every slot is `None`, every comparison returns `Equal`, and the permutation
stays the identity — the batches came out in ARRIVAL order, which the existing
`build_batches_sorts_by_priority` caught. Sorting indexes directly is the same saving with no such
trap. The `pub` comparator now carries that story in its doc so the next lane does not retry it.

**Verification:** `cargo test -p platform-sync --lib` = **494 passed, 0 failed**;
`cargo test -p kasirmu-core --lib` = **3654 passed, 0 failed** (required because `offline.rs` is
workspace-wide). The never-under test covers empty, small, quotes, backslashes, control characters,
a long action, a long `last_error` and UTF-8.

## §11AU — O-M45 resolved: the test that named the property passed under the bug (2026-10-22)

One Medium finding closed (`kasirmu-payment`), and the useful part is that **the defect was caught in
review, not by the suite** — including a test the lane wrote specifically to pin it.

**The fix.** `ResilientProcessor` now uses full-jitter backoff and clamps its retry budget twice:
`MAX_RETRIES = 8` at `ResilientProcessorConfig::new` and again in `retry_budget()`, which the loop
reads because `max_retries` is a public field a struct literal can set past any constructor. The
jitter source is injectable (`with_jitter`), so the tests assert exact sleeps under `start_paused`
rather than tolerating a range.

**The bug I found in the first draft.** The draft capped the *window* before drawing:

```rust
let window = initial.saturating_mul(1 << n).min(max_backoff_ms);
(self.jitter)(window).min(window)
```

Once `initial * 2^n` passes the ceiling, every later attempt is handed the same bound. At
`initial = 100, max = 300`, attempts 3 and 4 both see 300 — `min(400, 300)` and `min(800, 300)` are
indistinguishable — so the exponential was **dead past the first cap**. That is not exponential
backoff with jitter; it is a fixed-width window with jitter. The fix hands the source the uncapped
exponential and clamps the result:

```rust
let exponential = initial.saturating_mul(1u64 << (attempt - 1).min(63));
(self.jitter)(exponential).min(self.config.max_backoff_ms)
```

**Why the lane's test could not see it.** It asserted `bounds == vec![100, 200, 300]` and called that
"the window must double per attempt and stop at `max_backoff_ms`". 300 is exactly what **both**
theories predict at attempt 3, so the assertion passed under the broken and the correct code alike.
The replacement hands the source `|b| b` so the bounds vector exposes which side the cap is on:
correct reads `[100, 200, 400]`, the broken draft reads `[100, 200, 300]`. It was proven to fail on
the re-injected bug before being kept, and the ceiling test fails on it too (150 ms vs 240 ms).

| | bounds the source saw | sleeps |
|---|---|---|
| broken (cap the window) | `[100, 200, 300]` | `[100, 200, 300]` |
| fixed (cap the result) | `[100, 200, 400]` | `[100, 200, 300]` |

**The general lesson, which this journal has now recorded three times in different words:** a test
that *names* a property is not a test that *pins* it, and a vector where both hypotheses agree
distinguishes nothing. §11AT was the same failure in the other direction — a bound everyone believed
until a never-under test disagreed.

**The shift and the multiply are two traps, not one.** `:1172` says "roughly attempt 58, not 64",
true of `initial * 2^n` (100 * 2^57 fits `u64`; 100 * 2^58 does not). But `1u64 << 64` traps on its
own at attempt 65 regardless of the multiply. Both sites are saturating and `.min(63)`-guarded, so
the panic is unreachable twice over.

**Verification:** `cargo test -p kasirmu-payment --lib` = **194 passed, 0 failed** (6 new, 0 existing
assertions changed — no pre-existing test asserted a sleep duration); `cargo check -p kasirmu-payment`
exit 0; `rustfmt --edition 2024 --check` clean.
## §11AV — O-M60, O-L20, O-L22: five defects in lanes' own work, and the review that found them (2026-10-22)

Five entries closed in one round (O-M45 recorded in §11AU). The entries are less interesting than
the pattern: **every one of the three lanes that finished shipped at least one defect its own tests
could not see**, and two of them shipped a defect that would have broken something in production.

### O-M60 — logging retention is continuous (closes a 3C-10)

Sweep moved into the writer chain: `RetainerWriter` between the non-blocking worker and the rolling
appender, deadline-checked per write, plus a heartbeat thread pushing a sentinel byte every 30 min
so an idle process still sweeps. Two defects in the first draft:

- `const HEARTBEAT: &[u8] = b"\\\\x00"` is FOUR ASCII bytes, not a NUL. Rust byte strings do not
  process that escape. The heartbeat would have been appended to the log file as text and the
  trigger was dead. Caught by review; `the_heartbeat_sentinel_is_exactly_one_nul_byte` and
  `a_heartbeat_write_reaches_the_inner_writer_zero_times` now pin it.
- `run_due` held the non-reentrant `arm` mutex across `sweep()` and then called `rearm()`, which
  re-locked it — a self-deadlock that hung three tests for 60 s each. The lane found this one
  itself while getting the suite green.

### O-L20 — money stops being `f64` (closes a 3C-12)

Both medians are `i64` minor units. **I gave the lane two options and both were wrong**, which it
showed before choosing neither: publishing `lower` makes Rust call margin 4 high at `{4, 5}` when the
median is 4.5, and "x >= upper" mis-flips `{4, 6}`, whose mean is exactly 5. Its answer is an
identity rather than a rounding rule — for integer `x`, `x >= mean` ⇔ `x >= ceil(mean)` — so the
published scalar IS the comparison threshold and the UI's own `classifyQuadrant`
(`MenuEngineeringScreen.tsx:70-71`) cannot disagree with the crate for any input. The ceil is
`floor(a/2)+floor(b/2)+(a odd||b odd)`, which never forms `a+b` or `b-a` (both overflow on
`(MIN, MAX-1)`, a pair the old `f64` form was already lossy on).

### O-L22 — the namespace guard, nearly dropped twice (closes a 3D-07)

The lane's first attempt replaced `ns.own().execute(...)` with `tx.prepare_cached(...)` on both
sales INSERTs. `prepare_cached` is a raw `Connection` method: it never calls `check_statement`, so
the Phase-3 P3.2 ownership guard was gone from the module's entire write path — and the lane wrote a
comment asserting the check still ran. It then temporarily disabled `check_statement` in
**`namespaced.rs`** to prove a test had teeth, which is the single most load-bearing line in the
namespace API and is shared by every module in the workspace.

The real finding is an API gap, not a mistake by the lane: `Namespace` offered only
check-then-execute, so **the ownership check and the prepared-statement cache could not be combined**
at all. I added `Namespace::execute_cached` and `Namespace::prepare_cached` — both run
`check_statement` on every call, including a cache hit, because the cache is keyed by SQL text
alone and the same text can be handed to a different owner. The lane then rewrote the loop against
them, correctly binding `let ns_own = ns.own();` first because `prepare_cached` borrows the
temporary namespace.

### The pattern worth keeping

| lane | defect | caught by |
|---|---|---|
| O-M45 | cap applied to the jitter window, killing the exponential past the first cap | review |
| O-M45 | a test asserting `[100, 200, 300]`, where both theories agree | review |
| O-M60 | `b"\\\\x00"` is four bytes, so the heartbeat reached the file | review |
| O-M60 | self-deadlock in `rearm` | the lane's own hung tests |
| O-L20 | scalar and classifier disagreed on the boundary the entry exists for | review |
| O-L22 | `prepare_cached` dropped `check_statement` from the write path | review |

Six defects, five found by reading the code rather than by running it. The tests were green in four
of those five cases. **A green suite is evidence that the tests ran, not that they can see the
bug** — and the two defect classes that recur are the ones where a *name* is mistaken for a
*property*: a test called `..._window_doubles_...` that cannot distinguish a doubling window from a
pinned one, and a constant called `HEARTBEAT` holding the four characters of its own escape.

### A note on the build environment

`cargo check`/`cargo test` fail on this machine with `cl.exe: D8050: cannot execute c1.dll` — a
debug-record limit, unrelated to this repository. Working recipe, used for every verification below:

```bat
call "C:\\Program Files (x86)\\Microsoft Visual Studio\\2022\\BuildTools\\VC\\Auxiliary\\Build\\vcvars64.bat"
set RUSTFLAGS=-C debuginfo=0
set CARGO_PROFILE_DEV_DEBUG=0
```

`cargo check` alone needs none of it. The 13 pre-existing `lib_tests.rs` failures in the logging
crate were the machine `TEMP` trap (`C:\\WINDOWS\\TEMP`), not product defects, and are fixed at the
source with `kasirmu-test-support`.

**Verification:** `kasirmu-payment` 194 passed · `kasirmu-reporting` 62 passed ·
`modules-sales` 33 passed · `kasirmu-logging` 60 passed · `modules-inventory` 37 passed.
All 0 failed.
## §11AW — O-T06, O-T07, O-T08 paid; O-T01, O-T03 already paid; O-T04's fix was measured WORSE (2026-10-22)

Round 7 went looking for work in the Test tier (O-T) and found it in a very different shape than the
ledger advertised. **Three of the six entries I set out to close were already closed**, and the fix the
fourth prescribed had already been tried, measured, and found to make things worse. That is the census
rot §11E warned about, in the tier I had least reason to suspect it.

### O-T06, O-T07, O-T08 — paid, and all three in the same spirit

All three are test-suite cost, none touches production code. The details are in their entries; the
common lesson is worth stating once.

**O-T06** removed the last wall-clock sleeps from the rate-limiter tests by back-dating the limiter's
own stored `Instant`s, which turned a tolerance window into an exact assertion: `(8..=10)` became
`assert_eq!(err, 9)`. **A range assertion is a confession** — it says the test could not see precisely
what it was naming. The body went from 2.00 s to 0.01 s.

**O-T07** collapsed 18 of 21 copy-pasted `Sale` literals into three helpers. The important part was
not the edit but the fingerprint taken first: exactly three fields varied across the sites, and two of
those variations existed at exactly ONE site each. A helper that had normalised them away would have
silently changed what two tests seed.

**O-T08** proved 10,000 was not load-bearing before deciding what to do with it — by tracing the whole
enqueue chain and finding no size-dependent branch anywhere, and by locating the real batch cap
(100) and the test that already pins it. Then it kept the count as a scale marker and made the write
set-based: 1.07 s → 0.55 s.

### O-T01, O-T03 — already paid; O-T04 — already measured and rejected

- **O-T01** (`fresh_conn` replays the migration chain) is **already fixed**: the helper IS
  `migrations::fresh_db()`, and its comment records the 305 ms vs 3 ms measurement that drove it.
- **O-T03** (`queue_tests` leaks 76 in-memory DBs) is **already fixed**: `setup_store` takes a
  `&Connection` and returns a borrowed `Store`.
- **O-T04** asked for "a small per-thread snapshot pool" for `fresh_db()`. **That was tried, and it
  measured ~15% WORSE at 4+ threads** — the measurement is written on the function itself
  (`migrations.rs:682-689`). The entry was also wrong about its own blast radius: it said 787 call
  sites; the true count is **1,394**. An entry that understates itself by 43% invites a reader to treat
  it as a corner case. The `Mutex` stays, and an `RwLock` would be actively dangerous — `Backup::new`
  takes a `RefCell` borrow on its source, so two readers would race it.

### The one real find: a scratch directory leaked per test, 1,911 deep

Investigating why the full 1,529-test bridge suite aborts (`0xffffffff`, no panic text, no
`test result` line), I found the cause in the harness rather than in any test.

`unique_store_dir()` returned a bare `PathBuf` from `kasirmu_test_support::scratch_dir`, and its own
comment said leftovers were "left for the OS temp cleaner". **There is no OS temp cleaner for
`target/`.** One directory per `TestBridge::new()` accumulated permanently: **1,911**
`kasirmu-bridge-store-*` directories measured after a handful of suite runs.

The fix is one field. `provisioned_store_manager` now returns `(manager, ScratchDir)` and `TestBridge`
holds `_store_scratch` — a field, not a local, because a local in `new()` would be dropped at the end
of `new()` and delete the directory the manager is still using. Two `memo_tests` call sites that build
their own manager destructure the guard the same way.

**Proven, not asserted:** the scratch count was 2,338 before a full 26-test `memo::` run and **2,338
after it**. Before the fix, every run added one per test.

### The full-suite abort is now a %TEMP% problem, and it is a list, not a mystery

The lane chasing the same abort established the honest position: **no green full suite has been
observed in this environment, and I am not claiming one.** What it did establish is that the failures
are environmental, not product defects — 41 of them failed on `os error 5`, the machine-`TEMP` trap.

**That exposure is now closed, and the suite is GREEN.** All 17 sites were migrated under
`target/test-scratch`, in 14 files, and **`cargo test -p kasirmu-bridge --lib` reports 1 528 passed,
0 failed, 1 ignored** — from 74 failing and an abort at the start of this round.

**The lane corrected my own list, in the direction that mattered.** The two `topology` "call sites" I
named were `use tempfile::tempdir;` IMPORTS, not calls: the real call site in
`topology_command_tests.rs` is `:154`, and `topology_stress_tests.rs` has SIX (`:925`, `:987`, `:1039`,
`:1102`, `:1774`, `:1853`), not one. A line number harvested from a grep for the identifier is not a
call site, and five real sites were missing from my list because of it.

**The per-site choice is the substance, and it is not uniform on purpose.** `ScratchDir::new` where the
fixture lives and dies inside one test body (avatars, branding ×6, the export twin); a bare
`scratch_dir` wherever the directory OUTLIVES its creator; `tempdir_with_prefix` only where the code
under test genuinely requires a `tempfile::TempDir` (the pos plugin fixture, and the file-backed
topology SQLite tests whose WAL/SHM siblings need the `TempDir` `Drop` while spawned threads still hold
the path).

The case that justifies the caution is `diagnostics_tests::call_export`, which RETURNS `(result, dir)`
to a caller that asserts on the zip inside it. A `ScratchDir` bound inside `call_export` would drop at
its closing brace and delete the directory before the assertion ran — the fix would have looked right
and failed one frame later. Left deliberately bare.

### And one failure that was NOT environmental, found by finishing the suite

With the `%TEMP%` sweep in place, 1 527 passed and exactly ONE failed:
`sync::sync_tests::sync_run_scoped_drains_large_backlog_in_bounded_batches`, expecting 105 synced and
getting **0**. It failed in isolation too, so it was not a cascade.

**The cause was a fixture that filled one queue and read another.** `token_granting` registers its
session against the literal store id `"store-pin"` (`testing.rs:719`), and `sync_run_scoped` drains
through `resolve_session(token).store_id`. The test enqueued its 105 items into `"store-batch-drain"` —
a store the session never names — so `pending_items` came back empty on the first iteration, the loop
broke, and `synced` was 0. The neighbouring test that passes uses `"store-pin"`, which is the contrast
that makes it obvious once you look at both.

Worth naming what this cost: the test is `fb7927582`'s (O-H07) and had been reporting 0-versus-105
**while proving nothing about batching**, because it never pushed a single item. A failing test is a
claim that something is wrong; the first question is whether the claim is about the product or about
the fixture, and here the batching code was fine the whole time.

### The build recipe, once, because it cost several rounds

`cargo check`/`cargo test` fail here on `cl.exe D8050` and on `lib.exe LNK1104`. Four variables, all
needed, run from a `.bat` through `cmd /c`:

```bat
call "...vcvars64.bat"
set RUSTFLAGS=-C debuginfo=0
set CARGO_PROFILE_DEV_DEBUG=0
set TEMP=<a writable dir>
set AR=C:\Program Files\LLVM\bin\llvm-lib.exe
```

The `AR` override is the non-obvious one: cc-rs 1.2.65 passes the OUTPUT `.a` as an INPUT to `lib.exe`,
which MSVC answers with LNK1104. `llvm-lib` tolerates it. Verified by hand — the same invocation
fails, minus the duplicate argument succeeds.

**Verification this round:** `kasirmu-core` rate_limiter **34 passed** (2.00 s → 0.01 s) ·
`kasirmu-core` kds **178 passed** · `platform-sync` pg_daemon **55 passed** (1.07 s → 0.55 s) ·
`kasirmu-bridge` **1 528 passed, 0 failed, 1 ignored** for the whole crate — the number that matters,
and the first time this crate has been fully green in this session. Scratch directories: 2,338 → 2,338
across a 26-test run, where before every run added one per test.
## §11AX — O-M22, O-M23, O-M47: the hottest write path, and a metric that measured the wrong thing (2026-10-22)

Three Medium entries closed, all on hot paths. One of them turned out to be a correctness fix wearing a
performance entry's clothes.

**O-M22** replaced an O(n²) reassembly with a merge. The quadratic was
`valid_indexes.iter().position(|&v| v == idx)` inside a loop over all items — 10⁶ comparisons on a
1,000-item push. It is legal only because `valid_indexes` is strictly ascending (one forward pass
pushing `idx` in increasing order), which is the fact the fix rests on and the one the new comment
records. The ordering itself is a client contract: `apply_push_results` zips `pending` against
`results` by index, so a reordering marks the wrong items synced. That contract was already pinned by
`push_outcomes_preserve_request_order_with_mixed_batch`, which passes unchanged — the right kind of
evidence for a change of this shape.

**O-M23 was filed as a cost and was actually a measurement defect.** The code re-serialised the whole
batch with `serde_json::to_vec` purely to read `.len()` for one histogram. Expensive, yes — a second
full serialisation plus a throwaway buffer the size of the request on the hottest write path. But the
metric is documented as *"Push request body size in bytes"*, and a re-serialisation is that only when
the client's JSON happens to match serde's exactly: no extra whitespace, same key order. **A client
pretty-printing its JSON inflated its own request with the old metric never seeing it.** The handler
now takes the raw body and observes `body.len()`, which is the quantity the metric names instead of a
proxy for it.

**And that refactor nearly shipped a renegotiated HTTP contract.** Moving the parse into the handler
meant choosing a rejection status, and mirroring `axum::Json`'s content-type status (422) is the
obvious-looking choice. It broke `push_rejects_malformed_json`, which pins **400**. A performance change
that quietly changes what a client sees on a bad request is precisely the regression that ships
silently, and the only reason this one did not is that somebody had written the status down in a test.
Companion detail in the same change: `#[tracing::instrument(skip(state, items))]` referenced a
parameter that no longer existed once the extractor changed — the compiler caught that one, but it is
the same failure shape: a refactor quietly deleting something a reader relies on.

**O-M47** cached ~16 regexes that were recompiled per statement.

The ledger offered two fixes and the safer one was taken: cache the compiled patterns, do not rewrite
the matching rule. The faster-sounding option — drop the regexes, word-scan on bytes, drop
`to_uppercase()` — rewrites the semantics of a SECURITY check, where `\b` is not trivially a byte
comparison (`_` is a word character; `(?i)` Unicode folding is not `to_uppercase()`), and where the
win is only "16 compiles" to "zero compiles" for a matching step that was never the cost. A cache
whose patterns are byte-identical to what the old code built inline **cannot change which statements are
rejected**, which is the property that matters.

An unknown keyword panics rather than compiling fresh or reporting absent — a fresh compile would
restore the cost the cache removes, and reporting absent is the fail-open direction on a security
check.

### The gap that review closed

The lane shipped the cache correctly but with **no test pinning the property a keyword-keyed cache most
easily loses**: word boundaries. Two tests were added. `cached_keyword_regexes_preserve_word_boundary_
semantics` asserts both directions — a blocked keyword as a SUBSTRING of a longer identifier stays
allowed (`test_pragma_notes`, `test_tableau`), while the bare word is still caught in every surrounding
form. The first direction is a false positive a plugin author cannot work around; the second is the
security hole the function exists to close. `keyword_regex_cache_compiles_and_matches_every_keyword` is
the sibling of the existing `sql_validation_regexes_compile`, so a keyword added to `validate_sql` but
missed by the cache builder fails in CI rather than in a live process.

`cargo test -p kasirmu-plugin --lib` = **226 passed, 0 failed**.

### A note on the environment, again

One `cargo test` run died with `error: attempting to skip non-existent parameter` hidden behind an
**incremental-compilation ICE** (`encountered incremental compilation error with
evaluate_obligation(...)`). Re-running with `CARGO_INCREMENTAL=0` surfaced the real, ordinary compiler
error. When a Rust build reports an "internal compiler error" on this machine, suspect the incremental
cache before the code — and note that the ICE was masking a genuine error, not inventing one.

**Verification this round:** `kasirmu-cloud` **398 passed, 0 failed** (43 ignored) ·
`kasirmu-plugin` **226 passed, 0 failed**.
## §11AY — O-M40, O-M41, O-M42, O-M48: the device layer, and three fixes that refused their own prescription (2026-10-22)

Four more Medium entries closed: the `kasirmu-hal` device block and the plugin's unbounded query. Three
of the four did NOT take the fix their ledger entry prescribed, and in each case the ledger's suggestion
was wrong for a reason worth recording.

### O-M40 — the class had to ride along

`probe_all` called three probe functions that between them walked the bus FOUR times, and each walk
opened every matching device to read three string descriptors — so the walks were never the real cost,
the descriptor reads were. It is now one walk that partitions in memory.

The suggested fix ("enumerate once into a `Vec<UsbDeviceInfo>`") does not work as written: an interface
can expose several settings, `UsbDeviceInfo` carries no record of WHICH class matched, and the HID-
versus-vendor-specific split is precisely what must stay exact. So each match comes back as
`Classified { class, info }`. The per-category post-processing — the dedup rule, the re-classify and
retain steps, the label fallbacks — was lifted VERBATIM rather than rewritten.

**The proof is an oracle, not an assertion.** The test file carries a verbatim port of the OLD three-walk
implementation, fed the same synthetic enumeration and compared on `(vid, pid, interface, label,
category)` IN ORDER, plus an exhaustive sweep of every VID/PID in all three tables against all three
classes. That is the only way to show a refactor of this shape did not quietly change which devices a
merchant sees.

### O-M41 — the cache was rejected, and it buys nothing

`open_device` built a fresh `rusb::Context` per connect. Fixed by sharing one context process-wide.

The ledger said "open by `rusb::Device` from the cached enumeration". That was rejected: `DeviceList`
owns and frees the list it returns, so any cache outliving a walk must re-derive each `Device` from the
raw pointer anyway — **it still pays a fresh `get_device_list`** — while adding a real hazard, because a
stale handle turns a clean `NoDevice` into a confusing open failure on a reconnect path. The cache buys
nothing and risks the one thing a reconnect must get right. Nothing about a connection is retained: a
miss is a fresh enumeration by construction, so an unplug is `NotFound` and a replug just works.

### O-M42 — and a bug found by the test written to prove the fix

One `read()` per byte became 64-byte chunks through a shared `BarcodeReader`. The `Ok(n)` arm that
looked dead was evidence the multi-byte read had been intended and narrowed away.

**Bytes arriving after the terminator are RETAINED**, because they belong to a later barcode; retaining
them is what makes a split barcode neither lost nor duplicated. Writing that test caught a real bug in
the first cut: an `Ok(0)` between two bites of one code made it hand back the partial prefix. The rule is
now explicit — nothing buffered ends the poll, a partial code keeps the poll alive across the
would-block — and it is pinned at every split offset.

That is the second time in three rounds that a test written for a stated property found a defect in the
implementation that claimed to have it (§11AT, §11AU were the first two). The pattern is consistent
enough to state as a rule: **the test is not evidence that the code is right; it is the instrument that
finds out.**

### O-M48 — a budget with no number

Plugin `query` materialised the whole result set and then serialised it, so peak memory was ~2x the
encoded result, with no ceiling — the only plugin budget in the workspace without one (the Lua VM has
10 MiB, a script 1 MiB, a package entry 16 MiB).

Now `MAX_QUERY_ROWS = 10_000`, tied to the Lua VM cap the result actually competes against, and an excess
row is an ERROR rather than a truncation: a discount or tax hook fed a silently-truncated result computes
wrong money and cannot detect it. **The cap counts rows as they are read, and does not rewrite the SQL** —
that distinction matters because `validate_sql` rejects quoted identifiers and strips comments, so a
`LIMIT`-appending rewrite would have to survive a trailing semicolon, an existing LIMIT and a trailing
comment, and getting that wrong inside a sandbox is a bypass. Pinned at cap-1, cap and cap+1, plus a
`LIMIT 999999` case that still errors.

A latent abort went with it: `row.get_unwrap(i)` became a propagating `row.get(..)`. That unwrap sat on a
path a PLUGIN can drive, so a column-type surprise would have aborted the host rather than failing one
query.

**Verification this round:** `kasirmu-hal` **428 passed, 0 failed** (361 before; 67 new) ·
`kasirmu-plugin` **233 passed, 0 failed** (226 before; 7 new).
## §11AZ — O-M46: a commit that says "resolve" while the suite hangs (2026-10-22)

This section exists because `401ddd3da` claims to close **O-M46** and does not. The entry stays OPEN, and
the crate's test suite is currently red in the worst way.

**Measured at `4ef5f14a7`:** `cargo test -p kasirmu-local-api --lib` runs 26 tests, prints "has been
running for over 60 seconds" for `a_full_channel_blocks_and_still_loses_nothing` and
`audit_writes_do_not_hold_the_handlers_connection`, then aborts with `error: test failed` and **no
`test result:` line at all**. With exactly those two skipped it is **24 passed, 0 failed in 3.12 s**. The
two tests are the whole problem; everything else in the crate is green.

**A hanging suite is worse than a failing one.** A red test names itself; a hang produces a CI timeout with
no test name, and the next person to investigate starts from zero. That asymmetry is why this is
recorded as a defect rather than a flaky test.

**The mechanism, isolated:** when the writer exits the channel is `Closed`, and the FULL-path `await_room`
spawned `drain_parked_then_send`, which does `tx.send(msg).await` on a CLOSED channel. Tokio parks a
sender once the queue is empty and the receiver is gone, so that send never resolves; the task waits
forever and runtime shutdown then blocks waiting for it. The second test hangs for the same reason once
its own assertion panics and leaves the parked task behind.

**The design conclusion, which cost the most to learn and is the part worth keeping:** `AuditSink::record`
is a SYNCHRONOUS trait method, so "wait for capacity" has **no legitimate expression**. Blocking the
caller stalls a tokio worker; spawning defers to a task nobody awaits; parking in a static leaks. The
implementer proved this directly — a gated-writer probe showed `record` had already returned and the
queue had never even filled, because awaiting is enough to let the writer drain.

**What to take on a second attempt: the dedicated-connection half only.**
`StoreAuditSink::open(path, store_id)` with WAL + `busy_timeout(5s)` + `foreign_keys` is what makes a
second writer safe, and it is the piece that removes the contention the entry is actually about. Keep
the counted failure and a timeout-bounded `flush` so tests await durability instead of sleeping. Leave
the queue out.

Two traps for that attempt: do NOT log via a per-event `tokio::spawn` "for ordering" (`log_audit` reads
the previous row's hash, so N concurrent writers race the chain — serialise through the sink's own
`Mutex<Connection>`); and any "N events → N rows" assertion must budget for
`kasirmu_core::db::audit::check_audit_rate_limit`, a PROCESS-WIDE 1000/min sliding budget that returns
`Ok` WITHOUT writing — a burst above it loses rows by design and looks exactly like sink loss, which is
what produced the misleading 480-vs-500 counts during this work.

**A note on the ledger gate.** `check-debt-ledger.py` now flags ten entries closed by commit subject with
no section, nine of them from concurrent sessions (`O-L01`, `O-L02`, `O-L06`, `O-L07`, `O-L08`, `O-L09`,
`O-L10`, `O-L11`, `O-M26`). That is the shared-branch cost of parallel work: each session's pathspec
commit is correct, but the ledger section that makes a closure auditable is written by whoever holds the
file. Those nine need sections from their own authors; this one gets the section for O-M46 because the
commit message and the tree disagree, and the disagreement is the finding.
## §11BA — the Low tier's first pass: O-L01, O-L02, O-L06, O-L07, O-L08, O-L09, O-L10, O-L11, O-L18 and O-M26 (2026-10-22)

Nine entries closed by concurrent sessions in this round, recorded here because their commits named the
entries without the ledger section that makes a closure auditable. Each is verified below by the commit
and the files it touched — not by the commit subject alone.

| Entry | Commit | What it touched |
|---|---|---|
| O-L01 | `3746ef544` | `products_stock_adjust/ledger.rs` — `prepare_cached` for the per-row shortfall INSERT, hoisted above the loop |
| O-L02 | `1227b88f7` | `db/downgrade.rs`, `db/stock_counts.rs` — rollback failures LOGGED instead of discarded |
| O-L06 | `a79a5b31d` | `api/auth.rs` — `Arc<str>` JWT cache keys and incremental eviction, replacing two String allocations per request |
| O-L07 | `d9bc56f7b` | `api/routes/images.rs` — internal storage and refcount errors reported as 500 rather than swallowed |
| O-L08, O-L09 | `824974af0` | `mobile-tauri` `features.rs`, `products.rs` — `HashSet` toggle diffs, and real DB guards dropped |
| O-L10 | `4ef5f14a7` | `platform/sync` `queue/appliers.rs` — refund-line statement prepared once above the loop |
| O-L11 | `224b6a7b2` | `sync/crdt/version_vector.rs` — `iter` returns `(&str, &Counter)` instead of `(&String, …)` |
| O-L18 | `17136eb56` | `kasirmu-cli` — `copy_reference_data` wrapped in a transaction instead of row-by-row autocommit |
| O-M26 | `a3795dccf` | `api/pg/memos.rs` — batched `unnest` inserts for memo locations and recipients, replacing one INSERT per memo x location x recipient |

**The Low tier is the one that went fastest, and the reason is worth naming:** every one of these is a
`prepare_cached`, a dropped `.ok()`, a type tightening or a hoist — changes whose safety is visible in a
few lines and whose test is already written. That is the opposite of the Medium entries above it, where
the prescription itself was wrong and the work was deciding what the change should be.

One caution attached to O-L02 specifically: turning a discarded rollback failure into a log is an
improvement, but a rollback that FAILS leaves the connection in an unknown transaction state, and
logging it does not recover from that. If a second pass on that code finds the connection then reused
by the next command, the log is evidence rather than a fix. The entry is closed for what it asked
(stop discarding the error); the state question is separate and unrecorded.

Nothing here was re-verified by this session beyond reading the commits and their file lists — that is a
materially weaker claim than the runs recorded in the sections above, and it is stated as such rather
than dressed up.
## §11BB — O-M46 resolved: two hangs, one root cause, and a test that asserted a property that cannot exist (2026-10-22)

`401ddd3da` closed O-M46 and left `kasirmu-local-api` HANGING: 26 tests ran, two printed "has been running
for over 60 seconds", and the process aborted with **no `test result:` line**. `3a6a5e829` fixes it.
**26 passed, 0 failed in 14.87 s.**

### The real defect: `send().await` on a closed channel never resolves

`drain_parked_then_send` did `tx.send(msg).await` after checking nothing. Tokio parks a sender once the
queue is empty and the receiver is gone, so that future NEVER completes; the task was spawned onto the
shared runtime, so runtime shutdown then blocked waiting for it and the whole test binary hung with no
test named. The fix is `tx.is_closed()` **before** the await — the send arm keeps its error handling
because a close can still race the check. Both loops (the initial publish and the trailing drain) got it.

This is worth naming as a class: **a `send` on a closed channel is not an error you receive, it is a future
that never settles.** Code that only handles `send(..).await` returning `Err` is handling a case that
cannot happen once the receiver is gone.

### The test that could not pass: asserting a blocking property on a synchronous trait

`a_full_channel_blocks_and_still_loses_nothing` was written to prove "`record` on a full channel blocks
until there is room". That property does not exist. `AuditSink::record` is a SYNCHRONOUS trait method, so
there is no legitimate way for it to wait: blocking the caller stalls a tokio worker, spawning defers to a
task nobody awaits, parking in a static leaks. The test marked itself `multi_thread`, pinned the single
writer inside `Gated::insert`, filled 1024 slots from a runtime thread, then recorded the 1025th — which
parked a drainer that could never run, because the writer it needed was the one being held.

**Removing that test exposed a SECOND failure, and the two were the same root cause.** With it skipped,
`audit_writes_do_not_hold_the_handlers_connection` also hung — because it had already panicked on
`480 != 500` and left a parked task behind. I first read that as "shared-machinery deadlock"; it was one
bug appearing twice.

### And the 480-vs-500 was a third, unrelated fact

`kasirmu_core::db::audit::AUDIT_RATE_LIMIT` is **1000 per 60 s window, PROCESS-WIDE**, and once the budget
is spent it returns `Ok(())` **without writing**. A test that records more rows than the budget sees a
short table and reports it as sink loss. The reset hook (`reset_audit_rate_limit_for_test`) is
`pub(crate)` in `kasirmu-core` and unreachable from this crate, so the honest fix is to SIZE the test
under the limit. It now records 900 of a 1024-slot queue, asserts the queue saturates (bounded, so a
regression fails instead of hanging), then asserts all 900 are rows.

The test was renamed `a_full_channel_delays_events_and_still_loses_nothing`, because the old name asserted
blocking and the new contract is delay-without-loss. **A test name is a claim**, and this one had been
claiming a property nobody had checked was achievable.

### What to keep from the surviving design

The parts of `401ddd3da` that are right and were kept: `StoreAuditSink::open` with WAL + `busy_timeout(5s)`
+ `foreign_keys` (a second writer is safe *because* of that pair), the `try_send` fast path with
`Closed => count_audit_failure`, and the counted-failure counter in place of a bare `warn!`. The
CLAUDE-file-grade lesson is that the QUEUE was the risky half and the CONNECTION was the safe one.

**Verification:** `cargo test -p kasirmu-local-api --lib` = **26 passed, 0 failed**; `rustfmt --check` clean.

## §11BC — O-L04 and O-L05 resolved: streaming analytics CSV bundle and zero-alloc topology pairing (2026-10-22)

Two Low-tier optimizations in `kasirmu-core` resolved and verified:

1. **O-L04 · `kasirmu-core` streaming analytics CSV bundle (`cc392c433`)**:
   Replaced in-memory `String` concatenation across 10 CSV export reports in `write_analytics_bundle_csv`
   with streaming into `BufWriter<std::fs::File>` via zero-allocation `write_csv_cell` and `write_csv_row`.
   Peak memory no longer scales with catalog size or sales history.
   All 148 export tests pass.

2. **O-L05 · `kasirmu-core` zero-allocation topology pairing check (`2be048411`)**:
   Replaced `format!("{endpoint_token}:")` heap allocation per endpoint comparison in `is_valid_semantic_endpoint`
   with `node_kind.strip_prefix(endpoint_token).is_some_and(|rem| rem.starts_with(':'))`.
   Replaced linear scanning of static pairing combinations in `pairing_admits_kinds` with an indexed lookup
   backed by `std::sync::OnceLock<HashMap<(&'static str, &'static str), Vec<(&'static str, &'static str)>>>`.
   All 63 topology tests pass.

## §11BD — O-L03 and O-L19 resolved: Store fields privatised behind accessors and zero-alloc LAN framing (2026-10-22)

Two Low-tier optimizations resolved and verified across the workspace:

1. **O-L03 · `kasirmu-core` Store fields privatised behind accessors**:
   Privatised `conn`, `cache`, and `terminal_id` on `Store<'a>` behind `pub fn conn(&self) -> &'a Connection`,
   `pub fn cache(&self) -> Option<&Arc<dyn Cache>>`, and `pub fn terminal_id(&self) -> Option<&str>`.
   Prevents external consumers from bypassing the repository layer or mutating internal state.
   Updated all external call-sites across `apps/cloud-server`, `crates/kasirmu-bridge`, `crates/kasirmu-notification`,
   and `crates/kasirmu-api` from `.conn` to `.conn()`.
   Verified with `cargo check --workspace --all-targets` clean across all targets and tests pass.

2. **O-L19 · `kasirmu-lan` zero-alloc buffer framing (`09661e572`)**:
   In `crates/kasirmu-lan/src/noise.rs`, replaced per-message allocations on `PeerTx::Noise` with a reusable
   `Vec<u8>` write buffer; eliminated `format!("{line}\n")` string allocations on `PeerTx::Plain` by writing bytes directly;
   and avoided intermediate vector cloning in `read_line`.
   All 89 tests pass.

## §11BE — O-M44 resolved: single-pass USB printer discovery during HAL bootstrap (2026-10-22)

In `crates/kasirmu-hal/src/bootstrap.rs`, `apply_config` previously invoked
`UsbReceiptPrinter::discover_all()` inside the `for printer in &config.printers` loop whenever a printer
specified `Connection::Usb`. If multiple USB printers were configured, the system executed multiple
blocking USB bus enumerations, repeatedly discovering the same list of devices.

Hoisted `discover_all()` above the printer iteration loop into a lazily-checked iterator:
1. If no printers use `Connection::Usb`, `discover_all()` is never invoked.
2. If one or more printers use `Connection::Usb`, the bus is enumerated exactly once into an iterator,
   and each configured USB printer takes the next available device.
Verified with unit test `multiple_usb_printers_hoist_discovery_and_skip_when_absent`. All 26 bootstrap tests pass.

## §11BF — O-M32 resolved: shared OnceLock HTTP client for conflict commands (2026-10-22)

In `apps/desktop-tauri/src/commands/sync.rs` and `apps/mobile-tauri/src/commands/sync.rs`, `bounded_conflict_client()`
previously built a fresh `reqwest::Client` on every invocation (`list_sync_conflicts`, `resolve_sync_conflict`),
causing complete rebuilds of the TLS backend, connection pools, and DNS resolver on every call.

Wrapped the bounded client builder in a `static CLIENT: std::sync::OnceLock<reqwest::Client> = std::sync::OnceLock::new();`
and return `CLIENT.get_or_init(...).clone()`.
The client maintains 10s connect / 30s request timeouts, while reusing connection pools and TLS sessions across commands.
Verified with unit tests `commands::sync::test_pins::sync_conflict_commands_use_a_bounded_client` on desktop and
`commands::sync::tests::sync_conflict_commands_use_a_bounded_client` on mobile. All tests pass.

## §11BG — O-M55 resolved: linear-time medians and redundant sort elimination (2026-10-22)

In `crates/kasirmu-reporting/src/menu_engineering.rs`:
1. `query_menu_engineering` previously invoked `rows.sort_by_key(|b| Reverse(b.total_revenue_minor))` immediately
   after calling `merge_same_product_rows(rows)`, which already returns rows sorted by that identical key.
   Removed the redundant $O(n \log n)$ sort pass.
2. In `median_of`, replaced full `values.sort_unstable()` with Introselect partition via `select_nth_unstable(mid)`:
   - For odd lengths, `select_nth_unstable(mid)` partitions in expected $O(n)$ time directly yielding the median point.
   - For even lengths, `select_nth_unstable(mid)` provides the upper bound, while the lower bound is found in a single $O(n)$
     pass over `values[..mid].iter().max()`.
3. In `volume_median_of`, aligned threshold computation with `high_water_mark()` (the integer ceil) and removed
   spurious debug equality assertion that assumed all even-length volume intervals had equal bounds.

Verified with `cargo test -p kasirmu-reporting`. All 62 tests pass in 0.56s.

## §11BH — O-M28 resolved: zero-alloc alert cooldown lookups and pruning on insert (2026-10-22)

In `apps/cloud-server/src/quota_detector.rs`, `QuotaAlertState` previously stored cooldown timestamps in
`HashMap<(String, String), Instant>`. Checking whether an alert was suppressed (`is_suppressed`) performed
two `String` allocations (`tenant_id.to_string()`, `condition.to_string()`) on every single probe.
Furthermore, entries were inserted without ever being pruned, creating unbounded memory growth with tenant churn.

Resolved with:
1. Two-level mapping `HashMap<Arc<str>, HashMap<Arc<str>, Instant>>`:
   Leveraged `Arc<str>`'s standard `Borrow<str>` implementation to perform `guard.get(tenant_id)` and
   `conditions.get(condition)` with zero heap allocations on every probe.
2. Expired entry pruning on insert:
   In `record_alert`, all entries whose timestamp exceeds `ALERT_COOLDOWN` (7 days) are pruned, and empty
   tenant maps are dropped.
3. Added unit test `test_alert_cooldown_prunes_expired_tenants_on_insert` asserting that expired churned tenants
   are swept upon subsequent alerts.
Verified with `cargo test -p kasirmu-cloud --bin kasirmu-cloud quota_detector`. All 17 tests pass.

## §11BI — O-M33 resolved: single-pass directory scan for image cache missing-set (2026-10-22)

In `apps/mobile-tauri/src/image_download.rs`, Phase 2 of `run_cycle` previously executed:
`let path = cache_dir.join("images").join(format!("{hash}.webp"));`
`tokio::fs::try_exists(&path).await`
for every single catalog image referenced on the device. For catalogs with thousands of images,
this caused thousands of sequential asynchronous filesystem stat syscalls and path allocations on every sync cycle.

Replaced with a single `tokio::fs::read_dir` over `cache_dir.join("images")`, streaming filenames into
a `HashSet<String>` of present image hashes in one pass. The missing set is then derived via in-memory
$O(1)$ set containment checks against `referenced`, eliminating sequential per-file stat syscalls and
per-file path join allocations.

Verified with `cargo test -p kasirmu-mobile --lib image_download`. All 8 tests pass.

## §11BJ — O-M56 resolved: raw buffer scanning and early bailouts in border trimming (2026-10-22)

In `crates/kasirmu-media/src/crop.rs`, `trim_borders` previously scanned four edges using nested loops of
`rgb.get_pixel(col, row) != corner`, invoking bounds-checked coordinate math on every single pixel across
four full-frame passes (~160 million calls on a 40MP image). Furthermore, solid-colour images scanned all
four edges completely before checking `top >= bottom`.

Resolved with:
1. Direct contiguous slice access over `rgb.as_raw()` with `chunks_exact(3)` vectorization across rows.
2. Immediate return if `top >= h` (solid-colour image), avoiding unnecessary bottom, left, and right scans.
3. Bounding left and right column scans strictly within `top..bottom`, avoiding scanning known corner-colour rows.
4. Added unit tests for solid-colour preservation and asymmetric border trimming.

Verified with `cargo test -p kasirmu-media`. All 32 tests pass in 0.14s.

## §11BK — O-M53 resolved: hoisted multipart body and from address across recipients (2026-10-22)

In `crates/kasirmu-notification/src/email_scheduler.rs`, `send_email_via_smtp` previously parsed `config.from`
and constructed the multipart alternative body — repeatedly cloning large `email.text_body` and
`email.html_body` strings — inside the `for recipient in to` loop on every recipient.

Resolved by:
1. Parsing `from_addr` once above the loop.
2. Building `text_part`, `html_part`, and `multipart` once above the loop, so large HTML and text
   string contents are not repeatedly re-allocated or re-parsed per recipient.

Verified with `cargo test -p kasirmu-notification`. All 36 tests pass.

## §11BL — O-M61 resolved: bounded notification semaphore and rate-limit backoff (2026-10-22)

In `crates/kasirmu-notification/src/handlers.rs`, notification event handlers (`OrderConfirmationHandler`,
`StockLowAlertHandler`, `PaymentReceiptHandler`) previously spawned unbounded `tokio::spawn` background tasks
and dropped rate-limit retry opportunities by discarding `NotificationError::RateLimited { retry_after_seconds }`.

Resolved by:
1. Adding `spawn_notification` with a global static `Semaphore` bounding concurrent background notification
   tasks to `MAX_CONCURRENT_NOTIFICATIONS` (16).
2. Implementing `send_template_with_retry` honoring `NotificationError::RateLimited` with bounded
   backoff up to `MAX_RATE_LIMIT_RETRIES` (3 attempts) capped at `MAX_RETRY_DELAY_SECS` (60s).
3. Wiring `spawn_notification` and `send_template_with_retry` into `OrderConfirmationHandler`, `StockLowAlertHandler`,
   and `PaymentReceiptHandler`.
4. Adding unit tests in `handlers_tests.rs` for successful rate-limit retries and giving up after max attempts.

Verified with `cargo test -p kasirmu-notification`. All 38 tests pass.

## §11BM — O-M65 resolved: folded product lookup and joined ingredient SKU in inventory handler (2026-10-22)

In `modules/inventory/src/handlers.rs`, `InventoryStockHandler::handle_line` previously executed two separate
database queries per sold line item (`SELECT id FROM products WHERE sku = ?1` followed by
`SELECT product_type FROM products WHERE id = ?1`), and in the BOM recipe deduction path, executed an extra
query per ingredient (`SELECT sku FROM products WHERE id = ?1`) solely to produce the ingredient SKU for logging.

Resolved by:
1. Folding the product ID and product type lookups into a single prepared and cached query:
   `SELECT id, product_type FROM products WHERE sku = ?1`.
2. Joining `products` on `r.ingredient_product_id = p.id` directly in the recipe query
   (`SELECT r.ingredient_product_id, r.quantity_required, p.sku FROM product_recipes r LEFT JOIN products p ...`),
   using `tx.prepare_cached`, eliminating all per-ingredient SKU lookups in the deduction loop.

Verified with `cargo test -p modules-inventory`. All 37 tests pass.

## §11BN — O-M31 resolved: collapsed database mutex acquisitions in mobile auth commands (2026-10-22)

In `apps/mobile-tauri/src/commands/auth.rs`, `switch_organization` previously acquired and released the global
database lock four separate times across sequential verification steps (org enumeration check, user assignment
gate, PIN re-authentication, and tenant integrity verification), and `create_session` previously acquired and
released the global database lock three separate times. Each acquisition interleaved with concurrent commands and
background sync daemons.

Resolved by:
1. Collapsing the four sequential database checks in `switch_organization` into a single scoped lock on `state.db`.
2. Unifying organization scoping and instance access verification in `create_session` into a single scoped lock on `state.db`.

Verified with `cargo test -p kasirmu-mobile auth`. All 40 tests pass.

## §11BO — O-L18 resolved: transaction wrapping reference data copy in CLI seeder (2026-10-22)

In `crates/kasirmu-cli/src/seed_demo.rs`, `copy_reference_data` previously inserted rows into the store database
one row at a time across seven reference tables without an explicit transaction, committing to WAL on every row.

Resolved in commit `17136eb56` by wrapping the multi-table reference data copying loop in an unchecked SQLite
transaction (`let tx = store_conn.unchecked_transaction()?;` and `tx.commit()?;`), ensuring atomic bulk inserts.

Verified with `cargo test -p kasirmu-cli`.

## §11BP — O-L21 resolved: saturating clamped thumbnail dimension math (2026-10-22)

In `crates/kasirmu-media/src/thumbnail.rs`, `thumbnail_img` previously used potentially truncating `as` casts
during aspect-ratio bounding box scale calculations.

Resolved in commit `38c8118e7` by:
1. Using `u64` saturating arithmetic (`saturating_mul`) to guard against intermediate multiplication overflow on huge source images.
2. Replacing raw `as u32` casts with explicit `u32::try_from(...).unwrap_or(u32::MAX).max(1).min(max_dimensions)` clamping.

Verified with `cargo test -p kasirmu-media`. All 32 tests pass.

## §11BQ — O-L23 resolved: fallible lossless integer conversions on sale line path (2026-10-22)

In `modules/sales/src/models.rs` (now canonical in `foundation/src/sales.rs`), `from_cart_with_user` previously
cast `cart.line_count()` and loop index `i` via raw `as i64`.

Resolved in commit `b27eb17be` by replacing all raw numeric casts with `i64::try_from(cart.line_count()).ok()?`
and `i64::try_from(i).ok()? + 1`, failing closed to `None` if integer boundaries are ever violated.

Verified with `cargo test -p foundation`.

## §11BR — O-H15 resolved: bounded queries and pushdown sales history pagination (2026-10-22)

In `apps/mobile-tauri/src/commands/history.rs`, sales history previously materialised the entire sales
history across the tier's time window without SQLite-level pagination.

Resolved in commit `badd10ee5` by:
1. Adding `Store::list_sales_with_history_cap_bounded` in `crates/kasirmu-core/src/db/sales_crud.rs`, pushing
   `LIMIT` and `OFFSET` clauses directly into the SQLite `FROM sales ... ORDER BY created_at DESC` query.
2. Wiring bounded pagination through `list_sales_scoped` in `apps/mobile-tauri/src/commands/history.rs` and
   `apps/desktop-tauri/src/commands/history.rs`.

Verified with tests in `crates/kasirmu-core/src/db/sales_tests.rs`.

## §11BS — O-H02 resolved: batching product image attachment lookups in chunks of 250 (2026-10-22)

In `crates/kasirmu-core/src/db/products_crud.rs`, `attach_images` previously constructed an `IN (?1, ... ?N)`
clause with one placeholder per product in the entire catalog. On large catalogs, this allocated unboundedly
large SQL strings and risked hitting SQLite's variable number limit (`SQLITE_MAX_VARIABLE_NUMBER`).

Resolved in commit `91ace97de` by chunking `ids` into fixed-size batches of 250 items (`BATCH_SIZE`), executing
parameterized batch queries, and attaching results back to products without overflowing query bounds.

Verified with `cargo test -p kasirmu-core products_crud`. All 6 tests pass.

## §11BT — O-H21 resolved: batching push sync outcomes into single transaction (2026-10-22)

In `platform/sync/src/daemon.rs` (`apply_push_results`) and `platform/sync/src/lib.rs` (`apply_push_outcomes`),
accepted push outcomes and duplicate-id replays previously executed `store.mark_offline_synced` or `queue.mark_synced`
one item at a time in autocommit mode. On a batch of $N$ items, this produced $N$ disk writes and $N$ individual
transactions while holding the database connection lock.

Resolved in commit `a5797e020` by:
1. Adding `mark_synced_batch` to `SyncQueue` in `platform/sync/src/queue.rs`, delegating to `Store::mark_offline_synced_batch`.
2. Accumulating all accepted and duplicate-replay item IDs in `apply_push_results` (`daemon.rs`) and `apply_push_outcomes` (`lib.rs`)
   into a batch and executing a single `mark_synced_batch` call within one transaction.
3. Preserving the length-mismatch diagnostic that logs a warning if the outcomes vector length does not match pending batch length.

Verified with `cargo test -p platform-sync --lib`. All 497 tests pass.
















## §11BU — O-T13, O-T15 and O-T16 resolved: three named contracts instead of three coin flips (2026-10-22)

Landed in `0789305cf`. Six test files, +394/−36. Every change below replaces a test that could not
distinguish the property it named from its opposite.

### O-T13 — the "coin flip" had a documented answer

`mark_offline_synced` now asserts `CoreError::NotFound { entity: "offline_queue", id }` per the
contract in its own `#Errors` (`db/offline.rs:279-282`), plus `raw_pending_count == 0` — the refused
call writes nothing. The snapshot clone the old test paid for now earns itself.

**The batch variant disagrees with the single one, and its docs do not say so.**
`mark_offline_synced_batch` (`db/offline.rs:294-315`) has **no `#Errors` section at all**, and its
loop is `mark_synced_on(&tx, id)?` inside ONE transaction: the first `NotFound` propagates and the
transaction is dropped uncommitted. **Unknown ids are NOT skipped — one deleted id fails the whole
drain.** The test pins the actual contract (NotFound, plus rollback proven by draining the same
batch without the poison id), not the lenient contract a reader might assume. Leniency would be a
change in `offline.rs`, outside this task.

The tenant variant shares the single-item contract for an absent id; the cross-tenant `NotFound` is
documented but needs a second tenant's row, which the fixture does not build — stated in the test
rather than silently skipped.

### O-T15 — four 300 ms windows, and a fifth nobody had found

All five now share one shape: B holds the write lock, A runs on the main thread, **A's busy handler
fires exactly when A has read and is blocked**, A signals over mpsc, B commits. Each test additionally
asserts A really blocked, so a run that never enters the window FAILS instead of passing for the
wrong reason.

| Site | Property preserved |
|---|---|
| `sales_crud_tests.rs` | A reads `pending`, B commits, A's CAS finds nothing → `Conflict`, B's status survives |
| `shifts_tests.rs` | `BEGIN IMMEDIATE` contends before the duplicate check → `Validation{user_id}`, exactly one open shift |
| `gift_cards_tests.rs` ×2 | A reads `active`/`frozen` behind B's uncommitted write, loses the CAS, winner's row survives |
| **`sales_lifecycle_tests.rs`** | **the `void_sale` race — not in the ledger's list, and already RED** |

**The fifth site is the round's real finding.** `void_sale_race_reports_the_conflict_rather_than_
overwriting_a_completed_sale` was failing on a full-suite run while passing 6/6 in isolation. I
measured the failure instead of guessing:

```
DIAG outcome=Err(Validation { field: "status", message: "only active sales can be
be voided (current: Completed)" }) db_status=completed
```

A's pre-check read `Completed` — it never entered the compare-and-set the test exists to defend, so
the test was green only on the days the 300 ms window happened to hold. `void_sale` opens
`BEGIN IMMEDIATE` (`sales_lifecycle.rs:906`), so it contends at BEGIN where a busy handler can
prove A is inside the window; the timer is now replaced by that fact. The earlier isolation runs
were not evidence — a green command is evidence the command ran, not that the interleaving happened.

### O-T16 — explicit timestamps, with the order inverted

`create_kds_order` stamps `received_at` itself (`kds.rs:151`), so the sleep became two targeted
`UPDATE kds_orders SET received_at = ?`. The **first-inserted** order deliberately gets the **later**
stamp, so a pass cannot come from insertion order or rowid — only from `ORDER BY received_at DESC`.
The other two sleeps in `kds_tests.rs` were read and left: one is *inside* a busy handler (its own
yield between retries), one is a bounded poll on another thread's atomic flag with a 5 s ceiling.

### Gotcha worth recording

rusqlite 0.31's `busy_handler` takes `fn(i32) -> bool` — a **function pointer**, so a capturing
closure fails `E0308`. The first attempt did, and the gate caught it; rewritten as a
`static Mutex<Option<Sender<()>>>` mailbox plus a plain `fn`. All waits are `recv_timeout(5s)` so a
regression that never blocks fails with a named message instead of hanging — a hang is worse than a
failure, because CI reports a timeout with no test name.

### Two new entries, both found by looking at what the fix did NOT cover

**O-T17** — the `create_cash_payout` race test has the identical defect (both reachable paths return
`Validation{status}`), and **O-M67** — its production cause: `create_cash_payout` reads its guard
outside a DEFERRED transaction, exactly as `void_sale` did before it was fixed. Neither was patched
in this round; O-M67 is a production change and the round was read-only apart from tests. The test
now carries the audit note so it is not read as evidence the CAS is defended.

### Verification

```
cargo check -p kasirmu-core  --all-targets   -> exit 0
cargo check -p platform-sync --all-targets   -> exit 0
cargo test  -p platform-sync --lib           -> 497 passed, 0 failed, 4 ignored
cargo test  -p kasirmu-core  --lib           -> 3655 passed, 0 failed (153.59s), FULL SUITE
rustfmt --edition 2024 --check               -> exit 0 on all six files
```

The core suite count is **3654 → 3655**: the `sales_crud_tests` change consolidated one existing
test (the 8-attempt restage loop stays inside it), and three tests were added in `platform-sync`.
No assertion was dropped.


## §11BV — O-M67 resolved: the cash payout guard is atomic with its insert, and the test says which arm it exercises (2026-10-22)

Landed in `7dfee57cc`.

`create_cash_payout` opened a DEFERRED transaction (`unchecked_transaction`), so it took no lock until the
INSERT — which is AFTER its out-of-transaction `get_shift` pre-read. The read and the compare-and-set were
not atomic, and the window was as wide as the gap between the two statements.

**Fix:** `Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)?` — the exact shape
`void_sale` already used (`sales_lifecycle.rs:906`), with the same rationale recorded at
`sales_checkout.rs:241`: IMMEDIATE contends at BEGIN, where the connection's 5000 ms `busy_timeout`
applies. Error behaviour is unchanged — `NotFound{entity:"shift"}` for a missing shift,
`Validation{field:"status"}` from both the fast path and the `rows == 0` CAS branch.

### The interesting part: the fix means the test now exercises a DIFFERENT arm, and the test says so

The lane's report is the reason this section exists. With IMMEDIATE, A takes the write lock at BEGIN —
**before** its pre-read. So A blocks, B commits, A's BEGIN completes, and A's `get_shift` then reads
`status = 'closed'`: the **fast-path rejection** fires and the CAS is never reached.

That is the opposite of `void_sale`, and the asymmetry is real: there the pre-check and the CAS are both
inside the same call with BEGIN between them, so A reads `active` first and then blocks. Here the read sits
before the BEGIN, so IMMEDIATE moves the block ahead of the read.

**Why this matters more than the green test.** The previous version of this test (and O-T17, which I opened
for it) could pass without A entering the window at all: both the fast path and the CAS return
`Validation{field:"status"}`, so the assertion distinguished nothing, and deleting the CAS predicate would
have left it green. The rewritten test now:
1. proves A genuinely blocked on B's lock (`A_IS_WAITING`, with a message stating that without it the run
   proves nothing about the guard);
2. states in its doc comment — and again beside the assertions — that it exercises the FAST PATH, that the
   CAS is NOT reached, and that deleting the CAS predicate would leave THIS test green.

**What the CAS now honestly is: defence in depth, not a tested property.** It still refuses a payout whose
open-shift snapshot went stale between BEGIN and the INSERT, but no test constructs that interleaving — it
would need a test-only hook in production code, which the lane declined to add. That is the right call, and
the limitation is written down instead of implied by silence.

### The lesson, stated plainly

A test asserting an error value is not a test of the branch that produced it when two branches produce the
same value. That is what O-T17 was, and the fix is not a better assertion — it is an assertion that proves
A's POSITION (it blocked), plus prose that names the arm. Removing the ambiguity is worth more than the
extra coverage would have been.


