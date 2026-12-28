#!/usr/bin/env python3
"""Grade the UI coverage report against the Ui floors in coverage-floors.json.

WHY THIS EXISTS
---------------
ui/vite.config.ts produced a coverage report and nothing ever read it. The
reporters have been writing coverage/ui/coverage-summary.json for months, and a
grep for a consumer returns only the two scripts that GENERATE it -- the
shape coverage-floors.json already names as the defect it exists to close:
"A report nobody reads cannot fire."

The target numbers that did exist were not a ratchet and had gone stale in the
safe direction. docs/records/benchmarks/coverage-report-2026-07-20.md set
Lines >= 50%, Branches >= 40%, Functions >= 50%. Nothing enforced them, and by
2026-10-28 the code sits at 87.71 / 78.02 / 82.70. A threshold the code clears
by 35 points is not a threshold; it is a comment.

WHY A SEPARATE CHECKER RATHER THAN A MODE OF verify-coverage-floors.py
-----------------------------------------------------------------------
That script reads a cargo-llvm-cov report keyed by CRATE and grades line
coverage per crate; it has no notion of statements, functions or branches
because rustc coverage does not report them this way. This reads vitest v8
coverage-summary.json, keyed by metric with four dimensions. Different input,
different shape, different failure mode -- the same reason
check-client-type-drift.py is not a mode of check-api-surface.py.

STABILITY, MEASURED BEFORE THE FLOOR WAS CHOSEN
-----------------------------------------------
Two consecutive full runs on 2026-10-28 produced identical percentages in all
four metrics (delta 0.00), so the report is deterministic and a two-point floor
cannot fire on run-to-run noise. That measurement is why the floors sit two
points below the measured value rather than, say, one: the margin is for code
churn, not for jitter.

HOW IT GRADES
-------------
Each of the four metrics in coverage-summary.json total.pct is compared with
its floor in coverage-floors.json ui_floors. A metric BELOW its floor is a
finding. Missing metric in the report is a finding too -- an absent number must
not read as a passing one.

On top of the aggregate, `ui_area_floors` in the same manifest carries directory
area floors. An entry is keyed by area name and holds one floor per metric plus
the path prefixes under `ui/src/` it covers (a single prefix defaults to the
key; `prefixes` groups small features under one floor). The measured area number
is summed covered/total over the report's per-file entries -- never a mean of
per-file percentages. A prefix matching no counted file, or an area whose metric
has a zero denominator, is a refusal (exit 2): a stale directory name must not
grade as a pass. The aggregate floors stay in force.

Exit codes follow the house law: 0 = graded and every metric at or above its
floor, 1 = a metric below its floor, 2 = an input would not open or parse (a
refusal is not a verdict, and a missing report is not a 0% report).

--suggest AND WHY IT IS A MODE OF THIS SCRIPT
---------------------------------------------
The floors are a ratchet two points below the measurement (coverage-floors.json
"_moving_a_floor"), so every confirming pair carries work: N measurements minus
their current floors is N possible raises. Doing that arithmetic by hand is how
the UI floors sat 1.3 points under their own contract until 2026-12-26
(ui_floors 85.7/83.1/80.7/76.0 against a measured 88.99/86.27/83.41/79.39), and
it is how an AREA floor silently falls behind while the aggregate looks healthy:
the aggregate is a weighted merge, so an area can drift down without moving it.
--suggest turns a pair into that list mechanically, with the same rounding the
manifest uses (measured - 2.0, floored to 0.1). It prints RAISES ONLY: a
measurement below its floor is a grading failure, never a reason to lower a
floor, so it proposes nothing there and the caller must not read silence as
permission. It grades nothing and always exits 0 once both inputs parse.

WHAT IT DOES NOT CLAIM
----------------------
It grades the AGGREGATE plus the declared directory areas, not every file. A
single file inside a graded area can still fall to zero while the area total
holds; per-file floors would need a measured baseline per file, which nobody has
agreed to. It also cannot see e2e-only flows (login, payments, shifts) covered
by Playwright and not vitest; those are excluded from the numerator by
construction, not by choice.
"""
from __future__ import annotations

import argparse
import contextlib
import io
import json
import math
import shutil
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_SUMMARY = ROOT / "coverage" / "ui" / "coverage-summary.json"
DEFAULT_FLOORS = ROOT / "scripts" / "coverage-floors.json"
METRICS = ("lines", "statements", "functions", "branches")

#: Where fixtures are written when the host sets a temp variable. A host whose
#: confinement denies files under its default temp (measured 2026-11-09 on the
#: agent host: every write into a TemporaryDirectory is EPERM) can point this at
#: a directory it allows; unset leaves tempfile's own default in force.
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root() -> str | None:
    """The temp root this file's fixtures are written under (None = system default)."""
    import os
    return next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)


