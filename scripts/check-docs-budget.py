#!/usr/bin/env python3
"""check-docs-budget.py — docs budget rules B1/B3 (docs/plans/_active/plan-docs-system-and-budget.md P0).

B1: no tracked md over 2000 lines (AGENTS.md E4) unless allowlisted below.
B3: closed+stamped records older than 90 days not living under records/superseded/.
Exit 0 when green, 1 with a report. Counts are always derived here, never restated.
"""
import re
import subprocess
import sys
from datetime import date, datetime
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
}
STAMP = re.compile(r"<!--\s*Audit stamp:\s*(\d{4})-(\d{2})-(\d{2})")
CLOSED = re.compile(r"all\s+\d+\s+findings?\s+closed|FULLY\s+CLOSED|status:\s*ACCURATE", re.I)
ROOT = Path(".")

def tracked_md():
    out = subprocess.run(["git", "ls-files", "*.md"], capture_output=True, text=True, check=True).stdout
    return [Path(p) for p in out.splitlines() if p]

def main():
    today = date.today()
    red = []
    oversized = []
    for p in tracked_md():
        try:
            n = len(p.read_text(encoding="utf-8").splitlines())
        except UnicodeDecodeError:
            continue
        except FileNotFoundError:
            # A tracked file deleted in the working tree but not yet committed (a rename
            # mid-flight, this repo's shared-index state). git ls-files still names it;
            # reading it would crash the whole scan on a transient condition.
            continue
        if n > CAP and str(p) not in ALLOWLIST:
            oversized.append((n, str(p)))
    stale = []
    for p in ROOT.glob("docs/records/audits/**/*.md"):
        if "superseded" in p.parts:
            continue
        try:
            head = p.read_text(encoding="utf-8")[:4000]
        except UnicodeDecodeError:
            continue
        m = STAMP.search(head)
        if not m:
            continue
        stamp = date(int(m.group(1)), int(m.group(2)), int(m.group(3)))
        age = (today - stamp).days
        if age > 90 and CLOSED.search(head):
            stale.append((age, str(p)))
    if oversized:
        red.append(f"B1 oversized (>{CAP} lines):")
        red += [f"  {n:>6}  {p}" for n, p in sorted(oversized, reverse=True)]
    if stale:
        red.append("B3 closed+stamped >90d outside superseded/:")
        red += [f"  {a:>4}d  {p}" for a, p in sorted(stale, reverse=True)]
    if red:
        print("\n".join(red))
        print(f"\ncheck-docs-budget: FAIL ({len(oversized)} oversized, {len(stale)} stale)")
        return 1
    print("check-docs-budget: OK")
    return 0

SOURCE_EXTS = (".ts", ".tsx", ".rs", ".go", ".css", ".py", ".mjs", ".js")

def sources_report():
    """Report-only: the size surfaces BEYOND the .md set this gate polices.

    AGENTS.md E4 is a whole-file reading rule over ANY file ("read whole files, one call,
    up to 2,000 lines"), and AGENTS.md §6.2 caps production .rs at 1,000 lines. Neither
    has a gate — which is why 48 + 24 violations were found drifting silently in the
    2026-12-08 sweep. This mode makes that surface re-derivable by anyone, at any time,
    without asserting a gate the code lanes have not agreed to.

    Informational by construction: it exits 0 even when files are over, because the
    rules it measures belong to the codebase's lanes, not to this docs gate.
    """
    over_e4 = []
    over_62 = []
    for ext in SOURCE_EXTS:
        out = subprocess.run(["git", "ls-files", "*" + ext], capture_output=True, text=True, check=True).stdout
        for rel in [x for x in out.splitlines() if x]:
            p = Path(rel)
            try:
                n = len(p.read_text(encoding="utf-8").splitlines())
            except (OSError, UnicodeDecodeError):
                continue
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

def near_cap_report():
    """Report-only: the early-warning bands BELOW the gate.

    The gate fires at 2,000; these bands exist so a file approaching it is visible
    before it trips. Split parts are excluded by construction — this campaign's own
    parts pack greedily to just under 2,000 and would otherwise occupy the whole
    band and read as drift (the round-26 caveat, made structural). Informational
    like --sources: the cap is the gate; these bands are the watchlist.
    """
    near, mid = [], []
    for p in tracked_md():
        try:
            n = len(p.read_text(encoding="utf-8").splitlines())
        except (UnicodeDecodeError, OSError):
            continue
        if _is_part(p.name):
            continue
        if 1500 < n < CAP:
            near.append((n, str(p)))
        elif 1000 < n <= 1500:
            mid.append((n, str(p)))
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

if __name__ == "__main__":
    if "--sources" in sys.argv:
        sys.exit(sources_report())
    if "--near-cap" in sys.argv:
        sys.exit(near_cap_report())
    sys.exit(main())
