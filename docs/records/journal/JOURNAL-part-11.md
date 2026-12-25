# Engineering Journal - part 11

**Continues [part 10](JOURNAL-part-10.md) from 2026-12-25.** Part 10 was frozen at the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-25; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index, carrying the line-to-part map for the 2026-10-02 split and the reading recipe for legacy `JOURNAL.md:<line>` citations, is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-25 — Journal rotation: part 10 frozen, part 11 opened

**Problem:** Part 10, opened this morning, reached 1,988 lines by
13:02 — 12 lines from the 2,000-line E4 cap, with every lane appending.
**Solution:** Verified pure-append diff (+1,982/-0), froze part 10 with
the sweep stated explicitly in the commit, opened part 11 (not
budget-allowlisted), fixed JOURNAL.md rows (part 10 row was stale at
8 lines). Indexes via docs-commit.sh; api-client.md excluded.
**Commits:** 4a8f1ce70, pathspec-only, nothing pushed. The 1,900-line
pre-commit warning fired on the freeze commit as designed.

## 2026-12-25 — Team-leader lanes consolidated batch (architecture review follow-through)

**Context:** Architecture review + Phase 0 rulings G1-G8 all approved by
Owner ruling 2026-12-25. Slices below ran with journal batching trialled:
entries held and appended once here. All pathspec commits, nothing pushed.

**Hassle fixes:** A `4011b2a36` Tauri beforeDev/BuildCommand `../ui` ->
`../../ui` both shells + `scripts/dev/doctor.sh` (10/10 on Mac).
B `99644987a` `scripts/dev/docs-commit.sh`: dry-run default, HEAD docs
materialized in temp, named docs overlaid, records->docs indexes
regenerated, both `--check` proven, exact pathspec commit printed/executed;
self-test 17/17. D `9060b8130`+`85fdb4e5b` retired unused ui api/client SDK
+ client-type-drift gate as a bundle (19 files, 2,602 deletions; server
contract incl. ADR-66 D5 unchanged). E `d025c90ba` sync serde-default
budget verifier (appliers 9, transport 25, total 34; increase/new file fails).

**Coverage floors:** `63ac3db7a` Critical crates floored measured-2
(payment 76.9, qris-core 77.4, crypto 91.7, sales 89.7, tax 91.5,
currency 94.3), platform-sync 66->56.6 denominator honesty (58.62%
canonical), targets 90/85/80/foundation 97. Re-baselined as recorded act
`d43dbc154` after denominator expansion with covered lines rising:
payment 57.9, qris-core 68.3, notification floored 48.9, plugin floored
60.4 post-signing re-measure twice identical (1324/2121=62.42), lua
unfloored recorded. Targets unchanged; no silent lowering.

**Core ceiling policy E + ratchets:** topology->foundation extraction
`64f788535`, parity `315cd72c4`, baseline `b6dfee7d8` (core 43,457->42,784,
non-db ceiling 13,358->12,682 zero headroom). Shell ratchet `102fa8d76`
(bridge/desktop/mobile commands frozen). Gate wiring `9748d5657`
pre-commit Python probes Homebrew, `4ddd24a58` shell-size + serde-default
required in gates/check/CI, `13a054b9e` ci-pipeline matrix. Licence
extraction slice 1 `2d82d39d6`+`0689d5c8c`: kasirmu-license leaf crate
(pure+HTTP licence, CRL, server_origin, service_health, attestation),
wire-identical errors, core shim preserves call sites; non-db ceiling
12,682->11,859 (-823 banked); db overage attributed separately.

**Phase 0 Wave 1 (7/7):** bundle grant `0d462a74e` Staff
SALES_OVERRIDE_PRICE temporary, revoke with bundle command; reprint
`c0c14c6f8` REPRINT/CETAK ULANG stamp, unprovable tenders omitted;
statutory `b15ffb821`+`c0a6b0cc9` stop declaring, legacy keys deserialize;
LAN `be49e7ad3` cleartext hello removed, terminal binding fail-closed,
trusted-shop declared; ADR-75 `af73d25e2` legacy token write loopback-only,
cloud 403; billing `2555e70c0` policy/declarations, webhook dedup verified
(2 residual gaps queued); checkout-intent `ed9d1b5a5` persist before Snap,
no-intent mint fails safe.

**Phase 0 Wave 2:** LAN desktop `0398fad69`; ADR-73 `83ca46db1` split
marker all four doors, payment-mix decomposed; ADR-78 `7c5f91f0f` stock
payload-hash dedupe mutation-proven (red test swept into concurrent
`e4f464788`, misattributed but in history); envelope v + version stamp
`7b10d8a88` (426 floor enforcement queued); unknown quarantine
`f01f9c2df` legacy log-skip killed, never LWW-wins; settings stamps
`164291a87` per-key origin, concurrent writes converge all tills.
Wave 3 queued: ADR-76/77/64, day-bucket+re-derive with ARCH-01, TOP-PIN,
TENANT-UNIQUE, bundle command+revoke, reprint read path.

**G5-G8 wave:** ADR-79 `c53ac806e` rulings recorded, iOS-out claims,
pilot schema frozen interim; G5.1 `c6b01e8f2` envelope v2 key-id AAD-bound,
reader v1+v2, resumable rewrap; G7.2 `b38ca409b` pilot signing gate
fail-closed on v* tags (+ Android keystore decode bugfix); G8.1
`8f43caa1c` plugin signing required, unsigned dev-mode only. Follow-ups:
license fail-closed `a1e5d71a6` (ciphertext-shaped decrypt failure errors,
never sent as Bearer), signing gate pinned `b98447419` (31+11 mutations).
G6.2 `79cdf0a89` same-date downgrade hole closed Red-first, legacy
tolerance preserved. Queued post-freeze: recovery bundle, kasirpkg v3,
PG incremental series, updater drill.

**ARCH-01 slices 0-1:** `64f550ab4` strict cloud payload contract
(complete/refund/void sale, fixture key-set pins, required-nullable
deserializer) + pure re-derive validator legacy range rule (total <=
subtotal+tax; discounted accepted, above-gross refused), 12 tests.
Decisions: producer enrichment, PG-only materialize, refund-before-sale
retryable, no pilot backfill; drain slices post-freeze.

**Shell shutdown:** `3b2e9aec3` both shells call shutdown_file_logging()
on orderly exit and before exit(1); init Err reported on stderr instead
of discarded (tokio-console subscriber preemption now observable).

## 2026-12-25 — Whitespace sync_server_url reported as missing

**Problem:** The HTTP read phase tested `is_empty`, so an enabled tick
with a whitespace-only stored `sync_server_url` built a config aimed
at a blank target and ran (scripted transport in the harness; in
production a transport-construction refusal that does not name the
setting as missing). The PG lane already trims its target fields.

**Solution:** Trim before the missing check in
`read_config_and_pending`: whitespace-only reports as the missing
setting, no transport attempted; a padded valid URL still means the
target it names (`validated_base_url` trims at construction).

**Commits:** this slice, pathspec-only (daemon.rs,
daemon_tick_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (whitespace ticked clean, `last_error:
None`); http_harness 17/17 via test-tdd.sh.

**Remaining risks / follow-ups:** ADR-78 payload-hash covers merged
stock deltas only (`stock-merge:<sku>:<sha256>` receipt key); the
absent-row refund/payment/complete_sale same-identity hazard pins
stay pinned — no payload-hash mechanism names those effects yet.

## 2026-12-25 — website docs hub breadcrumb, OG cards, funnel fixes
`299978489` docs hub breadcrumb+BreadcrumbList (last surface); `0747aed60` per-article OG cards, 64 guide/docs PNGs via sharp in postbuild, ogImage prop plumbing; `26226db5a` funnel friction: signup OTP clear+refocus, checkout double-submit guard, email normalization + code-step inbox copy en/id, mobile keyboard/16px/44px, region listbox semantics. Verified check 0, 76/1685, seo/links/budgets/sizes, e2e 28/28. Nothing pushed. Funnel findings left: PasswordField iOS zoom/eye toggle, server error localization, Google signup next-drop, signed-out CTA label.

## 2026-12-25 — cloud PG email ledger: per-recipient dedup ported from desktop

**Problem:** Desktop fixed partial-failure re-sends in `e34133a5f`
(per-recipient ledger), but the cloud Postgres loop still deduped on
the `sent_reports` period claim + `last_report_sent_at` alone. A
partial SMTP failure (or timestamp-record failure) released the
claim, and the next poll re-sent the report to already-delivered
recipients; recipients were also parsed inside the send loop, so an
invalid later address stranded earlier deliveries the same way.

**Solution:** Port the ledger shape to PG settings: tenant-scoped
`report_delivery:<period>:<sha256 recipient>:{tenant}` rows built by
core's now-public `delivery_key` (byte-identical shape, no hash
drift), exact-key lookup (never the bare-key fallback, which would
cross tenants), LIKE-escaped prune of the tenant's stale periods.
Recipients validated/deduped and ledger-filtered before claim,
generate, or send; record-after-send per recipient immediately;
empty remainder records only the timestamp, even under a crashed
attempt's standing claim; record failure aborts, lookup failure
errors instead of guessing. The period claim still guards the crash
window, so the at-least-once duplicate window only opens on a
definitive failure that releases the claim.

**Commits:** `486463c1b` pathspec-only (6 files), nothing pushed.
Journal appended uncommitted (shared with other lanes). Also
recording the owed entry for `fc7ed67f6` (originator `create_refund`
currency exact-match: typed parse/canonical storage, spelling-variant
cap/tender/receivable sums, line-currency validation; refund suite
106 passed, 5 mutations killed).

**Test counts:** Red first (17 missing-API compile errors, as
desktop). New: 6 queue-worker tests (parse/dedupe PII-free, key
shape/tenant scope, partial-failure re-poll only undelivered,
timestamp-failure re-poll sends nobody, record-failure abort,
lookup-failure error) + 1 live-PG integration test on a throwaway DB
(tenant isolation, prune scoping incl. underscore-tenant LIKE
escape, all-delivered close without SMTP). Cloud email 23 passed,
core email_sender 20 passed, rustfmt clean, pre-commit cargo-check
passed. Three mutations killed (filter ignores ledger, record error
swallowed, lookup error guessed undelivered), restored
byte-identical.

