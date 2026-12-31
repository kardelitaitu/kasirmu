#!/usr/bin/env python3
"""Fail when a license-server Go file's statement coverage drops below its floor.

Why this exists. On 2026-12-29 the Go coverage campaign closed with every
prod file in apps/license-server at or above 95% statements and the module
total at 98.15% (full suite). Nothing enforced either number: `go test`
prints a percentage and exits 0 whatever it says, so the level reached
would have decayed silently -- the same gap scripts/coverage-floors.json
closed for Rust ("a report nobody reads cannot fire"). This is the Go twin
of verify-coverage-floors.py, grading a coverprofile instead of an
llvm-cov JSON report.

What it grades. The profile CI's go-gate job already produces: that job
runs `go test -short` (the full suite is the expensive one; -short skips
three midtrans webhook tests), and adding -coverprofile to that run costs
nothing measurable, so the gate grades that profile rather than paying
for a second suite. Measured 2026-12-29 under -short: total
12293/12444 = 98.79%, minimum file 96.63% -- the -short skips drop no
file near the floor. Floors live in scripts/go-coverage-floors.json:
per-file 95.0 (the campaign bar itself) and total 96.0 (measured minus
~2, the Rust ratchet rule). Both floors are inclusive: exactly at the
floor passes.

What it enforces beyond the floors. The prod file list is derived from
apps/license-server/*.go (minus _test.go), never hand-listed, so adding
a file cannot slip past the gate: every derived file must either appear
in the profile at/above the floor or carry a reasoned _exemptions entry
(healthcheck.go, a //go:build ignore standalone binary, is the one
exemption). An exemption naming a file that does not exist, or with an
empty reason, refuses -- a stale exemption is a hole waiting for a file
to fall into. A profile entry naming a file not on disk refuses too:
the profile is an input, not a trusted measurement.

Malformed input refuses with exit 2 instead of grading: missing profile,
missing/invalid mode line, a block that does not parse, negative or
non-integer statement/execution counts, a _test.go entry, an empty
profile, a floors file whose floors are not numbers in (0, 100], and a
duplicated block (same file and range twice): go cover never emits one,
and repeating a covered block dilutes the uncovered statements beside
it -- 19 copies of a 1-statement covered block beside 1 uncovered graded
a 50% file at the 95% floor. The Rust/UI coverage gates refuse the same
duplication in their reports; this is their Go twin. An
absent number must never read as a passing one. A file whose blocks sum
to 0 statements (declarations only) is reported as unmeasured and does
not fail the per-file floor -- there is nothing to cover -- but it is
named in the output so the state is visible.

Run:
    python3 scripts/verify/verify-go-coverage-floors.py --profile go-coverage.out
    python3 scripts/verify/verify-go-coverage-floors.py --self-test
"""

from __future__ import annotations

import argparse
import json
import math
import os
import re
import sys
import tempfile

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
DEFAULT_FLOORS = os.path.join(REPO, "scripts", "go-coverage-floors.json")
DEFAULT_SRC = os.path.join(REPO, "apps", "license-server")

# github.com/kasirmu/license-server/web_exchange.go:12.3,15.2 4 1
BLOCK = re.compile(
    r"^(?P<file>.+\.go):(?P<start>\d+)\.(?P<startcol>\d+),"
    r"(?P<end>\d+)\.(?P<endcol>\d+) (?P<stmts>\d+) (?P<count>\d+)$"
)


class Refuse(Exception):
    """Malformed input: exit 2, never grade."""


