#!/usr/bin/env python3
"""Do the paths cited by OPEN plan rows still exist in the tree?

Written for `todo-refactor-kasirmu-app-agents-3.md`, whose rows carry their receipts as backticked
paths and line numbers. A row whose cited file has been renamed or deleted is a row whose premise
has expired, and reading 14 long rows by eye to find out is not a check anyone repeats.

WHAT THIS CAN AND CANNOT SAY, stated because the first run answered its own question wrongly:
it grades EXISTENCE, never truth. Run against the current ledger it reported one absent path,
`ui/src/api/index.ts`, and that was a FALSE POSITIVE -- the row cites it precisely because it does
not exist ("`ui/src/api/index.ts` does not exist and no file in `ui/src/api` matches
`export * from` (0 files)"), the absence being the evidence for a caller-census claim. So a
citation inside a sentence carrying a negation cue is counted separately and never reported as
stale. That is a heuristic, it is labelled as one in the output, and it errs in the direction of
silence: the safe reading of any hit here is "go look", not "this row is wrong".

Line numbers cited in backticks (`file.rs:123`) are deliberately NOT checked -- the PATH
before the colon is, so a line-cited row is graded on existence like any other. They were checked
once by hand this session and one of them had already rotted (a peer deleted a file and shifted
the rest), and a tool that reports stale line numbers on every row would drown the path findings in
noise this ledger's own convention already disowns: names carry, lines rot.

Wired 2026-12-25 (Doc Auditor item 4): moved from .agents/scripts/ to
scripts/verify/ so the roster meta-gates can see it, and the default corpus
retargeted from the archived refactor ledger (red by design: its stale paths
are historical record, journal Round 233) to docs/plans/_active/*.md. A row
whose cited path is historical or to-be-created carries
<!-- plan-citation: ok: reason --> on the row line or the line above; the
suppression is counted in the output, never silent. Baseline at wiring:
_active denominator was 0 citations after the done-but-active plans were
archived the same day, so this gate guards future citations -- the next
plan row citing a moved path fails the rename change itself (static-gates).

Usage:
    python3 scripts/verify/verify-plan-citations.py [path/to/plan.md ...]
    python3 scripts/verify/verify-plan-citations.py --self-test
"""
from __future__ import annotations

import pathlib
import re
import sys

# Three levels up: this file lives in `scripts/verify/`, so `parent.parent`
# is `scripts` and every citation would be graded against the wrong directory
# (the bug that bit when it lived in `.agents/scripts/`; same depth, same fix).
# The self-test cannot catch a wrong ROOT: `self_test()` overwrites ROOT with
# its own temp tree, so it is green while a real run is wrong.
ROOT = pathlib.Path(__file__).resolve().parent.parent.parent

# Re-entry guard for the strict-argv self-test cases below: they call
# main() in-process, so if main() ever regresses to running the
# self-test for a companion-carrying argv, the nested self-test must
# skip the argv cases instead of recursing until RecursionError --
# the outer case then sees rc 0 and reports WRONG, which is the
# clean failure that names the regression.
_SELF_TEST_ARGV_PROBE = False

ROW_RE = re.compile(r"^[ \t]*[-*][ \t]+\[[ \t]\][ \t]+(.*)$", re.M)
# The optional :line / :line-line suffix is INSIDE the backticks but OUTSIDE the capture:
# line numbers are not graded (header), the path is. Without the suffix group the closing
# backtick never follows the path characters, so a line-cited row matched NOTHING and was
# silently ungraded -- measured 2026-12-29, 3 of 6 fixture citations invisible.
CITE_RE = re.compile(
    r"`((?:ui|apps|crates|scripts|docs|packages|modules|platform|tests)/[A-Za-z0-9_./+-]*?)"
    r"(?::\d+(?:-\d+)?)?`"
)
# Cues that the sentence is ASSERTING an absence. Deliberately narrow: a lead worth reading is a
# path cited as present whose file is gone, and mis-firing in that direction costs a wasted look.
NEGATION_RE = re.compile(
    r"does not exist|doesn't exist|no such|not present|do not exist|absent|nowhere|deleted|"
    r"retired|removed|0 files|0 matches|returns nothing|cannot be found",
    re.I,
)


