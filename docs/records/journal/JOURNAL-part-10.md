# Engineering Journal - part 10

**Continues [part 9](JOURNAL-part-9.md) from 2026-12-25.** Part 9 was frozen far past the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends since 2026-12-10; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index, carrying the line-to-part map for the 2026-10-02 split and the reading recipe for legacy `JOURNAL.md:<line>` citations, is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-25 — Journal rotation: part 9 frozen, part 10 opened (audit F3)

**Problem:** Part 9 reached 14,836 lines against the 2,000-line E4 cap —
7.4× over — because it took every lane's appends since 2026-12-10 and
nothing signalled rotation. It was also why docs/index.json was
perpetually stale in the working tree.

**Solution:** Froze part 9 as-is, explicitly sweeping its verified
pure-append dirty diff (+489 lines, 0 deletions, several lanes' finished
entries) rather than losing or reordering them; opened part 10 as the
live append surface; updated the journal index table and the
check-docs-budget allowlist reason. Enforcement so this does not recur:
part 10 is deliberately not budget-allowlisted (check-docs-budget
hard-fails it over 2,000 in check.sh/CI) and pre-commit now warns from
1,900 lines on any staged journal part — warning only, appends
mid-flight are never refused. The warning fired live on the freeze
commit itself.

**Commits:** `9baaa64c5` docs(journal): freeze part 9, open part 10,
pathspec-only, nothing pushed. This entry is the first in part 10,
appended uncommitted.

**Test counts:** Both index `--check`s green against a HEAD archive
(1,007 docs, 698 records); check-docs-budget OK + self-test ladder OK;
hook syntax checked.

**Remaining risks / follow-ups:** Splitting frozen part 9 into
cap-sized parts remains deferred under the active-writer rule; lanes
that append to part 9 from habit will misfile (not lose) entries until
pointers propagate. Part 8 (2,066) is still allowlisted over cap.

## 2026-12-25 — Duplicate bridge registration is a no-op (kasirmu-lua)

**Problem:** `LuaEventBridge::register_for` unconditionally pushed a
`CallbackEntry`, so registering the identical closure twice for the same
event and owner (a named handler passed to `oz.on` twice) made `fire()`
invoke it twice — duplicate side effects per event. Last finding from
the lua refusal audit.

**Solution:** Exact duplicate (same event + same owner + identical Lua
closure object, compared with mlua `Function` equality, which is Lua
`rawequal` identity) is an idempotent `Ok(())` no-op, checked before a
registry key is created so the duplicate path stores/leaks nothing.
Error was rejected: `oz.on` propagates register errors as script errors
(manager.rs), so erroring would fail the whole plugin load over a benign
double registration; `oz.off`/`remove_owner` are already idempotent
no-ops. Distinct closures (even identical bodies), same function under
a different owner or event, and empty-owner system `register()` all
follow the stated rule — system duplicates dedupe too. Reload needs no
manager change: reload replaces the whole `PluginManager` (new VM and
bridge), and `remove_owner` currently has no production caller.

