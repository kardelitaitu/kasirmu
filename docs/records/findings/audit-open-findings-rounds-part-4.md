### Round 182 (2026-11-09) -- doc-uniqueness joins the arc; the tracked-file list becomes evidence, and a swallowed refusal is the round's defect

The r166..r181 contract applied to the duplicate-authority gate. The new
evidence source is not a file but a COMMAND: tracked_files() runs git
ls-files, and root now redirects its cwd together with every document read.
The self-test's ROOT-rebinding idiom -- the pre-arc way of pointing the
checker at a fixture -- is retired; root threads through scan() to
tracked_files() explicitly, so no module global is mutated by any test.

Four shell cases: two claiming duplicates rc 1 naming CONFLICTING AUTHORITY,
a disclaiming copy rc 0, identical duplicates rc 1, and a root that is not a
git repository refusing with the ls-files message. The fixture is its own
git repository (git init + add; ls-files reads the index, so no commit is
needed).

The round's defect, found by the case failing rather than by reading: my
first non-repo case coerced SystemExit's code with "isinstance(se.code,
int) else 1" -- which THREW AWAY the refusal message (in-process SystemExit
does not print; the string lives in se.code) and graded the coercion's int 1
against a refusal assertion. A test that flattens a checker's discriminating
message before asserting on it tests its own flattening, not the checker.
The refusal is now asserted as the string it is.

Measured kill: tracked_files rebound to ignore its root and list the real
repository -- the conflicting-authority case dies first (real tree clean, rc
0 vs want 1) and the non-repo refusal dies with it (the real repo answers,
so nothing is refused).

Honest limits: the identical-duplicate and disclaimer paths are graded by
one shell case each with no multi-archive combinations; the ARCHIVE_PREFIXES
exemption pairing (archived + live both claiming) is graded nowhere through
main -- its comment records the 2026-10-02 widening but no case exercises
the second branch. The BASELINE remains empty, so the baselined-report arm
is dead code by design and tested nowhere. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap. The root-policy gate remains RED on the foreign todo.md
(r174), and verify-core-size remains RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 183 (2026-11-09) -- debt-markers joins the arc; a fixture needs its own root names, not the repository's

The r166..r182 contract applied to the largest checker the arc has touched
(670 lines). The refactor is small because the design was already right --
tracked_files(repo) and load_corpus(repo, roots) were parameterized from
birth -- and only main derived the repo from __file__. main(argv, root)
redirects the ls-files corpus and every document read together.

Five shell cases, each against its own git repository (init + add; ls-files
reads the index, no commit): a resolved marker rc 0, an orphan marker rc 1
naming the report, a corpus with no scannable file REFUSED rc 2, a missing
named root REFUSED rc 2, and the index-ahead case -- a tracked file deleted
from the working tree is skipped and counted, exit 0 with the gap named,
exactly the parallel-session shape the live run hits. Every case passes
--roots explicitly: the default ROOTS do not exist in a fixture, so a shell
case that relied on them would refuse before reaching the behavior it
grades. That constraint also exercises the --roots path the live run never
passes -- the first fixture in this arc forced to name its own scope.

Fixture naming rule, this round's addition to the r178 lesson: the fixture's
root names must be synthetic (fixture-src, fixture-plan), not merely its
file contents. A mutant that ignores its repo and lists the REAL repository
was killed by the index-ahead case only because no real top-level directory
is named fixture-src -- the corpus filter found nothing and refused. Had the
fixture reused a real name (docs, scripts), the mutant's corpus would have
overlapped reality and the case could have survived by accident.

Measured kill: tracked_files rebound to ls the real repository -- the mutant
grade shows the refusal text leaking INTO the shell case's captured output
(an index-ahead file is skipped, exit 0 (rc=2 ...)): two of five arms died
at once, and the live run stays clean (0 unresolvable, 6 live markers, 4648
files).

Honest limits: the three marker shapes and the DEF_LABEL/DEF_ENUM grammar
are graded by the eleven string cases, not through main; the --json payload
is asserted nowhere; CITATION_DIRS coverage through main is exercised only
incidentally (no fixture plants a journal or a superseded copy). The
remaining bare-main population is down to the largest files in the deferred
list (check-hardcoded-copy is done; verify-doc-uniqueness done). Docker
daemon still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on the
foreign todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181),
both awaiting their owning lanes.

### Round 184 (2026-11-09) -- ui-coverage-floors joins the arc; a two-default gate learns the paired redirect

The r166..r183 contract applied to the vitest coverage floor gate. This one
has TWO default inputs -- the coverage summary and the floors manifest --
derived from two module constants. main(argv, root) derives both from the
root base TOGETHER, with an explicit --summary/--floors still winning over
the root redirect; the constants remain only as the root=None defaults.

Four shell cases: a fixture at its floors rc 0, a branches shortfall rc 1
naming the metric, a missing summary REFUSED rc 2, and floors declaring no
ui_floors map REFUSED rc 2 -- the last exercising the load_floors() refusal
that the sabotage sweep of 2026-11-06 already fought for at function level,
now graded through main too.

Measured kill, the most legible text of the arc: main rebound to ignore its
root -- the shortfall case (want 1) returned 0 because the mutant graded the
REAL summary, and the captured output carries the evidence of where the
number came from: "branches 78.04% (floor 76.0%)" -- a real measurement in a
fixture's report, floors the fixture never declared. The mutant was killed
BECAUSE the real coverage/ui/coverage-summary.json exists; a repo without a
generated summary would have refused (rc 2 = want) and survived that arm --
the missing-summary kill depends on the live tree being in its normal,
report-having state.

Honest limits: per-file floors are out of scope by the docstring's own
argument (no measured per-file baseline exists to enforce), so the shell
cases grade aggregates only; the e2e-only flows excluded from the numerator
by construction are invisible here and remain the docstring's declared
blind spot. The --summary/--floors explicit-override path is not exercised
by a shell case (root redirect is the graded behavior; the override is
argparse plumbing). Docker daemon still down (probed r159): the E2E /
llvm-cov / nextest-junit receipts remain the standing PG-gated gap. The
root-policy gate remains RED on the foreign todo.md (r174) and
verify-core-size RED on the ADR-59 +64 (r181), both awaiting their owning
lanes.

### Round 185 (2026-11-09) -- status-fallbacks joins the arc; the empty-corpus OK is retired, and a closed vocabulary shapes its own fixtures

The r166..r184 contract applied to the dishonest-fallback gate. _sources()
now takes root -- the sweep, the exclusion filter, AND the finding's
reported relative path all redirect together -- and main(argv, root) passes
it through grade(root).

Behavior change, the round's real find: grade() over an empty corpus
printed OK. A ui/src that does not exist (a worktree without the UI
checkout, a path typo in a future refactor) would have graded clean over
nothing -- the same starve r180 and r181 closed for their gates, living
here unnoticed because the live tree always has ui/src. The census floor
is the docstring's own exit-2 law applied consistently: the scope did not
open, so REFUSED, not OK.

Three shell cases: a dishonest fallback rc 1 naming file:line (the finding
text carries the rel path and the mirrored case), the unknown-convention
fallback rc 0, and the empty-corpus REFUSED rc 2. The fixture taught the
round's constraint: the checker's CONCRETE_STATES is a deliberately closed
vocabulary, so a fixture must borrow REAL state words (failed, pending)
for its finding arm while keeping the family name synthetic
(fixture-status-*) -- a family that is synthetic end to end cannot be a
finding no matter what the mutant grades, which is exactly why the
root-dropping mutant dies on the file:line case: sweeping the real tree
finds no fixture-status family and returns 0 against want 1.

The round's defect was editorial, not mechanical: the shell block's first
draft asserted on a needle from an earlier fixture draft (fixture-status-
queued, a word the closed vocabulary does not even contain) and printed
its OK line before the shell cases ran. Both caught by running the cases;
the OK-now-check-later order is fixed -- the summary prints only after
every case has had its chance to fail.

Honest limits: the ?? / || fallback shape, cross-module fallbacks, and
object-keyed maps remain invisible by the docstring's own TEXT-check
declaration; the self-test's string cases cover the regex grammar but the
three shell cases carry only the switch shape through main. The EXCLUDES
filter (__tests__, dev-mock) is asserted nowhere in a fixture -- a mutant
that stopped excluding would survive every current case. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on the
foreign todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181),
both awaiting their owning lanes.

### Round 186 (2026-11-09) -- orphan-prototype joins the arc; the recursion trap fires at last, and the corpus reads its own grader

The r166..r185 contract applied to the deployed-prototypes orphan gate.
all_tracked_text(root) now redirects the ls-files listing AND every file
read together; main(argv, root) derives root_path once and hands it to both
tracked_files (already parameterized since r35) and the corpus read.

Two fixtures of the arc's own history bit this round. First, the r174
recursion-trap rule fired for real: this main() unconditionally pre-flights
self_test() to prove the detector is not deaf, and self_test's new shell
cases call main() -- infinite re-entry, RecursionError on the first run.
The pre-flight is now gated to live mode (root is None): a redirected run
is BY CONSTRUCTION reached from the self-test that already grades the
detector, so pre-flighting there grades nothing and recurses. Second, the
census expectation: my first draft asserted "0 orphan(s) among 2" for a
fixture with a reader.html -- but the census counts only DEPLOYED
prototypes/ files; the reader is corpus, not census. The checker was
right; the test was wrong, and says so in a comment.

Three shell cases: a named file reads as referenced (text-asserted -- the
non-strict run is report-only and exits 0 regardless), an unnamed file is
an orphan under --strict rc 1, and a checkout without prototypes/ REFUSES
rc 2 (the measured 2026-11-06 nothing-to-check branch, now graded through
main).

Measured kill with a mechanism this arc has not seen: the corpus mutant
(all_tracked_text ignoring root, reading the REAL tree) died on the
--strict case because the real corpus CONTAINS the checker's own source --
which names the synthetic fixture proto-fixture-a.js in its shell cases.
Self-reference: a text-corpus gate necessarily counts its own code as
evidence, so a mutant that grades reality sees the fixture name and calls
the file referenced. The name stays synthetic so this cannot mask a REAL
orphan, but the kill's direction is worth recording: for this checker the
mutant's corpus is polluted by the grader itself, and the strict case is
what catches the pollution.

Honest limits: a file whose name appears only in PROSE is counted as
referenced -- the report's own stated LIMIT, with
prototypes/kds-prototype-server.bat named in the output as the live
example; a file that names ITSELF is likewise counted as referenced (the
corpus is contents, and self-naming is a hit) -- asserted by no case, a
known weak-evidence boundary the docstring declares. The --self-test
passthrough of main is graded only implicitly. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 187 (2026-11-09) -- ftl-attrs joins the arc; the cheapest fixture in the arc, and a kill that needed no fixture name at all

The r166..r186 contract applied to the Fluent-attribute gate. load_en()
takes the bundle directory, scan_tree() anchors its reported relative paths
at the same base it scans, and main(argv, root) derives both inputs from
one root -- the pair-redirect of r184, applied to (locales, scan tree)
instead of (summary, floors).

Four shell cases: an undefined attribute rc 1 naming file:line and message,
a defined attribute rc 0, a missing bundle directory REFUSED rc 2, and the
unresolvable-id case -- an id built from a JS variable is COUNTED in the
summary ("1 attr site(s) unresolvable") while the run stays rc 0, graded
through main after living only in the string cases.

This fixture is the arc's cheapest: no git repository at all. Every
previous shell fixture paid git init + add because its gate reads the
index via ls-files; this one rglobs the tree, so a plain TemporaryDirectory
with two written files is the whole fixture. The refusal case doubles as
the redirect kill: a main that ignored root would find the REAL shared-ui/
locales and ui/src (both exist) and return 0 where the fixture demands 2 --
and the finding case kills the same mutant from the other side (the real
tree is clean, rc 0 against want 1). No fixture-name discipline was even
needed: the real tree contains no ui/src/App.tsx with a bare k-bare
message, so the mutant's verdict differs on content alone.

Editorial continuity from r185: the first draft again printed its OK line
before the shell cases could fail; caught this time before the first run
and fixed the same way -- the summary prints only after every case has had
its chance to fail.

