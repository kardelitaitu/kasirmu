#!/usr/bin/env python3
"""check-docs-budget.py — docs budget rules B1/B3 (docs/plans/_active/plan-docs-system-and-budget.md P0).

B1: no tracked md over 2000 lines (AGENTS.md E4) unless allowlisted below.
B3: closed+stamped records older than 90 days not living under records/superseded/.
    Stamp-relocation archives (*-audit-stamps.md) are exempt: permanent stamp
    evidence linked from live claim files, graded by oldest relocated stamp otherwise.
Exit 0 when green, 1 with a report. Counts are always derived here, never restated.

FRESHNESS AND PROOF
===================
This checker is run by `scripts/check.sh` (step "docs budget") and by
`dev-ci.yml#static-gates`. Its liveness proof is `--self-test`: the cases below
grade the two predicates directly, and the fixture ladder drives `main()` through
a throwaway git checkout, so both directions are demonstrated rather than claimed:

  * an in-budget fixture exits 0;
  * a fixture one line over the cap exits 1 and NAMES the file (the killing rung —
    a gate that cannot report this is decoration);
  * an allowlisted oversize fixture exits 0 (the waiver path is real, not a hole);
  * a closed record stamped more than 90 days ago exits 1 (B3's own arm);
  * a nested `--self-test` through argv passes with the ladder skipped.

`main()` takes `root`, `today` and `allowlist`, so a fixture is graded whole: no
case reads this repository. That is also what `census-checker-contracts.py` needs
to count this file as contracted (self_test + ladder + root param + wired).

MODES
    (default)      the gate: B1 + B3 over the tracked tree
    --sources      report-only: size surfaces beyond .md (informational, exit 0)
    --near-cap     report-only: the watchlist bands below the cap (exit 0)
    --self-test    the cases plus the fixture ladder
"""
from __future__ import annotations

import os
import re
import subprocess
import sys
import tempfile
from datetime import date, timedelta
from pathlib import Path

