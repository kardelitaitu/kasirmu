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

if __name__ == "__main__":
    sys.exit(main())
