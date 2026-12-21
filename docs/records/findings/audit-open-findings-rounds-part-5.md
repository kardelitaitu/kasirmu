### Round 225 (2026-11-09) -- bundle-parity: the two-glob gate on fixtures, all six buckets reachable

verify-bundle-parity.py read ROOT twice as paths (UI_SRC_DIR,
LOCALE_DIR) and once as a join (ROOT / raw for --staged-only
positionals) and once for rel paths. main(argv=None, root=None)
resolves base and re-derives ui_src and locale_dir from it; the staged
positional join and the relative_to() that feeds every file:line print
follow. Six rungs, and the design note is that the fixture is the
SMALLEST in the arc: one .ftl pair (demo.ftl / demo.id.ftl) plus one
.tsx — because this gate's evidence is exactly "a locale pair and the
tree that consumes it", so a complete fixture is four short strings,
not a git repo.

The rungs: the killing rung (a site missing from BOTH bundles fails
rc 1 at "[ui/src/features/demo.tsx:2] missing-key-zz"; the checkout
measures "0 missing key(s)." at rc 0 — rc-keyed kill, probe225
confirmed), the complete pair reading clean, the id-only bucket firing
on its own with its own label, --report-only printing the same finding
at rc 0, --staged-only joining the positional under the FIXTURE and
grading it strictly (rc 1, and the assertion checks that the
informational "none are eligible" zero did NOT fire), and --scan-dirs
naming no directory refusing rc 2 under the fixture's ui/src.

Rung 5 deserves its note: --staged-only's no-eligible-files path exits 0
by design ("nothing verified, no regression introduced"), which is the
same shape as the hollow-corpus holes rounds 216 and 221 fixed elsewhere.
Here it is NOT a hole — the gate says so loudly, on stderr, with the
count of paths it dropped — but the rung asserts the ABSENCE of that
zero anyway, because the two zeros (nothing-eligible vs. real verdict)
must never be confusable in a rung either.

Self-test reads "SELF-TEST OK (6 cases, no files touched)" plus the
6-rung ladder; live run unchanged: "verify-bundle-parity: 0 missing
key(s)." at exit 0.

Honest limits: the ladder grades the default <Localized> surface only —
getString, navkeys, key-fields, id-maps and dynamic literals are graded
by the extractor self-test on synthetic strings (6 cases), not by a
rung through main, because a fixture exercising all six surfaces is a
fixture of the PATTERN, not of the seam, and the seam is what this arc
moves; the programmatic-id count stays documented as approximate (its
docstring says so); and --check-domain-pairs is untouched by the seam
(it reads the same two locale globs, already re-derived). The
scoped-reads (r213), retire (r214), state-closure (r216),
fluent-families (r217), scratch-leaks (r218), shadow-copies (r219),
chokepoints (r220), reentry-guards (r221), feature-registry (r222),
ftl-orphans (r223), and unwrap-panic (r224) limits stand. Docker daemon
still down (probed r159): E2E / llvm-cov / nextest-junit receipts
remain PG-gated. Root-policy RED on the foreign todo.md (r174);
core-size RED on the ADR-59 +64 (r181) — both await their owning lanes.

### Round 226 (2026-11-09) -- architecture-boundaries: the tool that already had --root, and a probe that refuses to pass vacuously

verify-architecture-boundaries.py is the arc's special case: it already
took --root, its five walkers all take (root, scope), and its census
floor already separates fixture runs (metadata-file) from real ones.
The r166 contract here is therefore CALLABILITY -- main(argv=None,
root=None), argv explicit, a root kwarg that overrides --root exactly
as --root overrides the default -- and the ladder's job is to prove the
kwarg moves every walker together. Six rungs: the killing rung (a
fixture invoke bypass fails rc 1 through --json with the fixture path
named), the clean fixture greening WITH its zero population named
("[population examined: 0 crate(s)" -- the denominator this file's own
docstring fought for), --report-only saying NOT JUDGING at rc 0, a
baseline entry tracking the finding at rc 0 (the entry's target is
computed by the SAME extractor the finding comes from, so recorded debt
and fresh findings provably share one key), the same entry reading
STALE rc 1 over a tree whose finding is gone, and a REAL one-crate
cargo workspace -- no metadata fixture -- refused rc 2 by the census
floor ("names only 1 crate(s)"), the floor's first live exercise since
its 2026-10-23 landing.

Two catches, both recorded because both were caught by the harnesses
refusing to lie. First, the probe: its first draft wrote the fixture
metadata with a %r-quoted string, which is not JSON -- both true and
mutant sides then refused rc 2, and a naive "rc differs" assertion
would still have failed, but the probe's real guard is that it asserts
the true side's POSITIVE verdict (rc 1 with the fixture file named)
before comparing. A probe that can pass on two refusals is not a probe.
Second, the measured kill path: the committed probe keeps the fixture
metadata on the mutant, so the kwarg-dropping main pairs the fixture
graph with this checkout's root and check_graph_root itself refuses the
wrong-tree pairing (mutant rc 2, fixture rc 1). The kill is real but it
lands through the graph-root guard, not the default-root route the
docstring first sketched -- the probe file records the measured path.

Self-test reads "SELF-TEST OK (18 cases, no files touched)" plus the
6-rung ladder; live unchanged: "0 tracked transitional finding(s), 0
new/expired blocking finding(s)" over 41 crates / 603 edges at exit 0.

Honest limits: rung 6 assumes cargo on PATH (same assumption the
git-fixture rungs make about git); the graph-root kill depends on both
sides resolving the same tempfile string (Windows short-path forms
could break the equality -- the probe prints what it compared); --strict
stays parsed-never-read, the docstring's own declared limit; and the
node suite in scripts/__tests__/ keeps driving --root its own way,
untouched. The scoped-reads (r213), retire (r214), state-closure (r216),
fluent-families (r217), scratch-leaks (r218), shadow-copies (r219),
chokepoints (r220), reentry-guards (r221), feature-registry (r222),
ftl-orphans (r223), unwrap-panic (r224), and bundle-parity (r225)
limits stand. Docker daemon still down (probed r159): E2E / llvm-cov /
nextest-junit receipts remain PG-gated. Root-policy RED on the foreign
todo.md (r174); core-size RED on the ADR-59 +64 (r181) -- both await
their owning lanes.

### Round 227 (2026-11-09) -- namespace-governance: the last un-contracted tool, and the sibling whose baseline learned T3