def load_floors(path):
    try:
        with open(path) as fh:
            data = json.load(fh)
    except (OSError, ValueError) as exc:
        raise Refuse("floors file unreadable: %s (%s)" % (path, exc))
    if not isinstance(data, dict):
        raise Refuse("floors file is not a JSON object: %s" % path)
    floors = {}
    for key in ("per_file_floor", "total_floor"):
        val = data.get(key)
        if isinstance(val, bool) or not isinstance(val, (int, float)):
            raise Refuse("%s is not a number: %r" % (key, val))
        if not math.isfinite(val) or not (0 < val <= 100):
            raise Refuse("%s out of range (0, 100]: %r" % (key, val))
        floors[key] = float(val)
    exemptions = data.get("_exemptions", {})
    if not isinstance(exemptions, dict):
        raise Refuse("_exemptions is not an object")
    for name, reason in exemptions.items():
        if not isinstance(name, str) or not name.endswith(".go") or "/" in name:
            raise Refuse("exemption key is not a plain .go file name: %r" % (name,))
        if not isinstance(reason, str) or not reason.strip():
            raise Refuse("exemption for %s has no reason" % name)
    floors["exemptions"] = exemptions
    return floors


def parse_profile(path):
    """Return {basename: [covered, total]} statement counts."""
    try:
        with open(path) as fh:
            lines = fh.read().splitlines()
    except OSError as exc:
        raise Refuse("coverprofile unreadable: %s (%s)" % (path, exc))
    if not lines:
        raise Refuse("coverprofile is empty: %s" % path)
    mode = lines[0].strip()
    if mode not in ("mode: set", "mode: count", "mode: atomic"):
        raise Refuse("coverprofile mode line invalid: %r" % lines[0])
    per_file = {}
    seen_blocks = set()
    blocks = 0
    for lineno, line in enumerate(lines[1:], start=2):
        if not line.strip():
            continue
        m = BLOCK.match(line.strip())
        if not m:
            raise Refuse(
                "coverprofile line %d does not parse: %r" % (lineno, line))
        base = os.path.basename(m.group("file"))
        if base.endswith("_test.go"):
            raise Refuse(
                "coverprofile line %d names a test file: %s" % (lineno, base))
        # Block identity is graded identity: basename + range. Keying on
        # the full profile path would let the same block re-enter under an
        # alias package prefix and dilute exactly the same way, since
        # grading below is by basename. A repeat with different
        # stmts/count is contradictory, not a second measurement.
        identity = (base, m.group("start"), m.group("startcol"),
                    m.group("end"), m.group("endcol"))
        if identity in seen_blocks:
            raise Refuse(
                "coverprofile line %d duplicates block %s:%s.%s,%s.%s -- "
                "go cover emits each block once; a repeat dilutes the "
                "uncovered statements beside it"
                % (lineno, base, identity[1], identity[2],
                   identity[3], identity[4]))
        seen_blocks.add(identity)
        stmts = int(m.group("stmts"))
        count = int(m.group("count"))
        entry = per_file.setdefault(base, [0, 0])
        entry[1] += stmts
        if count > 0:
            entry[0] += stmts
        blocks += 1
    if blocks == 0:
        raise Refuse("coverprofile carries no blocks: %s" % path)
    return per_file


def prod_files(src_dir):
    try:
        names = os.listdir(src_dir)
    except OSError as exc:
        raise Refuse("source dir unreadable: %s (%s)" % (src_dir, exc))
    return sorted(
        n for n in names if n.endswith(".go") and not n.endswith("_test.go"))