def classify(text: str, start: int, end: int) -> str:
    """Was this citation asserted as absent by its own sentence?"""
    lo = max(start - 240, text.rfind("\n", 0, start) + 1)
    # The cue must belong to the citation's OWN sentence (docstring): a "deleted" in the
    # sentence before a plain citation reclassified it as asserted-absent and the stale
    # path was never reported -- measured 2026-12-29. Advance lo past the last sentence
    # boundary before the citation; offsets are relative to the ORIGINAL lo, so collect
    # them before moving it (moving lo inside the loop double-counts later boundaries).
    boundaries = [m.end() for m in re.finditer(r"[.!?]\s", text[lo:start])]
    if boundaries:
        lo += boundaries[-1]
    hi = text.find(".", end)
    hi = len(text) if hi < 0 else min(hi + 1, len(text), end + 240)
    return "asserted-absent" if NEGATION_RE.search(text[lo:hi]) else "asserted-present"


def check(plan: pathlib.Path) -> tuple[int, int, int, list[str]]:
    body = plan.read_text(encoding="utf-8", errors="replace")
    rows = ROW_RE.findall(body)
    cited = present = absent_cues = suppressed = 0
    stale: list[str] = []
    for m in CITE_RE.finditer(body):
        # Only count citations that live inside an OPEN row; a closed row is a historical record
        # and its paths are allowed to have moved, which is what "historical" means here.
        line_start = body.rfind("\n", 0, m.start()) + 1
        line = body[line_start:body.find("\n", line_start)]
        if not re.match(r"^[ \t]*[-*][ \t]+\[[ \t]\]", line):
            continue
        path = re.sub(r":\d+(?:-\d+)?$", "", m.group(1)).rstrip(".,;:")
        if "*" in path or " " in path or path.endswith("/"):
            continue
        cited += 1
        target = ROOT / path
        if target.exists():
            present += 1
            continue
        if classify(body, m.start(), m.end()) == "asserted-absent":
            absent_cues += 1
            continue
        prev_start = body.rfind("\n", 0, line_start - 1) + 1 if line_start else 0
        prev_line = body[prev_start:line_start]
        if "plan-citation: ok" in line or "plan-citation: ok" in prev_line:
            suppressed += 1
            continue
        stale.append(path)
    return len(rows), cited, present, (absent_cues, suppressed, stale)  # type: ignore[return-value]