class _FixtureDir:
    """A self-deleting temp directory that also works on Python 3.9.

    `tempfile.TemporaryDirectory(ignore_cleanup_errors=True)` is 3.10+, and a
    bare `python3` on this host is 3.9.6 -- so a direct self-test run died with
    `TypeError: __init__() got an unexpected keyword argument
    'ignore_cleanup_errors'` before grading a single case (measured 2026-12-26).
    mkdtemp plus an ignore-errors rmtree is the same behaviour with no version
    floor, and it is the substitution check-docs-budget.py and
    verify-component-docs.py already made.
    """

    def __init__(self, parent_dir: str | None = None) -> None:
        self._parent = parent_dir
        self._path: str | None = None

    def __enter__(self) -> str:
        self._path = tempfile.mkdtemp(dir=self._parent)
        return self._path

    def __exit__(self, *exc_info: object) -> bool:
        if self._path is not None:
            shutil.rmtree(self._path, ignore_errors=True)
        return False


def load_floors(path: Path) -> dict[str, float]:
    """The ui_floors map. A missing or malformed key is a refusal, not a zero floor."""
    data = json.loads(path.read_text(encoding="utf-8"))
    floors = data.get("ui_floors")
    if not isinstance(floors, dict) or not floors:
        raise ValueError(f"{path} has no ui_floors map")
    return {k: float(v) for k, v in floors.items()}


def load_area_floors(path: Path) -> dict[str, dict]:
    """The ui_area_floors map: area name -> {"prefixes": [str], "floors": {metric: float}}.

    Every entry must declare a numeric floor for all four metrics and at least
    one non-empty prefix. Prefixes across entries may not overlap (equal, or one
    nested under the other) because a file must belong to at most one area.
    """
    data = json.loads(path.read_text(encoding="utf-8"))
    areas = data.get("ui_area_floors")
    if not isinstance(areas, dict) or not areas:
        raise ValueError(f"{path} has no ui_area_floors map")
    out: dict[str, dict] = {}
    for name, spec in areas.items():
        if not isinstance(spec, dict):
            raise ValueError(f"{path}: ui_area_floors[{name}] must be an object")
        prefixes = spec.get("prefixes", [name])
        if (not isinstance(prefixes, list) or not prefixes
                or not all(isinstance(p, str) and p.strip("/") for p in prefixes)):
            raise ValueError(f"{path}: ui_area_floors[{name}] has an invalid prefixes list")
        prefixes = [p.strip("/") for p in prefixes]
        floors = {}
        for m in METRICS:
            value = spec.get(m)
            if isinstance(value, bool) or not isinstance(value, (int, float)):
                raise ValueError(f"{path}: ui_area_floors[{name}] has no numeric floor for {m}")
            floors[m] = float(value)
        out[name] = {"prefixes": prefixes, "floors": floors}
    flat = [(name, p) for name, spec in out.items() for p in spec["prefixes"]]
    for i, (n1, p1) in enumerate(flat):
        for n2, p2 in flat[i + 1:]:
            if p1 == p2 or p1.startswith(p2 + "/") or p2.startswith(p1 + "/"):
                raise ValueError(
                    f"{path}: ui_area_floors prefixes overlap: {p1} ({n1}) and {p2} ({n2})")
    return out


def measured(summary: dict) -> dict[str, float]:
    """total.pct per metric."""
    total = summary.get("total")
    if not isinstance(total, dict):
        raise ValueError("coverage-summary.json has no total block")
    out = {}
    for m in METRICS:
        block = total.get(m)
        if not isinstance(block, dict) or "pct" not in block:
            raise ValueError(f"missing total.{m}.pct")
        out[m] = float(block["pct"])
    return out


def _relative_src_path(key: str) -> str | None:
    """Path of a per-file summary entry relative to `ui/src/`, or None if not under it."""
    k = key.replace("\\", "/")
    for marker in ("/ui/src/",):
        idx = k.find(marker)
        if idx != -1:
            return k[idx + len(marker):]
    if k.startswith("ui/src/"):
        return k[len("ui/src/"):]
    return None


def area_metrics(summary: dict, prefixes: list[str]) -> dict[str, float]:
    """Summed covered/total percentage per metric over the files matching `prefixes`."""
    per = {m: [0, 0] for m in METRICS}
    matched = 0
    for key, block in summary.items():
        if key == "total" or not isinstance(block, dict):
            continue
        rel = _relative_src_path(key)
        if rel is None or not any(rel == p or rel.startswith(p + "/") for p in prefixes):
            continue
        matched += 1
        for m in METRICS:
            b = block.get(m)
            if not isinstance(b, dict) or "covered" not in b or "total" not in b:
                raise ValueError(f"report entry {key} has no usable {m} block")
            per[m][0] += int(b["covered"])
            per[m][1] += int(b["total"])
    if matched == 0:
        raise ValueError(f"no report files match area prefixes {prefixes}")
    out = {}
    for m in METRICS:
        cov, tot = per[m]
        if tot <= 0:
            raise ValueError(
                f"area prefixes {prefixes} have no {m} denominator (total=0); group small areas or drop the metric")
        out[m] = cov / tot * 100.0
    return out


def area_measured(summary: dict, area_floors: dict[str, dict]) -> dict[str, dict[str, float]]:
    """Measured per-metric percentages for every declared area."""
    return {name: area_metrics(summary, spec["prefixes"]) for name, spec in area_floors.items()}