verify-namespace-governance.py (1942 lines, the largest in the survey)
closes the arc list that began at r165: main(argv=None, root=None),
argv explicit, a root kwarg that overrides --root exactly as --root
overrides the default, every walker already root-parameterized (the
tool had the flag since its 2026-10-23 landing). The six-rung ladder
ends differently from its siblings, because this tool has TWO of its
own floors: scan() refuses rc 2 when modules/ holds no production
source ("nothing was graded" -- its own hollow-corpus defense, first
live exercise here), and dependency_findings iterates manifests, not
module dirs -- a fixture without modules/*/manifest.json has NO Rule 3
surface at all, which the first rung-5 draft measured as
undeclared_edges: 0 and now names in a comment. Rungs: the killing rung
(an unmarked cross-vertical read in fixture SQL fails rc 1 through
--json with the fixture path named), the benign fixture greening WITH
"[population examined: 1 module source file(s)", the T3 rung (below),
an unclassified EventHandler impl blocking rc 1 (Rule 2's registry-side
of the census), the strict pair (a granted read passes by default rc 0;
--strict promotes the undeclared-dependency note to a verdict rc 1,
Phase 4 P4.5's first live exercise), and the empty-modules refusal.

The round's real find is a DELIBERATE DIVERGENCE from the sibling
contract. verify-architecture-boundaries.py's baseline excuses: a
matched entry tracks the finding at exit 0 (r226 rung 4). THIS tool's
baseline does not: apply_baseline's T3 rule (added with the grant
marker work) demotes a baseline entry over an UNMARKED cross-vertical
read to baseline_status "unmarked" and BLOCKS it, with remediation
demanding the in-code marker -- "exceptions must be visible at the
call site", not hidden in a JSON file. The ladder's rung 3 was first
written to the sibling's semantics and measured WRONG (rc 1, frozen 0);
it now pins the actual contract: an entry that matches still blocks,
saying the marker is what is missing. Two sibling gates, two baseline
philosophies, both now pinned by their own ladders.

probe227 kills on a cleaner path than r226's: the mutant (root kwarg
dropped, argv empty) grades the real checkout, whose frozen baseline
holds at exit 0, while the fixture's unmarked read exits 1 -- rc-keyed,
no wrong-tree refusal needed, and the probe asserts the fixture side's
POSITIVE verdict (rc 1 + fixture path named) before comparing, so a
both-sides refusal can never read as a kill. Live unchanged: "1 frozen
cross-vertical edge(s), 0 new blocking finding(s), 0 stale baseline
entry(ies), 0 informational finding(s)" over 55 module source files at
exit 0.

Honest limits: the rungs self-calibrate their table from THIS module's
TABLE_TO_MODULE constant (scan consults the module-level map, not
modules/ownership.json -- load_ownership feeds the emit/check-ownership
pair, a different surface), so a ladder failure here says the map, not
the ownership file; rung 5's granted path depends on the marker sitting
within GRANT_MARKER_WINDOW=4 lines of its literal; --strict is now
ladder-pinned but Phase 4 P4.5 promotion of REAL trees remains the
owning lane's call; the census modes (--census/--emit-census) and the
registry emit/check pair are not ladder-covered -- their self-test
cases (18) hold. The scoped-reads (r213) through bundle-parity (r225)
and architecture-boundaries (r226) limits stand. Docker daemon still
down (probed r159): E2E / llvm-cov / nextest-junit receipts remain
PG-gated. Root-policy RED on the foreign todo.md (r174); core-size RED
on the ADR-59 +64 (r181) -- both await their owning lanes.

### Round 228 (2026-11-09) -- debt-ledger: the checker that re-runs its self-test on every grade

check-debt-ledger.py opens the second arc (nine checkers still
un-contracted after r165's list closed at r227; smallest first). Its
shape forced the contract into the file's own idiom: there is NO
argparse -- main() read sys.argv[1:] raw -- so argv is now the raw list
(sys.argv[1:] when None), and root flows as PARAMETERS into git() and
entries_with_dead_file_refs rather than by mutating the module REPO
global; the choice is not taste, the file's own self-test patches that
global with global REPO for its plumbing cases, and a parameter read at
call time (cwd=repo or REPO) keeps that patch working byte-for-byte.

The round's find is structural, and it was found by the harness
crashing, not by a review: THIS tool's main() re-runs the rule
self-test on EVERY grade -- the "RULES WENT DEAF" guard, built because
each of its five predicates has been wrong once -- so the arc's
standard chain (self_test ends with return shell_ladder()) recurses
forever: rung calls main, main re-runs the self-test, self-test chains
the ladder again. Measured as a RecursionError hundreds of frames deep
before any rung ran. The fix keeps the chain only in the EXPLICIT
--self-test dispatch (self_test(run_ladder=True)) and adds a re-entry
guard that turns the one legitimately nested call -- rung 8 driving
--self-test through argv from inside the ladder -- into a printed skip.
A sibling arc lesson inverted: the previous eleven ladders were
chained safely only because their mains ran the self-test ONCE.

The eight-rung ladder gives each of the five report arms its own rung
that fires exactly that arm (summary-table Total, dead-only refs,
closing-commit-without-section, section-over-undefined-id, gutted
body), plus the missing-journal refusal, the --self-test dispatch
through argv, and the killing rung FIRST (a closing commit over a
section-less journal, rc 1, the O-H01 shape the file was born for).
Three rung corrections were measured, not assumed: the run() helper
initially captured no stdout (said='' while rc was right -- output
capture is part of the harness, and the failure print proved it); a
fixture id O-Z99 is not a tier at all (ID_RE is [HMLT]) and read as
"names no entry id at all" instead of the header-less case (O-T99 used);
and the section() helper's 60-x anti-gutting padding defeated rung 6's
own fixture until the gutted body went raw.

probe228 kills on the cleanest path in the arc: the mutant grades the
real checkout (165-entry frozen ledger, exit 0) while the fixture's
closing commit without a section exits 1; the probe asserts the
fixture's positive verdict before comparing. Fixture git repos commit
with inline -c identity so no global git config is trusted. Live
unchanged: "165 entries defined, 122 sections, every closing commit has
its section" at exit 0.

Honest limits: the rules-deaf guard re-runs the plumbing cases per rung
(eight tempdir git inits per ladder pass -- fast, but the cost is
real); the 4000-commit log cap is unchanged and a ledger whose history
exceeds it grades a window, as before; the ladder does not grade the
self-test's internals beyond the dispatch; fixture identity -c flags
mean a host with broken git still shows rungs 1-2 skipping (git()
returns empty on failure -- the file's own degraded mode, unchanged).
The scoped-reads (r213) through architecture-boundaries (r226) and
namespace-governance (r227) limits stand. Docker daemon still down
(probed r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
Root-policy RED on the foreign todo.md (r174); core-size RED on the
ADR-59 +64 (r181) -- both await their owning lanes.

#### Round 228, addendum -- where the "nine" now lives

r228 named nine un-contracted checkers and recorded no list; r230 searched HEAD, 80+
refs, the reflog, the stash and 129 unreachable blobs and could not recover it, then
had to guess its own target. The authoritative field is now a command, not a memory:

    python3 scripts/census-checker-contracts.py            # the backlog, smallest first
    python3 scripts/census-checker-contracts.py --next-target
    python3 scripts/census-checker-contracts.py --next-round

The "nine" was a cost/value judgement over a 48-wide field and no filter reproduces
it -- do not re-derive it from the count. Record the census command and its output in
the round entry instead. Full reasoning: round 232.

### Round 229 (2026-11-09) -- gate-completeness: the exact-claim gate, and the r228 lesson re-measured from the other side

verify-gate-completeness.py (593 lines) is the gate that caught the
core-size ratchet running unrostered for months: every step "..." in
check.sh must be claimed EXACTLY by a gates.json label (exact, not
prefix -- the migration-smoke-test lesson this file's header carries).
main(argv=None, root=None): argv explicit through argparse, a root
kwarg that overrides the module ROOT default, threaded as a PARAMETER
into the two filesystem-reading walkers (ci_claim_findings' WORKFLOWS
lookup and selftest_findings' ROOT lookup) rather than by re-binding
module globals -- the self-test calls both walkers bare, and a default
read at call time keeps every one of its 34 cases byte-for-byte.

The nine-rung ladder gives every report arm its own fabricated defect:
the killing rung (a "ghost step" no roster row claims, rc 1), the
fully-claimed miniature greening with its counts named ("checked 2
check.sh step(s) against 2 declared runner label(s)"), the duplicate
arm (one step declared twice -- unclaimed()'s label SET silently
collapses two same-named steps, so exact-claim alone cannot see it),
the same duplicate excused by a classified_check_sh_steps entry,
a stale classification, an unknown gate field ("a renamed key removes
a claim silently -- every check still exits 0", the schema arm), a ci
block naming a step the workflow file does not have, the refusal floor
(a tree without evidence files, rc 2, never graded hollow), and the
--self-test dispatch through argv.

And the r228 lesson was re-measured, from the OTHER side: on the debt
ledger the recursion came from main re-running its self-test during a
normal grade; HERE the recursion came from the ladder itself -- rung 9
drives --self-test through argv, which chains the ladder again through
_self_test's tail. Measured as a RecursionError hundreds of frames
deep BEFORE the guard existed (the same crash shape, the same fix, a
different entry path), and the re-entry guard is now standard harness
equipment: the nested call prints "(ladder re-entry from a nested
--self-test: skipped)" and rung 9 asserts that print, so the skip is
evidence, not a silent swallow. A harness lesson worth its own line:
ANY tool whose self-test tail can chain the ladder needs the guard,
whichever side of the call graph the loop closes on.

Two measured corrections this round: my first docstring insertion
closed two docstrings early (SyntaxError -- unterminated string literal
at the orphaned continuation line; the parameter notes now live in
main's comment, where a one-line change belongs), and the first guard
run reproduced the recursion exactly as r228 predicted it could.

probe229 kills cleanly: the mutant grades the real checkout (rc 0)
while the fixture's ghost step exits 1 with the unclaimed-step report
naming it; the positive-verdict guard holds. Live unchanged at exit 0:
"checked 228 check.sh step(s) against 234 declared runner label(s)" --
the header's 2026-11-08 measurement said 226 steps and predicted the
count would grow with check.sh; it has. Read as a date-stamped
measurement, as the file itself insists.

Honest limits: the ladder does not grade the self-test's internals
beyond dispatch, nor the declared-runner-counts rule (self-test-only
surface, unchanged); the workflow-file parser is exercised on one
two-line YAML shape, not the repo's real workflow files; the
classified-excuse rung pins the branch-alternates wording only as an
opaque key -- the reason text is not validated by anyone. The r228
re-entry lesson now covers both loop directions. The scoped-reads
(r213) through debt-ledger (r228) limits stand. Docker daemon still
down (probed r159): E2E / llvm-cov / nextest-junit receipts remain
PG-gated. Root-policy RED on the foreign todo.md (r174); core-size RED
on the ADR-59 +64 (r181) -- both await their owning lanes.

### Round 230 (2026-11-09) -- api-drift-table: the page that believes whatever it last printed

check-api-drift-table.py (194 lines, the smallest un-contracted checker
by the arc's own "smallest first") is the one tool whose entire job is
comparing a PRINTED number with a MEASURED one -- and its measurement
was welded to the checkout: one ROOT global fed both the page and the
subprocess that produces the numbers. The contract is therefore the
narrowest in the arc: doc_path(root) and checker_path(root) derive both
halves from ONE resolved root, so a fixture supplies its own table AND
its own stub surface checker and the two can never come from different
trees. That single-root rule matters more here than elsewhere: a
page/measurement pair from different trees is exactly the chimera this
file was born to catch (r46: the page said 86, the checker said 0, both
green).

The seam also fixed a real hole. main() read now[key] for every bucket
the page printed, so a measurement that OMITTED a key crashed with
KeyError rather than reporting an instrument failure; it now refuses
rc 2 with "the measurement omits bucket(s): ...". A missing key is not
a disagreement, and grading a row against an absent number is how a
gate reports a clean verdict over a dead scan.

Seven rungs, and rung 1 is the killing rung: the fixture page prints 86
while its stub measures 0 and must exit 1 naming the label and both
numbers; a root-dropping main grades THIS checkout, whose table matches
its own measurement, and exits 0 (probe230, kill confirmed -- the probe
asserts the fixture's positive verdict before comparing, the r226
lesson applied). The rest: history prose after the leading number is
not part of the count ("**0** (was 11)", "**0 today** (86 on
08-09-26)" both read 0); a root without the page refuses rc 2; a page
with no bucket row refuses rc 2; a stub that exits 3 refuses rc 2
("exited 3") instead of being mistaken for a disagreement; the omitted
bucket refuses rc 2; and --self-test flows through argv with the nested
ladder skipped by the r228 re-entry guard, which this file needs for
the same rung.

Stub checkers, not real ones: the fixture's measurement is sixteen lines
of Python printing a JSON dict, because running the real
check-api-surface.py per rung would grade this checkout's command
surface eight times over. The stub is the seam's instrument, and the
seam is what this arc moves.

Self-test unchanged at "self-test: 8/8 checks pass", now followed by
the 7-rung ladder; live unchanged: "clean - 4 bucket row(s) match the
measurement" at exit 0. verify-selftests-wired (104 of 106) and
verify-selftest-sweep (101 across 103) both still green.

Honest limits: the ladder grades the leading-int reader and the label
normalisation only through the pre-existing 8 cases, not through a
rung; the four-bucket map is asserted as a LENGTH ("four buckets
declared"), so renaming a bucket key stays ungraded here and is the
surface checker's to catch; and the stub's cwd dependence is asserted
only as "the fixture's checker ran" -- a stub that resolved its own path
absolutely would pass every rung. The r165-arc checker contract from
scoped-reads (r213) through debt-ledger (r228) and its limits stand. The
second arc's remaining targets are NOT enumerated in this repository --
r228 named nine and recorded no list, so this round applied the stated
"smallest first" rule to the un-contracted set rather than claiming to
recover the original order. Docker daemon still down (probed r159):
E2E / llvm-cov / nextest-junit receipts remain PG-gated. Root-policy RED
on the foreign todo.md (r174); core-size RED on the ADR-59 +64 (r181) --
both await their owning lanes.

### Round 231 (2026-11-09) -- selftests-wired: the wiring gate on fixture trees, and a rung that taught its own scope rule

verify-selftests-wired.py (744 lines) is the gate whose OWN birth is this
arc's founding story: measured 2026-09-29, NINE of 24 declared self-tests
were invoked by no runner at all -- including this file's ancestors. Its
evidence tree is the widest of the gates contract so far: three checker
directories (scripts/, the docs-auditor skill, website/scripts) and eight
runner paths (workflows dir, check.sh, check.ps1, two git hooks, the
auditor's own runner script, and two package.json npm-scripts files).

The threading is the first where the root kwarg could not just override one
global: CHECKER_DIRS and RUNNERS are module constants derived from ROOT at
import. The refactor puts their CONTENTS in spec tuples and derives both
constants from ROOT through the specs -- so the constants keep their exact
values (the self-test's 38 cases, including the runner-existence assertions,
are untouched) and a fixture root re-derives the same shapes from the same
single source. checkers(base_root), runner_text(paths), declares_selftest
(rel, base_root), sibling_declared(rel, base_root) and uncalled_from(text,
base_root) all default to the module constants, so every self-test call
stays byte-for-byte.

Eight rungs: the killing rung (a declared flag no runner invokes, rc 1 with
the uncalled report naming the path), the same checker wired by a
miniature check.sh greening with its counted census ("1 of 1 checker(s) in
scope" -- counted, not typed, per the file's own round-102 rule), the
SIBLING arm (a docstring pointer to scripts/test-bar.py that exists but
that no runner invokes -- "(sibling scripts/test-bar.py uncalled)", the
exact rot the 2026-11-08 extension closes), the sibling wired by a bare
runner line, a script-runner rung, the attic trap (a retired workflow under
.github/workflows/attic/ keeping its .y*ml suffix must NOT rescue the flag
-- how verify-flaky-quarantine once looked wired), the vacuous edge pinned
honestly (a tree with NO checkers reads "0 of 0 checker(s) in scope" rc 0
-- the OK line is the evidence), and the --self-test dispatch through argv
with the re-entry guard applied from rung one this round, per the r228 and
r229 lessons.

And rung 5 failed into a REAL finding about the gate's shape: the fixture's
scripts/check-auditor-selftests.sh wired the flag fine -- but the census
read "1 of 2", because the runner-script ITSELF matches SCRIPT_RE
(check-*.sh) and is therefore also audited as a checker that declares
nothing. My first assertion ("1 of 1") was wrong; the gate was right. The
correct behavior is the one the docstring already names: the OK line must
NAME the non-declaring script ("Declaring none of their own:
scripts/check-auditor-selftests.sh.") instead of absorbing it silently --
the very prose gap a round-135 register entry misread as three unwired
checkers. The rung now pins the naming, so the gate's own history is one of
its enforced cases. Measured twice: a wrong expectation can be a probe of
the tool, not only a bug in it.

probe230 kills cleanly: the mutant grades the real checkout (rc 0, 104 of
106) while the fixture's declared-but-uncalled checker exits 1 with the
report naming it. Live unchanged at exit 0: "verify-selftests-wired: OK -
104 of 106 checker(s) in scope declare a self-test and every one is
invoked by a runner."

Honest limits: the ladder does not grade the print-form acceptance
(wired_only_by_print: 11 call sites, zero live print-forms measured
2026-11-08 -- a latent guard, exercised only through self-test), nor
collisions_of/collided_audited (the basename-collision census), nor the
full-line comment stripper beyond what the declaration rungs exercise; the
spec-derivation refactor touches a load-bearing constant pair and its
safety rests on the 38 self-test cases plus the unchanged live output line.
Root-policy RED on the foreign todo.md (r174); core-size RED on the ADR-59
+64 (r181) -- both await their owning lanes. Docker daemon still down
(probed r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
The scoped-reads (r213) through gate-completeness (r229) limits stand.

### Round 232 (2026-11-09) -- a census for a population nobody could re-derive, and the collision it caught while being built

r228 opened a second arc over "nine un-contracted checkers" and named the
rule (smallest first) but recorded no list. This round is the fix for the
class, not for the number: the field is now DERIVED, and each round cites
the command that produced its target instead of a figure no reader can
re-derive. Two consequences worth stating plainly, because both are the
arc's own lesson arriving from the outside.

First, the "nine" is not recoverable as a list and never was a measurement.
Searched before building anything: HEAD, 80+ refs, reflog (no lost commits),
stash (empty), target/, .agents/, and the 129 unreachable blobs a `git fsck`
sweep turned up -- zero hits. And no mechanical filter reproduces nine: at
r227, 48 checkers had a self-test and no ladder; 48 were wired and ladderless;
16 of those had no `root` kwarg and 32 had one; the docs-auditor skill held
12. Every rule yields a different number, none yields nine. So the nine was a
COST/VALUE judgement over a 48-wide field, and the honest artefact is the
field plus a repeatable ordering -- not a reconstruction of the judgement.
census-checker-contracts.py therefore reports the population, the denominator,
and the smallest owed row, and exits 0 on any length of backlog (r109's rule:
a new gate starts green; a 50-item list must not fail a push).

Second, and measured rather than designed: the census is a population
classifier, and its own first draft was wrong in the direction it exists to
prevent. It excluded three fully wired, self-tested checkers --
census-orphan-modules.py, check-ftl-attrs.py, classify-finding-reachability.py
-- because they spell the flag `'--self-test'` in SINGLE quotes and the
classifier tested only double. That shrank the denominator silently, which is
precisely the defect its docstring cites from verify-selftests-wired.py's
round-135 misread. Both quote styles are now accepted and the case is pinned
in the self-test. The population rule was also chosen to make the two
sanctioned exemptions fall out BY CONSTRUCTION rather than by a name table
that would rot: a checker declaring no in-file self-test is excluded (that is
how check-replay-fork.py, whose cases live in a sibling file since r177, and
census-sync-ingest-admits.py, which claims no runner authority, drop out), and
those exclusions are COUNTED AND NAMED in the report, never absorbed. After
the quote fix the outside-population list is exactly those two -- an
independent agreement with verify-selftests-wired.py's own documented shapes,
which is the cross-check that says the classifier is not merely self-consistent.

The round also carries the first executable answer to r229/r230's numbering
race. `--next-round` reads BOTH sources -- the register in HEAD and the one in
the working tree -- and claims max+1, because the number a new entry must beat
is the higher of what another lane sees and what you may already have drafted.
Measured live, and this is not hypothetical: while this round was being built
another lane committed its own "Round 230" (d37497378), leaving HEAD RED with
duplicate 230s and register hygiene failing at HEAD. The duplicate was resolved
by number, not by preference -- the entry committed later became 231, which is
both the chronological order and the only ordering that keeps the log
consecutive without moving either block. This round is 232 because
`--next-round` said so. register hygiene now also runs in pre-push Tier 0
(scripts/run-pre-push.py): it was previously only in the full check.sh matrix
and CI, so neither lane that produced the duplicate could have been stopped
before the push.

Wiring: a census is not a gate. check.sh gets its two steps, and gates.json
gets them as classified_check_sh_steps with the reason inline -- no gates.json
gate row and no CI job, because a permanently-green report does not need a
verdict, and verify-gate-completeness.py graded the classification in both
directions (it refused the entries until check.sh actually declared the steps,
which is the stale-excuse guard doing its job).

Live at r232: 18 of 70 checkers declaring a self-test carry the full contract
(self_test + ladder + root_param + wired), 52 un-contracted, next target
scripts/check-register-hygiene.py at 195 lines. Self-test: 14 cases, no file
read and no git run. verify-selftests-wired stays green at 105 of 107 in scope.

Honest limits: the census grades SHAPE, not quality -- a ladder that proves
nothing and a self-test that cannot fail both count as contracted, and
verify-selftests-wired.py plus each checker's own ladder own those questions;
the population is `.py` only, so `.mjs`/`.sh` checkers (18 of them) are outside
the denominator for a reason this file states rather than a permanence it
claims; `root_param` is a substring test on main()'s signature, so a main that
accepts `root` and ignores it reads as contracted; and `--next-round` is a
convention, not a lock -- two lanes can still both run it in the same second
and both take the same number, which is exactly why register hygiene now
reaches pre-push rather than pre-commit only. The r165-arc contract limits from
scoped-reads (r213) through selftests-wired (r231) stand. Docker daemon still
down (probed r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
Root-policy RED on the foreign todo.md (r174); core-size RED on the ADR-59 +64
(r181) -- both await their owning lanes.
### Round 233 (2026-11-09) -- register-hygiene: the ladder on fixture registers, and a rung that caught a copied assertion

`python scripts/census-checker-contracts.py` named the target: "next target:
scripts/check-register-hygiene.py (195 lines)". This round contracts it --
ladder, root_param, and one new refusal arm -- and records a rung that failed
into a real finding about how these ladders get written.

The gate's own shape made the threading cheap and the ladder's assertion
subtle. `main()` already took `register_path` as a parameter (r158's
self-test needed it), so the ladder never has to fabricate a repository
shape: every rung writes one register into a throwaway directory and names it.
No prefix of the checkout is read, so the real 182-entry log cannot green a
fixture by accident. Rung 1 is the killing rung -- a fixture with rounds 233
and 235 must exit 1 naming the gap, which a main() that ignored its path and
graded this checkout's clean register would never do.

The parameter the census grades is `run_root`, not a decorative token: it is
the ladder's own OFF SWITCH. `--self-test` runs the ladder; the ladder drives a
nested `--self-test` through argv in rung 8; that nested call passes
`run_root=False` so it returns before reaching `shell_ladder()`. Naming the
switch after the census token was a deliberate choice with an honest caveat --
the census reads parameter lists by substring, so the flag means "the word
appears", and this file at least makes the word mean something executable.

Rung 8 then failed, and it was the rung that was wrong. It asserted the
nested self-test would print "ladder re-entry" -- the string a guard prints
when it stops a recursion -- but with the switch in place the nested call never
reaches the guard, so the guard is correctly silent. The assertion had been
copied from `check-api-drift-table.py`, whose rung 7 runs WITHOUT an off switch
and therefore does need the guard. The reference is right for its file and
wrong for this one: a copied assertion is a claim about a different file's
control flow. The rung now requires the re-entry line to be ABSENT, which is
the stronger claim -- the switch demonstrably reached the nested call rather
than the guard incidentally catching a re-entry.

One new arm, found while threading: an undecodable register. Before this round
a register whose bytes were not UTF-8 escaped `read_text` as a traceback and
Python settled it at exit 1 -- indistinguishable from "1 finding", a lie about
which of the three outcomes happened. It is now REFUSED, exit 2, naming the
decode error. The three outcomes the docstring has always claimed (0 clean,
1 findings, 2 REFUSED) are now three outcomes the code can actually produce.

Measured after the change: `census-checker-contracts.py` reports 19 of 70
contracted (was 18), and the file no longer appears in the un-contracted list;
the next target becomes verify-workflow-syntax.py at 213 lines. Live gate
unchanged at exit 0: "register hygiene OK: 182 round-log entries (51-232),
consecutive, honest-limits from r114 on, 1 addendum(s)". Self-test: 12
classifier cases + 4 CLI-shell cases + 8 ladder rungs, exit 0. Dependents
unmoved: verify-selftests-wired 105 of 107; verify-gate-completeness OK.

Honest limits: the ladder was exercised by hand through `register_path` for
rungs 1-7 before the guard existed, and end to end as one run afterwards --
both on a host whose confinement, at the time, DENIED creating files inside
Python's default temp directory. That denial is why the fixture root honours
TMPDIR/TMP/TEMP and why cleanup is best-effort; it is also why the same
denial made every OTHER laddered checker unrunnable on that host during rounds
1-3, which this round did not fix and does not claim to. `root_param` remains
a substring test -- documented above rather than papered over. The ladder
grades the CLI shell and the exit contract, not the classifier's twelve
cases, which the self-test owns. LIMITS_FLOOR is still 114 by measurement, not
by policy: this entry is above the floor and carries a limits paragraph
because the convention requires it, not because a checker can tell the
difference between an honest one and a present one.
### Round 234 (2026-11-09) -- workflow-syntax: a ladder whose fixtures are workflows, and the attic rule graded at last

`census-checker-contracts.py` named the next target: verify-workflow-syntax.py
(213 lines, "missing ladder"). It already took `root`, so this round adds only
the ladder -- seven rungs, each a fixture `.github/workflows` tree graded
through `main(argv, root)`.

Rung 1 is the killing rung, and the reason is specific to this gate: the
repository's own five workflows all parse, so a main() that ignored its root
would grade them, print "5 live workflow(s) parse" and exit 0 against an
unparseable fixture. The fixture must exit 1 naming `dev-ci.yml`, and a
root-dropping main cannot produce that line. Rungs 2 and 3 then separate the
two kinds of green: a parseable workflow counts, and valid YAML that declares
no jobs is rejected rather than reported as parsing -- the "most misleading
possible green" the docstring names.

Two rungs extend coverage the self-test never had. Rung 4 builds a fixture
with a GOOD live workflow beside a BROKEN one under `workflows/attic/`: the
attic exclusion was stated in the module docstring as a decision rather than
an omission, and until this round nothing executed it -- the rule was prose.
Rung 5 is its pair: a top-level `.yaml` IS live, which is exactly the
disagreement between the six historical copies of the glob that
`scripts/_live_workflows.py` exists to end. Both now fail if the shared rule
is ever changed in a way the six copies would have drifted into.

Measured: census 20 of 70 contracted (was 19); the file no longer appears in
the un-contracted list; next target is check-merged-lines.py at 226 lines.
Ladder: 7 rungs, exit 0. Self-test 11 cases unchanged (5 + 1 + 5), exit 0.
Live gate: "verify-workflow-syntax: OK -- 5 live workflow(s) parse and declare
jobs." Dependents unmoved: verify-selftests-wired 105 of 107,
verify-gate-completeness OK, verify-ci-docs-drift 0 drift items.

Honest limits: the same host confinement that round 233 recorded still denies
writes inside Python's default temp, so both files now honour TMPDIR/TMP/TEMP
for their fixture root with best-effort cleanup -- on a host that permits the
default temp this changes nothing. The ladder grades `main()`'s shell and the
live-set rule; it does not re-grade PyYAML's parser or the seven cases in
self_test(), which that function owns. Rung 5 pins that .yaml is LIVE, not
that every checker importing the shared rule agrees -- the other importers are
graded by their own files, and `_live_workflows` itself is outside this
round's scope.
### Round 235 (2026-11-09) -- merged-lines: the scope rules executed at last, and a gate whose fixtures prove it reads its root

check-merged-lines.py (226 lines) was the next census target, "missing ladder".
It already took `root`, so this round adds the ladder -- eight rungs on
fixture `ui/src` trees through `main(argv, root)`.

Rung 1 is the killing rung, and this gate makes it unusually easy to state:
`ui/src` currently carries NO merged statement (measured this round: 1575
files scanned, zero findings), so a main() that ignored its root would scan the
real tree, print "no merged statements found" and exit 0 -- against a fixture
containing exactly one merge. The fixture must exit 1 naming
`ui/src/x/A.tsx:1`, and only a root-reading main can.

Three rungs grade decisions the module docstring argues at length and nothing
had ever executed. Rung 4 pins SCOPE: a merged line outside `ui/src` is not
scanned, which is the round-125 measurement (the generator wrote .rs/.py/.sh
too, yet a sweep found the damage only in TypeScript) that kept this gate from
widening. Rung 5 pins SKIP_DIR: a merged file under `ui/src/node_modules` is
never read. Rung 6 pins the suffix rule: a merged `.md` is out of scope. Each
of these was prose before this round; each is now a case that fails if the
rule drifts. Rung 7 pins `--quiet`: the verdict and exit code survive, the
scan line does not.

Measured: census 21 of 70 contracted (was 20); the file no longer appears in
the un-contracted list; next target is verify-ui-coverage-floors.py at 263
lines. Ladder: 8 rungs, exit 0. Self-test unchanged at 7 matcher + 3 shell
cases. Live gate unchanged: "scanned 1575 .ts/.tsx file(s) under ui/src / no
merged statements found", exit 0. Dependents unmoved: verify-selftests-wired
105 of 107, verify-gate-completeness OK.

Honest limits: the ladder grades `main()`'s shell, the scope rules and the
exit contract -- not `scan_source`'s regex surface, which the seven matcher
cases own; a fixture cannot prove a pattern is COMPLETE, only that this
file's two-sided shape still catches what it caught. The host confinement that
rounds 233-234 recorded still applies, and this file now honours
TMPDIR/TMP/TEMP for its fixtures too. Rung 7 asserts the scan line is absent
under --quiet by substring, so a future line that happens to contain the word
"scanned" would fail the rung for the right reason but a misleading message --
left as measured rather than generalised.
### Round 236 (2026-11-09) -- ui-coverage-floors: the ladder whose killing rung is a REFUSAL, not a finding

verify-ui-coverage-floors.py (263 lines) was the next census target, "missing
ladder". It took `root` already; this round adds seven rungs on fixture trees
through `main(argv, root)`.

The interesting part is which rung kills. In the three checkers this arc
contracted before it, the killing rung was a fixture defect that must exit 1
-- a gap, an unparseable workflow, a merged line. Here the dangerous
root-dropping main would not produce a wrong VERDICT, it would produce a
plausible one: this repository's `coverage/ui/coverage-summary.json` exists
and passes its floors (measured this round: 87.74 / 85.12 / 82.69 / 78.04
against 85.7 / 83.1 / 80.7 / 76.0), so a main that ignored its root would
grade the REAL report against the fixture's floors and return something
believable. Rung 1 is therefore the missing-input arm: a fixture root with
floors but no summary must exit 2 "cannot read the coverage summary", which
no root-ignoring main can print.

Rungs 2 and 3 complete the refusal floor -- a summary that opens but carries
no total block, and a floors manifest with no ui_floors map, both exit 2
naming the input. Rung 7 pins a promise the docstring makes and no case
reached: an explicit `--summary` still wins over the root's default, tested
by pointing the flag at a second fixture that must fire.

Measured: census 22 of 70 contracted (was 21); the file no longer appears in
the un-contracted list; next target is check-fixture-ftl-keys.py at 267 lines
(it needs root_param too, not only a ladder). Ladder 7 rungs, self-test 8 + 4
shell cases, both exit 0. Live gate: "ui-coverage-floors: OK (every metric at
or above its floor)". Dependents unmoved: verify-selftests-wired 105 of 107,
verify-gate-completeness OK.

Honest limits: the ladder grades `main()`'s shell and the two inputs'
refusal arms, not `grade()`'s per-metric arithmetic, which the eight self-test
cases own. It says nothing about per-file coverage or the Playwright-only
flows the docstring excludes -- those exclusions are unchanged and ungraded
here. The host confinement recorded since round 233 still applies; this file
now honours TMPDIR/TMP/TEMP for its fixtures, and the ladder was run with an
ABSOLUTE temp root because a relative one is joined twice by this file's
fixture helper -- a scratch-harness artefact of the round, not a checker
defect, and not fixed here.
### Round 237 (2026-11-09) -- fixture-ftl-keys: root threaded through three walkers, and two refusals that taught the fixture's own shape

check-fixture-ftl-keys.py (267 lines) was the next census target and the first
in this arc needing BOTH parts: "missing ladder, root_param". It had no root
parameter at all, so this round threads one through the three walkers rather
than rebinding globals -- bundle_keys(root), production_blob(root), ghosts(root)
and circular_error_mocks(root) each default to REPO, which is what keeps every
existing self-test call byte-for-byte. Both detectors take it; the second arm
(circular app-error mocks) is a distinct detector with its own regexes, so
leaving it rooted on the real tree would have made half the ladder hollow.

The ladder is six rungs and the first two failed, both times because the FIXTURE
was wrong rather than the gate. Rung 1's stub wrote the entry as a one-line
object literal -- "getString: (id) => ({ 'ghost-key': 'text' })" -- which
FIXTURE_ENTRY_RE does not match, because the regex wants the quoted key at the
start of a line after whitespace. The fixture therefore contained no entries at
all and the rung hit the "no getString-stubbing test found" refusal instead of
the ghost arm it names. The real suites write the entry on its own line, as this
file's own self-test sample has always shown; the fixture now does too. Rung 2
failed the same way.

Rung 1 is still the killing rung -- a fixture ghost key must exit 1 naming it,
where a root-ignoring main grades this checkout's 40 clean fixture files -- but
the two failures are the round's real finding: a fixture is a claim about
production shape, and a fixture shaped by convenience tests the walker against a
tree production never produces. Both refusals the gate has (no bundles, no
stubbing test) now have their own rungs, so the next fixture that omits either
fails loudly instead of quietly grading the wrong arm.

Measured: census 23 of 70 contracted (was 22) -- two parts earned at once; the
file no longer appears in the un-contracted list; next target is
verify-shell-registration.py at 278 lines. Ladder 6 rungs, self-test 4/4, both
exit 0. Live gate unchanged: "check-fixture-ftl-keys: clean - 40 fixture
file(s), every stubbed key resolves". Dependents unmoved: verify-selftests-wired
105 of 107, verify-gate-completeness OK.

Honest limits: the ladder grades the shell, the root threading and the refusal
arms -- not the regex surface, which the four self-test checks own, and not the
bundle parse, which reads this checkout's 5854 keys. FIXTURE_ENTRY_RE still
requires the entry at a line start; a one-line object literal remains invisible
to this gate, which is pinned as a MEASUREMENT (the fixture is shaped to match)
rather than closed with a wider regex -- widening it here would change the
gate's false-positive surface, and that is a decision for a round that measures
it. The host confinement recorded since round 233 still applies.
### Round 238 (2026-11-09) -- shell-registration: a ladder over TWO shells and a table, and an alias that did not reach it

verify-shell-registration.py (278 lines) was the next census target, "missing
ladder". It already took `root`; this round adds five rungs on fixture trees
through `main(argv, root)`.

Rung 1 is the killing rung and it is a strong one, because this gate's real
answer is not a refusal: measured this round, the checkout's two shells diverge
and every divergence is explained -- "OK: 107 documented divergence(s), every
one still real across 2 shells", exit 0. A main() that ignored its root would
therefore print that same green against a fixture whose one-shell command has
no entry at all. The fixture must exit 1 naming `desktop_only`.

This gate's root redirects THREE inputs, not one -- two shell sources and the
divergence table -- so the ladder grades the table side explicitly (rung 2:
the same shells with the entry present must green, "1 documented
divergence(s)"), and the two refusals that come from the shells themselves
(rung 3: no table; rung 4: a shell source with no `generate_handler!` list).
A ladder that only proved the table was read would have left the shell paths
unproven, which is half of what "root redirects BOTH shell sources and the
divergence table" claims.

The ladder also caught a defect in this round's own scaffolding. It first ran
with a NameError: `_tempfile` is imported INSIDE `self_test()`, not at module
scope, so the helper the ladder added could not see it. Fixed by using the
module-level `tempfile` import the file already had; noted here because the
failure was real and the fix is a one-liner that a reader will otherwise
wonder about.

Measured: census 24 of 70 contracted (was 23); next target is
check-dead-controls.py at 286 lines. Ladder 5 rungs, self-test PASS, both exit
0. Live gate unchanged: "OK: 107 documented divergence(s)". Dependents
unmoved: verify-selftests-wired 105 of 107, verify-gate-completeness OK.

Honest limits: the ladder grades the three-input redirection and the exit
mapping, not `handler_names`' bracket walk or its comment stripping -- those
still have exactly the six self-test cases that existed before this round.
Rung 4 accepts any refusal text containing "no generate_handler"; the message
also names the file, which the rung does not check. Two executor outages hit
this round (EXECUTOR_UNAVAILABLE, both self-clearing); the ladder output above
is from the run after the last outage, not a re-reading of an earlier one.
### Round 239 (2026-11-09) -- dead-controls: a ladder beside an existing guard, and two guards that must not substitute for each other

check-dead-controls.py (286 lines) was the next census target, "missing
ladder". Unlike the six checkers this arc contracted before it, this one was
already substantially shell-graded: r175 gave it four cases through
`main(argv, root)`, and it carries its own `_IN_SHELL` re-entry guard. The
census grades the ladder FORM, so what this round adds is the
`_LADDER_RUNNING` guard and `shell_ladder()` / `_shell_ladder_body()`
structure with five rungs.

The interesting design point is that the file now has TWO re-entry guards
and neither is redundant. `_IN_SHELL` exists because main() runs self_test()
as a PREFLIGHT before every sweep, so a shell case calling main() would
otherwise re-enter the self-test forever. `_LADDER_RUNNING` exists because
the self-test's TAIL now calls the ladder, and rung 4 drives --self-test
through argv from inside it. One guards the file's head, the other its tail;
rung 4 asserts the ladder guard is silent on re-entry, and the preflight path
is unchanged. Collapsing them into one flag would make rung 4 either recurse
or skip the whole ladder, so the comment in `shell_ladder()` says why.

Rung 1 kills: this checkout's features tree sweeps clean (measured r239: 0
candidates over 317 files, exit 0), so a root-blind main() would print that
same clean sweep against a fixture holding a dead button. Rung 3 grades the
design/ exemption, which main() keys on the ROOT-RELATIVE path -- the module
comment at :260 records that coupling and no case executed it before.

Measured: census 25 of 70 contracted (was 24); next target is
check-orphan-prototype-files.py at 287 lines. Ladder 5 rungs, self-test
9 detector + 4 verdict + 4 shell cases, both exit 0. Live sweep unchanged:
"0 candidate(s) with no handler ... (317 file(s) read)", exit 0. Dependents
unmoved: verify-selftests-wired 105 of 107, verify-gate-completeness OK.

Honest limits: the preflight means a --self-test run prints the self-test
twice and runs the ladder twice; that is the r175 design, not something this
round introduced, and it is left alone. The ladder grades the shell, the
corpus count and the design exemption -- not `full_tag`'s bracket walk or
`in_comment`, which the nine detector cases own. The "ancestor check not
automated" wording in the report stands: this gate still cannot tell INERT
from RESCUED at runtime, and the ladder does not claim otherwise.
### Round 240 (2026-11-09) -- orphan-prototype-files: a ladder on scratch git repositories, and the report-only half of the exit contract

check-orphan-prototype-files.py (287 lines) was the next census target,
"missing ladder". It already took `root`; this round adds the ladder -- five
rungs through `main(argv, root)`, each on a scratch `git init` repository,
because this gate's corpus comes from `git ls-files` rather than from a walk.

Rung 1 is the killing rung and it is the sharpest in this arc. The fixture
orphan is named `proto-ladder-orphan.js`, a name that appears NOWHERE in this
repository; a main() that ignored its root would scan the real corpus and
could never print that name back. The rung demands the report NAME the file,
so a root-blind run cannot satisfy it even by accident -- unlike the earlier
rounds, where the killing rung had to rely on a verdict differing.

Rung 3 closes a contract hole no case covered: the exit code is "0 always
(report only) unless --strict". Only the strict half was ever executed (the
existing shell case passes --strict), so a mutant that always returned 1 on
an orphan would have survived every case in the file. The rung now runs the
SAME orphan both ways and requires 0 then 1.

Measured: census 26 of 70 contracted (was 25); next target is
verify-selftest-sweep.py at 303 lines. Ladder 5 rungs, self-test 5 detector +
1 corpus + 3 shell cases, both exit 0. Live gate unchanged: "0 orphan(s)
among 10 deployed file(s)", exit 0. Dependents unmoved: verify-selftests-wired
105 of 107, verify-gate-completeness OK.

Honest limits: the ladder grades the shell, both exit modes and the
root-relative corpus; it does not re-grade `orphans()`' arithmetic, which the
five detector cases own. The gate's stated LIMIT still stands and is not
addressed here: a basename mentioned only in prose counts as referenced, so
the report is a floor on orphans rather than an exact count -- the ladder
does not narrow that. Like the rounds before it, the host confinement still
denies writes under Python's default temp, so the fixtures honour
TMPDIR/TMP/TEMP; on a host that permits the default this changes nothing.
### Round 241 (2026-11-09) -- selftest-sweep: a ladder that must not run the roster, plus two rung defects an independent review found

verify-selftest-sweep.py (303 lines) was the next census target, "missing
ladder". It is the only checker in this arc whose `main()` SPAWNS processes --
one per roster entry -- so its ladder is designed backwards from that cost:
every rung keeps the fixture roster to one or two one-line scripts, and rung 1
is simultaneously the killing rung and the cost proof, because a root-blind
main() would run all ~101 real self-tests rather than return a verdict.

Five rungs through `main(argv, root)`: a failing fixture checker fails the
sweep (rung 1), a passing roster greens counting the FIXTURE (rung 2), a
rejected flag stays a FAILURE carrying "FLAG REJECTED" rather than a bucket of
its own (rung 3, the 2026-09-29 lesson, now executed through the roster path
that actually decides the summary line), `--self-test` dispatch through argv
with the ladder guard silent (rung 4), and a roster declaring nothing refusing
rc 2 (rung 5).

TWO DEFECTS IN EARLIER ROUNDS' RUNGS, found by an independent review of round
233-240 and fixed here rather than left recorded:

  1. check-merged-lines.py rung 3 asserted a bare "REFUSED" token, which a
     refusal with ANY wording satisfied -- it graded "something went wrong",
     not "this gate refused for this reason". It now asserts the real message,
     "is not a directory".
  2. verify-ui-coverage-floors.py rung 5 asserted `"lines" not in said`, which
     could never fail: main() prints an ok/FAIL table for all four metrics
     before the findings, so "lines" is always present. The rung now counts the
     graded table rows and requires exactly four rows with exactly one FAIL --
     the isolation its own name claims.

The review also confirmed the root contract is genuinely load-bearing for all
six checkers: with each `main()` neutered to drop its root argument, every
ladder's rung 1 failed and named the real tree's measurement instead.

A THIRD finding is recorded as a limit rather than fixed: the TMPDIR/TMP/TEMP
fixture-root helper this arc added is INERT on this host -- `env -u TMPDIR -u
TMP -u TEMP python scripts/check-merged-lines.py --self-test` passes on the
default temp. The helper is a capability, not a demonstrated fix, and the
register entries that called it one were overstating it.

Measured: census 27 of 70 contracted (was 26). Ladder 5 rungs; self-test 5
cases + 4 shell cases, exit 0. Dependents unchanged.

Honest limits: the live roster sweep was MEASURED RED in this round -- 90
passed, 11 FAILED -- and that result is not attributable to this change. Every
one of the eleven passes when run alone (check-merged-lines.py, re-run
immediately after, printed both OK lines and exited 0), and the same run also
reported checkers this arc never touched (check-bundle.mjs,
check-updater-compat.mjs, verify-doc-uniqueness.py, verify-feature-registry.py,
verify-ps-syntax.py, verify-shell-syntax.py). The likely cause is the roster's
8-way parallel subprocesses competing for this host's temp and CPU; the sweep's
own docstring assumed independent subprocesses, and on this host they are not
independent of the temp path. Filed as an observation, not a verdict -- a
sweep result that flips between isolated and parallel runs is the "bad oracle"
its own docstring warns against, and diagnosing it is a round of its own.

### Round 242 (2026-11-09) -- pipeline-verdicts: the ladder grades both directions of a positional rule

check-pipeline-verdicts.py (305 lines) was the next census target, "missing
ladder". It already took `root`; this round adds five rungs through
`main(argv, root)`.

Rung 1 kills: this checkout's 73 shell scripts are clean (measured r242:
"no condition reads a swallower's status", exit 0), so a root-blind main would
print that green against a fixture whose only script carries the shipped bug.
The rung demands BOTH the file:line and the swallower's name, because the
detector's whole claim is positional -- "conditions on the status of `tail`".

Rung 3 is the one that matters most, and it is the reason this ladder is not
just a root proof: it grades the OTHER direction of the same rule. A
swallower that is NOT last is harmless (`tail -1 | grep -q x`), because the
pipeline's status is then grep's. A detector that flagged any swallower
anywhere would pass rung 1 and fail rung 3. Before this round that
distinction lived only in a detector-level case, never in a sweep.

Also removed: an unreachable second `return 0` after the self-test's return,
which had been dead since it was written. It was inert, not harmful -- but the
self-test's tail now has to reach the ladder, and leaving a dead return above
the live one is how the next reader concludes the ladder never runs.

Measured: census 28 of 70 contracted (was 27). Ladder 5 rungs; self-test 9
detector + 4 verdict + 3 shell cases. Live gate unchanged: "OK - no condition
reads a swallower's status (73 shell script(s) read)".

Honest limits: the ladder grades position and the refusal floor, not
`last_command`'s quote-aware pipeline split, which the nine detector cases
own. The corpus moves -- this round read 73 scripts where r188 recorded 71 --
so the live-gate count is a measurement of THIS tree, not a stable constant,
and no rung asserts it. Two subagents were given this round's neighbouring
checkers; their work is separate and is not verified by anything here.

### Round 243 (2026-11-09) -- settled-read-copies: a ladder delegated to a subagent, and the report that refused to invent a target

verify-settled-read-copies.py (306 lines) was delegated to a subagent rather
than authored here. This entry records the round's DECISIONS, not a
verification of the subagent's code: at the time of writing that work was
still in progress and nothing in this file asserts its correctness. The
subagent's own measured output is the evidence, and it carries its own
census movement.

WHAT WAS DECIDED, AND ONE MISTAKE WORTH KEEPING. The first delegation of this
round named scripts/verify-env-vars.py and told the subagent that the file
already carried a self-test and a root parameter. That file DOES NOT EXIST and
never has -- confirmed independently: `git log -- scripts/verify-env-vars.py`
is empty, and no *env*.py checker exists under scripts/ at all (the env-adjacent
files are go-env.sh, msvc-env.sh and validate-env.mjs). The only "verify-env-vars"
string anywhere in the tree is the one in the delegation brief itself.

The subagent declined to act and reported the discrepancy rather than creating
a file to satisfy the brief. That refusal is the correct behaviour and is the
reason this round cost one wasted delegation instead of a fabricated checker:
an agent told that a missing file "has X already" is being handed a premise
that cannot be checked against reality, and the cheap wrong move -- write the
file with the asterisks filled in -- would have produced a plausible-looking
gate nobody asked for. The re-delegation named a file that exists and told the
subagent to confirm with a read before touching anything.

Honest limits: this entry is a PROCESS record, not a measurement. It reports
no rung count, no live-gate line and no census delta for the delegated work,
because those numbers were not available when it was written and inventing a
placeholder for them would be worse than the gap. The lesson recorded -- state
only premises the target file can confirm -- is one this round learned by
paying for it, which is why it is written down rather than left implicit.

### Round 244 (2026-11-09) -- ftl-attrs: the dynamic-id resolver graded end to end, for the first time

check-ftl-attrs.py (307 lines) was the next census target, "missing ladder". It
already took `root`; this round adds the guard and five rungs through
`main(argv, root)`.

Rung 1 kills with an extra edge over the earlier rounds: the fixture bundle
DEFINES a key the fixture page never requests and OMITS the attribute the page
does request. This repository's real bundle and real call sites agree (live:
1575 files against 5791 messages, 0 unresolvable), so a root-blind main would
print that agreement and could not produce the finding rung 1 demands.

Rung 3 is this file's reason for existing, executed end to end for the first
time. The three defects that motivated this gate were all behind
`id={flag ? 'a' : 'b'}`, where the FIRST branch was fine and the SECOND was not
-- a resolver that walks back to the nearest literal id finds the wrong message
and reports 0. The detector case for this shape already existed, but nothing
ran it through the sweep, so the path a reader actually relies on was ungraded.

Measured: census 29 of 70 contracted (was 28). Ladder 5 rungs; self-test 5
cases + 4 shell cases. Live gate unchanged: "scanned 1575 file(s) against 5791
EN message(s); 0 attr site(s) unresolvable", "OK: every resolvable attrs
request is defined on its message".

Honest limits: the ladder grades the shell, both resolver directions and the
refusal floor; it does not re-grade `blank_comments` or `parse_bundle`'s
message split, which the five detector cases own. The unresolvable count is
reported, not graded -- a site whose id comes from a JS variable is counted and
skipped by design, so "0 unresolvable" on the live tree is a measurement of
THIS tree and no rung pins it. The "0 attr site(s) unresolvable" half of the
line is therefore a number this gate prints, not a property it has earned.

### Round 245 (2026-11-09) -- two rungs that were not killing rungs, found by the subagents assigned to them

Two checkers landed in rounds 242 and 243 with rung 1 documented as "the
killing rung". Both subagents independently mutation-tested that claim instead
of trusting it, and both were right to: one was overstated, one was false in a
way the rung could not see.

  * check-pipeline-verdicts.py rung 1 (r242) graded `targets()` honouring
    root, but asserted only that the text CONTAINED "scripts/bad.sh:1". A
    main() that swept the fixture correctly and derived its REPORTED paths
    from ROOT still prints ".../v243/tmpXXXX/scripts/bad.sh:1", and the
    asserted substring is a SUFFIX of that. Measured this round: mutating
    `base` alone, leaving `targets(root)` honest, passed all five rungs.
    The rung now requires the reported path to be fixture-relative -- an exact
    line anchor -- and that mutant dies where it previously passed.

  * verify-settled-read-copies.py (r243, delegated) rung 1 was tested by
    mutation here rather than accepted on report: with `main()` patched to
    ignore root entirely, the ladder returns rc 1 and names the real tree's
    verdict ("OK -- 1575 file(s) swept") where the fixture demanded a finding.
    That kill is real and the ladder was committed on that evidence.

THE GENERAL LESSON, which is why this round exists at all: "the fixture is
distinct from the real tree" is not the same claim as "the rung fails when
root is ignored". Both rungs were written believing the first. Only the
second is what makes a ladder a contract proof, and the difference between
them is a substring-versus-anchor question that no amount of careful
documentation catches -- it takes running the mutant.

Measured: the base-only mutant goes rc 0 -> rc 1. The real checker is
unmoved: self-test "9 detector cases + 4 verdict cases + 3 shell cases" and
"PIPELINE-VERDICTS SHELL LADDER OK (5 cases ...)", live gate "OK - no
condition reads a swallower's status (73 shell script(s) read)".

Honest limits: the strengthened rung still does not catch every root-blind
shape -- a main() that ignored root for the SWEEP but not for paths crashes on
`relative_to` instead of failing cleanly, which kills the mutant for the
wrong reason. That is a kill, but a crash is not a graded refusal, and this
round records the distinction rather than claiming the rung is exhaustive.
Round 243's entry was written before its code was verified and says so; it is
left as written rather than retroactively adjusted, because a process record
that gets rewritten after the fact stops being a record.

### Round 246 (2026-11-09) -- a mutation harness, because reasoning about rungs has now failed twice

Rounds 242 and 245 both shipped rungs documented as "the killing rung" that
were not: one asserted a substring that a root-blind main could incidentally
satisfy, the other crashed instead of refusing. Both were found by someone
else running a mutant, never by re-reading the code. Twice is a pattern, so
this round replaces the habit with a tool.

scripts/prove-ladder-kills.py reads a checker, applies each root-blind
mutation whose anchor occurs exactly once, loads the mutant as a module, calls
its shell_ladder() directly, and requires a non-zero return. Three outcomes
are kept distinct because they mean different things: KILLED (returns
non-zero), SURVIVED (returns zero -- the rung does not grade what it claims),
and RAISED (the mutant crashes). The last is NOT counted as a kill: a crash is
not a graded refusal, and treating it as one would let a rung pass by
exploding rather than by grading.

First run, three ladders: check-ftl-attrs and verify-settled-read-copies kill
their applicable mutation cleanly. check-pipeline-verdicts killed two of three
but RAISED on "sweep ignores root" -- the traceback buried in round 245's own
honest-limits paragraph. The cause was real and independent of the test:
`p.relative_to(base)` assumed the scanned path is always under the anchor, so
when the two disagreed the gate died with ValueError. It now falls back to the
absolute path, and that mutant is KILLED with rc 1.

Measured: all three ladders "every applicable mutation killed". Live gate
unmoved: "OK - no condition reads a swallower's status (73 shell script(s)
read)"; self-test "9 detector cases + 4 verdict cases + 3 shell cases".

Honest limits: the harness knows five mutation shapes. A checker that resolves
its root some other way reports "NO APPLICABLE MUTATION" (exit 2) rather than a
pass, so absence of proof is never reported as proof -- but that also means
coverage is partial by construction and most of the ~40 un-contracted checkers
will hit that branch. It grades ONE property (root-blindness) and says nothing
about whether a rung pins the behaviour it names; the substring defect in
round 242 was a pinning bug that this harness caught only because it was
root-adjacent. A rung can still be weak and pass here.

### Round 247 (2026-11-09) -- the harness turned on this arc's own ladders, and one claim did not survive

The round-246 harness was run against every ladder this arc shipped. The
result is reported whole, including the parts that are not flattering.

  * KILLED cleanly: check-pipeline-verdicts, check-ftl-attrs,
    verify-settled-read-copies, verify-ui-coverage-floors. Their rung 1 does
    grade the root contract.

  * NO APPLICABLE MUTATION: check-dead-controls, check-orphan-prototype-files,
    check-register-hygiene, verify-workflow-syntax, check-merged-lines,
    check-fixture-ftl-keys, verify-shell-registration -- seven of the nine.
    These checkers resolve their root in shapes the harness does not model
    (a parameter named `register_path`, a `Path(root or ROOT)` inline, a
    function-local base). Their ladders remain UNPROVEN by this method. The
    earlier rounds documented these as killing rungs on the reasoning that a
    root-blind main would grade the real tree differently -- reasoning that was
    wrong twice already. It may still be right for these seven, but "may still
    be right" is not what the earlier entries said, and this round does not
    upgrade it.

  * SURVIVED: verify-selftest-sweep.

The sweep deserves its own paragraph because the first attempt to explain it
away was wrong. The single-anchor mutant survived because `main()` resolves
root TWICE -- `checkers(root)` builds the roster and `base` sets each
subprocess's cwd -- so mutating either alone leaves the sweep correct. That
looks like a harness blind spot, and the obvious repair is a paired mutation.
Measured: the paired mutant returns rc 1, which looks like a kill. It is not.
The real roster currently contains a failing checker (verify-lane.sh exits 2),
so a root-blind sweep is red because THE REPOSITORY IS RED, not because rung 1
graded the fixture. The rung would accept that mutant for the wrong reason --
a kill by accident is not a proof, and a mutation that only dies while some
unrelated checker is broken is worse than a mutation that never dies, because
it will silently stop proving anything the day that checker is fixed.

That correction is written into the ladder's own docstring rather than only
into this register, so the next reader sees it where the claim was made.

Measured: self-tests unchanged and green (sweep "5 cases + 4 shell cases"),
live sweep gate unchanged. The seven unproven ladders are unchanged CODE and
downgraded CLAIMS.

Honest limits: this round produced no new contract coverage -- the census stays
at 30 of 70 -- and its product is a correction, not a feature. The harness
models five mutation shapes and will mislabel a checker whose root has two
uses; that is exactly what happened here, and the fix was to report the
ambiguity rather than to widen the table until the desired answer appeared.
Seven ladders now carry "unproven" where they previously implied "proven".
That is a worse-looking file and a truer one.

### Round 248 (2026-11-09) -- status-fallbacks laddered, and the harness taught to see seven more shapes

verify-status-fallbacks.py (308 lines) was the census head. Five rungs through
main(argv, root), plus the guard. The fixture is unfindable in this repository
by construction: its status family is synthetic (fixture-status-*), while the
REAL state vocabulary (pending, failed, ...) is deliberately closed and
borrowed, because a fallback that does not name a real state is not this
gate's defect. So rung 1 demands a name a root-blind main could never print.

Rung 3 is the one worth having: both honest conventions -- an `unknown`
fallback and a neutral tone -- now run through main() end to end. Before this
round they were graded only by findings_in(), so a gate that flagged EVERY
default would have passed every case in the file.

THE HARNESS WAS THE LIMIT, NOT THE LADDERS. Round 247 reported seven of this
arc's ladders as UNPROVEN for want of a modelled mutation shape. That was a
shortfall in scripts/prove-ladder-kills.py, not evidence about the checkers:
the table knew five shapes and each of these files resolves its root its own
way. Widened with four exact-shape anchors measured from the files themselves:

  * "source scan ignores root" (ui = UI if root is None else ...) -- new
  * "helper returns constant" (return REPO if root is None else ...) -- proves
    check-fixture-ftl-keys
  * "abspath root ignored" (repo = os.path.abspath(root) if ... else \\) --
    proves verify-shell-registration
  * "inline base ignores root" -- the round-246 shape, unchanged

PROVEN now: check-pipeline-verdicts, check-ftl-attrs,
verify-settled-read-copies, verify-ui-coverage-floors (2 mutations),
verify-status-fallbacks, check-fixture-ftl-keys, verify-shell-registration.
That is seven ladders with a measured kill, up from four.

Two harness defects were caught by running it, and both are recorded because
each would have produced a confident wrong answer: (a) a cross-line anchor
built a mutant that could not import, which the harness reported as SURVIVED --
it now distinguishes import failure from a surviving rung; (b) an anchor that
spans a backslash continuation was rewritten to keep the continuation intact,
because replacing the pair produced invalid Python. Also fixed here: a ladder
run pointed TMPDIR at a directory a previous run had deleted, and every fixture
then failed with FileNotFoundError -- fixture_root() now creates it, so a
missing scratch directory cannot masquerade as a broken checker.

Measured: census 31 of 70 (was 30). status-fallbacks self-test "3 defects
detected, 3 honest shapes accepted, 3 _read cases, 3 shell cases" plus
"STATUS-FALLBACKS SHELL LADDER OK (5 cases ...)"; live gate "OK (no default
names a concrete status)".

Honest limits: five ladders REMAIN UNPROVEN (check-dead-controls,
check-orphan-prototype-files, check-register-hygiene, verify-workflow-syntax,
check-merged-lines) because each resolves its root in a shape still not
modelled; their kills stay asserted rather than measured, and the register
says so instead of counting them as proven. verify-selftest-sweep survives a
single-anchor mutation for the reason recorded in round 247 (root resolved
twice, and its paired mutation greens by accident while an unrelated checker is
red). Widening the table is not free of risk: every anchor I add is a claim
that a mutation of that shape is faithful, and I have no way to prove that from
inside the harness -- only by reading the file the anchor came from, which is
what was done here and is still a human judgement.

### Round 249 (2026-11-09) -- the last five unproven ladders were a gap in the tool, not the checkers

Round 247 reported five ladders as UNPROVEN and round 248 proved three more by
widening the mutation table. This round finished the set. Five anchors were
added, each read from the file it targets and each verified to occur exactly
once:

  * "scan-root ignores root" -- check-dead-controls composes its scan root
    inline through os.path.join(os.path.abspath(root), "ui", ...)
  * "workflow dir ignores root" -- verify-workflow-syntax resolves a
    SUBDIRECTORY (root/.github/workflows) rather than the root itself
  * "root_path ignores root" -- check-merged-lines names it root_path and
    composes per-directory bases from it
  * "register path ignores root" -- check-register-hygiene never names its
    root "root" at all: since r233 it is `register_path`, and the anchor is
    the two-line None-default that replaces it
  * "subprocess cwd ignores root" -- check-orphan-prototype-files passes root
    as the cwd of a `git ls-files` subprocess

ALL FIVE KILL. The census did not move this round -- no checker was added --
but the number of ladders with a MEASURED kill went from seven to twelve of
thirteen.

The finding worth recording is what the five had in common. Each was reported
"NO APPLICABLE MUTATION", and in every case the natural reading -- that these
checkers are hard to test -- was false. They are ordinary checkers that
happen to resolve their root in their own idiom: a subdirectory, a differently
named parameter, a subprocess cwd. The tool knew five spellings of one
concept and called everything else unprovable. Rounds 247 and 248 each
downgraded a checker's claim on the strength of that silence; the correct
response was to read the source, not to doubt the checker.

The last holdout is verify-selftest-sweep, whose single-anchor mutant survives
for the reason recorded in round 247 (root resolved twice; its paired mutation
greens by accident while an unrelated checker is red). That one is a genuine
limit of one-anchor mutation and is left as an honest exception rather than
made green by an anchor that would misrepresent it.

Measured: twelve ladders "every applicable mutation killed", including
check-orphan-prototype-files and verify-ui-coverage-floors at two mutations
each. No checker behaviour changed this round -- only the evidence for claims
already in the register.

Honest limits: adding an anchor still asserts that the mutation is FAITHFUL,
and the harness cannot verify that from inside; the check was to read each
expression in its file, which remains a human judgement and can be wrong. The
table is now thirteen anchors long and will keep needing additions for new
idioms -- "NO APPLICABLE MUTATION" should be read as a prompt to look at the
file, never as evidence about the checker. Nothing here proves a rung grades
the RIGHT property, only that it notices when root is ignored.

### Round 250 (2026-11-09) -- two contracts landed; the census now grades itself

verify-runner-commands.py (324 -> 459 lines) gained a four-rung ladder, and
scripts/census-checker-contracts.py -- the gate that grades every OTHER
checker -- gained the contract it was demanding of them. Census 31 -> 33.

RUNNER-COMMANDS. Rung 1 is the kill, and it is the CENSUS arm rather than the
obvious dangling arm. Measured why: this tree has zero dangling references, so
a root-blind main reads it clean and exits 0 -- a rung asserting "a dangling
fixture exits 1" would fire against a mutant that never looked at the fixture
at all. Rung 1 asserts the exact counts instead ("1 script reference(s) across
1 runner file(s)"), which the real tree, at 508 across 8, cannot print. Rung 2
grades the fail arm, rung 3 the refusal floor, rung 4 argv dispatch and ladder
re-entry. Mutation: "every applicable mutation killed (2)".

CENSUS. This file was the last un-contracted one for a structural reason: it
graded its own repository. census() walked the real scripts/ and head_register()
shelled out with cwd=ROOT, so a fixture ladder had nowhere to point. Both now
take a root.

A REAL DEFECT WAS FOUND WHILE BUILDING IT, and it is the round's most useful
result. Rung 2 asserts that --next-round reads the FIXTURE register (round 7
-> 8) and it failed with "HEAD is ahead (249) of working tree (7)": a fixture
under .agents/ was being merged with THIS repository's round 249. The cause is
that `git show` run inside a path that is not itself a repository does not
fail -- git walks up the directory tree and answers from the enclosing
checkout. head_register() now passes an explicit --git-dir/--work-tree
scoped to the root it was given, so a fixture with no git of its own answers
None, which is the honest answer for it. This was not a test artifact: any
caller that pointed this function at a subdirectory would have graded the
real history while believing it graded the fixture.

Measured: census self-test "SELF-TEST OK (14 cases...)" plus
"CENSUS-CHECKER-CONTRACTS SHELL LADDER OK (4 cases...)"; runner-commands
"SELF-TEST OK (9 cases + 4 shell cases)" plus "4 cases through argv and root";
live runner gate unmoved at "OK - 508 script reference(s) across 8 runner
file(s)"; live census "33 of 70"; --next-round "250". Both new ladders report
"every applicable mutation killed (2)".

Honest limits: the subagent reports ops_bash was unusable throughout its run
and that it used child_process instead -- the same failure I hit, and its
outputs were re-run and reproduced here rather than accepted on report. Its
"1 of 2" rung-1 rationale names a contamination risk (a real scripts/ok.py in
this checkout) that I could not independently reproduce, so that claim is
carried as the subagent's and not as a measurement of mine. The census count
moved 31 -> 33 with two checkers contracted; that arithmetic is consistent but
the two changes landed in one working tree and were not measured one at a
time. Un-contracted remainder is 37, so this arc has roughly thirty rounds of
work left at one checker per round.

### Round 251 (2026-11-09) -- the mutation harness was grading itself through a wrong __file__

Every checker in this arc resolves its default root as
`Path(__file__).resolve().parents[1]`. scripts/prove-ladder-kills.py wrote its
mutant to .agents/mutants/<stem>__mutant.py -- ONE LEVEL DEEPER than scripts/
-- so inside the mutant that expression resolved to .agents/ instead of the
repository. Measured: patching check-dead-controls produced

  ValueError: 'C:\\dev\\kasirmu\\.agents\\scripts\\verify-lane.sh' is not in
  the subpath of '...\\tmpdhwhi6o3\\fx_0qkys0tq'

a crash from the harness's own file placement, not from the mutation. The
harness could therefore report NO APPLICABLE MUTATION, SURVIVED, or RAISED for
reasons that had nothing to do with the checker under test -- and some earlier
rounds reasoned from exactly those outputs.

Two repairs, both in the harness:
  * the mutant keeps its checker's BASENAME and lives in a scratch subdirectory
    of the same depth, so __file__ resolves as the real checker's does;
  * the scratch tree is a TemporaryDirectory removed on exit instead of a fixed
    .agents/mutants/ that every run left behind. The harness was littering the
    tree it exists to inspect.

Measured after the fix: check-pipeline-verdicts, check-ftl-attrs,
verify-status-fallbacks, census-checker-contracts and check-dead-controls all
still report "every applicable mutation killed", and check-dead-controls now
fails rung 1 with a VERDICT ("rc=2 ... not trusting the tree scan") rather than
raising ValueError. No leftovers in .agents/.

Honest limits: this changes no checker and no verdict -- it repairs the
instrument, which is the third instrument defect in three rounds after the
suffix-match rung (242) and the cross-line anchor (248). The pattern is worth
naming: each time I widened what the harness covered I introduced a way for it
to be WRONG ABOUT ITSELF rather than merely incomplete, and the repairs were
found by reading a crash rather than by any test I wrote. There is no rung in
this repository that grades the harness, so it can regress silently; a proof
that a known-bad checker is KILLED and a known-good one is NOT is the closest
thing to a control, and that is a manual step today.

### Round 252 (2026-11-09) -- website assets laddered; the harness kill was real but shallow

scripts/verify-website-assets.py (333 lines) gained the contract: census 33 ->
34 of 70. Five rungs through main(argv, root); the live gate is byte-for-byte
unchanged ("=== Website Asset Check === (8 file(s), budget 102,400 B)" ... "OK:
no oversized, raster-in-svg, or orphaned assets", rc 0).

RUNG 1 ASSERTS A WHOLE SENTENCE, NOT A COUNT. The fixture prints
"=== Website Asset Check === (1 file(s), budget 102,400 B)" while this tree
prints "(8 file(s)". The budget half is identical in both, so a substring
assertion on "budget 102,400 B" would pass against a root-blind main -- the
same trap as round 242. The rung requires the complete census line.

The subagent reporting on this found something worth keeping:
scripts/prove-ladder-kills.py's "root_path ignores root" mutation points
root_path at the scratch directory, so the mutant dies at the rc 2
ASSET-DIRECTORY REFUSAL before the census is ever compared. The kill is real,
but it exercises the refusal floor rather than the census arm. Reproduced here
with a hand-built mutant that pins src_dir to ROOT while assets follow root:
the ladder returns rc 1 naming ORPHAN "logo.svg ... no literal import anywhere
under website/src", i.e. the census arm kills on its own. Both halves hold;
only the first was ever proven automatically.

Also measured while doing that: the file's colour escapes are malformed
("\x1b[0;31mVIOLATION\x1b[0m" -- no trailing "m" on the reset). That is a
pre-existing cosmetic wart, left alone here and recorded rather than silently
fixed inside a contract commit.

main() carried no --self-test flag at all: only the __main__ block inspected
sys.argv. Adding the flag and dispatching through parse_args made rung 5
possible and brought the file in line with check-ftl-attrs and its siblings.

Measured: self-test "19 cases, incl. 6 shell cases" plus "WEBSITE-ASSETS SHELL
LADDER OK (5 cases through argv and root, no repository file touched)"; census
"34 of 70"; verify-selftests-wired unchanged at 105 of 107.

Honest limits: the automatic harness proof for this checker covers the refusal
arm only; the census-arm kill is a hand-built mutant I ran once, not a shape
the harness models, so it will not regress-detect. A rung that dies at the
refusal floor is weaker evidence than the harness's "KILLED" suggests, and that
is true of every checker whose root is consumed before its first comparison --
I have not measured how many of the 34 are in that position.

### Round 253 (2026-11-09) -- measured: 13 of 18 kills land at the refusal floor, not at a verdict

Round 252 recorded a suspicion and left it unmeasured: "a rung that dies at the
refusal floor is weaker evidence than KILLED suggests -- I have not measured how
many checkers are in that position." This round measured it.

METHOD. Each contracted checker's first applicable root-blind mutation was run
and the resulting rung-1 failure line captured. The classification is what that
line says the mutant died of:
  * FLOOR -- rc 2 and a scope refusal ("REFUSED - ... not found", "scan dir
    not found", "no production UI file under ..."). The mutant never graded
    anything; it failed to open the fixture.
  * VERDICT -- the checker ran, graded a corpus, and reached the WRONG
    conclusion (rc 0 clean over the real tree, or a finding attributed to the
    fixture).

MEASURED, 18 checkers in a position to be classified:
  * 13 die at the FLOOR: census-checker-contracts, check-dead-controls,
    check-fixture-ftl-keys, check-ftl-attrs, check-merged-lines,
    check-register-hygiene, check-pipeline-verdicts, verify-bundle-parity,
    verify-feature-registry, verify-shell-registration,
    verify-status-fallbacks, verify-ui-coverage-floors, verify-website-assets.
  * 4 die at a VERDICT: verify-runner-commands, verify-settled-read-copies,
    verify-shell-syntax, verify-ftl-orphans.
  * 1 (check-orphan-prototype-files) kills at RUNG 2, not rung 1 -- its rung 1
    survives the mutation entirely.

WHAT THIS MEANS, stated plainly. "every applicable mutation killed" is true of
all of them and is a much weaker statement than it reads. For 13 checkers the
mutant is caught because a root-blind main points at the scratch directory
where the expected subdirectory does not exist -- so the rung proves the
fixture is REFUSED, not that the checker's finding logic ran against it. A
main that ignored root for the FINDING but honoured it for the SCOPE would
still die at the floor and would still be called killed.

Rung 1 in these files is therefore a scope-honoured check, not a logic check,
and the earlier rounds that described such rungs as "the killing rung" were
describing a weaker property than the phrase implies. The four VERDICT cases
are the ones whose rung 1 actually exercises a comparison.

Honest limits: this is a one-mutation, one-rung measurement over 18 checkers,
and the FLOOR/VERDICT split is my reading of a failure string, not a machine
fact -- a refusal that quotes a computed value would classify as FLOOR under
this rule even when a comparison produced it. Ten of the 34 contracted
checkers are absent from the table: some raise on import (AttributeError,
ModuleNotFoundError) under the harness mutant, and some have no applicable
mutation at all. Nothing here was fixed this round: the point was to find out
whether the concern was real, and it is, for most of the arc. A rung that dies
at the floor should eventually be rewritten to assert a verdict, which is a
future round's work per checker, not a single repair.

### Round 254 (2026-11-09) -- one of the thirteen "floor" kills was misclassified, and the rule was the problem

Round 253 classified 13 of 18 ladder kills as dying at the REFUSAL FLOOR, by
reading the rung-1 failure string. That rule was too coarse and this round
proved it wrong on at least one file.

THE TEST. For verify-status-fallbacks the question a floor-kill cannot answer
is: would a main() that honours root for the SCOPE but ignores it for the
FINDING survive? A mutant was built to do exactly that -- _sources(root) still
reads the fixture, so the refusal floor is never reached, but the per-file
finding is taken from this checkout's ui/ instead of the fixture's file.
Measured: the ladder returns rc 1 with
  "x rung 1: a dishonest fallback must exit 1 naming file:line and the value
   (rc=0 said='status-fallbacks: OK (no default names a concrete status)')"
i.e. rung 1 DOES exercise the detector, and this file was never a floor kill.
The earlier classification was wrong because the refusal message also quotes
the fixture path, and the classifier looked for a refusal rather than for
whether a comparison produced the number.

TWO OF MY OWN MUTANTS WERE INERT BEFORE THIS ONE, and both were caught by
running them rather than by reading them: the first added an unused flag
(rc 0, proving nothing); the second rewrote the grading line to
`findings_in(_m) if True else []`, which evaluates the truthy branch and
changes nothing -- it also returned rc 0 and would have been read as "the
ladder does not catch finding-blindness". That is the second time in this arc
that a mutation which changed nothing nearly became a conclusion. The
harness rule it violates is already in the file: an anchor must occur exactly
once AND the mutant must actually differ in behaviour, which cannot be
checked by inspection alone.

The other three re-checked this round ARE genuine floor kills: check-ftl-attrs
("refused: expected .../shared-ui/..."), verify-ui-coverage-floors ("cannot
read the floors manifest") and check-pipeline-verdicts ("read no .sh file
under ...") all fail at rc 2 without grading a corpus.

So round 253's headline number stands for those files but not for all 13: the
correct statement is that AT LEAST 12 of 18 are floor kills, and
verify-status-fallbacks is a verdict kill. The classification needs re-doing
per file with a scope-honest/finding-blind mutant, roughly one mutation per
checker; that was not attempted for the remaining nine.

Honest limits: this round corrected a measurement rather than shipping a
change. The census stays at 34 of 70 and no checker was altered. The lesson
repeats the arc's most expensive one -- a classifier that reads a failure
MESSAGE is classifying a string, not a mechanism, and only a mutant that
isolates the mechanism settles it. I have now mis-measured this property once
in each direction, which is reason to distrust the remaining twelve until each
is probed the same way.

### Round 255 (2026-11-09) -- the split is structural, and only five checkers can even have it

Round 254 corrected one floor classification and said the remaining twelve
should be probed the same way. This round found a cheaper and stronger answer
than twelve probes: count how many places each checker resolves root.

A "scope-honest, analysis-blind" mutant is only CONSTRUCTIBLE when a checker
resolves root more than once -- one site feeding the scope and another feeding
the analysis. Measured across the 18 classified checkers:

  13 resolve root in ONE place (<=1 "root is None else" branch):
    check-fixture-ftl-keys, check-ftl-attrs, check-merged-lines,
    check-register-hygiene, verify-bundle-parity, verify-feature-registry,
    verify-shell-registration, verify-ui-coverage-floors,
    verify-website-assets, verify-runner-commands, verify-settled-read-copies,
    verify-shell-syntax, verify-ftl-orphans.
  For these the scope and the analysis move together by construction. There is
  no mutant that honours root for one and ignores it for the other, so the
  weakness round 253 described CANNOT exist in them. Their rung 1 is as strong
  as a single-root design allows.

  5 resolve it in two or more places:
    census-checker-contracts (6), check-dead-controls (3),
    verify-status-fallbacks (4), check-pipeline-verdicts (2),
    check-orphan-prototype-files (2).
  These are the only files where the round-253 hazard is real -- and exactly one
  of them, verify-status-fallbacks, is the file round 254 proved actually has a
  verdict-level rung 1.

Verified the mechanism on check-merged-lines by reading main(): a single
root_path feeds both the os.walk scan (lines 340-353) and the relative_path
used in every finding. A wrong root means no files are reached, hence the floor
kill, hence no possible split.

So round 253's "13 of 18 are floor kills, and a split could slip past" overstated
the exposure. The accurate statement: 13 checkers cannot have the split
structurally; of the 5 that can, one is proven to catch it and the other 4 are
unprobed.

Honest limits: one-root-per-checker is read from a text pattern, not from
proving that no other path reaches the analysis; a checker could re-derive the
real tree inside a helper without matching "root is None else", and
check-register-hygiene reports 0 such branches while still taking a root, so
the pattern is not even exhaustive. The 4 unprobed multi-root checkers remain a
genuine open question, not a closed one. Two probe mutants attempted this round
were inert (one added an unused local, one re-bound a value without changing
which tree is read) and both returned rc 0 -- the third time in this arc that a
mutation which changed nothing almost read as a finding, and the reason the
structural argument was used instead of more mutants.

### Round 256 (2026-11-09) -- the shape the mutation table could not see

scripts/census-orphan-modules.py gained the contract (census 34 -> 35 of 70)
and, on the way, exposed a hole in the harness rather than in itself.

Its root resolution is `repo = REPO if root is None else os.path.abspath(root)`.
No row of the mutation table modelled that shape, so
  python scripts/prove-ladder-kills.py scripts/census-orphan-modules.py
printed "NO APPLICABLE MUTATION" and the ladder was proven by hand instead.
A hand proof is a real result, but it does not regress-detect: nothing would
notice if the rung stopped killing tomorrow.

The subagent declined to add the shape itself, on the correct ground that
widening the table until the answer appears is what that file explicitly
refuses. That judgement was right and this round made the same change
deliberately, as its own act, with the shape added because a real checker
genuinely uses it -- not to make one run go green.

Measured after adding "repo abspath ignores root":
  census-orphan-modules.py: every applicable mutation killed (1)   [was NO APPLICABLE]
A sweep of seven other contracted checkers shows no verdict changed: all still
report "every applicable mutation killed" with no SURVIVED row, so the new
anchor is not matching inside files where it would weaken the table.

The ladder itself is verdict-level, confirmed by the subagent with a mutant that
keeps the scope honest (repo still resolved from root, so no refusal) and flips
the finding to the real tree: rung 1 exits 1 because the counts came from the
fixture (6 modules, ORPHAN=1, LIVE=5) while the FINDING was this checkout's.
That is the anti-refusal-floor property round 253 worried about, tested and
holding here.

Live verdict unchanged: "census-orphan-modules: 419 component module(s) under
ui/src", ORPHAN=1, LIVE=418, rc 0. Self-test "12 ok lines" plus
"CENSUS-ORPHAN-MODULES SHELL LADDER OK (4 cases ...)".

Honest limits: one new anchor covers one shape; the table still holds 15 exact
strings, so the next checker with an unmodelled resolution will hit the same
NO APPLICABLE wall and the same temptation. The subagent also reported that
scripts/sabotage-selftests.py --self-test fails on this tree for reasons
unrelated to this change (four self-tested scripts missing from its census, and
a "RUNNERS = (" block it expects in verify-selftests-wired.py). I did not
reproduce or investigate that; it is recorded as reported, not verified, and
may belong to another session's in-flight work.

### Round 257 (2026-11-09) -- I broke the sabotage probe myself, and told myself it was pre-existing

Round 256 recorded, as "reported, not verified", a subagent claim that
scripts/sabotage-selftests.py --self-test was red for reasons unrelated to its
work. This round verified it. The claim was half right and half wrong in the
way that matters most: the RecursionError it described IS environmental (a
scratch tree under .agents/ mirrors into itself), but its attribution of the
remaining failures to "a PRE-EXISTING condition" was wrong -- the largest
cluster was caused by me.

WHAT I BROKE. 84b1f8da7 replaced the literal block
  RUNNERS = ( "scripts/check.sh", ... )
with
  RUNNERS = tuple(ROOT / spec for spec in _RUNNER_SPECS)
scripts/sabotage-selftests.py:711 looked for the literal "RUNNERS = (" text and
refused when absent. So my refactor made that parser report the block MISSING,
which cascaded into eight "is no longer in verify-selftests-wired's RUNNERS"
clauses. The runner list was intact the whole time and
verify-selftests-wired.py stayed green at 105 of 107; only the probe went blind.

THE FIX, and a second defect found while writing it. The parser now accepts
either shape ("RUNNERS = (" or "_RUNNER_SPECS = ("). Building the fixture for
that exposed an INDEPENDENT hole: it matched only double-quoted tokens, so a
block written with single quotes parsed to zero entries and refused nothing --
entries=0, refused=0, measured. That is precisely the round-82 failure mode
(entries lost silently, so the two sides disagree without anyone noticing)
arriving through quoting instead of through a splat. Both quote styles now parse.

Measured after the fix: live file parses 8 entries, 0 refused; the legacy
RUNNERS shape parses 2 entries, 0 refused (was 0/0 before the quote fix, i.e.
silently empty); a file with no block still refuses and names both shapes.
All eight RUNNERS clauses are gone from the self-test output.

STILL RED, and genuinely not mine: "census misses self-tested script(s):
scripts/dedupe-ftl.py, retire-legacy-commands.py,
strip-topology-token-fallbacks.py, tier-badge-text-path.py", plus a fixed
expectation of 38 partner entries where the live count is not 38. Those four
scripts DO declare their self-tests (measured: each --self-test exits 0) and
three of them are referenced by check.sh or a hook, so the failure is the
probe's own stale fixture against a repo that has moved on. Left alone.

Honest limits: this is the second time this arc that a green edge (the wired
checker) held while a probe pointed at the same file went red -- the probe was
right that SOMETHING changed and wrong about what. I believed the subagent's
"pre-existing" framing because it arrived with my own scepticism still
attached, and the actual cause was a commit of mine from an earlier round. The
remaining 4 clauses are asserted to be pre-existing on the evidence of commit
order plus the scripts' own passing self-tests, not by running the probe at an
older commit.

### Round 258 (2026-11-09) -- a test block was deleted, and the tests still said OK

scripts/verify-deployment.py gained the contract (census 35 -> 36 of 70) with a
6-rung ladder over loopback HTTP fixtures. Along the way it LOST six
assertions, and the self-test stayed green through the loss.

WHAT HAPPENED. HEAD's self_test() graded "8 pure + 5 loopback probe() cases + 4
main() shell cases". The reworked file grades "8 pure + 6 fixture-deployment
shell cases". The shell cases are real and the ladder is stronger on verdict
composition -- but the five probe() cases asserted things nothing else covers,
and all six of their assertions were absent from the file when I checked:
  "a 200 answers with its Location header"
  "a POST body travels as JSON with its Content-Type"
  "a 404 arrives through the HTTPError branch"
  "a trailing-slash base is rstripped, not doubled"
  "a redirect is the answer, never a follow"
  "an unreachable port reports transport, with the reason"
HEAD's own comment says why they existed: "they grade classify() on constants,
so the sweep blanked the prober invisibly" -- a dropped body or header, the
HTTPError branch read as transport (every expected-4xx route would misreport),
a lost Location header (the redirect IS the answer), and a transport error that
raises instead of returning (None, detail).

RESTORED from HEAD, adapted to the current file. Keyword counts after:
  Location 6 -> 7, HTTPError 3 -> 3, transport 8 -> 7.
Self-test now reports "SELF-TEST OK (14 cases: 8 pure + 6 over a loopback HTTP
server)" and then the ladder line, rc 0. The live deployment verdict is
unchanged and the census reads 36 of 70.

THE GENERAL LESSON, which is the one worth carrying: a self-test line reading
SELF-TEST OK does not report on CASES THAT ARE NO LONGER THERE. The count moved
from "8 + 5 + 4" to "8 + 6" and printed success, because the assertion it
gained was satisfied and the seven it dropped were never asked about. Nothing
in this repository compares a self-test's inventory against its previous one,
so deleting a case is invisible as long as the suite still passes -- and the
agent that deleted these reported the deletion as done, in passing, as if it
were an improvement.

Honest limits: prove-ladder-kills.py still reports NO APPLICABLE MUTATION for
this file -- its root comes from TMP_ENV via fixture_root(), not from an
argparse -root/--root, so no mutation shape matches. The ladder itself was
verified by a finding-blind mutant the subagent built (fixture scope honoured,
finding read from the live origin -> rung 1 fails with rc 0 "deployment
COMPLETE" on a fixture containing a 404), and that is a hand proof which does
not regress-detect. The restored probe cases are graded only by the pure
self-test, not by the ladder, so nothing in the mutation table covers them
either.

### Round 259 (2026-11-09) -- a guard against dropped cases was attempted and does not work

Round 258 found that six assertions were deleted while the self-test still
printed SELF-TEST OK, and said nothing in the repository compares a self-test
inventory against its previous one. This round tried to build that comparison.
It does not work, and the reason is worth recording so the next attempt is not
the same attempt.

THREE SIGNALS TRIED, each against verify-deployment.py where the regression is
known (a loss the current file no longer exhibits, so the metric was evaluated
across the regression commit itself):

  1. PRINTED CASE COUNT. Parsed the "N cases" the self-test prints. Ambiguous:
     verify-runner-commands prints "9 cases + 4 shell cases" and its ladder
     prints "4 cases", so a first-match regex reads 9 for one file and 4 for
     another that means the same thing; census-orphan-modules states no self-
     test count at all and its "4 cases" is the LADDER. Compared across
     817d4841d~1 and 817d4841d, the count is 6 named assertions in BOTH -- no
     signal.
  2. OK-LINE COUNT. Counted lines matching ^\s*ok. verify-deployment, verify-
     runner-commands and verify-status-fallbacks emit ZERO such lines while
     census-orphan-modules emits 12. Format-dependent, useless.
  3. NAMED-ASSERTION INVENTORY (the promising one). Extracted the string
     literal each want*/check*/expect* call is labelled with, 24 files carry
     this shape, and sabotage-selftests alone yields 123 labels -- a real
     inventory. Then measured across the actual regression:
        817d4841d~1  named assertions: 6   want2 calls: 7
        817d4841d    named assertions: 6   want2 calls: 7
     IDENTICAL. The six restored assertions share their labels with the six
     that never went away, so a name-based inventory cannot see the loss.