**Commits:** `573d85bc6` fix(lua): duplicate bridge registration is a
no-op; `b1cd172d8` test(lua): explicit lifetime on counting callback
helper. Pathspec-only, nothing pushed. This entry appended uncommitted
(part 10 carries other lanes' entries).

**Test counts:** Red first — 3 duplicate tests failed
(`callback_count` 2 vs 1), distinct-closure and different-owner/event
pins passed. Green full crate 96 passed / 0 skipped (91 + 5 new),
re-run immediately before each commit; rustfmt `--check` and
`cargo check -p kasirmu-lua` clean. Coverage canonical protocol twice,
identical denominators: 413/859 covered lines (bridge.rs 102/202,
lib.rs 311/657) — denominator still not comparable to the 402-line
baseline.

**Remaining risks:** A plugin that *intended* double-firing by
registering one handler twice now fires once (intended break; use two
closures). Registry-retrieval failure for an existing entry is treated
as not-a-duplicate and surfaces at `fire()` as before. The parallel
`oz.register_hook` name-based registry in the manager has the same
duplicate shape and was out of this slice's crate scope.

## 2026-12-25 — HTTP snapshot scripting + anchor-expiry recovery pin

**Problem:** The scripted `SyncTransport` refused snapshot fetches
loudly, so the HTTP daemon's anchor-expiry recovery
(`recover_expired_anchor`, incl. its snapshot-401 refresh branch)
had no always-run tick coverage; only the PG lane pinned recovery
(870903a99).

**Solution:** Mirrored the PG harness seam: `set_snapshot` /
`snapshot_calls` on `SyncTransportScript`, unscripted fetches still
refuse loudly, production behaviour unchanged (cfg(test) only).
Two tick scenarios: anchor expiry imports the snapshot then moves
the anchor to the oldest retained boundary with no re-pull and no
error; snapshot AuthExpired mints one fresh key via the local axum
mock (snapshot endpoint added) and retries in-tick over real HTTP
with the refreshed bearer. Mutation-proven: dropping the anchor
reset and disabling the 401 refresh each failed the new tests;
both reverted exactly. No bug found — behaviour pinned.

**Commits:** `0ffb0b064` test(sync): HTTP snapshot recovery through
daemon tick, pathspec-only, nothing pushed. This entry appended
uncommitted (part 10 carries other lanes' entries).

**Test counts:** `test-tdd.sh -p platform/sync --test http_harness`
8/8 passed (2 new).

**Remaining risks / follow-ups:** Snapshot-import failure and
ServerMigrated-on-snapshot on the HTTP lane; CRL changed-payload
signed fixture (next slice).

## 2026-12-25 — CRL changed-payload path pinned with signed fixture

**Problem:** The licence ride-along CRL tests only reached the
unchanged-payload restamp; a changed payload's signature
verification and `apply_crl_to_cache` enforcement had no tick-level
pin, because verification used the embedded production key and no
test could sign for it.

**Solution:** `LicenceSource::crl_public_key_pem` seam: production
returns the embedded key (behaviour unchanged), the scripted
source defaults to it and may carry a test-only key. Fixture CRL
revoking this tenant+device, signed RS256 with a throwaway
test-only keypair (only public key + signature embedded, private
key discarded; regeneration recipe in the test comment). Changed
payload: cache replaced, TTL restamped, device revoked, tenant row
revoked. Tampered payload: cache, stamp, and verdicts untouched —
the poll stays due. No bug found — behaviour pinned.

**Commits:** `201d2f3a7` test(sync): pin CRL changed-payload apply
through ride-along, pathspec-only, nothing pushed. This entry
appended uncommitted (part 10 carries other lanes' entries).

**Test counts:** `test-tdd.sh -p platform/sync --test
licence_ride_along` 5/5 passed (2 new); `--test http_harness` 8/8.

**Remaining risks / follow-ups:** CRL fetch error / unchanged-but-
revoking cache; terminal client-credentials refresh; canonical
measurement deferred to the later batch slice.

## 2026-12-25 — Duplicate oz.register_hook no longer double-fires

**Problem:** The manager's name-based `oz.register_hook` registry
pushed a `HookRef` unconditionally, so one plugin registering the
same event + function name twice fired the handler twice per event
(e.g. its `oz.apply_discount` queued twice) — the same shape fixed
for the `oz.on` bridge in `573d85bc6`.

**Solution:** Exact duplicate (same event + plugin_id + func_name)
is an idempotent `Ok(())` no-op at registration. Distinct
func_names, another plugin using the same name (resolved in its own
env), and the same name on different events remain separate
registrations and all fire — pinned by the existing hook_a/hook_b
and shared_name tests plus a new different-events test. No
documented or example pattern relies on double registration
(example-discount and the plugin guide register once).

**Commits:** `7fbd0ec33` fix(plugin): duplicate oz.register_hook
is a no-op, pathspec-only (manager.rs, manager_tests.rs), nothing
pushed. This entry appended uncommitted (part 10 carries other
lanes' entries).

**Test counts:** Red first — duplicate test failed with 2 queued
discounts vs 1; Green full crate 244 passed / 1 skipped
(2 new), re-run scoped immediately before commit, wtree-guard
clean, rustfmt + cargo check clean. Coverage canonical protocol
twice, identical denominators: 1282/1690 covered lines
(manager.rs 360/691); denominator expanded vs the 1495-line
baseline, so lines are reported, not a percentage vs baseline.

**Remaining risks / follow-ups:** A plugin that intended
double-firing by registering one handler twice now fires once
(intended break; two function names is the way). Failed-load
registrations still are not rolled back (known atomicity boundary
from the lua lane).

## 2026-12-25 — Doc audit mediums/low batch (F5–F13)

**Problem:** The morning sweep's medium/low findings: AGENTS.md falsehoods,
CI table drift, bogus index `audited` field, heading cap, dead generator
hrefs, working-tree records trigger, orphan checkers, stale counts.

**Solution:** Nine pathspec commits, nothing pushed: `2d5557860` docs-index
generator truthfulness (audited from stamp evidence, headings uncapped,
token anchored, first generator test), `451f022cf` AGENTS corrections,
`267de7226` CI tables re-derived (21 jobs), `8228ec37a` records hrefs,
`65a3896fc` records trigger staged-tree grading, `9343dee9e` live website
gates declared + dead validator deleted, `25ebead7f` citation repoints,
`436730922` counts/QUICKSTART/toolchain/Python-resolver, `d13c26de7` last
stamp blocks relocated + plan counts. F4 pricing is brief-only pending
owner decisions D1–D5.

**Test counts:** Final HEAD archive: docs index 1,011 current, records
index OK (702 records), adr-status 0, cite-lines 460/460, audit-stamps
OK, ci-docs-drift 0, agents-mirrors OK, docs-budget OK, gate-runners
141/141, generator tests 3/3.

**Remaining risks / follow-ups:** Owner decisions: pricing D1–D5, AGENTS
stamp-stack relocation (57 line cites), findings-register status
discipline, 3 done-but-active plans, verify-plan-citations wiring,
part-9 split when quiet.

## 2026-12-25 — CRL mutation pass + terminal client-credentials refresh pin

**Problem:** Slice 2 (`201d2f3a7`) landed without mutation proof,
and the auth-refresh tick tests seeded no terminal identity, so
their mints took the admin-key / open fallback — the paired
terminal's client-credentials grant (ADR sync-auth-hardening P3)
and its refusal path had no tick-level pin.

**Solution:** Mutation pass first, no test fix needed: ignoring
the `crl_public_key_pem` seam (verifying against the embedded
key) failed the changed-payload test on the unreplaced cache;
bypassing signature verification failed the tampered-payload
test on the replaced cache. Both reverted hash-identical. Then
the auth mock learned to record token request bodies / admin-key
header and to refuse mints; two tick scenarios pin that a paired
terminal mints exactly once with `client_id` + `client_secret`
(test credentials only) and no admin key, retries with and
persists the fresh key, and that a refused mint surfaces
"token refresh failed", attempts no retry push, and leaves the
item queued on the stale key while the pull phase still runs.
Mutation-proven: forcing the fallback mint failed the grant-shape
assertion; swallowing the refresh error failed the surfacing
assertion. Both reverted hash-identical. No bug found — behaviour
pinned, production unchanged.

**Commits:** `test(sync): pin terminal client-credentials refresh
through tick`, pathspec-only, nothing pushed. This entry appended
uncommitted (part 10 carries other lanes' entries).

**Test counts:** `test-tdd.sh -p platform/sync --test
terminal_credential` 2/2 passed; `--test licence_ride_along` 5/5
after mutation revert; `--test http_harness` scoped verify
before commit.

**Remaining risks / follow-ups:** Decrypt-failure demotion to
fallback (logged, deliberate); HTTP snapshot-import failure pin
(next slice); canonical measurement at batch end.

## 2026-12-25 — HTTP snapshot-import failure retains stale anchor

**Problem:** The PG lane pinned snapshot-import failure
(`e348b09b3`); the HTTP lane's `finish_snapshot_recovery` had no
equivalent tick pin, so a swallowed import error would move the
anchor to the oldest retained boundary and claim the gap was
repaired when nothing was imported.

**Solution:** Mirror scenario through the scripted transport:
AnchorExpired pull, future-version snapshot refused, nothing
imported, stale anchor and cursor retained, no re-pull, cycle
error reports "snapshot recovery failed". Mutation-proven:
swallowing the import error (`unwrap_or(0)`) failed the test on
the missing error (anchor would have moved); reverted
hash-identical. No bug found — behaviour pinned, production
unchanged, no new seam.

**Commits:** `test(sync): pin HTTP snapshot-import failure anchor
retention`, pathspec-only, nothing pushed. This entry appended
uncommitted (part 10 carries other lanes' entries).

**Test counts:** `test-tdd.sh -p platform/sync --test
http_harness_snapshot_import_failure` 1/1 passed; `--test
http_harness` scoped verify before commit; full-crate nextest
and canonical coverage measurement follow in this batch.

**Remaining risks / follow-ups:** ServerMigrated-on-snapshot on
the HTTP lane; read-phase failure through a tick; start/stop/
nudge lifecycle.

## 2026-12-25 — Pull-arm audits: type coercion, timestamps, replay, out-of-order

**Problem:** Four audit classes over the platform-sync pull arms. Type coercion: the legacy `product.created` arm coerced mistyped fields into a plausible product. Timestamps: `created_at` was an opaque string, garbage inserted verbatim. Replay: redelivery safety was argued, not swept. Out-of-order: `stock.adjusted`/`complete_sale` before `product.created` failed `NotFound`, classified permanent, quarantined on first attempt — the create landing one item later could never rescue the delta, silently diverging stock.

**Solution:** Legacy arm mirrors live refusal sentinels (`0e836ead0`); conservative `created_at` validation accepting producer formats only (`1cf1c2c3d`); 9-arm replay sweep pinned, no bug (`1296d72e7`); absent-product stock delta defers as transient, keeping the retry budget, dead-lettering visibly only if the product never arrives. Sale-scoped arms before their sale remain consumed topology (pinned); delete-before-create resurrects for lack of a tombstone/version (pinned, producer follow-up owns it); `product.updated` refuses permanently.

**Commits:** `0e836ead0`, `1cf1c2c3d`, `1296d72e7`, plus the out-of-order commit carrying this entry's code. Nothing pushed.

**Test counts:** queue suite 161 passed after the out-of-order slice; each slice Red-first or mutation-proven.

**Remaining risks / follow-ups:** Versioned delete producer (`deleted_version + 1`); void/finalize/payment intent recording if sale rows ever arrive through a queue arm; canonical coverage measurement when lanes pause.

## 2026-12-25 — Daemon follow-up batch close-out: full crate + coverage

**Problem:** The batch (HTTP snapshot scripting `0ffb0b064`, CRL
changed payload `201d2f3a7`, terminal client-credentials refresh
`2254aa5fb`, HTTP snapshot-import failure `f8d586e98`) needed
full-crate verification and the canonical coverage measurement.

**Solution:** Full crate `CARGO_PROFILE=tdd cargo nextest run -p
platform-sync --no-fail-fast`: 683 passed (1 flaky double-spawn
retry, concurrent rebuild), 2 failed, 29 skipped. Both failures
(`pg_daemon::apply_pulled_page_dead_letters_then_advances`,
`requeue_redelivery::a_requeued_item_is_re_delivered...`) trace
to the concurrent lane's in-flight-then-committed `df6979666`
(defer stock deltas before product.created), whose classification
change those tests still pin the old way; re-run scoped at that
HEAD, still red. Not this batch's files — left for that lane to
fix forward. The canonical coverage command therefore aborts on
the red suite and writes no JSON; measurement taken twice with
`--ignore-run-fail` added (diagnostic, not canonical evidence),
clean profraw first, dev profile, sequential, HEAD `5de6e64db`
both runs, denominators identical: platform-sync 4840/8257 =
58.62% lines (regions 6812/11774 = 57.86%), daemon_tick.rs
661/1233, transport.rs 308/581. Against batch-start canonical
4692/8185 = 57.32% (daemon_tick 626/1219): covered +148,
denominator +72 — includes concurrent lanes' sync work landed
since, not this batch alone. Re-run the exact canonical command
once the two red tests are fixed forward.

**Commits:** None in this entry; batch commits above, pathspec-
only, nothing pushed. This entry appended uncommitted (part 10
carries other lanes' entries).

**Test counts:** As above; scoped http_harness 11/11,
licence_ride_along 5/5, terminal_credential 2/2.

**Remaining risks / follow-ups:** Fix-forward of the two red
classification tests + exact canonical re-measurement;
ServerMigrated-on-snapshot (HTTP), read-phase failure through a
tick, start/stop/nudge lifecycle.


## 2026-12-25 — Deferral classification: two red tests fixed forward

**Problem:** `df6979666` made stock deltas arriving before
`product.created` defer as transient (three-attempt budget) instead of
quarantining permanently on first failure, but two existing tests still
pinned the old permanent semantics and went red:
`apply_pulled_page_dead_letters_then_advances` and
`a_requeued_item_is_re_delivered_and_lands_after_the_data_is_fixed`.

**Solution:** Both tests now pin the new semantics at equal or greater
strength: attempts 1–2 retain the anchor / do not dead-letter, attempt 3
dead-letters and only then may the anchor advance; the requeue operator
loop is unchanged after the quarantine. Mutation-proven: reverting the
deferral to permanent `NotFound` in `apply_stock_delta_in_tx` fails both
tests at attempt 1; reverted hash-identical.

**Commits:** test fix-forward commit (this entry appended uncommitted
behind records-index drift, as with the entries above).

**Test counts:** platform-sync 685 passed, 29 skipped (was 683 + 2 red).

**Remaining risks / follow-ups:** Exact canonical coverage re-measurement
after this fix; ServerMigrated-on-snapshot (HTTP), read-phase failure
through a tick, start/stop/nudge lifecycle.

## 2026-12-25 — Payment/qris-core refusal audit: duplicate QRIS tags and duplicate sale

**Problem:** Two silent-success shapes. (1) `QrisPayload::parse` kept the
last copy of a repeated top-level tag (and of known merchant/additional-data
sub-tags), so a payload with two amount tags read 11111 here while a
first-wins payer app would charge 50000; the `DuplicateTag` error existed
but was never constructed. (2) QRIS `sale()` — the keyed path
`ResilientProcessor` retries since `sale_is_keyed` — reported a terminal
`Duplicate` when the retry met the landed charge, unlike `authorize()`
which already resolved it; the caller recorded nothing while a live,
possibly paid, QR existed and its settlement webhook would arrive
unattributable.

**Solution:** Parse refuses any repeated top-level tag and repeated known
nested sub-tags (`DuplicateTag`); unknown sub-tags stay preserved. `sale()`
resolves a duplicate with one status query: pending → `Issued`
`SCAN_QR|<order_id>`, settlement/capture → `Confirmed`, deny/cancel/failure
→ `Declined`, expire → `Expired`; order-id/amount/currency mismatch,
unrecognised status, or a failed status query keeps the original duplicate.

**Commits:** `0097d673d` fix(qris): refuse duplicate tags instead of
last-wins; `62b5d2162` fix(payment): resolve a duplicate QRIS sale instead
of failing it. Nothing pushed.

**Test counts:** qris-core 62 passed / 0 skipped (59 + 3 Red-first);
kasirmu-payment 302 passed / 0 skipped (299 + 3, two Red-first).
Canonical coverage twice, identical denominators: qris-core 987/1334
covered lines, kasirmu-payment 1089/1384 (denominators expanded vs
baseline; lines, not percentage).

**Remaining risks / follow-ups:** CRC verify does not require the `6304`
tag itself; parse defaults missing currency/country/initiation and accepts
invalid amount/tip-indicator values (`validate()` is separate); builder
does not validate tip/NMID/MCC/currency or empty required strings;
notification amount extraction takes the first Rp figure and fractional
forms like `Rp 50,50` parse as 5050; Stripe/Square `void` reports
`success: false` on a successful cancel; no driver preflights
zero/negative amounts or refund currency (QRIS charge/refund currency
excepted); `authorize` duplicate resolution does not amount-check the
landed transaction; order-id sanitisation/truncation can collide distinct
keys.

## 2026-12-25 — Currency/locale audit of the sync pull arms (queue.rs + appliers.rs)

**Problem:** Producer evidence first: foundation `Currency::parse` accepts any
three ASCII letters and normalizes uppercase (IDR/JPY/KRW exponent 0, KWD etc.
3, else 2; amounts travel as `*_minor`, never rescaled in the queue). Refund
and payment producers carry the sale's typed currency bytes (header == lines
== sale, bridge `checked_add` fold); the product producer clones the caller's
raw string after parse-validating, so lowercase `idr` is legitimate there.
Against that: (1) a refund LINE's currency was never read — a USD refund with
an EUR/garbage line inserted verbatim and measured against the USD ceiling,
and absent-sale garbage header/line currencies credited stock receipted as
applied; (2) payment/refund arms accepted spelling variants but stored the
payload bytes (` usd `), escaping exact-match SQL downstream, and the refund
cap's exact-match SUM missed a prior lowercase refund (700 + 400 vs a 1,000
sale applied); (3) a garbage payment currency was receipted when its sale was
absent (validation lived only in the insert); (4) `complete_sale` ignored the
currency both producers carry, deducting stock for a payload denominated
unlike the local sale row.

**Solution:** Parse every pull currency into the typed `Currency` (same
acceptance as producer doors — no ISO-list refusal, so producer-minted `XXX`
still lands), store the canonical code, count spelling variants in the refund
cap SUM and receivable shrink (`UPPER(TRIM(...))`), refuse line-vs-header and
header-vs-sale divergence on both refund paths and both dispatchers, gate
payment currency before the sale-present branch, and check a present
`complete_sale` currency against the local sale row (absent currency/sale
still applies). Product arm pinned as already correct (lowercase normalizes,
IDR minor units unscaled, foreign-currency product is catalog data).

**Commits:** `2b73d96c5` (pathspec, three files, nothing pushed). Journal entry
appended uncommitted — part 10 carries other lanes' uncommitted entries.

**Test counts:** Red first: 6 new tests failed for the right reasons, product
pin green. After: `cargo test -p platform-sync --lib queue::` 168 passed
(161 + 7), rustfmt check clean. Seven mutations (line equality, payment
verbatim storage, complete_sale gate, cap exact-match, payment absent-sale
gate, product currency hardcoded, refund verbatim code) each killed by its
test and reverted.

**Remaining risks / follow-ups:** `settings.update` can still land a garbage
`currency.default` (typed setter in platform-core stores raw, so the fix
belongs at that door, not only on pull); originator `create_refund` still
exact-matches header vs sale and never checks line currency locally (core
crate, outside this lane); existing lowercase rows in payments/refunds are
now counted by the cap/shrink but not rewritten.

## 2026-12-25 — ServerMigrated during snapshot recovery pinned (daemon scenarios)

**Problem:** ADR #11 migration redirects were pinned on push and pull, and
snapshot recovery was pinned for success, 401 refresh, and import failure —
but not for a `ServerMigrated` answer from the snapshot fetch itself, the
branch that must persist the new URL while leaving the stale anchor in place.

**Solution:** One scripted-transport tick scenario: push succeeds, pull
answers AnchorExpired, snapshot answers ServerMigrated. Asserts the migrated
URL is persisted, the stale anchor does not move, pushed work stays synced,
nothing imports, and the cycle error surfaces the failed recovery; a second
tick then retries from the same stale anchor, imports, and only then moves
the anchor. No production change — behaviour was already correct.

**Commits:** `da4f3e62d` (pathspec, one test file, nothing pushed). Journal
entry appended uncommitted — part 10 carries other lanes' uncommitted entries
behind records-index drift.

**Test counts:** New test green scoped; mutation-proven by removing the
snapshot-fetch migration persist (test failed: URL stayed
`http://scripted.invalid`), reverted hash-identical, green again.

**Remaining risks / follow-ups:** ServerMigrated on the post-401 snapshot
retry branch is the same persist call shape but not separately pinned.

## 2026-12-25 — Read-phase failure through a tick pinned (daemon scenarios)

**Problem:** The unreadable-queue read was pinned at the
`read_config_and_pending` unit seam and the unreadable-anchor read through
`run_tick`, but a queue read failure through a whole tick was not: nothing
proved the tick attempts neither push nor pull, surfaces the error instead
of looking idle, and reports pending depth as unknown rather than 0.

**Solution:** Scripted-transport tick with the offline_queue table dropped
and success answers scripted (any call is the failure). Asserts no
push/pull/snapshot call, pushed/pulled 0, `pending_count` is
PENDING_COUNT_UNKNOWN, `last_error` names the queue read, and config URL
plus durable anchor are untouched. No production change.

**Commits:** `2e87659be` (pathspec, one test file, nothing pushed). Journal
entry appended uncommitted behind records-index drift.

**Test counts:** New test green scoped; mutation-proven by swallowing the
tick's read_error (test failed: last_error None), reverted hash-identical,
green again.

**Remaining risks / follow-ups:** Missing/disabled config and missing
server URL through a tick remain unpinned as explicit idle states; tenant
resolution failure on pull is covered only via the expected-tenant unit
tests.

## 2026-12-25 — Nudge triggering a tick pinned with paused time (daemon scenarios)

**Problem:** SYNC-EW's permit promises (stored while stopped, burst
coalesces) were pinned, and start/stop/double-start/stop-mid-cycle already
had lifecycle tests — but nothing proved a nudge on a running daemon makes
the run loop's wakeup arm actually tick before the periodic interval.

**Solution:** Paused-time test: hour-long virtual interval, nudge, advance
virtual time past the 1.5 s debounce in 100 ms steps (30 s virtual budget,
no real sleeps), assert a clean idle cycle stamped and the daemon still
running, then stop confirms exit. Needed tokio `test-util` as a
dev-dependency (same idiom as kasirmu-api/notification/payment; no
Cargo.lock change). No production change.

**Commits:** `5475e9e06` (pathspec, Cargo.toml + daemon_tests.rs, nothing
pushed). Journal entry appended uncommitted behind records-index drift.

**Test counts:** New test plus all 5 nudge tests green scoped;
mutation-proven by making `nudge()` a no-op (test failed: no tick within
the virtual budget), reverted hash-identical, green again.

**Remaining risks / follow-ups:** PG daemon's wakeup arm is the mirror
shape and remains permit-only; paused time now available for its pin.

## 2026-12-25 — Pricing alignment applied (F4 + D1–D5)

**Problem:** Docs carried pre-10x yearly figures, Phase-1-Paddle routing,
QRIS-as-Plus-unlock claims, Premium white-label against R36-14, a bundle
yearly breaking the 10x rule, an A/B variant that displayed Rp79.000 and
charged Rp99.000, and a Midtrans checkout with no fail-safe against a
stale env map (documented 500000 vs Rp490.000 display). Paddle docs
presented pro_ product ids as paste-ready price ids.

**Solution:** The owner approved the brief's D1–D5 recommendations.
Docs aligned (5de6e64db); website bundle $79.90 + invariant extended,
white-label Enterprise-only, Midtrans WIP labelling, A/B suppressed on
id locale (d3b65e2e1, Red-first); check-budgets walk() restored
(1e866e77c); license-server checkout fails safe against the published
IDR price book and Paddle parser rejects pro_/placeholder keys
(6c04a6b3f, Red-first); premium yearly digit fix 3990000 (c59d8bbea).

**Commits:** 5de6e64db, 1e866e77c, d3b65e2e1, 6c04a6b3f, c59d8bbea —
pathspec-only, nothing pushed. This entry appended uncommitted.

**Test counts:** website check 0 errors, build, seo/budgets/links green
before commit; pricing invariants+grid+parity 43 passed; Go targeted
Midtrans/Paddle/Health suite green. Full go test -short fails at ~80s
identically on a clean HEAD clone (pre-existing, environment timeout;
CI measures 325s) — not introduced here.

**Remaining risks / follow-ups:** Deployed env must be set before next
license-server deploy: MIDTRANS_PRICE_TIERS to the 490000/990000/3990000
map, and PADDLE_PRICE_TIERS must hold real pri_ ids (pro_ map now fails
boot loudly). QrisTenderPanel CTA target leftover noted in brief, not
changed.

## 2026-12-25 — QRIS parse strictness bundle (qris-core)

**Problem:** `QrisPayload::parse` defaulted or dropped what it did not
understand: CRC verify compared only the trailing four characters (no
`6304` tag required, lowercase hex accepted), payload format was skipped,
unknown initiation defaulted to Static, missing currency/country defaulted
to 360/ID, unknown tip indicators and orphan/mismatched fee tags read as
no tip, static payloads could carry an amount, dynamic could lack one, and
malformed amounts parsed until `validate()`. Payloads we accepted could be
read differently (or rejected) by payer apps — the wrong-amount class.
`is_valid_qris` was CRC-only.

**Solution:** Strictness lives in `parse` (no external Rust callers;
builder and the real Bank Jatim sticker emit every mandatory tag, so no
legitimate producer format is refused). Slice 1: `6304` + uppercase hex
required, tag 00 = "01" first, tag 01 in {11,12} second, `is_valid_qris`
parse-based, `compute_crc` no double-append. Slice 2: tags 52/53/58/59/60
required, non-empty, well-formed; merchant slots require provider GUID;
builder/validate enforce the same. Slice 3: tip/fee pairing enforced,
tag 55 = "01" modelled as `Tip::Prompted` and round-trips, static/dynamic
amount consistency, wire-decimal amount/fee strings (percent <= 100) in
parse, builder, `into_dynamic`, and validate.

**Commits:** daa57e8cc, fce291775, 921d8f1ac, 5b14bfd7e — pathspec-only,
nothing pushed. This entry appended uncommitted (other lanes in file).

**Test counts:** qris-core 62 -> 81 passed / 0 skipped, each slice Red
first; rustfmt + cargo check clean; coverage canonical twice, identical
denominators, 1242/1612 covered lines (--all-features; denominator not
comparable to the 987/1334 baseline).

**Remaining risks / follow-ups:** Builder validation bundle (empty
tip/NMID/MCC formats beyond this slice, canonical amount emission),
NMID multibyte panic, notification amount extraction (first-Rp-figure,
prefix package spoofing), name/city length caps (25/15) not enforced,
currency/country formats checked but values not pinned to 360/ID.

## 2026-12-25 — Push-side enqueue audit: garbage refusal, tenant-scoped semantic dedup

**Problem:** `SyncQueue::enqueue`/`enqueue_dedup` accepted anything — empty or whitespace-padded actions and non-JSON/scalar/array payloads queued happily, rode to the server, were rejected there and landed in push-side `failed`, which has no requeue path. Dedup was byte-exact and tenant-blind: the same effect re-serialised (key order, whitespace, unicode escapes) duplicated, while another tenant's pending row suppressed this tenant's effect. The plain doors could only stamp `default`, and `mark_failed` had no status guard, so a stale outcome could flip a synced row to terminal `failed`.

**Solution:** Both enqueue doors validate (bare action name; JSON-object payload, stored canonicalised with recursively sorted keys) and refuse as `Validation` on `action`/`payload`, queueing nothing. New `enqueue_for_tenant`/`enqueue_dedup_for_tenant` stamp the caller's tenant, refuse empty/padded tenants, and dedup semantically within the tenant only (canonical probe fast path, parsed-JSON fallback so core-producer rows dedup against rebuilt payloads). `mark_failed` is now compare-and-set on `pending`/`failed`. Pinned as already correct: a dead-lettered effect re-enqueues as a fresh pending row through the dedup door, and `list_pending` preserves enqueue sequence in a same-millisecond burst.

**Commits:** `6e5578a82` (nothing pushed).

**Test counts:** 6 new tests (3 Red-first bugs, tenant door, 2 pins); queue suite 174 passed; rustfmt clean; pre-commit cargo-check passed. Six mutations killed (action bypass, payload bypass, tenant bypass, dedup tenant-scope removal, mark_failed CAS removal, raw-payload + scan removal).

**Remaining risks / follow-ups:** The core `enqueue_offline*` doors in kasirmu-core still accept garbage/empty-tenant rows — producers there build payloads programmatically, but the same validation belongs at that door in a core-lane slice. Dedup check-then-insert remains non-atomic (server effect ledger is the backstop), and the semantic scan is O(pending same action + tenant) on a probe miss, documented as not for the hot producer path. Push-side `failed` still has no operator requeue UI; fresh re-enqueue is the recovery path.

## 2026-12-25 — Licence decrypt-failure demotion pinned (daemon scenarios)

**Problem:** Every licence ride-along test stored a plaintext key, so the
decrypt-failure fallback arm ran constantly — but the scripted source
ignored the presented credential, so nothing asserted WHICH key was sent.
A fallback that blanked or dropped the key would have passed the suite
while silently denying legacy installs their revocation notice.

**Solution:** ScriptedLicenceSource now records `(api_key, machine_id)` per
status call (cfg(test) seam only). Two pins: undecryptable legacy plaintext
is presented as-is; a properly encrypted key is decrypted and the
ciphertext is never presented. No production behaviour change.

**Commits:** `5de01c9d4` (pathspec, daemon_tick.rs + daemon_tick_tests.rs,
nothing pushed). Journal entry appended uncommitted behind records-index
drift.

**Test counts:** Both new tests and all 7 licence ride-along tests green
scoped; two mutations killed (fallback blanked the key; decrypt arm
presented ciphertext), each reverted hash-identical. Note: the queue
lane's Red-phase tests briefly broke crate compilation mid-slice; waited
for their implementation rather than touching their files.

**Remaining risks / follow-ups:** CRL fetch-error path (status ok, CRL
fetch fails: no restamp, verdict stands) remains unpinned; terminal-secret
decrypt demotion in token refresh is logged but not scenario-pinned.

## 2026-12-25 — CRL fetch-error restamps nothing (daemon follow-ups)

**Problem:** The licence ride-along CRL poll had pins for unchanged
(restamp), changed (apply + restamp), and bad-signature (refuse, no
restamp), but not a failed download. Restamping on fetch error would
suppress the revocation list for a full TTL window after a transient
network failure — exactly when a revocation may be waiting.

**Solution:** New pin `licence_ride_along_crl_fetch_error_restamps_nothing`:
status verdict active, CRL fetch errors; stamp and cache stay as
seeded, device verdict and subscription row untouched, poll stays
due. Test-only; no production behaviour change.

**Commits:** pathspec commit of daemon_tick_tests.rs only (hash in
git log), nothing pushed. Journal entry appended uncommitted behind
records-index drift.

**Test counts:** New test green scoped; mutation killed (temporary
restamp-on-error in daemon_tick.rs failed the stamp assertion),
reverted hash-identical.

**Remaining risks / follow-ups:** ServerMigrated on the post-401
snapshot-retry branch, PG daemon wakeup arm under paused time,
missing/disabled config idle states, terminal-secret decrypt
demotion in token refresh.

## 2026-12-25 — Core enqueue doors validated like the sync queue

**Problem:** The push-side audit (`6e5578a82`) validated the sync-side
`SyncQueue::enqueue*` doors, but the core `enqueue_offline*` doors —
the ones the real producers call (event-handler enqueuers, the bridge
scoped command, the in-transaction outbox writers, the CRDT preserving
re-enqueue) — still accepted empty/padded actions, non-object
payloads, and empty/padded tenants. Such a row rides to the server,
is rejected there, and strands in push-side `failed` with no requeue
path; a bad tenant is listed by no tenant push at all.

**Solution:** One door policy, owned by core:
`validate_offline_enqueue` / `validate_offline_tenant_id` in
`db/offline/enqueue.rs` (bare action name, JSON-object payload stored
canonicalised with recursively sorted keys, non-empty unpadded
tenant). Applied at `enqueue_offline_inner` (covers plain, tenant,
priority, scoped, settings-superseding), `enqueue_offline_dedup`
(probes with canonical bytes, so a rebuilt payload dedups),
`enqueue_offline_preserving_item` (identity verbatim, policy not
waived), and `enqueue_offline_in_tx_with_sale_id` (a refusal rolls
the settlement back visibly rather than committing a sale whose sync
row can never push). The sync queue doors now call the core helpers;
their private copies are deleted so the layers cannot drift.
Producer evidence first: every production caller passes a fixed bare
action and a `json!` object, tenant from event/session/sale row —
nothing legitimate is refused.

**Commits:** `38ab15de1` (nothing pushed).

**Test counts:** 6 new tests, all Red first (garbage action/payload,
bad tenant, canonical storage, semantic dedup, in-tx refusal,
preserving-item refusal); core `db::offline` 95 passed, platform-sync
queue 188 passed, bridge offline 10, platform-startup 115, core
integration offline 26. Four mutations killed (action bypass,
payload-object bypass, tenant bypass, canonical bypass), restored
byte-identical. rustfmt clean, pre-commit cargo-check passed.

**Remaining risks / follow-ups:** Core dedup probe remains
tenant-blind (no production callers; the sync door is tenant-scoped)
and cannot see pre-existing non-canonical pending rows — the sync
door's semantic scan covers that path. Legacy garbage rows already
in a queue are untouched; they dead-letter visibly as before.

## 2026-12-25 — qris-core NMID panic and builder remainder

**Problem:** `NmidInfo::parse` byte-sliced `[..2]`/`[2..6]`, so multibyte
input straddling those boundaries panicked instead of returning
`InvalidNmid`, and the merchant span accepted non-digits despite the
documented digits-only format. The builder accepted any non-empty NMID,
merchant name/city past the EMVCo 25/15-character caps, empty optional
fields, and unchecked extra merchant accounts (bad NMID, missing GUID,
duplicate/reserved slot tags, known sub-tags smuggled through
`extra_sub_tags`); parse/validate accepted the same identity laxness.

**Solution:** NMID shape validated on bytes before slicing (pure ASCII:
`ID` + 4-digit acquirer + digit merchant number). Invalid NMID and
overlong name/city (characters, not bytes; refused, never silently
truncated — the payer-visible name is merchant identity) refuse at
builder, parse, and validate alike; the real Bank Jatim sticker
(17/9 chars, digit NMIDs) still parses and no fixture changed. Builder
also refuses empty optional fields and invalid extra slots; validate
aligns on slot tag range/duplicates and empty optionals. The documented
`50000.00` amount wire form and API-level `parse_amount`/`parse_percent`
laxness are deliberately kept; sign/space amounts already refuse at
build/parse from the strictness bundle.

**Commits:** `a84f3afcd`, `08cb76d00`, `0b9c153bd` (nothing pushed).

**Test counts:** Red first each slice (panic reproduced at nmid.rs:50;
builder/validate/parse identity tests failed; empty-PAN and duplicate
slot tests failed). Full crate 88 passed / 0 skipped; rustfmt and
`cargo check -p qris-core` clean; coverage canonical protocol twice,
identical denominators, 1351/1739 covered lines.

**Remaining risks / follow-ups:** Notification amount extraction
(first-Rp-figure, fractional inflation, prefix package spoofing) is
the next fake-confirmation surface. Postal code 10-character cap and
whitespace-only merchant name/city remain unenforced. Builder slot-0
tag is always emitted as 26, so `from_payload` on a payload whose
first slot is not 26 with a later 26 slot now refuses at build rather
than emitting a duplicate — fail-safe, but round-trip fidelity for
that ordering is a named limitation.

## 2026-12-25 — PG daemon wakeup arm pinned under paused time

**Problem:** The PG lane pinned nudge permit storage/coalescing but
not the run loop's wakeup arm actually ticking; the HTTP daemon
gained that pin last batch, the PG daemon (the wired-in one) had
not.

**Solution:** Paused-time mirror test: hour-long virtual interval,
nudge, tick stamps within a 30 s virtual budget past the 1.5 s
debounce, clean idle cycle, stop confirms exit. Test-only.

**Commits:** pathspec commit of pg_daemon_tests.rs only, nothing
pushed. Journal appended uncommitted behind records-index drift.

**Test counts:** New test green scoped; mutation killed (nudge made
a no-op, no tick in virtual budget), reverted hash-identical.

**Remaining risks / follow-ups:** ServerMigrated post-401 snapshot
retry, missing/disabled config idle states, terminal-secret
decrypt demotion.

## 2026-12-25 — Website audit Batch 1: correctness fixes in six lanes

**Problem:** The four-lane website audit (Website Head Developer chat)
found verified correctness defects needing no owner decision: signup
`?next=` open redirect via `/\evil.com`, whitelabel claimed on Premium
vs the Enterprise-only ruling, Free-plan cloud-sync and cloud-backup
absolutes, payment-rail claims ahead of WIP status, hardware guides
presenting Android as available, guides rendering with an undefined
`prose` class, notify-me dropping `?platform=`, hard-coded Indonesian
homepage pills, `_headers` security lines at path indentation with
blind gates, and an i18n audit blind to array/numeric/claim drift
outside the dictionaries.

**Solution:** Six parallel subagent lanes edited disjoint file sets;
verification and commits were serialized by the parent to avoid
concurrent builds/commits in the shared checkout. Each lane Red-first
where a test could pin the defect. Claim copy aligned in both locales
with invariant pins; ContactForm carries the notify platform;
guides use `.docs-content` with mobile table scrolling; `_headers`
normalized with parser rejection and verify-deploy header assertions;
audit-i18n gained array-length, numeric-token, and banned-claim checks
with exact-value allowlists for intentional divergences.

**Commits:** `6c379cb61` (signup redirect), `b5c175e8d` (claims +
funnel), `04cda3e8b` (hardware guides), `647890d2f` (guides prose),
`ab85550bf` (headers), `f56a64164` (i18n audit). Pathspec commits with
descriptive bodies, nothing pushed. Journal appended uncommitted.

**Test counts:** Targeted Red->Green per lane (signup 22/22, claims +
contact 55/55, guides-prose 2/2, seo-parse 16/16, verify-deploy 36/36,
audit-i18n self-test 22/22). Combined tree before commits:
`npm run check` 0 errors, `npm run build` with full vitest 74 files /
1602 tests passed, check:seo, check:seo:self-test 27/27, check:links,
check:budgets, check:i18n:self-test all green. Website tree clean
after; other lanes' staged work untouched by the pathspec commits
(pre-commit needs /opt/homebrew/bin in PATH for python3.12 over SSH).

**Remaining risks / follow-ups:** Batch 2 pricing-funnel owner
decisions (display-follows-region, bundle at signup, checkout
unavailable upfront), Batch 3 gate enforcement (live budgets/coverage
in CI), Batch 4 design/a11y (theme toggle, AA semantic tokens,
reduced motion), Batch 5 architecture splits. Hardware-guide audit
stamps predate the edit; doc lane may re-stamp.

## 2026-12-25 — Terminal-secret decrypt demotion pinned

**Problem:** Token refresh demotes to the admin-key/open fallback
when the stored terminal secret fails closed on decrypt, but no
scenario pinned the grant shape: a regression presenting the
undecryptable value (or any fabricated secret) as a client
credential would have passed the suite.

**Solution:** Harness pin seeding a ciphertext-shaped undecryptable
secret row (precondition asserted via the fail-closed getter):
push AuthExpired mints exactly once with the fallback body
(label only, no client credentials), retry push syncs, identity
undisturbed. Test-only.

**Commits:** pathspec commit of daemon_tick_tests.rs only, nothing
pushed. Journal appended uncommitted behind records-index drift.

**Test counts:** New test green scoped; mutation killed (secret
error arm presenting a fabricated credential failed the grant-body
assertion), reverted hash-identical.

**Remaining risks / follow-ups:** ServerMigrated post-401 snapshot
retry; missing/disabled config idle states.

## 2026-12-25 — ServerMigrated on post-401 snapshot retry pinned

**Problem:** Migration persist during snapshot recovery was pinned
on the first attempt, but the post-401 retry branch is a separate
persist site: dropping it would leave the terminal connecting to
the old server with a fresh key, repeating expiry recovery against
a migrated endpoint.

**Solution:** Auth mock snapshot endpoint can answer 421
server_migrated; pin asserts one mint, retry over real HTTP,
redirect persisted, stale anchor unmoved, refreshed key retained,
nothing imported. Test-only (mock flag + scenario).

**Commits:** pathspec commit of daemon_tick_tests.rs only, nothing
pushed. Journal appended uncommitted behind records-index drift.

**Test counts:** New test green scoped; mutation killed (retry-branch
persist removed, URL stayed at the mock origin), reverted
hash-identical.

**Remaining risks / follow-ups:** Missing/disabled config idle
tick states remain the last daemon follow-up candidate.

## 2026-12-25 — Settings.update value validation at sync ingest

**Problem:** Hazard/credential keys were refused by the ingest policy, but admitted keys stored values verbatim: garbage `currency.default` re-denominated the store into an unparseable code, negative `credit.max_limit` read as no ceiling at checkout, garbage there blocked credit sales, unknown `tax.rounding_mode` silently fell back, whitespace-padded keys wrote unread rows receipted as applied, and empty `terminal_id` stamped deltas with no origin.

**Solution:** `validated_settings_value` in queue/appliers.rs, run by both dispatchers for policy-admitted keys only (hazard keys keep warn-and-consume): currency keys parse and canonicalise, credit limit must be a non-negative integer (canonicalised), rounding mode must be half_up/truncate, padded keys and empty terminal refuse as permanent Validation. Unknown keys/free text pass verbatim (open namespace; store.logo legitimately large, no invented cap). Origin stamps proper remain the G3 lane — no in-flight work found in log/status.

**Commits:** this slice (see git log, fix(sync) settings values).

**Test counts:** 4 new tests Red-first (all failed pre-fix), queue suite 178 passed, 4 mutations killed (currency, credit-negative, tax, padded-key), rustfmt clean.

**Remaining risks / follow-ups:** generic local batch door can still write garbage typed values locally (replication now refused at peers); bool/enum display keys still fall back silently (fail-safe direction); terminal spoofing beyond empty identity awaits G3 origin stamps.

## 2026-12-25 — Website audit Batches 3+4: gates enforced, design/a11y

**Problem:** Budget/size/coverage gates existed but their live legs ran
nowhere in CI and the size gate could not see worker.ts or
public/admin/*.js; coverage scope excluded account components and the
paddle/midtrans modules. Design/a11y residue: light-theme semantic
colours failed WCAG AA as small text, theme toggle blank in light mode
and reverting on navigation, reduced-motion unhandled, dead
scroll-reveal observer, pricing/download card dialects, sub-44px tap
targets, guides hub orphaned with first-4 related lists, and docs
meta descriptions at 43-92 chars with no floor.

**Solution:** Six parallel lanes, disjoint files, serialized parent
verification/commit (Batch 1 pattern). Live budgets/sizes in dev-ci
and deploy workflows (warning-only preserved, gates.json rows
advisory), size gate widened, coverage widened and enforced in dev-ci
at measured-minus-2 floors. Semantic tokens darkened/brightened to AA
with a contrast-pinning test; theme icon/persistence fixed; carousel
honours reduced motion and focus pause; pricing/download parity,
44px targets, footer guides link with topical related ranking, docs
descriptions expanded to 120-155 with a 110 floor gate for
docs/guide articles. Parent follow-ups closed in-slice: Footer
renderer slug resolution, CheckoutButton/SearchTrigger 44px,
scroll-reveal test deletion.

**Commits:** `e672db5ce` (gates/coverage), `e2e64c528` (AA tokens/
theme/reduced motion), `1f5135a2c` (pricing parity), `c8da0e683`
(tap targets), `b0fa11201` (guides discoverability), `bdadca462`
(descriptions floor). Pathspec, descriptive bodies, nothing pushed.
Journal appended uncommitted.

**Test counts:** Combined tree: check 0 errors; vitest 74 files /
1613 tests passed with coverage lines 89.85 / statements 87.85 /
functions 89.02 / branches 83.21 (floors 87/85/86/80); fresh build +
postbuild, check:seo, check:links, check:budgets, check:sizes,
seo self-test 32/32 green. One suite excluded from the coverage run
only: pricing-tier-parity could not load because another lane had
crates/kasirmu-core/src/workspace_type.rs deleted mid-move (topology
extraction) in the shared checkout — external to this batch, parity
path update belongs to that lane's landing.

**Remaining risks / follow-ups:** Batch 2 pricing-funnel owner
decisions (display-follows-region, bundle at signup, checkout
unavailable upfront), Batch 5 architecture splits (script-controls
lexer, worker dedupe, OTP hook, check-seo corpus, dead code, jsdom).
Visual checks owed: hero badge orange->blue, semantic colour depth,
xl pricing period wrap, header width at md. 75 inert data-reveal
attributes remain. Budgets/sizes still warning-only by design.

## 2026-12-25 — QRIS notification parser: exact-package trust, unambiguous amount, future/dedupe guards

**Problem:** `crates/qris-core/src/notification.rs` trusted notifications too easily for a surface whose parsed amount can auto-confirm a sale in the QRIS dialog (`ui/src/components/QrisQrDisplay.tsx` confirms on exact amount match): package matching was prefix-based (`com.bca.evil` inherited BCA trust), any unknown app posting payment keywords was accepted, a known bank app's promo/balance push parsed as a payment, `extract_amount` took the first Rp figure (balance/fee figures could become the paid amount), `Rp 50,50` parsed as 5050 (100x inflation), future timestamps never expired in `QrisMatchEngine`, and dedupe hashed only package+amount+timestamp so distinct same-amount payments in one millisecond collapsed. Caller context: the Rust parser is reached via the bridge/mobile `simulate_qris_notification` commands; the live Android path is the Kotlin twin `QrisNotificationParser.kt`, which still carries the same prefix/unknown-app/first-figure/fraction flaws and was out of this lane's scope.

**Solution:** Three Red-first slices. (1) Exact package match only (adding `id.co.bca.mybca` and `id.co.bankjatim.mobile` from the Android fixtures), payment keyword also required, provider resolved from package alone. Unknown-app acceptance was removed as the fail-safe default — widening it back is an owner product decision, since any app can post payment text. (2) Amount extraction considers every Rp/IDR figure: `saldo`/`biaya`-labelled figures are set aside (clause-scoped, `saldo masuk` stays a payment phrase), remaining figures must agree on one value or extraction refuses, malformed grouping refuses, and a non-zero sen fraction refuses because whole-rupiah minor units cannot represent it (zero-fraction `50.000,00` stays exact). (3) Match engine returns new `MatchResult::NotYetValid` for timestamps beyond 120s future skew without recording them, dedupe fingerprint includes sender + normalized text, zero history stores nothing, zero sale total never matches. All pre-existing legitimate notification fixtures still parse unchanged.

**Commits:** `e5fd4ab99` fix(qris): notification trust requires exact known package; `3da664f9b` fix(qris): notification amount is unambiguous or refused; `b5f341113` fix(qris): match engine rejects future, dedupes by content. Nothing pushed.

**Test counts:** notification suite 13 -> 23 tests; full qris-core 98 passed / 0 skipped (`test-tdd.sh -p crates/qris-core`), `cargo check -p qris-core` and rustfmt clean. No coverage run (parallel payment lane).

**Remaining risks / follow-ups:** The Kotlin Android parser (`QrisNotificationParser.kt` + listener service) is the live auto-confirm path and needs the same three fixes, including its test that currently expects an unknown bank app to be accepted; the UI confirms on amount alone with no timestamp/dedupe check, so engine guards only help once a caller wires `QrisMatchEngine` in. Negative-signed figures (`-Rp 50.000`) and sender-name extraction remain unhardened. Ambiguous multi-figure notifications now refuse and fall back to manual cashier confirmation by design.

## 2026-12-25 — Payment status mapping, amount preflight, QRIS cross-checks (Coding Agent #1 lane)

**Problem:** Stripe/Square shared one success predicate across authorize/capture/void, so a successful cancel reported `success: false` and a capture still only authorized (`requires_capture`/`APPROVED`) reported `success: true`. No driver preflighted zero/negative charge/refund amounts, and Stripe/Square refunds sent bare minor units in whatever currency the caller stated, to be reinterpreted in the charge currency. A fresh QRIS charge was trusted on `status_code` alone (wrong order/amount or a denied transaction still issued a QR as success) and QRIS `receipt()` returned an amount for a transaction in any state, pending included. The default `sale()` returned a completed sale when authorize succeeded without a transaction id, leaving nothing to capture.

**Solution:** Operation-specific success mapping (authorize: hold or completed; capture: only `succeeded`/`COMPLETED`; void: only `canceled`/`CANCELED`). New terminal `PaymentError::InvalidAmount` plus a shared `require_positive_amount` preflight in every driver, mock included, and in the default `sale()`. Stripe/Square stated-amount refunds fetch the original charge first and refuse a currency mismatch (and an id mismatch) before submitting; Square full refunds reuse that fetch. QRIS charge responses are cross-checked against the request (body verdict, echoed order id, amount, `pending` state; deny/cancel/failure → `Declined`, expire → `Expired`, anything else → `InvalidResponse`) and QRIS receipts require settlement/capture with matching order and IDR. Fixtures that echoed order ids their requests never sent now key their requests to derive those ids, as Midtrans echoes the order it was given. Caller evidence: the one production caller (cloud QRIS endpoint) already rejects `amount_minor <= 0`, so no legitimate zero gateway sale exists.

**Commits:** `2b27e07cf` void/capture mapping, `8a17b814e` amount preflight + refund currency, `88e143c62` QRIS charge/receipt cross-checks, `3c35a72b3` default sale without transaction id. Nothing pushed.

**Test counts:** kasirmu-payment 302 → 324 passed / 0 skipped, Red-first each slice; `cargo check -p kasirmu-payment` and rustfmt clean. No coverage run (parallel qris-core lane).

**Remaining risks / follow-ups:** QRIS order-id sanitisation + 44-char truncation can still collide distinct idempotency keys (needs a hash-suffix design, and the cloud caller already derives keys with this in mind). Breaker recording `Ok(success: false)` declines as success was assessed as gateway-health semantics, not changed. Registry `register` overwrite is documented behaviour, not changed. Stripe/Square authorize/capture/receipt responses are not yet cross-checked for amount/currency/id the way QRIS now is; refund amount exceeding the original is still gateway-guarded.

## 2026-12-25 — Missing/disabled config idle tick states made explicit

**Problem:** Both daemons reported a disabled tick exactly like a
drained clean cycle (no error, pushed/pulled 0), so status could
not distinguish "off by choice" from "backlog synced". Worse, the
HTTP lane collapsed enabled-but-no-`sync_server_url` (and unreadable
config) into that same clean idle, while the PG lane already
refused a clean idle for an incomplete target; and the PG harness
transport override ran even when disabled/incomplete, so "attempt
nothing" was unpinnable through the seam.

**Solution:** New `SyncIdleReason` (`SyncDisabled` /
`PgSyncDisabled`, serialized snake_case) on both daemon statuses,
set only for the deliberate OFF state and cleared on start and on
any error cycle; drained clean is `idle_reason: None` +
`last_error: None` (pinned on both clean harness ticks). HTTP read
phase now classifies before collapsing to `Option<SyncConfig>`:
disabled idles by name, enabled with absent/empty
`sync_server_url` errors naming the setting (PG parity), unreadable
config errors instead of idling. PG enabled-with-missing
host/dbname/user keeps its named-field error; the transport
override is gated on a built config, mirroring HTTP. Four harness
scenarios pin zero push/pull/snapshot calls, anchor untouched,
pending item still pending, and pending_count still reporting the
backlog for disabled and misconfigured states on both lanes.

**Commits:** pathspec commit of daemon.rs, daemon_tick.rs,
daemon_tests.rs, daemon_tick_tests.rs, pg_daemon.rs,
pg_daemon_tests.rs only, nothing pushed. Journal appended
uncommitted behind records-index drift.

**Test counts:** 4 new tests Red-first (idle reason absent, no-URL
clean, PG override attempted pull), Green after; harness 28/28,
read_config_and_pending 4/4, nudge 2/2, pg_daemon_status 2/2
scoped. Four mutations killed (HTTP idle dropped, no-URL refusal
removed, PG override ungated, PG idle dropped), reverted
hash-identical.

**Remaining risks / follow-ups:** UI DTO for `PgDaemonStatus` does
not yet surface `idleReason`; HTTP enabled-no-URL now drives
backoff like other cycle errors (capped, nudge still ticks).

## 2026-12-25 — Website audit Batches 2+5: decisions delegated, all landed

**Problem:** Batch 2 pricing-funnel questions awaited owner decisions
(display locale vs charged region, bundle not purchasable from
pricing, Paddle-unavailable discovered after sign-in, blanket
auto-renew terms, download version hard-coded twice, accent token
yellow in @theme but blue at runtime, theme default ignoring system,
four hero placeholder slides, notify-me copy promising a waitlist).
Batch 5 architecture: script-controls/check-seo monoliths, worker
duplicated auth plumbing with a marketing-side protocol-relative open
redirect, four timeout-less fetches, contact endpoint CORS/truncation,
duplicated OTP cooldown, cast auth payloads, dead probes/wrapper,
jsdom 24.

**Solution:** Owner said "lets do all, decide that for me". Decisions:
display follows charged region (money merged by tierKey, copy stays
locale, A/B global-only); bundle toggle + ?bundle= deep link on
pricing; Paddle-unavailable upfront with contact link; renewal copy
provider-scoped (Terms 1.2, 2026-12-25); accent officially primary
blue, yellow decorative; theme stored-wins else prefers-color-scheme;
download version from package.json, Releases list kept; notify copy
honest; four hero mockups built. Architecture: script-controls lexer
extracted (1051->810), check-seo corpus extracted (1383->1061),
worker deduped/hardened import-free, OTP hook + PasswordResetForm +
payload validation, dead artefacts deleted, jsdom 24->31. Seven
parallel lanes, serialized parent verification/commit; parent
follow-ups closed in-slice (password-policy checker target,
isGuideHub import, retired screenshotComingSoon keys, stale
import-portal.sh comments, terms version bump).

**Commits:** `d3fbaf6b4` pricing funnel, `e798af97f` decisions
copy/theme/accent, `a7a5e808c` hero mockups, `314121286`
script-controls lexer, `7a1adf543` worker hardening, `442bc591d`
auth tidy, `fbd9e7487` check-seo corpus, `deb2b8dba` dead code +
jsdom. Pathspec, descriptive bodies, nothing pushed. Journal
appended uncommitted.

**Test counts:** Combined tree: check 0 errors; vitest 75 files /
1670 tests passed, coverage lines 90.06 / statements 88.15 /
functions 89.64 / branches 84.00 (floors 87/85/86/80); fresh build +
postbuild, check:seo, check:links, check:budgets, check:sizes,
seo self-test 32/32, audit-i18n 572/572 green. pricing-tier-parity
still excluded only because another lane has workspace_type.rs
deleted mid-move (topology extraction) — external, recorded in
Batches 3+4 entry too.

**Remaining risks / follow-ups:** Audit Batches 1-5 all landed.
Visual checks owed: hero mockups at mobile width (topology crowding),
pricing region-flash on hydration, bundle toggle, dark-system first
visit, media-kit duplicate blue swatches. Contact CORS tightening
assumes no cross-origin embedder. public/admin untyped JS and
script-controls evidence/verdict seam are future slices. Budgets/
sizes remain warning-only by design.

## 2026-12-25 — Kotlin QRIS notification parser mirrors Rust strictness

**Problem:** The live Android auto-confirm path (`QrisNotificationParser.kt`
listener -> bus -> UI) kept every flaw the Rust twin
(`crates/qris-core/src/notification.rs`, e5fd4ab99/3da664f9b/b5f341113)
had just closed: prefix package trust (`com.bca.evil` parsed as BCA),
unknown-app acceptance on keywords alone, known-app promos parsed as
payments, provider from text ("pribadi" -> BRI), first-Rp-figure amount
(balance Rp 1.000.000 taken as paid), `Rp 50,50` -> 5050, no dedupe or
future-timestamp guard on the bus.

**Solution:** Kotlin parser now mirrors Rust semantics and test vectors:
exact known-package allowlist (incl. BNI/BSI), payment keyword required,
expanded reject keywords, provider from package alone, amount
unambiguous-or-refused (saldo/biaya-labelled figures set aside
clause-scoped, remaining figures must agree, malformed grouping and
non-zero sen refuse, `50.000,00` exact). Bus drops identical
re-deliveries (package+amount+timestamp+normalized text) and
future timestamps beyond 120s skew. Cross-reference comments in both
twins. DANA fixture aligned to the Rust vector (saldo-labelled figure
refuses; only `saldo masuk` is exempt).

**Test counts:** Red first via kotlinc harness (Gradle unit tests cannot
compile the app without Tauri-CLI-generated `tauri.settings.gradle` /
`tauri.build.gradle.kts` and plugin deps; stubs tried and removed):
11 pass / 8 fail reproducing every flaw, then 19/19 pass after the fix,
re-run immediately before commit. Harness compiles the real parser, bus,
and JUnit test file against a JUnit stub in /tmp.

**Remaining risks / follow-ups:** `QrisQrDisplay.tsx` still confirms on
exact amount equality alone — no TTL/timestamp or unique-code check, so
a delayed same-amount notification from an earlier sale could confirm a
later one. Gradle-runnable unit tests need the Tauri-generated files
present (normal `tauri android` flow), not yet verified in that mode.

## 2026-12-25 — UI QRIS confirm guards (QrisQrDisplay)

Auto-confirm no longer fires on exact amount match alone. A bank push
notification may confirm only when amount matches AND its device
timestamp (`timestamp` from Kotlin, `timestampMs` from Rust/dev-mock)
is at/after the dialog opened for the current reference, no older
than 300s at receipt (aligned with gateway QR `expiresInSecs`), and
not more than 120s in the future (mirrors Rust QrisMatchEngine skew).
Missing/invalid timestamp fails closed to the manual cashier-assert
path, which is unchanged. Content fingerprints
(provider/package/amount/timestamp/rawText/sender) of notifications
that confirmed are kept module-level (FIFO cap 100), so a replayed
notification cannot confirm a second same-amount sale across
remounts. Red first: 5 new guard tests failed (stale-before-open,
future-beyond-skew, missing timestamp, aged past max, replay across
remount) with 22 passing; after the fix 27/27 pass, typecheck and
eslint on touched files clean. Remaining: fingerprint set is
session-only (app restart clears it, window checks still bound
replays); no unique-code/sender binding to the sale exists in the
event shape.

## 2026-12-25 — Arm-matrix slice 2 substituted to transport: unsendable api_key refuses

**Problem:** Slice 2 of the queue/appliers arm-matrix batch found
`queue/appliers.rs` dirty with another lane's in-flight settings
refactor at slice start, so per batch coordination this slice
substituted daemon-adjacent `transport.rs` work. There,
`SyncTransport::try_new` silently dropped a configured api_key
that could not become a bearer header (`if let Ok(val)`), and an
empty configured key built `Bearer ` — an unauthenticated client
riding into a 401 loop that reads as a server problem, against
the constructor's RUST-05 fail-closed claim.

**Solution:** A configured key that is empty or carries
whitespace/control characters (no producer mints one) refuses
construction as `SyncError::Config`, never echoing the key;
header construction failure is likewise a Config refusal.
`None` remains the deliberate unauthenticated local shape.

**Commits:** this slice, pathspec transport.rs + transport_tests.rs
only, nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (empty key constructed Ok), Green
after; transport filter green scoped.

**Remaining risks / follow-ups:** Arm-matrix map and remaining
conflict/partial-rollback cells carry to slices 3-4 once
appliers.rs is clean; a whitespace-padded stored key now refuses
visibly instead of 401-looping, so the settings door should trim
at write time.

## 2026-12-25 — Doc Auditor deferred items executed (all six)

Parallel read-only prep lanes, serialized coordinator edits/commits, nothing
pushed, website/ untouched. Commits: item 3 plans e74b7c641 (C1 earned
archive, acceptance re-run), 142da44bb (docs-restructure archived NOT
earned), 576a6a603 (review-type to records/superseded); item 1 AGENTS stamp
stack 5b5e9a36c (493->367 lines, stamps in records/audits/); item 4
plan-citations gate 3b9db5639 (required, static-gates, pragma counted);
item 5 body keywords eb9c6aa7c (index +97KB/+13%, novel TF terms K32/16/8);
item 2 register census fb5143de9 (H2 17 open/5 partial/99 unmarked
ratchet, ANALYTICS-STAFF stale OPEN corrected) + 2b53fe885 (83 links
root-relative, all resolve); item 6 journal split d7b97fec7 (part 9 ->
9..9h, part 8 tail -> 8b, concatenation byte-identical, both budget
allowlist entries retired). Final HEAD gate scoreboard in the lane report;
cite-lines shows 6 drifted from concurrent code moves, ci-docs-drift 2
website advisory items — both other lanes', not this batch.

## 2026-12-25 — Arm-matrix slice 3 substituted to transport: migration target must be a base URL

**Problem:** `queue/appliers.rs` was still dirty with another
lane's settings refactor at slice start, so this slice again
substituted transport work. `parse_server_migrated` refused a
blank `new_url` but accepted any other string verbatim; the
daemon persists it as `sync_server_url` and sends the bearer
key to whatever it holds, so garbage, a relative path, a
non-http scheme, a hostless or credential-bearing authority, or
a query/fragment suffix overwrote a working server with an
address every later request fails against.

**Solution:** The target must parse as an absolute http(s) base
URL with a host and no userinfo/query/fragment (a reverse-proxy
path prefix stays legitimate); anything else falls through to
the ordinary transport error, keeping the configured server.
The accepted form is canonicalised as `try_new` reads it back.

**Commits:** this slice, pathspec transport.rs + transport_tests.rs
only, nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (`Some("garbage")`), Green after;
parse_server_migrated filter 8/8.

**Remaining risks / follow-ups:** https-to-http downgrade on
migration is not checked (the parser does not know the current
base); arm-matrix conflict/partial cells still await a clean
appliers.rs.

## 2026-12-25 — Arm-matrix batch close: map, slice 4 substituted, remaining cells

**Problem:** The batch mapped pull arms x {valid, drift/refusal,
replay, conflict} against today's pins. Compact map (V=valid,
D=drift/refusal, R=replay/reminted, C=conflict, .=pinned,
x=gap): complete_sale V.D.R. C~ (same sale, different lines
suppressed by effect key, uncompared); stock.adjusted V.D.R.
(no identity by design) C-; product.deleted V.D.R. C~ (delete-
before-create resurrects, producer tombstone follow-up);
product.created V.D.R.C. (same-SKU different payload Conflict);
stock.movement V.D.R. Cx (same id, different delta silent
keep-first); settings V.D.R. (LWW, no version) C-;
finalize_sale V.D.R. Cx (voided/active silently receipted,
void arm disambiguates but finalize does not); refund_sale
V.D.R. Cx (same id, different total silent; absent-sale has no
row to compare); void_sale V.D.R.C.; payment.recorded V.D.R.
Cx (same id/key, different amount silent); unknown V-D.R.C-.
Partial-failure: atomic complete_sale rollback pinned;
envelope arms (stock.adjusted/stock.movement) atomic rollback
unpinned and the LEGACY mirror commits per delta (partial
landing); refund mid-arm rollback unpinned. Page boundary:
items apply independently, poison quarantines and anchor
advances, retryable retains anchor (pinned at daemon level).
All three slices (2-4) found queue/appliers.rs dirty with
another lane's settings refactor at slice start, so per batch
coordination each substituted transport work; the conflict and
partial-rollback cells above remain the queue lane's next
slices once appliers.rs is clean.

**Solution:** Slice 4: the configured `sync_server_url` gets
the same base-URL gate as a migration target — `try_new`
accepted any string, so a garbage stored URL constructed
happily and every request failed to parse, a transport-error
loop reading as server-down. Construction now refuses as
Config (URL never echoed, it may carry credentials) through
one `validated_base_url` shared with `parse_server_migrated`.

**Commits:** slices 2-4 pathspec transport only, nothing
pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (empty URL constructed Ok), Green
after; transport filter 98/98.

**Remaining risks / follow-ups:** finalize-on-voided/active
Conflict, same-identity-different-content for payment/refund/
movement (needs domain-row comparison before the effect-receipt
skip; absent-sale arms have no row, payload-hash territory),
legacy envelope per-delta commit, refund mid-arm rollback pin.

## 2026-12-25 — Payment remainder: order-id collisions, Stripe/Square cross-checks, refund ceiling

**Problem:** QRIS order-id derivation sanitised/truncated idempotency keys lossily, so distinct keys (e.g. bridge split key `att-x:0` vs `att-x0`, or keys differing past char 44) collided onto one Midtrans transaction. Stripe/Square authorize/capture/receipt trusted gateway responses without echo checks (wrong amount/currency/id, unsettled receipt all reported success). Stated refunds above the original charge were submitted and only gateway-guarded.

**Solution:** Clean short QRIS keys keep verbatim `QRIS-<key>` (fixture/in-flight retry compatibility); lossy keys derive `QRIS-<prefix<=27>-<16 hex of SHA-256(domain-separated raw key)>`, a reserved namespace clean keys spelling that shape are also routed out of, so verbatim and hashed ids cannot collide and same-key retries (incl. duplicate resolution) stay stable; SHA-256 implemented locally to avoid churning the shared Cargo.lock for a new dependency, known-answer pinned. Stripe/Square verify authorize amount+currency, capture/void/receipt id, and receipt settled state (`succeeded`/`COMPLETED`), mismatches are `InvalidResponse`. Stated refunds exceeding the original (Stripe: captured `amount_received` when non-zero; Square: original amount) refuse locally as terminal `InvalidAmount` before submitting; full-refund paths already resolve to the original amount.

**Commits:** `a0c849144` order-id collision-proofing, `362af3a89` Stripe/Square cross-checks, `8f4c3b38c` refund ceiling. Nothing pushed.

**Test counts:** Red first each slice (collision reproduced `QRIS-att-x0` for both keys; 10 cross-check tests failed reporting success; both refund-ceiling tests submitted). Full crate 324 → 337 passed / 0 skipped; rustfmt + `cargo check -p kasirmu-payment` clean; no coverage (parallel lanes).

**Remaining risks / follow-ups:** QRIS refund still does not fetch the original, so its ceiling remains gateway-guarded; refund responses (Stripe/Square/QRIS) are not yet cross-checked against the requested refund amount/currency; registry overwrite visibility unchanged (documented behaviour).

## 2026-12-25 — Fourteen drifted citations repointed

**Problem:** check-cite-lines graded 14 drifted at HEAD (grown from the
6 in the deferred-items scoreboard as sync/cli/api lanes moved code).
**Solution:** Each target re-derived by symbol rather than trusting the
checker heuristic (daemon unwrap_or(false) :461 not :426, refund
docstring 1113-1119, serve() Result :490). Same-line edits in 8 files,
verified 458/458 against a HEAD archive plus edits before committing.
**Commits:** aea83cdc0, pathspec-only, nothing pushed. Remaining
working-tree drifts are other lanes in-flight code, not HEAD.

## 2026-12-25 — Unshaped migration-target pin flipped

**Problem:** Full-crate verify after slice 4 failed one test:
`daemon_migration_redirect_persists_an_unshaped_target_pin`
(8d9253c7e), a known-hazard pin whose assertion recorded that
`/not-a-server` was persisted as the sync server and instructed
"Flip to Some(old_url) when new_url is validated; do not delete
this test." Slice 3's base-URL validation is that validation.

**Solution:** Flipped the assertion to the old URL, renamed the
test to `daemon_migration_redirect_refuses_an_unshaped_target`,
and rewrote its doc as the flipped record. The sibling
plain-http downgrade pin still stands — https-only migration
remains open.

**Commits:** this fix-forward, pathspec daemon_tests.rs only,
nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** daemon_migration_redirect filter 3/3.

**Remaining risks / follow-ups:** https downgrade pin;
arm-matrix conflict cells as journaled in the batch close.

## 2026-12-25 — Local settings door validates typed values (shared rule)

**Problem:** Follow-up from `39ce0e182`: the sync receiving door
refused/canonicalised garbage typed `settings.update` values, but the
generic local batch door could still write them locally — peers
refused the replication while local readers saw the garbage
(re-denominated currency, negative `credit.max_limit` reading as no
ceiling, unknown rounding mode falling back silently).

**Solution:** The rule moved to one home — platform-core
`Settings::validated_value` (currency through `foundation::Currency`
on a new acyclic platform-core -> foundation edge; foundation is the
bottom tier and kernel/startup/sync already take it) — enforced in
the tracked funnel canonical body (`set_tracked_in_tx`) that every
generic local door funnels through (bridge batch + single, mobile
single twin, `set_batch_tracked`), pre-flighted batch-wide in the
bridge batch over the values that will land (merged `smtp_config`),
and asked by the sync receiving door through the `kasirmu_core`
facade, so the doors cannot drift. Canonical values return
as-written for audit/replication; the mobile single door now
enqueues as-written too. Unknown keys and large free text
(`store.logo`) pass verbatim, no size cap; hazard-key policy and
ordering unchanged (credential/manager refusals still first, sync
hazard keys still warn-and-consume). Empty `terminal_id` now refuses
locally, reversing the old pins — both shells substitute `"unknown"`
when unprovisioned, so no legitimate write is refused.
`PlatformError::Validation` added; `CoreError` mapping preserves the
Validation kind/field the receiving door always raised.

**Commits:** `eac94b5be` pathspec only, nothing pushed. Journal
appended uncommitted (multi-lane file). One pre-existing stale
Cargo.lock line (kasirmu-plugin -> kasirmu-core from `4e58c0100`)
was isolated out of the commit and left uncommitted.

**Test counts:** Red first at platform-core (4 fail / 1 admit-pass)
and bridge (3 fail); Green after. platform-core lib 501/501, bridge
settings 84/84, sync queue 178/178 (remote_settings 16/16),
kasirmu-core settings 43/43, mobile run_set_setting 6/6 +
`cargo check --all-targets` for mobile/cli/bridge/core/sync,
rustfmt --check on changed files. Six mutations killed (credit
negative check, currency canonicalisation, rounding enum,
padded-key/empty-terminal, unknown-key allow-list, bridge batch
pre-flight). No canonical coverage run (parallel lanes).

**Remaining risks / follow-ups:** typed setters and raw `Settings::set`
(trusted internal lanes: license, topology, provisioning) still write
without the gate by design; bool/enum display keys still fall back
silently (fail-safe direction, unchanged); terminal spoofing beyond
empty identity awaits G3 origin stamps.

## 2026-12-25 — Small remainders: TAX pin, lua label, qris identity/postal/notification

**Problem:** kasirmu-lua mirrored core's TAX-04 ceiling with no drift pin; a mistyped discount `label` coerced (`42` → `"42"`) or degraded while the discount priced; qris-core accepted whitespace-only merchant name/city and postal codes past the EMVCo 10-char tag-61 cap at builder/parse/validate; a signed notification figure (`-Rp 50.000`) parsed as a payment received, and sender extraction recorded amount text (`Rp 50`) as the payer.

**Solution:** lua ceiling made pub and pinned cross-crate in kasirmu-plugin (dev-dependency on kasirmu-core for the pin only; mutation-proven — 999_999 fails the pin); mistyped label drops the whole discount fail-safe, absent/nil/string pinned legitimate; shared `is_valid_merchant_name/city` require real text and shared `is_valid_postal_code` caps at 10 chars across builder+parse+validate; signed Rp/IDR figures (attached `-`/`−`, `Rp -…`, suffix form) poison notification extraction unless labelled balance/fee, spaced dash stays punctuation; sender extraction refuses amount/keyword first tokens. Nothing skipped as intended behaviour.

**Commits:** `4e58c0100` test(plugin) TAX pin, `69f814631` lock line, `0c2b786cc` fix(lua) label, `2466e74df` fix(qris) whitespace identity, `b97ad7fd8` fix(qris) postal cap, `b42f45a87` fix(qris) signed figure + sender. Nothing pushed.

**Test counts:** qris-core 106 passed, kasirmu-lua 97 passed, kasirmu-plugin 245 passed / 1 skipped; cargo check + rustfmt clean on touched files. No coverage (parallel lanes).

**Remaining risks / follow-ups:** Kotlin Android parser twin still needs the signed-figure/sender semantics mirrored; sender blocklist is first-token based, exotic phrasings may still capture non-names (receipt/dedupe pollution only, not amount).

## 2026-12-25 — Arm-matrix batch verification and canonical coverage

**Problem:** Slices 2-4 (all substituted to transport, see
batch close entry) plus the unshaped-pin flip needed full-crate
verification and the exact canonical measurement.

**Solution:** Full crate `CARGO_PROFILE=tdd cargo nextest run
-p platform-sync --no-fail-fast`: first run 717 passed, 1
failed (the unshaped-target hazard pin, flipped as its own
instruction required), 29 skipped; re-run 718 passed, 29
skipped. Canonical measurement twice, sequential, clean
profraw first, dev profile, identical denominators both runs
(HEAD moved b42f45a87 to 6e939c26a across the pair from other
lanes; no platform/sync commit landed between the runs):
platform-sync 5052/8875 = 56.92% lines, regions 7170/12751 =
56.23%, transport.rs 331/608. Against batch-start 5017/8401 =
59.72%: covered +35, denominator +474 — the percentage drop is
concurrent lanes' new/denominator-honest code (slice 1 idle
states, settings local-door eac94b5be, this batch's transport
guards), not lost covered lines. Floor 56.6 still cleared.

**Commits:** 9f728dda5, d0526265a, af0d5fc46, 6086d7649,
pathspec only, nothing pushed. Journal appended uncommitted.

**Test counts:** As above.

**Remaining risks / follow-ups:** Arm-matrix conflict cells
(finalize-on-voided/active, same-identity-different-content
payment/refund/movement, legacy envelope per-delta commit)
await a clean appliers.rs; https migration downgrade pin
stands.

## 2026-12-25 — kasirmu-notification refusal/silent-success audit

**Problem:** Baseline 65.30% (303/464) vs 80 target; surface is inert in shipped binaries (whatsapp-notifications feature off) but email scheduler is live on desktop. Audit found: currency amount_1000 multiplied minor units by 1000 for every currency (USD $500 rendered $50,000 in the widget; overflow saturated); derived Debug printed access token + app secret; blank env credentials and empty app secret accepted; phone validation counted digits anywhere (+abc1234567xyz passed) and echoed the number into logged errors; invalid template/text requests sent verbatim or silently coerced (unknown param type to text, missing currency to IDR/0); 2xx without message id returned Ok(accepted=false) logged as sent; text 429 was not RateLimited so retry never backed off; generic Meta code 100 mislabelled TemplateNotFound; email loop validated recipients inside the send loop so a bad later address re-sent to earlier recipients every poll, duplicates got double reports, recipient emails logged; blank handler phones attempted sends per event; negative stock read Low Stock; mock accepted +62 masking invalid fixtures; handler outside a Tokio runtime panicked into the publisher; webhook verifier accepted bare hex without sha256= prefix.
**Solution:** Nine Red-first slices: exponent-scaled checked amount_1000; redacting Debug + blank-config refusal; strict E.164 with PII-free errors; local InvalidRequest validation (template/language/params/text body) with a local TCP stub Meta server as test seam (cfg(test) base-url); shared response handling (no-id success is Api error, text 429 RateLimited with Retry-After, 132001-only TemplateNotFound, status named in errors, accepted=false logged as warning); email recipients validated/deduped before any send with PII-free errors/logs (dedupe pin mutation-proven); blank phones skip, <=0 out-of-stock, whitespace-collapsed template text, mock mirrors client refusals; no-runtime handler drops with error log; strict sha256=<64hex> webhook grammar and negative currency refusal.
**Commits:** 164323b1e, 4f4d8ea3f, b2ac6d422, 8456253f9, e5a8dd1d3, ab97779a8, bad052073, f38ef1176, 7f1ea6cb5 (nothing pushed).
**Test counts:** 42 baseline -> 62 passed / 0 skipped full crate; cargo check + rustfmt clean; no coverage run (parallel lanes).
**Remaining risks / follow-ups:** Partial SMTP failure or record-timestamp failure still re-sends to already-delivered recipients (needs per-recipient dedup state in kasirmu-core); duplicate sale events duplicate WhatsApp messages (no idempotency key/dedupe in handlers; order+receipt to same phone is by design); semaphore permit held through rate-limit backoff and spawn queue unbounded; retry_after=0 retries immediately, Retry-After HTTP-date form unparsed; message_status pacing values unverified against a real Meta body; mock verify_webhook always true and should_fail only simulates Api errors; currency constructor still falls back to USD exponent for unparseable codes (send path refuses malformed codes, ZZZ-shaped codes pass); http_client builder failure falls back to unbounded client (logged).

## 2026-12-25 — Website follow-ups: gate ratchets, admin types, visual defects

**Problem:** Budgets/sizes warning-only, coverage floors stale,
admin JS untyped, 75 inert data-reveal attrs, nav/footer targets,
pricing-parity suite pointing at pre-extraction workspace_type
path, and unmeasured visual state after Batches 1-5.

**Solution:** Parity repointed to foundation/. Budgets exit 1 on
breach; sizes baseline ratchet (16 files, fail on growth/new
crossing); coverage floors 88/86/87/82; gates.json rows required
plus website-coverage-floors and website-admin-types. Admin JS
under checkJs (616 errors -> 0, duplicate STRINGS key removed),
wired into dev-ci. Headless-Chromium measurement found pricing
390px horizontal scroll (FeatureTable scrollport leaking into
root overflow; [contain:paint] fixes, re-measured docScrollW
390/scrollX 0) and header cluster clipped at 768px (nav now lg,
menu below lg; 768/1024 clean); carousel pills 44px. Residue
sweep: data-reveal gone, nav/footer 44px targets.

**Commits:** `52630bff9` parity path, `b582c408f` gate ratchets,
`d8c4db3af` admin types, `7807a169d` visual defects + residue.
Pathspec, nothing pushed, journal appended uncommitted.

**Test counts:** Full combined verification, no exclusions:
check 0 errors, build prebuild 76 files / 1676 tests, SEO/links/
budgets/sizes/check:admin green, coverage 90.06/88.15/89.64/84.00
above raised floors. Visual passes: hero mockups no overlap,
bundle toggle Rp 750.000, region display settles Rp (brief SSR
flash ~50ms), theme system/stored correct, semantic success
5.91:1, footer guides hrefs correct.

**Remaining:** Pricing hydration flash (accepted, ~50ms),
script-controls evidence/verdict seam, admin JSDoc tightening.

## 2026-12-25 — Kotlin QRIS parser mirrors signed-figure/sender refusal

**Problem:** Rust b42f45a87 closed two holes the Kotlin twin
(da16ff070, the live auto-confirm surface) still had: the amount
regex skipped an attached minus, so "-Rp 50.000" read as a 50.000
payment received; and the Kotlin parser had no sender extraction
at all, so there was nothing to refuse "dari Rp 50.000"-style
amount/keyword text as the payer name.
**Solution:** Red-first with the identical b42f45a87 vectors
(signed test failed 19 pass/1 fail reading 50000; sender test
failed to compile — extractSenderName/senderName did not exist).
extractAmount now flags signed candidates (signed-prefix regex
plus attached-sign check incl. U+2212, same candidate order and
span dedupe as Rust) and poisons extraction unless the figure is
saldo/biaya-labelled; spaced dash stays punctuation. Added
extractSenderName mirroring Rust exactly (dari-candidate regex,
first-token refusal rp/idr/qris/pembayaran/transfer/saldo/dana/
uang/pelanggan, any rp/idr token, 60-char cap) and carry
senderName on ParsedQrisPayment (appended, defaulted null, so
bus/listener construction is unchanged; bus untouched).
**Commits:** 0d827e27d pathspec (parser + test only), nothing
pushed; this journal entry appended uncommitted.
**Test counts:** kotlinc harness /tmp/qris-kt (real parser+bus+
JUnit test vs stub, JDK21/Kotlin1.9.25): 19/19 baseline -> Red
19/20 -> 21/21 green, re-run immediately before commit;
wtree-guard check clean. Gradle not claimed green (Tauri-generated
gradle files absent in this checkout).
**Remaining risks / follow-ups:** senderName is parsed but not yet
consumed downstream (listener logs provider/amount only; bus
dedupe still keys on normalized rawText, which covers sender
text). Kotlin parse() still ignores title (listener folds it into
content) where Rust parses title|text — pre-existing divergence,
documented in the KDoc.

## 2026-12-25 — Snapshot import audit (main-chat sync lane, slice 2)

**Problem:** Anchor-expiry `import_snapshot` (platform/sync/src/lib.rs) was the bulk path not yet audited arm-by-arm. Producer evidence first: both producers (cloud-server sqlite/pg_snapshot_*, pg_transport::fetch_snapshot) select one tenant's rows (`WHERE tenant_id = ?`) with no tenant_id/stock/pin_hash on the wire, from tables carrying UNIQUE(tenant_id, sku) / UNIQUE(tenant_id, username) / PK(id); currency is free TEXT server-side; NULL optionals are omitted but `''` travels as Some(""). Against that, import stored currency verbatim (garbage like `RP` landed; ` idr ` landed uncanonicalised, unlike every queue arm's parse_pull_currency), accepted blank product/user ids as PKs (tax id was already refused), accepted sku/name past the local-door 50/255 caps, last-wins'd duplicate sku/username/tax-id rows within one snapshot (silently picking a price/role/rate and inflating the imported count — a shape only tenant mixing or corruption can produce), stored blank barcodes instead of NULL (local door MSL-45), and wrote malformed/inverted tax validity windows over good local rows (resolver reads unparseable as "does not cover", silently disabling the rate).
**Solution:** Red-first (7 new tests failed, 28 existing/pin tests passed): pre-validation now refuses invalid currency, blank product/user ids, oversize sku/name, and duplicate sku/id/barcode, username/id, and tax-rate id — all-or-nothing before the tx opens, matching the existing blank/negative contract; currency lands canonical (trim+uppercase via foundation::Currency); blank barcodes land NULL and padded ones trimmed; a malformed/inverted tax window is skipped+warned with the local copy kept, matching the tax arm's scope/ceiling/rounding convention. Pins added for already-correct behaviour: empty snapshot deletes nothing (upsert-only), 2000-row catalog imports whole. Mutation-proven: disabling the window guard or the duplicate-sku guard each re-fails its test.
**Commits:** b79b347e4 pathspec (platform/sync/src/lib.rs, lib_tests.rs), nothing pushed. Journal appended uncommitted (shared file).
**Test counts:** import_snapshot 35/35; full platform-sync crate 727 passed / 29 skipped; rustfmt --check clean. No canonical coverage (parallel lanes).
**Remaining risks / follow-ups:** The kasirmu-core mirror (`sync_pull::apply_snapshot`) still lacks these refusals (it skips negative price instead of refusing, and has no currency/duplicate/blank-id/window guards) — outside this slice's file ownership, needs its own slice. Timestamps still land verbatim (producer-legit `''` price_updated_at from the PG arm makes blanket refusal unsafe). Unknown category/store/role FKs still abort the whole import (pinned, fail-closed). No tenant field exists to check, so a mis-scoped producer response is undetectable at import; duplicate-identity refusal is the tripwire. `parse_effective_date` is not exported from kasirmu-core, so the window shape check is mirrored locally.

## 2026-12-25 — Conflict matrix slice 1: finalize_sale on a non-pending sale conflicts

**Problem:** Arm-matrix cell: `finalize_sale` (cloud webhook capture,
`{"sale_id": …}`) on a voided/active sale was silently receipted —
`finalize_sale_in_tx` CASes pending -> completed, matched zero rows,
and the arm returned Ok. `void_sale` already disambiguates its
zero-row branch (completed/pending Conflict, absent/voided benign);
finalize did not.

**Solution:** `apply_finalize_sale_in_tx` mirrors the void arm: CAS,
then probe — completed (effect present) and absent (topology case,
pinned by the out-of-order sweep) stay benign; active/voided/refunded
return permanent Conflict, dead-lettered on first failure, status
untouched, no applied receipt. Both dispatchers (legacy now wraps
the same helper in its own transaction).

**Commits:** this slice, pathspec queue.rs + queue/appliers.rs +
queue_tests.rs only, nothing pushed. Journal appended uncommitted
(multi-lane file; conflict_tests.rs/crdt dirty in another lane,
untouched).

**Test counts:** Red first (legacy voided finalize returned Ok);
finalize_sale filter 3/3, void_of 3/3, out_of_order_sale 1/1.

**Remaining risks / follow-ups:** Same-identity-different-content
cells (stock.movement/refund/payment), complete_sale different
lines, product.deleted tombstone — next slices in this batch.
Payload-hash work (Phase 0 G1 5A) has not landed in platform/sync
(no payload_hash in tree); absent-row arms remain its territory.

## 2026-12-25 — Conflict matrix slice 2: same identity, different content conflicts

**Problem:** `stock.movement` (same id, different delta),
`refund_sale` (same id, different total) and `payment.recorded`
(same id/key, different amount) silently kept the first row: the
effect-receipt skip ran before any comparison, and the arm probes
treated existence as identity (stock insert ON CONFLICT DO NOTHING
legacy / transient UNIQUE atomic). The originator mints each
identity once, so differing content is divergence, not replay.
Payload-hash work (Phase 0 G1 5A) has not landed in platform/sync —
no payload_hash in tree — so domain-row comparison is the mechanism
that aligns with it, not a competing one.

**Solution:** `refund_already_applied`/`payment_already_applied` now
compare sale/total-or-amount/currency (normalised spelling; payment
also method and idempotency key) and return permanent Conflict on
divergence; new `stock_movement_already_applied` compares
item/delta/store, identical rows skip the insert on both
dispatchers. `refuse_conflicting_redelivery` runs the comparison in
`apply_remote_atomic_full` BEFORE the effect-receipt skip (failure
recorded permanent, dead-lettered), so a receipt cannot suppress
divergence. Receipt-path completion for slice 1: a finalize/void
consumed while the sale was absent Conflicts on redelivery if the
sale landed conflicting, and still lands if it landed applicable
(pending/active — status is self-describing, effect still owed).
Absent-sale refund/payment have no domain row to compare: hazard
pins name the payload-hash follow-up (flip to Conflict when it
lands), first credit/tender stands meanwhile.

**Commits:** this slice, pathspec queue.rs + queue/appliers.rs +
queue_tests.rs only, nothing pushed. Journal appended uncommitted
(multi-lane).

**Test counts:** Red first (same-key different-amount payment
returned applied:true); different filter 11/11, receipt 11/11,
replay 18/18.

**Remaining risks / follow-ups:** Self-originated items still skip
at the origin gate before comparison (origin-stamp territory, G3);
absent-sale money divergence awaits payload hash; complete_sale
different-lines and product.deleted tombstone are the next slices.

## 2026-12-25 — website next batch: e2e+axe gate, perf, pricing flash, seams (Website Head Developer lane)

Five parallel lanes, parent-verified combined, pathspec commits, nothing pushed:
- `45b62fe92` script-controls evidence arms extracted (810 -> 489 + 362), pure move, API census identical; factory detector tolerates JSDoc casts.
- `9899d6e9f` admin noImplicitAny ON (244 errors closed JSDoc-only, el() generic); size baseline re-recorded.
- `d15380023` ContactForm/SearchTrigger client:visible; measured marketing 8 KB JS gz / islands 78-88 KB; budgets gain JS chunk + per-page JS rows (homepage 15 KB).
- `467048f26` pricing first paint = charged-region money (dual-render + html[data-region] pre-paint; region key single-owned via define:vars); yearly badge contrast fixed (axe found 3.33:1).
- `ac5acbb15` Playwright e2e + axe gate (23 tests ~3s) in dev-ci post-build, gates.json website-e2e; baseline empty.
Verification: check 0 errors, build suite 76 files/1681 tests, seo/links/budgets/sizes/admin green, e2e 23/23. Follow-up candidate: SearchTrigger vanilla trigger + dynamic import to drop React from docs pages (~80 -> ~16 KB JS gz).

## 2026-12-25 — Conflict matrix slice 3: complete_sale different lines conflict

**Problem:** The ~partial cell: same sale, different `line_items`
was suppressed by the `sale:<id>:deduct` effect key, uncompared.
Producer evidence: `enqueue_sale_outbox_in_tx` mints line_items
from `sale.lines`, so a payload diverging from local `sale_lines`
is divergence, not a replay.

**Solution:** `refuse_conflicting_complete_sale_lines` aggregates
stored and sent lines to sku -> qty maps (split lines aggregating
equal are the same sale) and returns permanent Conflict on
divergence. Wired before the effect-receipt skip
(`refuse_conflicting_redelivery`), in the atomic arm before the
origin guard (covers the conflict-winner path), and in the legacy
arm. No local lines (absent sale / header-only row — snapshot
import carries no sales, settled-here/there pins seed header-only)
means nothing to compare: applies as today, hazard-pinned for the
payload-hash follow-up.

**Commits:** this slice, pathspec queue.rs + queue/appliers.rs +
queue_tests.rs only, nothing pushed. Journal appended uncommitted
(multi-lane).

**Test counts:** Red first (differing redelivery returned
applied:false); complete_sale_same_sale 1/1, complete_sale_differ
2/2 (incl. hazard pin), complete_sale_arm 2/2. One test-list
SIGKILL under parallel-lane load, retry passed.

**Remaining risks / follow-ups:** Absent/header-only differing
lines await payload hash; product.deleted tombstone is slice 4
(design decision, hazard pin).

## 2026-12-25 — Conflict matrix slice 4: product.deleted tombstone hazard pinned

**Problem:** Delete-before-create resurrects (already pinned) and
the mirror was unpinned: `product:<sku>:delete` / `:create` effect
keys make each land once ever per sku — delete -> recreate ->
delete again suppresses both the remote recreate and the second
legitimate delete, leaving a recreated product sellable. Producer
emits `{"sku": …}` only (platform/startup InventorySyncEnqueuer);
no version, no tombstone table. Dropping the effect keys alone
would let a stale delete redelivery kill a legitimate recreate.

**Solution:** Hazard pin naming the design decision needed
(architecture lane): versioned delete payload + tombstone/version
comparison at ingest — resolver already version-LWW, versioned
payload already applies on both arms. No behaviour change in this
slice; forcing a fix without the producer version would trade one
silent divergence for another.

**Commits:** this slice, pathspec queue_tests.rs only, nothing
pushed. Journal appended uncommitted (multi-lane).

**Test counts:** product_delete_recreate 1/1 (pin passes against
current behaviour by design).

**Remaining risks / follow-ups:** Tombstone/versioned-delete
decision; absent-row payload-hash cells (slices 2-3 pins);
self-origin comparison awaits origin stamps (G3).

## 2026-12-25 — kasirmu-logging top findings: sweep scope, silent failures, shutdown, ANSI

**Problem:** Four audit findings in `crates/kasirmu-logging`, each verified
Red before fixing. (1) The retention sweep deleted by bare prefix:
`kasirmu` also removed `kasirmu-backup.db` (Red: 4 files removed where 1
was a log), an empty prefix matched everything past the cutoff, and a
prefix with separators/`..` made the appender write outside the log dir
where no sweep could prune it (Red: `try_init_with_file(dir, "../evil", 30)`
returned `Ok`). (2) Continuous sweep failures were discarded: `read_dir`/
entry/metadata errors were quiet and the writer path dropped the whole
report with `let _ =` (Red: unreadable dir → `SweepReport { removed: 0,
failed: [] }`). (3) Guards lived in a never-dropped static, so buffered
lines were lost on exit and lossy drops were counted nowhere. (4) The text
file subscriber inherited ANSI colour (Red: ESC codes around timestamp and
level in file output) while docs promised stdout+file and the
implementation — and both shells, which add no stdout layer — is file-only
with stdout as fallback.

**Solution:** Four Red-first slices, crate only. (1) Prefix validated at
init (new `LoggingError::InvalidFilePrefix`: non-empty, no separators, no
`..`); sweep removes only regular files named exactly
`<prefix>.YYYY-MM-DD-HH`, the hourly appender shape (tracing-appender 0.2,
no suffix configured). Existing fixtures renamed to that shape. (2)
`SweepReport.failed` carries kind-prefixed failures (`read_dir:`/`entry:`/
`metadata:`/`remove:`; a vanished directory stays quiet); the continuous
path reports on stderr rate-limited to one line per five minutes with
suppressed reports counted — never through `tracing`, it runs on the
worker thread. (3) `shutdown_file_logging()` drains/drops the guards
(workers flush queued lines; Red test pins a queued line surviving and a
post-shutdown line incrementing the counter), stops retention heartbeats
first, and reports the total; `dropped_log_lines()` exposes the lossy
counter, kept apart from the guards so it survives shutdown. Lossy mode is
now explicit in `build_file_writer` — backpressure would block a till
thread on disk I/O. (4) `with_ansi(false)` on both file subscribers
(split into testable builder helpers); crate docs, README and Cargo
description corrected to rolling-file-with-stdout-fallback instead of
adding a tee nobody asked for.

**Commits:** `6574d07e9` sweep scope/prefix validation, `099bd354f`
continuous failure reporting, `5c339111c` shutdown + dropped counter,
`4627f7247` ANSI + doc correction — all pathspec, crate files only,
nothing pushed. Journal appended uncommitted (shared file).

**Test counts:** baseline 60/60; after slices 65, 67, 68, and final
70/70 (`bash scripts/tests/test-tdd.sh -p crates/kasirmu-logging`),
`rustfmt --check --edition 2024` and `cargo check -p kasirmu-logging`
clean, re-run before each commit. Coverage quiet-window honoured
(`llvm-cov` checked before every cargo/test/rustfmt run).

**Remaining risks / follow-ups:** Shells do not call
`shutdown_file_logging()` yet — exit wiring belongs to the shell lanes,
documented in crate docs and README; until then final-moment buffered
lines can still be lost. Next ranked: init atomicity (retention/heartbeat
start before the subscriber is set, so a duplicate-init failure still
sweeps and spawns), the write-probe file (fixed name, best-effort removal,
left behind on failure), `visitor.rs` field formatting, and a config
batch (retention days/prefix/level validation in one place).

## 2026-12-25 — Conflict resolver extremes: malformed envelopes grew without bound; re-stamping destroyed causality

**Problem:** Fuzz-style probing of `platform/sync/src/conflict.rs` and `crdt/` measured five defects. (1) Null sides bypassed the merge dedupe, so self-merging a malformed envelope doubled its null count every round (1 → 3 → 7 → 15 → 31) — a converged pair re-conflicting on one row grew the payload exponentially. (2) Flattening a nested envelope re-serialised and re-parsed every nested side: a 3.6 KB, 100-level nest took ~15.9 ms to merge (depth × payload). (3) `stamp_payload` overwrote an existing `_vector` wholesale — re-stamping with a lower counter regressed this terminal's entry and dropped every peer entry, so the cloud detector would read the push as dominated; `is_stamped` reported a null `_vector` as stamped. (4) `merge_deltas` summed with a saturating i64 fold, so MAX + MAX − MAX read 0 instead of MAX. (5) Empty `movement_id` parsed fine and distinct empty-id movements collapsed into one in the merge.

**Solution:** Red-first (8 failing, 8 pinning tests observed before the fix). Nulls collapse like any duplicate — one null is the whole "no fact" signal the appliers skip, so malformed self-merge reaches a fixed point. Flattening walks references (`collect_envelope_deltas`/`push_stock_side`); recursion is bounded by the JSON parser (~127 levels), past which the payload is the established null side. Stamping merges the vector pointwise (max), salvaging well-formed entries; `is_stamped` requires a well-formed non-empty vector. The delta total sums exactly in i128 and clamps once; empty `movement_id`/`sku` fail closed at parse and empty-id deltas are never collapsed. Deliberately NOT collapsed: a `stock.movement` id repeated with different content — that is divergence for the applier to refuse as a conflict, and first-wins in the resolver would hide it (the queue lane's same-id conflict pins are the authority). Extremes pinned: 100-level and branching nesting, parser-bound collapse at 1000 levels, 5,000-delta envelopes and 5,000-copy collapse, duplicate/empty/non-string movement ids, malformed lamport/version-vector/delta fields (string/float/negative/null/bool/past-ceiling all fail closed, one bad vector entry poisons the whole), u64/i64 ceilings, duplicate JSON keys (last wins in maps, duplicate-field error in the lamport struct), and lexicographic `created_at` (year 9999 wins every LWW, five-digit years sort before it, offset timestamps compare by digits, empty loses) — producer shape is UTC RFC3339-millis, so no clamp was invented.

**Commits:** `59e7904ca` fix + tests, pathspec-only (conflict.rs, conflict_tests.rs, crdt/{push_stamp,delta_mutation} + crdt test files), nothing pushed. Journal appended uncommitted (shared file).

**Test counts:** 15 new tests + 1 updated expectation; scoped `cargo test -p platform-sync --lib -- conflict:: crdt::` 163 passed; `rustfmt --edition 2024 --check` clean on the nine files; pre-commit hook compile of platform-sync passed. Eight mutations (null bypass, duplicate-id collapse, stamp regress, stamp peer-drop, is_stamped presence-only, saturating fold, empty-id collapse, empty-id parse) each killed by its pin. Flatten after the fix: depth-100 nest ~0.11 ms (was ~15.9 ms), branching depth-10 68 KB ~3.0 ms (was ~28.6 ms).

**Remaining risks / follow-ups:** Clock-skew poison is pinned, not bounded — a terminal clocked to year 9999 wins every created-at LWW (unversioned product/settings/fallback) forever; bounding it needs an ingest policy decision. `transport.rs` stamps via `fetch_add(1).saturating_add(1)`, which wraps the atomic counter past u64::MAX back to small values (outside this lane's fence). `SettingsClockStore::save_counter` can regress the persisted counter (its `settings_store_never_regresses` test documents caller responsibility; the store is not wired). `VersionVector` `{"a":0}` compares Equal to `{}` but is not `==` to it (derived Eq vs semantic compare). The typed `delta_mutation` merge remains unadopted, as before.

## 2026-12-25 — Conflict matrix batch close: verification and canonical coverage

**Problem:** Four slices closing the arm-matrix conflict cells
(finalize non-pending, same-identity-different-content,
complete_sale different lines, product.deleted tombstone pin)
needed full-crate verification and the exact canonical measurement.

**Solution:** Full crate `CARGO_PROFILE=tdd cargo nextest run
-p platform-sync --no-fail-fast`: 756 passed, 29 skipped (includes
another lane's then-uncommitted conflict/crdt work, since committed
as 59e7904ca). Canonical measurement twice, sequential, clean
profraw first, dev profile, quiet window, identical denominators
both runs: platform-sync 5387/9591 = 56.17% lines, regions
7689/13832 = 55.59%; queue.rs 657/1258, appliers.rs 1020/1582.
Against 5052/8875 = 56.92%: covered +335, denominator +716 — this
batch's queue/appliers growth is essentially fully covered
(appliers +243 covered / +245 denominator vs the 58.62% snapshot);
the percentage drop and the floor 56.6 NOT clearing in this run is
concurrent lanes' denominator growth across the crate (snapshot
import, settings, conflict/crdt, daemon/lib) outpacing covered
lines, not lost coverage in the touched files. Floor unchanged
per instructions; re-measure when concurrent lanes settle before
treating 56.17 as the ratchet base.

**Commits:** 1205655e3, 49a022ff4, 65bdd83ef, e04fade5c, all
pathspec-only, nothing pushed. Journal appended uncommitted
(multi-lane).

**Test counts:** 756 passed / 29 skipped full crate.

**Remaining risks / follow-ups:** Payload-hash absent-row cells
(refund/payment/complete_sale pins), tombstone/versioned-delete
design decision, self-origin comparison (G3 origin stamps),
floor re-measurement in a settled tree.

## 2026-12-25 — Doc Auditor agenda executed (proceed all)

**Problem:** Stewardship backlog after the audit sweep: cite drift, register
unmarked headings 99/78, retrieval H3/synonyms, gates.json note, manager trio.
**Solution:** Six parallel read-only prep lanes, edits serialized. Cite repoints
19 + 8 (458/458 verified each time); register 123 headings normalized on
in-file evidence only, ratchet 99/78 to 16/38, census H2 19/9 H3 12/3;
claims-only H3 + baked synonyms (index +8.1%, probes 1/10 to 8/10, tests 6/6
Red-first); gates.json register-hygiene note landed once clean; manager review
archived earned, checklist/decisions stay live pending owner rulings; two
repo-root script bugs fixed. Journal part 10 at 1671/2000, not rotated
(headroom above the 100-line trigger; watch within the day).
**Commits:** 608c89aff, 67a59d57b, 9b4dbadef, d1652e5b6, 5b19ada9e,
2ad83cf32, 25ec926d0. Pathspec-only, nothing pushed.

## 2026-12-25 ~12:16 WIB — Canonical coverage checkpoint (Step 3, measurement only)

Protocol per scripts/coverage-floors.json: sequential, quiet-checked before each run (waited out platform-sync/other lanes), `cargo llvm-cov clean --profraw-only` then `cargo llvm-cov -p <crate> --all-features --json --summary-only`, dev profile, twice per crate. HEAD moved 0d827e27d -> c53ac806e during measurement (other lanes); diff over that range touches only kasirmu-plugin among measured crates (8f43caa1c signing, dirty during qris/notification runs, committed after plugin was measured) — plugin figure is pre-signing HEAD 9f4e62458 and needs re-measure. Other four crates unchanged in range, clean at measurement. Both runs identical for every crate (denominators stable within checkpoint).

| crate | lines covered/total | line % | regions % | floor | target | last covered |
|---|---|---|---|---|---|---|
| kasirmu-lua | 416/1216 | 34.21 | 32.56 | unfloored | 85 | 413/859 |
| kasirmu-plugin | 1282/1690 | 75.86 | 73.70 | — | 85 | 1282/1690 |
| kasirmu-payment | 1267/2117 | 59.85 | 57.59 | 76.9 | 90 | 1089/1384 |
| qris-core | 1455/2069 | 70.32 | 64.44 | 77.4 | 90 | 1351/1739 |
| kasirmu-notification | 516/1014 | 50.89 | 47.51 | — | 80 | 303/464 |

Covered lines rose everywhere except plugin (unchanged); percentages fell because denominators expanded again (counted lines incl. in-function comment/spanned regions; per-file totals verified crate-only). Payment/qris now read below their floors on this denominator — floor-vs-method discrepancy for team-leader lane: either re-baseline floors as a recorded act at measured-2 (payment 57.9, qris 68.3, plugin 73.9 after re-measure, notification 48.9 new, lua stays unfloored while denominator moves) or hold floors pending the CI workspace-run method delta already caveated in coverage-floors.json. No floors edited here.

## 2026-12-25 — website iOS claims removed (ADR-79 G7.1, team-leader handoff)
`ba4cec699` pathspec, nothing pushed: installation/welcome docs en/id, download card + requirements + platformIos keys, Android status copy, notify-me allowlist, search keywords, dead PlatformIcon iOS branch. Verified check 0, 76/1681, seo/links/budgets, e2e 23/23, zero iOS in built download pages.

## 2026-12-25 — kasirmu-logging remains batch (init atomicity, probe, visitor, config)

**Problem:** Four remains from the logging audit. (1) Retention sweep + heartbeat spawned before `set_global_default`, so a duplicate init that failed had already deleted old files and leaked a heartbeat thread writing into a dead channel. (2) The writability probe used a fixed filename with truncate+delete (destroying a pre-existing file/symlink target, racing concurrent inits), `to_string_lossy` mangled non-UTF8 log dirs into a different directory, and an empty log_dir probed/wrote in the CWD. (3) `MessageVisitor` (pub, zero production callers) appended string fields unquoted/unescaped — newline/ANSI in a value forged log lines — and printed credential-shaped fields verbatim. (4) Non-UTF8 `RUST_LOG` silently defaulted (`.ok()` collapsed NotUnicode into unset) while unparseable warned; `InvalidLevel` was a dead variant; `retention_days` had no upper bound (absurd values made the sweep cutoff unrepresentable: hourly failure reports, nothing pruned); chrono was a prod dep used only by tests; README said eleven public functions (twelve, four panicking wrappers not six).

**Solution:** Red-first, four commits. `0efcd2270` retention starts only after the subscriber installs; on failure the retainer is stopped and the guard drops — a failed init sweeps nothing and leaks no thread (deliberately reversing the old sweep-even-on-duplicate rationale). `ff4a40c21` unique create-new probe (pid+counter, retry on collision, removes only its own file), Path-verbatim internals via one shared `try_init_file_path` (text/JSON bodies deduplicated), empty log_dir refused as `LogDirUnusable` so or-stdout falls back; APFS rejects non-UTF8 names with EILSEQ, so there the honest outcome is the stdout fallback and never a replacement-char directory (Linux uses the exact dir; test asserts both). `aacf3cac6` visitor quotes/escapes string values, escapes control characters in message/debug renderings, redacts credential-shaped field names (segment match; `token_count` redacts too, accepted) across all record types; documented as no-production-caller. `799216de6` `filter_for_os` warns on non-UTF8 `RUST_LOG`; `MAX_RETENTION_DAYS = 3650` with new `InvalidRetentionDays` refused before anything is created, replacing dead `InvalidLevel`; chrono moved to dev-dependencies (lockfile unchanged); README count/table corrected.

**Commits:** `0efcd2270`, `ff4a40c21`, `aacf3cac6`, `799216de6` — pathspec, nothing pushed. Journal appended uncommitted (shared file).

**Test counts:** 70 → 81 passed / 0 skipped (`test-tdd.sh -p crates/kasirmu-logging`), `cargo check -p kasirmu-logging` and rustfmt clean per slice, wtree-guard clean. Cargo runs waited for llvm-cov quiet except one slice-3 commit whose pre-commit check overlapped a restarted coverage run (noted, no measurement taken here).

**Remaining risks / follow-ups:** Shell exit wiring for `shutdown_file_logging` still belongs to the shell lanes (documented in lib.rs/README, unchanged). Visitor stays public-but-unused; removal is a future API decision if no plain-text channel adopts it. `token_count`-style false-positive redaction is deliberate.

## 2026-12-25 — Legacy CRDT envelope committed per-delta; valid prefix double-counted on retry

**Problem:** The deprecated `apply_remote` mirror opened a fresh transaction per `stock.adjusted` envelope delta (and autocommitted each `stock.movement` row). An envelope whose later delta refused left the valid prefix landed; because `adjust_stock` is not idempotent, the retry re-applied that prefix — measured Red: COFFEE 50 → 60 after a refused envelope, so a successful retry would land +10 twice.

**Solution:** Both legacy envelope arms now run every delta in one transaction, matching the atomic arm: the envelope lands whole or rolls back whole. Two Red-first pins (adjusted: unknown-sku second delta, qty and ledger unchanged; movement: empty-identity second delta, first row absent).

**Commits:** this slice, pathspec-only (queue.rs, queue_tests.rs), nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red observed (60 vs 50); after fix legacy_stock 2/2, envelope 14/14, crdt 98/98 via test-tdd.sh.

**Remaining risks / follow-ups:** `apply_remote` remains a non-production mirror with zero production callers; parity fixes keep it honest for the tests that exercise it, but retiring it is still the cleaner end state.

## 2026-12-25 — Manager campaign and D1–D14 closed, D10-A transferred

**Problem:** Owner ruling closed the manager campaign; D10-A (locations
quota axis inert, option A owed when sync vocabulary next touched) was
tracked only in the decisions plan being closed.
**Solution:** D10-A transferred first to LOCATIONS-QUOTA-AXIS-INERT-01 OPEN
heading in the findings register (census H2 open 19->20, hygiene checker
green). Checklist (86/86 ticked) and decisions archived to _done with
closure notes; done- records archival by ruling per AGENTS 7.4. Inbound
live pointers updated, dated pins left. Plan counts 16 active / 8 backlog /
68 done.
**Commits:** 9aa5daa5b, pathspec-only, nothing pushed. Journal and
api-client.md left for their lanes.

## 2026-12-25 — Refund mid-arm failure rollback pinned

**Problem:** The sale-present refund arm writes refunds/refund_lines/receivable rows before crediting stock line by line, so a mid-arm credit failure (second line naming an unknown SKU) is exactly where a partial refund could survive and poison the retry. No pin covered that boundary.

**Solution:** Pin only, no production change: refused two-line refund leaves stock, refunds row, refund lines, and receipt all absent, and the corrected refund under the same id then lands exactly once. Mutation-proven: swallowing the credit error (`let _ =`) fails the pin; reverted hash-identical.

**Commits:** this slice, pathspec-only (queue_tests.rs), nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** refund_mid_arm 1/1 via test-tdd.sh; mutation run failed as required, green again after revert.

**Remaining risks / follow-ups:** Loyalty/customer-spend reversals remain deliberately non-fatal after the credit; their partial-failure shape is originator parity, not part of this pin.

## 2026-12-25 — Push counter stamping wrapped the persisted clock at u64::MAX

**Problem:** `push_items` stamped `fetch_add(1).saturating_add(1)`: the wire payload saturated at MAX, but the atomic wrapped MAX -> 0, so `last_stamped_counter()` reported 0 and the daemon persisted that rewind to `sync.clock.counter`. After restart every push would classify stale forever — the exact failure the stamping docs warn about. Reachable via a restored/corrupt clock row seeding MAX, which `parse_counter` accepts.

**Solution:** Saturating atomic advance via `fetch_update(|c| Some(c.saturating_add(1)))`, matching `LamportClock::tick` and `VersionVector::increment`; repeated stamps at the ceiling share MAX. Red-first wire test capturing request bodies: seed MAX-1, two items stamp MAX/MAX and last counter stays MAX (Red: Some(0)); normal seed 40 stamps 41/42 as guard.

**Commits:** this slice, pathspec-only (transport.rs, transport_tests.rs), nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** push_stamping_saturates 1/1, transport filter 99/99 via test-tdd.sh.

**Remaining risks / follow-ups:** https->http migration downgrade still needs a policy call and base-URL threading; substring 401/plan classification mirrors in core/desktop remain a drift risk if changed in one door only.

## 2026-12-25 — Core snapshot pull gains the platform-sync import guards

**Problem:** `kasirmu-core sync_pull::apply_snapshot` applied wire rows with none of the guards `platform/sync import_snapshot` gained in b79b347e4, so which door a snapshot arrived through decided whether garbage landed.

**Solution:** Mirrored the policy in `validate_snapshot` (pre-transaction): invalid currency, blank required fields / present-but-blank product/user ids, oversize sku/name, and duplicate sku/id/barcode/tax-id/username/user-id refuse the whole snapshot; currency stores canonical, blank barcode lands NULL, malformed/inverted tax windows skip keeping the local copy. Mirrored, not shared, because wire row shapes differ (optional ids here); foundation `Currency`/`Barcode` primitives are shared, twin comment points at `platform/sync/src/lib.rs`. Negative-price skip and absent-id generation remain deliberate core divergences.

**Commits:** 89e418b62, pathspec-only (sync_pull.rs + sync_pull_tests.rs), nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (4 failing before fail-fast); sync_pull 17/17, sync_client 92/92 via test-tdd.sh; rustfmt --check edition 2024 clean. Mutation-proven: currency guard, canonical spelling, duplicate, blank-id, oversize, blank-barcode, and tax-window mutants each killed (0 passed / 1 failed).

**Remaining risks / follow-ups:** The two appliers can still drift in policy wording; clock-skew poison remains the owner's decision, not implemented.

## 2026-12-25 — modules/settings refusal audit: credential arm of MSL-5 closed

**Problem:** The settings mirror (`SettingsRepository`/`SettingsService`, zero production callers, module registered in startup) wrote deny-listed credential keys in cleartext and read them back — pinned as known hazard MSL-5, with the guard previously declined because platform-core was not a dependency and copying the deny list would create a second source of truth. That premise had expired: kasirmu-core is now a normal dependency (Phase 3 P3.2) and re-exports platform-core's keys module. The mirror also accepted empty/whitespace-padded keys (rows no canonical reader reads; the tracked funnel refuses those shapes), and `SettingItem`'s derived Debug printed the value verbatim.

**Solution:** Three Red-first slices. (1) get/set refuse every deny-listed key via the authoritative `is_secret_setting_key` predicate through the kasirmu-core re-export — no copied list, near-miss spellings fold onto it, refusal names key never value, seeded secret rows do not read back; deliberately stricter than the funnel (its exact-spelling `smtp_config` exception is not replicated). The known-hazard pin flipped into refusal assertions walking the full deny list; README/service/repository docs updated. (2) Empty/padded keys refuse on both doors. (3) `SettingItem` manual Debug redacts the value.

**Commits:** `2da4bc17f`, `2196da8a2`, `1a7d15e2f` (pathspec, nothing pushed).

**Test counts:** modules-settings 23 → 26 passed / 0 skipped; rustfmt + cargo check clean; no coverage (parallel lanes).

**Remaining risks / follow-ups:** MSL-5 permission/ingest-policy/delta-ledger arms remain — wiring this mirror into runtime must route through `platform_core::settings::Settings::set_tracked`. Ranked remains: dead `SettingsError::NotFound` variant; unbounded value size (no cap invented — legitimate JSON configs vary); `SettingItem::new` empty `updated_at` and unvalidated serde shape (zero callers); lifecycle hooks are log-only stubs; typed-value validation (currency/percent/money) lives in the funnel, not this raw mirror, by design.

## 2026-12-25 — Unreadable pg_sync.enabled masqueraded as deliberate OFF

**Problem:** The PG tick read `is_pg_sync_enabled(...).unwrap_or(false)`, so a settings-table failure reported the explicit `PgSyncDisabled` idle state — clean, error-free, indistinguishable from an operator switching sync off — while the backlog grew. Every other settings read in the tick propagates to `read_error`, and the HTTP lane propagates `sync_enabled`.

**Solution:** Propagate with the setting named (`could not read pg_sync.enabled: ...`). Red-first harness pin: settings table dropped, tick attempts no transport, idle_reason None, error names the setting, pending item and anchor untouched (Red: `Some(PgSyncDisabled)`).

**Commits:** this slice, pathspec-only (pg_daemon.rs, pg_daemon_tests.rs), nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** harness_pg_unreadable_enabled 1/1, harness_pg 3/3 via test-tdd.sh.

**Remaining risks / follow-ups:** The password decrypt-failure arm still logs and connects with an empty password by design; `sync_terminal_id` lookup degrades to None deliberately (defence-in-depth filter).

## 2026-12-25 — website search lazy-load, guides TOC/breadcrumb, internal linking
Three lanes, parent-verified, pathspec, nothing pushed: `d9c7d950d` vanilla search trigger + dynamic import (docs JS 82.9 -> 9.6 KB gz, e2e pins no-chunk-before-intent); `e79addb88` guide TOC (details, 3+ headings) + visible breadcrumbs + hub BreadcrumbList; `cc00a5bd5` 14 mirrored en/id bridge links (weakest guides 0->2 inbound). Verified check 0, 76/1678, seo/links/budgets/sizes, e2e 25/25. Follow-up: docs visible breadcrumb (schema exists, layout differs).

## 2026-12-25 — payment refund responses cross-checked, QRIS refund ceiling local

**Problem:** Refund responses were the last un-cross-checked gateway surface: Stripe/Square/QRIS trusted status alone, so a body refunding a different amount/currency, naming another intent/payment/order, or carrying an unrecognised status reported success and booked the echoed amount (Red: 999 booked against a 1000 request on all three drivers); a QRIS non-200 body verdict surfaced as silent Ok(success: false). QRIS was also the only driver whose refund ceiling was purely gateway-guarded (Red: 60000 refund against a 50000 original submitted and succeeded).

**Solution:** `b3c5b3665` verify_refund on all three drivers — stated amount/currency echo exactly (Square always, since full refunds resolve the original first; Stripe/QRIS full refunds check positive amount + linkage, as the gateway refunds the remaining balance), linkage id (`payment_intent`/`payment_id`/order-or-transaction id) matched when echoed, known-status sets only (known non-success stays honest success:false), empty refund id refused, QRIS body verdict classified as an error. `bb021bf88` QRIS refund fetches the original via the status endpoint first: stated amount above gross, non-IDR original, or unsettled/expired/denied/already-refunded original refused locally before submitting (`partial_refund` still allows a further partial); integration fixtures gained status mocks. Ceiling is original gross — cumulative partials are not in the status body, so the gateway still guards the remaining balance, same as Stripe/Square.

**Commits:** `b3c5b3665`, `bb021bf88` (pathspec, nothing pushed).

**Test counts:** kasirmu-payment 337 → 344 passed / 0 skipped (full nextest, tdd profile); refund-filtered 35/35; cargo check + rustfmt clean; wtree-guard DRIFT only on own post-stamp edits (re-verified pre-commit) and other lanes' files (named, untouched).

**Remaining risks / follow-ups:** registry register-overwrite visibility unchanged (documented); breaker decline-as-success deliberate; full-refund remaining-balance amount cannot be echo-checked locally on Stripe/QRIS.

## 2026-12-25 — kasirmu-notification remains: dedupe, backoff, mock honesty

**Problem:** Duplicate sale/stock events duplicated WhatsApp messages (no handler idempotency); the concurrency permit was held through rate-limit backoff sleeps, the spawn queue was unbounded, `Retry-After: 0` retried immediately and the HTTP-date form fell through to the 60s default; the mock webhook verifier always returned true and `should_fail` only simulated `Api`; an unbuildable bounded HTTP client fell back to an unbounded `Client::new()`.

**Solution:** Per-handler bounded FIFO dedupe (256 fingerprints, 10-minute window; sale events key on sale_id + rendered content, StockAdjusted on full content since it has no event id; claim released on failed/unaccepted send so redelivery can retry). Spawn queue capped at 64 with logged drops; semaphore permit now covers the send attempt only; backoff clamped to 1..=60s; `Retry-After` IMF-fixdate parsed (past date = 0, floor applies). Shared `verify_webhook_hmac` for real client and mock (no secret = Config error, blank secret unconfigured); mock gained `with_app_secret` and `set_failure(MockFailure)` for RateLimited/TemplateNotFound/Config variants. HTTP builder failure now refuses sends as Config instead of unbounded fallback. Red first throughout (duplicate sale sent 3 vs 2, queue admitted 74 vs cap 64, backoff elapsed 0ns, HTTP-date defaulted to 60, mock verify Ok(true) without secret; HTTP-client test was compile-Red on the field type change).

**Commits:** `ea4989e5d` dedupe, `54e36a3b3` queue/permit/backoff/Retry-After date, `ad3f497bf` mock honesty, `972dc78ca` HTTP fail-closed. Pathspec only, nothing pushed.

**Test counts:** kasirmu-notification 62 → 71 passed / 0 skipped; rustfmt + cargo check clean; wtree-guard clean.

**Remaining risks / follow-ups:** Per-recipient email dedup on partial SMTP/record failure still needs dedup state in kasirmu-core (cross-lane, deliberately not touched here). `message_status` pacing literal still unverified against a real Meta body — capture one before changing the accepted comparison. Currency constructor: shaped-but-unknown codes (e.g. ZZZ) parse as Currency with exponent-2 default and pass send validation; refusing them needs a known-ISO-code list decision, not a local guess. Dedupe is per-handler-instance and in-memory: a process restart or handler rewire inside the window can still duplicate.

## 2026-12-25 — Platform-sync batch close: verification and canonical coverage

**Problem:** Four slices (legacy envelope single transaction, refund mid-arm rollback pin, push counter saturation, unreadable pg_sync.enabled) needed full-crate verification and the exact canonical measurement.

**Solution:** Full crate `CARGO_PROFILE=tdd cargo nextest run -p platform-sync --no-fail-fast`: 762 passed, 29 skipped. Canonical measurement under the protocol (sequential, clean profraw, dev profile, --all-features): first attempt failed to compile against a concurrent lane's mid-edit envelope work and a second run had two pg_transport failures from that lane's in-flight changes; the two subsequent successful runs are identical — platform-sync 5478/9698 = 56.49% lines, regions 7831/14000 = 55.94%; transport.rs 338/615, pg_daemon.rs 532/1200, queue.rs 668/1277, appliers.rs 1077/1647. Against 5387/9591 = 56.17%: covered +91, denominator +107. Floor 56.6 still not cleared (by 0.11); the measurement includes concurrent lanes' uncommitted envelope/appliers/pg_transport work in the shared tree, so re-measure in a settled tree before ratchet decisions. Floors unchanged.

**Commits:** 3b140261f, e4f464788, f97a2a3e4, d93580234, all pathspec-only, nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** 762 passed / 29 skipped full crate.

**Remaining risks / follow-ups:** https->http migration downgrade policy, payload-hash absent-row cells, tombstone/versioned-delete decision, floor re-measurement settled.

## 2026-12-25 — website docs breadcrumb, axe all-impact gate, check-seo seam
`dcab176da` docs visible breadcrumb + aside labels + next-step CTA contrast fix (axe found 1.25:1); `b2b1dae94` axe gate zero violations any impact + best-practice, 7 routes incl docs article, baseline empty; `634cb260d` check-seo copy checks extracted (1062 -> 906, byte-identical verdicts; worker.ts import-free confirmed untouched). Verified check 0, 76/1679, seo/links/budgets/sizes, e2e 28/28. Nothing pushed. Residue: docs hub breadcrumb+schema (Base layout).

## 2026-12-25 — Invalid stored pg_sync.port silently connected to 5432

**Problem:** The PG tick read the stored port as a string and parsed it at
transport construction with `parse().unwrap_or(5432)`, so a present but
unusable value (`not-a-port`, `0`, `65536`, padded legacy text) silently
connected to 5432 — possibly a different PostgreSQL than configured — and
reported that target's answer as this sync's outcome. The bridge producer
validates 1-65535 trimmed and stores trimmed, so a bad stored value is
legacy/corrupt/direct-written.

**Solution:** Validate in the read phase: absent/cleared keeps the 5432
default, padded valid is trimmed as the producer's validator read it, and
anything else refuses the tick naming `pg_sync.port` with no transport
attempted (harness override included). The config tuple now carries `u16`,
so construction has no parse and no guessed fallback.

**Commits:** this slice, pathspec-only (pg_daemon.rs, pg_daemon_tests.rs),
nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (clean tick, no error naming the setting);
harness_pg_invalid_stored_port 1/1, harness_pg 4/4 via test-tdd.sh.

**Remaining risks / follow-ups:** Whitespace-only host/dbname/user and
whitespace tenant values are the same stored-config shape in sibling reads;
password decrypt demotion remains an owner decision, untouched.

## 2026-12-25 — Whitespace-only PG target fields built a blank transport

**Problem:** The missing-target check tested `is_empty`, so a stored
whitespace-only `pg_sync.host`/`dbname`/`user` (legacy/corrupt/direct-written;
the bridge producer trims and stores trimmed) passed as a configured target
and built a transport aimed at a blank host/database/user, whose connect
failure named none of the settings.

**Solution:** Trim the three fields in the read phase, as the producer's
validator read them: whitespace-only becomes the missing field the existing
refusal names, padded valid values mean the target they name. No transport
attempted on a blank target, harness override included.

**Commits:** this slice, pathspec-only (pg_daemon.rs, pg_daemon_tests.rs),
nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (clean tick, no field named);
harness_pg_whitespace_target 1/1, harness_pg 5/5 via test-tdd.sh.

**Remaining risks / follow-ups:** Whitespace tenant identity in both lanes
is the same shape; HTTP whitespace `sync_server_url` likewise.

## 2026-12-25 — Seventeen drifted citations repointed

**Problem:** check-cite-lines archive-graded 16 drifted + 1 symbol-gone
at HEAD (lanes moving logging/cli/backup/sync code), plus one sales
registration cite that moved mid-sweep.
**Solution:** Every target re-derived by symbol. Two claims rewritten
truthfully: logging hourly rotation has a single file_appender
initialiser (:629) shared by both file paths; MSL-5 credential arm is
closed, known-hazard test replaced by
set_refuses_every_deny_listed_credential_key (:74).
**Commits:** c1c5b3caf pathspec-only, docs index via docs-commit.sh,
verified 458/458 at HEAD archive. Nothing pushed.

## 2026-12-25 — Per-recipient dedup for scheduled report email

**Problem:** `last_report_sent_at` is all-or-nothing: a partial SMTP
failure (recipient 1 accepted, recipient 2 refused) or a failure
recording the final timestamp left the period looking unsent, so every
60s poll re-sent the report to already-delivered recipients until the
whole list succeeded in one pass.

**Solution:** Per-recipient delivery ledger in
`kasirmu-core::export::email_sender`, backed by settings rows keyed
`report_delivery:<period>:<sha256(lowercased address)>` — no migration
(Phase 0 collision), no PII in keys. `delivery_period` reuses the
cadence/timezone period `should_send_scheduled` dedups on; stale
periods are pruned opportunistically. The scheduler validates and
ledger-filters before load/render, records each delivery immediately
after its send and before the next recipient (record-after-send:
at-least-once, one possible duplicate on a crash in the accept/record
window, vs losing the report with record-before-send), and an empty
undelivered remainder closes the period by recording the timestamp
without touching SMTP.

**Commits:** `e34133a5f` fix(notification): dedupe scheduled reports
per recipient (pathspec: email_sender.rs + tests, email_scheduler.rs +
tests). Nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (missing ledger API). Core
`cargo test -p kasirmu-core --lib email_sender` 20/20 (5 new ledger
tests); `cargo test -p kasirmu-notification email_scheduler` 10/10
(partial-failure re-poll, timestamp-record-failure, all-delivered
re-poll end-to-end). Mutation: disabling the ledger filter failed all
3 new scheduler tests; restored green. Full notification crate 73/74
with `handlers::spawn_queue_is_bounded_and_drops_overflow` failing
under load and passing alone (untouched file, timing flake).

**Remaining risks / follow-ups:** The cloud-server Postgres report
loop (`email_pg.rs`) still dedups on the timestamp alone — same
partial-failure hole there, needs the ledger shape in PG settings.
A recipient added mid-period after the timestamp is recorded still
waits for the next period (pre-existing).

## 2026-12-25 — Whitespace licence tenant quarantined every pulled row

**Problem:** Both lanes filtered the licence tenant with `is_empty` only, so
a whitespace-only `license.tenant_id` became the expected pull tenant
verbatim: HTTP rows tenant-mismatched into quarantine while the anchor
advanced, and the PG transport/pull guard scoped to a blank tenant. The
empty value already fell through to the queued work's tenant; whitespace is
that value one spelling over.

**Solution:** Trim before filtering in both chains (licence, then queued
work): whitespace falls through, padded means the tenant it names, no usable
signal stays `None`/`default` as before.

**Commits:** this slice, pathspec-only (pg_daemon.rs, pg_daemon_tests.rs,
daemon_tick.rs, daemon_tick_tests.rs), nothing pushed. Journal appended
uncommitted (multi-lane).

**Test counts:** Red first on the HTTP chain (`Some("   ")`); PG lane
mutation-proven after a concurrent kasirmu-license extraction briefly broke
the workspace manifest (stock 50 vs 60 with the trim removed, hash-identical
revert). whitespace filter 4/4 via test-tdd.sh.

**Remaining risks / follow-ups:** HTTP whitespace `sync_server_url` is the
same stored-config shape in `read_config_and_pending`/`from_settings`.

## 2026-12-25 — Contradictory image-push outcomes resolved last-wins

**Problem:** `parse_batch_outcomes` inserted per-hash verdicts last-wins, so
a garbled batch response naming one hash `rejected` then `stored` removed
its queue row as a success — the one garble shape that did not fail closed.

**Solution:** Contradictory duplicates (one success-class verdict, one not)
resolve to `rejected` in either order; agreeing duplicates, including
`stored`+`duplicate`, keep their verdict.

**Commits:** this slice, pathspec-only (image_push.rs, image_push_tests.rs),
nothing pushed. Journal appended uncommitted (multi-lane).

**Test counts:** Red first (rejected+stored read as success);
batch_outcome 3/3 via test-tdd.sh.

**Remaining risks / follow-ups:** Transport/conflict files were dirty with
envelope work this batch, so their candidate branches were substituted.