def self_test() -> int:
    """Fixtures, on a temp tree, for the four directions that matter.

    The case that earns the file its place is (c): an absent path inside a negated sentence must
    NOT be reported, because that is the exact false positive this tool produced on its first run
    against the real ledger.
    """
    import tempfile

    ok = bad = 0

    def case(label: str, cond: bool) -> None:
        nonlocal ok, bad
        if cond:
            ok += 1
            print(f"  ok    {label}")
        else:
            bad += 1
            print(f"  WRONG {label}")

    with tempfile.TemporaryDirectory() as td:
        root = pathlib.Path(td)
        (root / "ui" / "src").mkdir(parents=True)
        (root / "ui" / "src" / "real.ts").write_text("x\n", encoding="utf-8")
        plan = root / "plan.md"
        globals()["ROOT"] = root
        plan.write_text(
            "\n".join([
                "- [ ] **A · present path.** Calls `ui/src/real.ts` today.",
                "- [ ] **B · gone path.** Writes into `ui/src/gone.ts` and nothing else.",
                "- [ ] **C · asserted absence.** `ui/src/none.ts` does not exist, so no barrel hides a caller.",
                "- [x] **D · closed row.** Its `ui/src/gone2.ts` is history and not graded.",
                "- [ ] **E · not a path.** Mentions `some_local_var` and `docs/a *.ts` glob.",
                "- [ ] **F · historical.** Was `ui/src/old.ts`. <!-- plan-citation: ok: renamed 2026-09-17 -->",
                "<!-- plan-citation: ok: to-be-created -->",
                "- [ ] **G · to create.** Add `ui/src/new.ts` for the seam.",
                "- [ ] **H · pragma must not leak.** Writes `ui/src/gone3.ts` plainly.",
            ]),
            encoding="utf-8",
        )
        n_rows, n_cited, n_present, (n_cues, n_supp, stale) = check(plan)
        # 3, not 5: row D is closed, and row E's two backticked tokens are a bare identifier and a
        # glob, so neither is a repo path. The first version of this line asserted 4, which was a
        # guess about the fixture rather than a reading of it -- the same error the ledger records
        # at T28, where two of three control expectations were beliefs. Wrong expectation, right
        # tool: the assertion failed and the number printed beside it explained why.
        case(f"population is reported (rows={n_rows}, citations={n_cited})", n_rows == 7 and n_cited == 6)
        case("a present path is counted and not reported", n_present == 1 and "ui/src/real.ts" not in stale)
        case("an absent path in a positive sentence IS reported", stale == ["ui/src/gone.ts", "ui/src/gone3.ts"])
        case("an absent path in a negated sentence is excluded, and the exclusion is counted",
             "ui/src/none.ts" not in stale and n_cues == 1)
        case("a closed row is not graded", "ui/src/gone2.ts" not in stale)
        case("non-path backticks are ignored", not any("some_local_var" in s for s in stale))
        case("plan-citation: ok suppresses and is counted, same-line and line-above",
             n_supp == 2 and "ui/src/old.ts" not in stale and "ui/src/new.ts" not in stale)
        case("pragma does not leak to the next row", "ui/src/gone3.ts" in stale)

        # Second fixture: citation SPELLINGS and cue SCOPE. A citation carrying
        # comment-citation: allow: illustrative citation shapes, not live pins
        # a line number (`file.rs:123`, `file.rs:10-20`) is the ledger's commonest receipt
        # shape; the header says line numbers are not graded, but the PATH still is --
        # a spelling the regex cannot see is a row this gate silently never grades.
        # And a negation cue belongs to its own sentence: "deleted" in the sentence
        # BEFORE a plain citation must not reclassify that citation as asserted-absent.
        plan2 = root / "plan2.md"
        plan2.write_text(
            "\n".join([
                "- [ ] **L · line cite gone.** Writes into `ui/src/gone-line.ts:42` today.",
                "- [ ] **M · line cite present.** Calls `ui/src/real.ts:7` today.",
                "- [ ] **O · range cite gone.** See `ui/src/gone-range.ts:10-20` for detail.",
                "- [ ] **N · prior-sentence cue.** The old helper was deleted. Now writes `ui/src/gone-prior.ts` plainly.",
                "- [ ] **P · same-sentence cue first.** No such file as `ui/src/none2.ts` remains in the tree.",
                "- [ ] **R · cue after two sentences.** First was deleted. Second was removed. No such file as `ui/src/none3.ts` remains.",
            ]),
            encoding="utf-8",
        )
        n_rows2, n_cited2, n_present2, (n_cues2, n_supp2, stale2) = check(plan2)
        case(f"line/range citations are population (rows={n_rows2}, citations={n_cited2})",
             n_rows2 == 6 and n_cited2 == 6)
        case("a line-cited absent path IS reported", "ui/src/gone-line.ts" in stale2)
        case("a range-cited absent path IS reported", "ui/src/gone-range.ts" in stale2)
        case("a line-cited present path is counted present",
             n_present2 == 1 and "ui/src/real.ts" not in stale2)
        case("a negation cue in the prior sentence does not suppress",
             "ui/src/gone-prior.ts" in stale2)
        case("a same-sentence cue before the citation still suppresses, counted",
             "ui/src/none2.ts" not in stale2 and "ui/src/none3.ts" not in stale2 and n_cues2 == 2)

        # Strict argv: --self-test is the only flag and it must stand alone.
        # "--self-test" used to be searched for anywhere in argv, so a
        # companion argument rode along silently -- "--self-test --bogus"
        # and "--self-test extra.md" both ran the self-test and exited 0,
        # a green for a grading run (or a flag) nobody actually invoked.
        # Every malformed shape must refuse rc 2 naming the offender,
        # before any self-testing or grading; the positional-plan control
        # pins the other direction, that a real plan path is still graded
        # (plan2 carries stale citations, so grading it exits 1, not 2).
        import contextlib
        import io

        def run_main(bad_argv):
            global _SELF_TEST_ARGV_PROBE
            buf = io.StringIO()
            _SELF_TEST_ARGV_PROBE = True
            try:
                with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                    rc = main(bad_argv)
            finally:
                _SELF_TEST_ARGV_PROBE = False
            return rc, buf.getvalue()

        if not _SELF_TEST_ARGV_PROBE:
            for bad_argv, offender in (
                (["--self-test", "--bogus-flag"], "--bogus-flag"),
                (["--self-test", "extra.md"], "extra.md"),
                (["extra.md", "--self-test"], "extra.md"),
                (["--self-test", "--self-test"], "--self-test"),
                (["--self-tset"], "--self-tset"),
                ([str(plan2), "--bogus-flag"], "--bogus-flag"),
            ):
                rc, text = run_main(bad_argv)
                shown = ["plan2.md" if a == str(plan2) else a for a in bad_argv]
                case(f"unrecognised argv {shown!r} refuses rc 2 naming {offender!r}",
                     rc == 2 and "unrecognised argument" in text and offender in text
                     and "assertions" not in text and "open rows" not in text)
            rc, text = run_main([str(plan2)])
            case("a positional plan path is still graded, not refused",
                 rc == 1 and "open rows" in text and "STALE" in text)
    return ok, bad  # type: ignore[return-value]


