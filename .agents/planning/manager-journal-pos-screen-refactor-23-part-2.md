## FENCE UPDATE @ 11:08 (all five lanes mid-write; nothing committable)
- 2cb74627 is editing `ui/src/__tests__/dev-mock-scoped-aliases.test.ts` (NOT creating the new integrity file) - so it
  concluded that suite does reach the real registry and chose to extend. NOTE THE COLLISION ON PURPOSE: the parked
  get_setting -> null fix would break that file at :81 (it asserts not.toBeNull() for get_setting_scoped). Whoever lands
  that fix must resolve :81 deliberately; do not let it be 'fixed' by flipping the assertion.
- 1fb707c5 owns `screenExtraction.test.ts` right now (the ONE guard-touching lane, as serialised) + BackupSection.tsx
  created, DM screen 905 -> 863.
- 0f96ff7f owns CartTaxWatcher.tsx + both POS screens + CartTaxWatcher.test.tsx.
- 02fedf76 (cloud-sync) and 83cd28d7 (cloud-sync doc) have not written yet - both still reading; sync_store.rs mtime is
  07:26 and the plan's is 08:27, i.e. untouched since their commits.

# DM SLICE 2 COMMITTED at 863 lines - and the lane STOPPED on the parked gating decision from the inside
- Panel extracted (BackupSection.tsx 93 ln, 3 props, net -42 vs forecast -108). The 65 uncaptured lines are the mount fetch
+ handler, deliberately put BACK: moving them into a conditionally-mounted child changes WHEN the tokenless
  get_backup_status/create_backup pair fires - from screen-mount to tab-open. Three tests went red, one of them the
  known-hazard test that pins the unscoped call happening at mount. That is the PARKED #11 path, so the worker reversed
  rather than decide. NOTE THE NEW DIMENSION it surfaced: lazy-on-tab-open is arguably BETTER (no unscoped command until the
  operator asks). Parked decision now has a recommendation in both directions; still the owner's call, still reversible.
- GUARD PROOF, AND TWO INVALID CONTROLS SELF-REPORTED: `sed -i` deletions of the registration line silently matched
  NOTHING (bracket/quote escaping), so the guard measured the still-registered file and printed 187 passed. Had it trusted
  that exit code it would have concluded 'this registration is decorative' - false. The valid control used the edit tool
  (which errors instead of matching nothing): line removed -> 1 failed naming 4 unreachable classes
  (data-mgmt-backup-status, --flash, -backup-row, -value); restored -> 192 pass. RULE: a control that cannot fail is not a
  control. Any 'I mutated it and it still passed' claim must show the mutation was actually applied.
- Tooltip guard did NOT fire: 0 title= in the moved markup, suite 8/8 before and after, JSON untouched.

# INDEX INCIDENT, MINE, DISCLOSED AND UNWOUND
- I ran `git update-index --refresh -- ui/src/dev-mock/handlers/settings.ts` (a path-scoped argument that behaves as a
  stat refresher) and the file briefly went STAGED (index != HEAD). Unstaged via `git restore --staged -- <path>`;
  worktree bytes intact (8739bb678 vs HEAD 3dc82078b), staged=0 verified. LESSON: in a shared checkout I do not run
  update-index on paths another lane owns, even with a pathspec, because the tool's index effects are not what the name
  promises. AGENTS.md 3 says never leave anything staged - I created staged state with a command meant to be read-only.
- That file's diff is the alias tester's TEMPORARY mutation probe `'set_setting_scoped': () => 'SHADOWED'` (handlers/settings.ts:94).
  Approved as a probe, revert + blob-hash proof demanded, because a 'restored' claim without a matching hash has already
  burned this session. HARD RULE NOW: no commit while that hash != HEAD's.

---
# WAVE 12 ROLL-UP (11:13) - 41 commits since baseline 067d3b79b across all sessions; ~26 mine
Landed this stretch (mine, pathspec + --name-status audited, staged=0 each time):
  e1a25af85 caller map :: a0d3d6670 DM model (1,016->944) :: ec99ed45c get_setting characterization (4 cases)
  bd5253e4f kds plan gate/fence/backfill :: 68e6dd356 license both-profile tests (18->21, mutation-proven)
  b91d890b9 caller-map sweep (5 wrong claims fixed incl. one inside a DELETE plan)
  d95d4daed settings hash slice (820->780, deep-link cases 5->9) :: a? DM icons (944->905)
  2cd36fd7b tooltip baseline carry (sum 80->80, entries 34->35) :: f7fa97e1a release doc stale-negative retired
  df6ef257a kds guard-pair rule + ratchet-shrink box :: e8e600c35 release tallies premise check :: 5054156be DM backup
  panel (905->863) :: 39f6ef7d4 per-screen idle tax state + identity proof
LINE TALLY (measured, this session): tauri-api 1,127->851 · KdsScreen 1,193->1,000 · PaymentModal 2,436->2,235 ·
  SettingsPage 921->780 · RetailPosScreen 1,808->1,778 · DataManagementScreen 1,016->863. Seven hot files, ~930 lines out.

# MANAGER ERROR LEDGER (for the morning report; every one caught by a worker, none by me)
1. Fabricated SHA 6f7a5f0c1 in a brief (real: 4af8e1237). 2. ~26 screens -> 14 consumers/22 sites. 3. useAdminGate 15 -> 14.
4. SettingsNavTree :18-22 -> :16-22. 5. 15 verify_signature sites -> 16. 6. get_license_status 14 -> 39 tree-wide, 0 in
   Rust tests. 7. dev-mock-scoped-aliases 4 -> 33 cases. 8. '12 commits' -> 15. 9. entitlements.rs:234 is a doc comment.
10. 14 routes -> 17. 11. 609 gross/9 slices -> 524/13. 12. floor 410-425 -> 399-443. 13. POS '-79/-87/-77%' were
   against-stated-baseline, not net; only net re-derivable is PosScreen -40%. 14. 32-hook block :149-234 -> :142-196/55ln.
15. '14 screens/16 files use the context' -> 9 call useSettings(), 29 mention it. 16. useSettingsSave call :229 -> :199.
17. collectTsxFiles exclusion :47 -> call site :115. 18. '1308 per profile' FALSE (cfg-gated sync_tests.rs:35-37 -> 1307).
19. '76 FAILED is a debug figure' FALSE (it is the release count). 20. fence path
   ui/src/features/sales/hooks/useCartTax.ts -> ui/src/hooks/useCartTax.ts. 21. crates/oz-core/src/sync_store.rs ->
   apps/cloud-server/src/sync_store.rs. 22. '258-case baseline' for 5 cart files -> 64 pre / 67 post.
23. my own commit rotted 5 line citations inside todo-font-system.md. 24. update-index --refresh staged another lane's file
   (unwound, disclosed). Also: I told a worker the keyboard slice needed a FENCE CHANGE when the fence already named it, and
   called six todo-tools.md anchors 'stale' when they were exact when written and were killed by the extractions.
NET RULE ADOPTED: every number in a brief ships as a QUESTION WITH ITS COMMAND, never as a fact. Workers measured 24 of
these correctly; I measured none of them correctly first time. The 15-min box is cheaper than my context is.

# ACTIVE BACKLOG (slack-ordered)
S0 [highest] quiet tree -> acceptance legs 1-6 with per-leg exits, then morning report. Blocked by 5 live lanes.
S1 settings slice 3 (0e1496c0, live) -> then slice 4 (topbar/draft-init: state-architecture, needs a ruling not a dispatch)
S2 DM slice 3 (Export wizard ~, guard-touching, SERIAL with any markup lane) + the funded hardcoded-label pass (12 strings,
   6 types x 2, both .ftl bundles, no invented Indonesian) - both wait on the guard file.
S3 cloud-sync slices 2-3 (sqlite adapters, then conflicts) -> file crosses 1,000 after slice 2, 600 after slice 3.
S4 KDS: zone chips (31 ln, guard-touching) + keyboard slice (fence now covers it) + the <Tooltip fit=inline> ratchet shrink
   (80->79, its own box) - all serial behind the guard.
S5 payment-agents-4 -> PaymentModal (2,235, ceiling ~2,150 restated): never sequenced; the 39-box payment plan is the
   biggest remaining obligation and the one my line-anchored census says needs 39 accepted runs.
S6 pos-3 (21 open) sizing, retail-3, kasirmu-app 4 boxes - unsized lanes; researchers idle after cloud-sync settles.
PARKED (13 now): +11a pre-login backup route (now with a two-sided recommendation: lazy-on-tab-open arguably BETTER);
   +12 license.rs:670-683 release Expired arm (needs production seam; recommend stays parked); +13 whether IDLE_TAX_STATE
   stops being exported (tests are its only readers now).
- CLOUD-SYNC VERIFY 2 ANSWERED IN ADVANCE, and it is a real constraint: `docker ps -a` shows `oz-pg-test-15432`
  **Exited (0) 11 hours ago**. Docker the DAEMON being up (29.4.3, which is what makes check:all's E2E leg RUN) is NOT the
  same as the test container being up. So this lane's honest baseline is 13 executed / 7 skipped, reported as PG-UNVERIFIED
  with the `skipped:` count pasted, and reset-dev-pg.sh stays unauthorized. Two facts I had conflated; writing them apart.
- Also recorded: run_code's Node cwd is the DSH checkout, not the repo - a relative write path ENOENTs into
  dependencies\dsh\... Workers need absolute C:/dev/ozpos paths for file writes. This cost a lane its first write attempt.
- pg.rs plan settled: 351 lines out, +7 in (mod pg; + a use pg::{..} that re-enters the names, so all five parent call
  sites stay byte-identical), landing 1,413. pub(super) on the five parent-called fns; pg_row_to_item/pg_bool stay private
  because only pg calls them. That is the correct shape and I did not need to steer it.
# CLOUD-SYNC PLAN HONEST NOW (47/2, zero new ticks) - and one finding that indicts the PLAN AUTHOR, not the code
- `0e52f1d46` (perf: multi-row push fast path, PG+SQLite) is dated 2026-09-01. The plan doc was ADDED 2026-09-10 by
  1af143f23. So box :64 'extract batch mutation application into transaction chunks' was written NINE DAYS AFTER the work it
  asks for. That is not drift, it is a box that was never startable - and it would have funded a coder to redo shipped work.
  This is the third plan today with a dead premise (payment's retired 3.4 gate, tools' RESOLVED-under-unticked boxes, now
  this). Standing rule for sizing briefs: ask 'was this box ever true?' with the commit date beside the doc date, not just
  'is it true now'.
- :64 now reads MOSTLY IN with what remains enumerated from READING push_batch (conflict pre-pass :197-219, match self
  dispatch :221, both inline fallback loops) and an explicit 'do not tick on the strength of two extracted functions'.
- :51/:74 carry the skip-to-pass condition, and :74's own note is the best line in the file: 'this box is greenest exactly
  when it has verified least'.
- A NEW GOOD PRACTICE to copy into future doc briefs: the lane added a DRIFT MAP under the audit stamp (:51->:59, :58->:67,
  :64->:76, :68->:94, :74->:100, 're-derive after any further edit') because a note citing pre-edit line numbers would have
  been FALSE ON ARRIVAL, written by the very pass that moved them. Its first draft of that map was itself stale by 6 lines
  and it re-measured. Any doc pass that inserts lines into a file with line citations should ship the same map.
- Also: one edit returned a transient Win32 EIO; it verified the anchor intact and the text absent before a single retry.
  That is the correct handling of a flaky write - check, then retry once, never blind.
# WHOLE-TREE GATES DURING LIVE LANES: a real report of a transient failure (concretises the quiet-tree rule)
- The alias tester's full run (569/570 files, 9,675 passed) reported 2 failures in nativeTooltipCompliance.test.ts, described
  as 'the stale KdsScreen baseline, unrelated, passes 8/8 standalone'. It IS unrelated and it IS already fixed (2cd36fd7b);
  what it actually caught is a MID-WRITE state: SettingsFooter.tsx existed untracked while the settings lane had not yet
  rewired SettingsPage.tsx (still 780), i.e. the same markup present in TWO files - and the tooltip rule AUTO-WALKS every
  .tsx, so it counts the duplicate. I re-ran it now, still mid-slice: 8 passed standalone, and 195 passed co-run with
  screenExtraction (8+187) - clean, because the footer happens to carry no native title attribute.
- So: a whole-tree run is only evidence about a tree that is not being edited. I already had that rule for integration
  gates; this is the first time it produced a FALSE-LOOKING-but-TRUE failure and I nearly logged it as a regression. Both
  lanes' reports were accurate about their own instant. Acceptance legs stay queued until ui/ is quiet.
- Verified the mutation-revert claims myself rather than reading them: handlers/settings.ts and tauri-api.ts both hash to
  their HEAD blobs, staged=0, and the extension is committed (40 cases, was 33) after my own re-run.
- CLOUD-SYNC re-dispatched to the same worker with its own plan verbatim + absolute paths. Added one guard it did not ask
  for: if cargo check disagrees with its pub(super) reasoning, it must NOT widen to pub(crate) everywhere to make the build
  pass - that compiles and quietly destroys the encapsulation it designed. Also: rustfmt --check on its two files only, never
  cargo fmt --all (that is the concurrent-reformat incident that took fmt out of the commit path).

# useCartTax aliasing FIXED (committed) - and the worker disproved MY 'behavioural non-event' framing with an A/B probe
- I wrote 'call out that it is a behavioural NON-EVENT'. FALSE, measured against a HEAD copy: the shared reference let
  React's Object.is BAIL-OUT skip a re-render, so the old code rendered 1x and the new renders 2x on the null-token mount
  and on failure-with-no-cache. Values read by the screens are identical; the render COUNT is not. A non-event claim would
  have shipped a real, if small, behaviour change unnoticed - which is the exact class of thing I have been deleting all day.
- DECISION I OWN (its offer): do NOT take the one-line `setState(prev => prev.severity === 'unknown' ? prev :
  createUnknownState())` that restores render parity. Reason: it makes the hook re-derive its own severity at every write,
  inventing semantics to recover a render that only happens on an unknown-classifying transition (no session token, or a
  failed fetch with no cache). Correctness over a micro-render, and 105 screen cases passed with the extra render. If a
  profile ever shows the bail-out mattering, that one-liner is recorded here and in the code comment at :151.
- Its strongest proof form, worth copying into briefs: the two new tests observe the HOOK'S OWN returned objects and name no
  factory, so the SAME assertion text ran red before and green after with no edit between runs - nothing in the assertion
  tracks the fix. Ask for that shape whenever a fix is a rename-or-extract, where a factory-named test can go green by
  accident.
- It also corrected me twice more: the 'never mutated' comment does not exist in this file (the assumption was implicit, i.e.
  nothing warned the next reader), and my 'CartTaxWatcher 10 cases' was 8. It deleted UNKNOWN_STATE outright rather than
  documenting the footgun - no readers left - while IDLE_TAX_STATE stays exported because three test files import it. That
  asymmetry was reasoned, not defaulted.
- No stray file from my bad path: it globbed first, ls-files --others on features/sales/hooks is 0. The bad-path risk I
  raised did not materialise.

# GATE EXECUTION PLAN (decided now so it is not improvised at 11:30 with four lanes watching)
- DO NOT run `npm run check:all` as the acceptance gate. scripts/check-ui.mjs runs EIGHT legs and leg 7 (E2E, 900s cap) fires
  whenever `dockerAvailable()` is true - and `docker info` succeeds here (29.4.3), so check:all WOULD start Playwright
  against a live daemon, plus leg 8 perf (600s). That is ~25 minutes I did not budget and an E2E run whose stale-image guard
  I have not verified (CI=true does not skip it; it only TRUSTS stale images per run-e2e.mjs:282).
- INSTEAD run the six legs individually from ui/, each with its own captured exit code:
  1 `npm run lint` · 2 `npm run typecheck` · 3 `npm run test` (600s cap; ~9,690 cases, ~4-6 min) · 4 Git-bash
  `bash scripts/lint-i18n.sh` via 'C:/Program Files/Git/bin/bash.exe' (bare bash = WSL hang) · 5 `npm run dedupe:ftl`
  (dry-run form) · 6 `npm run bundle:check` (300s). Legs 7-8 recorded as NOT RUN with the reason, written into the plans that
  cite an acceptance command, per AGENTS.md 4 - which is also why no rename is earned by a 6-leg pass.
- Sequencing rule, learned the hard way today: start the gate only after `git status` shows ui/ and apps/ CLEAN of my lanes.
  A whole-tree run mid-extraction reported a real-but-transient tooltip failure (duplicate markup across two files) and I
  nearly logged a regression that did not exist.
- After legs green: `git log --stat` audit of today's wave against fences, then the morning report, then schedule_list +
  schedule_delete (schedule-28 is the only live timer).

# TOP RENAME-EARNING CANDIDATE AT THE GATE (this is the user's actual instruction, so it gets priority, not a nice-to-have)
The objective says rename a todo when it is DONE. AGENTS.md 4 says that means its OWN acceptance command was RUN and PASSED.
So the way to earn a rename is not to finish code - it is to find a plan whose remaining open boxes ARE acceptance runs and
run them. Candidates by box count, re-measured by fence-aware awk: devmock-agents-3 (4 open / 10 ticked - :140 was recorded
as 'the acceptance run'), tools-agents-3 (3 open, gate met but `check:all` never run), pos-screen-agents-2 (3 open),
cloud-sync-1 (5 open but three of them are the PG-backed run I cannot honestly tick while oz-pg-test-15432 is Exited),
font-system (5 open).
PLAN AT THE QUIET TREE: after legs 1-6 pass, for each candidate run ITS OWN cited command verbatim (the string in the file,
not my paraphrase - that rule exists because I got a SHA wrong from memory today), then:
 - if every open box in the file is met by a run that passed, tick with the dated evidence and RENAME the file IN PLACE with
   the `done-` prefix (git mv, one pathspec commit, root location preserved per AGENTS.md 4 - NOT into .agents/archived/);
 - if any box remains unmet or unrunnable (PG container, E2E, --release runner), write a dated line naming which, and leave
   the name alone. Half-done is not done, and a false rename costs more than a tenth day of `todo-`.
NOTE the asymmetry I must not paper over in the report: zero renames today is NOT because nothing finished - ~930 lines left
six hot files and two latent defects were closed with mutation proofs - it is because acceptance was never RUN on a quiet
tree while several lanes were mid-flight, which is a sequencing choice I made deliberately and can reverse at the gate.
# I WAS WRONG ABOUT THE DEFECT I HAD BEEN FUNDING (and the finding is better than the fix)
- I called the 12 DATA_TYPES strings 'hardcoded English needing translation'. They were NOT: all 12 keys existed in
  settings.ftl:583-594 AND settings.id.ftl:487-498, fully reviewed, real Indonesian ('Produk', 'Kategori', 'Penjualan'...).
  The defect was WIRING - the table carried raw English while its own keys sat UNREFERENCED, i.e. verify-ftl-orphans' idea of
  debt, and '0 hits for data-mgmt-type-' at HEAD proves they were orphans before this pass. Zero Indonesian invented because
  none was needed. My brief asked it not to guess translations; the right question was 'are the keys there already'.
- WHY the raw English was ever there, per the lane: the model's shape genuinely fights Fluent, four ways:
  (1) <Localized> needs a STATIC JSX child as the fallback, so a .map() over a table structurally cannot use it and must
     fall back to getString/requiredLocalized, which has no fallback slot at all.
  (2) The DRY form (`data-mgmt-type-${key}` at the call site) is INVISIBLE to the parity gate - it printed exactly that
     class of miss. So a message table must store LITERAL ids as fields, i.e. be deliberately less DRY than a data table
     wants to be. New rule, journal-only until someone writes it in a doc: in a Fluent-policed repo, tables store literal keys.
  (3) requiredLocalized fails SOFT: missing key logs a DEV warning and returns the ID string (:37-42), so a typo renders
     'data-mgmt-type-produts' to a cashier with no red anywhere. That makes (2) load-bearing, not stylistic.
  (4) The same six names live in THREE places: both bundles, the model, and dynamicFluentFamilies.test.ts:62-69 - which also
     omits the six -desc twins and still cites the old file. Follow-up dispatched to make it import DATA_TYPES instead.
- KDS chips committed (guard released, 187 verified green by me): KdsScreen 979, KdsZoneChips 91 ln. Honest net -21 vs my
  ~31; plan forecast 2 props, actual 5 (it missed the keyboard handler and the chip ref array, both stayed in the screen).
  NOTE: the plan's KdsHeaderToolbar.tsx does not exist and was never cut - the chips name is the lane's, and the plan's own
  slice-3 box stays legitimately OPEN.
# TWO GATE-SEMANTICS RULES, both from a worker retracting its OWN published command (this is the best kind of finding)
1. `verify-bundle-parity.py --staged-only` EXITS 0 WHEN IT VERIFIED NOTHING. Run with the wrong path base it printed:
   'received 3 path(s) but none are eligible ... nothing to verify. Returning 0 informational.' -> exit 0, zero coverage.
   RULE: `0 missing key(s)` is evidence ONLY when the same output says `scanned N file(s)` with N > 0. Run it from the repo
   ROOT with `ui/`-prefixed paths. My headline conclusion stood (that run printed bundle totals) but the COMMAND I published
   could not fail - and I am keeping the retraction, not the headline.
2. `--include-key-fields` reads ONE id per object literal: it saw 6 of the model's 12 literals (all labelIds, zero
   descriptionIds) even though both sit on the same lines. So HALF the table has never had a static gate, and
   `requiredLocalized(l10n, dt.descriptionId)` passes a VARIABLE, which is also uncheckable. The only thing ever verifying
   those six keys was dynamicFluentFamilies.test.ts - which until today did not enumerate them. That is the argument for a
   wiring test over a tool change, and it retires my assumption that 'the parity gate covers the model'.
# DESIGN TENSION BEHIND ALL SEVEN RESTATES (this is the answer to the question I keep asking about Fluent vs data)
A family can only be wiring-checked if its domain exists as a runtime `const` array. Five of the seven restated families live
in TS `type`s (NodeType, quadrant unions, status unions) or across languages (Rust/DB), so they are INVISIBLE at runtime and
cannot be imported by a test - hence the pattern of parallel lists. Cheapest real fix is where a const already exists
(inv-log: `INVENTORY_TRANSACTION_TYPE_KEYS` - dispatched; and the sales view-modes case, one-line export away). Everywhere
else, turning a restate into a wiring check is a production change first, and I am not funding those as drive-bys.
- Copies measured: inventory log types x3, topology new-node x4 (incl. topologySemantics.json), menu quadrants x4 (incl.
  reports.ftl). None fixed beyond data-mgmt, per fence.
- The lane also corrected its own file header (claimed 2 imported families, 4 already were) and noted the stale comment
  pointing at DataManagementScreen.tsx is now fixed to the model path with the 'a miss prints the id to a cashier' warning.
# PARKED ITEM ANSWERED BY MEASUREMENT, and it turned out to be a BUG not a ruling
- Topology-write among built-ins: Admin (rbac_presets.rs:253) + Owner via `["*"]` at :46. Manager/Staff/Auditor/Custom do
  NOT carry it, and topology_command_tests.rs:1399-1415 ASSERTS a manager must be denied. Six presets, six roles; there is
  no cashier/floor/kitchen preset at all - rbac.rs:281 says the retired cashier/kitchen roles fold into Staff (migration 129).
- No KDS-style role-vs-key inversion at shell<->kernel: presets store permission KEYS, commands check KEYS, and the UI helper
  hasGrantedPermission honours `*` and `domain:*`. The break is one hand-picked PROXY on the client:
  `TopologyScreen.tsx:114-119` gates can-save on `staff:update` (Manager HAS it) instead of `topology:write` (Manager LACKS
  it), with a comment saying it avoids 'a flaky IPC round-trip' - i.e. it bypasses `can_save_topology`, a probe that already
  exists and is registered (desktop lib.rs:1205). Result: manager -> /settings route gate passes -> deep link -> editor
  loads -> Save renders ENABLED -> PermissionDenied on click. SettingsDeepLink.test.tsx:201-243 proves the arrival path.
- DISPATCHED as a fix (TopologyScreen.tsx + its test), with the trap named in advance: a raw `perms.includes('topology:write')`
  would LOCK OWNER OUT because Owner grants `*` - the wildcard helper is mandatory, not optional.
# MY RESEARCHER'S DOSSIER WAS WRONG TWICE AND THE DOC LANE CAUGHT BOTH
- The payment sizing said `:403` cites a nonexistent `airpay_shopee.rs` and is DEAD. FALSE: the box cites `charge_qris()` in
  `crates/oz-payment/src/drivers/qris.rs`, hardcode at qris.rs:427, pinned by tests/qris_integration.rs:519. The phantom was
  the pass splitting an alias string into a filename. The writer kept the box LIVE.