CAP = 2000
ALLOWLIST = {
    # dated, with reason — an entry is a promise to fix, not a waiver
    # 2026-12-07: the live open-findings register. Its first 2,086 lines are pinned by
    # six documents' file:line citations (max cited line 1650), so the register cannot be
    # split or shortened without a citation migration (P2). Its 10,833-line round-correction
    # stream was swept to audit-open-findings-rounds-part-1..6.md the same day, cutting this
    # file from 12,920 to 2,103 lines. Revisit when the citing set is repointed.
    "docs/records/findings/audit-open-findings.md": "2026-12-07: live append surface, line-pinned by 6 docs; 10.8k-line stream swept to parts",
    # 2026-12-08: the per-step gate reference AGENTS.md §2 names. It is line-pinned by
    # five documents (agent-gates.md:21/:22/:23/:33/:491 are cited, and
    # verify-agents-mirrors.py grades :22/:23 as ground truth), so a split needs a
    # citation migration first -- already deferred in
    # docs/plans/_active/plan-docs-system-and-budget.md:365. The 2026-12-08 repair
    # added the missing 8th step as a numbered item WITHOUT shifting a line, so every
    # citation above still resolves.
    "docs/operations/agent-gates.md": "2026-12-08: line-pinned by 5 docs + verify-agents-mirrors.py; split deferred to the citation migration at plan-docs-system-and-budget.md:365",
    # 2026-12-08: a dated multi-agent campaign ledger (stamped 2026-09-29,
    # re-verified 2026-10-11) whose own stamp says the record must NOT be rewritten,
    # and which archived records cite by line (:2223-2245). Splitting a historical
    # record would falsify it; the size is the record, not drift.
    "docs/records/campaigns/manager-2-journal.md": "2026-12-08: historical campaign ledger; rewriting barred by its own stamp, line-cited from archived records",
    # 2026-12-10: the live journal's part 8, at 2,066 lines. It crossed the cap BEFORE
    # part 9 existed (1,936 -> 2,008 -> 2,066 across three dated entries between 05:09
    # and 08:53; part 9 was opened at 09:26), so nothing was misfiled, and the growth
    # has stopped: the standing procedure that told lanes to append to part 8 was
    # corrected to name part 9 (e5d34d5ce). The split is not refused, it is DEFERRED
    # under the plan's own rule for a file another session is writing inside its active
    # window (plan-docs-system-and-budget.md, §5): part 9 took appends at 09:26, 09:57,
    # 09:58 and 10:31, and a two-file move cannot be made safe against a writer that
    # read the file before it wrote. The measured shape when it is done: every live
    # citation into part 8 sits at or below line 1342, so cutting from the first heading
    # after it (the 2026-10-12 entry at line 1375) leaves part 8 at about 1,374 lines
    # and part 9 at about 1,194 with no citation repointed. Revisit when part 9 is
    # quiet; the bytes that move are part 8's lines 1375-2066.
    # 2026-12-11: the live journal's part 9, at 2,199 lines (2,117 at HEAD before
    # round 36's 82-line append at 04:31). Like part 8, it crossed the cap by
    # append growth from many lanes across 2026-12-10 and 2026-12-11, not by a
    # misfiled write: part 9 was opened as the live append surface on 2026-12-10
    # (e5d34d5ce) and has taken every append since, this round included. The
    # split is not refused, it is DEFERRED under the same rule as part 8
    # (plan-docs-system-and-budget.md, §5): the append surface is shared, so a
    # two-file move cannot be made safe against a writer that read the file
    # before it wrote. The measured shape when it is done: every live citation
    # INTO part 9 sits at or below line 540 (the register's two pins
    # `JOURNAL-part-9.md:96` and `audit-open-findings.md:4290` have MOVED to line 540),
    # so cutting from the first heading after them -- the 2026-12-10 "The two
    # product types" entry at line 1375 -- leaves part 9 at about 1,374 lines
    # and part 10 at about 825 with no citation repointed. The parts index
    # (`docs/records/journal/JOURNAL.md:24`) and `docs/records/README.md:642`
    # name part 9 without a line pin, so both need only a row update, and part
    # 10 gets the next number. Revisit when part 9 is quiet for a full lane day.
    # 2026-12-11: the bug-hunting procedure plan, at 2,193 lines (2,082 when this round
    # opened). It crossed the cap at 6cfffb715 -- the records commit that appended round
    # 43's journal and plan rows -- and has been over ever since: red at HEAD for four
    # rounds because its only runners are `scripts/check.sh` and
    # `dev-ci.yml#static-gates`, and no PR was opened, so CI never graded it. The growth
    # is append growth from the round log (§10, line 163), not a misfiled write, and no
    # document cites this file by line (git grep over docs returns nothing), so a split
    # repoints nothing. The split is not refused, it is DEFERRED under the §5
    # active-writer rule of plan-docs-system-and-budget.md while lanes are appending
    # round rows into the same tail. The measured shape when it is done: cut at line 163
    # ("## 10. Round log"), leaving §1-§9 at 162 lines and moving the 1,995-line log to
    # its own sibling file. Revisit when the log is quiet for a lane day.
    "docs/plans/_active/todo-bug-hunting-procedure.md": "2026-12-11: live plan round log; split deferred under the active-writer rule; measured cut at line 163",
    # 2026-12-27: the testing lane's live coverage-campaign record, 2,073 lines.
    # It crossed the cap in the round-35 append (3e5b4dd1f) and took six record
    # commits between 23:29 and 00:12 the same night, so it is an active append
    # surface, not a misfiled write. The split is DEFERRED under the active-writer
    # rule (plan-docs-system-and-budget.md, section 6.1) while rounds keep landing
    # in the same tail. No document cites it by line (only the records index row,
    # no line pin), so a split repoints nothing. Measured shape at deferral: cut
    # at the Round 15 heading (line 954), leaving about 953 lines here and about
    # 1,120 in the continuation. Revisit when the campaign record is quiet for a
    # lane day; recompute the cut then, the tail will have grown.
    "docs/records/campaigns/testing-coverage-campaign-2026-12-26.md": "2026-12-27: live coverage-campaign append surface; split deferred under the active-writer rule; measured cut at line 954",
    # 2026-12-31: the release history, at 2,007 lines. It crossed the cap
    # organically in the 0.0.44 section (1,993 at e2dbce884; the docs audit
    # bullets for that range took it over), exactly as the organic-growth
    # watch in plan-docs-system-and-budget.md predicted. Dated release
    # sections are historical and must not be renumbered or rewritten to
    # fit (plan D6); the honest split is moving pre-0.0.44 sections into
    # docs/records/releases/ with pointers left behind, which needs a
    # citation sweep first. Revisit at the 0.0.44 tag, when the release
    # notes file is written.
    "CHANGELOG.md": "2026-12-31: release history crossed cap organically in 0.0.44 section; historical sections not rewritten (plan D6); split to records/releases deferred to 0.0.44 tag with citation sweep",
}
STAMP = re.compile(r"<!--\s*Audit stamp:\s*(\d{4})-(\d{2})-(\d{2})")
# Closure is a property of the FIRST audit stamp's status segment (the field
# right after the stamp date and auditor), never of the whole head: retained
# superseded markers and quoted footers further down the head also carry
# "status: ACCURATE" (a living register and an open task list were flagged
# that way on 2026-12-29), and a stamp narrative may quote a false ACCURATE
# footer it is repairing. The status segment runs to the next middle dot or
# the comment close.
STAMP_STATUS = re.compile(r"status:\s*(.*?)(?:·|-->|$)", re.I | re.S)
CLOSED = re.compile(
    r"^ACCURATE\b|all\s+\d+\s+findings?\s+closed|FULLY\s+CLOSED", re.I)