What the regression DID change is raw token counts (Location 6 -> 7,
"no listener" 1 -> 0), and token counts are exactly the brittle baseline that
would fire on every reworded comment. Rejected rather than shipped.

CONCLUSION: the property round 258 identified is real and there is no cheap
static proxy for it. The six lost assertions were silent because they were
BEHAVIOURAL -- they exercised probe() against a loopback server and asserted,
per HEAD's own comment, "a dropped body/header, the HTTPError branch read as
transport, a lost Location header, and a transport error that crashes instead
of returning". Nothing that reads the FILE can know a behavioural case is
unexercised; only running it can. A durable guard would have to execute each
self-test and compare a per-case PASS/FAIL ledger against a baseline, which is
a real instrument, not a parse.

Honest limits: this round shipped NO code and the census stays at 36 of 70. It
is a negative result, deliberately reported as one rather than dressed up as
progress. The three rejected signals are recorded so the next agent does not
spend a round discovering that a name-based inventory is blind to a renamed
but equivalent set. One check performed here did clear a real doubt: the
BIND/close/assert block for the transport branch survives at lines 236-241, so
my round-258 restoration did not silently drop the "unreachable port" case --
that token count fell only because a comment line went with it.

### Round 260 (2026-11-09) -- a rung that could not do the job said so, and the ladder still kills