- The sizing said 'no terminal_feature_override table exists'. FALSE: `terminal_feature_overrides` (plural) is in
  20260813_init.sql:909 and init.pg.sql:1144 with TerminalFeatureOverride in terminal_override.rs - which is exactly why
  :298 says 'no new table needed'.
- It also REFUSED a tick I asked for: `:310`'s `payment:qris-manual` key was never created (git grep hits only docs), so the
  behaviour shipped but the per-terminal flag did not. That is the escape hatch paying off again, on a dossier this time.
  RULE: a researcher's [Fact: file:line] is a CLAIM to re-derive in the writing pass, not a premise to copy - the doc lanes
  that checked have now caught 4 sizing errors (payment x3, plus the tools role-vs-key one earlier).
- Payment census, indent-aware: 36 open / 11 ticked (was 39/8). Bare `^- ` under-reads by one (an indented box); unanchored
  `-cF '- [ ]'` reads 39 by also counting prose. NOT renamed - 36 open boxes.

# MY 150-180 FORECAST WAS RANGE-COUNTING - the coder's own arithmetic says 95-105 net is the legal maximum
- Region :367-590 is 224 lines, but 87 of them are TWO STATE-WRITING EFFECTS (:405-421 loyalty, :485-518 promo) that cannot
  leave the page, and canComplete adds 4 form-state params. So the honest harvest for the 10-memo/9-param cut is ~95-105.
  150-180 is only reachable by moving `tendered`/`splits`/`method` useState DOWN into the hook and handing setters back - a
  wider, different slice than the plan assumes. RULE for sizing briefs: a region's line count is not its harvest; subtract
  what the seam forbids, then forecast. I have been quoting gross ranges all day.
- Its dependency map also gives the ONLY two cross-seam feedback edges (promo effect reads lineItemsInCartCurrency / writes
  promoPreview; loyalty effect reads totalMinor / writes loyaltyDiscount). The invariants I am holding it to: effects stay,
  the hook returns those values, and NO dep array token changes. If a dep array differs, that is a behaviour change and it
  reports instead of accepting green - which is the check a passing suite cannot supply.
- It confirmed the duplicated submit-payload builder at HEAD (same four statements, differing only in `tenderedMinor: null`
  vs the cash/split expression). Recorded for its own slice with R5, explicitly NOT folded into an extraction.
- Deliberate clean stop at minute 13 with zero edits, tree verified clean, and it said so rather than shipping 90% of a
  write it could not verify. That is the behaviour I have been buying all day with finish-or-rollback language.

# SETTINGS LADDER: floor 439 vs gate 450 - margin 11 lines, and the break-even is 13.2 re-entry per slice
- Legal region list yields 345 gross; 345 - (9 slices x 12) = 237 >= 226 must leave. Observed re-entry costs straddle the
  break-even: footer slice 12 (116 gross -> -104), save-hook slice 26 (127 -> -101). At 9x26 the floor is 591 and the gate
  fails. So the ruling is 'A, and every remaining slice must be the JSX kind' - one wide-contract hook slice sinks it.
- THREAT THE THINKER SELF-REPORTED: its budget EXCLUDED the screenExtraction registration edit. Forwarded to the live topbar
  lane with an instruction to report gross / page re-entry / GUARD lines as three separate numbers, and to keep an honest
  over-budget guard edit rather than shrink it into non-load-bearing. A -102 that costs 12 + 14 is a +26 slice.
- Also forwarded: the .ctx-menu 'position:fixed so moving is inert' argument was REASONING, not measurement. The lane must
  confirm no transform/filter/will-change/backdrop-filter/contain/perspective on .settings-page and .settings-topbar - a
  containing-block change repositions every context menu app-wide and no unit test would catch it.
- B REJECTED with a reason that matters later: the draft state it would move is (apparently) write-dead, and SettingsContext
  is 552 lines read by 7 live useSettings() sites. Tripwire disposition: SettingsContext.test.tsx is 748 ln / 31 it() cases,
  ALL loader semantics, ZERO shape assertions (toEqual/Object.keys = 0) - so option A leaves it untouched by construction and
  it must never be edited for line-count work; new behaviour gets new cases in a new file (as d95d4daed did).
- INV-LOG follow-up committed: the case now derives from INVENTORY_TRANSACTION_TYPE_KEYS. Honest split answer: EXTENT was
  already identical (7 vs 7, not under-policizing) but GATE REACH was zero - verify-bundle-parity reports 'scanned 1 file,
  0 key site(s), 0 unique key(s)' on that module, so NOTHING in the repo ever checked those seven ids. New property added:
  two union members mapping to one id would render one label for two transaction types; uniqueness now asserted.
- DISCOVERED: there are TWO Fluent checkers - verify-bundle-parity.py AND scripts/verify-fluent-dynamic-families.py (both
  widened by 303113413). Before anyone 'fixes' the remaining six hand-restated families: a new family may need teaching to
  two scripts, not one. Also third copy of the inv-log list remains in transactionTypeLabel.test.ts (passes, reported).
- Write-dead isDirty claim is being VERIFIED independently right now (researcher). It came from an interrupted thinker and
  it asserts a shipped feature is unreachable chrome; that is a bug report or a false alarm, not a footnote.

# WHEN OPTION B FLIPS (a rule worth having, so nobody re-litigates the seam next month)
- B is not 'never'; it is 'not yet'. The four live cards under settings/screens/ call their own *_Scoped IPC directly and
  take zero props, so the page's Save bar and the cards' save paths are TWO DISJOINT WRITE CHANNELS - a draft reducer would
  consolidate a store neither channel edits. The trigger that flips it: the first slice that migrates a real editor
  (sections/GeneralSection.tsx, 205 ln, today imported only by tests) into a screens/ file AND has it write page-owned draft
  state through an onDraftChange/setter prop. Then an action-shaped dirty flag is the right seam, SettingsContext still
  untouched. Until then B is line-count laundering.
- Write-dead isDirty: MEASURED by the thinker with a closed write set - `setIsDirty` appears at useSettingsSave.ts:75/114/184,
  SettingsPage.tsx:194/231/338 and a test harness, and every non-test call passes FALSE; isDirty is a plain useState so only
  that dispatcher can move it; SettingsContextValue has NO dirty field, so no child reaches it via context; screens/*.tsx have
  0 hits for isDirty/setIsDirty/cmInput; the page's only onChange is the search box (:560).
- Its residual, which I am NOT skipping: an imperative handle / forwardRef in one of the cards could write it, and the thinker
  swept identifier text, not forwarded refs, and did not read every card body or nestedModalDepth.ts. So: nobody deletes the
  Revert button or the dirty dot on its word. Required before any such deletion: the setIsDirty grep PLUS
  `grep -rn 'useImperativeHandle\|forwardRef' ui/src/features/settings`, confirming zero. An independent verification pass is
  already running on exactly this question.
- Also corrected my read of the earlier cut-off: the prop-less screens OWN their writes, which is why the dirty machinery is
  dead rather than merely unwired - the page cannot observe what the cards write.

# CORRECTION TO MY OWN JOURNAL: zero renames is NOT merely a sequencing choice - the candidates are blocked on decisions
I wrote at ~11:27 that no `done-` prefix had been earned because I kept declining to run acceptance on a mid-flight tree, and
that I could reverse it at the gate. I went and read the three best candidates' open boxes directly. That was only partly
true. What is actually blocking them:
- todo-refactor-pos-screen-agents-2.md (3 open): two are acceptance runs, but the third is a MISSED TARGET - 'PosScreen.tsx
  dropped from 2,329 to < 600 lines' with the file's own note reading **Actual: 1,247**. Running every command in the world
  cannot tick a box whose condition is false. Renaming it `done-` would assert a target the file says was missed.
- todo-tools-agents-3.md (3 open): :37 is a PARKED PRODUCT DECISION (intercept navigation on a locked/expired tool and
  prompt the upgrade dialog), :48 wants check:all, :49 is a commit milestone the file itself says has NO production change
  to commit. Two of three are correctly open as records of choices and non-events.
- todo-font-system.md (5 open): :62 is literally addressed to the owner - 're-rule: do we want the app to LOOK like the
  tokens claim, or BE honest that it renders in system-ui?' The other four are consequences of bundling, which that ruling
  decides. No command I can run resolves it.
- todo-refactor-devmock-agents-3.md (4 open): :136 and :145 are owned by ANOTHER AGENT's fence (phase 4.5 router
  consolidation, one job one owner), :138's premise was retracted by the box itself, and :140 wants `npm run test` AND
  `check:all`. Even a perfect acceptance run leaves a box that is open because this lane is not allowed to do the work.
- And the honest reason :140/check:all stays undone: it chains E2E + perf on a ~25-minute budget against a shared docker
  daemon while four lanes write, and today's own evidence says a whole-tree run on a changing tree manufactures real-looking
  false failures. That trade I keep declining is deliberate, not forgetful.
CONCLUSION FOR THE REPORT: no root plan is renameable today by running commands. Six plans are blocked on acceptance runs I
will do at a quiet tree (payment, cloud-sync, kds, settings-2/3, kasirmu-app all also have non-acceptance boxes), and the
three that looked closest are blocked on a human ruling, a missed numeric target, or another agent's fence. The `done-`
prefix is therefore not a queue I can drain - it is a signal about decisions the owner has not made. That reframes the
objective's second half: the useful work is making each plan state WHY it is not done, which is what ~11 of today's 45
commits actually did.

# SETTINGS DIRTY-FLAG VERDICT: DEAD-FEATURE, but the CAUSE was wrong in my brief and the fix must wait for the right reason
- My brief framed it as 'nobody calls setIsDirty(true)'. The measurement says the real cause: four `sections/*` components
  DECLARE `markDirty: () => void` and CALL it at ~15 sites (AppearanceSection :56,68,89,101,122,150,152; GeneralSection
  :77,100,124,147,187; ReceiptSection :47,68) - but `renderSection` (SettingsPage.tsx:461-489, 14 case arms) instantiates
  only `screens/*`, and the sections are imported by __tests__ + two GUARD LISTS (screenExtraction:315-319,
  nativeTooltipCompliance:190) and nothing in features/. So the dirty path was never unwired; its entire half of the page
  was replaced by the flat-IA cards and the page kept the gauges. 'A feature that was never removed, only unmounted.'
- Confirmed dead reads: dirty dot permanently -hidden (:586), Revert permanently -hidden (:592) AND tabIndex -1 (:595) while
  still in the DOM with a live onClick, guard can never prompt (useUnsavedChangesGuard :58/:75 early-return on dirtyRef),
  syncApiKey permanently '' (setSyncApiKey has ONLY test writers) so the save hook's :168/:196-199 true branches are dead, and
  SettingsPage.tsx:144 is `const [, setSyncApiKeyVisible]` - a DISCARDED setter, i.e. the key UI was removed on purpose.
- The repo KNOWS: SettingsPage.test.tsx:12-13 header says 'nothing on the page can become dirty' and :570 pins 'does not
  block window close while nothing is dirty'. useUnsavedChangesGuard.test.tsx covers the hook by passing a `dirty` PROP,
  never through the page. And the dead classes are grandfathered in screenExtraction externalClasses:359-360.
- So: NOT a data-loss bug on ordinary navigation, because every live surface (screens/*, workspace-cards/*) persists itself.
  The LIVE version of this machinery elsewhere is DERIVED, not stateful: NodeTopologyEditor.tsx:666 useMemo + :683
  onDirtyChange + applyPanel:370. That is the pattern; SettingsPage's copy is vestigial. useUnsavedChangesGuard must stay -
  topology is its real consumer.
- DELETION IS NOT FUNDED YET, two reasons: (1) SettingsPage.tsx is a live lane's file right now, (2) the sharper question is
  open - if page Save replays mount-time values over newer card-owned scoped writes, then deleting the gauges hides a stale-
  write hazard instead of removing dead chrome, and the three candidate fixes (wire the flag / delete the page save /
  rehydrate on markSettingsUpdated) are three different products. Measurement dispatched. Also: retiring sections/* forces
  screenExtraction edits (the serialised guard, dirty now), so it goes behind the topbar lane regardless.
- SCRATCH HYGIENE: the tester removed its own /c/tmp scratch and proved handlers/settings.ts still at HEAD 3dc82078b; the root
  _tmp_probe.cjs is disowned by them and attributed to the review lane - asking that owner directly, not deleting.

# VERDICT: STALE-WRITE-HAZARD (LATENT) - the trigger is my OWN refactor queue, not today's usage
- Mechanism proven: whole-DTO fan-out + one-shot hydrate + zero version guard = last-writer-wins with mount-time data. Not
  firing today only because every co-writer of those rows is UNMOUNTED (sections/* orphaned; mounted cards write a
  different layer - receipt_format/regional; AppearanceSettings.tsx has no production importer).
- THE SENTENCE THAT MATTERS: 'each settings-3 migration step re-arms this silently, because the moved card will write the
  same keys the page re-stamps.' So this is a sequencing question, not a backlog item - if settings-3 starts moving editors
  into screens/* before the fan-out is differential, I am manufacturing a data-loss bug with my own refactor.
- At-risk keys named: receipt.show_currency/decimal_separator/show_tax/footer/paper_width/show_table_number/margin_*/
  tax_rounding_mode; store.name/address/tax_id/branch; sync.serverUrl; sync.enabled; brand.colour; brand.store_name.
- RESEARCHER RECOMMENDS: differential fan-out against the EXISTING snapshots (:212 / :214-225), skipping unchanged tasks;
  isDirty becomes DERIVED (matching NodeTopologyEditor.tsx:666) which revives dot/Revert/guard honestly with no setter to
  remember. Explicitly rejects (a) rehydrate-on-markSettingsUpdated - contradicts :247-249 and eats real edits once edits
  exist - and (b) deleting page Save, which becomes a UI call only after the diff lands.
- ONE UNVERIFIED LINK, stated as such by the researcher rather than assumed benign: syncApiKey is OMITTED from the DTO when
  '' and server-side 'absent = leave alone' was not checked. If update_sync_settings treats missing as clear, the page can
  blank another surface's key today. That is the one claim in the dossier that would change severity, so it stays open.
- My move: an adversarial thinker pass on the fix BEFORE a coder touches the save path - specifically the by-name result
  lookup (`settled[saveTasks.findIndex(...)]`) when tasks are skipped, partial-field re-stamping, snapshot invalidation vs
  external writes, and whether the differential fix must land before the first section migration.
- Also filed for whoever is next in the file: WorkspaceStorePosSettings.tsx:84-96 has a comment reading '(unscoped)' over a
  Scoped call, and pushes context values for fields it does not own - the mirror image of the same disease.

# TOPOLOGY PERMISSION BUG FIXED AND COMMITTED - the reason it escaped is the lesson, not the diff
- Shipped predicate: hasGrantedPermission(session.permissions, 'topology:write') - honours `*` and `domain:*`, mirroring the
  kernel's rbac.rs:259-266. Four-way proof from the RENDERED button (not a prop): manager DISABLED, admin ENABLED, owner
  ENABLED via `*`, custom `topology:*` ENABLED - that last case exists solely to police the helper-vs-includes trap.
- Two mutations: back to staff:update -> manager case red ('Received element is not disabled'); raw includes of the CORRECT
  key -> custom `topology:*` case red. Restore proven by git hash-object equality. This is the strongest proof shape any lane
  has shipped today and it came from asking for the trap explicitly in the brief.
- WHY IT SHIPPED BROKEN: the covering test's session mock could only express `['*']` or `[]`. The manager case was not
  untested by accident, it was UNEXPRESSIBLE. Rule for test briefs: when a bug is about which of several grant sets passes a
  predicate, ask whether the harness can even BUILD the failing set - a mock with two states tests two states.
- Shape (ii) (the existing can_save_topology probe) was correctly rejected for a reason I could not have predicted: the
  TABLET shell registers zero topology commands, so a probe-based gate has NO ANSWER there, and the lane could not
  establish what the 'flaky IPC round-trip' comment was ever reacting to (git blame: one commit, no linked incident). An
  unexplained performance note is not evidence that a client-side proxy is safe - and it is not evidence it is unsafe; the
  honest answer was 'cannot establish', which is what justified the client-side check instead.
- Corrections it made to MY brief: route gate is settings/register.tsx:10 not locations/register.tsx:10 (that one is a
  navItem); deep links at MultiStoreDashboardScreen.tsx:150/:159 not :149-150.
- LEFT AND NOW FUNDED: canViewTopologyHistory (:141-145) still uses raw includes, so a custom `audit:*` role is DENIED a
  control the kernel allows - same class, opposite direction (over-denial rather than over-permission). AND
  `settings.ftl`'s topology-readonly-note literally tells users 'only managers and owners can save topology changes', which
  the kernel key contradicts - a bundle sentence that would have made the old bug look like intended behaviour. Both are
  being fixed together as one shape on one surface.
- useTenderMath committed: PaymentModal 2,235 -> 2,157. The number that matters is not the 78, it's ZERO dep arrays changed
  and 0 content-differing lines out of 101 moved; both cross-seam feedback edges stayed unchanged VALUES, so no effect
  re-ran. 96 payment cases green with NO test file edited.
- ITS RATIO FINDING, now a standing rule for extraction briefs: gross 104 / re-entry 26 = net -78, because destructuring 10
  returns and passing 9 params costs 25 lines. THE MORE VALUES A CLUSTER RETURNS, THE WORSE ITS RATIO - so report gross /
  re-entry / net / guard-lines as four numbers every time, and prefer cuts that return fewer.
- Payment lane next: QrisTenderPanel funded with the CORRECTED guard model for this file (focusVisibleCompliance:179 +
  touchTargetSizing:164 via PaymentModal.css; NOT screenExtraction), baseline runs before and after, and the same
  remove-your-own-line proof if either goes red.

# MY MISTAKE, RECORDED AND RETRACTED IN-SESSION: I inferred 'the lane wrote nothing' from one stale scan
- I saw SettingsPage.tsx at 676 and no dirty TRACKED settings file, and concluded no work had happened. The lane had already
  created components/SettingsTopbar.tsx as an UNTRACKED file - my `git status ... | grep -v '^ D '` filter had been dropping
  `??` entries in the scan I reasoned from, and untracked-but-created is precisely the state a child-first extraction is in.
- Damage model: a past-box message asserting a false premise is not neutral. A conscientious lane that believes it wrote
  nothing will stop, restore, and report findings - abandoning a correct slice because my snapshot was stale. I retracted
  explicitly, told it the inference was mine and wrong, and re-asked only for the tail (verification + the three numbers).
- RULE: when I conclude 'X has not happened' from a file state, the conclusion is only about THAT path at THAT instant. For
  child-then-parent work, the parent being untouched is EVIDENCE OF ORDER, not of absence. Next scan: never filter out `??`
  before reasoning about whether a lane has written.

# SEVERITY CHANGE: the stale-write hazard is LIVE TODAY, no migration required, and it deletes a configured value
- Chain, all measured: a PARTIAL load (`hasPartialError`, toast at SettingsPage:282) leaves `syncServerUrl === ''` -> the
  fan-out sends `serverUrl: syncApiKey?...` no: `serverUrl: syncServerUrl || null` (useSettingsSave.ts:167) -> the server does
  `args.server_url.as_deref().unwrap_or("")` and `set_sync_server_url(url)` UNCONDITIONALLY (sync.rs:64-82), so null CLEARS the
  row. A user who opens Settings during a degraded load and presses Ctrl+S **wipes a configured sync URL**. Both branches are
  already pinned in Rust (`update_sync_settings_deserialize_no_key`, `update_sync_settings_data_clear_url_writes_empty_row`),
  i.e. the server behaves exactly as designed; the client is the defect.
- The link the researcher flagged as unverified is now CLOSED and benign: `apiKey` uses `if let Some(..)` -> absent PRESERVES.
  So the scary-sounding field is safe and the quiet one is not. My brief asked it not to assume the benign answer; it measured.
- Also measured: the page renders ZERO editable fields (one <input>, the search box, :553; 0 of the 11 receipt / 5 store /
  sync / brand fields), so under a correct diff today's Save is ALWAYS a no-op. Two initializer bugs sit next to it:
  `useState<ReceiptSettingsDto>` (:107-118) omits `taxRoundingMode` (Rust has a serde default -> silently rewritten) and
  `useState<StoreSettingsDto>` (:120-126) omits `logo`, which in Rust is a NON-Option String with NO default
  (settings.rs:177) against `logo?: string` in the UI type -> a pre-hydrate save can hard-fail deserialization.
- Contract-change consequences it derived from the code: a skipped task vanishes from `saveTasks`, so
  `saveResult(name)` returns FALSE for skipped (skipped encoded as failed), and the success gate `failed < saveTasks.length`
  reads `0 < 0` = false when everything is skipped -> **the button silently does nothing, no toast**, and 1-of-1 failure is
  indistinguishable from all-skipped. Hence: three-way {fulfilled|rejected|skipped}, an explicit skipped set, a zero-task
  short-circuit BEFORE setSaving(true), per-task snapshot refresh (today the refresh is inside the success branch, so a
  PARTIAL failure still commits every draft value as saved -> dirty clears and Revert targets values the server never got),
  and `savedSnapshotRef === null` must mean 'write nothing', not 'write everything', because there is exactly one reachable
  pre-hydrate render where the save bar exists.
- Coverage truth: `useSettingsSave` has NO dedicated test file; its entire coverage is SettingsPage.test.tsx. The 31
  SettingsContext cases are unaffected BY CONSTRUCTION (that file mounts neither page nor hook) - my tripwire survives.
  Three page cases go red and must be REWRITTEN to edit a field first (:432, :446, :498): that is a behaviour reversal, not
  a move, and I am recording it as such rather than letting it look like incidental test churn.
- DERIVED-DIRTY verdict: an external write moves server+context but not draft/snapshot, so derived isDirty still lies by
  omission - but today it lies the SAME way and then writes stale values over the server, so derived is strictly better.
  New exposure: `useUnsavedChangesGuard` becomes reachable on window close for the first time, untested. That is a real
  user-facing change and it must be in the same commit as a test, not discovered later.
- SEQUENCING RULING: does NOT jump settings-3 (its 11 boxes - backup/.ozpkg/factory reset/audit retention - touch none of the
  four shared rows, grep-verified). It DOES jump the 450 sizing queue, because the vector is live now. So D0 first, then the
  ladder resumes; and the real re-arming trigger is the `sections/` -> `screens/` migration named in agents-2 (12 of the
  `screens/` files are 32-line placeholders), which must land AFTER D0, never before.
- REJECTED, with reasons: delete page Save (provably correct today but removes the very affordance AGENTS.md uses to
  IDENTIFY the page, and forecloses the migration); rehydrate-on-markSettingsUpdated (contradicts the documented rule at
  :247-249 and eats in-flight edits). DEFERRED as the right architecture: per-key upserts - 11 individual
  `set_receipt_*` setters already exist and `setSettingScoped` is already called from this hook, so no new server code.
- Its honesty note kept: it ran no tests, so the red/green predictions for :432/:446/:498 are read off assertions. D0 must
  establish them by execution, and the `store.currency` vs `defaultCurrency` fusion at :133 is flagged unresolved - a naive
  per-field diff can report currency dirty from the other's change. That is the first thing D0 should pin with a test.

# QUEUE STATE (topbar lane is the only writer of SettingsPage.tsx right now)
- D0 (useSettingsSave.ts + SettingsPage.tsx + SettingsPage.test.tsx) QUEUED, cannot start until the topbar lane settles -
  same files. Do not dispatch into a lane's page.
- After D0: settings ladder resumes with the eleven-line margin in mind; then the sections migration; then per-key upserts.

# MY BRIEF WAS WRONG ABOUT THE BUNDLE AND THE WORKER CAUGHT IT - the correct shape of a fence request
- I told it the false topology copy was in settings.ftl. It is at multi-location.ftl:93 / multi-location.id.ftl:91. It stopped
  instead of 'helpfully' editing the file I named, because a copy into settings.ftl would (a) not change what the component
  reads and (b) add a DUPLICATE message definition that pre-commit step 3 (dedupe-ftl) rejects. That is the third time today a
  worker corrected a false premise I supplied, and the reason my corrections keep landing: the brief names a file, the
  worker greps the key.
- It also flagged what I had not: `topologyHeader.tsx:51` hardcodes the same sentence as the <Localized> fallback, so a
  bundle-only fix leaves the false claim on screen on a key miss. Fence widened to include it.
- ITS NEGATIVE-TEST READING WAS RIGHT AND MINE WAS WRONG: I asked for 'history DISABLED'; the screen WITHHOLDS the button
  (:845), so it asserted 'not offered' AND pinned that a sibling button IS present first - otherwise absence could be explained
  by no branch selected rather than by the gate. That is a better test than the one I asked for.
- Mutation proof quality note: after reverting to raw includes, exactly the `audit:*` custom-role case went red while Owner `*`
  and explicit `audit:view` still passed - so the mutant isolates the domain-wildcard form specifically, which is the whole
  point of the helper. Restore proven by git hash-object equality (471fcbfa before == after).
