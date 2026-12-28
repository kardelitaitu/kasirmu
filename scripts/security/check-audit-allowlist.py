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
        found |= parse_npm_audit(data, d)
    return found


def parse_npm_audit(data: object, where: str) -> set[str]:
    """GHSA ids of high/critical advisories in one npm audit payload.

    Fail CLOSED on every shape that is not a completed audit. npm reports
    its own failures (no lockfile, unreachable registry) as a JSON
    {"error": {...}} payload with no "vulnerabilities" key and a nonzero
    exit; grading that as an empty finding set made a broken audit leg
    indistinguishable from a clean one (measured 2026-12-28, ENOLOCK
    directory exited 0). A blocking advisory that carries no GHSA url
    likewise cannot be allowlist-graded, so it refuses instead of
    vanishing. String "via" entries are transitive pointers whose
    advisory object rides on the root package entry; a payload with
    blocking entries but no advisory id anywhere is therefore also a
    shape this parser cannot grade, and refuses.
    """
    if not isinstance(data, dict):
        raise SystemExit(f"npm audit in {where}: payload is not an object")
    error = data.get("error")
    if error:
        detail = ""
        if isinstance(error, dict):
            detail = ": " + str(error.get("code") or error.get("summary")
                                 or error)
        raise SystemExit(
            f"npm audit in {where} errored{detail}; refusing to grade an "
            "audit that did not run as a clean one")
    vulns = data.get("vulnerabilities")
    if not isinstance(vulns, dict):
        raise SystemExit(
            f"npm audit in {where}: payload has no vulnerabilities object; "
            "refusing to grade it as a clean audit")
    found: set[str] = set()
    blocking = 0
    for name, vuln in vulns.items():
        if not isinstance(vuln, dict):
            raise SystemExit(
                f"npm audit in {where}: vulnerability entry {name!r} is "
                "not an object")
        if vuln.get("severity") not in ("high", "critical"):
            continue
        blocking += 1
        via = vuln.get("via")
        if not isinstance(via, list):
            raise SystemExit(
                f"npm audit in {where}: blocking entry {name!r} has no "
                "via list to grade")
        for item in via:
            if isinstance(item, str):
                continue
            if not isinstance(item, dict) or not item.get("url"):
                raise SystemExit(
                    f"npm audit in {where}: blocking advisory on {name!r} "
                    "carries no GHSA url, so it cannot be allowlist-graded")
            found.add(item["url"].rstrip("/").rsplit("/", 1)[-1])
    if blocking and not found:
        raise SystemExit(
            f"npm audit in {where}: blocking entries present ({blocking}) "
            "but no advisory id anywhere; refusing to grade it as clean")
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
    # npm payload parsing: an audit that ERRORED must never read as an audit
    # that found nothing. Measured 2026-12-28: pointing the npm leg at a
    # directory with no lockfile made npm emit {"error": {"code": "ENOLOCK"}}
    # with no "vulnerabilities" key, and the gate exited 0 reporting no
    # blocking findings -- the self-test graded verdict() only, so the
    # parser fail-open had no negative case. These are that case.
    def refused(label, payload):
        try:
            parse_npm_audit(payload, "fixture")
        except SystemExit:
            return
        bad.append(f"npm payload must be refused: {label}")

    refused("error payload (ENOLOCK shape)",
            {"error": {"code": "ENOLOCK",
                       "summary": "This command requires an existing lockfile."}})
    refused("payload with no vulnerabilities key", {})
    refused("high advisory with no GHSA url to grade",
            {"vulnerabilities": {"pkg": {"severity": "high", "via": [
                {"name": "pkg", "severity": "high"}]}}})
    refused("high entry whose only via is a transitive pointer",
            {"vulnerabilities": {"pkg": {"severity": "high",
                                         "via": ["other-pkg"]}}})
    good = parse_npm_audit({"vulnerabilities": {
        "pkg": {"severity": "high", "via": [
            {"name": "pkg", "severity": "high",
             "url": "https://github.com/advisories/GHSA-xxxx"}]},
        "dependent": {"severity": "high", "via": ["pkg"]},
        "mild": {"severity": "moderate", "via": [
            {"name": "mild", "severity": "moderate",
             "url": "https://github.com/advisories/GHSA-yyyy"}]},
    }}, "fixture")
    if good != {"GHSA-xxxx"}:
        bad.append(f"npm payload: high GHSA extracted, moderate ignored: {good}")
    if parse_npm_audit({"vulnerabilities": {}}, "fixture") != set():
        bad.append("npm payload: empty vulnerabilities is a clean audit")
    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (13 cases)")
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