RECORDS = "docs/records/audits"
RETENTION_DAYS = 90
STAMP_HEAD_BYTES = 4000

#: Where fixtures are written when the host sets a temp variable (the r166 contract
#: shared with the other verify-*/check-* checkers).
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root


def tracked_md(root: Path) -> list[str]:
    """Tracked markdown paths, relative to `root`, as git reports them.

    `cwd=root` is what makes a fixture checkout gradable: without it this would read
    THIS repository whatever root was handed in (the r250 lesson, recorded in
    census-checker-contracts.py).
    """
    out = subprocess.run(
        ["git", "ls-files", "*.md"], cwd=str(root),
        capture_output=True, text=True, check=True,
    ).stdout
    return [p for p in out.splitlines() if p]


def read_text(root: Path, rel: str) -> str | None:
    """The file's text, or None when it is unreadable or not UTF-8.

    A tracked file deleted in the working tree but not yet committed (a rename
    mid-flight, this repo's shared-index state) is a transient condition, not a
    defect: git still names it, and reading it would crash the whole scan.
    """
    try:
        return (root / rel).read_text(encoding="utf-8")
    except (FileNotFoundError, UnicodeDecodeError, OSError):
        return None


def b1_findings(docs: dict[str, str], allowlist: dict[str, str] | None = None) -> list[tuple[int, str]]:
    """[(lines, rel)] for every document over the cap that no entry waives. Pure."""
    waivers = ALLOWLIST if allowlist is None else allowlist
    out = []
    for rel, text in docs.items():
        n = len(text.splitlines())
        if n > CAP and rel not in waivers:
            out.append((n, rel))
    return out


def b3_findings(docs: dict[str, str], today: date,
                retention_days: int = RETENTION_DAYS) -> list[tuple[int, str]]:
    """[(age_days, rel)] for closed, stamped records past the retention window. Pure.

    `docs` is the audit-record set already filtered to exclude `superseded/`; the
    caller owns that walk, so a fixture can hand in exactly what it wants graded.
    """
    out = []
    for rel, text in docs.items():
        # Stamp-relocation archives are permanent evidence linked from the
        # claim file they were moved out of; their oldest stamp is history,
        # not a closure date awaiting retention (2026-12-27).
        if rel.endswith("-audit-stamps.md"):
            continue
        head = text[:STAMP_HEAD_BYTES]
        match = STAMP.search(head)
        if not match:
            continue
        try:
            stamp = date(int(match.group(1)), int(match.group(2)), int(match.group(3)))
        except ValueError:
            continue
        age = (today - stamp).days
        if age <= retention_days:
            continue
        # Only the first stamp's own status segment can declare closure;
        # see STAMP_STATUS. Anchor the status field to the stamp opening:
        # date, auditor, status -- exactly two separators precede it and it
        # sits within 160 bytes in every stamped record in the corpus -- so
        # a stamp with no status field cannot borrow one from a retained
        # marker or a quoted footer below it.
        opening = head[match.start():match.start() + 160]
        field = re.search(r"status:", opening, re.I)
        if not field:
            continue
        before = opening[:field.start()]
        if before.count("\u00b7") + len(re.findall(r" - ", before)) != 2:
            continue
        status = STAMP_STATUS.search(head, match.start() + field.start())
        if status and CLOSED.search(status.group(1).strip()):
            out.append((age, rel))
    return out


def audit_records(root: Path) -> dict[str, str]:
    """The audit-record documents this gate grades, `superseded/` excluded."""
    docs: dict[str, str] = {}
    base = root / RECORDS
    if not base.is_dir():
        return docs
    for path in sorted(base.glob("**/*.md")):
        if "superseded" in path.parts:
            continue
        rel = path.relative_to(root).as_posix()
        text = read_text(root, rel)
        if text is not None:
            docs[rel] = text
    return docs


