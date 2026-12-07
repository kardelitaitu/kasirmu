### Round 127 (2026-11-08) — the UI coverage lane, first receipt of the family

The coverage family's other half needed no Docker and no PG: bash scripts/coverage.sh
ui runs vitest --coverage over the full ui suite and wrote coverage/ui/index.html +
lcov.info + coverage-final.json in 188 seconds. Headline (summed from the lcov
records, not quoted from a percentage anyone wrote): 698 instrumented files, 29,770
of 33,934 lines covered — 87.7% line coverage at tip. coverage/ is gitignored
(verified with check-ignore), so the receipt is local by design and the tree stays
clean.

This closes the UI half of a receipt line that has read "unverified" since r117 and
now reads: ui DONE (this round), rust requires a live Postgres (r126, R17 fail-loud,
stated in the script's Requirements block). The vitest suite itself passed inside
the coverage run — the same tests that were green in r115's dedicated unit-lane
round, now re-proven under instrumentation.

Honest limits: 87.7% is a LINE number over the instrumented set (698 files — the
coverage tool's file set, not a hand-listed inventory); branch and function numbers
live in the HTML report and were not summarized here. The rust half stays blocked on
Docker+PG. No file changed in the repo this round; the product is the receipt and
the corrected honest-limits line.

### Round 128 (2026-11-08) — the gift-card service receipts, and the TDD loop inherits the helper

The other-session verification arc closes: r124 ran the gift-card migration's 62
tests; this round ran the service side at tip — kasirmu-core 34/34 and
kasirmu-bridge 5/5 gift_card tests, 0 failed (2.2s combined, warm). The feature is
now receipted at every layer this session can reach: compile (r121, workspace),
migration (r124), service+bridge (here), ui tender row (r115).

The r125 audit gains its agent-facing entry: scripts/test-tdd.sh — the fast loop the
tdd skill tells every agent to use — now sources scripts/msvc-env.sh after cd to
PROJECT_ROOT. Verified statically (bash -n, syntax gate 64) plus a live invocation
that proved the helper banner fires inside the script's own context. A full
functional run was declined on budget: the script has NO test-filter argument (grep
for TEST_FILTER/filter/--test returns nothing), so any invocation compiles the whole
named crate under the tdd profile — profile.tdd is per-crate-profile-cold, and the
first build pays every dependency. That absence is itself a finding worth a later
round: a TDD LOOP script that cannot run ONE test sends agents to bare cargo test,
which is exactly the invocation that forgot its environment in r124.

Honest limits: the remaining 15 bare-cargo scripts stay as r125 left them (dev
tools, not gates). The tdd-profile build cost was not spent; the TDD loop's
end-to-end receipt is therefore pending the same kind of budget decision the
llvm-cov build was — and the difference is that test-tdd.sh cannot be pointed at a
subset until a filter argument exists.

### Round 129 (2026-11-08) — the TDD loop learns to run one test

The r128 finding ("a TDD LOOP script that cannot run ONE test sends agents to bare
cargo test") is fixed: test-tdd.sh gains --test FILTER, threaded through nextest
(positional), cargo test (positional), and watch mode (into the -x string), with the
filter carried as a proper bash array rather than an unquoted append, an
empty-argument guard shaped like -p's, a filter line in the banner, and a usage
header row. Verified THREE ways: bash -n + the syntax gate; the --help render; and
the functional receipt — bash scripts/test-tdd.sh -p crates/kasirmu-core --test
migration ran the 62 migration tests through nextest under profile.tdd in 28
seconds, 62 passed / 4199 skipped, with the msvc helper's banner firing inside the
script (r128's source line exercised in the same run). The tdd-profile build turned
out to be warm as well — the budget the r128 register declined was already spent by
an earlier session, the same surprise as the llvm-cov build in r126.

The filter's absence had a second cost worth recording: with no filter, the only
sub-crate-scoped run an agent could do was bare cargo test --lib <name> — the
invocation with no environment. The loop now covers that case itself.

Honest limits: --test is a substring filter (nextest semantics), not a module path;
the multi-word filter quoting was tested only through the array path with a single
token, which is the documented shape. The 15 remaining bare-cargo dev scripts stay
as filed in r125.

### Round 130 (2026-11-08) — the never-run lane was red, and the red was the guards' own scope

Two first-receipts this round. The skill-drift-guard's detect.sh ran live for the
first time (exit 0, advisory): it names two skills whose audit stamps are 39 and 42
days old — filed for a future audit round. Then the website astro build — never run
at tip this session, dist stale since Oct 26 — failed for real: prebuild's vitest
phase, 2,920 tests failed in 2 files.

Root cause, measured not guessed: every failure sat in the two source-level guards
(heading-outline, accessibility) whose "ships verbatim" arm walks ALL of
website/public/**/*.html. That walk swept website/public/docs-portal — 10,027 files
that are mdBook build output staged from docs/book by import-portal.mjs at
prebuild, GITIGNORED, so CI's fresh clone never enumerates them. Locally they fail
the hand-authored rule (no <h1> in the TOC frame, skipped levels in generated
chrome, landmarks absent from frames). The guards' own doc comment states the
principle this fix applies: the built check (check-seo #12/#13) is the authority on
generated/composed pages, and "a guard that cries wolf is worse than the build it
saves." Both walkers now skip public/docs-portal next to the already-skipped
public/dev mirror, with the measured numbers in the comment.

After the fix: the guard files alone 89/89 and their accessibility twin green; then
the full npm run build — prebuild gates, 21,622 vitest tests, astro build,
postbuild — BUILD-RC=0 in 28 seconds. The website deploy lane has a green receipt
at tip for the first time in this session's ledger, and the pipe-rc trap from r122
almost bit again: the first "passing" website rc was tail's exit code.

Honest limits: the 2,920 failures were never reproduced at 6b837556a4 (the guard's
commit) — the claim "green in CI" rests on the gitignore arithmetic (0 tracked
docs-portal files), not on a CI log; the failures could also predate the guard's
commit in exactly this local shape. The two stale skills from detect.sh are
recorded, not audited. check-seo #12/#13 remain the outline authority and were not
re-run this round beyond the build they anchor.

### Round 131 (2026-11-08) — the meta-skill flagged its own corpus, and then caught its own auditor

r130's detect.sh run named two skills 39/42 days stale. This round audited both.
Anchors held: 16 check names in detect.sh match the stamp's "Checks 1–16";
.githooks/post-commit:271 still passes --name "kasirmu"; all scripts and tests
present. The guard's own bats suite ran green at tip BEFORE any prose edit: 40
cases, 0 failed, 130s. Two real drifts found and fixed in skill-drift-guard's
SKILL.md: §CI said four active workflows while .github/workflows/ holds five — and
the fifth is NOT new (docker-digest-drift.yml, created 2026-08-03), so the 24-09-26
recount simply missed it; and the tests table said nine scenarios while tests/ held
ten (check1-dead-path-note.bats had no row; written from the test's own header).
Both footers refreshed to 08-11-26; full detect.sh then printed "No drift detected"
(RC=0, 45s).

Two self-inflicted findings, both the guard catching ME, both worth recording. (1)
My first draft stamp claimed docker-digest-drift "postdates the 24-09-26 recount" —
git log falsified that within one call; measured 2026-08-03, so the recount MISSED
it. A plan-shaped assumption met a birth date and lost. (2) My first §CI clause
wrote "no push trigger" — the literal phrasing Check 14 matches — and the guard
fired against its own skill on the same round, exactly the F3 failure the file's
row 15 documents and warns against ("worded to describe the drift rather than quote
it... so the next editor does not restore the quote"). I restored the quote; the
detector works; the warning was in the row I had just read. Both reworded; rerun
green.

Honest limits: codebase-memory's graph statistics (node/edge counts, latency table)
remain on their 2026-09-08 measurements — no MCP client was attached to this
session, so they were neither re-measured nor re-quoted; its footer refresh covers
the static anchors only, and the header stamp's "re-measure before quoting" caveat
stands. The 40-case suite receipt predates the prose edits by minutes and the
edits touch no check body, but the two facts are not the same measurement.

### Round 132 (2026-11-08) — three small receipts, two lanes' builds and one doc-sync

(1) The §5.2 advisory cargo fmt --all -- --check ran at tip for the first time this
session: exit 0 in 4s (through the msvc helper — no .rs has changed since r117's
green, and the receipt now says so at this tip). (2) The ui production BUILD
(vite) — never run this session; lint/typecheck/i18n and vitest were — ran green:
UI-RC=0 in 38s, vite built in 7.44s with only the chunk-size advisory (no dist
claim made; the receipt is the build's exit, not a deploy). (3) The tdd skill's
core-loop section now documents --test FILTER — the r129 flag — with the filter
recommended as the Red-phase habit, because without it the loop compiles and runs
the whole crate; the doc line cites the r129 receipt (62/62, 28s) instead of
asserting unmeasured speed.

Honest limits: the tdd skill's audit stamp is still 2026-09-22 and was NOT refreshed
— this round synced one section the r129 feature made stale; a full re-audit of
that skill (16 paths, phase tables, timings) is a separate round. The ui chunk-size
warning is informational and was not tuned. fmt's 4s run rides a warm target dir;
a cold checkout would take longer but check the same bytes.

### Round 133 (2026-11-08) — the full check.sh matrix ran end to end for the first time this session; nine findings, all root-caused and repaired

The run: steps 1–51 PASS; 52 fails loud exactly as R17's ruling demands (670/671 run
tests green before the fail-fast; 10,020 not run — PG down); 53 PASS (14 doctests, 24s);
54 red only through the stale junit 52 left behind; 55 onward PASS across CHECK_FROM
resumes; the final leg closed RC=0. The matrix is 216 steps today — the count itself
was one of the findings.

The reds, in step order. **62** — the font-claims pin still said 14 local-only gates; the
true tip count is 5 and the pin's three copies (pin, message lead, tree) disagreed with
each other; re-measured commit by commit (b76c7d563 five gates + 70ec6adab four, zero
joiners; shell-registration joined and left inside the window without moving the count)
→ 0ae45d40c. **103** — `go vet` died with "neither GOMODCACHE nor GOPATH is set": the
runner strips LOCALAPPDATA and USERPROFILE, go's only derivation inputs; scripts/go-env.sh
now mirrors msvc-env.sh (inert when the env is healthy, derived from disk when it is not)
and vet passed under `env -u` of both → eba2c8dbe. **113, 131, 133, 151, 193** — five
reds, seven fixtures, one root cause: 7e11b664c (2026-10-19) pointed TMP at
target/.tmp-check, inside the checkout, and every "git cannot answer here" fixture planted
via the default temp dir silently became "inside a repo", making its fallback branch
unreachable under the matrix while green standalone (where TEMP still points outside).
The seven: verify-ftl-orphans.py (synthesized the outside-ROOT path → 2ac45adb5),
check-chokepoints.py (56d3575a3), verify-flaky-quarantine.py (9168c5698),
check-audit-stamps.py + check-orphans.py via the sweep (58e08eb87), and
font-freshness.test.mjs (0f4131cc4). Every fix verified under BOTH regimes — TEMP+TMP
inside the tree (true matrix env) and a clean env outside. **189** — check-cite-lines.py
named four stale line cites, all shifted by my own go-env wiring the same day:
module-boot-sequence.md :819→:845 and :842→:868, ci-pipeline.md :102→:125 → da17d473b.
The gate grading its own editor's commits is the receipt.

The ninth finding was not red but dormant, and it is the round's worst: the UI
coverage-floors guard ran its multi-minute `cd ui && vitest --coverage` condition from a
cwd the raw `cd ui` above it had ALREADY entered, looked for ui/ui, failed every run,
and printed a warning blaming "a failing test" — so the two floors steps had never
executed in any local matrix run, full or resumed (measured: the warning fires in all 8
ledger segments, zero floors runs, and every later step number rode two lower than its
author intended). The guard is now three-way — a CHECK_FROM resume announces the skips
without paying for the measurement, a real run executes from the captured repo root, and
the else branch is finally truthful — and the grading leg executed for the first time:
lines 87.74% / statements 85.12% / functions 82.69% / branches 78.04%, every metric at or
above its ratchet floor, self-test green → 8234c1fe1.

Honest limits: no single invocation ran 1→216; each red was repaired mid-run, so legs ran
at different commits near tip, and every CHECK_FROM resume prints its skipped steps as
SKIPPED — the script's own words say that trusts you and proves nothing. What is proven:
every step number executed and passed at some commit today except 52/54, which fail loud
by design while PG is down; a continuous all-green run is impossible in this environment
until Docker/PG return, and the header note says so where the next runner will read it.
Steps' 111–214 receipts were earned under the old numbering and the dormant guard; the
guard fix changes no command those steps run (a CHECK_FROM=215 sweep re-flowed the whole
file, RC=0, and the floors leg is proven component by component), but the two facts are
not the same run. The go-env disk scan takes the first populated /c/Users/*/go — untested
on a machine whose caches live elsewhere. The ui coverage receipt rides vitest's
chunk-size advisory, untouched.

### Round 134 (2026-11-08) — the rust floors guard gets the ui guard's economy, and the step count settles at 218

The ui guard fix (8234c1fe1) left a twin behind: the RUST floors guard at :527 ran its
multi-minute `cargo llvm-cov nextest --workspace --all-features` condition on every
CHECK_FROM resume whose only business was printing SKIPPED — the verdict was computed and
discarded, eight segments running (its cwd was correct, unlike the ui twin; its failure
today is the honest PG-down abort, so the defect was pure waste, not silence). Both
guards now share the three-way shape, with one boundary refinement over yesterday's ui
version: the skip branch fires on `CHECK_FROM > step_counter + 1`, not
`step_counter < CHECK_FROM` — a resume landing exactly ON a floors self-test must fall
through to the real branch and run it, not over-skip it (the r133 ui guard had that
edge). Sweep-verified at CHECK_FROM=215: zero "floors NOT checked" warnings (eight of
eight segments before), rust floors at 58/59 and ui floors at 111/112 all printing
SKIPPED through the new branches, RC=0 → ec404ea5d.

The numbering consequence, stated plainly: each guard fix un-shifts two step numbers, so
the r133 entry's "216 steps" — measured while the rust guard still discarded its two —
is superseded; the matrix is 218 steps under fully-accounted numbering, and the step()
comment now says 218. The elif legs themselves were proven component-wise earlier today
(VIT-RC=0 through the corrected cwd; grading 87.74/85.12/82.69/78.04 all above floor;
self-test green), and the rust elif cannot run green in this environment until PG
returns — its else branch is the designed, truthful degradation.

Honest limits: the 218-step tail beyond the guards has not been re-run in one invocation
under the final numbering — a CHECK_FROM=215 sweep proves the flow and the skip branches,
and every tail command's green receipt is from today's legs under the shifted numbers;
the commands are unchanged, but the two facts are not the same run. No NEW receipt was
taken for the rust elif: with PG down it can only produce the else branch, which the
sweep exercised.

### Round 135 (2026-11-08) — the temp-fixture class is closed proactively: a census of every temp dir in the tree

Rounds 133–134 closed the TMP-inside-the-tree class reactively, one red matrix step at a
time. This round asked the question the reactive way never answers: how many members does
the class STILL have? A census of every file under scripts/, .agents/skills, ui/e2e,
tools/ and crates/ that touches a temp dir (119 files) classified each hit by whether its
fixture consults git at all — the class's necessary condition, since a fixture that never
asks git cannot be betrayed by git answering from the parent checkout.

The verdict, by reading not by grep-widening: the class is closed. The seven known
members carry the guard or synthesize their paths. verify-root-policy.py is immune by
flag semantics — its `ls-files --others --ignored` lists only IGNORED entries, an
untracked empty fixture directory is not one, and git failure returns the same empty set,
so both regimes pass for reasons that hold. verify-feature-registry.py is immune by
construction — its fixture runs git init and commits inside itself, so `git show
HEAD:` answers from the fixture's own repo; its None-with-notice convention degrades
honestly besides. generate-pg-migration.py self-inits the same way; sabotage-selftests.py
runs git only against the real tree; the four scripts/__tests__ node fixtures never
invoke git and their green ran under the matrix env at 0f4131cc4. The Rust side solved
this class centrally long ago — kasirmu_test_support roots every tempdir under target/
test-scratch, and the bridge's comments record the Windows TEMP history that forced it.

Honest limits: the census is read-level for the immunities (root-policy and
feature-registry were verified by reading their code paths, not by mutation-testing
them), and run-level only for the fixtures a runner actually reaches — verify-selftests-
wired reports 102 of 105 checkers declare a self-test and every declared one is invoked,
but three checkers declare none and were closed by reading alone. The genui card for this
round is undelivered: the dsh-ui fence pipeline rejected four provably valid JSON
encodings in a row (machine-serialized among them), and no schema reference is reachable
from this session's tools; the register entry is the durable record.

### Round 136 (2026-11-08) — the tdd skill's full re-audit (the r132 honest limit), one real finding

The 2026-09-22 stamp had ridden through ten versions of the tree; this pass re-measured
every traceable claim it and the body make, at branch 0.0.41 with a clean tree. What
held: the eight pre-commit gates with names matching the Phase-7 enumeration verbatim;
[profile.tdd] at Cargo.toml:322-325 with the exact three fields the fast-loop section
states; test-tdd.sh's --test/--watch/--vanilla, CARGO_PROFILE=tdd (:33) and
--manifest-path crate resolution (:201); pre-push referencing run-pre-push.py 7 times and
check.sh 0 times in both hook and runner; every body-cited path resolving, including the
retired ci.yml.bak at 23c96330 with the live dev-ci.yml + release.yml pair; all five
See-also links resolving relative to the skill's own directory; mirrors and the skill
drift guard both green before and after the edit.

The finding: Phase 5 taught the journal entry format as `### <date> — <title>, then
Problem: / Solution: / Commits: / test counts` — the journal itself uses `## YYYY-MM-DD —
Title` with bolded Problem / Solution / Commits / Test counts / Remaining-risks blocks
(JOURNAL-part-5 sampled, 155 block matches on part 5 alone). An agent following the taught
shape writes H3 entries into an H2 journal. The line now teaches the real shape, dated;
the 09-22 stamp is superseded per the file's own convention; footer re-dated 08-11-26;
check-dead-refs classifies the two path spellings inside the superseded stamp as kept
records, not live claims.

Honest limits: the fast-loop timing receipts were NOT re-run — the r129 62/62-in-28s
receipt is quoted with its own date and a re-run costs a full nextest compile for a claim
that carries its measurement inline. The two superseded stamps' content was treated as
history, not re-audited. Docker daemon still down (probed this round), so the E2E /
llvm-cov / nextest-junit receipts remain the standing PG-gated gap.
### Round 137 (2026-11-08) — verify-selftests-wired: the "102 of 105" gap was a classification artifact, and the gate now says so

r135's honest-limits line — "three checkers declare none and were closed by reading
alone" — was wrong in two of its three parts, and the correction reshaped the gate.
scripts/check-replay-fork.py's self-test is a SIBLING, scripts/test-replay-fork.py
(check.sh:813, dev-ci.yml:1392, the checker's own docstring :44): fully wired under a
convention declares_in() cannot see, and worse, the checker sat entirely outside the
gate's protection — deleting both sibling invocations could not fail anything.
scripts/check-auditor-selftests.sh is itself a runner of the eight docs-auditor
self-tests (check.sh:322, dev-ci.yml:1038) and has been in the gate's own RUNNERS list
since 2026-10-23; declaring no self-test of its own is a runner's nature, not a gap.
Only scripts/census-sync-ingest-admits.py remains what r135 said: a deliberate census
that claims no runner authority by its own docstring.

The fix makes the sibling convention first-class in scripts/verify-selftests-wired.py
(9480cbb9e): a docstring pointer naming an EXISTING scripts/test-*.py declares, and the
sibling's bare invocation on a comment-stripped live runner line is the caller signal
(the sibling takes no flag, so CALL_RE could never see it). The OK line now NAMES the
non-declarers instead of absorbing them — "103 of 105 checker(s) in scope declare a
self-test and every one is invoked by a runner. Declaring none of their own:
scripts/census-sync-ingest-admits.py, scripts/check-auditor-selftests.sh." — so the next
reader cannot repeat the r135 misreading from the count alone. Uncalled reports carry
as_posix() spellings so a quoted name reads the same on any OS.

Measured: the gate's self-test is green at 33 cases (nine new: a docstring pointer
declares; prose mentioning a test- file does not; the live pointer resolves to an
existing file; the live sibling is invoked; a comment-only mention is not a caller; a
different file's invocation is not a caller; THE ROT CASE — synthetic runner text with
the sibling's callers deleted surfaces scripts/check-replay-fork.py as uncalled, the
exact blindness this round closes; the live tree censuses empty; the OK line's
non-declarer clause). One case went red on first run — the rot case expected forward
slashes while the census emitted str(rel) backslashes on Windows — fixed at the source
with as_posix(), red on assertion exactly as the discipline demands. The live gate runs
exit 0 with the new line, and the alliance partner sabotage-selftests.py's self-test
stays green at 132 cases (RUNNERS/SCRIPT_RE mirrors untouched).

Honest limits: sibling_called() accepts any live-line mention of the sibling's basename
— the round-106 print-form trade-off accepted unguarded for siblings; measured today the
live runners mention test-replay-fork.py exactly three times, all real invocations, but
a future runner that merely echoes the name would read as a caller (the gate's own
docstring says so). The pointer must be the exact "python3 scripts/test-*.py" spelling —
a python/py -3 prefix or a path variant does not declare; one convention exists in the
tree today. The two remaining non-declarers are named but not classified by the gate —
"a runner of others'" and "deliberate census" stay per-checker judgements, as the
docstring's WHAT-IT-DOES-NOT-COVER paragraph now records. The rot proof is synthetic,
not a mutation of the live runners (never touched). Docker daemon still down (probed
r136): the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated gap.
### Round 138 (2026-11-08) — the sibling gate's own source self-declared, found by measuring r137's "one convention" claim

r137's honest limits said "a python/py -3 prefix or a path variant does not declare; one
convention exists in the tree today" — a claim asserted, not pinned. Measuring it caught
a defect in r137's own commit (9480cbb9e): the grep for sibling-pointer spellings across
all 105 checkers found exactly one real pointer (check-replay-fork.py:44, inside its
module docstring), but it ALSO found the gate's own source — comments at :293-:300 and
case strings at :568-:594 — carrying the exact "python3 scripts/test-replay-fork.py"
spelling, and sibling_from_text scanned raw text. Probed before fixing:
sibling_declared("scripts/verify-selftests-wired.py") returned "scripts/test-replay-fork.py"
— the gate declared its own comment as a wired sibling. Harmless while the embedded-flag
branch wins the census, but a false declaration of precisely the class the gate exists to
police, and it would have reddened any census-pin case on sight.

The fix (ad6603457) sharpens the declaration predicate instead of patching strings —
whack-a-mole, since every future self-test case reintroduces pointer-shaped text: a
declaration is now a LIVE line (whole-line comments stripped — the r84/r95 semantics run
on the declaration side too) that carries the SELF-TEST: marker with the exact
"python3 scripts/test-*.py" pointer on the SAME line. Both filters are measured, not
invented: the comment filter was forced by the gate's own source, the marker filter by
its own case strings. Case strings in the gate must point at NONEXISTENT siblings
(test-x.py, test-ghost.py) — documented in sibling_from_text's docstring so the next case
author knows the constraint.

Measured: the probe (target/probe-sibling-declare.py, gitignored) shows the
self-declaration before and None after; the live sibling-declared set is exactly
["scripts/check-replay-fork.py"], now PINNED by a case — the one-convention claim is
graded, not asserted. Gate self-test green at 36 cases (three new: a commented pointer
does not declare; the gate's own convention-shaped source does not self-declare; the
live tree has exactly one sibling-declared checker). Live run exit 0 with the r137 OK
line unchanged (103 of 105, non-declarers named); alliance sabotage-selftests.py stays
green at 132 cases. One patch-mechanics stumble was caught by the gates before any
commit: a string-concatenation slip glued two source lines and the SyntaxError reddened
the gate's self-test, the live run AND the alliance's "partner stays green" mirror in
one shot — the alliance caught it exactly as designed.

Honest limits: the marker requirement narrows the convention — a future sibling-declaring
checker that phrases its docstring without SELF-TEST: on the pointer line reads as
not-declaring, surfacing (visibly) in the OK line's non-declarer clause rather than
silently mis-wiring; only one sibling convention exists, so the narrowing costs nothing
measured today. sibling_called() still accepts any live-line mention of the sibling
basename (the r137 print-form trade-off, unguarded). The rot proof remains synthetic;
live runners were never mutated. Docker daemon still down (probed r136): the E2E /
llvm-cov / nextest-junit receipts remain the standing PG-gated gap.
### Round 139 (2026-11-08) — the round-106 print-form guard, ported to the sibling convention

r137 and r138's register entries carried the same honest limit: sibling_called() accepts
any live-line mention of the sibling's basename, so a runner that merely ECHOES the name
would read as a caller — the exact acceptance round-106 documented for the flag side and
guarded with wired_only_by_print. This round ports the guard: sibling_wired_only_by_print()
(d5ba3444c) grades a sibling's live mentions — every mention print-form
(echo/printf/Write-Host/Write-Output) reads wired-only-by-print, a real invocation does
not, no mentions read False (nothing wired is nothing to guard). The flag-side design is
preserved exactly: sibling_called() still counts an echo as a caller (the unanchored
trade-off, unchanged), and the new audit case in the gate's self-test SURFACES the state
instead of letting it pass silently.

Measured: gate self-test green at 38 cases (two new: the synthetic triple — echoed
sibling True, real invocation False, no mention False; and the live audit — no live
sibling is wired only by a runner that merely prints; measured, the live runners mention
test-replay-fork.py on exactly two live lines, check.sh:813 and dev-ci.yml:1392, both
real invocations). Live run exit 0 with the census line unchanged (103 of 105,
non-declarers named); alliance sabotage-selftests.py stays green at 132 cases. One
ordering stumble was caught before any commit — the new live-audit case was first
inserted before text_now = runner_text() is assigned, and the UnboundLocalError reddened
the gate's self-test AND the alliance's partner-stays-green mirror simultaneously; the
case was relocated below the assignment and everything went green. That is the second
consecutive round where the alliance caught a defect the round introduced while fixing
the previous one — the alliance's value is not hypothetical.

Honest limits: the guard is a live AUDIT in the gate's self-test, not part of
uncalled_from's census — a checker whose sibling is only ever echoed passes the gate run
and fails the self-test, the same two-layer shape as the flag side (deliberate: the
census's job is wiring truth, the audit's job is surfacing latent acceptance). The
print-form regex is shared with the flag side, so a runner form PRINT_FORM misses (a
YAML block-scalar echo; measured none today) would be under-counted in both directions
equally. The unanchored acceptance remains: a runner line that both echoes AND pipes
still counts as a caller. Docker daemon still down (probed r136): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap.
### Round 140 (2026-11-08) — the sibling census extended past declared siblings: one orphan found and made self-describing

r137-139 closed the DECLARED sibling convention inside verify-selftests-wired.py. This
round measured the class one level wider: every scripts/test-*.py file, declared or not
(the gate's SCRIPT_RE deliberately excludes test-* — the generate-* precedent: admitting
a prefix means judging every future file). The census found exactly three .py siblings:
test-replay-fork.py (declared and wired: check.sh:813, dev-ci.yml:1392),
test-runner-labels.py (invoked by check.sh and dev-ci.yml), and test-wal-dirty-shutdown.py
— invoked by NOTHING in the tracked tree (git grep over scripts, .github, .githooks,
crates, apps, ui, docs returned zero references).

The investigation: its docstring cites docs/plans/_active/todo-beta-testing-january-2027.md Phase 2.1, and
the roadmap line is explicit — "[x] Process-Kill Simulation: ... (scripts/test-wal-dirty-
shutdown.py, b852a47fd, live Android SIGKILL verified)" — a TICKED, one-time roadmap
acceptance, not a recurring gate and not a checker's self-test. The rot risk was not the
missing runner (a census or acceptance may claim none) but the file's SILENCE about that
status: unlike scripts/census-sync-ingest-admits.py, which states its no-runner standing
in its own docstring, this file said nothing, so every future reader would redo the
provenance trace.

The fix (8810dea21): a dated status block in the file's docstring — one-time acceptance,
deliberately runner-less, when to re-run manually, and the measured re-run receipt.
Measured before writing: the script runs green at 0.0.41 today — 5/5 kill cycles, 0.27s
wall, integrity_check ok, foreign_key_check empty — so the note records a fresh
measurement, not the roadmap's 2026-10-08 claim. Compile-checked and re-run green after
the edit.

Honest limits: the eleven .sh siblings were NOT censused this round — several are
runners of other things (test-changed.sh, test-tdd.sh, test-ui-changed.sh), and
classifying eleven shell files is a per-file judgement deferred, not claimed.
test-runner-labels.py's exact role was verified only as far as its runner invocations,
not traced to a declaring checker. The decision NOT to wire the simulation into check.sh
was a judgement, not a measurement: 0.27s is cheap, but it spawns processes and kills
them, and CI determinism for kill-simulations was not measured; the roadmap's completed
status stands. The wired-gate remains blind to undeclared test-*.py files by design
(SCRIPT_RE); this entry's census is the durable record instead. Docker daemon still down
(probed r136): the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap.
### Round 141 (2026-11-08) — the .sh sibling census: eight wired, three manual tools made self-describing

r140 deferred the eleven .sh siblings ("a per-file judgement deferred"). This round
measured all of them the same way: runner-mention grep across check.sh, check.ps1, both
githooks, every workflow, both package.json runners, and check-auditor-selftests.sh.
Eight are wired gate-adjacent test-runners (test-cbm-hook, test-ci-routing — the one
wired in THREE places: check.sh, pre-push, dev-ci.yml — test-eol-guard, test-lint-i18n,
test-no-raw-params, test-records-index-escaping, test-typecheck-gate,
test-typecheck-tripwire; each in check.sh AND dev-ci.yml). Three have no runner
mentions: test-changed.sh, test-tdd.sh, test-ui-changed.sh — classified differently from
r140's wal case: these are the fast TDD LOOP TOOLING, invoked manually, all three named
by .agents/skills/tdd/SKILL.md (test-tdd.sh also by onboarding-guide and pr-repair),
each with its own usage header. Documented tooling, not orphaned acceptance and not a
self-test.

The fix (1a00ec08e): the same self-describing note as r140, one per file — "developer
tooling, invoked MANUALLY -- no gate runner by design; documented in
.agents/skills/tdd/SKILL.md". Verified: bash -n green on all three after the edit; the
note is a comment, so no checker that grades shell verdicts (check-shell-syntax.py
grades check.sh and check-auditor-selftests.sh only) or line endings cares.

Measured classification of the full sibling class (scripts/test-*), closing the r137/
r140 thread: 14 files — 3 .py + 11 .sh. Eight .sh wired gate-adjacent test-runners; one
.py declared+wired self-test (test-replay-fork.py); one .py wired (test-runner-labels.py);
three manual tools (self-describing since this round); one one-time acceptance
(self-describing since r140). Every file in the class now carries its own status or a
live runner.

Honest limits: the "wired" verdicts are runner-MENTION greps, not execution receipts —
the eight .sh files' green runs are attributed to check.sh's step log, not re-run this
round (each executed green at some commit previously; re-running all eight exceeds one
round). test-runner-labels.py's owning checker remains untraced (invocation verified,
declaration not — if its checker declares via the embedded flag the gate already polices
it, and if not, the OK line's non-declarer census would name that checker, and it names
only the census and the runner-script). The manual-tool notes are comments, so nothing
machine-grades them — a future reader who moves the tdd skill leaves the notes pointing
at a name, not a line number, which is why they name the skill only. Docker daemon still
down (probed r136): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.
### Round 142 (2026-11-08) — test-runner-labels.py's owner traced: the manifest, not a checker declaration

r141's honest limits left one sibling-class file unattributed: "test-runner-labels.py's
owning checker remains untraced (invocation verified, declaration not)." This round
traced it and the trace RESOLVES the limit into a measured fact, with no rot underneath:
scripts/test-runner-labels.py is the whole-checker fixture guarding
verify-ci-docs-drift.py's missing_needles() fix (the has_needle() ANY-of bug, where one
matching label of three excused a gate whose other labels had been deleted). Its owner
is not a checker declaration but the MANIFEST mechanism: gates.json's "runner-labels"
row (id at :1377, runner label "runner labels" at :1383) declares the step, check.sh:1513
provides it, and verify-ci-docs-drift.py's own item-3 check polices label-vs-step —
deleting the step fails the drift checker (label matches nothing); deleting the file
fails the step itself at runtime. The drift checker ran green at HEAD: 0 drift item(s),
149 gates, self-test all cases passed (the three leading "error:" lines in its output
are the self-test's own negative-fixture stderr, not failures).

The improvement (48eb6bb63): a REGRESSION TEST section in verify-ci-docs-drift.py's
module docstring naming the fixture file, the bug it guards, and the owner-of-record
pairing — the same bidirectional self-description r140/r141 gave the sibling class,
applied to the manifest-owned pairing. The pointer is deliberately spelled WITHOUT the
python3 prefix and without a SELF-TEST: marker, so even a future marker on that line
could not trigger the wired gate's SIBLING_PTR; verified after the edit: wired census
unchanged (103 of 105, exactly one sibling-declared checker), drift self-test and live
both green, alliance green at 132 cases.

Honest limits: the ownership claim rests on the manifest row plus the drift checker's
label policing, both verified live this round — but the E2E-side invocation of
test-runner-labels.py (dev-ci.yml) was not separately mutation-tested (nothing deletes
the check.sh step in a live CI run here). The three-gate green sweep this round is
exactly that: verify-ci-docs-drift, verify-selftests-wired, sabotage-selftests — the
remaining seven docs checkers were not re-run (their inputs were untouched; the last
full sweep predates this round only in receipt form). Docker daemon still down (probed
r136): the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated gap.
One mechanics repeat: a bash-c heredoc was attempted again for the chain probe and
mangled the call (the documented third-strike trap) — the direct
"python3 scripts/verify-ci-docs-drift.py" invocation is the standing fix.

### Round 143 (2026-11-08) — verify-gate-completeness.py was blind to 38 indented steps; the deliberate exceptions classified and one overlooked gate rowed

r142's drift note (five runner labels informational-uncovered) had an allowlist designed
for the drift checker -- until the census read verify-gate-completeness.py's own
docstring first: "every step is claimed by a label, exact not prefix, 188 of 188". The
probe of its extractor measured the premise, not the conclusion: STEP_RE anchored
`(?m)^step` at column 0 while check.sh holds 226 step lines, 38 of them indented inside
conditional blocks, including real gates (ui lint, ui typecheck, ui test). The 188/188
measurement was true but scoped to the steps the extractor could see; the inverse
check's own WHY -- nothing checked that every step is DECLARED -- was not being
delivered for a sixth of the file.

The widening (0ffeb554f) lets STEP_RE see leading whitespace, and the probe
(target/probe-indented-steps.py) measured the post-widening sets exactly: seven
exact-unclaimed steps, four duplicate-pair labels. Each classified by reading what it
runs, not its name. Five labels plus "updater manifest generator" are deliberately
unrowed per the manifest notes of 2026-09-29 (installs, test-runner invocations, one
checker-selftest companion): recorded in a new top-level gates.json key
`classified_check_sh_steps` (label -> reason), read fail-closed by the checker
(non-empty string -> non-empty reason, else exit 2), so a NEW unrowed step surfaces
red instead of inheriting the older excuses. "test workspace flake receipt (junit)" is
the real catch: a gate-grade check (verify-pg-tests-ran.py --nextest-junit grades the
nextest JUnit report for bought-back flakes) with NO row at all -- invisible to
completeness by the indentation and prefix-hidden in drift behind the "test workspace"
needle, the exact migration-idempotency shape the exactness rule exists to catch. Its
same-branch sibling "test doctests" was rowed; this one was an oversight, and is rowed
now (flake-receipt-junit, required) with a _note carrying the local-only reason: the
cargo-test fallback emits no JUnit report by design. The four duplicate pairs
("coverage floors" and its self-test, ui twins) are measured mutual-exclusion branch
alternates (the CHECK_FROM resume stub whose command is true vs the real llvm-cov
run) -- classified in the same key, which duplicate_steps consults.

Mechanism: stale_classifications() reds a classification naming a step that no longer
exists -- an excuse for a vanished step would inherit its reason onto whatever is next
added under that name. Self-test grew 26 -> 34 cases and a four-mutation probe
(column-0 restore, classification ignored in unclaimed, stale always-clean, duplicates
ignoring classification) killed all four. Receipts: completeness live RC=0 at 226
steps / 10 classified / 239 labels; check-gate-runners resolves every declared runner
against 226 steps and 150 gates; drift 0 items with its informational note correctly
still at five (the needle axis is unchanged); wired census unchanged at 103 of 105;
sabotage 132 cases; ipc-parity OK; debt-markers 0 unresolvable.

Honest limits: the classification reasons are the 2026-09-29 prose judgements now
machine-graded for existence and shape only -- a wrong reason reads exactly like a
right one, and the manifest notes remain the human record. The two checkers still
measure different axes (exact claim vs needle containment) and neither is a subset of
the other; the drift note's five labels are correct on their own axis. The docstring's
new numbers are date-stamped and go stale as check.sh grows, by its own wording.
Docker daemon still down (probed r136): the flake-receipt step itself was not
exercised end-to-end (PG-gated); its row is verified textually -- the needle resolves,
the field vocabulary is clean -- and the checker behind it carries its own wired
self-test row (pg-receipt-selftest). Two mid-round stumbles, both caught before
commit: an insertion placed stale_classifications between duplicate_steps' docstring
and its body, orphaning the body so duplicate_steps returned None -- both the
self-test and the live run reddened with TypeError; and the mutation-probe roundtrip
left a phantom ` M` on the checker, which the hash comparison named in the agents file
proved byte-identical (nothing to commit). The top-level key is validated by
completeness alone: no other gates.json parser rejects unknown top-level keys
(probed), GATE_FIELDS -- the per-gate vocabulary -- is unaffected, and any second
reader should re-read the manifest rather than trust the key blindly.

### Round 144 (2026-11-08) -- the runner label/step triangle's last loose direction measured and made visible

r143 closed the exactness axis in verify-gate-completeness.py; the triangle's remaining
loose direction was check-gate-runners.py's decorator-prefix acceptance ("accepts a
prefix because some steps are spelled with a decorator"). Measured before touching
(target/probe-prefix-only.py): of 223 unique declared check.sh labels, 215 resolve
exactly, 3 ONLY by decorator prefix, and 5 run as inline blocks (downgraded by the
checker's inline note). The three: "no-raw-params" -> "no-raw-params (ADR #7 Phase 4)"
-- a true decorator -- and "feature registry" -> "feature registry parity"
and "windows config" -> "windows config drift", which are NOT decorators at all but
the matcher's own documented word-boundary ambiguity (a space is both a decorator
separator and a word boundary), visible for the first time. Each exact spelling is
already declared by a local-matrix row, so the loose needles are redundant -- but
deleting them is a roster decision, not taken by stealth here.

The improvement (a7df8031b), in the checker only. (1) SH_STEP_RE is line-anchored to
the same shape as verify-gate-completeness.py's STEP_RE: one canonical extraction of
what a step IS. The unanchored form matched `step "..."` anywhere, so a COMMENT
mentioning a step name would have counted as a step and let a stale needle resolve
against a phantom -- measured 2026-11-08 both forms yield identical 226-match sets on
the live tree, so the fix starts green and closes a shape that has not happened yet.
(2) prefix_resolutions(): the prefix population is printed on every run with its
resolution kind (decorated vs space-ambiguous), turning the matcher docstring's
"prompt to read the two lists" into a measured census. (3) The stale "other 141 steps"
figure in the KNOWN FALSE POSITIVE section is date-stamped (226 step lines,
2026-11-08).

Self-test grew 10 -> 15 cases, and the first run FAILED against my own helper: the
canonical decorated spelling carries a space before the paren, so a lab+"(" test
missed it -- the case caught the bug before any commit, and the census now measures
1 decorated / 2 space-ambiguous. A three-mutation probe (un-anchor the extractor,
empty the census, collapse the decorated kind) killed all three. Receipts:
check-gate-runners live RC=0 with the census printed; completeness live unchanged
OK; drift 0 items; wired census unchanged at 103 of 105.

Honest limits: the census is visibility, not enforcement -- a word-boundary
false-resolve ("feature registry" -> "feature registry parity") still resolves green,
because the decorator rule exists for real decorators and tightening it means
deleting two loose needles, which would empty two rows' check.sh runner lists --
whether load_gates accepts a runnerless gate is unmeasured, so the tightening is
recorded as a candidate, not done. The comment-phantom shape is closed by
construction but had zero live instances; its value is that it cannot happen, not
that it did. Docker daemon still down (probed r136): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. One tooling lesson recorded
mid-round: a JS String.replace whose replacement text contains `$'` expands to the
rest of the file -- the first patch attempt corrupted its own in-memory buffer and
was caught by the occurrence-count assertion before any write; the fix is the
replacement-function form. The alliance (132 cases) grades the wired gate; the census
line itself is graded only by this checker's own self-test.

### Round 145 (2026-11-08) -- the loose needles spelled exactly; the decorator census measured to empty

r144 recorded a candidate and named its blocker: the two word-boundary needles
("feature registry" -> "feature registry parity", "windows config" -> "windows config
drift") and the true decorator ("no-raw-params" -> "no-raw-params (ADR #7 Phase 4)")
are redundant loose spellings, but deleting them would empty two rows' check.sh
runner lists and whether load_gates accepts a runnerless gate was unmeasured. The
probe answered the question differently: deleting was the wrong shape altogether --
the dedicated rows each carry a ci declaration (dev-ci.yml#static-gates) and the
roster's own founding sin was UNDER-claiming ("a reader checking the roster
concludes the gate has no CI runner"), so removing the only check.sh claim of a
required gate would re-commit that sin. The correct fix is re-spelling: each row
now names the exact step that runs it (af63f36e4; gates.json textual edits at the
multi-line anchors, never re-serialized). The no-raw-params row keeps its two exact
siblings ("no-raw-params falsification", "no-raw-params self-test") and gains the
exact decorated spelling; the cross-row duplication with the 2026-09-29
local-matrix catch-all rows is honest -- one step really does back two rows.

The census r144 added now prints EMPTY on the live tree (checked 150 gates against
182 CI steps and 226 check.sh steps; every declared runner resolves; the
decorator-prefix note line is gone). The decorator rule in resolves() is retained
purely defensively and the checker docstring says so, dated. Self-test unchanged
at 15 cases (it tests the matcher, not the data); completeness OK; drift 0 items;
wired census unchanged at 103 of 105. The drift note's informational-5 is
unaffected -- all five remain classified in classified_check_sh_steps (r143).

Honest limits: the fix is data, not enforcement -- nothing in the checkers FORBIDS
a future loose needle; a new row spelling a step loosely will re-populate the
census and that is the designed outcome (visibility first, roster hygiene as a
follow-up decision each time). The cross-row duplicate declarations are counted by
nothing: no checker today reds on two rows declaring the same runner, and whether
that deserves a finding class is unmeasured and unrecorded as a candidate until
someone measures how many duplicates exist (this round made three, all defensible).
load_gates' acceptance of an empty check.sh list remains unmeasured -- the question
mooted for these rows, not answered in general. Docker daemon still down (r136
probe): the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap.

### Round 146 (2026-11-08) -- duplicate runner declarations measured (7) and made visible

r145 recorded that nothing counts two gates declaring the same runner and left the
population unmeasured. Measured (target/probe-r146-dups.py): seven cross-row
duplicates on the check.sh axis, zero on the ci axis, zero repeats within a single
row. Six of the seven pair a dedicated row with a 2026-09-29 batch row
(local-matrix-checkers x2, local-matrix-unlisted-gates x2,
checker-selftest-companions x2) -- the batch rows were added precisely to give
unrowed steps a row, so the overlap is the batch shape working as designed; the
seventh ("core size ratchet" <- core-size + core-size-ratchet) is
dedicated-vs-dedicated, plausibly one step enforcing two gates. The census now
prints all seven with their declaring ids on every live run (1dcf2b46d, self-test
15 -> 19 cases, three-mutation probe killed 3/3), and the docstring date-stamps the
population. Also closed the unknown r145 registered: load_gates REJECTS an empty
needles list ("must be a non-empty list of non-empty strings",
verify-ci-docs-drift.py load_gates), so r145's rejected deletion shape would have
been fail-closed rejected anyway -- the re-spelling was the only viable fix, now
proven rather than assumed.

Honest limits: the census is visibility, not enforcement -- a future duplicate
remains green, and the batch-vs-dedicated overlaps are left in place because
removing them would be a semantic judgment the checkers cannot verify (whether a
batch row's identity survives pruning is not a property any script can test). The
dedicated-vs-dedicated pair (core size ratchet) is classified plausible, not
proven: confirming it would mean reading what the step actually enforces against
what each gate claims, which no checker models -- recorded as a candidate for a
round that can spend its budget on reading. The intra-row repeat shape is
unrepresented by the census (measured zero; a repeat says nothing new). load_gates
' rejection of an empty list was read from the validation branch, not probed with
a live mutation of the manifest -- the code path is unambiguous (`not needles`),
but the honest evidence is one grep, not an execution. Docker daemon still down
(r136 probe): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.

### Round 147 (2026-11-08) -- two rows for one gate: the core-size merge

r146 classified the core-size/core-size-ratchet duplicate "plausible, not proven" and
recorded that proving it needed a round that reads. Read: they were TWO ROWS FOR ONE
GATE. core-size-ratchet (2026-10-03, Phase 3 P3.4) is the real ratchet row -- both
check.sh needles, the full ADR-67 two-budget rationale. core-size (2026-10-05,
706d328e4) was added with the premise "this step has been in check.sh with a full
rationale and NO gates.json record" -- false on its face, this row predates it by two
days; notes.md:1719 gives the real trigger, a CI-coverage census counting rostered
gates without ci coverage, so the row split one gate across two records by axis
accident. Merged (516e3ba30): the surviving core-size-ratchet row now carries the ci
step claim "Core size ratchet" and the enforced self_test field (verify-gate-
completeness.py:283 validates that field, so the move keeps a checked claim, not
prose); the deleted row's false premise is refuted in the survivor's _note. Roster
150 -> 149. The r146 census now reads six pairs, and its docstring bullet was
re-written the same day rather than left describing a tree that no longer exists.
Also upgraded the r146 limits entry: the load_gates empty-needles rejection is now
execution-proven (a live single-needle probe produced the exact "must be a non-empty
list of non-empty strings" error and exit != 0), not merely read off the branch.

Honest limits: two tooling incidents in this round's own editing, both caught and
corrected before commit but worth recording. (1) A scoped-replace helper rebased
every call on the ORIGINAL slice, so only the last of three row edits landed; the
bug was invisible to JSON validation (the file stayed valid) and was caught by
INSPECTING the merged row, which is why inspection, not just parse-validate, is the
check for data edits. (2) Merge note text with raw double quotes was written before
validation ran, so one invalid-JSON write reached disk for the span of one tool
call; the repair was immediate and byte-verified, but the guard order was wrong --
validate the in-memory string, THEN write. The four local-matrix and two
checker-selftest-companions overlaps remain by design and are not defects (one step
legitimately backs a batch row and its own row). The historical tables in
agent-gates.md and plans/_active/notes.md that list `core-size` are dated
measurement snapshots and were left as records, not updated to the new shape. The
load_gates probe mutated the real manifest in place rather than a sandbox copy,
because drift exposes no --root; that is only defensible with the count-guarded
anchor, try/finally restore, and byte-exact restore check that all ran. Docker
daemon still down (r136): E2E / llvm-cov / nextest-junit receipts remain PG-gated.

### Round 148 (2026-11-08) -- the ci axis's third loose direction: step-job containment

Premise-audit arc, measured first. (1) Probed whether job names are verified for the
68 rows that declare a workflow+job with no steps: MOOTED -- drift's dangling_ci_refs
already resolves every active row's ci.job against the parsed workflow
(verify-ci-docs-drift.py:326); an honest negative. (2) Classified the six live
duplicate pairs by birth via git archaeology at the batch rows' creation commits
(0d8e90286, 326a44c7d, 94de1fcb3, all 2026-09-30): NONE were born-duplicative. Four
became duplicates when r145's exact re-spells brought the dedicated rows up to
spellings the batch rows had held all along; two when a later needle addition landed
on both rows at once. The batch claims are truthful inventories -- no pruning; the
r146 census stands as designed. (3) The real find: drift verifies job EXISTENCE,
cgr matched declared steps against the WHOLE workflow file -- so a step present in
dev-ci.yml but under a DIFFERENT job than the row declares passed both checkers. The
promise "this gate runs in job X via step Y" had no reader. Measured before wiring:
63 declared steps across 18 parsed jobs, ZERO misfiled -- latent, not live. Fixed
(662d663f6): workflow_job_steps() parses per-job step names (list items only; a
job-level `name:` is metadata, not a step); gate_findings resolves each row's ci
steps against ITS OWN job and reports an unparsed job as a ci-job finding; a row
naming any workflow other than dev-ci.yml is REFUSED (exit 2) rather than silently
resolved against the wrong file (all 116 ci-bearing rows name dev-ci.yml today).
Self-test 25 -> 25 cases (2 fixtures reworked, 7 added); four-mutation probe killed
4/4 after one survivor exposed that the parser fixture never exercised the cur
guard -- a stray `- name:` between `jobs:` and the first job key is now the
fixture.

Honest limits: two tooling facts recorded because they were mine. The mutation
probe's text-mode restore converted the checker file to CRLF on disk (the §7.3
benign pattern -- git normalized at commit and post-commit hashes match,
c67de54f...), but the CAUSE is my probe tooling using text-mode open for the
restore path; binary mode is the fix and is not yet applied to the scratch
scripts. The parser is regex-shaped to this workflow's layout (two-space job keys,
list-item names): block scalars or YAML anchors would mis-parse, and the evidence
that the shape holds is 18/18 jobs and 182/182 step names parsed from the ONE file
the checker reads -- not a general YAML parser claim. The ci-job finding overlaps
drift's dangling_ci_refs deliberately (same defect class from two checkers; both
were green, neither covered containment). The refusal for non-devci workflows is
latent with zero live instances. Historical tables listing `core-size` (r147) and
the six-pair census notes remain dated records, untouched. Docker daemon still
down (r136): E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap.

### Round 149 (2026-11-08) -- the collision census: the ambiguity job-scoping removes, measured

Three measurements closed out r148's loose ends. (1) The recorded candidate: parse
dev-ci.yml per job and count step names spanning jobs -- FOUR of 171 distinct names
("Install system dependencies (Linux)" and "Prepare frontend dist stubs for Tauri
macro" in five jobs each, "Install cargo-nextest" in three, "Install UI
dependencies" in two). Shared setup, all legitimate -- but these are exactly the
names under which the old whole-file matcher could resolve a misfiled step, so the
r148 rationale is now a measured fact, date-stamped in the checker docstring, and
the population is a live census line in check-gate-runners.py (505e0c833, self-test
25 -> 27 cases, two-mutation probe killed 2/2). (2) Parser cross-check: drift's
workflow_jobs() and the new workflow_job_steps() agree 18/18 on dev-ci.yml -- with
one latent divergence recorded, not fixed: drift's job regex is lowercase-only
([a-z0-9][a-z0-9_-]*), mine case-insensitive. GitHub accepts uppercase job ids, so
a future uppercase job would be invisible to drift (false "job not defined") while
cgr parses it -- the disagreement would itself be visible, which is why no fix was
forced. (3) The r148 CRLF incident self-healed: git's commit-time normalization
rewrote the working file to LF (measured: 0 CRLF, 380 bare LF post-commit), and
the new probe (target/mutprobe5.py) opens with newline='' binary mode -- the fix
r148 recorded as "not yet applied" is applied for every probe written from here
on.

Honest limits: the collision census is informational and counts only the ONE
workflow cgr reads; a second workflow would need the reader extended (the refusal
guards this). The lowercase-only divergence in drift's parser is recorded, not
fixed -- forcing cgr's spelling onto drift would be an unrequested semantic change
to a file another checker owns, and the failure mode it guards (uppercase job id)
is itself the visible signal. The four collision names were verified as genuinely
shared setup by reading their job placement, not by running the jobs. Docker
daemon still down (r136): E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap.

### Round 150 (2026-11-08) -- the founding blind spot, closed on its last open axis

Premise audit, measured first. The label-step-job triangle had one uncovered
direction left: every existing checker iterates GATES (drift, completeness,
check-gate-runners all resolve declared -> actual), so a CI step that RUNS a
checker but belongs to no row is invisible to all of them. The audit had to be
multi-line-aware before it meant anything: a single-line `run:` parser buckets
`run: |` blocks as setup, and dev-ci.yml has 23 such blocks, 7 of them invoking
scripts. Full walk: 182 steps, 135 invoke scripts/, linkage test = a row names
the step in ci.steps, OR the script basename appears anywhere in gates.json, OR
the script runs in check.sh (where completeness enforces the claim). Result:
ZERO blind spots -- the founding sin (a runner nothing records) has no ci-edition
recurrence. The one candidate (changes/Route naming sync-dev-files.mjs) is a
COMMENT mentioning a website prebuild script in prose -- whole-line comment
stripping removes it, and is part of the enforced check, not a special case.

Then enforced, not just noted (d6f51fa7a): workflow_steps_with_runs() parses
steps WITH their run payloads (single-line and `|` blocks, dedent-terminated,
blank lines passing through; job-key reset intercepts most dedents),
unclaimed_ci_invocations() walks actual -> declared, and main() reports such
steps as findings alongside the declared-side ones (dual rc). Self-test 27 ->
32 cases; a five-mutation probe. One mutant SURVIVED and earned its keep:
"block capture leaks dedent" (-20 on the threshold) is intercepted on the
original fixture because a job key at 2-space resets collecting BEFORE the
block branch runs, and the live tree has no `run: |` block followed by more
8-indent step keys -- the fixture now carries a post-block `working-directory:`
key (3dea28ddb), killing it. Third fixture-strengthening of the arc (r148 F1,
r150); the pattern is stable: a mutant survives when the fixture never
exercises the guard's live shape.

Honest limits: the linkage test is by SCRIPT BASENAME -- a name collision
between a CI-invoked script and an unrelated same-named file elsewhere would
false-negative; measured 0 collisions in this tree (135 scripts all distinct)
but the checker does not prove uniqueness. Inline shell comments (`cmd #
scripts/x.py`) are NOT stripped -- only whole-line comments -- so a commented
tail on a real command line still counts as an invocation, the conservative
direction. The `uses:`-driven actions (4 steps) are outside the check entirely:
third-party actions are a supply-chain decision the Route job's own comment
documents, not a roster concern. Docker daemon still down (r136): E2E /
llvm-cov / nextest-junit receipts remain the standing PG-gated gap.

### Round 151 (2026-11-08) -- the reverse walk is now directory-wide; a probe oracle inverted

The r150 reverse walk covered dev-ci.yml only -- but the axis is CI, not one
file. Measured across all five workflow files: 146 distinct (step, script)
invocations (dev-ci 135, release 8, docker-digest-drift 2, website 1, android
0), ZERO unrecorded -- with one legitimate exemption: website.yml#Deploy runs
scripts/wrangler-deploy.sh, which is deploy tooling, not a gate (it reads
CLOUDFLARE_API_TOKEN and exits 1 without it, wrangler-deploy.sh:52-70). Enforced
(cab4b5a30): main() now walks every .yml/.yaml in .github/workflows (non-
recursive, so attic/ is out -- GitHub does not run nested workflows), findings
carry the file name, and TOOLING_SCRIPTS holds the exemptions as an EXPLICIT
dated constant whose comment must name the script's reader. Self-test 32 -> 33
cases (the exemption case), six-mutant probe 6/6 KILLED, live OK line reports
both the file count and the exemption count so a narrowed walk is visible.

The incident is probe tooling, and it cut both ways: the first live-oracle
mutation probe reported walk-restriction and file-count mutants as SURVIVED
when a manual run proved both instantly detectable -- the oracle treated an
UNCHANGED live contract as a kill, inverting the meaning of the survivor list.
Corrected in the same round (kill = expected contract ABSENT under mutation);
6/6. Recorded because a probe that can false-survive also, on another day,
false-kills: the oracle's direction is part of the result, and this round's
SURVIVED lines were wrong in the reassuring direction, which is the worst one.

Honest limits: TOOLING_SCRIPTS is manual policy -- nothing prevents a lazy add
that silences a real checker by name; the defenses are the dated reader-naming
comment and the exemption count in the OK line, neither of which judges
WHETHER an addition is honest. Linkage is by script basename, so a same-named
non-checker file elsewhere would false-negative (uniqueness measured across
the 146, not enforced). Inline tail comments on real command lines still count
as invocations -- the conservative direction. A workflow whose step items the
parser misses (nonstandard indent) would silently under-report; parse parity
against raw `- name:` counts was verified per file this round by probe but is
not enforced -- that guard is the recorded candidate. Docker daemon still down
(r136): E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap.

### Round 152 (2026-11-08) -- parity enforced: a shape change can no longer silently shrink the walk

The r151 candidate is now a guard (d73fd22e1): per workflow file, the raw
`- name:` list-item count must equal the parsed step count, or check-gate-
runners REFUSES (exit 2, stderr, before any unclaimed walk runs). The threat
it closes: a workflow whose step items move to an indent the parser does not
visit would silently under-report the reverse walk -- re-arming the exact
founding blind spot the walk exists to catch. Proven end-to-end with a scratch
malformed workflow (a stray `- name:` under a 0-indent key): REFUSED with the
shape message, rc 2; scratch removed, tree clean. Self-test 33 -> 36 cases;
six-mutant probe 6/6 KILLED; live walk green on all five real files.

Three tooling incidents, all mine, all recorded because two of them touched
the working tree. (1) The parity patch itself authored an unterminated string
literal -- caught by py_compile before any test ran; a one-anchor repair. The
r147 lesson (inspect data edits, not just parse-validate) now has a code-side
sibling: compile after structural patches. (2) The first mutation probe died
MID-MUTATION with a transient Windows OSError (Errno 22) and its finally-
restore died the same way, leaving the checker MUTATED on disk (the
tooling-exemption mutant live). Caught on the next call by line counts,
reversed by inverse patch, verified by self-test + diff-vs-HEAD (exactly the
31 parity insertions). The probe now retries writes with backoff and verifies
every write by read-back. This is the most dangerous probe failure mode: the
next round would have inherited a subtly wrong checker as its baseline. (3) An
apostrophe in a commit subject broke the bash -c quoting (rc 2, nothing
committed); retried apostrophe-free.

Honest limits: parity proves COVERAGE of the walk, not correctness of capture
-- a step the parser visits but mis-parses (trailing YAML on a name) passes
parity; the refusal message points at extending the parser, the resolution is
manual. The wiring on the REFUSAL path is proven by the scratch run; the
passing direction is exercised by every live run (five real files), so both
directions have live evidence. Inline tail comments still count as invocations
(conservative, r150); TOOLING_SCRIPTS remains manual policy (r151). Docker
daemon still down (r136): E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap.

### Round 153 (2026-11-08) -- self_test commands must resolve; probe anchors extracted, never re-typed

Measured first: 9 of 149 rows carry a self_test field, each naming exactly one
script token, and ZERO of the 9 paths are missing today -- but nothing
enforced it: a renamed or deleted script would leave the roster pointing at a
ghost command that polices nothing. Enforced (04374c8a1): every script token
in a row's self_test must resolve as a file, else a finding and rc 1; the
existence predicate is injected, so the self-test stays pure (no tree
touching); the OK line gains a census (9 resolve). Self-test 36 -> 39 cases;
seven mutants killed across two probe runs; live green; the Docker daemon was
re-probed and is still down, so the r136 PG-gated receipt gap stands.

Two patch-lesson incidents, both caught by the guards built for exactly this.
(1) The main-tail anchor assumed `if rc: return rc` on one line; the count
assertion refused to fire the patch and the file was left untouched -- the
assert-then-abort discipline means a wrong anchor costs nothing but a retry.
(2) The mutation probe crashed on a hand-escaped regex anchor (0 matches,
backslash escaping wrong) -- the finally-restore held, but five mutants went
unproven until a second run with anchors EXTRACTED from the target file
itself. That is the rule now, after two failures with the same shape: probe
anchors are read from the file under test, never re-typed from memory -- a
probe whose anchor is a guess tests a fantasy. The probe debt was settled
post-commit (7/7 total); the committed file was verified byte-identical to
HEAD after restore.

Honest limits: the resolver checks the script PATH, not the command's
semantics -- wrong flags or a renamed subcommand still pass (flag-level truth
is the runner's problem; wiring is verified by completeness and wired). The
failing-path rc wiring is inspection-verified -- a live demo would need a
missing tracked script, deliberately not staged; the function level is
fixture-proven and the passing direction is live-proven every run (9 resolve).
self_test exists on 9 rows by design; the other 140 rows carry no self_test
field, and the checker-level self-test census is wired's job (103 of 105 in
scope), not this one's.

### Round 154 (2026-11-08) -- the register itself is now policed: register-hygiene joins the census

The round log in this file -- the campaign's durable record, one entry per round --
was validated by nothing. A malformed heading, a numbering gap, or a lost
honest-limits paragraph would have been invisible forever: every other artifact in
the repo gained a gate, and the audit's own memory was the artifact none of them
covered. New scripts/check-register-hygiene.py (12 self-test cases, pure): every
`### Round` heading must be a full entry (number, ISO date, either separator,
non-empty title) or the named `Round N, addendum` appendix; numbers strictly
consecutive with no duplicates; bodies non-empty; the limits marker required from
a measured floor on; the file ends with a newline. Wired with two check.sh steps,
a required gates.json row (ci.steps claims the two dev-ci.yml#static-gates steps,
which were added alongside it), and a self_test field -- 150 gates.
Measuring before wiring changed the design: the log is far older and stranger than
the planned checker assumed. It runs 51-153 (103 entries, zero gaps), not 144-153,
because the first full-shape scan was regex-blind to the em-dash separator used
through r143 -- the exact undercount shape r153 closed elsewhere. Both separators
are accepted (the glyph is style, not an invariant); one dateless addendum is
exempt by name; the limits convention has a measured floor at 114 (51, 53-60, 99,
113 predate it; history is recorded, not rewritten). One integration surprise,
measured rather than guessed: census_carriers() derives from git ls-files, so an
untracked new checker reads as a census non-carrier until committed -- the
sabotage self-test reddened exactly so and went green at commit 13b09af86 with no
code change.

Honest limits: this is a SHAPE checker, not a content checker -- a well-shaped lie
passes: an entry can be perfectly consecutive, dated, and limits-carrying while
its body misstates what its commit actually did; nothing here proves entries
correspond to reality. The pre-51 consolidated register is exempt by design, so
its sector headings are unpoliced. The addendum exemption and the r114 limits
floor are measured facts, not proven boundaries: a future dateless non-addendum
appendix, or a new entry styled like the pre-floor ones, would need those
exemptions widened by hand. The checker grades the register at HEAD; it cannot
prove CI actually ran the new dev-ci steps -- that claim rests on the same
step-name wiring every other row rests on.

### Round 155 (2026-11-08) -- one job grammar across the two CI gates: drift aligned to the containment gate

check-gate-runners.py parses workflow job IDs case-insensitively; verify-ci-docs-drift.py
parsed them lowercase-only. The divergence was inert on the current tree (every job
ID is kebab-case lowercase) but was a loaded trap in the false-positive direction:
a future job like DeploySite would be visible to the containment gate, invisible to
drift's workflow extraction (workflow_jobs AND job_coe_from_text -- both sites
shared the lowercase pattern), and unrecordable in the docs (KUBE_TOKEN and both
Job Matrix row regexes also rejected capitals) -- so the truthful manifest would
have failed the dangling ci.job check and the docs could not have satisfied the
checker by any edit. Aligned 2026-11-08: the two workflow-side extractors now use
check-gate-runners.py's grammar verbatim, and the three doc-side job-token regexes
accept capitals and underscores; workflow FILENAMES keep their lowercase .yml
vocabulary (WORKFLOW_TOKEN unchanged). Proven neutral on the live tree: drift
self-test grew six cases (caps/underscore job found, doc tokens record them, full
matrix row keeps its Blocks cell, dotted filename stays invisible) and all pass;
drift live still reports 0 items; the containment gate is untouched.

Honest limits: neutrality is proven only for the CURRENT tree -- the widened
regexes extract more from docs in principle, and a doc cell containing a backticked
capitalized token that is NOT a job ID would now be picked up as one (none exists
today; measured by the 0-item live run). The alignment is by source-code identity
of the character class, not by a shared constant: the two gates still carry two
copies of the grammar, so a future grammar change can rot one side silently -- the
r75/r76 vocabulary lesson argues for a shared definition no round has yet spent.
The CircleCI and on:-trigger negative controls still pass, but no case pins the
underscore-leading edge of the new class, and drift's self-test remains scoped to
the classifiers it names -- the full scan() is still untested, as its docstring has
said since it was written.

### Round 156 (2026-11-09) -- the shared job grammar is now a graded fact, not two quiet copies

R155 aligned the two CI gates' job grammars by editing both, and its honest-limits
paragraph named the residue: identity of character class is not identity of
definition, so a future grammar change could rot one side silently -- the exact
failure r75/r76 closed for checker NAMES. That lesson's mechanism is now applied
to the job grammar: verify-ci-docs-drift.py's self-test carries a source witness
that reads scripts/check-gate-runners.py and its own file and pins the counts of
the shared literal -- declared exactly once on the containment side, applied at
exactly both of drift's job extractors (workflow_jobs and job_coe_from_text).
Either side changing alone reddens the self-test; a consistent change to both
forces editing the witness too, which is the single-deliberate-edit shape the
checker's own header has demanded since the staged-tree rewrite. The witness
literal carries a doubled backslash so it cannot count itself. Self-test all
green, drift live still 0 items, the containment gate untouched.

Honest limits: the witness pins EXISTENCE and COUNT of the literal, not its
position -- reordering the two extractors or duplicating the pattern inside a
comment on a counted line would move the count and be caught, but a THIRD
extractor added without the grammar would not (the count stays 2 and the new
site stays lowercase-only, the r155 trap in miniature). The grammar itself is
still two copies rather than one shared constant: the witness makes silent rot
impossible, but the DRY version -- one imported definition -- remains unspent,
and importing across gates is a structural change this round deliberately did
not make. The witness also hardcodes the file paths; a rename of either gate
reddens the self-test until the witness is updated, which is a cost accepted
knowingly (a renamed gate should touch its alliance, per r74).

### Round 157 (2026-11-09) -- the register-hygiene gate's fire direction, mutation-graded

R154 wired check-register-hygiene.py into the census but never ran the LIVE
mutation survey against it -- the graded cases in check.sh are not the survey, and
a new checker whose cases never exercise its guard's live shape would sail through
self-tests while dying against real input (the r148 lesson, checker-shaped). The
survey was run as a bounded slice, --skip 23 --limit 1 of 110 censused, and the
census's chosen mutable target -- register_findings, the pure classifier -- was
gutted via the AST mechanism and the staged self-test re-run. Receipt: KILLED,
exit 0 -> 1, 0 SURVIVED, 0 RELOCATION-SENSITIVE, 0 NO MUTATABLE, 0 PATH ALREADY
RED. The tree came back clean (the survey's own writethrough banner reports no
leak). The kill means the 12 inline fixtures genuinely pin the classifier's
contract: the finding list IS the behavior, not decoration.

Honest limits: the census mutates the pure classifier ONLY -- main()'s CLI
behavior (the REFUSED exit 2 on a missing register, the --quiet form) and
build_cases()'s fixture table are not mutation-graded, so a regression that
breaks only the CLI shell would pass the survey and surface only through a real
run. The kill proves the fixture set notices a GUTTED detector; it does not prove
the detector catches every malformation class a future register could invent --
that remains the shape-checker limit recorded in r154. The slice summary itself
discloses its boundedness (skip=23 limit=1 of 110), so this receipt must not be
read as a full-census verdict; the other 109 rows carry whatever grades they
carried at their last measurement.

### Round 158 (2026-11-09) -- the register-hygiene CLI shell is graded, not just its classifier

R157 recorded that only the pure classifier was mutation-graded; main()'s shell --
the REFUSED exit 2 on a missing register, exit 1 with named findings, the OK line,
the --quiet form -- was graded by nothing. main() is now parameterized (argv and
register_path default to the real values) and the self-test runs four CLI-shell
cases against temp files OUTSIDE the repo tree: missing register must exit 2 with
a REFUSED line on stderr; a gapped register must exit 1 naming the finding; a
clean one must exit 0 with the OK line; --quiet must stay exit 0 and print
nothing. The graded surface grew from 12 classifier cases to 12 + 4, and the
cases earned their keep immediately: the first fixture draft carried doubled
backslash-n escapes (no real newlines -- the shell cases caught their own author)
and one expected-count was wrong before it was ever committed. Self-test green,
live grade unchanged (107 entries), sabotage self-test 132, containment gate 10
self_test commands resolve.

Honest limits: these are SELF-TEST cases, not mutation grades -- the census's
Python mutator still picks the pure classifier only, so a regression that breaks
ONLY the shell (say, swallowing the exit code) would be caught by these cases
running in check.sh but not by the survey. The parameterization is the smallest
defaults-preserving change; the REGISTER constant is still a module global used
as the default, so a test that forgot to pass register_path would grade the real
register -- none does, and the OK line reports the case split (12 + 4) so the
surface cannot silently shrink. Temp files are outside the tree; the tree-clean
claim in the OK line is about the repo, not the filesystem at large.

### Round 159 (2026-11-09) -- the census premise audited with dates: batch-first, re-claimed later, pruned

R146 classified the six batch-vs-dedicated overlaps as "the batch shape working as
designed" from a MEASUREMENT, and its honest limits called the premise untested --
"the batch rows were added precisely to give unrowed steps a row" was asserted, not
read. Read it per pair, with git as the witness: every batch claim (2026-09-30:
326a44c7db, 0d8e902866, 8bc0c5d505) was the FIRST claim on its label -- the steps
were genuinely unrowed at batch time, so the premise HOLDS for all six -- and every
dedicated row RE-CLAIMED its label later, deliberately: rust-clippy on 2026-10-18
(ca463447d6, runner-name match), release-version and updater-signature on
2026-10-24 (07c5724b4b, the scoped-reads repoint), feature-registry, no-raw-params
and windows-config on 2026-11-08 (af63f36e48, exact decorator-run names). Each
re-claim made the batch-side claim a provable duplicate: two rows for one label,
the core-size shape, minus the false premise. Pruned all six from the three batch
rows (158 -> 152 declared labels), each batch note carrying the dated audit; the
dedicated rows keep sole ownership, completeness still names every step, and the
census now reads ZERO labels declared by more than one gate.

Honest limits: the premise-audit is a register fact, not a checker-graded one --
nothing prevents a future re-claim from recreating a duplicate (the census would
make it VISIBLE again, which is all r146 promised). The pruning removes labels,
not rows; whether a batch row's IDENTITY survives is still not a script-checkable
property (r146's limit stands) -- the three rows keep their notes and their
remaining labels, but if a future round finds one of them empty, the note-only
remnant is a judgment call this audit does not model. The first-claim evidence is
membership in git blob history, walked over all 198 commits that touched
gates.json -- a row could in principle have carried a label under different
spelling that the exact-string walk misses. Docker daemon still down (probed
this round): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.

### Round 160 (2026-11-09) -- the duplicate census goes fail-closed; and a shared-index sweep, measured

r159 left the census as visibility and named the gap: nothing prevented a future
re-claim. The check.sh axis now FAILS CLOSED: duplicate_report(axis, dups) is a
pure (is_finding, lines) helper -- check.sh duplicates are a finding with exit 1,
the ci axis stays a note (shared setup repeats across jobs by design) -- and main
blocks with the core-size-shaped guidance. The r146 hesitation ("known overlaps
would fail-closed falsely") is dead: r159 audited the batch premise with dates and
pruned all six, so zero is the measured steady state and any duplicate is a NEW
ownership ambiguity. Grading: self-test 39 -> 41 (the helper is graded pure: one
case pins the fail-closed report shape, one pins the ci note), live rc=0 with the
OK line, and a red-side probe on the working tree -- a duplicate label injected
into windows-config, cgr live -> exit 1 with the finding block, then restored
byte-identical (git hash-object equal to HEAD) -- so the exit path is proven both
ways, not just compiled.

Honest limits: cgr's main() remains unparameterized, so the rc wiring itself is
exit-proven only by the injection probe, not by a graded case -- the same limit
r158 closed for the register-hygiene shell, here still open. THE INCIDENT WORTH
NAMING: the checker edit was committed as 5fe61631b by a CONCURRENT session that
swept the working-tree copy under its own pathspec -- the section-7.3 hazard
verbatim. Verified before recording: the commit contains exactly one file,
+40/-5, byte-for-byte the intended change (self-test 41 green against the
committed tree, subject and content coherent), so no revert is needed; but the
commit is NOT this session's line, and a sweep that had caught a HALF-finished
edit would have committed a broken checker silently. The defense the protocol
already prescribes -- inspect paths immediately before naming them, and read
git show --stat after every commit -- is what caught this one. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain
the standing PG-gated gap.

### Round 161 (2026-11-09) -- the gate-runners exit contract is one named, graded function

R160 proved the rc wiring by injection probe and named the residue: no case
graded it. The four scattered `rc = 1` assignments are now one pure function,
gate_exit(has_unresolved, has_unclaimed, has_st_missing, has_dup_labels) -- any
one finding class alone fails the gate, all empty is the only zero -- and main
computes its rc from the four booleans after the (unchanged) report blocks.
Three cases grade the contract directly (unresolved alone -> 1, duplicate-label
alone -> 1, none -> 0), self-test 41 -> 44, live rc=0 with the OK line. A side
benefit the census makes concrete: gate_exit is pure and censused, so the next
survey run will mutation-grade it -- gutting it to return 0 always or 1 always
both redden, which the four scattered assignments could never offer.

Honest limits: the helper grades the CONTRACT (the boolean map), not main()'s
application of it -- a regression that computed the booleans wrong (say, passing
findings where dup_finding belongs) would still need the injection probe, since
main() remains unparameterized; parameterizing it is the bigger change this
round again did not spend (cgr reads the manifest, the roster, five workflow
files and the tooling-script set, so a faithful main(argv, paths) signature is a
round of its own). The case list pins three of the eight boolean combinations;
the remaining five are covered by the contract's symmetry but not individually
asserted. Also recorded: the r160 sweep commit (5fe61631b) was this change's
precondition -- its working-tree copy is what r161 edited, and the round kept
the edit-to-commit window tight (one call, porcelain inspected in the same
chain) per the section-7.3 lesson. Docker daemon still down (probed r159): the
E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated gap.

### Round 162 (2026-11-09) -- three fresh mutation receipts, and the survey's one-target rule named

R161 predicted the next survey run would mutation-grade gate_exit. Ran the slices
that would do it -- cgr (skip 11), register-hygiene (skip 23, first graded r157),
drift (skip 38) -- and all three came back KILLED with zero survivors, zero
RELOCATION-SENSITIVE, zero PATH ALREADY RED, trees restored clean. But the
prediction was WRONG in mechanism, and the correction is the finding: the survey
mutates only the FIRST candidate function per checker ("enough to answer can this
self-test fail", the r67-era budget decision) -- cgr's first candidate is
resolves, not gate_exit; drift's is load_gates; register-hygiene's is
register_findings. So gate_exit, duplicate_report and cli_shell_cases are NOT
mutation-graded and never will be under the first-candidate rule, however many
slices run -- they are graded by their self-test CASE lists (44; 12+4; 41+6)
behaviorally, which is a different and weaker guarantee.

Honest limits: the receipts are slices, not the full 110-row census (the other
107 rows carry their last-measured grades). The one-target rule means "mutation-
graded" is a per-CHECKER property, not a per-function one -- r157's entry
"register_findings, the pure classifier" was the first candidate too, which the
entry did not say; the correction lives here, not by editing r157. A function
EARLIER in a file than the current first candidate would change who gets graded
-- nothing polices candidate order, so a refactor that hoists a trivial function
above gate_exit would silently demote what the survey grades. Whether every
checker's FIRST candidate is also its MOST IMPORTANT pure function is a
coincidence the census does not audit; today it happens to hold for all three
graded checkers. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap.

### Round 163 (2026-11-09) -- the gate-runners shell is graded end to end, and a limit re-read

R160 and r161 both recorded "main() remains unparameterized" as cgr's residue.
Re-read for this round's spend: that was WRONG -- main has taken --root since
before r146 (argparse, default "."), so the shell was parameterized all along;
what was missing was any case exercising it. Four callable self-test cases now
run main() end to end against a mini-repo OUTSIDE the tree (gates.json, check.sh,
an empty dev-ci.yml; sys.argv patched, stdout AND stderr captured): a clean
fixture exits 0 with the OK line; an unresolved label exits 1; a duplicate
check.sh label exits 1 with the fail-closed block (r160's wiring, now graded by
a case instead of only by the injection probe); a starved corpus (no dev-ci.yml)
exits 2 with the REFUSED line on stderr. Self-test 44 -> 48, the OK line now
says "incl. 4 shell cases; no repo files touched", live rc=0, completeness and
drift unchanged.

Honest limits: the fixture is MINIMAL -- one row, one step, an empty workflow --
so the shell is graded on the four exits, not on every report block (the ci-axis
note, the decorator-prefix note and the collision note run only against the real
tree, which the live step covers). The argv patch is save/restore in a finally,
but a case that raised INSIDE main() before the finally would leak -- none does,
and the eager case runner would surface it as a FAIL. The wrong-workflow REFUSED
branch (a gate naming a non-dev-ci workflow) is still only read, not graded --
the fixture builder would need a second workflow file to reach it; recorded
rather than pretended. The r162 correction stands: main() was never
unparameterized, the r160/r161 entries said so from not having read main's
head -- the register records the correction, it does not edit them. Docker
daemon still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap.

### Round 164 (2026-11-09) -- the last read-only REFUSED branch is graded

R163 left the wrong-workflow REFUSED branch as read-only: a gate naming a
non-dev-ci workflow would hit "this checker resolves CI claims against
dev-ci.yml only" and exit 2, but no case reached it. The fixture builder now
stages a nightly.yml beside dev-ci.yml, and a fifth shell case runs main() with
a row whose ci.workflow names it -- exit 2, REFUSED in the captured streams.
Self-test 48 -> 49 (5 shell cases), live rc=0, completeness and drift unchanged.
Also read ahead for the next shell-grading candidate: verify-ci-docs-drift.py's
main has --report-only / --verbose / --self-test but NO --root -- its paths
(GATES_MANIFEST, DOCS, WORKFLOWS_DIR) are module constants, so grading its shell
end to end needs real parameterization first, a round of its own.

Honest limits: the case grades the BRANCH's exit and refusal line, not the
downstream shape (a gate naming nightly.yml with steps would still refuse
before any resolution -- the branch fires on the workflow NAME alone, by
design, and the case pins exactly that). The fixture builder now writes a
nightly.yml unconditionally, so every shell case runs with two workflow files
present -- harmless (the empty nightly parses to zero jobs) but worth saying:
the "walked" count in the mini-repo summary is 2, not 1. The drift
parameterization noted above is the remaining named debt in the shell-grading
arc (register-hygiene r158, cgr r163-r164, drift unspent). Docker daemon still
down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap.

### Round 165 (2026-11-09) -- the DRY-grammar debt closed by decision: two copies and a witness, deliberately

R155 and r156 both named the same unspent debt: the job grammar exists as two
copies plus a source witness, and "the DRY version -- one imported definition --
remains deliberately unspent." Spent the reading this debt deserved, measured
three facts, and decided to KEEP the two copies. (1) The relocation hazard I
assumed is wrong: build_temp_root junctions every top-level entry and makes REAL
copies of the scripts/ overlay, so a sibling import WOULD survive the survey's
staging -- imports are viable here. (2) No checker imports a sibling today
(grep over scripts/*.py: zero) -- the repo's established cross-checker
vocabulary is source witnesses, the r76 name-convention case and the r156
grammar witness, both relocation-safe by construction. (3) The difference that
decides it: a witness DETECTS divergence after the fact; an import PREVENTS it
-- but a shared module couples two REQUIRED gates' failure modes (one syntax
error in the shared file reds both, in check.sh and dev-ci at once), and moves
the grammar outside every mutation target (ci_grammar.py would carry no
self-test; the survey grades checkers, not data modules).

Decision: two copies + the r156 witness stays. Revisit only on a THIRD consumer
-- three copies of one grammar tip the scales from redundancy to rot risk, and
a shared module would then earn its coupling. If that round comes, it must also
re-pin drift's witness as an IMPORT witness (assert the from-line in both
files) or retire it knowingly.

Honest limits: this is a decision entry -- no code changed, and the decision is
enforced by nothing (a future round can re-litigate it; the three-consumer
trigger is a judgment line, not a checker). The coupling argument is a design
judgment, not a measured failure -- no shared-module incident has ever occurred
here to measure. The staging fact came from reading build_temp_root and
OVERLAY_ROOTS, not from running a staged import -- the mechanism is unambiguous
(the whole scripts tree is copied) but the claim has not been executed. Docker
daemon still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap.

### Round 166 (2026-11-09) -- the shell cases caught a real bug before a fixture ever graded red: root= was silently half-applied

Spent the drift parameterization round. refactor: the nine path constants
collapsed into one drift_paths(root) dict, applied to the module globals below
the import block and re-applied by main(argv, root) when a caller passes root=
-- one definition, two applications, the r163/r164 cgr pattern finally
available to drift. Then the shell cases went in, and the building of a
coherent mini-corpus caught what parameterization had been hiding: with
root= pointed at a fixture, drift STILL counted the real repository's
workflows. Three call sites bypassed the rebind -- the _live_workflows
sibling derived its root from __file__, and dangling_ci_refs' defaults plus
hook_workflow_pointers called it bare. Measured before the fix: a fixture
dev-ci.yml defining one job (alpha) had its ci.job check report "(that
workflow defines: cargo-check, cargo-clippy, cargo-nextest, changes, ...)" --
the real repo's 17 jobs. After: the fixture's 1 job. The fix is the design
_live_workflows' own header already named the better one: live_workflow_files
(now names/texts too) takes a workflows parameter, defaulting to this
repository's own .github/workflows; verify-agents-mirrors.py's
live_workflows(root) was the precedent and the header said so in so many
words. All three drift call sites now follow the rebound WORKFLOWS_DIR.

Correction owed to r165: "No checker imports a sibling today (grep over
scripts/*.py: zero)" was wrong -- the grep pattern anchored on checker-name
prefixes and missed underscore-led module names; scripts/_live_workflows.py
is imported by three gates (drift, verify-runner-claims,
verify-workflow-syntax) and its header counts six aligned implementations.
The r165 decision (two grammar copies + witness) stands on the coupling
argument, which the discovery does not touch; but the factual claim is
withdrawn, and a grep for sibling imports must match ^(from|import)
-- underscore-led module names included.

Measured shell receipts, all in one self-test run (drift, 5 callable cases):
coherent mini-corpus (1 gate alpha required/labelled with a ci mapping, 1
workflow dev-ci.yml with an on: trigger and one job, 3 doc sections, real
checklist item, hook step, empty attic/check-ui) exits 0 with "0 drift
item(s)"; inventory naming ghost.yml exits 1 with 2 items (missing workflow
file + undocumented live workflow); the same corpus under --report-only
prints both items and exits 0; omitting ci-pipeline.md exits 2 "docs not
found"; an unparseable manifest exits 2 "gate manifest invalid JSON".
Process note that belongs in the record: two of the five wants were first
pinned from a misread probe output (rc 2 where the probe printed rc 1); the
self-test's own got print caught the mispin within one run. The harness
graded its author.

Honest limits: the mini-corpus is the SMALLEST corpus that clears every
structural fail-open guard (empty gates list, empty Job Matrix, no matrix
rows, no backticked inventory tokens each exit 2 before any finding prints) --
it grades the argv/root plumbing and five exits, not the full rule surface;
the scan() composition under a large corpus is still only live-covered, the
debt r163 named for cgr's corpus scale now has the same shape here. The
survey's first-candidate-only rule (r162) is unchanged by this round: main()
itself is never a candidate, and the new cases extend main()'s shell
coverage, not any candidate's mutation surface. The r165 reopen trigger is
restated with its correction applied: a third grammar consumer still tips the
decision; sibling imports are now known to exist as vocabulary, so the
witness-vs-import argument will be argued on coupling alone. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain
the standing PG-gated gap.

### Round 167 (2026-11-09) -- gate_exit's truth table pinned exhaustively, and the mutant was killed by the spec side, not the function side

The last named debt from r161-r162 closes: gate_exit had three of sixteen
boolean combos pinned (TFFF, FFFT, FFFF) and thirteen unpinned -- including
every multi-true combo, where an AND-instead-of-OR regression would hide (an
AND-mutant passes all three original pins: FFFF stays 0, the single-true pins
stayed 0 under AND too... measured correction: TFFF under AND is 0, which the
old pin EXPECTED to be 1, so the two single-true pins did have teeth against
AND; the unpinned surface was the multi-true half, where neither pin bites).
Now: two named single-flag cases (unclaimed alone, starved alone) plus one
exhaustive case whose got side is gate_exit applied to all sixteen combos and
whose want side is the SPEC -- the any() comprehension computed independently
of the function, not a second call of it. Measured kill: monkeypatching
gate_exit to AND-semantics and re-running _self_test() fails exactly the
exhaustive case, got [0 x 15, 1] vs want [0, 1 x 15] -- the 16-value diff IS
the diagnosis. Case count 49 -> 52.

Honest limits: the kill was proven by MONKEYPATCH (rebinding the module
attribute before _self_test runs), not by sed-editing the file -- legitimate
because the case list resolves gate_exit from module globals at call time,
the same binding production uses, but the file-level mutation path (compile,
import, survey candidate blanking) is exercised by r162's machinery, not
re-proven here. The exhaustive case SUBSUMES the three original pins and the
two new singles -- the named cases are kept for failure readability, and one
could argue they are now redundant; the redundancy is the point (a named case
says what broke in its label, the table says everything at once). The
spec-side expression and gate_exit's body are still the same comparison
written twice in one file -- the r165 witness critique applies: this detects
divergence, it prevents nothing. Docker daemon still down (probed r159): the
E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated gap.

### Round 168 (2026-11-09) -- the shared rule grades itself: _live_workflows carries its own self-test, invoked by a host, not a runner

r166's parameterization made _live_workflows directly testable; this round
spent it. The module now carries self_test() -- the rule graded against a
tempdir fixture that pins BOTH extensions (the original 2026-09-29 defect was
three of six implementations globbing *.yml alone), the attic exclusion (a
.yml AND a .yml.bak under attic/ are both non-live), a subdirectory .yml
(non-live -- "not a subdirectory" is half the rule), a top-level .yml.bak
(non-live), a DIRECTORY named *.yaml (the is_file filter), and the two
empty-contract arms (empty dir, absent dir). Measured kill: monkeypatching
live_workflow_files to the historical .yml-only glob fails the self-test on
THREE findings (live set, names, texts) -- the mutant the module was written
to prevent is the mutant it now catches on its own surface.

Wiring, decided deliberately: _live_workflows.py is underscore-led and
outside verify-selftests-wired's checker scope (measured: the gate still
reads 104 of 106, unchanged), so a self-test there is invocable by no runner
-- and an uninvoked self-test is exactly the rot the wired census exists to
catch, applied to a data module. The invocation lives in drift's self-test
(one check case: the module's self_test() must return []), the same
importer-host pattern r166 used for the redirect. The other two importers
verify the rule through their own self-tests; one host is enough.

Honest limits: the kill was MONKEYPATCH-proven (module-attribute rebinding),
not file-sed-proven -- same binding the callers resolve, but the
compile/import path is r162's machinery, not re-run here. The self-test does
NOT grade the default-root arm (live_workflow_files() with no argument reads
the real repository) -- that arm is exercised by every importer's live run
but no case asserts its value, because asserting the real repo's workflow
count in the shared module would couple the rule to repo state the rule does
not own. The attic fixture tests the exclusion by GLOB POSITION only -- the
module never verifies that attic/ is where retired workflows actually go
(that contract lives in drift's retirement checks). Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap.

### Round 169 (2026-11-09) -- the shell-grading arc reaches runner-claims: root redirects the scan AND the feed, or it does not redirect at all

The r166 drift contract applied to the next arc member. verify-runner-claims'
main() took no argv and scanned a hardwired ROOT; its self-test graded the
pure classifiers (claims_in, SUPERSEDED, the feed) and never the shell. Now
main(argv, root): root redirects BOTH the scan walk (scanned_files(root)) and
the live-workflow feed (live_ci_scripts(workflows) -> the r166-parameterized
shared module), with the false-claim message's relative path computed against
the redirected root -- the one place a half-redirect would crash rather than
lie, which is why the rel line is in the diff. Three shell cases pin the exit
contract: a false claim exits 1 naming the script, a satisfied claim exits 0
with the OK line, an empty live set refuses with exit 2 (the arm whose
docstring calls an empty live set the checker's own failure mode). Self-test
13 -> 16 cases.

Measured kill: the drift bug reconstructed on this checker -- live_ci_scripts
 rebound to ignore its workflows argument and read the real repository --
fails the self-test on TWO cases (the satisfied claim reds because the
fixture's real.py is in no real workflow; the refusal case reds because the
real repository's live set is never empty). The mutant that r166 actually
found in drift cannot survive this checker's shell cases.

Honest limits: the kill is MONKEYPATCH-proven (attribute rebinding), the
file-sed path remains r162's machinery. The scanned walk's EXCLUSION table is
not re-graded by the shell cases -- the fixture is too small to have
node_modules or .git subtrees worth pruning, so SKIP_DIRS behavior is still
only covered by the live run (and one measured incident, the .tmp_ scratch
exclusion, is pinned nowhere). The claims-scan walk of the REAL repository
still happens only in the live run, as in cgr and drift: fixtures grade the
plumbing, the live run grades the corpus. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.

### Round 170 (2026-11-09) -- the shell-grading arc reaches workflow-syntax: the checker whose whole subject is "never trust a parse" gets its own shell graded

The r166/r169 contract applied to the last bare main() among the shared-rule
importers. verify-workflow-syntax' main() took no argv and fed from a
hardwired live_workflows(); now main(argv, root) with the feed redirected
(live_workflows(workflows) -> the r166-parameterized shared module) and the
finding message's relative path computed against the redirected root. Five
shell cases pin the exits: a parseable workflow exits 0 ("1 live workflow(s)
parse"); an unclosed brace exits 1 naming the file with the RUNS NOTHING
post-mortem; a jobs-less workflow exits 1 on the parsed-but-unusable shape
(this gate's actual subject -- "it parsed" is the most misleading possible
green); an EMPTY workflow file exits 1; an absent live set refuses with
exit 2. Self-test 6 -> 11 cases. One needle was pinned from the measured
message after a first guess missed: an empty file loads as NoneType, so the
complaint is "the top level is NoneType, not a mapping" -- the case now
asserts the message the checker actually prints, not the one I expected it
to.

Measured kill: the drift bug (live_workflows rebound to drop its redirect and
read the real repository) fails TWO cases -- the clean fixture reports "5
live workflow(s)" (the real repo's count) against a want of 1, and the
refusal case reports rc 0 because the real live set is never empty. The
mutant cannot half-run.

Honest limits: MONKEYPATCH kill again, file-sed remains r162's machinery. The
PyYAML-unavailable arm (check() raising SystemExit when the import fails) is
pinned NOWHERE -- the gate refuses to run rather than lying, but no case
proves that refusal, and the self-test's own skip path (return 2 when PyYAML
is absent) is equally unproven; both are import-environment-dependent and the
survey's staging always has PyYAML. The shell cases also never exercise TWO
broken workflows in one run -- the aggregate "failed = True" loop over
multiple files is live-covered, not case-covered (the real repo has 5
workflows; a corpus of 5 broken ones is a fixture nobody has needed yet).
Docker daemon still down (probed r159): the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap.

### Round 171 (2026-11-09) -- release-workflow joins the shell arc: one clean corpus that pins the redirect, six exits, and a self-inflicted rc clobber

The r166/r169/r170 contract applied to the release workflow's validator, the
checker born from the R36-11 silent-rename. validate(text, root) now threads
its root into ALL THREE evidence sources at once -- the cross-reference scan
(.github/workflows incl. attic/), the git-log dependabot evidence, and the
referenced-path existence checks -- and main(argv, root) derives release.yml's
location from the same root. The clean fixture is the round's real work: it
must satisfy every family simultaneously (v* trigger, least privilege, the
release-validate -> release-build -> release-publish needs chain, a literal
inventory loop covered by the matrix, a fatal signing guard, privilege split),
and it references scripts/fixture-only-tool.mjs -- a path that exists ONLY
under the fixture root, because a referenced path that also exists in the real
repository would not pin the redirect at all. Six shell cases: clean rc 0,
missing file rc 1 (this gate's missing-file is a FINDING, not a refusal --
unlike workflow-syntax's rc 2, a deliberate asymmetry: release.yml absent is
the R36-11 incident itself), unparseable rc 1, non-v* trigger rc 1, unbuildable
inventory ext rc 1, signing guard without exit 1 rc 1.

Measured kill: validate rebound to drop its root (read the real repository)
fails the CLEAN case -- the fixture-only path is reported missing -- and the
self-test returns 2. The mutant that half-runs against the real repo cannot
survive a corpus designed so that its cleanliness is fixture-local.

Honest limits: the round's OWN mistakes are the limits. First, a leaked loop
variable: the shell cases initially assigned to the mutation loop's rc, so the
expected rc 1 of the last case leaked into the summary and the gate reported
"a mutation slipped through" while eight CAUGHT lines and a SHELL-none line
said otherwise -- the checker graded me before I graded it. Second, an
overbroad text-rename during the repair touched validate's own
UPDATER_PRIVATE_KEY check; both were caught by the self-test's own output
contradicting its rc, fixed before commit, but they happened. The git-log
evidence arm under a fixture root is graded only as "runs and contributes
nothing" (a fixture has no history) -- the dependabot-notice path itself is
live-covered only. MONKEYPATCH kill, file-sed remains r162's machinery.
Docker daemon still down (probed r159): the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap.

### Round 172 (2026-11-09) -- website-assets joins the shell arc: the self-disabling downgrade graded, and the drift bug caught in the refactor itself

The r166..r171 contract applied to the smallest checker in the census.
find_dynamic_resolvers(src) and collect_referenced(src) take the r166
parameter; main(argv, root) derives assets/ and src/ from one root. Six shell
cases pin: a clean fixture exits 0 with the three-rule verdict line; an
unimported asset is ORPHAN at rc 1; an over-budget asset (via --max-bytes 10,
so no real 100 KB fixture is written) is OVER BUDGET at rc 1; a
base64-bearing svg is RASTER IN SVG at rc 1; a missing assets dir refuses at
rc 2; and -- the checker's most subtle behavior, previously only ever measured
by hand -- a dynamic asset resolver DOWNGRADES the orphan rule (rc 0, "orphan
check SKIPPED", verdict says "orphans NOT assessed") instead of reding the
run. Self-test 13 -> 19 cases.

The round's defect is the best evidence the pattern works: the FIRST version
of the refactor redirected the dir-existence check and both scans but left
the asset listing on the ASSETS module constant -- precisely a half-redirect,
the drift bug in miniature -- and the clean shell case caught it BEFORE
commit: the fixture graded the real website tree and reported its 8 real
violations. The kill is then measured the standard way: the scans rebound to
drop their redirect fail the clean case (fixture logo.svg orphaned against the
real reference set), rc 2.

Honest limits: the caught-in-refactor bug happened; the shell cases are why it
never became a commit. The ratchet-baseline arm (KNOWN_RASTER_SVGS
grandfathering) is graded only as a set-contents case, not through main()'s
note path -- a grandfathered file walking the shell fixture would need the
real 52 KB brand export copied into a tempdir, which nobody has needed. The
--allow-raster-svg flag is graded nowhere. The ANSI color codes in the output
are asserted around, not through (needles avoid colored spans), so a broken
color code would not redden any case. MONKEYPATCH kill, file-sed remains
r162's machinery. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap.

### Round 173 (2026-11-09) -- commit-subjects joins the shell arc: a throwaway history grades the exits, and the failure reporter itself was broken-in-waiting

The r166..r172 contract applied to the CI-side mirror of .githooks/commit-msg.
git(), hook_intro() and check_range() take the root parameter; main(argv,
root) derives both the hook read and every git read from it. The fixture is a
throwaway git repository whose commit 0 introduces the REAL hook (copied in,
so the extracted pattern is the one CI enforces) and whose later commits are
the corpus -- which makes the grandfathering floor a graded fact, not an
assumption: the floor commit is skipped as pre-rule, exactly the derivation
the docstring claims. Six shell cases: all-conforming rc 0 with the count
line, one offender rc 1 naming the subject, unknown revision REFUSED rc 2,
missing --range rc 2, empty range refusing via SystemExit("resolved to 0
commits"), and a merge commit exempt yet counted. Self-test grows six cases
plus the plumbing block.

The round's found defect is in the self-test's own failure path: bad started
as int 0 (want() incremented it) while the git-plumbing branches called
bad.append() -- an AttributeError that would have replaced the FIRST real
plumbing failure's report with a traceback, converting a diagnosable gate
failure into noise. Fixed to a list; the kill run then exercised the repaired
path for real (the mutant's failures were counted and printed, not crashed).

Measured kill: git() rebound to drop its root (read the real repository) --
every fixture sha is unknown there, so the conforming range REFUSES at rc 2
against a want of 0.

Honest limits: two fixture bugs of my own, both caught before commit: the
empty-range case first reused the PREVIOUS fixture's floor sha inside a NEW
repo (unknown revision -- the checker correctly refused, grading my case, not
itself), and the _shell helper returned an unbound rc whenever main raised
SystemExit. The SystemExit string exit is pinned as raised-message only --
the CLI's exit-code mapping (1 for a SystemExit string) is interpreter
behavior, not asserted here. The floor derivation is graded against ONE hook
arrival; a history where the hook arrives twice is untested. MONKEYPATCH
kill, file-sed remains r162's machinery. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.

### Round 174 (2026-11-09) -- root-policy joins the shell arc, and the gate catches a fresh root violation while being tested

The r166..r173 contract applied to the root-junk gate. main(argv, root) only --
check(root) was already pure and fixture-graded, which is why this is the
smallest refactor of the arc. Four shell cases pin the exit mapping: a stray
root file rc 1 naming it, a clean fixture rc 0, a missing root rc 2, and the
--self-test passthrough. The passthrough case needed a re-entry guard: main's
--self-test branch calls self_test(), which contains the shell case that calls
main("--self-test") -- infinite recursion, caught by the first run's
RecursionError before any commit. The guard is a module-level _SHELL_ACTIVE
flag; the nested invocation runs the six check-fixture cases only, which is
exactly what the passthrough case needs to prove.

The round's live observation: while verifying, the gate went RED on a real
root file -- todo.md, a TRACKED plan document committed earlier the same day
(e0fecd3f1, another session) without the allowlist extension the gate's own
docstring demands ("extend the list in the same commit that adds the file").
The gate script predates the file by weeks (last touched 2026-10-23), so this
is a fresh, pre-existing violation of exactly the class the gate exists for --
and per the shared-checkout rules it belongs to its authoring session, not to
this one: left in place, reported here, not "fixed" by a policy decision made
on someone else's file.

Measured kill: check rebound to drop its root (grade the real repository)
fails the stray-file case -- the real root is allowlist-clean apart from the
foreign todo.md, so a clean-fixture want of 0 would survive only by the
foreign file's grace; the stray case (want rc 1, fixture-named file) kills it
at rc 0.

Honest limits: the gate's live state is RED through no fault of this round's
code, and this round deliberately does not resolve it -- the correction (move
the file or extend ROOT_FILE_ALLOWLIST) is a decision for the session that
authored todo.md. The UnicodeEncodeError-hardened report path (the
backslashreplace fallback, measured 2026-10-23) is NOT re-graded by a shell
case -- it needs a stdout encoding hostile to the finding's name, which the
in-process capture does not reproduce. The gitignored_dirs(root) arm under a
fixture runs git in a non-repo (returns empty) and is graded only as "does not
crash". MONKEYPATCH kill, file-sed remains r162's machinery. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain
the standing PG-gated gap.

### Round 175 (2026-11-09) -- dead-controls joins the shell arc; the live run catches a half-redirect the fixtures could not

The r166..r174 contract applied to the inert-button detector. main(argv, root)
with root redirecting the sweep root and the rel-path base; the design/
exemption and the empty-corpus refusal are graded THROUGH main, not
reimplemented in the cases. Four shell cases: handled button rc 0 with the
corpus count, inert button rc 1 naming file:line, design showcase exempt rc 0,
empty corpus rc 2.

Two defects this round, both mine, both caught before the commit:

1. The recursion I should have predicted from r174: this main() runs
   self_test() as a PREFLIGHT before every sweep ("grade the detector before
   the tree"), so the shell cases calling main() recursed until the stack
   died. My first guard read the flag but nothing set it -- a lock with no
   key. The fix sets _IN_SHELL around each main() call so the nested preflight
   grades the detector cases only, which is all the preflight needs. Recorded
   honestly: the r174 lesson transferred as a pattern name, not as its
   mechanism, and the mechanism is what matters.
2. The half-redirect, r172's class again, in the refactor itself: I rebased
   rel on the SWEEP root, which strips the live paths' prefix and silently
   broke the design/ exemption's "/design/" in rel match -- the live run
   reported design/TooltipPreview.tsx:526, an intentional showcase button, as
   a finding. The fixture cases passed because their rel paths kept the
   ui/src/features prefix; only the live tree had the shape that broke. Fixed
   by rebasing rel on ROOT (live) / fixture root (shell). The lesson repeats
   with a sharpening: a redirect that changes a PATH BASE must be checked
   against every CONSUMER of that base, and the exemption was a consumer the
   fixtures could not see.

Measured kill: iter_sources rebound to drop its root (sweep the real ui tree)
-- the empty-corpus case grades a fixture with no .tsx files, whose want of
rc 2 dies at the mutant's real-tree rc 0.

Honest limits: the ancestor-rescue classification remains not automated
(the report's own wording, unchanged); the preflight's detector liveness is
graded inside the shell cases only as "does not refuse", not as a distinct
DETECTOR WENT DEAF case -- manufacturing a deaf detector through the public
entry would require monkeypatching BTN_RE mid-call, which the kill run does
from outside instead. The Windows-only backslashreplace report path of
verify-root-policy has no analogue here. MONKEYPATCH kill, file-sed remains
r162's machinery. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap.

### Round 176 (2026-11-09) -- shell-registration joins the shell arc; the argv fallback is the recursion trap's third disguise

The r166..r175 contract applied to the shell-divergence gate. main(argv, root)
with root redirecting BOTH shell sources and the divergence table together --
audit(repo, table) was already pure and fixture-graded; what was ungraded was
main's own exit mapping, which the audit cases never reach. Five shell cases
through that mapping: a missing table refusing rc 2, an unexplained divergence
rc 1 naming the command, an explained divergence rc 0 with the count line, a
stale entry rc 1, and an unknown argument rc 2 with usage.

The round's defect, mine, is the recursion trap's THIRD disguise in three
rounds: r174 was the --self-test passthrough re-entering self_test, r175 was
main's preflight calling self_test from inside a shell case, and r176 is the
argv=None fallback itself -- the shell cases passed no argv, main fell back to
sys.argv[1:], which under a --self-test run IS ["--self-test"], so main
re-entered self_test until the stack died. The general form, now stated in the
code where the next author will read it: a shell case must pass an EXPLICIT
argv, because the None fallback is not inert under in-process invocation -- it
inherits the very flag that started the run. Three rounds of the same class
means the class, not any one fix, is the finding.

Measured kill: audit rebound to drop its root (grade the real shells) -- the
fixture tables meet 107 real documented divergences, and eight case wants die
at once (the explained-divergence want of 0 lands on the real tree's
unexplained fixture entries; the stale want lands on real names).

Honest limits: the handler-list parser's bracket-depth walk is graded by the
pre-existing cases, not re-graded here; the shell cases exercise main only
with well-formed lib.rs fixtures -- a malformed fixture through MAIN (rather
than through handler_names directly, which the old cases cover) is untested.
check-replay-fork.py was surveyed and deferred: its self-test lives in a
separate file (scripts/test-replay-fork.py), a shape this arc has not yet
touched, and it already takes --root as a CLI flag. The root-policy gate
remains RED on the foreign todo.md (r174): untouched, owned by its authoring
session, still the only red in the chain. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap.

### Round 177 (2026-11-09) -- replay-fork joins the arc, and its own test file turns out to have recorded the r176 lesson first

check-replay-fork.py takes main(argv, root). Until this change main() parsed
sys.argv itself -- and the checker's own self-test file (test-replay-fork.py)
had documented WHY it therefore drove main by subprocess since 2026-10-24: the
in-process form re-reads the test runner's argv and answers the wrong question.
That is the r176 lesson, recorded in this repository five months of rounds
before the arc re-derived it. The r176 entry named the pattern "the recursion
trap's third disguise"; the honest correction is that the repo already knew
the underlying fact -- the arc's contribution was the CONTRACT (main(argv,
root)) that makes the subprocess workaround unnecessary, not the discovery.
Three in-process cases now drive the verdicts directly (approve the pair,
fail one-sided, refuse a starved root), the subprocess leg is kept as a belt
on the CLI wiring, and the test file's history comment is rewritten to tell
both halves truthfully. One harness quirk surfaced: the case table compares
bool(got) == want, so an exit code of 2 cannot be a want (bool(2) is True);
the refusal case asserts an equality instead.

The kill run has its own lesson: the first attempt patched the checker module
and then ran _self_test() -- and the mutant SURVIVED, because _self_test()
calls load_checker(), which loads a FRESH module instance the patch never
touches. The test file's isolation is a feature (its cases cannot be
influenced by whoever imports it), but it means the kill must drive the
patched module directly with its own fixture. Second attempt: the root-dropping
mutant grades the real tree on a broken fixture -- rc 0 against a want of 1.

Honest limits: the in-process broken-fixture case mutates the fixture the same
way the subprocess leg does (dropping the DEFINITION marker), so both legs
share a blind spot if that replacement string stops matching -- guarded by the
pre-existing "the fixture could be broken" case. The refusal case pins exit 2
for a missing corpus but not the stderr wording; the checker's REFUSED message
is asserted nowhere. The CONTROLS list has exactly one entry, so "every
control one-sided" and "the control one-sided" are the same case here. Docker
daemon still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on the
foreign todo.md (r174).

### Round 178 (2026-11-09) -- plugin-guide-parity joins the arc; five constants become one redirect, and the fixture learns not to mirror reality

The r166..r177 contract applied to the plugin-guide drift gate -- the widest
redirect surface in the arc: FIVE evidence sources (guide, manager.rs, lua
lib.rs, cli.rs, cli README) used to be module constants. They are now derived
from one _paths(root) function, and root threads through all four evidence
helpers, so a new source joins the redirect by construction instead of by
remembering. Five shell cases through main's exit mapping: full parity rc 0,
documented-but-missing rc 1 naming the binding, a phantom command rc 1, a
missing guide rc 2, and --report-only reporting drift yet exiting 0.

The round's design lesson, caught while tracing the kill BEFORE running it:
the first fixture mirrored the real plugin API (discount_apply, migrate) --
and a mutant that drops its root would have found the same names in the real
tree and SURVIVED every case, because the fixture's corpus was a subset of
reality. The fixture was rebuilt on synthetic names (fixture_binding,
fixture_legacy_hook, fixture-cmd) that exist nowhere in the real tree. The
arc's fixture rule, now stated where the next author reads it: a fixture's
corpus must contain nothing the real tree contains, or the redirect is
unfalsifiable.

Measured kill: implemented_bindings AND implemented_cli both rebound to drop
their root -- the clean case dies (real-tree bindings do not include
fixture_binding), and the mutant's own report betrays it: the --report-only
case's captured text is full of real binding names (oz.log, oz.off, oz.on)
that no fixture wrote.

Honest limits: the "implemented but not documented" leg is informational by
design and is pinned only as a count, not as a named case; the LEGACY_HEAD
multi-line list walk (strings across several lines up to the closing
bracket) is graded by the planted one-line case only -- a genuinely
multi-line list is untested. The _kebab() multi-word conversion
(InitDb -> init-db) is tested nowhere; its docstring says the mismatch is
latent until a doc names a multi-word command, and that holds. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain
the standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174).

### Round 179 (2026-11-09) -- merged-lines joins the shell arc; a miscounted OK line is the round's small defect

The r166..r178 contract applied to the two-statements-on-one-line detector.
main(argv, root) with root redirecting the sweep base AND the reported
relative paths together. Three shell cases through main's exit mapping: a
merged line rc 1 naming file:line, a clean fixture rc 0, a missing ui/src
REFUSED rc 2. The scan_source matcher keeps its seven pre-existing cases.

The round's defect is small and worth recording because it is a reporting
defect, not a grading one: my first OK line printed "len(cases) + 1" --
a guess at the shell count that undercounted three cases as one. A summary
line that invents its number is the same trust failure as a gate that
invents its verdict, just quieter. The count now comes from a counter the
shell cases increment themselves.

Measured kill: main rebound to drop its root (sweep the real repository) --
the merged-line case dies (rc 0, the real tree is clean) and the REFUSED
case dies with it (the mutant grades the real tree, which HAS a ui/src, so
nothing is refused). Two arms killed by one mutant.

Honest limits: the SKIP_DIRS pruning and the .ts/.tsx suffix filter are
graded only implicitly (a fixture under ui/src/x/ passes through them);
a fixture with a node_modules directory proving the pruning through MAIN is
absent -- scan_source-level coverage does not reach the walk. The 40-finding
truncation arm ("... and N more") is untested. The history this gate records
(three real merges, e51512cf4 and 3e352058b) is unchanged and still true.
Docker daemon still down (probed r159): the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap. The root-policy gate remains RED
on the foreign todo.md (r174).

### Round 180 (2026-11-09) -- hardcoded-copy joins the arc; --update learns to write the fixture's budget, not the repository's

The r166..r179 contract applied to the hardest redirect so far: the copy
detector's evidence is a SOURCE TREE plus a WRITABLE BUDGET FILE. scan(root)
and main(argv, root) now derive both from one base, so --update under a
fixture writes the fixture's budget -- a redirect that matters doubly,
because this is the first gate in the arc whose mutation arm WRITES. Five
shell cases: budgeted string rc 0, unbudgeted copy rc 1 naming the file,
missing budget rc 2, --update writing the fixture budget rc 0, a corpus with
no sources rc 2 (the census floor through the shell path). The self-test
census-floor case keeps its UI-rebinding shape for the root=None default.

Two fixture lessons, both mine: (1) the --update case needed a placeholder
budget file so the fixture HAS a scripts/ directory to write into -- the
real checkout has one by construction, a fixture does not; (2) the first
version asserted the written file's existence AFTER the tempdir context had
closed and deleted it -- the check now runs inside the context through a
callback. A test that inspects post-conditions must live where its
preconditions still exist.

Measured kill: scan rebound to ignore its root -- the budgeted case dies
first (the real tree's files are not in the fixture's budget, rc 1 vs want
0) and the "a corpus with no sources" case dies with it. The budget-file
redirect is graded behaviorally rather than by mutation: the missing-budget
case returns 2 only if main consults the FIXTURE's budget path -- a mutant
consulting the real budget would find one and proceed to rc 1. It never
reaches --update, so no probe ever writes the repository's budget.

Honest limits: the _is_copy word-classification and the two regexes' generic
window are graded only by the shape tables (REGRESSION_CATCH/IGNORE), not by
any shell case; the SKIP_DIR_PARTS and .test.ts skips are graded implicitly
only. The 19-case summary line now splits shapes from shell cases so a later
deletion cannot hide in an aggregate. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap. The root-policy gate remains RED on the foreign todo.md
(r174).

### Round 181 (2026-11-09) -- core-size joins the arc; the ratchet catches a real cross-lane breach during the round

The r166..r180 contract applied to the size ratchet. main(argv, root) with
root redirecting the measured tree AND the baseline -- both directions,
because --emit-baseline WRITES the baseline, making this the second
writable-evidence gate after r180. Five shell cases through main's exit
mapping: a tree at its ceiling rc 0, one line over rc 1 naming the delta,
a db/ rise rc 1 with the cannot-be-extracted message, a missing baseline
rc 1 with advice, and --emit-baseline writing the fixture's baseline with
the measured count as its ceiling.

LIVE FINDING, caught mid-round and left red on purpose: the live gate
reports non-db +64 lines over its 13,139 ceiling (whole-crate ceiling
40,809, measured 40,873). Proven pre-existing: the committed HEAD checker
fails identically. The growth is 54c474ddd (feat(core): Southeast Asia
market presets and statutory tax regimes, ADR-59 Phase 2), which landed
production lines outside db/ without a ceiling raise -- exactly the
population Phase 3 P3.4 polices. Not raised here: a ceiling raise is a
deliberate edit for the owning lane, in a commit that says why; a
checker-shell round raising another lane's ratchet would be the r159
batch-remnant mistake in a new costume. The gate stays red until the ADR-59
lane either extracts or raises deliberately -- same owner's-call rule as the
root-policy RED on the foreign todo.md.

Measured kill: measure rebound to ignore its root -- NINE arms die at once,
the most legible being the --emit-baseline case: got 40873, want 2. The
mutant measured the real tree and wrote a real-sized ceiling into the
fixture's baseline, so the fixture's own assertion caught a number that
could not have come from the fixture.

Honest limits: the masker's raw-string and char-literal arms are graded only
by the shape cases, not through main; the --json payload is asserted
nowhere; the SKIP test-file walk rules reach main only implicitly. Two
fixture lessons repeated from r180 -- a placeholder baseline so the fixture
HAS a scripts/ directory, and post-condition checks run inside the tempdir
context through a callback -- plus one new arm trap: the db-case fixture
needs a raised whole-crate ceiling, or the generic over-ceiling branch
returns before the db branch can. Docker daemon still down (probed r159):
the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap.