def grade(profile_path, floors_path, src_dir):
    """Return (exit_code, report_lines). 0 pass, 1 below floor, 2 refuse."""
    try:
        floors = load_floors(floors_path)
        per_file = parse_profile(profile_path)
        on_disk = prod_files(src_dir)
    except Refuse as exc:
        return 2, ["REFUSE: %s" % exc]

    exemptions = floors["exemptions"]
    problems = []
    for name in sorted(exemptions):
        if name not in on_disk:
            problems.append(
                "exemption names %s, which is not a prod file in %s -- "
                "stale exemption, remove it" % (name, src_dir))
    for name in sorted(per_file):
        if name not in on_disk:
            problems.append(
                "profile names %s, which is not a prod file in %s -- "
                "stale or foreign profile" % (name, src_dir))
    if problems:
        return 2, ["REFUSE: %s" % p for p in problems]

    per_floor = floors["per_file_floor"]
    total_floor = floors["total_floor"]
    failures = []
    notes = []
    covered = total = 0
    for name in on_disk:
        if name in exemptions:
            notes.append("exempt  %s (%s)" % (name, exemptions[name]))
            continue
        if name not in per_file:
            failures.append(
                "%s: absent from coverprofile (floor %.2f%%) -- ungraded "
                "files do not pass; add tests or a reasoned exemption"
                % (name, per_floor))
            continue
        cov, tot = per_file[name]
        covered += cov
        total += tot
        if tot == 0:
            notes.append("unmeasured (0 statements)  %s" % name)
            continue
        pct = 100.0 * cov / tot
        if pct < per_floor:
            failures.append(
                "%s: %.2f%% (%d/%d statements) below per-file floor %.2f%%"
                % (name, pct, cov, tot, per_floor))
    if total == 0:
        return 2, ["REFUSE: profile totals 0 statements -- nothing measured"]
    total_pct = 100.0 * covered / total
    if total_pct < total_floor:
        failures.append(
            "TOTAL: %.2f%% (%d/%d statements) below total floor %.2f%%"
            % (total_pct, covered, total, total_floor))

    lines = list(notes)
    if failures:
        lines.append("go coverage floors: FAIL")
        lines.extend("  " + f for f in failures)
        lines.append(
            "  total %.2f%% (%d/%d), per-file floor %.2f%%, total floor %.2f%%"
            % (total_pct, covered, total, per_floor, total_floor))
        return 1, lines
    graded = len([n for n in on_disk if n not in exemptions])
    lines.append(
        "go coverage floors: OK -- %d files graded, every file >= %.2f%%, "
        "total %.2f%% (%d/%d) >= %.2f%%"
        % (graded, per_floor, total_pct, covered, total, total_floor))
    return 0, lines


def _write(path, text):
    with open(path, "w") as fh:
        fh.write(text)


