#!/usr/bin/env python3
"""check-audit-allowlist.py -- blocking dependency audit with expiring allowlist.

Wave 2: the dependency-audit job was advisory because flipping it blocking
on day one would redden every PR on pre-existing findings. The promotion
criteria in dev-ci.yml (two clean weeks) are not met -- the job landed
2026-12-25 and high/critical findings exist today. So instead of advisory
forever or blocking-and-red, this wrapper makes the legs BLOCKING for
anything not on a dated allowlist:

  - npm: high/critical advisories (GHSA id) in website/ui lockfiles fail
    unless allowlisted and unexpired.
  - govulncheck: symbol-called vulnerabilities (GO id, trace deeper than
    module/package level) fail unless allowlisted and unexpired.

Allowlist entries live in audit-allowlist.json beside this script; every
entry carries an expiry date and a reason. An expired entry fails the leg
even if the finding is gone, so the list cannot silently fossilise. A
stale entry (finding no longer present) warns so it can be pruned.

Usage:
  check-audit-allowlist.py npm <dir> [<dir>...]
  check-audit-allowlist.py govulncheck [--module-dir DIR] [--bin PATH]
  check-audit-allowlist.py --self-test
"""
from __future__ import annotations

import datetime
import json
import shutil
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ALLOWLIST = HERE / "audit-allowlist.json"
GOVULNCHECK_VERSION = "v1.11.0"


def load_allowlist(path: Path = ALLOWLIST) -> list[dict]:
    data = json.loads(path.read_text(encoding="utf-8"))
    entries = data.get("entries")
    if not isinstance(entries, list):
        raise SystemExit(f"{path}: entries must be a list")
    for e in entries:
        for key in ("tool", "id", "expires", "reason"):
            if not e.get(key):
                raise SystemExit(f"{path}: entry missing {key}: {e!r}")
        datetime.date.fromisoformat(e["expires"])
    return entries


def verdict(tool: str, found: set[str], entries: list[dict],
            today: datetime.date | None = None) -> tuple[list[str], list[str]]:
    """Return (failures, warnings) for one tool's finding ids."""
    today = today or datetime.date.today()
    mine = {e["id"]: e for e in entries if e["tool"] == tool}
    failures, warnings = [], []
    for fid in sorted(found):
        entry = mine.get(fid)
        if entry is None:
            failures.append(f"{tool}: {fid} is not allowlisted")
        elif datetime.date.fromisoformat(entry["expires"]) < today:
            failures.append(
                f"{tool}: {fid} allowlist entry expired {entry['expires']} "
                f"({entry['reason']})")
        else:
            warnings.append(
                f"{tool}: {fid} allowlisted until {entry['expires']}")
    for fid, entry in sorted(mine.items()):
        if fid not in found:
            if datetime.date.fromisoformat(entry["expires"]) < today:
                failures.append(
                    f"{tool}: stale allowlist entry {fid} expired "
                    f"{entry['expires']}; prune it")
            else:
                warnings.append(
                    f"{tool}: allowlist entry {fid} no longer found; prune it")
    return failures, warnings


def npm_findings(dirs: list[str]) -> set[str]:
    npm = shutil.which("npm")
    if npm is None:
        raise SystemExit("npm audit: npm not found on PATH")
    found = set()
    for d in dirs:
        # check=False: npm audit exits nonzero when advisories exist; the
        # JSON payload, not the exit code, is the verdict graded below.
        proc = subprocess.run(
            [npm, "audit", "--package-lock-only", "--json"],
            cwd=d, capture_output=True, text=True, check=False)
        try:
            data = json.loads(proc.stdout)
        except json.JSONDecodeError:
            raise SystemExit(
                f"npm audit in {d} produced no JSON (exit {proc.returncode}): "
                + (proc.stderr or proc.stdout)[:400])
        for vuln in (data.get("vulnerabilities") or {}).values():
            if vuln.get("severity") not in ("high", "critical"):
                continue
            for via in vuln.get("via", []):
                if isinstance(via, dict) and via.get("url"):
                    found.add(via["url"].rstrip("/").rsplit("/", 1)[-1])
    return found