def grade(summary: dict, floors: dict[str, float],
          area_floors: dict[str, dict] | None = None) -> tuple[int, list[str]]:
    """0 and no findings when every aggregate metric and every area clears its floor.

    Raises ValueError for a structurally unusable report (missing total, an area
    prefix matching no counted file, a zero denominator); those are refusals, not
    findings.
    """
    got = measured(summary)
    findings = []
    for m in METRICS:
        floor = floors.get(m)
        if floor is None:
            findings.append(f"metric {m} has no floor in coverage-floors.json ui_floors")
            continue
        if got[m] < floor:
            findings.append(f"{m} {got[m]:.2f}% is below its floor {floor:.1f}%")
    for name, got_area in area_measured(summary, area_floors or {}).items():
        a_floors = area_floors[name]["floors"]
        for m in METRICS:
            if got_area[m] < a_floors[m]:
                findings.append(
                    f"area {name} {m} {got_area[m]:.2f}% is below its floor {a_floors[m]:.1f}%")
    return (1 if findings else 0), findings


def floor_for(measured_pct: float) -> float:
    """The ratchet floor a measurement earns: two points below it, floored to 0.1.

    The truncation is the manifest's own convention (the value is written as a
    one-decimal number, never rounded up), so a suggestion written back into
    coverage-floors.json is the same number the next --suggest reads out. See
    "_moving_a_floor" in that file.
    """
    return math.floor((measured_pct - 2.0) * 10) / 10.0


def suggestions(summary: dict, floors: dict[str, float],
                area_floors: dict[str, dict] | None = None) -> list[tuple]:
    """Raises the measurement has earned: (kind, area, metric, current, proposed).

    Raises ONLY. A metric measured BELOW its floor yields no candidate -- the
    floor is not lowered, and silence must not be read as permission to lower it.
    A metric the manifest does not floor is a ValueError, the same refusal
    grade() gives: an unfloored metric cannot be suggested up either.
    """
    out: list[tuple] = []
    got = measured(summary)
    for m in METRICS:
        if m not in floors:
            raise ValueError(f"metric {m} has no floor in the manifest ui_floors")
        proposed = floor_for(got[m])
        if proposed > floors[m] + 1e-9:
            out.append(("aggregate", "ui", m, floors[m], proposed))
    for name, got_area in area_measured(summary, area_floors or {}).items():
        a_floors = area_floors[name]["floors"]
        for m in METRICS:
            proposed = floor_for(got_area[m])
            if proposed > a_floors[m] + 1e-9:
                out.append(("area", name, m, a_floors[m], proposed))
    return out


def suggestions_pair(summary_a: dict, summary_b: dict, floors: dict[str, float],
                     area_floors: dict[str, dict] | None = None) -> list[tuple]:
    """The same proposals, taken from the LOWER of two confirming runs.

    Area branch counts jitter by fractions of a point between two runs of the same
    tree (one flipped arm in a shared helper moves an area's number), so a floor
    raised on a single run's figure ratchets on noise. The proposal is computed
    from the per-metric minimum, like the Rust grader's --suggest --also.
    """
    out: list[tuple] = []
    ga_a = measured(summary_a)
    ga_b = measured(summary_b)
    for m in METRICS:
        proposed = floor_for(min(ga_a[m], ga_b[m]))
        if proposed > floors[m] + 1e-9:
            out.append(("aggregate", "ui", m, floors[m], proposed, ga_a[m], ga_b[m]))
    if area_floors:
        areas_a = area_measured(summary_a, area_floors)
        areas_b = area_measured(summary_b, area_floors)
        for name in area_floors:
            if name not in areas_a or name not in areas_b:
                continue
            af = area_floors[name]["floors"]
            for m in METRICS:
                proposed = floor_for(min(areas_a[name][m], areas_b[name][m]))
                if proposed > af[m] + 1e-9:
                    out.append(("area", name, m, af[m], proposed,
                                areas_a[name][m], areas_b[name][m]))
    return out


def _summary(pct: dict[str, float]) -> dict:
    """A minimal coverage-summary.json for the self-test."""
    return {"total": {m: {"pct": pct[m]} for m in METRICS}}