def check(root: Path, today: date | None = None,
          allowlist: dict[str, str] | None = None) -> tuple[list[tuple[int, str]], list[tuple[int, str]]]:
    """(oversized, stale) for a checkout. Reads only under `root`."""
    today = date.today() if today is None else today
    tracked = {rel: text for rel in tracked_md(root)
               if (text := read_text(root, rel)) is not None}
    return b1_findings(tracked, allowlist), b3_findings(audit_records(root), today)


def sources_report(root: Path) -> int:
    """Report-only: the size surfaces BEYOND the .md set this gate polices.

    AGENTS.md E4 is a whole-file reading rule over ANY file ("read whole files, one call,
    up to 2,000 lines"), and AGENTS.md §6.2 caps production .rs at 1,000 lines. Neither
    has a gate — which is why 48 + 24 violations were found drifting silently in the
    2026-12-08 sweep. This mode makes that surface re-derivable by anyone, at any time,
    without asserting a gate the code lanes have not agreed to.

    Informational by construction: it exits 0 even when files are over, because the
    rules it measures belong to the codebase's lanes, not to this docs gate.
    """
    exts = (".ts", ".tsx", ".rs", ".go", ".css", ".py", ".mjs", ".js")
    over_e4 = []
    over_62 = []
    for ext in exts:
        out = subprocess.run(["git", "ls-files", "*" + ext], cwd=str(root),
                             capture_output=True, text=True, check=True).stdout
        for rel in [x for x in out.splitlines() if x]:
            text = read_text(root, rel)
            if text is None:
                continue
            n = len(text.splitlines())
            if n > CAP:
                over_e4.append((n, rel))
            if ext == ".rs" and n > 1000 and not rel.endswith("_tests.rs") and "/tests/" not in rel:
                over_62.append((n, rel))
    print("source-size report (informational; the rules measured belong to the code lanes)")
    print(f"  E4 whole-file reading rule (> {CAP} lines, any tracked file): {len(over_e4)} file(s)")
    for n, f in sorted(over_e4, reverse=True)[:10]:
        print(f"    {n:>6}  {f}")
    print(f"  6.2 production .rs (> 1000 lines): {len(over_62)} file(s)")
    for n, f in sorted(over_62, reverse=True)[:10]:
        print(f"    {n:>6}  {f}")
    print("  (top 10 per list; a test file named without the _tests.rs suffix — e.g.")
    print("   platform/core/src/settings/tests.rs — counts as production here, by design)")
    return 0


def _is_part(name: str) -> bool:
    return "-part-" in name


def near_cap_report(root: Path) -> int:
    """Report-only: the early-warning bands BELOW the gate.

    The gate fires at 2,000; these bands exist so a file approaching it is visible
    before it trips. Split parts are excluded by construction — this campaign's own
    parts pack greedily to just under 2,000 and would otherwise occupy the whole
    band and read as drift (the round-26 caveat, made structural). Informational
    like --sources: the cap is the gate; these bands are the watchlist.
    """
    near, mid = [], []
    for rel in tracked_md(root):
        text = read_text(root, rel)
        if text is None:
            continue
        n = len(text.splitlines())
        if _is_part(Path(rel).name):
            continue
        if 1500 < n < CAP:
            near.append((n, rel))
        elif 1000 < n <= 1500:
            mid.append((n, rel))
    near.sort(reverse=True)
    mid.sort(reverse=True)
    print("near-cap watchlist (informational; split parts excluded by design)")
    print(f"  approaching the cap (1500-{CAP} lines): {len(near)} file(s)")
    for n, f in near:
        print(f"    {n:>5}  {f}")
    print(f"  next wave (1000-1500 lines): {len(mid)} file(s)")
    for n, f in mid[:8]:
        print(f"    {n:>5}  {f}")
    if len(mid) > 8:
        print(f"    ... and {len(mid) - 8} more")
    return 0