- ITS OWN DISCLOSED LIMIT: it did not re-derive `audit:view` from Rust (my fence forbade it), taking the code comment as
  given. Acceptable for an over-denial fix, but it means the key itself is unverified by this lane - recorded, not hidden.
- Numbers it reported that I must not trust blindly: id-bundle key total 4,951 vs README's 4,950 (different counter, one is
  stale - asked which), and a topology batch of 276 for my '8 files / 353' set, i.e. my file list was not reproducible from
  the number I quoted. 353 came from an earlier, differently-composed batch. My briefs must cite the COMMAND, not the count.

# MY CROSS-STORE CLAIM WAS REFUTED BY MEASUREMENT; THE REPLACEMENT IS WORSE (cross-ORG, across the tenant line)
- Refuted: switchStore nulls the token (WorkspaceContext.tsx:274) before replacing it, and AppShell.tsx:410-431 renders
  <StaffLoginScreen/> with no session, so the routed page UNMOUNTS, initialized dies with it, remount hydrates fresh. No
  key={sessionToken} exists anywhere - the safety is the login gate, not a key.
- Reachable: switchOrganization sets a new token IN PLACE (:363) after a full PIN re-auth - no login screen, no unmount.
  Context refetches on [sessionToken, loadAll] and republishes store/currency; the draft keeps the previous ORG's
  name/address/taxId/branch/logo (documented as intentional at :247-249) while :125 already moved defaultCurrency to the new
  tenant. Save then fuses them and settings.rs:1021-1026 stamps all six across the tenant line.
- So the honest framing is not 'a refactor will arm this' - the org-switch arm exists TODAY for multi-org managers. It needs
  PIN re-auth in between, which is a real friction but not a guard: re-auth does NOT remount, which is exactly what everyone
  would assume.
- D0's first test therefore pins ORG-switch-then-Save, not store-switch-then-Save. Recorded in the plan by the writer with
  the 'safe by accident of the login gate' sentence, because nobody wrote a guard for the store path and a future change that
  stops nulling the token would silently re-arm it.
- Note the researcher's own care: it flagged that four SettingsPage.tsx line refs it cited (:122/:125/:199/:430) come from
  the DIRTY working copy, not HEAD, because the topbar lane is mid-extraction. Those numbers are on disk, not committed.

# THE TOPBAR SLICE WON BIG AND COST MORE THAN THE PLAN ALLOWED - at observed re-entry the 450 gate is NOT reachable
- Landed 676 -> 539 (net -137, vs -102 estimated) because the topbar came with its own machinery: useContextMenu + the
  <ContextMenu> render + the cmInput memo + useWorkspaceNav, all of which had exactly ONE consumer on the page. Zero-prop
  wins, which is why gross was 151 rather than 114. Save bar is now IN the child, so that rung is spent - no later slice
  should plan to extract it.
- BUT its re-entry was 14 page + 6 guard = 20 against a break-even of 13.2. Re-doing the ladder with the only two real
  measurements I have (12 for the footer, 20 for this one, mean ~16): remaining to shave is 89 from 539, and the legal
  regions left are loading 46 + error 12 + role-gate 23 + renderSection 36 + lazy 16 + snapshot iface 13 + ConfirmDialog 13
  + scroll/focus 22 + kbd 24 = 225 gross. At 16 re-entry per slice, nine slices net 225-144 = 81 < 89 -> FLOOR ~458, GATE MISSES
  by about 8. At the footer's 12 it clears (~474-... clears); at this slice's 20 it clearly misses (225-180=45).
- So the gate is now an OPEN QUESTION, not a plan: either (i) subsequent slices land cheaper than 16 (plausible - the guard
  path-line is one-off per new file and the big regions are pure render code), or (ii) option B (move draft state to a
  context/reducer) becomes necessary after all, which the thinker rejected on blast-radius grounds, or (iii) the <= 450
  number gets re-ruled against the page's real content. I am NOT going to announce 450 as reachable when my own two data
  points straddle the requirement and the newest one is the expensive side.
- RULE UPDATED: stop forecasting floors from gross line counts. Harvest = gross - re-entry, and re-entry is now measured at
  12-20 depending on whether the region carries its own hooks. Next slice reports its re-entry BEFORE I schedule anything
  that depends on it.
- Its control proof was textbook: removed its own registration line with the edit tool -> 9 dead classes named -> 1 failed
  | 186 passed -> restored -> 187. And it explained why only 9 of 13 showed (the loading skeleton still renders four of
  them), warning that taking the skeleton next will surface those four too. That is a lane telling me about a future guard
  change before it happened.
- TWO condensations it disclosed rather than hid: `isDirty && !saving && !saved` became one local `actionsVisible`, and the
    button now calls onSearchChange with an empty string. Both are behaviour-shaped; they are green in 62 cases but I want them named
  in the D0 report too since D0 now edits the same save bar.
- COMMITTED as the page+component+guard triple in one pathspec commit; 249 cases re-run by me at the merged tree (62 settings
  + 187 guard) exit 0, staged=0 after.

# KDS SIZING: the file is already stripped, 760 needs THREE slices, and the floor is ~660-690 not 450
- KdsScreen 979 with 10 extracted children + 7 hooks already imported => the cheap markup is gone; what remains is logic.
- Ranked slice 1 = roving-tabindex trio (:496-620, 125 gross, ~12 re-entry, net -113, ZERO guard lines because it is a .ts
  logic file and the parser walks className strings). Slice 2 = keyboard cluster -55. Then either fetchOrders -79 (wide
  contract, schedule LAST, it owns orders/newOrderIds/initialLoading) or status advance -65.
- 979-113-55-79 = ~732 clears 760; the two obvious handler slices alone reach only 811, so 'wave 1 = the obvious ones' is the
  arithmetic that misses. HONEST FLOOR ~660-690: below that you are dissolving the page, not extracting.
- NOT to be extracted, recorded so nobody re-proposes it: renderContent's call site (13 named props -> net ~-5), the 17 useState
  block (interlocking, any reducer slice is a >=25-line contract TWICE over, on page and children), pull-to-refresh wiring
  (17 lines, already two hook calls, extracting ADDS lines), board memos (-15, sweep-up not a slice).
- GUARD FACTS worth keeping: KdsScreen's registration is screenExtraction:179-250 with additionalTsx at :244, so a new
  MARKUP child costs exactly +1 line there and a .ts hook costs 0. Its dynamicClassPrefixes carry an EPITAPH at :197-207
  explaining that a prefix entry mutes BOTH directions - which is why three prefixes were deleted with the orphaned rules they
  were hiding. A guard comment that explains a removal is worth more than one that explains a presence.
- KdsScreen has ZERO native title= (kds-modal-title and kds-loading-header are element/class names), and the tooltip baseline
  has no KdsScreen entry. Its externalClasses include `no-anim` - a document.body class, outside the walked subtree, with
  seven rules keyed on it.
- ITS SHADOW SUITES ARE THE GATE: KdsKeyboardNavigation.test.ts + KdsFilterDropdownNav.test.ts re-implement the same logic, so
  green-and-unedited is my behaviour proof. Told the lane: if either needs an edit, STOP - a keyboard refactor that 'feels the
  same' but moves focus is an a11y regression nothing else here catches.
- Slice 1 FUNDED as coder #3. Guard deliberately excluded from its fence: 'if you find yourself editing a guard you have made
  a mistake'.

# GATE PARTIAL: legs 1, 2, 5, 6 all exit 0 on a tree I proved quiet DURING the run (12:28-12:30Z, HEAD post-QRIS)
- `cd ui && npm run lint` -> exit 0. It printed 51 problem LINES, all warnings: exit 0 is the gate and lint does not fail on
  warnings here, so 'lint clean' would be an overstatement and 'lint passes' is the claim.
- `npm run typecheck` -> exit 0, with the error-TS count measured at 0 tree-wide.
- verify-agents-mirrors 0 · verify-ci-docs-drift 0 · check-dead-refs 0 · dedupe-ftl --dry-run 0.
- Leg 5 was already banked earlier; legs 3 (full vitest) and 4 (cargo) STILL NOT RUN by me at whole-tree scope. Two lanes
  reported a full UI suite internally today (570 files / 9,685 pass / 25 skip, exit 0) - that is THEIR scoped evidence inside
  their own boxes, not my wave gate, and I will not launder it into one.
- WHY THIS COUNTS: the settings page mtime still read 19:07 AFTER the run, so no lane wrote during it. That is the difference
  between a measurement and a coin flip - four lanes were live and I had declined these legs all morning for that reason.
- Still owed before any rename attempt: leg 3 whole-tree at a quiet tree, plus each candidate plan's OWN cited command.

# PLAN NOTE COMMITTED - and it corrected three numbers I supplied plus a command I have been citing wrong all day
- COMMITTED additively: +113 / -0, 11 boxes before and after, 4 ticked before and after, every pre-existing dated line and all
  three fenced commit-milestone blocks intact. That is the shape I want from a doc lane: no clipped clause, no eaten fence.
- MY WRONG COMMAND, now fixed everywhere: I have been telling briefs to run `python scripts/check-dead-refs.py`. It is NOT at
  that path (exit 2, No such file). Real path: `.agents/skills/docs-auditor/scripts/check-dead-refs.py`. Several briefs today
  therefore asked for a gate that could not run; the lanes ran the doc gates anyway and reported exit 0, but a command in one
  of my briefs that cannot execute is a defect in the brief, not in the lane. Standing correction below.
- ITS CORRECTIONS TO MY NUMBERS, verified by me just now: markDirty() call sites are 26, not the ~15 I wrote (per file
  7/5/10/4), and `sections/` holds 7 files, not 4. My figures came from a dossier summary; the writer counted with grep.
- ONE CLAIM IT REFUSED TO SHWEEN AS GIVEN: my brief said 'both branches already have Rust tests' for the sync.rs apiKey/serverUrl
  asymmetry. It found the CLEAR branch has a DB test (sync_tests.rs:69) but the PRESERVES-on-absent side has only
  deserialization tests (:51-64) plus the PG password twin (:345) - so it wrote 'half true as far as this pass could measure'
  instead of repeating my unqualified sentence. That is the correction-with-an-outclause working on a doc lane.
- ANCHOR DRIFT HANDLED PROPERLY: 6843bde02 (my topbar commit) landed WHILE it was writing, moving :586/:592/:595 and
  :461-489 into SettingsTopbar.tsx:187/:193/:196 and :440-473. It gave every moved anchor TWICE (as-measured . as-now) and
  RE-COUNTED renderSection's case arms and the page's zero <input> after the move rather than trusting the before-number.
  That double-anchor convention is now my standard ask for any doc note written during a live wave.

# PARKED MOCK ITEM RESOLVED: SHIP - and the real finding is bigger than the item
- PARKED #14 (whether the get_setting -> null mock fix ships, 'blocked by dev-mock-scoped-aliases.test.ts:81') is now ANSWERED
  by measurement: SHIP. Blast radius = 2 files / 4 cases, all of them tests that WANT to lose. Zero production files depend on
the mask.
- The mock answers `''` for EVERY key because the handler is `() => ''` with zero args and `args.key` is never read
  (handlers/settings.ts:71), while the bridge returns Ok(None) - pinned in Rust by two tests named
  get_setting_returns_none_for_missing_* (settings_tests.rs:336 + tablet twin), and the TS client already declares
  `string | null`. So the divergence is mock-vs-bridge, and there is already a characterization file whose header SAYS the
  fix must go red on purpose and delete it. Someone documented this collision instead of hiding it.
- Is it user-visible? NO - measured across all six real predicates that consume these values (UpdateBanner.tsx:145,
  EmailReportSettings.tsx:91, WorkspaceKdsSettings.tsx:92/93, WorkspaceInventorySettings.tsx:76,
  WorkspaceRestaurantPosSettings.tsx:78): every one maps '' and null to the same verdict. That is the double-edged fact - the
  mask costs nothing today and costs a FUTURE null branch its only preview coverage.
- THE SHAPE THAT MATTERS: mockDispatcher.ts:84-93 answers ANY `X_scoped` by calling the base handler and DISCARDING EVERY
  ARGUMENT. So in preview, get_setting_scoped('kds.density') and get_setting_scoped('anything') are the same call, and there
  are 115 such gaps. THAT is the aliasing-bug-hiding mechanism; the ''-vs-null detail is one symptom. Filed as its own item,
  explicitly fenced away from the current coder so it cannot balloon.
- The researcher also handed me a live-ops artifact instead of hiding it: its own full-suite program blew the 60s tool budget
  and was killed BEFORE its `finally`, leaving the mutation on disk. It detected that, restored, and proved it three ways
  (git hash-object == rev-parse HEAD, status clean, 159/159 green after). It flagged 2 orphaned node.exe processes it did not
  kill, because killing all node.exe would hit other lanes' watchers - correct call, and I inherit the cleanup at the gate.
- ITS OWN HONEST LIMIT: it did NOT complete a 572-file whole-tree run, and it says so; 'these 10 files are the only ones that
  can change' rests on a reachability grep (9 call sites in 4 files over 8 distinct keys), not on the full run. So my leg-3
  obligation is still mine.

# CASH PANEL COMMITTED (2,058) - and three of my brief's premises were wrong, including a rule I have been teaching all day
- Net -64 (77 gross / 14 re-entry / 0 guard). 95 payment cases green with no test file edited; 73 non-blank lines matched
  HEAD's region with zero mismatches after two sanctioned renames; the BigInt round-UP-to-denomination expression copied verbatim.
- RULE RETIRED, WITH THE MECHANISM: I have been telling payment briefs that a panel slice 'trips focusVisibleCompliance:
  touchTargetSizing'. WRONG. Those two suites scan CSS TEXT only - `grep -c tsx focusVisibleCompliance.test.ts` = 0 - they never
  ask who renders a class, and PaymentModal has no `tsx:` entry in screenExtraction at all. So PaymentModal slices cost ZERO
  guard lines, structurally, which also explains QRIS properly: it did not escape by having focus-skip classes, it escaped
  because no tsx registration exists for this file. Two lanes drew different conclusions from the same non-firing guard today;
  the second one is right and it corrects the first, kindly.
- THE CONTROL-THAT-CANNOT-FAIL POINT, INVERTED: it was asked to 'prove the registration load-bearing' and correctly REFUSED to
  ship a control it could only have invented. Not every absent proof is a missing check - sometimes the check is about a
  different surface. That is the cleanest example yet of a worker declining my instruction because the instruction assumed a
  guard that does not cover the file.
- MY `x - x%100` QUOTE DOES NOT EXIST anywhere in ui/src (grep returns only `width: '100%'` hits). It came from my own
  compacted notes about the split panel. The real money semantics is the BigInt ceil-to-denomination. Standing correction:
  never hand a lane a code string I have not grepped this session.
- THERE IS NO NUMERIC KEYPAD in the cash region either - `grep -i keypad` in PaymentModal = 0. The six-button row is five quick
  tenders plus Exact. Real keypads live in StaffLoginScreen / FastPINOverlay / SessionLockScreen / PriceOverrideModal.
- SEAM WIDTH 8 PROPS, not 6, and one is a function: `minorUnitsToInputString` has a SECOND live caller (`autoSplitEvenly` :864)
  so it cannot move into the child. That is a real finding about extraction limits: a helper with two callers is not extractable
  by a panel slice, and the fix is a shared module, which I just funded as its own one-outcome dispatch.

# KDS SLICE 2 COMMITTED (842) - it measured the regression class I said no test covers, and it is challenging my -79
- Net -56 (67 gross incl. 2 dead imports / 11 re-entry, ratio 16%). 76 files / 1160 kds+guard cases green, screenExtraction 187
  and nativeTooltip 8 UNCHANGED, shadow suites green UNEDITED. tabIndicator untouched; selectedOrderId stayed page-level.
- THE PROBE I WOULD NOT HAVE THOUGHT TO REQUIRE: it wrote a temporary renderHook test spying on
  document.addEventListener/removeEventListener -> 1 keydown listener after mount, STILL 1 after three rerenders, 0 after
  unmount, then deleted the probe. That is exactly the 'registered twice or never removed' class I named as uncaptured by any
  repo test, and it answered it with a measurement instead of an assurance. Worth making a standing ask for any slice that
  moves a global listener.
- ITS CHALLENGE TO MY NUMBER: -79 for fetchOrders is mine, not measured; the span is ~106 lines but pulls wrapFetch,
  prefs.kdsZone, sessionToken, prevOrderIdsRef, arrivalTimerRef, newOrderIds and retryPending across the seam, so it calls -79
  optimistic and says the gate's 21 lines of headroom would be spent there. Accepted - that slice now gets a sizing check
  before a coder, not a number from me.
- RULING IT ASKED ME TO MAKE BEFORE slice 3: `tabIndicator` useState sits on :116, inside the :99-135 block I fenced as
  page-level. It is read in exactly one render place (:607) and written only by the two indicator effects, so it is the one
  state in that block that legitimately MOVES. My own rule would otherwise force the setter across the seam and strand the
  state. Recorded: slice 3 may take tabIndicator; it may not take the other 16.
- GATE MATH CORRECTED BY IT: my '4 lines short' was not this slice - it was upstream. Tab-indicator real net is -28 to -30, not
  -24, so 842 - 30 - (fetchOrders) leaves the outcome resting entirely on whether my -79 is real.
- PROJECT TYPECHECK IS CURRENTLY RED WITH 3 ERRORS IN A LANE'S UNTRACKED FILE
  (features/settings/__tests__/useSettingsSave.test.tsx) - the save-contract lane's in-flight work, correctly attributed and
  correctly left alone by this lane. That is a tree-wide fact I must not commit over and must not launder: nothing lands while
  the settings lane's own file is red, including my own next merge.

# MONEY FORMATTER HAS ONE HOME (PaymentModal 2,037) - and the handoff item it produced is a control-that-cannot-fail
- Committed: moneyFormat.ts (31 ln) verbatim from HEAD:PaymentModal.tsx:66-72 (only `function` -> `export function`), Cash panel
  contract now 7 props with the only remaining function member being the state setter, page 2,058 -> 2,037. 95+1 payment cases
  green with no test edited, 199 guard cases green, 115 checkout-integration cases exercise the moved call sites for real.
- It read `types.ts` BEFORE creating a module and declined to put a value export there because that file's own header says
  CONTRACT - FROZEN SHAPE, do not edit in passing. That is the right instinct: check whether the obvious home has a stated rule
  against it rather than just checking whether it exists.
- ITS HANDOFF FINDING: PaymentModalSplitBalance.test.tsx:98-101 keeps a THIRD copy of the formatter with a comment asserting the
  production helper is unexported - false now, and worse, the mirror is independent of production code, so that suite can never
  catch money-formatting drift. Funded immediately as a 12-minute slice with an unusual VERIFY: mutate moneyFormat.ts and prove
  the suite goes RED, which it could not do before. Turning a can't-fail check into a can-fail check is the whole point.

# TWO RULINGS FLIPPED IN ONE MINUTE: 450 STANDS, and my -79 fetchOrders is OFF the queue
- THINKER: the settings <=450 gate is still reachable - 539 minus 99 = 440 via three slices with handed budgets (registry
  -40 max re-entry 7; pure-declaration -13 max re-entry 1; load/error chrome -46 max 14). And the 20 that scared me was
  14 page + 6 GUARD, and guard lines are a DIFFERENT FILE - invisible to the gate, so the guard tax inflates dispatch scope,
  never the floor. The 26-line outlier was a 23-field hook call site no remaining slice has. So the arithmetic rule to write
  into the plan is: never sum guard lines into a page floor.
- Its best find is a free -13: the page's `interface SettingsSnapshot` and the hook's exported `SettingsSaveSnapshot` are
  BYTE-IDENTICAL field lists (it diffed them), so one of them is a pure duplicate with no seam at all.
- Option B: verdict UNCHANGED on the context (7 live useSettings() readers would take keystroke re-renders), but it proposed
  B-LITE instead - a page-local useSettingsDraft owning draft+snapshot+diff, ~-120 page lines with zero context risk, AND it
  collapses the 24-field save call site. It also refused to sell that as a line-count move: pair it with the dirty derivation,
  because moving state you have not decided is authoritative turns a refactor into a design change.
- KDS SIZING: my fetchOrders -79 is NOT supportable (measured -56 behind a 10-field contract incl. 2 setters + 4
  hook-provided functions - 'a wide seam wearing a narrow contract'). PUT ON HOLD. Instead: (i) `sameOrders` ->
  kdsOrdersDiff.ts, gross 54, ZERO-field contract, net ~-50, and it fixes a measured smell - ExpoScreen imports the
  comparator FROM A SIBLING SCREEN and calls the byte-identical line, so two boards already share duplicated logic living in
  one of them; then (ii) the realtime subscription block -> useKdsRealtime, net ~-46, one parameter, and its WebView2-IPC
  rationale comments move WITH the code instead of rotting. 807 - 50 = 757 -> the gate is met by ONE zero-contract slice.
- ORDER IT NAMES EXPLICITLY: take the subscription block out BEFORE the fetch, never both at once, because the ref-indirection
  in that block exists precisely to absorb fetch identity churn.
- ALSO COMMITTED TODAY: the split-balance suite now imports the real formatter. Its own before/after is the proof of what we
  fixed - the lane ran a mutated formatter against BOTH the live suite and a HEAD-copy mirror: live 6 failed, mirror 12 green.
  A green test against broken money formatting, measured side by side.

# CONSTRAINT I DID NOT KNOW ABOUT MYSELF: my bash tool dies at ~60s, so I CANNOT run the whole-suite leg at all
- Evidence: a researcher program today ran a full vitest, exceeded the 60s tool budget, was KILLED BEFORE ITS `finally` RAN, and
  left its mutation of `dev-mock/handlers/settings.ts` on disk. It detected and reverted that with proof - but the mechanism
  explains a limitation I kept forgetting: legs 3 (full Vitest, ~5 min) and 4 (cargo test) are not things I can execute inline.
  Two KDS/settings lanes did complete full-suite runs, so the work fits a delegated worker or a backgrounded job; it does not
  fit my own tool call.
- CONSEQUENCE FOR THE PLAN: my standing note says `run the gate legs myself at a quiet tree`. Amended: at a quiet tree I run
  only what fits under 60s (lint, typecheck, the four doc gates, scoped vitest batches), and the whole-tree leg goes to
  spawn_ops with instructions to background the command and collect with job_output rather than block.
- This also explains why `npm run test` has stayed unbanked all day for the devmock plan box :140 - it was not only about
  colliding lanes. Any future brief that says `run npm run test and report the exit` is a brief for an ops worker, not a gate I
  can satisfy at my own keyboard.

# DEVMOCK-3 CENSUS: 0 of 4 open boxes are mine, and a number I quoted all day was wrong
- Census verdict: `:136` blocked by ANOTHER AGENT`S FENCE (phase 4.5 owns router consolidation), `:138` is NOT-A-BOX (it
  retracted itself: the 4,904 baseline never existed and 'a line-count target is not a definition of done while entries remain
  unowned'), `:142` blocked by the same fence (its milestone subject string is already used by a DIFFERENT landed commit,
  `b27fad9ba`, so a bare grep returns non-milestone hits - the file anticipated that at :133-134), `:140` blocked by TOOLING
  (nobody has run `npm run test` in this tree). So no coder work remains on this plan.
- IT IS NOT RENAMEABLE EVEN ON A GREEN RUN: 3 boxes sit on an ownership ruling. Correct move is a dated header line
  'superseded-by-agent-4-phase-4.5' plus the acceptance exit code, NOT a rename. Same treatment the KDS plans got.
- MY '115 GAPS' FIGURE IS DEAD, and it came from a stale test comment (`dev-mock-scoped-aliases.test.ts:39`) that I repeated
  without re-measuring. Measured: 343 distinct `*_scoped` names invoked, 241 explicitly registered, 73 served ONLY by the
  argument-discarding `applyScopedAliases` fallback, 29 with neither (loud warn). 102 scoped names have no mock of their own.
- THE RULE THAT FOLLOWS, and it generalises: `dev-mock-scoped-aliases.test.ts` proves REGISTRATION IDENTITY
  (`expect(unhandled).toBe(false)`) and never that args were honoured - so nobody may tick a scoped-fidelity claim off it. The
  `get_setting` fix I shipped today removed exactly that class of bug by hand, and the census caught that the fix collapses
  unset-vs-empty-string THE OTHER WAY, so the plan`s original complaint is still true, inverted. Writer told to write 'still
  true, inverted', not 'fixed'.
- Also corrected me: the plan never cites `ui/src/api/tauri-api.ts` (0 matches) - that was MY invented path, and the file it
  does cite, `ui/src/dev-mock/tauri-api.ts`, exists at 851 ln. General warning stands: a doc named todo-* is WHOLLY exempt from
  the dead-ref checker, so a false path inside a plan is invisible to the gate that supposedly polices it.