def self_test():
    """Prove both directions on fixtures. Returns exit code."""
    cases = []

    def expect(name, want_code, profile, floors=None, files=("a.go", "b.go")):
        cases.append((name, want_code, profile, floors, files))

    good_floors = {"per_file_floor": 95.0, "total_floor": 96.0,
                   "_exemptions": {}}
    # a.go 19/20 = 95.00 exactly (boundary passes), b.go 20/20.
    boundary = ("mode: set\n"
                "example.com/m/a.go:1.1,2.1 19 1\n"
                "example.com/m/a.go:3.1,4.1 1 0\n"
                "example.com/m/b.go:1.1,2.1 20 1\n")
    expect("boundary exact floor passes", 0, boundary, good_floors)
    # a.go 18/20 = 90 below per-file floor.
    below = boundary.replace("19 1", "18 1").replace("1 0", "2 0")
    expect("below per-file floor fails", 1, below, good_floors)
    # Both files at 95.00: per-file passes, total 95.00 < 96 fails.
    total_below = ("mode: count\n"
                   "example.com/m/a.go:1.1,2.1 19 1\n"
                   "example.com/m/a.go:3.1,4.1 1 0\n"
                   "example.com/m/b.go:1.1,2.1 19 1\n"
                   "example.com/m/b.go:3.1,4.1 1 0\n")
    expect("below total floor fails", 1, total_below, good_floors)
    # b.go absent from profile: ungraded does not pass.
    missing = "mode: set\nexample.com/m/a.go:1.1,2.1 20 1\n"
    expect("file absent from profile fails", 1, missing, good_floors)
    # ... unless exempt with a reason.
    exempt_floors = dict(good_floors, _exemptions={"b.go": "build ignore"})
    expect("reasoned exemption passes", 0, missing, exempt_floors)
    # Exemption without a reason refuses.
    expect("reasonless exemption refuses", 2, missing,
           dict(good_floors, _exemptions={"b.go": "  "}))
    # Exemption for a nonexistent file refuses.
    expect("stale exemption refuses", 2, boundary,
           dict(good_floors, _exemptions={"ghost.go": "gone"}))
    # Profile naming a file not on disk refuses.
    foreign = boundary + "example.com/m/ghost.go:1.1,2.1 5 1\n"
    expect("foreign profile entry refuses", 2, foreign, good_floors)
    # Malformed profiles refuse.
    expect("empty profile refuses", 2, "", good_floors)
    expect("bad mode refuses", 2, "mode: banana\n" + boundary.split("\n", 1)[1],
           good_floors)
    expect("unparseable block refuses", 2,
           "mode: set\nexample.com/m/a.go nonsense\n", good_floors)
    expect("negative count refuses", 2,
           "mode: set\nexample.com/m/a.go:1.1,2.1 20 -1\n", good_floors)
    expect("test file entry refuses", 2,
           "mode: set\nexample.com/m/a_test.go:1.1,2.1 20 1\n", good_floors)
    expect("no blocks refuses", 2, "mode: set\n", good_floors)
    # A duplicated covered block must not dilute an uncovered one: honest
    # a.go is 1/2 = 50%, but 19 copies of the covered block read 19/20 =
    # 95.00 and graded clean before this refusal.
    duplicated = ("mode: set\n"
                  + "example.com/m/a.go:1.1,2.1 1 1\n" * 19
                  + "example.com/m/a.go:3.1,4.1 1 0\n"
                  + "example.com/m/b.go:1.1,2.1 20 1\n")
    expect("duplicated covered block refuses", 2, duplicated, good_floors)
    # Same block, contradictory count: not a second measurement.
    expect("contradictory duplicate block refuses", 2,
           "mode: set\n"
           "example.com/m/a.go:1.1,2.1 20 0\n"
           "example.com/m/a.go:1.1,2.1 20 1\n"
           "example.com/m/b.go:1.1,2.1 20 1\n", good_floors)
    # The same block under an alias package prefix is still a duplicate:
    # grading is by basename, so the alias dilutes identically.
    expect("alias-prefix duplicate block refuses", 2,
           "mode: set\n"
           "example.com/m/a.go:1.1,2.1 1 1\n"
           "example.com/other/a.go:1.1,2.1 1 1\n"
           "example.com/m/b.go:1.1,2.1 20 1\n", good_floors)
    # Malformed floors refuse.
    expect("floor above 100 refuses", 2, boundary,
           dict(good_floors, per_file_floor=100.1))
    expect("floor not a number refuses", 2, boundary,
           dict(good_floors, total_floor="96"))
    expect("floor bool refuses", 2, boundary,
           dict(good_floors, per_file_floor=True))

    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "src")
        os.mkdir(src)
        profile_path = os.path.join(tmp, "cover.out")
        floors_path = os.path.join(tmp, "floors.json")
        for name, want, profile, floors, files in cases:
            for old in os.listdir(src):
                os.unlink(os.path.join(src, old))
            for f in files:
                _write(os.path.join(src, f), "package m\n")
            _write(profile_path, profile)
            _write(floors_path, json.dumps(floors))
            code, lines = grade(profile_path, floors_path, src)
            if code != want:
                failures += 1
                print("self-test FAIL: %s -- want exit %d, got %d: %s"
                      % (name, want, code, "; ".join(lines)))
        # Missing profile file refuses (not a pass).
        code, _ = grade(os.path.join(tmp, "nope.out"), floors_path, src)
        if code != 2:
            failures += 1
            print("self-test FAIL: missing profile -- want exit 2, got %d" % code)
    total_cases = len(cases) + 1
    if failures:
        print("go coverage floors self-test: %d/%d FAILED"
              % (failures, total_cases))
        return 1
    print("go coverage floors self-test: %d cases OK" % total_cases)
    return 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--profile", help="coverprofile to grade")
    parser.add_argument("--floors", default=DEFAULT_FLOORS)
    parser.add_argument("--src", default=DEFAULT_SRC)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if not args.profile:
        parser.error("--profile is required (or --self-test)")
    code, lines = grade(args.profile, args.floors, args.src)
    for line in lines:
        print(line)
    return code


if __name__ == "__main__":
    sys.exit(main())
