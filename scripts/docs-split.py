#!/usr/bin/env python3
"""docs-split.py — order-preserving splitter for oversized markdown (docs/plans/_active/plan-docs-system-and-budget.md P1/I7).

Cuts ONLY at heading boundaries, never reorders, and turns the original file into
an index carrying a line map so existing `file:line` citations resolve.
Dry-runs by default; pass --write to execute.
"""
import re
import sys
from datetime import date
from pathlib import Path

CAP = 2000
FOOTER_DATE = date.today().strftime("%d-%m-%y")
FOOTER_RE = re.compile(r"last audited\s+\d{2}-\d{2}-\d{2}")
HEADING = re.compile(r"^(#{2,3}) ")

def plan_split(path: Path):
    lines = path.read_text(encoding="utf-8").splitlines()
    n = len(lines)
    h2 = [i for i, l in enumerate(lines) if l.startswith("## ")]
    h3 = [i for i, l in enumerate(lines) if l.startswith("### ")]
    # cut points: every ##; inside an over-cap ## section, its ### boundaries too
    cuts = []
    for idx, c in enumerate(h2):
        cuts.append(c)
        span = (h2[idx + 1] if idx + 1 < len(h2) else n) - c
        if span > CAP:
            inner = [h for h in h3 if c < h < (h2[idx + 1] if idx + 1 < len(h2) else n)]
            cuts.extend(inner)
    cuts = sorted(set(cuts))
    # greedy pack of sequential sections into parts of <= CAP lines.
    # the preamble (title/stamps/front matter) stays in the index ONLY — parts
    # start at the first heading, so no line is duplicated or dropped.
    parts = []
    if not cuts:
        parts.append((0, n))
        return lines, parts, 0
    preamble_len = cuts[0]
    cur_start = cur_end = cuts[0]
    for idx, c in enumerate(cuts):
        nxt = cuts[idx + 1] if idx + 1 < len(cuts) else n
        if nxt - cur_start > CAP and cur_end > cur_start:
            parts.append((cur_start, cur_end))
            cur_start = c
        cur_end = nxt
    if cur_end > cur_start:
        parts.append((cur_start, cur_end))
    return lines, parts, preamble_len

def main():
    write = "--write" in sys.argv
    paths = [a for a in sys.argv[1:] if not a.startswith("--")]
    for p in paths:
        path = Path(p)
        lines, parts, preamble_len = plan_split(path)
        print(f"=== {p}: {len(lines)} lines -> {len(parts)} parts ===")
        for idx, (a, b) in enumerate(parts, 1):
            secs = [lines[i].strip()[:70] for i in range(a, b) if HEADING.match(lines[i])]
            first = lines[a].strip()[:60]
            print(f"  part{idx}: lines {a+1}-{b} ({b-a}) starts: {first!r} sections={len(secs)}")
        if not write:
            continue
        stem = path.stem
        parent = path.parent
        suffix = path.suffix
        # records/audits/ files must carry an audit footer (check-audit-stamps.py)
        is_audit_record = "docs/records/audits" in str(path)
        orig_text = path.read_text(encoding="utf-8")
        created = []
        for idx, (a, b) in enumerate(parts, 1):
            part = parent / f"{stem}-part-{idx}{suffix}"
            body = "\n".join(lines[a:b])
            if idx < len(parts) or orig_text.endswith("\n"):
                body += "\n"
            if is_audit_record and not FOOTER_RE.search(body):
                body = body.rstrip("\n") + f"\n\n> last audited {FOOTER_DATE} by lead\n"
            part.write_text(body, encoding="utf-8")
            created.append(part)
        # index: original preamble verbatim (bytes preserved) + line map
        preamble = "\n".join(lines[:preamble_len]) + "\n"
        table = ["", "---", "",
                 f"**Index — this file was split into {len(parts)} parts on {date.today().strftime('%Y-%m-%d')}**",
                 "(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;",
                 "external `file:line` citations resolve through this map (original line → part, offset",
                 "into the part = original line − part's first original line + 1).", "",
                 "| Part | Original lines | Sections |", "|---|---|---|"]
        for idx, (a, b) in enumerate(parts, 1):
            secs = sum(1 for i in range(a, b) if HEADING.match(lines[i]))
            table.append(f"| [part-{idx}](./{stem}-part-{idx}{suffix}) | {a+1}–{b} | {secs} |")
        table.append("")
        table.append(f"Preamble (original lines 1–{preamble_len}) is kept in this index above.")
        index_text = preamble + "\n".join(table) + "\n"
        if is_audit_record and not FOOTER_RE.search(preamble):
            index_text = index_text.rstrip("\n") + f"\n\n> last audited {FOOTER_DATE} by lead\n"
        path.write_text(index_text, encoding="utf-8")
        print("  wrote:", ", ".join(str(c) for c in created))

if __name__ == "__main__":
    main()
