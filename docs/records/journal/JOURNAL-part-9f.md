# Engineering Journal - part 9f

**Frozen part-9 lines 9407-11292** of the 14,836-line part 9 (frozen 2026-12-25, split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-9.md:<line>` citation in this range as line - 9407 + 8 here. The parent index, carrying the full line-to-part map, is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-24 — the PostgreSQL sync panel and its dead-letter badge were null in the browser mock

**Problem:** `ui/src/api/offline.ts:223-240` calls `get_pg_sync_settings_scoped`,
`update_pg_sync_settings_scoped`, `pg_sync_status_scoped`, `pg_sync_start_scoped` and
`pg_sync_stop_scoped`; the dead-letter nav badge on `SettingsPage.tsx:196` polls the
status. `ui/src/dev-mock/handlers/settings.ts` had the unscoped base names only and
no unscoped `_scoped` twin for applyScopedAliases() to mirror, so each call warned
"Unhandled command" and resolved null — the badge could never light and the form
reads came back null. (DEV-MOCK-PG-SYNC-NULL-01)

**Solution:** one module-level `mockPgSyncSettings` + `mockPgStatus` (camelCase
`PgDaemonStatusDto` shape `{running, lastSyncAt, lastPushed, lastPulled, lastError,
pendingCount, deadLetterCount}`) drives both the base handlers and the explicit
`_scoped` twins; update applies `{enabled, host, port, dbname, user}` through
`applyPgSyncSettingsUpdate` and never stores or echoes `password`; start sets
`running` true, stop clears it. Tests: `PG_SYNC_CMDS` it.each, camelCase status
shape, start → running true → update → read-back → restore baseline, guarded-twins
expectation 12 → 17 (77/77).

**Remaining risks / follow-ups:** pg sync state is module-level; lastSyncAt stays
null (no simulated sync). Remaining unmocked families: reports, sync
settings, hardware, backup/restore, topology templates, shift.

## 2026-12-24 — the stock count screen could not create, edit or complete a count in the browser mock

**Problem:** `ui/src/api/stockCounts.ts` drives the stock count workflow through
`create_stock_count_scoped`, `get_stock_count_scoped`, `get_count_lines_scoped`,
`add_count_line_scoped`, `update_count_line_scoped`, `remove_count_line_scoped`,
`complete_stock_count_scoped` and `update_stock_count_status_scoped`. The
`ui/src/dev-mock/handlers/inventory.ts` stubs were registered under the base names
only, returning empty lists or `{id, result: 'updated'}` probes, so every `_scoped`
workflow command warned "Unhandled command" and resolved null — the count screen
could not create, edit, complete or list anything.
(DEV-MOCK-STOCK-COUNT-NULL-01)

**Solution:** module-level `mockStockCounts` / `mockCountLines` /
`mockStockAdjustments` seed state with the real guards (`stock count not found`,
`stock count is no longer editable` unless draft|in_progress, `stock count line not
found`); add_line computes `difference = counted - expected`; complete builds one
adjustment per counted line (`count_id`, `previous_qty`, `adjusted_qty`,
`reason: 'stock_count'`) and sets `completed` + `completed_at`; bases are stateful
and the `_scoped` twins come from applyScopedAliases. Tests:
`STOCK_COUNT_SCOPED` pins (fresh draft count + line per pin, since the workflow
case completes `count-1`), the full workflow create → in_progress → line → counted
7 → difference −3 → complete → one adjustment → completed → update-status
rejection, and an uncounted-line case spawning no adjustment (79/79).

**Remaining risks / follow-ups:** stock state is module-level; counts are not
persisted across reload and no stock level is changed by the adjustments.
Remaining unmocked families: reports, sync settings, hardware, backup/restore,
topology templates, shift.

## 2026-12-24 — the revenue charts had no data in the browser preview

**Problem:** the dashboard and the sales report charts
(`ui/src/features/analytics/analytics-data.ts:647,821`,
`ui/src/features/reports/SalesReportScreen.tsx:185,261`,
`ui/src/features/reports/DashboardScreen.tsx:219,224`) read revenue through
`get_daily_revenue_scoped`, `get_weekly_revenue_scoped` and
`get_monthly_revenue_scoped` (`ui/src/api/reports.ts:169-193`).
`ui/src/dev-mock/handlers/analytics.ts` registered the BASE names only
(`get_daily_revenue` :111, `get_weekly_revenue` :121, `get_monthly_revenue` :143)
and the alias rule mirrors only a base that exists — the scoped twins were never
created, so each call warned "Unhandled command" and resolved null: no revenue
chart could draw in the browser preview. (DEV-MOCK-REVENUE-REPORT-SCOPED-NULL-01)

**Solution:** every revenue row now carries the full REP-04 shape (`cogs_minor`,
`gross_profit_minor`, `gross_margin_percent`, `refund_minor`, `net_revenue_minor`)
from `mockRevenueCosts(totalMinor, i)` — cogs ~40%, refunds ~2% every third day,
net = total − refund — and explicit `_scoped` twins for all three commands.
Tests: `REVENUE_REPORT_SCOPED` it.each with a date range, array non-empty and all
eight row keys defined (pre-fix: `AssertionError: expected undefined to be
defined`); 82/82 pass, tsc and eslint clean.

**Remaining risks / follow-ups:** revenue rows are deterministic fixtures (not
derived from sales); the other scoped report commands (top products, category
breakdown, low stock alerts, menu engineering, custom report, sale-line margins)
are still base-only or unhandled. Remaining unmocked families: sync settings,
hardware, backup/restore, topology templates, shift.

## 2026-12-24 — the promotion preview in the payment modal never appeared in the browser preview

**Problem:** `PaymentModal.tsx:800` previews the promoted payable from raw cart
lines through `preview_promoted_total_from_lines_scoped` on every cart/promo
change (`promotionIds.length > 0`). The dev-mock had neither a handler nor a base
of that name, so the alias rule could not mirror it: the call warned "Unhandled
command", resolved null, and the modal's `.catch` fell back to the un-promoted
total — the promotion preview row and the discounted Total Due never appeared.
(DEV-MOCK-PREVIEW-LINES-NULL-01)

**Solution:** `preview_promoted_total_from_lines_scoped` in
`ui/src/dev-mock/handlers/sales.ts` mirrors the cart-based door: lines → gross,
`discountPercent` off it, the existing `applyMockPromotionDiscounts` engine over
that, then tip + service charge added (the Rust door's PREVIEW-OMITS-TIP-AND-
SERVICE rule). Result is camelCase `{baseTotalMinor, totalMinor, discounts}`
matching `PreviewPromotedTotalResult`. Tests: discounted case (2 × 20,000, promo-2
15% → 6,000 off, tip 1,000 → 35,000) and an empty-promotion case leaving the base
(88/88 pass).

**Remaining risks / follow-ups:** the preview is not tied to the mock cart (the
cart door is a separate handler); buy_x_get_y promotions read `cartState` lines,
so a promotion of that type without a matching cart line discounts nothing in
preview. Remaining unmocked families: sync settings, hardware, backup/restore,
topology templates, shift.

## 2026-12-24 — product images in the product editor saved against nothing in the browser preview

**Problem:** the product editor (`EditProductModal.tsx:72,114,144` through
`api/products.ts:250-275`) lists/sets/clears product images with
`products_list_images_scoped`, `products_set_image_scoped` and
`products_clear_image_scoped`. None had a handler or a base, so list warned and
resolved null (`asArray(null)` hid the warn as "no images") and set/clear warned
and resolved null — a save that never happened once the modal closed.
(DEV-MOCK-PRODUCT-IMAGE-NULL-01)

**Solution:** module-level slot state (`productId → slot → {hash, position}`) in
`ui/src/dev-mock/handlers/catalog.ts`; list returns slots ordered by position,
set validates slot 1..=5 and returns a deterministic 16-hex hash while keeping the
slot's original position on overwrite, clear removes the slot. Tests: presence
pins for all three plus a set → list → overwrite/clear round-trip (88/88 pass,
tsc and eslint clean).

**Remaining risks / follow-ups:** image state is module-level and resets on
reload; the upload path itself is not simulated (only the hash assignment).
Remaining unmocked families: sync settings, hardware, topology templates, shift.

## 2026-12-24 — the Restore tab could not list or request a restore in the browser preview

**Problem:** Settings → Data Management → Restore (`useRestore.ts:156-181`,
`DataManagementScreen.tsx:201` through `api/data.ts:440-459`) reads
`list_restore_candidates` and `restore_status`, and submits through
`restore_prepare`. The tablet-only backup door `create_backup_to` was unhandled
too. All four warned "Unhandled command" and resolved null — `useRestore` then
read `null.candidates` and used a null status, so the Restore tab could never
list a generation or show a pending request. (DEV-MOCK-RESTORE-NULL-01)

**Solution:** `restoreHandlers` in `ui/src/dev-mock/handlers/system.ts`: two
seeded candidates newest-first (`OlderButAcceptable`, `Acceptable`) carrying the
full `RestoreCandidate` field set and the bridge's verdict wire names;
`restore_status` reports the pending request or none; `restore_prepare`
validates the candidate exists, is restorable, and the typed confirm matches the
candidate's own store name (`Kasir Demo`), throwing `unknown restore candidate`
/ `does not match` / not-restorable, then records the request; `create_backup_to`
answers `{path: targetPath, size_bytes}`. Tests: DTO shape it.each for the two
reads, prepare → status pending round-trip, the refusal cases, tablet backup
shape (93/93).

**Remaining risks / follow-ups:** restore state is module-level; the candidate
list is fixed (generation 0/1) and only `/data/kasirmu.backup.db` has a store
name. Remaining unmocked families: sync settings, hardware, topology templates,
shift.

## 2026-12-24 — the preview promised a sale the checkout would refuse

The checkout runs the plugin's `validate_order` and refuses when it reports an
error. The preview ran no hook, so an order the checkout rejects — a
time-of-day rule, an age gate, a stock rule the plugin enforces — previewed with
a confident payable.

The refusal now lives in one `validate_plugin_order` both doors call, so the
message is identical in both. The preview still does not fire
`sale.before_complete`: that is an event with side effects, and firing it from a
read-only door would run it twice per sale.

### 2026-12-24 — a real non-Send future, and a matrix that keeps meeting other lanes' buffers

Round 137 fixed one real defect and cleared a pile of drift, then hit the wall that is worth naming
plainly: `scripts/check.sh` grades the WHOLE WORKING TREE, so any lane's uncommitted, unformatted or
half-typed file fails steps the other lanes depend on. Measured this round, three times in a row:
step 10 (fmt) on dirty `commands/tables.rs` then `pos_tests.rs` then `inventory_tests.rs`; step 11
(clippy) on dirty `pos_tests.rs` (`CartId` clones) and `pos/checkout.rs` (a `u8 as u8` cast); step
115 (typecheck) on dirty `dev-mock/handlers/crm.ts` and its test. Each was fixed only where the fix
was mechanical and the file was already complete enough to format; the moment a file referenced an
API that did not exist (`pending_discounts_snapshot` before `3403390d6` landed, a stale build that
one `touch` cleared) I stopped rather than guess at intent.

THE REAL FIX: `crates/kasirmu-bridge/src/inventory.rs` `update_inventory_location` held the store
`MutexGuard` across `ctx.lock_global().await` — the exact shape clippy's `await_holding_lock` names,
which also makes the returned future non-Send and the desktop `#[tauri::command]` wrapper uncompilable.
The quota read and the current-row read now happen in a short first pass, the lock is dropped, the
tier is awaited, and a fresh lock does the quota enforcement and the write. Committed `994fc3401`;
clippy clean, bridge lib 1664 passed.

DRIFT CLEARED (all committed): `docs(api)` documented `claim_table_lease_scoped` and
`release_table_lease_scoped` (tables section 9 -> 11) after the LAN lock commit registered them;
`docs(quickstart)` retargeted three `run-pre-push.py` citations to their symbols (158 -> 245,
184 -> 117) — the checker grades by the nearest backticked symbol, not by intent; `docs(mobile)`
pointed the guard-vocabulary mirror at the desktop `GUARD_MARKERS` const (`:532` -> `:540`); and the
write-transaction baseline renamed the two `locations.rs` doors the currency parse moved (365 -> 384,
444 -> 463), shape unchanged, multi-write population still 4 + 6.

State at the end of the round: steps 1-114 PASS in a full run; 115 is red on foreign WIP; 153, 156,
208 and 219-246 were each re-run green after their repairs. The acceptance cannot close while ~3
commits per 5 minutes land with dirty buffers — the churn is the blocker, not a defect.

## 2026-12-24 — the sales screen's own preview had both gaps

The two earlier preview fixes covered the stored-cart door. The one the sales
screen calls before a cart exists (`preview_promoted_total_from_lines_scoped`,
wired at ui/src/api/sales.ts:372) builds an in-memory cart and skipped the plugin
the same way: an 800 basket with a 10% plugin discount previewed at 800, and a
1000 basket the plugin's own limit refuses previewed happily.

Both doors now call one `apply_plugin_gates_to_cart`. The plugin percent replaces
the caller's discount_percent, matching cart.set_discount on the persisted cart.

### 2026-12-24 — misattribution: one foreign test rode into a lint commit (kept, not reverted)

`08c4d5aeb chore(lint): drop the copy clone on the cart id in the pos tests` was meant to be one
line of my edit in `crates/kasirmu-bridge/src/pos_tests.rs`. It is `1 file changed, 69 insertions(+),
1 deletion(-)`, because the file's owner was mid-write: a `git status --porcelain -- <path>` issued
between their save and their commit returned empty, and the pathspec commit then took the working
tree copy — which included their new
`lines_preview_charges_the_plugin_discount_and_honours_validation` (the from-lines twin of
PREVIEW-SKIPS-PLUGIN-DISCOUNT-01, with a Lua `validate_order` house-limit plugin).

The test is not damaged: it passes (`1 passed, 1669 filtered`). It is not reverted: `--amend` and
`git revert` both rewrite an object the other lane may already be building on, and the shared-index
rule forbids the first outright. Their work is preserved in that commit; this record is the
attribution correction. The guard for next time is cheap and I should have used it: after every
pathspec commit, read the `insertions(+)/deletions(-)` line — a diff far larger than my own edit is
someone else's buffer, and the fix is to stop, not to explain it afterwards.

## 2026-12-24 — two checkout doors, one plugin

The register has two checkout doors: the main one, and the retry taken after a
cashier resolves a stock shortfall. Only the main one ran the plugin — its
validation hook, the sale.before_complete event, and the discount percent.

So the same basket priced two ways depending on which door the UI picked, and a
plugin's refusal could be bypassed by taking the other door. The retry now runs
the same three steps in the same order, and its two tests pin both the price and
the refusal.

### 2026-12-24 — the gate matrix is GREEN, and the price of it was six foreign buffers

`bash scripts/check.sh` on a quiet-enough tree: **exit 0**, steps 1..246 all PASS, 0 FAIL
(10:38–10:59, HEAD `70f028208`-era). That is the freeze-window acceptance for the local matrix;
E2E was separately green at 612 passed earlier the same day.

Getting here cost six repairs, and only one of them was a defect in my area:

* `scripts/ipc-parity-allowlist.json` twice — the dev-mock lane's new handlers made 1 then 10
  `dev_mock` entries stale ("the mock can now answer it"). Removed those rows, parity OK both times
  (`65a8a61ec`, `40ef672fb`).
* `docs/operations/runbook.md` — the CLI backup split moved `run_restore` to `:258` and its CLI-4
  comment to `:241-247`; both citations retargeted, `check-cite-lines` 0 DRIFTED (`575391589`).
* `crates/kasirmu-cli/src/commands_tests.rs` — a lane COMMITTED an over-long CSV assert that was
  fmt-red at HEAD; reflowed the single file (not `cargo fmt --all`, which would rewrite other
  lanes' dirty files) (`e4ceed907`).
* `crates/kasirmu-bridge/src/pos_tests.rs` — one more `started.cart_id.clone()` after the same
  lane's next save, removed.
* `ui/…/crm.ts` and `pos_tests.rs` buffered saves forced two waits of ~5 min each before a run
  could even start.

The lesson this round makes unavoidable: **the matrix is a property of the TREE, not of a
commit.** A green run proves "this tree at this moment", and every lane saving mid-run can redden
it after the fact. The acceptance record above should therefore be read with its window, and the
CI job is the only thing that can hold a commit to it.

## 2026-12-24 — round 45: the GUI import kept wiping customer balances

`CLI-KASIRPKG-FRESH-CUSTOMER-BALANCE-01` (bridge twin). Round 33 fixed the
CLI's `.kasirpkg` customer INSERT to carry the package's `loyalty_points` /
`total_spent_minor` / `currency` and left a journal follow-up naming the
bridge as the remaining hardcoded `0, 0, 'USD'`. The bridge
(`crates/kasirmu-bridge/src/data.rs`) still wrote those defaults in its
INSERT arm, so a fresh import through the desktop GUI zeroed every customer's
balance and relabelled an IDR balance USD, while the same package restored via
`kasir import` kept it. The INSERT now binds the package fields (empty currency
falls back to USD, matching the CLI); the UPDATE arm is unchanged and still
leaves a live customer's balance alone. Pin
`import_data_fresh_customer_carries_the_package_balance`; bridge `data::` tests
76 passed; clippy `-p kasirmu-bridge --lib` clean.

### 2026-12-24 — the census residual explained, and the last 10 citations that cannot be graded

Round 140 closed the one name the IPC census kept reporting without a record: `get_over_quota_report`.
It is not a dead door and it is not owed a dev-mock handler — it is the AMBIENT half of a deliberately
divergent pair, and the mobile module doc (`apps/mobile-tauri/src/commands/subscription.rs`, grounds
1-2) names its retirement as an OWNER decision: the shell locks `state.db` and calls
`load_over_quota_report(&db)` while the `_scoped` twin calls async `compute_over_quota_report(ctx)`,
so neither may delegate. The only shipped caller uses the scoped twin (`ui/src/api/subscription.ts:288`).
The reason is now in `_desktop_comment` and `_tablet_comment` of `scripts/ipc-parity-allowlist.json`
(a non-`_scoped` name cannot live in `scoped_orphans`; self-test case 10 refuses it). Contrast
`set_default_currency`, retired in round 129 — that one had no divergent twin, so no owner was needed.

Citation corpus: 519 graded, 519 OK, 0 DRIFTED, 10 ungraded. The 10 are now ALL structural, and this
round verified them by hand: four cite `scripts/check.sh` wiring lines (`check-replay-fork` companion
test at :861 with self-test at :866; `verify-shell-syntax --self-test` at :1259), one cites
`verify-scoped-authorization.sh:135` (Authorization's 150 floor), three cite `.github/workflows/release.yml:24`
(the in-app browser preview gate). A shell call site has no `fn` for the checker to resolve — the
grader greps `\b<symbol>\b` in the target file, so a citation pointing at a call line either drifts
forever or gets fake-anchored to a function's first line (which would be a different claim). Marking
them `dead-ref: ok:` would be a lie too: they are LIVE, just ungradable. The honest answer is the
number 10 and this note.

## 2026-12-24 — round 46: refusals spoke a different status language

`CLI-SALE-TRANSITION-SPELLING-02`. After round 12 made every read lane print
the stored status word (`pending` / `active` / `completed` / `voided`), the
error paths still formatted `SaleStatus` with `{:?}`. Probed:
`sale update-status <completed-sale> pending` → `Error: Validation error:
cannot transition from Completed to Pending`, and `void_sale` on a completed
sale → `only active sales can be voided (current: Completed)`. Both leaked the
Debug spelling the list no longer prints. Fixed the four producers to
`as_stored_str()` — SQLite `update_sale_status`, SQLite `void_sale`, PG
`update_sale_status`, and the PG CAS-loser re-read — and pinned them: core
`invalid_transition_message_uses_the_stored_status_spelling` asserting
`from pending to completed` with no Debug spelling, the lifecycle test now
also asserting `(current: completed)`, and the PG integration assertion
checking the same wording. `foundation`'s `InvalidTransition` Display keeps
its PascalCase contract because `foundation/src/enums_tests.rs` pins it.
CLI lib 271 passed; core lifecycle tests 17 passed; API 422 test passed.

## 2026-12-24 — the desktop shell gated a write with a read the bridge marks ungated

The twin audit of the desktop IPC layer (74 files, 510 `pub async fn`) found one structural
fact that shaped everything: no command in `apps/desktop-tauri/src/commands/` opens a
transaction or issues SQL — 487 of 510 delegate to `kasirmu_bridge`. So desktop drift cannot
corrupt a row from the shell. It appears where a door replaced a PERMISSION GATE with an
ungated read, and that is exactly what both tab-lease doors did:
`list_tables_scoped` is marked `ungated-ok` in the bridge, which makes it the wrong thing to
call as a gate. The marker exists to say "this read needs no permission"; using it as proof
that a WRITE is allowed inverts its meaning without changing a character.

The tablet's twins had the gate all along (`TABLES_EDIT`), which is how the asymmetry was
findable: when one shell has a permission constant on the same door and the other has none,
the one with none is the suspect — no judgment call needed.

Operational note that cost two follow-up fixes: a guard call is COUNTED by
`apps/desktop-tauri/tests/gate_audit.rs`, and adding one while leaving the pin stale turns the
census red for every module except the one you touched. Re-pinning the row you changed exposes
the rows other lanes left stale (desktop `pos` 18 → 21, tablet `tables` 6 → 8), which is the
pin doing its job — bump them in the same deliberate pass, with the reason in a comment.

## Round 180 — a blank secret is not a weak one

The local API's secret handling looked thorough: 32 `OsRng` bytes, encrypted at rest,
rotation that restarts the server and kills every old token, and no log line that names a
secret. What the audit found is that one argument can undo both halves of that design.
`start_with_audit` passed the secret into `AppState.admin_key` unchecked, and with `""`
the admin check compares against an EMPTY key — so an empty `X-Admin-Key` authorises —
while `signing_secret` filters the empty string out and signs with the public development
constant, making every minted token forgeable. Neither failure is loud.

No caller in the tree passes an empty secret; the desktop generates real bytes. That is
exactly why the guard is worth writing: the defect is reachable only by an embedder that
has not been written yet, and it fails in the direction that cannot be noticed. Fixed by
refusing the start before the listener binds, with a pin that asserts the reason names it.

The same audit's more serious findings are structural and stay open: three mutating
routes on the shared `kasirmu_api` router carry no permission at all, and the local API's
minted tokens carry none to check. Registered with file:line, awaiting a ruling on the
legacy-token policy (`permissions: None` means full for reads today).

## Round 181 — a void that voids nothing

The shared HTTP router carries a status route, and its name reads like a void: PATCH
`/api/v1/sales/{id}/status` with `{"status": "voided"}`. It writes one column. The in-app
void — the one every cashier actually uses — restores the stock the sale deducted,
reverses the loyalty it awarded, and records who voided it and why, all inside one
transaction. The two are not the same operation, and nothing said so.

The repair refuses the transition rather than half-applying it: a route that can flip a
sale to `voided` without the reversals is worse than a route that cannot void at all,
because the second failure is loud and the first is a shop that refunded cash and kept
the stock deducted. `active` and `completed` stay allowed — they are markers.

This is the second finding from the same route in two rounds (the first was the missing
`SALES_VOID` gate). Worth stating plainly: the HTTP surface was written before the
bridge, and it has been drifting from it ever since. Each round now adds one pin that
makes the drift visible; a proper fix is one reconciliation pass, and that needs a
ruling on the legacy-token policy first.

## 2026-12-24 — round 47: `kasir restore` now brings the candidate forward

`CLI-RESTORE-OLDER-CANDIDATE-NOT-MIGRATED-01`. `validate_candidate` accepts a
pre-chain snapshot as `OlderButAcceptable` with "brought forward by
migrations", and the desktop boot path honours that promise by running
`migrations::run` after `consume_pending_restore` (app_setup.rs → state.rs).
The CLI restore lane only swapped the file, so
`kasir --db s.db restore --input s.pre-migration.bak` exited 0 and the next
`sale list` failed with `no such table: sales`; the runbook's operator
recovery step (`restore --input "$DB.pre-migration.bak"`) ended unusable until
a separate `kasir migrate`. `run_restore` now reopens the restored file, runs
`migrations::run`, and reports `applied N migration(s)`. Pin
`restore_migrates_an_unmigrated_candidate_forward`; CLI `--lib` 272 passed;
clippy clean; binary probe restored a marker-only .bak (84 migrations applied)
and `sale list` answered `No sales found.` rc 0.

## Round 182 — the fallback that was right by coincidence

`default_snapshot_version()` existed for one purpose: an old server that predates the
version field. It returned `SNAPSHOT_SCHEMA_VERSION` — the version THIS binary
implements. Both are 1, so the function was correct, the comment was true, and no test
noticed. The first bump turns it into a lie: an unversioned payload would be labelled as
the new schema and imported through code paths whose new fields default silently, which
is precisely what the newer-peer refusal on the next line is there to stop.

The fix is a constant with a name that says what it means. The pin is worth more than
usual because it discriminates only in the future: with 1/1 it passes against the old
code, so the mutation proof deliberately bumps the constant to 2 and shows
`left: 2, right: 1`. A test that cannot fail today but must fail on the day someone
touches the constant is exactly what a latent defect needs.

Also measured this round: the scoped-token half of the API write finding is already
closed — `read_gate_middleware`'s not-in-map arm answers 403 for any non-GET, so only
legacy `permissions: None` tokens can still write without a permission. That is the
ruling, and the register now says so instead of implying a larger hole.

### 2026-12-24 — round 141: every step green, no single run green, and a second sweep

Three runs cover the 246 steps because the tree would not hold still:
`1-152` PASS then 153 red; `154-218` PASS then 219 red; `220-246` PASS (exit 0). Each red was real
and each is now fixed:

* step 153 `comment-citations` — `platform/sync/src/daemon_tests.rs:1858` cited the migration arms at
  `transport.rs:355/:428/:512`; after the transport split the arms are `:455` (push), `:525` (pull),
  `:609` (snapshot) and `parse_server_migrated` is `:660-:675` (`…`).
* step 219 `cite-lines` — `docs/operations/agent-gates.md:2966` cited
  `audit-open-findings.md:537`, a register entry that moved to `:680`. The register only grows, so
  that coordinate can never stay graded; it now carries `dead-ref: ok:` with the reason, which is
  what the flag is for.
* earlier in the round: step 108 core-size (+4 production lines from `baa71c920`, a TEST-side fix that
  touched `db/sales_crud.rs` +6 and `db/sales_lifecycle.rs` +4) — FOURTH raise today, recorded in the
  baseline as a signal rather than a fact; step 153's predecessor (`lib_tests.rs:1020` citing
  `kasirmu-local-api/src/lib.rs:488`, now `:515`); and eight more `dev_mock` rows pruned after the
  dev-mock lane answered `restore_prepare`/`restore_status`/the product-image trio.

SECOND SWEEP INCIDENT (same shape as the first, so it is a pattern, not bad luck): the one-line fix
in `crates/kasirmu-api/src/lib_tests.rs` became `6d437fdb6` with `1 file changed, 46 insertions(+),
1 deletion(-)` — the lane's new `a_status_flip_to_voided_is_refused_with_the_audited_path_named`
rode along. A `git status --porcelain -- <path>` that returns empty is not proof the file is at HEAD:
it was issued while the editor had the file saved-but-dirty in a way the index had not yet seen.
The guard that works is the diff size, and I applied it on the NEXT three commits (2 lines, 3 lines,
2 lines — all correct) but not on the one that mattered.

## Round 183 — the applier that trusted the page

The pull is scoped to one tenant. The applier never checked. That gap matters because the
applier's write path resolves products by bare SKU and stamps the LOCAL tenant, so a row
claiming another tenant would not be rejected as foreign — it would be applied as if it
were ours, moving stock in this terminal's catalog.

The fix threads the requested tenant to the applier and quarantines a mismatched row
before it can reach the write path, naming the mismatch; the anchor still advances, so a
page cannot stall behind a row that can never apply. Two pins, one for each direction:
a foreign delta leaves stock untouched and is dead-lettered, and an unpaired install
(no tenant requested) keeps today's behaviour exactly.

The mutation is the clearest proof this family produces: with the guard disabled, stock
moves 50 → 60 and the test says `left: 60, right: 50`. That is another tenant's delta
landing in this catalog.

Honest scope: the PG lane is fixed. The HTTP lane applies at `daemon_tick.rs:1022` with
no tenant in scope, because it derives the tenant from the licence response in the same
tick — threading it is a separate change, and the register says so rather than implying
the whole surface is closed.

## Round 184 — same guard, second lane

Round 183 fixed the PG pull lane's tenant gate and said plainly that the HTTP lane was
still open. This round closed it, and the shape of the fix is a small lesson in itself:
the PG lane had the tenant in a tuple, the HTTP lane had it in a setting the licence
ride-along writes. Reading that setting inside the same blocking closure that applies the
page is what makes the guard possible without touching the tick's phase structure.

Two deliberate choices:

- A settings READ FAILURE yields `None` (no filter), not a refusal. Refusing valid pages
  because a setting could not be read would stop the till syncing; the guard is defence in
  depth, not the primary scoping (the server already scopes the pull).
- The item is quarantined on the FIRST attempt with the mismatch named, because retrying
  cannot change what a row claims — and the anchor still advances, so one foreign row
  cannot stall the queue.

Mutation: guard disabled, a `tenant-b` delta moves `tenant-a`'s stock 50 → 60 and the pin
says `left: 60, right: 50`.

What remains is not a guard but a question: the local tenant is still derived from
`license.tenant_id` → first pending item → `"default"`. Both lanes now refuse rows that
DISAGREE with that value; the value itself is only as trustworthy as the install's licence
row.

## Round 185 — the obvious fix, refused by a test that was already right

The sync audit left three findings. One of them looked trivially fixable: a CRDT merge
mints a fresh uuid, so the same pair resolved twice becomes two identities. Making the id
a hash of the two origins seemed obvious — and an existing proptest refused it, quoting
its own reason back at me: *if these ever match, the merge became idempotent and callers
deduping on the winner id would silently drop a delta*.

That pin was written by someone who had already walked into the trap. The fresh id is the
contract; the gap is on the receiving side, which has no mutation-id ledger for relative
deltas. I reverted the change, including the manifest line, and recorded the refutation in
the finding so the next person does not spend the same hour on it. A test that stops an
"obvious" fix is worth more than one that confirms a suspected bug.

The second half of the round closed the tenant chain: the HTTP lane read only the licence
cache, so an install without a licence row compared against nothing. It now falls back to
the tenant its own queue was stamped with — the same chain the PG lane uses — extracted
into a testable helper so the fallback is pinned rather than assumed.

## Round 186 — a lock nobody can release

The LAN channel lets a terminal claim a table with a lease. The lease's duration came from
the message, unchecked. `u64::MAX` there does not mean "a long time" — it means
`now.saturating_add(MAX)` is `MAX`, `prune_expired` never removes the row, and every other
terminal is refused on that table until the database is replaced. The phantom lock is
re-broadcast and shows up in discovery, so the whole shop believes it.

The clamp is ten minutes, not a token ceiling: a real lease is heartbeat-renewed every few
minutes, so a peer asking for longer is describing a lock it cannot keep alive, and the
table must stay reclaimable. Mutation with the clamp removed: `left:
18446744073709551615, right: 1600000` — the saturated expiry, exactly the permanent lock.

The audit's other findings are registered rather than fixed, and they are the serious kind:
no peer identity at all (any prefix line from anyone is applied), deltas applied to every
open store with a wire-supplied tenant, an unbounded `read_line` before authentication,
forgeable timestamp freshness, and a Noise static key derived from the shared PSK so the
handshake proves "knows the passphrase", not "is the POS". Those need design, not a guard,
and the register says so with file:line for each.

## 187 — the plain transport now bounds a line the way the Noise path does

`LAN-LINE-UNBOUNDED-01` was the cheapest of the nine LAN findings to close and the one
with the widest reach: `BufReader::read_line` grows a `String` until it meets a newline,
and the plain path used it both for the pre-auth legacy hello (inside a 5 s timeout that
bounds *time*, not *bytes*) and for every message afterwards. Any host on the LAN could
make the POS process allocate without limit — before it had authenticated anything.

`noise::read_bounded_line` replaces both sites. It walks `fill_buf`/`consume` so the cap
is enforced while reading rather than after, returns `InvalidData` past `PLAIN_MAX_LINE`
(65535 — deliberately the same number as `NOISE_MAX_FRAME`, so an operator only has to
remember one bound), and keeps the old return contract (`Ok(None)` on clean EOF, trailing
newline preserved), which is why the two call sites stayed small. The legacy hello needed
a small reshape: its selector byte *was* the `{` it seeded the buffer with, so the read
now returns the remainder and the caller re-prefixes it.

The pin uses a real socket pair and a writer that never sends a newline; the mutation
(`if false && bytes.len() + used > PLAIN_MAX_LINE`) makes the function return the 64 KiB
line and the assertion fails with the line itself in the message — loud enough that a
future reader cannot mistake the guard for decoration.

Left OPEN deliberately: the same audit reported `LAN-PEER-NOT-AUTHENTICATED-01`, which is
the reason this cap matters at all (a rogue peer is authenticated by nothing but the PSK).
Capping the line makes the DoS cheap to stop; it does not make the peer trustworthy.

### 2026-12-24 — the stale mock row now has a command, not a chore

`python3 scripts/verify/verify-ipc-parity.py --prune-dev-mock` (`11d559f2d`) removes exactly the
`dev_mock` rows that run measured as answerable, keeps every other section and every remaining
reason, and refuses (exit 2) if the allowlist changed during its own sweep. It is the subtractive
twin of `--write-dev-mock-gaps`, whose help text used to say the shrinking half was "a manual edit".

Why it was worth a flag: the row goes stale the moment a handler lands, so the failure belongs to
the lane that added the handler and lands on everyone ELSE's matrix run — three times today
(`gateway_status`; then ten gateway/local-API rows; then eight restore/product-image rows), each
time fixed by hand in a commit that had to explain someone else's change.

Proof it works rather than just exists: a synthetic `gateway_status` row appended to the live file
was removed by one command (`dev_mock pruned: 5 -> 4 entries (-1)`), the four real gap rows kept
their reasons, and the file returned to its committed bytes. `--self-test` OK, the shell ladder OK,
and `CHECK_FROM=21 bash scripts/check.sh` → exit 0, 226 steps, 0 failures.

Still owed, and recorded as such: the self-test has no case for the new flag. The sabotage above is
the evidence today; a temp-dir case modelled on the byte-preservation case would make it permanent.

## 188 — a table's freshness could be parked in the year 9999

`LAN-TABLE-FRESHNESS-FORGEABLE-01` asked a question the schema could not answer: the
floor-plan table keeps `updated_at` as a millisecond RFC3339 string and decides freshness
by string comparison, and the LAN path passed a peer's `occurred_at` into that column
untouched. A peer with a wrong clock — or a hostile one — could therefore write
`9999-01-01T00:00:00.000Z` and from then on every local and remote transition lost the
`occurred_at > local.updated_at` comparison for that table on every terminal. The floor
plan froze, permanently, one table at a time.

The fix is a clamp, not a rejection: a stamp more than five minutes ahead of this
device's clock is replaced with "now" before the comparison and the write, while every
legitimate stamp is still stored verbatim (the existing `applied.updated_at ==
occurred_at` pin kept that honest, and it was a useful constraint — clamping everything
would have silently rewritten good data). An unparseable stamp keeps the legacy path,
because inventing a value for it would be worse than the string comparison this table
already relies on.

The pin walks the failure end to end: the forged transition still applies, the stored
`updated_at` is not a century ahead, and a normal transition one second later still wins.
Mutation `if false && remote > horizon` reproduces `got 9999-01-01T00:00:00.000Z`.

## 189 — the accept loop had no ceiling

`LAN-ACCEPT-LOOP-UNBOUNDED-01`: `listener.accept()` spawned a task per connection with
no semaphore, so any host on the LAN could open sockets and never send a hello, growing
this process's task table and memory until it died. The same audit's line cap (round 187)
bounds how much ONE peer can make us allocate; this bounds how many peers there can be.

`PeerSlots` wraps a semaphore of `MAX_CONCURRENT_PEERS` (64) and hands out an owned
permit taken at accept. The permit lives inside the spawned task, so a peer that
disconnects, panics or is dropped by the server releases its slot with the task — there
is no path that leaks capacity. A peer arriving over the cap is refused with a warning
naming the limit rather than silently dropped.

The pin exercises the accounting primitive directly (two holds, third refused, release
reuses). That is deliberately the part with the arithmetic in it; the wiring is one
`let Some(slot) = ... else { continue }` at the accept site and reads as what it does.

## 2026-12-24 — round 48: import into a migrated-only store died mid-transaction

`CLI-IMPORT-MIGRATED-ONLY-ROLES-MISSING-01`. `require_migrated_store` checks
only the `settings` table; a store created by `kasir migrate` alone has the
schema and an EMPTY `roles` table. Importing a package with users then
aborted inside the transaction with `resolve_import_role`: "the import
package assigns role 'role-owner' ... the built-in fallback role
'role-custom' is also missing" — no remedy named, and the CLI README's
advice to run `kasir migrate --db <path>` led straight into it. Added
`require_import_roles_resolvable`, which resolves every package user role
before the transaction opens and refuses naming `kasir init-db --db <path>`
(seeds the presets) or opening the store once in the app; the unmigrated
message now also points at `init-db` rather than `migrate`. Pin
`kasirpkg_import_refuses_a_migrated_store_with_no_seeded_roles`; CLI `--lib`
273 passed; clippy clean; binary probe migrate-only refused before writes,
init-db target imported 112 records.

## 190 — every store received every store's deltas

`LAN-DELTA-APPLIED-TO-EVERY-STORE-01`: the desktop's CRDT arm looped
`open_store_ids()` and called `apply_crdt_delta_batch` on each, with the batch's
`tenant_id` taken from the wire. On a one-store install that is invisible. On a
multi-store one, store A's mutations landed in B and the attacker-chosen tenant they
carried then sat in B's outbox, bound for the cloud — the LAN wire was writing identity
into a store that never asked for it.

The guard is a pure comparison (`delta_belongs_to_store`) rather than an in-closure
check, because the interesting part is the three "unknown" cases: no tenant on the store,
no tenant on the batch, and an empty string. All three must keep applying — refusing
would silently stop replication for every install whose stores predate tenant stamping,
which is a worse failure than the one being fixed. Only two known, different tenants
skip.

The pin covers those five combinations; the mutation (`true` unconditionally) fails on
the mismatched pair. Mobile keeps the identical gap at
`apps/mobile-tauri/src/setup_lan.rs:200` — recorded OPEN in the register.

## 191 — a lagging peer kept its connection and lost its events

`LAN-BROADCAST-LAG-DROPS-EVENTS-01` is the quietest of the LAN findings: when a peer's
broadcast receiver fell behind, the arm logged the skip count and kept streaming. The
peer then held a live-looking connection while being arbitrarily out of date — KDS
tickets and table transitions included. The ring buffer has already overwritten what it
missed, so there is nothing to replay; the only honest recovery is a reconnect, and this
crate already re-snapshots on reconnect (queue + tables).

Two changes, because the audit's sentence named one hazard and the code had two:
`Lagged` now warns and returns, closing the peer so it reconnects; and each event write
has an 8-second deadline, because a peer that stops reading made `write_all` block
forever, which both pinned its task and starved the receiver behind it into lagging.

The pin builds the worst case from the outside: a bare TCP client that never reads while
a publisher saturates the channel. On the pre-fix tree the socket stays open for the
whole budget; now it sees EOF, and three consecutive full-crate runs stay green (the
first version filled the channel before the peer task was scheduled and passed in 30 ms —
an exact reproduction of `Lagged`, but too timing-dependent to keep as the only shape,
so the publisher now keeps refilling under load).

### 2026-12-24 — round 143: a flake that was a defect, and the prune flag's permanent pin

Two things, one of which was hiding behind a retry.

THE FLAKE (`563f15e09`). Step 62 reported `2 test(s) failed and were then rescued by a retry`:
`tables::tests::apply_remote_table_status_does_not_let_a_future_stamp_freeze_the_table`. Panic:
`applied.is_some()` at :602. The mechanism: `bounded_remote_timestamp` clamps a >300s-ahead wire
stamp to `now` at MILLISECOND precision, `create_table` had stored `now` at the same precision, and
when the two landed in the same millisecond `occurred_at <= updated_at` answered `None` — dropping a
transition that is itself legitimate. The clamp exists to stop a peer parking freshness in the far
future; discarding the peer's change was never the intent. The clamp now takes the stored stamp as a
floor and returns `max(clamp, floor + 1ms)`. Two pins, both sabotage-proven (a disabled floor rule
reddens them with `got 2026-12-24T05:52:36.912Z vs floor 2026-12-24T07:52:36.911Z`):
`a_clamped_remote_stamp_stays_strictly_ahead_of_the_stored_one` (floor forced two hours ahead, so it
cannot pass by clock luck) and `a_future_stamp_applies_every_time_even_within_one_millisecond`
(eight sequential applies). Register: `TABLE-FUTURE-STAMP-CLAMP-TIES-STORED-MILLISECOND-01`.

THE OWED PIN, PAID. The `--prune-dev-mock` flag from round 142 now has self-test case 9d (four
assertions: the measured row goes, the surviving reason keeps its em dash, no shape findings, and
pruning a name the section does not hold is a byte-for-byte no-op). Sabotaging `_entry_name` to
match nothing reddens the first two and leaves the no-op pair green — which is correct, not a gap:
a writer that removes nothing is indistinguishable from one that is asked to remove nothing.

VERIFICATION: `CHECK_FROM=108 bash scripts/check.sh` → exit 0, 139 steps, 0 failures;
`cargo nextest run --workspace --all-features` → 11489 passed / 0 failed / 7 skipped, and
`verify-pg-tests-ran.py --nextest-junit` → PASS with no flaked test this run. The ratchet took a
FIFTH raise (+18, `42895`) and this one is mine, not another lane's — the helper and its two doc
paragraphs are the growth; extraction refuses for the structural reason already recorded.

## 192–193 — the cap that missed one read, and three mediums left standing

Round 192 spent its budget on triage rather than a fix: the write-transaction gate's ten
"multi-write doors" turned out to be four `_in_tx` helpers covered by their callers, two
documented webhook rulings, and two idempotent lazy migrations — so the entry records the
verdict per door instead of pretending a repair was owed.

Round 193 came from a read-only LAN audit that excluded authentication and found six logic
defects anyway. Three were cheap and in the same family as rounds 187–191, and all three
were real:

- The phase-1 discovery read still used unbounded `read_line`. My own round-187 comment
  claimed the cap covered "every plain session"; it covered every session *after* phase 1,
  and the one read before it was the hole. Fixed with the same helper, and a failed read
  now drops the peer instead of continuing with unknown framing.
- The heartbeat write had no deadline, so a peer that stopped reading pinned its task on an
  idle link even though event writes had been bounded. Same constant, same action.
- The no-uplink loop only warned on lag while the uplink loop closed — asymmetry in the
  same function; both close now.

The pin for the first is a 200 KiB no-newline line and a 3-second EOF budget; reverting to
`read_line` fails it. The other two travel on the same path and are recorded as fixed
without a separate pin, with the reason the harness cannot reach them stated.

The audit's three mediums are registered, not fixed: a subscription merge that can widen
scope and strand a device queue, a first-line uplink event that is discarded, and
broadcasts that vanish when no peer is connected. Each needs a design decision about what
a peer's identity means on reconnect — the same question `LAN-PEER-NOT-AUTHENTICATED-01`
has been waiting on.

## 194 — a peer's first mutation was read and thrown away

`LAN-FIRST-UPLINK-LINE-DISCARDED-01` is a data-loss bug with a boring shape: phase 1 reads
exactly one line to look for a discovery request, and everything that is not a discover is
dropped. Uplink dispatch lives in phase 3. So a peer whose first line was a CRDT delta (the
natural order for a terminal that starts pushing before it asks for a snapshot) had that
delta consumed by a reader that decided it was not a discovery request and forgot it.

The fix routes the line to the same handler phase 3 uses, behind one shared predicate
(`is_uplink_line`) that phase 3 now calls too — previously the three tag prefixes were
spelled inline in the loop, which is how the two call sites could drift. Both arms (plain
and noise) dispatch.

The pin is a bare client whose first line is a `crdt.` event; mutation `&& false &&` makes
it fail with the message that names the bug exactly. The noise arm's copy of the dispatch
has no pin, and the register says so rather than implying cover the harness does not have.

## 195 — a "refinement" that could widen

The subscription doc comment calls the `discover` line a refinement of the hello. Phase 1
implemented it as a replacement. So a peer that said "I render the grill" in its hello and
then sent a discover with no station list — the same wire spelling a fresh Expo peer uses
for "everything" — was widened to every station. And because `device_id` was replaced the
same way, a peer that omitted it in the discover lost its replay identity and had its
offline queue re-keyed by address.

The merge now respects the word: add an id, narrow stations, never widen an explicit scope,
never erase an identity that was not restated. Four tests pin the rule directly on the pure
function; none of them goes through the socket, because the hello-scoped peer only exists
behind a full noise handshake. That gap is written down instead of papered over — the
register entry says "unit tests, no integration pin" rather than implying the wiring runs
under test.

### 2026-12-24 — round 144: the neighbour of the clamp bug, and a comment that described the opposite

Round 143's residual said "the same shape may exist wherever a `now`-derived value is compared with a
stored `now`". Sweeping it closed ONE defect and found a worse neighbour in the same file.

THE SWEEP. Every `to_rfc3339_opts(SecondsFormat::Millis, true)` was re-read: the bridge's twelve sites
only stamp local writes; the snapshot appliers copy a server stamp verbatim (a tie there is the
documented "first stamp wins", not a drop); `apply_remote_kds_recall` carries no timestamp. The clamp
was the only place. Register residual closed with that evidence.

THE NEIGHBOUR (`3a4f64b40`). `apply_discovered_tables_on` substituted `now` for an empty `updated_at`
and then compared it with the local stamp — so an UNSTAMPED LAN peer snapshot beat every local edit.
Measured: local row at T, peer snapshot with `updated_at: ""` → `applied=1`, name replaced,
`updated_at` rewritten to now. The test file's own doc comment said the opposite ("cannot beat a
stamped local row"), which is why nobody had checked: the prose described the intent and the code did
the reverse. The guard is now a `stamped` flag — create what is absent, never overwrite what exists.

THE PIN THAT WAS VACUOUS FIRST. My first version compared the peer name against the local name with
no aging, and the sabotage stayed GREEN: `now` tied the local millisecond and the guard-less code took
the `<=` branch anyway. Aging the local row by 60 s makes the tie impossible; the sabotage then
reddens at `tables_tests.rs:788`. This is the second time today a test passed for a reason other than
the fix, and both were caught only by reverting the fix.

VERIFICATION: tables slice 50 passed; full core lib 4002 passed / 1 ignored; comment-citations 0
findings; cite-lines no graded drift (10 structural ungraded, unchanged); clippy + fmt clean; ratchet
sixth raise to 42896 (+1, mine).

## 196 — the receipt was a command channel

The print audit ended on the simplest possible shape: every path that writes a human-facing
string called `extend_from_slice(s.as_bytes())`, and every ESC/POS command in the crate is
also bytes in that same buffer. A catalogue product name is caller data. A name containing
`GS V 0` cuts the paper; `ESC p 0 25 50` opens the drawer; a newline breaks the columns.

The fix filters control characters at the single place printable text enters the buffer, so
formatting cannot be affected (commands keep their own `extend_from_slice` calls). The pin
counts `GS V` pairs: exactly one, the receipt's own cut. Mutation (`if true`) makes it two
and the failure names the extra command.

Six more HAL findings from the same audit are recorded in the register with their file:line
and impact, deliberately unfixed in this round — the USB short-write and the TCP
partial-retry-duplicates are the next two in value.

### 2026-12-24 — round 145: main was clippy-red, and nobody's local gate says so

THE PROBE. `cargo check -p kasirmu-app --all-targets` was clean (the desktop shell builds), which is the
one thing no test covers — the nextest run excludes `kasirmu-app`. So I graded it the way CI does and
`kasirmu-lan` answered with THREE lints: an unused `AsyncBufReadExt` import (`lib.rs:142`), a
`handle_peer` that had grown a tenth argument (`peer.rs:144`), and an undocumented
`CrdtDeltaBroadcast` (`crdt_sync.rs:40`). All three were committed state — the crate was clean in
`git status`.

WHY IT MATTERS. `dev-ci.yml#cargo-clippy` runs `--workspace --all-targets -- -D warnings`, so main's
clippy job was failing. Nothing local would have said so: `.githooks/pre-push` runs
`cargo check --workspace` and a diff-scoped rustfmt, and neither lints. The lane that added the tenth
parameter needed one `-- -D warnings` run of its own crate.

THE FIX (`ae436f591`). Dropped the import; documented the struct; allowed `too_many_arguments` on
`handle_peer` with the reason in its doc comment rather than a bare `#[allow]` — ten parameters, and
every one of them is a value the accept loop already holds, so a struct would relocate the same data
behind a name nobody reuses. The bridge crate already carries that allow in five places.

VERIFIED: `-p kasirmu-lan -- -D warnings` clean; then the CI-shaped run
`cargo clippy --workspace --all-targets -- -D warnings` → exit 0 with ZERO errors (that run is the
evidence the gate is green now); `cargo test -p kasirmu-lan` → 2 passed; fmt clean; comment-citations 0
findings; cite-lines no graded drift.

## 197 — the same file guarded the refund and not the charge

The QRIS driver refused a non-IDR refund with a named error, and then sent a non-IDR charge
as bare minor units with the response relabelled IDR. USD 50 became a 5,000-rupiah QR. The
guard now runs before the body is built, and the pin points the driver at an unreachable
endpoint so the error VARIANT is the evidence: `Unsupported` means the guard ran, `Network`
means it did not. Mutation turns the second into the first.

Six more payment findings are in the register. The two I would take next are the retry that
replays capture (`resilience.rs:583`) and Square's PENDING-refund-as-success (`square.rs:463`).

## 198 — `unwrap_or` treated Stripe's zero as "field absent"

Two states collapsed: field absent, and field present and zero. On a manual-capture intent
Stripe sends zero until capture, so the authorize path reported an authorization of nothing,
and any receipt printed before capture said the customer owed zero. `Option::filter` restores
the distinction: zero falls back to the authorized amount, non-zero is the captured total.

The mutation that matters is against the ORIGINAL expression, not against my fallback — my
first attempt neutralised the new code and proved nothing, because the fallback path equals
the old behaviour when the field is absent. Reverting to `unwrap_or` is what fails (0 vs 5000).

## 199 — a refund the gateway had not yet returned was booked as returned

Square's refund response has three states the driver treated as one: COMPLETED, APPROVED and
PENDING. The last is the one that can still become FAILED. The mapping is now a function of
its own (`refund_result`) with the success set spelled out, and PENDING is `Issued` with the
status carried in `message` — the caller polls, the ledger does not guess.

The refactor is what made the test possible: the old inline `||` inside `refund()` could not
be reached without an HTTP mock, which is why the PENDING arm had never been pinned.

## 200 — a 200 HTTP response with a 404 verdict inside

Midtrans answers a status query with HTTP 200 and puts its own verdict in the body's
`status_code`. Every field of the parsing struct is `#[serde(default)]`, so ANY JSON object
parsed successfully, and an error body looked like a transaction with an empty
`transaction_status` — which the match sent to "still pending". Thirty polls, then a timeout,
while the QR stayed payable.

The guard is a small function so it can be tested without a mocked endpoint, and it routes
through the same classifier the HTTP error path already used — the body code and the HTTP
code now mean the same thing in one place. The wiring into `poll_status` is not pinned by an
integration test, and the register says so.

## 201 — the parser's own doc said "must be .00", the code truncated

`parse_amount` documented that a fraction must be `.00` and then cut the string at the dot and
parsed the integer part — so the doc described the check nobody wrote. The builder only asks
"does it parse", so a fractional amount became a QRIS payload with a decimal separator on a
currency that has none, while the payment driver rejected the same string on the way back in.

Two sides of one boundary, disagreeing. The fix makes the documented rule the implemented one.

### 2026-12-24 — round 146: every runnable CI job, run at HEAD

Round 145 found main's clippy job red while local gates were green, which means "the hooks passed" and
"CI would pass" are different claims. So this round ran each runnable `dev-ci.yml` job's OWN command at
HEAD. Results (`plan-freeze-window-0.0.42.md`, round-146 entry carries the table): fmt 0; clippy
workspace 0 errors (and the agent-only `--all-features` lane 0); rustdoc `-D warnings` 0; migration
smoke idempotent on a scratch DB; fuzz typecheck 0; RLS cutover 31/31; release-profile bridge 1671
passed; coverage floors OK (9831 tests, workspace 82.8%); nextest 11489 passed with a clean flake
receipt; Vitest 875. Not runnable here and named rather than implied: the website job (CF secrets),
android/ios/release (tag gated), Windows digests, and E2E (not a dev-ci job; its run is logged above).

ONE red gate existed — `kasirmu-lan` (round 145, fixed). Everything else was green, which is the
freeze window's desired outcome with evidence attached for the first time.

PROCESS NOTE, and the same trap as round 105: `cargo llvm-cov … --output-path coverage-probe.json`
writes the report to the repo ROOT. `verify-root-policy.py` flagged it as a stray file, and it is
gitignored, so nothing would have been committed — but it sat there as a stale artifact exactly like
`drift.log` did. Deleted rather than allowlisted; the checker's own message says why (a runner-scoped
output belongs to the runner's workspace, not to a checkout).

## 202 — the USB write said "sent" after the device took part of it

`write_bulk` returns how many bytes actually moved; the driver dropped the number. A short
transfer therefore returned `Ok(())` while the rest of the receipt — often the cut — was
still in the caller's buffer, which is a printed page that looks complete and is not.

The loop advances by the acknowledged count, and a transfer that acknowledges zero bytes is a
stall rather than a spin: the task holds the device lock, so an infinite `while` on a wedged
endpoint would freeze printing entirely. Three tests, and the mutation from `while` to `if`
fails the two that matter.

### 2026-12-24 — round 147: the website gates, and a backup/restore round-trip on real data

Two verifications the freeze window had not actually performed on this machine.

THE WEBSITE. Round 146's table called the `website` job "not runnable here (needs a CF token)" — true of
its DEPLOY step, false of the four steps before it. Ran them: `npm run check` → 210 files, 0 errors,
0 warnings, 33 hints (astro check behind the i18n and password-policy prechecks); `npm run build` → 121
HTML files; `npm run check:links` → no broken internal links, the single external release URL answered
200; `npm run check:seo` → SEO/HEAD OK. The two post-build auditors had never run locally because both
walk `dist/`, which a clean checkout does not have — the build is what made them runnable. Corrected the
doc claim with the numbers instead of reworded around it.

THE BACKUP. `kasir backup`/`restore` are release-critical and only unit-tested, so: seed-demo 3 days,
backup to a file, restore into a fresh path, then compare. sales 83, sale_lines 259, payments 80,
stock_movements 35, stock_summary 35, inventory 35, customers 30, products 35 — identical on both
sides, and `sum(sales.total_minor)` 12 081 500 = 12 081 500. Restoring over a POPULATED database wrote
`restored.db.pre-restore.db` first and then replaced, which is the documented pre-restore snapshot.
Also worth recording: seed-demo 3 days creates SIX workspaces inside the main DB (no `store-*.sqlite`
files), so "workspace" and "store database" are not the same thing in this build — the round-105
per-store ledger fix covers the separate-store flow, not this one.

No defect found in either. Both are now dated evidence rather than assumptions, and the freeze plan
carries them.

## 203 — two receipts from one failure

A TCP print that failed partway retried from byte zero and dropped the first error. The printer
had already advanced; the resent payload printed the header again. The resume point is now the
chunk that failed, and the cause reported is the first failure.

I tried to pin it over a real socket and could not: 12 KB of payload fits entirely in loopback
buffers, so the write never fails mid-payload and the path cannot be reached without shrinking
the socket buffer. The decision helpers are tested; the register says the async wiring is not.
A test that cannot go red for the bug would have been worse than none.

### 2026-12-24 — round 148: the doc that outlived its guard, and a lint fix undone by the next commit

THE DOC (`97b3cd6c1`). Round 144's guard said an unstamped LAN snapshot may create but never overwrite;
the doc comment above `apply_discovered_tables` still said the old rule ("treated as now so it cannot win
over a stamped local row"). Fixed to state what the code does, naming the measurement and the commit.
Same defect class as the code it documents, one layer up: prose that describes intent nobody re-checked.

THE FALSE NAME, CORRECTED IN THE REGISTER. My round-144 residual named an `apply_remote_table_snapshot`
at `tables.rs:477`. There is no such function — `grep -rn apply_remote_table --include=*.rs` returns
exactly two appliers, and `:477` is a comparison INSIDE `apply_discovered_tables_on`. The false name came
from the doc comment's phrase "applies each snapshot row", not from the code — the entry's own subject,
committed to. Corrected with the grep as evidence.

THE SECOND CLIPPY-RED CRATE (`crates/qris-core/src/amount.rs`). The full matrix stopped at step 11:
`collapsible_if` on the fraction guard added by `eaaf960d6 fix(qris): refuse a fractional amount instead
of truncating it`. The irony is on the record: `5ee67d38d fix(qris): collapse the nested if-let chains
clippy -D warnings rejects` had fixed exactly this lint in this file four commits earlier, and the next
functional commit re-introduced the shape. Collapsed with a let-chain (clippy's own suggestion); qris-core
clippy 0 errors, 23 tests pass (9 + 14). So today's count is TWO crates that were clippy-red at HEAD
(`kasirmu-lan`, `qris-core`) and one lane each.

WHY IT KEEPS HAPPENING, stated once: `.githooks/pre-push` compiles and formats; it does not lint. The
only linter is CI, and a branch that never pushes never meets it. The guard that would catch both is a
local `-D warnings` run of the crate being touched, which neither the hook nor the roundtrip budget asks
for — recorded as a process observation for the owner rather than patched into the hook unilaterally
(the hook is shared furniture).

MISATTRIBUTION, THIRD TODAY: my register correction rode into another lane's `16805c507 docs(records):
write the TCP resume fix` because they path-committed the file while my edit sat in the working tree.
Nothing was lost; the journal records it. Same rule as before: a shared file can be swept by someone
else's pathspec commit, and `git show --stat HEAD` is how you find out.

MATRIX STATUS AT THE END OF THE ROUND: steps 1–10 green (fmt clean again after the lane repaired its own
file), step 11 blocked by ANOTHER lane's uncommitted, unbuildable `crates/kasirmu-hal/src/drivers/receipt.rs`
(`E0425 cannot find type Currency`, `E0369 DecimalSeparator ==`) — their ESC/POS work in progress, not
committed state. Re-run when their tree settles; nothing in MY diff is involved.

## 204 — a receipt that does not add up

With no decimal separator the formatter truncated every field. Two lines of 12.99 printed
`12` each and the total of 25.98 printed `25` — so the customer's receipt showed 12 + 12
against 25, and no amount of staring at it reconciles.

The fraction is now rounded half-up on the digit string, so 12.99 → 13 and 13 + 13 = 26
matches the rounded total. One existing test had to change: it asserted 15.50 → "15", which
was the truncation itself rather than a rule anyone chose.

### 2026-12-24 — round 149: the freshness guard was ordering timestamps as text

THE DEFECT (`02f081637`). `apply_remote_table_status_on` and `apply_discovered_tables_on` decided freshness with
`occurred_at.as_str() <= local.updated_at.as_str()`. The stamps arrive in THREE shapes — this crate writes
milliseconds + `Z`, the tablet shell writes NANOSECONDS + `+00:00` (`apps/mobile-tauri/src/commands/tables.rs:169`
calls `to_rfc3339()`), and old rows carry whole seconds — and an applied remote stamp is stored VERBATIM, so one
table holds mixed shapes. Text order agrees with time only within a shape:

- `2026-12-24T06:00:00.500000000+00:00` sorts BEFORE `2026-12-24T06:00:00Z` (`'.' < 'Z'`), so a transition 500 ms
  into a whole-second row was REFUSED;
- `2026-12-24T13:00:00+07:00` (same instant as `06:00:00Z`, one second EARLIER than a stored `06:00:01Z`) sorts
  AFTER it (`'1' > '0'`), so an OLDER peer stamp rolled the row back.

The doc comment above the function asserted the premise: "millisecond precision — the shape every writer in this
crate stamps". Three appliers, one of them not in this crate.

THE FIX. `remote_is_newer(incoming, stored)` parses both sides and compares instants; unparseable values keep the
text rule, which is the only rule they admit. Both appliers route through it. Three pins, each MEASURED RED against
the text rule (sabotage: restore the string comparison → all three fail, `53 passed` with it): the sub-second
transition against a whole-second row, the stale `+07:00` stamp, and the same shape through
`apply_discovered_tables`.

THE META-LESSON, third time today in a different layer: the bug was a false PREMISE in prose, not a typo in code.
Round 144 fixed an unstamped snapshot that the comment said could not win; round 148 fixed the comment itself;
this round found a comparison whose comment had talked a future reader out of checking the shapes.

VERIFIED: core lib 4005 passed / 1 ignored; clippy 0; fmt clean; cite-lines 518 OK / 0 drifted; ratchet 42905 (+9,
the helper, attributed). Matrix still blocked at step 11 by the OTHER lane's uncommitted `kasirmu-hal` WIP
(`receipt.rs`: `E0425 Currency`, `E0369 DecimalSeparator ==`), so the workspace-wide gate waits for their tree.

## 205 — the duplicate that was not a failure

A retried QRIS charge after a timeout comes back 406 "duplicate" once the first charge landed.
The driver handed that straight to the caller, so the cashier was told the payment failed while
the money had moved — the worst of both states.

`authorize` now resolves the order through the status poll and returns the real state, and if
the resolve fails it returns the duplicate instead of inventing a settlement. Two tests: the
resolve (406 on charge, settlement on status) and the fallback (status 500 → still Duplicate).

The KDS/LAN routing audit is queued in the register, nine findings; #1 is the interesting one —
the delivery filter compares station ids against device ids, so a scoped peer gets nothing.


### 2026-12-24 — round 150: the third clippy-red crate, and a rustdoc slip of my own

THE HAL CRATE (`2344b86bb`). The matrix got past clippy at last and stopped at rustdoc; before that,
`kasirmu-hal` was red at step 11 with `collapsible_if` on the fraction guard added by `51e6aebf5 fix(hal):
round a receipt printed without a decimal separator instead of truncating each field`. Third crate today
(after `kasirmu-lan` and `qris-core`), same lint, same cause: the pre-push hook does not lint and the
matrix is not run before committing. Collapsed into a let-chain; hal clippy 0 errors, tests pass.

MY OWN SLIP, caught by the gate that exists for it. The round-149 doc fix wrote
`[`Self::remote_is_newer`]` — a rustdoc intra-doc link from a PUBLIC method to a PRIVATE helper, which
`-D warnings` refuses (`rustdoc::private-intra-doc-links`). Fixed by naming the helper in plain
backticks; workspace rustdoc then exit 0 with 0 errors. Worth recording because it is the same lesson
from the other side: the gate only helps when someone runs it, and I had run `cargo doc -p kasirmu-core`
earlier in the session but not on the commit that introduced the link.

MATRIX ATTEMPTS, all three blocked by OTHER LANES' working trees, never by my diff: attempt 1 failed at
step 10 (`crates/kasirmu-hal/tests/tcp_partial_retry_tests.rs` unformatted); attempt 2 at step 11
(`qris-core` lint, fixed by me) then step 13 (MY rustdoc link, fixed by me); attempt 3 at step 10 again —
now `crates/kasirmu-lan/src/kds_sync.rs`, dirty in a lane that is actively editing KDS delivery filters.
That is the third lane of the afternoon; the full run needs a quiet tree, and the honest report is the
component verification instead: fmt on my files, `clippy --workspace --all-targets -- -D warnings` 0,
`RUSTDOCFLAGS=-D warnings cargo doc --workspace --no-deps` 0, core lib 4005 passed, hal clippy+test
clean.

PATTERN WORTH THE OWNER'S ATTENTION, now measured three times in one day: a lint-only regression is
invisible to every local gate and lands on main. If the pre-push hook gained
`cargo clippy -p <staged crates> --all-targets -- -D warnings`, all three would have been caught at the
desk. Not patched here — the hook is shared furniture and its step list is mirrored in AGENTS.md §2 and
graded by `verify-agents-mirrors.py`.

### 2026-12-24 — round 151: REP-04 parity audit, the only drift left is the one already filed

Compared the two revenue engines clause by clause, looking for drift NOT already on the register.

SAME (verified against source, not comments): sales CTE filters `status = 'completed'` on both
(`crates/kasirmu-core/src/db/reports/revenue.rs:139` local, `apps/cloud-server/src/email_pg/analytics.rs:184`
cloud); COGS is `SUM(COALESCE(line.cost_minor, product.cost_minor, 0) * qty)` on both, joined through
sales so the currency group is closed; refund COGS joins `refund_lines -> sale_lines -> products` on
both, with the NULL `sale_line_id` case falling to zero on both; refunds aggregate over `created_at`
with no status filter on either — and that is correct, `refunds` has no status column at all
(`migrations/20260813_init.sql:546` is immutable), so there is nothing to filter; both join
sales/refunds on FULL OUTER keyed by (date, currency) so a refund-only day still produces a row; profit
is `net - cogs` with `net = total - refund`, margin divided by net with a 0 floor, identical in
`revenue_profit_fields` (`revenue.rs:300-323`) and `analytics.rs:148-153`.

DIFFERENT, and already filed: the day bucket. Local passes the store's offset into
`DATE(created_at, ?3)`; cloud uses `created_at::date`, i.e. the server's UTC day. Registered as
`REPORT-DAY-BUCKET-DIVERGENCE-01` (OPEN, owner-gated: which zone a cloud report should use is a product
decision), pinned by an INVERT-DO-NOT-DELETE test on the cloud side.

Two differences that are NOT drift: cloud joins `products` with `tenant_id` because PG is multi-tenant
(local is one file per tenant), and cloud pre-aggregates COGS into CTEs because PG rejects correlated
subqueries over ungrouped outer columns (E42803) — both are engine constraints, not semantics.

So the audit's honest answer: parity holds except the bucket, and the bucket cannot be fixed from an
agent lane. No commit to src; the comparison table is in this entry.

### 2026-12-24 — round 152: the receipt date fell to UTC without a word

`resolve_receipt_date` (`crates/kasirmu-core/src/db/receipt_code.rs:507`) dated receipts from
`offset_seconds(locations.timezone).unwrap_or(0)`. MSL-29 had fixed the half that shows up in
probes — the receipt path and `tz_modifier` now share `parse_utc_offset`, so `Asia/Jakarta` agrees
on both sides — but a value that resolves NEITHER way (a typo, or `UTC+7`, which `parse_fixed_offset`
rejects because it wants exactly six bytes) still landed on UTC silently. The module's own doc
comment records the asymmetry and leaves it: "`receipt_code.rs` has zero `tracing::` calls, while
`tz_modifier` warns on its own fallback". The printed `yymmdd` and the `fiscal_year` that selects
the receipt sequence both come from that value, so an unreadable timezone quietly dates receipts in
UTC — up to a day off, and at a year boundary a wrong sequence key.

Fixed the trace, not the policy (`e5593d71b`): `unwrap_or_else` warns with the offending value and
keeps the UTC fallback. Refusing the sale would block a till until someone fixes the setting;
normalising `UTC±N` inside the shared resolver would also change what the report path accepts, and
MSL-29's whole point was that two paths must not disagree. Both are owner calls, and the register
entry names them.

First attempt used a `match` and clippy rejected it (`single_match_else`-family: "trying to use
`match` for destructuring a single pattern") — fourth lint-only catch of the afternoon, this time
mine, and one line from a let-else-style `unwrap_or_else` away.

`cargo test -p kasirmu-core --lib receipt` 41 passed; `clippy -p kasirmu-core --all-targets --
-D warnings` 0. The warning itself is not asserted: no core test installs a tracing subscriber, so
what is verified is that the path still compiles, still resolves every readable zone, and still
falls back to UTC — the trace is the change, and calling it "tested" would be a claim without a
gate.

### 2026-12-24 — round 153: `UTC+7` dated the receipt in UTC

Round 152 added the warning; this round removed the silent drift it was warning about.
`parse_fixed_offset` accepts exactly six bytes (`±HH:MM`) or a known IANA zone, so `UTC+7` —
the spelling an operator types into a settings field — resolved to nothing and the receipt
number was dated in UTC. A store on `UTC+7` printing a 06:30 receipt on the 19th printed
`260918`.

Now `offset_seconds` normalises `UTC±N` / `GMT±N` (minutes optional, any letter case) into
`±HH:MM` before delegating (`87c19a738`). Deliberately scoped to the RECEIPT resolver: widening
`parse_utc_offset` would change what a report date boundary accepts, and MSL-29's contract is
that the report path stays strict. A value that still resolves neither way keeps the UTC
fallback and the round-152 warning.

Measured and pinned: `resolve_receipt_date("2026-09-18T23:30:00Z", "UTC+7")` is `260919`,
`"GMT-5:30"` on `02:30Z` is the previous day, and `UTC+25` / bare `UTC` stay resolvable-as-UTC.
Sabotaged twice (before and after a refactor) — both times the pin reddened with
`left "260918" right "260919"`. Receipt rule tests 42 passed, `clippy -p kasirmu-core
--all-targets -- -D warnings` 0.

Three clippy round-trips this round, all cosmetic and all mine: a `match` that should be
`unwrap_or_else`, a doc comment orphaned from its function by an inserted helper, and the
`empty line after doc comment` that rustdoc denies under `-D warnings`. The pattern from the
day's other lanes holds in this direction too: the lint is one edit away, and nothing local
names it until the matrix reaches the lint step.

### 2026-12-24 — round 155: my own doc comment was the defect

Round 153's helper doc said the `UTC`/`GMT` prefix matches "any letter case"; the code stripped
the four literals `UTC`/`GMT`/`utc`/`gmt`, so `Utc+7` fell through to the UTC warn path and dated
the receipt a day early. One round old, caught by re-reading my own comment against my own code —
the same "claim vs code" seam this session has been hunting in other lanes, this time in mine.

Fixed by comparing the three-byte head case-insensitively (`eq_ignore_ascii_case`, `get(..3)` so a
multi-byte prefix cannot panic the slice). Pin
`resolve_receipt_date_prefixed_offset_prefix_is_case_insensitive` reddens on the literal form with
`left "260918"`; receipt rules 43 passed, `clippy -p kasirmu-core --all-targets -- -D warnings` 0.

Worth stating plainly: the round-153 commit shipped a comment that promised more than the code did,
and no gate catches that — rustdoc checks links and code blocks, not prose claims. The only thing
that caught it was reading the comment again next to the implementation.

## 2026-12-24 — round 49: an existing non-store SQLite file no longer reads as `no such table`

`CLI-READ-UNMIGRATED-LANE-SCHEMA-01`. The missing-path guard only checks the
path is a file. Pointed at an existing SQLite file that is not a kasir.mu store
(`product list`, `customer list`, `sale get`, `export-csv`, `stock-variance`,
`backup`), every read lane failed on its first table with a raw `no such
table: ...` chain; a non-SQLite file failed at `enabling WAL: file is not a
database`. Import already gave an explicit refusal with the `init-db` remedy,
and the README's own migration story promises `kasir migrate` brings a file
forward. `open_store_existing` and `open_store_for_stock_variance` now run the
shared `require_migrated_schema` (no `settings` table → refuse, naming the path
and the `kasir migrate --db <path>` / `init-db` remedy, nothing read or
written); `open_db` probes `sqlite_master` before WAL so a non-SQLite file is
named as such. `import` keeps its own preflight and `--dry-run` still opens an
existing unmigrated file. Pins: `read_lanes_refuse_an_existing_unmigrated_sqlite_file_and_write_nothing`,
`import_dry_run_still_opens_an_existing_unmigrated_file`,
`a_non_sqlite_file_is_refused_with_a_named_error_not_a_wal_chain`. CLI `--lib`
276 passed; clippy clean; binary probes confirm the message and the
`migrate` → `product list` repair path. README notes updated.

## 2026-12-24 — round 50: demo sales stopped claiming a zero subtotal

`CLI-SEED-SALE-SUBTOTAL-ZERO-01`. Both `seed_retail` and `seed_restaurant`
INSERTed `sales` without `subtotal_minor`, so the column's DEFAULT 0 stuck even
though the demo lines summed exactly to `total_minor`. `sale list --format json`
and `sale get` showed `subtotal: 0` against a real total, and the desktop Sales
History rendered "Subtotal: 0" for every seeded sale. Both INSERTs now bind
`subtotal_minor` to the computed total (demo sales carry no tax). Pins:
`seed_retail_sales_carry_a_subtotal_matching_their_total`,
`seed_restaurant_sales_carry_a_subtotal_matching_their_total`; CLI `--lib` 278
passed; binary probe: zero rows where `subtotal_minor<>total_minor`.

## 2026-12-24 — job: the tablet's Vendor Bills screen promised bills it never wrote

**Problem:** `VENDOR-BILLS-TABLET-WRITE-01`. Payables is desktop-only — the tablet
registers none of the five payables commands (`scripts/ipc-parity-allowlist.json`,
tablet section) — yet `features/index.ts:141` is reached from `main.mobile.tsx:16`
and neither `purchasing/register.tsx:30-38` nor the nav registry filters on the
shell. On a tablet the screen mounted, skipped the list read
(`VendorBillsScreen.tsx:86-89`) so the debt stats honestly read 0 over an empty
table, and still offered "+ Add Vendor Bill". `handleCreateBill` skipped the IPC
under `if (!isTabletShell())` (:208), toasted "Vendor bill recorded successfully"
(:218) and closed the modal (:219). The user watched a bill succeed that does not
exist, with no error. The payment (:155-163) and write-off (:180-183) handlers have
the same skipped-call-then-success shape; they were unreachable only because the
list never loads.

**Solution:** Withdraw the screen on that shell, mirroring round 154's
`TopologyTabletNotice` (`TopologyScreen.tsx:65`): the default export became a
hook-free wrapper returning `VendorBillsTabletNotice` for `isTabletShell()` and
otherwise mounting `VendorBillsScreenContent` (the old body, renamed). The notice
is `data-testid="vendor-bills-tablet-unavailable"` with two new keys in both
bundles (`vendor-bills-tablet-unavailable-title` / `-body`) and a small CSS block.
Nothing the wrapper renders can call a payables or suppliers command: the component
that owns them never mounts.

**Commits:** 68021be76 — `fix(purchasing): stop the tablet reporting vendor bills it
never creates` (5 files, +144: screen + CSS + EN/ID bundles + the test file).

**Test counts:** Red first, 2 failed / 5 passed of 7 in
`ui/src/__tests__/VendorBillsScreen.test.tsx` — the second red received the literal
toast "Vendor bill recorded successfully" while `createPayableScoped` had zero
calls, i.e. the lie itself, not a shape opinion. Green: 7 passed. `npm run
typecheck` clean; eslint clean on both files;
`python3.12 scripts/verify/verify-scoped-reads.py` → clean for desktop (694
production files graded, 19 guard-window call sites cleared).

**Remaining risks / follow-ups:** `ReceivePoModal.tsx:77-88` skips the on-account
payable on the tablet and still reports the receipt as succeeded — the same class,
one screen over, unproven this round. The three `isTabletShell()` branches left in
the content are now dead on the tablet and kept as defence in depth. A double-submit
ref guard (the `KasbonSettlementModal` pattern) is still absent from all three
money handlers, but the create path it would protect is unreachable behind the
notice and the other two cannot be reached while the list does not load, so that
remains a latent item rather than a finding.

### 2026-12-24 — round 159: the tenant column was there all along

For two rounds the register said the same-SKU COGS join could not be attributed correctly because
"`sales` has no `tenant_id` column", so `MIN(p2.id)` was "the most a repair can do without a schema
change". It was pinned as an attribution limit rather than a defect. It is false:
`crates/kasirmu-core/migrations/20260814_sales_tenant.sql:8` added `sales.tenant_id TEXT NOT NULL
DEFAULT 'default'` — and `refunds.tenant_id` with it. Every one of those queries has the sale or refund
row in scope. The repair was available the whole time; nobody traced the claim to the migration.

What it cost while it stood: a database holding two tenants (demo workspaces in the main DB,
an imported or synchronised store) booked the SAME cost once per tenant that owned the SKU. The pin
measures it — products `TEA` at cost 100 in the sale's tenant and 900 in another: COGS must be **100**,
and restoring the bare `p2.sku = sl2.sku` join turns it **1000**.

Round 159 fixed all seven core sites round 126 had patched with the id fallback — plus the revenue
engine, which that list had missed entirely — to a two-step join:

```sql
COALESCE(sl.product_id,
         (SELECT MIN(p2.id) … WHERE p2.sku = sl.sku AND p2.tenant_id = s.tenant_id),
         (SELECT MIN(p2.id) … WHERE p2.sku = sl.sku))
```

Same-tenant row when it exists; the all-tenant fallback kept ONLY so a legacy line whose sale tenant
owns no product row still books a cost instead of zero. That second arm is what keeps round 177's
shift pin green — its sale sits in `default` while both `DUP` products live in other tenants, so it
still books 400 × 2 = 800. Removing it (my first attempt) turned that pin red immediately, which is
the pin doing its job.

Verified: core lib **4010 passed**, shifts 99, reports 139, popularity 42, `verify-core-size.py`
unchanged at its ceiling — the edits kept every line count, so the size gate never fired — fmt clean.

The generalisable error is the same one this session keeps meeting: a claim written in a register
entry ("there is no column") gets read as a measurement, and the one grep that would refute it —
`grep tenant_id migrations/*.sql` — was never run. A schema claim is falsifiable in one command.
## 2026-12-24 — job: the tablet dashboard vouched for vendor bills it never read (and two dead CSS declarations)

**Problem:** Two findings, one crash-free and one silent.

`DASHBOARD-PAYABLES-TABLET-ALL-CLEAR-01`. The dashboard is a tablet-reachable route
(`reports:view`), and `DashboardScreen.tsx:641` mounts `DebtRemindersCard` there.
Payables is desktop-only, so `loadDebts` skips `listPayablesScoped` under
`if (!isTabletShell())` (`DebtRemindersCard.tsx:56-58`) and leaves the array at `[]` —
on purpose, so a rejected read is not misreported as a failure. The render then spoke
for that unasked read: `Outstanding: <currency> 0.00` (`:341-345`) and the affirmative
`Up to date` badge (`:362-372`), with the header adding `All credit & bills are up to
date.` (`:246-250`). Same class as the `recsFailed` fix — which refused the claim from
a FAILED read — one step worse: the arm was never attempted.

`CSS-VOIDED-DECLARATION-01`. `KasbonSettlementModal.css:4` and
`DashboardScreen.css:420` each ended a `background` value with one parenthesis too
many. CSS error recovery drops the declaration and keeps parsing, so nothing reddened
anywhere: the kasbon modal's overlay had no dimming background, and the debt card's
warning badges had no warning tint. No linter in this repo reads `.css`.

**Solution:** For the card, a render-only `canReadPayables = !isTabletShell()` gates the
payables panel body: the figure and badges only where the read exists, otherwise a
notice (`data-testid="payables-tablet-unavailable"`, new key
`dashboard-payables-tablet-unavailable`, EN + ID) naming where the bills are managed.
The header badge narrows to `dashboard-debt-ok-credit-only` on that shell, since the
bills half is unknown and the receivables panel states its own answer. `loadDebts` keeps
the literal brace guard because `verify-scoped-reads.py` cannot see a hoisted boolean —
the checker's own error text lists that shape.

For the CSS, both declarations lost the stray paren, and a new walker
(`ui/src/__tests__/cssDeclarationBalance.test.ts`) reads all 157 `.css` files under
`ui/src`, strips comments, and asserts every declaration value balances its
parentheses — with a >100-file assertion so an empty walk cannot pass it. The one string
in the tree that contains parens (`theme/components.css:335`, an SVG data URI with
`url(%23n)`) balances, so the count is sound.

**Commits:** ffe47794d — `fix(reports): stop the tablet dashboard vouching for vendor
bills it never read` (5 files, +123: card, CSS block, EN/ID bundles, test file).
4379e7332 — `fix(css): drop a stray paren that voided a modal overlay and a warning
badge` (3 files, +80: walker + the two stylesheets).

**Test counts:** Card: red first, 2 failed / 13 passed of 15 — the panel printed
`Up to date` while `listPayablesScoped` had zero calls, and the header printed the full
claim; after, 15 passed. With `DashboardScreen.test.tsx` (27) 42 passed. Walker: red
named exactly the two files; after, 2 passed (17 together with the card). `npm run
typecheck` clean, eslint clean, `verify-scoped-reads.py` clean for desktop and for
`--shell tablet`.

**Remaining risks / follow-ups:** (1) `DebtRemindersCard.tsx:95-96` still derives the
due-soon window from raw UTC days — the exact class `ui/src/hooks/useStoreTimezone.ts:11-17`
documents; for a +07:00 store before 07:00 local the window ends a day early, so a bill
due on the third day is not counted. Deterministic to pin with the existing
`isoToday`/`storeOffsetMs` helpers, not proven user-visible yet. (2) The tablet panel
keeps its `View Vendor Bills` button; the destination renders round 51's withdrawal
notice, so it is honest but redundant. (3) The walker checks balance only — a declaration
with balanced-but-wrong nesting (e.g. `var(--a, )`) still passes.

## 2026-12-24 — job: the dashboard counted due-soon bills in UTC, and a walker that shipped with a type error

**Problem:** `DEBT-DUE-SOON-UTC-WINDOW-01`. `DebtRemindersCard.tsx` built its due-soon
window from the UTC day (`new Date().toISOString().slice(0, 10)` plus +3 days), the class
`useStoreTimezone.ts:11-17` documents word for word. Ahead of UTC — `+07:00` at
2026-12-24T18:00Z, which is 01:00 on the 25th for the store — the window ended a day early
and a bill due on the third day was never counted (panel said 1, store calendar holds 2).
Behind UTC — `-05:00` at 2026-12-25T02:00Z, still 21:00 on the 24th — the window started a
day late, so a bill due TODAY was in neither the overdue nor the due-soon set (0 vs 1).
The analytics tiles had already been moved to the store anchor (REP-03); this card was
the last dashboard surface on UTC.

**Solution:** `useStoreTimezone(sessionToken)` supplies the zone — in-flight deduped, so
it shares one store read with the analytics siblings — and the bounds come from
`isoToday(storeTz)` / `isoDaysAgo(-3, storeTz)`, falling back to `FALLBACK_STORE_TZ`
while unknown. `isoDaysAgo` takes a signed offset; the comment says -3 is ahead.

Two test-side lessons came out of pinning it. First, a `Date.now` spy is the WRONG tool
here: it shifts only the fixed implementation, so the pre-fix `new Date()` kept reading
the host clock and the "behind UTC" case passed vacuously against the old code — the
first red run was red for the fixture, not the defect. `vi.useFakeTimers({ shouldAdvanceTime:
true })` + `vi.setSystemTime` shifts both, and `shouldAdvanceTime` keeps `waitFor`
progressing. Second, Fluent wraps counts in bidi-isolation marks (U+2068/U+2069), so
`/2 due soon/` misses a DOM that plainly shows "2 due soon" — the matcher has to be
`/2.*due soon/`, the shape the file's older cases already used.

**Commits:** b228b0337 — `fix(reports): anchor the due-soon window to the store's day`
(card + test, +119). dcf3716a8 — `fix(test): satisfy
noUncheckedIndexedAccess in the css walker`: the round-52 walker was committed without a
type run, and this round's `npm run typecheck` caught `block[1]` possibly undefined
(`cssDeclarationBalance.test.ts:41`). The gate was not re-run between writing that file
and committing it — the lesson is that a new test file needs the same typecheck as a
production file, and it is cheap because `tsc --noEmit` covers `src` wholesale.

**Test counts:** red first with the UTC read restored: both new cases failed, printing
`1 due soon` where the store calendar holds 2, and no badge where it holds 1. After the
fix 17 passed in the file, 44 with `DashboardScreen.test.tsx`. `npm run typecheck` clean,
eslint clean, `verify-scoped-reads.py` clean for desktop and `--shell tablet`,
`check-tz-invariance.py` 445 passed identical under five host zones (it runs these files).

**Remaining risks / follow-ups:** (1) The window is recomputed per render from
`Date.now()`, so a dashboard left open across the store's midnight keeps the previous
day until something re-renders — a refresh-timer question shared with the analytics tiles,
not introduced here. (2) The tablet panel's `View Vendor Bills` button is still
redundant behind round 51's withdrawal notice. (3) The CSS walker checks parenthesis
balance only.

## 2026-12-24 — job: the end-of-day report dated itself on three different calendars

**Problem:** `EOD-REPORT-DAY-THREE-CALENDARS-01`. The EOD screen names one trading day
and named it three ways at once: the on-screen header (`EodReportScreen.tsx:591-595`) and
the printed sheet (`:318`) used `toLocaleDateString(numLocale, …)` — the DEVICE's zone;
the CSV's `Date` row (`:436`) and filename (`:482`) used
`lastRefresh.toISOString().slice(0, 10)` — the UTC day; and the cash-reconciliation
section inside that same CSV (`:471`) was already on `closedShiftsOnStoreDay(…, storeTz)`
— the STORE's day. Measured: a `+07:00` store exporting at 01:00 local produced
`end-of-day-2026-12-24.csv` whose date row said the 24th while its drawer totals belonged
to the 25th; a tablet in a `-05:00` store set to UTC printed "Friday, December 25, 2026"
over the 24th's takings. The date is how a merchant files the sheet he hands his
accountant, so this is the C5 failure the screen's own comment cites — "the header and the
body of one sheet describing two days" — still live in the export path.

**Solution:** Two pure helpers in `eodReportRows.ts`, where `closedShiftsOnStoreDay`
already owned this arithmetic: `storeDayOf(instant, storeTz)` and
`formatStoreDay(isoDay, locale)`, the latter formatting a UTC-midnight instant with
`timeZone: 'UTC'` so the weekday/month belong to the store day and do not slip a day in
any western zone. Header, print header, CSV row and filename all route through them.

**Commits:** eb7e866a4 — `fix(sales): date the end-of-day sheet by the store's day, not
the device's or UTC's` (screen + rows module + test, +126/-8).

**Test counts:** red first, 3 failed / 42 skipped of 45 with the store zone pinned and the
clock faked at 2026-12-24T18:00Z (`+07:00`) and 2026-12-25T02:00Z (`-05:00`); after the
fix 45 passed. `npm run typecheck` clean, eslint clean, `verify-scoped-reads.py` clean for
desktop, `check-tz-invariance.py` 448 passed identical under five host zones (up from 445
— the three new assertions are literals, so a host-zone regression reddens outside
`+07:00`).

**Remaining risks / follow-ups:** the same stamping survives in
`InventoryReportScreen.tsx:109` (filename) and `:114` (printed `date`) and
`SalesReportScreen.tsx:326` (`printedAt` on printed sales sheets); the helpers now exist,
so those are mechanical and are recorded in the register entry. `AuditLogScreen.tsx:305,352`
stamp filenames only. Also worth noting for the next unit: both remaining screens would
need `useStoreTimezone` threaded in, which is a slightly larger change than this one was.

## 2026-12-24 — job: two report exports dated themselves by the UTC day, and one contradicted its own window

**Problem:** `PRINTED-REPORT-DATE-UTC-01`. The two remaining follow-ups from
round 54's EOD finding, both `new Date().toISOString().slice(0, 10)`:
`SalesReportScreen.tsx:326` stamped the printed sales sheet's `date` line, while the
window in that sheet's body was already store-anchored by R36-06 — so a `+07:00` store
printing at 06:00 local put `2026-12-18` above rows it claimed covered the 19th.
`InventoryReportScreen.tsx:109,114` stamped the CSV filename and the printed report's
date, and that screen had no store anchor at all: the same store's morning stock take was
filed as `inventory-report-2026-12-18.csv` while the dashboard and EOD exports beside it
already used the store's day.

**Solution:** SalesReportScreen now uses `const printedAt = isoToday(storeTz);` — the
same expression as its window, so body and date line cannot diverge. InventoryReportScreen
pulls `useStoreTimezone(sessionToken)` and routes both stamps through `isoToday(storeTz)`;
neither screen calls `get_primary_location_scoped` directly, so the scoped-reads gate still
grades both shells clean. Registered the inventory suite in `check-tz-invariance.py` so the
literal store-day assertions are replayed under five host zones.

**Commits:** 520720314 — `fix(reports): stamp printed and exported report dates with the
store's day` (2 screens, 2 test files, the tz gate; +120/-3).

**Test counts:** three new cases, all red first (inventory failures printed the UTC day
`2026-12-24` where the store's day was `2026-12-23`), 119 passed across the three report
suites after; 356 in the neighbouring suites; `check-tz-invariance.py` 471 passed
identically under five zones; typecheck, eslint, and `verify-scoped-reads.py` (desktop and
tablet) clean.

**Remaining risks / follow-ups:** `AuditLogScreen.tsx:305,352` still stamp CSV filenames
from the UTC day, which is cosmetic because the rows carry their own timestamps. The
register entry for EOD-REPORT-DAY-THREE-CALENDARS-01 keeps its now-historical follow-up
paragraph; this entry discharges it. The tablet debt panel's redundant "View Vendor Bills"
button and the paren-balance-only CSS walker remain open from round 2.


## 2026-12-24 — round 51: backup and export create their missing output directory

`CLI-BACKUP-EXPORT-OUTPUT-PARENT-01`. `kasir backup -o backups/2026/live.db`
and `kasir export -o exports/pkg.kasirpkg` against a missing parent directory
died with raw errors — core's `failed to open backup temporary file
'…tmp-<uuid>': unable to open database file`, and `writing …: No such file or
directory (os error 2)` — even though `open_db` creates the `--db` parent
(`var/kasir.db`) and the GUI export creates its output directory. Added
`ensure_output_parent(path)` in `commands/backup.rs`, called by `run_backup`
before `store.backup` and by `run_export_kasirpkg` before `std::fs::write`
(after the self-target guard); failure names `creating output directory <dir>`.
Pin `backup_and_export_create_a_missing_output_parent_directory`; CLI `--lib`
279 passed; binary probe confirms both nested writes exit 0 and a parent that
is a file is refused (`Not a directory`). README notes updated.
## 2026-12-24 — job: the price override field held cents while the price beside it held dollars

**Problem:** `PRICE-OVERRIDE-MINOR-UNIT-ENTRY-01`. `PriceOverrideModal` showed the
current price as money (`$ 15,00`) and bound the new-price field to raw minor units
(`1500`), integer-only. Measured on USD: typing `12.50` was ignored by the integer
handler while the DOM kept displaying it, so Next submitted 1500 — the field showed a
price it never carried; typing `200` became 200 minor units ($ 2,00) and passed the
10x ceiling, a manager-PIN-authorised 100x undercharge; the ceiling message printed
`Maximum allowed is 15000`. Every suite in the folder is IDR (exponent 0), where the
two units coincide, which is exactly why it survived.

**Solution:** currency-aware entry, the pattern already used by `KASBON-AMOUNT-GROUPING-01`
and `PurchaseOrderForm`: `formatMoneyInput` prefills, `parseMoneyInput` parses edits
into the existing `newPriceMinor` state, `formatMoney` renders the ceiling, and the
input is `type="text" inputMode="decimal"` so a decimal (or a grouped `50.000`) can be
typed at all. Unparsable text disables Next instead of reusing the previous amount.

**Commits:** ec5c02394 — `fix(sales): read the price override field in the currency's
units, not raw minor units` (modal + new suite, +140/-15).

**Test counts:** 4 new cases, all red first (`expected '1500' to be '15'`; `onConfirm`
called with 1500 where 1250 was typed; no ceiling alert for a typed 200; message read
`15000`); green 50 across the six price-override suites, 334 across the
compliance/extraction suites; typecheck, eslint, and `verify-scoped-reads.py` (desktop
and tablet) clean.

**Remaining risks / follow-ups:** other `type="number"` money inputs deserve the same
sweep — the kasbon settlement modal's field is a known one (recorded in
KASBON-AMOUNT-GROUPING-01). And because the backend accepts any positive override
price, this entry path is the only guard against a mistyped amount;
`SALES_OVERRIDE_PRICE` records who approved, not what they meant.


## 2026-12-24 — job: the product editor asked for a price in a currency it was not using

**Problem:** The round-6 fix walked the money-entry sweep to the retail product editor and stopped just
short: `EditProductModal` and `AddProductModal` bound Price/Cost to raw minor-unit integers under the
hardcoded labels `Price (IDR)` / `Cost (IDR)`, and the Add modal stamped `currency: 'IDR'` on every
product it created. A USD product priced $15.00 displayed `1500` labelled IDR; typing `15` saved
fifteen cents' worth of units, and `12.50` could not be typed at all because the change handler dropped
the fraction while the DOM kept it — the same silent divergence that produced
PRICE-OVERRIDE-MINOR-UNIT-ENTRY-01 in the previous round, in a second surface. The suites all mounted
without a currency context, so the app's IDR default (exponent 0, major == minor) hid the whole class.

**Solution:** Bind both fields to typed strings: prefill with `formatMoneyInput`, convert with
`parseMoneyInput` on submit, `type="text" inputMode="decimal"`. The price field takes the product's own
currency, the cost field the store default (that value has no currency of its own), and the Add modal
writes the store currency onto the new product instead of IDR. An amount that does not parse now keeps
the text, marks `aria-invalid`, and disables the submit button instead of saving a silent zero. The two
Fluent labels take `{ $currency }` in `sales.ftl` and `sales.id.ftl`.

**Commits:** `6ad102c5e` fix(retail): enter product prices in the store currency, not IDR minor units.

**Test counts:** `ProductEditorCurrencyEntry.test.tsx` 4 new cases (Red first); `AddProductModal.test.tsx`
6 incl. the rewritten fractional-input case; `EditProductModal.test.tsx` 10; 800 passing across the
modals, `RetailModals`, `screenExtraction` and `noMinorUnitsInUxCompliance`. Typecheck + eslint clean;
`verify-scoped-reads.py` clean for desktop.

**Remaining risks / follow-ups:** `cost_minor` has no currency in `ProductDto`, so the cost field can
only assume the store default; no grouping-on-blur for the typed amount (same residual as
KASBON-AMOUNT-GROUPING-01). Carried from earlier rounds: `AuditLogScreen.tsx:305,352` CSV filenames on
the UTC day; tablet debt panel's redundant View Vendor Bills button; the CSS walker checks paren balance
only; `PO-RECEIVE-PAYABLE-UNATOMIC-01` needs a design change.

## Round 160 — the matrix, certified as a sequence (2026-12-24)

**Goal.** Run `bash scripts/check.sh` once at a quiet tree to close the last open plan item.
The tree never went quiet; the run did go green — as a sequence, with every failure fixed.

**What the runs found, in order.**

- Step 64, `test application shells (nextest)`: `kds_lan_live_reconnect_snapshot_serves_seeded_queue_cache`
  was red ON PURPOSE — the LAN lane's `e0ef0fab0` (``LAN-RECONNECT-SNAPSHOT-IGNORES-SCOPE-01``)
  filters reconnect snapshots to the peer's station scope, and the desktop test still pinned the
  unfiltered snapshot. The failing assertion named the new contract exactly; the fix was to
  expect `["snap-1"]` for a grill-only peer (`274e4ab10`). A stale test is a checker doing its job.
- Step 70, font-claims: first a dirty-tree verdict, then a real borrowed literal —
  `VendorBillsScreen.css:298` had `line-height: 1.6` (item 10 is owner-parked). Replaced with
  `var(--leading-relaxed)` and rebuilt `ui/` so the verdict went CURRENT.
- Step 153, comment-citations: the bridge lane's line shift left `sales_lifecycle.rs:353` citing
  a now-blank `checkout.rs:485`; re-pointed to the current call sites.
- Step 219, cite-lines: six drifted doc citations (backup runbook ×2, linux-launch-test ×2,
  windows-launch-test, research doc), re-derived from the checker's ``actually :N`` hints.

**Certification.** `CHECK_FROM=219 bash scripts/check.sh` → exit 0 through step 246
(money exponent parity), following green runs 64→218 after the four repairs. Steps 1–63 were green
in the first attempt. The matrix is green **as a sequence**; a single continuous run is still
blocked by the KDS feature lane's in-flight `kds_lines.rs` (two redundant guards), which is
their WIP and not a regression at HEAD — `HEAD` compiles.

**Lesson.** Certification is cheaper than the quiet tree it assumes: four of the five red steps
were stale expectations and citations belonging to OTHER lanes' landings, each named precisely by
the failing step. The operational blocker is not correctness but concurrency.

**Remaining risks / follow-ups:** one continuous green run remains owed at a quiet tree, for two
named reasons: a nextest `[double-spawn] failed to exec … No such file or directory` at step 60
(a concurrent cargo build replaced the test binary mid-run), and in-flight fmt/citation edits from
three lanes landing within minutes of each other. Every step is individually green; the plan records
both blockers.

**Addendum (round 161).** Two further live-WIP breaks were observed within ten minutes of the
round-160 attempts: `platform/sync/src/queue.rs:229` (redundant guard) and
`crates/kasirmu-bridge/src/products.rs:887` (unused `Future`), plus a transient E0507 in
`products_crud.rs:1245` that the owning lane repaired mid-run. The pattern is now unmistakable: at
workday hours a continuous matrix is chasing three lanes' editors. The certification contract for
this window is therefore **the step-sequence run**, with the single continuous run left to the
owner's quiet window; `check-dead-refs.py` (13 live docs) is green.

## 2026-12-24 — job: the sales-history CSV quoted its cells but never escaped them

**Problem:** `SalesHistoryScreen.tsx` hand-built its export (a quoted template literal per cell) instead of
using the repo's RFC 4180 escaper. A product name carrying an inch mark broke out of its cell and shifted
the rest of the row; a cashier name starting with `=` shipped as a live spreadsheet formula. Ten other
exporters already used `escapeCsvField`/`downloadCsv`, and `SalesReportScreen` carries a comment describing
this exact class — the history export was the last inline copy.

**Solution:** Route rows through `buildCsv(headers, rows)` and delete the manual BOM. Update the older
export case, which asserted the old always-quoted shape, and add a walker (`csvEscapeCompliance.test.ts`)
that fails any `text/csv` emitter not referencing a shared escaper, with AuditLogScreen exempted because
its CSV is built in Rust.

**Commits:** `58c0cecce` fix(sales): escape the history CSV so a product name cannot shift a row.

**Test counts:** `SalesHistoryScreen.test.tsx` 61 passing (1 new escaping case, 1 updated);
`csvEscapeCompliance.test.ts` 3 (including the detector self-test); 214 passing across the export suites
(`exportCsv`, `SalesReportScreen`, `InventoryReportScreen`, `EodReportScreen`). Typecheck + eslint clean;
`verify-scoped-reads.py` clean for desktop.

**Remaining risks / follow-ups:** the export filename is still stamped from the UTC day; backend-built CSVs
(AuditLogScreen) inherit the Rust side's escaping and are outside this walker's reach.
## 2026-12-24 — job: the cart's discount row could not add up

**Problem:** round 9 hunted the cart money paths. Most candidates were already hardened
and were refuted with the code in hand: `ui/src/features/sales/hooks/usePosShifts.ts:245-294`
(close/open both parse with `parseBalanceInput` + currency, disable on unparsable, seq-guard
the load), `ui/src/features/sales/EodReportScreen.tsx:532-564` (own close-shift with
validation + `closeShiftPendingRef`), `ui/src/features/settings/EmailReportSettings.tsx`
(seq- and ref-guarded, `isTabletShell()` else-arms), and
`ui/src/features/sales/payment/LoyaltyTenderPanel.tsx` (own header documents that it owns no
money math; the discount is clamped in PaymentModal). The POS cart itself was the gap: its
footer derives `discounted` and `discountAmount` by two different floors of the same
percentage, so at 33% off a 1005 subtotal it printed `-Rp 331` under a Total of `Rp 673`
while 1005 - 331 is 674. `foundation/src/cart.rs:412-443` already derives the recorded
discount as `subtotal - total_after_discount`, so the screen was the only surface with the
wrong arithmetic.

**Solution:** `discountAmount` in `ui/src/features/sales/usePosState.ts` is now
`subtotal.minor_units - discounted.minor_units` — the subtraction the footer prints — with
the class and the `foundation` precedent recorded in the comment. Both cart surfaces
(`CartFooterTotals.tsx:144`, `RetailCartPanel.tsx:352`) consume the hook, so retail follows.
Two tests pin it: the 1005/33% case and a sweep over every whole percent 1-99 at a 1001
subtotal asserting the three rows reconcile.

**Commits:** `fix(sales): make the cart discount row equal the subtraction it prints`
(usePosState.ts + usePosState.test.ts); `docs(findings): record the cart discount row that
could not add up` (register + this journal). Nothing pushed.

**Test counts:** `src/__tests__/usePosState.test.ts` 42 passed; 213 passed across CartPanel,
PosScreenCoreFlow, RetailPosScreenInteractions, RetailCartPanel and CartFooterTotals;
`npm run typecheck` clean; eslint clean on both changed files;
`python3.12 scripts/verify/verify-scoped-reads.py` -> clean for desktop (694 files, 19
guard-window call sites).

**Remaining risks / follow-ups:** `discountAmount` is display-only, so no persisted figure
was wrong; a future sender must send the subtraction. Still carried from earlier rounds:
UTC-day export filenames (`SalesHistoryScreen`, `AuditLogScreen.tsx:305,352`), the tablet
debt panel's redundant button, the paren-only CSS walker, the purchasing money-display
family (PurchaseOrdersScreen / PurchaseOrderForm / VendorBillsScreen each format money
themselves), `PO-RECEIVE-PAYABLE-UNATOMIC-01`, and the ReceivePoModal on-account path on
tablet.

## 2026-12-24 — round 52: an empty restore candidate is refused, not swapped in

`RESTORE-EMPTY-CANDIDATE-01`. `validate_candidate` sent a candidate with no
`schema_migrations` table into the "oldest state" arm. A zero-byte file opens as
an empty SQLite database and passes integrity_check, so
`kasir --db s.db restore --input empty.db` replaced a seeded store (28 sales)
with an empty database, ran 84 migrations forward and exited 0 — sales 33 → 0,
pre-restore snapshot the only recovery. The validator now counts user tables
after integrity_check and returns `Corrupt` for zero tables (`contains no
tables — an empty database, not a backup snapshot of a store`), while
pre-migration snapshots that carry the store's tables keep the documented
`OlderButAcceptable` arm. Pins: `validate_candidate_refuses_a_zero_byte_candidate`,
`validate_candidate_refuses_a_candidate_with_only_sqlite_internal_tables`;
core recovery 25 passed, CLI restore 9, bridge restore 16; binary probe: exit 1,
28 sales intact, fresh destination untouched. README restore note updated.

## 2026-12-24 — job: the supplier due date was the device's day, not the store's

**Problem:** The two purchasing screens that pre-fill a due date both did the same
thing: `new Date()`, add 30 days on the LOCAL calendar, then read the result back
through `toISOString()`, which converts to UTC. Add locally, read in UTC, and the
answer is only right for an operator sitting on UTC. For a +07:00 store the field
proposed yesterday's date until 07:00 local; for a -05:00 store it proposed tomorrow
after 19:00. Neither screen had a test that asserted the value.

**Solution:** Anchor to the store calendar (REP-03) with the helpers that already exist
— `isoDaysAgo(-30, useStoreTimezone(sessionToken))` — and keep the field as a DRAFT
string that is null until the operator edits it, so a late-arriving store offset
re-anchors the untouched default instead of freezing the fallback rendered on first
paint. Clear the draft on open/close so a cancelled edit cannot reach the next bill.

**Commits:** fix(purchasing): anchor the due-date defaults to the store day; plus this
record. Nothing pushed.

**Test counts:** ReceivePoModal 7 (2 new), VendorBillsScreen 8 (1 new), purchasing family
69 passed, tz-invariance check 486 passed under each of 5 host zones, tsc and eslint
clean, verify-scoped-reads clean for desktop.

**Remaining risks / follow-ups:** the drift is fixed but the reason it went unseen is
not: date fields need a BY-VALUE assertion in every era this project enters, and a shape
check (`expect.any(String)`) proves nothing. The carried UI-lane list is otherwise
unchanged.

## 2026-12-24 — job: the table release took a failed bill read as an all-clear

**Problem:** Completing a dine-in sale frees the table, but first it checked whether any
open bill still sat on it — and that check read the bill list through `.catch(() => [])`.
An unreadable list therefore looked exactly like an empty one, the release proceeded,
and the floor plan offered a table whose tab was still open. The chain already had a
warning path for floor-plan failures; the read just never used it.

**Solution:** Drop the catch. Unknown now means "do not release, and say so", which is
what the rest of that block already does for a failed release.

**Commits:** fix(sales): stop a failed open-bills read passing the release guard; plus
this record. Nothing pushed.

**Test counts:** 2 in `PosScreenTableSyncReporting` (1 new, red first), 151 across the
five PosScreen suites, tsc and eslint clean, verify-scoped-reads clean for desktop.

**Remaining risks / follow-ups:** no walker for the class yet (a failed read caught into
the value that passes a safety check); the UTC-day export filenames are still open.

## Round 162 — the freeze invariants, re-verified (2026-12-24)

**Goal.** With the matrix owed to the owner's quiet window, prove the window's invariants still hold
and date them in the plan.

**Measured.** Version `0.0.43` in `Cargo.toml:37`, `ui/package.json:4`, `apps/desktop-tauri/tauri.conf.json:4`
(no bump since the lock); IPC parity **OK**; root policy **clean**; dead-refs **0 unresolved in 13
live docs**; 85 migration `.sql` files unchanged. The full matrix stayed un-runnable for the same
reason as round 161 (5 concurrent cargo processes; foreign clippy errors at the time of the check).

**Lesson.** The invariants a freeze actually governs — version, parity, citations, root layout —
are cheap to re-measure and do not need the 20-minute matrix; the matrix certifies the *tree's
health*, these certify the *window's promises*. Separate them and both stay checkable.

**Remaining risks / follow-ups:** the continuous matrix run remains the single owed artifact.

## Round 163 — the matrix lessons become handbook law (2026-12-24)

**Goal.** The continuous run is owed to the owner's window; turn what three blocked attempts taught
into documentation the next session inherits.

**Changed.** `docs/operations/agent-gates.md` — the shared-checkout section gained the matrix-scale
rules: `CHECK_FROM=<N>` as the resume answer to a foreign red at step 10, the nextest
`[double-spawn] … No such file or directory` exit-70 as an environment race (a concurrent build
replacing the test binary), and "formatting or linting foreign WIP is a chore, not a repair". One
table row points the situation at the section.

**Measured.** Same quiet-check as round 162: five concurrent cargo processes, twelve dirty files,
seven foreign clippy errors (two files, both other lanes'). The matrix was not re-run on purpose.

**Lesson.** When an operation keeps failing for a reason that is not its own, the durable output is
the rule that tells the next reader how to read the failure — the matrix already had the answer, it
just lived in three journals and nobody's handbook.

## 2026-12-24 — job: two headlines added rupiah to dollars

**Problem:** The kasbon "Total Owed" pill and the vendor-bills "Total Outstanding Debt"
card each reduced a list of balances into one number and labelled it with a single
currency — the first row's in one case, the store's in the other. With a USD tab beside
IDR ones the operator read a figure that exists in no currency, and it is the figure
they quote to a customer or a supplier.

**Solution:** Both now group by the row's own currency (`sumRowsByCurrency`) and join one
amount per currency (`joinPerCurrency`), the helper the repo already had for exactly
this. Empty lists keep the old single-code zero.

**Commits:** fix(customers): report the kasbon total per currency; fix(purchasing): report
outstanding vendor debt per currency; plus this record. Nothing pushed.

**Test counts:** 17 across the two files (one new mixed-currency case each, both red
first), 61 across the customers/purchasing/reports family, tsc and eslint clean,
verify-scoped-reads clean for desktop.

**Remaining risks / follow-ups:** the class now has two more instances fixed but still no
detector — a walker over `+= … .minor_units` feeding a single-code render would have
caught both. `formatMinor` in the vendor screen still formats in the host locale.

## Round 164 — ADR-73: the split-sale marker, proposed so the ruling costs one reading (2026-12-24)

**Goal.** `MOBILE-SPLIT-TENDER-MARKER-01` has sat open because it needs a product ruling, not a
repair. Turn it into a one-page decision memo with the measured evidence, the options, and the
invariant, so the owner can rule without code archaeology.

**Delivered.** `docs/decisions/2026-12-24-adr73-split-sale-payment-method.md` (PROPOSED — nothing
implemented under freeze) + its row in `docs/decisions/README.md` (67 hand-table rows, 0 unlisted).

**Content.** D1: `sales.payment_method` is a MARKER (`split`) whenever `payment_splits` is non-empty;
D2: the splits are the per-rail truth; D3: validation accepts the marker only IFF splits exist and
validates every split's rail; D4: a parity pin books one split sale through both doors. Options:
A (marker + decomposition — recommended), B (dominant rail — rejected, the header stops being
decomposable), C (new `payment_kind` column — rejected under freeze by "no schema migrations"). Names
the two measured defects the current divergence causes: the reporting bucket depends on which shell
booked the sale, and the desktop marker can be refused by `refuse_unoffered_tender` on a store that
configures a rail surface while the tablet completes the same sale.

**Gates.** `check-adr-status.py` 0 drift / 0 unlisted; `check-dead-refs.py` 0 unresolved; `check-nav-paths.py` clean.

## Round 165 — the checker battery re-run at HEAD (2026-12-24)

**Goal.** While the matrix stayed owed to the owner's quiet window, re-prove the checker family
itself — the part of the tree a foreign lane cannot borrow.

**Measured.** Every `scripts/verify/*.py` that exposes `--self-test` (46 files) ran its own self-test:
all OK (spot-verified: `verify-ipc-parity.py --self-test` = 30 cases + 72 extra guards, 204
assertions, 41.7 s). The repo's own gates agree: `verify-selftest-sweep.py` → "OK — 17 self-test(s)
across 17 checker(s); 0 declare none", `verify-selftests-wired.py` → "116 of 118 checker(s) declare a
self-test and every one is invoked by a runner" (the two exceptions are named and deliberate).

**Why this is worth a round.** Rounds 161–164 kept dying on *foreign* reds; the checkers are the one
surface whose greens are attributable to a single checkout state. Recording their battery result is
the cheapest way to say "the verification layer at HEAD is healthy" while the matrix waits.

**Remaining risks / follow-ups:** the continuous matrix run; the checker battery's greens still do not
certify the Rust workspace.

## 2026-12-24 — job: the export that filed itself under yesterday

**Problem:** Three download names read the UTC calendar instead of the store's: SalesHistoryScreen.tsx:1063 (sales CSV), AuditLogScreen.tsx:305 (AUD-09 evidence CSV) and :352 (security-events CSV). Under +07:00 all three are a day behind between local midnight and 07:00, so a shift exported at 00:30 — or evidence pulled before the morning — landed dated the day before the events inside it. Rounds 54 and 55 had already removed this reading from the printed report headers and the EOD sheet; these were the last three call sites, and the reason they survived is that no test looked at a filename at all.

**Solution:** All three route through `isoToday(storeTz)` with `useStoreTimezone(sessionToken)` — the same store calendar (REP-03) the report bodies use. Two new cases capture the anchor's `download` under fake timers at an instant where the two calendars disagree (2026-07-07T17:30Z in +07:00 = 2026-07-08). A new walker (ui/src/__tests__/downloadFilenameStoreDay.test.ts) owns the invariant: it resolves both the inline and the helper-variable filename shapes and refuses any UTC calendar construct.

**Commits:** fix(sales) — SalesHistoryScreen + its suite; fix(audit) — AuditLogScreen + its suite; test(ui) — the walker; docs(findings) — these two entries and this journal.

**Test counts:** SalesHistoryScreen suite 62 passed (was 61), AuditLogScreen suite 46 (was 45), walker 3; tsc clean, eslint clean on all four touched files, `verify-scoped-reads.py` → clean for desktop.

**Remaining risks / follow-ups:** The walker reads only the filename expression, so a day computed in a shared helper it cannot resolve by name (e.g. `buildFilename(...)`) escapes it. The purchasing money-display family (PurchaseOrdersScreen.tsx:23-28, PurchaseOrderForm.tsx:359/:374, VendorBillsScreen.tsx:24-25/:178-179) is still carried, as are PO-RECEIVE-PAYABLE-UNATOMIC-01, the ReceivePoModal tablet on-account payable, and the VendorBills double-submit refs.


## 2026-12-24 — job: the coupon that read "500 off" on a five-dollar discount

**Problem:** A fixed-amount promotion stores money in `value_minor` (minor units of the sale currency) and its minimum order in `min_order_minor`. Three places treated those as something else. The management list hardcoded `currency: 'IDR'` when formatting the value, so a USD store's $5.00 promotion rendered "Rp 5". The management form bound the value and minimum order straight to the integer fields in a number input labelled "Value" / "Min Order", so a USD operator entering 5 created $0.05 and could not type "7.50" at all. The cashier's picker printed both figures as raw integers ("500 off", "minimum order of 2000"). Each surface was wrong in a different direction, which is why no single test noticed: the management tests only ever exercised percentages and an IDR store, and the picker suite mocked the translation layer so the interpolated numbers never appeared in an assertion.

**Solution:** The store currency comes from `useOptionalCurrency()`; display goes through `formatMoney`, entry through the typed-string contract (`formatMoneyInput` / `parseMoneyInput` / `parseBalanceInput`) with `type="text" inputMode="decimal"` and currency-named labels in both bundles. Type switching re-seeds the text because the same column is a percent for Percentage/BuyXGetY. The picker takes a `currency` prop from PosScreen's `activeCurrency` and formats both numbers there too.

**Commits:** fix(promotions) — management screen, labels, its suite; fix(sales) — picker, PosScreen wiring, its new suite; docs(findings) — this entry and the register.

**Test counts:** 25 promotion-management (was 22), 3 picker-money (new), 8 existing picker, 484 across the run including POS core flow and the no-minor-units compliance walker; tsc clean, eslint clean, verify-scoped-reads clean for desktop.

**Remaining risks / follow-ups:** the value column has no header unit; a fixed amount is only capped against the cart base at checkout (promotion_engine.rs:152), not when authored; the picker's currency prop defaults to 'IDR' for a caller outside the shell.

## Round 166 — two committed HEAD breaks, and one of them was a silent feature (2026-12-24)

**Goal.** A quiet-window matrix attempt; instead the attempt surfaced two **committed** HEAD-health
breaks (not WIP) in the product-deletion lane's `704dbc60d`, and both were repaired.

**Found and fixed.**
1. `platform/sync/src/queue.rs:229` — a committed `redundant_guards` error (the guard repeated a
   pattern literal); pinned to the pattern. Step 11 was red for everyone until this.
2. `crates/kasirmu-bridge/src/products.rs:887` — the lane's new "publish the ProductDeleted event"
   code called `ctx.publish_event(…)` **without `.await`**. `publish_event` is `async` and both its
   siblings await; the future was dropped, so the event was NEVER published — the feature's whole
   point — and the unused-Future lint reddened the workspace clippy. Fixed in `ee0b7d192`; bridge
   products tests 63 passed; workspace clippy 0 errors.

**Register.** `SYNC-DELETE-NEVER-PROPAGATES-01` keeps its CLOSED status but gained a dated
correction: the entry's "delete_scoped publishes it" was written from intent, and the compile is the
only proof a publish path runs. Same lesson as `AGENTS.md` §4's name trace — a plan is not a reader.

**Matrix.** Re-ran after both fixes; failed at step 60 on `delete_table_with_active_sale_link_rejected`
(panicking inside `create_sale` with the tables lane's stale-link guard message). In isolation the
test passes at 16:28 — the run had compiled the tables lane's mid-edit state. Not a defect; the churn
is the churn. Two of the last three matrix attempts now died on *someone else's in-flight edit*, which
is why the ops handbook's `CHECK_FROM` rule exists.

## 2026-12-24 — job: the hash that looked like argon2 but could never log in

**Problem:** `validate_phc_pin_hash` in the CLI checked only `algorithm.starts_with("argon2")`.
The argon2 crate accepts exactly `argon2d`/`argon2i`/`argon2id`, so `kasir user create` with a
`$argon2x$…` hash printed "Created user" and stored a credential `verify_pin` rejects on every
attempt — a silent permanent lockout. The same prefix shape also let through a salt-only PHC
string, `v=99`, and verifier-rejected params (`p=99999999`).

**Solution:** Require a real identifier, both salt and hash output, version 16/19 (or omitted), and
run the verifier's own `argon2::Params::try_from` over the candidate. Missing `m`/`t`/`p` stay
accepted because the crate defaults them at verify time.

**Tests:** 5 PHC validation tests (two new), CLI --lib 281 passed, clippy and rustfmt clean;
rebuilt binary refuses all four bad shapes with exit 1 and no row written.

**Remaining risks / follow-ups:** none for this site; the verifier's `Ok(false)` contract is
unchanged.

## 2026-12-24 — job: the tablet promised a vendor debt it could not write

**Problem:** `ReceivePoModal` offered "On Account (Beli Tempo) — Record vendor debt to be paid
later" on the tablet, where `create_payable_scoped` does not exist. The receipt landed, the
payable was skipped behind `if (!isTabletShell())`, and the modal closed reporting success:
measured `receive=1 payable=0 onReceived=1 onClose=1 errorShown=no` on a 5.000.000 PO. Stock
moved, the debt evaporated, nobody was told.

**Solution:** Withdraw the term on the tablet and put a note in its place saying vendor debt is
recorded on the desktop app (FTL `po-receive-on-account-tablet-*`, CSS
`.receive-po-tablet-note`, testid `receive-po-tablet-on-account-unavailable`). Cash still
receives, so the stock movement is never blocked. The old shell guard around
`createPayableScoped` stays as defence in depth rather than as the screen's only honesty.

**Commits:** `5f9c9e879` fix(purchasing) — ReceivePoModal.tsx, ReceivePoModal.css,
ReceivePoModal.test.tsx, purchasing.ftl, purchasing.id.ftl (+141/−19); this docs commit.

**Test counts:** 10/10 `ReceivePoModal.test.tsx` (3 new, 1 new Red), 481 across
purchasing/tabletShellComposition/noMinorUnitsInUxCompliance, typecheck + eslint clean,
verify-scoped-reads clean for desktop (19 guarded sites) and tablet (63).

**Remaining risks / follow-ups:** the desktop On-Account path is still two writes
(`PO-RECEIVE-PAYABLE-UNATOMIC-01`); the tablet note is the UI answer to a backend split, not a
transaction.

