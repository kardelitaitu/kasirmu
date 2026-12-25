# Engineering Journal - part 9d

**Frozen part-9 lines 5634-7524** of the 14,836-line part 9 (frozen 2026-12-25, split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-9.md:<line>` citation in this range as line - 5634 + 8 here. The parent index, carrying the full line-to-part map, is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-22 — TAX-CEIL-APPLY-01: both device apply paths now enforce the tax-rate ceiling

**Problem:** TAX-CEIL-01 closed the authoring doors, but `platform/sync/src/lib.rs`
(`import_snapshot`) and `crates/kasirmu-core/src/sync_pull.rs` (`upsert_tax_rates`) still
wrote `r.rate_bps` verbatim, so a rate stored before the fix or by a writer bypassing the API
landed on branches.

**Decision:** skip-and-warn (the scope check's shape) — a snapshot rate outside
`0..=MAX_TAX_RATE_BPS` is refused, logged with id and value, and never clamped; the local
copy, if any, keeps its value; the rest of the snapshot imports.

**Commit:** `7b3c941ea` — fix(sync): enforce the tax-rate ceiling on both device apply paths (4 files, +111).

**Test counts:** `cargo test -p kasirmu-core --lib -- sync_pull` 7 passed / 0 failed (new
`upsert_tax_rates_refuses_a_rate_above_the_authoring_ceiling`); `cargo test -p platform-sync
--lib` 502 passed / 0 failed / 4 ignored (new
`import_snapshot_refuses_a_tax_rate_above_the_authoring_ceiling`);
`cargo fmt --all -- --check` clean; clippy on touched files clean. No push.

## 2026-12-22 — GI-1/GI-2: gate manifest notes now agree with their `ci` blocks, and the ipc-parity figures are current

**Problem:** three `scripts/gates.json` records still said "local-only" / "NO ci block BY
DESIGN" while carrying a `ci` block (`adr-status`, `site-links`, `updater-signature`), and
the `ipc-parity` note quoted 2026-09-18 figures that had all drifted (441 → 503 command
strings; desktop 455/9/3 → 510/15/2; tablet 320/138/3 → 437/78/3). GI-1/GI-2 in the
register.

**Solution:** notes only. `adr-status`/`site-links` now say "Historically NO ci block BY
DESIGN … until 2026-10-19"; `updater-signature` names the release-readiness self-test;
`ipc-parity` carries the 2026-12-22 measurement, the re-derive command, and the superseded
2026-09-18 sample. No checker changed — GI-2's structural gap (nothing guards the prose
numbers) remains open and is recorded as such.

**Commit:** `9627f5bef` — docs(gates): correct stale local-only notes and refresh the
ipc-parity figures (1 file, +4/−4).

**Verification:** `verify-ci-docs-drift.py` 0 drift items (+ self-test ladder PASS);
`verify-gate-completeness.py` OK (+ self-test 34 cases, shell ladder 9 cases);
`check-gate-runners.py` every declared runner resolves. No push.

## 2026-12-22 — GI-3 closed: all three `--staged-only` gates read the index

**Problem:** the flag named "staged" meant three things. `verify-ftl-orphans.py` read the
index already; `verify-migration-column-types.py` read staged NAMES from the index but BYTES
from the working copy; `verify-bundle-parity.py` read the full working-copy content for its
positional paths. Two of the three therefore let a green `--staged-only` describe content a
commit does not contain.

**Solution:** both laggards read the staged blob via `git show :<rel>`. Migration ladder
rung 8 and bundle-parity rung 5 stage a fixture in a real temp git index and clean the
working copy; a mutation back to disk reads makes each rung fail.

**Commits:** `9a930c18f` — fix(verify): judge staged migration bytes from the git index
(1 file, +75/−13); `ea16fc4a9` — fix(verify): judge staged bundle-parity files from the
git index (1 file, +60/−16).

**Verification:** `verify-migration-column-types.py --self-test` — LADDER OK (8 rungs);
`verify-bundle-parity.py --self-test` — SELF-TEST OK (6 cases) + SHELL LADDER OK (6 cases);
default bundle-parity run — 0 missing keys; `check-comment-citations.mjs` — no findings.
No push.

## 2026-12-22 — LIC-02-SEAT-FAILOPEN-01: an unreadable seat query no longer admits the activation

**Problem:** `machineLimitExceeded` in `apps/license-server/activate.go` discarded the error
from the `tenant_machines` seat query (`machines, _ := …`), so a missing or unreadable
collection read as zero occupied seats and every activation passed the tier limit on both the
first-activation and re-activation arms.

**Solution:** the helper returns `(string, error)`; a query failure is answered with 500
"failed to verify the machine seat limit; try again shortly" at both call sites and the key
stays `unused` for a retry. New `TestMachineLimitFailsClosedWhenTheSeatQueryCannotRun` and
`TestActivateHandler_ReactivationMissingMachinesCollection`; the existing
`TestActivateHandler_MissingMachinesCollection` now expects 500 and pins the unused key.
Controlled RED: restoring `machines = nil` made all three fail (200 / 200 / empty message).

**Commit:** `ca01e577e` — fix(license): fail closed when the machine seat query cannot run
(3 files, +108/−20).

**Test counts:** `cd apps/license-server && GOTOOLCHAIN=go1.25.0 go test -run 'TestMachineLimit|MissingMachinesCollection' -count=1 ./...`
→ ok 1.8s; full `GOTOOLCHAIN=go1.25.0 go test -count=1 ./...` → ok 137.6s; `gofmt -l .`
clean. No push.

## 2026-12-22 — LIC-04-LIFECYCLE-FAILOPEN-01: admin tenant lookups and the delete cascade fail closed

**Problem:** `apps/license-server/admin_tenant_lifecycle.go` discarded the duplicate-email
lookup error in `handleAdminUpdateTenant`, checked `if subErr == nil && …` in
`handleAdminGrantSubscription`, and ignored every query and child-row write error in
`handleAdminDeleteTenant`'s cascade. A failed read therefore read as "nothing found": a
rename continued onto an address it could not prove was free, a grant stacked a second active
subscription, and a delete orphaned child rows (all three relations are `cascadeDelete:false`)
while answering `deleted: true`.

**Solution:** each lookup's error now answers 500 and changes nothing; the grant's active
lookup error answers 500 and writes no subscription or tenant flip; the delete cascade runs
in one `app.RunInTransaction` where every query, `Delete` and `Save` error aborts and rolls
back, with web sessions dropped only after the commit. Four fault-injection tests in the new
`admin_lifecycle_failclosed_test.go` (a `faultApp` wrapper that fails a named collection's
query or delete) pin the 500s, the unchanged state and the rollback.

**Commit:** `7e4f24f61` — fix(license): fail closed on tenant lifecycle lookup and cascade errors
(2 files, +289/−30).

**Test counts:** `cd apps/license-server && GOTOOLCHAIN=go1.25.0 go test -run
'EmailLookupFailure|ActiveLookupFailure|DeleteTenant_Cascade' -count=1 ./...` → ok;
full `GOTOOLCHAIN=go1.25.0 go test -count=1 ./...` → ok 138.2s; `gofmt -l .` clean.
Controlled RED against HEAD: PATCH 200-renamed, grant 200-minted, cascade query arm dropped
sessions, child-delete arm left 0 machines. No push.

## 2026-12-22 — LIC-04 follow-up: the last two swallowed admin reads fail closed

**Problem:** `handleAdminGetTenant`'s device-list read (`admin_dashboard.go:185`) and
`handleGenerateEnterpriseCode`'s duplicate-code lookup (`enterprise_admin.go:97`) still
discarded their error — a failed read rendered an empty device list for the support box and
let a duplicate enterprise code pass the uniqueness check.

**Solution:** the device-list read now answers 500 `failed to load the tenant's devices`
instead of an empty list; the code-uniqueness lookup answers 500 `failed to check code
uniqueness` on any error other than `sql.ErrNoRows`. The `faultApp` test wrapper gained a
`FindFirstRecordByData` fault so the uniqueness lookup is exercised too. Two new tests in
`admin_lifecycle_failclosed_test.go` pin both; controlled RED against HEAD returned 200 with
an empty device list and 200 with a minted code, restored green.

**Commit:** `3c8ad3450` — fix(license): fail closed on tenant device list and code uniqueness reads
(3 files, +88/−4).

**Test counts:** targeted `GOTOOLCHAIN=go1.25.0 go test -run
'DeviceListReadFailure|UniquenessLookupFailure' -count=1 ./...` → ok; full suite result in the
commit; `gofmt -l .` clean. No push.

## 2026-12-22 — IMGDROP-01: tablet image download no longer caches an empty body

**Problem:** `ImageDownloadManager::run_cycle` (apps/mobile-tauri/src/image_download.rs) read every
successful image body with `r.bytes().await.unwrap_or_default()`, so a mid-body disconnect or
empty 200 wrote a 0-byte `{hash}.webp` into the cache. The missing set is "referenced hashes
minus files present on disk", so that file was never retried — the tablet kept a broken image
forever. A 0-byte file left by an earlier cycle had the same effect.

**Solution:** the body read now yields `None` on a read error or empty body (retry next cycle),
and the missing-set scan counts only files with `len() > 0`. Three tests added to
`image_download_tests.rs` with a one-shot local HTTP server: empty 200, truncated body, and a
pre-existing 0-byte file re-downloaded. All three RED on HEAD and green after.

**Commit:** `c94316172` — fix(mobile): do not cache an empty or truncated image body
(2 files, +169/−2).

**Test counts:** `cd apps/mobile-tauri && cargo test -p kasirmu-mobile --lib -- image_download::tests`
→ 11 passed / 0 failed; `cargo check -p kasirmu-mobile --all-targets` finished; `rustfmt --check`
clean on both files. No push.

## 2026-12-22 — QUOTA-TIER-FAILOPEN-01: a failed tier read resolved a paid tenant as Free

**Problem:** `quota_detector.rs` is the cloud quota-effect detector; its own module invariant says
"a read that could not run is never reported as a clean result", and the three per-axis counts
already returned `Result`. The tier lookup did not. `resolve_tenant_tier_sqlite` returned a bare
`SubscriptionTier` and swallowed both `query_row` errors into `SubscriptionTier::Free`; the PG
resolver did the same in two `if let Ok(Some(row))` arms; and `scan_all_tenants_quota_pg`
`warn!`-logged a per-tenant failure and kept scanning, returning `Ok` where SQLite propagates.
A missing/locked `tenant_subscription` table silently resolved a **paid** tenant as Free and
checked it against the Free caps (200 products / 1 staff / 1 location) — a false violation or a
check against the wrong tier, with no `Err` anywhere.

**Solution:** both resolvers now distinguish "no row" (`Ok(Free)`) from "read failed" (`Err`) —
SQLite via `rusqlite::OptionalExtension::optional()?`, PG via `query_opt(...).await.map_err(...)?` —
and `check_tenant_quota_sqlite`, `check_tenant_quota_pg` and `scan_all_tenants_quota_pg` propagate,
the PG scan with the tenant id in the error. The module doc's invariant now names the tier lookup.

**Tests:** `a_tier_lookup_that_could_not_run_fails_the_check_rather_than_resolving_free` (SQLite:
a Pro tenant with 201 products is clean intact, then `DROP TABLE tenant_subscription` makes the
resolver, the check and the scan all `Err`), plus two `pg-tests` integration arms that shadow
`tenant_subscription` with a session-local temp table missing `tier_key`
(`pg_integration_a_tier_lookup_that_could_not_run_fails_closed`,
`pg_integration_scan_fails_when_a_tenant_check_could_not_run`). All three were RED against the
pre-fix code (resolver returned `Ok(Free)`; scan returned `Ok(0)`). The PG arms run against the
dev container `oz-pg-test-15432` (started for this round).

**Verification:** `cargo test -p kasirmu-cloud --bin kasirmu-cloud -- quota_detector::tests` →
18 passed / 0 failed / 3 ignored; `--features pg-tests` → 21 passed / 0 failed; full bin suite →
428 passed / 0 failed / 42 ignored; `rustfmt --check` clean on both files; docs gates OK.

**Commit:** `8d9cfb683` — fix(cloud): fail closed on quota tier reads (2 files, +221/−33).

## 2026-12-22 — CRDT-DELTA-APPLY-01: replicated CRDT deltas stored priority as text and swallowed write failures

**Problem:** both LAN CRDT apply arms (`apps/desktop-tauri/src/setup_lan.rs`,
`apps/mobile-tauri/src/setup_lan.rs`) inlined `INSERT OR IGNORE INTO offline_queue` with
`item.priority.as_str()` (`"critical"`…) bound into the INTEGER `priority` column, whereas every
other writer uses `priority as i32`. SQLite keeps the string as TEXT, so replicated rows sort
after every local row under `priority ASC` and decode back as `Normal` (the `i32` read fails).
Both arms also discarded every `execute` error and the `commit()` result with `let _ =`, and
dropped `sale_id`.

**Solution:** new `Store::apply_crdt_delta_batch(&[OfflineQueueItem]) -> Result<usize, CoreError>`
in `crates/kasirmu-core/src/db/offline/crdt.rs`: one transaction for the batch, integer priority,
all source fields including `sale_id`, insert and commit errors propagated, returns rows inserted
(0 on replay). Both shells call it and `tracing::warn!` on error.

**Tests:** four new tests in `offline_tests.rs` (numeric priority / ordering / identity, replay
idempotence, failed insert rollback, failed commit rollback). Controlled RED with the old body
restored: all four failed.

**Verification:** `cargo test -p kasirmu-core --lib -- db::offline::tests` → 89 passed / 0 failed;
`cargo check -p kasirmu-app -p kasirmu-mobile --all-targets` finished; rustfmt clean on the five
files.

**Commit:** `6b6211ed4` — fix(sync): apply replicated CRDT deltas with numeric priority and error propagation (5 files, +216/−37).

## 2026-12-22 — PRUNE-PG-FAILOPEN-01: PG prune cycle failed closed on membership, scope, delete and commit errors

**Problem:** the hourly Postgres retention cycle checked `oz_email_discovery` membership with
`.unwrap_or(false)`, so a failed membership read silently took the unscoped branch — post-cutover
(oz_app + FORCE RLS) that sees zero rows and deletes nothing while reporting success. The
`sent_reports` sweep also swallowed `SET LOCAL ROLE`, DELETE and commit errors with `let _ =`
and still returned a completed cycle; the `offline_queue` sweep swallowed its commit error and
`break`ed on a refused role scope.

**Solution:** `run_prune_cycle_pg` returns `Result<(), String>`; every acquire, begin, membership,
scope, select, delete and commit failure is propagated with a phase prefix, and the hourly loop
logs the error and retries next tick. Membership + `SET LOCAL ROLE` is one shared helper
`scope_to_discovery_role`.

**Tests:** two new `pg-tests` in `prune_tests.rs`: a temp-table shadow of `pg_auth_members` that
fails the membership query, and a probe role granted `oz_email_discovery WITH SET FALSE` that
makes `SET LOCAL ROLE` refuse. Both assert `Err` and that the seeded old claim survives.
Controlled RED against the old body: `Ok(())` and `()` respectively.

**Verification:** `cargo test -p kasirmu-cloud --bin kasirmu-cloud --features pg-tests -- prune::tests`
→ 9 passed / 0 failed; `cargo test -p kasirmu-cloud --bin kasirmu-cloud` → 428 passed / 0 failed /
44 ignored; `cargo check -p kasirmu-cloud --all-targets` finished; rustfmt clean.

**Commit:** `9aa6250df` — fix(cloud): fail closed on prune membership, scope, delete and commit errors (2 files, +305/−104).

## 2026-12-22 — TOPO-ROLLOUT-FAILOPEN-01: an unreadable topology kill switch / shadow mode was read as "off"

**Problem:** `is_topology_web_authoring_disabled` and `is_topology_shadow_mode_active` in
`crates/kasirmu-api/src/routes/topology.rs` caught every `settings` read error with
`.unwrap_or_else(|_| env …)`, so a missing or broken table read as "control off": `plan`/`publish`
proceeded past a dead kill switch, and `pull` handed terminals the revision list shadow mode was
meant to withhold.

**Solution:** both helpers return `Result<bool, CoreError>` via one `rollout_control_flag` helper
that treats only `QueryReturnedNoRows` as absence and propagates any other DB error. The three
handlers answer `500 {"error":"rollout_control_check_failed"}` on `Err`; pull returns no revision
list while shadow mode is undetermined.

**Tests:** `kill_switch_read_failure_blocks_plan_and_publish_instead_of_failing_open` and
`shadow_mode_read_failure_refuses_pull_instead_of_returning_revisions` (drop the `settings` table).
Controlled RED: old code returned 200/201 and a 200 with revisions.

**Docs:** 500 response added to the three topology paths in `spec/paths.rs`; EXTENDING.md and
crates/kasirmu-api/README.md note the refusal-as-released rule.

**Gate repair:** `verify-core-size.py` was red (+28 from round 20's `6b6211ed4` CRDT module);
raised `db_ceiling` 28322 → 28350, `ceiling` 41603 → 41631 with attribution in the baseline and
synced `docs/architecture/module-namespace-firewall.md`; checker now reports 41631 vs 41631, exit 0.

**Verification:** `cargo test -p kasirmu-api --lib` 387 passed / 0 failed / 18 ignored;
`cargo check -p kasirmu-api --all-targets`; rustfmt clean; docs/register/ipc-parity checks green.

**Commit:** `8a5c02a73` — fix(api): fail closed when topology rollout controls cannot be read (5 files, +254/−57); wrapper docs in `chore(gates): raise the core-size ceiling for the CRDT writer`.

## 2026-12-22 — MOBILE-DEVICEID-FAILOPEN-01: device-id resolve failed closed on reads and write

**Problem:** `resolve_persistent_device_id` read `device.terminal_id` with `if let Ok(Some(..))`, read
`provisioning` with `.unwrap_or_default()` + `filter_map(Result::ok)`, and ignored the `Settings::set`
error before returning `Ok(id)`. A database fault therefore looked like a first boot: the tablet was
handed a fresh random `android-<uuid>` that had never been persisted, and the identity changed on the
next resolve. Nothing failed loudly.

**Solution:** all three failures propagate (`?`) through `AppError`; only an absent setting / absent
provisioning row falls through, and the fresh UUID is minted only when the provisioning read ran cleanly.

**Tests:** three pins in `health_tests.rs` — dropped `settings`, dropped `provisioning`, and an
`ABORT` trigger on the settings insert. Controlled RED: old body returned `Ok("android-<uuid>")` on all
three.

**Verification:** `cargo test -p kasirmu-mobile --lib -- commands::health::tests` → 17 passed; full
`cargo test -p kasirmu-mobile --lib` → 798 passed / 0 failed; `cargo check -p kasirmu-mobile --all-targets`
finished; rustfmt clean; `verify-core-size.py` 41631/41631, longest 864.

**Commit:** `be1f0baf2` — fix(mobile): fail the device-id resolve when its reads or write fail (2 files, +76/−11).

## 2026-12-22 — PRODUCT-READ-FAILOPEN-01: product reads failed closed on tax and serial queries

**Problem:** mobile `map_products_to_dtos` and both shells' `map_pwd_to_dto` read tax assignments with
`.unwrap_or_default()`, and both `run_get_product_track_serial_batch` helpers read serial flags the same
way. A database fault therefore produced an untaxed catalog (every `tax_rate_ids` empty), tax-free scanned
products, and a cart where every SKU looked non-serial — hiding the serial-capture UI without any error.

**Solution:** all three reads propagate with `?`; `run_get_product_track_serial_batch` returns
`Result<Vec<SerialTrackRow>, _>` in bridge and mobile; scoped commands and the desktop test adapter carry
the `Result` through. Unknown SKUs still resolve to `track_serial = false`.

**Tests:** six pins (three bridge, three mobile) dropping `product_taxes` or `products`; controlled RED
showed the old bodies returned `Ok` defaults.

**Verification:** bridge `products::tests` 42 passed; mobile `commands::products::tests` 27 passed; full
`cargo test -p kasirmu-bridge --lib` 1615 passed / 0 failed / 1 ignored; checks for app/mobile/bridge all
finished; rustfmt clean; `verify-core-size.py` 41631/41631, longest 864.

**Commit:** `4454bf2a6` — fix(products): fail closed when tax assignments or serial flags cannot be read (5 files, +128/−28).

## 2026-12-22 — TOPO-PULL-DECODE-FAILOPEN-01: topology pull failed closed on undecodable rows

**Problem:** `topology_pull_handler` collected its rows with `iter.filter_map(Result::ok)`. A row that could not be decoded was
dropped and the pull still answered 200, so the terminal advanced its watermark past a revision it never received — a gap no
future `since_revision` can recover.

**Solution:** collect as `Result<Vec<_>, rusqlite::Error>`; a decode failure logs and returns 500 `database_error` with no
`revisions`. OpenAPI, EXTENDING.md and README updated.

**Tests:** `pull_fails_closed_when_a_revision_row_cannot_be_decoded` corrupts `contract_schema_version` after publishing.
Controlled RED: old body answered 200 with an empty list.

**Verification:** `cargo test -p kasirmu-api --lib` → 388 passed / 0 failed / 18 ignored; `cargo check -p kasirmu-api` done;
rustfmt clean; docs gates green; `verify-core-size.py` 41631/41631, longest 864.

**Commit:** `da9a997e5` — fix(api): fail a topology pull when a revision row cannot be decoded (5 files, +79/−3).

## 2026-12-22 — SYNC-PG-DECODE-FAILOPEN-01: Postgres anchor/high-water reads failed closed on decode errors

**Problem:** `oldest_created_at` and `newest_created_at` Postgres arms ended in `try_get(...).ok().flatten()`, so a
`created_at` decode failure looked like an empty queue. `newest_created_at` returning `Ok(None)` lets `restamp_for_delivery`
store a row behind the tenant's real high-water mark (permanently invisible to peers), and the anchor path skipped the
410 expiry check with no log and no counter — unlike the SQLite arm, which reports the skip.

**Solution:** both arms match on the row and propagate `try_get` errors; only an absent row is `Ok(None)`. The anchor
still converts the error to `None` but now counts/logs it through `anchor_check_skipped`; the high-water read returns `Err`.

**Tests:** `sqlite_anchor_and_high_water_decode_failures_are_errors` (pin) and
`pg_integration_anchor_and_high_water_decode_failures_are_errors` (live throwaway PG). Controlled RED on PG: counter
0 instead of 1, high-water returned `Ok(None)`.

**Verification:** feature-gated pair 2 passed; full bin suite 429 passed / 0 failed / 45 ignored; pre-commit compile
finished; rustfmt clean; `verify-core-size.py` 41631/41631; docs budget OK.

**Commit:** `8f7524e7b` — fix(cloud): fail closed on postgres anchor and high-water decode errors (2 files, +117/−2).

## 2026-12-22 — SETUP-LOCATION-FAILOPEN-01: legacy backfill failed closed on a location read

**Problem:** `backfill_legacy_provisioning` guarded the FK with `.ok().flatten().is_some()`; a broken `locations` read looked like an
absent row, and the backfill persisted `location_id = NULL` for good (written once, never overwritten).

**Solution:** the guard propagates with `?` — an absent row still gives `None`, a read error fails the call before any row is written.

**Tests:** `legacy_backfill_propagates_a_location_read_failure` renames `locations.address`; controlled RED showed the old code
returned `Provisioned { location_id: None, .. }` instead of `Err`.

**Verification:** bridge `setup_tests` 11 passed; `cargo check -p kasirmu-bridge --all-targets --all-features` finished; rustfmt clean.

**Commit:** `c30205144` — fix(setup): propagate a failed location read in the legacy backfill (2 files, +47/−4).

## 2026-12-22 — DIAG-FAILOPEN-01: diagnostics export failed closed on queue and audit reads

**Problem:** `export_diagnostics` swallowed `offline_queue` prepare/step/decode errors (`if let Ok`, `while let Ok`,
`unwrap_or_default`), serialising a broken sync queue as all-zero counters, and turned a failed `audit_log` read into
`totalEvents: 0, lastEventAt: null` — a clean-looking archive for the fault it exists to diagnose.

**Solution:** every read propagates with `?`; the last-event read uses `.optional()?` to keep "no rows" distinct from a
failed read.

**Tests:** `export_diagnostics_fails_when_the_queue_read_fails` and `..._audit_read_fails`; controlled RED returned `Ok`
with a 665-byte archive.

**Verification:** diagnostics tests 12 passed; `cargo check -p kasirmu-bridge --all-targets --all-features` finished;
rustfmt clean; `verify-core-size.py` 41631/41631, longest 864.

**Commit:** `949c6dbc0` — fix(diagnostics): fail the export when queue or audit reads fail (2 files, +79/−19).

## 2026-12-22 — SNAP-OPTIONAL-DECODE-01: product snapshots failed closed on optional-column decode errors

**Problem:** both `sqlite_snapshot_products` and `pg_snapshot_products` decoded the seven optional product columns with
`if let Ok(Some(v)) = row.get::<_, Option<String>>(*col)`. A decode error became "no value", so the snapshot omitted the key
and returned 200 — the terminal then saw a product with no barcode/category/store and kept syncing against the wrong baseline.

**Solution:** both arms propagate (`?` on SQLite, `try_get(...).map_err(..)?` on PG); a real `NULL` still omits the key.

**Tests:** `sqlite_snapshot_fails_when_an_optional_product_column_cannot_be_decoded` (invalid UTF-8 BLOB in `barcode`) and
the PG twin (column altered to INTEGER); controlled RED showed both returned an object without the `barcode` key.

**Verification:** feature-gated pair 2 passed; full bin suite 430 passed / 0 failed / 46 ignored; `cargo check
-p kasirmu-cloud --all-targets` finished; rustfmt clean.

**Commit:** `915247b83` — fix(sync): fail the product snapshot when an optional column cannot be decoded (3 files, +109/−2).

## 2026-12-22 — SHIFT-USERCHECK-FAILOPEN-01: `open_shift` failed closed on a users-table read error

**Problem:** `open_shift` read `SELECT EXISTS(SELECT 1 FROM users LIMIT 1)` with `.unwrap_or(false)`. A failed read became
`users_present = false`, which the code interprets as store-scoped mode, so the local `is_active` guard was skipped and a
deactivated user could open a shift.

**Solution:** the `users_present` query propagates with `?`; only a successful query can skip the guard.

**Tests:** `open_shift_propagates_a_users_table_read_failure` renames `users` and requires `CoreError::Db` with no shift row;
controlled RED showed the old body opened the shift for `user-ghost`.

**Verification:** shifts tests 38 passed; `cargo check -p kasirmu-core --all-targets` finished; rustfmt clean;
`verify-core-size.py` 41630/41631.

**Commit:** `b13452228` — fix(shifts): fail open_shift when the local users read fails (2 files, +39/−5).

## 2026-12-22 — REGIONAL-RAIL-READ-FAILOPEN-01: the market profile failed closed on a rail decode error

**Problem:** `load_active_market_profile` collected enabled `local_payment_methods.rail_code` rows with
`.filter_map(std::result::Result::ok)`. A row whose `rail_code` could not be decoded as `String` was silently dropped,
so the boot-time profile under-reported enabled tenders — and the tender UI treats a short whitelist as authoritative.

**Solution:** the collector propagates the decode error (`collect::<Result<Vec<String>, _>>().map_err(CoreError::Db)?`).

**Tests:** `load_active_market_profile_propagates_a_rail_decode_failure` inserts `rail_code = x'FF'` and requires
`Err(CoreError::Db)`; controlled RED returned `Ok` with whitelist `["qris", "cash"]`.

**Verification:** regional tests 59 passed; `cargo check -p kasirmu-core --all-targets` finished; rustfmt clean;
`verify-core-size.py` 41630/41631.

**Commit:** `60549bc17` — fix(regional): fail the market profile when a rail row cannot be decoded (2 files, +32/−2).

## 2026-12-22 — SETTINGS-HW-PROFILE-READ-FAILOPEN-01: a hardware profile read failure no longer re-seeds from JSON

**Problem:** `get_hardware_settings` read the authoritative `hardware_profiles` row with `.ok()`, collapsing a read error into
"no row yet" and falling through to the JSON-file seed / legacy settings fallback.

**Solution:** the read uses `.optional()?`, so only a real no-row result falls through; a failed read propagates.

**Tests:** `hw_profile_read_failure_is_not_a_missing_row` renames the table and requires `Err` naming it; controlled RED
returned `Ok` with `printer_device_path: "/file/should/not/seed"`.

**Verification:** settings tests 68 passed; `cargo check -p kasirmu-bridge --all-targets` finished; rustfmt clean;
`verify-core-size.py` 41630/41631.

**Commit:** `c38c67e66` — fix(settings): propagate a hardware profile read failure instead of re-seeding (2 files, +38/−1).

## 2026-12-22 — CLI-EXPORT-TYPES-UNKNOWN-01: `kasir export` refuses unknown or empty `--types` names

**Problem:** the CLI export parsed `--types` as a membership filter with no validation. An unknown name (typo), a known+unknown mix, or an empty value matched no arm, wrote an encrypted package with every arm empty and exited 0 — reading as a successful export of an empty store.

**Solution:** trim/lowercase non-`all` input and check every token against the six known arm names before reading data or writing a file; unknown or empty tokens fail with the rejected value and accepted list in the message. `all` stays the wildcard.

**Tests:** `kasirpkg_export_refuses_unknown_types_instead_of_writing_an_empty_package` covers unknown, mixed, and empty inputs and asserts no file is left behind; controlled RED returned `Ok` and wrote a 568-byte package.

**Verification:** CLI lib tests 176 passed; clippy `-D warnings` clean; rustfmt clean; pre-commit nine-step gate passed.

**Commit:** `371e52e10` — fix(cli): refuse unknown export types instead of writing an empty package (2 files, +89/−3).

## 2026-12-22 — BRIDGE-EXPORT-TYPES-UNKNOWN-01: the bridge export refuses an unknown `types` token instead of exporting without it

**Problem:** `export_data_direct` read the IPC `types` argument as a pure membership filter (`all_types || args.types.iter().any(|t| t == name)`, pre-fix `data.rs:334-335`) and never validated a token. A typo (`product`), a stale name, or an empty element matched no arm, so the command wrote a complete-looking `.kasirpkg` missing the requested collection and returned `Ok` with a `types` list that did not mention it — indistinguishable from a real export of a store holding none of that data. This is the bridge follow-up the CLI finding (`371e52e10`) recorded for a later slice.

The same defect had a live caller. `RevokedScreen.tsx` asked for an `inventory` arm that has never existed; stock lives on the product rows (`stock_qty`), so the export only appeared to work because the lenient matcher ignored the phantom token. Tightening the bridge without fixing that list would have turned a silent omission into a hard refusal on the one screen ADR #58 §2.6 keeps open for a revoked tenant — so the UI half ships with the bridge half, not after it.

**Solution:** `resolve_export_types` (`data/helpers.rs:117-158`) resolves the argument once — absent or a lone `all` is the wildcard, everything else is split/trimmed/lowercased and checked against one `EXPORT_ARMS` list, and any token naming no arm is refused with the offending value and the accepted list. `data_types` in the result is built from `EXPORT_ARMS` (`data.rs:448-452`) rather than six hand-written pushes, so the reported order cannot drift from the resolver's. The grammar deliberately equals the CLI's (comma-joined elements, case/whitespace ignored, `all` mixed with a named arm refused) so a caller can move between the lanes. `RevokedScreen` now sends the four real arms plus `settings`, and its test asserts every token sent is a `DATA_TYPES` key, catching drift in either direction.

**Tests:** five in `data_tests.rs` — wildcard shapes (`:1810`), canonical order and dedupe (`:1830`), the CLI-compatible comma element (`:1846`), the refusal table over `inventory` / `product` / `""` / `"products,"` / `all` beside a named arm (`:1858`), and the behavioural `export_refuses_an_unknown_type_instead_of_writing_a_partial_package` (`:1882`), which requires `Err` and asserts no file was written. **Controlled RED**, in a detached worktree at `fa5bf0368` carrying the new helper and tests but HEAD's consumer: the command returned `Ok`, wrote a 568-byte package, and reported `types: ["products"]` — the silent omission, failing for the right reason.

**Verification:** `test-tdd.sh -p crates/kasirmu-bridge --test export` → 35 passed; `--test data::` → 71 passed / 0 failed; `npx vitest run src/__tests__/RevokedScreen.test.tsx` → 6 passed; `rustfmt --edition 2024 --check` clean on all three `.rs` files; the nine-step pre-commit gate passed, step 9's `cargo check` included.

**Commits:** `bee45dac2` — fix(data): refuse unknown export types instead of writing a partial package (the fix, its five tests and the UI half; committed by a concurrent lane that swept the shared index, content landed verbatim — §7.3 hazard, nothing lost). `4988a5060` — docs(bridge): cite the export-type finding by its own id, not BR-C7 (3 files, +3/−3).

**Remaining risks / follow-ups:** the first draft of the five code comments cited `BR-C7`, which is an already-closed row for a different bridge defect (`gather_usage`, register `:401`). That is the false-close class from the 2026-12-10 BR-S2/BR-S11 incident; the rename landed before the register row was written, and `grep -rn BR-C7` now returns only the real row and the plan's reference. `types: []` still means "everything" on both lanes — intentional, and now the only lenient input left. The `export_data` gated twin routes through the same body, so it inherits the refusal without its own test; the ungated twin is the one the revoked screen uses and is covered.

**Id note:** the five code sites and the register row cite `BRIDGE-EXPORT-TYPES-UNKNOWN-01` as of `9fdd2e8df`; the `BR-` spelling from `4988a5060` is superseded because it shares a prefix family with the BR-S2/BR-S11 gate-integrity rows this entry's follow-up cites.

## 2026-12-22 — CITE-TARGET-UNREACHABLE-01: the required comment-citations gate was red at HEAD on three coordinates

**Problem:** `node scripts/checks/check-comment-citations.mjs` exited 1 at HEAD — 3 of 1,386 comment citations pointed at a line that carries nothing. The gate is `required` in `scripts/gates.json` and runs from `scripts/check.sh:1368-1369` and the `static-gates` CI job, so this was a red required gate, not a doc nit. The three: `provisioning_tests.rs:529` cited `setup.rs:370` for a `ctx.lock_global()` that had moved to `:386` (the fn is declared at `:382` and grew underneath the coordinate); and `kasirmu-lua/src/lib.rs:482` plus `lib_tests.rs:368` cited a bare `README.md:16`, which resolves to the 432-line root README whose line 16 is blank — the intent was the 98-line crate README, whose line 16 is the `calc_line_tax` contract row. Same number, different file.

**Solution:** re-derive the drifted coordinate (`setup.rs:370` → `:386`) and qualify the two README citations with the crate path. No prose changed; an unfollowable coordinate is the defect.

**Tests:** the gate itself is the failing test, and it fails for the right reason — it names the citing file, the target and the blank line. Detector proven by that Red: the three were caught with nobody touching the checker.

**Trap recorded:** the gate grades the COMMITTED HEAD blob (self-test case "an uncommitted target edit is invisible"), so a working-tree edit does not move the verdict. Red was observed at the old HEAD, Green only after the commit. Do not read "same three findings after my edit" as a broken gate.

**Verification:** after `23699371e` — gate exit 0, "0 cannot reach what they name (136 historical, 157 unresolvable)"; self-test OK (10 cases); pre-commit gate passed with step 9's `cargo check` on `kasirmu-lua`.

**Commit:** `23699371e` — docs(lua,core): point three comment citations at the lines they name (3 files, +3/−3).

**Remaining risks / follow-ups:** 157 citations are counted "unresolvable" and never graded — that is this gate's measured floor and the next unit. 136 more are exempt as historical under an explicit `dead-ref: ok:`.

## 2026-12-22 — CLI-SEED-STORE-DIR-READ-01: `seed-demo` fails on an unreadable per-store directory

**Problem:** `seed_store_databases` read the directory with `if let Ok(dir) = read_dir(...)` and `flatten()`, so an unreadable directory looked like "no store-*.sqlite files" — the loop was skipped, the note printed, exit 0. `--db kasir.db` also gave `parent() == Some("")`, making `read_dir("")` fail into the same silent path.

**Solution:** added `store_db_directory` (empty parent → `.`) and used it in `run_seed_demo`; `read_dir` and per-entry errors now propagate with the directory path in context.

**Tests:** `seed_store_databases_propagates_a_directory_read_failure` (controlled RED returned `Ok(())`) and `store_db_directory_resolves_a_bare_filename_to_the_current_directory`.

**Verification:** CLI lib tests 178 passed; seed_demo tests 16 passed; clippy `-D warnings` clean; rustfmt clean; pre-commit gate passed.

**Commit:** `4e7484300` — fix(cli): propagate per-store seed directory read errors (2 files, +97/−36).

## 2026-12-22 — CITE-STALE-AND-DELETED-01: eight citations nobody could follow, two of them naming files deleted a month earlier

**Problem.** Round 71 left the citation gate green but with a recorded blind spot: **157 citations reported "unresolvable"** — the checker could not turn the target into a path, so it never graded it. That is not a pass; it is an unexamined set. A census resolved it: 89 target an **ambiguous basename** (`staff.rs:44` with six candidates), 63 name **no file at HEAD**, 5 are other shapes. Eight of them were gradeable defects, and the most interesting two were not stale line numbers at all — they were citations to **files that were deleted on 2026-10-25** while the notes around them still described those files as present.

**Solution.** Each coordinate was re-derived from the tree, then qualified to a full repo-relative path so the gate can grade it from now on:

1. `crates/kasirmu-cli/src/seed_demo.rs:308` → `:325` in `docs/operations/pilot-merchant-onboarding.md:25` (and the `:308-312` range at `:62` → `:325-329`). The seed's tax row moved when the CLI lane reworked `copy_reference_data`; `:308` is now a category tuple, and the `tax_id = "tax-ppn-11"` line that proves the claim sits at `:325` with its `INSERT` at `:326-329`.
2. `init.sql:1204` → `crates/kasirmu-core/migrations/20260813_init.sql:1204` (`crates/kasirmu-core/src/db/payments.rs:4`). Verified the line is `CREATE UNIQUE INDEX IF NOT EXISTS idx_payments_idempotency_key ON payments(idempotency_key);` — the idempotency claim the comment rests on is TRUE; only the path was unfollowable.
3. `init.sql:310` → the same full path (`crates/kasirmu-core/src/migrations_tests.rs:2824`), which is `CREATE TABLE IF NOT EXISTS loyalty_tiers (` — the DDL the test claims to copy verbatim.
4. `payment-resilience-design.md:220` → `docs/plans/_done/done-plan-payment-resilience-design.md:265`, in `apps/cloud-server/src/payment_api.rs` and `payment_api_tests.rs`. `:220` is breaker prose; the §8 row-4 line about a blank `idempotency_key` still deduping is at `:265`. Qualifying the path is what lets the gate check the row still says it.
5. `ui/src/frontend/shell/tablet/TabletAppShell.tsx:71-91`/`:125` → `ui/src/app/tablet/TabletAppShell.tsx:190-205`/`:255` (`apps/mobile-tauri/src/commands/settings.rs`). The shell moved directories, and within the file `:71-91` is layout code: the F10 handler is the `useEffect` at `:197-208` under the comment at `:190`, and the modal renders at `:255`.
6. `VariantManagementScreen.tsx:170/207/261` in `ui/e2e/product.spec.ts` and `ProductManagementScreen.tsx:2` in `ui/src/features/products/register.tsx` cite **deleted files**. `dfce5752d` (2026-10-25) removed `ProductManagementScreen.tsx`/`.css` and its 24-case test; `2078454cb` removed `VariantManagementScreen.tsx` and its test. Both notes claimed the screens were still present ("Files kept in features/products/ for reference"; "the selectors survive in VariantManagementScreen.tsx"), which is exactly the failure the register note itself warns about — *"a dead note pointing at a phantom file is worse than no note: it reads as a resolved question."* Both now name the deletion commits, and `docs/records/audits/archived-product-screen-still-graded.md` carries a dated SUPERSEDED header saying its central "those selectors still exist" sentence is history and that the live replacement is `WarehouseConsole`, not the never-existent `WarehouseScreen` it names.

**Tests.** The gates are the tests. Proven in a throwaway `git worktree add --detach /tmp/kp-verify-cites HEAD` with the repaired files copied in and `-c core.hooksPath=` on the commit: `check-comment-citations` exit 0 — "1,385 comment citation(s) in 2,237 file(s) at HEAD; 0 cannot reach what they name (136 historical, 151 unresolvable)" — i.e. **157 → 151**, with two citations removed outright (they named deleted files) and six converted from ungraded to graded. `check-cite-lines` after commit: 513 of 513 graded OK, **0 drifted**. `check-dead-refs` and `check-docs-budget` exit 0. The checker's own self-test: 10 of 10.

**Trap recorded — the two checkers read different trees.** `check-comment-citations` grades the **committed HEAD blob**, so the repair is verified in a worktree or after the commit, never on the working tree. `check-cite-lines` grades the **working tree**, and it is what caught finding 1: it went red mid-round on `seed_demo.rs:308` because another lane's commit had moved the seed code underneath a doc nobody had touched. Running only the HEAD-reading gate would have missed it.

**Commit:** `05d3921ea` — docs(cites): re-point citations that named drifted lines or deleted files (9 files, +38/−19).

**Remaining risks / follow-ups:** the **151** remaining unresolvable citations are structural, not lazy — 89 name a basename with several candidates (`staff.rs`, `lib.rs`, `settings.rs`), so each needs a human decision about *which* file was meant before it can be graded, and 63 name nothing at HEAD (mostly another checker's own fixtures — `one.rs`…`nine.rs`, `ghost.rs`, `crates/x.rs` — plus archived plan docs). The honest remedies for the rest are qualification one at a time, or the checker's own `citation-drift: allow:` pragma where the reference is deliberately historical. Batch-fixing them would be guessing.

## 2026-12-22 — CITE-DETECTOR-SILENT-DROP-01: the gate counted a citation and then filed it in no bucket

**Problem.** Round 72 left 151 citations the checker calls "unresolvable" and never grades. To census them I had to copy `scripts/checks/check-comment-citations.mjs` into a mirrored directory and patch the copy, because the tracked checker reports only a COUNT. Patching it exposed a second defect a few lines up: when a citation RESOLVES to a path in HEAD but that path has no readable blob — a gitlink, or a failed `cat-file --batch` read — the loop did a bare `continue`. The citation had already incremented `citations`, so it appeared on the summary line and in **none of its parts**: not exempt, not unresolvable, not a finding. A gate that counts something and then files it nowhere is worse than one that misses it, because the summary reads as coverage.

**Red.** A throwaway repo with one gitlink (`git update-index --add --cacheinfo 160000,<sha>,t/sub.rs`) and one comment citing `t/sub.rs:1`, graded by the HEAD version of the checker: `{"scanned":2,"citations":1,"unresolved":0,"exempt":0,"findings":[]}`, exit 0 — byte-for-byte indistinguishable from a clean pass. The citation is invisible.

**Solution.** `analyse()` now counts that shape as `unreadable` and `report()` prints it as its own line when non-zero (the summary line stays byte-identical today, where the count is 0). Two smaller things ride the same change: `--json` now carries `unresolvedRows` (`file`/`line`/`target` for every citation the resolver could not turn into a path), so the next census needs no patched copy, and the flag docstring says so.

**Tests.** The checker's own ladder grew 10 → **13 cases** and passes 13/13: `an unresolvable target is listed`, `with the target it named`, and `a target with no readable blob is counted`. The banner names all thirteen. Against this repo `--json` lists exactly **151** rows and their order matches the `/tmp` census target-for-target (`crates/reg.rs` 12, `license.rs` 6, `state.rs` 4), with `unreadable: 0` — no live gitlink in scope, so that branch is proven by fixture only, and the code says so.

**Verification.** Gate at HEAD `cccfb4264`: exit 0, "1,385 comment citation(s) in 2,237 file(s) at HEAD; 0 cannot reach what they name (136 historical, 151 unresolvable)" — unchanged, the change is additive; `--self-test` exit 0 with 13 cases; `scripts/checks/check-auditor-selftests.sh` exit 0; `verify-selftest-sweep.py` "OK — 17 self-test(s) across 17 checker(s)". No consumer parses the JSON (`scripts/check.sh:1368-1369` and `dev-ci.yml:1961-1963` run the plain and `--self-test` forms only), so the added keys cannot break a caller.

**Commit:** `cccfb4264` — fix(checks): count citations whose target blob cannot be read, and list the unresolvable set (1 file, +45/−9).

**Remaining risks / follow-ups:** the 151 still need per-citation decisions (89 ambiguous basenames, 63 naming nothing at HEAD); the listing makes that cheap but does not do it. `unreadable` has no live instance yet, so its only evidence is the fixture. And the checker still has no mode that FAILS on unresolved growth — the count is visible, not policed.

## 2026-12-22 — CITE-RATCHET-01: the gate counted the ungraded set and never policed it

**Problem.** Rounds 72 and 73 left 151 citations that nothing grades — visible only as a number inside one sentence of the gate's output. Round 73 then watched that number go **151 → 152** because a concurrent commit added one vendored-crate path, and the gate still exited 0. A set that can grow silently while three rounds are spent working it down is the regression the whole thread was about.

**Solution.** Three changes in `scripts/checks/check-comment-citations.mjs`, none touching how citations are graded:

1. **`UNRESOLVED_BASELINE = 151`** with the measurement, its composition (89 ambiguous basenames, `lib.rs` alone 40 candidates) and the rule beside it: lower it when you fix one, raise it only with the reason written next to the number.
2. **`ratchetVerdict()`** — over baseline exits **1** and lists up to 20 of the grew-rows with file:line → target and the two ways out (qualify it, or mark it); at baseline it is silent, so the normal case prints nothing new; below baseline it exits 0 with an advisory to lower the constant. Wired into both the text and `--json` paths (`ratchet: {baseline, unresolved, ok}`), and the docstring's exit-code contract now says "1 findings OR an unresolvable set that grew past `UNRESOLVED_BASELINE`".
3. **A pragma escape for unresolvable citations.** `hasPragma()` was split out of `isHistorical()` and consulted *before* the unresolved counter, because an unresolvable target could otherwise never be marked at all — it sat in the count forever with no vocabulary for "this deliberately names something outside this tree". That is what `crates/kasirmu-cli/src/seed_demo.rs` needed for its `rusqlite-0.31.0/src/types/from_sql.rs:249-254` reference, which resolves in the cargo registry, not here.

The banner also stopped being hand-maintained: `selfTest()` now prints its own row count (**19 cases**) instead of `main()` printing a literal that had drifted every time a case was added.

**Red.** In a detached worktree at HEAD: adding one ghost citation (`// ghost-of-a-file.rs:9 …`) gave `152 unresolvable` and **exit 1**, with RATCHET RED, the reason, and the rows listed. Removing it returned exit 0 and the ratchet line disappeared entirely — the quiet case is quiet.

**Verification.** At `abea7a952`: gate exit 0, "1,387 comment citation(s) in 2,237 file(s) at HEAD; 0 cannot reach what they name (138 historical, 151 unresolvable)" and **no ratchet line** (exactly at baseline); `--self-test` 19/19; `check-auditor-selftests.sh` exit 0; `verify-selftest-sweep.py` "17 self-test(s) across 17 checker(s)"; `check-cite-lines.py` exit 0; `check-docs-budget.py` OK.

**Commit:** `abea7a952` — feat(checks): ratchet the citation gate on the unresolvable set (2 files, +91/−11).

**Remaining risks / follow-ups:** a ratchet makes growth visible; it cannot fix a citation, so the 151 still need per-citation decisions. And it raises the bar for every lane: a new citation naming something outside this tree must carry `comment-citation: allow: <reason>` or the commit goes red — the failure message names both ways out, and this entry is the reason the bar is worth it.

## 2026-12-22 — CLI-RESTORE-NO-FILE-01: refuse restore on a connection with no database file

**Problem.** `run_restore` used `conn.path().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("kasir.db"))`. rusqlite returns `Some("")` for an in-memory connection, so `unwrap_or_else` never ran; the empty path reached `restore_from`, which failed at the final rename with `failed to move the verified candidate into place at '': No such file or directory (os error 2)`. The message described the swap, not the cause, and the `"kasir.db"` fallback would itself have swapped a cwd file the caller never opened and reported success against a live database that was untouched.

**Fix.** Refuse up front when the connection has no file: `conn.path().filter(|path| !path.is_empty()).map(PathBuf::from).ok_or_else(...)` naming "in-memory or temporary database: the connection has no database file on disk to replace (open a file-backed database with --db)". Doc comment records both halves. Commit `f147f2430` — fix(cli): refuse restore on a connection with no database file (2 files, +40/−1).

**Proof.** New test `restore_refuses_a_connection_without_a_file_on_disk` (`commands_tests.rs:584`) opened an in-memory connection against a valid backup and required the refusal message and no cwd `kasir.db`. RED against the old code failed on the message assertion with the empty-path swap error; GREEN after the fix. `cargo test -p kasirmu-cli --lib restore_` 2 passed; full `--lib` 179 passed; clippy and fmt clean.

**Remaining risks / follow-ups:** none for this defect; other CLI commands were not swept for the same empty-path pattern in this round.

## 2026-12-22 — CITE-STAMP-BLIND-01: the exemption vocabulary had no word for the repo's own audit stamp

**Problem.** Round 74 built the ratchet, so the next unit was to spend it down. The census showed 10 of the 151 unresolvable citations sitting inside `/* last audited 26-09-26 by DSH … */` stamps — the format every audited production file in this repo carries. `isHistorical` recognised `AS OF <hex>` and `fix(ed) <hex>` but not that one, so a stamp's coordinates — as-of by construction, and the repo's own §7.5 footer format — were treated as live claims and could never be exempted. Measured: 3 in `crates/kasirmu-payment/src/lib.rs`, 2 each in `crates/kasirmu-core/src/session.rs` and `crates/kasirmu-payment/src/types.rs`, 1 each in `crates/kasirmu-api/src/routes/users.rs`, `crates/kasirmu-core/src/db/shifts.rs` and `crates/kasirmu-core/src/db/staff.rs`.

**Solution.** `AUDIT_STAMP = /last audited\s+\d{2}-\d{2}-\d{2}/i`, consulted in `isHistorical` **and** — the same ordering defect round 74 had to fix for the pragma — *before* the unresolved counter, which is where those 10 were being counted. Three citations that named a single unambiguous referent were qualified rather than exempted, because they are live claims and should be graded: `crates/kasirmu-core/src/db/products.rs:356` → `crates/kasirmu-bridge/src/product_variants.rs:271` (`validate_not_empty("parent_sku"…)`, exactly what the comment claims); `crates/kasirmu-core/src/db/sales_lifecycle.rs:41` → `crates/kasirmu-bridge/src/pos/checkout.rs:464` (the `sale.base_total_minor = args.base_total_minor;` copy); and the same file's `:266` caller list, which named four checkout coordinates and two cart coordinates that had all drifted — rewritten to the five real `resolve_primary_location` calls (`:485`, `:629`, `:870`, `:940`, `:973`) and the two in `crates/kasirmu-bridge/src/pos/cart.rs` (`:165`, `:170`).

**Verification.** Working treework at HEAD before setting the baseline: `unresolved 137, exempt 157, findings 0, unreadable 0` — zero findings is the proof the three qualified coordinates land on real lines. Baseline lowered `151 → 137` with its composition recorded (79 ambiguous basename, 38 no-such-file, 20 reachable only from another root). Self-test 19 → **21** cases. At `cd3c120e5`: gate exit 0, "1,388 comment citation(s) in 2,237 file(s) at HEAD; 0 cannot reach what they name (157 historical, 137 unresolvable)", no ratchet line.

**The sibling gate caught something this one cannot.** `check-cite-lines.py` grades the WORKING TREE and went red mid-round on `docs/operations/runbook.md:1825`, which cited `crates/kasirmu-cli/src/commands/backup.rs:88-95` for the restore prints that now sit at `:105-108` — the WAL-comment block above them had grown by 17 lines. Fixed in `cd3c120e5`; that gate is now "no graded citation is on the wrong line" (513 graded, 89 suppressed, 16 ungraded). The HEAD-reading gate never saw it, which is the two-trees rule from round 73 paying for itself a second time.

**Commits:** `ae9df61a8` — docs(cites): exempt dated audit stamps and qualify three bridge citations (3 files, +35/−12); `cd3c120e5` — docs(operations): re-point the runbook restore citation at the prints it names (1 file, +1/−1).

**Remaining risks / follow-ups:** 137 left — 79 ambiguous basenames dominate, and they need a human decision per cite (which `lib.rs`?), not a regex. The 20 "reachable only from another root" are the cheapest next slice: each is a `bridge/…`- or `ui/…`-prefixed path that simply needs its `crates/kasirmu-bridge/src/…` or `ui/src/…` prefix.

## 2026-12-22 — CITE-ARCHIVE-COORDINATES-01: the unresolvable bucket was hiding seven dead coordinates

**Problem.** Round 75's next unit was the 20 citations "reachable only from another root" — paths like `todo-global-saas-1.md` that name a document this tree has. Qualifying all 20 was supposed to be mechanical. It was, and then the gate graded them for the first time: **7 of the 20 were wrong**. Five pointed past EOF and two at a blank line, because every archive move in this repo's history condensed or relocated the target document and the coordinate stayed:

| Citation | Target now | Cited |
|---|---|---|
| `crates/kasirmu-bridge/src/topology/topology_revision_tests.rs:253` | `.agents/archived/done-todo-global-saas-1.md` (41 lines) | `:186` |
| `crates/kasirmu-core/migrations/20260923_fiscal_numbering.sql:5` | same | `:229` |
| `crates/kasirmu-core/migrations/20260924_local_payment_methods.sql:23` | `.agents/archived/done-todo-global-saas-2.md` (42 lines) | `:2579` |
| `crates/kasirmu-core/src/db/payment_methods.rs:14` | same | `:2579` |
| `crates/kasirmu-core/src/db/shifts_tests.rs:104` | `crates/kasirmu-core/migrations/20260813_init.sql` | blank line |
| `foundation/src/lib.rs:9` | `docs/records/audits/2026-08/…crates-audit.md` (66 lines) | `:1147-1148` |
| `ui/src/test-setup.ts:155` | `docs/plans/_backlog/0.0.36-backlog.md` (37 lines) | `:2159` |

**The lesson is about the bucket, not the citations.** "Unresolvable" reads like a category of harmless noise — the comment cites a filename, the resolver cannot pick among 40 `lib.rs`, nobody is misled. It is not harmless: a citation in that bucket has never been graded, so a coordinate that is provably wrong looks exactly like one that is merely ambiguous. Making 20 of them resolvable is what turned 7 of them into findings. The bucket was the hiding place.

**Solution.** Two different repairs, chosen per case rather than uniformly:
- 13 resolved cleanly to a real line once prefixed — e.g. `init.sql` → `crates/kasirmu-core/migrations/20260813_init.sql`, `ui/features/inventory/LocationPicker.tsx` → `ui/src/features/inventory/LocationPicker.tsx`, `docs/archived/…` → `docs/records/superseded/…`.
- 7 had no correct coordinate to restore, so the coordinate was **dropped and the document kept**. The target docs are stubs now (41, 42, 66 and 37 lines) and the cited lines are gone; a line number there would be a fabrication, while naming the document still lets a reader open it. `locations.rs:272`'s `done-todo-open-debt-program.md:109` was checked first — the phrase it described ("Debug upgrades bootstrap-Free") does not appear anywhere in that 944-line file, so it was rewritten away when the plan was archived, not merely moved.

**Verification.** Worktree census: `citations 1388 → 1381` (the 7 coordinate-less references stopped being citations), `unresolved 137 → 117`, `exempt 157 → 160`, `findings 7 → 0` — every one of the 7 was repaired, none suppressed. Baseline lowered `137 → 117` (79 ambiguous basename, 38 no-such-file). At `3ed726e1f`: gate exit 0, no ratchet line; `check-cite-lines.py` "no graded citation is on the wrong line"; `check-docs-budget.py` OK. Seventeen files touched, +25/−26, comments and doc-strings only.

**Commit:** `3ed726e1f` — docs(cites): qualify 20 single-referent citations and drop 7 dead coordinates.

**Remaining risks / follow-ups:** the 117 still hide any wrong coordinate among them. The 79 ambiguous basenames are the largest unexamined group, and the only way to shrink it is per-citation human judgement about which `lib.rs` was meant — the ratchet keeps the population from growing while that happens.

## 2026-12-22 — CITE-AMBIGUOUS-HEURISTIC-01: the machine-clearable slice of the ambiguous bucket was measured and does not exist

**Problem.** Round 76's next unit proposed clearing part of the 79 ambiguous-basename citations mechanically: cites whose citing file sits next to exactly one candidate, or whose target path has a unique repo-wide suffix. Both rules were cheap to test, so they were measured before any edit.

**Measured.**
- **Same-directory rule:** 2 of 86 non-fixture citations qualified. One was right by accident (`bundles.rs` → `product_bundles.rs`), one was wrong (`pos/checkout.rs` cited from `crates/kasirmu-core/src/db/` matched `sales_checkout.rs`; the real referent is the bridge's `pos/checkout.rs`).
- **Same-crate rule:** 10 candidates, of which **1 verified** after reading both lines. `customers.rs:400` → `crates/kasirmu-core/src/db/customers.rs:400` really is `UPDATE customers SET total_spent_minor = MAX(total_spent_minor - ?1, 0)`, exactly what the cite claims. The other nine failed on content: `migrations.rs:507-511` was cited for the `default-warehouse` seed but holds a migration literal; `edc.rs:336` is past a file's EOF; `db_tests.rs:377-380` and `sales_tests.rs:4281` are unrelated assertions; two cited a `commands/memo.rs` the bridge does not have.
- **Suffix rule:** **0**. `pos/checkout.rs` is not unique anywhere — the same path exists in `crates/kasirmu-bridge/src/pos/` and `apps/mobile-tauri/src/commands/pos/`, so the ambiguity is real, not a resolution bug.

**Conclusion.** The 116 remaining cannot be cleared by rule. Six of seven plausible same-crate matches were the wrong file, which is the opposite of the round-6 outcome and the reason the rule is being rejected rather than shipped: prefixing on a heuristic would have replaced an ungraded-but-visible ambiguity with a graded-but-wrong coordinate, which is worse.

**The one real fix landed:** `crates/kasirmu-core/tests/integration/loyalty.rs:532` now cites `crates/kasirmu-core/src/db/customers.rs:400`; baseline `117 → 116`.

**Verification.** Worktree census after the fix: `unresolved 116, findings 0`. At `1f6e2902f`: gate exit 0 and silent, "1,381 comment citation(s) … (160 historical, 116 unresolvable)"; self-test 21/21. The rejection is recorded in the checker beside `UNRESOLVED_BASELINE` so the next round reads it before proposing the same rule.

**Commit:** `1f6e2902f` — docs(cites): qualify the customers balance-floor citation and record the heuristic dead end.

**Remaining risks / follow-ups:** the citation thread has reached its floor for machine work. The ratchet holds the population at 116; clearing further needs per-citation human judgement about which same-named file a comment meant, which is a reading task, not a gate task.

## 2026-12-22 — LAN-RECONNECT-BACKOFF-01: the tablet's LAN client could only slow down, never recover

**Problem.** `apps/mobile-tauri/src/setup_lan.rs` runs the daemon that keeps a tablet's table, KDS and CRDT state live off the store's desktop terminal. Its wait between attempts was a loop counter:

```rust
let mut backoff_check = std::time::Duration::from_secs(5);
loop {
    if let Some(config) = config_opt { /* session: while let Ok(event) = rx.recv().await */ }
    tokio::time::sleep(backoff_check).await;
    backoff_check = std::cmp::min(backoff_check * 2, std::time::Duration::from_secs(30));
}
```

Two defects, one cause — the wait was "how many times round the loop" rather than "what just happened":

1. **It never reset.** Every disconnect doubled it, forever. After four desktop restarts (`5 → 10 → 20 → 30`) the tablet sat on a **30-second reconnect cadence for the rest of the process's life**, and a healthy session bought nothing back.
2. **"No peer configured" grew it too.** That branch is not a failure, but it fed the same counter — so a server configured *after* boot went unnoticed for as long as the ladder had climbed, up to 30 seconds.

**Solution.** The rule moved to `apps/mobile-tauri/src/lan_backoff.rs` — a module compiled in test builds, because `setup_lan` is `#[cfg(not(test))]` and is where this decision had been unreachable by any test. `reconnect_delay(current, had_config, session_lasted)` returns the base wait when nothing was configured or when the session lasted at least `LAN_SESSION_HEALTHY` (30 s), and otherwise doubles up to `LAN_BACKOFF_MAX`. The loop now times each attempt and asks that function; one `backoff` variable replaces the counter.

**Red → Green.** Six tests written first and observed failing with `E0425: cannot find function reconnect_delay` (one per rule: doubles, caps, resets on a healthy session, keeps climbing on a flap, holds steady with no config, and the whole ladder `5/10/20/30/30`). After the implementation: 6/6 pass. Full crate suite `807 passed, 0 failed`; `cargo clippy -p kasirmu-mobile --all-targets -- -D warnings` clean; `cargo fmt -p kasirmu-mobile -- --check` clean.

**A rejected lead, recorded so it is not re-run:** round 77's plan named the desktop/mobile `setup_lan.rs` pair as "the same protocol twice", 409 vs 305 lines, and implied a divergence hunt. They are not twins — the desktop file is the LAN *server* (event forwarder, KDS queue/table/lease providers) and the tablet file is the image cache plus the LAN *client*. `diff` shows no shared body; the only true twin is the connect loop, which exists once (`start_lan_client` has exactly one call site).

**Commit:** `074dddf08` — fix(mobile): reset the LAN reconnect ladder instead of only growing it (4 files, +151/−3, two new files).

**Remaining risks / follow-ups:** the tablet now reconnects in ≤5 s after a healthy session and ≤30 s under repeated flapping — but a flap is still only detected by session *duration*, which is a heuristic: a peer that stays connected and silent for 31 s then drops counts as healthy and resets. That is the right direction for a store LAN (a long connection is genuine evidence), but it means a crash-looping desktop whose sessions last just over the threshold will be retried at the base cadence. No test covers the daemon loop itself — only the rule it calls.

### Round 79 — the snapshot carried eleven of twelve tax-rate columns

Round 78 left `apps/mobile-tauri/src/commands/updater.rs:956` as the named lead. Reading the resume path to judge reachability killed it in one pass: `initial_offset` is re-derived from `tokio::fs::metadata(&part_path).len()`, so no flush outcome can desync a Range resume, and `tokio::fs::File::flush` does not buffer anything (`write_all` already reached the OS). The ignored error is inert.

That left the round in the pull path, where the mirror-check is mechanical: count the cloud projection's keys against the client struct's fields.

```
cloud-server  sqlite_snapshot_tax_rates / pg_snapshot_tax_rates : 11 keys
kasirmu-core  SnapshotTaxRate (sync_pull.rs:100-162)            : 12 fields
difference   : rounding_mode
```

Missing, not benign. The client field is `#[serde(default)] String`, so an absent key lands as `""` — "no directive, store preference applies". And `upsert_tax_rates` writes `rounding_mode = excluded.rounding_mode` **unconditionally** on conflict (`sync_pull.rs:428`), precisely so a scope removed at the hub clears at the branch. The skip-and-warn guard above it refuses values outside `'' | half_up | truncate`, and `""` is inside the alphabet, so nothing stops the write.

A hub rate authored `truncate` (a statutory requirement for that rate) therefore reaches a branch as `""` and **the branch's own correct value is overwritten with the store preference on every pull**. That is the failure D64 binding condition (a) was written to prevent, stated in the comment on the very field that was not being sent: *"so a hub-authored mode reaches branches instead of landing `''` silently"*.

The typed producer already got this right — `platform/sync/src/pg_transport.rs:678-712` selects the column and maps a NULL to the empty sentinel. The cloud server's hand-built `serde_json::json!` twins are the path that drifted, because nothing relates their key sets to the struct at compile time.

**Red → Green.** Extended `apps/cloud-server/src/sync_store_tests.rs:227` first — a second hub rate with `rounding_mode = 'truncate'`, asserting the truncating rate carries `"truncate"` and the plain one carries `""` explicitly. Observed Red: `left: Null, right: "truncate"`. Added the column to both projections and both SELECTs; Green. `cargo test -p kasirmu-cloud --bin kasirmu-cloud` → 430 passed / 0 failed; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean.

**Commit:** `9920ffb31` — fix(cloud): carry the statutory rounding mode in the tax-rate snapshot (3 files, +52/−4).

**Second refuted lead:** `SnapshotProduct.is_active`'s `default_true` looked like "a retired product re-appears after a pull", but both backends always emit the key, so absence cannot occur in a shipped payload.

**Durable guard:** `sqlite_tax_rate_projection_carries_every_contract_field` derives the expected key set from `platform_sync::transport::SnapshotTaxRate` (serialized) and compares it to what the projection emits. Detector proven by renaming the key: `projection drifted from the wire contract: missing ["rounding_mode"], unexpected [...]`, then restored. Commit `7053d61cd`.

**Remaining risks / follow-ups:** the PostgreSQL half of the fix is compile-verified only (the PG integration tests are gated on `OZ_TEST_PG_URL`), and the guard covers the SQLite producer — extending it to `pg_snapshot_tax_rates` needs a live PG and belongs with that lane.

### Round 80 — making the class mechanical, and two things that looked green

Round 79 fixed one column. This round asked whether the *class* had other instances, and answered it three ways: both ends of the contract (core `Snapshot*` vs `platform_sync::transport::Snapshot*` — 17/17, 12/12, 7/7, no field on one side alone), both producers (the SQLite and PG optional-key tables are identical, seven pairs each), and the users section (7 keys, no `pin_hash` — SYNC-06 holds at the producer). No second instance.

So the deliverable became the guard instead: product and user key-set tests derived from the typed structs, with the round-79 tax guard refactored onto the same `keys_of` / `assert_key_sets_match` helpers. Proven by mutation — deleting the `("store_id", "store_id")` pair fails with `product projection drifted from the wire contract: missing ["store_id"], unexpected []`.

**Two process lessons, both cheap to state and expensive to learn:**

1. **A scripted edit can delete tests and still compile.** Slicing from one marker to the next to refactor the tax guard removed the two tests written minutes earlier; the build stayed green and only the *count* moved. Run the test filter immediately after a scripted edit.
2. **`0 findings` is not `correct`.** My 163 added lines moved `pg_integration_conflict_detection_end_to_end` from `sync_store_tests.rs:1608` to `:1734`; `scripts/check.sh:565` still said `:1608`, which now holds a different test. The citation gate checks that a target line is non-blank, not that it is the right line — so it passed. Re-pointed in `1b796ddea`.

**Commits:** `461ec7af2` — test(cloud): pin every snapshot section to the wire contract's key set (+163/−37); `1b796ddea` — docs(checks): re-point the conflict-detection citation to its real line. Suite 433 passed / 0 failed; clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean.

**Observed, not fixed:** the cloud envelope carries no `version`, while `platform/sync` defines `SNAPSHOT_SCHEMA_VERSION` and its importer refuses a newer payload (`platform/sync/src/lib.rs:504`). The core pull cannot refuse one. Nothing misbehaves today because the server sends no version — it will matter at the first schema bump.

## 2026-12-22 — CLI-INITDB-ATOMICITY-01: make `init-db` a single transaction

**Problem.** `run_init_db` wrote settings, features, currencies, roles and the admin user as separate autocommit statements / self-opening transactions. A failure at the last step (the admin `INSERT OR IGNORE`) returned an error but left `settings` with `store.setup_complete = "true"`, seeded currencies and roles, and no admin user — a half-initialised store that locks the operator out. The write-transactions `--callers`/`--chains` census has named this exact call site (`commands/mod.rs:163 fn run calls run_init_db with no transaction open`) since round 69.

**Fix.** One `unchecked_transaction()` in `run_init_db`, every write through the `tx` handle, `Settings::set_batch_with_policy(&tx, .., TrustedLocal)` instead of the self-transacting `save_features`, single `tx.commit()` at the end. Commit `69f4912ee` — fix(cli): make init-db one transaction so a refused admin insert leaves nothing behind (2 files, +67/−9).

**Proof.** New test `run_init_db_is_one_transaction` (`commands_tests.rs:508`): `BEFORE INSERT ON users` abort trigger, requires `Err`, asserts `settings`/`roles`/`users` all have 0 rows. RED against the old code: `settings kept 10 row(s) from an init-db that failed — init-db is not atomic`; GREEN after. `cargo test -p kasirmu-cli --lib run_init_db` 7 passed; full `--lib` 180 passed; clippy and fmt clean.

**Remaining risks / follow-ups:** the write-transactions `--callers`/`--chains` entry for `run_init_db` should drop on the next census; the other 10 no-tx call sites are other lanes' findings.

### Round 81 — three audit doors, and the ordering the chain cannot represent

Round 80's lesson was that a census beats a hunch, so this round started with one: `INSERT INTO audit_log` in production code returns four sites, and exactly one of them writes `previous_hash`/`hash`. The other three hand-roll the eight legacy columns — both refund paths and the sync replayer.

That matters because the verifier walks `WHERE hash != ''`, a filter that exists to grandfather pre-chain rows. A refund's audit row is born with `hash = ''`, so the walk **skips** it: an operator can edit or delete the audit record of a money refund and `verify_audit_chain` still answers `is_valid: true`. It is `TOPOLOGY-AUDIT-02` again, through a different door.

The pin failed exactly as predicted: `left: 2, right: 1` — one refund wrote two audit rows, one invisible.

Then routing them through `Store::log_audit_in_tx` failed the *other* assertion, and that turned out to be the more interesting defect: `is_valid: false`, broken at the refund row. `insert_audit` links each entry to its predecessor in `(created_at, id)` order and the verifier walks the same order, so an entry stamped earlier than a row already written in the same transaction lands **in the middle** of the chain. The stock deductions write `stock.adjust` first with `AuditEntry::new`; `refund.created_at` was stamped when the `Refund` value was built, microseconds *before* that. So chaining the row with its business timestamp would have reported tampering on an honest refund — a repair that made the product worse than the invisibility it replaced.

Using `AuditEntry::new` for both refund rows fixes it: the entry takes the write moment, which is the ordering the chain understands, and it is what every other writer already does. The invariant is now written at the call site, because it is not obvious and it is not enforced anywhere.

**Red → Green.** `left: 2, right: 1` → `is_valid: true, total_checked: 2`. The legacy-fallback test gained the same chain assertion so the second door is pinned. `cargo test -p kasirmu-core --lib` → 3775 passed / 0 failed; scoped clippy `-D warnings` clean; `rustfmt --edition 2024 --check` clean.

**Commit:** `e3de27e8a` — fix(core): route refund audit rows through the hash chain (3 files, +130/−33).

**Left open on purpose:** `platform/sync/src/queue/appliers.rs:683` is still unchained. Replay writes a remote event with the event's own backdated timestamp — the one case the `(created_at, id)` ordering cannot represent. Chaining it would break the chain at its own row; today it is invisible instead, which is not a false alarm at least. It needs a ruling (reject backdated entries, or order the walk by insertion) before it can be repaired.

## 2026-12-22 — CLI-READ-GHOST-01: read lanes created the ghost database they then reported on

**Problem.** `run()` opened `--db` before dispatching, through `open_db` for every lane without a bespoke guard. `Connection::open` + WAL created a missing path, so a typo'd `--db` produced a 4 KiB empty database and the lane failed (or, for `backup`, SUCCEEDED with a 4 KiB snapshot of nothing) on a file the command had just made. Bare `kasir` created `var/kasir.db` just to print help.

**Fix.** `open_for_command` in [commands/mod.rs](crates/kasirmu-cli/src/commands/mod.rs) with the new `open_store_existing(path, lane)` for every non-provisioning lane; `run()` checks for a subcommand before opening anything.

**Proof.** `read_lanes_refuse_a_missing_database_and_create_nothing` (`commands_tests.rs:719`) covers nine variants and asserts absence, not just the message. RED: `product must refuse a missing database`; GREEN 181/181; binary re-run: all nine lanes exit 1 and create nothing; bare `kasir` creates no `var/`.

**Commit:** `5eb880ef3` — fix(cli): refuse missing-store paths on read, backup and export lanes (2 files, +197/−38).

## 2026-12-22 — HW-MIGRATION-CLEANUP-UNCONDITIONAL-01: the migration that cleaned up after a failure it could not detect

**Problem:** `get_hardware_settings` (`crates/kasirmu-bridge/src/settings.rs`) is the read path that migrates a pre-ADR #22 terminal's hardware settings off the legacy `settings` keys. It writes the JSON profile, then the canonical `hardware_profiles` row, then deletes the five legacy keys under a comment that reads *"Clean up old SQLite keys after successful migration"*. The two writes are each `if let Err(e) = … warn!`; the deletions were not conditioned on either. A read on a terminal whose row write failed (locked database, disk full, a schema that refuses the row) therefore deleted the only copy of the printer and scanner configuration, and the following read served `TerminalProfile::default()` — a receipt printer that no longer exists, reported as a warning line nobody reads. The comment asserted a check the code did not perform, which is the cheapest kind of bug to find and the easiest to miss: the intent was in the file, the implementation was not.

**How it surfaced:** not by reading the file. Round 54's transaction detector (`scripts/db/check-write-transactions.py`, relocated to `scripts/db/` by `bde724523`) grades SQL writes against transaction evidence and marks each door `single` or `multi`; `multi` is the atomicity-gap shape. This door is one of 12 `multi` rows, picked by call traffic because it sits on every POS startup. Of the 12, two were false positives with the contract in their name (`create_user_in_tx`/`update_user_in_tx` are caller-transaction-scoped, and their public wrappers open `unchecked_transaction()` *before* the writes — the detector has no rule for that idiom), so the detector's precision on this sample is 10/12 as a *list of suspects*, not as a list of bugs.

**Solution:** capture the INSERT's outcome and gate the cleanup on it — `if canonical_row_written`. The JSON file is excluded from the condition on purpose: it is a convenience copy and the row always wins over it (`hw_db_row_wins_over_json_file`), so a stale file is not a reason to keep keys the canonical row has superseded.

**The measurement worth keeping:** the Red had to make a write fail for real. Dropping the table fails the read path first, so the injection is a recreated `hardware_profiles` whose `CHECK (schema_version < 0)` refuses every row: the SELECT still returns "no row", the INSERT is impossible, and the legacy keys are provably the only copy. Making the JSON write fail instead would have needed a read-only directory (Unix-only, and flaky under root), so the CHECK carries the test. The second pin (`hw_successful_migration_removes_the_legacy_keys`) exists because the first one alone can be satisfied by deleting the cleanup entirely — a fix with one direction pinned is half a fix.


## 2026-12-22 — CLI-PRODUCT-UPDATE-WIPE-01 and CLI-CUSTOMER-SPENT-MINOR-01

**Product update wiped omitted columns.** `Open` vs `Empty` was collapsed to `None` before `Store::update_product`, which writes its `Option` as SQL NULL. Fixed by resolving an omitted flag from the current row and leaving explicit empty as the clear spelling. RED: `an omitted --category-id must not wipe the category`; GREEN 183/183. Commit `293c9e31e`.

**Customer spend printed as minor units.** `Spent: 12345 USD` for $123.45. `format_customer_spent` formats through `format_minor` and falls back to the raw minor value for a non-ISO stored code. GREEN 184/184. Commit `db06f3b94`.

## 2026-12-22 — TAXRATE-STAMP-SILENT-PARTIAL-01: the fix that failed first, and what its failure taught

**Problem:** `POST /api/v1/tax-rates` (SQLite lane) created the rate, then stamped `tenant_id` and a hub-authored `rounding_mode` in two separate statements, each `warn!`-and-carry-on. Both stamps decide whether the row is usable — the snapshot filter is `WHERE tenant_id = ?`, and the mode is what the receipt rounds by — so a failed stamp produced a rate the hub lists and no till can read, while the response said 201. `create_tax_rate_scoped` commits its own transaction, so the row was already durable by the time the stamps ran; the handler had no way back.

**The failed attempt is the interesting part.** Wrapping insert + stamps in one transaction looks obviously right, and it is what `create_user` does. It also broke three existing tests, all with a masked `{"error":"internal error"}` — the new error paths never fired, so the failure came from inside the store call: `create_tax_rate_scoped` starts its own `BEGIN` (`crates/kasirmu-core/src/db/tax/scopes.rs:64`, mirrored in the doc comment of `staff.rs::create_user_in_tx`), and a nested BEGIN on one rusqlite connection is an error. Reading the callee before choosing the wrapper would have saved the round; the test suite caught it instead, which is the second-best outcome and the reason the three red tests are recorded rather than quietly fixed.

**Solution:** a compensating delete on the stamp-failure path plus a 500, so the caller is never told a rate is saved when it cannot reach a branch. The doc comment states the limit plainly: the row is committed before the stamps, so a crash between insert and delete still leaves an unscopable row — the delete closes the ordinary path, not a power cut. Closing the window needs `create_tax_rate_scoped_in_tx` in core (the `staff.rs` precedent) and the ~10 call sites that come with it.

**Measurement worth keeping:** the detector now has a second confirmed hit and a 10/12 suspect precision on its `multi` list. Of the remaining nine, the two `_in_tx` doors are contract false positives and `webhooks.rs::record_event_processed` writes `ON CONFLICT DO NOTHING` twice for two backends in one fn (also a false positive — the branches are exclusive). The surviving candidates are `workspaces.rs::repair_store_db_from_global_rows` and `tax_rates.rs::update_tax_rate`, both of which now deserve the same trigger-injection Red.

## 2026-12-22 — the rollback that round 86 could not offer

**Problem, restated:** the hub's tax-rate POST had to write a row and two columns core's signature has no parameter for. Core's plain authoring door commits before returning, so the stamps ran after the commit — a failure could only be compensated by deleting the row, which is what round 86 shipped.

**Solution:** `create_tax_rate_scoped_in_tx(tx, …)` — the same body, validations included, writing on a caller-owned `rusqlite::Transaction`. The public `create_tax_rate_scoped` became open → call → commit, so its signature and every call site stayed put; the hub route opens the transaction, calls the `_in_tx` door, stamps both columns on the same transaction and commits, and each early return drops `tx` as the rollback.

**The design decision that shaped it:** the first draft made `_in_tx` a method on `Store` using `self.conn`, which cannot reach `clear_tier_default` — that helper takes `&Transaction` (its parameter is what keeps the clear and the insert in one unit). Passing the transaction as an argument instead of inferring it from `self` is both what the helper needs and what makes the call site's ownership obvious. The validations live in `_in_tx`, not only in the wrapper, because a caller holding its own transaction would otherwise reach the INSERT unchecked.

**Verification:** the round-86 trigger-injected test passes unchanged (500, no row) — now via rollback. `kasirmu-api --lib` 389 passed / 18 ignored; `kasirmu-core --lib` full suite green; clippy `-D warnings` on both crates; rustfmt clean. The compensating delete (`discard_tax_rate`) is deleted, so the crash window the round-86 entry named is closed rather than documented.

## 2026-12-22 — the update arm, one round behind the create arm

**Problem:** round 87 closed the create arm's rollback window; the update arm still stamped `rounding_mode` after `update_tax_rate_scoped` had committed, with `warn!`-and-carry-on and a 200 on the way out. Same lie, one column instead of two, and one round later because the create arm was the one the detector flagged first.

**Solution:** `update_tax_rate_scoped_in_tx`, the create arm's split applied to the update body — validations, the MSL-27 `.optional()` existence probe, the tier clear and the UPDATE all on the caller's transaction; the public door reduced to open → call → commit (signature unchanged). The route now holds one transaction across the tenant ownership check, `check_scope_target_sqlite`, the update and the mode stamp.

**The Red took one careful choice:** the trigger had to be `BEFORE UPDATE OF rounding_mode`, not `BEFORE UPDATE ON tax_rates`. The plain form also aborts the store's own UPDATE, so the 500 would have come from the fail-cheap path and the test would have proved the wrong thing — a green tick on a mechanism that was never exercised. Column-scoped triggers are the tool when a table has two writers of different columns.

**Verification:** `kasirmu-api --lib` 390 passed / 18 ignored (tax-rate module 31/31); `kasirmu-core --lib` full suite green; clippy `-D warnings` clean on both crates. The new test pins the rollback, not just the status: the name must still read `VAT 10%` afterwards.

**Cleared in the same round:** `repair_store_db_from_global_rows` (`crates/kasirmu-bridge/src/workspaces.rs:147`/`:160`) is the detector's last remaining `multi` door and is NOT a gap — `INSERT OR IGNORE` per global row makes a partial pass idempotent and self-healing, and the function's contract is per-row reporting by design. Wrapping it in one transaction would make an unobservable repair all-or-nothing.

## 2026-12-22 — a round that found nothing, and the three measurements that say why

**Problem:** rounds 85–88 fixed every multi-write door the round-54 detector found. The obvious next
move was the population the detector explicitly does NOT grade — writes on a caller-passed
`&Connection` — on the theory that a multi-write function there is the same atomicity gap wearing a
different signature.

**Result: not one.** A span-walking scanner (not a line grep) selected six functions; three are
test-only seeds, two are the `is_autocommit()` own-or-join idiom written correctly — and one of those
documents in its own comment that it *was* the bug until a previous round fixed it. The `INSERT OR
REPLACE` census (11 sites) is the same story with one near-miss: `tenant_subscription`'s REPLACE omits
`api_key`, which would reset it — except nothing writes that column, so the hazard is latent and now
written down. Five checkers this session had never run are green.

**Why this is worth a journal entry rather than silence:** three separate quiet sweeps is evidence about
the *population*, not about the round. It says the transaction vein is now mined out on the shapes the
detector can see, which is what moves the hunt elsewhere — and it saves the next round from re-measuring
the same six functions and the same eleven statements. A null result costs one round; a repeated null
result costs every round that re-does it.

**The lesson, stated plainly:** a detector that grades one shape teaches you where the OTHER shape is.
Round 85 found a real defect by trusting that shape's inverse; this round found nothing by trusting it
forward. Both are the same instrument.


## Round 90 (2026-12-22, ~22:43 +07) — the money path's guards, and the one absence that must NOT be fixed

The plan's next unit was cross-table money invariants (sale total vs tender vs refund ledger).
Measured, read-only, no change: over-refund money bound inside the tx with propagating SUM errors
(`refunds.rs:120-137`, COR-25); per-line quantity bound from `deduction_locations`; refund currency
must match the sale (`refunds.rs:41-44`, COR-26); even-split exact by construction with the remainder
on the last row only (`splitDistribution.ts`), negative domain pinned; cash sufficiency gated in the
shell with "unparseable" told apart from "insufficient" (`useTenderMath.ts:150-200`); and the
split-tender comparison is dimensionally consistent — `tenderedMinor` (parsed at the base exponent)
is read ONLY on the `cartCurrency === total.currency` path, so the re-parse at a different exponent
cannot leak into `sufficient`.

The one ABSENCE: `create_sale` validates `tendered_minor` as non-negative only
(`sales_crud.rs:82-89`) and no server-side `tendered >= total` guard exists anywhere
(`grep → 0`). That looks like a hole and is not one — `tendered_minor` is the CASH PORTION of a
payment, not the paid total, so a card+cash split leaves it legitimately below the total and the
"obvious" guard would reject a valid mixed tender. Recorded in the register with an explicit
"do not add this" note, because the failure mode of the next hunter here is a fix that breaks splits.

Second consecutive null round. The pattern is now the finding itself: every vein this session mined
to exhaustion (transaction doors, conn-param multi-writes, INSERT OR REPLACE resets, receipt/refund
chaining, tax-rate stamps, settings migration cleanup) was already hardened, and the two remaining
register leads are owner-gated. The unpicked shape is read-then-write TOCTOU INSIDE a transaction,
which no census in this repo has measured — that is the next unit, not another pass over this surface.

## Round 91 (2026-12-22, ~22:56 +07) — the COR-25 shape was still alive in receivables/payables

Subagent-assisted sweep for guards read OUTSIDE the write's transaction (`toctou-hunter`, brief:
money/stock/quota, reachable concurrency only). It returned one reachable cloud-server finding
(sync push high-water mark read in its own tx before the insert tx, ms-scale window, needs a
per-tenant advisory lock - NOT repaired here, PG fix unverified without a live server) and two
latent money/stock ones. I took the deterministic one: `record_receivable_payment` and its payable
twin wrote an ABSOLUTE `paid_minor` computed from a pre-transaction read, so two collectors could
leave the stored total short of the ledger. Same shape as COR-25, same module family as the
refunds guard that was already fixed - the sibling nobody re-checked.

Fix `2f05d8c6e`: relative increment + the balance bound in the WHERE, status/settled_at derived in
SQL, write extracted as `apply_paid_delta_in_tx` so the refusal is driveable. Two tests, verified
3781 passed. TDD caveat, stated rather than papered over: on a single connection the interleave
cannot be produced, so the helper test drives the STATEMENT with a stale-sized delta - it fails
against the old absolute SQL by construction, but it is a statement-level Red, not a race
reproduction. Recording that distinction is the point; a race test here would have been flaky and
would have proven less.

Clippy on the crate is RED right now for a reason that is not mine:
`crates/kasirmu-core/src/db/sales_lifecycle_tests.rs:281` and `:827` call `.as_str()` on a String,
which is unstable (`str_as_str`, E0658) - another lane's in-flight file, left untouched per the
shared-tree rule. Tests were green; the commit was blocked once by the pre-commit rustfmt step and
landed after `rustfmt --edition 2024` on my three files.

## Round 92 (2026-12-22, ~23:00 +07) — the sync-push skip, verified to the statement and deliberately NOT patched

Read the subagent's #1 claim end to end before touching anything: the delivery stamp comes from
`newest_created_at` (`sync_store/tenant.rs:162-186`), which opens and drops its OWN transaction, while
the insert is a different transaction opened later (`sync_store/pg.rs:43`, insert `:92-97`) with the pool
checkout, `detect_page` and the restamp loop in between. The pull predicate
(`pg.rs:172-175`) filters `created_at > $3 OR (= AND id > $4)`, so a row stored at a stamp below a
peer's cursor is invisible forever while the push answered `Accepted`. Confirmed.

Did not patch, and the reason is the interesting part: the read-inside-the-tx fix is insufficient at PG
READ COMMITTED (two txs read the same MAX and their inserts do not conflict), so the real fix is a
per-tenant advisory lock plus moving the restamp inside that transaction — an async restructuring of
the production push path with no live PG here to verify it. Writing the acceptance test first is also
blocked in a way worth naming: `push_batch` recomputes the mark itself, so the stale value cannot be
injected, which is exactly why no seam caught this.

Recorded OPEN with the statement pair, the skip mechanism, the two fix shapes (advisory lock vs
`FOR UPDATE`), the SQLite `BEGIN IMMEDIATE` equivalent, and a three-step landing plan including the
`throwaway_pool` test that proves it.

## Round 93 (2026-12-22, ~23:03 +07) — the sync-push skip is fixed, with a real Red on a real PG

`docker start oz-pg-test-15432` brought up PG 17.12 on :15432 (it had been running 12 hours), so the
finding round 92 recorded as unfixable-here became fixable-here. Split the stamp arithmetic out of
`restamp_for_delivery` into pure `restamp_against_mark` + `delivery_ceiling`, and made
`pg::pg_push_batch_multirow` take `pg_advisory_xact_lock(hashtextextended($1,0))` and read
`MAX(created_at)` inside its own transaction before restamping the page. Commit `e63678d06`.

The test is the part worth noting: `pg_push_stamps_above_a_mark_that_moved_under_the_lock` does not
race, it MANUFACTURES the window - a rival tx holds the tenant advisory lock with a row above the old
mark, the push blocks on the lock (so its pre-tx mark is provably stale), the rival commits, the push
proceeds, then a pull cursored at the rival row must still see the batch. Negative control run:
removing the lock+restamp block makes it fail with `page ids = []`, i.e. exactly the undeliverable
batch this finding described. Module: 50 passed / 0 failed / 10 ignored.

Two honest notes. One module run showed a single unrelated failure
(`sqlite_anchor_and_high_water_decode_failures_are_errors`), which passed in isolation and on the
next full run - a flake under parallel PG test DBs, not a consequence of this change. And a
compilation break in `crates/kasirmu-core/src/db/mod.rs` (`destination_is_source` missing) cost ~2
minutes mid-round: another lane was mid-edit, the file now defines it, and the fix needed no change.
SQLite's arm still restamps before its transaction - recorded in the register, not silently carried.

## Round 94 (2026-12-22, ~23:10 +07) — two transitions that overwrote what they had checked

Took the round-93 hand-off (purchase-order receive, stock-count update). Both read the row OUTSIDE the
transaction, asserted a status, then wrote the new status unconditionally: two receives both write and
the second re-adds the ordered qty to stock; a stock count completed by another session gets
overwritten. `stock_counts.rs` even carried "the guard read above and this UPDATE are one unit of work"
- the read was before the transaction.

Commit `3cf003eb1`: `AND status='approved'` / `AND status NOT IN ('completed','cancelled')`, `changed
== 0` returns the same Validation error, tx dropped, false comment corrected. Tests: the reachable
half (second receive refused, stock unmoved) and a STATEMENT pin (1 row then 0 rows) - labelled as
such, because a single-connection harness cannot produce the interleave. 37/37 and 27/27.

Honest framing: this is defence in depth, not a reachable defect - one connection behind a mutex and no
API route to either surface. Two WHERE clauses, bought cheaply.

Cost of the shared tree this round: two separate compilation breaks from other lanes
(`destination_is_source` in `db/mod.rs`, then a `crate::db::` path in `sales_crud` call sites plus a
`zz_probe_tip_tests.rs` probe calling an old signature) meant ~6 minutes of waiting between the patch
and the commit. The UI suite was also run in full while waiting: 845 files, 13,471 tests, all green.

## Round 95 (2026-12-22, ~23:26 +07) — the hunt ran a gate suite and the gate was red

This round hunted the UI money path first and found nothing worth a patch: `parseMoneyInput` refuses
rather than misreads every ambiguous shape I could construct (USD `1.234` is rejected, not silently
read as `$1.23`), `convertMinorUnits` moves the whole conversion through BigInt with an explicit
half-up rule, and the multi-currency path was already cleared from the other side in round 20. Before
calling that a null result I ran every `scripts/verify/*.py` and `scripts/checks/*.py` with real exit
codes (a first attempt piped each into `tail` and so graded `tail`, not the checker — the same
detector mistake this session has made before, caught here before it became a claim).

Six reds. Five are invocation, not defect: `check-query-plans.py` and `verify-pg-tests-ran.py` die on
`FileNotFoundError: 'cargo'` (that shell's PATH), `verify-architecture-boundaries.py` error 2 (no
Cargo graph without cargo), `verify-commit-subjects.py` needs `--range`, `verify-coverage-floors.py`
needs its recorded command. The sixth was real: `verify-core-size.py` FAIL, +146 production lines over
the ceiling, all of it in the db budget (`db 28496` vs `28350`, non-db exactly at `13281`).

Commit `f9e33440c`: raised 41631 -> 41777 with the attribution the file demands, plus the limit of
that attribution stated in the file — the checker prints one crate-wide number and cannot split the
delta by commit, so the entry uses `git show --numstat` as an upper bound and names the eight db
commits since `dea7076e3`, top three 74/59/48. Extraction re-refused on the file's own recorded
fact: the measure is crate-wide, so splitting a module moves it by zero.

Worth saying plainly: the ceiling was left with zero headroom, exactly at the measured count, because
padding it would be a number nobody can attribute. If another lane's commit turns this red again
within the hour, that is the gate doing its job, not a defect in this raise.

## Round 96 (2026-12-22, ~23:29 +07) — the five reds were mine; the sixth was someone else's uncommitted work

Took round 95's next unit: run the "invocation-red" checkers the way `scripts/check.sh` runs them.
They are all wired, with the arguments I had omitted — `check-query-plans.py --check` (`check.sh:754`,
plus `--self-test` at `:758`), `verify-pg-tests-ran.py --nextest-junit target/nextest/default/junit.xml`
(`:495`), `verify-architecture-boundaries.py --strict` (`:361`), `verify-commit-subjects.py --range
origin/main..HEAD` (`:1942`), `verify-coverage-floors.py` (`:596`, with a guarded stub at `:591` for the
no-report case), `verify-core-size.py` (`:954`).

Twelve invocations (each checker plus its `--self-test`): ten green. `check-query-plans.py --check` was
rc=2 on a transient compile error in `kasirmu-core` (another lane mid-edit). `verify-coverage-floors.py`
is rc=1 BY DESIGN without `coverage-probe.json` — it prints the exact `cargo llvm-cov` command and names
the bridge exclusion, and `check.sh` runs a stub when the report is absent, so that is not a hole.

And `verify-core-size.py` was red again two minutes after `f9e33440c` raised it: db 28523 vs 28496 (+27).
`git log f9e33440c..HEAD -- crates/kasirmu-core/src/db` prints NOTHING, so the +27 is uncommitted work in
the shared tree, not a commit. That is worth recording as a property rather than a defect: the ratchet
measures the working tree, so any lane's in-flight db edit turns it red and the lane that commits next
owns the decision. Raising the ceiling for a number nobody has committed would be measuring a draft.

One drift check done on the way, negative: the UI exponent table (`ui/src/types/domain.ts:322-326`) and
the canonical Rust one (`foundation/src/money.rs:97-103`) agree exactly — 7 zero-exponent currencies
(IDR JPY KRW VND CLP ISK HUF), 5 three-exponent (KWD OMR BHD JOD TND), default 2. A mismatch there would
be a 100x money bug, so it is worth knowing it is absent.

## 2026-12-22 — CLI-BACKUP-SELF-TARGET-01 and CLI-RESTORE-SELF-ALIAS-01

**Backup onto its own source split the store.** `Store::backup` rotates the old destination to generation 1 and renames the snapshot over it; when the destination is the live database, the open connection keeps writing to the retired inode while readers open the new file. `destination_is_source` now refuses the live path (canonicalized, so `./live.db` and symlinks too) before writing. RED: both tests returned `Ok(())`; GREEN 21/21 in the recovery module. Commit `082f77b33`.

**Restore's same-path guard was textual.** `candidate == db_path` let `./live.db` through, and the restore snapshotted the live DB, deleted its WAL and renamed a copy over itself. `same_file` canonicalizes both sides; RED tests assert the live bytes are unchanged and no pre-restore snapshot appears. Commit `a2b3a8778`.

## Round 97 (2026-12-22, ~23:35 +07) — the bill split its tax by the line count

`BILL-LINE-TAX-EVEN-SPLIT-01`, found by taking round 96's hand-off into the UI payment surface and
asking what each printed number is derived from. `buildPreCheckoutBillReceipt` stamped every line with
`Math.round(totalTax / lineCount)`: a 10_000 and a 990_000 line with 110_000 tax both printed 55_000
(the coffee carrying the laptop's tax), and 1_000 tax over three equal lines summed to 999 against a
printed 1_000. Both measured, both now pinned.

`26bedb384`: new `receiptTaxAllocation.ts::allocateProportionally` (largest remainder, BigInt, ties to
the later line so equal weights match `distributeEvenly`), wired into the bill. Red first: the two new
cases in `ui/src/__tests__/completedSale.test.ts` failed against the old expression before the module
existed. Full UI suite after: 846 files, 13_482 passed.

The sibling is not defective and I checked rather than assumed: `buildCompletedSaleReceipt` reads each
line's tax from the sale read-back, so it never invents a share. Its positional pairing of cart line and
read-back line is recorded in the register as worth a look, not as a finding.

## Round 98 (2026-12-22, ~23:41 +07) — the positional pairing was not a defect

Took round 97's hand-off: `buildCompletedSaleReceipt` pairs `cartLines[i]` with
`completedSale.lines[i]` and takes only that line's tax from the read-back. Traced the whole chain rather
than guessing, and every link holds: `foundation/src/sales.rs:186-195` assigns `line_position = i + 1`
while enumerating `cart.lines()`, so position IS cart order; both readers order by it
(`sales_crud.rs:594`, `pg/sales.rs:548`); `lineItemsInCartCurrency` maps `lineItems` 1:1 and does not
sort (`useTenderMath.ts:168-178`); the file's only sort is `buildKitchenChitReceipt`'s course order,
which prints no tax column.

So this round's finding is a REFUTATION, recorded where it will be re-derived next time: the rationale
(and the reason keying by SKU would be a regression — duplicate SKUs with different modifiers are legal,
and the read-back has no client line id) now sits at the pairing site in `completedSale.ts`. No code
behaviour changed; `completedSale.test.ts` 21/21, lint clean.

## Round 99 (2026-12-22, ~23:46 +07) — the tax column now prints only when it is whole

`RECEIPT-SHORT-READBACK-TAX-01`. Round 98 proved the positional pairing is sound; this round asked what
happens when the read-back does not COVER the cart, and the answer was a column that looks complete and
sums short: a 2-line cart with a 1-line read-back carrying 550 printed one taxed line and one untaxed one
against a printed tax total of 1 000.

`38f615b64` makes the column all-or-nothing: it prints only when the read-back has at least as many lines
as the cart, and otherwise only the total tax prints. That is a removal of a claim, not an invention of a
number — the same rule round 97 applied when it refused to spread the bill's residue arbitrarily. Red
first (the 550 line), then 22/22 in the file and 846 files / 13 483 tests green across the UI.

## 2026-12-22 — CLI-SALE-LIST-UTF8-SLICE-01

**Sale list panicked on a multibyte date.** `&date_str[..10]` split a free-form `created_at` mid-codepoint (`abcdefgh1é9`) and killed the command with exit 101. `sale_date_prefix` now slices ten characters. RED-on-binary: panic trace at `sale.rs:54`; GREEN: 191/191. Commit `fead681a7`.

## Round 100 (2026-12-22, ~23:52 +07) — the receipt printed change out of the wrong number

`PRINTED-CASH-TENDER-UNDERSTATED-01`. The caller hands the receipt the amount APPLIED to the sale; the
renderer prints `CASH <amount>` directly above `CHANGE: <change>`. A 47_000 bill tendered with 50_000
therefore printed CASH 47_000 and CHANGE 3_000 — change out of a payment that does not contain it, with
the tendered amount nowhwere on the paper. Not an edge case: rounding up is what a cashier does.

`75587bb60`: the payment line prints the trade (`amount + change` for a non-zero change), documented at the
site with the arithmetic that makes it exact (`tendered === applied + change`, cash path only). Split rows
and gateway sales carry `change: null` and still sum to the total. PREVIEW and PRINTER share these args, so
one fix covered both. Red first (47_000 vs 50_000), then 846 files / 13_485 tests green, typecheck and lint
clean.

## Round 101 (2026-12-22, ~23:54 +07) — two receipts trust boundaries, pinned instead of guessed

Round 100's hand-off asked what the builder does with an under-total payment. The answer is "prints it" —
and chasing that turned up a second, older one in the same builder. Both are now characterisation tests
plus OPEN register entries, because in both cases the two candidate fixes are NOT equivalent and the
inputs needed to choose are not in scope here:

- `RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01`: with the read-back's subtotal missing, the fallback prints
  the TOTAL as the SUBTOTAL beside a TAX line. Right in inclusive mode, wrong by exactly the tax in
  exclusive mode. The builder is not told the mode; `cartTaxExclusive` already exists one layer up.
- `RECEIPT-UNVERIFIED-PAYMENTS-01`: an under-total tender prints as a complete sale. Refusing would cost
  the receipt a caller bug was already damaging; marking it unpaid needs a renderer field and a decision
  about what a partially paid completed sale means.

Pinning instead of patching is the deliberate move: a "fix" guessed at the wrong mode would trade one wrong
receipt for another, and the tests make the next lane change them on purpose.

## 2026-12-22 — CLI-RESTORE-STAGED-DEBRIS-01

**Restore left its staged sidecars behind.** `verify_file` opens the staged copy and the temporary snapshot in WAL mode, creating `-shm`/`-wal` beside each; only the main files were renamed or deleted. `remove_sidecars` now cleans them before rename and on every failure path. RED named the four files; GREEN 22/22 in the recovery module. Commit `6e5e4715b`.

## Round 102 (2026-12-23, ~00:04 +07) — the receipt's subtotal fallback learned the tax mode

Closed `RECEIPT-FALLBACK-SUBTOTAL-ARITHMETIC-01` by threading the mode instead of guessing it
(`a1c30ddb0`): `cartTaxExclusive` is now a `PaymentModalProps` field, passed to both
`buildCompletedSaleReceipt` call sites, and `CompletedSaleReceiptInput.taxExclusive` chooses between
`total - tax` (exclusive, clamped at 0) and `total` (inclusive). The round-101 characterisation became two
real assertions.

Two things this round is worth remembering for:
- The lint rule caught the moment the prop became READ inside two callbacks (`react-hooks/exhaustive-deps`
  on `cartTaxExclusive`, both sites). That is the rule doing exactly the job it exists for — a value read
  by a memoized callback that the array does not list.
- Editing `PaymentModal.tsx` shifted line numbers under three CROSS-FILE citations, and
  `featureCommentPaths.test.ts` failed on all three on the first full run
  (`ScaleIndicator.css:2` -> `RetailPosScreen.tsx:2237`, `useLocalPaymentRails.ts:177` -> `PaymentModal.tsx:2439`,
  `app-error.ts:200` -> `PaymentModal.tsx:1236`). All three were re-pointed to the line that holds what
  they name (2258, 2660, 302). The gate is the reason a comment citation in this repo can be trusted at
  all, and it earned its keep this round.

## 2026-12-22 — CLI-EXPORT-SELF-TARGET-01

**Export overwrote the live store.** `kasir --db live.db export -o live.db` truncated the SQLite database with the encrypted package and exited 0; the next command failed with "file is not a database". The export now refuses an output that canonicalizes to the live database before reading anything. RED: test returned `Ok` after overwriting; GREEN 192/192. Commit `feb022546`.

## Round 103 (2026-12-23, ~00:08 +07) — a rule the money path never applies

Hunted the receipt's remaining money inputs and found a "declared but unenforced" one:
`STATUTORY-ROUNDING-DECLARED-NOT-APPLIED-01`. `regional.rs:727` puts `statutory_rounding` on the active market
profile, parses it at `:800-802`, and the receipt path carries it all the way to `receipt_format.rs:183` and the
custom-template config map (`receipt_formats.rs:303-304`) — while the built-in renderer
(`crates/kasirmu-hal/src/drivers/receipt.rs`) has ZERO references to it and no total anywhere is adjusted for it.
The per-line tax policy at `checkout.rs:499,883` is a different knob.

Left OPEN on purpose: applying it changes printed totals, tendered/change, receivables and every downstream sum
(money semantics, owner's call), while removing it deletes a compliance claim. Recorded with the negative
evidence so nobody assumes a rounded total because the profile said so.

## Round 104 (2026-12-23, ~00:14 +07) — a refund that CREDITS the customer

A subagent audited every allocation/proration site under `crates/kasirmu-core/src/db/` and reported the
db layer mostly free of true split code, with one unchecked narrowing worth a look:
`refunds.rs`'s base-currency conversion narrowed an i128 quotient with `as i64`.

It is a real defect, and the trigger is a rebate in the wrong direction: `refund_total × base / sale_total`
is computed half-up in i128, then cast. A client-supplied `sale_base_total_minor` far above `sale_total_minor`
(no column bounds one against the other) pushes the quotient past `i64::MAX` and the cast wraps NEGATIVE, so
`MAX(total_spent_minor - ?, 0)` subtracts a negative. Measured RED: refund 1000 at base `i64::MAX` against a
sale total of 1 wrapped to exactly `-1000`, and a customer who had spent 500 ended at **1500** — a refund
that credits.

Fix `3541f325c`: `checked_mul(2) → checked_add(den) → / (den*2) → i64::try_from → unwrap_or(i64::MAX)`.
An unrepresentable conversion now means "the whole lifetime spend is refunded", never "the customer gains".
Module 61/61, clippy `-D warnings` clean, the Rust doc-path citation gate clean (1466 files).

Lesson worth keeping: the auditor ranked this "low impact, CRM only" and it still flipped the sign of a money
column. Impact ranking is not a reason to skip a sign bug — the direction of a clamp is the whole contract.

## Round 105 (2026-12-23, ~00:25 +07) — the cloud froze NULL for every composed dish

A subagent compared the PG layer against its SQLite twin operation by operation. The find: PG's `create_sale`
carries a doc comment claiming it mirrors the frozen `cost_minor` snapshot — and `CLOUD-BOM-COST-NOT-FROZEN-01`
shows it mirrors half of it. The `products.cost_minor > 0` path is there; the BOM fallback that a composed dish
depends on is not, even though `product_recipes` exists in the PG schema.

Measured against the live dev Postgres, not argued: ingredient 1500, recipe 3x, dish cost 0, sale of 3 dishes —
`sale_lines.cost_minor` came back **NULL** where the terminal freezes **4500**. Cloud COGS reads 0 for the line,
the terminal reads 13 500, and neither is obviously "the" number to a reader of either report.

Fix `a20222879`: one batched query over the uncosted SKUs (never per-line — debt O-H11), same `> 0` rule as the
local writer. RED first against the real server (`left: None, right: Some(4500)`), GREEN after; api lib 390
passed, clippy with `--features pg-tests` clean.

Two further divergences recorded OPEN rather than patched, because both end in a policy call, not a code call:
`CLOUD-SALE-VALIDATION-GAP-01` (PG accepts the negative tip and out-of-range discount the local writer refuses)
and `REPORT-DAY-BUCKET-DIVERGENCE-01` (store-local day vs `created_at::date`; one sale, two days).

Lesson: a doc comment that says "mirrors X" is a CLAIM to test, not a description. This one was half-true for
months and every reader trusted it.

## Round 106 (2026-12-23, ~00:30 +07) — the tenant was bound, then ignored

Last round's PG sweep left an asymmetry standing: the local cost lookup had no tenant filter. It turned out to be
worse than an asymmetry — `insert_sale_line` receives `tenant_id` and uses it on the INSERT, then looks the
product up by SKU alone, with no `ORDER BY`. Under `UNIQUE (tenant_id, sku)` that means two tenants' identical
SKU and the planner decides whose cost gets frozen, permanently.

RED with an explicit pair: 1200 under `default`, 2500 under `tenant-b`, and a `tenant-b` sale froze 1200.

Fix `00b26623f`: same-tenant row first (`ORDER BY (tenant_id = ?2) DESC, id LIMIT 1`), deterministic tiebreak,
and a legacy file still resolves its cost. Full core lib 3802 passed, clippy clean.

Note for the next reader: the PG side is STRICTLY tenant-filtered and the local side is not, on purpose — PG's
products are always tenant-stamped, while dropping a pre-tenancy local row would zero a margin rather than fix
one. That difference is deliberate and now stated in the code.

## Round 107 (2026-12-23, ~00:37 +07) — the bars disagreed with the number above them

A UI-money subagent's top suspect sent me back into core, and it held: the hourly export had no
`status = 'completed'` filter while its sibling `export_daily_summary` documents that predicate as the whole
point of the query. Since `void_sale` keeps `total_minor`, every void inflated the EOD HOURLY BREAKDOWN, and
`build_eod_report`'s own comment claimed all its figures were completed-only — true for the header, false for
the bars.

RED: one completed + one voided + one pending sale in an hour gave count 3 / total 3450 against a header of 1150.

Fix `323a7fdee` adds the predicate. The pre-existing hourly test had been pinning the unfiltered behaviour (a
Pending sale counted as revenue), so it was corrected to complete its sale — worth naming, because that test is
how the defect survived: green tests can pin the bug.

The same sweep found a second, larger family recorded OPEN rather than patched (`REPORT-MIXED-CURRENCY-SUMS-01`
plus `HOURLY-EXPORT-MIXED-CURRENCY-01`): reports that reduce per-(day,currency) rows into one number stamped with
a single currency. Each needs a policy choice — bucket per currency, or convert at a stated rate — so the list
goes in with file:line and the verified-clean list beside it.

## 2026-12-23 — CLI-INITDB-RESETS-LIVE-STORE-01

**`init-db` reset a live store.** Re-running `kasir init-db` on a seeded merchant store overwrote `store.name`/`currency.default` and re-applied the preset with exit 0. The command now refuses when the store is already initialised (setup complete or a store name is set). RED: second run returned `Ok`; GREEN 193/193. Commit `be3dec251`.

## Round 108 (2026-12-23, ~00:41 +07) — the card that ranked revenue labelled USD as Rp

The cheapest member of last round's mixed-currency family, because it needs no policy: the row already carries a
currency, so the fix is to use it. `TopProductRow` and `MenuEngineeringRow` both say "Format with THIS code,
never the workspace default" — and `TopItemsCard` was calling the workspace-currency `short()`.

RED first, and the number is absurd in the right way: a USD 50.00 row under an IDR workspace rendered
"IDR 5K · 7×", a 100x understatement. Fix `0d67dd43b` uses `fmtIn(row.currency)`; the test pins a real
`CurrencyProvider` to IDR so the assertion exercises real formatting, and I proved it red by reverting the card
in place rather than trusting the green.

Two type errors on the way (the query type wants `'retail'`, `'custom'`, and a non-null `sessionToken`) — cheap
to fix, and worth noting that the test harness forces the type rather than `as any`.

Deliberately did NOT add a blanket convention check ("no card may call short()"): several cards legitimately
format a workspace-currency aggregate. The guard would be false somewhere, which is worse than no guard.

## Round 109 (2026-12-23, ~00:44 +07) — the paper total that was true in no currency

Closed the printed member of the mixed-currency family: `printReport` summed every revenue row into one number
and stamped it with the first row's currency, so IDR 100 000 + USD 5 000 printed "Rp 105.000".

Fix `031697eba` prints one sheet per currency instead. I chose that over refusing the print because a store with
one USD sale in a mainly-IDR day must still be able to print its report; each sheet is internally consistent, and
a single-currency period is unchanged. The decision lives in a tested pure module
(`salesReportPrint.ts`), and the screen just loops it.

A process note worth keeping: my first attempt ran `prettier --write` on the screen and reformatted 757 lines of
a file nobody had touched — I restored it from `HEAD` and re-applied the edit surgically (36/23 lines). Formatting
a file you are not otherwise rewriting turns a reviewable diff into noise, and the restore was cheap.

## Round 110 (2026-12-23, ~00:45 +07) — the donut that added rupiah to dollars

I had written down "the header still shows `revenueTotals[0]` as the total" as the next unit; reading the render
refuted it — `SalesReportScreen.tsx:601-603` already joins every currency, so the header was never wrong. The
screen that *is* wrong is the dashboard's category donut: rows are per `(category, currency)`
(`CategoryBreakdownRow.currency`, `ui/src/api/reports.ts:96-104`), and the centre total reduced them into one
number formatted in the workspace currency — IDR 100 000 + USD 5 000 rendered as one "Rp 105K".

The centre total now sums per currency and joins the labels (`sumRowsByCurrency` / `joinPerCurrency`), and the
selected-category share divides by its own currency's total (`shareWithinCurrency`) instead of a mixed
denominator that produced 24.7% where 25% was the truth. Both live in a tested pure module; the discriminating
case asserts that the old mixed denominator gives a different answer, so the test cannot pass by arithmetic
coincidence. `fix(ui)` `b9c8a10a2`, 146/6, 6 tests green, typecheck and eslint clean.

Lesson: verify the assumption before the next unit — the first ten minutes of this round were spent refuting my
own previous note, which is cheaper than fixing a non-defect.

## Round 111 (2026-12-23, ~00:49 +07) — the daily total that added rupiah to dollars

Refuted my own next-unit note first: `loadAov` (`ui/src/features/analytics/analytics-data.ts:678-700`) already
sums per raw `(bucket, currency)` key, rounds once, and returns true range totals so the KPI is weighted — the
double-rounding I predicted is not there.

The real member was `DailyTotalWidget`. Its rows are one per SALE, each with its own currency
(`DailySummaryRow.currency`, `ui/src/api/sales.ts:897-904`), and it reduced all of them into one number stamped
with `summary[0].currency`. Proven RED by reverting the render in place: the widget printed **"Rp 105.000"** for
IDR 100 000 + USD 5 000. It now joins one label per currency.

One regression caught by the existing suite, worth recording: my first version skipped blank-currency rows (the
right rule for report rows, where the code is authoritative), which made `falls back to USD when currency is
empty string` fail — real money was being dropped to satisfy a naming rule. The widget now attributes a blank
code to the day's first real currency (USD when there is none), and the shared helper keeps skipping blanks so
the reports callers stay strict. `fix(ui)` `309f87d39`, 13 widget tests + 6 helper tests green, typecheck and
eslint clean.

## Round 112 (2026-12-23, ~00:50 +07) — debt reminders that added rupiah to dollars

Triage by the round-111 rule (one read per card): `PaymentsCard` computes *shares* over a mixed total
(`largestRemainderPcts(rows.map(...), total)`), which is a different question from a displayed sum and stays on
the ruling list. `DebtRemindersCard` was the plain case — each receivable/payable carries
`balance.currency` (`ui/src/api/receivables.ts:10-26`), and the card reduced them into one number formatted with
the workspace code: IDR 100 000 + USD 5 000 of debt rendered as one "Rp 105.000" outstanding.

Both panels now join one total per currency. RED proof by reverting the receivables render: the assertion
`toContain('$')` failed on a text that read "Outstanding: Rp 105.000". `fix(ui)` `41a00f3e5`, 13/13 card tests
green (the 12 pre-existing ones untouched — the single-currency rendering is byte-identical), typecheck and
eslint clean.

Noticed while editing, deliberately NOT fixed here: the AR/AP aging exports on this card format
`report.summary.totalOutstandingMinor` and each bucket's `totalMinor` with the workspace code
(`DebtRemindersCard.tsx:136-150`), and `ReceivableAgingBucket` carries no currency field at all — so whether the
aging buckets are already summed across currencies is a backend question I have not read yet. Next unit starts
there, because if the buckets are mixed then the export *and* the aging report share the defect.

## Round 113 (2026-12-23, ~00:58 +07) — the aging report that added rupiah to dollars

The unit was handed to me by round 112's own note: the AR/AP aging exports format a single
`report.summary` with the workspace code, and `ReceivableAgingBucket` has no currency field. Reading the SQL
found the defect one layer down, which is why the export could not be fixed in the UI alone: `get_ar_aging_report`
grouped by customer only and summed `amount_minor - paid_minor` across every currency, then labelled the total
with the store default. A customer owing IDR 100 000 and USD 5 000 appeared as one **IDR 105 000** row. The AP
query was the exact twin.

Both queries now carry `currency` into the SELECT and GROUP BY, rows carry their own code, and the report's single
`summary` became one bucket per currency — I removed the report-level `currency` field rather than leave a
store-default label sitting above per-currency buckets. The CSV exports gained a `Currency` column and one TOTAL
line per currency.

RED proof by dropping `r.currency` from the GROUP BY in place: `left: 1, right: 2` on "one row per (customer,
currency)". `cargo test -p kasirmu-core --lib` 3805 passed; bridge and both shells compile; IPC parity OK.
`fix(core)` `236ddf373`, 10 files, +285/−110.

This one reached further than the UI fixes because it changed a serialized DTO — the mobile and desktop shells
needed no edits (they return the struct as-is), but the UI types did, and three pre-existing export tests had to be
updated to the new shape. Worth knowing when the next backend money field moves.

## Round 114 (2026-12-23, ~01:00 +07) — the donut that called a dollar a rupiah

Third widget of the same family, and the first where the defect is visible as a *drawn* amount rather than a
printed total: `CategoryPieChartWidget` fed per-(category, currency) rows (`REP-06`) into a single donut and
formatted every slice with the workspace currency, so a USD 50 category was drawn and labelled as "Rp 50".

The widget now renders one donut per currency, each with its own formatter, and a visible currency label when
there is more than one. `groupRowsByCurrency(rows, fallback)` does the split and attributes a blank-currency row
to the workspace code — the same rule the daily widget needed, for the same reason (a naming rule must not hide
money). RED proven by collapsing the grouping to a single group in place: `expected [...] to have a length of 2
but got 1`. Fix `8a004b685`, 43 tests across the four touched suites green, typecheck and eslint clean.

A UI consequence worth naming rather than hiding: a multi-currency period now renders a taller tile with one
chart per currency. That is a layout change in a dashboard widget, and it is the price of not printing a lie —
the alternative (converting) needs a rate source the app does not have.

## Round 115 (2026-12-23, ~01:01 +07) — two points under one date, both called rupiah

`RevenueLineChartWidget` had the worst shape of the family so far: `get_daily_revenue` emits a row per
`(date, currency)`, and the widget mapped every row into a single series, so an IDR day and a USD day on the same
date became **two points under one `MM-DD` label**, both formatted with the workspace code. The line the cashier
reads was not merely miscalculated; it was not a function at all.

It now draws one series per currency with its own `Intl.NumberFormat`, and the header total joins one label per
currency. RED proven by collapsing the grouping to one series in place: `to have a length of 2 but got 1`.
`fix(ui)` `b9d2441ab`, 10/10 widget tests green (the 8 pre-existing ones untouched — their fixtures predate the
currency column and land in the fallback group).

While asserting the header I hit a real inconsistency I am NOT fixing: `fmtWidgetMoney` formats with
`Intl.NumberFormat('en', …)`, so IDR renders "IDR 100,000" in these canvas widgets while every other screen renders
"Rp 100.000". That is recorded as `WIDGET-IDR-INTL-LABEL-01` with the exact lines, because choosing the locale
source is a presentation decision across four widgets, not a bug I should silently decide.

## Round 116 (2026-12-23, ~01:02 +07) — the heatmap cell that kept whichever currency arrived last

The last widget member, and a quieter defect than the line chart's: `get_hourly_heatmap` emits a row per
`(day, hour, currency)`, and the widget mapped each row to a cell keyed by day/hour. Two currencies in the same
slot meant the later row **overwrote** the earlier one, and the surviving value was formatted with the workspace
code — so a busy USD hour could silently erase a busier IDR hour, and the tooltip called whatever remained rupiah.

One grid per currency now, each with its own formatter and code label when there are several. RED proven by
collapsing the grouping to a single grid in place: `to have a length of 2 but got 1`. `fix(ui)` `a67653df1`, 8/8
widget tests green, eslint clean.

The list's other heatmap entry (`analytics-data.ts:447-477`, `heatTotals`) stays OPEN on purpose: that reduction
sits in the analytics *cards*, sums per currency only to normalise intensity, and its tooltip money is a separate
surface with a separate reader. Fixing it here would have closed a row I had not measured.

With this the sales-dashboard widget set is currency-clean: daily total, category pie, revenue line and heatmap all
split by currency, each proven with a RED that fails when the split is removed.

## Round 117 — the analytics Revenue card drew two currencies on one line (2026-12-23)

`loadRevenue` reduced `(day, currency)` rows to one number per day and dropped the code; the card's KPI then
formatted that number with the workspace currency and the trend chart drew it as a single series. One busy day in
USD and one in IDR became a point that was true in neither.

- `Bucket` gained `currency?`, the loader keys by `(key, currency)`, and both consumers group.
- The delta chip is withheld when several currencies are present; the compare overlay is dropped for the same
  reason. Peak and CSV export follow the same buckets.
- RED: `HEAD`'s loader against the updated expectations fails the zero-fill test; 77 analytics-data tests and 107
  AnalyticsScreen tests green afterwards.
- The `AnalyticsScreen` suite was ALSO red before this round, for a different reason — `mockGetTopProducts` and
  `mockGetMenuEngineering` never gained the `currency` field that round 108's `TopItemsCard` started reading.
  Fixed in `82d6755cd`. Reading a red suite as "my change broke it" would have hidden a fixture that had been
  failing for nine rounds.

## Round 118 — heatmap tooltips printed a sum of two currencies (2026-12-23)

`heatTotals` sums every row for a cell key, and the file's own comment admitted it — listing "the per-cell
tooltips" among the things that sum. A cell holding USD 1.00 and IDR 50.00 rendered as "$51.00" in its tooltip and
in the busiest/quietest lines above the grid.

- Cells now carry `totalsByCurrency`; the tooltip and both insight lines join per currency. `minor` stays, with a
  comment that says it is an intensity basis and must not be rendered.
- The test that pinned the mixed cell (`{minor: 150, orders: 3, level: 4}` for USD 100 + IDR 50) was the reason
  the defect looked intended — it now asserts the two codes separately and says why `minor` may still be 150.

## Round 119 — the payment mix divided dollars by rupiah (2026-12-23)

`PaymentsCard` summed every `(method, currency)` row into one total and computed each method's share of it. The
money and the percentages were both wrong in the same way: a figure true in no currency, and a "largest payment
method" that could be decided by comparing a dollar method against a rupiah one.

- One stacked bar, legend and percentage set per currency; KPI joins totals when multi; delta withheld.
- RED: `expected [ 'IDR' ] to deeply equal [ 'USD', 'IDR' ]`.
- The screen fixtures had drifted again (no `currency` on the payment rows), which is how the card grouped to
  nothing — the test caught it only after the new test forced the shape.

## Round 120 — AOV divided dollars by all the orders (2026-12-23)

`loadAov` summed the range's revenue across currencies and divided it by the range's order count. USD 100.00 and
IDR 50 000 across 7 orders produced "8571", rendered `$85.71` — a number with no denomination and no meaning.

- Buckets and range totals are per currency now (`totalsByCurrency`); the legacy `total_minor`/`total_orders` are
  single-currency-only and deprecated.
- AovCard joins per-currency averages in the KPI and withholds the delta when multi; the chart and CSV follow one
  currency (documented as OPEN).
- **Lesson paid for twice:** the first attempt rendered one ECharts instance per currency inside the card. Under the
  `AnalyticsScreen` suite that card re-rendered in a loop until the test timed out at 10 s — and the failure surfaced
  as an unrelated worker crash (`Worker exited unexpectedly`) in one run and as a *different* test's timeout in
  another. A logged render counter showed the card cycling with `data` still `false`, which is what a chart wrapper
  reacting to a fresh `fmt` closure on every render looks like. Rebuilding it with a single chart and a stable binding
  fixed it; the multi-series version is deferred with that evidence recorded rather than guessed at.

## 2026-12-23 — CLI-BACKUP-EXPORT-SIDECAR-TARGET-01 (`caea7795b`)

`backup -o live.db-wal` silently rotated the live WAL aside and put a database snapshot at the live `-wal` path; `export -o live.db-wal` wrote the package over the live WAL, exited 0, and the next connection failed with `disk I/O error`. The self-target guard now checks the main file and both sidecars through one shared `path_targets_live_database` predicate (core recovery + CLI export); two RED-then-GREEN tests pin backup and export refusals with the live bytes intact. Also recorded the open candidate `CLI-CATEGORY-EMPTY-ID-01` (empty category id accepted).

## Round 121 — the hourly export added rupiah to dollars (2026-12-23)

`SalesByHourRow` had `{hour, total_minor, sale_count}` and no currency, while `sales.currency` is per sale. An hour
that took IDR and USD produced one summed bar labelled in the workspace currency. The row carried a comment saying
exactly that, and the comment was right — the shape, not the arithmetic, was the defect.

- Core: `currency` in the row, `GROUP BY hour, currency`; a sale's own code now travels with its takings.
- UI: one 24-slot strip per currency on the EOD screen, one labelled block per currency in the printed sheet, and
  per-code formatting in the CSV. `printHourlyGroups` holds the split so both paths share it.
- **Environment note for future Rust rounds on this host:** bare `cargo test` fails here with
  `sccache: error: failed to execute compile ... cannot find binary path` because the toolchain cargo is not on PATH;
  `export PATH="/opt/homebrew/bin:$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin:$PATH"` fixes it, and the
  SAME export is required for the pre-commit hook's step 9 (a commit without it fails inside the hook with the same
  sccache message, and the commit does not land).

## Round 122 — turning a repeated repair into a compiler rule (2026-12-23)

Four times in eight rounds a test fixture lacked a field its component had started reading. Twice the failure
appeared as an error inside an unrelated card, once as an empty legend in a passing test. The repair was always one
line, which is exactly why it kept recurring.

This round the fixtures are typed: `satisfies TopProductRow[]`, `satisfies SalesByHourRow` (inside
`EOD_BASE ... satisfies EodReport`), `satisfies PaymentMethodRow[]`. Deleting a `currency` field now produces
`TS2741: Property 'currency' is missing … but required in type 'SalesByHourRow'` — the failure moved from "a suite
somewhere went red" to "this line does not compile".

**The generalisable part:** a bug whose fix is one line and whose recurrence is four gets a *guard*, not a fifth
fix. Hunting the class is worth more than hunting the instance — and the guard has to live where the mistake is
made (the literal), not where it is felt (the assertion).

## Round 123 — the sample receipt did not add up (2026-12-23)

`computeReceiptPreview` rounds its three sample lines for display, then computed the subtotal from the *unrounded*
exact figures. At 10% both roundings land on the same number and nobody noticed; at 11% the rows read 98.199 over a
subtotal of 98.198, and total-then-tax drifted a second unit to 109.001 against a printed 109.000.

The fix is one line of arithmetic and one honest sentence in the doc comment: the subtotal is the sum of the rows the
customer can see. Statutory tax keeps its own base (the unrounded net), which is what the tax authority cares about;
the subtotal is what the reader checks with a finger on the paper.

**Lesson.** When a UI shows an aggregate next to its parts, the aggregate must be computed FROM the rendered parts.
Any second derivation is a place for a unit to appear or vanish, and it will be invisible exactly where the two
happen to agree.

## Round 124 — the preview's tax line was computed from a base its rows no longer used (2026-12-23)

A subagent audit of the restaurant receipt preview found what my round-123 fix had left behind: rows and tax derived
from two different roundings of the same money. At 10% they agree; at 11% PPN the receipt showed a total one rupiah
above what the customer paid, and the tax line one rupiah above what the DB extracts.

The preview now extracts tax the way `compute_line_tax` does — per line, `gross * bps / (10_000 + bps)` under the
configured rounding mode — and takes each row as `gross − tax`. That makes `Σ rows + Σ tax = gross` by construction
rather than by luck.

**Second finding, same round:** the staff-line guard in `receiptPreviewPrintAgreement.test.ts` had been red since a
comment mentioning "cashier" landed inside the sliced formatter. A guard that fails on prose gets muted; it now strips
comments first.

**Note for the next agent:** the shared tree contains an untracked `ui/src/__tests__/completedSaleReceiptBalance.test.ts`
owned by another session that breaks `npm run typecheck` with a `Money` literal (`minorUnits` vs `minor_units`). Left
untouched.

## Round 125 — a toggle that saved into a key nothing reads (2026-12-23)

The receipt screen's Show Thousands Separator switch persisted `resto_rcpt_thousands_sep` — a browser-local key. The
printer, meanwhile, had been reading `currency.thousands_separator` since D6. So a merchant could turn grouping on,
watch the preview group, print, and get the same ungrouped paper; the setting was real in exactly one place, the
screen.

The save now writes the printer's key, the initial state comes from the store rather than a hard-coded `false`, and the
local cache only fills in when the store says nothing. The test that used to *pin the divergence* now asserts the write.

**Lesson.** "Inert control" is usually two writers and one reader. Before calling a toggle a product question, grep for
the key the consumer actually reads — this one was recorded as a product call for four rounds while the missing line
was a single `setSettingScoped`.

## Round 126 — three symbol tables, one receipt (2026-12-23)

`formatMoney` (149 call sites) maps SGD→`S$`. The thermal renderer maps SGD→`$`. The receipt preview mapped SGD→the raw
code, `SGD `. Three answers for one currency, on the surface whose job is to show what the paper will say.

The preview now uses the renderer's table, and a test parses that table out of `receipt.rs` so the next currency added
to the printer shows up as a failing preview test rather than as a divergence discovered on paper. The one remaining
difference is a space after the symbol, documented in the formatter itself.

**Lesson.** When the same question is answered in three places, the fix is not to pick a winner — it is to make two of
them read from the third and fail loudly when they disagree.

## Round 127 — the preview was reading money a hundred times too large (2026-12-23)

`PREVIEW-CURRENCY-MAJOR-UNITS-01`. Every `Money` in this app is minor units; the thermal renderer divides by the currency
exponent before printing; the preview printed the integer as if it were a major-unit decimal. For IDR — exp 0, the default
screen — that is invisible. For USD or SGD every line of the document a merchant checks the paper against was 100× out, and
the fraction was always `00`, because it was `'0'.repeat(n)` rather than the remainder.

`formatPrice` now divides, prints the real remainder, and lets the currency's exponent decide whether a fraction exists at all:
a caller asking for zero decimals on USD would otherwise print `$ 852` for $852.55, which is not a shorter number but a wrong
one. The `fractionDigits` parameter is retained and ignored, with `void fractionDigits` and a comment, rather than quietly
changing every call site.

**Lesson.** "It looks right on my machine" has a currency-shaped hole: the default fixture currency (IDR, exp 0) makes
major/minor confusion undetectable, and 149 call sites of the *correct* formatter sat next to the one preview that wasn't.
Probe a formatter with an exp-2 currency before believing it.

## Round 128 — a sample document showing an underpaid bill (2026-12-23)

`PREVIEW-SAMPLE-CASH-BELOW-TOTAL-01`. The preview tendered Rp 100.000 against a Rp 109.000 total, so `Math.max(0, …)`
correctly printed `Change Rp 0` — and the document a merchant uses to check their paper showed a customer who had not
finished paying. The clamp was right; the sample was wrong. Tender raised to Rp 120.000, change Rp 11.000.

**Lesson.** A demo fixture is part of the contract: it teaches the operator what the receipt will look like. One that
cannot be paid is a bug report waiting to be filed against the wrong component.

## Round 129 — Complete on a half-counted sheet silently reverted sales (2026-12-23)

`STOCK-COUNT-UNCOUNTED-LINE-01`. A stock-count line with `counted_qty = NULL` means "nobody looked at this shelf". The
completion path read it as "counted as expected" (`unwrap_or(line.expected_qty)`) and then diffed that snapshot against the
LIVE stock — so Complete on a half-counted sheet wrote one adjustment per untouched line and dragged stock back to the
number typed when the line was added, undoing every sale made while the count was open. The screen showed "—" for exactly
those lines. The file's validator had already decided `None` means "difference 0"; completion now agrees, and skips.

Two subagents ran in parallel over surfaces this hunt had never opened — purchase orders/warehouse and the cloud
auth/sync API — and returned eleven further findings, now queued in the register with their call chains traced. The PO
queue starts with `received_qty` never written by the receive path the screen actually uses, and the cloud queue starts
with sale reads that are tenant-scoped by RLS alone in a server that allows RLS to be inert.

## 2026-12-23 — CLI-SALE-GET-FORMAT-01 / CLI-CATEGORY-CONFLICT-FIELD-01

`sale get --format yaml` fell through to the text renderer and exited 0; `run_sale_get` now refuses anything but `text` / `json` before touching the store. `create_category` reported a duplicate PRIMARY KEY as a duplicate `name`; it now maps `SQLITE_CONSTRAINT_PRIMARYKEY` to `field: "id"`. Both landed with RED-then-GREEN tests; CLI lib 196 passed, core create_category tests 5 passed.

## Round 130 — a received order that says nothing arrived (2026-12-23)

`PO-RECEIVE-SKIPS-LINE-COLUMNS-01`. Two receive paths live in `purchase_orders.rs`. The `_with_lines` one writes
`received_qty`/`damaged_qty` per line; the simple one — the only button the Purchase Orders screen has — adjusted stock and
flipped the header and wrote neither column. `short_qty()` (`purchase_order.rs:83-86`) subtracts exactly those columns, so
every fully received order reported its entire quantity as outstanding, forever.

The bridge then hid the truth a second time: `PurchaseOrderLineDto` dropped both fields while `ui/src/api/purchasing.ts`
declared them required, so the client computed `short_qty` from `undefined`.

**Lesson.** Two functions implementing one domain verb that disagree about which columns a receipt writes is not a missing
line — it is a missing invariant. The same test now walks both halves: the re-read row, and the wire the screen sees.

## 2026-12-23 — CLI-INVENTORY-ZERO-DELTA-01 (`a51204c74`)

`inventory adjust SKU 0` wrote a zero-delta stock movement and printed "Stock restocked … new qty: N" with exit 0. Refused up front in `run_inventory_adjust`; the test pins quantity and movement count unchanged. CLI lib 197 passed.

## Round 131 — "received" was a word anyone could write (2026-12-23)

`PO-NO-STATUS-MACHINE-01`. `update_po_status` validated membership in the status list and nothing else. Two of the edges it
allowed cost real rows: `approved -> received` wrote the terminal state with no stock movement and no `received_date`, and
then locked the order out of the receive verb forever (which only accepts `approved`); `received -> approved` re-opened a
received order, so a second receive posted the stock again and created a second payable for one delivery — payables has no
uniqueness on `po_id`.

`received` is now reachable only by receiving, and it is terminal. The UI never walked either bad edge, so this is a
containment fix for the IPC surface rather than a change to any button.

**Lesson.** A status column with a CHECK constraint is a vocabulary, not a state machine. The constraint stops typos; only a
transition rule stops the two sequences that both look legal one step at a time.

## Round 132 — a captured Square delivery never expired (2026-12-23)

`CLOUD-SQUARE-WEBHOOK-NO-FRESHNESS-01`. Square signs `<url>.<body>.<timestamp>`; the verifier used the timestamp as an HMAC
preimage component and never compared it to now. A captured delivery was a bearer request with an unlimited lifetime, and
the dedup row that would otherwise bound it is written AFTER the side effect — so a delivery that 5xx'd between enqueueing
the finalisation and recording the dedup row could be replayed until someone pruned the table. The Stripe twin has enforced
±300 s since CS-2; Square now matches, including rejecting an unparseable timestamp rather than treating it as unclocked.

Two test fixtures had to move with it: both hard-coded `2026-07-01T12:00:00Z`, which the fix would have silently expired
the same day it landed. A signature test with a frozen clock is a test that ages badly — it now builds "now".

**Lesson.** The freshness check is not about the HMAC; it is about the difference between "authentic" and "current". Every
webhook verifier needs both, and the pair of tests (fresh passes, correctly-signed-but-stale fails) is the cheapest way to
keep them together.

## Round 133 — registering a terminal you do not own (2026-12-23)

`CLOUD-TERMINAL-HIJACK-01`. `sync_terminals` keyed its upsert on the bare `terminal_id` and updated `tenant_id` and
`secret_hash` unconditionally. Registering an id another tenant owns therefore moved that row into the caller's tenant and
replaced the victim's secret — the victim's next client-credentials mint 401'd, and the attacker held a terminal whose JWT
carried the victim's id. Gated only by the single global operator key, which is open when `OZ_ADMIN_KEY` is unset.

Both stores now make the update conditional on the row belonging to the same tenant (`IS` in SQLite,
`IS NOT DISTINCT FROM` in PG, so legacy NULL-tenant rows still rotate), and zero rows changed returns **409
`terminal_id_in_use`**. The same tenant rotating its own secret still works — pinned in the same test.

**Lesson.** `ON CONFLICT` answers "the row exists"; it says nothing about "and it is yours". Every upsert keyed on a
client-supplied identifier needs the ownership predicate in the SQL, not in a comment.

## 2026-12-23 — CLI-SEED-DEMO-NO-SLICE-01 (`f7093f99c`)

A bare `kasir seed-demo` printed "No slice selected" and still migrated + wrote the opening-stock ledger, exiting 0; setup-dev.ps1 reported "Demo data loaded" for it. Refused in `open_for_command` before the DB is opened and again in `run_seed_demo`; setup-dev.ps1 now calls `seed-demo --all`. CLI lib 199 passed.

## Round 134 — the reads that trusted RLS (2026-12-23)

`CLOUD-SALE-ID-UNSCOPED-01`. `get_sale` and `update_sale_status` set `oz.tenant_id` and then filtered by `id` alone, so the
tenant boundary existed only if RLS was live — and the server documents two configurations where it is not (owner-connected
dev DBs; `OZ_ALLOW_INERT_RLS=1`, which logs "tenant isolation NOT enforced"). In those, a tenant-A token could read and void
a tenant-B sale by id. All four statements now carry `AND tenant_id = $n`, matching the sibling product read
(`pg/products.rs:596`).

No RED test: the PG arm has no offline harness — its integration tests are `#[ignore]`d behind a live database — so this
round's evidence is the suite plus the fact that the predicate is in the statement, the same place `pg/products.rs` already
puts it. Recorded rather than glossed over.

**Lesson.** A middleware setting a GUC is a policy, not an access control: when the policy can be switched off, every
statement that identifies a row must also identify its owner.

## 2026-12-23 — CLI-CATEGORY-DELETE-FK-01 / CLI-ERROR-DOUBLE-PREFIX-01 (`23dda3c53`, `9cbf82495`)

`category delete` on a referenced category surfaced as `database error: FOREIGN KEY constraint failed`; `delete_category` now returns a validation error naming the referencing product count and leaves both rows. The nine CLI fallback mappings that wrapped `CoreError` in `anyhow!("Error: {e}")` printed `Error: Error:` through `main`'s own prefix; removed. CLI lib 199 passed, core delete_category tests 5 passed.

## Round 135 — the throttle keyed on the attacker's own header (2026-12-23)

`CLOUD-RATELIMIT-XFF-KEYED-01`. The 30/min bucket on `POST /api/v1/tokens` — the endpoint that guards the admin key, and
through it every tenant's plans, users and terminal secrets — took its key from the first `X-Forwarded-For` hop. The
docstring said the reverse proxy overwrites that header; nothing enforced it, and on any deployment where the edge passes
the client's value through, rotating it per request gave unlimited guesses.

The key is now the socket peer when that peer is public (it cannot be forged), and the forwarded hop only when the peer is
loopback/private — which is exactly the behind-a-proxy shape the docstring describes. Both binaries now serve through
`into_make_service_with_connect_info`, because without it there is no peer address to prefer and the fix would be a comment.

**Lesson.** A rate limiter is only as good as its key's provenance. "The proxy overwrites it" is a contract with a party the
process cannot see; prefer the value the kernel handed you.

## Round 136 — the gate that let an unmapped GET through (2026-12-23)

`CLOUD-READ-GATE-FAILS-OPEN-01`. Two bypasses: a request with no claims passed, and any `(method, path)` missing from
`READ_KEY_MAP` passed. The first is by construction — the auth middleware runs before this gate, so a claim-less request is
a public route — but the second is a trap for whoever adds the next protected GET: no error, no log, just a read any scoped
token can perform. The module's own comments record two omissions of exactly that shape shipping.

There is now a detector: `every_get_route_is_gated_or_explicitly_public` parses the router source, collects GET routes, and
fails on any that is neither mapped nor on a three-entry allowlist that states WHY (health, openapi.json, and settings,
whose GET is admin-key gated inside its handler). Proved by mutation — renaming the categories entry made it name the route
— and by a guard on the guard: an empty parse is a failure, not a pass, so a source reshape cannot make it blind.

**Lesson.** A static permission map and the router it protects drift the moment nobody compares them. The comparison is
cheap; the drift is invisible until it is an incident.

## 2026-12-23 — round 137: a tenant-less token is refused, not defaulted

`routes/mod.rs:42` coalesces the missing `tenant_id` claim to `"default"` through a helper forty-odd routes call, so the
queued audit's suggested fix site — the helper — cannot tell "no tenant is fine" from "no tenant is a bug". The surface
can. `kasirmu-local-api` mints and reads token without a tenant deliberately; the cloud surface does neither.

So the shared router gained `auth::require_tenant_claim_middleware`, layered inside auth and ahead of the read gate: 403
`tenant_claim_required` when a token carries no tenant and `SingleTenantSurface` is absent. Three pins, one per surface
× claim combination, and 51 fixtures that minted claim-less tokens now mint `Some("default")` — the claim a real client
carries, which also makes those tests exercise the scoped path instead of a path no deployment serves.

**Lesson.** A coalescing helper thirty routes call is not a fix site; it is the symptom. Find the boundary that knows the
difference between surfaces and refuse there — the readers stay one line.

Tests: API lib 397 passed; kasirmu-cloud 445 passed; kasirmu-local-api 28 passed.


## 2026-12-23 — round 5: restore refuses an invalid candidate before creating the destination

`CLI-RESTORE-GHOST-DB-01`. `open_for_command` sent `Restore` through `open_db`, which creates the database and its WAL sidecars, before `run_restore` validated the backup. So `restore --db /tmp/new.db --input /tmp/no-such-backup.db` exited 1 with "not a readable file" and left a 4 KiB ghost database behind. The same path created a destination for corrupt and newer-schema candidates before refusing them.

The candidate is now validated read-only (`validate_candidate(...).into_result`) at the routing point, before `open_db`; `restore_from` repeats the check as its own line of defence. Pinned by `restore_with_an_invalid_candidate_creates_no_ghost_database`; CLI lib 200 passed. Commit `c5df1bd72`.

## 2026-12-23 — round 138: a typo can no longer wedge a purchase order

The PO form's SKU is a free-text field, and receiving resolves it with `product_id_by_sku(..)?.ok_or(NotFound)` in an
all-or-nothing transaction. Nothing can edit a line afterwards, so one mistyped character made the whole PO permanently
unreceivable — including its correct lines. The state was not corrupt, just unreachable: no command, no UI, no API path
out of it.

Creation is where the fix belongs, because it is the last moment the operator can still correct the number. Every line's
SKU must now resolve against `products`, checked BEFORE the transaction opens, so a refusal writes nothing at all. The
test asserts both halves: the error names the offending SKU, and both tables stay empty.

Six fixtures did not seed the catalog product they referenced — which is the same defect from the other side, a test
that never asked whether its SKU existed. Two more needed real repairs: one named a second SKU with no product row, and
one used the product's *id* (`prod-po`) as its SKU, a mistake the new check caught on the first run.

**Lesson.** "Unreceivable" is not a data-integrity failure, so no invariant monitor sees it. Ask of every terminal
transition: is there a command that can undo a bad input on the way here? If not, validate at the only door that has one.

Tests: core 3819 passed; kasirmu-bridge 1637 passed; kasirmu-api 397 passed.

## 2026-12-23 — round 139: an On-Account receipt with nothing to owe is refused before it moves stock

The modal receives first and creates the payable second. `createPayableScoped` refuses a total of zero, and PO lines seed
`unit_cost_minor: 0`, so a zero-total On-Account order moved the stock, lost the debt, and reported "failed to receive" —
with the status gate blocking any retry. The fix is a guard before the first write: there is nothing to owe, so cash is
the only honest term, and the message says so in both locales.

**What this does NOT fix, and the register now says so plainly:** the two writes are still separate calls, so a payable
that fails for any *other* reason still lands the receipt first. That arm needs one transaction across core's receive and
payables, or a compensating reversal — a design change. The guard removes the reachable-in-UI trigger, not the shape.

The test was proved red without the guard, then green with it; the two neighbouring suites (warehouse receive failure,
PO form) still pass.

**Lesson.** When a fix removes the trigger but not the shape, the ledger entry must say which one it removed. A
"FIXED" that quietly means "this particular path can no longer reach it" reads the next hunter's diligence as a lie.


## 2026-12-23 — round 5: negative stock adjustment flag and category colour validation

`CLI-INVENTORY-ADJUST-NEGATIVE-FLAG-01`. The help text says `inventory adjust <sku> -3`, but clap read `-3` as an unknown flag and exited 2. `delta` now carries `allow_hyphen_values = true`; both the bare and `--` spellings parse. Test `cli_parse_inventory_adjust_negative_delta`; CLI lib 201 passed. Commit `391a0296e`.

`CLI-CATEGORY-COLOUR-VALIDATION-01`. The UI's CAT-09 comment claimed the backend validates colour; core did not. `create_category c3 Bad zzz` stored `zzz`, empty stored `""`. `validate_category_colour` (`#RGB` / `#RRGGBB`) now runs in create and update before any write. Tests `create_category_rejects_a_non_hex_colour`, `update_category_rejects_a_non_hex_colour_and_keeps_the_row`; core lib 3825 passed, bridge categories 19, CLI lib 201. Commit `11409ea5e`.

## 2026-12-23 — round 140: the Adjust Stock button was dead, and the PO now remembers its location

Two units this round.

**The dead button.** A subagent audit of the stock-invariant surface (inventory, counts, transfers) returned one HIGH
outside its nominal targets: `products/stock.rs` minted a fresh `InventoryTransactionId` and handed it to the canonical
writer, which stores it on `stock_movements.inventory_transaction_id` — a column with `REFERENCES
inventory_transactions(id)` — while nothing ever inserted the row. With `PRAGMA foreign_keys=ON` on every connection the
first adjustment died with `FOREIGN KEY constraint failed`. Reproduced through the real command (session → store DB →
canonical writer) before touching the code: 10 units plus 5, expected 15, got a driver error. The fix passes `None`, as
transfers and counts already did, and the test stays as the pin.

**The PO's location.** `purchase_orders.location_id` existed since migration 081 and had no reader and no writer. Both
receive paths now post to it, `PurchaseOrder` carries it, and `set_purchase_order_location` validates the location and
refuses an order whose stock has already moved. Mutation-proved: with the resolver forced back to the canonical default,
the new test reported stock at the default and none at Store B.

**Still open, and said so in the register:** the bridge's create args and the receive modal's UI carry no location, so no
UI path sets the column yet. Core is ready; two surfaces to wire.

The same audit's four core suspects are queued in the register with their chains — including one whose repair is
schema-side, not a Rust guard.

Tests: core 3823 passed; kasirmu-bridge 1638 passed (full suite, 1107s).

## 2026-12-23 — round 6: seed-demo rerun died on FK after half-mutating the store

`CLI-SEED-DEMO-RERUN-FK-01`. A second `kasir --db kasir.db seed-demo --retail --days 1` generated a fresh UUID product id, `INSERT OR IGNORE` skipped the product, then inserted `inventory` against the missing id under `foreign_keys = OFF` (35 -> 70 orphan rows); the opening-stock pass with FKs ON died `FOREIGN KEY constraint failed`. Customers duplicated too (`email` is not UNIQUE). Fix in `seed_demo.rs`: re-read the product id by SKU after insert, `INSERT OR IGNORE` inventory, reuse customers by email, delete orphan inventory rows before reseeding. Test `seed_demo_can_be_run_twice_without_orphan_inventory_or_fk_failure`; CLI lib 202 passed. Commit `9ebf91ed3`.

## 2026-12-23 — round 141: the location is chosen where the order is made

Round 140 taught core to honour `purchase_orders.location_id`; nothing could set it from the UI, so the fix was inert.
This round closed the chain in three layers with one shape: the location is written in the SAME INSERT as the order
(`create_purchase_order_at`), the bridge args carry it additively (`#[serde(default)]`, so an old caller still gets the
default), and the PO form offers a Receiving location select whose empty option is that default.

Two mutation proofs, because each layer could pass on its own: forcing the INSERT to carry `None` put the stock at the
main store (expected 4 at Store B, got none), and removing the form's `location_id` assignment made the form test report
`expected undefined to be 'loc-b'`.

Adding a second `<select>` broke the test helper's `getByRole('combobox')` — it now addresses the supplier one by name,
which is the kind of collateral a component change always causes and a suite with a single ambiguous selector always
hides.

**Still open, and named in the register:** an EXISTING order cannot be re-pointed from the UI. The store method takes a
location, but no IPC command exposes it, and the receive modal has no picker. New orders are covered end to end; old ones
are not, and the entry says which.

Tests: core 3827 passed; core integration PO 14 passed; kasirmu-bridge 1639 passed (full, 1051s); UI form + screen 41
passed; typecheck clean.

## 2026-12-23 — round 142: a suspect that turned out to be a documentation defect

The stock audit's LOW suspect said `create_inventory_transaction` applies `line.delta` without checking it against
`line.qty`, so `qty: 5, delta: -500` records a session that disagrees with the movement. I implemented the obvious rule —
`delta == 0 or |delta| == qty` — and the repo's own fixture refused it: counted 10, adjusted −5. That is a normal count
(what is on the shelf versus what the stock then changes by), and the fields are independent by design.

So the rule was reverted, not shipped. What was genuinely wrong is that the two doc comments ("positive magnitude of
change", "signed delta adjustment") read as though they describe the same number, which is how the auditor — and I, for
one edit — read them. They now state the independence and what `delta: 0` means.

The suspect's second half was real and cheap: `qty <= 0` surfaced as a bare `CoreError::Db` from the schema's
`CHECK (qty > 0)`. It is now a named `Validation{field:"qty"}`, raised before the header row, so a refused call writes no
session. Mutation-proved red (the disabled guard produced `Db(... FOREIGN KEY constraint failed)` instead).

**Lesson.** A README-shaped half-truth costs a hunter an implementation attempt. When a schema or an API has two
adjacent numeric fields, the doc has to say how they relate OR that they do not — silence invites the wrong invariant.

Tests: core 3828 passed.

## 2026-12-23 — round 143: two layers answering one question differently

`adjust.rs` read `allow_negative_stock` through a terminal's workspace instance. Every back-office caller — stock
counts, inventory transactions, transfers — passes `terminal_id: None`, so on those paths the flag could never be read
and the Rust guard refused the negative. The SQL trigger pair (`20261012`) asks a LOCATION-scoped question, so it would
have accepted the same write. Two layers, one question, opposite answers.

The fix makes the terminal-less arm ask the trigger's own question, in one place
(`inventory_seam::location_opted_into_negative_in_tx`): no binding → strict; any opted-in binding → allowed. The
terminal arm keeps its instance-scoped read, which is what a terminal's workspace means.

Three tests, and the middle one matters as much as the first: the opted-in location now goes to −5, a location with no
binding still refuses with `InsufficientStockAtLocation`, and the predicate's three cases are unit-pinned. The mutation
proof restores the old arm and reproduces the exact `requested_delta: -15, available_qty: 10` the operator used to see.

**Lesson.** When a flag is read on one path and a schema trigger implements it on another, the two predicates must be
the same predicate. Layer 1 being *stricter* looks safe and is not: it makes a shipped opt-in unusable from half the
application, and no test noticed because every negative-stock test went through the terminal path.

Tests: core 3831 passed; core integration 557 passed.

## Round 71 (2026-12-23) — deactivation asked only half the balance question

`deactivate_inventory_location` counted `stock_summary` and stopped. The legacy aggregate was invisible to it, so a
location could be turned off with stock on it — and `legacy_aware_location_qty` would keep reporting that stock as
present at the (now inactive) location, exactly the orphan the guard exists to prevent.

The lesson is the same one round 143 taught from the other side: when a quantity has two homes, every guard has to name
both or it names neither. The fix reuses the predicate rather than the number, and the counterpart test pins that an
empty aggregate row still passes — a correct guard must not turn into a wrong refusal.

## 2026-12-23 — round 7: import into an unmigrated SQLite file

`CLI-IMPORT-UNMIGRATED-STORE-01`. `kasir import pkg --db empty.sqlite` died in the transaction with `no such table: categories` while `--dry-run` exited 0. `require_migrated_store` now checks `sqlite_master` for `settings` before the transaction and refuses with a message naming the path and `kasir migrate --db`. Test `kasirpkg_import_refuses_an_unmigrated_store_with_an_explicit_message`; CLI lib 203 passed. Commit `e7206c425`.

## 2026-12-23 — round 7 (cont.): seed-demo --days 0

`CLI-SEED-DEMO-ZERO-DAYS-01`. `--days 0` seeded 35 products with zero sales and exited 0. `run_seed_demo` now refuses `days == 0` before touching the DB and `open_for_command` refuses before `open_db` (no ghost file/sidecars). Tests `seed_demo_refuses_zero_days_and_writes_nothing`, `seed_demo_with_zero_days_refuses_before_opening_a_database`; CLI lib 205 passed. Commits `fd8a4665b`, `cfbc868e3`. Also corrected README: portable settings predicate is `IngestPolicy::PortablePackage.admits(key)` (not `is_non_exportable_setting_key`), import requires a migrated store.

## 2026-12-23 — round 7 (cont.): duplicate export --types

`CLI-EXPORT-DUPLICATE-TYPES-01`. `--types products,products` silently collapsed; now refused with the duplicate named before any write. Test extended in `kasirpkg_tests.rs`; CLI lib 205 passed. Commit `b422d1ee2`.

## 2026-12-23 — round 73: a test that lied about its own subject

The comment-citation gate was red on `crates/kasirmu-core/src/db/purchase_orders_tests.rs:1373 ->
purchase_orders.rs:383`, a blank line — drift from the receiving-location edits. Re-anchoring it
exposed the worse defect: the same paragraph asserted "The status UPDATE is UNGUARDED (`WHERE id =
?3`, no `AND status = 'approved'`, :402 and :480)". Both doors have carried
`AND status='approved'` since the CAS round (`:579`, `:704`), so a reader was being told a
double-receive race exists that the code closes.

Rewrote the paragraph with current anchors and the honest mechanism: the guard reads are
`:550`/`:672`, the compare-and-set predicates are in the statements at `:579`/`:704`, and the
transaction is still DEFERRED — two connections can both pass the read, so the *predicate*, not the
lock timing, is what refuses the second receive.

`check-comment-citations.mjs`: 1392 citations, 0 unreachable. `check-citation-drift.mjs`,
`check-rust-doc-paths.py`, `check-register-hygiene.py`, `check-chokepoints.py`: clean. Commit
`2ce1d0b02`.

## 2026-12-23 — round 75: a settlement that settled nothing

`SETTLE-CREDIT-SILENT-NOOP-01`. The bridge's `settle_credit_scoped` discarded its UPDATE's row
count, so unknown sale ids, non-credit sales and replays all reported success; a replay also moved
`settled_at` forward and lost the first settlement time. Extracted `settle_credit_in_tx` with three
ordered refusals and `AND settled_at IS NULL` on the write. Three tests (two red at `unwrap_err` on
`Ok`, one red at a changed timestamp); bridge filter 3 passed; UI `RetailPosScreen.test.tsx` 43
passed after the stale client comment was corrected. Commits `c9db9d249`, `1a91eeeb5`.

Fixture lesson, recorded because it cost two attempts: the identity DB and the store DB are
separate — `TestBridge::with_conn` replaces the former, `db_manager().open_store("default")` is the
latter, and the permission gate reads the identity side.

## 2026-12-23 — round 76: the credit ceiling had nobody to charge

`CREDIT-LIMIT-ANONYMOUS-BYPASS-01`. The credit-limit query matched outstanding balance on
`sales.customer_id` OR the split's `gateway_reference`; a credit sale with neither matched nothing,
so the running total was 0 every time and a configured ceiling could be exceeded one legal sale at
a time. Anonymous credit now shares one bucket. Red test first (second 3000 sale accepted under a
5000 ceiling), green after; the identified-customer test unchanged; core lib 3839 passed. Commit
`de164f9b9`.

## 2026-12-23 — round 8: import order (sales before customers)

`CLI-IMPORT-SALES-BEFORE-CUSTOMERS-01`. `run_import_kasirpkg` inserted sales before customers, but `sales.customer_id` is a FK to `customers(id)`; a `--types all` demo package failed `FOREIGN KEY constraint failed` on a fresh store. Moved the customers arm before the sales arm. Test `kasirpkg_import_applies_customers_before_sales_that_reference_them` (RED before, GREEN after); CLI lib 206 passed; `--types all` probe imported 137 records. Commit `00e960854`.

## 2026-12-23 — round 77: the guard that could not read its own question

`ROLE-GRANTS-CORRUPT-FAILOPEN-01`. `role_grants_sensitive` used `unwrap_or_default()` on the role's
permission JSON, so corruption read as "no sensitive grants" and `assign_role_guarded` let an
incomplete profile take a management role. Fail-closed now: an unreadable blob refuses with
`Validation{field:"role"}`. Red test proved the escape first; core lib 3840 passed. Commit
`2c0c8c579`. Hook note: the pre-commit rustfmt step needs a PATH that carries the toolchain
(`$HOME/.rustup/toolchains/stable-aarch64-apple-darwin/bin`), because `cargo fmt -p` had already
reported success while the hook's `rustfmt --check --edition 2024` could not find the binary.

## 2026-12-23 — round 8 (cont.): export-csv unknown-kind message

`CLI-EXPORT-CSV-UNKNOWN-KIND-01`. `run_export` printed the unknown-kind refusal in the handler and returned an Err the shell printed again; now one error naming the kind and the two valid kinds. Test `run_export_csv_unknown_kind_names_the_valid_kinds_once`; CLI lib 207 passed. Commit `180ffb28b`.

## 2026-12-23 — round 77: a corrupt assignment was a promotion

`ASSIGNMENT-CORRUPT-SCOPE-WIDENS-01`. Unparsable `scope_mode`/`scope_type` collapsed to
`None`, and `None` means "legacy user, not scope-restricted" — the role comment called that
fail-closed, but for scope it removes the only restriction. Split the state into
missing/corrupt/loaded; the three gates deny a corrupt row. Core 3841, bridge auth 82.
Commit `b8ceeddf9`.

## 2026-12-23 — round 9: sales exported header-only

`CLI-EXPORT-SALES-LINES-01`. `export` serialised `Store::list_sales()` (headers, `lines: Vec::new()`), so a package carried every sale with `line_count = N` and `lines: []`; import produced sales with zero `sale_lines`. The sales arm now reloads each sale through `get_sale` (ordered lines). Test `kasirpkg_export_carries_the_sale_lines_not_only_headers` (RED: 0 lines, GREEN: 2); probe round-trip 30 sales / 87 lines both sides; CLI lib 208 passed. Commit `fcb089ae5`.

## 2026-12-23 — round 78: `!= "list"` is not a scope check

`ASSIGNMENT-CORRUPT-BRANCH-SCOPE-WIDENS-01`. `branches_all = branch_scope != "list"` made every
unexpected value mean "all branches". `strict_scope_all` now accepts only `all`/`list`; the
loader reports corrupt (deny) and the display projection drops the row rather than showing it
as org-wide. Core 3842. Commit `022fca359`.

## 2026-12-23 — round 9 (cont.): sale-line tax_rate FK on import

`CLI-IMPORT-SALE-TAX-RATE-FK-01`. `sale_lines.tax_rate_id` references `tax_rates(id)`, which is not an exported arm; importing a package whose line named `tax-ppn-11` into a freshly migrated store died `FOREIGN KEY constraint failed`. The sales import arm now keeps a rate the target carries or nulls a dangling one and reports the count after commit. Test `kasirpkg_import_nulls_a_sale_line_tax_rate_the_target_store_lacks` (RED before, GREEN after); CLI lib 209 passed. Commit `d0977f277`.

## 2026-12-23 — round 10: sale update-status done alias

`CLI-SALE-STATUS-DONE-ALIAS-01`. `sale list` prints `done` but `sale update-status <id> done` failed with invalid status; the handler now maps `done` -> `completed` and the error names `completed (or done)`. Test `run_sale_update_status_accepts_the_done_alias_the_list_prints`; CLI lib 210 passed. Commit `62d53e157`.