def main(argv=None) -> int:
    args = sys.argv[1:] if argv is None else list(argv)
    if args == ["--self-test"]:
        ok, bad = self_test()
        print(f"\nverify-plan-citations self-test: {ok + bad} assertions, {bad} failed")
        return 1 if bad else 0

    # Strict argv, never ignored: --self-test is the only flag and must
    # stand alone, every other argument is a plan path. Searching argv
    # for "--self-test" anywhere let a companion ride along -- the
    # self-test ran and exited 0 for a grading run nobody invoked.
    # Name the companion (or the repeat), not the valid flag itself.
    flag_like = [a for a in args if a.startswith("-")]
    if flag_like:
        if "--self-test" in args and len(args) > 1:
            companions = [a for a in args if a != "--self-test"]
            offender = companions[0] if companions else args[1]
        else:
            offender = flag_like[0]
        print(f"verify-plan-citations: REFUSED -- unrecognised argument "
              f"{offender!r}. This gate implements no such argument.",
              file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-plan-citations.py "
              "[plan.md ...] | --self-test", file=sys.stderr)
        return 2
    plans = [pathlib.Path(a) for a in args] or sorted(
        (ROOT / "docs" / "plans" / "_active").glob("*.md")
    )
    worst = 0
    for plan in plans:
        if not plan.exists():
            print(f"{plan}: not found")
            worst = 1
            continue
        n_rows, n_cited, n_present, (n_cues, n_supp, stale) = check(plan)
        print(f"\n{plan.name}")
        print(f"  open rows: {n_rows}   repo-path citations inside them: {n_cited}")
        print(f"  present: {n_present}   asserted-absent: {n_cues}   plan-citation-ok suppressed: {n_supp}")
        print(f"  coverage: {n_cited} citations is the denominator -- rows that cite no backticked "
              f"path contribute nothing here, so a clean run is not a clean ledger")
        if stale:
            worst = 1
            for p in sorted(set(stale)):
                print(f"  STALE  {p}  -- cited as if present, not on disk. GO LOOK; this tool reads "
                      f"existence, not intent.")
        else:
            print("  no citation asserts a path that is absent from the tree")
    print("\nnote: existence only. A path can be present and the sentence about it still wrong.")
    return worst


if __name__ == "__main__":
    sys.exit(main())