def govulncheck_findings(module_dir: str, binary: str) -> set[str]:
    resolved = shutil.which(binary)
    if resolved is None:
        raise SystemExit(
            f"govulncheck: binary not found or not executable: {binary}")
    # check=False: govulncheck exits nonzero when it finds vulnerabilities;
    # the JSON findings stream, not the exit code, is graded below.
    proc = subprocess.run(
        [resolved, "-format", "json", "./..."],
        cwd=module_dir, capture_output=True, text=True, check=False)
    if not proc.stdout.strip():
        raise SystemExit(
            f"govulncheck produced no output (exit {proc.returncode}): "
            + proc.stderr[:400])
    found = set()
    decoder = json.JSONDecoder()
    text, idx = proc.stdout, 0
    while idx < len(text):
        while idx < len(text) and text[idx].isspace():
            idx += 1
        if idx >= len(text):
            break
        doc, idx = decoder.raw_decode(text, idx)
        finding = doc.get("finding") if isinstance(doc, dict) else None
        if not finding:
            continue
        trace = finding.get("trace") or []
        # Symbol-called findings carry a multi-frame function trace;
        # module/package-only traces are "required/imported but not
        # called" and stay advisory, matching govulncheck's own verdict.
        if len(trace) > 1 and any("function" in frame for frame in trace):
            found.add(finding["osv"])
    return found


def self_test() -> int:
    entries = [
        {"tool": "npm", "id": "GHSA-aaaa", "expires": "2027-01-25",
         "reason": "fixture"},
        {"tool": "npm", "id": "GHSA-expired", "expires": "2026-01-01",
         "reason": "fixture"},
        {"tool": "govulncheck", "id": "GO-2026-0001",
         "expires": "2027-01-25", "reason": "fixture"},
    ]
    today = datetime.date(2026, 12, 26)
    bad = []
    failures, _ = verdict("npm", {"GHSA-aaaa"},
                          [e for e in entries if e["id"] != "GHSA-expired"], today)
    if failures:
        bad.append(f"allowlisted unexpired finding must pass: {failures}")
    failures, _ = verdict("npm", {"GHSA-new"},
                          [e for e in entries if e["id"] != "GHSA-expired"], today)
    if not failures:
        bad.append("unallowlisted finding must fail")
    failures, _ = verdict("npm", {"GHSA-expired"}, entries, today)
    if not failures:
        bad.append("expired allowlist entry must fail")
    failures, warnings = verdict("npm", set(), entries, today)
    if not any("stale" in f for f in failures):
        bad.append("expired stale entry must fail so the list is pruned")
    if not any("no longer found" in w for w in warnings):
        bad.append("unexpired stale entry must warn")
    failures, _ = verdict("govulncheck", {"GO-2026-0001"}, entries, today)
    if failures:
        bad.append("tool scoping: govulncheck entry must apply to govulncheck")
    failures, _ = verdict("npm", {"GO-2026-0001"}, entries, today)
    if not failures:
        bad.append("tool scoping: govulncheck entry must not cover npm")
    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (7 cases)")
    return 0


def _parse_govulncheck_args(rest: list[str]) -> tuple[str, str] | None:
    """(module_dir, binary), or None after printing the usage error."""
    module_dir, binary = "apps/license-server", "govulncheck"
    it = iter(rest)
    for arg in it:
        if arg not in ("--module-dir", "--bin"):
            print(f"govulncheck: unknown arg {arg}", file=sys.stderr)
            return None
        value = next(it, None)
        if value is None:
            print(f"govulncheck: {arg} requires a value", file=sys.stderr)
            return None
        if arg == "--module-dir":
            module_dir = value
        else:
            binary = value
    return module_dir, binary


def main(argv: list[str]) -> int:
    if argv and argv[0] == "--self-test":
        return self_test()
    if not argv:
        print(__doc__, file=sys.stderr)
        return 2
    tool, rest = argv[0], argv[1:]
    entries = load_allowlist()
    if tool == "npm":
        if not rest:
            print("npm: at least one directory required", file=sys.stderr)
            return 2
        found = npm_findings(rest)
    elif tool == "govulncheck":
        parsed = _parse_govulncheck_args(rest)
        if parsed is None:
            return 2
        module_dir, binary = parsed
        found = govulncheck_findings(module_dir, binary)
    else:
        print(f"unknown tool {tool!r}", file=sys.stderr)
        return 2
    failures, warnings = verdict(tool, found, entries)
    for w in warnings:
        print(f"::warning::{w}")
    for f in failures:
        print(f"::error::{f}")
    if failures:
        print(f"{tool} audit: {len(failures)} blocking finding(s); "
              f"fix, or allowlist with expiry+reason in {ALLOWLIST.name}")
        return 1
    print(f"{tool} audit: no unallowlisted blocking findings "
          f"({len(found)} allowlisted)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