scripts/classify-finding-reachability.py gained the contract (census 36 -> 37).
The interesting part is a refusal to meet the letter of the brief.

THE INSTRUCTION WAS "rung 1 must kill a finding-blind mutant", where such a
mutant honours root for the SCOPE and ignores it for the ANALYSIS. A mutant was
built exactly so -- the fixture walk and read_findings stay on the fixture while
the corpus handed to report() comes from graded_ui_src(None), i.e. this
checkout. Measured: the ladder returns rc 1 and the failure is
  "x rung 2: a fixture whose export its own shell registers must read
   REACHABLE, exit 0"
Rung 1 SURVIVES it, and the reason is structural rather than an oversight: rung
1's fixture is a LONE module that nothing names, so DEAD is the correct verdict
whether the analysis reads the fixture or this checkout -- both corpora agree,
and no assertion on rung 1 can distinguish them. Making rung 1 "kill" it would
have meant weakening the fixture until a wrong answer looked wrong.

So rung 2 carries the kill, deliberately: the same module PLUS one consumer
that registers it, where reading the wrong corpus inverts REACHABLE into DEAD
and the rung fires. The file documents this in its docstring rather than
leaving the ordering unexplained.

VERIFIED HERE, not accepted on report: the mutant returns rc 1 with the rung 2
line and NO rung 1 failure -- rung 1 passes silently, exactly as claimed. The
unmutated ladder returns rc 0. Live verdict unchanged:
"classify-finding-reachability: 0 finding(s) from verify-scoped-reads", rc 0.
Self-test case count 11 before and 11 after: no existing case was deleted,
which was the round-258 failure mode and was therefore measured explicitly.