**Remaining risks / follow-ups:** `send_email` still logs each
recipient address at info level and rebuilds the SMTP transport per
recipient (pre-existing; now called once per recipient). The shared
dev DB currently fails schema apply (`boolean = integer` migration
error, another lane's in-flight work), so the older `sent_reports`
claim integration tests skip there; the ledger test uses a throwaway
DB and ran for real.

## 2026-12-25 — Cross-family push conflict preserves and quarantines

**Problem:** Conflict dispatch keyed on the LOCAL action only, so a
push conflict whose sides named different known actions resolved by
the local strategy: a stock local CRDT-merged a sale/product payload
as a delta and the local row was marked Synced behind the merge
(Red: local Synced, merged winner enqueued). The asymmetry was
pinned deliberately "so a future smarter dispatch has to change it
deliberately".

**Solution:** Entity-family gate (`conflict_entity`): same-family
cross-action pairs still resolve (versioned product.deleted vs
product.updated, void vs complete); cross-family pairs
preserve-and-quarantine in `apply_push_conflict` exactly like
unknown actions, and the resolver refuses on its own too. The
local-only dispatch pin was flipped at equal strength, both
directions.

**Commits:** this slice, pathspec-only (queue.rs, conflict.rs,
conflict_tests.rs, tests/unknown_quarantine.rs), nothing pushed.
Journal appended uncommitted. Transport classification slice
(structured error codes vs substring) was substituted out: the
426 lane holds transport.rs/lib.rs dirty this batch.

**Test counts:** Red first (local Synced behind mismatched merge);
mismatched_known_actions 1/1, conflict:: 102/102 via test-tdd.sh.

**Remaining risks / follow-ups:** finalize_sale vs complete_sale
dispatch asymmetry within the sale family (fallback LWW one way,
status DAG the other) is unchanged; structured-code classification
for 401/403 remains open once transport.rs is clean.

## 2026-12-25 — Doc audit continued: ADR-79/envelope/signing/topology/register/retrieval

**Problem:** Lanes landed ADR-79 G5-G8, envelope v2, licence fail-closed,
signing gate, topology extraction, policy E ceilings, coverage re-baseline;
docs lagged, 3 gates red (cite-lines 11, ci-docs-drift 3, agents-mirrors 1).
**Solution:** Six parallel read-only prep lanes, serialized pathspec commits:
b071b433d cites/cli jobs/CI rows, 23d2576b8 ADR-79 platform claims,
9085f4c67 envelope/signing truth (runbook 8.8 was mislabelling v2 rows
cleartext), a656cdd08 topology/policy-E/coverage + codebase-map regen,
4ffedd15d ARCH-01/G6.2, 2f5b5c714 register closures (census H2 15/12/15,
H3 2/8/38), 89aed35dd length-scaled keyword K (+7.2KB, coverage lookup
gains agent-gates), bd62feb2e plan status refresh.
**Flagged, not falsified:** cli-package job packages unsigned kasir archives
(now attested) vs ADR-79 G7.4 internal-only — owner decision needed.
**Verification:** archive-graded scoreboard green except 1 cite drift
repointed after; nothing pushed.

## 2026-12-25 — Blank image-push API key burned queue attempts

**Problem:** `drain_once` accepted any non-empty stored API key, so
a whitespace-only key rode as a blank bearer, failed against the
server, and burned a queue attempt toward dead-letter for a
configuration problem (Red: attempts 1 after one drain). The sync
transport already refuses such a key at construction; the image
scheduler was the one door without the gate.

**Solution:** Mirror the transport gate: empty or
whitespace/control-bearing key skips the cycle like the no-key
case, attempts untouched, key never logged.

**Commits:** this slice, pathspec-only (image_push.rs,
image_push_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first; image_push:: 15/15 via test-tdd.sh.

**Remaining risks / follow-ups:** batch URL does not trim a
trailing slash on the configured server URL (missing-set fetch
does); env knobs accept 0 (batch/jitter) without bounds.

## 2026-12-25 — website funnel leftovers, sharp dep, audit round 2 fixes
`4df0321bc` PasswordField; `433455ce0` localized server errors (auth-flow), Google next-preservation, CTA label, loading labels; `d4188ea8c` sharp direct devDep. Fresh 4-lane audit then fixes: `1da657ea6` AccountView provider-keyed money + signup locale region + Stripe WIP; `141dd2e6c` sitemap guide hreflang + /og cache; `f84912fc9` tap targets/switcher contrast/ID copy; `18c9a4095` deploy gate parity, form-flow e2e (32 total), og-images pins, coverage floors 89/87/88/83. Verified check 0, 78/1725, coverage exit 0, seo/links/budgets/sizes, e2e 32/32. Nothing pushed. gates.json Specta entry left dirty for its lane.

## 2026-12-25 — Trailing-slash server URL double-slashed image batch

**Problem:** The missing-set fetch trimmed a trailing slash on the
configured `sync_server_url`; the batch POST did not, producing
`//api/v1/images:batch` (Red captured exactly that path) — a strict
router 404s it and every hash burns attempts toward dead-letter
while the nudge against the same config works.

**Solution:** Trim trailing slashes at batch URL construction,
matching the missing-set fetch.

**Commits:** this slice, pathspec-only (image_push.rs,
image_push_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (saw `//api/v1/images:batch`);
image_push:: 16/16 via test-tdd.sh.

**Remaining risks / follow-ups:** env knobs accept 0 without
bounds; structured 401/403 error-code classification still open
(transport_tests.rs held by another lane all batch).

## 2026-12-25 — send_email recipient PII and per-recipient transport rebuild

**Problem:** The follow-up flagged by the PG per-recipient ledger
slice (486463c1b): cloud `send_email` logged each recipient address
at info level (`Report email sent to {recipient}`) and its
invalid-recipient error embedded the address, both landing in logs;
and because the PG loop called `send_email` once per recipient to
record each delivery immediately, the SMTP transport was rebuilt
for every recipient. Parsing also happened inside the send loop,
so an invalid later address could strand earlier deliveries for
non-ledger callers.

**Solution:** Split `build_email_transport` /
`send_email_with_transport` (generic over `AsyncTransport`, so a
stub transport is the test seam) in `apps/cloud-server/src/email.rs`;
`send_email` keeps its signature and delegates. The PG queue worker
builds the transport once for the undelivered remainder and reuses
it per recipient, ledger ordering unchanged. Info logs now carry
position/count only (`sent_log_line`, which takes no address);
errors name `Invalid recipient #n`, never the address; all
recipients parse before the first send; the multipart body is
built once above the loop.

**Commits:** f43aacc9d, pathspec-only (email.rs, email_tests.rs,
email_pg/queue_worker.rs), nothing pushed. Journal appended
uncommitted — part 11 is shared with other lanes this batch.

**Test counts:** Red first (invalid-recipient error leaked the
address). New pins: `sent_log_line` shape, one stub transport
reused across per-recipient and multi-recipient calls (4 deliveries
in order), invalid later recipient rejected before any send.
Mutation-proved all three (log line regaining an address, error
regaining the address, send bypassing the passed transport — each
failed its pin, diff restored byte-identical). Scoped:
`test-tdd.sh -p apps/cloud-server --test email` 27/27,
`--test quota` 18/18, rustfmt --check clean on the three files,
pre-commit hook compile passed.

**Remaining risks / follow-ups:** `quota_detector` still logs the
operator `admin_email` (env-configured, arguably intentional) and
`crates/kasirmu-bridge/src/email.rs` still embeds the recipient in
its invalid-recipient error — both outside this slice's flagged
scope, worth a deliberate decision. No live-SMTP test; reuse is
pinned at the stub-transport seam, not against a real server.

## 2026-12-25 — Journal hygiene correction (doc audit Hour 2)

Three entries above claimed "Commits: this slice" without hashes; the
commits are: whitespace sync_server_url `9cf30df04`, cross-family conflict
`6352edd3d`, blank image-push key `2ac7b77bb`. All 62 hashes cited in
part 11 resolve with matching subjects (spot-checked 15, verified all).

## 2026-12-25 — Refund outbox payload carries canonical currency

**Problem:** `fc7ed67f6` canonicalised what originator `create_refund`
compares, sums, and stores, but `enqueue_refund_outbox_in_tx` still
copied the caller's currency bytes verbatim into the `refund_sale`
payload via `currency_str` (UTF-8 check only): a refund minted
`Currency(*b"usd")` stored `USD` locally and pushed `usd` — header
and lines — to every other terminal.

**Solution:** `currency_str` in `db/offline.rs`, used only by that
producer, now parses the bytes to the typed `Currency` (trim +
`FromStr`, mirroring `canonical_money_currency`) and emits the
canonical code as an owned `String`; garbage bytes refuse as
`Validation` at the producer instead of dead-lettering downstream.
The helper kept its name and the enqueue call sites are untouched:
another lane's sale-payload hunks landed in `offline/enqueue.rs`
mid-slice, so the fix was confined to `offline.rs` +
`refunds_tests.rs` rather than sweeping foreign work into a pathspec
commit.

**Commits:** 7a18d19a6, pathspec-only (offline.rs,
refunds_tests.rs), nothing pushed. Journal appended uncommitted —
part 11 is shared with other lanes this batch.

**Test counts:** Red first:
`refund_outbox_payload_carries_canonical_currency` (header `usd`,
line unit `UsD`) failed with payload header `String("usd")` vs
`String("USD")`. Green after the fix; mutation-proved by reverting
the helper to verbatim bytes (same assertion failed, exit 100, diff
restored). Scoped: `test-tdd.sh -p crates/kasirmu-core --test
refund` 136/136, `--test offline` 160/160, `rustfmt --check
--edition 2024` clean on both files, pre-commit hook compile passed.

**Remaining risks / follow-ups:** The sale outbox
(`enqueue_sale_outbox_in_tx`) and payment outbox take a `currency:
&str` from their callers and were outside this slice's scope; if a
caller can hand them a non-canonical spelling, the same verbatim
push exists there and wants its own slice. No consumer-side change:
appliers already canonicalise on ingest.

## 2026-12-25 — Doc audit Hours 2-3: retrieval, index integrity, stale stamps

**Problem:** Retrieval top-1 acceptable 13/20, H4 headings unindexed,
orphaned claims docs, old-path mentions after moves, 121 docs stamped
<=11-10-26.
**Solution:** `5cb0bed73` claims H4 + sideload mate (+11.4KB, H4 sample
12/60->60/60 in-set), content headings, AGENTS field-tier ranking,
7 old-path repoints, orphan hub, plans/JOURNAL counts, stale-stamp batch
(ADR3 re-stamped, ADR48 Implemented, statutory field, ADR44 path);
`70a161ffd` final cite/adr/checklist truing. Website parity reported to
website lane only (visible id audit stamps highest). Specta pilot not
landed at prep time (untracked plan + dirty implementation).
**Verification:** archive scoreboard green except ci-docs-drift generated
matrix row (agents-mirrors parsed as job) owned by CI lane; nothing pushed.

## 2026-12-25 — finalize_sale joins the sale status DAG dispatch

**Problem:** `conflict_entity` puts `finalize_sale` in the sale
family, but `resolve_conflict` dispatched only
complete/void/refund/`sale.*` to the status DAG; a finalize-LOCAL
conflict fell through to created-at LWW while the same pair with
complete local used the DAG. Direction decided the strategy, and a
newer-but-less-advanced complete beat an older finalize (Red).
Producer evidence: the cloud webhook enqueues `finalize_sale`
`{"sale_id": ...}` as the pending -> completed transition, the same
transition family as complete/void.

**Solution:** `finalize_sale` dispatches to `resolve_sale_lww` like
every other sale transition; dispatch tables/comments trued. The
structured 401/403 error-code classification slice was substituted
out again this batch: `transport_tests.rs` is dirty with another
lane's work at slice start.

**Commits:** this slice, pathspec-only (conflict.rs,
conflict_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (finalize local lost to newer pending);
conflict:: 103/103 via test-tdd.sh.

**Remaining risks / follow-ups:** real producer payloads for
complete/void/finalize carry no `status` field, so the DAG still
does not fire on producer shapes — rank ties fall to version, then
the clock. Deriving implied status from the action name needs care:
`refund_sale` does NOT transition the sale to `refunded` (the sale
stays `completed`), so a blanket action->status map would make a
partial refund outrank a void and discard it. Structured 401/403
classification still open once transport_tests.rs is clean.

## 2026-12-25 — Clock-skew ingest policy: 24h future tolerance, quarantine beyond

**Problem:** Slice 1 (`1cf1c2c3d`) refused garbage `created_at`, but a
parseable far-future stamp (year 9999, +25h) still applied verbatim
into ledger/payment/refund rows ordered by `(created_at, id)`, and a
far-future settings origin stamp (G3.3) won the LWW comparison
against every legitimate later write forever. Producer evidence:
legitimate producers mint `now()` (core RFC3339 millis, SQLite
`strftime`, JS `toISOString()`), so beyond-tolerance future is a
broken or hostile clock, not data. Owner approved a 24h bound,
configurable.

**Solution:** `refuse_far_future_created_at` in
`queue/appliers_validation.rs`, env-configured via
`OZ_SYNC_MAX_FUTURE_SKEW_HOURS` (sync-lane `OZ_` tunable convention
from `OZ_IMG_PUSH_JITTER_*`; parse-or-default so garbage/negative
neither disables the bound nor quarantines everything; explicit `0`
is strict). Payload gate renamed `refuse_implausible_created_at`
(shape + skew) at the stock.movement / payment.recorded /
refund_sale header+lines arms, both dispatchers; settings stamp
gated inside `normalised_stamp`, the one fn both dispatchers stamp
through. Refusal is permanent `Validation` naming `created_at` and
the env knob: dead-lettered on first failure, payload retained,
recoverable by operator requeue after the producer clock or the
tolerance is fixed. Past skew deliberately unbounded (loses LWW on
its own; -10y pinned applying). Offset spellings compare by
instant, not wall-clock digits.

**Commits:** `5e1e2532d`, pathspec-only (queue.rs,
queue/appliers.rs, queue/appliers_validation.rs,
queue_payload_tests.rs), nothing pushed. Journal appended
uncommitted — part 11 is shared with other lanes this batch.

**Test counts:** Red first: both new behaviour tests failed with
`expected Validation, got Ok(())` (+25h movement applied, year-9999
settings write won). Green: `far_future` 2/2, `clock_skew` 2/2
(incl. hostile-skew daemon convergence), `payload_tests` 20/20,
`settings` 30/30, `rustfmt --check --edition 2024` clean on the
four files, pre-commit compile passed. Boundary pinned at the pure
seam (exactly +24h applies, +24h1s refuses, 48h admits +25h, strict
0 refuses +1h, parser defaults). Mutation-proved twice: default
24→1 refused the tolerated +23h case; `>`→`>=` refused the exact
+24h case; both restored.

**Remaining risks / follow-ups:** Push-conflict LWW
(`apply_push_conflict` → `resolve_lww` / version-LWW fallback) is
NOT gated in this slice: a far-future server stamp still wins
there. Gating it breaks three existing fixtures that use a 2030
server stamp as "newer" (`lib_tests.rs` ×1, `pg_daemon_tests.rs`
×2), and pg_daemon was outside this slice's scope — the follow-up
updates those fixtures to a relative stamp and adds the same
preserve-and-quarantine gate before `resolve_conflict`. The pure
resolver stays lexicographic (its pin in `conflict_tests.rs`
stands; ingest is the policy lane). A far-future LOCAL item is
likewise ungated: it is this terminal's own clock, already visible
as its own pending row. Envelope `created_at` on pull arms where
recency does not decide (complete_sale, stock.adjusted, …) remains
ungated by design.

## 2026-12-25 — CI gaps 1,2,4,5,6 closed (deploy safety untouched per owner)

**Problem:** CI review found CLI Build absent from ruleset required
checks, no dependency auditing in CI, Release Bridge required-yet-
push-only ambiguity, no job timeouts, and ops/assets/unified routing
nowhere.
**Solution:** cli-build-gate aggregator ("CLI Build") + ops-validate
(compose parse/installer syntax/manifest) added to ruleset 18285660
(19 -> 21 contexts, verified via gh api); advisory dependency-audit
job (cargo-deny + npm audit website/ui + govulncheck, job-level
continue-on-error, promotion criteria documented) + Dependabot
cargo/npm/gomod/docker; timeout-minutes on every dev-ci job except
northflank-deploy (deliberate) and website deploy; router ops bucket
plus docs bucket widened to .githooks/ and scripts/; Release Bridge
push-only rationale recorded in workflow + ci-pipeline.
**Commits:** 7a7a620dd (+ workflow swept into 5cb0bed73 by another
lane, content intact), 928da4ac8, eaabff9bf, 5efc90edf, ffd1620fc.
Nothing pushed.
**Test counts:** routing 32/32, ci-docs-drift 0 after each slice,
YAML validated, compose stacks parse locally with dummy secrets,
npm audit confirms live findings (advisory-first justified).
**Remaining risks/follow-ups:** dependency-audit promotion after two
clean weeks; ops-validate parses but does not build images.

## 2026-12-25 — Image-push env knobs bounded

**Problem:** `OZ_IMG_PUSH_BATCH` / `OZ_IMG_PUSH_JITTER_MIN|MAX`
accepted any parseable value. Batch 0 peeks `LIMIT 0` every cycle
and the image queue silently never drains; a batch past i64 makes
`peek_push_batch` itself refuse every cycle; jitter 0/0 is a busy
loop against the server; a millisecond typo (300000) sleeps the
scheduler for days. All silent — the scheduler reports alive.

**Solution:** Bounded knobs with the long-standing fallback: absent,
unparseable, or out-of-range values use the default, with a warning
naming the knob when a present value is rejected. Batch 1..=1024
(the 512 KB POST byte cap bounds a sendable batch to ~1024 half-KB
frames, so a larger peek can never be sent); jitter 1..=3600 s each
(spec cadence 60..300, an hour of override room; inverted pairs were
already clamped in `rand_jitter`). Pure `parse_bounded_knob` split
out so bounds are testable without mutating process env.

**Commits:** this slice, pathspec-only (image_push.rs,
image_push_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** mutation-proven (dropping the range check fails
the new pin; restored hash-identical); image_push:: 17/17 via
test-tdd.sh.

**Remaining risks / follow-ups:** the pull-side mirror knobs in
`apps/mobile-tauri/src/image_download.rs` (`OZ_IMG_PULL_*`) have the
same unbounded shape and want the same treatment in that lane.
Structured 401/403 classification still open (transport_tests.rs
dirty all batch so far).

## 2026-12-25 — CRL poll gate no longer freezes on a future stamp

**Problem:** `should_poll_crl` treated any future `CRL_CHECKED_AT`
stamp as fresh (negative age is below every TTL), pinned for a
1-hour skew. Unbounded, that freezes revocation checks for the
whole skew: a stamp written while the clock was set a year ahead
(since corrected, or a future-dated backup restored) blinds the
terminal to a revoked device for a year, silently.

**Solution:** Poll when the stamp is older than the TTL **or**
further in the future than the TTL. Small skew still skips (a
just-written stamp from a clock moments ahead); a successful poll
restamps with the corrected clock and ends the freeze. The old
1-hour pin was flipped at equal strength, with a small-skew pin
kept beside it.

**Commits:** this slice, pathspec-only (daemon_tick.rs,
daemon_tick_tests.rs), nothing pushed. Journal appended
uncommitted.

**Test counts:** Red first (901 s-ahead stamp suppressed polling);
crl filter 7/7 and daemon_tick stamp tests 12/12 via test-tdd.sh.

**Remaining risks / follow-ups:** with a far-future stamp and the
licence server unreachable, the CRL poll retries every tick (fetch
error restamps nothing) — bounded by the 60-120 s daemon cadence,
the same rate the licence status call already makes. Structured
401/403 classification still open (transport_tests.rs dirty).

## 2026-12-25 — website few-hours improvement plan (Hours 1-4)
H1: `dddff79a5` A/B persistence + local events, `c849c41f3` download platform detection, `97b57c71c` signup progress/explainer. H2: `0faa340b1` HPP/opname guides en/id, `3000dc5d2` docs audit sections hidden + path, `a44aec39a` honest FAQ schema, `4d7625f97` download links un-anchored (v0.0.43 unpublished). H3: `b2e6c2af8` account slim prop, `50532efeb` offline docs SW, `dc40a6615` auth service-fault states. H4: `3b02cf08f` visual snapshots (darwin, CI-skip), `f5b3c8d71` coverage scope widened floors 89/87/88/84, `12248f03d` audit artefacts stripped at build + SW lang + privacy log line. Final audit: no critical/major. Verified check 0, 81/1778, e2e 44/44, seo/links/budgets/sizes/admin green. Nothing pushed.

## 2026-12-25 — Push-apply write failures surface as cycle errors

**Problem:** Both daemons applied push outcomes with log-only
failure handling: if marking an accepted item synced (or a rejected
item failed, or applying a conflict resolution) failed locally, the
cycle still reported clean — `last_error` None, `pushed` counted —
while the local row stayed pending behind a server-accepted push.
The outcome-count mismatch already surfaced for exactly this
reason; the write failures beside it did not (Red: dropped
`offline_queue`, Accepted outcome, clean apply).

**Solution:** `apply_push_results` (HTTP) and `apply_push_outcomes`
(PG) collect and return the first apply failure; both tick callers
record it as the cycle error (PG also gains the count-mismatch
error the HTTP lane already returned). Items stay pending and
re-push as duplicate-id replays, unchanged.

**Commits:** this slice, pathspec-only (daemon.rs, daemon_tests.rs,
pg_daemon.rs, pg_daemon_tests.rs), nothing pushed. Journal appended
uncommitted. Structured 401/403 classification substituted out a
fourth time: `transport_tests.rs` dirty with another lane's work at
every slice start this batch.

**Test counts:** Red first on the HTTP lane; both lanes' new pins
2/2 via test-tdd.sh.

**Remaining risks / follow-ups:** structured 401/403 error-code
classification remains the ready slice once transport_tests.rs is
clean; whitespace `sync_terminal_id` is filtered only for empty in
the platform-core getter (a blank identity seeds stamping/origin
comparisons) — that fix belongs in platform-core, outside this
batch's crate.

## 2026-12-25 — Doc audit continue: specta R7, stale-stamp path batch, optimize acceptance

**Problem:** Specta pilot landed against R7 no-codegen record; stale-stamp cohort
path rot; optimize-crates 167/167 archive unearned; CI docs drift around CLI Build.
**Solution:** R7 correction-forward (pilot scope only, currency.ts not deleted);
193 moved-script/dead-path repoints in active plans/specs/decisions, stamp lines
untouched, OZ_* env vars not renamed; claim-surface fixes; cli-package tension
documentation trued (publish-inventory coupling, 25 jobs, ruleset) without deciding
it; optimize-crates acceptance re-run annotated, archive pending blockers named.
**Commits:** 600a207f5, 48ce55aac, pathspec-only, nothing pushed.

## 2026-12-25 — Money arithmetic composition sweep (slice 4)

**Problem:** Audited discount/tax/tip composition, split-tender
remainder, refund reversal and loyalty truncation end-to-end.
Composition identity holds (`total == subtotal - discount + exclusive
tax + tip + service`, tax per line on gross line totals, inclusive tax
extracted not added, tip/service outside the tax basis, promotions on
goods only, split excess only as cash change) and is now pinned. Three
real defects: loyalty reversal rounded per refund, so a full refund in
pieces undershot the award (3 pts, 10%+10%+80% reversed 2); a negative
refund total / non-positive line qty was refused only by schema CHECKs
as a raw DB error; the promotion clamp panicked on a negative payable
past a misconfigured negative `min_order_minor`.

**Solution:** Cumulative loyalty reversal — round the cumulative
refunded share (`SUM(refunds)`, both callers record the row first) and
deduct the delta, pure math extracted to
`foundation::loyalty_reversal_delta`; typed sign/qty refund door guard
plus checked qty aggregation; promotion clamp fails closed at 0 and
BXGY qty aggregation saturates. Db core-size ceiling +16 with
attribution (pure math extracted first; the DB read and door guard
cannot leave `db/`). Tax-on-gross (discount does not move the tax
basis) is documented product policy, flagged not changed; ADR-76
loyalty denomination remains post-freeze Wave 3.

**Commits:** this slice, pathspec-only, nothing pushed. Journal
appended uncommitted (shared with other lanes).

**Test counts:** Red first (loyalty 1 pt survived a full refund; promo
clamp panic; refund guard DB-CHECK error). New: cumulative reversal,
negative-refund door, qty overflow, promo clamp/BXGY, foundation delta,
2 composition identity pins. Scoped: loyalty 102, refunds 90,
compute_tax 22, promotion_engine 40, foundation loyalty 17. Four
mutations killed (cumulative->per-refund, clamp, refund guard, tax
HalfUp->truncate), restored byte-identical.

**Remaining risks / follow-ups:** CRM lifetime-spend base-currency
reversal still rounds per refund (same undershoot shape, clamped at
zero); refund per-line ceiling grants +1 minor per partial refund;
`Sale::from_cart` keeps catalogue `unit_price` beside overridden
`line_total` (foundation/sales.rs was another lane's dirty file).

## 2026-12-25 — Image-pull env knobs bounded (push mirror)

**Problem:** `OZ_IMG_PULL_*` in `apps/mobile-tauri/src/image_download.rs`
accepted any parseable value (the follow-up the image-push knob entry
named). Cycle cap 0 downloads nothing every cycle and the cache
silently never fills; max-in-flight 0 stalls the download semaphore
forever; budget 0 evicts the whole cache every cycle; jitter 0/0 is a
busy loop and a millisecond typo sleeps for days. Separately,
`rand_jitter(300, 60)` panicked the scheduler task (`gen_range` on an
empty range) where image-push already swapped inverted pairs.

**Solution:** Same bounded-knob gate as image-push: absent,
unparseable, or out-of-range values use the default with a warning
naming the knob. Jitter 1..=3600 s, cycle cap 1..=1024, in-flight
1..=32, budget 1 MiB..=16 GiB. `rand_jitter` swaps an inverted pair.
Pure `parse_bounded_knob` split out for env-free testing. Structured
401/403 classification deferred again: `transport_tests.rs` still
dirty (staged+unstaged) with another lane's work at slice start.

**Commits:** this slice, pathspec-only (image_download.rs,
image_download_tests.rs), nothing pushed. Journal appended
uncommitted.

**Test counts:** Red first (parser missing; inverted-jitter panic by
construction), mutation-proven (dropping the range check fails the
pin; restored hash-identical); image_download 12/12 via test-tdd.sh.

**Remaining risks / follow-ups:** whitespace `sync_terminal_id`
getter; structured 401/403 classification once transport_tests.rs is
clean.

## 2026-12-25 — Owner tensions decided: D-CLI + D-PLATFORM (ADR-79 §4)

**Problem:** cli-package published unsigned kasir archives against G7.4;
macOS/Linux pilot status contradicted itself across docs. The owner
delegated: "you decide it".
**Decision:** D-CLI — G7.4 stands, cli-package is internal workflow
artifacts only (internal-cli-*), release-publish neither needs nor
downloads it, inventory gates enforce zero kasir assets in the release.
D-PLATFORM — pilot-promised: Windows (production-ready), macOS
signed+notarized, Android tablet signed APK sideload/closed; Linux
built/published operator-only, no pilot promise; iOS out; CLI unpublished.
**Commits:** 6bc73e248 (12 files incl. release.yml + verifier comment),
0c2ec0ba3 cite repoint. Gates: docs/records index, cite-lines 456/456,
ci-docs-drift 0, mirrors, docs-budget, release-workflow verifier green
in-repo. Nothing pushed. Website canonical line handed to website lane.

## 2026-12-25 — Whitespace sync_terminal_id reads as unpaired

**Problem:** `Settings::get_sync_terminal_id` (platform-core) filtered
with `is_empty` only, so a whitespace-only stored row was presented
as the terminal identity — origin stamps and client-credentials
minting carried a blank terminal that can never match the paired id.
Same stored-config shape as the pg_sync target fields.

**Solution:** Trim before the missing check: whitespace means "not
paired" (`None`), a padded id means the id it names. Getter-side, so
legacy rows are covered; the kasirmu-core shim delegates here.

**Commits:** this slice, pathspec-only (platform/core settings
typed.rs, tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (`Some("   ")`), mutation-proven (dropping
the trim fails the pin; restored hash-identical); settings:: 180/180
via test-tdd.sh.

**Remaining risks / follow-ups:** structured 401/403 classification
still blocked on dirty transport_tests.rs.

## 2026-12-25 — Structured error codes decide 401/403 classification

**Problem:** 401/403 classification substring-matched the whole body.
`{"error":"invalid_admin_key"}` fell through to AuthExpired, so a
refresh could overwrite a wrong credential; a `message` mentioning
token_expired flipped an invalid_token verdict to expired; prose
plan_required in a 403 message made an unrelated 403 terminal
PlanRequired. Deferred several batches while transport_tests.rs was
dirty with another lane's work; it was clean at this slice start.

**Solution:** Parse the structured `{"error":"<code>"}` field
(producer shape: cloud plan_required/upgrade_required, licence
invalid_admin_key). When present it decides: token_expired →
AuthExpired, any other 401 code → AuthInvalid, plan_required →
terminal only as the code. Bodies with no structured code (older
servers/proxies) keep the legacy substring reading, preserving the
bare-401 recovery behaviour. All three call sites (push/pull/
snapshot) share `is_plan_required`.

**Commits:** this slice, pathspec-only (transport.rs,
transport_tests.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first, mutation-proven (disabling structured
parsing fails the pin; restored hash-identical); transport:: 94/94
via test-tdd.sh. One verification attempt was blocked by a
concurrent kasirmu-export extraction breaking compilation; retried
after it landed, untouched.

**Remaining risks / follow-ups:** daemon/pg_daemon/image_push
uncovered branches; https→http migration and password-decrypt
demotion remain owner decisions.

## 2026-12-25 — Empty pull page with a cursor surfaces the stall

**Problem:** An empty HTTP pull page carrying a `next_cursor` (a
garbled page — the producer only emits a cursor when a full
500-item page overflowed) skipped the apply/anchor block, so the
anchor never moved, every cycle re-pulled the same empty page, and
the cycle reported clean: a silent pull livelock.

**Solution:** Surface it as the cycle error naming the empty page,
anchor retained for retry. Non-empty pages and empty pages without
a cursor are unchanged.

**Commits:** this slice, pathspec-only (daemon_tick.rs,
daemon_tick_tests.rs), nothing pushed. Journal appended
uncommitted.

**Test counts:** Red first (clean cycle, no error), mutation-proven
(disabling the check fails the pin; restored hash-identical);
http_harness 18/18 via test-tdd.sh.

**Remaining risks / follow-ups:** PG lane cursor-stall already
pinned; https→http migration and password-decrypt demotion remain
owner decisions.

## 2026-12-25 — Push-conflict LWW clock gate: far-future server stamp quarantines

**Problem:** The 24h future-skew ingest gate (`5e1e2532d`) deliberately
left push-conflict resolution ungated: a far-future server stamp still
won there. `sale.create` with no `status`/`version` falls through the
sale DAG and version LWW to created-at LWW, so such a stamp won
against every legitimate later write forever and marked the local row
resolved behind it. Three fixtures used a fixed 2030 server stamp as
"newer" (`lib_tests.rs` ×1, `pg_daemon_tests.rs` ×2).

**Solution:** `apply_push_conflict` preserve-and-quarantines before
`resolve_conflict`, reusing `refuse_far_future_created_at` (same bound,
same `OZ_SYNC_MAX_FUTURE_SKEW_HOURS` knob): local stays pending, the
server item dead-letters on first failure with payload retained and a
reason naming the skew and the knob, recoverable by operator requeue
— the unknown-action shape. Gate is before dispatch, so a version-LWW
winner carrying a far-future stamp quarantines too; the stamp is the
broken/hostile-clock signal whichever field would have decided. A
far-future LOCAL stamp stays ungated (own clock, visible pending row);
the pure resolver stays lexicographic. All three 2030 fixtures become
relative `now + 1h` stamps within tolerance (`pg_daemon_tests.rs` was
clean at slice start, minimal fixture edits only).

**Commits:** `b3be5883d`, pathspec-only (queue.rs, lib_tests.rs,
pg_daemon_tests.rs), nothing pushed. The regression test in
queue_tests.rs was swept into `d7d15ce4e` by a concurrent citations
pathspec commit before this slice committed; content verified intact
there. Journal appended uncommitted — part 11 is shared.

**Test counts:** Red first: +25h server stamp resolved the conflict
(local Synced, expected Pending). Green: `apply_push_conflict` 3/3,
`conflict_uses_shared_resolver` 2/2, harness conflict outcome 1/1,
`conflict` 131/131, `far_future` 3/3, `clock_skew` 2/2 via
test-tdd.sh; rustfmt --check clean on the four files; pre-commit
compile passed. Mutation-proved twice, both restored: gate reading
the local stamp instead of the server stamp failed the pin (local
Synced); quarantine budget 1→3 failed the dead-letter assertion.
Two verification attempts were blocked by concurrent lanes breaking
compilation (transport is_plan_required in flight, kasirmu-export
extraction); retried after each landed, untouched.

**Remaining risks / follow-ups:** A quarantined server item
re-presents on every push cycle of the preserved local row
(re-recording the failure) until operator requeue, clock fix, or
tolerance raise — same shape as the unknown-action gate, visible by
design. An unparseable server stamp is not this gate's refusal (it
cannot be proven future); the lexicographic resolver pin stands.
Envelope `created_at` on pull arms where recency does not decide
remains ungated by design, as recorded in the ingest slice.

## 2026-12-25 — Doc audit continue: Paddle disabled docs, oz batch, pin bounds

**Problem:** go-live/runbook still framed Paddle as unconditional boot
requirement with no Midtrans env; unified healthcheck failed the
container in declared disabled mode; ~320 present-tense oz names in
live docs; past-EOF pins ungraded; deferred index §43 duplicated.
**Solution:** healthcheck skips Paddle gate when enabled=false
(Red-first, 22/22); go-live/runbook/DEPLOY/env.example trued to
disabled mode + canonical Midtrans map; oz 2a batch (vps-migration,
dead crate paths, canonical domains; OZ_* env and records untouched);
check-cite-lines OUT-OF-RANGE bounds grading (self-test 13/13);
deferred §46 renumber + re-measures; register ARCH-01 progress and
LOCATIONS trigger-due notes; export extraction landed mid-run so
codebase-map/ARCHITECTURE trued to 20 crates/43 packages.
**Commits:** 81afbb67c, 5cab06ec9, 9f59e318d. Nothing pushed.

## 2026-12-25 — Sale/payment outbox payloads carry canonical currency

**Problem:** The refund producer canonicalises its payload currency
(`7a18d19a6`), but `enqueue_sale_outbox_in_tx` and
`enqueue_payment_recorded_outbox_in_tx` took a caller `currency: &str`
and copied the spelling verbatim: a sale minted `Currency(*b"usd")`
pushed `usd` in both `complete_sale` and `payment.recorded`, and
garbage bytes (`U1D`) settled locally only to dead-letter on every
other terminal. Both settlement doors (checkout, shortfall-resolved)
handed the producers the raw `from_utf8(&sale.currency.0)` spelling.

**Solution:** Parity with the refund producer. The sale producer drops
the `&str` parameter and derives the typed `Currency` from the sale
itself; the payment producer takes the typed `Currency`. Both route
through `currency_str` in `db/offline.rs` (doc generalised to all
three producers), so payloads leave canonical and garbage refuses as
`Validation` inside the settlement transaction, rolling the sale back
whole. Net-zero core production lines (40501/40501 ceiling held):
the dropped parameter pays for the canonicalisation line.

**Commits:** c1cfab48a, pathspec-only (offline/enqueue.rs, offline.rs,
sales_checkout.rs, sales_lifecycle.rs, sales_lifecycle_tests.rs),
nothing pushed. Journal appended uncommitted — part 11 is shared.

**Test counts:** Red first: both doors pushed `usd`/`UsD` verbatim;
garbage `U1D` checkout returned Ok. Green: canonical 3/3 (incl. the
refund pin), garbage 1/1, sales_lifecycle 20/20, sales_checkout
29/29, offline 160/160, refund 139/139, rustfmt clean, core-size
ceiling held, pre-commit compile passed. Mutation-proved both
producers independently (verbatim-bytes mutation failed the
`complete_sale` pin, then the `payment.recorded` pin; restored).

**Remaining risks / follow-ups:** Local `sales`/`payments` rows and
the audit payload still store the caller's spelling (`cur_str` in
both doors) — payload canonical, local row not, the mirror of the
pre-`fc7ed67f6` refund state; wants its own slice if local spelling
matters. The legacy `SaleSyncEnqueuer` lane still emits
`event.currency` (a `String` minted lossily in the bridge) verbatim;
typing that event is a wider change. No consumer-side change.

## 2026-12-25 — website revised 5-hour plan (H1-H5)
H1 `02e5a03f5` Snap landings + single-flight checkout, `8c4e25e86` account edge states. H2 `af9132c99` account deferred chunk (88.95->85.23 KB gz). H3 `c267315d2` keyboard/SR, `38cb28645` ID copy sweep, `ba01f643e` pin. H4 `4a0414c8e` QRIS warung section + Android claim fix, `ca19e7700` troubleshooting docs. H5 `f6cbbaef3` worker re-audit (@everyone ping, spoofed XFF), `8b48d605c` bounded SW caches + update prompt. Final sweep no critical/major. Verified check 0, 1810 tests, e2e 54/54, gates green. Nothing pushed.


## 2026-12-25 — platform-sync coverage batch: ranked uncovered map

**Problem:** Canonical 5737/10252 = 55.96% vs floor 56.6 (~+66 covered
needed). Full (non-summary) llvm-cov JSON generated under canonical
protocol at HEAD d20521e13: 5739/10254 = 55.97%, regions 55.23%.
Per-file: pg_daemon 569/1251, queue 720/1354, daemon_tick 710/1266,
lib 486/945, daemon 295/734, pg_transport 492/886, transport 373/653,
image_push 204/468, conflict 214/361; applier sub-files 92-99%.

**Solution:** Ranked reachable clusters (spanned lines incl. in-region
comments): (1) daemon_tick transport-construction fail-closed, both
phases (~25, invalid bearer key in settings, no override);
(2) image_push drain failure matrix via axum mock — missing file,
non-JSON batch success, HTTP 500 batch, non-JSON missing-set (~30);
(3) daemon prune task cycle (~20, extract prune_once, archive
semantics); (4) daemon apply_push_results duplicate/genuine-rejection
arms via scripted tick (~20). Deferred: RealLicenceSource network
body (daemon_tick 885-930, needs real licence server shape),
pg_transport real-PG bodies (ignored suite), legacy
queue::apply_remote mirror + SyncEngine::run_sync_cycle (no shipped
caller — covering them would be padding), spawn_blocking panic arms
(unreachable without fault injection), start/stop grace timeouts.

**Remaining risks / follow-ups:** queue/appliers.rs reads 0/526 in
the JSON although the file is a 76-line re-export shim: 45 functions
from a pre-split crate hash (kBHjiqfCT6E) sit in the shared
llvm-cov-target as stale objects and inflate the denominator by 526
unreachable lines. Protocol clean is profraw-only, so this batch
measures with the phantom included for comparability and does not
clean the shared target unilaterally; a one-off full llvm-cov clean
in a quiet window (owner/coordinator decision) would remove it and
move the percentage without any test change — floor decisions should
know which denominator they were made against.

## 2026-12-25 — Revised 5-hour plan consolidation (H1–H4; H5 journal)

**H1 — audit specta:** `0f6f20499` migrated the six audit commands to
the specta registry in both shells (desktop 21 / tablet 20),
dispatched ahead of the legacy handler list; bridge DTOs/args derive
`specta::Type` same-line, hand interfaces in `ui/src/api/audit.ts`
deleted in favour of the generated serialize/deserialize shapes, wire
payloads unchanged. Shell ceilings +6/+6 absorb exactly the specta
attribute lines, attributed in the baseline; no ipc-parity allowlist
entry named an audit command.

**H2 — customers, MoneyDto, products:** `ecd8f0bee` migrated the seven
customer commands (desktop 28 / tablet 27), same-line derives, hand
interfaces deleted, optional limit/offset now cross as explicit null;
shell ceilings +7/+7 attributed. `91124d75a` deduped the five
identical bridge `MoneyDto` definitions (products, product_variants,
receivables, payables, hardware) into the one
`kasirmu_bridge::money::MoneyDto`, wire-identical with both
`minor_units`/`minorUnits` deserialize spellings kept; bridge ceiling
ratcheted down 26768→26726. `9d5de6665` migrated fourteen product
commands per shell (desktop 42 / tablet 41) on the shared MoneyDto,
hand interfaces deleted; the migration exposed and fixed tablet
`delete_product_scoped` taking `DeleteProductArgs` (a userId the UI
never sends, so tablet delete could not deserialize) — now
`DeleteProductScopedArgs` like desktop — and deleted the dead unscoped
`adjustStock` wrapper, shrinking the ipc-parity allowlist desktop
15→14 and tablet 78→77. Shell ceilings +14/+14 attributed.

**H3 — shell ratchet:** `53d74772e` absorbed the attributed overage
exactly: bridge 26765→26768, desktop unchanged 8471, mobile_commands
12295→12299, measured at the new ceilings with zero headroom.
Attribution was measured by `verify-shell-size.py` on git-archive
trees since wiring `4ddd24a58` (bridge net +3, mobile net +4 across
`eac94b5be`/`c0a6b0cc9`/`83ca46db1`/`a1e5d71a6`); the lines are door
wiring with the shared rules already below the doors, and
extraction-pairing debt is recorded in the baseline (next bridge/mobile
growth offsets these 7 lines first, on top of the 29-line Specta shell
debt). Canonical coverage was NOT run in this window: no quiet window
(export lane running cargo, dirty shared tree), so no coverage number
is claimed for H3.

**H4 — ARCH-01 slice 2:** `68b6b9a91` extracted
`materialize_sale_tx`/`materialize_refund_tx` in the cloud API:
`create_sale` keeps its transaction and pre-pool validation and
delegates the insert body unchanged; the refund materializer mirrors
the SQLite refund persist step in the caller's transaction
(refund-before-sale fails on FK, the D-C retryable signal). Deliberately
unwired — no dispatch wiring in cloud push (freeze; slice 3). The drain
acceptance harness (cases 1–3/5–6) sits in `pg_tests` as ignored tests
against the materializer surface, verified 5/5 serially on live PG.

**Follow-up:** post-H2, the bridge is +13 over its ceiling from the
email lane's `ba8f2604c` (recipient-PII logging fix in quota/bridge
paths), unabsorbed — the next bridge growth must offset it rather than
ratchet silently. All commits pathspec-only, nothing pushed.


## 2026-12-25 — HTTP tick transport-construction fail-closed pin

**Problem:** Both daemon_tick construction-failure arms (push and
pull, RUST-05) were uncovered: a configured API key that cannot be
sent must refuse the cycle, but nothing pinned that the refusal
surfaces instead of a clean-looking tick or an unauthenticated
fallback.

**Solution:** One harness test without the scripted override —
whitespace-bearing stored key, unroutable URL, pending and
pull-only variants — asserting the construction error surfaces
naming `api_key`, nothing pushes/pulls, backlog and anchor are
untouched. Test-only.

**Commits:** this slice, pathspec-only (daemon_tick_tests.rs),
nothing pushed. Journal appended uncommitted.

**Test counts:** 1/1 via test-tdd.sh; mutation-proved (both
`sync_error` assignments dropped -> pin fails; restored
hash-identical).


## 2026-12-25 — image_push drain failure matrix pin

**Problem:** drain_once's degraded-answer arms were uncovered:
vanished cache file, 200-with-non-JSON batch body, HTTP 500 batch,
and garbled advisory missing-set. The first three must resolve to
retry (attempt recorded, row retained), never silent success; the
missing-set is advisory and must not block the push.

**Solution:** One table-driven axum-mock test, four modes, asserting
batch attempted-or-not per mode and queue row state (retained with
attempts=1 vs stored-and-gone). Test-only.

**Commits:** this slice, pathspec-only (image_push_tests.rs),
nothing pushed. Journal appended uncommitted.

**Test counts:** 1/1 via test-tdd.sh; mutation-proved twice
(batch-parse arm dropping mark_all_failed, and missing-file arm
dropping the failure record — each fails the pin; restored
hash-identical).


## 2026-12-25 — prune cycle extraction + retention pin

**Problem:** `start_prune_task`'s cycle body (archive past 90 days,
50 groups, log-and-continue on ledger failure, break on blocking
panic) was unreachable in tests behind a 60-120s jitter sleep in a
fire-and-forget loop.

**Solution:** Extract `prune_once` returning `PruneOutcome`
(Archived/Failed/Panicked); the loop keeps cadence and logging
verbatim. Pin: old movements archive to a rollup with ledger total
preserved, recent row stays live, second cycle archives nothing,
dropped ledger reports Failed.

**Commits:** this slice, pathspec-only (daemon.rs, daemon_tests.rs),
nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (missing seam), then 1/1 via
test-tdd.sh; mutation-proved (retention window 90->0 fails the pin;
restored hash-identical).


## 2026-12-25 — HTTP push-outcome arms pin

**Problem:** The HTTP lane's apply_push_results duplicate-id and
genuine-rejection arms were uncovered (only the PG mirror was
pinned): a duplicate-id replay marked failed would strand a landed
mutation in a terminal state.

**Solution:** One scripted tick, three items — Accepted,
duplicate-id Rejected, genuine Rejected — asserting synced /
synced / failed, queue order, and no cycle error. Test-only.

**Commits:** this slice, pathspec-only (daemon_tick_tests.rs),
nothing pushed. Journal appended uncommitted.

**Test counts:** 1/1 via test-tdd.sh; mutation-proved (duplicate
guard disabled -> pin fails; restored hash-identical).


## 2026-12-25 — Slice 6 consolidation: clock, currency, refund-telescope, PII batch

Batch cross-reference for five slices landed this afternoon.
`b3be5883d` and `c1cfab48a` already have full entries above and
`ba8f2604c` is recorded in the revised-plan consolidation follow-up;
this entry closes the journal gap for `0a2c54bc5` and `a4b098eed`
and ties the batch together. No code changed in this consolidation.

- `b3be5883d` fix(sync): push-conflict resolution now
  preserve-and-quarantines a far-future server stamp before
  `resolve_conflict` (same 24h bound / `OZ_SYNC_MAX_FUTURE_SKEW_HOURS`
  knob as pull ingest): local row stays pending, server item
  dead-letters with payload retained for operator requeue, instead of
  a broken/hostile clock winning created-at LWW forever.
- `c1cfab48a` fix(core): sale/payment outbox producers derive the
  typed `Currency` and route through `currency_str`, matching the
  refund producer — payloads leave canonical, garbage currency
  refuses inside the settlement transaction and rolls the sale back
  whole, instead of dead-lettering on every other terminal.
- `0a2c54bc5` fix(crm): `reverse_customer_spend_on_refund` now
  deducts the delta to the cumulative rounded share (pure foundation
  `lifetime_spend_reversal_delta`, capped at the base total, sync
  refund applier passes the ids it already holds) instead of
  rounding each partial independently — partials telescope to
  exactly the accrual (thirds previously reversed 9999 of 10000,
  sevenths 10003). Missing/non-positive base mirrors the accrual
  basis. Db core-size ceiling +7, attributed in the baseline.
- `ba8f2604c` fix(email): quota detector no longer logs
  `config.admin_email` (recipient named by position/count only,
  source-scan pinned); bridge `send_test_report` parses sender and
  every recipient before the first send and names recipients by
  position in errors, so an invalid address neither leaks nor
  strands earlier deliveries. Bridge ceiling +13 from this slice
  remains unabsorbed — next bridge growth offsets it first.
- `a4b098eed` fix(inventory): partial-refund stock credits continue
  the reverse deduction walk at the already-credited offset instead
  of restarting at the most-recent location every time (partials
  summing to full qty previously over-credited that location and
  starved the first; same for BOM ingredients and duplicate lines).
  `adjust_stock_batch` composes duplicate (product, location)
  entries against the running planned qty, and the terminal-less
  negative-stock opt-in is mirrored so Phase 1 agrees with Phase 2.

**Commits:** `b3be5883d`, `c1cfab48a`, `0a2c54bc5`, `ba8f2604c`,
`a4b098eed` — all pathspec-only, nothing pushed. This journal entry
appended uncommitted — part 11 is shared (sync-lane entries above
it in the working tree are theirs, untouched).

**Test counts:** as recorded in the slice commits and the full
entries above (red-first / mutation-proved where stated there); the
consolidation itself ran no tests and changed no code. Canonical
coverage checkpoint was NOT run in this window: the platform/sync
lane was not quiet (sync commits inside the last 15 minutes, HEAD
moving), so per the measurement protocol in
`scripts/coverage-floors.json` no coverage number is claimed here.

**Remaining risks / follow-ups:** local `sales`/`payments` rows and
the audit payload still store the caller's currency spelling (only
the outbox payload is canonical) and the legacy `SaleSyncEnqueuer`
lane still emits `event.currency` verbatim; a quarantined
push-conflict server item re-presents each cycle until operator
requeue, clock fix, or tolerance raise, visible by design; bridge
+13 ceiling offset above. Refund reversal now telescopes across
loyalty, CRM lifetime spend, and inventory credits — keep that
invariant when adding refund surfaces.


## 2026-12-25 — platform-sync coverage batch summary

**Problem:** Floor 56.6 vs canonical 5737/10252 = 55.96%.

**Solution:** Four slices above (transport-construction fail-closed,
image-push failure matrix, prune extraction, HTTP push-outcome
arms), each mutation-proved and committed separately:
`3c5620b88`, `df8c09a2d`, `e2daa6cfc`, `2dd3e3917`. Nothing pushed.
Full crate 821 passed / 3 skipped (baseline 791; remainder is
concurrent lanes).

**Test counts:** Canonical measurement twice, identical
denominators, HEAD 2dd3e3917: 5784/10261 = 56.37% (regions
55.65%), covered +47 vs the brief baseline, denominator +9.
Touched files: daemon_tick 710->723, daemon 295/734->312/741,
image_push 204->219 (batch footprint ~+45 covered; +2 elsewhere).
Floor 56.6 NOT cleared: needs 5808 covered at this denominator,
+24 more.

**Remaining risks / follow-ups:** The 0/526 stale-object phantom
for queue/appliers.rs (pre-split crate hash in the shared
llvm-cov-target) persists in both runs; without it the same run
reads 5784/9735 = 59.42%. Next reachable clusters: pg_daemon
start_with_sink/stop-grace, daemon backoff status arm, transport
health-check/scripted-exhaustion, conflict CRDT arms. A quiet-window
full llvm-cov clean remains a coordinator decision.

### Website revised 5-hour plan (2026-12-25, website lane, nothing pushed)

Plan reviewed against codebase first: resume UI blocked server-side (brief written, endpoint then landed ebca9ea8f and wired same day), hero mockups static markup, fonts done, no public health endpoint. H1 pricing: region switcher 0464ce35e, FAQ+schema e46f029f9, sticky comparison d20521e13. H2 account: confirm revoke/unlink + honest paused/past-due e113d992f. H3 guards: chunk-capture budget guard 63faed0ef (mutation-proven), CLS pins 0.01 + hydration shift fixes 20f5eddc3, CSP report-only 33a882a53 (delivery unverified until HTTPS deploy). H4 content: laba rugi guides dd97ee406, printer docs 29576e77e, resume wiring b26412d07. H5 deep audit (claims/gates/a11y/perf): majors resume credit copy, size ratchet red, confirm focus + CTA label-in-name; fixes + gate truth landed, axe baseline empty again. Verified final: check 0, 1,835 tests, e2e 85/85, budgets/sizes/SEO/links green.


## 2026-12-25 — PR #147 class-A CI fixes via detached worktree

**Problem:** PR #147 (0.0.43 -> main, head 90dcd66e9) CI red on 9 jobs while
lanes kept landing on the shared checkout, so no local run could prove the PR
head. Triage in a detached worktree (~/Developer/kasirmu-pr147) split failures
into class A (small, no lane overlap), B (owner/design calls: clippy
refunds.rs 8/7 args, mobile offline validation fixture, cloud email PG test
masking coverage floors, UI topology-extraction fallout) and C (in-flight
website file-size ratchet, cite into dirty license-server/main.go).

**Solution:** Fixed class A in the worktree, verified there (doc-paths clean
at HEAD, workspace rustdoc -D warnings exit 0 incl. a MoneyDto link CI had
not reached, gate census test pass), then landed on 0.0.43 by patch-apply +
pathspec commit — NOT git cherry-pick, whose sequencer would have swept the
10 staged lane files in the shared index into the commit. Staged count held
at 10 across all three commits; a transient index.lock from a concurrent
lane commit was waited out, not deleted.

**Commits:** c83a75b06 (cite repoints), cb8217cdd (rustdoc links),
d1f33a5ee (money census pin 0, &[]). Worktree originals 615e7ef75 /
26a6590b6 / acf3fd7df. Nothing pushed.

**Test counts:** doc-paths 1,524 files clean; rustdoc workspace exit 0;
gate census 1 passed. Full CI verdict awaits next push.

**Remaining risks:** Class B/C failures above still block the PR; head moved
6+ commits during triage, so merge still needs a freeze. Worktree kept until
PR #147 merges, then remove it and its target dir.

## 2026-12-25 — Doc Auditor plan Blocks 1-4

**Problem:** LOCATIONS-QUOTA trigger due with no slice brief; shorthand pins
invisible to cite checker; register census dishonest (staff/bundle/cloud);
specta scope outgrew pilot docs; oz present-tense residue.
**Solution:** Slice brief written into register entry (ready for sync lane);
advisory shorthand grading shipped (parsed 240 unique 137 ambiguous 32
historical 65 strong 23 weak 5 oor 2 gone 8, exit unchanged, self-test
14/14); runbook 11 shorthand pins repointed; register census H2 partial
12->11 closed 505->506; deferred section 47 specta correction-forward;
oz decide-default batch (windows path, dead crate/service names, docker
names). Optimize-crates: specta lint cleared, ceiling now db +67, archive
still not earned. Legal external-fact list compiled for human review.
**Commits:** 4b04f0920, 358530fbf pathspec-only, nothing pushed.

## 2026-12-25 — Phantom denominator cleaned; platform-sync 89.73%

**Problem:** Canonical platform-sync read 5784/10261 = 56.37%, missing
the 56.6 floor, with queue/appliers.rs at 0/526 although it is a
76-line re-export shim — stale pre-split objects in the shared
llvm-cov-target that profraw-only clean does not remove.
**Solution:** Owner-approved full cargo llvm-cov clean in a quiet
window (waited out concurrent cargo/doc/nextest lanes, killed
nothing), then canonical measurement twice plus full JSON. Result
both runs identical: 5784/6446 = 89.73% lines, regions 8255/9254 =
89.20%. Covered lines unchanged; the phantom was 3815 denominator
lines across files (pg_daemon 1251->660, daemon_tick 1266->812,
queue 1354->823), not just the 526-line shim, which is now absent
from the report. No remaining file denominator exceeds its on-disk
line count. Floor 56.6 cleared by 33.13 points; per-crate diagnostic
is 0.27 points under the 90 target (canonical workspace run still
decides target/floor ratchet — floors not edited here).
**Protocol:** stale_object_phantom guard added to
_measurement_protocol in scripts/coverage-floors.json (denominator
vs file-size sanity check; full-clean in quiet window when phantom
suspected; floor decisions must name their denominator). JSON valid,
floors unchanged, verify-coverage-floors self-test green under
python3.12 (system python3.9 fails the shell ladder on
ignore_cleanup_errors, pre-existing).
**Remaining risks / follow-ups:** Every per-crate number measured
today against the shared target may be phantom-understated to some
degree; re-measure floored crates after this clean before ratchet
decisions, especially floors lowered today (platform-sync 56.6,
payment/qris re-baselines). HEAD moved d1f33a5ee -> 358530fbf during
measurement (docs commits only; platform/sync clean throughout).

### Website next 5-hour plan (2026-12-25, website lane)

Reviewed first: 36 is:inline/16 files, pre-paint must stay; AccountView 41KB; barcode/shifts ship. H1 CSP externalisation 61636e486 + cad48451a (inline bodies 23->8 distinct, assetsInlineLimit 0 discovery, 7-hash build-generated promotion assessed). H2 coverage pins df8a06f92 (floors not raised, branches thin) + account closure 86.34->83.61 d62ad477e (budget gate component-url blind spot fixed). H3 a11y 773cd5c99 + account CLS 0.26 fix/hero AA ae9175a9a. H4 barcode e27d29dc6 (label printing honestly not shipped), shift b07188800, kode penautan + breadcrumb daf6c626f. H5 spot-checks: hero mobile clipping + table region money fixed, dark first visit clean, Cmd-K coalesce. Final: 1,861+ tests, e2e 89, sitemap 124 URLs, coverage branches headroom 0.56pt, docs closure headroom 0.23KB. Push through d62ad477e happened via PR lane on the owner order; later commits unpushed at writing.

## 2026-12-25 — PG empty pull page with cursor surfaces stall (lane B)

**Problem:** The PG pull loop broke clean on any empty page, including
one carrying a next_cursor. The producer only emits a cursor when a
full page overflowed, so that page can never advance the durable
anchor: every cycle re-pulled the same empty page behind a clean
status — a silent pull livelock. The HTTP daemon fixed this shape in
f810f176e; the PG lane had not.
**Solution:** Red-first scripted-harness pin
(harness_empty_pull_page_with_cursor_surfaces_stall_not_clean_cycle:
failed on the clean status before the fix), then the loop surfaces
the stall as the cycle error and retains the anchor, mirroring the
HTTP message. A genuinely empty page without a cursor stays clean,
pinned by the recovery tick in the same test.
**Commits:** a04913652 (pathspec: pg_daemon.rs + pg_daemon_tests.rs only).
Nothing pushed.
**Test counts:** Scoped test-tdd filter harness_empty_pull_page_with_cursor:
2 passed (PG pin + HTTP twin), 825 skipped. Coverage: +~6 covered
pg_daemon lines estimated (new stall arm); not re-measured in-lane.
**Remaining risks / follow-ups:** A producer that legitimately pages
through empty windows would now error every cycle until it stops
emitting cursors for empty pages — that is the HTTP lane's accepted
contract, applied here for parity.

## 2026-12-25 — Invalid image-push server URL burned queue attempts

**Problem:** The transport refuses a configured `sync_server_url`
that is not an absolute http(s) base URL at construction
(`validated_base_url`), and the image drain already skips a blank
API key without burning an attempt — but the drain used the stored
URL verbatim. Blank/garbage/non-http/credential-bearing/query
values failed every POST and burned a queue attempt toward
dead-letter each cycle for a configuration problem; a
whitespace-padded valid URL failed the same way.

**Solution:** `validated_base_url` is now `pub(crate)` and shared:
the drain canonicalises a padded/trailing-slash base URL and
skips the cycle (no attempt recorded, URL never logged) when the
configured value is not a base URL. One table test: five invalid
spellings keep attempts at 0, padded valid URL drains to stored.

**Commits:** this slice, pathspec-only (transport.rs,
image_push.rs, image_push_tests.rs), nothing pushed. Journal
appended uncommitted.

**Test counts:** Red first (whitespace URL attempts=1); then
image_push suite via test-tdd.sh under the sync-lane lock;
mutation-proved (gate bypassed -> pin fails; restored
hash-identical).

**Remaining risks / follow-ups:** Other direct `SyncConfig`
consumers that format `server_url` themselves may share the
shape; not audited here (disjoint lane scope).

## 2026-12-25 — PG pull-anchor persist failure surfaces (lane B)

**Problem:** A pulled page could apply while persisting the advanced
durable anchor failed, and the PG daemon only logged it: clean cycle,
durable anchor still at the old watermark, every later cycle
re-pulling the same page behind a healthy-looking status. The HTTP
daemon already surfaces this as its anchor_error; the PG lane did not.
**Solution:** Red-first harness pin
(harness_anchor_persist_failure_surfaces_as_cycle_error: RAISE(ABORT)
triggers fail ONLY the sync_pull_state write, so reads and the page
apply keep working; failed on the clean status before the fix). The
persist failure now threads out of the apply closure into the cycle
error, HTTP-parity. Pagination/applied page unchanged — the ledger
absorbs the re-pull; the healed second tick in the pin replays
without double-applying and advances the anchor.
**Commits:** a04913652 (pathspec: pg_daemon.rs + pg_daemon_tests.rs only).
Nothing pushed.
**Test counts:** Scoped test-tdd filter harness_: 36 passed, 797
skipped (both lanes' harness scenarios, incl. both lane-B pins).
Coverage: +~8 covered pg_daemon lines estimated (anchor_error arm);
combined lane-B estimate +~14 covered lines vs the 569/660 baseline,
not re-measured in-lane (canonical run is the coordinator's).
**Remaining risks / follow-ups:** In-memory pagination still
continues past a persist failure within the tick; the durable anchor
lagging is now visible in last_error, and the next tick re-pulls from
the old watermark. start_with_sink/stop-grace remain the next named
pg_daemon cluster.

## 2026-12-25 — Refused settings key quarantined by its stamp; pulled-page anchor failure arms

**Problem:** Lane D (queue.rs + daemon_tick.rs coverage, platform-sync
5784/6446 = 89.73% vs 90). Two gaps. (1) A refused hazard settings
key is warn-and-consume and the value gate splits by key class, but
the G3.3 origin-stamp gate did not: `normalised_stamp` ran before
the policy funnel in both dispatchers, so a `machine_id` item with
a garbage or far-future `created_at` dead-lettered behind the pull
anchor instead of being consumed like every other refused key.
(2) The HTTP lane's `apply_pulled_page` rebuild-failure and
anchor-persist-failure arms were unpinned (only the PG mirror's
rebuild arm was).

**Solution:** `settings_stamp_for(item, key)` in queue.rs: admitted
keys stamp through `normalised_stamp` exactly as before (garbage /
far-future still refuse and quarantine); refused keys present an
empty stamp that is never stored (`remote_sync_admits` is the same
predicate the funnel asks, and the funnel returns before any
write). Both dispatchers route through it. Plus a pin that offset
(+07:00) and SQLite-naive stamp shapes order by instant, and two
daemon_tick pins: dropped `stock_summary` retains the anchor and
surfaces "rebuild stock summary" with the movement ledger row
landed once; dropped `sync_pull_state` surfaces "persist sync pull
anchor" with the page mutation applied.

**Commits:** `4a035da79` (queue.rs, queue_tests.rs),
`491575624` (daemon_tick_tests.rs), pathspec-only, nothing pushed.
Journal appended uncommitted.

**Test counts:** Red first: refused-key test failed with
Validation/created_at on the garbage stamp. Green: both queue
tests 1/1, settings filter 32/32, apply_pulled_page filter 19/19
via test-tdd.sh. Mutation-proved: verbatim-stamp mutation fails
the offset/naive pin; rebuild `false -> true` advances the anchor
and fails its pin; dropping the persist `anchor_error` fails its
pin — each restored hash-identical (sha256 verified). Note: two
commit attempts were blocked by stale sccache/incremental metadata
for a sibling lane's transient core signature edit (cargo check
saw a 2-arg `reverse_customer_spend_on_refund` that was not on
disk); touching the two files' mtimes cleared it, no content
changed.

**Remaining risks / follow-ups:** Estimated covered gain ~15-25
spanned lines (settings_stamp_for + normalised offset/naive/error
branches + rebuild/persist arms); coordinator's serialized
canonical measurement decides. Legacy `apply_remote` settings arm
shares the fix via the helper but was not separately pinned
(deferred mirror). RealLicenceSource body and spawn_blocking
panic arms remain the daemon_tick residue.

Correction (lane B, same day): the anchor-persist entry above was
appended before its commit landed — the first commit attempt was
blocked by the pre-commit cargo check on a sibling lane's in-flight
queue.rs, so the hash it names (a04913652) is the empty-page slice.
The anchor-persist fix itself is 49aa8c602. Nothing pushed.


## 2026-12-25 — daemon.rs backoff status + push-apply first failure (lane A)

**Problem:** daemon.rs sat at 312/395 in the true canonical run.
The default-interval (production 60-120s jitter) failure arm is
the only place `backoff_ms` is ever set and nothing asserted it,
nor `consecutive_failures`; and of the push-apply write failures
only the mark-synced arm was pinned, leaving the rejected and
conflict arms and their first-failure precedence unproven.

**Solution:** Two mutation-proven pins in daemon_tests.rs only.
(1) Paused-time default-interval daemon: an
enabled-but-unconfigured tick publishes `backoff_ms` within cap
and counts the failure; switching sync off then resets the count,
clears the backoff, and reports the SyncDisabled idle reason.
Suppressing the `backoff_ms` publication fails the test.
(2) `apply_push_results` with the offline queue dropped:
rejected-mark, conflict-resolution, and batch-mark failures in
one batch report the FIRST failure, in both orders. Letting the
conflict arm overwrite `first_error` fails the test. Both
mutation reverts hash-identical; no production code changed.

**Commits:** a56bae450 (backoff status arm), aa0bc6701
(first push-apply failure), pathspec-only, nothing pushed.
Journal entry uncommitted with the multi-lane journal.

**Test counts:** Scoped test-tdd filters green (backoff 1/1,
apply_push_results 2/2 incl. the pre-existing mark-synced pin);
rustfmt --check clean on daemon_tests.rs. Estimated +30-40
covered daemon.rs lines across the two slices — estimate only,
canonical re-measurement is the coordinator's.

**Remaining risks / follow-ups:** RunningFlagGuard's Drop
contention arms remain uncovered, and the status-contended path
spawns a thread that tries `try_write` only once, so a lock held
past that attempt can still leave `running` stuck true despite
the comment's promise — candidate fix is a blocking write on
that thread, pinned by holding the status lock across the drop.
Stop-grace timeout and spawn_blocking panic arms stay deferred.

## 2026-12-25 — Transport degraded answers fail closed; garbled structured code

**Problem:** Three degraded-answer clusters were unpinned or
misclassified. Scripted-transport exhaustion (push/pull/snapshot)
had no pin that it refuses instead of answering empty success.
Generic 500 and garbled-200 answers had no verb-by-verb pin that
they surface as Transport errors rather than empty outcomes/page/
snapshot. And a structured body with a non-string `error` value
(`123`, `null`, nested object) fell back to the legacy substring
reading, so prose in `message` could again invite a credential
refresh or make an unrelated 403 plan-terminal — the exact
misclassification the structured-code rule removed for string
codes.

**Solution:** `structured_error_code` now distinguishes no
structured shape (legacy substring) from a structured-but-
unreadable code (fail closed: AuthInvalid, never plan-terminal).
Pins: scripted exhaustion refuses on all three verbs with calls
recorded; 500 and garbled-200 fail closed naming the verb on
push, pull, and snapshot.

**Commits:** this slice, pathspec-only (transport.rs,
transport_tests.rs), nothing pushed. Journal appended
uncommitted.

**Test counts:** Red first on the non-string code matrix; scoped
transport filters via test-tdd.sh under the sync-lane lock;
mutation-proved (scripted exhaustion and push parse-failure
answering empty success each fail their pin; restored
hash-identical).

**Remaining risks / follow-ups:** health_check still builds its
own client without the version/auth headers and ignores the
scripted harness; no caller needs either today.

## 2026-12-25 — PR #147 repair round 1 (PR manager lane)
Run 51755677615 verdict: Class A green; 6 real failures repaired in pinned
worktree (base 7e2913980) and landed patch-apply + pathspec, staged lane
files untouched (10 throughout): cf12442aa cli-build-gate esac (all 237 run
blocks bash -n clean), 59868057d refund spend-reversal param struct (clippy),
2319587d1 bare-action refusal pin (nextest shard 2), 408cd61e4 topology
parity to foundation + mock surface (UI 909 files/14018 tests), 82733efb0
dead db stubs/aliases retired -125 prod lines, ceiling ratcheted DOWN to
40453 (zero headroom), 6cdfc434e guide TOC geometry CSS (CLS 0.0544 -> 0.0000),
733337323 foundation topology refusal tests (scoped 90.59 -> 99.57%).
No floor/ceiling/threshold weakened. Pushed for CI verdict; loop until full
green per the owner. Flags: cargo-nextest-gate PG step gated on matrix in a
non-matrix job (never runs); verify-workflow-syntax does not shell-check
run blocks; topology dangling-target wire passes validate_semantic_json.

## 2026-12-25 — LOCATIONS-QUOTA slice 1: core producer + local upsert

**Problem:** `LOCATIONS-QUOTA-AXIS-INERT-01`: locations never entered the
offline queue, so PostgreSQL `locations` had no writer and the quota
detector's locations axis counted 0 forever. Prep verified: enqueue
validation is shape-only (`location.created` already admitted); producer
seat is `db/locations.rs`.

**Solution:** `create_location_profile` / `update_location_profile`
(tx-wrapped) / `delete_location_profile` (tx-wrapped) enqueue
`location.created` / `location.updated` / `location.deleted` (`{id}` only)
inside the mutation transaction via `enqueue_offline_in_tx`; payload is
exactly the stored `LocationProfile` fields — no `tenant_id` key (D9), no
version; queue tenant column stays `"default"` like other core producers,
priority Normal. `provision_device` enqueues `location.created` for the
provisioned location in its tx (inner fn now takes `&Transaction`).
Primary backfill: on any location mutation, if the current primary has no
pending/synced `location.created`/`location.updated` queue row
(`json_extract(payload,'$.id')` probe), enqueue its `location.created`
once — the queue is the durable record, no marker column; a `failed` row
does not count, so the next mutation re-emits (apply side upserts, repeat
is harmless). The demoted install-placeholder row is never emitted.
Pull-side `Store::upsert_location_profile_in_tx` (currency parser shared
with local writers, insert-or-update by id with local `index_id`
allocation, strict `updated_at` monotonic guard parsing both RFC 3339 and
SQLite `CURRENT_TIMESTAMP` spellings, never demotes local primary, remote
primary stored only when no local primary exists) and
`delete_location_profile_in_tx` (missing id = replay-safe `false`; primary
refused with the local door's Validation — the origin could not delete its
primary either, so a delete naming this terminal's primary must not cost
it its boot location; FK refusal named like the local door). Neither
applier helper enqueues (no echo loop). Both return `bool` applied/deleted
for the pull arm.

**Commits:** `e5e5596d7` pathspec-only (locations.rs, locations_tests.rs,
provisioning.rs), nothing pushed. Journal appended uncommitted.

**Test counts:** Red first: 4 producer pins failed on empty queue
(create+backfill, update, delete, provisioning), quota-refused pin already
green; applier pins red as missing methods. Green: locations suite 52/52,
provisioning suite 38/38 (test-tdd.sh, kasirmu-core, under sync-lane lock).
Mutations killed: backfill call removed, upsert storing remote
`is_primary` verbatim, delete enqueueing the wrong action — each failed
its pin, restored green.

**Remaining risks / follow-ups:** Core-size ceiling breached by this slice:
measured 40618 vs ceiling 40453 (+165, all db; zero headroom after
`82733efb0`). Baseline deliberately NOT edited here — raise/extraction is
a collective call with the sibling slices (sync queue.rs also over its
1000-line file limit in the working tree). Residue: `set_primary_location`
emits nothing (count unaffected, PG `is_primary` goes stale until the next
profile update of either row); regional-config writes to
`locations.currency/timezone` and ticket-prefix writes emit nothing;
existing-install primary backfills only on the next location mutation (an
install that never mutates a location still counts 0 in PG); placeholder
row counted by local `count_locations` but never synced (deliberate).
Sibling slices still owe gate/conflict admission, cloud materialize, pull
arms, quota live-axis pin, and finding closure.

## 2026-12-25 — Locations-quota slice 3: cloud materialize (sync lane)

**Problem:** The PG locations quota axis was structurally inert (C36):
`count_tenant_locations_pg` counted a table with no cloud writer, so
`count > cap` could never fire even for a tenant running 40 stores.
Schema hazards blocked a naive copy: PK is `id` alone, every tenant's
primary is `"default"`, `idx_locations_primary` is global, and
`index_id`/`ticket_prefix` are tenant-unique with a `legal_entity_id`
FK.

**Solution:** Accepted `location.created`/`location.updated`/
`location.deleted` items materialize inside the push transaction in
all four dispatch seats (PG multi-row + SAVEPOINT fallback, SQLite
multi-row + per-item fallback), Accepted rows only so replay is
idempotent. Coordinator design: cloud id namespaced
`{tenant_id}:{location_id}`, `is_primary` forced 0, legal-entity/
index/ticket columns omitted, tenant always the authenticated caller
(a payload `tenant_id` is an unknown field, ignored — pinned by the
spoof test), monotonic `updated_at` guard on upsert and stamped
delete, tenant guard on conflict. Malformed location payloads are a
per-item terminal `Rejected` decided before storage (never stored,
never relayed, siblings land): an `Err` would 500 and keep a payload
pending that can never become valid. Contract in
`sync_store/materialize.rs` (strict id/name/updated_at, unknown
tolerated, `location_id` alias, stamps normalized to UTC millis);
quota doc-pin rewritten in `quota_detector.rs` (disjoint from the
sibling structural-pin test work); PG skip-arm census
`ARM_BASELINE` 110 -> 111 with history note (census re-measured 111).

**Commits:** this slice, pathspec-only (sync_store.rs,
sync_store/{materialize,materialize_tests,pg,sqlite}.rs,
sync_store_tests.rs, quota_detector.rs, verify-pg-tests-ran.py),
nothing pushed. Journal appended uncommitted (shared file). Phantom
MM index versions on materialize/materialize_tests/sync_store_tests
left as found; pathspec commit takes the worktree versions.

**Test counts:** Red first: 6 new SQLite tests failed for the right
reasons (count 0, malformed Accepted). Green: `cargo test -p
kasirmu-cloud --features pg-tests location` 17 passed 0 ignored
(live PG: over-cap 2/1 fires, replay no double-count, cross-tenant
`default` separate, SAVEPOINT-fallback dispatch, never primary);
full scoped `cargo test -p kasirmu-cloud` 506 passed / 51 ignored;
sync_store filter 80 passed on rerun (one parallel global-metric
flake in `a_failed_anchor_min_scan...`, passes alone and on rerun);
clippy clean for kasirmu-cloud (one warning in sibling core
locations.rs WT); rustfmt clean on changed files. File sizes:
sync_store 871, materialize 728+, pg 592, sqlite 501, quota 754 —
all under the 1,000-line production limit.

**Remaining risks:** Fidelity residue, deliberately not claimed: the
cloud copy is quota-count fidelity only — FK identity
(`legal_entity_id`), `index_id`/`ticket_prefix`, primary flag and
snapshot translation are NOT materialized, so nothing may read the
cloud `locations` rows as a faithful replica. Locations pushed
before this slice (or via the SQLite->PG copier, which still excludes
locations) are invisible until the terminal re-pushes them; the
producer backfill (slice 1/2) is what closes that. A location whose
payload `updated_at` does not parse is terminally Rejected rather
than relayed. SQLite cloud arm uses the same namespacing (same table
shape/hazards as PG).

## 2026-12-25 — Locations-quota slice 2: location vocabulary, pull arms, pin inversion

**Problem:** Slice 1 (core producer + pull helpers, `e5e5596d7`)
enqueues `location.created` / `location.updated` /
`location.deleted`, but the sync crate did not know the family: the
conflict gate treated it as unknown (never wins, quarantines), both
queue dispatchers refused it as unsupported, and the C36 quota pin
asserted exactly that inertness. Location rows therefore still
could not reach another terminal or the cloud count.

**Solution:** `location.` admitted at all three conflict sites
(known-action gate, entity family, version-LWW dispatch; the
producer emits no `version`, so created-at LWW is the live fallback,
documented at the resolver). Typed `LocationPayload` requires every
`LocationProfile` field with no serde defaults and refuses an empty
id; `LocationDeletedPayload` is the producer's id-only shape. Both
dispatchers (`apply_remote_in_tx` and the legacy `apply_remote`
mirror) upsert through `upsert_location_profile_in_tx` — an
absent-row update is an upsert, a stale replay is the helper's
monotonic-`updated_at` no-op — and delete through
`delete_location_profile_in_tx` (absent row already satisfied,
local primary refused by the helper). Effect keys name
`location:<id>:create` and `location:<id>:delete`;
`location.updated` deliberately names none (settings lesson:
successive updates are distinct effects). The C36 inert pin is
inverted to the interim live-axis form: vocabulary present on both
dispatchers, device axis fires, caps unchanged; over-cap
materialize assertions and the test rename belong to the
cloud/closure slices (the old name is referenced outside this
slice). `LocationPayload` is imported directly from
`appliers_payloads` because `appliers.rs` was outside this slice's
file list.

**Commits:** `c92d1b60c` feat(sync) vocabulary + arms (6 sync
files), `7d374b65e` test(cloud) pin inversion (quota_detector_tests
only), pathspec-only, nothing pushed. Journal appended uncommitted.

**Test counts:** Red first (`location.created must be known`);
scoped `test-tdd.sh` filters under the sync-lane lock: location
12/12, unknown_remote_action 2/2 (incl. new first-failure
quarantine pin), dispatch 23/23, cloud `test_locations_axis` 1/1.
Mutation-proved the effect-key pin (keying `location.updated` by id
fails it; restored byte-identical, green). rustfmt clean on changed
files; pre-commit hook compile checks passed for platform/sync and
apps/cloud-server.

**Remaining risks:** A future `location.*` verb is "known" to the
conflict gate (family prefix) but quarantines at the queue default
arm until implemented — pinned at queue level, deliberate. The
interim quota pin does not yet prove an over-cap tenant fires on
the cloud path; that is the closure slice's final live pin.

## 2026-12-25 — Locations-quota closure: final live pin, register CLOSED

**Problem:** Slices 1-3 landed the locations route into the cloud
(core producer `e5e5596d7`, vocabulary/pull arms `c92d1b60c`, cloud
materialize `a23569562`, interim pin inversion `7d374b65e`), but the
quota pin still carried its interim name/form and
`LOCATIONS-QUOTA-AXIS-INERT-01` still read OPEN, so D10-A was not
discharged on the register.

**Solution:** Final live-axis pin: `test_locations_axis_is_structurally_inert`
renamed to `test_locations_axis_is_live`, keeping the structural
shape (queue.rs `location.created`/`updated`/`deleted` arms, tier
caps Free/OneTime/Plus 1, Pro 2, Premium 5, Enterprise unlimited,
device axis fires) and referencing the materialize over-cap proof
by name instead of duplicating it
(`sqlite_location_push_at_cap_silent_over_cap_fires`,
`pg_integration_location_materialize_quota_axis`,
`sqlite_location_replay_does_not_double_count`). Stale inert prose
in the PG companion test and the `count_tenant_locations_sqlite`
doc updated. Register entry closed 2026-12-25 with acceptance
evidence (1)-(6) and residue recorded; census h2-open 15->14,
h2-closed 506->507. Judgement CLOSED, not PARTIAL: brief acceptance
fully met (delete + primary backfill exceeded it), residue is a
recorded scope boundary, matching the register's
closed-with-residue precedent.

**Commits:** `2d4352de6` test(cloud) pin rename (quota_detector +
tests), `3a877bbe3` docs(audit) register closure + docs/index.json
findings entry, pathspec-only, nothing pushed. Full working-tree
docs-index regeneration also described other lanes' uncommitted
journal/superseded docs, so only the findings entry was taken; the
pre-commit hook regenerates from the index snapshot and validated
it. Journal appended uncommitted (shared file).

**Test counts:** `cargo test -p kasirmu-cloud test_locations_axis`
1 passed / 0 failed; rustfmt (edition 2024) clean on changed files;
register hygiene checker green (H2 14 open / 11 partial / 15
unmarked) via python3.12 — bare `python3` on this Mac is 3.9 and
cannot parse the checker.

**Remaining risks:** Residue as recorded in the register: cloud
copy is quota-count fidelity only (namespaced id, `is_primary=0`,
no FK/index/ticket-prefix/snapshot translation — not a faithful
replica); `set_primary`/regional/ticket-prefix emit nothing
(count-neutral); existing-install primary backfills only on the
next location mutation; the SQLite-to-PG copier still excludes
locations. Core-size ceiling stands breached +165 (40618 vs 40453,
baseline not edited) — separate collective call, outside this
finding's acceptance.

### Website e2e improvement plan (2026-12-25, website lane)

H1 stub factory 654b9e4e1 + money flows 9e4c4fc93. H2 offline/search 90867167b + contact/download/ID 4d1088c2f. H3 guide CLS root cause (TOC post-paint open) c7e6fcc63 + timing report. H4 Linux visual workflow 8c4f0b92e (baselines land post-push via dispatch+eyeball+commit) + OTP hydration gate f1df2bb1c. H5 WebKit smoke + mutation sample. Suite 90 -> 116 chromium + 5 webkit, ~19s local.

## 2026-12-25 — Core ceiling offset: memo extraction to foundation (policy E)

**Problem:** Locations slice `e5e5596d7` breached the core ceiling:
40618 vs 40453 (+165, all db bucket; non-db at ceiling). Checker
fails per-bucket, so a non-db extraction alone cannot go green
without the policy-E rebalance.
**Solution:** `486aa4371` — pure memo domain model (`memo.rs` +
tests, chrono+serde only, zero crate deps, 199 counted lines) moved
to `foundation/src/`; core re-exports `foundation::memo` (topology
precedent), so `kasirmu_core::memo::…` call sites unchanged, renames
100%. Baseline rebalanced with attribution in its description:
non-db ceiling 10276 -> 10077 (-199 banked), db ceiling 30177 ->
30342 (+165 attributed to `e5e5596d7` tx-coupled impl-Store SQL,
ADR-67 unextractable), derived ceiling 40453 -> 40419 (net -34,
zero headroom, 170 files). Rejected: deleting zero-caller db methods
(audit_summary, impersonate_stop, legacy workspace screens, etc.
sum <165 counted and include intentional API); migrating deprecated
stock paths (live CLI/mobile/api/sync callers, ADR-19 §3.4).
**Test counts:** foundation memo 13/13, core db::memos 47/47 via
test-tdd.sh under lock; clippy foundation+core clean except a
pre-existing locations.rs warning; rustfmt + rustdoc -D warnings
clean. Checker `ok:true` both buckets; sole failure is pre-existing
per-file offender `platform/sync/src/queue.rs` 1004 (c92d1b60c,
sibling lane). Pathspec commit, nothing pushed; journal uncommitted.
**Remaining risks:** foundation coverage denominator gains memo
(tests moved with it, 13 tests); queue.rs per-file breach still owed
by sync lane.

## 2026-12-25 — PR #147 repair round 2 (PR manager lane)
Run 51760411410: 27 pass / 1 fail / 2 skipping; Static Gates died on
run-pre-push self-test TypeError from 8468d7121 (repo_root str). Fixed
2a41a863f (filter at caller, planner pure, self-test pin). Pre-push local
checks then surfaced: queue.rs 1004 prod lines over limit -> dc232396e
legacy apply_remote extracted byte-identical, queue.rs 721; clippy
locations.rs single_match_else -> if-let, core -4 lines (40415/40419);
bridge shell +13 -> nine map_gate_error mirrors collapsed into ctx,
bridge 26739->26667, ceiling ratcheted DOWN to 26667. Pushed for verdict;
loop until full green.

## 2026-12-25 — Doc audit continue: stewardship, pin triage, mobile names, name sweep

**Problem:** Archive scoreboard at 06acd2d61: cite-lines 1 drifted,
ci-docs-drift 2, agents-mirrors 3 (website-visual-baselines workflow
undocumented; five-vs-six live workflow count). Advisory pins 23 strong.
Mobile docs named pre-rename artifacts. Owner instruction: personal name
out of all repo markdown.
**Solution:** Workflow inventoried (job generate + inventory row), six
live workflows stated everywhere; advisory 38 hand-adjudicated (15
repointed symbol-derived, 14 historical suppressed, 9 false positives),
checker tuned (pin-segment anchors, block-head history, winning-anchor
reporting, self-test 14/14; advisory strong 23->7). Mobile names trued to
Gradle rename hook; specta 42/41, legacy_apply.rs, firewall ceilings
trued. Name sweep: 23 occurrences / 16 files neutralised; part 11
appends swept in working tree, left batched uncommitted (1717 lines, no
rotation: headroom 283 > 150 threshold).
**Commits:** ea2258137 pathspec-only, nothing pushed.

## 2026-12-25 — PR #147 repair round 3 (PR manager lane)
Run 51764444674: 24 pass / 3 fail / 2 skipping (cite drift, ci-docs drift,
feature-comment cite). Worktree pre-clear of ~70 static-gate steps found six
more reds; all repaired and landed patch-apply + pathspec (staged 7
throughout): ipc categories cite at source + regen, og-images entry guard,
cargo-check python 3.12 pin, comment citations repointed by symbol (28
files, ratchet exactly at baseline 115), write-transactions baseline
reconciled, pipefail gate test accepts in-script pipefail. The two docs
commits conflicted with ahead stewardship commits and were already fixed
there (cite-lines 0 drifted, ci-docs-drift 0 at HEAD, verified in worktree).
Pushed for verdict; loop until full green.

### Website plan: CSP hashes, headroom, account honesty, glossary, admin e2e (2026-12-25)

- CSP hash allowlist build-generated into report-only (`5a4c2ecf5`); body count pinned 7, new inline fails build; promotion documented.
- Closures diet pricing/docs (`f3bec8852`); branch pins 84.56->85.63 (`af9f3e402`).
- Account: honest billing copy, password session handling (`a5fccb2cf`); pause wiring after endpoint landed (`6c1d730f9`).
- Glossary en/id (`aa667cfd0`), A/B readout export (`c9ed60017`), loyalty guide pair (`701df3412`).
- Admin e2e (`58cba1dde`), search ranking pins (`4b5251d56`). Verified check 0, 1,906 unit tests, budgets green. Nothing pushed by website lane.

## 2026-12-25 — Fresh post-phantom-clean coverage ranking; next crate platform-startup

**Problem:** The previous ranking predated the phantom-coverage cleanup,
so its gaps could no longer be trusted for choosing the next crate to
raise toward its coverage floor target. A fresh measurement was needed
under the canonical protocol, with a phantom sanity check, before
committing a lane to the next crate.
**Solution:** Re-measured 2026-12-25 16:56–17:19 WIB while HEAD moved
`06acd2d61` → `701df3412` (concurrent lanes landing); canonical
protocol throughout, phantom sanity clean. Ranked by gap to target
(percentage points):

| Crate | Covered / lines | Coverage | Target | Gap | Uncovered | Notes |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| kasirmu-bridge | 13168/22704 | 58.00% | 85 | 27.00 | 9536 | largest gap; actively owned, see below |
| platform-startup | 751/1029 | 72.98% | 85 | 12.02 | 278 | chosen next crate; 124 lines to target |
| platform-instance-guard | 58/75 | 77.33% | 85 | 7.67 | — | |
| kasirmu-lan | 1069/1375 | 77.75% | 85 | 7.25 | — | |
| qris-core | 1454/1734 | 83.85% | 90 | 6.15 | — | floor 68.3, phantom-loose |
| kasirmu-core | 29936/35243 | 84.94% | 90 | 5.06 | 5307 | floor 81; actively owned |
| kasirmu-hal | 2544/3108 | 81.85% | 85 | 3.15 | — | |
| kasirmu-payment | 1338/1520 | 88.03% | 90 | 1.97 | — | floor 57.9, phantom-loose |
| kasirmu-lua | 416/497 | 83.70% | 85 | 1.30 | — | |
| kasirmu-logging | 501/620 | 80.81% | 80 | above | — | already over target |
| modules-settings | 96/106 | 90.57% | 80 | above | — | already over target |

Three crates were unmeasurable in this run and are excluded from the
ranking rather than scored: kasirmu-notification (6 handler test
failures, send-count 0 vs 1), kasirmu-api (3 PostgreSQL schema
failures), and kasirmu-security (2 keychain-over-SSH failures).
**Decision:** kasirmu-bridge has by far the largest gap (27.00 points,
9536 uncovered lines) but is actively owned — the architecture specta
and PR lanes both landed bridge commits today (16:38 WIB) and it has
zero ceiling headroom — and kasirmu-core is likewise active. The chosen
next crate is therefore platform-startup: the largest gap among
unowned/quiet crates (no named lane; only an incidental touch today),
needing 124 covered lines to reach its 85 target.
**Commits:** none for this entry; measurement and decision record only.
Journal append left uncommitted for the multi-lane batch.
**Test counts:** no tests added or changed; figures above are the
canonical-protocol coverage measurement, phantom sanity clean. The
three unmeasurable crates failed as itemised above (6 + 3 + 2 test
failures) and produced no trustworthy coverage figure.
**Remaining risks:** HEAD moved during the measurement window, so
figures are a 16:56–17:19 WIB snapshot, not a single-commit state;
bridge and core numbers will keep moving under their owning lanes.
qris-core and kasirmu-payment floors (68.3 / 57.9) are phantom-loose
relative to measured coverage and still want ratcheting. The three
unmeasurable crates need their failures resolved before they can be
ranked at all.

## 2026-12-25 — PR #147 repair round 4 (PR manager lane)
Run 51768745352: 25 pass / 3 fail / 2 skipping. Repairs landed patch-apply
+ pathspec (staged 7 throughout): provision_device cite :762->:394;
skill-drift detector no longer reads APK version placeholder as a crate
(three-direction bats pin); verify-deploy header checks extracted
(38611->37237 B); AccountView data layer extracted to accountApi module
(46932->40000 B, baseline 42704); account-view subscription describes split
to sibling test file (125709->108428 B, baseline 114885, tests 95->95).
No baseline raised. Pushed for verdict; loop until full green.

## 2026-12-25 — platform-startup coverage batch: 72.98% to 96.34%

**Problem:** platform-startup was the chosen next crate from the fresh
post-phantom-clean ranking, measured at 751/1029 = 72.98% lines against
an 85 target. Raising it needed meaningful tests across its handler,
messaging, rate-sync, hardware, and daemon paths — and the first slice
surfaced a real production bug rather than a mere coverage gap.
**Solution:** Seven slices landed. `ec7dd6257` fixed a REAL BUG: the
`product.deleted` handler was never subscribed, so sync deletes never
propagated; fixed via capability plus wiring, Red-first. `92a61498c`
pinned handler refusals, guard, and classification with 17 tests and a
mutation check producing 12 predicted failures. `7732ce373` covered the
WhatsApp environment matrix with 10 serial tests, fail-closed on blank
phones. `09a10460e` pinned the rate-sync entry points (batch HEAD).
`602904a3b` exercised the enabled rate-sync tick via a local stub plus
a base-URL seam. `386751564` covered hardware corrupt-profile and
loopback paths. `12d1686ea` pinned daemon kind/poison behaviour.
Final canonical coverage, measured twice byte-identical:
1000/1038 = 96.34% lines, 94.27% regions, +249 covered lines over
baseline. Floors were not edited: platform-startup is unfloored, a
measured-minus-2 floor would be ~94.3, and floor decisions belong to
the team-leader lane.
**Commits:** ec7dd6257, 92a61498c, 7732ce373, 09a10460e, 602904a3b,
386751564, 12d1686ea. Nothing pushed; journal append left uncommitted
for the multi-lane batch.
**Test counts:** full suite 175 passed with all features. New pins
include 17 handler refusal/guard/classification tests (mutation:
12 predicted failures) and 10 serial WhatsApp environment-matrix tests.
**Remaining risks:** Flagged follow-ups, none fixed in this batch:
rate-sync `run_tick` does not check HTTP status, so a 500 response with
shaped JSON is accepted; the daemon `dead()` path is fail-open on
poison, pending an owner decision; the Loyalty `CommandContributor`
classification is an open question; loyalty non-atomic account creation
is pinned as-is; and the blank-address hardware message is misleading.

## 2026-12-25 — Revised 10-hour doc audit plan executed (H1-H10)

**Problem:** PR-adjacent doc drift, advisory pin residue, stale cohort,
findings ratchet, undocumented pause/resume endpoints, retrieval
zero-hit Indonesian terms, optimize-crates archive pending.
**Solution:** Cite repoints symbol-derived; advisory precision measured
23% (residue, not promoted) with ADV-OOR bounds promoted to
exit-affecting; oldest-30 batch fixes; register unmarked H2 15->5;
pause/resume endpoint table in DEPLOY; specta six-module naming;
synonym groups jeda/kuota/sinkronisasi/lokasi/dinamis/kategori/produk/
pelanggan/opname; optimize-crates archived earned-as-ledger with
checker path repointed; gates orphan label trued. Name sweep verified
zero. Journal rotation not triggered (headroom >150 at check).
**Commits:** this entry batched uncommitted per convention; audit commit
named in close-out report.