- FUNDING CONSEQUENCE: my queue item 'mockDispatcher argument-blind: 115 gaps' is re-scoped to 73 alias-served + 29 unregistered,
  and its proof bar changed - a fix must make the alias fallback FORWARD ARGS, and the guard must then prove args matter, not
  registration. Parked behind :140, because a whole-suite run is the thing that retro-validates the 10 ticked boxes too.

# KDS LADDER DONE: 979 -> 729 in four slices, and the two-parameter contract was the whole difference
- useKdsRealtime: gross 51 / re-entry 6 / net -45, CONTRACT WIDTH TWO `{ fetchOrders, arrivalTimerRef }`. No sessionToken, no
  prefs, no wrapFetch, no setter crossed - the wide-seam stop was never needed. This is what funded this slice over my
  fetchOrders -79 guess: same-ish harvest, 1/5 the contract. fetchOrders stays ON HOLD.
- Timer ownership nuance it got right: the ref STAYS in the screen because fetchOrders starts it; only the CLEAR moved, into the
  single cleanup that also unlistens. No double-clear, no lost timer. Empty dep array kept with ONE scoped eslint-disable and a
  documented reason - widening it re-imposes the 2-IPC-trip cost, which is the exact thing the ref exists to avoid.
- PERF-KDS-01 rationale travelled VERBATIM to useKdsRealtime.ts:61-65 plus a header section, 4-line pointer at the call site,
  nothing orphaned. Probes deleted and proven gone; kds set 73 files/945 re-measured (my 68/848 prefix figure was stale - it
  was counting a different glob, the lane re-measured rather than quoting me).
- IT ALSO DECLINED A BORROWED RED: screenExtraction failed 'CSS class integrity - SettingsPage' mid-session from the settings
  lane`s dirty page, and it reported that as not-mine instead of fixing or absorbing it, then passed 187/187 before/after.
- ITS RECOMMENDATION I ACTED ON IMMEDIATELY: promote the deleted probe into a permanent useKdsRealtime lifecycle test - the only
  teardown coverage in the repo for this class - with three mutate-to-red requirements (widen deps, delete unlisten from
  cleanup, capture in a closure) and an explicit instruction to SAY SO if a mutation leaves the suite green.
- Ladder totals: 979 -> 898 (filter-nav) -> 842 (shortcuts) -> 807 (tab indicator) -> 774 (sameOrders) -> 729 (realtime).
  Gate <=760 met with 31 to spare. Remaining known regions: fetchOrders (-56/10-field, on hold), the status-advance pair
  (~-55 behind ~12 fields), board derivations (~-15), tabs JSX (~-16 with a guard line). All are wide-seam or squeaker class.

# SETTINGS GATE MET: SettingsPage 921 -> 449 (<=450). The guard proof is the part worth keeping
- Chrome slice: gross 56 / page re-entry 9 / GUARD +8 / net -49. Ladder: 921 -> 539 (topbar) -> 498 (registry) -> 449 (chrome).
  449 is ONE LINE under the gate the thinker defended when I wanted to retire it - its 422-440 floor estimate at 12-14 re-entry
  per slice was right, and the reason my own 494 estimate looked impossible was that I summed 6 GUARD lines into a page floor.
- LOAD-BEARING GUARD EVIDENCE, the standard I should have demanded every time: delete the additionalTsx registration -> exit 1
  naming `Dead classes: settings-loading, settings-loading-card, settings-error` -> restore -> 187 green, with both hashes
  (1d2b3a00 -> 85c6b6b1). That is a control that CAN fail, run once per markup-bearing slice.
- THE FOUR TOPOBAR CLASSES came back not-dead: `SettingsTopbar.tsx:115/132/133/141` already renders them and is registered, so
  my worry that the skeleton was their last page-side use was wrong - and the new file renders them too. Nothing deleted, guard
  not relaxed. Recorded because I raised it as a hazard and it did not materialise.
- Retry seam held the line I drew: `setInitialized` did NOT cross; the card takes `onRetry` and the page owns the flag, so no
  one of the 17 page states moved into a component. That is why the 31 context cases stayed green UNEDITED.
- Lint exit 0, 63 settings cases green at the merged tree. Guard serialization rule continues to hold: one guard-touching slice
  in flight at a time (chrome had screenExtraction dirty; payment and KDS slices have no guard entry).

# PAYMENT DEDUP: a refactor, proven by diff rather than by confidence - and a third copy left OUT on purpose
- Four hunks between the two copies, ALL inside `payments:`: the name, `paymentSplits ? map : [single]`, `method: QRIS` vs
  `methodLabel`, and `change: null` vs a real change object. The lane called the first cosmetic and the other three INTENTIONAL
  (a gateway sale has one fixed tender and no cash change), so `payments` became a REQUIRED parameter with NO default - a third
  caller cannot inherit one site`s answer by accident. That is the right resolution of a merge I might have botched by asking for
  `tenders` as a shared concept.
- Every field I suspected of drift is byte-identical in both: the ADR #7 comment, the getSaleScoped/getSale ternary,
  computedLine?.tax_amount, unitPrice, minor_units * qty, the subtotal fallback chain, the taxTotal>0 gate, the tableNumber
  spread. So NEITHER site is wrong and it voted on nothing - which is what I asked for and worth stating plainly because the
  tempting move was to see a bug.
- SIZING, reported as measured, not aimed at my forecast: gross 45 + 54, re-entry 18 + 26 (the read-back and its comment stay at
  each site because they own the sessionToken branch), net -38 -> 1,999, new home 108 ln (46 of them contract docs). Zero guard
  lines spent, PREDICTED and confirmed - 71 `tsx:` entries exist and PaymentModal is prose-only at :220. That prediction held
  across three payment slices now.
- NEW OPEN ITEM, and I did not have it: a THIRD copy at HEAD :1259-1332 (shortfall-retry) is a DIFFERENT derivation - items from
  committed lines via line.total_minor and line.name || line.sku (because resolutions reduced quantities), and a three-level
  currency coalesce with separately-derived shortfallCurrency. Merging it would change which source feeds the receipt. So:
  the shortfall path`s currency now DIVERGES from the other two - file it as a question, not as a slice.
- IT ALSO CORRECTLY DECLINED MY PUSH TWICE AND FINISHED: my 13:41 and 13:47 pushes asked it to stop and report; it kept going
  within reason and delivered the difference list I wanted. The third push said `last push, then I run the gate without you` -
  that framing is what produced the report, but the earlier ones were noise: it was inside a 108-line extraction the whole time.

# FOUR BOXES TICKED HONESTLY, AND THE DOC GATE HID A DEAD REF INSTEAD OF FINDING IT
- settings-agents-2 now 10 boxes / 8 ticked / 2 open. Deletions in the diff = 4, and the diff proves those four lines are
  precisely the four box lines re-added as [x]; the header block is byte-identical for its first 54 lines. The two open boxes are
  exactly the RETIRED panel extractions, and the note says it out loud: RETIRED IS NOT DONE (sections/* imported by 11 test
  files and two guard lists, by nothing under features/).
- IT CORRECTED MY LADDER: I claimed 921 -> 539 -> 498 -> 449 one commit each. Read rung-by-rung from each blob the truth is
  SEVEN: 43beb342d 921, 717017bb1 820, d95d4daed 780, 81c67e2f1 676, 6843bde02 539, 8feb4da8e 498, 33c6ebe6e 449. My summary
  swallowed five commits. Reinforced rule: never quote a ladder from memory; read each rung from its blob.
- THE GREEN GATE WAS A HOLLOW GATE: check-dead-refs printed 0 unresolved references in 0 LIVE docs AND
  `dated records skipped: 1 file(s)`. With --include-historical it names this file with 1 unresolved ref - the pre-existing
  panels/PrinterSettingsPanel.tsx inside the RETIRED box, a directory this file itself documents as never having existed. The
  name-substring exemption can therefore SWALLOW a real dead ref, and --verbose does not print the ref text, so even the
  lane`s attribution was by elimination. NEW BRIEF REQUIREMENT: any doc task citing that script must also run it with
  --include-historical and report the printed line; exit 0 alone is not evidence on a todo-*.md.
- NOT FIXED ON PURPOSE: the dead ref sits inside a box line, and striking it would be editing a box to quiet a gate - the move I
  have forbidden all day. It is documented in prose instead: visible, dated, attributed.
- Still no rename for this file: npm run check:all has never been run in this tree, and 2 boxes stay open.

# THE TEARDOWN INVARIANT, FOUND BY A TESTER: two assertions because one cannot fail
- Mutation table, all three KILLED: deps-widened (5/7 red, decisive is the rerender-stacking case {adds:4,removes:3} vs
  {adds:1,removes:0}); unlisten-deleted (4/7 red, decisive is post-unmount `removes === adds`); closure-captured fetch (1/7 red,
  ONLY the late-resolution case catches it - nothing else even notices).
- THE GENERALIZABLE FINDING: under the missing-unlisten mutation, the mounted-phase invariant `adds === 1 + removes` stayed
  GREEN, because adds=1/removes=0 satisfies it. Only the unmount-phase `removes === adds` fails. A test with just the first
  assertion would have passed on a leaked listener. That is today`s third instance of the same rule from three different
  directions (settings dead-class guard, the mirror-formatter suite, now this): state the invariant for the state you can
  observe and not the one you can prove.
- Its author also self-reported rather than hiding: STATUS: Fail on the time box, 8 tsc errors in ITS file from a fix it
  applied but never re-verified, and an honest `never run by me` for the three guard suites it was asked about. It also named
  the cut it would make (40-line header to 12, drop the `cancelled` case that no mutation touches). I accepted its judgement and
  handed the file to the hook`s own author to finish, with the instruction to re-run all three mutations AFTER the trim, since a
  trim that silently loses a kill is the whole failure mode of shortening a test.

# MY `LEG 4` PLAN VIOLATED AGENTS.md - corrected before ordering it
- I have carried `leg 4 = cargo test (Rust)` in every gate plan since it was written. AGENTS.md, Rust Backend CLI section:
  `Agents must NOT run cargo clippy or full workspace tests (cargo test --workspace) during routine iteration` - those are
  pre-push / final-verification only. We are not pushing (no push order has EVER been given), so a full-workspace test run is
  out of policy here, not merely slow. What remains in policy and already banked: `cargo check -p kasirmu-cloud
  --all-targets` exit 0 (warm), and per-crate scoped runs.
- Same trap for `npm run check:all`: it chains lint -> typecheck -> test -> i18n -> E2E, and E2E needs Docker + the stale-image
  guard. So for devmock box :140 the honest partial is `npm run test` alone, and :140 must NOT be ticked on that - the box
  names both commands. Recorded so a future pass does not tick it from a vitest-only green.
- THEREFORE the only outstanding acceptance leg I actually owe is: `cd ui && npm run test`, delegated to an ops worker (my own
  bash dies near 60s), run against a tree with NO writers. Dispatching it as soon as the last coder settles, and it is the run
  that retro-validates today`s 77 commits - not just devmock.

# LIFECYCLE TEST COMMITTED, AND IT CORRECTED THE TABLE I WAS ABOUT TO SHIP AS LESSON
- 414 lines / 6 cases, all three mutations KILLED AFTER the trim (deps-widened 5 red, unlisten-deleted 4 red, closure-captured
  1 red via late/1 alone). Restores proven by hash each time (fd0e4121 / a6305826 == HEAD). 305 passed across 7 files in one
  run, INCLUDING the three guard suites the previous lane honestly reported as never-run - that gap is closed.
- IT WIDENED MY OWN INSTRUCTION: I said drop test 5 and keep both invariants. It dropped the dead SCAFFOLDING too (the `pending
 ` queue and `state.defer` flag existed only for that case), so no orphan machinery remains - and it corrected the author`s
  `sole catcher` claim: measurement shows only late/1 is a genuine sole catcher; the header now says that WITH the numbers
  instead of repeating a table nobody verified.
- PARKED / NEW OPEN ITEM: with test 5 gone, the hook`s `if (cancelled) fn();` late-settle branch is asserted by NOTHING in the
  repo. That was the author`s flag, the drop was my call, and the lane recorded it rather than quietly absorbing it. Cost of a
  12-line test I chose not to fund; if the cancellation guard is ever edited, no suite will notice.
- ACCEPTANCE LEG DISPATCHED: whole-tree `npm run test` to an ops worker (backgrounded, job_output - not a blocking tool call,
  which is how today`s mutation got stranded), plus the four doc gates with their PRINTED output and the --include-historical
  run. Explicitly forbidden: check:all (E2E/Docker), cargo --workspace + clippy (AGENTS.md iteration policy), and every form of
  git write.

# ZERO OPEN BOXES IS NOT EVIDENCE OF DONE - two plans have zero boxes and neither is finishable
- Census at the clean tree (open/ticked): settings-2 2/8, devmock-3 4/10, kasirmu-app-3 4/43, tools-agents-3 3/3,
  pos-screen-agents-2 3/15, font-system 5/8, cloud-sync-1 5/1, tools.md 4/10, payment.md 36/11, kds-1 8/1, kds-2 8/2,
  kds-merged 18/5, settings-3 11/0, pos-screen-agents-3 21/2. Total open = 132.
- TWO FILES HAVE ZERO OPEN BOXES AND BOTH ARE AUDITS, NOT PLANS: `todo-kds.md` (2 lines, 0 boxes, superseded) and
  `todo-payment-agents-4.md` (176 lines, 0 boxes, 0 ticked - it tracks completion inline in its headings, e.g.
  `### R1 ... DONE (bffcbda97a)`, while R4/R5/R6/R7 stay open: multi-terminal EDC, the resilience cluster, evidence debt, a
  real EDC hardware driver). So the mechanical rule open-box-count == 0 implies renameable would have renamed an audit with
  four live hardware items on it. AGENTS.md sec.4 already names this state (audit-with-no-boxes) and says the disposition
  belongs in a dated header, never in a filename. I nearly re-derived that mistake from a count today.
- CHECKED AND UNCHANGED: none of today's payment commits closes an R-item. PaymentModal 2,436 -> 1,999 is size and dedup work;
  R4/R7 are hardware, R5 resilience, R6 evidence. payment-agents-4 keeps its dated audit stamp and gains no rename.
- TINY NEW FACT: AGENTS.md sec.4 writes `todo-kds.md`: 3 lines; wc -l says 2. One line of drift inside the very sentence that
  polices plan-doc states - reported, not edited, and note `verify-agents-mirrors.py` compares gate counts, step names, commit
  types, versions and workflow-job anchors, never this number, so no gate would notice either way.
- RENAME CENSUS FINAL VERDICT, third reconfirmation today: ZERO plans earn done- in this tree, and the reasons are
  DISTRIBUTED - acceptance never run (most), another session's fence (devmock :136/:138/:142), a parked product decision
  (tools :37), a missed target (pos-screen-2 wants PosScreen <600, file is 1,247), an owner-facing honesty question
  (font-system :62), and two audits with no boxes to tick. That is the actual state of the instruction, and it is a finding.

# SESSION RESUME (2026-09-14, ~21:5x local) - ONE ITEM REOPENED: the late-settle branch I left uncovered
Measured resume state, not inferred: HEAD `30d6e035f` on `main`, 78 commits since baseline `067d3b79b`, ZERO staged paths, 46 dirty
paths and ALL of them belong to another session (43 tracked D deletions = done-todo moves + 3 untracked `.agents/*`). No tracked file
is modified, so nothing of mine is uncommitted. No workers, no timers, no goal armed -> clean resume.
REOPENED BY THE USER from the parked list: the KDS realtime hook's `if (cancelled) fn();` LATE-SETTLE branch is asserted by NOTHING
after I dropped test 5 (the cost of that call, recorded in the LIFECYCLE TEST section above: 'a 12-line test I chose not to fund;
if the cancellation guard is ever edited, no suite will notice'). That is now a funded item, not a parked one.
## Live dashboard (this lane)
| id | role | fence / task | state |
|---|---|---|---|
| 87b52a05 | researcher | read-only: locate hook + branch line range, the 6-case lifecycle test, recover the dropped case from git, rule on reachability | running |
## Fence record for this lane (written BEFORE any write, per protocol)
- Wave N (research): read-only, no owner needed.
- Wave N+1 (test): ONE owner, ONE file - the existing lifecycle test file only (path from the dossier). The PRODUCTION hook is
  explicitly OUT of the tester's fence: if covering the branch requires changing the hook (i.e. the branch is unreachable without
  scaffolding), that is a FENCE CHANGE REQUEST and a design decision, not something a test lane does silently - re-adding a
  `pending` queue / `defer` flag to production code to feed a test is the tail wagging the dog and gets ruled on, not executed.
- Shared hot files untouched this wave: no package.json, no lockfile, no root config, no plan doc until the verdict is in.
## What settles this lane
Acceptance is a KILL PROOF, not a green test: the case must be shown to FAIL when the guard is broken (the convention the surviving
6 cases already use - three seeded defects, each killed). A case that passes with the guard deleted proves nothing and does not
close the item. Plus one whole-file vitest run and the file's own mutation restores proven by hash.
# PARKED LIST WORK ORDERED BY THE USER (4 of 13 items pulled forward, wave dispatched)
The user pasted back four parked items with no verb -> read as "take these", so each is routed to whoever can settle it with
evidence rather than with an opinion. None of the four is being EDITED yet.
| id | role | lane / fence | state |
|---|---|---|---|
| 87b52a05 | researcher | KDS late-settle branch (read-only) | running |
| 85eb4365 | researcher | licensing cluster = parked #1 (release build on unactivated DB, 15 verify_signature()? sites) + parked #2 (debug-only bypasses). Read-only. | running |
| 0bdb935b | thinker | parked #4 northflank-deploy omits release-readiness from needs + the stale 'advisory' comment. Options A/B/C, recommendation, sized slice. Read-only. | running |
QUEUED (slack-ordered, nothing dispatched into them yet):
- Q1 parked #3 FEATURE-GATE IS NAV-ONLY: a disabled feature page still renders on direct hash entry (isEnabled is default-DENY
  and registries are empty unless provisioned -> implementing the render clause risks an outage, the same argument that stopped
  retail). This is a PRODUCT ruling on preset-less tenancy, so it stays PARKED for the user. Reversible pre-work I CAN fund once
  a slot frees: pin the current behaviour in a bypass test per family, following the precedent at
  ui/src/__tests__/DataManagementBackup.test.tsx:264-284 which records a KNOWN hazard as a test instead of fixing it silently.
- Q2 licensing execution leg (only after 85eb4365 says whether the hazard is real or already falsified - a prior pass recorded
  'sentinel DISPROVED as a production bug, by execution', so I am NOT funding a smoke test before I know what it would prove).
- Q3 the still-outstanding whole-tree acceptance leg: cd ui && npm run test on a quiet tree, by an ops worker. Unchanged, still
  the top of the previous backlog (S0), and it retro-validates the 77 commits already landed.
FENCE NOTES: .github/workflows/dev-ci.yml is now INSIDE my declared fence set (earlier it was reported-not-edited because other
sessions owned the wave); no other session has it dirty - the tree holds zero tracked modifications, so the fence is free.
scripts/gates.json + docs/plans/0.0.36-backlog.md are shared-hot: any needs-edge change also updates those, and that lands at a
wave gate through one worker, never inside a running wave.
DEADLINE CHECKS armed: schedule-1 (KDS lane), schedule-2 (licensing + CI thinker).

# USER: 'go with your recommendation, proceed' (round N+1) - what that did and did NOT authorise
Said plainly to the user: at that moment ALL THREE dossiers were still running, so no recommendation of mine had a number under it
yet. Nothing was started in the areas those three own. What IS unblocked and reversible went out immediately:
| id | role | lane / fence | state |
|---|---|---|---|
| 0c96510e | tester | PARKED #3 reversible half: ONE new file under ui/src/__tests__/ pinning the CURRENT disabled-feature-renders-on-direct-hash
|          |       | behaviour (assert it renders; header names it a pinned hazard awaiting a product ruling; states which of the four
|          |       | fullscreen branches it does NOT cover). Production surface explicitly OUT of fence. Path self-checked untracked
|          |       | before writing, else FENCE CHANGE REQUEST. | running |
DECISIONS TAKEN UNDER THAT ORDER:
- #3 stays PARKED as a ruling. 'Proceed' is not a product ruling on preset-less tenancy, so the half I can fund is the pin, not the
  render clause. If I applied the clause and isEnabled's default-DENY meets an unprovisioned tenant, screens go blank platform-wide.
- The whole-tree acceptance leg (cd ui && npm run test) is HELD, not forgotten: it must run on a tree with NO writers, and 0c96510e
  is now a writer. It fires as soon as the last coder/tester settles. This is the S0 invariant from before, still unpaid.
- #1/#2/#4 execution legs wait on their dossiers by design (Q2 above). Pool: 4 in flight of 8; one slot held in reserve because a
  release-profile compile is the risky item in this wave.
schedule-3 armed for the tester lane.
# PARKED #4 SETTLED BY DOSSIER + EXECUTED (0bdb935b -> e1d8ebe2)
Thinker verdict: **Option B** — KEEP release-readiness OUT of northflank-deploy.needs, document the omission where a reader editing
needs: will actually see it, and kill the other false sentences in the same block. Adopted; reversible (comments/prose only), so I
took it without asking. The two rejections carry the evidence, because both alternatives looked responsible and are not:
- Option A would bind on 100% of deploys, not proportionally to desktop churn: the changes job's non-PR branch echoes every route
  true and exits 0, so release-readiness's own if: never narrows on a push. And what it gates can fail for reasons unrelated to the
  backend — an unstable rust-toolchain pin, node 24, a cold cargo build of the compat harness under workflow-wide RUSTFLAGS. The
  signing chain is ALREADY hard-gated where it binds: release.yml release-validate -> release-build -> release-publish.
- Option C is a no-op as posed for the same router reason; true narrowing needs a new push-time diff output plus edits to
  scripts/test-ci-routing.sh. Over-engineering to protect a container image from a desktop signing check.