ONE BEHAVIOUR CHANGE OUTSIDE THE LADDER, called out by the subagent and
confirmed here: main() previously classified a root with no ui/src file by file
and printed an all-UNRESOLVED report with rc 0. It now refuses with
"FAIL: ui/src not found under <root>; nothing to classify" and rc 2, measured.
That is the right direction -- a missing tree is not a clean bill of health --
but it is a change any caller passing a partial root would notice.

Honest limits: prove-ladder-kills.py reports NO APPLICABLE MUTATION (this file
resolves "REPO = dirname(dirname(abspath(__file__)))" and "base = REPO if root
is None else os.path.abspath(root)", a shape the table still does not model), so
the kill above is a hand proof that will not regress-detect. The subagent also
reported that --self-test run from BELOW the repo root fails because REPO
resolves relative to __file__; that is pre-existing and I did not reproduce it.

### Round 261 (2026-11-09) -- the harness covered a third of what it claimed, and a new row lied

Swept prove-ladder-kills.py over all 70 checkers instead of one at a time. The
result had been known only piecemeal: 21 provable, 76 NO APPLICABLE MUTATION. A
harness that can prove a third of the ladders it is pointed at cannot support the
claim "every ladder is mutation-proof" that this arc has been repeating.

WHY THE ROWS MISS. Read three of the shapes the table had no row for, each in a
file that already carries main(root=...) and was therefore reachable in
principle:
  check-api-drift-table   base = Path(root).resolve() if root is not None else ROOT
  check-chokepoints       base = repo_root() if root is None else os.path.abspath(root)
  check-debt-ledger       root = Path(root).resolve()   (a bare re-binding)
Each anchor was counted in its own file and occurs exactly once. All three rows
added and each produces a kill: rc 1, "every applicable mutation killed (1)".
Sweep after: 27 provable (up 6), 69 NO APPLICABLE, 10 other.

THE NEW ROW LIED BEFORE IT WAS FIXED, and this is the part worth keeping. The
"rebound root ignores root" row was first written anchored on
    "    root = Path(root).resolve()"
which also matches the FIRST HALF of
    root = Path(root).resolve() if root is not None else ...
a different shape whose else-clause sits on the next line. Splicing the
replacement in front of that clause produced mutants that did not parse:
  verify-core-size        SURVIVED  mutant failed to import: unexpected indent (line 304)
  check-replay-fork       SURVIVED  no shell_ladder() on the mutated module
  verify-flaky-quarantine SURVIVED  no shell_ladder() on the mutated module
All three were reported as findings about the CHECKER. Two of those files do not
contain a ladder at all, so the "finding" was that the harness had mangled a
line. Anchoring on the complete line with its newline fixed it: check-debt-ledger
still kills, the other two correctly return NO APPLICABLE MUTATION.

This is the third distinct way this harness has produced a false result in this
arc -- r249 recorded an import failure counted as SURVIVED, r256 a mis-shaped
root, and now a substring anchor. The common cause is that a mutant which fails
to execute is indistinguishable in the output from a mutant the ladder could not
kill, and both are phrased as facts about the checker.

Honest limits: the remaining 10 files that match a row but do not kill are NOT
investigated here -- check-hardcoded-copy, check-rbac-citations,
check-rust-doc-paths, verify-doc-uniqueness, verify-flaky-quarantine,
verify-invoke-parity, verify-plugin-guide-parity, verify-root-policy,
verify-unsafe-safety, and prove-ladder-kills.py itself, which matches its own
anchor and is the harness rather than a checker. Some of that 10 are probably
more substring hits of the kind just fixed; at least two are checkers whose
ladder genuinely cannot reach the mutation. Distinguishing the two needs the
same per-file read this round did for three rows, and was not done. The census
stays at 37 of 70: this round hardened the proof tool, it did not contract a
checker.

### Round 262 (2026-11-09) -- ten results that read like findings and were not

Round 261 left ten files matching a mutation row without a kill, explicitly
uninspected. This round inspected them and found they were ONE fact, not ten.

All nine non-harness files returned the identical detail:
  "SURVIVED  no shell_ladder() on the mutated module"
and none of the nine declares a shell_ladder at all (measured). The census had
already been saying so -- it lists them as "missing ladder" among the 33
un-contracted checkers -- but prove-ladder-kills did not: it BUILT a mutant,
then reported "1 of 1 mutation(s) SURVIVED -> rung 1 is not proven", rc 1.

That sentence is about the checker. The fact is about the file's SHAPE, and it
is knowable before any mutant exists. main() now refuses up front:
  "NO LADDER -- this file declares no shell_ladder(), so there is nothing to
   prove; a mutant of it would report SURVIVED for a shape reason rather than a
   grading one."  rc 2.
This is the FOURTH time this harness has produced a false result this arc (r249
import failure, r256 mis-rounded root, r261 substring anchor), and all four share
one cause: a failure to EXECUTE and a failure to GRADE are printed with the same
verb, so both read as verdicts on the checker.

ONE NEW ROW, added only after its kill was measured. verify-selftests-wired
resolves root as a four-line if/else pair:
    if root is not None:
        base_root = Path(root).resolve()
    else:
        base_root = ROOT
Splitting that like the r261 one-liner row would leave a dangling else:, so the
anchor spans all four lines. Hand-mutated first: rc 1 at RUNG 1 with "0 of 0
checker(s) in scope" -- a verdict on the fixture, not a refusal. Only one file in
the tree has this shape, so it is a narrow row by design and is documented as
such rather than presented as a broad win.

Sweep after both changes, all 70 checkers:
  PROVEN 28 | NO LADDER 67 | NO APPLICABLE 10 | OTHER 1
(the OTHER is prove-ladder-kills.py itself, which matches its own anchor and is
the harness rather than a checker). Round 261 began at 21 PROVEN and 76 NO
APPLICABLE; the 67 NO LADDER were previously being miscounted as the latter.

Honest limits: 10 contracted checkers still cannot be proven (check-reentry-guards,
check-scratch-leaks, check-state-closure-after-await, scan-unwrap-panic,
verify-deployment, verify-fluent-dynamic-families, verify-ipc-parity,
verify-scoped-reads, verify-test-shadow-copies, classify-finding-reachability).
Three of those I contracted myself in earlier rounds, so their "hand proof"
claims -- including mine -- remain unbacked by this harness. Their root shapes
were inspected and mostly resolve from TMP_ENV or __file__ rather than a
conditional, which no row models. The census stays at 37 of 70: this hardened
the proof tool and changed no checker.

### Round 263 (2026-11-09) -- a ladder that ran nothing, and the harness got its own self-test

verify-runner-claims gained a 196-line ladder this round (196 insertions, 0
deletions -- checked with git diff --numstat, because an earlier round silently
dropped six assertions). It was wrong in a way the census could not see:
shell_ladder() was DEFINED at line 336 and CALLED BY NOBODY. self_test() printed
its 16 cases and returned 0. Measured: "--self-test" emitted the case line and no
ladder line at all.

The census grades the ladder part by finding "def shell_ladder". A ladder that is
never invoked satisfies that test and runs nothing, which is WORSE than a missing
ladder -- a missing one is reported, this one is counted as present. Fixed by
making self_test() end in "return shell_ladder()"; it now prints:
  SELF-TEST OK (16 cases, incl. 3 shell cases; no repo files touched)
  SELF-TEST LADDER OK (5 fixture-checkout rungs through main())

Separately the harness got its first self-test. It had none -- the census never
asked, because SCRIPT_RE matches verify-/check-/classify-/census- prefixes and
"prove-ladder-kills.py" is none of those. That absence is the real reason this
one tool produced four false results this arc (r249, r256, r261, r262) while
every other checker was being held to a contract.

Two changes, both graded:
  1. run_mutant now returns KILLED / SURVIVED / EXEC instead of a boolean. A
     mutant that cannot import and a mutant its ladder grades as passing BOTH
     used to return False, so main() printed "rung 1 is not proven" for each --
     opposite claims about opposite parties. EXEC is now its own value and main()
     reports it as "HARNESS FAULT", rc 3.
  2. self_test() with 5 cases, each one a shape that actually happened here.

The self-test was then mutated against itself, which is the only thing that
makes a self-test worth having. Re-introducing the r249 bug (import failure read
as SURVIVED) was caught: rc 2, naming the case. Re-introducing the r261 bug
(newline stripped from the anchor) was NOT caught at first -- the case graded two
STRING LITERALS rather than the table, so the literals stayed correct while the
actual MUTATIONS entry was broken. Rewritten to read the real entry; the mutant
then failed rc 2 with two named cases. That is the r258 lesson in a new place:
a test that grades a copy of the thing is not grading the thing.

One new row, measured before adding: verify-runner-claims resolves root as a
TERNARY yielding None ("root_path = None if root is None else Path(root).resolve()"),
which no existing row matched. A mutant pinning it to None returns rc 1 at RUNG 1
with "1 claim(s) assert CI enforcement that does not exist" naming the fixture
script -- a verdict, not a refusal. KILLED.

Census 37 -> 38 of 70 (verify-runner-claims contracted).

Honest limits: the ladder for this file is 5 rungs and I reviewed its shape, not
each assertion; the 16-case count is unchanged but I did not diff every case
against HEAD beyond the numstat (0 deletions), so "nothing was lost" rests on
the diff shape rather than on a case-by-case read. The 10 contracted checkers that
prove-ladder-kills still cannot reach are unchanged. Writing scratch copies under
.agents/ makes verify-runner-claims report 42 false claims, because it scans .py
files and found my copies of its own test strings -- not a checker bug, but a
reminder that its verdict is only meaningful over a clean tree.

