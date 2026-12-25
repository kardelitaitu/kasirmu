# Engineering Journal - part 9c

**Frozen part-9 lines 3759-5633** of the 14,836-line part 9 (frozen 2026-12-25, split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-9.md:<line>` citation in this range as line - 3759 + 8 here. The parent index, carrying the full line-to-part map, is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-11 (later still) — A CI-required gate was red at HEAD for four rounds

- The round's own verification sweep caught it. After the census unit's two commits, the
  meta-family run came back with scripts/check-docs-budget.py at rc=1 —
  "FAIL (1 oversized, 0 stale)" — naming docs/plans/_active/todo-bug-hunting-procedure.md
  at 2,193 lines against the B1 cap of 2,000 (AGENTS.md E4). The gate is REQUIRED in
  dev-ci.yml#static-gates, so CI would have failed the next PR this branch opens.
- Measured, not guessed: the file was 1,989 lines at e2c8e096a and 2,047 at 6cfffb715,
  so the cap was crossed by the records commit that appended round 43's journal and plan
  rows, and the gate has been red for four rounds since. Nothing was misfiled — the
  growth is append growth from the round log (§10, line 163).
- Why it survived four rounds: the gate's only runners are scripts/check.sh and
  dev-ci.yml#static-gates, and neither ran. No PR has been opened on this branch, so CI
  never graded a single one of those commits, and the local sweep that runs every step
  individually is a manual act. A required label with no local invocation is a promise —
  the same lesson this gate's own note records about itself when it was wired 2026-12-08
  ("B1 ... and the B3 90-day retention rule were promises").
- The repair follows the file's own precedent rather than inventing one: a dated waiver
  carrying a measured cut, not an exemption by fiat. No document cites this plan by line
  (git grep over docs returns nothing), so the split repoints nothing — cut at line 163
  and §1-§9 stays at 162 lines while the 1,995-line log moves to its own sibling file.
  Deferred under the §5 active-writer rule while lanes are appending round rows into the
  same tail; revisit when the log is quiet for a lane day.
- Proof the waiver is load-bearing rather than decoration: with the entry withdrawn the
  gate returns to "FAIL (1 oversized)" and names the file, and with it present it is OK.
  The checker's own five-rung ladder (in-budget, over-cap named, waiver, stale record,
  nested --self-test) still passes, and the file was restored byte-identical after the
  withdrawal test.
## 2026-12-11 (later still still) - Running CI locally found six citation drifts at HEAD, and one is behind another lane's file

The round-46 lesson made durable: a CI-required gate is only enforced when a runner actually runs it, and this branch has no open PR, so dev-ci.yml has never graded any commit. Round 47 ran the gates locally, starting with the job that holds ~110 of the 125 CI-required gates (the rows in scripts/gates.json with status required AND a ci block; a row carries no command field, so the workflow steps are the authority).

The probe (a python script under /tmp, not committed): every `run` step of dev-ci.yml#static-gates, 117 of the 119 steps, run with `bash -c` at the repo root, with a bare `python3` token swapped for `python3.12` to reproduce the CI pin added in round 44 - the host python3 is 3.9.6 and cannot parse several gate scripts. Result: 114 green, 1 red, 1 skipped-env (the bats skill-drift-guard self-tests, which need apt-get). The red gate is the CI-required `path:line citations` gate (.agents/skills/docs-auditor/scripts/check-cite-lines.py).

The working tree is not the CI view, and the difference is not cosmetic. Another lane has apps/mobile-tauri/src/lib.rs mid-extraction - 178 lines on disk, 1,558 at HEAD - and 30 rows cite that file, each of which reports DRIFTED forever locally. The decisive method: `git archive HEAD | tar -x -C /tmp/cite-head` and run the checker there; it resolves its root from `__file__`, parents[4], so the snapshot grades itself. HEAD view before the repair: 6 DRIFTED, 0 SYMBOL-GONE. Working-tree view: 19 DRIFTED and 14 SYMBOL-GONE. CI would therefore have failed on six rows, not nineteen.

The six rows, with each truth re-derived by grep against the HEAD blob and never from the checker's own `actually :N` (that number is derived from the drift it is reporting):

- docs/guides/developer/EXTENDING.md:5 cites `crates/kasirmu-api/src/routes/topology.rs:870` for `topology_pull_handler`, which sits at :883.
- docs/operations/how-to-tell-a-gate-can-fail.md:85 cites `scripts/check.sh:1202` for the verify-shell-syntax --self-test step, which sits at :1259 (the plain step is at :1258), and its neighbour clause cites `scripts/check.sh:808`/`:813` for the replay-fork step and its self-test, which sit at :861 and :867.
- modules/inventory/README.md:2 cites `modules/inventory/src/handlers.rs:220`, where the pub struct InventoryStockHandler is declared at :39; :81 cites `handlers.rs:218` for the `impl EventHandler<SaleCompleted>` it names, which sits at :238 (the checker's own number agreed here).
- docs/guides/developer/plugin-guide.md:3 cites `crates/kasirmu-plugin/src/manager.rs:168-169` from a dated 2026-10-11 audit stamp that quotes the stale coordinate of a source comment it flagged but did not patch. Left as written (the doc-to-code rule leaves the source to its owner) and suppressed with the checker's own pragma, appended after the stamp's closing `-->` and naming the snapshot that pass recorded - the same shape docs/architecture/CRITICAL_PATH_INVARIANTS.md:29 uses.
- ARCHITECTURE.md:1 cites `crates/kasirmu-plugin/src/manager.rs:146`, the one row whose target is a clean file and the only row left DRIFTED at HEAD.

Commit f5429c650 `docs(citations): repoint five citations the CI cite-lines gate fails at HEAD` - exactly 4 files, 6 insertions/6 deletions. After it, the HEAD snapshot is 509 OK / 1 DRIFTED / 0 SYMBOL-GONE with the surviving row being the parked one, and the whole citation family is clean: check-citation-drift, check-comment-citations, check-comment-script-names, check-dead-refs, check-adr-status, check-api-surface, check-docs-budget, verify-root-policy.

The sixth repair is PARKED rather than skipped, and the reason is the shared tree: ARCHITECTURE.md is dirty with another lane's work, and AGENTS.md 7.3 makes a pathspec commit over a dirty file a sweep of their edits. The truth is recorded for whoever gets a clean file - the claim 'takes `plugins_dir`' resolves to `pub fn new(plugins_dir: &Path) -> Result<Self, PluginError>` at :162 (plugins_dir occurrences :161-163) - and the row is ALSO a borrowed-anchor row: anchors_on() picks the nearest backticked token inside the citation scope, which on that 2,000-char stamp line is the word `name`, 338 characters before the citation, so the checker grades :137 against a symbol the claim never names. :162 satisfies the truth, and a name-bearing line at 170 falls inside its WINDOW=8.

Two artifacts of the probe itself are recorded here so the next reader does not re-chase them: joining a multi-line run block with ` && ` corrupts a backslash-continued command (verify-bundle-parity's --include-getstring became 'command not found'; the step is green when run verbatim), and a piped run reports the pipe's exit code - the rc=0 first printed for the snapshot came from sed, not from the checker. A defect in the instrument is not a property of the tree, and it is only distinguishable by re-running the step the slow way.

What the census says about the rest of CI: 19 jobs, 117 run steps in static-gates and 86 more elsewhere, of which the ones never yet run locally this session are cargo check --workspace --all-targets --all-features, cargo clippy --workspace --all-targets -- -D warnings, cargo doc --workspace --no-deps, cargo nextest run --workspace --all-features, cargo llvm-cov nextest, the Go license-server tests, and the website job's npm check/test/build/check:links/check:seo. A whole-CI probe is running in the background; its results are recorded in the next round row.


## 2026-12-11 (later still still still) — Every CI-required gate ran locally, and CI is green at HEAD except a host toolchain hazard

Round 47’s durable lesson was that a CI-required gate is only enforced when a runner runs it, and on a branch with no open PR that runner is me. So this round ran the whole of dev-ci.yml: 197 run steps across 19 jobs, with the bare `python3` token swapped for `python3.12` (the pin round 44 added, which the host 3.9.6 cannot satisfy) and the Linux/network steps skipped. 172 green, 8 red, 17 skipped — and all eight reds were accounted for without a single code change.

Five of the eight were the probe’s own `join_run()` defect in three shapes: a `" && "` join turns a bash comment into a syntax error (changes/Route, ci-docs-drift’s “Verify CI docs agree”), the same join leaves a dangling operator after `if … fi` (conventional-commit subjects), and keeping a line-ending backslash merges continuation flags into the script path (i18n bundle parity rc=2; the coverage report’s rc=4, proved by tokenizing the joined form — bash hands cargo `" --exclude"` with a leading space, which is not a flag). Run verbatim every one is green: the Route step writes all seven buckets true on the non-PR arm, verify-ci-docs-drift.py exits 0 with 0 drift item(s), verify-commit-subjects.py --self-test passes 13/13 rungs, bundle parity reports 0 missing key(s) over en 5800 / id 5856 keys, and llvm-cov nextest ran 9285 tests with 9285 passed and 5 skipped.

The sixth red was the missing-input artifact downstream of the coverage report: verify-coverage-floors.py could not read the gitignored coverage-probe.json (.gitignore:124). With the report in place the floors are OK — foundation 98.4% vs 97.0, kasirmu-core 83.5% vs 81.0, modules-inventory 87.2% vs 76.0, platform-sync 76.0% vs 66.0, workspace total 81.5% (63025/77321 lines) informational. No floor was raised: the _policy wants a CI-environment measurement, and this is a host run.

The seventh is the lane echo — the cite-lines gate’s 16 DRIFTED / 14 SYMBOL-GONE rows, every one of them a citation into a file another lane has mid-edit; at HEAD the same gate reports 1 DRIFTED, the parked ARCHITECTURE.md:1 row. The eighth is real and unchanged: go-gate’s short test fails with the Go 1.27.4 / pocketbase v0.39.6 alias re-entrancy stack overflow recorded as GO-LANE-TOOLCHAIN-01 in round 36 (go.mod says 1.25.0, CI reads go-version-file, GOEXPERIMENT=none exits 0, no repair — version lock plus upstream idiom).

What survives the round: CI would pass at HEAD. The only red a merge would see is the Go gate, and that is a host-toolchain artifact the runner image does not reproduce. The probe stays in /tmp for now — promoting it into scripts/ is its own unit, because a new file there is graded by the runner censuses before anything else.

## 2026-12-11 (later still still still still) — The local CI census stopped hanging, and the fix was to stop switching sccache off

The round-47 /tmp probe is now a tracked script, scripts/probe-ci-locally.py, so the census this branch depends on is reproducible instead of a shell-history artifact. No PR on 0.0.42 means dev-ci.yml has never graded this branch, so the probe is the only enforcement surface for the 125 CI-required gates, and a new scripts/ file is graded by the runner censuses before anything else (a probe- name is outside both selftest censuses, so it declares no self-test).

Four rounds of measurement live in it now. The Route step died at first because a step is a script plus an environment, and the probe ran only the script. Matrix fan-out and step outputs were the next gap: a step reading another step answer was skipped as unanswerable when the answer sat in a GITHUB_OUTPUT file ten steps earlier. Both were fixed, and the whole-CI census stands at probe-ci-locally: 199 step(s) - 181 green, 4 red, 14 skipped.

The defect worth the round: the sccache daemon. Two cargo steps reddened under a poisoned daemon started under SCCACHE_GHA_ENABLED=true, which keeps that environment for as long as it lives, so the obvious companion - SCCACHE_NO_DAEMON - was set to stop a daemon keeping a poisoned environment. It made things worse, in a way the census reported as a hang: a cargo-check step sat for eleven minutes with 0.44s of CPU. A stack sample put it in exec_with_streaming -> read2::poll, and lsof showed an sccache process with PPID 1 holding both ends of the pipes cargo was waiting on. The client run with no daemon in the way double-forks a server that inherits the caller's output pipes, so cargo waits for an EOF that can never arrive. Remove the flag and the same step finishes green in 1.12s. The daemon is therefore left running, a stale one is stopped once before the census starts (stop_stale_server), and the measurement is written into the WORKFLOW_OVERRIDES comment so the next reader does not re-derive it by hanging.

Three probe faults are now in the file as guardrails too: joining a multi-line run block with an operator corrupts backslash continuations and turns a comment line into a syntax error (five red steps in the first census, all green verbatim), the probe's own main() had no import guard so inspecting it re-ran the census, and the census left two gitignored artifacts (coverage-probe.json, drift.log) that the root-policy step named as stray root files - in CI each job gets its own workspace and the two never meet. That third one is repaired the same round in 7d2646a78, which removes the artifacts the census itself created, so the root-policy step cannot be reddened by a file no commit ever added; the kill proof neutralized cleanup_artifacts and watched drift.log survive and root policy go red.

Red at the end of this round: Rustdoc workspace (deny warnings)                    rc=101; path:line citations                                  rc=1; Root allowlist policy                                rc=1; Go test (short)                                      rc=1. The first is the lane echo (citations into files another lane has mid-edit; at HEAD the same gate reports one row, the parked ARCHITECTURE.md:1 -> manager.rs:162 repair). The second is the Go host hazard, GO-LANE-TOOLCHAIN-01, recorded in round 36 with no repair decided. Everything else is green locally.

## 2026-12-12 — The settings write was outside a transaction, and the pin is a source pin because no runtime test can tell

The register harvest for this round read all 14 rows still carrying an OPEN marker (docs/records/findings/audit-open-findings.md, 5,525 lines) and took the smallest golden-rule violation among them: SET-WRITE-TX-01 (register :5212, filed 2026-12-10, round 16). SettingsRepository::set in modules/settings/src/repository.rs:105 ran its INSERT INTO settings ... ON CONFLICT(key) DO UPDATE through Namespace::execute in AUTOCOMMIT — no transaction around the write — and read no rows-affected count. That is the AGENTS.md section 3 MUST ("ALWAYS use rusqlite transactions for database writes") broken at a door, chosen over TOP-PIN-01 (:3271), TENANT-UNIQUE-01 (:3683) and MISC-TAXDIV-NEGATIVE (:5222) because it is the only one of the four with a nil blast radius: a tree-wide untruncated grep for SettingsRepository / SettingsService / modules_settings:: finds no production caller, so every remaining call site is a unit test inside the crate. Dormant is not exempt, which is the whole finding: the rule is about the door, and this door was open.

Three measurements decided the shape of the repair before any code was written. First, no runtime assertion can carry this rule: rusqlite 0.31 exposes Connection::is_autocommit, but functions.rs's Context — the scalar-function callback argument — hands over values only (len / is_empty / get / get_aux / set_aux), so there is no connection handle to call it on and no safe path to sqlite3_get_autocommit, while modules/settings/src/lib.rs is #![deny(unsafe_code)], closing the unsafe route. Measured directly in python first (isolation_level=None plus a TEMP TRIGGER plus a create_function probe): a write in autocommit mode reports in_transaction false and a write inside an explicit BEGIN reports true — the distinction is real in SQLite and unreachable safely from Rust. Single-statement atomicity is identical in both modes, so no assertion on observable behaviour separates them for this one-statement UPSERT. Second, SELECT changes() after every one of (insert / same value new timestamp / identical value and timestamp / different value) returns 1, so a fail-closed rows == 0 branch is unreachable by construction for this statement and is documented as unreachable rather than dressed as a live branch. Third, no gate exists for this rule anywhere — grep over scripts/, .githooks/, .agents/skills/*/scripts, scripts/gates.json and scripts/check.sh for unchecked_transaction / outside a transaction / never write returns nothing, because AGENTS.md section 3 lists it as agent-enforced like Money — and the census behind that is 1,603 SQL call sites across 201 production .rs files, most of them legitimately inside a caller-owned transaction. A whole-repo static transaction gate is therefore not a one-round unit, and the round repaired the one measured violation instead of pretending to build the gate.

The repair follows the house idiom, taken from modules/sales/src/repository.rs:328-344: open an unchecked transaction on the same connection, rebuild the owning NamespacedStore over Store::new(&tx) so the P3.2 ownership check still grades the statement, read the rows-affected count, roll back on zero, commit. The pin is set_writes_inside_a_transaction in modules/settings/src/repository_tests.rs, written in the idiom gift_cards_dynamic_where_tests.rs established (read the production source through env!("CARGO_MANIFEST_DIR") and grade the fragments), because it is the same class of contract: a copy pinned to the original. Kill proof: with the HEAD body restored in place the test panicked at repository_tests.rs:181 with "set must open a transaction (SET-WRITE-TX-01)", 0 passed / 1 failed, and the file was restored byte-identical (cmp) before anything else ran. Green after: 23 unit tests where 22 passed before, the doc test, cargo clippy -p modules-settings --all-targets -- -D warnings exit 0, rustfmt --check --edition 2024 clean. That last one matters: the pre-commit hook's step 8 checks the hook's own edition, and an --edition 2021 check reports a pre-existing import-order diff in these two files that 2024 does not — checking the wrong edition invents a repair.

The defect this round's own commit created is recorded here because it was caught only by re-running the gates AFTER the commit. a0d7b3e84's doc comment cited rusqlite lib.rs:1012 as the home of Connection::is_autocommit. Both HEAD-reading citation gates resolve a bare suffix against the repo, found modules/settings/src/lib.rs (111 lines), and reported the citation as past EOF — two false DRIFTED rows, red in the same round the commit landed. The class: a citation that points OUTSIDE the repository resolves by unique suffix to a same-named local file, and its line numbers are graded against that file. Repaired by naming the crate and the method instead of the foreign line number in 81b5f372a (a new commit, never an amend), after which both gates report 0 findings over 1,358 citations. This is the family's own rule in a new place — a citation must survive a resolver you do not control — and it is why the round ends with both citation gates re-run at the new HEAD rather than at the tree.

Still open and unchanged by this round, all parked behind another lane's uncommitted docs/records/findings/audit-open-findings.md: TOP-PIN-01, TENANT-UNIQUE-01 and MISC-TAXDIV-NEGATIVE from the same harvest, plus the two owner-design rows carried since earlier rounds, UPDR-01 (the wiring needs a success discriminator) and PLG-LINETARGET-01 (the sale model has no per-line discount field). The rustdoc AppState repair at apps/desktop-tauri/src/lib.rs:9 and the ARCHITECTURE.md:1 -> manager.rs:162 citation stay parked behind the same lane's in-flight extraction of both lib.rs files.


## 2026-12-13 - the transaction MUST has a gate: a DOOR, not a change

AGENTS.md section 3 lists "rusqlite transactions for SQLite writes" beside the Money rule as
agent-enforced with no gate, and the settings upsert that SET-WRITE-TX-01 repaired was the proof
of what that costs: one INSERT in autocommit, atomic in autocommit too, and a violation anyway.
The rule is the door, not the semantics - a sentence now carried by
modules/settings/src/repository.rs itself. A gate that grades a CHANGE would be noise on that
evidence: the census behind the finding measured 1,603 SQL call sites in 201 production .rs
files, and the overwhelming majority are legitimately inside a CALLER-owned transaction. So
scripts/check-write-transactions.py grades a DOOR - a SQL write with no transaction evidence
in scope - over modules/*.rs and crates/kasirmu-core/src/db/*.rs.

Measured 2026-12-12 over HEAD: modules 55 files / 42 sites / 11 writes / 14 unresolved -
own-tx 5, tx-handle 4, tx-param 2, conn-param 0, door 0. crates/kasirmu-core/src/db 97 files /
1261 sites / 311 writes / 510 unresolved - own-tx 149, tx-handle 52, tx-param 0, conn-param 6,
door 104. The 104 doors are baselined in scripts/write-transactions-baseline.json, each keyed
file:line:call with its note/fn/sql, and a door outside the baseline - or a stale baseline
entry - exits 1, so the population cannot quietly grow. The door count is the number to watch
when the next transaction-shaped defect is reported: it is the queue the census opened.

Four design decisions, each carrying its evidence. (1) own-tx requires the transaction to open
BEFORE the write - a savepoint taken after a statement has run is not a transaction around it,
so fn tx_after_write is a door even though the line above it opens one. (2) A conn receiver is
NOT a transaction handle, so the receiver rule is the narrow tx; a &Connection parameter is
the conn-param bucket, counted and named and NEVER graded, because rusqlite Transaction derefs
to Connection and a &Connection param can be a caller transaction in disguise. (3) An accessor
chain such as self.ns.conn().prepare(...)?.execute([..]) IS a site - the first reader skipped
every receiver ending in a close parenthesis as a double-graded prepared statement, which made
it blind to the exact shape SET-WRITE-TX-01 shipped; only a prepare/prepare_cached tail is
skipped now, chased past a trailing ?, and the fixture pins both halves of that (accessor_write
is a door, and the prepare chain adds no unresolved site). (4) Reads HEAD through ONE git
cat-file --batch round trip, never the working tree, because a lane mid-edit through
crates/kasirmu-core/src/db would read as a door that does not exist.

Two reader defects cost the checker its first two runs, both recorded in the file docstring so
a later reader does not simplify them back. The header check compared parts[-1] against "blob"
when parts[-1] is the SIZE, so every read returned an empty string, and the rev was a bare path
that git cat-file --batch cannot resolve - it takes HEAD:path; together they produced a census
of zero sites. The rewritten reader then deadlocked, because the interactive pattern (write one
rev, flush, read one header) holds the pipe buffer while git waits for more input and the caller
waits for a header that never comes - the one shape that works writes every rev at once plus a
trailing newline, closes stdin and parses the stream sequentially. And BYTES NOT TEXT is
load-bearing there: git sizes blobs in bytes, text mode sizes in characters, and
modules/crm/src/lib.rs carries em dashes, so a character count sits below the byte count, the
parse under-consumes and every later file is read out of its own body as a header.

The floor is dead code without a caller, and an unverified floor is worse than none. The first
POPULATION_FLOOR numbers were guesses, and the empty-population self-test direction caught
that main() never called floor_violation at all - the census printed zeros and exited 0. The
floors now sit below the measured numbers (modules {files:40, sites:15, writes:4}, core-db
{files:75, sites:500, writes:100}) and enforce only on a real census, never under --report-only,
the should_enforce_floor pattern copied from scripts/verify-architecture-boundaries.py:1245.
Eight mutants were killed to prove it bites: blind skip, skip nothing, the ordering rule
dropped, the floor enforced on a fixture, judging itself disabled, the floor never firing, the
masker disabled, and the conn-param exemption removed. Two of them needed a new direction after
the first proof run - the prepare-chain double-grade is invisible in the door list because an
execute carrying parameters rather than SQL lands UNRESOLVED, so the assertion moved to the
unresolved count.

Status is ADVISORY, for the C25 reason comment-script-names is: no workflow runs it yet, so a
required label would claim an enforcement nothing performs. Promotion needs the two
dev-ci.yml#static-gates steps first and then the flip - the same arc entry-point-guard took in
round 18, citation-drift in round 35, comment-citations in round 41 and ci-python-pin in round
44.

## 2026-12-14 - The retry counter lost updates, and the census that counted it graded 17 phantom doors

Round 50 picked up the recorded next unit - triage the baselined transaction doors for the next
SET-WRITE-TX-01 - and the triage turned into two findings, one of them in the gate itself.

**IMG-WORKER-RACE-01 (closed, 780f03387).** `crates/kasirmu-core/src/db/image_refs.rs`
`mark_push_attempt` ran its failure path as a read-modify-write in autocommit: read
`attempts` from `image_push_queue`, compute the next value, write it back. Two retry
workers each run their own autocommit statements, so both could read `attempts=N` and both
write `N+1` - no conflict, no error, one bump silently lost, and the backoff schedule for
that row under-counts its retries. The repair wraps the whole sequence in one
`Transaction::new_unchecked(self.conn, TransactionBehavior::Immediate)`. `IMMEDIATE` is
the load-bearing part: `unchecked_transaction()` opens `BEGIN DEFERRED`, whose write lock
is not taken until the first write, so a second worker still reads the pre-bump value
while the first holds the update. `Transaction::new_unchecked` is the spelling, not the
method - `Connection::transaction_with_behavior` takes `&mut self`, which the `Store`
holding a shared `&Connection` cannot offer.

The Red is a shared-FILE race test, not an in-memory one: `race_db()` opens a temp DB by
name (not in-memory, so two connections can hold it), `busy_timeout` 5000, and eight
workers each bump the same row once, for 200 rounds of a fresh hash. On the old code it
reported `200 of 200 rounds lost an update across 8 workers`, with one diagnostic round
showing `landed=8 attempts=1` - a total lost update, every worker reading zero. It passes
now, and the existing `mark_push_attempt_propagates_db_error_when_reading_attempts` still
returns `CoreError::Db` on a corrupted `attempts` blob, so the SELECT stays inside the same
error contract. One earlier test design died and is worth recording: one row with 100 bumps
hit `QueryReturnedNoRows`, because the function dead-letters at `attempts > 8` - a single row
cannot absorb 100 bumps, which is why the test uses a fresh hash per round.

**TOOLING-CWTFQPARAM-01 (closed, same commit).** The round-49 census classified each write
by bucket order own-tx -> tx-handle -> tx-param -> conn-param -> door, but both param regexes
were written for the bare spelling - `&Connection`, `&Transaction`. This repository writes
the fully-qualified spellings, `&rusqlite::Connection` and `&rusqlite::Transaction`, so 43
write sites sat in functions whose parameters the census could not see, and **17 of them
were baselined as phantom doors**: every helper whose own name says so
(`upsert_stock_summary_in_tx`, `create_product_variant_on`, `mark_synced_on`,
`reverse_loyalty_on_refund`, `assign_table_order_on`, `apply_remote_table_status_on`, ...)
and whose own doc comment says so - `crates/kasirmu-core/src/db/tables.rs` "The UPDATE plus
its read-back, on a connection OR a caller-owned transaction",
`crates/kasirmu-core/src/db/products.rs` "Accepts &rusqlite::Connection (NOT &mut self) so
it works transparently inside unchecked_transaction() blocks". The fix is one shared
`QUALIFIER` group in front of the type name in both regexes. Measured: doors 104 -> 87,
conn-param 6 -> 23, exactly the 17 moved. A phantom door is the same defect class as a
false DRIFTED citation: the evidence bar is the finding, and a census that cannot see a
parameter is a census whose baseline no reader can trust.

The same measurement widened `OWN_TX` to `Transaction::new_unchecked`, which the repaired
function is written in - the census would otherwise have reported the repair itself as
still a door. Fourteen tx-handle sites moved to own-tx and were counted honestly.

A second defect was caught only by clippy after the repair landed (79071b245): the
transaction binding was written `let mut tx` and never mutated through it, which
`-D warnings` rejects and `cargo check` does not warn about at all. That is the second
instance of the TOOLING-GATERED-01 shape - clippy is a pre-push gate, the clippy lane is
red on the shared branch, and a lane that runs only `cargo check` and `cargo test` never
sees it. The round's rule: run `cargo clippy -p <crate> --lib --all-targets -- -D warnings`
on every touched crate before the commit, not after.

The kill proofs re-proved what the first run of one of them could not. KP1 (the QUALIFIER
reverted to an empty group) exits 1 with the expected message and flips the real census
back to 6 conn-param / 102 doors. KP2 (`Transaction::new_unchecked` removed from `OWN_TX`)
**passed on the first attempt, which is the kill proof failing, not the code being sound**:
the fixture writes through the transaction handle, so with the own-tx evidence removed the
site lands in tx-handle, which is also not a door - the direction asserted only door
membership, which the widening never changes. The direction now grades the bucket
(`own-tx == 4`, `tx-handle == 2`), and the mutant exits 1. The general rule: a direction
that asserts a verdict the mutant cannot change is not a direction, and the fix is to
assert the field the mutation actually moves.

## 2026-12-13 - The door has a shape, and the shape count replaces the by-hand triage

The round-50 triage read all 85 baselined doors by hand and concluded every one of them
holds exactly ONE write, which SQLite wraps in its own transaction - so none of them is
an atomicity risk and the only shape worth counting is a fn with MORE THAN ONE uncovered
write. The checker now counts that shape per door and prints both numbers, so the next
triage starts from a count instead of a read.

**The count is of DOORS, not of statements.** The first spelling counted every write in
the fn, which flagged mark_push_attempt again - it still runs three writes, two of them
inside the BEGIN IMMEDIATE the round-50 repair gave it, and only its success-path DELETE
is uncovered. A fn whose other statements are already atomic is single. Measured over
HEAD 05fdf1ccc: 85 doors, 83 single, 2 multi - and both of the two are
crates/kasirmu-core/src/db/staff.rs create_user_in_tx, whose own doc comment
(staff.rs:572-579) says it writes on self.conn WITHOUT opening a transaction because the
caller must already hold one on this connection, and whose callers do Store::new(&tx)
(staff.rs:540, profile/user.rs:147, provisioning.rs:846). The shape is a TRIAGE POINTER,
not a verdict - the same by-design spelling the round-50 census graded 17 phantom doors.

**Three kill proofs, one of them a lesson.** KP3 reverts the shape rule to counting
statements (fn_writes > 1): the self-test fails the population splits single from multi:
expected (6, 2), got (5, 3), because the new fixture fn door_before_tx_write - one
autocommit write followed by a covered one - is the direction that grades the count as
doors. KP4 drops the per-door shape field from the JSON payload: KeyError: shape. The
lesson is the round-50 one inverted: a direction must assert the field the mutation
actually moves, and here the field is new, so the mutant that deletes it is caught only
by a direction that reads it.

**The fixture grew twice and each growth cost the accepted-case baseline.** Appending
multi_write_no_tx (round 50) and door_before_tx_write (this round) at the END of
WRITE_TX_SOURCE keeps the earlier door line numbers stable - 27, 35, 54, 61, 72 - but the
two new doors still had to be added to the accepted case baseline_doors dict, and the
first two attempts put the wrong line numbers in it (48/138 and 47/138 against the real
137/138), which cost two extra self-test rounds. The derivation that finally worked was
to count newlines inside the WRITE_TX_SOURCE literal itself - the earlier attempts
counted from the start of the FILE that holds it, which is 90 lines off.

Self-test is now 35 directions, the real census is rc 0 over HEAD, and the gates.json
note for write-transactions was rewritten so it names 85 doors and the shape field
rather than the stale 104/149/6 of round 49 - a stale rationale is a defect worse than a
red gate, because nothing fails.

**NEXT UNIT:** the census now names every door shape from a count, so the next triage is
a filter rather than a read. Run the census, take the multi doors, and check each one for
the documented by-design spelling (caller opens the transaction, Store::new(&tx)) before
accepting any repair - the rule stays that a repair is accepted only when the transaction
opens BEFORE the write.
## 2026-12-12 — The census could not see a savepoint or a long literal, and both were hiding doors

The door triage of round 51 concluded by hand that every one of the 85 baselined
doors holds exactly one write, so none is a repair target. Round 52 audited the
OTHER half of that claim - the 510 "unresolved" SQL sites the census cannot
classify - to ask whether a WRITE hides inside them ungraded. The answer was no,
and the audit found two readers that had been hiding doors from the GRADED
population instead. Both are in `scripts/check-write-transactions.py`.

**TOOLING-WTXWINDOW-01 — the 400-character window.** `first_arg_sql` sliced the
argument with `strip = code[at : at + 400].lstrip()`. A SQL literal longer than
the window was cut mid-literal, `STRING_RE.match` failed at the window head
(an unterminated quote inside it), `IDENT_RE.match` failed next (the head was a
quote, not an identifier), and the site returned `("opaque", "")` — counted
UNRESOLVED and never graded. Measured directly:
`crates/kasirmu-core/src/db/cart.rs:78` `.execute(` takes a 405-character INSERT;
`STRING_RE` over the 400-character window returns `None`, over a 1,400-character
window returns a match of length 405 and `classify()` = write. Re-placing the 52
`.execute` sites the whole population reports as opaque through the checker’s own
bucket logic gave own-tx 27, tx-handle 10, conn-param 7 and **8 would-be doors**:
`cart.rs:78 save_active_cart`, `downgrade.rs:105 persist_over_quota_markers`,
`offline/remote.rs:65 mark_remote_item_applied_with_effect`,
`promotions.rs:133 create_promotion`, `roles.rs:680 restore_role`,
`staff.rs:718 update_user_in_tx`, `staff.rs:969 purge_expired_users` and
`stock_counts.rs:117 create_stock_count_with_next_number`.

**The savepoint spelled as SQL text.** `OWN_TX` matches a transaction only as a
METHOD or CONSTRUCTOR spelling followed by an open paren, so
`.execute_batch("SAVEPOINT over_quota_markers_refresh")` at
`crates/kasirmu-core/src/db/downgrade.rs:78-80` was invisible — and every
statement inside that correctly-nested savepoint graded as autocommit. New
`SQL_TX = re.compile(r"\bSAVEPOINT\s+[A-Za-z_][A-Za-z0-9_]*")` matches the
SAVEPOINT word followed by a name, and `census_family()` builds `txs` from BOTH
regexes so the ordering rule is unchanged: a savepoint opened after the write
still guards nothing. A RELEASE or ROLLBACK TO of the same name does not match,
because neither carries the SAVEPOINT word — that is the whole reason the regex
is spelled as it is.

**The repair, measured at HEAD `a62a6a7be`.** `first_arg_sql` is now index
arithmetic, not a slice: `at = _skip_ref(code, at)` (whitespace and one leading
`&`), then `code[at] == chr(34)` and `_string_end(code, at)`; `_string_end` walks
forward with `if char == chr(92): i += 2` so a backslash escapes the next
character and a Rust line continuation inside the literal is skipped whole; the
identifier branch is `IDENT_RE.match(code, at)` (a match at a position, no copy).
Result: modules 55 files / 42 sites / 12 writes / 11 unresolved — own-tx 5,
tx-handle 4, tx-param 3, conn-param 0, door 0; core-db 97 files / 1261 sites /
364 writes / 387 unresolved — own-tx 195, tx-handle 48, tx-param 0, conn-param 30,
door 91. The window fix revealed 8 doors and the savepoint fix closed 2 of them
(`downgrade.rs:83` and `:105`), so the net move is 85 doors to 91 — 87 single and
4 multi.

**The 4 multi doors, read by hand, are not violations.** `staff.rs`
`create_user_in_tx` and `update_user_in_tx` are the same by-design family round
51 already accepted (doc `staff.rs:572-579`: the caller must already hold a
transaction on this connection; callers do `Store::new(&tx)` at `staff.rs:540`,
`profile/user.rs:147`, `provisioning.rs:846`). `staff.rs:969`
`purge_expired_users` is a single-statement UPDATE once the window is closed —
it is multi only in the fixture-like reading, and the door list grades it single
now. `downgrade.rs` `persist_over_quota_markers` is the savepoint case, now
recognized and closed. So the shape count is 87 single / 4 multi and every multi
is by design.

**Baseline re-taken.** `scripts/write-transactions-baseline.json` holds 91 doors:
7 new ones accepted with a shared round-52 note ("a single autocommit statement
is its own SQLite transaction, so one uncovered write is not an atomicity gap;
the door is accepted so the gate can refuse a NEW one") and the 1 stale entry
`crates/kasirmu-core/src/db/downgrade.rs:83:.execute` withdrawn. The wire format
was proven first: `json.dumps(old, indent=2, ensure_ascii=False) + chr(10)`
reproduces the committed file byte-for-byte (a `sort_keys=True` variant does not,
so do not sort).

**Self-test grew to 36 directions.** A fixture fn `sql_text_savepoint_write`
appended at the END of `WRITE_TX_SOURCE` (so the accepted-case door line numbers
do not move) opens a savepoint through `execute_batch`, runs two writes in a
closure, then RELEASE on Ok and ROLLBACK TO on Err. Three new directions: own-tx
5 → 7, unresolved 1 → 4 (the three `execute_batch` SAVEPOINT/RELEASE/ROLLBACK
sites classify as neither read nor write, which is honest), and the named one —
"a savepoint opened as SQL text through execute_batch is a transaction",
asserting `fn sql_text_savepoint_write` is not a door. The floor numbers in the
`measured` dict and both measured docstring lines were re-derived from the new
census.

**Two kill proofs, both reverted afterwards and the file restored
byte-identical.** KP5 dropped `SQL_TX` from `census_family` and the savepoint
fixture fn produced 2 new doors (rc 1, "2 new door(s)" naming
`modules/repository.rs:165` and `:166` inside `fn sql_text_savepoint_write`).
KP6 restored the 400-char slice: the census fell to 312 writes / 84 doors / 7
stale baseline entries (rc 1), naming `promotions.rs:133`, `roles.rs:680`,
`staff.rs:718`, `staff.rs:969`, `stock_counts.rs:117`, `offline.rs:550` and
`suppliers.rs:263`. A first KP6 draft was itself a bad mutant — it replaced
`hit.group(1)` with `STRING_RE.group(1)` and crashed with AttributeError, which
detects nothing; the fix was `hit.group(1)` and keeping `_skip_ref` in place, so
the ONLY thing that changes is the window.

**The unresolved population stays honest.** A probe resolving a first-argument
identifier against a `let`-bound plain string literal in the same file scope
resolves exactly ONE of the 524 unresolved sites —
`crates/kasirmu-core/src/db/products_stock_adjust/ledger.rs:222`
`.prepare_cached(`, whose `insert_sql` is a plain INSERT literal. That fn opens
`let tx = self.conn.unchecked_transaction()?;` at `ledger.rs:179` before the
write, so it grades own-tx once resolved and is NOT a door: resolving it would
not move the verdict. Everything else unresolved is a `params!()` argument whose
SQL was already graded at the prepare above it, a `format!()`/dynamic WHERE the
census deliberately refuses to guess at, or `rusqlite::params![]/
params_from_iter()`.
## 2026-12-12 — The census could not see a BEGIN IMMEDIATE, and both doors it hid were real

**Round 51 second finding, TOOLING-WTXBEGIN-01.** The door triage the round-57 row queued
finished first: every one of the 91 baselined doors read as a SINGLE statement except the
four already-baselined-by-design multi doors (`staff.rs:629`, `:648`, `:718`, `:764` —
`create_user_in_tx` and `update_user_in_tx`, caller-held per the `staff.rs:572-579` note with
`Store::new(&tx)` at `staff.rs:540`, `profile/user.rs:147`, `provisioning.rs:846`). A single
autocommit statement is its own SQLite transaction, so a one-write door is not an atomicity
gap, and no door in that tier earns a repair. The by-hand audit of the highest-traffic ones
agreed: `image_refs.rs:63` `ref_image` is an `INSERT OR IGNORE` with `ON CONFLICT refcount+1`,
so the upsert IS the read-modify-write and is atomic; `image_refs.rs:87` `unref_image` is a
guarded `UPDATE refcount = MAX(refcount - 1, 0)`; `stock_counts.rs:117` allocates its
`count_number` inside the statement (`SELECT CNT-suffix MAX+1`), so there is no
SELECT-then-INSERT window.

The audit did find a defect, in the opposite direction. `SQL_TX` in
`scripts/check-write-transactions.py` recognized a transaction opened as SQL TEXT only when
it was spelled `SAVEPOINT <name>` — the round-52 widening. A transaction opened as
`execute_batch("BEGIN IMMEDIATE")` was therefore invisible to `OWN_TX` as well, and every
statement inside it graded as an autocommit door. Two real doors wore that clothes, both
found by a `git grep "BEGIN"` census over the graded trees (51 lines: 2 code, 49 comment
prose, and `mask_comments()` blanks comments while preserving string contents so the regex
never sees the prose):

- `crates/kasirmu-core/src/db/popularity.rs:982` — `self.conn.execute_batch("BEGIN IMMEDIATE")?;`,
  then a closure at `:984-991` holding the `prepare_cached` UPDATE at `:986`,
  `COMMIT` at `:994` / `ROLLBACK` at `:998`.
- `crates/kasirmu-core/src/db/stock_counts.rs:112-114` — `let owned = self.conn.is_autocommit();`
  `if owned { self.conn.execute_batch("BEGIN IMMEDIATE")?; }`, then the write at `:117` and
  the commit-or-rollback at `:175-180`.

The census UNDERCOUNTED protection, so removing those two baselined rows repairs the reader
rather than accepting debt.

**The fix** widened `SQL_TX` to a shared opening-word test — `SAVEPOINT <name>` OR
`BEGIN [IMMEDIATE|DEFERRED|EXCLUSIVE]`. The trailing `\b` keeps `BEGINNING` from matching; a
COMMIT / ROLLBACK / RELEASE does not match because none carries the opening word; and
`census_family()` already feeds the same position comparison from both regexes, so a
transaction opened after the write still guards nothing.

**Measured before / after over the whole graded population** (both checker versions
snapshotted, each run `--root <repo> --baseline-file scripts/write-transactions-baseline.json
--report-only --json`): core-db own-tx 195 → 197, door 91 → 89, single 87 → 85, multi 4,
every other bucket identical (97 files / 1261 sites / 364 writes / 387 unresolved,
tx-handle 48, tx-param 0, conn-param 30). No NEW door appeared, so the widening moved
exactly the two intended rows into own-tx and nothing else.

**Baseline withdrawal** — the two now-stale entries were withdrawn from
`scripts/write-transactions-baseline.json`, which holds 89 doors again, and the `_note`
records the real reason (the transaction WAS there and the reader could not see it) rather
than deleting silently. The wire format was re-proven first:
`json.dumps(old, indent=2, ensure_ascii=False) + chr(10)` is byte-identical to the HEAD blob,
so the diff is a pure subtraction of two rows plus one appended paragraph.

**Self-test 37 directions** — a new fixture fn `sql_text_begin_write` at the END of
`WRITE_TX_SOURCE`, which opens `execute_batch("BEGIN IMMEDIATE")`, runs one write inside a
closure, then COMMIT on Ok and ROLLBACK otherwise, plus the direction "a BEGIN IMMEDIATE
opened as SQL text through execute_batch is a transaction". The fixture population
expectations moved own-tx 7 → 8 and unresolved 4 → 7 (the three `execute_batch` calls
classify as neither read nor write and land UNRESOLVED, which is honest), and the module
docstring gained a `ROUND-51 ADDENDUM` paragraph with its totals now reading 89 doors.

**Kill proof KP7** — the BEGIN alternative alone removed on a scratch copy written IN PLACE
as `scripts/_t.py`, because a mutant copied outside `scripts/` dies on its relative import
instead of being graded. The self-test fails with `expected 8, got 7` and
`expected (8, 7), got (9, 8)`; the real census fails with `2 new door(s)` naming exactly
`popularity.rs:986` `recompute_popularity_batch` and `stock_counts.rs:117`
`create_stock_count_with_next_number`. The mutant was deleted and the checker restored
byte-identical (`cmp` clean).

Committed as `5511effd7` — `fix(tooling): see a BEGIN IMMEDIATE opened as SQL text as a
transaction`, three files, +67/-22. Full gate sweep after the commit: the 8 meta checkers
(verify-gate-completeness, check-gate-runners, verify-selftests-wired 114 of 116,
verify-runner-commands 251 refs, verify-runner-claims 10 claims, verify-ci-docs-drift
0 drift, verify-workflow-syntax 5 workflows, verify-release-workflow) all exit 0, plus
check-docs-budget, verify-root-policy, check-ci-python-pin, check-comment-script-names, the
three citation gates, check-entry-point-guard, check-dead-refs, `json.tool` on both JSON
files and `bash -n scripts/check.sh`.

## 2026-12-12 — The census could not see a savepoint with a QUOTED name, so the undercount direction got its third repair

The round-58 plan row asked for the same shape-ward run again: take the 89 remaining doors
(85 single, 4 multi) by write traffic and check each fn for a third opening spelling a
Rust-method match could miss, before accepting any repair. The answer is a NEGATIVE census,
and it is worth recording because it decided the round rather than any door.

CENSUS A — every transaction-opening spelling over the graded trees
(SAVEPOINT|BEGIN|savepoint|Savepoint|unchecked_transaction|immediate_transaction|
with_transaction|Transaction::new) measures 163 candidate lines, of which exactly 4
carry an opening word in CODE: three BEGIN and one SAVEPOINT. All four are the
already-known sites — downgrade.rs:80 (the round-52 savepoint fix), popularity.rs:982
and stock_counts.rs:114 (the round-51 BEGIN IMMEDIATE fix). The lower-case savepoint
names at downgrade.rs:146 and :156 sit inside error-format strings, which the
upper-case SQL_TX correctly cannot match. Everything else in the 163 is
unchecked_transaction or Transaction::new_unchecked, which OWN_TX already owns.

CENSUS B — each of the 89 door fns walked forward from its header for an unmatched
begin/savepoint spelling measures 5 hits, ALL of them comments that mask_comments()
blanks: image_refs.rs:342 and :350, staff.rs:575, tables.rs:318. No production site
carries a third unmatched opening spelling, so no repair is due and the unit becomes a
blind-direction READER widening — the honest outcome, not a manufactured door.

The three spellings the plan row named were each dispositioned with a measurement rather
than a guess: a bare execute_batch("BEGIN") string is ALREADY covered, because the
round-51 widening makes the mode word optional (and appears nowhere); a SAVEPOINT
whose name is a bind (SAVEPOINT ?1) appears nowhere and is not valid SQLite, because a
savepoint name is a name — plain or quoted — never a bind; and
with_immediate_transaction is ALREADY covered, because OWN_TX carries no leading
boundary, so the immediate_transaction tail matches inside
with_immediate_transaction().

The one real gap the same census found: SQL_TX accepted a savepoint name only as a
plain [A-Za-z_][A-Za-z0-9_]* identifier. The SQLite grammar treats a savepoint NAME as
a name — a quoted identifier or a string literal — so SAVEPOINT "over_quota" is the same
statement as SAVEPOINT over_quota. A fn opened that way would grade every statement
inside it as an autocommit DOOR: the census baselining debt for protection the code
already had, the same undercount direction as TOOLING-WTXBEGIN-01.

THE FIX (commit c93078432, fix(tooling): see a savepoint with a QUOTED name as a
transaction, 2 files, +91/-4). SQL_TX now accepts a plain name, a double-quoted name,
or a single-quoted name, each quote branch carrying an OPTIONAL leading backslash, because
mask_comments() preserves string contents RAW and a Rust escaped quote reaches the regex
as those two characters rather than as one quote. The inner group backtracks correctly, so
an escaped closing quote still closes the name. Proof pairs measured through the module:
plain name MATCH, escaped-double-quoted name MATCH, escaped-single-quoted name MATCH,
RELEASE / ROLLBACK TO / BEGINNING NO MATCH, BEGIN and BEGIN IMMEDIATE MATCH.

The fixture gained fn sql_text_savepoint_quoted_write at the END of WRITE_TX_SOURCE —
it opens SAVEPOINT "round_52_q", writes twice in a closure, and RELEASEs or ROLLBACK TOs
the same quoted name — plus one new direction, a savepoint with a QUOTED name opened as
SQL text is a transaction. Population expectations moved own-tx 8 -> 10 (the fn adds TWO
covered write sites, one per statement) and unresolved 7 -> 10 (its three execute_batch
calls classify as neither read nor write, which is honest). Self-test: 38 directions,
OK.

MEASURED EFFECT, decisive and identical by design: the report-only census after the
widening reads core-db 97 files / 1261 sites / 364 writes / 387 unresolved — own-tx 197,
tx-handle 48, tx-param 0, conn-param 30, door 89 (85 single + 4 multi) — and modules 55/42/
12/11, door 0. Those are exactly the numbers frozen at a5afcefa9: no new door, no stale
baseline entry, and the judging run (no --report-only) also exits 0.

KILL PROOF KP8: removing the two quoted-name branches fails the self-test with the
distinct door name fn sql_text_savepoint_quoted_write, the direction a savepoint with a
QUOTED name ... at expected False / got True, the population splits at expected (6, 2) /
got (6, 4), and a baseline-accepted door at expected 0 / got 1. The real census over the
mutant is unchanged at 89 doors because no production site uses the spelling — which is
the honest blind-direction story: the FIXTURE is the detector and the census is the
no-collateral evidence.

The gates.json row write-transactions gained a ROUND-52 ADDENDUM paragraph, and the
19 stray newlines the round-51 insertion left mid-sentence (they had serialised as
literal backslash escapes in the JSON diff) were normalised to spaces.

VERIFICATION at c93078432, all exit 0 unpiped: self-test 38 directions; report-only and
judging censuses; the 8 meta checkers (verify-gate-completeness, check-gate-runners
5 workflows / 1 tooling exemption / 13 self_test commands, verify-selftests-wired 114 of
116, verify-runner-commands 251 refs, verify-runner-claims 10 claims, verify-ci-docs-drift
0 drift, verify-workflow-syntax, verify-release-workflow); check-docs-budget OK;
verify-root-policy clean; the 3 node citation gates (citation drift no findings, comment
citations no findings, comment script names clean over 62 runner files); the docs-auditor
trio (check-dead-refs 0 unresolved, check-adr-status 0 drift, check-api-surface CLEAN);
json.tool on gates.json and the baseline; bash -n scripts/check.sh. Both my paths
(scripts/check-write-transactions.py, scripts/gates.json) clean afterwards; 23 dirty
leftovers, all other lanes.

The durable lesson, saved to agentmemory: the third-spelling hunt is a NEGATIVE census
first — measure every opening spelling over the graded trees AND walk every door fn, and
only then decide repair vs widen. Two censuses in opposite blind directions is what
separated a real gap (the quoted NAME) from the three spellings that only looked open.

### THE PROMOTION — the fifth traversal of the arc (commit `6b6df1f52`)
ci(static-gates): run the write-transaction door gate, so its label is required


The gates.json row `write-transactions` carried the sentence "Promotion needs the two
dev-ci.yml#static-gates steps first, then the flip" since round 49, and the arc has now
been walked a FIFTH time (entry-point-guard round 18, citation-drift round 35,
comment-citations round 41, ci-python-pin round 44).

**Placement and cost.** The two steps sit after the comment-citations / CI-python-pin
pair and BEFORE the `# ORDERING RULE FOR THIS JOB` comment, so the ascending-cost rule
the job states stays true. Cost measured unpiped first: **0.42s for the gate, 0.13s for
the self-test**. The gate needs no `--root` / `--baseline-file` flags in CI, because
`main()` defaults the root to the script's own repository and the baseline to
`scripts/write-transactions-baseline.json`, and it reads HEAD through ONE
`git cat-file --batch` round trip, so a lane mid-edit through `crates/kasirmu-core/src/db`
cannot redden it.

**The flip.** `scripts/gates.json` row `write-transactions`: status `advisory` ->
`required`, and the row gained `"ci": {"workflow": "dev-ci.yml", "job": "static-gates"}`.
The wire format was re-proven before the edit
(`json.dumps(data, indent=2, ensure_ascii=False) + chr(10)` byte-identical to the HEAD
blob, 220,805 bytes) and the non-ASCII count was asserted unchanged at 28.

**The proof a promotion is satisfiable** is `scripts/verify-ci-docs-drift.py` exit 0 -
"0 drift item(s)" - because that checker grades that a required row must name a job that
really runs it and that the job must NOT carry `continue-on-error: true`. With it:
`verify-runner-claims.py` 10 claims hold, `verify-workflow-syntax.py` 5 workflows,
`verify-gate-completeness.py`, `check-gate-runners.py` (declared runners resolve,
13 self_test commands), `verify-runner-commands.py` 253 script references (was 251 - the
two new steps), `verify-selftests-wired.py` 114 of 116, `verify-release-workflow.py`.
Both new steps were also executed verbatim as CI invokes them
(`python3 scripts/check-write-transactions.py` and with `--self-test`): rc 0 each, the
census reading core-db 97/1261/364/387 own-tx 197, door 89 (85 single + 4 multi), modules
door 0, and the self-test at 38 directions.

The consequence is the point of the gate: a NEW uncovered SQL write is now refused at PR
time rather than accumulating silently between by-hand sweeps - which is the whole
reason the 89 doors are baselined with per-door notes instead of waived.
## 2026-12-12 — The caller-held door claim is a sentence; now it is a census

The transaction-door gate grades its four doors and accepts 89 of them in a baseline.
Four of the 89 are a different shape: they hold TWO statements, so autocommit really does
lose atomicity there, and their own doc comment says the caller must already hold a
transaction. That claim has never been graded by anything. The doors it is about are

    crates/kasirmu-core/src/db/staff.rs:629  fn create_user_in_tx   (multi, 2 writes)
    crates/kasirmu-core/src/db/staff.rs:648  fn create_user_in_tx   (multi, 2 writes)
    crates/kasirmu-core/src/db/staff.rs:718  fn update_user_in_tx   (multi, 2 writes)
    crates/kasirmu-core/src/db/staff.rs:764  fn update_user_in_tx   (multi, 2 writes)

and their callers, verified by hand before the mode existed: staff.rs:540 in fn create_user
(unchecked_transaction at :539), staff.rs:683 in fn update_user (at :681),
crates/kasirmu-core/src/db/profile/user.rs:147 in fn create_user_with_profile (at :145,
Store::new(&tx) then the call, commit at :186, rollback at :173),
crates/kasirmu-core/src/db/provisioning.rs:846 in fn create_owner_in_tx (a &Connection
param — the two-hop case: its own caller provision_device opens at :419, passes tx at :523,
commits at :425), crates/kasirmu-bridge/src/staff.rs:809 in fn update_staff_scoped
(at :773), apps/mobile-tauri/src/commands/staff.rs:429 in the same-named fn (at :391).
apps/desktop-tauri/src/commands/staff.rs:271 delegates to the bridge fn, so it has no
call site of its own. Seven further textual hits are comment prose that mask_comments()
blanks before anything reads them.

WHAT WAS BUILT. `--callers` in `scripts/check-write-transactions.py` adds one more
population to the same census: every tracked production `.rs` in the repo (git ls-files
minus `_tests.rs` and `tests/`), read in the same single `git cat-file --batch` round trip
because the two door families are a subset of it. It takes the fn names of the multi-write
doors, resolves every call site of each name, and grades the one thing the note claims —
does the enclosing function open a transaction BEFORE the call? A call site classifies as
`own-tx` (OWN_TX or SQL_TX before the call), `param` (a `&Transaction`/`&Connection` sig),
`self` (the definition itself, named and never graded) or `no-tx` (everything else). Only
the last bucket fails. The population floor is `multi_fns: 1`, so a fixture or a tree with
no multi door exits 2 rather than reading clean, and the verdict folds into exit 1 —
`return 1 if (new or stale or unprotected) else 0`.

MEASURED. Over HEAD 50f8871eb the unchanged door census is core-db 97 files / 1261 sites /
364 writes / 387 unresolved, own-tx 197, tx-handle 48, tx-param 0, conn-param 30, door 89
(85 single / 4 multi); modules door 0. The new line: `caller census: 2 multi-write fn(s),
6 protected call site(s), 0 without a transaction in the caller` — five own-tx, one param,
six sites, reproducing the hand census exactly. Self-test 45 directions (was 38), the new
family driving a five-file fixture tree with its own tempdir so it does not disturb the
shared one.

THE DEFECT THE FIXTURE EXPOSED, which is the reason this mode was nearly abandoned. The
self-test helper ran `main()` with `--callers` on its FIRST pass to harvest the doors, so
the `CALLER_FLOOR` refusal fired before anything was printed, `json.loads("")` raised, and
the assertion message — "caller census printed nothing: rc=2 stderr= floor: 0 multi-door
fn(s) in the graded population" — read as a census failure while it was a correct verdict.
The repair was in the helper, not the checker: capture rc and both buffers and treat an
empty stdout as a verdict (`return {}, rc`). Four splice defects came with it (trailing
commas on the fixture strings building 1-tuples; a `+ NL,` joiner that was also a tuple;
an `mkdir` that never ran; a dead seed-argument line), and one wrong turn where five
verification passes over the fixture file listing were spent proving a tree that was
never wrong — the value that was wrong was the door list the helper carried.

WHY IT IS NOT A CI STEP. It traces 812 production files instead of two families, and what
it grades is a claim about a triage note rather than a change a PR introduces; the record
lives in the dev-ci.yml comment block beside the gate instead. It is the local instrument
for the next door-triage round, and it runs in 0.4s.

Open for the next rounds: the 85 single-statement doors are not atomicity gaps and need no
repair, so the remaining work is a triage of the 4 multi doors — which those census says
are all caller-held and correctly so — and the conn-param bucket of 30, which the census
cannot see by construction.


THE KILL PROOF (recorded after the commit, because it belongs with the mode). The own-tx
branch of `caller_sites` was disabled in place as `scripts/_t.py` — `opened = any(m.start()
< offset for m in OWN_TX.finditer(...))` replaced by `opened = False` — and the live census
answered as it should: `caller census: 2 multi-write fn(s), 1 protected call site(s), 5`
without a transaction in the caller` and exit 1, naming `crates/kasirmu-core/src/db/staff.rs:683`
fn update_user among them. The two other branches were already pinned by fixture directions
(a masked prose mention that must not count, a &Connection param that must read as `param`),
so this mutant closes the one class the fixture could not: a real tree where five of the six
call sites do hold transactions. `scripts/check-write-transactions.py` was then restored and
`cmp` against the HEAD blob reported identical.

## 2026-12-12 — The bucket that could not be reached now records a row per write

The round-54 triage of the `conn-param` bucket ended in a negative verdict — 30 sites,
12 of them in four multi-write fns, every call site protected, no repair earned — and a
negative verdict is exactly what a census that names nothing cannot deliver. The bucket is
COUNTED and NEVER GRADED, which was read for years as "nothing here to see". Measured over
`scripts/write-transactions-baseline.json` and the live checker, that reading had two blind
spots rather than one:

1. **No per-site listing.** `census_family()` increments the `conn-param` bucket and records
   no row, so a hand audit had to replay the whole classification ladder from outside the
   checker to answer "which sites are these?" — the probe (`/tmp/probe54b.py`) replays it
   faithfully and names the same 30 rows over 10 files, but that work is unreproducible by
   anyone who does not know the internals.
2. **Multi-write fns inside the bucket are invisible to `--callers`.** The round-53 caller
   census traces `multi_door_fns(doors)`, i.e. doors only. Two or more writes behind a
   `&Connection` parameter is the same shape as a multi door — two or more statements that
   SQLite will not wrap together — and a caller that stops opening its transaction converts
   accepted debt into an atomicity gap with no gate red, precisely the gap round 53 closed
   for the four multi doors.

Four fns wear that shape at HEAD: `loyalty.rs` `earn_points_with_conn` (3 writes, `:650`,
`:708`, `:730`), `loyalty.rs` `reverse_loyalty_on_refund` (2, `:858`, `:874`),
`assignments.rs` `write_assignment_scope_on` (5) and `audit.rs`
`set_audit_rate_limit_for_test` (2, a `cfg(test)` helper). The round-54 hand census already
read every production call site of all four — 10 own-tx, 4 param, 0 self, 0 no-tx, 0
unprotected — so the widening had to reproduce that verdict rather than invent one.

The repair records a row per conn-param write and keeps the bucket ungraded. `census_family()`
gains a `conn_rows` recorder (file, line, fn, call, sql) beside the bucket it already
increments; `conn_multi_fns()` mirrors `multi_door_fns()` exactly (a fn holding more than one
row); `caller_census()` traces the UNION of door and conn names, tags every site with the
shape it came from, and raises a `CensusError` for a traced name with no call site anywhere
in the walked population. A `&Connection` parameter may validly carry a caller-opened
transaction — rusqlite `Transaction` derefs to `Connection` — so the bucket stays counted
and never graded, and the caller rule is applied to its multi-write fns rather than to the
bucket.

**The cross-check that makes a widening safe.** `census_family()` records one row per write
AND increments the same bucket, so the two numbers are equal on every tree by construction.
That is why a disagreement means one of the two paths died, and why the only safe reading of a
silently narrowed census is to refuse it: `conn_recorder_violation()` compares the recorded
row count with the aggregate from the same scope (`scope_conn_total()`) and a disagreement
raises before the floor. The `conn-param` bucket is the one place this census cannot grade, so
a green line over it reads as "nothing to see" and a recorder that fell off would be invisible
— the same asymmetry `--callers` was built for in round 53, one bucket further out.

Measured over HEAD `7870f7b54` after the edit: the door census is unchanged — core-db 97
files / 1,261 sites / 364 writes / 387 unresolved, own-tx 197, tx-handle 48, tx-param 0,
conn-param 30, door 89 (85 single + 4 multi), 0 new, 0 stale; modules door 0 — while the
caller census widens from **2 multi-write fns / 6 sites to 6 fns / 14 sites**:
`door_fns` `[create_user_in_tx, update_user_in_tx]`, `conn_fns`
`[earn_points_with_conn, reverse_loyalty_on_refund, set_audit_rate_limit_for_test,
write_assignment_scope_on]`, counts own-tx 10 / param 4 / self 0 / no-tx 0, unprotected empty
— which is the round-54 hand verdict, reproduced. So no repair is earned for the four fns,
and the widening is a detector rather than a change. Self-test 45 -> 58 directions.

Three kill proofs, each mutated in place as `scripts/_t.py` and restored byte-identical
afterwards (`cmp` clean, mutant deleted): **KP8** disables the `conn_rows` append — detected
in BOTH directions, the self-test and the real census, with `conn-param recorder and aggregate
disagree: 0 recorded row(s) vs 30 counted - a census that stopped recording would report the
conn-param population clean without reading it`; **KP9** raises the `conn_multi_fns`
threshold from `> 1` to `> 3` — detected by the self-test on the `conn_fns` direction; **KP10**
removes the no-call-site refusal — detected by the self-test with `a traced conn-param fn with
no call site is refused: expected 2, got 0`. The first KP8 draft was thrown away because it
renamed the call target instead of disabling the call and crashed with `NameError`, which
detects nothing.

The durable lesson: a bucket that is counted and never graded must still RECORD per site,
because a count names nothing. Aggregate-only counting is not neutrality — it is the shape
that hides a caller-owned door from every gate that reads the bucket, and the fix is the same
in every lane: record the row, then let the existing rule reach it.
## 2026-12-12 — The bucket that is graded never said who opened the handle

The `tx-handle` receiver bucket was the third direction the transaction census could not
reach, and the shape of the blindness is worth naming precisely, because it is the opposite
of the round-51 and round-52 defects. Those two readers **undercounted protection**: a
transaction opened as SQL text was invisible, so real doors were baselined as debt. This one
**overcounted debt as safety**: a write whose receiver is spelled `tx` was graded PROTECTED
and the census stopped there, so nothing ever asked who opened the handle the callee
receives. A callee taking `tx: &Transaction` and writing two statements through it is
caller-owned by exactly the rule `census_family()` already enforces for doors — and ten such
fns exist at HEAD.

The dry census first: the 10 fns holding 2+ tx-handle writes, every one taking
`tx: &rusqlite::Transaction<_>` or `tx: &Connection` — `fiscal.rs`
`claim_statutory_number_for_sale` (2), `kds.rs` `create_kds_order_with_target_in_tx` (2),
`kds_orders.rs` `cancel_kds_orders_for_sale_in_tx` (2), `products_stock_adjust/adjust.rs`
`adjust_stock_at_location_with_reason` (3) and `check_stock_threshold_and_alert_in_tx` (2),
`products_stock_query.rs` `adjust_stock_in_tx` (2) and `create_product_if_absent_with_tx` (3),
`provisioning.rs` `provision_device_inner` (10, and its parameter is `tx: &Connection`, so its
writes grade tx-handle by the receiver rule and NOT conn-param, because the ladder tests
`recv_tx` first — the gap this round closes is exactly that ordering), `tax/scopes.rs`
`clear_tier_default` (3), and `modules/inventory/src/handlers.rs` `handle_line` (4).
19 more fns hold exactly one, and a single tx-handle write is not a caller claim at all.

`census_family()` now appends one row per tx-handle write (file, line, fn, call, sql) when a
recorder is passed, mirroring the round-54 conn-param append. The cross-check that makes the
widening safe is the same one: the recorder and the aggregate are fed by the same write, so
`tx_recorder_violation()` refuses a tree where the two disagree — a recorder that stopped
appending would report the ONE bucket this census GRADES as clean without reading it, and the
reader would believe it. `tx_multi_fns()` mirrors `multi_door_fns()` and `conn_multi_fns()`
exactly; `caller_census()` traces the union of all three fn sets; a site carries the shape it
came from, with tx beating conn beating door because one fn can sit in two buckets; and the
no-call-site refusal is a loop over the two handle buckets so a silently narrowed population
cannot read as a zero-site green.

Measured over HEAD `b6b3ad16d`, reproducing the round-54 hand census exactly and closing the
one name it had left unmeasured: 16 traced fns (2 door + 4 conn-param + 10 tx-handle), 53 call
sites, 36 own-tx / 17 param / 0 self / 0 no-tx, unprotected `[]`. The tx half alone is 39
sites (26 own-tx, 13 param) and includes `claim_statutory_number_for_sale` at
`fiscal.rs:590` `fn issue_tax_invoice_for_sale`, `sales_checkout.rs:923
`fn complete_sale_deduction_core` and `sales_lifecycle.rs:741
`fn complete_sale_with_resolved_shortfalls_in_locations`, which the hand census had not
reached. The DOOR census is unchanged — core-db own-tx 197, tx-handle 48, conn-param 30,
door 89 = 85 single + 4 multi; modules door 0 — so the widening adds no door and withdraws no
baseline row, which is the no-collateral evidence that the tx bucket was protection all
along and never debt.

### THE SELF-DEFECT — a kill proof that proved nothing, found by strengthening a direction

The pure recorder halves and the two floor refusals initially asserted the exit code alone.
Exit 2 is shared by the caller floor, the population floor and the no-call-site refusal, so a
direction written for one refusal **passed under a mutant that removed the very refusal it
was written for**. `callers_of()` now returns a third value (stderr) and the three directions
assert the refusal TEXT. A second self-defect in the same edit: renaming the refusal labels
to the real bucket names (`tx-handle` / `conn-param`) silently broke every run, because the
per-site shape tag still carried `tx` / `conn` and the refusal then fired on a healthy tree —
the fix decoupled the bucket label (what the message names) from the shape tag (what the
report groups by) in the loop tuple.

Kill proofs, each mutated in place as `scripts/_t.py` and restored byte-identical afterwards:
KP8 disabling the recorder append (real census, `0 recorded row(s) vs 52 counted`); KP9 a
second append mutant writing into `conn_rows` instead (`89 recorded row(s) vs 52 counted`);
KP10 neutralising `tx_recorder_violation` — the self-test red while the real census stays
green, which is exactly why the pure halves are asserted; KP11 raising `tx_multi_fns` to
`count > 0` (29 fns / 95 sites instead of 10 / 39); KP12 dropping the tx entry from the
no-call-site loop; KP13 removing the shape priority (real census naming all ten fns).

`--callers` stays outside CI for the round-53 decision: it walks the repo-wide production
`.rs` population and grades a triage claim about baselined debt rather than a change a PR
introduces.
## 2026-12-12 — A bind array is not an SQL argument

The fourth direction the transaction census could not reach, and the first that was pure
bookkeeping rather than a shape of write. `first_arg_sql()` reads the first
argument of a SQL call as the SQL it runs; when that argument is a rusqlite BIND array —
`stmt.execute(params![id])`, `stmt.query_row(rusqlite::params![id], ...)` —
there is no SQL in it at all. The SQL was graded at the `prepare`. The census read the
bind array as an unresolvable SQL ident, filed the site UNRESOLVED, and moved on: a real write
through an already-prepared Statement handle joined no bucket, and the door census could not
see it. The `execute(params![..])` shape is a WRITE, so the blind spot sat exactly
where it hurts most.

The measurement: the 284 ident-shaped unresolved sites inside the 398 collapse to **14 distinct
names**, and **235 of them are a bind array** — `params` 196, `rusqlite` 21,
`param_refs` 10, `bound` 4, `binds` 2, `params_refs` 1, `ids_only` 1.
So three-quarters of the "unresolved" population was never a SQL question at all. Ten of the
bind sites are `.execute(params![..])` writes through a prepared handle, and the
stock-movement insert in `products_stock_adjust/ledger.rs` is the one the repair promoted:
its `let insert_sql = "INSERT INTO stock_movements ..."` beside a
`for (product_id, shortfall, sku) in shortfalls` loop was graded UNRESOLVED at HEAD and
is graded own-tx now.

Two changes, and they are separable. `BIND_ARGS` skips a first argument whose name is
one of the seven measured bind spellings — guarded by `consts.get(sql) is None`, so a
binding that DOES resolve keeps its grade, which is why `const_named_params` (a
`let params = "INSERT ..."` beside a `stmt.execute(params)` call) still earns a door.
And `let_map()` resolves `let <name> = "literal"` the way `const_map()` already resolved
`const|static` — **per function**, not file-scoped.

### THE SELF-DEFECT I SHIPPED — the file-scoped shadow, and why the two-regex split is the fix

The first widening folded `let` into `CONST_RE` itself, which made the file-scoped
`const_map()` resolve a `let params = "INSERT ..."` in ONE fn for a bind call in a
DIFFERENT fn — cross-fn shadow. Measured on the fixture: tx-param 0 → 2, conn-param 3 → 4,
sites 39 → 47, writes 26 → 33. `const_map()` stays file-scoped because consts really are
file-scoped; the let binding gets its own regex and its own fn-scoped map, merged per fn in
`census_family()` as `consts = {**file_consts, **let_map(body)}`. The real tree holds no
`let <bind-name> = "literal"`, so the census numbers did not move under that mutant —
the fixture is the only place the defect is pinned, and it stays pinned. A second and smaller
defect in the same edit: the skip first sat AFTER `sites += 1`, so a skipped bind call was
still counted as a SQL site (fixture sites 47, not 44). Moving it before the count, exactly
like the existing `PREPARE_TAIL` chase, is what makes the declining site count honest.

### THE MEASUREMENT, and why the door count is the number that matters

Both runs with identical args, the HEAD copy of the checker kept as the control:

| | HEAD | after |
|---|---|---|
| sites | 1,303 | 1,068 |
| unresolved | 398 | 162 |
| writes graded | 376 | 377 |
| own-tx | 200 | 203 |
| tx-handle | 48 | 52 |
| conn-param | 30 | 30 |
| tx-param | 3 | 3 |
| doors | 89 | 89 |

Doors UNCHANGED, no baseline row withdrawn, no new door — the same no-collateral evidence the
last three rounds produced, and it is the point of the census family: a repair that moved a
door would be a repair that changed a claim about DEBT, and this one changed only how much of
the tree the census can NAME. Per-file diffing showed exactly one file moving a write
(`ledger.rs` 0 → 1, own-tx) and the other movers losing only unresolved rows.

### KILL PROOFS KP14–KP18

KP14 `BIND_ARGS = frozenset()` — the inflation defect returns, census sites 1,261 and
unresolved 386 (+227 each). KP15 the skip moved back after the count — the census still names
227 rows it does not grade, and exactly ONE fixture direction fails (the sites column of the
new `(44, 10)` pair), which is the proof that column is load-bearing. KP16 the precedence
guard dropped — `const_named_params` loses its door (9, 8 names). KP17 `let_map()` dropped
— the `ledger.rs` write is lost again (writes 365 → 364, unresolved 159 → 160). KP18
`let` folded into `CONST_RE` — the cross-fn shadow, caught by the fixture and by
nothing else. Self-test 71 → 72 directions; census rc 0; `--callers` still reports 16
multi-write fns, 53 protected call sites, 0 without a transaction in the caller.

### WHAT IS LEFT, STATED HONESTLY

The unresolved population is 162 rather than 398 and is an honest unknown rather than a
bookkeeping artefact: about 90 of them are ident-shaped, 9 of the 14 names are
`format!`/`Lazy`-built and cannot be resolved without evaluating the template, and the
remainder are opaque. That is the next unit on the recorded plan, and round 52 already walked
it by hand and found exactly one write inside an existing transaction — so the expected yield
is one more promotion, if that. The honest framing is that this round did not find a bug; it
removed 236 rows of noise so the next round reads a population it can actually judge.

## 2026-12-13 - The param grade was an assumption, and the chain walk tested it

The `--callers` census grades a site whose caller takes a `&Connection` parameter as `param`, and
that word is a judgement about a frame it never reads: the door belongs to the caller's caller, and
nothing in the census looked at the frame that opens it. Round 53 chased that assumption by hand
for one fn. This round shipped the chase as a mode, `--chains`, and measured what it says about
every traced fn in the tree.

The traffic question came first, because the recorded unit was the walk of the recorded conn rows
BY WRITE TRAFFIC. There are 30 conn rows across 22 distinct fns; every one of those fns has exactly
ONE call site, and every one of those sites is `param`. Write traffic is `write_assignment_scope_on`
5, `earn_points_with_conn` 3, `reverse_loyalty_on_refund` 2, `set_audit_rate_limit_for_test` 2, and
18 fns at 1 write - so widening the trace past the four multi-write fns `--callers` already traced
would add 18 names and change no verdict. That answered the recorded unit's first half, and the
second half needed the walk.

`chain_terminals(name, sites_of, origin, depth, seen, defs_of)` follows a chain only while each frame
takes the handle as a parameter, and stops at one of five terminals: `tx` (a caller opens one before
the call - the door the `param` grade assumed, traced to the frame that holds it), `no-tx` (none,
which for a multi-write callee is the atomicity gap this whole family refuses, because its
statements then run one per SQLite autocommit), `root` (no call site anywhere in the production
population), `cycle`, `depth`. A no-tx chain and a root the baseline does not name are exit 1. A
cycle is reported and never refused, and that is a decision rather than an omission: a mutually
recursive pair of param frames proves nothing about a door, because the door is a property of the
frame that OPENS one, and the pair measured in this repository - `products_stock_query.rs`
`create_product_if_absent_in_tx` and `create_product_if_absent_with_tx` - holds no gap. A callee
with one own-tx caller is not walked past that caller, so the walk never grades a frame that was
never the callee's door.

### THE SELF-DEFECT - a dropped backslash that failed silently, in the direction that matters

The first run reported 17 terminals: 12 tx, 5 cycle, 0 root. The hand probe had found 3 roots. The
five cycles were not cycles - they were a regex that matched nothing. Lines 1383/1395/1403 read
re.sub(r"^fns+", "", s["fn"].strip()), because the backslash in r"^fn\s+" was dropped on the way
to disk, exactly as the write tool drops backslashes in regexes. The pattern ^fns+ cannot match
fn create_owner_in_tx, so every frame kept its "fn " prefix, no call site matched a name, and a
frame with no caller looked identical to a frame that loops. Two failures, one cause: a genuine
dead end was reported as a cycle, and a cycle was reported where a root should have been.

The repair is `bare_fn()` - startswith and slicing, NO regex at all, because a regex is one dropped
backslash away from matching nothing and still parsing. After it, the walk printed exactly the
hand-probe answer. The lesson generalises past this checker: a pattern that silently matches
nothing is the one defect a self-test cannot see unless a direction asserts the positive, and this
family has now been bitten by the same write-tool behaviour twice.

### What the walk measured

Over HEAD on 2026-12-13, with the door census and the caller census unchanged (core-db 97 files /
1034 sites / 365 writes / 159 unresolved, own-tx 198, tx-handle 48, conn-param 30, door 89 = 85
single + 4 multi; modules 55/34/12/3; 16 multi-write fns - 2 door, 4 conn-param, 10 tx-handle - 53
protected call sites, 0 no-tx): **18 chain terminals - 16 reach a transaction, 0 reach none, 2
dead-end, 0 cycle, 0 deeper than 8.** Twelve of the tx terminals name the frame that holds the
door (`adjust_stock_scoped` bridge/products/stock.rs:76, `apply_remote` sync/queue.rs:623,
`apply_remote_atomic_full` :327, `create_refund` refunds.rs:495 and :427,
`issue_tax_invoice_for_sale` fiscal.rs:590, `create_tax_rate_scoped` kasirmu-api/src/pg/tax_rates.rs:323,
`create_kds_order_with_target` kds.rs:98, `create_user_with_profile` profile/user.rs:147,
`earn_points` loyalty.rs:363, `handle` modules/inventory/src/handlers.rs:254, `provision_device`
provisioning.rs:420, `update_staff_scoped` apps/mobile-tauri/src/commands/staff.rs:429,
`write_assignment_scope` assignments.rs:532).

The round's answer is that **the conn-row write-traffic walk discharges with no atomicity gap in the
tree**. Both dead ends are baselined with the reason each is safe: `create_product_if_absent_with_tx`
reaches `create_product_if_absent_in_tx` (products_stock_query.rs:230), a caller-owned-tx wrapper
with ZERO production call sites, which `scripts/verify-quota-coverage.sh:121` already records as a
public Store create door nothing has wired a caller to yet - nothing ungated runs today, and whoever
wires it up must gate first; and `set_audit_rate_limit_for_test` reaches
`reset_audit_rate_limit_for_test` (audit.rs:383), whose only callers are test code, which
`population()` drops by construction. A root that disappears is reported, never refused, so the day
either gains a production caller the walk follows the chain instead of waving it through.

### A root a reader can act on

The first version of a root terminal carried no file and no line, which makes a refusal a grep
exercise. `defs_of` now resolves the DEFINITION of the caller that has no caller of its own from
`fn_spans` over the same production set, so the terminal names the frame the chain stopped at and
the refusal text reads `create_product_if_absent_with_tx reaches create_product_if_absent_in_tx
(crates/kasirmu-core/src/db/products_stock_query.rs:230) with no transaction anywhere on the chain`.

### What was pinned, and what was killed

Self-test 72 -> 84 directions. Eleven of them are new: `--chains` implies the caller census; a two-hop
param chain is followed to the frame that opens the transaction, asserted by name and file; that
chain is green; the same tree with the door withdrawn is red, and the refusal names the fn, the
phrase and the frame; a dead end is red until the baseline names it and green once it does; a root
carries the definition file and line of the caller with no caller; a mutually recursive pair
terminates as a cycle with rc 0; and the own-tx short-circuit yields exactly one terminal. Kill
proofs KP14-KP19, each mutated on a scratch copy with the original left byte-identical: M1 the
recursion replaced by `return []` (the walk never recurses past one hop), M2 the chain baseline
ignored, M3 the own-tx short-circuit removed, M4 a no-tx caller relabelled `root`, M5 the `seen`
set dropped, M6 the root definition location dropped. All six killed; the control passed at 84
directions.

### The blind direction this round leaves behind

The short-circuit is the honest gap in the new mode, and the plan row names it as the next unit. A
callee with one own-tx caller and one param caller whose chain reaches a no-tx frame is reported as
a SINGLE tx terminal, so the unprotected second path is invisible by design - direction 10 pins that
short-circuit deliberately, and the assumption under it (a callee with a door has no undoorned path)
has never been tested against the tree. The repair is to walk every branch and tag the protected
one, so a fn is green only when EVERY chain it holds reaches a transaction.

The framing worth keeping: a `param` grade is the one claim this family takes on faith, and after
this round every chain in the tree has been walked to the frame that holds its door. The walk found
no gap, which is the result the walk exists to be able to produce.

## 2026-12-13 - The walk stopped at the first door it found, and the other branch was the one it existed to find

**The unit.** The round-56 entry closed by naming its own blind direction: the conservative own-tx
short-circuit. A callee called from a frame that opens a transaction AND from a frame that opens
none was answered with the protected frame alone, because chain_terminals returned on the first
own-tx or no-tx call site it reached and never visited a second one. The mode had been written to
test an assumption and had inherited it: --chains exists because a param grade is an assumption,
and the short-circuit made a whole branch of the tree one too.

**The repair.** chain_terminals now walks EVERY call site of a callee and appends one terminal per
site - an own-tx site IS the door, a no-tx site is the gap, and a param or self site hands the
question one frame up. Two self-test directions pinned the short-circuit and were rewritten; a
third was added in the direction that stays GREEN (a callee with two branches that each reach a
door, so the widening is not believed only on its refusals). Self-test 84 -> 85 directions.

### What it measured over HEAD on 2026-12-13

| | before (round 56, short-circuit) | after (every branch) |
|---|---|---|
| chain terminals | 18 | **89** |
| reach a transaction | 16 | **87** |
| reach none (the gap) | 0 | **0** |
| dead-end | 2 | **2** |
| cycle | 0 | **0** |
| deeper than CHAIN_DEPTH | 0 | **0** |

Every census besides the walk is byte-identical: core-db 97 files / 1034 sites / 365 writes / 159
unresolved (own-tx 198, tx-handle 48, tx-param 0, conn-param 30, door 89 = 85 single + 4 multi),
modules 55/34/12/3 (own-tx 5, tx-handle 4, tx-param 3), and the caller census unchanged at 16 traced
fns - 2 door, 4 conn-param, 10 tx-handle - across 53 protected call sites with 0 no-tx. The 18
became 89 because two callees carry every branch in the tree:
adjust_stock_at_location_with_reason 25 terminals and check_stock_threshold_and_alert_in_tx 25, then
clear_tier_default 6, earn_points_with_conn 4, nine fns at 3, two at 2 and two at 1. The two dead
ends are the pair the baseline already names (create_product_if_absent_with_tx ->
create_product_if_absent_in_tx at products_stock_query.rs:230, set_audit_rate_limit_for_test ->
reset_audit_rate_limit_for_test at audit.rs:383), so **no atomicity gap in the tree** is now
measured on every branch instead of on the branch the walk happened to reach first. The queue.rs
arms appearing three times per fn are by design: two callees are called from BOTH apply_remote_in_tx
(one hop, param) and the legacy apply_remote mirror, whose stock arms open their own transaction.

### THE SELF-DEFECT - the sentence that outlived the code that made it true

The docstring still carried the paragraph the short-circuit was written under: "A fn with any
own-tx caller is protected through that caller, so the walk records the tx terminal and stops
there." It described behaviour the repair had deleted two hours earlier, in a file whose every
number had been re-measured. This is the round-44 lesson in a new place - a stale rationale is a
defect even when every number is right, because nothing fails and a reader trusts it. The paragraph
now describes the branch walk, including what the widening did NOT close: a frame reached only from
test code is still a root by construction (population() drops tests), a loop still terminates as a
reported cycle rather than a verdict, and a door opened outside the traced names is still ungraded.

### What was pinned, and what was killed

Direction 17 expects BOTH terminals of a callee with one protected and one unprotected caller,
sorted, and expects rc 1 with the refusal naming the fn and the frame; direction 18 expects the same
shape green when both branches reach a door. Direction 11 (the root naming its file and line) and
direction 16 (the cycle) are unchanged and still pin those two terminals. Kill proofs, each mutated
on a scratch copy with the original left byte-identical, control green at 85 directions:

- **KP20** the no-tx branch is never dispatched (the no-tx kind renamed). Direction 13 red (expected
  (1, 1), got (0, 1)) and direction 17 reports a root where a no-tx belongs - the silently-wrong
  direction, the same shape as the round-56 dropped backslash.
- **KP21** the walk stops at the first door again, i.e. the short-circuit restored as a break.
  Directions 17 and 18 red, each reporting only the terminal the old walk would have produced.
- **KP22** only the first call site of a callee is walked. Directions 17 and 18 red.

The tell worth keeping: KP21 is invisible on a single-branch fixture. Direction 12 - the two-hop
chain that reaches a transaction - passes under every one of these mutants. Only a fixture with two
branches can grade a walk that claims to visit both, which is the same lesson as the sabotage sweep:
a checker green under its own killer is a checker that graded nothing.

### What this round leaves behind

The walk now measures every branch it can see, and what it cannot see is unchanged and named: test
code, loops, and doors outside the traced 16 fns. The recorded next unit is the unresolved
population - 162 sites at HEAD, about 90 of them ident-shaped with 9 of the 14 names built by
format!/Lazy - where the honest unknown is now small enough to walk by hand, which it was not when
the census reported 398.

A last housekeeping fact worth recording, because it is the same class of defect as the stale
sentence above: re-deriving the JOURNAL.md index row forced a re-measurement of every row, and the
Lines column of parts 1-7 is not a measurement at all. Each of those seven rows read exactly the
pre-split line range beside it (part 1: 4-1983 = 1980 lines), while the split files themselves carry
1988, 1113, 1996, 1197, 1965, 1954 and 1993 - the split left an eight-line header block in each part
that nobody counted. Part 8 escapes the arithmetic only because the journal went on appending there,
so its row was re-derived by hand in a later round. All nine rows now agree with their file on disk - including part 9, whose row this very
paragraph moved (it read 4726 lines / 443.6 KB at the start of this round and 4805 /
448.9 KB before this paragraph was appended).
## 2026-12-13 - Nine writes the census could not see were wearing a format! head

### The shape the grader filed unresolved

`scripts/check-write-transactions.py` counts a write and grades it by the shape of
its SQL argument. Round 56 taught it that a first argument naming a bind array is
not an SQL argument at all, and that a `let` string literal is one. The rule left
the half of the tree that ASSEMBLES its SQL: a call whose first argument is an
ident that resolves to a `format!` or `String::from(...)` head. 33 such rows were
filed unresolved, and a hand audit of the eight files carrying them found that
NINE were real writes - the majority of that bucket - including one PII write
(`db/profile/user.rs:366 fn write_user_profile_with`, `UPDATE users SET,
19 bind params) whose only protection was an unwritten two-caller contract.

| site | SQL head | bucket after the repair |
| --- | --- | --- |
| `db/products_stock_adjust/ledger.rs:257` `rebuild_stock_summary_for` | `INSERT INTO stock_summary ...` (let rebuild_sql) | own-tx |
| `db/products_stock_adjust/ledger.rs:271` same fn | `INSERT INTO inventory ...` (let agg_sql) | own-tx |
| `db/products_stock_adjust/ledger.rs:299` same fn | `UPDATE inventory ...` (let zero_sql) | own-tx |
| `db/products_stock_adjust/ledger.rs:244` same fn | `DELETE FROM ...` (inline) | own-tx |
| `db/kds_lines.rs:430` | `UPDATE kds_line_items ...` (inline) | own-tx |
| `db/kds_orders.rs:521` | `UPDATE kds_orders ...` (inline) | tx-handle |
| `db/kds_orders.rs:521` (round 60) | `UPDATE kds_orders ...` (let, joined by a backslash NEWLINE) | own-tx |
| **Round-59 total** | the eight rows above are round 59; this one is round 60 | **8, not 9** |
| `db/products_crud.rs:576` | `UPDATE products SET ...` (inline) | own-tx |
| `db/receipt_code.rs:375` `ensure_entity_index` | `UPDATE {table} SET index_id ...` (inline) | tx-handle |
| `db/profile/user.rs:366` `write_user_profile_with` | `UPDATE users SET ...` (let) | **door** |

### The repair, in three halves

1. `fmt_let_map(code, taken)` resolves `let NAME = format!("HEAD", ..)` and
   `let NAME = String::from("HEAD")` to the HEAD literal, merged after `let_map`
   as a fallback only for names not already bound and never for a `BIND_ARGS`
   name. The whitespace skip past `m.end()` is load-bearing:
   `let heal_sql = format!(\n    "SELECT ...` puts the head on the NEXT line and
   without it only 11 of the 33 rows resolve.
2. `first_arg_sql` grades an inline `format!`/`concat!`/`String::from` argument
   by the head literal the caller wrote - the old `format`/`concat` short-circuit
   returning opaque is removed.
3. An ident that RESOLVES to a verbless literal now joins the unresolved population
   instead of falling through as a READ. `format!("{} WHERE wi.location_id = ?1
   ...", base)` puts its verb in the interpolated part, so the head is silent;
   calling that a read is the guess this census refuses to make. Over HEAD that is
   three `list_*` reads in `db/workspaces_instances.rs`.

### What it measured

Measured over HEAD on 2026-12-13 (the Reader reads HEAD blobs, not the working
tree): sites 1068 -> 965, unresolved 398 -> 34, writes 376 -> 373, doors 89 -> 90.
The site drop is the round-56 `BIND_ARGS` half now measured with its second
spelling: 76 `stmt.query_map([], |row| ...)` rows whose SQL was already graded at
the `prepare` are refused, exactly as an empty bind-array first argument. Every
other bucket is byte-identical (core-db own-tx 204, tx-handle 49, conn-param 30,
tx-param 0; modules unchanged) and `--callers` / `--chains` stay green at 16 traced
fns / 53 protected call sites / 0 no-tx and 89 terminals / 87 reach a
transaction. No baseline row was withdrawn - the no-collateral evidence that the
bucket was protection all along.

### The one new door, and why the baseline carries the evidence by hand

`crates/kasirmu-core/src/db/profile/user.rs:366 fn write_user_profile_with` was the
refusal the gate printed: a write outside any transaction. Its two production
callers each open one first -
`apps/mobile-tauri/src/commands/staff.rs:340` (`db.unchecked_transaction()` at
:391, call at :461) and `crates/kasirmu-bridge/src/staff.rs:726` (opens at :773,
calls at :837, whose comment says "Single-statement write, safe inside this
transaction."). The caller census cannot trace it: `multi_door_fns` takes
`shape == "multi"` only and this fn holds ONE write, so the baseline entry carries
the two-caller evidence in its note. That is a genuine single-write door for a
write that is genuinely protected today, recorded as exactly that.

### Pinned, and killed

The fixture in `WRITE_TX_SOURCE` gained six fns (`fmt_let_write` (a door at line
97), `fmt_let_read`, `fmt_let_read_multiline` (the head on the next line - the
whitespace skip), `inline_fmt_write` (+1 tx-handle), `inline_fmt_read`,
`fmt_fragment_stays_unresolved`), twelve new directions, and three re-based ones.
Self-test 84 -> 96 directions. Five kill proofs, one per reader half, each killed
by a DIFFERENT direction: a reader returning no format! binding fails the door
count, one keeping the empty array fails the unresolved total, one unable to read
an inline head fails the tx-handle total, one unable to skip the newline fails the
unresolved total again, and one reading a verbless head as a statement fails it in
the other direction.

### The settlement

34 rows stay unresolved and are now an honest residue rather than a 398-row
unknown: eleven transaction-control statements (`BEGIN IMMEDIATE`, `COMMIT`,
`SAVEPOINT`, `RELEASE`, `ROLLBACK` - openers and closers, no verb), the
`namespaced.rs` `sql: &str` facades, and the placeholder-first heads. The earlier
plan row estimated ~90 ident rows in that bucket; the instrument measures 48 ident
rows (42 `sql` + 2 `query` + 4 `*_sql`), 103 opaque rows of which 101 are reads and
2 are writes now graded, and those 11 control statements.


## 2026-12-13 - A continuation joined two halves of one literal, and a span walk
adopted an impl block

Round 60 of the write-transactions census. The unit was the residue of the round-59
repair: 28 core-db unresolved rows and 1 modules row, the 11
transaction-control statements, and the hand question of whether any read-shaped opaque
row is a write in disguise. The hand audit closed both questions and found TWO MORE
READERS that could not see a spelling the tree writes.

THE FIRST DEFECT - a backslash NEWLINE is syntax, not content. STRING_RE carried
three arms - a char class, a backslash-any arm, and a newline - and NONE of them
matches a backslash followed by a NEWLINE, because the backslash-any arm has no
DOTALL. A literal written in the continuation spelling therefore resolved NOTHING
for all five readers that consult the regex: const_map, let_map, fmt_let_map and both
first_arg_sql branches. Five of the files the round-59 audit walked wear that
spelling - products_crud.rs, tax/assignments.rs and rates.rs in among them. The
repair is two halves, and the second is the one that matters: STRING_RE now matches
the pair, and CONT_RE removes it. A Rust string literal joined across two lines with
a backslash means the newline and the indentation that opens the next line are NOT
PART OF THE STRING - the runtime sees one line, and a reader that kept the backslash
and the newline was holding a text no SQL parser would ever receive.

Measured over HEAD, core-db: 965 sites / 374 writes / 28 unresolved before round 60
(round 59 left 34), and 965 / 373 / 34 for the round-59 state the registers describe.
ONE write became visible: db/kds_orders.rs:521 update_kds_status, whose
let-bound format! joins its UPDATE across a backslash NEWLINE and whose fn opens
Transaction::new_unchecked at :509 - so it grades OWN-TX and not tx-handle. Five
reads resolved: products_crud.rs:991 and :1055, tax/assignments.rs:135 and :206,
rates.rs:269. NO new door, so no baseline row.

THE ROUND-59 REGISTER ROW IS WRONG, in my own text. The JOURNAL table at
JOURNAL-part-9.md:4836 and the plan row at
docs/plans/_active/todo-bug-hunting-procedure.md:2854 both list kds_orders.rs:521
among the writes the round-59 sharpening graded. It was NOT graded then - it was
unresolved, which is exactly what the residual table it sits in counted. The honest
per-round split is eight writes in round 59 and one in round 60, and the registers
now say so. The defect is the same class as the double-escaped gates.json of round
43: a number reached a register that no measurement behind it had produced.

THE SECOND DEFECT - a span walk that adopted an impl block for a declaration.
fn_spans found a body by code.find of the opening brace after a header, with no test
that the brace belonged to that header. A trait method DECLARATION - a signature
and a semicolon, no body - adopted the next item in the file that opens a brace,
and that item can be an ENTIRE IMPL BLOCK. Every write inside it was then graded
under the first declared name and collected whichever sibling fn happened to open a
transaction. Measured over the whole population: exactly one file wears the shape
today, db/facade.rs, with four declared methods and one impl block - ONE span covered
six headers - and it holds ZERO SQL call sites, so nothing is mis-graded at HEAD.
The defect is LATENT, not live: the census number did not move, and the cost is any
site a future edit adds to that file.

The repair is two halves of one fact, and only one of them is load-bearing:

  gap = code[m.end() : brace]
  nxt = matches[i + 1] if i + 1 < len(matches) else None
  if ";" in gap or (nxt is not None and nxt.start() < brace):
      continue

A declaration ends with a semicolon before the first brace, and a header that owns a
body never does - so the semicolon decides. The next-header check is the second half
and is NOT load-bearing: removing it alone leaves the self-test green. That is
recorded here rather than hidden, because a kill proof that fails to kill is only
honest when the register says which half it graded.

WHAT WAS PINNED. Self-test 96 -> 102 directions. Six new directions, one per half
of each repair: a continuation head write is graded rather than filed unresolved; a
continuation head read is resolved; fmt_let_map on a let-bound format! whose head
literal is joined by a backslash NEWLINE returns the joined literal; a write inside
an impl block keeps its own name; a read inside an impl block is not a door under a
trait declaration; and a sibling fn transaction does not cover a write in another fn.
The fixture carries both spellings - fmt_let_write_continuation and
fmt_let_read_continuation, and a trait DeclaredOnly plus impl holding declared_read,
sibling_in_tx and declared_door.

WHAT WAS KILLED. Three kill proofs, one per half. M-A drops the continuation arm
from STRING_RE - killed, the joined-literal direction fails with a reader that
returns no binding at all. M-B drops the semicolon half - killed, four directions
fail, among them the impl write losing its own name and the baseline-accepted-door
seed list. M-C drops the next-header half alone - GREEN, and recorded as the
secondary half. Control: OK - 102 direction(s).

WHAT THE RESIDUE NOW IS. 28 core-db rows and 1 modules row. By hand, all 11
transaction-control statements are openers and closers inside fns whose writes are
already graded: db/downgrade.rs persist_over_quota_markers (SAVEPOINT :80, RELEASE
:135, ROLLBACK TO :141, RELEASE :151, writes :83 DELETE and :105 INSERT own-tx),
db/popularity.rs recompute_popularity_batch (BEGIN IMMEDIATE :982, COMMIT :994,
ROLLBACK :998, write :986 own-tx), db/stock_counts.rs
create_stock_count_with_next_number (BEGIN :114, COMMIT :175, ROLLBACK :180,
ROLLBACK :193, write :117 own-tx). And no read-shaped opaque row is a write in
disguise - MECHANICALLY, not by fn naming: of the 28 rows that remain, exactly ONE
is an .execute, crates/kasirmu-core/src/db/namespaced.rs:310, the Namespace::execute
facade that takes sql: &str and is graded at its literal-SQL call sites. The other
27 are .query_map / .query_row / .query / .prepare / .prepare_cached, which rusqlite
cannot write with. The hand question round 59 left open is closed NO.

## 2026-12-13 - The census walked 152 files and called the other 660 dormant

### The unit

The recorded next unit was the walk itself. POPULATIONS was
(`modules`, `modules/*.rs`) and (`core-db`,
`crates/kasirmu-core/src/db/*.rs`) - 152 of 812 tracked production
.rs files. Walking the other 660 with the SAME census_family and the SAME
reader measured 594 sites / 207 writes / 70 unresolved in them: own-tx 115,
tx-handle 23, tx-param 0, conn-param 31, door 38 (22 single + 16 multi).
The round-48 decision to defer the widening rested on the premise that the rest
is dormant code with no caller. Measured, that premise is FALSE: the baselined
profile/user.rs door has caller evidence pointing into
apps/mobile-tauri/src/commands/staff.rs, which lives in the 660. The comment
above DEF_HEAD already admitted the hole by name - the 152 files the door census
walks cannot see a caller in kasirmu-bridge or in apps/ - and it was still
deferred, which is the shape of a defect that has already been described and not
repaired.

### Three defects found inside the hole

1. THE POPULATION FILTER WAS NAME-SHAPED ONLY. It dropped a _tests.rs sibling
and a tests/ directory and nothing else, so seven tracked files NAMED tests.rs /
testing.rs / test_helpers.rs were graded as production:
apps/mobile-tauri/src/commands/testing.rs, crates/kasirmu-bridge/src/testing.rs,
crates/kasirmu-security/src/test_helpers.rs,
platform/core/src/settings/test_helpers.rs, platform/core/src/settings/tests.rs,
platform/kernel/src/kernel/tests.rs, platform/sync/src/test_helpers.rs.

2. TEST CODE ALSO LIVES IN PRODUCTION-NAMED FILES. platform/core/src/database/
identity_sync.rs holds four #[test] fns that seed an in-memory db, and their
writes graded as production DOORS - two fns
(refreshes_auth_fields_when_the_row_already_exists and
refuses_to_displace_another_identity_for_the_same_username) with two writes each
at :267/:274 and :307/:314. A test fn never reaches a shipped transaction.

3. THE MULTI SHAPE COUNTS STATEMENTS, NOT PATHS. Two doors are labelled multi
although no execution can run both statements: apps/cloud-server/src/webhooks.rs
fn record_event_processed (:771 PG branch and :786 sqlite branch, mutually
exclusive by a `return Ok(())` between them, with the file comment at
:750-757 saying atomicity is deliberately left to its own) and
crates/kasirmu-bridge/src/settings.rs fn get_hardware_settings (:344 in step 2
which returns, :379 in the step-3 fallback). The genuine multi rows are
tax_rates.rs create_tax_rate (:304 + :320, sequential stamps), updater.rs
prepare_and_launch_update (:507 + :513, settings writes discarding both errors),
and workspaces.rs repair_store_db_from_global_rows (:147 + :160, two sequential
loops).

### The repair, and what the widened tree measures

A THIRD family ("rest", ("." , ":!modules",
":!crates/kasirmu-core/src/db")) with pathspec-exclusion-by-root, so a file under
a new crate is graded without editing the list. TEST_SUPPORT_NAMES plus
is_production() as the ONE filter both families use. _from_disk_files() carries
the same walk into the fixture tree. And three repairs found while reading the
doors:

- A callee NAME was matched as a SUFFIX of a longer identifier. The needle is
  `name + "("`, and code.find matches it inside a longer name - at HEAD that
  produced two phantom rows, crates/kasirmu-core/src/db/recovery.rs:124 fn
  build_schema and :170 fn validate_candidate, both of them the CALL to
  `build_schema()`, whose tail is the eight characters `schema(`. Fixed with an
  identifier-boundary guard. DEF_HEAD cannot catch it: the text before the needle
  is `fn build_`, and its pattern requires the match to end exactly at the needle.
  Caller census unprotected: 42 -> 14 -> 10 after both fixes.
- A PRAGMA was graded as a WRITE. classify() tests WRITE_WORDS before READ_WORDS
  and `truncate` in PRAGMA wal_checkpoint(TRUNCATE) matches, which made
  crates/kasirmu-cli/src/commands/backup.rs:82 fn run_restore a new door. rusqlite
  runs a pragma on the connection, so no transaction the caller could hold open
  changes what it does; the arm reads it and nothing else.
- A fixed 96-character window for the test-frame skip (below).

Measured over HEAD, the basis the Reader reads: whole tree 1554 sites / 575
writes / 97 unresolved, buckets own-tx 324, tx-handle 75, tx-param 4, conn-param
57, door 115, shapes single 101 / multi 14. Per family: core-db 97 files / 962
sites / 371 writes / 28 unresolved - own-tx 205, tx-handle 49, tx-param 0,
conn-param 27, door 90 (86 single + 4 multi); modules 55 / 32 / 12 / 1; rest 653
files / 561 sites / 192 writes / 68 unresolved - own-tx 114, tx-handle 23,
tx-param 1, conn-param 30, door 24 (14 single + 10 multi). The 90 baselined doors
are all still found, stale_baseline is EMPTY, and the 24 new ones are refused
until each is baselined with a written reason. The isolation proof: an old-sig
variant of the checker gives sites 1554 / writes 575 / unresolved 97 IDENTICAL
either way, with only the door count moving - so the signature repair that
removed the one false door (crates/kasirmu-api/src/routes/settings.rs:568 fn
apply_ops_sqlite, whose closure write inherited a parameter declared OUTSIDE the
closure) drops no site.

The rest-family fixture was the second half of the repair: the fixture shipped
only modules/ and core-db files, so the third family walked an EMPTY population
- exactly how the hole survived round 48. Three directions added, kill proofs
M1 (exclusion-prefix list disabled) and M2 (is_production returns True) both
KILLED, M3 (the caller-side test-fn skip removed) SURVIVED, which is why the
next repair exists.

### THE SELF-DEFECT - a character window that skipped the caller it was looking for

The test-frame skip was `pre = code[max(0, start - 96) : start]` followed by a
substring test for #[test] / #[tokio::test] / #[cfg(test)]. Two measured defects,
both found by the direction written to pin the repair:

- A fixed 96-character WINDOW reaches backwards past a short sibling body and
  into that sibling ATTRIBUTE. In the new fixture the distance from
  #[tokio::test] to fn apply_it is about 66 characters, so a production caller
  opening its own transaction was skipped as a test frame and the caller census
  refused with "the conn-param multi-write fn(s) (schema) have no call site in the
  walked population". That is a refusal the tree does not have, reported at
  exit 2 - the noise class this whole family was built to remove.
- A window that stops at `fn` alone misses #[tokio::test] above an `async fn`,
  because the walk breaks on the word `async`.

is_test_frame(code, start) walks LINE boundaries instead: it starts at the
beginning of the header LINE (so an attribute on that same line, or a preceding
one, is seen) and stops at the first non-attribute line above it. The line above
a production fn is its sibling closing brace, which breaks the walk, so a sibling
attribute can never be seen here. Both kill proofs KILLED: removing the
header-line check fails the inline-attribute direction (expected (0, [], 1), got
(1, ['fn inline_attr_seeds'], 1)), and replacing the break with a continue
fails the test-fn direction with the no-call-site KeyError. Self-test 106 ->
112 directions.

### The one door that was a real defect

apps/mobile-tauri/src/commands/updater.rs fn prepare_and_launch_update wrote two
settings stamps with BOTH ERRORS DISCARDED (`let _ =` SETTING_PREVIOUS_VERSION,
SETTING_LAST_BACKUP_PATH) while the load-bearing VACUUM beside them IS
fail-closed. A discarded error left a backup on disk with no settings row
pointing at it, so the rollback path would find no previous version and no last
backup path - silent, one round later. Committed 34d0f943a fix(mobile): refuse an
update whose previous-version stamp was not written; the two lines moved from
:507/:513 to :513/:521 in HEAD. The other 23 doors are baselined with written
reasons: single-statement autocommit is atomic by itself on both engines, OR
IGNORE / OR REPLACE is idempotent so a retry is the repair, the two webhooks.rs
and the two settings.rs pairs are branch-exclusive, and the two tax_rates.rs
stamps are conditional and same-row. One note names the census shape read as a
limitation, not an acceptance of a real gap.

### What the chain walk says now, and the unit it names

Over the widened tree the walk measures 205 terminals: 133 reach a transaction,
60 reach none, 4 dead-end, 8 cycle, 0 deeper than 8. The caller census reports
10 direct unprotected sites; the other 50 no-tx terminals are deeper frames
reached through `param` recursion, which is the first time that population has
been enumerated at all. It is a measurement, not yet a verdict: each of the 60
must be read before any of them is called a gap. NEXT UNIT.

## 2026-12-13 - The walk followed a name, and a name is not a definition


### The unit

TASK AS OF THIS BLOCK (history): goal-2d4e7be2 rev 1, round 8/256, same objective, active/armed. Branch 0.0.42, HEAD 0d2f236ed. The registry text is NOT yet written and nothing is committed.

THE REPAIR in scripts/check-write-transactions.py (5 edits, all applied with the edit tool; a JS-built python string replace failed twice with "old_string was not found" and a re-runnable line-surgery script /tmp/_g16.py re-inserted one line a second time, which was found by grep and dropped with /tmp/_g21.py): (1) NEW module-level def frame_attributable(site, name, defs_files) -> bool placed BEFORE def chain_terminals, docstring naming the measured shape (run 8 defs, record 6, new 168) and the two conditions that make a site a genuine call (the site file holds a definition, i.e. a module-local call; or the name is carried by exactly one definition anywhere), with the empty/no-def-set cases returning True. (2) chain_terminals gained a 7th parameter defs_files and, at the TOP of its `for s in sites:` loop, appends a terminal {"terminal": "ambiguous", "fn": origin, "frame": bare_fn(s["fn"]), "file": s["file"], "line": s["line"]} and continues when frame_attributable is False, with a 14-line comment naming the ensure_schema_migrations_table and write_target measurements. (3) the recursive call in the param/self branch now passes defs_files as the 7th argument (rewritten as a multi-line call). (4) chain_census builds holders: dict[str, set[str]] with a FULL walk (for rel in files: for start, _end, header in fn_spans(code): holders.setdefault(bare_fn(header), set()).add(rel)) placed after memo - separate from defs_of, which stops at the FIRST def because a root needs one file and one line, not a census; the full walk is what makes len(holders) > 1 detectable, and it carries a comment measuring run 8 / record 6 / matches 2 / observe 2 / create_tax_rate 3 / list_workspaces 4 / new 168. (5) chain_census passes defs_files=holders, returns "ambiguous": [...] and counts "ambiguous".

MEASURED AFTER the repair (python3.12 scripts/check-write-transactions.py --chains --root .
--baseline-file scripts/write-transactions-baseline.json, rc 1): "chain walk: 201 chain terminal(s) -
130 reach a transaction, 20 reach none, 4 dead-end, 6 cycle, 0 deeper than 8, 41 of them frames the
walk cannot name by the name it holds". The 20 no-tx rows deduplicate to 16: the 10 genuine direct
sites the caller census already names (record_event_processed x5 at
apps/cloud-server/src/webhooks.rs:376/:394/:426/:596/:687; repair_store_db_from_global_rows x2 at
crates/kasirmu-bridge/src/workspaces.rs:262/:890; run_init_db at
crates/kasirmu-cli/src/commands/mod.rs:163; seed_primary_store at
apps/desktop-tauri/src/state.rs:355; get_hardware_settings at
crates/kasirmu-bridge/src/settings.rs:423), THREE fresh roots (prepare_and_launch_update reaching
itself at apps/mobile-tauri/src/commands/updater.rs:463; schema reaching schema at
platform/core/src/database/identity_sync.rs:150; seed_global_user reaching seed_global_user at
identity_sync.rs:176), the ONE baselined root (create_product_if_absent_with_tx ->
create_product_if_absent_in_tx at crates/kasirmu-core/src/db/products_stock_query.rs:230), and SIX
residual write_target rows still wandering.

KILL PROOF M-ATTR (driver /tmp/_g28.py, mutant /tmp/_kp8/mut.py = a scratch copy of the checker with
`if defs_files is None:` replaced by `if True:` so frame_attributable always returns True): KILLED -
rc 1 with "a call in another file of a name carried twice is not attributable: expected False, got
True". Control (the unmutated copy) OK - 116 direction(s). The human chain-walk print gained the
ambiguous count with a conditional suffix, so a tree without ambiguous terminals prints the old
sentence.

VERIFICATION at the commit, unpiped: self-test 116 directions rc 0; the plain gate rc 0 with the
three families unchanged (core-db 97 files / 962 sites / 371 writes / 28 unresolved - own-tx 205,
tx-handle 49, tx-param 0, conn-param 27, door 90; modules 55/32/12/1; rest 653 files / 561 sites /
192 writes / 68 unresolved - own-tx 114, tx-handle 23, tx-param 1, conn-param 30, door 24);
--callers rc 1 with the SAME sentence as before the repair (27 multi-write fns, 7 door + 8
conn-param + 12 tx-handle, 59 protected, 10 without a transaction); json.tool on
scripts/write-transactions-baseline.json rc 0 with the baseline still 114 doors and stale_baseline
empty; check-citation-drift.mjs (1370 citations, 0 findings), check-comment-citations.mjs (1370, 0
findings) and check-comment-script-names.mjs clean over 62 runner files - and note the three .mjs
gates must be invoked with node, not python3.12, which reports an unterminated string literal at
the first comment line; verify-gate-completeness, check-gate-runners (5 workflows / 1 exemption /
13 self_test commands), verify-ci-docs-drift (0 drift), verify-runner-claims (10 claims),
verify-runner-commands, verify-workflow-syntax, verify-release-workflow, verify-selftests-wired,
check-dead-refs.py (0 unresolved), check-adr-status.py (0 drift), check-api-surface.py CLEAN,
check-docs-budget OK, verify-root-policy clean, check-rbac-citations.py OK,
check-entry-point-guard.mjs 66 .mjs / 0 raw compares, and bash -n scripts/check.sh.

WHAT THE REPAIR DOES NOT DO (the residual, honest): the walk is still keyed by NAME, so a qualified
`self.record(` / `x.record(` in a file that also DEFINES a same-named fn is still followed
(crates/qris-core/src/notification.rs defines fn record, so fn matches survives as a write_target
frame). The repair that ends the class is a DEF-KEYED walk: carry (name, file, impl) down every hop
and follow only the call sites whose receiver and impl scope resolve to that definition. The 10
genuine no-tx rows stay outside the gate the way --callers and --chains themselves do, and the six
wandering rows are recorded here rather than accepted into a baseline.

NEXT UNIT: the def-keyed walk (name, file, impl) carried through every hop, then the cycle
terminals re-measured with the ambiguity filter in place (6 now, was 8), then the three fresh roots
(updater.rs:463, identity_sync.rs:150/:176) read and either baselined with a written reason or
repaired - a root the baseline does not name is refused, so they are the one thing this round
leaves actionable.

MEDIA REFS: none.
Open objectives carried verbatim: UPDR-01 wiring stays OPEN as owner-design work (needs a success
discriminator); PLG-LINETARGET-01 implementation stays OPEN as owner-design work (the sale model has
no per-line discount field). The PR/push decision is the user (branch 0.0.42 has no upstream and no
open PR).

## 2026-12-17 - The day's 35 commits, and Round 70 stopped grading a path-qualified wrapper a cycle

**Problem.** Round 70's unit was the one round 69 left: the def-keyed chain walk, the cycle
terminals re-measured, and the three fresh roots read. Between the rounds the def-keyed walk itself
landed on 2026-12-14 (50b1f9137 keyed each hop to the file the call site named; 451697016 told an
IPC root from a forgotten caller; f6dc49a1d excluded fns inside a cfg(test) mod from both
censuses). Over that HEAD the chain walk still printed ONE cycle terminal — `get_hardware_settings
-> get_hardware_settings` — and one stale baseline root. The cycle was a name collision, not
recursion: caller_sites graded the Tauri wrapper `fn get_hardware_settings`
(apps/desktop-tauri/src/commands/settings.rs:142) as a `self` call because its enclosing fn shares
the callee's name; the call at :147 is `kasirmu_bridge::settings::get_hardware_settings(&ctx,
&base_dir)`, a call to a different definition, so the wrapper is a real caller of the bridge door.

**Solution.** caller_sites now looks at what precedes the call (a 200-character window, path head
ending in `::`) before calling a same-named enclosing fn `self`; only an unqualified call, a
dot-receiver call, or a `self::` / `Self::` path names the enclosing definition. The desktop wrapper
is therefore graded `no-tx` like any other caller, and the phantom cycle is gone. Two self-test
directions pin the wrapper shape (`["no-tx"]`) and keep `Self::create_user_in_tx(self)` as
`["self"]`. The stale baseline row `prepare_and_launch_update -> prepare_and_launch_update` was
removed: the two settings stamps moved into save_pre_update_markers, which wraps them in one
unchecked_transaction (e72de5a4b), so prepare_and_launch_update is no longer a multi-write fn. The
other two fresh roots were already gone for a recorded reason: identity_sync.rs:150 and :176 are
inside a `#[cfg(test)] mod` (excluded by f6dc49a1d).

**Commits.** Round 70: `a5335db14` (checker + baseline; 2 files, +60/-14). Same-day tooling landed
earlier in this session at 09:21: `61df6e4dc` (cite-lines no longer attributes a neighbour's symbol
to a citation), `6c7aa2e33` (verify-core-size grades the per-file 1000-line budget),
`6f841c373` (closes the 2026-12-10/11 register entries and their citations). The other 32 commits of
the day, by theme: advisory lock and crash-safe restore — f4b0d0e73, 139b6aba5, docs 4f2431e59,
3e7b0e11a; updater — 46d8ee6b8, 059eadfa7, 35393f8c5, docs 15745320b; retail cart / function bar /
table / tile / low-stock / hold rows / reminder / price override — 7f29797f2, e1c302b98, 9a51f3feb,
df2440396, 3c31d822f, 5d26a4033, cdac3b1e7, ddae0127c, ecb8829ce, 420e03318, 3c4660854, 85e6cd361,
0cb728dac, 008c27aba; sales payment / receipt / modifier / price override / history-refund —
0a651a227, f6dd965c2, 9857dee18, e05187a66, e8c72c0cb, a43e07be7; tables sub-view 24e1bf547; toast
a11y 517041127; docs 7296c885c, 6afb376ff.

**Test counts.** Targeted verification of the day's product fixes (this session): `cargo test -p
platform-instance-guard` 11 passed; `cargo test -p kasirmu-mobile --lib recovery` 9 passed; `cargo
test -p kasirmu-app --lib recovery` 12 passed (one first attempt crashed in clang; the retry was
green); `cd ui && npx vitest run src/__tests__/RetailCartPanel.test.tsx
src/__tests__/useVersionStatus.test.tsx src/__tests__/subViewTouchTargets.test.ts` 3 files / 102
tests passed. Round 70 checker: self-test 146 directions OK; plain gate rc 0 with core-db 97 files /
963 sites / 372 writes / 28 unresolved, modules 55/32/12/1, rest 664 files / 554 sites / 186 writes
/ 68 unresolved; caller census 24 multi-write fns, 11 without a transaction; chain walk 198
terminals — 130 tx / 14 no-tx / 1 dead-end / 0 cycle / 0 deeper than 8 / 53 ambiguous; baseline JSON
valid, stale_baseline empty. Kill proof M-PATH (path-head condition replaced by `if True:` in a
scratch copy) rc 1 with expected `['no-tx']`, got `['self']`; control OK - 146 direction(s).
`wtree-guard own -> verify -> check` clean on both paths. Earlier tooling verification: cite-lines
505 OK / 0 DRIFTED, citation-drift 0 findings; verify-core-size self-test 38/38, ladder 26/26, gate
0 lines headroom, per-file longest 864/1000.

**Remaining risks / follow-ups.** The three write_target rows through run_rekey are the static
walk's closure-precision limit (write path is inside rotate_at_rest_rows's unchecked_transaction at
rekey.rs:692-695; the read/report path's Skip visitor is invisible to the walk), recorded and not
baselined. The 11 direct no-tx sites stay outside the gate the way --callers and --chains do. Only
targeted suites ran today — the full `bash scripts/check.sh` and `cd ui && npm run check:all` were
not re-run. The journal had no 2026-12-15 or 2026-12-16 entry; `git log --since 2026-12-15` shows
164 commits. Freeze-plan §3.2 (Windows lane rebuild/digests) and §3.4 (tablet timing) remain open.

MEDIA REFS: none.
Open objectives carried verbatim: UPDR-01 wiring stays OPEN as owner-design work (needs a success
discriminator); PLG-LINETARGET-01 implementation stays OPEN as owner-design work (the sale model has
no per-line discount field). The PR/push decision is the user (branch 0.0.42 has no upstream and no
open PR).

## 2026-12-15 — Store POS retail UX refactor: 80 commits (backfilled 2026-12-17)

**What landed.** A day-long Store POS retail pass, 80 commits, by theme:
Store POS shell & layout — left sidebar (`692c8a042`), header and cart aligned with Restaurant POS
(`0927cb356`), function bar as shortcut chips (`f2060aadf`, `592e8447a`, `4bbe4f7f9`), sub-view
header/back chip (`031d3ea41`, `c46647bc4`), cart empty state and wording (`cff5033c3`, `018b05ef7`),
sidebar copyright contrast (`d848e83f0`); product table/tiles/category strip — `ccc073f58`,
`b4d439357`, `d05507463`, `381fe432c`, `1cc241e05`, `181c1b51b`, `6d9745235`, `c43629156`,
`889bfcbfc`, `942f62b23`, `8cd82c551`, `35322e2ca`, `83a703595`, `eecc374d0`, `086f551ea`; cart line
modifiers & chips (`9c14e6e38`, `338fad4ae`, `55d4a462f`, `1e1a4d3ab`, `b18d75e79`, `ec703ddaa`);
touch targets to the 44px floor (`f79158ea3`, `0bb6628dd`, `cc5bec35b`, `ab14c229c`, `61e93628d`);
modals (shift/product/customer/held/discount/payment) (`e364de4f7`, `7be4d0b76`, `5635b3dca`,
`4587ed2e9`, `684418e34`, `5ba8ab28d`, `d16c34e3f`, `142cb9880`, `4d72378ee`, `27bd72f30`); overlay
stacking & Escape (`05bab409a`, `a82ecd63d`, `f690f9f67`, `711bea398`, `4bfd38860`, `3713fa4f3`,
`3f785f849`, `e1f68ad68`); retail wording/catalog (`5b61df4ba`, `6a7fe6569`, `315c5252a`); licence
verdict opens the web dashboard (`f169b8014`, `94d69c90d`, `886dde9bf`, ADR `1674c8cb5`); mobile
snapshot collision (`379b4cdeb`), APK download confinement (`52a249631`), bounded updater check
(`011e1ae00`, `96afa1f5e`), release signing/attestation docs (`c6527fd39`, `9e9fe9c69`, `3868d4dee`,
`0254ae927`, `05b9c1d21`, `635bd3b17`, `0c3bb324d`, `0805cafc2`, `ab0fa5f04`, `6ddc5f714`), misc
(`1c31a24dd`, `109eac38d`, `5fd21e48e`).

**Per-type/area counts:** refactor retail 26, fix retail 17, fix ui 8, docs release 4, fix mobile 3,
feat retail 3, refactor sales 2, fix settings 2, fix scripts 2, fix release 2, docs ci 2, test ui 1.

**Verification note:** no full `bash scripts/check.sh` or `cd ui && npm run check:all` was run that
day; the day's verification is per-commit targeted suites recorded in each commit. Journal entry
backfilled 2026-12-17 because no 2026-12-15 entry existed.

MEDIA REFS: none.

## 2026-12-16 — a11y floors, release/updater signing, and the install fixes: 49 commits (backfilled 2026-12-17)

**What landed.** 49 commits: a11y — heading order and main landmark (`2af78cff2`, `dab9571da`),
contrast AA in both themes (`625e07ffe`), 44px touch floor (`b91fb9dfa`, `855ce6a96`), gridcell
roles (`fe6ae6652`), cart header banner (`ca9fb7c58`), category strip tablist keys (`8d706fb83`);
ui — stacking/animation (`309e2ed0d`, `054fbb470`), update sentinel (`52e1ff94d`), kiosk idle guard
(`4b2738d04`), theme token inheritance (`4c4c0287b`), jsdom Storage on Node 24 (`9caba224a`);
release/updater signing — macOS payload by name (`0f3f0378a`), signing seed pubkey refusal
(`d01a45dee`), post-SignPath re-sign (`90ea8baa4`), min_version normalization (`320f93c8e`), docs
(`ad87f3477`, `83a78e3e3`, `419291e3d`); install — macOS DMG mount (`9303d7a85`), Windows exe launch
(`975e65adb`), Debian package name (`fb0bf3b06`, `fa72a6468`), verified-path stdout (`e728f7817`);
mobile — permission box after revoked grant (`8dd4ed4fb`), double-tap downloads (`7cb9c5ab7`),
rollback markers in one transaction (`e72de5a4b`); PR #136 unblock (`074c366dc`, `88a906a8e`) and
Android CI docs/run (`24c26b0e6`, `1fe78bd8a`, `1bf8561d9`); docs/skills/citations (`97ca3acfa`,
`6be215f33`, `3141796f2`, `782a10e75`, `b8f119496`, `7adcaebed`, `41313e212`, `06e7288f5`,
`77d9bc4d2`, `6371b9476`, `b5176fa87`, `93eb31303`, `982888b45`).

**Per-type/area counts:** fix ui 7, fix install 4, fix ci 4, fix a11y 4, fix release 3, fix mobile 3,
docs install 3, refactor retail 2, fix retail 2, docs release 2, test ui 1, test retail 1.

**Verification note:** no full `bash scripts/check.sh` or `cd ui && npm run check:all` was run that
day; per-commit targeted suites. Journal entry backfilled 2026-12-17.

MEDIA REFS: none.

## 2026-12-17 (late) — updater resume bounds, install purge, and the freeze-window close-out

**Nine commits before close-out:** `53223d468` (surface APK checksum read errors),
`d2157a38f` (install README correction), `dcdd70eb7` (Android NDK pipefail),
`514472517` (purge Linux app cache), `6ca164341` (release desktop Update handle after install),
`ac876da97` (resumed APK totals from Content-Range), `d37f7bf02` (docs), `eb153e0db` (refuse a
resumed 206 at the wrong offset), `e50ef048e` (docs).

**Close-out by this session:** re-anchored three stale comment citations and added the gate's own
pragma to the three deliberate fixtures the comment-citations gate grades
(`d67019192`, `281837a2c` — `node scripts/check-comment-citations.mjs` now 0 findings, 1387
citations in 2232 files); closed `SET-WRITE-TX-01` in the register with the repair already landed
in `a0d7b3e84` and re-verified `cargo test -p modules-settings` 23 passed + 1 doctest
(`2b2ec862d`); backfilled the Dec 15/16 journal entries above.

**Open:** full `bash scripts/check.sh` and `cd ui && npm run check:all` still not re-run since the
last full pass; freeze-plan §3.2 (Windows lane rebuild/digests) and §3.4 (tablet timing) open;
`TOP-PIN-01` and `TENANT-UNIQUE-01` need owner rulings; no push.

MEDIA REFS: none.
Open objectives carried verbatim: UPDR-01 wiring stays OPEN as owner-design work (needs a success
discriminator); PLG-LINETARGET-01 implementation stays OPEN as owner-design work (the sale model has
no per-line discount field). The PR/push decision is the user (branch 0.0.42 has no upstream and no
open PR).

## 2026-12-21 — IMPORT-04: undecodable .kasirpkg rows are now a hard error in both import lanes

**Problem:** The five row-decoding arms in `crates/kasirmu-cli/src/commands/kasirpkg.rs` and
their twins in `crates/kasirmu-bridge/src/data.rs` were `if let Ok(row) =
serde_json::from_value::<T>(val)`. A package written by a build whose row shape drifted, or a
hand-edited package, imported zero rows of that type, counted none, and reported success (CLI
exit 0, bridge `Ok` with a short `*_imported` count). The export side had been hardened against
this shape by O-M50; the import side had not. The IMP-01 register follow-up recorded this exact
residue.

**Solution:** `decode_import_row<T: DeserializeOwned>(val, arm, row)` (CLI
`crates/kasirmu-cli/src/commands/kasirpkg.rs:322`, bridge `crates/kasirmu-bridge/src/data.rs:545`)
propagates the decode error through `?` with the arm name and 1-based row index. Since every arm
runs inside the import transaction, the `?` rolls the whole package back. The bridge maps to
`BridgeError::Invalid`. Grounded in Red-before-Green on three tests: two in
`crates/kasirmu-cli/src/commands/kasirpkg_tests.rs` (malformed product row; user row missing
`pin_hash`) and one in `crates/kasirmu-bridge/src/data_tests.rs` (malformed customer row after a
good product arm), each observed failing with the retired silent-skip behaviour first. Stale
comments claiming the arms swallow decode failures were updated in the same commit.

**Commits:** `bc204bd51` — fix(import): abort loudly on an undecodable kasirpkg row.

**Test counts:** `cargo test -p kasirmu-cli --lib` 172 passed / 0 failed; `cargo test -p
kasirmu-bridge --lib data::` 64 passed / 0 failed; `cargo test -p platform-core --lib
user_deserialization_requires_pin_hash` 1 passed; scoped clippy clean; `cargo fmt --all --
--check` clean.

**Remaining risks / follow-ups:** the bridge batch quota gates in
`crates/kasirmu-bridge/src/data/helpers.rs:199,247` still `filter_map(..ok())` when counting
rows pre-transaction. A malformed row is under-counted there, but the import loop now aborts on
that row before committing, so the gate under-counts only a batch that will be refused anyway
(fail-closed); left unchanged to keep the slice on the import loop. The custom-`role_id` FK half
of the IMP-01 follow-up remains open. No push.

## 2026-12-22 — FREEZE-06: the four open freeze-window items answered, two acceptance lines named as blockers

**Problem:** The freeze-window plan's log closed 2026-12-21 with four items still "awaiting an owner":
`TOP-PIN-01` (step-up PIN checked for non-blankness only), `TENANT-UNIQUE-01` (four live cross-tenant unique
indexes on the hub), the ARCH-01 implementation lane (§3.5 decided the shape in ADR-69 but named no
implementer), and §3.2/§3.4 (Windows-lane rebuild digests and tablet timings) that this macOS host cannot
produce. Nothing in the register said which way the owner had ruled, so the next session would have
re-litigated the same questions.

**Solution:** Recorded the owner rulings in the register and the plan log: TOP-PIN-01 Option A (keep ADR-66 D5,
verify `step_up_pin` against `users.pin_hash` with a real `users.id` in the dashboard session; post-freeze);
TENANT-UNIQUE-01 per-index (the four live indexes plus `idx_locations_primary` and `uq_product_variants_barcode`
become `(tenant_id, col)` post-freeze; `idx_suppliers_code`, `idx_purchase_orders_po_number`,
`idx_stock_thresholds_global`, `idx_payments_idempotency_key` stay global and are documented as deliberate);
ARCH-01 owner/target named (cloud/sync lane, January 2027) with the implementation written up in
`docs/plans/_backlog/plan-arch01-cloud-drain.md`. §3.2 is recorded as a blocker, not a pass: `release.yml`
triggers only on `push: tags: ['v*']`, signs the updater payload at `:243-267`, and this repo has no
`UPDATER_PRIVATE_KEY` secret and no `release` environment (`:614`), and no Windows lane exists on this host —
so no tag push was made and the digests stay un-earned. §3.4 is recorded as a named exception: `adb devices`
returned empty, so the tablet stopwatch timings were not taken. dev-ci routing was re-verified closed
(`bash scripts/tests/test-ci-routing.sh` 25/25). `docs/plans/README.md` counts updated (`_backlog/` 7 → 8)
and `docs/records/README.md` regenerated.

**Commits:** `af82ff88b` — docs(records): record freeze-window owner rulings and name two acceptance blockers
(5 files; the journal line itself is a follow-up docs commit).

**Test counts:** doc gates only for a docs change: `python3.12 scripts/verify/verify-root-policy.py` exit 0,
`python3.12 scripts/checks/check-docs-budget.py` exit 0, `python3.12 scripts/checks/check-register-hygiene.py`
exit 0, `python3.12 .agents/skills/docs-auditor/scripts/check-dead-refs.py` exit 0 (0 unresolved in 13 live
docs), `python3.12 scripts/verify/verify-ci-docs-drift.py` exit 0 (0 drift items),
`node scripts/dev/generate-records-index.mjs --check` exit 0. `bash scripts/check.sh` and
`cd ui && npm run check:all` were not re-run for a docs-only entry.

**Remaining risks / follow-ups:** §3.2 and §3.4 stay open until a Windows runner and a reference tablet exist;
`TOP-PIN-01` and `TENANT-UNIQUE-01` implementations are post-freeze work; ARCH-01 stays OPEN until ADR-69 §6
lands; no push.

MEDIA REFS: none.
Open objectives carried verbatim: §3.2 (Windows-lane NSIS/MSI rebuild + digests) and §3.4 (physical-tablet
timings) remain open; `TOP-PIN-01` Option A and `TENANT-UNIQUE-01` per-index implementations are post-freeze;
ARCH-01 implementation (cloud/sync lane, Jan 2027) remains open; user's approval quote (m02986): "do your
recommendations. verify, commits" — push has not been ordered.

## 2026-12-21 — IMPORT-05: a package user's custom role no longer aborts the whole restore

**Problem:** Roles are not an exported arm of `.kasirpkg` (`KasirpkgPayload` has no
`roles`), yet every production install can author custom roles: the Staff screen's
Role authoring panel calls `create_role_scoped`, which mints `role-<uuidv7>` ids
outside `ROLE_PRESETS` (wired in both desktop and mobile app builders). Both import
lanes wrote `user.role_id` verbatim into `users.role_id` and `assignments.role_id`,
both real foreign keys to `roles(id)`, so a package exported from one install and
restored into another carried a role the target did not have and aborted the WHOLE
restore on `FOREIGN KEY constraint failed`. This closes the role half of the
IMPORT-01 follow-up; the "whether custom role ids are reachable from production"
question it left open is now answered from the two app-builder call sites.

**Solution:** one core method owns the rule:
`Store::resolve_import_role` (`crates/kasirmu-core/src/db/roles.rs:221`) returns the
id unchanged when a LIVE role row exists, otherwise the built-in zero-grant
`role-custom` preset with the original id in `fallback`, and a hard
`CoreError::Validation` naming both ids when even the fallback is absent. Both users
arms resolve once per row and bind the resolved id to both the users and the
assignments write; the CLI prints the substitution after commit and the bridge
`tracing::warn!`s it. Trashed roles are treated as missing so they can still be
purged. Grounded in Red-before-Green: CLI tests failed with `Error code 787: Foreign
key constraint failed`, bridge tests with `sqlite: FOREIGN KEY constraint failed`
(the bridge tests also lift the Free staff cap to Pro so the new package user reaches
the FK instead of the quota gate).

**Commits:** `5dca39f32` — fix(import): fall back to role-custom for a package role
the install lacks (6 files, +454/−5).

**Test counts:** `cargo test -p kasirmu-core --lib roles` 53 passed / 0 failed;
`cargo test -p kasirmu-cli --lib` 174 passed / 0 failed; `cargo test -p kasirmu-bridge
--lib import_data_` 15 passed / 0 failed; scoped clippy clean; `cargo fmt --all --
--check` clean; docs gates clean.

**Remaining risks / follow-ups:** the fallback is fail-closed — a restored user loses
their previous custom grants until an operator re-assigns permissions. There is still
no package arm carrying role definitions; adding one is a format change left out of
this slice. The CLI `db init` seeds only owner/manager/staff inline, not `role-custom`,
so a CLI-initialised DB that never ran provisioning would hit the both-ids refusal
until seeded. No push.

## 2026-12-22 — IMPORT-06: the CLI `db init` seeds roles from the shared presets

**Problem:** `run_init_db` seeded roles from a hand-written three-row
`INSERT OR IGNORE` (`role-owner`, `role-manager`, `role-staff`) whose manager/staff
grants had drifted from `ROLE_PRESETS` (`platform/core/src/rbac_presets.rs`), and it
omitted `role-admin`, `role-auditor` and the zero-grant `role-custom` placeholder.
Every other bootstrap path seeds all six through `Store::seed_default_roles`. The
IMPORT-05 unknown-role fallback resolves to `role-custom`, so a CLI-initialised
database that never ran provisioning refused an imported user with an unknown role
instead of falling back, and a re-run never re-synced a changed preset.

**Solution:** `run_init_db` now calls `store.seed_default_roles()` instead of the
inline `execute_batch`, so the preset table is the single source and both seeding and
re-sync are idempotent. CLI README and ROADMAP's "3 default roles" claim updated.

**Commits:** `2b68b9cff` — fix(cli): seed init-db roles from the shared role presets
(2 files, +46/−10).

**Test counts:** `cargo test -p kasirmu-cli --lib` 175 passed / 0 failed (the new
`run_init_db_seeds_every_builtin_role_preset` RED before: `init-db did not seed preset
role role-admin`); clippy clean; `cargo fmt --all -- --check` clean; docs gates clean.
No push.

## 2026-12-22 — KDS-03: a replicated KDS recall now reaches the peer board

**Problem:** Both LAN receive arms (`apps/desktop-tauri/src/setup_lan.rs`,
`apps/mobile-tauri/src/setup_lan.rs`) applied `KdsSyncEvent::Recalled` through the
forward-only `update_kds_status` and discarded the error. That writer refuses
`served -> preparing/ready`, so a recall published by the origin (KDS-02) was rejected
on every peer and the peer board kept the ticket served, silently.

**Solution:** new `Store::apply_remote_kds_recall` in
`crates/kasirmu-core/src/db/kds_orders.rs` reads the ticket and routes a served ticket
asked back to `preparing`/`ready` through `recall_kds_order`, else `update_kds_status`.
Both LAN arms call it and `tracing::warn!` on failure instead of discarding the error.

**Commits:** (code) fix(kds): route a replicated recall through the recall writer.

**Test counts:** `cargo test -p kasirmu-core --lib -- db::kds::` 120 passed / 0 failed
(new `apply_remote_kds_recall_routes_a_served_ticket_through_the_recall_writer` RED
before the helper existed — `no method named apply_remote_kds_recall`); `cargo test -p
kasirmu-bridge --lib -- kds::` 39 passed / 0 failed; `cargo check -p kasirmu-app` and
`-p kasirmu-mobile` Finished; `cargo fmt --all -- --check` clean. No push.

## 2026-12-22 — REKEY-01 follow-up: the crypto family tests now pin all ten at-rest families

**Problem:** the two at-rest family tests in `crates/kasirmu-crypto/src/lib_tests.rs`
still enumerated eight families and asserted `seen.len() == 8`, while
`AtRestFamily` (`crates/kasirmu-crypto/src/lib.rs:800`) had grown to ten with the
cloud-export and payment-gateway families. A new at-rest family could have shipped
with a duplicate domain and neither test would have noticed it.

**Solution:** both tests now list all ten variants, `seen.len() == 10`; the
closure split (`SmtpAtRest | ProfileAtRest | CloudExportAtRest |
PaymentGatewayAtRest`) and the `accepts_legacy_plaintext` comment follow the
current enum.

**Commit:** `40950936f` — test(crypto): pin all ten at-rest credential families
(2 files, +15/−8).

**Test counts:** `cargo test -p kasirmu-crypto --lib` 44 passed / 0 failed;
`cargo clippy -p kasirmu-crypto --all-targets -- -D warnings` clean;
`cargo fmt --all -- --check` clean. No push.

## 2026-12-22 — CONFLICT-LIST-STATUS: a refused conflict list now reports the refusal

**Problem:** `list_sync_conflicts_scoped` on both shells decoded the response body without
checking the HTTP status, so a `403 plan_required` (Free tenant) surfaced as
"conflict list decode failed" — a generic internal error — instead of the subscription
refusal. The resolve command (CONFLICT-RESOLVE-01) had already been fixed; this is its
sibling.

**Solution:** both shells check the status through a
`conflict_list_http_outcome(status, body)` helper before decoding: 2xx proceeds,
403 `plan_required` maps to `CoreErrorKind::SubscriptionUpgradeRequired`, anything else
names the status. `ui/src/utils/app-error.ts` maps `subscriptionupgraderequired` to the
subscription copy.

**Commit:** `e60eebcdd` — fix(sync): report a refused conflict list by status, not as a
decode failure (6 files, +153/−5).

**Test counts:** `cargo test -p kasirmu-app --lib -- commands::sync` 4 passed / 0 failed;
`cargo test -p kasirmu-mobile --lib -- commands::sync` 29 passed / 0 failed; UI
`app-error.test.ts` 20 passed; `cargo fmt --all -- --check` clean; eslint clean. No push.

## 2026-12-22 — LAN-02: a discovered table snapshot no longer rolls the floor plan back

**Problem:** the tablet's LAN discovery arm applied `discovery.table_states` by calling
`update_table` unconditionally for known tables (and `create_table` otherwise), swallowing
errors. An older snapshot could overwrite a newer local edit — the stale-wins race LAN-01
fixed for status events, left open on the discovery path.

**Solution:** new `Store::apply_discovered_tables` in
`crates/kasirmu-core/src/db/tables.rs`: validate every row first, then one transaction that
inserts unknown tables and replaces known tables only when the snapshot's `updated_at` is
strictly newer; an empty `updated_at` counts as now; an invalid row rejects the batch. The
tablet arm calls it and warns on error.

**Commit:** `305b13805` — fix(lan): apply a discovered table snapshot monotonically
(3 files, +196/−6).

**Test counts:** `cargo test -p kasirmu-core --lib -- db::tables::tests` 46 passed / 0
failed (including the two new `apply_discovered_tables_*` tests);
`cargo check -p kasirmu-mobile` Finished; `cargo fmt --all -- --check` clean. No push.

## 2026-12-22 — WEBHOOK-DEDUP-OPEN-01: a database fault no longer makes the dedup gate fail open

**Problem:** `event_already_processed` answered `bool` and mapped every backend failure to
`false` (`unwrap_or(false)` / `unwrap_or(0)`), so during a database fault the webhook dedup
gate degraded to "never seen" while `record_event_processed` could not record the row
either — every redelivery re-applied the side effect with no second line of defence.

**Solution:** the helper and its Square twin now return
`Result<bool, (StatusCode, String)>`; a pool/query failure is a 500 naming the read, and
both handlers propagate with `?`. A dedup read that cannot run keeps the event open at the
provider and queues nothing.

**Commit:** `2945bb0ab` — fix(webhooks): fail closed when the dedup read fails
(2 files, +98/−19).

**Test counts:** `cargo test -p kasirmu-cloud --bin kasirmu-cloud -- webhooks::` 58 passed
/ 0 failed / 2 ignored (new `a_failed_dedup_read_is_not_answered_as_a_new_event`);
`cargo fmt --all -- --check` clean; clippy on touched files clean. No push.