Honest limits: the resolver's coverage stops at string literals and
ternary/|| branches (the docstring's declared shape); object-keyed ids and
attribute requests spread across multiline tags with > inside are invisible.
The .id.ftl exclusion and the missing-key pass-through (verify-bundle-
parity's class) are graded nowhere through main. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 188 (2026-11-09) -- pipeline-verdicts joins the arc; the sweep and its path anchor are one redirect, and a crash is a kill but not the graded one

The r166..r187 contract applied to the wrong-status-condition gate.
targets(root) follows the contract root, main(argv, root) derives the base
once, and the finding's reported relative path anchors at the SAME base the
sweep read -- which turns out to be load-bearing: a mutant that swept the
real tree while reporting against the fixture base does not merely return a
wrong verdict, it RAISES (relative_to refuses paths outside the anchor).
The first kill probe died with a ValueError instead of a graded mismatch.
A crash is a dead mutant, but it is not the graded path -- the honest kill
re-runs with main itself dropping the root, and the finding case then dies
cleanly: the real sweep reads 73 scripts, finds nothing, and returns 0
against want 1, with the real corpus's OK line in the captured text.

Three shell cases: a swallower verdict rc 1 naming file:line and the
tail-backticked command, a clean script rc 0 with the census in the OK
line, and an empty sweep REFUSED rc 2 -- the 2026-11-06 nothing-read
branch, graded through main. No git repository: the sweep rglobs, so a
plain tempdir carries the fixture, and the fixture's shell text is
deliberately quote-free -- the detector reads the tail POSITION, not the
words, so the minimal shape is the honest shape.

Editorial continuity: the embedded-Python quoting broke V8 lexing twice
(the r182 lesson recurring with worse syntax), and the block went in as an
array of single-quoted strings spliced at a marker -- the mechanical
workaround is now older than some of the gates it edits. The summary
prints only after every shell case has had its chance to fail (the r185
order, held this time before the first run).

Honest limits: the detector's grammar stops at $() substitution -- $( )
nesting, backtick substitution, and process substitution are invisible by
declaration; SKIP_NAMES (.bak) and the attic exclusion are asserted by no
fixture (the retired-copy rule is comment-only evidence); the __main__
block's direct self_test() dispatch predates the contract and is graded
only through main(argv=["--self-test"]). Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap. The root-policy gate remains RED on the foreign todo.md
(r174) and verify-core-size RED on the ADR-59 +64 (r181), both awaiting
their owning lanes.

### Round 189 (2026-11-09) -- selftest-sweep joins the arc; the sweep grades itself, and once graded its own in-progress edit

The r166..r188 contract applied to the roster sweep. checkers(root)
re-derives all THREE directories from the contract root together (the r172
half-redirect class is armed here: root redirecting scripts/ but not
website/scripts would silently shrink the roster), and run(path, cwd) gives
every subprocess the redirected cwd. The default CHECKER_DIRS constants
remain as the root=None derivation.

Four shell cases, and this round's fixture is the arc's first to carry
LIVE subprocesses: tiny real checkers written into root/scripts, run by
genuine python3 --self-test invocations. One passing + one flag-less skip
read OK with the census; a self-test exiting 3 fails the sweep with the rc
in the FAILED line; a checker that mentions "--self-test" only in prose
but lets argparse reject the flag fails with FLAG REJECTED -- the
distinction the 2026-09-29 sweep could not make, now graded through main;
and a roster over nothing REFUSES rc 2. The fixture must nest under
root/scripts (the roster's relative directory), not at the root -- my
first draft learned that from the refusal case firing on the OK case.

The round's live incident, resolved and recorded: between two live runs
the sweep reported 1 FAILED where it had reported OK. The failing checker
was the sweep itself -- it is a member of its own roster, and the run
happened while MY in-progress shell block (a missing colon in a fixture
header) failed its self-test. The sweep grades its own source in real
time; a mid-edit sweep is red about itself. Self-inflicted,
self-healing, no other lane involved -- but the lesson is real: this
gate's verdict about the tree includes this round's edits to it, so an
edit and its live run are not independent measurements.

Measured kill: the roster mutant (checkers ignoring root) plus a stubbed
run for speed -- the graded contract is the ROSTER redirect, and the
refusal case dies immediately (the real roster's 103 checkers make the
sweep print OK across the real tree where the fixture demands rc 2) and
the failing case dies with it (stubbed runs cannot fail). The kill's
captured text carries the real census line: OK -- 101 self-test(s) across
103 checker(s) -- in a fixture's report.

Honest limits: the ThreadPoolExecutor ordering and the timeout=600 arm are
graded by no fixture (a 600-second fixture would be its own defect);
.git-hosted .sh checkers in the real tree are exercised only by the live
run, not by a fixture; the FLAG REJECTED bucket is graded through one
argparse-shaped fixture and no other rejection shape. Docker daemon still
down (probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 190 (2026-11-09) -- runner-labels joins the arc, and catches a cross-lane break the moment it was finally run

The r166..r189 contract applied to the runner-labels regression suite,
whose main() is itself a subprocess-fixture runner (outside the
verify-|check- roster, so no --self-test). main(argv, root) derives tree
once; checker_inputs(base) and fixture(check_sh_text, base) source every
copy from the redirected tree; the baseline run executes the tree's own
checker. And a real defect closed on the way in: a root without
scripts/check.sh used to crash on FileNotFoundError -- it now REFUSES rc 2,
graded in-process as case 5 ("a root without check.sh refuses rc 2"),
which returns before any subprocess.

THE LIVE FINDING: the suite had not been run since another lane
parameterized verify-ci-docs-drift.py (live-workflow module extraction,
commits bb8849076/d117d0a94). The checker's reads moved into the
drift_paths(root) dict INSIDE a function, and test-runner-labels'
derivation -- a top-level-assignment ROOT-path scan -- lost gates.json,
the docs, the hook and check-ui.mjs AT ONCE: every mutation case read
"gate manifest not found". Six failures on the first run of the round,
none of them my edits. The suite is not on the wired roster, so nothing
else grades it; its own docstring's promise ("if the gate gains an input,
this follows it automatically") held only for shapes the scan recognised.
Fixed by replacing the assignment-scan with a WHOLE-SOURCE scan catching
both spellings -- ROOT (module constant) and root (contract parameter) --
wherever they appear; over-copying is safe by construction (nonexistent
sources skipped; later writes overwrite their copies). The two
assignment-walking helpers died with the shape they served.

The kill-proof carries a new lesson: the refusal case is graded
IN-PROCESS (main calls itself with an empty root), so a root-dropping
wrapper does not merely mis-grade it -- the mutant CANNOT TERMINATE: every
attempt to grade the refusal re-grades the real tree, whose case 5
re-enters. Non-termination is a death, and the probe grades it as one
(RecursionError caught = killed), but it is the first kill in the arc
whose mode is divergence rather than verdict mismatch. The unmutated
checker terminates: one level deep, refusal returns immediately.

Honest limits: the suite's own six mutation cases remain the graded
subprocess suite; case 5 grades the refusal path only in-process (a
subprocess-isolated refusal would need a CLI selector this runner does
not have); the whole-source scan inherits over-copy risk by design and no
fixture pins its exact set; the baseline-count refusal (rc 2 on an
unreadable drift count) is graded by no case. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 191 (2026-11-09) -- runner-commands joins the arc; the runner set and every resolution are one root

The r166..r190 contract applied to the dangling-runner-reference gate.
live_runner_files(root) re-derives all FOUR runners (workflows directory,
check.sh, check.ps1, the pre-commit hook) together from the contract root
-- never half, per the r172 class: a root redirecting the workflows but
not the hook would grade a tree that exists nowhere. dangling(files,
base) resolves each scripts/... reference against the SAME root the
runners came from, which is the round's structural point: a runner set
from one tree with resolutions against another is the false-clean the
gate exists to prevent, expressed in miniature.

Four shell cases, no git repository (the runner set is globbed and the
resolution is an exists() check): a resolving reference reads OK with the
census (1 reference across 1 runner file); a dangling reference fails rc
1 naming runner and path; a runner corpus with no commands REFUSES rc 2
-- the found-nothing rule, graded through main for the first time; and a
comment-only runner (the pre-commit documentation shape, found live
2026-10-23) adds no reference while the real step on another runner still
counts. The fixture had to carry the REFERENCED SCRIPT ITSELF -- my first
draft created scripts/ and named scripts/ok.py without writing it, and
the OK case died as a dangling case: an exists() gate is about the target,
not the naming.

Measured kill: the root-dropping main mutant, dying on the first OK case
-- the real tree's 504 resolving references grade rc 0 where the fixture
demands the census of exactly one reference across exactly one file; the
dangling case would kill too (the fixture's missing file never goes
missing under the real tree). The refusal case kills on its own.

Honest limits: the attic skip and the yml/yaml duality are graded only by
the pre-existing scratch-tree cases, not by the new main() cases; the
PowerShell $pythonCommand spelling reaches main() only through the live
tree (no fixture names check.ps1); the "unreadable" branch of dangling()
is graded by no case anywhere. Docker daemon still down (probed r159):
the E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap. The root-policy gate remains RED on the foreign todo.md (r174) and
verify-core-size RED on the ADR-59 +64 (r181), both awaiting their owning
lanes.

### Round 192 (2026-11-09) -- raw-key-assertions joins the arc; the ratchet gets its five-step ladder

The r166..r191 contract applied to the raw-key gate. scan(root) redirects
the test corpus (ui/src), the bundles (shared-ui/locales), and every
reported relative path together; bundle_keys(locales) and
_read_baseline(base) follow the same root, and --write-baseline writes
base/scripts/raw-key-assertions-baseline.json -- the corpus, the key
vocabulary, and the ratchet file are one redirect, never half.

The synthetic fixture's globals-repointing dance died with the contract:
UI_SRC and LOCALES were reassigned and restored around scan(), which is
exactly the mechanism the contract makes unnecessary -- the fixture now
NESTS (ui/src + shared-ui/locales under the root) and scan() is called
WITH the root. The four detector cases are unchanged in meaning.

Five shell cases as a LADDER over one tree, the first fixture in the arc
to grade a ratchet's whole life: a new site fails rc 1; --write-baseline
records it rc 0 -- and from an EMPTY baseline that write is GROWTH, so
--allow-growth is part of the graded contract, not a workaround (the
ladder found this before the kill did); the re-run passes rc 0 with the
recorded site counted; a removal with no new sites leaves the baseline
STALE rc 1; and a corpus with no test files refuses rc 2. Two of those
rungs were learned the hard way inside the round: the stale rung first
hit the scan-read-nothing refusal (a corpus must exist to be stale), then
the new-site check (a different key is a NEW finding, which outranks
stale -- the rung now asserts literal copy, current empty, recorded site
stale). The precedence itself -- new beats stale in the output -- is now
visible in a graded exit path.

Measured kill: the root-dropping main mutant dies on the new-site rung --
the real tree scans 828 files clean and prints its own OK line where the
fixture demands a finding; the empty-corpus refusal would kill too. The
capture carries the real census: OK: no new raw-key assertions (828 test
files, 100 renderable, 0 known site(s)).

Honest limits: the SCAN BROKE arm (bundle directory unreadable) is graded
by no case; _split_entry and the growth-refusal message text are asserted
only through the write rung's rc, not its prose; the live population is
exercised only through the live scan (828 files), not through a fixture
mirroring the real renderability distribution. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 193 (2026-11-09) -- unsafe-safety joins the arc; the /target/ skip meets its only reachable shape

The r166..r192 contract applied to the SAFETY-justification gate:
main(argv, root) with base = ROOT or the resolved root, handed whole to
scan(base) -- which already took a root and ran git grep with cwd=root, so
this round is the smallest parameterization of the arc so far.

Four shell cases, and the fixture class is NEW for the arc: tempdir GIT
REPOSITORIES, because scan() lists sources with git grep and a plain
directory lists nothing (the no-sources path would grade the wrong arm).
A justified construct reads OK with its census; an unmarked construct
fails rc 1 naming file:line; a prose-only file ("// no unsafe code here")
yields the empty-population refusal rc 1 -- the grep matched, the scanner
found nothing real; and an unmarked construct under a NESTED target/
vanishes while the marked one at the root still counts.

The last case found a live-shape fact worth recording: SKIP_PATH_PARTS
matches "/target/" WITH a leading slash, but git grep prints root-relative
paths, so a root-level target/ directory never carries one. The skip is
reachable only for nested targets (crates/*/target/...), and even those
are normally gitignored anyway -- the constant is closer to dead code than
its comment suggests. The fixture grades the reachable nested shape and
leaves the root-level blind spot recorded here for a deliberate fix
(match r"^target/" too) rather than an unexamined constant widening.
The same blind spot would surface as "no sources" -- exit 1, fail-closed
-- which is the honest failure direction for a safety gate.

Measured kill: the root-dropping main mutant dies on the OK case -- the
real tree's 43 justified constructs print their own OK where the fixture
demands a census of exactly one; the prose-only and unmarked cases would
kill too. The capture carries the live census: unsafe-safety: OK (43
construct(s), every one justified).

Honest limits: the LOOKBACK=12 window's boundary (marker exactly 12 lines
up) is graded only by the pre-existing scratch-repo case, not through
main(); the "could not list sources" arm (git grep crashing) is graded by
no case; the ATTRIBUTE_RE skip (deny/allow declarations) has no main()
case. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. The root-policy
gate remains RED on the foreign todo.md (r174) and verify-core-size RED on
the ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 194 (2026-11-09) -- exhaustive-deps joins the arc; the fixture must speak the file name's language

The r166..r193 contract applied to the stale-closure ratchet:
run_eslint(ui) redirects the UI tree -- binary resolution AND cwd together,
never half (a root redirecting the binary but not the working directory
would lint a tree that exists nowhere) -- load_baseline(state) and the
--set-baseline write follow the same root, and main(argv, root) hands them
all one base. The self-test's UI-global repointing dance is gone: the
scratch tree is passed explicitly.

Six shell cases over a tempdir ui/ carrying a FAKE project-local eslint:
an over-cap count fails rc 1 naming the cap; below-cap reads ok with the
lowering suggestion; --set-baseline records the measured count (graded
twice -- once through rc, once by reading the written file inside the
tempdir with, per the fixture rules); a usage-error lint (exit 2) fails
closed on the run itself before any number is believed; and a missing
linter refuses with the friendly path. The real cap is 0 (ratcheted there
2026-10-22), so the live line reads 0/0/cap 0 -- the ladder needed caps
fitted to the fixture, not the real tree.

The round's named lesson: THE FIXTURE MUST SPEAK THE FILE NAME'S
LANGUAGE. My first ladder wrote sh syntax into eslint.cmd -- on Windows
the .cmd twin is executed by cmd.exe, which ran the sh body with echo on
and printed its quotes; measure() then saw two rule mentions against one
warning and failed closed with the inconsistent-parse refusal. The
pre-existing fake-linter section already knew this (its .cmd/.sh twins
differ); the shell ladder had to learn it, and the spy that found it is
recorded here: a subprocess.run wrapper printing the file bytes at
execution time. Two fixture rules re-proven the hard way: placeholder
directories must EXIST before a gate writes (scripts/), and --set-baseline
still LOADS the cap first, so the fixture carries a baseline even when
the next act is to overwrite it.

Measured kill: the root-dropping main mutant dies on the over-cap rung --
it lints the real tree, gets 0/0/cap 0, returns 0 where the fixture
demands 1; it dies BEFORE reaching --set-baseline, so the real baseline
file is never touched by the probe. Capture: warnings total: 0
exhaustive-deps: 0 cap: 0 (clean).

Honest limits: the deps>warnings arithmetic guard is graded by the
pre-existing pure case only, not through main(); the empty-output clean
case (eslint 9 prints no summary on zero findings) likewise stays a pure
measure() case -- no fixture exercises main() end-to-end on a truly
silent linter; the offenders listing truncation (150 chars) is asserted
nowhere. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. The root-policy
gate remains RED on the foreign todo.md (r174) and verify-core-size RED
on the ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 195 (2026-11-09) -- sign-plugin joins the arc; a quote character as a whole fixture lesson

The r166..r194 contract applied to the plugin signing TOOL (a developer
operator tool, not a gate -- offline RSA, keys supplied, never fetched).
main(argv, root): a RELATIVE --key or plugin_dir resolves against the
contract root; absolute paths pass through. root changes where the key
and the plugin are looked up, nothing else -- the operations themselves
were already offline and pure.

Six shell cases as a SIGNING LADDER over one tempdir: generate a 2048-bit
key (file existence asserted inside the with); sign a plugin and find the
detached plugin.toml.sig beside plugin.toml; --check verifies the fresh
signature; ONE tampered script byte flips the digest and --check fails rc
1 with signature MISMATCH -- the property the whole tool exists to
guarantee, graded as an exit path; a shapeless manifest fails loudly
(missing plugin.name) instead of signing something wrong; and the missing
--key FLAG is an argparse refusal rc 2. The last case was first written
against the wrong refusal: a missing key FILE is a FileNotFoundError from
load_key, not a refusal -- argparse only refuses the absent flag, and the
graded exit is the one main controls (the flag check), not the library's.

The named lesson: THE FIXTURE'S QUOTE CHARACTER IS PART OF THE FIXTURE.
The manifest was written with single quotes; read_manifest strips DOUBLE
quotes only, so id/version carried baked-in quote chars and scripts:
printed [\'discount.lua\'] with a path that could never exist -- the
signature "succeeded" over a plugin carrying no scripts. The digest was
well-formed; the fixture was lying. One chr() choice changed three cases
at once.

The kill is deliberately structured: the key path is ABSOLUTE inside the
tree and the plugin dir RELATIVE -- a root-dropping main resolves the
plugin dir against the real repo, where demo-plugin does not exist, and
dies on the no-plugin.toml refusal BEFORE it could write any key or
signature into the real tree. Measured kill: rc=\'no plugin.toml in
C:\\dev\\kasirmu\\demo-plugin\' on the signing rung.

Honest limits: the Rust cross-check arm of --self-test remains an
instruction to run cargo test, not an executed comparison (unchanged from
before this round); the collect_scripts skip-missing mirror and the
_parse_array empty-shape arms have no main() case; --print-public-key is
graded only implicitly through the sign rung's output. cryptography 50.0.0
present, so no import-guard arm exists to grade. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 196 (2026-11-09) -- rbac-citations joins the arc; the refusal case must empty the WHOLE fixture

The r166..r195 contract applied to the two-rule citation gate:
inventory_span(src) takes the presets source; scan(root) resolves that
source AND the docs corpus from one base -- a root redirecting the corpus
but not the span source would grade citations against a file that exists
nowhere, the half-redirect shape the arc exists to forbid. main(argv,
root) hands scan() the root directly.

Six shell cases over a synthetic presets file (a three-line ALL_ENFORCED
span; the gate computes it per run, so the fixture only needs the
declaration): an in-span preset citation fails rc 1 naming doc and line;
a self-aware correction line reads clean; a bare table citation in a LIVE
doc is flagged as ungradeable; the SAME row under docs/records/ is
rule-2 exempt (a record is evidence of THEN) and reads clean; zero
markdown read refuses rc 2 instead of reporting a vacuous pass; and a
missing span source is a SCAN BROKE refusal naming the path. No git
fixture is needed -- the scan is rglob-only, the fifth checker in the arc
to prove that.

The round's fixture lesson: A REFUSAL CASE MUST EMPTY THE WHOLE FIXTURE.
The zero-read case first deleted only the records table and still read
1 file -- docs/note.md from the case-2 rewrite was still on disk -- and
the gate rightly answered OK on it. The check was wrong, not the gate;
the case now rglob-deletes everything under docs/ before asserting the
refusal. A refusal graded over a fixture that is not actually in the
refusing state is a tautology with a red result.

Measured kill: the root-dropping main scans the real corpus (795 files),
finds no offender, answers OK rc 0 on the very first rung that demands
rc 1 -- killed before any later case could run; the probe is read-only
besides. Capture: OK: no doc reads the inventory as a preset (795
file(s) read).

Honest limits: the FILE_THEN_COORD_RE attribution arm (bare :N attributed
to the nearest preceding file name) is graded only by the pure
detector_still_fires cases, not through main(); DOC_SKIP_PREFIXES
(mdBook build output) has no fixture case -- a generated copy in the
fixture tree would be needed to grade the skip; the 795-file live
corpus number is a snapshot, not an invariant. Docker daemon still down
(probed r159): the E2E / llvm-cov / nextest-junit receipts remain the
standing PG-gated gap. The root-policy gate remains RED on the foreign
todo.md (r174) and verify-core-size RED on the ADR-59 +64 (r181), both
awaiting their owning lanes.

### Round 197 (2026-11-09) -- coverage-floors joins the arc; a fixture name is a path, not a wish

The r166..r196 contract applied to the coverage ratchet: main(argv, root)
resolves the DEFAULT report and floors manifest under the contract root,
and RELATIVE --json/--floors arguments follow it too (absolute pass
through). Root changes where the inputs are read; the grading math -- the
sum-not-average rule, the ungated workspace figure, the
None-is-not-zero distinction -- is untouched, exactly as the arc demands.

Six shell cases through argv and root, no git: the DEFAULT paths (no argv
paths at all) grade a healthy synthetic report OK; a RELATIVE regression
report fails rc 1 naming platform-sync and the deliberate-lowering
epilogue; a missing report is the named refusal with the regen command;
an empty report fails as a broken run rather than reading as 0% and
gating everything; a missing floors manifest refuses; a manifest
declaring no floors refuses the same way (the ValueError path the pure
cases grade, now through main). No git fixture is needed -- the gate
reads two JSON files, the sixth rglob-free proof.

The round's fixture lesson: A FIXTURE NAME IS A PATH, NOT A WISH. The
regression case passed --floors floors.json while the fixture had been
written to scripts/coverage-floors.json -- the default LOCATION. The
refusal that came back was the checker behaving correctly about a
manifest that genuinely was not there. The ladder now passes the real
relative path. The adjacent rule holds: the DEFAULTS case must be its
own case (no argv paths), because the defaults are exactly what a
root-dropping main would silently move.

Measured kill: the root-dropping main resolves the default report
against the real repo, where the fixture does not exist, and the
default-paths rung dies on the cannot-read refusal -- captured:
default report+floors under the root must grade OK (rc=1 ... cannot
read the coverage report ...). Killed before any later case.

Honest limits: the workspace-total informational line is asserted by the
pure cases only; the epilogue's scripts/coverage-floors.json _measured
pointer is not graded (no case opens the manifest to check the
documentation). The gate itself remains live-only at the coverage layer:
this checker grades a REPORT, and the report's producer (cargo llvm-cov)
is not exercised here -- unchanged from before the round, and the Docker
daemon is still down (probed r159), so the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap. The root-policy gate remains
RED on the foreign todo.md (r174) and verify-core-size RED on the
ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 198 (2026-11-09) -- ps-syntax joins the arc; the tracked scope is a claim, so grade it

The r166..r197 contract applied to the PowerShell parse gate:
targets(root) resolves the corpus under the contract root for BOTH scope
paths together -- the git ls-files path and the no-git walk -- and
main(argv, root) reports broken files as ROOT-RELATIVE paths. A root
redirecting the walk but not the git scope, or vice versa, would grade a
corpus assembled from two different trees; both follow one base.

Five shell cases through argv and root. The walk scope: two entry points
found across scripts/ and ops/install/win/; a broken script fails rc 1
naming its root-relative path with the 1-of-3 summary; a broken .ps1
inside node_modules/ is OUT of scope (the vendored skip applies in the
walk) and the gate reads clean; an empty corpus refuses rc 2 rather than
passing vacuously. The tracked scope, graded for the first time: git init
+ one tracked good file, and an UNTRACKED broken file beside it -- the
gate must report OK over exactly 1 entry point, because tracked-only is
the gate's stated scope and an untracked broken script is not in the
graded population. The broken fixture's defect is a backtick before a
closing quote -- the very defect this gate was born from -- written via
chr(96) per the arc's lexing rule.

Measured kill: the root-dropping main walks the REAL corpus and answers
OK over 27 entry points on the first rung, which demands the fixture's 2
-- killed before any later case. The probe is read-only: the pure
section's scratch file is deleted in its finally before the ladder runs.
Capture: verify-ps-syntax: OK -- 27 PowerShell entry point(s) parse.

Honest limits: the no-host refusal (rc 2, neither pwsh nor powershell
present) has no shell case -- host_command() probes the real PATH and
the ladder cannot starve it without monkeypatching; it stays graded only
by inspection. The docstring's "24 of the 26" scope claim is STALE
against the measured 27 tracked .ps1 at this round -- recorded here
rather than silently fixed, since a docstring number is a claim about
history, not a live value. Docker daemon still down (probed r159): the
E2E / llvm-cov / nextest-junit receipts remain the standing PG-gated
gap. The root-policy gate remains RED on the foreign todo.md (r174) and
verify-core-size RED on the ADR-59 +64 (r181), both awaiting their
owning lanes.

### Round 199 (2026-11-09) -- dockerfile-workspace joins the arc; the fixture finds the crash the live tree never shows

The r166..r198 contract applied to DOCKER-09/10: workspace_members(root)
and workspace_package_value(key, root) read the contract root's manifest
and expand its globs there; main(argv, root) grades both Dockerfiles and
compares their apt sets under one base, and the version/edition the
inline dummies are graded against come from THAT manifest -- a fixture
whose manifest says 0.0.41 must not be judged by this checkout's values,
which were previously computed at IMPORT time (module-level WS_VERSION)
and frozen for every caller.

Seven shell cases over a throwaway workspace (two globbed crates, one
inline-dummy app, one skipped fuzz workspace): full coverage reads OK
over exactly 4 members; a forgotten member fails as DOCKER-09 drift
naming the missing COPY; a stale dummy version (0.0.34) fails naming the
bump; a missing dummy src fails; an apt asymmetry fails as DOCKER-10
naming the package; the SAME asymmetry with an APT_PARITY_EXEMPT package
reads OK with the deliberate-asymmetry NOTE; and a missing Dockerfile
fails rc 1 with Dockerfile not found.

The last case found a REAL crash the live tree never shows: main read
both Dockerfile texts UNCONDITIONALLY for the apt comparison, so a
missing file died with FileNotFoundError AFTER check_dockerfile had
already (correctly) reported it missing -- the checker crashed instead of
returning its own graded rc 1. Fixed: the apt comparison reads only the
files that exist; the missing one has already earned its finding. This
is the arc's first LIVE-CODE FIX found by a shell ladder, not just a
graded exit.

Measured kill: the root-dropping main grades the real tree (44 members,
consistent) and answers OK on the first rung, which demands the
fixture's 4 -- killed before any later case; the probe is read-only.
Capture: OK: all 44 workspace members are represented in
ops/docker/Dockerfile.server's cache stage.

Honest limits: the glob-fallback arm (a pattern matching nothing stays
literal) is graded by the pure case only; the SKIP_MEMBERS arm
(tools/fuzz) is exercised by the fixture but never asserted negatively
(a case proving a skipped member's absence does not fail) would need a
member listed ONLY in SKIP -- the fixture covers it implicitly;
DOCKERFILES' exclusion sets remain empty and the exclusion arm has no
case. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. The root-policy
gate remains RED on the foreign todo.md (r174) and verify-core-size RED
on the ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 200 (2026-11-09) -- flaky-quarantine joins the arc; a data-driven resolver keeps its identity

The r166..r199 contract applied to AUDIT-27 CI-09, with one deliberate
twist the gate's own history dictates: main(argv, root) keeps
resolve_root() as the root=None behavior -- this gate already learned
(r19x lineage, its ROOT RESOLUTION section) that the script's location
is not evidence that a repository is there, so an EXPLICIT root wins
outright but the data-driven resolution remains the default rather than
being replaced by a script-relative constant. An explicit root with no
manifest refuses rc 1 naming the contract root -- a fixture handing a
root without the manifest is a broken handoff, not a clean scan.

Nine shell cases over a scratch tree with an EXPLICIT root: a clean
single-entry manifest PASSes with the entry count printed; --report
still gates and prints the INFO line; an expired entry fails rc 1 with
the date; a missing required field fails naming the field; a free-text
issue ref fails (must be a URL or #NN); an unparseable manifest fails;
an empty corpus behind a manifest is the read-nothing refusal; a
manifest-less contract root refuses; and the strict-argument rule --
this file's founding lesson, where --self-test once fell through to a
green PASS over a surface nobody tested -- is graded through main() with
an unknown dashed flag refusing rc 2.

Measured kill: the root-dropping main falls back to resolve_root(),
grades THIS repo (0 entries, 1421-file corpus), and PASSes on the first
rung, which demands the fixture's single entry -- killed immediately;
the probe is read-only. Capture: PASS: quarantine manifest valid
(0 entries, none expired) -- root ... 1421 candidate .rs file(s).

Honest limits: the corpus count is a COUNT, not a membership check --
no case proves a quarantined test id corresponds to a real test; the
expiry comparison is graded only against yesterday/tomorrow boundaries,
not the equal-today edge (expiry == today is NOT expired, asserted only
by reading the code); --report's failure-side line has no case. Docker
daemon still down (probed r159): the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap. The root-policy gate remains
RED on the foreign todo.md (r174) and verify-core-size RED on the
ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 201 (2026-11-09) -- rust-doc-paths joins the arc; the ladder's own argv slip proves the contract

The r166..r200 contract applied to the path-citation gate: tracked(root),
ever_existed(path, cache, root) -- git history queried in the CONTRACT
root's repository -- and scan(files, tracked_set, history_cache, root)
report relative paths and grade line citations under one base; main(argv,
root) builds the corpus, the tracked set and the history cache from THAT
root together, and the zero-corpus floor refusal names the base it
actually scanned. The classifier self-test's ever_existed stubs gained
the root parameter (a lambda and a def) rather than fighting scan().

Seven shell cases over a scratch GIT repository (tracked() and
ever_existed() both need git; the corpus floor is lowered to 2 for the
ladder and restored for its own rung): a doc citing a TRACKED path reads
clean over exactly 3 files; an absent path is the founding defect, rc 1;
a line citation past EOF fails via the full-path arm; the same stale
line grades via the bare-basename arm (libreal.rs unique in the fixture);
a path that genuinely EXISTED (committed, then deleted, with a
past-tense marker) is exempt -- and an INVENTED historical path fails rc
1 under rule 2, the two arms the exemption's design says must disagree;
and with the real floor restored, an empty root refuses rc 2 instead of
printing clean.

Measured kill: the root-dropping main scans the real checkout (1430
files) and answers clean-1430 on the first rung, which demands the
fixture's 3 -- killed immediately; the probe is read-only. Capture:
check-rust-doc-paths: clean - 1430 .rs file(s) scanned, every cited
path resolves.

The ladder itself paid the contract's toll twice on the way in: its run()
called main(root=...) withOUT argv, so parse_args(None) re-read sys.argv
(--self-test) and recurred into self_test until RecursionError -- the
r166 rule "explicit argv always" is not ceremony, it is what keeps an
in-process call from inheriting the caller's command line; and two
f.relative_to(ROOT) reads survived the first pass, surfacing only when
the fixture's files sat outside the checkout. Both are ladder-fixture
lessons, not live-code defects.

Honest limits: the duplicate-basename SKIP arm (230 non-unique names
skipped repo-wide) is graded by the pure cases only, not by the shell
fixture (its names are deliberately unique); the rule-1 history exemption
is graded only in the never-existed direction -- a fixture where the
marker line ALSO resolves as a live tracked path would need a third
file; the finding-REASON taxonomy is asserted by needle, not exhaustively.
Docker daemon still down (probed r159): the E2E / llvm-cov / nextest-junit
receipts remain the standing PG-gated gap. The root-policy gate remains
RED on the foreign todo.md (r174) and verify-core-size RED on the ADR-59
+64 (r181), both awaiting their owning lanes.

### Round 202 (2026-11-09) -- invoke-parity joins the arc; the fixture rebuilds both shells, not half

The r166..r201 contract applied to the session-token/currency payload
gate: main(argv, root) rebuilds BOTH shell trees -- desktop and tablet,
lib.rs plus commands/ recursively -- and the ui api dir under the
contract root, never one shell and not the other. run_check() was
already parameterized (shells, api_dir, root); the module-level SHELLS
and API_DIR built from REPO_ROOT at import were the only half-rooted
surface, and the summary line's api-file count read the same frozen
path.

Seven shell cases over the two-shell fixture, graded THROUGH main() so
the rebuild and the summary line are exercised: a clean fixture reports
"2 invoke(s) ... 0 violation(s)"; a missing sessionToken fails rc 1;
an EMPTY generate_handler fails rc 1 (parsed as empty -- a lib.rs whose
layout drifted must not pass as a zero-command shell); a missing lib.rs
fails naming the shell; a missing api dir fails; and the strict-
argument refusal survives main() (unknown flag, argparse rc 2).

Measured kill: the root-dropping main rebuilds the real checkout and
reports 534 invoke(s) on the first rung, which demands the fixture's 2 --
killed immediately; the probe is read-only. Capture:
verify-invoke-parity: 534 invoke(s) across 58 api file(s), 2 shell(s) --
0 violation(s) live.

Honest limits: the currency class is graded through run_check() by the
pure cases but has no main()-level shell case of its own (the ladder
reuses the token fixture); the param-order independence and the
subdirectory-rglob arm likewise stay pure-only -- the ladder grades the
WIRING (root rebuild, summary line, refusals), the classifier semantics
were already pinned; the _payload_text balanced-brace scanner's
template-literal edge is documented as ungraded by design. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on
the foreign todo.md (r174) and verify-core-size RED on the ADR-59 +64
(r181), both awaiting their owning lanes.

### Round 203 (2026-11-09) -- topology-parity joins the arc; CWD-relative module paths gain a root

The r166..r202 contract applied to the vendored-contract parity gate:
_res(rel, root) resolves a module-level relative path against the
contract root, an ABSOLUTE path passes through untouched -- which keeps
the existing self-test's global-rebind fixtures working unchanged, since
they hand check_contract_copies()/check_corpus() absolute temp paths.
main(argv, root) resolves the vendored copy, the UI canonical, the ui/
tree question and the matrix under ONE base together; the corpus read
and the contract-source choice share it.

Six shell cases over a full four-path fixture tree (vendored contract,
UI canonical, ui/ tree, matrix): a parity-clean tree passes both phases
("byte-identical" + "corpus covers 1 pairings"); differing copies fail
rc 1 as DRIFT; a ui/ tree with no contract file fails as the
compared-NOTHING case (the moved-file trap, distinct from a skip); a
server-only checkout skips with the NOT FULLY VERIFIED coda -- the skip
must be the LAST thing a caller reads, and the shell case grades that
placement; a missing matrix fails naming the regeneration command; and
a stale corpus schemaVersion fails as the corpus being stale.

Measured kill: the root-dropping main resolves the module's relative
paths against the CWD and grades the real checkout (2515-byte contract,
7 pairings) on the first rung, which demands the fixture's 1 pairing --
killed immediately; the probe is read-only. Capture:
verify-topology-parity: OK -- corpus covers 7 pairings x 9 kinds (567
verdicts) at schemaVersion 2, live.

Honest limits: the first-divergence LINE number in the drift message is
printed but not asserted by any case; the invalid-JSON corpus arm is
pure-only (the shell fixture always writes valid JSON); phase 2's
all-false and non-boolean row rules likewise stay pure-only -- the shell
ladder grades the four-path WIRING and phase-1 verdicts, the corpus
semantics were already pinned 10 ways. Docker daemon still down (probed
r159): the E2E / llvm-cov / nextest-junit receipts remain the standing
PG-gated gap. The root-policy gate remains RED on the foreign todo.md
(r174) and verify-core-size RED on the ADR-59 +64 (r181), both awaiting
their owning lanes.

### Round 204 (2026-11-09) -- dedupe-ftl joins the arc; a mutating tool gets a fixture root

The r166..r203 contract applied to the Fluent deduplicator, a tool that
WRITES: main(argv, root) resolves shared-ui/locales under the contract
root, so the destructive apply path is graded against a throwaway tree
instead of this checkout's 48-file bundle. parse_args(argv) replaces the
sys.argv read, per the arc's explicit-argv rule.

Five shell cases over a scratch locales tree: a duplicate key with a
multi-line continuation reports "would dedupe 1 file(s), 5 -> 3 lines"
rc 1 in dry-run; a clean bundle passes rc 0; APPLY mode rewrites, exits
0, and the post-condition is read back INSIDE the fixture -- the
duplicate and its continuation gone, the first-wins block intact (a
mutating tool's evidence is the disk, not its own summary line, the
lesson its module docstring already carries); a root without
shared-ui/locales refuses rc 1; an empty locales dir refuses rc 1.

Measured kill: the root-dropping main dedupes THIS checkout's real
locales and answers "no duplicates found" on the first rung, which
demands a 1-file dry-run report -- killed immediately; the probe is
read-only. Capture: dedupe-ftl: no duplicates found in any .ftl file,
live.

Honest limits: the Fluent section-marker limitation documented in the
docstring ([[ Section ]] at column 0 treated as continuation) remains
ungraded -- the fixture has no section markers, matching the repo
today; the --dry-run rc 1 gate semantics are graded for the duplicate
direction only (a dry-run over a tree where a DIFFERENT file has the
duplicate is not distinguished); the .id.ftl glob arm is exercised
implicitly (glob shape) but no fixture asserts an .id.ftl file is
picked up. Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. The root-policy
gate remains RED on the foreign todo.md (r174) and verify-core-size RED
on the ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 205 (2026-11-09) -- token-fallback stripper joins the arc; the write path graded on a fixture

The r166..r204 contract applied to the CSS token stripper, a mutating
tool with a --check arm: main(argv, root) resolves
NodeTopologyEditor.css under the contract root (absolute-through, like
r203's _res), so both the --check verdict and the WRITE path are graded
against a throwaway tree instead of this checkout's stylesheet -- which
has been clean since ADR #45's strip landed, meaning every live run
today answers "no stale token fallbacks remain" and could never
exercise the drop path.

Four shell cases over a scratch stylesheet: --check over a stale
fallback reports "2 stale token fallback(s) remain" rc 1 (a literal
hex arm AND a nested var() arm both counted); a clean file passes rc 0;
APPLY mode drops both arms and the post-condition is read back INSIDE
the fixture -- the hex fallback gone, the nested call stripped to a
bare var(), and the RUNTIME cursor tokens' 50% default SURVIVING (the
docstring's only-legitimate-fallback rule, pinned); and a missing
stylesheet refuses rc 1 naming the file.

The last case found a live gap the live tree cannot show (same shape as
r199's): main crashed with FileNotFoundError on a missing stylesheet
instead of refusing -- fixed with an OSError guard, the checker now
reports "cannot read <path>" rc 1.

Measured kill: the root-dropping main strips the REAL stylesheet
(clean) and answers clean on the first rung, which demands the
fixture's 2-change report -- killed immediately; the probe is
read-only. Capture: ui\src\features\locations\NodeTopologyEditor.css:
no stale token fallbacks remain, live.

Honest limits: the NESTED list's four spelled-out arms are graded by
one representative; the KEEP set is graded only for --mouse-x (the
50% default), not --mouse-y; the ladder's fixture carries exactly one
literal and one nested fallback, so change-count arithmetic beyond 2 is
unexercised. Docker daemon still down (probed r159): the E2E / llvm-cov
/ nextest-junit receipts remain the standing PG-gated gap. The
root-policy gate remains RED on the foreign todo.md (r174) and
verify-core-size RED on the ADR-59 +64 (r181), both awaiting their
owning lanes.

### Round 206 (2026-11-09) -- deployment prober joins the arc in its no-checkout form

The r166..r205 contract applied to the ADR #54 prober with one honest
difference, stated in main()'s own docstring: this tool's evidence
source is the --base URL it probes, not any checkout path -- CHECKS are
fixed route names appended to the caller's base and the tool reads no
repository file -- so there is no root to redirect; root is accepted by
signature and ignored, and the contract's load-bearing half HERE is
explicit argv (parse_args(argv) instead of the sys.argv read): an
in-process call must not inherit the caller's command line.

Four shell cases grade main() over a LOOPBACK http.server that answers
every CHECKS path with a status that path EXPECTS -- real HTTP, real
sockets, no DNS, no TLS, no external network, with the module's real
1.5s pacing kept: all-configured reads "deployment COMPLETE" rc 0; one
route 404 reads "INCOMPLETE: 1 route(s) absent" rc 1; a 503 health is
named as a rollout rather than reported broken; an unexpected 500 reads
"deployment BROKEN" rc 1. The verdict chain (ok / MISSING / UNEXPECTED /
TRANSPORT -> complete/incomplete/broken) is now graded END to END
through main, where before only probe()/classify() were pinned.

Measured kill, captured honestly: the predicted parse_args recursion
did NOT fire -- the probe process's own argv holds no --self-test, so
the argv-dropping main probed the REAL deployment on S1 (paced
1.5s-per-probe read-only HTTP, exactly what a live run does) and passed,
then was killed at S2, which demands the fixture's single 404 against
the real tree's COMPLETE. The probe is read-only HTTP against the
production deployment; the S2 kill is the fixture-vs-world mismatch,
the same arithmetic every other round's kill uses.

Honest limits: the THROTTLE arm (403 with a 200 expectation, the 8s
retry, the INCONCLUSIVE verdict) is pure-pinned in classify/probe but
has no loopback main() case -- adding one costs a real 8s sleep per
rung; the multi-base repeatable --base arm (both compiled origins) is
graded only in the default path live, not on the loopback; the 302
oauth probes are graded as one status inside the all-configured
fixture, not per-redirect-code. Live capture this round: deployment
COMPLETE: every ADR #54 route answers, sync is reachable. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on
the foreign todo.md (r174) and verify-core-size RED on the ADR-59 +64
(r181), both awaiting their owning lanes.

### Round 207 (2026-11-09) -- badge text-path tool gains its first self-test, on a font built in-process

The r166..r206 contract applied to the SVG badge generator in its
no-checkout form (like r206): the tool's evidence is the caller's font
file and geometry on argv, it reads no repository path, so there is no
root to redirect -- root is accepted by signature and ignored. The
load-bearing half HERE is explicit argv PLUS a real usage refusal: main
used to die on sys.argv[1:6] with a bare ValueError/IndexError and no
message; it now refuses rc 2 with "got N argument(s)" and a second rc 2
for non-numeric geometry.

Six shell cases grade main() against a fixture font BUILT with
fontTools inside the tempdir (upem 1000, glyph A advance 600, glyph B
advance 500, triangle contours) -- no system font, no checkout file: a
valid call renders rc 0 with ink in `d` and advance exactly 7.2;
tracking widens BETWEEN glyphs only -- a single glyph's trailing
tracking is exactly the final letter-space that is not ink (the
ladder's author got this wrong first and the tool was right: the
one-glyph-with-tracking case expects 7.2, and an "AB" case expects 7.2
+ 2 + 6.0 = 15.2, arithmetic the first draft also botched by a factor
of ten before the printed path proved it); a missing glyph refuses
naming the character; short argv refuses rc 2 with the count;
non-numeric size refuses rc 2.

Measured kill: the argv-dropping main re-reads sys.argv (still holding
--self-test) and dies unpacking -- killed on the first rung; no network,
no checkout file. Capture: the tool had NO self-test at all before this
round -- wired-count impact lands in the next wired sweep.

Honest limits: the VARIABLE-font arm (fvar present -> instantiate at
wght) is graded by reading only -- building a variable fixture font
needs fontTools.varLib, deferred as its own question; the .notdef glyph
is present but never rendered; multi-glyph label coverage beyond "AB"
is not exercised (kerning is not read by this tool by design -- hmtx
only). Docker daemon still down (probed r159): the E2E / llvm-cov /
nextest-junit receipts remain the standing PG-gated gap. The
root-policy gate remains RED on the foreign todo.md (r174) and
verify-core-size RED on the ADR-59 +64 (r181), both awaiting their
owning lanes.

### Round 208 (2026-11-09) -- the heaviest gate joins the arc: ipc-parity's five evidence sources under one root

The r166..r207 contract applied to the IPC parity gate, the largest
checker in scripts/ (~5,300 lines, 28-case in-memory self-test, 198
assertions). Root redirects EVERY evidence source together -- the
principle the arc started with, now load-bearing in a file where the
sources number five: the seven UI scan trees, both shell lib.rs files,
the dev-mock tree, the allowlist file, AND the shared schema module the
allowlist is validated against (allowlist_schema(root), cache already
keyed by path). parse_args(argv) per the arc's explicit-argv rule; the
three writer flags land their fixture's allowlist, not this checkout's
(write_allowlist_payload gains a target path; update_allowlist re-reads
under the same root, so the drift refusal still compares like against
like).

Seven shell cases over a miniature of the real layout (both shells, a
ui/src tree, a dev-mock tree, the schema module copied from this
checkout, a four-section allowlist): an unregistered UI invoke FAILs
rc 1 naming the command; parity-clean passes rc 0; a registered name
still carried in the allowlist reads stale rc 1; --write-allowlist
lands the measured gap in BOTH fixture shell sections and the
post-condition is read back INSIDE the tree; an absent allowlist
refuses rc 2; a missing shell lib refuses rc 2; and the schema module
itself -- evidence the previous rounds never had -- refuses rc 2 in
words when absent under the contract root.

The threading found one live coupling the arc's rule predicted: the
28-case self-test's drift harness swaps in a ZERO-ARG read_allowlist_text
stub, so the parameterized load_allowlist must call it with no arguments
on the module-default path -- passing the resolved path positionally
overwrote the stub's captured default and the drift case died twice
(Path, then None, as the JSON document) before the zero-arg call on
root-is-None was restored. A parameterization that changes a stub's
calling convention is a behavioral change, not a refactor.

Measured kill: the root-dropping main sweeps THIS checkout -- clean, no
beta -- on rung 1, which demands a beta gap the real tree cannot
produce; killed on the first rung; the probe is read-only. Capture:
IPC parity: OK, live.

Honest limits: the shell_blind direction (a cross-shell branching file)
and the scoped_orphans direction are pure-pinned in the 28-case suite
and have no fixture-tree rung -- both need a fixture with a _scoped
command and a shell-branching call site, deferred as one piece; the
dev-mock fixture is a one-file router with no extracted module and no
alias pass, so the moved-code and alias-pass-absent regressions stay
graded only by the in-memory suite; the gate NEXT DOOR
(verify-scoped-reads.py) reads the same allowlist through its own
--allowlist flag and is not parameterized this round. Docker daemon
still down (probed r159): the E2E / llvm-cov / nextest-junit receipts
remain the standing PG-gated gap. The root-policy gate remains RED on
the foreign todo.md (r174) and verify-core-size RED on the ADR-59 +64
(r181), both awaiting their owning lanes.

### Round 209 (2026-11-09) -- the leg parameterized first, then the tool on top: retire-legacy-commands under the contract

The tool deferred since the arc began because its evidence flows
through a leg is now itself parameterized: main(argv=None, root=None)
in scripts/retire-legacy-commands.py, with the leg call sites threaded
-- vip.extract_ui_commands(root), vip.read_allowlist_text(al_path under
the root), the shell lib, the module file, git_dirty's repo, and the
todo-*.md work orders the decision gate reads. The arc's ordering claim
("a tool whose evidence flows through a leg is HALF-rooted unless the
leg takes the same root") is now literally load-bearing: r208's
parameterization of verify-ipc-parity is the only reason this round was
possible. The leg module still loads from this checkout -- its CODE is
infrastructure, not evidence.

Seven shell cases over a miniature shell tree (registered alpha, four
dead fns, a surviving scoped twin, the allowlist, no git repo so the
dirty check reads clean): a dry run plans the retirements rc 0; a
fully-registered module reads nothing to retire; --apply verifies on
disk with the post-condition read back INSIDE the tree -- dead fns
absent, the surviving twin's doc rewritten in the dead fn's own words
("resolved from a session token. ADR #7."), the registered fn intact;
a path mention stops --apply rc 2; a work-order-named candidate stops
--apply rc 2; a missing module refuses rc 2; --only naming a
non-candidate refuses to guess rc 2.

The ladder earned its keep before it was green, twice. First, the
twin-rewrite loop's own local -- base = raw[0].upper() + ... -- silently
clobbered the contract root the new main carries in the same name, and
the VERIFIED print tripped on a string ("not in the subpath of 'Dead two
does another thing'"): the exact shadowing family the tool's own
comments document from 2026-09-16 (stale lib_path, loop-bound text),
re-created by the parameterization itself and caught by the fixture
before commit. Renamed to doc_base. Second, rung 4 exposed a LIVE
detection gap, not a harness artifact: path_refs' lookbehind
(?<![\w:]) rejected a COLON before the name, so a qualified path
mention -- commands::sales::dead_two, the exact form a handler-path
take uses -- was invisible, and the tool called the name uncalled on
evidence that was on disk. Fixed to reject only a word-char prefix
(?<!\w); the refusal direction only widens.

Measured kill: the root-dropping main asks THIS checkout for module
ladder_probe, which exists only in the fixture -- abort rc 2
("no such module ...ladder_probe.rs") at rung 1, killed on the first
rung; the probe is read-only. Live dry run on the real tree unchanged:
"nothing to retire in offline.rs: 9 command fns, all registered,
UI-named, or called".

Honest limits: the residue (stale-prose) scan is exercised only by its
absence in the fixture -- no rung carries a hand-written comment naming
a retired fn, so the residue REPORT arm stays graded only by the real
runs recorded in this register; the bare-English-prose abort and the
overlap-spans abort have no rung; the gate's widening (path_refs) is
not separately measured against the real tree -- the real dry run still
reads "nothing to retire", which shows no NEW refusal fires today, not
that none ever could. Docker daemon still down (probed r159): the E2E /
llvm-cov / nextest-junit receipts remain the standing PG-gated gap.
Root-policy RED on the foreign todo.md (r174) and verify-core-size RED
on the ADR-59 +64 (r181), both awaiting their owning lanes.

### Round 210 (2026-11-09) -- the retire shell's declared limits, graded: residue report, bare prose, colliding spans

The three arms r209's honest-limits paragraph named as rung-less are
now rungs. Rung 8: a hand-written comment in ANOTHER module naming a
candidate is REPORTED, not refused -- "stale prose naming a retired fn,
1 line(s)" with the file and line -- and the run still exits 0, because
the report is a census, not a verdict. Rung 9: a surviving line that
reads as an English sentence without a /// marker aborts rc 2 BEFORE
the write, with the post-condition read back inside the tree -- the
file still carries the fn the apply was about to delete. Rung 10: a
command fn defined inside another command fn's body makes the two
deletion spans collide, and the tool refuses to guess which lines to
delete -- rc 2, file unchanged.

Rung 10's first draft taught the fixture author the tool's own
vocabulary: command_fns_in sees ATTRIBUTE-bearing fns, so a nested
helper without #[tauri::command] is invisible to the candidate set --
not a gap in the tool (an unattributed nested fn generates no IPC
command and is out of this gate's brief) but a fact about what "command
fn" means here. The graded shape is two ATTRIBUTED fns whose spans
collide, which is the real hazard: span_of stops at the first
column-zero-brace line, so the nested fn's own brace ends its parent's
span mid-body, and the overlap check is what stands between that shape
and a write that deletes the wrong lines.

Rungs 9 and 10 both assert the refusal PRECEDES the write by reading
the file back -- the same post-condition shape r209's rung 3 uses on
the success path, now on two refusal paths.

Measured kill re-confirmed on the grown ladder: the root-dropping main
still aborts rc 2 on the real checkout's missing ladder_probe.rs at
rung 1. Live dry run unchanged: "nothing to retire in offline.rs: 9
command fns, all registered, UI-named, or called". Ladder now 10 cases;
the shell ladder total across the arc's tools stands at 5+4+6+7+10.

Honest limits: the residue arm is graded on the REPORT line only -- the
40-line cap and the "... and N more" tail are ungraded; the twin-doc
rewrite arm is graded on one surviving twin, not on the desktop's
"(ADR #7)" spelling the matcher also accepts; and the dirty-file
refusal (git_dirty) is graded only by its ABSENCE -- no rung runs the
tool inside a real git repo with a dirty module, because the fixture
trees are deliberately git-less, so the refusal's live direction rests
on the recorded real-tree refusals. Docker daemon still down (probed
r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
Root-policy RED on the foreign todo.md (r174); core-size RED on the
ADR-59 +64 (r181) -- both await their owning lanes.

### Round 211 (2026-11-09) -- the gate next door takes the contract: scoped-reads root and six shell rungs

The thread r208 named twice as "the gate NEXT DOOR ... is not
parameterized this round" is closed. scripts/verify-scoped-reads.py --
the third reader of scripts/ipc-parity-allowlist.json -- now carries
main(argv=None, root=None): root threads through the SAME
resolve_repo_flag validator --repo uses, so a wrong root is refused by
the same handler, the same "error:" voice and the same exit 2, not by
a new branch; the named tree still grades against ITS OWN policy copy
unless --allowlist says otherwise. The r208 gap is named in the code
where it was closed: the contract root is the explicit-parameter form
of --repo, and both seams resolve inside the try, ahead of the walk.

The ladder adds six rungs driven with EMPTY argv -- the tree is named
by the parameter, which is exactly the seam being graded. Rung 1 is
the killing rung: a bare call of a fixture-only command, rc 1, the
verdict naming the command and the file:line. Rungs 3-6 grade the four
refusal arms at the refusal code: allowlist missing, allowlist a
top-level list, ui/src absent WITH a name to grade, and the api layer
absent. Measured kill: the root-dropping main (probe211.py) grades the
checkout's own desktop section -- clean today at rc 0 -- where the
fixture run returns 1.

One measured surprise changed rung 5's design: with an EMPTY desktop
section and no ui/src at all, the run returns 0 -- the corpus guard is
only reached when there is something to grade. That is not a defect
(there is genuinely nothing to grade, and the section-empty early
return predates the root seam) but it is a fact a fixture author meets
on the first draft: the corpus refusal rung needs a non-empty section,
and the rung comment records why.

Needle honesty: the rung-1 verdict sentence is "FAIL: 1 call site(s)
of commands the graded shell does not register, with no guard pattern
matched in the window" -- not the "FAIL: N unguarded ambient IPC
call(s)" phrasing the module docstring uses for the concept. The
docstring names the idea, main() names the sentence; the ladder pins
the sentence, read off measured output before pinning.

Honest limits: the ungraded-shell line (case 39) and the clearance
ratio (case 38) are graded by their existing in-process cases, not by
ladder rungs; the --shell flag's own arms ride on cases 11-12 and no
ladder rung names a second shell; the retry window (50 attempts, 1 ms)
is graded by its simulated-denial cases, and no ladder rung holds the
file busy. The root seam grades the named tree's own policy copy by
construction, but no rung asserts the surfaces line's exact "how"
clause for a root-named tree. Docker daemon still down (probed r159):
E2E / llvm-cov / nextest-junit receipts remain PG-gated. Root-policy
RED on the foreign todo.md (r174); core-size RED on the ADR-59 +64
(r181) -- both await their owning lanes.

### Round 212 (2026-11-09) -- scoped-reads ladder to eight: the how-clause and the second shell

The two arms r211's honest-limits paragraph named as riding on
in-process cases instead of rungs now have rungs. Rung 7 pins the
surfaces line's how-clause for a root-named tree: "the contract root
default (the named tree's own copy)" -- the sentence that tells the
operator WHICH policy copy graded the tree, the exact sentence whose
absence r211 declined to pin. Rung 8 is the second-shell run: --shell
tablet on a fixture whose tablet section carries the unguarded call --
the verdict names [tablet], the coverage ratio reads "(tablet 1 of
1)", and the ungraded-visibility line states desktop's count ("desktop:
0 unguarded call site(s)") without scoring it -- case 39's
stated-never-scored contract, now graded on a fixture through the root
parameter instead of only in-process against the checkout.

Both rungs run with --shell or with nothing, never --repo: the tree is
named by the parameter on every one of the eight rungs, which is the
seam under test.

Live re-measured while grading: --shell tablet on the checkout prints
"clean for tablet." at exit 0 (the r208 corrected note's status,
re-measured today), and the kill-proof probe re-confirms: the
root-dropping main returns 0 where the fixture run returns 1.

Honest limits: rung 8 pins desktop's visibility line only on the 0
shape -- a fixture whose SKIPPED section is red is not graded (the
line says the same sentence either way by construction, but no rung
proves it); the how-clause for an EXPLICIT --allowlist beside a
contract root is ungraded (the flag still wins by code reading, not by
a rung); and the ladder still holds no busy-file rung for the 50-attempt
retry window. Docker daemon still down (probed r159): E2E / llvm-cov /
nextest-junit receipts remain PG-gated. Root-policy RED on the foreign
todo.md (r174); core-size RED on the ADR-59 +64 (r181) -- both await
their owning lanes.

### Round 213 (2026-11-09) -- scoped-reads to ten rungs: the flag wins by outcome, a red section is stated not scored

Rungs 9 and 10 close the two rung-less arms r212 declared. Rung 9
grades "an explicit --allowlist still wins" BY OUTCOME: one fixture,
two copies of the policy, run twice through the root parameter. The
tree's own copy names the UNGUARDED command, so grading it fails rc 1;
the flag's copy names only the GUARDED one, so the flag run passes rc
0, and the surfaces line names the flag's file. The first draft had
the flip backwards -- it assumed the allowlist EXEMPTS commands, when
the docstring says the opposite: the file lists the commands a shell
does not register, and listing one is what makes the gate AUDIT its
call sites. An empty flag section also cannot carry the rung: it hits
the empty-section early return r211 measured, which returns 0 before
any walk. Both facts are written where the rung reads them.

Rung 10 grades the skipped-section-red shape: --shell tablet on a
fixture whose tablet command is guarded (clean, rc 0) while the
UNGRADED desktop section holds an unguarded call. The visibility line
states it -- "desktop: 1 unguarded call site(s) across 1 file(s) and
1 command(s), 0 cleared" -- and the exit code stays 0. Case 39's
stated-never-scored contract, now through the root seam on a fixture
whose red is manufactured rather than the checkout's.

Ladder: 10 rungs, every one naming the tree by the root parameter.
Measured kill re-confirmed (probe211: root-dropping main returns 0
where the fixture returns 1); live bare run re-measured: "clean for
desktop." at exit 0 over 669 files.

Honest limits: rung 9 proves precedence with one outcome pair, not
with every flag/root combination (a flag naming a MISSING file beside
a root is the resolve_allowlist refusal path and rides on cases 1 of
the aiming group); rung 10's visibility count is asserted on the 1
shape only, and the tool's independent re-audit of the skipped section
is trusted from case 39's cross-check rather than re-pinned here. The
retire tool's residue 40-line cap, desktop twin-doc spelling, and
git_dirty live-repo refusal remain ungraded from r210's limits. Docker
daemon still down (probed r159): E2E / llvm-cov / nextest-junit
receipts remain PG-gated. Root-policy RED on the foreign todo.md
(r174); core-size RED on the ADR-59 +64 (r181) -- both await their
owning lanes.

### Round 214 (2026-11-09) -- the retire ladder to thirteen: residue cap, desktop twin idiom, a LIVE dirty refusal

The three arms r210's honest-limits paragraph named are now rungs.
Rung 11 grades the DESKTOP twin idiom -- "Scoped variant of \`x\`
(ADR #7)." -- against the same rewrite the tablet spelling rides: the
count line reads "twin doc lines rewritten: 1 (of 1 retired fns)" and
the applied file carries the dead fn's own prose resolved from a
session token. Rung 12 grades the residue REPORT's 40-line cap: 41
planted comment lines naming a candidate print 40 entries and a
"... and 1 more" tail, with the count line saying 41 -- the census is
capped, the number is not. Rung 13 grades the dirty-file refusal LIVE:
the fixture is itself a git repository (git init + commit inside the
tempdir), the module is modified after the commit, and --apply refuses
rc 2 -- "is dirty in another lane" -- before computing any range. The
r210 limit said the refusal was graded only by its ABSENCE because the
fixtures were deliberately git-less; one rung now makes a fixture that
is not.

One measured needle: the twin-doc rewrite prints "Dead one does a
thing resolved from a session token. ADR #7." -- the harvest strips
the twin line's trailing period, so the first draft's needle (written
from the source's f-string, with the period kept) missed. The needle
is pinned to the measured sentence and the rung comment says not to
"fix" it back to what the source suggests -- the same
measured-then-pinned rule r211's verdict sentence followed.

Ladder: 13 rungs, killing rung still first, and the measured kill
re-confirmed (root-dropping main aborts on the checkout's missing
ladder_probe.rs). Live dry run unchanged: "nothing to retire in
offline.rs: 9 command fns, all registered, UI-named, or called".

Honest limits: rung 13 exercises the dirty refusal on the fixture's
own fresh repository, not on THIS checkout's -- the recorded real-tree
refusals remain the only evidence about this repo's own lanes, and a
rung that dirtied a real file here would be the exact cross-lane
hazard the check exists to prevent; the "... and N more" tail is
graded at 41 lines only, not at a deeper count; and the desktop-idiom
rung grades one rewritten line where the real batch rewrote six. The
scoped-reads ladder's r213 limits stand. Docker daemon still down
(probed r159): E2E / llvm-cov / nextest-junit receipts remain
PG-gated. Root-policy RED on the foreign todo.md (r174); core-size RED
on the ADR-59 +64 (r181) -- both await their owning lanes.

### Round 215 (2026-11-09) -- the r166 contract reaches the cheapest gate: verify-shell-syntax

main() grew the contract -- main(argv=None, root=None) -- and the
parameter moves every evidence source together: targets() runs
git ls-files against the root and walks it in the fallback, check()
resolves its repo-relative script path and cwd from the same base, and
the PARSE ERROR print derives its root-relative name from it too. One
base, so no rung can pass while grading the wrong tree. The self-test
now chains the new shell ladder (4 rungs) after its 15 cases.

The ladder's rungs: a fixture parse error fails rc 1 with the file
named root-relative (the killing rung); a clean fixture counts its one
entry point at rc 0; a BROKEN .githooks/*.sample is excluded by name
-- documentation of a hook the repo does not run, exactly the scope
rule the docstring argues, now graded through a fixture where the
sample really is broken; and a bash-only array literal parses under
its own shebang, so a bash-shebang file is not reported against
/bin/sh.

Two things the ladder grades by accident of design, on purpose: a
fixture is deliberately repo-less, so every rung rides the FILESYSTEM
FALLBACK of targets() -- the branch the 2026-09-29 edit deleted
unnoticed (the VENDORED tuple gone with it), which only a deliberate
exercise caught; and the killing rung's kill was re-proven live
(probe215: root-dropping main grades the checkout, 65 files parse, rc
0, where the fixture returns 1 -- "KILL CONFIRMED"). The git path of
targets() is graded only by the live run on this checkout, which read
"OK -- 65 shell entry point(s) parse" at exit 0.

Honest limits: a fixture with ZERO shell files vacuously passes ("0
shell entry point(s) parse", rc 0) -- that is this gate's documented
exit contract (0 all parse), not a corpus refusal like scoped-reads';
the ladder does not grade a parser-spawn failure (rc 2 "could not run
sh"), which needs a PATH the ladder cannot safely manufacture on this
host; and the shebang-honouring rung proves bash is picked, not that a
BAD bash diagnostic survives _looks_like_parse_output's retry. The
scoped-reads (r213) and retire (r214) limits stand. Docker daemon
still down (probed r159): E2E / llvm-cov / nextest-junit receipts
remain PG-gated. Root-policy RED on the foreign todo.md (r174);
core-size RED on the ADR-59 +64 (r181) -- both await their owning
lanes.

### Round 216 (2026-11-09) -- state-closure joins the root contract; --json severity is --strict's job

check-state-closure-after-await.py's main() grew the r166 contract --
main(argv=None, root=None) -- and the parameter moves the walk base and
the printed file paths together: run_scan(root) walks the fixture,
scan_file(path, root) names findings fixture-relative, and the
empty-corpus refusal names the root it actually swept. The corpus floor
itself is r-era work (2026-11-06, measured alongside settled-read-copies
and scoped-reads); what it lacked was the seam -- run_scan read the
module-level SCAN_ROOT no matter what the caller passed, so a fixture
could only be graded by monkey-patching the module.

The ladder is 4 rungs through main(argv, root): the killing rung puts
the exact round-201 split-form defect in a fixture-only PosScreen.tsx
(--strict, rc 1, named "app/PosScreen.tsx"; the root-dropping main
scans this checkout, reads clean, rc 0 -- probe216 re-proven live,
"KILL CONFIRMED"); the awaited-value shape stays 0 candidates under
--strict; --json --strict carries the finding machine-readably; and
the DEFAULT run reports the candidate and exits 0 -- a candidate is a
candidate, not a gate failure, and that contract rides the root too.

A MEASURED SURPRISE, pinned in rung 3's comment: --json ALONE exits 0
even on a finding. The json branch prints and falls through to
verdict(), which without --strict returns 0 -- unlike
verify-settled-read-copies.py, whose json branch returns 1 on findings
itself. The first draft of rung 3 asserted the settled-read-copies
behavior and the fixture measured it wrong. The two tools' json
severity contracts differ, and now the difference is written where the
next reader will trip over it.

Live run unchanged: "0 candidates in ui/src (730 file(s) read)" at
exit 0. Self-test now reads "all 5 detector cases + 6 verdict cases
pass" plus the 4-rung ladder.

Honest limits: the ladder grades the split form (c) and the single-line
form (a) only through rung 1's fixture, which uses the split form -- no
rung puts a single-line defect in a fixture and expects the same rc 1
(the detector cases in the pre-existing self-test grade (a) on source
text, not through the root seam); the custom-hook destructure collector
is graded only by the live tree's silence, not by a fixture naming
usePosHeldCarts; and the empty-corpus refusal is graded here only at
scanned == 0 via the verdict table, not through a root whose walk finds
nothing. The scoped-reads (r213) and retire (r214) limits stand. Docker
daemon still down (probed r159): E2E / llvm-cov / nextest-junit
receipts remain PG-gated. Root-policy RED on the foreign todo.md
(r174); core-size RED on the ADR-59 +64 (r181) -- both await their
owning lanes.

### Round 217 (2026-11-09) -- fluent-dynamic-families: the seam kwarg, and rungs generated FROM the live table

verify-fluent-dynamic-families.py already carried half the arc
contract -- a positional root flag, --self-test that reads no file, and
the 2026-09-29 refusal family (zero bundles, zero ids, empty family
list). What it lacked was the PROGRAMMATIC seam: main(argv) was
positional-only, and the self-test drove the helpers (read_keys,
family_findings, gap_count, vacuous_reason) but never main() itself, so
the wiring between "the cases pass" and "the gate runs" was ungraded.
main() is now main(argv=None, root=None) with the scoped-reads
precedence -- positional flag, then kwarg, then the script's own tree.

The ladder is 5 rungs, and its fixtures are GENERATED from the live
FAMILIES table: a bundle holding every id the table can build is the
clean case, and dropping one id from EN is exactly one named gap. That
generation is the point -- a hand-written fixture goes stale the day a
family is added or removed (the "setup feature label" deletion taught
that), while a fixture derived from the table tracks it. Rung 1 is the
killing rung (EN missing analytics-month-jan, rc 1, named; probe217
re-proven live -- the seam-dropping main grades the checkout's complete
bundles at rc 0, "KILL CONFIRMED"); rung 2 is the complete-bundle clean;
rungs 3-4 grade BOTH empty-set refusals through the seam (zero FILES,
and files that yield ZERO EN ids -- the case the zero-file guard alone
would pass clean over nothing); rung 5 grades the precedence: the
positional flag names a refusal tree, the kwarg a complete one, and the
refusal tree's verdict comes back.

Rung 5's first draft "failed" at rc 0 -- because the draft handed the
FLAG a complete tree, the flag won, and correctly graded a clean
bundle. The precedence was never broken; the fixture was. Measured,
then pinned, with the draft's mistake recorded in the rung comment --
the same rule as r214's harvest-period needle and r216's --json
severity.

Self-test now reads "SELF-TEST OK (32 cases, one scratch tree removed)"
plus the 5-rung ladder; live run unchanged: "0 bounded family/families
with gaps." at exit 0.

Honest limits: the empty-FAMILIES refusal stays unreachable through the
seam (main always compares the module's own table) and is graded only on
the helper directly (R7) -- a rung for it would need a seam that does
not exist; the fixture generation assumes every family id is unique
across the table (true today; a duplicate would make the clean fixture
double-define a key, which Fluent tolerates but the count would not);
and the UNBOUNDED exemption report is graded on live tables, not on a
fixture whose exempt ids exist. The scoped-reads (r213), retire (r214),
and state-closure (r216) limits stand. Docker daemon still down (probed
r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
Root-policy RED on the foreign todo.md (r174); core-size RED on the
ADR-59 +64 (r181) -- both await their owning lanes.

### Round 218 (2026-11-09) -- scratch-leaks joins the contract: the budget file moves WITH the root

check-scratch-leaks.py reads TWO evidence sources -- source under the
SCAN_ROOT names, and scripts/scratch-leak-budget.json -- and until this
round both were module globals. main() is now
main(argv=None, root=None), and the root moves BOTH together (the r213
rule, stated where the fixture teaches it): scan(tree) hangs every
SCAN_ROOT under the fixture and reports fixture-relative paths,
find_dropped_guards(tree) walks the fixture, and the budget lookup and
--update WRITE land in the fixture's scripts/ directory. That last one
matters most: --update is a WRITE tool, and rung 5 proves the rewrite
hits the fixture's budget while the real
scripts/scratch-leak-budget.json is byte-identical before and after --
a budget rewrite that escaped a fixture would be the cross-tree write
the whole seam exists to prevent.

The ladder is 5 rungs: the killing rung (one unguarded call against a
fixture budget of 0 -- the root-dropping main scans the checkout
against the real budget, clean, rc 0; probe218 re-proven live, "KILL
CONFIRMED"), the same file within a budget of 1 (the budget is a
committed allowance, not a pass over nothing), the dropped-guard shape
found in the fixture even with a clean budget (rc 1, named
fixture-relative), a fixture WITHOUT its own budget file refusing rc 2
(the lookup moved with the root, so a fixture cannot read the real
one), and the --update write-scoping proof.

Rung 3's first fixture did not trip the detector: it wrapped the path
in a local struct constructor, S(...), while find_dropped_guards hunts
the EXACT textual shapes -- Self(name.path()) or
return name.path().to_path_buf -- that the 2026-10-23 recovery-test
defect actually had. The fixture now carries the return form, with the
shape noted in the rung comment; the detector's textuality is a limit,
not a bug (a dataflow analysis is the alternative the docstring
already rules out on cost).

Self-test reads "SELF-TEST OK (4 cases; the last two read the real
tree)" plus the 5-rung ladder; live run unchanged: "OK: no file
exceeds its unguarded-site budget" at exit 0.

Honest limits: the per-file budget caps COUNTS, not correctness -- a
file with 3 budgeted unguarded sites still leaks 3 directories per
run, by the gate's own design; rung 5's byte-identity check covers the
real budget file only, not the real tree (the fixture scan cannot
write to the real tree, and proving it would require running --update
here, which is exactly the write the rung exists to contain); and the
REMOVAL_RE exemption stays coarse by design. The scoped-reads (r213),
retire (r214), state-closure (r216), and fluent-families (r217) limits
stand. Docker daemon still down (probed r159): E2E / llvm-cov /
nextest-junit receipts remain PG-gated. Root-policy RED on the foreign
todo.md (r174); core-size RED on the ADR-59 +64 (r181) -- both await
their owning lanes.

### Round 219 (2026-11-09) -- shadow-copies: both passes move with the root, and rung 4 caught the draft leaving one behind

verify-test-shadow-copies.py ran on module globals -- TEST_DIR, PROD_DIRS
-- with a self-test that monkey-patched them. main() is now
main(argv=None, root=None), and root moves EVERY evidence source: the
production walk (collect_prod/collect_prod_consts take the resolved
dir list), both test-file passes, and every path printed in findings
(rel to the graded root, so a fixture's verdict names fixture files).
The monkey-patch contract is preserved -- the seam overrides only when
root is given, so the existing 7 self-test cases run unchanged.

The rung that mattered: rung 4 (a same-value const copy) failed in the
FIRST draft at rc 0 with "shadows=0" -- because the draft re-pointed
the FUNCTION pass to the fixture but left the CONST pass iterating the
TEST_DIR global, so the fixture's const copy was invisible while the
REAL checkout's tests were silently the ones being scanned. That is
the exact all-evidence-sources-together bug this arc's seam exists to
make visible, caught live by its own ladder. The fix comment names the
rule: both passes move with the root or neither does.

The ladder is 5 rungs on the self-test's own proven computeTax body
(similarity 1.000 as a byte copy -- the ladder grades the plumbing,
not the threshold): the killing rung (rc 1, "1 shadow copy", both
paths fixture-relative; probe219 re-proven live, "KILL CONFIRMED" --
the seam-dropping main scans the checkout at rc 0), the import
exemption (same-named local with a real import reads OK rc 0), --json
(RETURNING its verdict rc 1 with a parseable fixture-relative payload
-- pinned in the rung comment as DELIBERATELY DIFFERENT from
check-state-closure-after-await's json branch, which falls through to
--strict; the two must never be silently "aligned"), the const pass
(exact value equality, no similarity, with a benign non-colliding
function in the fixture because examined==0 refuses before any const
prints), and the missing __tests__ dir refusal rc 2.

Also: the module docstring carried its "WHAT IT DELIBERATELY DOES NOT
DO" section TWICE, byte-identical (verified equal before deleting the
second copy) -- a copy-paste relic, and a small irony in a gate whose
entire subject is duplicated copies.

Self-test reads "SELF-TEST: PASS" plus the 5-rung ladder; live run
unchanged: "verify-test-shadow-copies: OK" at exit 0.

Honest limits: the seam grades the plumbing, not the threshold (the
0.50 gap is the docstring's measured derivation, untouched here); the
known blind spots stand (renamed copies, unnamed expressions); and a
fixture whose test file has NO functions still refuses EMPTY
POPULATION before the const pass can speak -- the rung-4 fixture's
benign helper documents the shape, but a test file that is const-only
by design has no rung. The scoped-reads (r213), retire (r214),
state-closure (r216), fluent-families (r217), and scratch-leaks (r218)
limits stand. Docker daemon still down (probed r159): E2E / llvm-cov /
nextest-junit receipts remain PG-gated. Root-policy RED on the foreign
todo.md (r174); core-size RED on the ADR-59 +64 (r181) -- both await
their owning lanes.

### Round 220 (2026-11-09) -- chokepoints: fixture GIT repositories, range diffs included

check-chokepoints.py already took main(argv), and its evidence layer
(collect_diff, evaluate, run_gate) already took root as a parameter --
the seam was one branch wide: main(argv=None, root=None) with
base = repo_root() if root is None else abspath(root). The interesting
part is what the FIXTURES had to be: this gate's evidence is a git
DIFF, so its ladder is the arc's first whose fixtures are real scratch
WORK TREES -- git init, an --allow-empty HEAD commit (working-tree
mode diffs against HEAD, which does not exist before the first commit
and refuses), then untracked files for the working-tree read or
committed ones for --range. Rung 5 grades --range HEAD~1..HEAD against
the fixture's own history: the git base moves with the root, not just
the working-tree read -- the same "every evidence source together"
rule as r218's budget file, applied to the VCS instead of the
filesystem.

Five rungs: the killing rung (an unaccompanied command file,
--strict, rc 1, both ipc-command and census-pin named; probe220
re-proven live -- the seam-dropping main grades the checkout, quiet,
rc 0, "KILL CONFIRMED"), the same command WITH its companions reading
complete rc 0, --ack census-pin accepting exactly that rule
("1 rule(s) need a companion" remains), an off-surface website file
staying quiet even under --strict, and the range-mode proof. Rung 2
incidentally grades that a gate which cannot run in the fixture
(verify-ipc-parity.py does not exist there) reports SKIPPED instead of
failing the run -- the report-only design the docstring states.

Two fixture bugs caught before the first green run, both instructive:
the writer handed line LISTS (the self-test's own dict shape) to
write(), and the c2 commit command was assembled with a [:-1] slice
that dropped -m, sending git to an editor it cannot open in a ladder.
Both fixed; neither touched the tool's logic.

Self-test reads "self-test: PASS" plus the 5-rung ladder; live run
unchanged at exit 0 ("working tree vs HEAD", quiet at commit time).

Honest limits: the killing probe depends on the checkout being quiet
at probe time -- if another lane's uncommitted change left a
chokepoint incomplete, the mutant's rc would equal the fixture's and
the probe would fail LOUDLY rather than grade wrong (the assertion is
mut_rc != 1, not == 0); gate VERDICTS inside a fixture are only ever
SKIPPED (no gate command exists in a scratch tree), so the
gate-ran-and-failed branch is graded nowhere -- it is report-only by
design and never touches the exit code; and the fixture repos carry
the minimum two commits, so merge-base semantics of more complex
ranges are ungraded. The scoped-reads (r213), retire (r214),
state-closure (r216), fluent-families (r217), scratch-leaks (r218),
and shadow-copies (r219) limits stand. Docker daemon still down
(probed r159): E2E / llvm-cov / nextest-junit receipts remain
PG-gated. Root-policy RED on the foreign todo.md (r174); core-size RED
on the ADR-59 +64 (r181) -- both await their owning lanes.

### Round 221 (2026-11-09) -- reentry-guards: a report-only gate joins the seam, and its kill is output-keyed

check-reentry-guards.py ran on two globals (ROOT, SCAN_ROOT) and
main() took no argv. main() is now main(argv=None, root=None):
scan_file(path, root=ROOT) reports paths relative to the graded tree,
the walk root is resolved under the fixture, and a MISSING walk root
now refuses rc 2 ("no source directory at ... -- nothing examined")
instead of reading as a vacuous clean pass -- the same empty-corpus
hole state-closure fixed, in a gate whose whole product is a list.

The round's real finding is in probe221's docstring: the kill is
OUTPUT-keyed because this checkout itself carries one candidate (the
known report-only RED) -- so under --strict a root-dropping main ALSO
exits 1 and no rc assertion can see the seam. The probe instead pins
the identity of the evidence: the true run's report must NAME
ui/src/screens/PosScreen.tsx and the mutant's must NOT. A probe that
cannot distinguish rc values must distinguish provenance, or it
proves nothing.

The ladder is 5 rungs on the self-test's own proven handler shape:
the killing rung (fixture candidate rc 1 under --strict, named
fixture-relatively), the ref-guarded twin reading clean rc 0, the
REPORT-ONLY exit contract pinned (findings never fail a report-mode
run -- "CANDIDATE, not a defect" with rc 0), the missing-walk-root
refusal rc 2, and two-file aggregation (count 2, each file its own
line). Rung 4's first draft parked its decoy file at
ui/src/features/Other.tsx -- which CREATED the walk root it was
supposed to omit and read rc 0 with a finding; the fixture had built
the thing it was refusing. Moved outside ui/src, with the draft's
error recorded in the rung comment.

Self-test reads "self-test: all 4 cases pass" plus the 5-rung ladder;
live run unchanged: "1 write handler(s) whose only guard is a state
flag." at exit 0, report-only.

Honest limits: the tool's own docstring holds -- it is a heuristic
over text, it misses guards written as anything but <name>Ref.current,
and its one live candidate stays a CANDIDATE, owner's call; the rc-2
refusal is new exit behavior (previously a missing tree read clean)
and is documented in the message itself; and the rung-4 lesson is
recorded because a fixture that builds its own refusal condition is a
class of mistake, not a typo. The scoped-reads (r213), retire (r214),
state-closure (r216), fluent-families (r217), scratch-leaks (r218),
shadow-copies (r219), and chokepoints (r220) limits stand. Docker
daemon still down (probed r159): E2E / llvm-cov / nextest-junit
receipts remain PG-gated. Root-policy RED on the foreign todo.md
(r174); core-size RED on the ADR-59 +64 (r181) -- both await their
owning lanes.

### Round 222 (2026-11-09) -- feature-registry: the seam was already 90% there, and rung 2 pins the repair that defines the gate

verify-feature-registry.py is the arc's first tool whose evidence layer
was ALREADY root-parameterized -- collect(), grade_registry(),
committed_text() and extract_registration_features() all take root,
leftovers of the 2026-10 committed-bytes repair that built them
fixture-first. The seam is main's argv/root kwargs plus its existence
checks: main(argv=None, root=None) resolves base and checks
base / RUST_FEATURES_REL instead of the module globals, so a missing
fixture registry is refused rc 2 naming the FIXTURE's path.

The ladder is 5 rungs on fixture GIT repos, and rung 2 is the round's
centre: the working copy ADDS the key HEAD lacks, and the verdict does
not move (rc 1 stays rc 1, labels say HEAD:) -- the committed-bytes
contract itself, which the docstring measured in 2026-10 as an edit
that turned a red gate green before the repair. It had never been a
rung until now. The others: the killing rung (a committed incomplete
pair, rc 1, both gaps named with the site file's fixture-relative
path; probe222 re-proven live, "KILL CONFIRMED" against the clean
checkout), --report-only printing the same findings at rc 0, the
no-git fallback SAID OUT LOUD (rc 0 with NOTICES and the
"(working copy, HEAD unreadable)" label), and the missing-registry
refusal rc 2.

Two fixture drafts failed before the green run, both recorded:
mkdtemp returns str (r219's lesson, re-learned at the / operator), and
rung 4's first tree was INTERNALLY inconsistent -- site registering
'analytics' with registries that lack it -- so the fallback correctly
graded the working copy and returned rc 1, failing the rung for a
reason that had nothing to do with the fallback. The fixture now
registers 'sales', which both registries define; the lesson is that a
fallback rung must first make the tree consistent, or it grades the
fallback and the tree at once.

Self-test reads "self-test: 0 failure(s)" plus the 5-rung ladder;
live run unchanged: "verify-feature-registry: 0 issue(s)." at exit 0,
registries graded from HEAD.

Honest limits: the rung-2 contract holds only for the two REGISTRIES
-- the registration sites still grade from the working copy (the
docstring's named consequence stands: a key HEAD registers and the
working copy deleted is invisible), and the ladder does not change
that; the fallback's "HEAD parsed to 0 keys" branch is graded by the
existing self-test, not by a rung; and the git-fixture approach
assumes git is on PATH (the no-git rung covers the fallback, not a
broken git). The scoped-reads (r213), retire (r214), state-closure
(r216), fluent-families (r217), scratch-leaks (r218), shadow-copies
(r219), chokepoints (r220), and reentry-guards (r221) limits stand.
Docker daemon still down (probed r159): E2E / llvm-cov / nextest-junit
receipts remain PG-gated. Root-policy RED on the foreign todo.md
(r174); core-size RED on the ADR-59 +64 (r181) -- both await their
owning lanes.

### Round 223 (2026-11-09) -- ftl-orphans: eleven globals become one base, and the leak a rung caught

verify-ftl-orphans.py had the widest evidence layer of any tool in the
arc so far -- ROOT, LOCALES and ALLOWLIST_PATH read as module globals
from eleven functions, plus a cwd in the git call. Every one now takes
base: Path = ROOT (the r166 seam), and main(argv=None, root=None)
resolves it once and hands it to check_staged/census and to _refusal.
self_test deliberately does NOT receive base: its nine directions grade
THIS checkout's real tables on purpose (the analytics-month rescue, the
known one-sided keys, the known intra-bundle case), so the ladder is the
fixture-graded half and the directions stay where their fixtures live.

The ladder is 5 rungs on fixture GIT repos -- this gate's evidence is a
STAGED diff plus the tree it lands in, so each fixture's index carries
the change under test: the killing rung (a key orphaned on arrival, rc 1
with "orphaned on arrival" and the key named), the same key allowlisted
reading clean rc 0, the stranded direction (a staged code edit removes
the last reference and the key behind it strands, rc 1), --census on a
consistent fixture reading "1 declared en keys, 1 referenced,
0 candidates" at rc 0, and the hollow-root refusal rc 2 with
"looked under ROOT=" in the sentence.

The round's real catch is in the first green run's shadow: rung 3
measured "1 removed reference(s) resolved, 0 stranded" where 1 stranded
was the contract. The debug harness (staged_diff / changes_from_diff /
ui_blob / referenced called piecewise on the fixture) isolated it to one
line: referenced() still called intra_bundle_refs(names) on the DEFAULT
base -- so the fixture's verdict was being partially read out of the
REAL checkout's bundles, where sales-title happens to be referenced.
Rung 1 had passed only because new-orphan-key-zz is referenced nowhere
in either tree; rung 3 was the first rung whose fixture key differs
between the two trees, and it caught the leak exactly there. The lesson
is the seam's own law: every evidence source moves together, and a rung
can only prove that if its fixture key has a DIFFERENT fate in the
fixture than in the checkout it is being compared against.

Self-test reads "self-test: OK (9 directions exercised, 55 one-sided
keys detected)" plus the 5-rung ladder; live --staged-only unchanged:
"nothing staged under ui/src; nothing to verify." at exit 0.

Honest limits: the ladder's mutant kill reads the real checkout's
SHARED index at probe time -- another agent's staged orphan could change
the mutant's rc, which the probe states in its docstring rather than
papering over; the _read()-refusal path (UnreadableSource → rc 2) is
graded by the existing self-test's contract, not by a rung, because a
fixture file that will not open is not constructible portably here; and
the census's 25-candidate print cap stays as measured (the "... and N
more" tail). The scoped-reads (r213), retire (r214), state-closure
(r216), fluent-families (r217), scratch-leaks (r218), shadow-copies
(r219), chokepoints (r220), reentry-guards (r221), and feature-registry
(r222) limits stand. Docker daemon still down (probed r159): E2E /
llvm-cov / nextest-junit receipts remain PG-gated. Root-policy RED on
the foreign todo.md (r174); core-size RED on the ADR-59 +64 (r181) --
both await their owning lanes.

### Round 224 (2026-11-09) -- unwrap-panic: the root list itself becomes the seam, and a fixture must carry all four roots

scan-unwrap-panic.py resolved --roots against the process cwd, walked
from there, and its refusals printed Path.cwd() as the "working
directory". main(argv=None, root=None) resolves base once: relative
--roots resolve under the graded tree, the usable names carry that
tree's paths (so a fixture's findings name fixture files), the walk and
the tried-path lines hang under it, and the refusal messages say which
tree they looked under. With no --roots and no root kwarg, every byte
of the live run is unchanged: measured before and after the edit,
"# total: 169 production unwrap/expect calls" at exit 0, all
documented invariants.

One subtlety the design had to respect: with a root kwarg and the
DEFAULT root list (crates apps platform modules), a fixture that lacks
any of the four is REFUSED by the gate's own all-or-nothing rule -- the
docstring's partial-starvation repair applies to fixtures too, and
happily so. Every rung's build() therefore creates all four roots, and
rung 4 exercises the refusal deliberately: --roots crates nope refuses
rc 2, naming 'nope' and the path tried under the fixture.

The ladder is 5 rungs: the killing rung (a bare unwrap in a fixture
crate fails rc 1 with "lib.rs:2: unwrap()"; the checkout measures 169
calls, all documented, so a root-dropping main exits 0 -- rc-keyed
kill, probe224 confirmed), a documented invariant reading green at rc 0
with "# total: 1", --allow-recoverable 1 proving it is a CEILING not an
amnesty (2 recoverable vs N=1 still red, "forgives 1" in the words),
the partial-starvation refusal rc 2, and a true green -- roots that
resolve and hold no .rs file scan to "# total: 0" at rc 0, the zero
that says "scanned and clean" and never the refusal's zero.

This round went green on the first full run -- no fixture drafts died.
Worth recording precisely because it did: the r219/r222/r223 rounds
each lost a rung to a fixture draft error, and the difference here was
one thing only -- the docstring's own all-or-nothing rule was read
BEFORE writing build(), so the fixtures were designed around the gate's
measured contract instead of discovering it at run time. Read the
refusal rules before building the thing they refuse.

Honest limits: the invariant-comment classifier is a heuristic
(comments "on the same line or the line above", its own docstring), and
the ladder pins only the shape it names; the ladder's rung 4 asserts
the bad token, not the full resolved path under the fixture (resolve()
case normalization on Windows makes the exact string brittle, and the
token is the part a reader acts on); and the 169-call inventory is
measured, not graded -- the rung fixture counts are the graded part.
The scoped-reads (r213), retire (r214), state-closure (r216),
fluent-families (r217), scratch-leaks (r218), shadow-copies (r219),
chokepoints (r220), reentry-guards (r221), feature-registry (r222), and
ftl-orphans (r223) limits stand. Docker daemon still down (probed
r159): E2E / llvm-cov / nextest-junit receipts remain PG-gated.
Root-policy RED on the foreign todo.md (r174); core-size RED on the
ADR-59 +64 (r181) -- both await their owning lanes.