def self_test() -> int:
    """Prove the check fires on a shortfall and stays quiet when the floors are met."""
    floors = {"lines": 85.7, "statements": 83.1, "functions": 80.7, "branches": 76.0}
    failures = 0
    above = {"lines": 87.71, "statements": 85.10, "functions": 82.70, "branches": 78.02}
    code, findings = grade(_summary(above), floors)
    if code != 0 or findings:
        print(f"FAIL self-test: the real measurement was rejected: {findings}", file=sys.stderr)
        failures += 1
    # one metric below, the rest above -> must fire and name ONLY that metric
    below = dict(above); below["branches"] = 70.0
    code, findings = grade(_summary(below), floors)
    if code != 1 or len(findings) != 1 or "branches" not in findings[0]:
        print(f"FAIL self-test: a single shortfall was not isolated: {findings}", file=sys.stderr)
        failures += 1
    # exactly on the floor is a pass: the floor is inclusive
    exact = {m: floats for m, floats in floors.items()}
    code, findings = grade(_summary(exact), floors)
    if code != 0:
        print(f"FAIL self-test: a metric exactly at its floor was rejected: {findings}", file=sys.stderr)
        failures += 1
    # a missing metric must not read as a passing one
    broken = _summary(above)
    del broken["total"]["branches"]
    try:
        grade(broken, floors)
        print("FAIL self-test: a report with no branches number graded clean", file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    # ── per-area floors ───────────────────────────────────────────────────
    area_floors = {"features/demo": {"prefixes": ["features/demo"],
                                     "floors": {m: 50.0 for m in METRICS}}}

    def _with_area(summary, rel, covered, total):
        summary["/r/ui/src/" + rel] = {
            m: {"covered": covered, "total": total,
                "pct": (covered / total * 100) if total else 0}
            for m in METRICS}
        return summary

    # aggregate holds at 60%, the area holds at 60% -> clean
    code, findings = grade(_with_area(_summary(above), "features/demo/a.ts", 60, 100),
                           floors, area_floors)
    if code != 0 or findings:
        print(f"FAIL self-test: an area above its floor was rejected: {findings}", file=sys.stderr)
        failures += 1
    # aggregate STILL holds at 60%, the area drops to zero -> must fire on the area
    code, findings = grade(_with_area(_summary(above), "features/demo/a.ts", 0, 100),
                           floors, area_floors)
    if code != 1 or len(findings) != 4 or not all("features/demo" in f for f in findings):
        print(f"FAIL self-test: a zeroed area was not isolated: {findings}", file=sys.stderr)
        failures += 1
    # area exactly at its floor passes (inclusive)
    code, findings = grade(_with_area(_summary(above), "features/demo/a.ts", 50, 100),
                           floors, area_floors)
    if code != 0:
        print(f"FAIL self-test: an area exactly at its floor was rejected: {findings}", file=sys.stderr)
        failures += 1
    # a declared area with no files in the report is a refusal, not a vacuous pass
    try:
        grade(_summary(above), floors, area_floors)
        print("FAIL self-test: an area with no report files graded clean", file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    # a group entry sums covered/total across its prefixes: a 100/100 file and a
    # 0/200 file weigh 33.33%, NOT the unweighted mean of their percentages (50%)
    grouped = {"features/small": {"prefixes": ["features/a", "features/b"],
                                  "floors": {m: 40.0 for m in METRICS}}}
    g_ok = _summary(above)
    g_ok["/r/ui/src/features/a/x.ts"] = {m: {"covered": 100, "total": 100, "pct": 100.0} for m in METRICS}
    g_ok["/r/ui/src/features/b/y.ts"] = {m: {"covered": 0, "total": 100, "pct": 0.0} for m in METRICS}
    code, findings = grade(g_ok, floors, grouped)
    if code != 0:
        print(f"FAIL self-test: a weighted 50% grouped area cleared its 40 floor wrongly: {findings}", file=sys.stderr)
        failures += 1
    g_low = _summary(above)
    g_low["/r/ui/src/features/a/x.ts"] = {m: {"covered": 100, "total": 100, "pct": 100.0} for m in METRICS}
    g_low["/r/ui/src/features/b/y.ts"] = {m: {"covered": 0, "total": 200, "pct": 0.0} for m in METRICS}
    code, findings = grade(g_low, floors, grouped)
    if code != 1 or not all("features/small" in f for f in findings):
        print(f"FAIL self-test: a weighted 33.33% grouped area graded clean: {findings}", file=sys.stderr)
        failures += 1
    # an area whose metric has a zero denominator refuses
    try:
        grade(_with_area(_summary(above), "features/demo/a.ts", 0, 0), floors, area_floors)
        print("FAIL self-test: an area with a zero denominator graded clean", file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    # ── --also: the pair rule (lower run decides) ─────────────────────────
    # Two runs of the same tree jitter by fractions of a point; a raise taken
    # from the higher one ratchets on noise. Agreement proposes, disagreement
    # does not.
    full = {m: 100.0 for m in METRICS}
    # 87.6 x 100: the lower run computes 85.6, BELOW the 85.7 floor, so the pair
    # proposes nothing -- while the higher run alone would have proposed 98.0.
    lagging = {m: 87.6 for m in METRICS}
    # A uniform floor, because the real manifest's floors differ per metric and a
    # fixture that reuses them would test the branch floor instead of this rule.
    uniform = {m: 85.7 for m in METRICS}
    if suggestions_pair(_summary(full), _summary(lagging), uniform) != []:
        print("FAIL self-test: --also ignored the lower run (100 vs 87.6 proposed a raise)",
              file=sys.stderr)
        failures += 1
    if not suggestions(_summary(full), uniform):
        print("FAIL self-test: the single-run baseline this pair case leans on is silent",
              file=sys.stderr)
        failures += 1
    if len(suggestions_pair(_summary(full), _summary(full), uniform)) != len(METRICS):
        print("FAIL self-test: --also on two agreeing 100% runs did not propose every metric",
              file=sys.stderr)
        failures += 1
    # ── --suggest: the ratchet arithmetic ─────────────────────────────────
    # The historical pair (87.71/85.10/82.70/78.02 measured against floors at
    # exactly measured-2) earns NOTHING: this is the "pair was a no-op" case, and
    # an off-by-one in the comparison (>= instead of >) would invent four raises.
    if suggestions(_summary(above), floors) != []:
        print(f"FAIL self-test: a pair exactly two points above every floor proposed a raise:"
              f" {suggestions(_summary(above), floors)}", file=sys.stderr)
        failures += 1
    # A metric that genuinely rose proposes its own raise and only that one.
    risen = dict(above); risen["lines"] = 90.0
    got_s = suggestions(_summary(risen), floors)
    if got_s != [("aggregate", "ui", "lines", 85.7, 88.0)]:
        print(f"FAIL self-test: a risen aggregate metric was not proposed alone: {got_s}",
              file=sys.stderr)
        failures += 1
    # An AREA two points clear of its floor proposes too -- the arm that the
    # aggregate cannot see, because a small area moves the total by nothing.
    area_s = {"features/demo": {"prefixes": ["features/demo"],
                                "floors": {m: 40.0 for m in METRICS}}}
    got_s = suggestions(_with_area(_summary(exact), "features/demo/a.ts", 60, 100), floors, area_s)
    if got_s != [("area", "features/demo", m, 40.0, 58.0) for m in METRICS]:
        print(f"FAIL self-test: an area two points clear of its floor was not proposed:"
              f" {got_s}", file=sys.stderr)
        failures += 1
    # BELOW its floor: no candidate, ever. A lowering suggestion would invert the
    # ratchet, so silence here is the contract.
    got_s = suggestions(_summary({m: 20.0 for m in METRICS}), floors)
    if got_s != []:
        print(f"FAIL self-test: a measurement below its floor proposed a change: {got_s}",
              file=sys.stderr)
        failures += 1
    # load_floors() -- the only function that touches disk, and it had no case: every
    # grade() case above builds its floors inline, so the sabotage sweep found it SURVIVED
    # on 2026-11-06. A body of `return {}` would have passed every metric vacuously.
    with _FixtureDir(parent_dir=fixture_root()) as tmp:
        good = Path(tmp) / "floors.json"
        good.write_text(json.dumps({"ui_floors": {"lines": 85.7, "branches": 76}}), encoding="utf-8")
        if load_floors(good) != {"lines": 85.7, "branches": 76.0}:
            print(f"FAIL self-test: load_floors() misread a ui_floors manifest: {load_floors(good)}", file=sys.stderr)
            failures += 1
        # A manifest with no ui_floors map must refuse, not read as "no metric is gated".
        for label, body in (("absent", {}), ("empty", {"ui_floors": {}}),
                            ("not a map", {"ui_floors": [1, 2]})):
            bad = Path(tmp) / f"{label.replace(' ', '-')}.json"
            bad.write_text(json.dumps(body), encoding="utf-8")
            try:
                load_floors(bad)
                print(f"FAIL self-test: a {label} ui_floors manifest graded clean", file=sys.stderr)
                failures += 1
            except ValueError:
                pass
        # load_area_floors() -- a real entry and group, then every shape that must refuse.
        area_good = Path(tmp) / "areas.json"
        area_good.write_text(json.dumps({"ui_area_floors": {"features/demo": {
            "lines": 80, "statements": 80, "functions": 80, "branches": 80}}}), encoding="utf-8")
        loaded = load_area_floors(area_good)
        if loaded != {"features/demo": {"prefixes": ["features/demo"],
                                        "floors": {"lines": 80.0, "statements": 80.0,
                                                   "functions": 80.0, "branches": 80.0}}}:
            print(f"FAIL self-test: load_area_floors() misread a manifest: {loaded}", file=sys.stderr)
            failures += 1
        area_group = Path(tmp) / "areas-group.json"
        area_group.write_text(json.dumps({"ui_area_floors": {"features/small": {
            "prefixes": ["features/a", "features/b"], "lines": 70, "statements": 70,
            "functions": 70, "branches": 70}}}), encoding="utf-8")
        if load_area_floors(area_group)["features/small"]["prefixes"] != ["features/a", "features/b"]:
            print("FAIL self-test: load_area_floors() lost a group prefixes list", file=sys.stderr)
            failures += 1
        full_area = {"lines": 80, "statements": 80, "functions": 80, "branches": 80}
        for label, body in (
            ("absent", {}),
            ("empty", {"ui_area_floors": {}}),
            ("not a map", {"ui_area_floors": [1, 2]}),
            ("entry not a map", {"ui_area_floors": {"features/demo": 80}}),
            ("missing metric", {"ui_area_floors": {"features/demo": {
                "lines": 80, "statements": 80, "functions": 80}}}),
            ("empty prefixes", {"ui_area_floors": {"features/demo": {
                "prefixes": [], **full_area}}}),
            ("overlapping prefixes", {"ui_area_floors": {
                "features/demo": dict(full_area),
                "features/demo/sub": dict(full_area)}}),
        ):
            bad = Path(tmp) / f"area-{label.replace(' ', '-')}.json"
            bad.write_text(json.dumps(body), encoding="utf-8")
            try:
                load_area_floors(bad)
                print(f"FAIL self-test: an area-floors manifest ({label}) graded clean", file=sys.stderr)
                failures += 1
            except ValueError:
                pass
    if failures:
        print(f"self-test: {failures} FAILURE(S)", file=sys.stderr)
        return 1
    print("self-test: OK (19 cases -- real measurement passes, one shortfall fires, an exact"
          " floor passes, an absent metric refuses, a zeroed area fails while the aggregate"
          " holds, a grouped area is weighted by lines, --suggest proposes only raises (a"
          " pair at measured-2 earns nothing, a below-floor metric earns nothing), and"
          " load_floors()/load_area_floors() read real manifests while refusing malformed"
          " ones)")

    # r184: main()'s shell -- argv and root graded against a tempdir fixture
    # carrying BOTH inputs, the r166..r183 pattern. The missing-summary case
    # is the redirect kill: a main that ignored root would grade the REAL
    # summary (which exists) and return 0 where the fixture demands 2.
    shell = 0
    def _shell(files, argv=None):
        with _FixtureDir(parent_dir=fixture_root()) as td:
            base = Path(td)
            for rel, content in files.items():
                dst = base / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(content, encoding="utf-8")
            out, err = io.StringIO(), io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = main(argv=[] if argv is None else argv, root=base)
            return rc, out.getvalue() + err.getvalue()
    FL = json.dumps({"ui_floors": {"lines": 50, "statements": 50,
                                   "functions": 50, "branches": 50},
                     "ui_area_floors": {"features/demo": {
                         "lines": 50, "statements": 50,
                         "functions": 50, "branches": 50}}})
    AREA_FILE = "/r/ui/src/features/demo/a.ts"

    def sum_with(total_pct, area_cov, area_tot):
        return json.dumps({
            "total": {m: {"pct": total_pct[m]} for m in METRICS},
            AREA_FILE: {m: {"covered": area_cov, "total": area_tot,
                            "pct": (area_cov / area_tot * 100) if area_tot else 0}
                        for m in METRICS}})

    SUM_OK = sum_with({m: 60.0 for m in METRICS}, 60, 100)
    SUM_LOW = sum_with({m: (40.0 if m == "branches" else 60.0) for m in METRICS}, 60, 100)
    shell += 1
    rc, text = _shell({"scripts/coverage-floors.json": FL,
                       "coverage/ui/coverage-summary.json": SUM_OK})
    if rc != 0 or "OK (every metric" not in text:
        print(f"  x a fixture at its floors must exit 0 (rc={rc} text={text[-80:]!r})", file=sys.stderr)
        return 1
    shell += 1
    rc, text = _shell({"scripts/coverage-floors.json": FL,
                       "coverage/ui/coverage-summary.json": SUM_LOW})
    if rc != 1 or "branches" not in text:
        print(f"  x a shortfall must exit 1 naming the metric (rc={rc} text={text[-80:]!r})", file=sys.stderr)
        return 1
    shell += 1
    rc, text = _shell({"scripts/coverage-floors.json": FL})
    if rc != 2 or "cannot read the coverage summary" not in text:
        print(f"  x a missing summary must refuse with exit 2 (rc={rc} text={text[-80:]!r})", file=sys.stderr)
        return 1
    shell += 1
    rc, text = _shell({"coverage/ui/coverage-summary.json": SUM_OK,
                       "scripts/coverage-floors.json": json.dumps({})})
    if rc != 2 or "cannot read the floors manifest" not in text:
        print(f"  x floors without a ui_floors map must refuse rc 2 (rc={rc})", file=sys.stderr)
        return 1
    shell += 1
    rc, text = _shell({"scripts/coverage-floors.json": FL,
                       "coverage/ui/coverage-summary.json":
                           sum_with({m: 60.0 for m in METRICS}, 0, 100)})
    if rc != 1 or "features/demo" not in text:
        print(f"  x a zeroed area with aggregate 60% must exit 1 naming the area "
              f"(rc={rc} text={text[-120:]!r})", file=sys.stderr)
        return 1
    shell += 1
    rc, text = _shell({"scripts/coverage-floors.json": FL,
                       "coverage/ui/coverage-summary.json":
                           json.dumps({"total": {m: {"pct": 60.0} for m in METRICS}})})
    if rc != 2 or "no report files match" not in text:
        print(f"  x an area absent from the report must refuse rc 2 (rc={rc} text={text[-120:]!r})",
              file=sys.stderr)
        return 1
    print(f"  shell: {shell} case(s) behave through main()")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard for the ladder (r236 -- the r228 lesson).

    Rung 6 drives --self-test through argv from INSIDE the ladder, and the
    self-test ends in this call, so without the guard that nested run would
    recurse. The guard turns it into a printed skip.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        print("  (ladder re-entry from a nested --self-test: skipped)")
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """r236: the root contract, graded on fixture trees through main().

    The summary path is the dangerous one, because unlike the other checkers
    in this arc the real checkout's summary EXISTS. A main() that ignored its
    root would grade this repository's own report against the fixture's
    floors and return a plausible verdict instead of refusing -- which is why
    rung 1 is not "a shortfall fires" but "a fixture with NO summary must
    refuse exit 2", the arm that cannot be satisfied by reading the real tree.

    Rungs also pin what an EXPLICIT --summary/--floors does under a root, the
    override the docstring promises but no case reached before this round.
    """
    def run(root_dir, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root_dir))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def build(tmp, files, label="fx"):
        """A fixture root holding the given {relative path: text} files."""
        base = Path(tempfile.mkdtemp(dir=tmp, prefix=label + "_"))
        for rel, text in files.items():
            p = base / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            # io.open, not Path.write_text: its `newline` kwarg is 3.10+, and the
            # unversioned python3 here is 3.9.6 (same floor as _FixtureDir above).
            with io.open(p, "w", encoding="utf-8", newline="\n") as fh:
                fh.write(text)
        return base

    FLOORS = json.dumps({"ui_floors": {"lines": 50, "statements": 50,
                                       "functions": 50, "branches": 50},
                         "ui_area_floors": {"features/demo": {
                             "lines": 50, "statements": 50,
                             "functions": 50, "branches": 50}}})
    AREA_FILE = "/r/ui/src/features/demo/a.ts"

    def sum_with(total_pct, area_cov, area_tot):
        return json.dumps({
            "total": {m: {"pct": total_pct[m]} for m in METRICS},
            AREA_FILE: {m: {"covered": area_cov, "total": area_tot,
                            "pct": (area_cov / area_tot * 100) if area_tot else 0}
                        for m in METRICS}})

    SUM_OK = sum_with({m: 60.0 for m in METRICS}, 60, 100)
    SUM_LOW = sum_with({m: (40.0 if m == "branches" else 60.0) for m in METRICS}, 60, 100)
    SUM_ZERO_AREA = sum_with({m: 60.0 for m in METRICS}, 0, 100)
    SUM_TOTAL_ONLY = json.dumps({"total": {m: {"pct": 60.0} for m in METRICS}})

    shell = 0
    with _FixtureDir(parent_dir=fixture_root()) as tmp:
        # rung 1 -- the killing rung: no summary under the fixture root must
        # REFUSE, which a root-ignoring main cannot do (the real one exists).
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS})
        rc, said = run(root)
        if rc != 2 or "cannot read the coverage summary" not in said:
            print("  x rung 1: a fixture without a summary must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 2 -- a summary that exists but carries no total block refuses.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": "{}"})
        rc, said = run(root)
        if rc != 2 or "not a usable coverage summary" not in said:
            print("  x rung 2: a summary without a total block must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3 -- floors without a ui_floors map refuse, naming the manifest.
        root = build(tmp, {"scripts/coverage-floors.json": json.dumps({}),
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root)
        if rc != 2 or "cannot read the floors manifest" not in said:
            print("  x rung 3: floors without ui_floors must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 4 -- a fixture at its floors greens, graded from the FIXTURE.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root)
        if rc != 0 or "OK (every metric" not in said:
            print("  x rung 4: a fixture at its floors must exit 0 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5 -- one shortfall fires, naming ONLY the metric that fell.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_LOW})
        # r241 (review): the original operand was `"lines" not in said`, which
        # could never fail -- main() prints an ok/FAIL table for ALL FOUR
        # metrics before the findings, so "lines" is always present. The rung
        # now grades what its message claims: branches FELL and is marked FAIL,
        # while lines stayed at 60.0 and is marked ok. The falling metric must
        # be the only FAIL row, which is the isolation the case is named for.
        rc, said = run(root)
        fails = [ln for ln in said.splitlines()
                 if ln.strip().startswith(("FAIL  ", "ok    "))]
        graded_fails = [ln for ln in fails if ln.strip().startswith("FAIL")]
        if rc != 1 or "branches" not in said or len(graded_fails) != 1 \
                or len(fails) != 4:
            print("  x rung 5: a shortfall must exit 1 with branches the ONLY grading "
                  "metric below its floor (rc=%r fail-rows=%r rows=%d said=%r)"
                  % (rc, graded_fails, len(fails), said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 6 -- --self-test dispatch flows through argv; re-entry is guarded.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root, "--self-test")
        if rc != 0 or "self-test: OK" not in said or "ladder re-entry" not in said:
            print("  x rung 6: --self-test through argv must pass rc 0 and skip the "
                  "nested ladder (rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 7 -- an explicit --summary wins over the fixture root, as promised.
        elsewhere = build(tmp, {"rep.json": SUM_LOW}, label="rep")
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root, "--summary", str(elsewhere / "rep.json"))
        if rc != 1:
            print("  x rung 7: an explicit --summary must override the root's default "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 8 -- a zeroed area with the aggregate still at 60% must exit 1,
        # naming the area: the arm that the pre-area checker could not see.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_ZERO_AREA})
        rc, said = run(root)
        if rc != 1 or "features/demo" not in said:
            print("  x rung 8: a zeroed area under a green aggregate must exit 1 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 9 -- a declared area the report never mentions must refuse rc 2,
        # not grade as vacuously clean.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_TOTAL_ONLY})
        rc, said = run(root)
        if rc != 2 or "no report files match" not in said:
            print("  x rung 9: an area absent from the report must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 10 -- --suggest reports the raise the fixture has earned: floors at
        # 50 against a 60% measurement is 58.0, and the AREA (also 60%) proposes
        # too, so the mode is graded on both arms, not just the aggregate.
        root = build(tmp, {"scripts/coverage-floors.json": FLOORS,
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root, "--suggest")
        if rc != 0 or "ratchet candidates" not in said or "58.0" not in said \
                or said.count("  raise  ") != 8:
            print("  x rung 10: --suggest must list the 8 earned raises (4 aggregate +"
                  " 4 area) rc 0 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 11 -- a floor exactly at measured-2 earns nothing. This is the rung
        # that makes --suggest safe to run after every pair: a correct manifest is
        # silent, so any output is real work rather than rounding noise.
        PAIR = json.dumps({"ui_floors": {m: 58.0 for m in METRICS},
                           "ui_area_floors": {"features/demo": {
                               "lines": 58.0, "statements": 58.0,
                               "functions": 58.0, "branches": 58.0}}})
        root = build(tmp, {"scripts/coverage-floors.json": PAIR,
                           "coverage/ui/coverage-summary.json": SUM_OK})
        rc, said = run(root, "--suggest")
        if rc != 0 or "nothing to raise" not in said or "raise  " in said:
            print("  x rung 11: a manifest at measured-2 must earn no raise "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1

    print("UI-COVERAGE-FLOORS SHELL LADDER OK (%d cases through argv and root, "
          "no repository file touched)" % shell)
    return 0

def main(argv=None, root=None) -> int:
    """Grade the report against the floors. r184: argv and root parameterized,
    the r166..r183 contract -- root redirects BOTH default inputs (the summary
    and the floors) together; an explicit --summary/--floors still wins."""
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--summary", type=Path, default=None)
    ap.add_argument("--floors", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--also", type=Path, default=None,
                    help="second confirming summary; --suggest then takes the LOWER run")
    ap.add_argument("--suggest", action="store_true",
                    help="list the floor RAISES the summary has earned and exit 0;"
                         " grades nothing, never proposes a lowering")
    ns = ap.parse_args(argv)
    if ns.self_test:
        return self_test()
    base = ROOT if root is None else Path(root).resolve()
    summary_path = ns.summary if ns.summary is not None else base / "coverage" / "ui" / "coverage-summary.json"
    floors_path = ns.floors if ns.floors is not None else base / "scripts" / "coverage-floors.json"
    try:
        floors = load_floors(floors_path)
        area_floors = load_area_floors(floors_path)
    except (OSError, ValueError, json.JSONDecodeError) as e:
        print(f"FAIL  cannot read the floors manifest {floors_path}: {e}", file=sys.stderr)
        return 2
    try:
        summary = json.loads(summary_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        print(f"FAIL  cannot read the coverage summary {summary_path}: {e}", file=sys.stderr)
        print("  Generate one with: cd ui && npm run test:coverage", file=sys.stderr)
        return 2
    try:
        got_areas = area_measured(summary, area_floors)
        if ns.suggest and ns.also is not None:
            try:
                second = json.loads(Path(ns.also).read_text(encoding="utf-8"))
            except (OSError, json.JSONDecodeError) as e:
                print(f"FAIL  cannot read the second summary {ns.also}: {e}", file=sys.stderr)
                return 2
            pair_rows = suggestions_pair(summary, second, floors, area_floors)
            if not pair_rows:
                print("ui-coverage-floors --suggest: nothing to raise (the LOWER of the"
                      f" two runs is within 2.0 of every floor; {len(area_floors)} area(s) graded)")
                return 0
            print(f"  ratchet candidates from the PAIR ({len(pair_rows)}; lower run - 2.0,"
                  " floored to 0.1; RAISES only):")
            for kind, name, m, cur, proposed, ma, mb in pair_rows:
                print(f"  raise  {kind:9s} {name:28s} {m:11s} {cur:.1f} -> {proposed:.1f}"
                      f"   ({ma:.2f}% / {mb:.2f}%)")
            return 0
        if ns.suggest:
            raised = suggestions(summary, floors, area_floors)
            if not raised:
                print(f"ui-coverage-floors --suggest: nothing to raise "
                      f"({len(area_floors)} area(s) graded; every floor is within"
                      f" 2.0 of its measurement)")
                return 0
            print(f"  ratchet candidates ({len(raised)}; measured - 2.0, floored to 0.1;"
                  f" RAISES only):")
            for kind, name, m, cur, proposed in raised:
                print(f"  raise  {kind:9s} {name:28s} {m:11s} {cur:.1f} -> {proposed:.1f}")
            return 0
        code, findings = grade(summary, floors, area_floors)
    except ValueError as e:
        print(f"FAIL  {summary_path} is not a usable coverage summary: {e}", file=sys.stderr)
        return 2
    got = measured(summary)
    for m in METRICS:
        mark = "ok  " if got[m] >= floors[m] else "FAIL"
        print(f"  {mark}  {m:11s} {got[m]:6.2f}%  (floor {floors[m]:.1f}%)")
    print(f"\n  areas ({len(area_floors)} graded; measured/floor in %):")
    for name, entry in area_floors.items():
        ga = got_areas[name]
        af = entry["floors"]
        ok = all(ga[m] >= af[m] for m in METRICS)
        row = "  ".join(f"{m[0].upper()} {ga[m]:6.2f}/{af[m]:.1f}" for m in METRICS)
        print(f"  area {'ok  ' if ok else 'FAIL'}  {name:28s} {row}")
    if code:
        print(f"\nFAIL: {len(findings)} metric(s) below the UI coverage floors", file=sys.stderr)
        for f in findings:
            print(f"  - {f}", file=sys.stderr)
        return 1
    print(f"ui-coverage-floors: OK (every metric at or above its floor; "
          f"{len(area_floors)} area(s) graded)")
    return 0


if __name__ == "__main__":
    sys.exit(main())