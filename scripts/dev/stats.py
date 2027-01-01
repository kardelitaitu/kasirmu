#!/usr/bin/env python3
"""scripts/dev/stats.py — portable twin of stats.ps1; generates the lines-of-code badge stats.json.

The badge answers "how big is this repository", so the scan covers every
hand-written source language, not only the compiled ones. Generated output
(dist trees, node_modules, target) is excluded. Counting semantics mirror
stats.ps1 exactly (same extension map, exclusions, line counting, message
formatting, JSON shape/order) so the two generators are interchangeable:
stats.ps1 stays for Windows hosts, this one runs in CI on push to main
(.github/workflows/stats.yml) and anywhere python3 exists.

Usage:
    python3 scripts/dev/stats.py [--root DIR] [--out FILE] [--self-test]

Default output is <root>/stats.json for local inspection; CI passes
--out to a temp path and publishes the file to the stats-badge branch
(.github/workflows/stats.yml), so main never tracks a stale copy.
"""
import argparse
import fnmatch
import json
import os
import re
import sys
import tempfile
from decimal import Decimal, ROUND_HALF_UP
from pathlib import Path

# Excluded directory names/patterns, matched per path segment (case-insensitive,
# like PowerShell -like). Build outputs match by PREFIX ("dist-*") so
# ui/dist-mobile is caught, not only a literal "dist".
EXCLUDE_DIRS = [
    ".git", "node_modules", "target", "dist", "dist-*", ".agents",
    ".github", ".idea", ".vscode", "tmp", "coverage", "pb_data", "gen",
]

# Generated documentation output, excluded by repo-relative path prefix.
EXCLUDE_PATHS = [
    "docs/book", "docs/src/api", "website/public/docs-portal",
    "website/public/dev",
]

# Deliberately out (same scope as stats.ps1): .json/.toml configuration,
# .svg/.png/.ico/.woff2 assets, and lock files.
EXT_TO_LANGUAGE = {
    ".rs": "rust", ".ts": "typescript", ".tsx": "typescript",
    ".go": "go", ".css": "css", ".html": "html", ".sql": "sql",
    ".md": "markdown", ".py": "python", ".js": "javascript",
    ".mjs": "javascript", ".astro": "astro", ".ftl": "fluent",
    ".sh": "shell", ".ps1": "powershell",
}

_LINE_BREAK = re.compile(rb"\r\n|\r|\n")


def count_lines(data: bytes) -> int:
    """Get-Content line count: every line break ends a line, and a final
    unterminated line still counts. Empty file is 0."""
    if not data:
        return 0
    breaks = len(_LINE_BREAK.findall(data))
    return breaks if data.endswith((b"\n", b"\r")) else breaks + 1


def dir_excluded(name: str) -> bool:
    lowered = name.lower()
    return any(fnmatch.fnmatchcase(lowered, glob) for glob in EXCLUDE_DIRS)


def scan(root: Path) -> dict:
    languages = {
        lang: {"files": 0, "lines": 0}
        for lang in sorted(set(EXT_TO_LANGUAGE.values()))
    }
    total_files = 0
    total_lines = 0
    for dirpath, dirnames, filenames in os.walk(root):
        dirnames[:] = sorted(d for d in dirnames if not dir_excluded(d))
        rel_dir = Path(dirpath).relative_to(root).as_posix()
        if rel_dir != "." and any(
            rel_dir == p or rel_dir.startswith(p + "/") for p in EXCLUDE_PATHS
        ):
            dirnames[:] = []
            continue
        for name in sorted(filenames):
            # A dot-prefixed file is scratch (editor swaps, probes); stats.ps1
            # drops it wherever it sits, not only at the root.
            if name.startswith("."):
                continue
            lang = EXT_TO_LANGUAGE.get(Path(name).suffix.lower())
            if lang is None:
                continue
            try:
                lines = count_lines((Path(dirpath) / name).read_bytes())
            except OSError:
                lines = 0  # Get-Content -ErrorAction SilentlyContinue parity
            languages[lang]["files"] += 1
            languages[lang]["lines"] += lines
            total_files += 1
            total_lines += lines
    return {
        "schemaVersion": 1,
        "label": "lines of code",
        "message": format_message(total_lines),
        "color": "147EFB",
        "stats": {
            "totalLines": total_lines,
            "totalFiles": total_files,
            "languages": languages,
        },
    }


def format_message(total_lines: int) -> str:
    """Invariant-culture N1 formatting: 1.6M / 367.7k / plain below 1000."""
    if total_lines >= 1_000_000:
        value = (Decimal(total_lines) / Decimal(1_000_000)).quantize(
            Decimal("0.1"), rounding=ROUND_HALF_UP
        )
        return f"{value}M"
    if total_lines >= 1000:
        value = (Decimal(total_lines) / Decimal(1000)).quantize(
            Decimal("0.1"), rounding=ROUND_HALF_UP
        )
        return f"{value}k"
    return f"{total_lines:,}"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=None,
                        help="repo root (default: two levels above this script)")
    parser.add_argument("--out", type=Path, default=None,
                        help="output file (default: <root>/stats.json)")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    root = (args.root or Path(__file__).resolve().parents[2]).resolve()
    report = scan(root)
    out = (args.out or root / "stats.json").resolve()
    out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    stats = report["stats"]
    print(f"Generated stats.json at {out} "
          f"(Total lines: {stats['totalLines']}, Files: {stats['totalFiles']})")
    return 0


def self_test() -> int:
    # Explicit checks, not assert: the badge workflow runs this file as
    # application logic, and a bare assert is both stripped under -O and
    # flagged as a security finding (BAN-B101) in non-test code.
    def check(condition: bool, detail: object) -> None:
        if not condition:
            raise AssertionError(detail)

    cases = [
        (b"", 0), (b"one", 1), (b"one\n", 1), (b"one\ntwo", 2),
        (b"one\r\ntwo\r\n", 2), (b"one\rtwo\r", 2), (b"\n\n", 2),
    ]
    for data, expected in cases:
        check(count_lines(data) == expected, (data, expected))
    check(format_message(999) == "999", format_message(999))
    check(format_message(367_712) == "367.7k", format_message(367_712))
    check(format_message(1_584_769) == "1.6M", format_message(1_584_769))
    # half-up, not banker's
    check(format_message(1_250_000) == "1.3M", format_message(1_250_000))
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "a.rs").write_text("x\ny\n")
        (root / "B.TS").write_text("x")  # extension match is case-insensitive
        (root / ".scratch.py").write_text("x\n")  # dotfile: excluded
        (root / "data.json").write_text("{}\n")  # config: out of scope
        for excluded in ("node_modules", "dist-mobile", "target"):
            (root / excluded).mkdir()
            (root / excluded / "c.rs").write_text("x\n" * 5)
        (root / "docs" / "book").mkdir(parents=True)
        (root / "docs" / "book" / "d.md").write_text("x\n" * 5)
        report = scan(root)
        check(report["stats"]["totalFiles"] == 2, report)
        check(report["stats"]["totalLines"] == 3, report)
        check(report["stats"]["languages"]["rust"] == {"files": 1, "lines": 2}, report)
        check(report["stats"]["languages"]["typescript"] == {"files": 1, "lines": 1}, report)
        check(list(report) == ["schemaVersion", "label", "message", "color", "stats"], report)
    print("stats.py self-test: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