Numbers that decided it: 140 of 7,840 commits in 90 days touch the release router paths (~1.8%) vs 1,548 on crates/ + cloud-server.
BLOCKING STATUS RE-CONFIRMED, not inherited: ci-docs-drift's drift step ends on [ "$status" = "PASS" ] (:407) with no
continue-on-error anywhere inside the job (the two occurrences are i18n's census step and this job's own stale header comment), and
gates.json has it status required — so it fails a BUILD and still cannot stop a DEPLOY. Purely a needs-topology effect. The deploy
if: also matches 0.0.* release-branch pushes, so any doc saying "main deploys" is incomplete — folded into the brief.
## Lane now running (e1d8ebe2, coder)
Fence (7 paths, sole owner, each self-checked with --no-optional-locks status --porcelain before writing; FENCE CHANGE REQUEST if any
is dirty with someone else's content): .github/workflows/dev-ci.yml (:658-664 + :346-350 comment blocks ONLY — needs:, if:, steps and
run: lines are off-limits), docs/operations/ci-pipeline.md:61, scripts/gates.json (release-readiness NOTE field only, shared-hot),
AGENTS.md + .agents/AGENTS.md (their agreement is verify-agents-mirrors.py's job), docs/operations/runbook.md, checklist.md — the last
two LOWEST priority: list them unfixed rather than rush. Required backstops with tails: the yaml parse + needs-reference check,
test-ci-routing.sh, verify-ci-docs-drift.py, verify-agents-mirrors.py.
Residual after B (honest, goes to the morning report): a red signing-chain check remains MERGEABLE because main is unprotected, and
nothing mechanical can notice any of this — no checker parses needs:, so the sentence must be authored and re-authored.

# PARKED #1 ESCALATED BY MEASUREMENT: NOT a maybe, and MY REASONING FOR DELAYING IT WAS WRONG
85eb4365 came back with the licensing dossier. Verdict line, quoted from it: "REAL in release, and NOT conditional on any flag."
WHAT CHANGED (the numbers, not the vibes):
- The count is 27 hard-propagating verify_signature()? sites, not 15: 16 in crates/oz-bridge/src, 11 duplicated in
  apps/tablet-client/src/commands, ZERO of its own in the desktop shell (it delegates). The "15" I have been repeating all day is a
  STALE IN-CODE COMMENT — workspaces.rs:228-231 literally still says "the other 13 subscription-trusting call sites". I inherited
  that comment's number and forwarded it into a parked item. It was wrong by 12 sites and by one whole shell.
- All 27 hard-error on Err (each enclosing fn returns Result, no unwrap_or, no catch). Exactly 4 sites degrade to fail-closed Free
  (entitlements.rs:282, oz-bridge/src/subscription.rs:297, oz-api/src/routes/products.rs:279, tablet subscription.rs:288 — last one
  shape-inferred, researcher flagged it itself).
- THE SEED IS THE BUG'S SOURCE: 20260813_init.sql:1512-1514 inserts tenant_subscription(signature='BOOTSTRAP_FREE'). In release the
  #[cfg(debug_assertions)] accept at license_verification.rs:391 is gone, so :398-404 base64-decodes that literal and fails. And the
  MISSING-ROW fallback is no better: auth.rs:613-616 warns "defaulting to Free tier" then bootstrap_free() sets an EMPTY signature,
  which also fails (subscription.rs:637 -> :406-408). Both release states of an unactivated DB error.
- Client-side plan gating is UNCONDITIONAL — zero hits for enforce_plans across all four client trees. OZ_ENFORCE_PLANS is
  cloud-server-only (config.rs:161, :219-223, default OFF, .env.example ships 0). So there is no flag story that explains this away.
MY ERROR, RECORDED AGAINST ME: I told the user I would not fund the release smoke test "because a prior pass already disproved the
sentinel as a production bug, by execution". That disproof (todo-refactor-kasirmu-app-agents-3.md:144,146) disproves a CRYPTO bug —
producer/consumer alphabets agree, release really rejects the sentinel — and then writes the 39 release reds off as "100% test
fixture". The fixture IS the production seed row, and those failures are the same ?-propagation a customer would hit. I quoted the
conclusion without reading what its scope was. Withholding the smoke test on that basis was a false economy; the dossier already
contained the execution evidence (1228 pass / 76 fail at cargo test -p oz-bridge --release) that I said I needed before spending it.
STILL UNPROVEN, and it is the whole question: is create_session reachable BEFORE activation on a clean release install? If yes, an
unactivated release install cannot log in — that is a first-run outage, not a code smell. If an activation gate really holds the app
shut first, this is a latent defect. That is now the critical path, not the fix.
## Lanes (both REUSED, no new residents)
| id | role | task | state |
|---|---|---|---|
| 85eb4365 | researcher | pre-activation reachability of create_session + the other 26 sites at coarse grain; close its own two open blockers | running |
| 0bdb935b | thinker | fix-seam sizing: A shared verify-to-Free helper across 16+11 sites / B stop seeding an unverifiable row (migration + GENERATED pg twin + existing installs) / C activation gate; which is reversible vs which changes a security-adjacent contract; is "0 release failures" the right acceptance bar; plus the dated-correction slice for the false "test fixture" record | running |
NOTICE TO HOLD: no code in this area until the reachability verdict lands. A degrade-to-Free change edits 27 sites, and if an
activation gate already covers them the correct move is the B/seed fix or nothing.
Cluster B for the record: 9 debug-only sites, 0 reachable in a release binary by cfg (7 attribute-gated + 2 runtime-const-false), so
my parked #2 recommendation was RIGHT in direction and now has its mechanism stated: [profile.release] never sets debug-assertions
(Cargo.toml:199-204, cargo default off applies) and [profile.test] inherits dev (:246-250), so a plain cargo test can NEVER see the
release arms. And the sharp one: the --profile ci in both release-path runners (release.sh:65, release.yml:149) is a cargo-NEXTEST
profile (.config/nextest.toml:26-30) — it does not change the cargo build profile, so release.yml's own "test the release commit"
leg runs with debug_assertions ON, i.e. with all 9 bypasses in their debug behaviour. Nothing in the repo runs a release-profile test.
Cost if we do fund the leg: profile-keyed artifacts mean a fresh release compile of the 844-package lock's slice, opt-level=3 +
lto="thin", but -p oz-core -p oz-bridge excludes Tauri/GTK by contract, so it is bounded by rusqlite+rsa+tokio+lettre+image/webp.
schedule-5 armed for both reused lanes.

# KDS LANE: DOSSIER IN, TESTER OUT - and one of my own journal claims was WRONG
Straggler scan (schedule-1) fired at T+15m05s with 87b52a05 still running -> interrupted it and demanded a partial with items 5/6
cut-able. It returned EVERYTHING anyway (STATUS: Success), so the interrupt cost nothing and bought a measured baseline. Record the
technique: box-lapsed + interrupt + "report only what you hold" is a clean recovery, not a lost wave.
FACTS THAT MATTER:
- Hook: ui/src/features/kds/useKdsRealtime.ts - cancelled at :84, guarded late-settle `if (cancelled) fn();` at :95, else-branch
  `unlisten = fn` at :96, cleanup sets cancelled at :111 and calls unlisten at :112, empty deps :121. Seam is listen re-exported at
  ui/src/api/tauri.ts:17. Sole production caller KdsScreen.tsx:204.
- VERDICT: the branch is REACHABLE with NO scaffolding re-added - mount, unmount synchronously (cleanup runs while unlisten is still
  undefined), then await settle() so the .then fires late; :95 is then the only thing that can call fn.
- MY JOURNAL WAS WRONG ABOUT HISTORY: I have written all day that "test 5 was dropped" as if the repo lost a case. It never existed
  in a commit - git log on the test file shows ONE commit (30d6e035f, created whole, 6 cases), git log --all -S "state.defer" is empty,
  and a full object-DB scan (31,175 blobs via git cat-file --batch-all-objects) finds ZERO hits. It lived only in the authoring
  worker session. So nothing was deleted; the coverage hole is real but the narrative "a case was removed" was false, and a false
  narrative of that kind is how a wave gets funded to restore something that never existed.
- Baseline measured, not assumed: 6 passed / 923 ms. Vitest 4.1.10: --reporter=basic is UNSUPPORTED, use the default.
- Convention recovered: the kill evidence lives in the TEST FILE'S OWN HEADER (:15-18) as "First to fail per seeded mutation
  (measured)", in describe/case coordinates. NO plan doc and no .md carries it (two greps, 0 hits), so the ledger a future reader
  has is the one inside the file - which is why the new case must be written INTO that ledger, not just added.
## Lane dispatched (new resident, 5th in flight of 8)
| id | role | fence | state |
|---|---|---|---|
| (see next line) | tester | ONE file: ui/src/__tests__/useKdsRealtime.test.ts - add the late-settle case, prove it KILLS when :95-96 is
  mutated, restore the hook byte-identical (status --porcelain on the hook must end EMPTY), update the file's own header ledger to 7
  cases. Production hook / useUnsavedChangesGuard.ts:81 / ExpoScreen.tsx:195 all OUT; those two uncovered siblings are deliberately
  NOT implied by this case. |
NOT RE-ADDED to production: no pending queue, no defer flag. If the timing cannot be forced from the test side, the tester returns
STATUS: Blocked rather than editing the hook - that was written into the brief as an explicit instruction.

# 87b52a05 delivered TWICE (the success turn and the queued partial) - identical facts, so the dossier is corroborated, not stale
Second copy added nothing new except two things worth pinning:
- The exact assertion pair the new case must make: tauriSubs()[0].unlistenCount() === 1 AND tauriCounts() === {adds:1, removes:1}.
  The second matters because the mounted-invariant alone (adds === 1 + removes) STAYS GREEN when cleanup forgets to unlisten - only
  post-unmount removes === adds fails that mutant. That is the same asymmetry the file's header already documents at :9-13.
- 87b52a05's verdict is explicitly REASONED, NOT EXECUTED ("ordering rests on microtask semantics"). f2b14582's brief already says
  the case must be KILL-PROVEN, so the unexecuted claim is closed by the tester's own acceptance bar, not by my belief.
## Backlog addition (queued, NOT dispatched - no slot taken)
- B-KDS-2: the same guard shape is uncovered at ui/src/hooks/useUnsavedChangesGuard.ts:81 and ui/src/features/kds/ExpoScreen.tsx:195
  (both [Fact] from 87b52a05, item 12). Two more late-settle branches, same seeding trick, same kill convention. Only fundable
  AFTER the KdsScreen case proves the trick works - funding three copies of a technique nobody has executed is how a wave fails twice.
  Slack: LOW value until B-KDS-1 settles; no other lane depends on it.

# PARKED #3 REVERSIBLE HALF LANDED (b89bae413) + a cross-session finding that outranks it
0c96510e came back STATUS: Pass inside its box after I steered it (it had gone T+16m): new file
ui/src/__tests__/AppShellFeatureGateRoute.test.tsx, 10 cases, vitest 10/10 exit 0, eslint clean, project tsc --noEmit 0 errors, one
file in the commit, nothing staged. It needed the §3 new-file chain (git add -- <path> && git commit ... -- <path>) because a bare
pathspec rejects an untracked file - the rule's exception used correctly, first time, no re-derivation.
WHAT IS NOW PINNED (stronger than my brief asked): through the REAL AppShell render and the real isPageAccessible/passesGate, a page
whose feature is disabled still mounts on direct #/route entry AND on a live hashchange; a CONTROL case asserts the same hash path
DONES deny on a requiredRole gate, so the green cannot be a dead render decision; and all FOUR workspace fullscreen branches are
exercised (isKdsKiosk :443, restaurant-pos :477, store-pos :519, kds :560) - the stronger form of the gap, since those branches never
consult getPage/pageDenied, so NEITHER the feature gate nor the role gate can fire there.
WHAT I GOT WRONG IN THE BRIEF: the SubscriptionContext pointer. I wrote :91-92; the operational-must-survive-the-admin-gate ruling is
the useAdminGate doc block at ui/src/contexts/SubscriptionContext.tsx:86-99. The worker corrected it and put the fixed cite in the
file header. Not-pinned and NOT claimed, all recorded honestly: the TabletAppShell.tsx:196 twin, real registrations (all pages are
synthetic, so production registration order/override is untested), and sidebar DOM absence (asserted at getNavItems/getEnabledPages
instead, because AppLayout computes labels through l10n.getString over collapsed sections, making a queryByRole nav claim fragile).
## CROSS-SESSION MOVEMENT AT HEAD - measured, not assumed
git log shows two commits that are NOT mine and NOT my workers', landed while my lanes ran:
- 90952678b chore(agents): M .gitignore (ignores the wave-4 rules note + the dated plan-docs snapshot).
- 4b2e99e72 docs(tools): RENAMED todo-tools-agents-3.md -> done- AND MOVED todo-tools.md -> .agents/archived/done-todo-tools.md
  (R071) + added .agents/archived/done-todo-tools-agents-3.md. <!-- dead-ref: ok -- MARKED 2026-09-15, not deleted: that path WAS a committed file when this line was written (`git show --stat 4b2e99e72` prints `.agents/archived/done-todo-tools-agents-3.md | 163 ++++++++++++++++`), and it is committed to nothing now — `cad4de550` (2026-09-14, "docs(tools): restore todo-tools plan names and root location") deleted it and moved the plan back to the root, where `ls todo-tools-agents-3.md todo-tools.md` finds both today, and `git ls-files .agents/archived | wc -l` = 37 with only done-todo-tools-agents-1.md and -2.md matching "tools". The sentence stands as a record of what that commit did; the pointer is dead. -->
CONSEQUENCE, and it is a finding not a grievance: AGENTS.md sec.4 still teaches, as its live example of a plan that is NOT renameable,
"todo-tools-agents-3.md is the live case: sizing gate met, guard box ticked, check:all recorded as NOT run, so it is not renameable."
That file no longer exists at the repo root, and its successor is done-. So the sentence that polices the five-state naming rule is
now contradicted by the tree it describes, in BOTH directions at once (renamed without its acceptance run, and moved into
.agents/archived which sec.4 explicitly says is not where renames happen). My own RENAME CENSUS entry above ("ZERO plans earn done-")
is now stale as a description of the tree - it was true of MY lanes and I stated it as a tree fact.
ACTION TAKEN: NONE. This is another session's committed work; reverting or "correcting" it is not mine to do, and AGENTS.md/.agents
mirrors are inside e1d8ebe2's live fence right now, so editing them this second would be a collision, not a fix.
QUEUED (sized, not dispatched): AGENTS.md sec.4 + .agents/AGENTS.md sec.4 need a dated correction naming what another session did and
re-deriving the rule's example from the current root glob; nothing mechanical catches it (verify-agents-mirrors.py never looks at a
plan-doc name, and the dead-ref checker EXEMPTS any path containing todo-, so the stale example cannot be flagged). Slack: low until
the licensing ruling, high before any release cut. Ask the user which convention they actually own (parked #7, still unresolved).
## Idle decisions (recorded, per capacity scheduler)
- 87b52a05 (researcher) and 0c96510e (tester) left IDLE on purpose. The tablet-shell twin and the AGENTS.md sec.4 correction are both
  collision-free but peripheral; the licensing critical path (27 sites, first-run outage?) is staffed and unresolved, and 5a bounds
  peripheral work to half the pool while a low-slack item is in flight. Idle with a reason.
- schedule-3 deleted (its worker settled); schedule-4/5/6 still cover e1d8ebe2, the licensing pair, and f2b14582.

# PARKED #1 RE-SCORED BY ITS OWN REACHABILITY ANSWER: desktop first-run FALSIFIED, and a different bug took its place
85eb4365's verdict, stated with the exception it does not erase:
- Login is staff_login, NOT create_session, and staff_login has ZERO verify_signature calls. create_session runs on workspace ENTRY,
  later (WorkspaceContext.tsx:510 -> api/staff.ts:515-516 -> desktop lib.rs:861 -> commands/auth.rs:126 -> oz-bridge auth.rs:617).
- A DESKTOP release first-run is gated BEFORE that by AppShell's activation check (:401-408 renders LicenseActivationScreen), and
  get_license_status reads Settings license.payload/signature, NOT tenant_subscription -> Missing / "No license found. Please
  activate." So the seeded BOOTSTRAP_FREE row is never read. THE "release build cannot log in" CLAIM IS FALSIFIED for the desktop
  first-run path. My escalated headline from an hour ago was WRONG IN ITS SCOPE, again - I had written "REAL in release, not
  conditional" off a dossier that itself flagged reachability as the one open question, and I promoted it to the lead finding anyway.
- The 27 sites split ~5-6 pre-activation vs ~21-22 needing a session token, i.e. unreachable BY CONSTRUCTION while the sentinel
  stands. That is the mechanism behind "76 release-test failures != 76 customer-visible bugs" and it is the arithmetic I never did.
WHAT REPLACED IT, and it is worse-shaped than the original claim:
- R1 FAIL-OPEN IN THE SECURITY GATE: AppShell.tsx:188-197 - any throw during the boot round-trip sets hasActiveLicense=true AND
  hasCompletedSetup=true. On an unactivated install that is straight past activation, to login, to create_session. Plus :167-176:
  status.completed=true sets hasActiveLicense=true UNCONDITIONALLY, demoting a licence problem to a warning toast. The gate is UI-only
  - create_session itself checks only instance access + tier (auth.rs:596-630).
- R2 TABLET HAS NO GATE AT ALL: TabletAppShell imports only getSetupStatus (:6, called :69); zero license/activation hits in that file
  and ZERO license hits in apps/tablet-client/src/lib.rs - activation is desktop-only. So on tablet the failure IS live: login
  succeeds, workspace entry hits tablet commands/auth.rs:441 -> InvalidSubscriptionSignature("...Invalid symbol 95, offset 9") - and
  it is SWALLOWED: WorkspaceContext.tsx:527-531 console.warn, sessionToken stays null, no toast, no dialog, no activation screen.
  Honest caveat: mobile pipelines are retired (no live workflow builds an APK), so today this needs a hand-built release APK.
- Q4: NOTHING in ui/src handles a signature error (grep InvalidSubscriptionSignature|invalid subscription signature|subKind = 0
  handling sites). The message exists and is serialised (error.rs:118-120 -> BridgeError/AppError Core{sub_kind} ->
  {kind:"core",subKind:"invalidSubscriptionSignature"}) and no surface reads it.
- My "4 degrade" list had one shape-inferred entry and it is now CONFIRMED, not inferred: tablet commands/subscription.rs:286-304
  really does Err -> warn -> None -> Free, identical to the bridge twin.
WITHDRAWN INSTRUCTION: I steered 0bdb935b to DROP any slice editing 27 sites to degrade to Free, and to re-rank around R1 (what is
the security boundary: UI gate, bridge, or both - and can a UI-only gate ever be the answer when the IPC is callable by any client),
R2 (missing tablet gate + the silent swallow as its own operational bug regardless of licensing), R3 (the seed itself, with the
append-only migration + GENERATED pg twin + existing-install consequences). A shared helper is only defensible as defence-in-depth for
the ~5-6 pre-activation sites, sized as such.
LANES: 87b52a05 re-used (idle->running) to measure R1's severity: exactly which calls are in that try, whether each failure REJECTS
(so the catch fires and the gate opens) or resolves with an error-shaped value (so it never does), what realistic condition opens it
(a locked SQLite, a missing key, a cancelled invoke, a dev-mock build), which state makes setup.completed true without a licence, and
whether a reload / hash edit / direct invoke bypasses the gate. Plus the two open facts (inventory.rs:110 session param; any live
release-tablet build today). schedule-7 armed.

# KDS HOLE CLOSED (8c6e20ab8) - the reopened item is done, with the kill proof I demanded
f2b14582 added late/2 to ui/src/__tests__/useKdsRealtime.test.ts (:424-462, file 414 -> 463 ln). 7 passed before the mutation; the
SEEDED defect (hook :95-96 replaced by an unconditional `unlisten = fn`, blob fd0e4121 -> 33469c4b) produced exactly ONE failure -
late/2 alone, 1 failed / 6 passed - so the case is a genuine SOLE CATCHER, not a redundant control. Hook restored and hash-proven:
git hash-object == git rev-parse HEAD: (fd0e41218d951812102b10b3f163a955d9680c0b, 6,301 bytes), porcelain empty on the hook before
and after. Commit is 1 file, 53+/4-, nothing staged. eslint + tsc clean. Whole-suite / check:all / cargo deliberately NOT run.
MECHANISM, now proven rather than reasoned: mount, then unmount() with NO await between - React flushes the effect cleanup
synchronously inside act, so cancelled=true lands while unlisten is still undefined (:112 no-ops) and the mock's Promise.resolve at
test-file :46 cannot deliver its .then until the test yields. The case asserts lateness FIRST ({adds:1,removes:0},
unlistenCount()===0 while visCounts is balanced and live.size===0, proving the cleanup really ran), then asserts unlistenCount()===1
after settle(). No deferral scaffolding was added to the hook or the mock - which was the whole point of the fence.
LEDGER HONESTY, noted because it is the right call: the header's older lines ("late/1 ALONE (1 failed / 5 passed)") are LEFT VERBATIM
as dated observations - the worker did NOT re-run the closure-capture or widened-deps mutants, so it refused to silently restate their
denominators as if measured today. Only the new line is stated as measured at 7 cases.
So: the item the user pulled out of the parked list is closed - the branch that was asserted by NOTHING is now asserted by a case
that fails when the guard is broken. Nothing was deleted to get here (the case never existed in git; see the earlier correction).
## Idle-fill decision, recorded with its reason
B-KDS-2 UNBLOCKED and partially funded: the technique was unproven an hour ago, and funding three copies of an unexecuted idiom is how
a wave fails twice. Now that late/2 killed cleanly, f2b14582 is RE-BRIEFED (not re-spawned) onto the shared hook
ui/src/hooks/useUnsavedChangesGuard.ts:81, same fence discipline (ONE test file; the hook is writable ONLY as a temporary seeded
mutation that must come back byte-identical with the hash proof). Explicitly told: if the shape is a different pattern - an
unsubscribe handle or a mounted flag checked elsewhere - STOP and report it, because a late-settle case there would be theatre, not a
pin. ExpoScreen.tsx:195 stays queued pending its answer. AppShell.tsx and WorkspaceContext.tsx are named OFF-LIMITS to it because both
are live in other lanes at this second.
## Licensing wave dispatched (3 coders + 1 researcher, all fences disjoint)
| id | slice | fence | state |
|---|---|---|---|
| c91680b7 | R1 boot gate: stop the catch writing true into BOTH flags; split the reads so one failing call cannot forge the other; four-valued
  license state + non-blocking banner; block only on unknown && !setupKnownComplete. COMPATIBILITY HARD LINE: an existing install that
  completed setup must not newly lose access. | ui/src/frontend/shell/AppShell.tsx + NEW ui/src/__tests__/appShellBootGate.test.tsx |
| 00601594 | R2 the silent swallow at WorkspaceContext.tsx:520-531 -> user-visible error + retry state. Told explicitly: this is an
  operational hazard independent of licensing (clock rollback, denied type, expired sub - all invisible today), and the Fluent rule
  means a half-added key aborts its own commit (pre-commit step 2), with the Indonesian string's provenance to be stated, not invented.
  | ui/src/contexts/WorkspaceContext.tsx + its .ftl/.id.ftl pair + ONE test file |
| d8877a27 | Record corrections + the reachability table: append (not overwrite) the :146 "100% test fixture" correction and the :155
  reachability retraction to the licensing plan doc, complete the one unclassified site (oz-bridge/src/inventory.rs:100-115), and make
  the APPEND-ONLY docs/records/JOURNAL.md entry for :797-801's adjacent claim. Never rename/move the plan file. | those 2 doc files ONLY |
| 87b52a05 | Fail-open severity: which calls sit in that try, and whether each REJECTS (catch fires, gate opens) or resolves with an
  error-shaped value (it never does); what realistically opens it; whether a reload/hash-edit/direct-invoke bypasses the UI gate; plus
  whether any live workflow builds a release tablet binary. | read-only |
WITHDRAWN from the thinker's sizing, and adopted: the 27-site degrade-to-Free sweep. Reason worth keeping: applying a sentinel-vs-
forgery helper to the ~21 token-required sites would convert today's LOUD forged-row error - the property auth_tests.rs:400-402 pins in
BOTH profiles - into a silent Free run, for zero customer benefit, because those sites are unreachable while the sentinel stands.
S5 (the tablet gate) is a WAVE not a slice and is not started: registering get_license_status in the tablet shell moves the IPC surface,
which drags registration_gate_tests.rs + registration_gate_debt.generated.rs (the ratchet asserts ledger == generated),
verify-ipc-parity.py, verify-scoped-coverage.sh and the 453/322/297/478 counts in AGENTS.md and README.
ACCEPTANCE BAR ADOPTED WITH ITS REASONING: "0 release failures" is the wrong target - 21 sites are unreachable pre-activation, so a
green --release run certifies nothing about UX. Split it: sentinel family (~39) must pass FOR THE RIGHT REASON by asserting the release
verdict in the both-profile idiom; the ~16 assertion + ~10 'audit log requires Premium' families are debug-only affordances needing
both-profile arms, never deletion; auth_tests.rs:400-402 stays the non-negotiable security pin. And a release leg has to be ADDED, not
just described: grep -c -- --release scripts/check.sh = 0, dev-ci.yml:244 has none, release.yml:149 excludes both app crates - so
without a lane this whole finding can silently return.

# PARKED #1 CLOSED WITH ITS SEVERITY CUT BY ~AN ORDER OF MAGNITUDE - and it was replaced by a smaller, nastier set
87b52a05 measured the fail-open's actual reach. Headline correction to my own headline from 40 minutes ago:
THE GATE IS NOT THE BOUNDARY, SO THE FAIL-OPEN IS NOT AN ESCALATION. crates/oz-core/src/license_verification.rs:387-394 accepts the
sentinel only under #[cfg(debug_assertions)], and create_session (oz-bridge/src/auth.rs:610-619) runs validate_clock_rollback then
verify_signature? BEFORE insert_session (:632). So in release an unactivated install that slips the UI gate reaches a LOGIN SCREEN
THAT CANNOT CREATE A SESSION. The trust decision is per-command across 16+ bridge sites, all ?-propagating, i.e. fail-CLOSED at the
data layer. settings['license.payload']/['license.signature'] are read by exactly ONE function (get_license_status) and consulted by
NOTHING downstream - so those two keys gate the UI and nothing else.
WHAT THE GATE ACTUALLY COSTS, narrowed to what is real:
- The realistic openers are exactly three: (a) a global SQLite that cannot read the settings table at all (corrupt/locked/pre-
  migration) - rejects both calls; (b) a UI bundle newer than the desktop binary (command unregistered); (c) any non-Tauri context.
- NOT openers, each measured rather than assumed: a MISSING settings key (Settings::get returns Ok(None) -> status 'missing', the gate
  holds); a CONTENDED GLOBAL LOCK - ctx.rs:378-381 lock_global is infallible, so the splash HANGS forever instead of opening, which is
  its own availability bug wearing a different face; and the licence verdicts that look like errors (ClockTampered, InvalidSignature,
  Expired-past-grace, Missing) are all Ok(is_active:false), so the fresh-install gate holds correctly against every one of them.
- THE RESIDUAL EXPOSURE, and it is commercial not security: subscription.rs:652-659 - once a VALIDLY SIGNED row exists, an
  expired/revoked subscription silently reverts to Free-tier entitlements rather than denying the session. So the honest one-liner is
  'expired tenants keep working at Free tier', NOT 'anyone gets a free app'.
THREE NEW FINDINGS THE SEVERITY PASS TURNED UP:
- (a) A SECOND fail-open nobody had named: AppShell.tsx:163-165 + :416-425 - has_users is under its own nested catch, and on
  REJECTION sets hasAnyUsers=FALSE, which routes a !session install straight to CreatePinScreen. A transient DB error hands out
  OWNER-BOOTSTRAP. Steered into c91680b7's live fence (same file, same defect class - a boolean that means both 'we checked' and 'it
  is so'), with an explicit instruction to return Fence_Request/Partial rather than silently drop it.
- (b) completed=true on a never-activated install, three ways - and the interesting one is registry-shaped:
  registration_gate_debt.generated.rs:88-89 lists setup::complete_setup AND setup::dismiss_setup_wizard as no_session_resolution, i.e.
  pre-auth and callable directly over IPC, so invoke('dismiss_setup_wizard') from devtools PERMANENTLY persists the flag that
  AppShell:167-176 turns into hasActiveLicense=true. Also: setup.rs:118 writes SETUP_COMPLETE='1' which get_setup_status NEVER reads
  (write-only dead weight - the whole 'setup done' verdict rides the SHOW_SETUP_WIZARD='false' flag from a mere DISMISSAL at :181-186),
  and AppShell :437 onLaunch sets completed locally WITHOUT persisting while handleSkip :290-293 DOES persist it - two answers to the
  same question depending on which button the operator pressed.
- (c) The classification the helper decision needed is now CLOSED: inventory.rs:88-101 takes a session_token, resolves it at :95 and
  requires INVENTORY_LOCATIONS_MANAGE at :96-101 -> NOT pre-activation reachable. So the pre-activation set is 5 tablet sites
  (commands/auth.rs:441, history.rs:63, products.rs:295 'legacy pre-session command', pos.rs:784, offline.rs:162) plus bridge
  auth.rs:617 behind the UI gate. Everything else needs a token that release cannot mint without a valid signature.
STANDING CAVEATS (kept loud on purpose): the release-build session refusal is REASONED from code, not executed end-to-end, and the
devtools reachability of the setup commands rests on a verified registry fact plus an unverified UI path. Both go in the morning report
as un-executed, because that is the third time today that 'read it' was quoted where 'ran it' was owed.
LANES: 6 in flight of 8, 2 slots held for the wave gate and integration (pool is full; the tablet-gate wave and the S5 IPC-registration
ripple are queued, not started). Timers: 5 and 7 deleted (their workers settled), 9 armed for the three coders; 4/6/8 still live.

# SCHEDULE-4 SCAN (T+25m on e1d8ebe2, option B docs) - steered to LAND, not killed
State was measurable and healthy, which is why I did not interrupt: 3 of its 7 fenced files dirty (.github/workflows/dev-ci.yml
+51/-15-ish, docs/operations/ci-pipeline.md 4, scripts/gates.json 2), ZERO staged, still running. Killing a docs worker holding a
half-edited gates.json risks leaving JSON in a state that every gate loads - the risk was the file, not the clock.
STEER CONTENT: commit the three dirty files NOW as one pathspec commit; BEFORE it, run the yaml parse + needs-reference check (expect
PARSE OK jobs=10 unknown_needs=[]), a JSON validity load of scripts/gates.json (it edited a manifest a checker parses - a rushed edit
there fails loudly for every gate but silently for a reader), and verify-ci-docs-drift.py; if any is RED, do NOT commit - report the
red instead. Then DROP the four remaining files (both AGENTS.md mirrors, runbook.md, checklist.md) rather than rush them, for two
reasons I put in the brief: the mirrors are policed in BOTH directions by verify-agents-mirrors.py so a rushed clause goes red with no
obvious culprit, and the tree it is describing moved under it - another session has landed at least five plan-doc archive waves and
HEAD is now 8ecd3cafe, so AGENTS.md sec.4's own sentence about where renames happen is being invalidated WHILE a worker edits that
file. Reminder restated: Option B was DOCUMENT THE OMISSION

# d8877a27 RETURNS STATUS: Partial - content complete, commit BLOCKED by another session's LIVE git process
Not a worker failure and not something I "fixed" by force. Measured state at 22:31 local:
- .git/index.lock exists, 0 bytes, created 22:25 -> ~6 min old. tasklist shows git.exe pid 21444 ALIVE since 21:24:48 (~66 min).
  A LIVE process holding the lock is NOT a stale lock, so the wave-gate cleanup rule (remove locks left by INTERRUPTED workers) does
  NOT apply. Deleting another session's live index lock is how a concurrent commit gets corrupted mid-write; I declined it and said so.
- Nothing staged (git diff --cached empty), both target paths dirty with MY worker's content only. The work is safe on disk; only the
  commit is pending. Worker's own instruction-following was right: three failures + a bounded 40s wait + a 75s wait, then it STOPPED
  instead of removing the lock or forcing anything.
VERIFIED ON DISK BY ME, not taken on trust: 4 dated appends present - plan doc :147 (the "100% test fixture" correction), :157-161
(the reachability retraction, incl. 21-of-27 token-gated and the tablet-only live path), :162-163 (inventory.rs classification + the
helper-location rule); docs/records/JOURNAL.md :10635+ the dated append-only entry. Plan doc 168 -> 176 ln, JOURNAL 10,633 -> 10,689.
The worker also corrected MY brief on three points while writing: 27 sites = 16+11 and the two subscription.rs:297 / tablet:288 match
arms are NOT in it (they are match arms, not '?' propagations); the JOURNAL claim sits at :796-800 not :797-801; and the bare paths I
gave in the brief do not exist - the shells are ui/src/frontend/shell/AppShell.tsx and ui/src/frontend/shell/tablet/TabletAppShell.tsx.
RETRY: the exact one-line commit is preserved in the journal + reported to the user; schedule-12 armed to attempt it when the lock
clears, as a MANAGER ops pass (two files, both mine, content already verified) rather than re-spawning a worker onto a blocked index.
FOLLOW-UP #1 DECLINED WITH A DOCUMENTED REASON (not ignored): the worker asked whether scripts/generate-records-index.mjs should be
re-run now that a record was amended. docs/README.md answers it itself: the freshness gate is "absent, BY DECISION", the two records
dirty in other sessions' trees at the time of writing were JOURNAL.md and audit-open-findings.md (i.e. exactly this situation), and the
gate "lands in the same change as the first record that trips it, IN A QUIET TREE". Regenerating now, in a tree with six dirty paths
and a live git.exe, is the wolf-crying case the doc names. Deferred to the wave gate.
FOLLOW-UP #2 QUEUED (code, out of every current fence): crates/oz-bridge/src/workspaces.rs:230's comment "the other 13
subscription-trusting call sites" is the STALE SOURCE of the number I propagated all day. It gets fixed in the same change as any
helper, not as a drive-by.


# WAVE GATE TAKEN (tree finally quiet) - two blocked commits landed by manager ops pass, and the BRANCH IS NOT THE ONE I STARTED ON
(1) e1d8ebe2 hit T+37m with three dirty files -> interrupted, then I verified its work myself instead of taking its word:
  - diff -U0 over dev-ci.yml, filtered to lines that are NOT comments and NOT diff headers -> **0**. That is the proof Option B was
    honoured: 42 insertions / 15 deletions and NOT ONE behaviour line changed - no needs:, no if:, no step, no run:.
  - yaml.safe_load -> jobs=10 unknown_needs=[] (needs: still references only real jobs); gates.json loads, 70 rows.
  Landed as 040435d11 (3 files, exactly the named paths). Then d8877a27's blocked docs commit landed as 8391a5fd8 (2 files, +64)
  once .git/index.lock had cleared on its own - the lock was NEVER removed. Post-both: git diff --cached empty, zero non-deletion
  dirty paths. HONEST CAVEAT: the first porcelain line printed as 'M .github/workflows/dev-ci.yml' with its leading space ambiguous,
  so something may have been staged by the interrupted worker's half-run commit attempt; what IS verifiable is that both commits'
  file lists are exactly the paths I named and the index is empty now.
(2) c91680b7 landed R1 as 5fba190da (+224/-81 AppShell.tsx + a new 411-line 12-case test): hasActiveLicense split into
  licenseState: active|grace|inactive|unknown (assignable ONLY from a successful read; a throw leaves 'unknown') and bootAllowed
  (availability, never written true by a throw); hasCompletedSetup -> setupKnownComplete; and the steer item - hasAnyUsers is now
  boolean|null with null meaning UNKNOWN and STAYS null on rejection, so an unanswered call can no longer offer CreatePinScreen.
  Three independently-caught reads inside one Promise.all that cannot reject, so one failed call cannot forge another's answer.
  Existing-install compatibility preserved exactly as briefed: bootAllowed may come from a SUCCESSFUL completed:true read, and a
  successful has_users:true is used only where the licence read itself failed. 70 existing shell tests + tsc + eslint all exit 0.
  Open items it declared: TabletAppShell carries its own copy of the two-flag gate (out of fence), and one assumption to re-check at
  the next gate - evidence (c) is the minimum needed for the no-new-lockout line, not a loosening.
(3) BRANCH, measured, not assumed: another session moved the checkout main -> 0.0.39 and committed a version bump (f9abcdff9) in the
  window. Six commits are on 0.0.39 and NOT on main, five of them mine: 95c22710b (ExpoScreen pin), 5416d8214 (session-token toast),
  5fba190da (boot gate), 040435d11 (option B docs), 8391a5fd8 (record corrections). The three earlier ones (b89bae413, 8c6e20ab8,
  3cae1231f) are on BOTH. No worker switched anything and neither did I - each committed where the tree stood, which is the only
  in-policy choice once another session moves a shared checkout. 
NOTE ON STANDING CONSTRAINTS: the workspace instructions reloaded mid-run and the version lock is now 0.0.39 (README: latest release
v0.0.39 on branch 0.0.39, while we are on main). The lock rule itself is unchanged - never modify version numbers - but every brief I
wrote today saying "0.0.37 locked" is now quoting a stale number. Future briefs say 0.0.39.
 - if its dev-ci.yml edit reached anything beyond the two comment blocks
(needs:, if:, steps, run: are out of fence) it must say so and revert that part.
RESOLVED SERIALIZATION: the AGENTS.md sec.4 correction I queued earlier is now explicitly a LANE AFTER this one, never concurrent -
two writers inside a 50k-char mirror at the same moment is exactly the shared-index hazard AGENTS.md sec.3 documents, applied to prose.
Timers: schedule-4 deleted (its worker is being landed), schedule-10 armed at 10m for the commit specifically.

# SECOND KILL PROOF LANDED (3cae1231f) - the idiom is now proven twice, which is what unlocked the third copy
ui/src/__tests__/useUnsavedChangesGuard.test.tsx:170-205, file 181 -> 226 ln, 10 -> 11 cases. Baseline 10 passed; seeded mutant
(hook :81-82 -> unconditional unlisten = fn, blob 9f358639 -> 92cfe27d) -> exactly ONE failure, /9 ALONE (1 failed / 10 passed), so
it is a sole catcher and NOT redundant with /8 ('unsubscribes the Tauri listener on unmount'), which awaits BEFORE unmounting and so
still takes the else-branch. Hook restored and hash-proven (9f358639f0b30ee23ef5e9d4266743649c1e2a33, 3,469 bytes, porcelain empty).
One file, 45+/0-, nothing staged. The case asserts LATENESS itself (unlisten called 0 times immediately after a synchronous unmount)
before asserting 1 after the flush, so it cannot pass by the ordinary cleanup doing the work - that is the property that makes both
copies non-vacuous.
WHY THIS ONE MATTERS MORE THAN A THIRD GREEN TEST: the shape is IDENTICAL (cancelled declared, async register, then/catch, cleanup
setting cancelled then calling the handle), and its live consumer is SettingsPage.tsx - while desktopCloseCompliance.test.ts:26 only
asserts the hook's SOURCE MENTIONS useUnsavedChangesGuard. A compliance test that greps source text for a hook name is the exact kind
of green that proves nothing, and this file was the only possible home for a real pin.
LANE RE-BRIEFED, NOT SPAWNED: f2b14582 -> ExpoScreen.tsx:188-214, its own read verdict adopted ('near-verbatim third copy, transfers
1:1'). Constrained on purpose: ONE seam only - no clearInterval / EXPO_POLL_MS / visibilitychange assertions, because mixing a
timer seam into a microtask-timing pin is how a real pin becomes a flaky one, and that file's timer handling is not fake-timer-free
today. Header must state what is NOT covered. schedule-11 armed.

# THIRD KILL PROOF LANDED (95c22710b) - and it earned a process rule this checkout needs
ExpoScreen/10, ui/src/__tests__/ExpoScreen.test.tsx:393-428, file 337 -> 429 ln, 18 -> 19 cases. Baseline 19 green; seeded mutant
(ExpoScreen.tsx:195-196 -> unconditional unlisten = fn) -> exactly ONE failure, /10 ALONE (1 failed / 18 passed); restore hash-proven
(dfced6630abb112623e7401d8491fe547061b45b, 25,240 bytes, porcelain empty before and after), eslint 0. Reached through the screen's REAL
mount path with no isTauri-style gate, so it is a pin and not theatre - and the idiom needed one real adaptation: this file's own
renderExpo() helper AWAITS, crossing the microtask boundary, so the case mounts through renderWithFluentSync and unmounts with no await
between. It also RETRACTED its own first draft's reasoning mid-run: it had claimed jsdom's listen rejects so the .then never runs -
false, test-setup.ts:69 globally mocks @tauri-apps/api/event as resolving. The .then DOES run today, into a shared UNCOUNTABLE no-op;
the per-file seam exists to make the release OBSERVABLE, not to make it resolve.
THE RULE, earned by an accident: KILL-PROOF MUTATION AND WHOLE-TREE VERIFICATION MUST NOT OVERLAP IN A SHARED CHECKOUT. git restore was
blocked by another agent's index.lock (exit 128), so the MUTANT STAYED LIVE ON DISK FOR ~60 SECONDS while the worker waited out
contention it correctly refused to break. In that window another lane's tsc reported ExpoScreen.tsx(190,9) TS6133 'cancelled' declared
but never read - which 00601594 had already logged as an unexplained transient earlier. Both halves of that mystery are now explained:
two lanes each saw an artifact of the other's in-flight work, and what looked like flakiness was a seeded defect with a blocked restore.
The worker recorded it on itself: its FIRST after-restore tail showed 1 failed because of that window; the reported numbers are the
post-restore re-runs.
THEREFORE this round's idle decision: ExpoScreen's interval + visibilitychange seams ARE worth their own lane (case /9 only asserts that
more polls happened, never that the interval was cleared or that a hidden webview skips the IPC; catching those needs fake timers plus a
live-Set wrapper - a DIFFERENT idiom, so a real lane, not a copy). NOT dispatched while 2bab4aa2 runs tsc and the whole-tree suite; the
slot is held idle on purpose because filling it would poison the very gate I am waiting for.
BRANCH LEDGER re-verified: 95c22710b is on 0.0.39; its two earlier pins (3cae1231f, 8c6e20ab8) are ANCESTORS of it and late/2 is present
at HEAD:useKdsRealtime.test.ts (git merge-base --is-ancestor -> YES). Nothing was lost in the branch move, nothing switched by us,
nothing pushed.

# WAVE GATE RUN AND IT IS RED - first red gate of the session, and every failure is attributable to MY OWN LANES
ops 2bab4aa2 ran the acceptance legs on HEAD 8391a5fd8 (branch 0.0.39; HEAD and branch UNMOVED across the run; scope-checked clean at
both ends, the 13 paths that appeared mid-run are all .agents/archived/done-todo-*.md, read by none of the five legs).
GREEN, with output not adjectives: tsc --noEmit exit 0, zero error lines · scripts/lint-i18n.sh exit 0 "no issues detected" ·
verify-ci-docs-drift exit 0 "0 drift item(s)" (2 workflows, 13 jobs, 70 gates = 53 required / 1 advisory / 16 retired) ·
verify-agents-mirrors exit 0 "all 2 mirrors agree" (ground truth version 0.0.39, 7 pre-commit sections, triggers of dev-ci.yml:
pull_request, push, workflow_dispatch) · verify-ipc-parity exit 0 "IPC parity: OK" · generate-records-index --check exit 0, so the
deferred refresh WOULD pass and still needs no one today.
RED: npm run test -> Test Files 2 failed | 573 passed (575); Tests 3 failed | 9757 passed | 25 skipped (9785); 71.63s wall. THE
CASE TOTAL IS NOW MEASURED, for the record: 9,785 in 575 files at this HEAD - the number AGENTS.md deliberately refuses to quote
because it exists only in a run. Here is a run.
NO BEHAVIOURAL TEST FAILED. Every pin from this session - the 12 boot-gate cases, the three late-settle pins, the 10 feature-gate
pins - passed. All 3 reds are COMPLIANCE GATES tripped by today's own commits, and that is precisely what those gates are for:
- errorPolicyCompliance (ERR-10, raw err.message outside the whitelist) <- 5416d8214 added
  `detail: err instanceof Error ? err.message : String(err)` at WorkspaceContext.tsx:434. My coder surfaced the backend reason (good
  instinct) through an unmapped string (the gate's exact target). Fix lane 59c10ad6.
- mockSurfaceStatic x2 <- 5fba190da created appShellBootGate.test.tsx whose vi.mock('@/api/staff') defines listStaff, getStaff,
  createStaff, updateStaff, deleteStaff - NOT ONE of which exists in ui/src/api/staff.ts (live: listStaffScoped, createStaffScoped,
  updateStaffScoped, getProfileScoped, deleteRoleScoped). THIS IS THE MORE IMPORTANT RED, and it is not bookkeeping: the scanner is
  telling me a 410-line, 12-case test is mocking a surface the code under test cannot call, so some of those cases may be green for a
  reason nobody intended. Fix lane 7289cab1 must (a) find what the boot path really reaches, (b) re-run, (c) PROVE the pins still kill
  by re-seeding the fabricated-flag bug - the mutation proof this file never had, because c91680b7 wrote tests without one. If no case
  dies, it reports that, and the 12 cases get downgraded in my ledger rather than quietly kept.
MY OWN BRIEF BUG: I wrote `python scripts/verify-ipc-parity.py .` in the leg list; the script takes no positional arg, so the leg read
exit 2 as briefed and exit 0 once the dot was removed. Cosmetic, but it is the kind of thing that turns a green gate into a mysterious
red one, and it is recorded so nobody re-derives it.
METRICS UPDATE: rework-after-red-gate = 2 fix dispatches (first of the session; 0 through the previous 131 commits of my line's work).
Breaker NOT tripped (needs 3 consecutive on one area). Fence renegotiations today: 0 requested by workers, 1 by me (moving the AGENTS.md
sec.4 correction behind e1d8ebe2 to avoid two writers in one mirror). Slots idled with reasons: 3 (researcher + tester after the pins;
the ExpoScreen timer lane, because running it now would poison the gate under test).
POOL NOW: 2 in flight (59c10ad6, 7289cab1) of 8, all other lanes settled. schedule-13 deleted (settled), schedule-14 armed for the pair.
NEXT: when both land, re-run ONLY the two previously-red files plus the whole suite via 2bab4aa2 (reusable), then the morning report.

# GATE FIX 1 OF 2 LANDED CLEANLY (e183a7e7d) - the sanctioned normalizer existed all along
59c10ad6 took option (1) and did it right: the toast detail now goes through errorDetail() from ui/src/utils/app-error.ts, the ERR-06
normalizer literally documented as "suitable for the toast detail field", already used the same way by components/GlobalErrorReporter
.tsx:55, and named BY THE GATE ITSELF as the allowed path (errorPolicyCompliance.test.ts:116-117: "The helper functions in
utils/app-error.ts are the allowed normalizers"). So the lane that tripped the gate had the answer sitting next to it - my brief said
"find the helper", and finding it is the whole job.
One-line change + comment; the conditional spread (errorDetail returns string|null and Toast.detail is optional under
exactOptionalPropertyTypes) is the right shape, not a workaround. errorPolicyCompliance 1 failed -> 4 passed; the paired
WorkspaceContextSessionTokenFailure detail assertion at :187 DID NOT MOVE (toContain('clock rollback detected') passes both before and
after because errorDetail emits the redacted text after the Kind:/SubKind: codes) - and 44 related tests green across WorkspaceContext +
useInvalidSession + useSessionKeepalive. tsc + eslint exit 0. No whitelist entry, no regex touched, no test file edited, one file in
the commit, nothing staged.
TWO THINGS IT SAID THAT I AM KEEPING, because they are the kind a report usually smooths: (a) ERR-10 has a SECOND regex that never
flagged this line, so only one of the gate's two nets caught it - the other net is still untested against this shape; (b) for a TYPED
AppError the detail is now Kind + SubKind + a redactDiagnostic-scrubbed server line, strictly more useful to support, while an UNTYPED
Error still shows its redacted message - that is app-error.ts's documented contract and a deliberate repo position, not a new leak. If
anyone wants zero raw text even through the redacted channel, that is a change to app-error.ts and it would break the assertion that
survived today.
STILL OPEN: 7289cab1 (phantom @/api/staff mock + the missing kill proof on the 12 boot-gate cases). Until it reports, mockSurfaceStatic
stays red and the whole-suite leg cannot be re-taken. Pool: 1 in flight. Slot deliberately NOT filled - any new test that seeds a
mutant during this window is the ExpoScreen/TS6133 false-flaky incident repeated on purpose.

# GATE FIX 2 LANDED (257ff6122) - the red was real, and the answer was the opposite shape from what I guessed
7289cab1 verified at RUNTIME rather than by grep: it swapped the mock for an importOriginal wrapper logging every function it
exported, ran all 12 cases, and the touched set printed hasUsers AND NOTHING ELSE out of 23 real exports. AppShell.tsx:24 imports
exactly one name from @/api/staff (hasUsers, called :201 and :215). So the five phantom keys were answering calls nobody makes - the
defect was NOT fake coverage, it was dead weight that made the surface look audited while the one live call was already correct. Fix is
one key: vi.mock('@/api/staff', () => ({ hasUsers: () => mockHasUsers() })) + a comment saying why the surface is exactly that. No
name added to satisfy the scanner; mockSurfaceStatic went back to green (3 passed) WITHOUT editing its baseline, which is the outcome
I asked for by name.
KILL PROOF, which c91680b7 never had: three seeded bugs, all killed. A (has_users rejection writes false) -> 1 failed / 12, killed
exactly the owner-bootstrap case. B (licenceUsable = !licenseRes.ok || ... , the old throw-means-licensed) -> 2 failed. C (failed read
writes state='active') -> 2 failed. Five distinct cases died across three mutants; AppShell restored byte-identical
(a6d343532207b5c15f2a50ffc2fe4add15859aae, porcelain empty before commit, after restore, after commit); tsc + eslint exit 0.
IT ALSO DREW THE LINE I ASKED FOR AND WENT PAST IT: "7 cases none of my three mutants reached (3 happy paths, grace period,
inactive-badge text, fresh-setup wizard, bootstrap-offered) are UNPROVEN, NOT DISPROVEN - only A/B/C are kill-proved here." That is the
correct epistemic status for a test file and it is rarer than it should be. Full per-case mutation coverage would be 12 more mutants;
not funded today, recorded as the known limit of the claim.
SCAN AT SCHEDULE-14 (T+15m): I did NOT interrupt, because the first thing I checked was whether a mutant was LIVE on disk - a killed
lane holding a seeded mutation in AppShell.tsx is the ExpoScreen false-flaky incident with a body count. status --porcelain empty and
git hash-object == git rev-parse HEAD (a6d34353...) meant the tree was clean and the lane was simply writing up. It settled seconds
later. Verified-before-interrupting is the rule that should have been written at the top of this file.
## Final acceptance re-run dispatched (2bab4aa2, reused)
Quiet tree at both ends; targeted: the two previously-red files, then the six pin files, then the whole tree, then tsc, then the five
cheap doc/static gates - including verify-ipc-parity WITHOUT the trailing dot I wrongly briefed last time, and generate-records-index
--check read-only (docs/README.md defers the writing wire to a quiet tree). Off-limits and restated in the brief: check:all (E2E),
cargo --workspace, clippy, any git write. ExpoScreen's timer/visibility lane stays UNDISPATCHED until the gate is green - it seeds
mutants by design, and running it concurrently with a whole-suite leg is how you manufacture a red that belongs to nobody.

# WAVE GATE GREEN - 9 of 9 legs at HEAD 257ff6122 (branch 0.0.39), first green gate of this objective
Commands and output tails, not adjectives (ops 2bab4aa2, reused; verification only, no git writes, staged 0 at both ends):
- Quiet proven at BOTH ends: status --porcelain minus ' D' EMPTY at start and end, MOD/UNTRACKED/STAGED all 0, HEAD unmoved
  (257ff6122090408533a6eab6cac0230934beaaf2). Last round 13 .agents/archived paths appeared mid-run; zero such events this time.
- targeted reds: npx vitest run errorPolicyCompliance.test.ts mockSurfaceStatic.test.ts -> exit 0, Test Files 2 passed, Tests 7 passed.
- pins: the six files -> exit 0, 6 files, Tests 63 passed (ExpoScreen 19, appShellBootGate 12, WorkspaceContextSessionTokenFailure 4,
  AppShellFeatureGateRoute 10, useKdsRealtime, useUnsavedChangesGuard). Expected-stderr noise in the tail is the pins' own fixtures.
- WHOLE TREE: cd ui && npm run test -> exit 0, Test Files 575 passed (575), Tests 9760 passed | 25 skipped (9785), 73.93s.
- tsc --noEmit exit 0, no error lines · lint-i18n.sh (Git bash by full path) exit 0 "no issues detected" ·
  verify-ci-docs-drift exit 0 "0 drift item(s)" · verify-agents-mirrors exit 0 "all 2 mirrors agree" (version 0.0.39, 7 sections,
  triggers of dev-ci.yml: pull_request, push, workflow_dispatch) · verify-ipc-parity exit 0 "IPC parity: OK" (541 dev-mock handlers /
  17 of 23 files; 16 of 458 UI commands unanswerable, all allowlisted; 2 scoped orphans GATED: get_active_cart_scoped,
  list_active_carts_scoped) · generate-records-index --check exit 0, nothing written.
THE CROSS-CHECK THAT MAKES THIS A RESULT AND NOT A VIBE: total case count is IDENTICAL to the red run - 9785 before, 9785 now; the red
read 9757 passed / 3 failed / 25 skipped, the green reads 9760 / 0 failed / 25 skipped. EXACTLY the three formerly-failing cases
flipped, none added, none removed. Two of those three gates pass on a BASELINE COUNT (mockSurfaceStatic's KNOWN_BROKEN), so a lane
could have gone green by shrinking the baseline - the constant total is what rules that out, and it is why I demanded the totals rather
than an exit code.

# GAP THE REPORTING LINE TURNED INTO WORK - the dossier found a cheaper home than I assumed
The green-gate report said it plainly: 5416d8214 exposes sessionError + retrySessionToken and NOTHING RENDERS THEM. f0122a47 mapped it
in one box and the answer beat what I would have picked:
- AppShell.tsx builds ONE element (bootBadges, :419-425) rendered at 12 post-login sites INCLUDING the !activeWorkspace picker branch at
  :556. A single insertion inside that element makes the failure durable EVERYWHERE; the picker needs no separate edit.
- Reuse, not invention: components/ErrorState.tsx already has role='alert', message/onRetry, a retryLabel DEFAULTING to the existing key
  error-state-retry, global theme CSS and its own a11y test. The copy key workspace-session-token-error (shared.ftl:351 /
  shared.id.ftl:400) already exists in BOTH twins. ZERO new fluent keys, which makes pre-commit step 2 (bundle parity, 8 surfaces) and
  step 7 (ftl orphans) pass VACUOUSLY rather than needing a co-committed pair plus a referencing component.
- It caught a drift I would have walked into: workspace-home-retry-btn is en 'Retry' but id 'Muat Ulang' (Reload), a mismatched pair.
  And the memo deps at :734-735 ALREADY list both fields, so a change reaches 140 call sites across 119 files without touching the memo;
  workspaceContextValueStability.test.tsx never enumerates fields, so a rendered consumer does not disturb it.
- The trap it named: test-setup.ts:145-184 globally stubs useWorkspace with a default LACKING sessionError and ignores
  renderWithWorkspace values, so undefined must mean absent - otherwise this change breaks 119 files that have nothing to do with it.
DISPATCHED 2c328022 (coder). FENCE RENEGOTIATED BY ME to 3 files, recorded as the protocol requires: AppShell.tsx +
appShellBootGate.test.tsx (APPEND cases, so no new-file add chain) + WorkspaceContext.tsx COMMENT-ONLY at :81 and :421-423, whose
comment claims the picker renders the error - aspirational when written, and still wrong in detail after this change, which puts it in
the shell. Acceptance includes the undefined case and a KILL PROOF on the render condition, restore byte-identical by hash.
OUT and why: TabletAppShell.tsx has NO bootBadges slot (MemoBanner :148,160,171,182; WorkspaceHome :150), so tablet parity is its own
box, not a drive-by; any .ftl; and all of ui/src/features/kds because a672c078 is seeding mutants in ExpoScreen.tsx at this second.
NOT this slice: ErrorState renders an h3 card - a compact strip instead of a card is a design pass, and doing BOTH WorkspaceHome and the
shell is 3 files plus the comment fix.

# STANDING OBJECTIVE RESUMES (goal-96488364, round 1/256) - the ROOT TODO PROGRAM, measured before anything was planned
Objective, verbatim: "your job is to 'review-audit-implement' non-completed todo on the root. do it carefully one by one. do not stop
until all is implemented and tested. manage subagents efficiently."
CENSUS AT HEAD 257ff6122 (command: for f in todo-*.md; count '^[[:space:]]*- [ ]' vs '[x]'), 17 files, ~151 open boxes:
font-system 5/8 · kds 0/0 (2 lines, SUPERSEDED per AGENTS.md sec.4 - an absence of boxes is not completion) ·
**open-debt-program 24/0 (306 ln, NEW since my last look: 12)** · payment 36/11 · cloud-sync-1 5/2 · devmock-3 4/10 · kds-1 8/1 ·
kds-2 8/2 · kds-merged 18/6 · kasirmu-app-3 4/44 · pos-screen-2 3/15 · pos-screen-3 21/2 · settings-2 2/8 · settings-3 11/0 ·
tools-agents-3 1/5 · tools 1/13.
todo-open-debt-program.md is another session's plan, authored AT the HEAD my own commits produced (audit stamp says
"authoring HEAD 257ff6122 on branch 0.0.39"), and it is the best-written plan in this repo's root: four phases with their own fences,
commit prefixes, and acceptance commands, an explicit "[carried]" label on every figure it did not re-measure, and a "Claims that have
rotted - do not quote these" section. Its Phase 1 is the release-profile red (cargo test -p oz-bridge --release does not pass and NO
runner builds these crates in release: grep -c -- --release scripts/check.sh -> 0; dev-ci.yml:244 is nextest without --release), whose
acceptance is "0 failed PLUS A RUNNER THAT CAN SEE THIS FAILURE SET" - i.e. the same conclusion my parked item 2 reached from the other
side, planned by someone else while I was gating. Its Phase 2 is tablet<->desktop wire parity (what I called S5, "a wave not a slice"),
Phase 3 is gating on the permission vocabulary (3b needs a product ruling - matches my parked item), Phase 4 says the payment remainder
is "smaller than the master doc suggests, and mostly blocked".
IT ALSO SETTLES PARKED ITEM 7 BY ACT: its acceptance line states "renames happen IN PLACE AT THE REPO ROOT - never into
.agents/archived/", and AGENTS.md sec.4 says the same thing while 37 done-todo-* files sit untracked in .agents/archived/ with their
root copies reading ' D'. So the convention is not in dispute; there is an uncommitted violation of it in the tree. I am not the owner
of that move and will not undo another session's in-flight rename.
LANES NOW (5 of 8): a672c078 ExpoScreen timer/visibility pins · 2c328022 session-token banner in AppShell · 2ff05f5c reproduce
cargo test -p oz-bridge --release (debug baseline first, classify every failure into fixture-dishonest / genuine profile difference /
environment, and explicitly told NOT to reconcile to the carried 1228/76 figures or to count a both-profile pass as fixed) ·
8fe9ce18 convert Phase 1 into my executable backlog (boxes -> CODE/TEST/RUNNER-CI/DOC, verified file paths, acceptance command quoted
from the doc not invented, blocked-vs-independent of the reproduction) · 4315ea6b audit Phases 2 and 3 against the code with a three-word
verdict each (REAL/STALE/BLOCKED), including re-measuring the ten missing tablet commands and asking whether either Phase 3 contradiction
is fixable WITHOUT the ruling.
REUSED 0bdb935b (the thinker whose deploy-gate dossier drove parked item 4) on the four plans the program doc EXCLUDES - font-system 5,
kds-merged 18, pos-screen-3 21, settings-3 11 = 55 boxes - with the one question that matters: are those boxes REAL WORK or STALE
BOOKKEEPING, sample-verify >=3 per plan, because this repo has already given me a 101-box spec that was code-complete and a 25-file sweep
whose spec claimed 0% on 23 of them. It also owes me the wave split for parallel coders, the RUN-NOT-WRITE group (a plan whose acceptance
is just executing a command is progress with zero code), and any cross-plan contradiction over the same file.
A reuse NOTE worth keeping: my first send_message to 0bdb935b failed with 'subagent unavailable' because I typed an 8-char prefix I had
seen earlier as if it were the full durable id. list_agents returns full ids - re-read them rather than reconstructing them.


ONE CAVEAT THE WORKER RAISED AGAINST ITSELF, KEPT BECAUSE IT IS THE HONEST SHAPE OF THE EVIDENCE: the 1.36 MB vitest stream contained 3
lines matching the literal string FAIL, and the worker DELETED the tee log before printing them, so they cannot be pasted. The
positive evidence they are content: exit 0, the rollup says 575 passed with no "Failed Tests N" banner (vitest prints that banner and
FAIL <file> lines and exits non-zero on any real failure), and uppercase FAIL occurs as echoed text in sources under test (PO-FAIL
fixture value, ScannerError.codes.HARDWARE_FAILURE, and the mutation-control headers of the three pin files). Verdict: not a
contradiction, but it is a gap in the evidence I would not claim closed. Process fix for every future suite leg: keep the log, print
the FAIL-matching lines, delete last.
METRICS FINAL FOR THE OBJECTIVE: 2 waves needed a gate-fix round (rework 2, both attributable to my own lanes, both fixed inside one
box each) · breaker never tripped · fence change-requests from workers: 0 · my own recorded errors forwarded into briefs: 4 (the "15
sites" from a stale comment; the desktop-outage framing; the two non-existent ui/src/frontend/... paths; verify-ipc-parity's trailing
dot) · every one of them caught by a worker, none by me · slots idled with reasons: 4.

# ExpoScreen timers pinned (828247454) - three mutants, zero cross-talk, and a finding worth more than the pin
a672c078 added /11 and /12 to ui/src/__tests__/ExpoScreen.test.tsx (21 cases now), each killing EXACTLY one named case: M1 drop
clearInterval(:214) -> /11 alone; M2 drop removeEventListener(:215) -> /11 alone; M3 drop the !document.hidden gate(:203) -> /12 alone.
Neither /10 nor any of the original 19 weakens under any mutant. Restore hash-proven to dfced6630... after EVERY mutant, git restore
never used, mutation windows ~3s each - the discipline from the false-flaky incident, applied the first time it was needed.
THE FINDING: vitest fake timers return an OBJECT from setInterval whose valueOf() is the numeric id while clearInterval receives the raw
object, so created and cleared ids never match unless BOTH sides are Number()-normalized. Its first draft PASSED THE DEATH CHECK
VACUOUSLY and only found out by failing elsewhere. That is the exact shape this whole session has been hunting: an assertion that cannot
fail because the two sides it compares are different kinds of thing. Recorded in the file header, not just in its report. Also handled:
window === globalThis in jsdom means the footer's 30s clock lands in the same recording - filtered by ms === EXPO_POLL_MS and asserted
to select exactly 1. tsc reads one project-wide error in AppShell.tsx, which is 2c328022's in-flight edit, not a regression.
DISPATCHED ON THE FREED SLOT (a672c078, reused): the TABLET twin of the feature-gate pin. TabletAppShell.tsx has its own nav-only gate
(~:196) and all I have ever done is report it as untested; the desktop now has 10 pins, so the asymmetry is worth closing. Rules stated
up front because they are the ones that matter: pin CURRENT behaviour, name what is NOT covered in the header, never let a mock decide
the outcome (a test whose mock enforces the gate is theatre), and prove non-vacuity by patching the missing gate IN and showing a case
dies, restored byte-identical by hash, with the index.lock rule repeated verbatim.
STILL QUEUED AND WHY: npm run check:all cannot run while a coder is editing AppShell.tsx (it is a RUN-NOT-WRITE leg that could make two
plans renameable, so a false red from an in-flight mutation would cost more than the delay), and the -p oz-core --release twin waits for
2ff05f5c because two cargo invocations in one workspace serialize on the build-directory lock and would make each other look hung.

# ROUND 2 - the census moved twice under me, and the 55-box audit came back saying MOST OF IT IS BOOKKEEPING
Re-measured 23:28 at HEAD 828247454 (0.0.39). Dirty non-deletion is SIX paths and only four are mine: 2c328022 has AppShell.tsx (+21/-6)
and appShellBootGate.test.tsx in flight, while crates/oz-core/src/migrations_tests.rs and platform/core/src/database/migrations.rs belong
to ANOTHER SESSION - so the tree is not quiet and no run-not-write leg may be taken yet, including check:all, the leg that would make two
plans renameable.
NEW PLAN APPEARED: todo-operational-integrity.md - 223 ln, 19 open boxes, untracked, stamped "authoring HEAD 257ff6122". Five phases:
make the gates actually run · stop the one that can DEPLOY TO PRODUCTION BY ACCIDENT · repair a git-dir defect that silently discards
fetched refs · **BRING MAIN LEVEL WITH THE WORKING BRANCH** · correct the documents describing all of it. Two consequences: (1) my parked
item 1 (my commits on 0.0.39 not main) is now ANOTHER SESSION'S PLANNED PHASE - I still will not run a branch operation without the
user's order, but they must know it is being worked elsewhere, because "where do my commits live" may change mid-report; (2) its deploy
phase overlaps what I ALREADY LANDED as 040435d11 (northflank-deploy accounts for release-readiness), so it is triaged for OVERLAP before
any dispatch - two writers on dev-ci.yml is the collision I have dodged all session. Census: 151 -> ~170 open boxes across 18 root plans;
every earlier count is stale, including the one I sent 20 minutes ago. Counts here carry a HEAD and a timestamp or they are fiction.
THE 57-BOX AUDIT (0bdb935b - my 55 was wrong: kds-merged 19, pos-3 22): ALL FOUR excluded plans are 40-80% STALE BOOKKEEPING.
- font-system: ZERO implementable boxes - 0 fontsource deps, themes/fonts.css absent, tokens.css:146-149 matches the plan byte-for-byte.
  AND ITS ACCEPTANCE COMMAND IS FALSE: it names src/__tests__/fontTokenCompliance.test.ts, a file that does not exist and which the plan's
  own Phase 1 forbids creating; the real command is themeTokenCompliance.test.ts. A plan whose acceptance cannot execute is not
  renameable, and nobody noticed because nobody ran it.
- kds-merged: 13 of 19 boxes describe LANDED work (useKdsShortcuts 6c2bdf1bf under a DIFFERENT name than the plan's target,
  useKdsRealtime 9fe87671b, useKdsTabIndicator, useKdsFilterNav, KdsZoneChips b63b48469); its gate boxes are MET (KdsScreen.tsx 729 lines
  against a plan that expected 1,000); its region table is stale by ~250 lines, so any cut re-derives first.
- pos-screen-3: "target directory still absent" is FALSE - ui/src/features/sales/payment/ holds 9 landed files imported at
  PaymentModal.tsx:28-36, so CashTenderPanel and QrisTenderPanel are DONE. Baseline stale twice (plan 2,321, measured 1,999) and loyalty's
  anchor :2225 is PAST EOF. REAL residue: CardTenderPanel, LoyaltyTenderPanel, usePaymentStateMachine, useSplitTenders.
- settings-3: BackupSection.tsx EXISTS (93 ln) and the screen the plan calls "still a single 1,016-line component" is 864 and already
  split into sections/ (8) + hooks/ - the plan never mentions the restructure it exists to demand. REAL: AuditRetentionSection,
  FactoryResetConfirmationModal - and factory reset exists at NO layer (0 tree-wide).
THE LANE I OPENED NEXT (0bdb935b reused): the unknown it named itself - what does screenExtraction.test.ts REQUIRE of a new component
file, and is the tree consistent with it. Its tell: git grep 'payment/' in that gate = 0 hits while payment/ holds 9 landed files, so
either registration is not required (and the kds plan's "registered in additionalTsx" column misleads everyone) or gate and tree disagree.
That decides whether the ratchet is a SHARED HOT FILE three plans claim - then I serialize it and give the other lanes a different fence -
or a self-updating glob nobody edits. It also owes the DataManagementScreen naming rule: two files share that name at 864 and 32 lines,
and a coder can "reduce the screen" by editing the wrapper.
FIVE NEW PARKED QUESTIONS from that audit: font honesty (bundle Inter/JetBrains Mono woff2 and reflow 84 CSS files, or delete the two face
names and admit it renders system-ui); whether factory reset is a 0.0.39 feature or a deleted box; the KDS header title -> Tooltip move
that LOWERS an a11y ratchet 80->79; whether the three superseded KDS plans get closed so the census stops double-counting; and when
todo-payment.md's parked span :1840-2060 is released, which pos :119 depends on.

# PHASES 2 AND 3 AUDITED - my own brief carried a FALSE PREMISE again, and the answer reframes the tablet wave
4315ea6b measured at HEAD 257ff6122 -> 828247454 (it reported the drift itself). PHASE 2 = REAL but MIS-SCOPED; PHASE 3 = 3a REAL,
3b BLOCKED.
MY BRIEF WAS WRONG A FIFTH TIME, and it is worth recording because a worker caught it rather than me: I asked it to "NAME THE TEN it
says are missing". There is no ten. The doc names no missing list anywhere in Phase 2 (:128-162), and the only "ten" nearby is
todo-tools.md:512's ROLE_HIERARCHY keys, a Phase 3 object. The real one-sided counts: desktop 453 registered, tablet 322, 297 in both,
union 478 => 156 DESKTOP-ONLY + 25 TABLET-ONLY. It named all 25 with lines anyway (brand colour/logo/store-name :468-470,
list_categories :503, cart-deduction/active-carts :548-551, list_sales/get_sale/three exports :568-572, ten settings::* :574-583,
open_product_images :593, read_scale_weight :638, list_warehouse_products_scoped :713) - and corrected my "98 tablet command modules"
to 49 production + 49 *_tests.rs.
THE SHAPE IS WORSE AND BETTER THAN 'TABLET IS MISSING COMMANDS'. 455 distinct command names are invoked from ui/src/api; 155 are not
registered in the tablet shell; 138 of those ARE desktop-registered. So the UI can call commands a tablet build cannot answer - except
every one is exempted: scripts/ipc-parity-allowlist.json holds 157 tablet entries, ZERO of which carry a reason, one is stale
(rotate_encryption_key), and the gate exits 0. And the allowlist's OWN _comment rules many of them desktop-only BY PRODUCT CHOICE - memo
authoring x5, legal-entity, quota remediation x2, ticket-prefix pair, KDS-routing pair, the EDC surface, the data/backup set:
"registering the pair on tablet would invent a kitchen-config management surface the tablet shell does not have." THEREFORE "parity by
adding registrations" is not closing a defect, it is OVERTURNING STANDING RULINGS written in prose nobody enforces, and for ~10 of the
155 names that needs a human re-ruling before any coder touches it. This supersedes my own parked framing of S5 as merely "a wave".
THE RATCHET IS KNOWN-BROKEN, which is the second half of why I will not run that wave blind: docs/records/JOURNAL.md:15 records that
apps/tablet-client/src/commands/registration_gate_tests.rs:71 "certifies a surface of 322 against a floor of 318 and cannot see the
difference" (+24 slack at :75). A tablet wave can therefore land unobserved. Adding registrations also drags REGISTERED_TOTAL=318 and
DEBT_CEILING=125 in registration_gate_debt.generated.rs, the allowlist's stale-entry rule (every registration must be DELETED from the
list in the same commit), and SIX doc mirrors quoting 453/322/297/478 (AGENTS.md:47, .agents/AGENTS.md:46, README Status + its 09-14
stamp, docs/guides/api-reference.md:21, docs/guides/EXTENDING.md:19, apps/desktop-client/README.md), re-derivable by
.agents/skills/docs-auditor/scripts/check-api-surface.py.
3a IS FIXABLE NOW AND IS TINY: delete the 12-line duplicate ROLE_HIERARCHY at WorkspaceHome.tsx:97-108 and import the canonical one from
utils/role.ts:37-48; identical tables => zero behaviour change; four call sites at :363/:372/:378/:414 untouched. 3a.2 is NOT ui-only: the
session shape exposes role_name/role_id (ui/src/api/staff.ts:23-27) while permission keys sit on the role DTO marked display-only, so it
needs an effective-grant wire change plus a decision on each of 17 access: keys in features/workspaces/tools.tsx. DISPATCHED bc482266 on
3a.1 with the equivalence demanded as EVIDENCE not assertion: diff the ten pairs yourself first, and if any pair differs return a verdict
of 'tables differ' instead of deleting - because then it is a behaviour change wearing a cleanup costume.
TWO DOC ERRITS IT CAUGHT, both in the plan rather than the code: the claim that utils/role is "consumed by RoleBadge.tsx:9 /
RoleIcon.tsx:6" is false (git grep shows exactly ONE consumer, SettingsPage.tsx:10, and those two files live in components/ not
frontend/), and gate_permission is at subscription.rs:242 not :241. And a real adjacent defect, unfunded: WorkspaceHome.tsx:561 accepts
'1'..'9' while the hint renders uncapped at :860 (shared.ftl:343 'Press { $key } to open').
DISPATCHED 6fc68e11 on todo-operational-integrity.md (the 19-box plan from round 2) with the OVERLAP check first - it may be planning
Phase 2 territory I already changed in 040435d11, and two writers on dev-ci.yml is the collision I have dodged all session.
POOL 8 OF 8 (2c328022, a672c078, 2ff05f5c, 8fe9ce18, bc9bf383, 0bdb935b, bc482266, 6fc68e11). Nothing else dispatches until a settle.

# THE GAP CLOSED (9fd8f300c) + the tablet twin (bb484066b) + the ratchet question ANSWERED - and one lane PARKED because the answer said so
(1) 2c328022 landed the durable session-token banner: 3 files, +21/-6 AppShell, +106/-1 test (12 -> 15 cases), WorkspaceContext comment-only.
Inserted INSIDE the single bootBadges element so it reaches all 12 post-login surfaces including the picker, reusing ErrorState with the
existing keys - zero new Fluent keys proven by grep over the commit. TWO mutants, each killing named cases: drop the render condition ->
'null -> no banner' and 'ABSENT -> no banner and no crash' die (13 pass); delete the onRetry spread -> the click case dies (14 pass).
Restore hash fc4fdad9... == HEAD. tsc/eslint 0, bundle-parity 0 missing, 35 stability/ErrorState/WorkspaceContext tests green.
ITS DEVIATION IS THE GOOD KIND: onRetry={retrySessionToken} fails tsc under exactOptionalPropertyTypes (TS2375), so it passed the prop by
CONDITIONAL SPREAD instead of editing ErrorState.tsx to make the type fit - identical runtime semantics, one fewer file in the diff.
IT ALSO SELF-REPORTED AN ACCIDENT I would not otherwise have seen: mid-task it truncated the test file with a write() built from a
default-limited read (read truncates at 200 lines), immediately restored from HEAD (verified, 416 lines) and re-applied by anchored edit.
The committed diff is append-only apart from one import line, which is what it claims and what +106/-1 shows. That is the read-limit trap
AGENTS.md warns about, caught by the worker rather than by me - and it is the reason my briefs keep saying 'read in <=500-line chunks'.
(2) a672c078 landed bb484066b: 9 tablet cases, kill proof patching the missing gate IN at TabletAppShell.tsx:196 -> 3 named cases die,
6 pass; restore 1c809d699 == HEAD by targeted write-back, no git restore, no lock breakage; neighbours 35 green; tsc now 0 errors
project-wide, which also confirms AppShell's in-flight error belonged to 2c328022 and is gone. ANSWER TO MY QUESTION - the tablet is
LESS leaky from outside, EQUALLY leaky inside: :196 is the byte-identical pageDenied expression to desktop :473 (feature never read),
and it has NO location.hash/hashchange at all under shell/tablet/ (0 grep hits) so the desktop's direct-URL vector does not exist here;
but it has no isKdsKiosk twin, so 3 hardcoded fullscreen branches instead of 4, and case 9 shows role cannot fire there either - a cashier
sees the KDS screen on a page declared requiredRole:'manager'.
(3) THE RATCHET QUESTION, ANSWERED: REGISTRATION NOT REQUIRED, TREE CONSISTENT. screenExtraction.test.ts:70 is a HARDCODED SCREENS array
(no glob, no readdirSync) - 61 entries x 3 assertions + 4 extractor cases = 187, exit 0, zero WARN. payment/ appears nowhere in it, so the
9 landed payment files are correctly unregistered and the kds plan's 'registered in additionalTsx' column is true ONLY for kds (its
components reuse the listed kds/KdsScreen.css). LOAD-BEARING INFERENCE IT FLAGGED: the file's comment at :834-835 says dead classes 'log a
warning rather than hard-failing', but :842 uses expect.soft, which STILL FAILS in vitest - invisible today only because dead-class count
is 0. So an extraction that strands CSS rules goes RED, not yellow, which is why the kds lane must keep its registration.
CONSEQUENCES, taken in order: the WHOLE pos lane is free of the hot file (dispatched 4e0d2d64 on CardTenderPanel); kds W1 is DOCS-ONLY
(gate already met at 729 lines, 13 landed rows to disposition) so it never touches the ratchet; settings W1 holds it for exactly one
appended line; and SETTINGS W1-A IS PARKED, because the dossier found the direction conflict - settings-agents-3 wants to extract OUT of
the 864-line DataManagementScreen while an in-flight rebuild wants to MOVE that content into the 32-line 'This page is being rebuilt'
placeholder. Two lanes, one file, and I will not create a sections/ component until someone rules which direction wins.
(4) ALSO DISPATCHED: 33eb5e9a on the 1-line gate rename (two entries both named 'DataManagementScreen' at :384 and :728 - a red gate
cannot be attributed from its own output, and '<250 lines' is already satisfied by the placeholder); 2be56120 appending dated corrections
to all four stale plans (insertions-only diff demanded, verify-agents-mirrors must still exit 0); 6fc68e11 auditing todo-operational-integrity
with the 040435d11 overlap check FIRST; bc482266 on the 12-line duplicate ROLE_HIERARCHY deletion, with an order to STOP and report if the
two tables differ by even one pair.
POOL 8 OF 8: 2ff05f5c, 8fe9ce18, bc9bf383, bc482266, 6fc68e11, 2be56120, 4e0d2d64, 33eb5e9a. check:all stays queued - bc482266 is inside
WorkspaceHome.tsx, so a whole-tree lint/typecheck run right now would report someone else's half-edit as a red gate.

# ROUND 4 - scoreboard per file, a rule that de-duplicates 21 boxes, and Phase 1 turned into an ordered backlog
CENSUS at HEAD b03fc88c9 (23:36): 18 root plans, 170 open boxes. Per file: font 5 · kds 0 (SUPERSEDED) · open-debt 24 ·
operational-integrity 19 · payment-agents-4 0 · payment 36 · cloud-sync-1 5 (stamp INACCURATE) · devmock-3 4 · kds-1 8 (INACCURATE) ·
kds-2 8 (INACCURATE) · kds-merged 18 · kasirmu-app-3 4 · pos-screen-2 3 (SUPERSEDED) · pos-screen-3 21 · settings-2 2 (SUPERSEDED) ·
settings-3 11 · tools-agents-3 1 · tools 1.
THE RULE THAT SAVES REAL DISPATCHES: four files carry open boxes while their OWN stamp reads SUPERSEDED - kds-1 (8), kds-2 (8),
pos-screen-2 (3), settings-2 (2) = 21 boxes already claimed by a successor. Independent-work census is therefore 149, not 170, before
subtracting kds-merged's 13 landed rows. Parked question #4 (close the superseded files) is still owed for the FILES, but it no longer
BLOCKS the work, because I can refuse to dispatch against a box whose plan says SUPERSEDED or INACCURATE.
ANOTHER SESSION LANDED CODE WHILE I GATED: b03fc88c9 fix(migrations): re-apply drift statement by statement so a comment-only edit
cannot brick startup (crates/oz-core/src/migrations.rs, migrations_tests.rs, platform/core/src/database/migrations.rs). Same defect CLASS
I chased all morning in another layer: an operation that is safe until somebody edits a COMMENT, then destroys startup.
PHASE 1 BACKLOG (8fe9ce18), the useful part being that it separated what a RUN can close from what only a DECISION can close:
- Box 1 (classify the 76) and box 2 (locations.rs:231-236 - the Free->Premium shim sitting under a verify_signature()? at :227) are
  BLOCKED ON MY OWN RUNNING REPRO LEG. No point guessing at verdicts the compile will produce.
- Box 4 (sync_tests.rs:35-37, the one #[test] compiled out of release, which is the whole 1305->1304 gap) is FULLY INDEPENDENT - and it
  is deliberately NOT dispatched yet, because touching it needs cargo and 2ff05f5c holds the build directory. Sequencing, not capacity.
- Box 5 (--release runner) lands LAST, on the plan's own argument: a release leg added to check.sh/CI while 76 tests are red turns a
  shared-checkout gate red for EVERY other session. Sizes are now known and cheap: scripts/check.sh is a 3-line change (one step() call
  beside the nextest step at :106), check.ps1 the same and read by nothing, coverage.sh the WRONG home (llvm-cov only, gates.json rows
  retired), release.sh a flag on a shipping gate I cannot run, and dev-ci.yml 3 lines as a STEP but a full ripple chain as a NEW JOB
  (gates.json row, northflank-deploy.needs, ci-pipeline.md's six-step checklist, docs/releases/checklist.md hand-list, the router if: and
  its regression test, AGENTS.md's job enumeration). That asymmetry is exactly what my Option-B lane discovered from the other side.
- Box 6 is an OWNER RULING the plan itself says not to decide in a worker lane: the parked #[cfg(not(debug_assertions))] Expired arm at
  license.rs:670-683. It goes to the user, verbatim.
PAID-FOR LIST so I stop buying the same fact twice: license_verification.rs:391-394 + :398, main.go:1113, init.sql:1514,
license_verification.rs:625, audit_security_tests.rs:418, license_tests.rs:475-479, tablet lib.rs license grep = 0 matches, and
TabletAppShell.tsx:64-84 (setup-status only) were all re-read this pass. Only 1228/76/exit 101 and the 39/16/10 family counts stay
carried, and both are run-results - which is the leg in flight.


# WAVE-GATE AUDIT OF THE LAST SIX COMMITS: every lane committed EXACTLY its fence, zero violations
git show --name-only per SHA, audited against the briefs I wrote: 27cf4b5b6 -> todo-tools.md + ui/src/utils/role.ts (the 2 files I
granted) · de7605eca -> exactly the four root plan docs (insertion-only corrections) · dd9a7885c -> ui/src/__tests__/screenExtraction.test.ts
(ONE line: the placeholder entry renamed 'DataManagementScreen (placeholder)' at :728, with the real :383-384 entry confirmed
byte-identical and only one hunk in the diff; 187 tests still green, both describes now distinguishable in the reporter; eslint + tsc 0) ·
c8efd4b2a -> WorkspaceHome.tsx alone · bb484066b / 9fd8f300c -> single-path and the three-path set I fenced respectively.
Not one lane swept a file it did not own, in a checkout where six to eight writers were live at once and another session's
platform/core/src/database/migrations.rs has been dirty across three of my gates. That is the pathspec discipline working, not my
briefing being clever - and it is the evidence the journal has to carry, because 'verified' without a file list is an adjective.
STILL QUEUED, HOLDING: the run-not-write legs. PaymentModal.tsx + a new payment/CardTenderPanel.tsx are dirty (4e0d2d64 mid-extraction),
so npm run check:all would report someone's half-edit as a red gate; and 8bb7178f is inside cargo test -p oz-payment, so no second cargo
lane dispatches against the same exclusive build directory.
DISPATCHED: docs/operations/ci-pipeline.md repointing - MY rot, same origin as the mirror pointers (040435d11 shifted dev-ci.yml by +27
and this doc's :163 still cites :668 while its own :61 cites :695 for the same construct). Briefed to re-derive each anchor by reading
the workflow, to LEAVE CORRECT POINTERS ALONE (a silent 'fix' of a true citation is worse than a stale one), to never delete a sentence
whose construct has vanished but report it instead, and to run BOTH gate scripts before and after while staying out of the mirror pair a
concurrent lane owns.


DISPATCHED on the freed slot: 87b52a05-style research reuse - a researcher on the only two plans nobody has triaged (cloud-sync-1's 5
boxes, whose own stamp says INACCURATE, and devmock-3's 4), with the double-count question and the collision list included.

# THE RELEASE LEG ANSWERED (76 red, one cause) - and an audit turned MY OWN COMMIT into this session's newest rot
Repro (2ff05f5c; logs kept: %TEMP%/dsh-ozbridge-debug.log 1,345 ln, dsh-ozbridge-release.log 1,859 ln): debug 1308 passed / 0 failed /
exit 0 (229.7s). Release **1231 passed / 76 FAILED / exit 101** (257.9s; 198.47s is execution, so the release premium is ~60s of
codegen/link and it is NOT amortised in a shared checkout where a peer's platform/core edit forced recompiles anyway).
1231+76 = 1307 = 1308-1, the single #[cfg(debug_assertions)] test at sync_tests.rs:35-37. Per-module split reproduces the plan exactly:
subscription 21, auth 18, audit 11, pos 7, staff 6, workspaces 5, inventory 4, terminals 2, locations 2. The carried 1228/76 was right on
the failure count and +3 stale on the pass total, and the measurement is stated rather than reconciled.
CLASSIFICATION: (a) profile-dishonest fixtures **76** · (b) genuine profile difference **0** · (c) environment **0** - no DB/network/
hardware failure in 1,859 lines, every fixture temp or in-memory SQLite, and all 7 slow-test notices were passes. Sub-families:
a1 = 41 whose panic names the sentinel (byte 95, the underscore of BOOTSTRAP_FREE at offset 9); a2 = 11 audit cases asserting the
debug-only Free->Premium promotion, FOUR of which explicitly seed tier_key='premium' and STILL get Free - failing sentinel ->
load_verified_subscription -> None -> Entitlements::fail_closed discards the seeded tier, and apply_debug_upgrade is
cfg!(debug_assertions)-gated so it cannot rescue it; a3 = 21 whose FIXTURE COMMENTS ARE THE LIE (auth_tests.rs:684-686: "the signature
covers signed_payload only, never tier_key, so this keeps the row loaded" - true only while the debug bypass holds); a4 = 3, one
instructive: staff_login_on_free_records_only_because_a_debug_build_promotes_it already uses the both-profile idiom
(usize::from(cfg!(debug_assertions)) at :836) and its RELEASE ARM IS STILL WRONG - release wrote 1 audit row where it demanded 0, because
audit_security.rs:360-367 requires a CONFIRMED Free row (loaded==true), never the fail-closed guess. Product honest, expectation dishonest.
THE LIMIT THAT MUST SURVIVE THE FIX: **(b)=0 is ATTRIBUTION, NOT COVERAGE.** Only the public half of the key is embedded
(license_verification.rs:44), so no test in this crate can mint a verifying signature and no release-side arm downstream of
verify_signature is reachable from here - a genuine profile difference could be hiding behind the sentinel and this measurement
STRUCTURALLY cannot rule it out. Phase 1's own hypothesis about the six scope reds is answered anyway: all three verdict_scope_* and three
scoped_assignment_* fail on signature verification BEFORE the scope logic runs. And the product fact the reds establish, which a green
suite would stop reporting: 20260813_init.sql:1514 and its GENERATED PG twin seed BOOTSTRAP_FREE into EVERY FRESH INSTALL, so a
release-built unactivated install projects state unavailable, tier Free, every gate locked until activation rewrites the row.
SO THE STRATEGY WENT TO A THINKER (508e0f19), not a coder: 76 per-site assertion edits vs one fixture-root helper vs honest
documented-holes - with the non-negotiables pasted in: never make release accept the sentinel; auth_tests.rs:400-402's forged-signature
pin keeps FAILING in both profiles; no #[cfg] production change smuggled in with a test fix; and every leg costs ~4 minutes on an
EXCLUSIVE build directory, so a plan needing 76 runs is not executable.
ALSO LANDED: c8efd4b2a folded the duplicate ROLE_HIERARCHY (3a.1) - 13 lines out, 1 import in, equivalence PROVEN not asserted (10 keys,
0 differing pairs, 112 role-by-floor combinations replayed with 0 mismatches; role.test.ts 27 green; four WorkspaceHome suites 60 green;
tsc + eslint 0). It then reported the prose its own change made false (role.ts:31-35 still says the duplicate exists and "stays
untouched"), so a4f81794 is cleaning that up - leaving a comment false is how the next coder redoes the work.
MY COMMIT IS THE ROT: 6fc68e11 measured that 040435d11 inserted 27 lines into dev-ci.yml and BROKE the line pointers both mirrors cite
(dev-ci.yml:668 in AGENTS.md:41 and docs/operations/ci-pipeline.md:163, plus :662-664 and :666-667) and DELETED THE VERY STRING a mirror
sentence uses as evidence - grep -n 'deliberately NOT a dependency' .github/workflows/dev-ci.yml now exits 1, zero hits. Its words: "NEW
ROT, mine." So fc31c6b4 repairs the mirror pair in ONE commit (they are policed against each other), fixes the 18-vs-16 todo count, and
APPENDS a dated correction to the plan whose pointer table my change invalidated. It also corrected my attribution: the northflank-deploy
0.0.* arm is ORIGINAL to 23c963303 (2026-09-02) - I read the blame rather than trust the plan or myself - and Phase 2's #6 is satisfied by
my commit while #5 asks a YAML change I did not make.
BRANCH FACT, better than my earlier framing: rev-list --count main..0.0.39 = 14 and 0.0.39..main = **0** - main is FULLY CONTAINED, so
'bring main level' is a FAST-FORWARD, not a conflicted merge. All eight of this session's commits exist on 0.0.39 and nowhere else. Still
not mine to execute, and now a one-line decision for the user rather than the tangled thing I described an hour ago.

# PAYMENT IS AUDITED: 36 boxes = 9 IMPLEMENTED + 4 REAL + 1 RUN-ONLY + 22 BLOCKED - and Phase 4's own arithmetic is wrong
bc9bf383 measured all 36 open boxes of todo-payment.md at HEAD b03fc88c9 and the counts SUM. The 9 already-implemented ones are the
interesting half: :309 TerminalFeatureOverride (db/terminal_overrides.rs:22,37,63 + UI writer TerminalManagementScreen.tsx:395), :384 the
secure call path (crates/oz-bridge/src/qris_auto.rs:5-7 -> apps/cloud-server/src/payment_api.rs:99), :386 the Rust-vs-BFF decision
(shipped: oz-payment/drivers/qris.rs:435 post_json("/charge")), :599/:609/:613 the HAL registry + Arc ownership + real trait shapes
(traits/edc.rs:82-118 - all Money, no u64), :715/:716 the QRIS gate and the per-type flow panels.
THE FOUR THAT ARE REAL WORK: :459 the hardcoded "airpay shopee" acquirer at drivers/qris.rs:427, PINNED by tests/qris_integration.rs:519
(the test enshrines the hardcode); :713 the hardcoded tender list at PaymentModal.tsx:1501-1502 (the doc's :1845 anchor is ~400 lines
stale, file is 1,999); :315 visibleMethods derivation, 0 code hits; :665 terminal_id never persisted, so edc_refund/edc_void
(crates/oz-bridge/src/edc.rs:148,170) re-resolve DEFAULT_TERMINAL_ID - a void landing on the wrong terminal is a real money-path defect.
PHASE 4'S CLAIM IS DIRECTIONALLY RIGHT AND NUMERICALLY WRONG: "mostly blocked" holds (22/36 = 61%), but the remainder is NOT the four
boxes R4-R7 it names - the master doc has 4 code-workable boxes and NONE OF THEM IS R4-R7, while R5's own cluster (registry.rs:57-67
build_from_config still Unsupported, resilience.rs 0 tracked files, error.rs with no classify(), ErrorClass 0 source hits) is un-boxed
there. Its anchor correction, though, is TRUE and the MASTER doc is the wrong one: crates/oz-payment/src/drivers/ holds
mock/paddle/qris/square/stripe with NO edc/ - contradicting todo-payment.md:595 "exists on disk" - the real stubs are
crates/oz-hal/src/drivers/edc/ at 112/132/46 lines.
DISPATCHED W1 (the only live money-path defect, 2 files, disjoint from every UI lane): remove the hardcoded default so the driver OMITS
the acquirer per the existing in-doc ruling, and re-pin the test to assert absence PLUS an explicitly-configured-acquirer-still-flows case
(the second assertion is what stops the fix becoming a removal of capability). With three stop-and-report conditions, because I am not
having a worker make a merchant-facing decision: (a) if the hardcode is load-bearing for a configured path, return PRODUCT QUESTION; (b) if
the string is a label not a wire field, say so and I re-fence; (c) list every other hardcoded vendor string, fix only the wire path.
QUEUED AND DELIBERATELY NOT DISPATCHED: W2 (:713 + :315, PaymentModal.tsx + useLocalPaymentRails.ts) - 4e0d2d64 is INSIDE
PaymentModal.tsx right now; W3 (:665, edc.rs + commands/edc.rs + api/edc.ts) - collides with W2 at PaymentModal.tsx:755-775; W4 (:718) is
RUN-ONLY and would report another lane's half-edit. And the 22 blocked boxes all trace to TWO upstream rulings - :884 (feature_key vs an
own table, which unblocks :301/:338/:380/:652/:311/:381/:382/:877/:879) and :887 (whether credit is orthogonal to tender when it is
ALREADY a tab at PaymentModal.tsx:40,1501,1983) - so 22 of this plan's boxes are waiting on the user, not on me. No float anywhere in the
plan (checked: :613-616 demands Money; qris.rs:321 parses to i64; amount_minor INTEGER), and no box references Paddle's stub.



























# FOUR PLANS CORRECTED WITHOUT REWRITING HISTORY (de7605eca) - and the one deletion in the diff is a lesson about \'0 deletions\'
2be56120 appended a dated ## Correction block to each of the four stale plans (todo-font-system.md:107, todo-refactor-kds-agents-merged.md:229,
todo-refactor-pos-screen-agents-3.md:170, todo-refactor-settings-agents-3.md:183), with every fact re-measured before being written down.
numstat: 22|1, 22|0, 16|0, 17|0. I demanded an insertions-only diff and got 1 deletion - and the worker EXPLAINED rather than fudged it:
todo-font-system.md\s HEAD blob had no trailing newline, so the \'-\' and \'+\' lines are byte-identical text and the only change is the LF the
append had to introduce. My \'expect 0 deletions\' was unreachable for that file unless it either glued its block onto the last line or edited
it - the same class as the sales.ftl boundary trap in AGENTS.md, arriving from the opposite direction. An impossible acceptance criterion in
a brief is a defect in the BRIEF, and it is only visible if the worker reports the number instead of engineering around it.
IT ALSO CORRECTED TWO FIGURES FROM MY OWN BRIEF against the tree: sections/ holds 7 section components + DiagnosticsSection.css, not
\'8 components\', and the hook is useSettingsHashSection.ts, not useSettingsHash. Fourth such catch in one session (after the 15-vs-27 call
count, the desktop-outage framing, the phantom test file, and the trailing dot on verify-ipc-parity). The pattern is settled: my briefs
carry inherited numbers, and a worker reading the file beats me reading my own notes every time.
HEAD-DRIFT HANDLED HONESTLY: I prescribed a header citing HEAD 828247454 while the tree was already at bb484066b; it used the prescribed
title verbatim AND added one in-body line stating the figures hold at the newer SHA, because the two intervening commits touched only
AppShell/WorkspaceContext and their tests - none of which it had measured. That is the right resolution of \'follow the letter, flag the
drift\', and it is also why I now put HEAD into the correction header at all.
DIRECTION QUESTION DELIBERATELY NOT RULED by the worker, per instruction: settings extract-out vs move-into stays an owner decision,
recorded in the plan in the same class as the font :62 ruling.
RUN-NOT-WRITE LEG NOW OUT (2d6f37ac): the six acceptance commands no lane had ever executed - the corrected font command
(themeTokenCompliance.test.ts, since the plan names a file that does not exist), the settings DataManagement suites, npm run typecheck
(shared acceptance for four pos boxes + two settings boxes), wc -l for the kds size gate (729, expected PASS) and the pos baseline (1,999
against a <450 target, expected FAIL and that is the honest result), screenExtraction after the rename, and the two doc gates. Explicitly
skipped: check:all and the PaymentModal runs, because a coder is inside that file and its vitest leg would report a half-edit as a red
gate - and with an order NOT to tick any box, because recording that a box MAY be ticked is my call. A box ticked without its command
passing is precisely the failure mode this whole session has been correcting.


# ROUND 6 - journal current again; and the mirror lane has already repaired MY rot (visible in AGENTS.md itself)
The live AGENTS.md I now read carries the fixes: sec.4 opens "Eighteen todo-*.md live at the repo root (ls todo-*.md | wc -l = 18,
re-measured 2026-09-14)" with the tracked-vs-on-disk split spelled out (16 tracked root names + 37 done-todo-* under .agents/archived/ + 2
untracked plans authored today), and the deploy paragraph now reads "release-readiness, whose exclusion the workflow's own comment block now
accounts for (dev-ci.yml:667 ... rationale at :669-682)", records that grep 'deliberately NOT a dependency' EXITS 1 with zero hits because
040435d11 deleted it, replaces the false "still calls the job advisory" with what the file says today ("ci-docs-drift is NOT advisory" at
:684, plus :349's surviving fact), and corrects the continue-on-error count to three occurrences with their kinds (:329 comment, :336 the
live i18n setting, :346 comment). That is the rot my own commit created, repaired in the same channel that polices it.
## Option D for the 76 (508e0f19) - the door that closed, and why (b)=0 is attribution not coverage
NO test in this crate can mint a verifying signature: verify_license_signature takes only (payload, sig) and reads the key from the
include_str! constant (license_verification.rs:44, 396, 424-430) - no key parameter, no trait, no thread-local, no injected verifier;
subscription.rs:474-477 and license.rs:594 call it directly. Only oz-license.key.pub is tracked; the private PEM is git-ignored AND ABSENT
FROM DISK. A seeded row is therefore exactly one of two kinds - sentinel (debug loads, release fails) or invalid (fails both) - and NO
THIRD KIND EXISTS without a production seam, which is an owner ruling, not a worker's fix. Every fixture inherits the sentinel anyway:
testing::temp_conn() -> migrations::fresh_db() replays 20260813_init.sql.
THE TAUTOLOGY: license_verification_tests.rs:27-64 generate a keypair and re-implement verification INLINE against the test key and never
call verify_license_signature - green in both profiles, covering nothing shipped. That is WHY the caveat can never be closed by fixtures.
RECOMMENDED D = A's per-site forks through ONE shared vocabulary (seeded_row_loads() + the fail-closed projection consts in testing.rs), a
counted and disclosed dose of C (cfg_attr(not(debug_assertions), ignore="<reason naming the parked seam>")) ONLY where the release arm
would assert something unrelated to the test's purpose, plus ONE NEW #[cfg(not(debug_assertions))] test asserting the product fact - so the
release leg GAINS an assertion rather than only losing reds. Rejected by name so nobody rediscovers them: [profile.release]
debug-assertions = true (puts the licence bypass in the SHIPPED binary); signing fixtures with OZPOS_OZ_LICENSE_PRIVATE_KEY
(machine-dependent, non-CI, puts signing capability inside the test suite); blanking a signature to silence a red (loud forged-row error ->
silent Free run) - auth_tests.rs:391-409 stays Err in both profiles as the pinned counter-example. IT OVERRODE MY ORDERING: pilot a2 (11
audit cases), not a4, because a4's usize::from(cfg!(debug_assertions)) shape is unrepresentative and its fix is a predicate change, so it
discriminates nothing between A and C. Slices S1..S11 fenced BY FILE not by family; 8 serialized legs ~= 25 min, never 76 legs;
--no-fail-fast mandatory; and the ignore mechanism must be PROVEN in the pilot before 21 subscription sites depend on it.
HAND-OFF OBLIGATION I am carrying: after this work release-side SCOPE coverage is ZERO either way (the six scope tests assert fail-closed or
are ignored), so Phase 3b inherits the same invisible hole unless it is told. f8f649eb is writing the finding into
docs/records/JOURNAL.md as a dated append-only entry - explicitly NOT into todo-open-debt-program.md, which is untracked and another
session's, since committing it would publish their work under my subject.
## The card extraction (122564796) - the SECOND mutant is the finding
1,999 -> 1,989 (-19 JSX, +9 call site + import); new payment/CardTenderPanel.tsx 86 ln; the <450 gate honestly reported as NOT moved.
Mutant 1 (delete the rail gate) killed the named case, so the extraction is visible. MUTANT 2 (drop terminalPending from disabled) PASSED
ALL 27 CASES - the pre-existing suite could not see the disabled expression at all. It appended a case asserting disabled over a DECLINED
exchange (processing already false, so only the pending flag holds it) and that it re-enables after dismissal, then re-seeded and watched it
fail. It also corrected my premise: the EDC card-present describe lives in PaymentModalSaleFlow.test.tsx, not PaymentModal.test.tsx - the
card path WAS covered, the disabled triad was not. And it named what the siblings do not model: card needs a SECOND in-flight owner because a
preflight/waiting/declined exchange outlives processing, and the gate's FALSE branch differs by design - qrisAllowed renders an upgrade CTA
while terminalOffered renders NOTHING, since a withheld rail is no hardware path and no upsell.