def self_test() -> int:
    """Grade both predicates directly; read no file, run no git."""
    failures: list[str] = []
    today = date(2026, 12, 8)

    def lines(n: int) -> str:
        return "".join(f"line {i}\n" for i in range(n))

    # B1: the cap is strict — exactly CAP passes, CAP+1 fails, and a waiver is real.
    cases = [
        ("at the cap is allowed", lines(CAP), {}, []),
        ("one line over fails", lines(CAP + 1), {}, [(CAP + 1, "b.md")]),
        ("well over fails", lines(CAP * 3), {}, [(CAP * 3, "b.md")]),
        ("an allowlisted oversize passes", lines(CAP * 3), {"b.md": "test"}, []),
    ]
    for name, text, waiver, want in cases:
        got = b1_findings({"b.md": text}, waiver)
        if got != want:
            failures.append(f"B1 {name}: got {got}, want {want}")

    # B3: closed + stamped + older than the window. Each condition must be load-bearing.
    def record(days_ago: int, closed: bool) -> str:
        stamp = (today - timedelta(days=days_ago)).isoformat()
        verdict = "status: ACCURATE — all 4 findings closed" if closed else "status: IN PROGRESS"
        return f"<!-- Audit stamp: {stamp} · docs-auditor · {verdict} -->\n# audit\n"

    # Closure is read from the FIRST stamp's status segment only. A retained
    # superseded marker below an "audited" stamp (the living-register and
    # open-task-list shapes flagged on 2026-12-29), a quoted false ACCURATE
    # footer inside a REPAIRED stamp's narrative, and a stamp with no status
    # field borrowing one from below must none of them declare closure --
    # while a first stamp that itself declares ACCURATE, all-findings-closed
    # or FULLY CLOSED still does, retained marker or not.
    def stamped(status_segment, tail=""):
        stamp = (today - timedelta(days=200)).isoformat()
        return (f"<!-- Audit stamp: {stamp} \u00b7 docs-auditor \u00b7 "
                f"status: {status_segment} -->\n# audit\n{tail}")

    retained = ("<!-- Superseded audit marker (2026-07-26, body kept verbatim) "
                "\u00b7 Hermes-Agent \u00b7 status: ACCURATE (0 findings) -->\n")
    b3_cases = [
        ("old and closed is stale", {"r.md": record(200, True)}, 1),
        ("retained superseded ACCURATE under an audited stamp is not",
         {"r.md": stamped("audited on branch 0.0.40 \u00b7 first pass", retained)}, 0),
        ("quoted ACCURATE footer in a REPAIRED stamp narrative is not",
         {"r.md": stamped("REPAIRED (1 finding) \u00b7 the footer asserted "
                          "\"status: ACCURATE (0 findings)\"")}, 0),
        ("first-stamp ACCURATE with a retained marker still is",
         {"r.md": stamped("ACCURATE \u2014 0 findings, no repairs needed", retained)}, 1),
        ("all-findings-closed status segment is",
         {"r.md": stamped("all 7 findings closed")}, 1),
        ("FULLY CLOSED status segment is",
         {"r.md": stamped("FULLY CLOSED")}, 1),
        ("no status field in the stamp opening is not",
         {"r.md": "<!-- Audit stamp: "
                  + (today - timedelta(days=200)).isoformat()
                  + " \u00b7 docs-auditor \u00b7 first pass -->\n" + retained}, 0),
        ("old but open is not", {"r.md": record(200, False)}, 0),
        ("fresh and closed is not", {"r.md": record(10, True)}, 0),
        ("exactly at the window is not", {"r.md": record(RETENTION_DAYS, True)}, 0),
        ("no stamp is not", {"r.md": "# audit\nno stamp here\n"}, 0),
        ("stamp-relocation archive is not",
         {"docs/records/audits/x-audit-stamps.md": record(200, True)}, 0),
    ]
    for name, docs, want_count in b3_cases:
        got = b3_findings(docs, today)
        if len(got) != want_count:
            failures.append(f"B3 {name}: got {got}, want {want_count} finding(s)")

    # The age the finding reports is the age, not a constant.
    got = b3_findings({"r.md": record(200, True)}, today)
    if not got or not (198 <= got[0][0] <= 200):
        failures.append(f"B3 age is not derived from the stamp: {got}")

    if failures:
        print("self-test FAILED:")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("  self-test: all cases passed")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard (the r228 pattern): the nested --self-test must not recurse."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """Grade main() through a throwaway git checkout, never this repository."""
    import contextlib
    import io
    import shutil

    def build(base: Path, files: dict[str, str]) -> Path:
        root = Path(tempfile.mkdtemp(dir=base, prefix="fx_"))
        for rel, text in files.items():
            target = root / rel
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(text, encoding="utf-8")
        # A real index: B1 reads `git ls-files`, so the fixture must be a checkout.
        subprocess.run(["git", "init", "-q"], cwd=str(root), check=True)
        subprocess.run(["git", "add", "-A"], cwd=str(root), check=True)
        return root

    def run(root: Path, argv=(), **kwargs):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=list(argv), root=root, **kwargs)
        return rc, out.getvalue() + err.getvalue()

    today = date(2026, 12, 8)

    def stale_record() -> str:
        stamp = (today - timedelta(days=200)).isoformat()
        return (f"<!-- Audit stamp: {stamp} · docs-auditor · status: ACCURATE — "
                f"all 3 findings closed -->\n# old audit\n")

    # mkdtemp, NOT TemporaryDirectory(ignore_cleanup_errors=...): that kwarg is
    # Python 3.10+, and `check.sh` runs this file with whatever `python3` is on PATH
    # (3.9.6 on the current macOS host). The same floor the sibling checker records.
    shell = 0
    base = Path(tempfile.mkdtemp(dir=fixture_root(), prefix="docsbudget_"))
    try:
        # rung 1 -- the clean arm. A non-empty checkout so "OK" cannot come from an
        # empty sweep that read nothing.
        root = build(base, {"README.md": "# fixture\n\nok\n", "docs/guide.md": "text\n"})
        rc, said = run(root, today=today)
        if rc != 0 or "check-docs-budget: OK" not in said:
            print(f"  x rung 1: an in-budget fixture must exit 0 (rc={rc} said={said[-300:]})",
                  file=sys.stderr)
            return 1
        shell += 1

        # rung 2 -- the KILLING rung: one line over the cap must be verdicted, by name.
        (root / "big.md").write_text("x\n" * (CAP + 1), encoding="utf-8")
        subprocess.run(["git", "add", "-A"], cwd=str(root), check=True)
        rc, said = run(root, today=today)
        if rc != 1 or "big.md" not in said or "B1 oversized" not in said:
            print(f"  x rung 2: a fixture over the cap must exit 1 naming it "
                  f"(rc={rc} said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 3 -- the waiver path. Same oversize, one allowed entry: the gate must pass,
        # or the allowlist would be decoration.
        rc, said = run(root, today=today, allowlist={"big.md": "fixture waiver"})
        if rc != 0 or "check-docs-budget: OK" not in said:
            print(f"  x rung 3: an allowlisted oversize must exit 0 (rc={rc} said={said[-300:]})",
                  file=sys.stderr)
            return 1
        shell += 1

        # rung 4 -- B3's own arm, through the file walk rather than a dict.
        root2 = build(base, {f"{RECORDS}/2026-01-01-old.md": stale_record()})
        rc, said = run(root2, today=today)
        if rc != 1 or "B3 closed+stamped" not in said or "2026-01-01-old.md" not in said:
            print(f"  x rung 4: a stale closed record must exit 1 naming it "
                  f"(rc={rc} said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 5 -- --self-test through argv, with the nested ladder skipped.
        rc, said = run(root2, ("--self-test",))
        if rc != 0 or "self-test: all cases passed" not in said or "LADDER OK" in said:
            print(f"  x rung 5: --self-test through argv must pass with the re-entry "
                  f"guard active (rc={rc} said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        shutil.rmtree(root, ignore_errors=True)
        shutil.rmtree(root2, ignore_errors=True)
    finally:
        import shutil as _shutil
        _shutil.rmtree(base, ignore_errors=True)

    print(f"LADDER OK ({shell} shell rungs through main(): in-budget, over-cap named, "
          f"waiver, stale record, nested --self-test)")
    return 0


def main(argv: list[str] | None = None, root: str | Path | None = None,
         today: date | None = None,
         allowlist: dict[str, str] | None = None) -> int:
    """argv, root, today and allowlist parameterized, so a fixture is graded whole."""
    argv = sys.argv[1:] if argv is None else list(argv)
    base = Path(".") if root is None else Path(root).resolve()

    if "--self-test" in argv:
        return self_test()
    if "--sources" in argv:
        return sources_report(base)
    if "--near-cap" in argv:
        return near_cap_report(base)

    oversized, stale = check(base, today=today, allowlist=allowlist)
    red = []
    if oversized:
        red.append(f"B1 oversized (>{CAP} lines):")
        red += [f"  {n:>6}  {p}" for n, p in sorted(oversized, reverse=True)]
    if stale:
        red.append(f"B3 closed+stamped >{RETENTION_DAYS}d outside superseded/:")
        red += [f"  {a:>4}d  {p}" for a, p in sorted(stale, reverse=True)]
    if red:
        print("\n".join(red))
        print(f"\ncheck-docs-budget: FAIL ({len(oversized)} oversized, {len(stale)} stale)")
        return 1
    print("check-docs-budget: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
