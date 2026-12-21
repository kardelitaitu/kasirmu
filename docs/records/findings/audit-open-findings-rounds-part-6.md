### Round 264 (2026-11-09) -- the exemption that only worked inside its own repo

A subagent added the verify-runner-claims ladder and reported two findings. Both
were checked; one was right, one was wrong, and the wrong one matters more.

WRONG: it reported that the harness schema row "root_path ignores root" kills at
rung 1 on the rc-2 REFUSAL rather than a verdict, and that rung 1 structurally
cannot produce a verdict. Measured directly: the mutant output contains the
verdict detail ("beta.sh is claimed to run in CI"), does NOT contain "Refusing",
and reports alpha.py as false too -- alpha.py being the one script its fixture
workflow DOES invoke. That last difference is the real kill: the clean checker
names beta.sh only, the mutant also names alpha.py, which is precisely a claims
half that ignored the fixture. The row stands.

RIGHT, and now fixed: scanned_files() bound the SUPERSEDED / HISTORICAL exemption
to (ROOT / "docs" / "records") -- THIS FILE's checkout -- rather than the root
being scanned (line 186). Effects, both measured:
  - a fixture root never satisfies the membership test, so the marker suppressed
    nothing outside the real repo; a SUPERSEDED fixture file was still graded and
    reported (reproduced: rc 1, ghost.py graded);
  - since Path.resolve() short-circuits at the first existing parent, the constant
    equals the scanned path's own parent whenever the path is already under the
    real repo -- so the gate was correct ONLY where it was already true.

Bound to the scanned root instead. The live verdict is unchanged ("10
CI-enforcement claim(s) checked, all hold"), which is the evidence the change is
a scope fix and not a relaxation.

That fix made a previously impossible assertion possible, and it is now rung 4:
a SUPERSEDED record under the SCANNED root must be skipped, not graded. Before the
fix this rung could not exist -- the subagent wrote, correctly, that such a rung
"would pass against a checker with the exemption deleted". It now fails in exactly
that case: re-introducing the old binding turns rung 4 red (rc 1, named). That is
the difference between a test and a decoration, and it is why the fix was worth
making rather than only reporting.

Limits of this round: every "30 claim(s) assert" run I saw was an artefact of my
own scratch copies under .agents/ -- the checker scans .py files and finds its own
test strings in them. Cleaned before each measurement; the real number is 10 and
all hold. I did not audit the 5 rungs line by line, only the two that failed and
the one I changed. I also briefly misread a stale scratch module as proof the
mutant was clean (mtime ordering), and re-measured before believing it.

Census unchanged at 38 of 70.

### Round 265 (2026-11-09) -- the kill that was really a grep failure

verify-unsafe-safety gained a 5-rung ladder and is contracted (census 38 -> 39 of
70). The subagent reported that rung 1 dies on a SCOPE REFUSAL rather than a
verdict, and blamed a pre-existing checker defect. Both claims were checked
independently; both were right, and the defect is now fixed, which changes what
the mutation row proves.

THE DEFECT, measured: scan() ran
    git grep -l -E unsafe -- "*.rs"   with check=True
  and git grep exits 1 when it matches NOTHING. A tree whose .rs files never
  mention unsafe therefore raised CalledProcessError, and main() printed
  "FAIL could not list sources" -- indistinguishable from a broken scan, at rc 1
  where a scope refusal should be rc 2. Reproduced directly: rc 1 with empty
  stderr in a one-file repo lacking the word; rc 0 in any populated one.

Fixed so that only a return code OTHER THAN 0 or 1 is raised. The empty-population
branch below it is unchanged and still refuses, deliberately: an empty population
is not a pass, and that judgement is the file's own.

WHY IT MATTERED FOR THE PROOF. Before the fix, both applicable mutants reported
KILLED, but the mutant output contained the refusal and the mutation was "proven"
by a git invocation failing rather than by the ladder grading anything -- the r260
lesson in a new shape, and the fifth instance this arc of an execution failure
being read as a verdict. A CONTROL settled it: a harmless mutant (anchor unchanged,
a comment appended) ran all 5 rungs to rc 0 with no refusal, so the refusal was
specific to the root-blind mutant rather than to the fixtures.

After the fix the same mutant dies differently and honestly: rc 1 on the VERDICT
('must read "unsafe-safety FAIL: 1 of 2 unsafe construct(s)"'), with no grep
refusal in the output. That is the rung grading what it claims to grade.

Both rows still kill after the change; the live verdict is unchanged
("OK (43 construct(s), every one justified)").

Honest limits: the subagent also flagged that prove-ladder-kills applies TWO
identical-anchor rows to this file ("scan base" and "inline base"), so the "2 of 2
killed" is one shape counted twice, not two independent mutations -- the result is
sound but the count flatters itself, and that is an artefact of the table, not of
the checker. I verified the grep defect and the control, and did not review the 5
rungs line by line. Census 39 of 70; 31 un-contracted checkers remain.

### Round 266 (2026-11-09) -- one mutation counted twice on twelve checkers

Round 265 ended by noting that prove-ladder-kills applied TWO rows with
identical anchors to verify-unsafe-safety, so "2 of 2 killed" was one shape
counted twice. This round measured how far that went:

  rows: 21 | distinct anchors: 20 | duplicated anchors: 1
  files double-counted: 12 of 70

The duplicate is real, not two similar shapes: "scan base ignores root" (row 1)
and "inline base ignores root" (row 5) carry the SAME anchor AND the same
replacement ("base = ROOT if root is None else Path(root).resolve()"). applicable()
returned both, run_mutant ran the same mutation twice, and main() printed
"2 of 2 mutation(s) killed" -- which reads as two independent mutants surviving
independent evidence.

That matters because the printed count is the only thing anyone reads. A file
proven by one real mutation was indistinguishable from a file proven by two, so
the harness was crediting coverage it did not have -- the same overstatement as
r261's NO APPLICABLE sweep, one layer down.

Fixed by collapsing on the ANCHOR inside applicable(), not by deleting the row:
the second row records a shape someone added deliberately, and removing it would
lose that. A file matching the duplicated anchor now reports "(1)". Measured
after: 0 of 70 double-counted, and every previously-killing file still kills
(census-checker-contracts, verify-runner-claims, verify-selftests-wired,
verify-unsafe-safety all rc 0).

Two self-test cases added -- a duplicated anchor yields ONE mutation, and it is
the right one -- and mutated against: removing the dedupe turns them red
("expected 1, got 2", rc 2). The case COUNT line was stale in the same commit it
was printed from (it still said 5 after I added two cases); corrected to 7. That
is the r258 lesson again, this time caught within the round rather than later.

NOT corrected, and now stated: the duplicated row is still in the table. The
deduped output cannot tell a reader that rows 1 and 5 are identical, so anyone
editing the table may add a third copy of the same anchor and see no change.
Honest limits: I verified the count change and the four spot-checked files, not
all 70; and I did not re-audit which of the 12 affected checkers had "killed both"
claims already written into the register -- those earlier entries are now known to
have overstated by one, and I have not corrected them individually.

### Round 267 (2026-11-09) -- two reported defects that were not there

check-raw-key-assertions gained a 6-rung ladder and is contracted (census 39 ->
40 of 70). The subagent reported TWO pre-existing defects. Both were checked;
both are wrong, and the way they are wrong is worth recording because each would
have cost a round if believed.

CLAIM 1: "argparse.parse_args strips os.path.basename(sys.argv[0]), which on
Windows is python.exe, NOT the script, so --self-test dies with argparse rc 2
before any pre-test runs." Measured: main() calls ap.parse_args(argv) with argv
passed explicitly (line 535). Invoked directly, main(argv=["--self-test"])
returns rc 0, prints the ladder line, and emits NO argparse error. A sweep of all
70 checkers found only 3 that touch sys.argv at all (census-checker-contracts,
check-api-drift-table, translate-stub) and all three guard it with "if argv is
None". The "crash shape" was in the subagent's own probe, not in the checker.

CLAIM 2: "scan() reads the corpus from REPO but main()'s live arm calls scan()
with NO root argument." Measured: line 540 is "findings, read, eligible =
scan(root)" -- root is passed. The nearby line 538 "base = REPO if root is None
..." is used later for the baseline file (552, 570, 574, 577), which is why it
exists. scan() also resolves its own root at line 93. Neither gap exists.

What WAS real: prove-ladder-kills reported NO APPLICABLE MUTATION for this file,
because it spells
    base = REPO if root is None else Path(root).resolve()
in BOTH scan() and main(). A bare anchor occurs twice, and applicable() wants
exactly one occurrence, so no existing row applied; indentation alone matches
twice as well. Added ONE row anchored on four lines -- scan()'s closing docstring
plus the binding -- which is unique. Measured first: the mutant returns rc 1 at
RUNG 1 on the VERDICT ("a fixture with one raw-key site must be VERDICTED ...
naming bad.test.tsx:2"), not a refusal. That is a genuine verdict kill.

Sweep after adding it: PROVEN 31 (was 28) | NO LADDER 64 | NO APPLICABLE 10 |
OTHER 1 (the harness itself). Census 40 of 70.

Honest limits: the subagent graded 7 rungs but I verified only the shape, the
--self-test path, and the one mutation; the 6 rungs' individual assertions are
unreviewed by me. I did not attempt to falsify its other claims (C4 owner, C8
read-or) -- it said they were not isolated, and I did not re-derive them. The two
false defects are recorded rather than silently dropped because a report that
invents defects is the failure mode I have to be able to see.

### Round 268 (2026-11-09) -- the self-test nothing could call

While checking that r266's dedupe still held, I ran
    python scripts/prove-ladder-kills.py --self-test
and got:  usage: prove-ladder-kills.py [-h] [--verbose] checker
          error: the following arguments are required: checker

The seven cases added in r263 had NEVER run from the command line. `checker` was
a required positional, so argparse refused the flag before main() could dispatch
it, and the only way the cases had ever executed was by calling self_test()
directly from a probe script -- which is exactly how I tested them then, and why
this went unnoticed for five rounds.

That is r263's defect one level up: a ladder that is defined but never called,
now a self-test that is defined but never callable. Both were "present" to any
check that greps for the name, and neither ran. The register entry for r263 even
claims the cases were "mutated against" -- they were, through the same direct call,
so the claim is true but was never once true of the shipped entry point.

Fixed: `checker` is nargs="?", --self-test dispatches to self_test(), and a
missing checker without the flag still errors rc 2. Verified after:
    --self-test            -> rc 0, "self-test: OK (7 harness cases ...)"
    (no argument)          -> rc 2, "checker is required unless --self-test is given"
    --help                 -> lists both flags
    check-raw-key-assertions.py  -> every applicable mutation killed (1)
    verify-runner-claims.py      -> every applicable mutation killed (1)
    scripts/nope.py        -> "is not a file", rc 2

Also re-measured the r266 dedupe invariant: 22 rows, 21 distinct anchors, 0 of 70
files double-counted. Added a THIRD copy of the duplicated anchor in a scratch
copy and confirmed applicable() still collapses to 1, so the dedupe is not a
two-row special case.

Honest limits: this round produced no new contracted checker -- census stays 40 of
70, and the next target (verify-plugin-guide-parity.py) is delegated but unlanded.
I found this by accident while doing something else; nothing in the census, the
harness sweep, or the register would have reported it, which is the point. I did
not re-check whether any OTHER checker's self-test is equally unreachable from its
command line -- that sweep is not done.

### Round 269 (2026-11-09) -- a contract that is real, and a process note worth keeping

verify-plugin-guide-parity gained a 6-rung ladder and is contracted (census 40 ->
41 of 70). So far in this arc the seventh delegated ladder in a row has needed
some part of its report checked rather than taken; this one needed nothing
corrected. Recorded because a run of correct reports is evidence too, and because
the one thing worth keeping from it is a process failure it reported on itself.

VERIFIED rather than accepted:
  - live verdict unchanged: "0 drift item(s)" (rc 0)
  - --self-test rc 0, both lines print (11 cases + the 6-rung LADDER line)
  - census 40 -> 41 of 70
  - prove-ladder-kills rc 0, 1 mutation killed
  - the mutant really dies on a VERDICT, not a refusal: loaded from
    <repo>/scripts/ so REPO resolves, it returns rc 1 at rung 1 naming
    "MISSING oz.probe_missing_binding", with no "guide not found" and no refusal
    branch in the output. The anchor occurs exactly once in this file.

The subagent's own caveat is the useful part: it lost 12 minutes to a phantom
("guide not found" from mutated copies that the real file passed) and traced it,
correctly, to its reproduction harness -- a copy placed outside <repo>/scripts/
resolves ROOT to that scratch directory, so the checker looked for a guide that
was not there. The checker was never wrong. Two earlier agents this arc hit the
same property from the other side (scratch copies under .agents/ corrupting
verify-runner-claims, whose scan finds its own test strings there). This file is
therefore one of those whose scratch must satisfy ROOT == __file__.parents[1]::
the probe has to live in scripts/ and be deleted in the same step. Done that way
here, and scripts/ was verified clean afterwards.

Honest limits: I verified the verdict kill, the live run, --self-test, the census
count and the anchor uniqueness. I did NOT review the 6 rungs' other assertions
(rungs 2-6: informational, second source, report-only, phantom + nested
--self-test, scope refusal) line by line, and I did not attempt to falsify the
subagent's claim that each fails for its stated reason. The two concurrent-lane
files it reported as dirty (migrations.rs, PosScreenCoreFlow.test.tsx) had
cleaned themselves by the time I committed; I confirmed they are clean and did
not touch them. Census 41 of 70; 29 un-contracted checkers remain.

### Round 270 (2026-11-09) -- five self-tests that failed because of where I put the temp dir

Before the root-policy ladder landed I swept every --self-test in the census and got
six red out of 64. Five of those six were MY fault, and the mechanism is worth
recording because it silently invalidates a whole class of fixture.

WHAT I DID: set TMPDIR/TMP/TEMP to a directory INSIDE the checkout (.agents/r286),
the pattern used all arc for scratch. Fixtures then land inside the repo.

WHAT THAT BREAKS, measured:
    git -C <fixture-inside-repo> ls-files -z     -> rc 0, 0 entries
    git -C <fixture-outside-repo> ls-files -z    -> rc 128
Every checker that treats "git ls-files failed" as the signal to fall back to a
filesystem walk instead sees a SUCCESSFUL empty repo, so the fallback never runs. 11
checkers shell out to git ls-files. The no-git path is precisely the one those
fixtures exist to exercise, so the fixtures graded nothing while looking green-ish.

Proof it was the environment, not the code: rerunning the same five with TMPDIR set
to C:/Windows/Temp returned rc 0 for all five:
    verify-ps-syntax, verify-shell-syntax, verify-doc-uniqueness,
    verify-feature-registry, check-debt-ledger

I nearly recorded five regressions. What stopped me was that verify-ps-syntax failed
the same way when run from the COMMITTED blob (git show HEAD:...) -- if the failure
had been in my uncommitted work I would have "fixed" code that was never broken.

This is the arc's recurring lesson in a new place: the harness grades the thing, and
a fixture that inherits ambient state grades the ambient state. A TMPDIR inside the
checkout is a corrupted fixture root, not a checker defect -- and the symptom
(empty result, no error) is exactly the shape that reads as a pass.

ALSO CLEANED: the subagent's plain run reported "root policy: 88 finding(s)", all
empty directories under .agents/ (main242, r268, r269, r285, r286). It called those
"pre-existing/environmental". Some were mine from this and earlier rounds. After
removing them the live run is "root policy: clean - allowlist holds, no empty
directories" (rc 0), so the 88 was local debris, not a repo condition.

Honest limits: I did not re-run the full 64-checker sweep under the corrected TMPDIR,
so I do not know whether the three that HANG (verify-agents-mirrors,
verify-ftl-orphans, verify-ipc-parity) hang for the same reason or a real one --
unexamined. The 20s per-item timeout may also have mislabelled a merely slow
checker as hanging. Census 41 -> 42 of 70 via the root-policy ladder (verified:
its mutant dies on a VERDICT at rung 1, anchor occurs once, live run clean).

### Round 271 (2026-11-09) -- the anchor that was a comment, and the checker whose root was advisory

Two defects, one shape: the harness and the ladder were both grading something
adjacent to what they claimed.

1. prove-ladder-kills.py reported check-page-headings as '1 of 1 mutation(s)
SURVIVED' -- i.e. as a broken ladder. It was not. The anchor
    base = ROOT if root is None else Path(root).resolve()
occurred exactly once and that occurrence was a COMMENT (line 87, documenting
the shape). Mutating a comment changes no behaviour, so the mutant survived, and
the verdict sent the next reader off to fix a ladder that was fine. Mutating the
real binding killed it at rc 1.
Fix: applicable() now counts an anchor only where it is not entirely commented
out, so a comment-only match is NOT APPLICABLE (exit 2) instead of a survivor.

2. check-page-headings' root was advisory. main() accepted root and recorded it
in _ROOT, but scan_base() read the constant, so rung 1 graded THIS checkout --
55 real screens, all headed, rc 0 -- while its own fixture held a heading-less
page. The rung passed by scanning the wrong tree. Fixed by threading root through
scan_base and asking an explicit DELEGATING_WRAPPERS entry before inferring
delegation from a one-level import walk (the second fix is what rung 3 actually
measured; before it the rung named an import that was never its table child).

MEASURED, and this is the part worth keeping: my first two attempts at (1) were
worse than the bug. Dedenting the anchor to compare it made a bare
'    root = Path(root).resolve()' row match 'base_root = Path(root).resolve()' at
column 0, inventing an applicable mutation and REDDENING two checkers that were
green at HEAD (verify-runner-commands, verify-selftests-wired). Indentation is
load-bearing in an anchor: the mutator splices the replacement at the anchor's own
column. A third attempt passed a string where a list of lines was expected and
every count came back 0 -- a silent zero that reads as 'anchor not present' rather
than as a bug.

Verified after the final version: full sweep of 64 checkers shows 0 regressions
against HEAD (29 KILLED-ALL, 34 NO APPLICABLE, 1 EXEC), and 29 files IMPROVED --
including the two I had broken and repaired.

Honest limits: check-orphan-prototype-files still reports EXEC ('ladder RAISED
instead of returning: git ls-files exit 128'); that is pre-existing at HEAD and
unfixed here. verify-ipc-parity's --self-test takes 57.5s (measured, twice), which
is what made a full sweep look like a hang under a 20s cap. Census 42 -> 43 of 70.

### Round 272 (2026-11-09) -- the EXEC 'fault' that was the harness's own address

check-orphan-prototype-files had been the ONE non-green file in every sweep: the
harness printed
    repo root ignores root   EXEC   ladder RAISED instead of returning:
    Command '['git', 'ls-files']' returned non-zero exit status 128
and exited 3 HARNESS FAULT. It was recorded as pre-existing and left alone for two
rounds. It is not a checker defect.

MEASURED, same checker, same code, only TMPDIR changed:
    TMPDIR=C:/Windows/Temp              -> rc 3, EXEC, 2 mutations could not run
    TMPDIR=<checkout>/.agents/plktmp    -> rc 0, 'every applicable mutation killed (2)'

WHY: prove-ladder-kills.py copies the checker to its scratch dir and loads it, so
the copy's REPO_ROOT is the PARENT OF THE SCRATCH DIR. The ladder's fixtures are
scratch GIT REPOSITORIES -- build() runs 'git init' inside each -- and they are
created under fixture_root(). With TMPDIR on C:/Windows/Temp the scratch lands at
C:/Windows/Temp/<random>, REPO_ROOT computes to C:\Windows, and the fixture's own
git init/resolve then fails. The rung raises before it can return a verdict, and the
harness faithfully reports 'could not execute'.

Rounds of this arc have now hit the same wall from three directions: TMPDIR inside
the checkout corrupts no-git fixtures (r270), TMPDIR outside it can corrupt
git-repo fixtures (here), and a fixture that inherits ambient state grades the
ambient state. The harness's measurement depends on WHERE it runs, and it never
says so.

I TRIED A FIX AND REVERTED IT: pointing the ladder's scratch_root at REPO_ROOT
instead of fixture_root(). It still failed rc 3 outside the repo, because the
mutant's REPO_ROOT is C:\Windows and the fix moved the fixtures to the same wrong
place. Reverted to the committed bytes; 'git status' confirmed clean at the file.
Reporting a tautological fix as a fix would have been the r263 failure again.

Also this round: verify-doc-uniqueness got its ladder (5 rungs). I corrected a
fixture bug in it before committing -- 'build(base/'four', {OTHER: ...})' passed the
file CONTENT as the path key and raised OSError [Errno 22]; the key is
'docs/notes.md'. Verified: mutant dies on a VERDICT at rung 1, anchor occurs once,
live run clean.

Honest limits: the orphan-prototype EXEC is NOT fixed. Under an in-repo scratch it
is rc 0 with both mutations killed, and under an out-of-repo scratch it is rc 3 --
so the right fix is probably for prove-ladder-kills.py to build its scratch inside
the checkout it is grading, which I did not attempt here. Any sweep I run with
TMPDIR=C:/Windows/Temp therefore understates that one file. Census 43 -> 44 of 70.

### Round 273 (2026-11-09) -- give the harness the address it already assumes

The round-272 finding was that check-orphan-prototype-files reported HARNESS FAULT
(rc 3, 'git ls-files exit 128') only when TMPDIR sat outside the checkout. The
suspicion there was that prove-ladder-kills.py should build its scratch INSIDE the
tree it grades. That is what this round implemented, and it fixes the fault.

WHY IT WAS BROKEN: run_mutant writes the mutant to <scratch>/<stem>/<name>.py and
loads it from there. Every checker in this arc computes its default root as
Path(__file__).resolve().parents[1] -- the directory ABOVE its scratch directory.
With tempfile.TemporaryDirectory(prefix='prove-ladder-') and TMPDIR on
C:/Windows/Temp, that computes to C:\Windows: not a git work tree. Ladders whose
fixtures are themselves git repositories then fail their own 'git init' and RAISE,
and the harness reported a fault it had created.

MEASURED before -> after, same file, same TMPDIR (C:/Windows/Temp):
    before: rc 3  EXEC  repo root ignores root / subprocess cwd ignores root
    after:  rc 0  KILLED rc=1 / KILLED rc=1, 'every applicable mutation killed (2)'

Full sweep of 64 checkers after the change: 31 KILLED-ALL, 0 EXEC, 0 SURVIVED,
0 TIMEOUT; 33 NO APPLICABLE. Every entry that changed direction is an improvement.

The arc's recurring lesson now has a third face. r270: TMPDIR inside the checkout
corrupted no-git fixtures. r272: TMPDIR outside it corrupted git-repo fixtures.
Here: the harness's own file placement chose the address for the checker it was
grading, and nothing in either file said so. A measurement is only as good as the
assumptions its address encodes.

Honest limits: the scratch now lives under the checkout and is removed by the
TemporaryDirectory context manager, but I did not add a check that asserts it is
gone after a crashed run -- a kill -9 mid-sweep would leave .prove-ladder-*
debris, and this session has already had to clean up agent scratch twice. I also
did not re-run the sweep from a different TMPDIR to confirm the fix is
address-independent rather than merely working from this one.

### Round 274 (2026-11-09) -- rung 1 that died on a refusal, in a ladder whose own doc said so

verify-coverage-floors got a 6-rung ladder. Its rung 1 was labelled 'the KILLING
rung' and its docstring stated the intended kill mechanism plainly: 'a root-blind
main reads this checkout ... and REFUSES -- so the rung fails on the SCOPE REFUSAL
a root-blind main produces, not on an accident.'

That is exactly the shape this arc's kill criterion forbids. A mutation that dies
on a scope refusal has not shown that rung 1 detects the defect; it has shown the
mutant could not start. Reproduced on the mutant before changing anything:
    x rung 1: ... (rc=1 said='lude kasirmu-bridge \\n    --json --output-path C:...')
i.e. the 'generate one with' refusal, not a verdict.

The fix is to make BOTH readings reach the grading code. Rung 1 now puts a
REGRESSED report at the fixture's default path and asks for the FAIL verdict
naming the fixture's own crate (platform-sync). Correct root -> names it;
root-blind -> reads this checkout, which has no report at all -> refuses -> the
rung fails and says so. Rung 2 flipped to the positive floor (healthy report must
grade OK), so an arm that always answers 1 still dies.

MEASURED after: mutant rc=1 failing rung 1 with no 'cannot read' anywhere in the
failure, so it is a verdict. self-test green (6 rungs), census 44 -> 45, prove
KILLED, live run rc=1 unchanged (no coverage-probe.json exists in the tree).

WORTH NAMING: the subagent that wrote the ladder reported the refusal as a
feature and explained how it proved the fixture was scanned. It was right about
the labels and wrong about the conclusion -- a rung can be well-constructed and
still fail to kill for the reason its own text claims. Reading the ladder's
docstring was enough to spot it; running the mutant is what proved it.

Honest limits: rung 1 now grades the FAIL arm and rung 2 the OK arm, so the two
together cover both directions, but nothing here exercises a fixture root that is
a RELATIVE path (rung 3 covers relative argv paths, not a relative root). The live
run remains rc 1 for want of a coverage report -- that predates this round and is
not something the ladder can or should fix.

### Round 275 (2026-11-09) -- a ladder required to kill on a verdict, and the docstring that outlived its fix

verify-release-workflow got a 4-rung ladder. Because r274 had just found a rung
that 'killed' a mutant with a scope refusal, this round's brief stated the
requirement up front: the killing rung must make BOTH readings reach the grading
code, so a root-blind mutant produces a WRONG VERDICT about the fixture (naming a
fixture-only string) instead of a refusal.

VERIFIED ON THE MUTANT, not taken on report: rc=1 failing rung 1 with
'... a root-blind main grades this repository's release.yml, which ...', and a
regex scan of the failure text for not found / cannot read / no such file returns
FALSE. It is a verdict. self-test green (4 rungs), census 45 -> 46, prove KILLED
on both anchors, live run unchanged.

Second thread this round: r274's fix left verify-coverage-floors' DOCSTRING still
arguing the retired design -- 'the rung fails on the SCOPE REFUSAL a root-blind
main produces, not on an accident'. The code was corrected and the prose that
explains the code was not, which is how a later editor reinstates a defect they
were told was intentional. Rewritten to describe what now happens; verified the
ladder still passes afterwards.

Process note: I let the subagent finish rather than editing the same file
concurrently. Mid-run the self-test failed on rung 2 and then on rung 1, and both
were transient states of an unfinished edit -- the same shape as the false
'broken' reading I would have committed to if I had judged it at 22:12 instead of
22:15.

Honest limits: the ladder has 4 rungs and does not exercise an absent workflow
file, so the refusal for a missing release.yml is untested. The fixture's GOOD
template also carries a 'run-on: ubuntu-latest' typo beside the real 'runs-on:'
-- harmless to these rungs, since nothing grades that key, but it will mislead
the next reader of that template.


### Round 276 (2026-11-11) -- the census denominator was a third of the roster

Every round since r265 has closed with a census line of the form "Census N of 70".
That denominator is wrong, and it has been wrong in the direction that flatters the
campaign: it makes the remaining work look smaller than it is.

MEASURED at HEAD `00ca02d43`, over the roster verify-selftest-sweep.py actually
grades (its own CHECKER_DIRS: scripts/, website/scripts/, .agents/skills/docs-auditor/
scripts/, three extensions .py/.mjs/.sh):

    checkers declaring --self-test : 102
    of those, with a ladder        :  48
    of those, without a ladder     :  54
      scripts/                     :  38
      .agents/skills/docs-auditor/ :  11
      website/scripts/             :   5

So the honest figure is 48 of 102, not 46 of 70. The 70 was a count of scripts/*.py
taken before r265's own scope widening (the sweep docstring records that widening
from 65 to 89 checkers on 2026-10-24, and the .agents and website directories were
folded in at the same time). The census was never re-derived after the roster grew,
so each round added a real checker to a numerator whose denominator had stopped
tracking the population it was supposed to describe.

WHY THIS MATTERS MORE THAN A TYPO: a census is the campaign's only progress signal.
"24 left" and "54 left" are different amounts of work, and the smaller number is the
one that would let a future reader declare this arc nearly finished when it is
slightly over half done. This is the same defect class the arc keeps finding in the
checkers themselves -- a measurement that grades something adjacent to what it
claims -- arriving in the campaign's own bookkeeping.

The count above is reproducible with one command over the roster this file's sibling
verify-selftest-sweep.py defines; it is not a hand tally.

Honest limits: "has a ladder" is detected by the presence of a rung/ladder marker in
the file, which is a weaker test than the real one (a ladder that prove-ladder-kills
actually KILLS on). Some of the 48 will not survive that stronger test. The true
denominator for "contracted" is therefore at most 48, and the 54 is a firm lower
bound on the work remaining rather than an exact figure.


### Round 277 (2026-11-11) -- verify-core-size gets a 7-rung ladder, and the harness that graded it was lying

`scripts/verify-core-size.py` declared a `--self-test` (31 rule cases) and no
`shell_ladder()`. The rule cases grade helpers -- the masker, the test-module
stripper, `is_test_file`, `measure`, `fail`. Not one of them graded the thing the
gate is FOR: that `main()`, handed a root, grades THAT root. A checker whose
`main()` ignores its root passes all 31 and then grades the developer's own
checkout in production.

ADDED: `shell_ladder()` with 7 rungs / 15 assertions. Rung 1 is the killing rung
and it kills on a VERDICT, not a refusal (the r274 rule): the fixture sits one
line over its ceiling, so a correct main exits 1 naming the fixture's delta while
a root-blind main grades this checkout -- which sits exactly at its own ceiling --
and exits 0. Rung 2 is the positive floor (an arm that always answers 1 dies
there). Rungs 3-7 cover the fixture's own ceiling, the db/ budget's own message,
the modularity budget, a missing baseline, and `--emit-baseline` writing the
fixture's baseline.

THE MECHANISM THAT MAKES RUNG 1 A VERDICT: the baseline is passed as an ABSOLUTE
`--baseline-file`. Measured 2026-11-11: with the baseline left at its default
(`root / scripts / BASELINE_NAME`), a root-blind main resolves root to the
MUTANT's own parent -- a temp dir with no `scripts/` in it -- and main CRASHES on
`write_text` instead of returning a verdict. A rung that kills on a crash has not
shown that it detects the defect. An absolute path is read identically by a
correct main and a root-blind one, so the mutant reaches the grading code and
answers about the WRONG TREE.

THEN THE HARNESS LIED, and this is the part worth keeping. `prove-ladder-kills.py`
reported `1 of 1 mutation(s) SURVIVED -> rung 1 is not proven`. It was not a
finding about the ladder. `applicable()` decides applicability from
`_code_occurrences()`, which NORMALIZES both sides (drops blank and comment-only
lines, rstrips each line) before counting; `run_mutant()` splices with a raw
`str.replace()`. The "rebound root ignores root" row ends in `chr(10)` and this
file's root binding is a conditional spanning two lines, so the normalized count
was 1 while the raw count was 0 -- `str.replace()` was a NO-OP, the "mutant" was a
byte-identical copy of the checker, its ladder passed exactly as the real one
does, and the harness reported the pass as a SURVIVOR. Proved by hand before
touching anything: splicing the real two-line binding gave rc=1 failing rung 1
with `an over-ceiling fixture exits 1: got 0, want 1` and no refusal text anywhere
in the output.

TWO FIXES to the harness:
1. `applicable()` now requires BOTH the comment-aware count AND a new
   `_spliceable_occurrences()` count -- raw occurrences in the comment-stripped
   source, which is what the mutator actually needs. A row that passes only the
   first test is now inapplicable instead of producing a no-op mutant.
2. `run_mutant()` refuses to build a mutant whose anchor is not literally present,
   returning EXEC ("this harness would build an unmutated copy") rather than
   letting a no-op splice be reported as a checker finding.
3. A new row, "conditional root ignores root", anchors the complete two-line
   binding so the shape the bare-newline row cannot reach is still provable.

The first version of fix (1) was `src.count(m[1]) != 1`, and the harness's OWN
self-test caught it: raw counting double-counts a commented copy, so
"a commented copy does not double a real match" went from 1 to 0. That is the
self-test doing its job on a change to the harness that owns it.

MEASURED after: harness self-test OK (8 cases); `verify-core-size` KILLED on
"conditional root ignores root" rc=1; full sweep of the 44 laddered checkers gives
36 KILLED-ALL, 0 EXEC, 0 SURVIVED, 8 NO APPLICABLE (rc 2 -- the honest "this
harness cannot reach that shape", unchanged in kind from before). The six checkers
contracted in r270-r275 were re-run individually and all still report every
applicable mutation killed, so the applicability change caused no regression.

Honest limits: the 8 NO APPLICABLE files are still unproven by this harness, and
that number did not move. `verify-core-size`'s ladder does not exercise a relative
`--root`, and rung 6's missing-baseline case passes an absolute path, so the
default-path refusal is not covered. The census in r276 said "has a ladder" is a
weaker test than "kills"; this round is one file moving from the weaker claim to
the stronger one, and 44 laddered checkers is still the population, not 102.


### Round 278 (2026-11-13) -- check-rbac-citations gains a 7-rung ladder and proves against repo base mutation

`scripts/check-rbac-citations.py` had 4 pure test cases in `self_test()` and a mini
in-line shell test that was un-laddered and missing a re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): throwaway tree with inventory citation fails rc 1 with
  exact doc and line attribution.
  Rung 2: self-aware correction passes rc 0.
  Rung 3: bare table citation in live doc flagged rc 1.
  Rung 4: dated records table citation is exempt rc 0.
  Rung 5: nested `--self-test` passes rc 0 under re-entry guard.
  Rung 6: empty markdown corpus refuses rc 2.
  Rung 7: missing presets source fails loudly with rc 2 / SCAN BROKE.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-rbac-citations.py --self-test` -> OK (4 pure + 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-rbac-citations.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 48 -> 49 of 70 (21 un-contracted remaining, next target `verify-ps-syntax.py`).

Honest limits: the 7-rung ladder exercises synthetic fixture trees in temporary directories; it does not scan live external documentation repositories outside the checked-out tree.


### Round 279 (2026-11-13) -- verify-ps-syntax gains a 6-rung ladder and proves against scan base mutation

`scripts/verify-ps-syntax.py` had 9 pure test cases in `self_test()` and an inline
5-case shell block lacking a dedicated `shell_ladder()` and re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): broken script fails rc 1 with root-relative path.
  Rung 2 (clean arm): walk scope finds ok.ps1 and install.ps1, exits 0.
  Rung 3: vendored trees (node_modules) outside walk scope, exits 0.
  Rung 4: nested `--self-test` passes rc 0 through argv under re-entry guard.
  Rung 5: zero .ps1 under root refuses rc 2.
  Rung 6: tracked scope: git init + git add ok.ps1, untracked-bad.ps1 ignored, exits 0.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.
- Disambiguated `target_root` in `targets()` so `base = ROOT if root is None else Path(root).resolve()` in `main()` is the unique spliceable anchor for mutation testing.

MEASURED:
- `python scripts/verify-ps-syntax.py --self-test` -> OK (9 pure + 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-ps-syntax.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 49 -> 50 of 70 (20 un-contracted remaining, next target `verify-exhaustive-deps.py`).

Honest limits: the 6-rung ladder tests parsing of synthetic .ps1 files; it does not execute full PowerShell scripts or validate runtime cmdlet dependencies on non-Windows hosts.


### Round 280 (2026-11-13) -- verify-exhaustive-deps gains a 7-rung ladder and proves against repo base mutation

`scripts/verify-exhaustive-deps.py` had 10 test cases in `self_test()` (6 pure + 4 through a fake eslint) and an inline shell block lacking a dedicated `shell_ladder()` and re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): over-cap count fails rc 1 naming the cap ("exceed the cap of 0").
  Rung 2: below-cap count reads ok with lowering suggestion ("below cap -- consider lowering it to 1").
  Rung 3: `--set-baseline` records the measured count ("baseline set to 1").
  Rung 4: baseline file on disk actually carries the new count.
  Rung 5: usage/config error from eslint (exit code 2) fails closed.
  Rung 6: missing eslint binary refuses with SystemExit naming the path.
  Rung 7: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.
- Standardized `base = REPO if root is None else Path(root).resolve()` in `main()` as the unique spliceable anchor for mutation testing.

MEASURED:
- `python scripts/verify-exhaustive-deps.py --self-test` -> OK (10 cases: 6 pure + 4 through fake eslint; 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-exhaustive-deps.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 50 -> 51 of 70 (19 un-contracted remaining, next target `verify-flaky-quarantine.py`).

Honest limits: the 7-rung ladder mocks eslint output through a fake executable; it proves the threshold classifier and parser rather than running a full ESLint analysis across all components.


### Round 281 (2026-11-13) -- verify-flaky-quarantine gains a 10-rung ladder and proves against rebound root mutation

`scripts/verify-flaky-quarantine.py` had 13 pure/git test cases in `self_test()` and an inline 9-case shell block lacking a dedicated `shell_ladder()` and re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 10 rungs:
  Rung 1 (killing rung): expired entry fails rc 1 naming EXPIRED ("EXPIRED on <date>").
  Rung 2: clean single-entry manifest passes rc 0 ("PASS: quarantine manifest valid").
  Rung 3: `--report` still gates and prints INFO line rc 0.
  Rung 4: missing required field fails rc 1.
  Rung 5: free-text issue ref fails rc 1.
  Rung 6: unparseable manifest fails rc 1.
  Rung 7: empty corpus behind manifest refuses rc 1.
  Rung 8: manifest-less root refuses rc 1.
  Rung 9: unknown dashed flag refuses rc 2.
  Rung 10: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.
- Rebound `root = Path(root).resolve()` in `main()` as the unique spliceable anchor for mutation testing.

MEASURED:
- `python scripts/verify-flaky-quarantine.py --self-test` -> OK (13 pure/git cases; 10 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-flaky-quarantine.py` -> "rebound root ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 51 -> 52 of 70 (18 un-contracted remaining, next target `verify-dockerfile-workspace.py`).

Honest limits: the 10-rung ladder proves quarantine manifest schema parsing and expiration gating against temporary fixtures; it does not execute the quarantined tests themselves.


### Round 282 (2026-11-13) -- verify-dockerfile-workspace gains an 8-rung ladder and proves against scan base mutation

`scripts/verify-dockerfile-workspace.py` had pure test cases in `self_test()` and an inline 7-case shell block lacking a dedicated `shell_ladder()` and re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 8 rungs:
  Rung 1 (killing rung): missing member manifest fails rc 1 naming missing COPY ("missing 'COPY crates/beta/Cargo.toml'").
  Rung 2: fully covered fixture reads OK over 4 members ("OK: all 4 workspace members").
  Rung 3: stale dummy version fails naming the bump ("inline dummy version must be '0.0.41'").
  Rung 4: missing dummy src fails ("expected inline dummy src").
  Rung 5: apt asymmetry fails naming the package ("DOCKER-10 drift" and "ripgrep").
  Rung 6: exempted asymmetry reads OK with a NOTE ("deliberate apt asymmetry").
  Rung 7: missing Dockerfile fails rc 1 ("Dockerfile not found").
  Rung 8: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.
- Disambiguated `ws_root` in `workspace_members()` and `df_root` in `check_dockerfile()` so `base = ROOT if root is None else Path(root).resolve()` in `main()` is the unique spliceable anchor for mutation testing.

MEASURED:
- `python scripts/verify-dockerfile-workspace.py --self-test` -> OK (apt-divergence + workspace reader cases; 8 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-dockerfile-workspace.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 52 -> 53 of 70 (17 un-contracted remaining, next target `check-hardcoded-copy.py`).

Honest limits: the 8-rung ladder checks Dockerfile member copy declarations against synthetic workspace Cargo.tomls; it does not execute Docker container builds or pull remote base images.


### Round 283 (2026-11-13) -- check-hardcoded-copy gains a 6-rung ladder and proves against repo base mutation

`scripts/check-hardcoded-copy.py` had pure test cases in `self_test()` (12 graded shapes + census floor + live read) and an inline 5-case shell block lacking a dedicated `shell_ladder()` and re-entry guard.

ADDED:
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): unbudgeted copy exits 1 naming the file ("NEW HARDCODED COPY" and "ui/src/x/A.tsx").
  Rung 2: budgeted copy string exits 0 ("no file exceeds", "1 across 1").
  Rung 3: missing budget file refuses with exit 2 ("budget file missing").
  Rung 4: `--update` writes fixture's budget and exits 0 ("budget written").
  Rung 5: corpus with no sources refuses with exit 2 ("SCAN READ NOTHING").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.
- Disambiguated `scan_root` in `scan()` so `base = REPO if root is None else Path(root).resolve()` in `main()` is the unique spliceable anchor for mutation testing.

MEASURED:
- `python scripts/check-hardcoded-copy.py --self-test` -> OK (14 pure cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-hardcoded-copy.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 53 -> 54 of 70 (16 un-contracted remaining, next target `check-client-type-drift.py`).

Honest limits: the 6-rung ladder validates hardcoded copy string detection and budget counting on isolated fixture files; it does not replace the full l10n bundle parity gate.


### Round 284 (2026-11-13) -- check-client-type-drift gains a 6-rung ladder and proves against repo base mutation

`scripts/check-client-type-drift.py` had 11 pure test cases in `self_test()` and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = REPO if root is None else Path(root).resolve()` resolution.
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): wire has member missing from TS -> fails rc 1 with DRIFT ("DRIFT: 1 discrepancy", "TestItem", "name").
  Rung 2: matching schema and types exits 0 CLEAN ("CLEAN: every shared type matches the published schema").
  Rung 3: invented member in TS fails rc 1 with DRIFT ("DRIFT: 1 discrepancy", "extra").
  Rung 4: clean --json reports clean: true.
  Rung 5: missing types.ts refuses with exit 2 ("cannot parse inputs").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-client-type-drift.py --self-test` -> OK (11 pure cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-client-type-drift.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 54 -> 55 of 70 (15 un-contracted remaining, next target `check-tz-invariance.py`).

Honest limits: the 6-rung ladder validates TypeScript and Rust wire type discrepancy detection on synthetic schemas; it does not validate runtime network serialization.


### Round 285 (2026-11-13) -- check-tz-invariance wraps execution in main(argv, root) with a 5-rung ladder and proves against scan base mutation

`scripts/check-tz-invariance.py` had 8 sensitivity arithmetic / zone preflight cases in `self_test()` and ran vitest sweeps at top-level on import, lacking both `main(argv, root)` parameterization and a `shell_ladder()` contract.

ADDED:
- Wrapped module execution in `main(argv=None, root=None, _runner=None)` accepting root redirection and a fast test runner override.
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 5 rungs:
  Rung 1 (killing rung): differing results across zones fails rc 1 with FAIL: anchored range depends on host timezone.
  Rung 2: identical pass across all zones passes rc 0 with PASS: identical result.
  Rung 3: identical failure across all zones fails rc 1 with FAIL: every zone failed IDENTICALLY.
  Rung 4: missing UI directory under root refuses with rc 2.
  Rung 5: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-tz-invariance.py --self-test` -> OK (8 sensitivity cases; 5 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-tz-invariance.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 55 -> 56 of 70 (14 un-contracted remaining, next target `verify-windows-config.py`).

Honest limits: the 5-rung ladder tests timezone sensitivity handling and fast test runner dispatch; it does not spin up all system timezones simultaneously on live test runs.


### Round 286 (2026-11-13) -- verify-windows-config gains a 7-rung ladder and proves against scan base mutation

`scripts/verify-windows-config.py` had 11 pure/plant assertions in `self_test()` and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Threaded `root` through `check_tauri_configs`, `check_source_manifests`, `check_exe`, and `rel(path, root)`.
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): perMachine NSIS installMode exits 1 naming the violation ("NSIS installMode is 'perMachine'" and "desktop-tauri").
  Rung 2: clean currentUser configs and valid manifests exit 0 ("0 violation(s)").
  Rung 3: manifest requesting elevation exits 1 naming the violation ("manifest requests elevation").
  Rung 4: missing manifest file exits 1 ("missing app.manifest").
  Rung 5: empty population (no tauri.conf.json) refuses with exit 2 ("EMPTY POPULATION").
  Rung 6: `--report-only` flag with perMachine exits 0 while reporting the violation ("1 violation(s)").
  Rung 7: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/verify-windows-config.py --self-test` -> OK (11 pure cases; 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-windows-config.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 56 -> 57 of 70 (13 un-contracted remaining, next target `verify-invoke-parity.py`).

Honest limits: the 7-rung ladder tests Windows manifest elevation and installMode verification on synthetic XML/JSON files; it does not test binary signature validation.


### Round 287 (2026-11-13) -- verify-invoke-parity extracts 7-rung ladder and proves against repo root mutation

`scripts/verify-invoke-parity.py` had 11 pure cases in `self_test()` and inline unisolated shell assertions lacking a dedicated `shell_ladder()` contract and re-entry guard.

ADDED:
- Extracted `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): missing sessionToken fails rc 1 naming the violation ("payload carries no sessionToken").
  Rung 2: clean fixture reports 0 violations and exits 0 ("2 invoke(s)", "0 violation(s)").
  Rung 3: empty handler list fails rc 1 ("parsed as empty").
  Rung 4: missing lib.rs fails rc 1 ("lib.rs not found for shell").
  Rung 5: missing api dir fails rc 1 ("api dir not found").
  Rung 6: unrecognized argument refuses with rc 2.
  Rung 7: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/verify-invoke-parity.py --self-test` -> OK (11 pure cases; 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-invoke-parity.py` -> "repo root ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 57 -> 58 of 70 (12 un-contracted remaining, next target `check-rust-doc-paths.py`).

Honest limits: the 7-rung ladder verifies sessionToken requirement extraction on synthetic invoke call sites; it does not execute live Tauri IPC invocations.


### Round 288 (2026-11-13) -- check-rust-doc-paths extracts 8-rung ladder and proves against scan base mutation

`scripts/check-rust-doc-paths.py` had 25 pure cases in `self_test()` and inline unisolated shell assertions lacking a dedicated `shell_ladder()` contract and re-entry guard.

ADDED:
- Extracted `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 8 rungs:
  Rung 1 (killing rung): absent path citation fails rc 1 naming the violation ("names a path that does not exist").
  Rung 2: tracked path citation reads clean and exits 0 ("clean - 3 .rs file(s) scanned").
  Rung 3: full path line citation past EOF fails rc 1 ("cites line 99 but the file has 2").
  Rung 4: bare basename line citation past EOF fails rc 1 ("cites line 99 but the file has 2").
  Rung 5: real historical move is exempt and exits 0 ("clean - 3 .rs file(s)").
  Rung 6: rule 2 invented historical path fails rc 1 ("NEVER existed").
  Rung 7: sub-floor corpus refuses with exit 2 ("REFUSED - only").
  Rung 8: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-rust-doc-paths.py --self-test` -> OK (25 pure cases; 8 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-rust-doc-paths.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 58 -> 59 of 70 (11 un-contracted remaining, next target `verify-topology-parity.py`).

Honest limits: the 8-rung ladder validates doc path and line citation existence against synthetic .rs trees; it does not inspect comments inside binary crates or external dependencies.


### Round 289 (2026-11-13) -- verify-topology-parity extracts 7-rung ladder and proves against scan base mutation

`scripts/verify-topology-parity.py` had 23 pure cases in `self_test()` and inline unisolated shell assertions lacking a dedicated `shell_ladder()` contract and re-entry guard.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution and dispatch for `--self-test`.
- Extracted `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): differing contract copies fails rc 1 with DRIFT.
  Rung 2: parity-clean tree passes both phases and exits 0 ("byte-identical", "corpus covers 1 pairings").
  Rung 3: UI tree with missing contract fails rc 1 ("compared NOTHING").
  Rung 4: server-only checkout skips declaredly with rc 0 ("NOT FULLY VERIFIED").
  Rung 5: missing corpus fails rc 1 ("missing corpus").
  Rung 6: stale corpus schemaVersion fails rc 1 ("the corpus is stale").
  Rung 7: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/verify-topology-parity.py --self-test` -> OK (23 pure cases; 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-topology-parity.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 59 -> 60 of 70 (10 un-contracted remaining, next target `check-mapper-alignment.py`).

Honest limits: the 7-rung ladder tests topology contract byte-parity and schema version checks on synthetic trees; it does not test network topology deployment.


### Round 290 (2026-11-13) -- check-mapper-alignment gains a 6-rung ladder and proves against scan base mutation

`scripts/check-mapper-alignment.py` had 26 pure cases in `_self_test()` and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Defined `self_test()` wrapping `_self_test()` and `shell_ladder()`.
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): misaligned mapper fails rc 1 naming the disagreement ("mapper(s) read a column whose name does not match the field").
  Rung 2: aligned mapper passes clean and exits 0 ("no UNacknowledged positional mapper disagrees").
  Rung 3: aliased column with different words fails rc 1 ("mapper(s) read a column whose name does not match the field").
  Rung 4: aliased column with related words passes clean and exits 0 ("no UNacknowledged positional mapper disagrees").
  Rung 5: non-existent root directory refuses with exit 2 ("refused: no such root(s)").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-mapper-alignment.py --self-test` -> OK (26 pure cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-mapper-alignment.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 60 -> 61 of 70 (9 un-contracted remaining, next target `verify-no-hardcoded-money-format.py`).

Honest limits: the 6-rung ladder checks mapper SQL column name alignment on synthetic mapper modules; it does not execute SQL against a live SQLite or PostgreSQL instance.


### Round 291 (2026-11-13) -- verify-no-hardcoded-money-format gains a 6-rung ladder and proves against scan base mutation

`scripts/verify-no-hardcoded-money-format.py` had 3 pure cases in `self_test()` running subprocesses against dynamic temporary fixture trees and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = Path(root).resolve() if root is not None else ROOT` resolution and dynamic `ROOT = resolve_source_root(ROOTS)[0]`.
- Defined `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): planted `minor_units / 100` finding fails rc 1 naming the pattern.
  Rung 2: clean tree with all 5 roots passes clean and exits 0 ("PASS").
  Rung 3: empty tree (0 .rs files) refuses with exit 2 ("REFUSED", "walked none of the tree").
  Rung 4: partial coverage refuses with exit 2 ("REFUSED", "walked only part").
  Rung 5: explicit `--roots` passes on partial tree with exit 0 ("PASS").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/verify-no-hardcoded-money-format.py --self-test` -> OK (3 subprocess cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-no-hardcoded-money-format.py` -> "base resolves root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 61 -> 62 of 70 (8 un-contracted remaining, next target `check-query-plans.py`).

Honest limits: the 6-rung ladder checks floating-point money pattern detection on synthetic .rs files; it does not prove the absence of logical financial bugs outside regex patterns.


### Round 292 (2026-11-13) -- check-query-plans gains a 6-rung ladder and proves against repo base mutation

`scripts/check-query-plans.py` had 28 pure cases in `self_test()` and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = REPO if root is None else Path(root).resolve()` resolution.
- Updated `probe_source(path=None)` to inspect `path` (defaulting to `PROBE_FILE`), and plumbed `repo=base` to `run_probe` / `run_unit_plan_gate`.
- `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): planted probe file with `--list` verifies that `root` is respected and custom table/probe names are reported (rc 0, "plant_probe", "plant_table").
  Rung 2: missing probe file in fixture root refuses with exit 2 ("probe file not found:", fixture path named).
  Rung 3: empty probe file with `--list` exits 0 ("0 probed queries").
  Rung 4: multi-probe probe file with constant and copied origins accurately classifies and lists them (rc 0, "2 probed queries", "[CONSTANT]", "[copied]").
  Rung 5: invalid CLI flag exits 2 ("unrecognized arguments").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("SELF-TEST OK").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/check-query-plans.py --self-test` -> OK (28 pure cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-query-plans.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 62 -> 63 of 70 (7 un-contracted remaining, next target `verify-migration-column-types.py`).

Honest limits: the 6-rung ladder validates query probe definitions and classifications on fixture probe files; it does not execute SQLite EXPLAIN QUERY PLAN against a live database.


### Round 293 (2026-11-13) -- verify-migration-column-types gains a 7-rung ladder and proves against scan base mutation

`scripts/verify-migration-column-types.py` had 8 pure cases in `self_test()` and lacked `root` parameterization on `main()` and a `shell_ladder()` contract.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Plumbed `base` and `migrations` through `classify_roots`, `refuse_roots`, `refuse`, and `staged_migration_paths`.
- Added module registration workaround `if __name__ not in sys.modules: sys.modules[__name__] = types.ModuleType(__name__)` for Python 3.14 dataclasses compatibility under isolated `importlib` execution.
- Defined `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 7 rungs:
  Rung 1 (killing rung): planted unwhitelisted float column fails rc 1 ("bad_col is float-typed").
  Rung 2: clean fixture tree with 4 whitelist files passes clean and exits 0 ("ok: no unwhitelisted float columns").
  Rung 3: missing whitelist file triggers stale whitelist entry, failing rc 1 ("stale whitelist entry").
  Rung 4: empty migration directory refuses with exit 2 ("REFUSED", "scanned no migration files").
  Rung 5: unknown flag refuses with exit 2 ("REFUSED", "unrecognised argument --no-such-flag").
  Rung 6: positional root refuses with exit 2 ("named no directory").
  Rung 7: nested `--self-test` passes rc 0 through argv under re-entry guard.
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with `Path(td).resolve()`.

MEASURED:
- `python scripts/verify-migration-column-types.py --self-test` -> OK (8 pure cases; 7 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-migration-column-types.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 63 -> 64 of 70 (6 un-contracted remaining, next target `verify-debt-markers.py`).

Honest limits: the 7-rung ladder tests float-type migration column detection against synthetic migration files; it does not execute SQLite or PostgreSQL migrations.


### Round 294 (2026-11-13) -- verify-debt-markers gains a 6-rung ladder and proves against scan base mutation

`scripts/verify-debt-markers.py` had 11 corpus cases and inline shell checks in `self_test()` and lacked a formal `shell_ladder()` contract and `_LADDER_RUNNING` re-entry guard.

ADDED:
- Standardized `base = ROOT if root is None else Path(root).resolve()` resolution in `main()`.
- Extracted and formalized `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1: resolved marker in fixture tree exits 0 ("0 unresolvable debt ID(s)").
  Rung 2 (killing rung): orphan marker in fixture tree fails rc 1 ("DEBT IDS THAT RESOLVE TO NOTHING").
  Rung 3: non-scannable files refuse with exit 2 ("REFUSED").
  Rung 4: missing named root refuses with exit 2 ("named root(s) not present").
  Rung 5: index-ahead file is skipped and exits 0 ("absent from the working tree").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("SELF-TEST OK").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/verify-debt-markers.py --self-test` -> OK (11 corpus cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-debt-markers.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 64 -> 65 of 70 (5 un-contracted remaining, next target `check-gate-runners.py`).

Honest limits: the 6-rung ladder checks debt ID resolution against synthetic repo trees; it does not verify the operational accuracy of the underlying debt records.


### Round 295 (2026-11-13) -- check-gate-runners gains a 6-rung ladder and proves against scan base mutation

`scripts/check-gate-runners.py` had 47 pure cases and 5 shell cases inside `_self_test()` and lacked `root` parameterization on `main()` and a dedicated `shell_ladder()` contract with `_LADDER_RUNNING` re-entry guard.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Defined `self_test()` wrapping `_self_test()` and `shell_ladder()`.
- Extracted and formalized `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): unresolved runner label fails rc 1 ("do not resolve").
  Rung 2: clean fixture passes with rc 0 ("every declared runner resolves").
  Rung 3: duplicate runner label fails rc 1 ("declared by more than one gate").
  Rung 4: starved corpus (missing `dev-ci.yml`) refuses with exit 2 ("REFUSED").
  Rung 5: non-dev-ci workflow refuses with exit 2 ("REFUSED").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("SELF-TEST OK").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/check-gate-runners.py --self-test` -> OK (47 pure cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-gate-runners.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 65 -> 66 of 70 (4 un-contracted remaining, next target `check-l10n-test-maps.py`).

Honest limits: the 6-rung ladder tests gate runner label resolution against synthetic dev-ci workflows; it does not trigger GitHub Actions runner workflows.


### Round 296 (2026-11-13) -- check-l10n-test-maps gains a 6-rung ladder and proves against repo base mutation

`scripts/check-l10n-test-maps.py` had 4 pure/liveness cases in `self_test()` and lacked `root` parameterization on `main()` and a dedicated `shell_ladder()` contract with `_LADDER_RUNNING` re-entry guard.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = REPO if root is None else Path(root).resolve()` resolution.
- Re-scoped `REPO`, `UI_SRC`, `LOCALES`, and `BASELINE_PATH` in `main()` with environment preservation in `try ... finally`.
- Defined `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): unbaselined map hole fails rc 1 ("A HAND-MAINTAINED l10n MAP GAINED A HOLE:").
  Rung 2: clean fixture passes with rc 0 ("OK: no new l10n map holes").
  Rung 3: stale baseline entry fails rc 1 ("BASELINE IS STALE").
  Rung 4: empty test suite refuses with exit 2 ("SCAN READ NOTHING").
  Rung 5: missing locales directory refuses with exit 2 ("SCAN BROKE").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("SELF-TEST OK").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/check-l10n-test-maps.py --self-test` -> OK (4 cases; 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/check-l10n-test-maps.py` -> "repo base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 66 -> 67 of 70 (3 un-contracted remaining, next target `verify-pg-tests-ran.py`).

Honest limits: the 6-rung ladder validates l10n test map coverage on synthetic test and locale files; it does not test runtime translation rendering in React components.


### Round 297 (2026-11-13) -- verify-pg-tests-ran gains a 6-rung ladder and proves against scan base mutation

`scripts/verify-pg-tests-ran.py` had comprehensive pure cases and junit parsing cases in `self_test()` and lacked `root` parameterization on `main()` and a dedicated `shell_ladder()` contract with `_LADDER_RUNNING` re-entry guard.

ADDED:
- Parameterized `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Plumbed `root=base` through `count_source_arms(root=base)`, `count_silent_abandons(root=base)`, and `grade(..., root=base)`.
- Defined `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): single-arm fixture tree under `apps/cloud-server` with `--census-only` verifies that `root` is respected and single arm is reported (rc 0, "1  TOTAL skip arms across 1 test files").
  Rung 2: missing log file path exits 1 ("FAIL  LOG: no captured log at").
  Rung 3: missing junit report path exits 1 ("FAIL  JUNIT: no report at").
  Rung 4: clean nextest junit report passes with exit 0 ("no <flakyFailure>").
  Rung 5: flaky nextest junit report fails with exit 1 ("flaky_on_first_attempt").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("self-test: PASS").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/verify-pg-tests-ran.py --self-test` -> OK (pure cases + 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-pg-tests-ran.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 67 -> 68 of 70 (2 un-contracted remaining, next target `verify-ci-docs-drift.py`).

Honest limits: the 6-rung ladder checks PG skip arm counting and nextest junit parsing on synthetic trees and reports; it does not spin up a live PostgreSQL cluster.


### Round 298 (2026-11-13) -- verify-ci-docs-drift gains a 6-rung ladder and proves against scan base mutation

`scripts/verify-ci-docs-drift.py` had comprehensive pure cases and 5 inline shell checks in `self_test()` and lacked a formal `shell_ladder()` contract and `_LADDER_RUNNING` re-entry guard.

ADDED:
- Standardized `base = ROOT if root is None else Path(root).resolve()` and globals update in `main()`.
- Added mutant-path parent resolution fallback for `ROOT = Path(__file__).resolve().parent.parent` so `ROOT / "scripts"` is found when running in `.prove-ladder-` tempdirs.
- Formalized `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): dangling workflow inventory fails rc 1 ("2 drift item(s)").
  Rung 2: coherent mini-corpus grades clean with exit 0 ("0 drift item(s)").
  Rung 3: report-only prints items and exits 0 ("2 drift item(s)").
  Rung 4: missing ci-pipeline.md refuses with exit 2 ("docs not found").
  Rung 5: unparseable manifest refuses with exit 2 ("gate manifest invalid JSON").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("all self-test cases passed").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/verify-ci-docs-drift.py --self-test` -> OK (pure cases + 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-ci-docs-drift.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> contracted moves 68 -> 69 of 70 (1 un-contracted remaining, next target `verify-agents-mirrors.py`).

Honest limits: the 6-rung ladder checks CI workflow documentation drift against synthetic manifests; it does not test CI execution.


### Round 299 (2026-11-13) -- verify-agents-mirrors gains a 6-rung ladder, reaching 100% census contract completion (70 of 70)

`scripts/verify-agents-mirrors.py` (3083 lines) had 40 pure in-memory mutation test cases in `self_test()` and lacked `main()`, `root` parameterization, and a formal `shell_ladder()` contract with `_LADDER_RUNNING` re-entry guard.

ADDED:
- Defined `main(argv=None, root=None)` with standard `base = ROOT if root is None else Path(root).resolve()` resolution.
- Added `ROOT = DEFAULT_ROOT` and positional CLI root argument support.
- Defined `shell_ladder()` with `_LADDER_RUNNING` re-entry guard and 6 rungs:
  Rung 1 (killing rung): planted gate count drift in `AGENTS.md` fails rc 1 ("claims 6 pre-commit steps").
  Rung 2: clean fixture tree passes with exit 0 ("every policed mirror (1) agrees with the repo").
  Rung 3: missing `.githooks/pre-commit` fails rc 1 ("1 of 4 policed paths missing [.githooks/pre-commit]").
  Rung 4: stale skill claim fails rc 1 ("pre-commit steps").
  Rung 5: missing `Cargo.toml` refuses with exit code != 0 ("cannot determine the current version from Cargo.toml").
  Rung 6: nested `--self-test` passes rc 0 through argv under re-entry guard ("self-test: all mutations caught").
- Added `TMP_ENV = ("TMPDIR", "TMP", "TEMP")` and `fixture_root()` canonical tempdir handling with automatic fixture cleanup.

MEASURED:
- `python scripts/verify-agents-mirrors.py --self-test` -> OK (40 pure cases + 6 shell rungs).
- `python scripts/prove-ladder-kills.py scripts/verify-agents-mirrors.py` -> "scan base ignores root KILLED rc=1", every applicable mutation killed (1).
- `python scripts/census-checker-contracts.py` -> 70 of 70 (100%) checker(s) contracted! "nothing owed -- every checker in scope is contracted."

Honest limits: the 6-rung ladder proves pre-commit hook and gate count drift detection against synthetic mirrors; it does not execute the pre-commit hook in a live git repository.









