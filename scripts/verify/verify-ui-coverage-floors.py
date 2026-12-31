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

A malformed report or manifest refuses (exit 2), never grades: json.loads
accepts the NaN/Infinity literals and `pct < floor` is False for NaN, so a
hand-edited NaN pct (or a NaN floor) graded clean; string/bool/>100 pcts,
covered above total, negative/bool/float/string counts, a pct inconsistent
with its own covered/total, and a duplicated file under an alias path each
fabricated or diluted a passing number, while null/list shapes died as bare
tracebacks. Every graded number is therefore type- and range-checked, pct is
cross-checked against covered/total (vitest truncates pct to two decimals, so
the tolerance is 0.01), and per-file paths must be unique after normalisation.
The one pct that cannot be cross-checked is a per-file 0/0 block: it carries
no denominator, contributes nothing to any summed area, and the producer
spells its pct three ways -- 100 (istanbul percent()), 0 (measured
2026-12-29: 64 blocks across 16 files in one full vitest run, App.tsx among
them, while 111 other 0/0 blocks in the same report carried 100), and the
string "Unknown" (the blank-summary spelling in @vitest/istanbul-lib-coverage).
All three are accepted for an exact 0/0 and nothing else is; an aggregate or
area metric with a zero denominator still refuses, because that floor would
otherwise pass unmeasured.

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
import posixpath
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


def _pct_value(value: object, label: str) -> float:
    """A percentage/floor: a real JSON number in [0, 100], never coerced.

    bool is an int subclass and float() would happily coerce "99"/True, so
    both are refused by type; NaN/Infinity (which json.loads accepts) and
    out-of-range values refuse by range -- `nan < floor` is False, which is
    exactly how a NaN pct or floor used to grade clean.
    """
    if isinstance(value, bool) or not isinstance(value, (int, float)) \
            or not math.isfinite(value) or not 0.0 <= value <= 100.0:
        raise ValueError(f"{label} must be a number in [0, 100] (got {value!r})")
    return float(value)


def _validate_metric_block(block: object, label: str,
                           require_denominator: bool = False) -> None:
    """One {covered, total, pct} block, checked against itself.

    Counts are exact ints (type, not isinstance: bool) with
    0 <= covered <= total; pct must agree with covered/total within the
    two-decimal truncation vitest applies. A per-file 0/0 block is
    legitimate and its pct is producer spelling, not a measurement --
    100, 0, or "Unknown" (see the module docstring for the 2026-12-29
    measurement); any other pct on a 0/0 block still refuses. An aggregate
    metric with a zero denominator is unmeasured under every spelling.
    """
    if not isinstance(block, dict):
        raise ValueError(f"{label} is not an object")
    for key in ("covered", "total", "pct"):
        if key not in block:
            raise ValueError(f"{label} has no {key}")
    covered, total = block["covered"], block["total"]
    if type(covered) is not int or type(total) is not int \
            or not 0 <= covered <= total:
        raise ValueError(
            f"{label} counts must be integers with 0 <= covered <= total "
            f"(got covered={covered!r}, total={total!r})")
    if "skipped" in block and (type(block["skipped"]) is not int
                               or block["skipped"] < 0):
        raise ValueError(f"{label} skipped must be a non-negative integer "
                         f"(got {block['skipped']!r})")
    if total == 0 and not require_denominator:
        # Exact 0/0 (covered <= total above pins covered to 0): the block
        # adds 0 to every covered/total sum, so its pct cannot fabricate
        # or dilute a pass -- it is whichever spelling the producer used.
        # Type-checked, not equality-checked alone: False == 0 would
        # otherwise slip a bool through. Any other value (50, "0", null,
        # NaN) is not a producer shape and still refuses.
        raw_pct = block["pct"]
        if raw_pct == "Unknown" or (type(raw_pct) in (int, float)
                                    and raw_pct in (0, 100)):
            return
        raise ValueError(
            f"{label}.pct is {raw_pct!r} for a 0/0 block "
            f"(producers emit 0, 100 or 'Unknown')")
    pct = _pct_value(block["pct"], f"{label}.pct")
    if total == 0:
        raise ValueError(f"{label} has a zero denominator; the metric is unmeasured")
    elif abs(pct - covered / total * 100.0) > 0.01 + 1e-9:
        raise ValueError(
            f"{label}.pct {pct} disagrees with covered/total "
            f"{covered}/{total} ({covered / total * 100.0:.2f}%)")


def _validate_summary(summary: object) -> dict:
    """The total block plus every per-file entry under ui/src/, validated.

    Entries outside ui/src/ are not this gate's business and stay ignored;
    an entry under ui/src/ that is malformed, or the same file listed twice
    under alias roots (or a ./ segment), refuses instead of being silently
    skipped or diluting an area.
    """
    if not isinstance(summary, dict):
        raise ValueError("coverage-summary.json is not an object")
    total = summary.get("total")
    if not isinstance(total, dict):
        raise ValueError("coverage-summary.json has no total block")
    for m in METRICS:
        _validate_metric_block(total.get(m), f"total.{m}", require_denominator=True)
    seen: set[str] = set()
    for key, block in summary.items():
        if key == "total":
            continue
        if not isinstance(key, str):
            raise ValueError(f"report entry key is not a path string: {key!r}")
        rel = _relative_src_path(key)
        if rel is None:
            continue
        norm = posixpath.normpath(rel)
        if norm in ("", ".", "..") or norm.startswith("../"):
            raise ValueError(f"report entry {key} escapes ui/src/")
        if norm in seen:
            raise ValueError(f"report lists ui/src/{norm} more than once")
        seen.add(norm)
        if not isinstance(block, dict):
            raise ValueError(f"report entry {key} is not an object")
        for m in METRICS:
            _validate_metric_block(block.get(m), f"report entry {key} {m}")
    return total


def _validate_floors(floors: dict, area_floors: dict | None) -> None:
    """Floor values handed to grade()/suggestions() obey the same range law
    as the manifest loaders enforce, so a NaN floor cannot grade clean."""
    for m in METRICS:
        if m in floors:
            _pct_value(floors[m], f"ui_floors.{m}")
    for name, spec in (area_floors or {}).items():
        for m in METRICS:
            _pct_value(spec["floors"][m], f"ui_area_floors[{name}].{m}")


def load_floors(path: Path) -> dict[str, float]:
    """The ui_floors map. A missing or malformed key is a refusal, not a zero floor."""
    data = json.loads(path.read_text(encoding="utf-8"))
    floors = data.get("ui_floors") if isinstance(data, dict) else None
    if not isinstance(floors, dict) or not floors:
        raise ValueError(f"{path} has no ui_floors map")
    if set(floors) != set(METRICS):
        raise ValueError(
            f"{path} ui_floors must floor exactly {list(METRICS)} "
            f"(got {sorted(floors)})")
    return {m: _pct_value(floors[m], f"{path} ui_floors.{m}") for m in METRICS}


def _area_prefixes(path: Path, name: str, spec: dict) -> list[str]:
    """The entry's prefixes (default: the area name), validated non-empty."""
    prefixes = spec.get("prefixes", [name])
    if (not isinstance(prefixes, list) or not prefixes
            or not all(isinstance(p, str) and p.strip("/")
                       and p == p.strip() and "\\" not in p
                       and all(seg not in ("", ".", "..")
                               for seg in p.strip("/").split("/"))
                       for p in prefixes)):
        raise ValueError(f"{path}: ui_area_floors[{name}] has an invalid prefixes list")
    return [p.strip("/") for p in prefixes]


def _area_floor_values(path: Path, name: str, spec: dict) -> dict[str, float]:
    """One numeric floor per metric; a missing or non-numeric one refuses."""
    return {m: _pct_value(spec.get(m), f"{path}: ui_area_floors[{name}].{m}")
            for m in METRICS}


def _parse_area_entry(path: Path, name: str, spec: object) -> dict:
    if not isinstance(spec, dict):
        raise ValueError(f"{path}: ui_area_floors[{name}] must be an object")
    if set(spec) - set(METRICS) - {"prefixes"}:
        raise ValueError(
            f"{path}: ui_area_floors[{name}] has unknown keys "
            f"{sorted(set(spec) - set(METRICS) - {'prefixes'})}")
    return {
        "prefixes": _area_prefixes(path, name, spec),
        "floors": _area_floor_values(path, name, spec),
    }


def _prefixes_overlap(p1: str, p2: str) -> bool:
    return p1 == p2 or p1.startswith(p2 + "/") or p2.startswith(p1 + "/")


def _check_prefix_overlaps(path: Path, out: dict[str, dict]) -> None:
    """Prefixes across entries may not overlap: a file belongs to one area."""
    flat = [(name, p) for name, spec in out.items() for p in spec["prefixes"]]
    for i, (n1, p1) in enumerate(flat):
        for n2, p2 in flat[i + 1:]:
            if _prefixes_overlap(p1, p2):
                raise ValueError(
                    f"{path}: ui_area_floors prefixes overlap: {p1} ({n1}) and {p2} ({n2})")


def load_area_floors(path: Path) -> dict[str, dict]:
    """The ui_area_floors map: area name -> {"prefixes": [str], "floors": {metric: float}}.

    Every entry must declare a numeric floor for all four metrics and at least
    one non-empty prefix. Prefixes across entries may not overlap (equal, or one
    nested under the other) because a file must belong to at most one area.
    """
    data = json.loads(path.read_text(encoding="utf-8"))
    areas = data.get("ui_area_floors") if isinstance(data, dict) else None
    if not isinstance(areas, dict) or not areas:
        raise ValueError(f"{path} has no ui_area_floors map")
    out = {name: _parse_area_entry(path, name, spec) for name, spec in areas.items()}
    _check_prefix_overlaps(path, out)
    return out


def measured(summary: dict) -> dict[str, float]:
    """total.pct per metric, after the whole summary validates."""
    total = _validate_summary(summary)
    return {m: float(total[m]["pct"]) for m in METRICS}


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


def _accumulate_area(
    summary: dict, prefixes: list[str]
) -> tuple[dict[str, list[int]], int]:
    """Summed [covered, total] per metric over matching files, and the count."""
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
    return per, matched


def _area_percentages(
    per: dict[str, list[int]], prefixes: list[str]
) -> dict[str, float]:
    """Covered/total percentage per metric; a zero denominator refuses."""
    out: dict[str, float] = {}
    for m in METRICS:
        cov, tot = per[m]
        if tot <= 0:
            raise ValueError(
                f"area prefixes {prefixes} have no {m} denominator (total=0); group small areas or drop the metric")
        out[m] = cov / tot * 100.0
    return out


def area_metrics(summary: dict, prefixes: list[str]) -> dict[str, float]:
    """Summed covered/total percentage per metric over the files matching `prefixes`."""
    _validate_summary(summary)
    per, matched = _accumulate_area(summary, prefixes)
    if matched == 0:
        raise ValueError(f"no report files match area prefixes {prefixes}")
    return _area_percentages(per, prefixes)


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
    _validate_floors(floors, area_floors)
    got = measured(summary)
    findings = []
    for m in METRICS:
        floor = floors.get(m)
        if floor is None:
            findings.append(f"metric {m} has no floor in coverage-floors.json ui_floors")
            continue
        if got[m] < floor:
            findings.append(f"{m} {got[m]:.2f}% is below its floor {floor:.1f}%")
    areas = area_floors or {}
    for name, got_area in area_measured(summary, areas).items():
        a_floors = areas[name]["floors"]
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
    _validate_floors(floors, area_floors)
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
    _validate_floors(floors, area_floors)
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
    """A minimal coverage-summary.json for the self-test, counts included:
    pct alone is exactly the hand-editable shape the gate now refuses."""
    return {"total": {m: {"total": 10000, "covered": round(pct[m] * 100),
                          "skipped": 0, "pct": pct[m]} for m in METRICS}}


def _self_test_aggregate(floors: dict[str, float], above: dict[str, float]) -> int:
    """Aggregate grading: pass above, fire on one shortfall, refuse absent."""
    failures = 0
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
    exact = dict(floors)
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
    return failures


def _with_area(summary: dict, rel: str, covered: int, total: int) -> dict:
    summary["/r/ui/src/" + rel] = {
        m: {"covered": covered, "total": total,
            "pct": (covered / total * 100) if total else 0}
        for m in METRICS}
    return summary


def _self_test_areas(floors: dict[str, float], above: dict[str, float]) -> int:
    """Per-area grading: zeroed area fires, grouped areas are weighted."""
    failures = 0
    area_floors = {"features/demo": {"prefixes": ["features/demo"],
                                     "floors": {m: 50.0 for m in METRICS}}}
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
    failures += _self_test_grouped_area(floors, above)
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
    return failures


def _self_test_suggest(floors: dict[str, float], above: dict[str, float]) -> int:
    """--suggest ratchet arithmetic: raises only, never a lowering."""
    failures = 0
    exact = dict(floors)
    # ── --suggest: the ratchet arithmetic ─────────────────────────────────
    # The historical pair (87.71/85.10/82.70/78.02 measured against floors at
    # exactly measured-2) earns NOTHING: this is the "pair was a no-op" case, and
    # an off-by-one in the comparison (>= instead of >) would invent four raises.
    if suggestions(_summary(above), floors) != []:
        print(f"FAIL self-test: a pair exactly two points above every floor proposed a raise:"
              f" {suggestions(_summary(above), floors)}", file=sys.stderr)
        failures += 1
    # A metric that genuinely rose proposes its own raise and only that one.
    risen = dict(above)
    risen["lines"] = 90.0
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
    return failures




def _self_test_malformed_reports(floors: dict[str, float],
                                 above: dict[str, float]) -> int:
    """Malformed report/floor shapes refuse, never grade ok or traceback."""
    failures = 0
    area_floors = {"features/demo": {"prefixes": ["features/demo"],
                                     "floors": {m: 50.0 for m in METRICS}}}
    # -- malformed shapes refuse, never grade ok or traceback ---------------
    # json.loads accepts NaN/Infinity and `nan < floor` is False, so a NaN
    # pct (or floor) graded clean; string/bool/>100 pcts, covered above
    # total, bool/float/string counts, a pct inconsistent with its counts,
    # and an alias-duplicated file each fabricated/diluted a pass, while
    # null/list shapes crashed. Every shape below must raise ValueError.
    def _valid():
        return _with_area(_summary(above), "features/demo/a.ts", 60, 100)
    _area_key = "/r/ui/src/features/demo/a.ts"
    _bad = []
    def _case(label, mut):
        summary = _valid()
        mut(summary)
        _bad.append((label, summary))
    for _label, _val in (("NaN", float("nan")), ("Infinity", float("inf")),
                         ("string", "99"), ("bool", True), ("over-100", 150),
                         ("negative", -5), ("null", None)):
        _case(f"total pct {_label}",
              lambda s, v=_val: s["total"]["lines"].update(pct=v))
    _case("total pct inconsistent with counts",
          lambda s: s["total"]["lines"].update(pct=100.0, covered=0))
    _case("total covered above total",
          lambda s: s["total"]["lines"].update(covered=100000))
    _case("total counts missing",
          lambda s: s["total"]["lines"].pop("covered"))
    _case("total zero denominator",
          lambda s: s["total"]["lines"].update(covered=0, total=0, pct=100.0))
    _case("area covered above total",
          lambda s: [s[_area_key][m].update(covered=1000) for m in METRICS])
    def _neg_pair(s):
        for m in METRICS:
            s[_area_key][m].update(covered=0, pct=0.0)
        s["/r/ui/src/features/demo/b.ts"] = {
            m: {"covered": -900, "total": -1000, "pct": 90.0} for m in METRICS}
    _case("area negative-pair dilution", _neg_pair)
    for _label, _cov, _tot in (("bool", True, True), ("float", 60.9, 100.0),
                               ("string", "60", "100"),
                               ("Infinity", float("inf"), 100),
                               ("null", None, 100)):
        _case(f"area {_label} counts",
              lambda s, c=_cov, t=_tot: [s[_area_key][m].update(covered=c, total=t)
                                         for m in METRICS])
    _case("area entry not an object",
          lambda s: s.update({"/r/ui/src/features/demo/bad.ts": 0}))
    _case("duplicate file under alias root",
          lambda s: s.update({"ui/src/features/demo/a.ts": s[_area_key]}))
    _case("duplicate file under ./ segment",
          lambda s: s.update({"/r/ui/src/features/demo/./a.ts": s[_area_key]}))
    _case("area pct inconsistent with counts",
          lambda s: [s[_area_key][m].update(pct=0.0) for m in METRICS])
    # The 0/0 acceptance is exact-shape only: a pct no producer emits, a
    # stringified number, and a bool (False == 0) all still refuse, as does
    # "Unknown" on a block that HAS a denominator to cross-check.
    for _label, _val in (("50", 50), ("string 0", "0"), ("bool", False),
                         ("null", None)):
        _case(f"area 0/0 pct {_label}",
              lambda s, v=_val: [s[_area_key][m].update(covered=0, total=0, pct=v)
                                 for m in METRICS])
    _case("area pct Unknown with a denominator",
          lambda s: [s[_area_key][m].update(pct="Unknown") for m in METRICS])
    # The aggregate never gets the per-file 0/0 spellings: unmeasured is
    # unmeasured at pct 0 and "Unknown" exactly as at pct 100 (above).
    for _label, _val in (("0", 0), ("Unknown", "Unknown")):
        _case(f"total zero denominator pct {_label}",
              lambda s, v=_val: s["total"]["lines"].update(covered=0, total=0, pct=v))
    for _label, _bad_summary in _bad:
        try:
            grade(_bad_summary, floors, area_floors)
            print(f"FAIL self-test: malformed report ({_label}) graded clean",
                  file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    try:
        grade([1], floors, area_floors)
        print("FAIL self-test: a non-object summary graded clean", file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    try:
        grade(_valid(), dict(floors, lines=float("nan")), area_floors)
        print("FAIL self-test: a NaN floor graded clean", file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    # legitimate shapes stay legitimate: a per-file 0/0 beside measured
    # files, and vitest's two-decimal pct truncation (196/198 -> 98.98).
    _empty = _valid()
    _empty["/r/ui/src/features/demo/empty.ts"] = {
        m: {"covered": 0, "total": 0, "pct": 100.0} for m in METRICS}
    code, findings = grade(_empty, floors, area_floors)
    if code != 0:
        print(f"FAIL self-test: a 0/0 file beside measured files was rejected: {findings}",
              file=sys.stderr)
        failures += 1
    # The measured full-run shape (2026-12-29): App.tsx and 15 other files
    # carry 0/0 at pct=0 while sibling 0/0 blocks carry pct=100. Beside
    # measured files it must grade on the measured sums alone -- the 0/0
    # file neither refuses the report nor moves the area number.
    for _spelling in (0, "Unknown"):
        _zero_pct = _valid()
        _zero_pct["/r/ui/src/features/demo/empty.ts"] = {
            m: {"covered": 0, "total": 0, "pct": _spelling} for m in METRICS}
        code, findings = grade(_zero_pct, floors, area_floors)
        if code != 0:
            print(f"FAIL self-test: a 0/0 file at pct={_spelling!r} beside measured "
                  f"files was rejected: {findings}", file=sys.stderr)
            failures += 1
    # But an area whose ONLY file is 0/0 (pct=0 spelling) has no measured
    # denominator: accepting the spelling must not pass its floor vacuously.
    _only_zero = _summary(above)
    _only_zero["/r/ui/src/features/demo/empty.ts"] = {
        m: {"covered": 0, "total": 0, "pct": 0} for m in METRICS}
    try:
        grade(_only_zero, floors, area_floors)
        print("FAIL self-test: an area of only 0/0 pct=0 files graded clean",
              file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    _trunc = _valid()
    _trunc["total"]["lines"] = {"covered": 196, "total": 198, "pct": 98.98}
    code, findings = grade(_trunc, floors, area_floors)
    if code != 0:
        print(f"FAIL self-test: truncated pct 98.98 for 196/198 was rejected: {findings}",
              file=sys.stderr)
        failures += 1
    return failures


def _grouped_summary(above: dict[str, float], b_total: int) -> dict:
    """Aggregate above its floors, grouped area a=100/100 plus b=0/b_total."""
    summary = _summary(above)
    summary["/r/ui/src/features/a/x.ts"] = {m: {"covered": 100, "total": 100, "pct": 100.0} for m in METRICS}
    summary["/r/ui/src/features/b/y.ts"] = {m: {"covered": 0, "total": b_total, "pct": 0.0} for m in METRICS}
    return summary


def _self_test_grouped_area(floors: dict[str, float], above: dict[str, float]) -> int:
    # a group entry sums covered/total across its prefixes: a 100/100 file and a
    # 0/200 file weigh 33.33%, NOT the unweighted mean of their percentages (50%)
    failures = 0
    grouped = {"features/small": {"prefixes": ["features/a", "features/b"],
                                  "floors": {m: 40.0 for m in METRICS}}}
    code, findings = grade(_grouped_summary(above, 100), floors, grouped)
    if code != 0:
        print(f"FAIL self-test: a weighted 50% grouped area cleared its 40 floor wrongly: {findings}", file=sys.stderr)
        failures += 1
    code, findings = grade(_grouped_summary(above, 200), floors, grouped)
    if code != 1 or not all("features/small" in f for f in findings):
        print(f"FAIL self-test: a weighted 33.33% grouped area graded clean: {findings}", file=sys.stderr)
        failures += 1
    return failures


def _self_test_load_floors(tmp: str) -> int:
    # load_floors() -- the only function that touches disk, and it had no case: every
    # grade() case above builds its floors inline, so the sabotage sweep found it SURVIVED
    # on 2026-11-06. A body of `return {}` would have passed every metric vacuously.
    failures = 0
    good = Path(tmp) / "floors.json"
    good.write_text(json.dumps({"ui_floors": {"lines": 85.7, "statements": 83.1,
                                              "functions": 80.7, "branches": 76}}),
                    encoding="utf-8")
    if load_floors(good) != {"lines": 85.7, "statements": 83.1,
                             "functions": 80.7, "branches": 76.0}:
        print(f"FAIL self-test: load_floors() misread a ui_floors manifest: {load_floors(good)}", file=sys.stderr)
        failures += 1
    # A manifest with no ui_floors map must refuse, not read as "no metric is gated".
    cases: list[tuple[str, dict]] = [
        ("absent", {}),
        ("empty", {"ui_floors": {}}),
        ("not a map", {"ui_floors": [1, 2]}),
    ]
    for label, body in cases:
        bad = Path(tmp) / f"{label.replace(' ', '-')}.json"
        bad.write_text(json.dumps(body), encoding="utf-8")
        try:
            load_floors(bad)
            print(f"FAIL self-test: a {label} ui_floors manifest graded clean", file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    return failures


def _self_test_load_area_good(tmp: str) -> int:
    """load_area_floors() reads a real entry and a group entry."""
    failures = 0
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
    return failures


def _self_test_load_area_refusals(tmp: str) -> int:
    """Every malformed area-floors shape must refuse, not grade clean."""
    failures = 0
    full_area = {"lines": 80, "statements": 80, "functions": 80, "branches": 80}
    cases: list[tuple[str, dict]] = [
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
    ]
    for label, area_body in cases:
        bad = Path(tmp) / f"area-{label.replace(' ', '-')}.json"
        bad.write_text(json.dumps(area_body), encoding="utf-8")
        try:
            load_area_floors(bad)
            print(f"FAIL self-test: an area-floors manifest ({label}) graded clean", file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    return failures


def _self_test_malformed_floors(tmp: str) -> int:
    """Malformed floor values refuse, never grade clean or crash."""
    failures = 0
    _full_area = {"lines": 80, "statements": 80, "functions": 80, "branches": 80}
    # Malformed floor VALUES refuse too: NaN/bool/string/negative floors
    # graded clean (a NaN floor compares False against everything), a
    # missing metric crashed main()'s table with KeyError, and a
    # non-object manifest crashed with AttributeError.
    _full = {"lines": 50, "statements": 50, "functions": 50, "branches": 50}
    for label, body in (
        ("ui NaN", {"ui_floors": dict(_full, lines=float("nan"))}),
        ("ui Infinity", {"ui_floors": dict(_full, lines=float("inf"))}),
        ("ui bool", {"ui_floors": dict(_full, lines=True)}),
        ("ui string", {"ui_floors": dict(_full, lines="50")}),
        ("ui over-100", {"ui_floors": dict(_full, lines=150)}),
        ("ui negative", {"ui_floors": dict(_full, lines=-50)}),
        ("ui null", {"ui_floors": dict(_full, lines=None)}),
        ("ui missing metric", {"ui_floors": {"lines": 50}}),
        ("ui extra metric", {"ui_floors": dict(_full, bogus=0)}),
    ):
        bad = Path(tmp) / f"floor-{label.replace(' ', '-')}.json"
        bad.write_text(json.dumps(body), encoding="utf-8")
        try:
            load_floors(bad)
            print(f"FAIL self-test: a malformed ui_floors manifest ({label}) graded clean",
                  file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    not_obj = Path(tmp) / "not-obj.json"
    not_obj.write_text("[1]", encoding="utf-8")
    for loader in (load_floors, load_area_floors):
        try:
            loader(not_obj)
            print(f"FAIL self-test: {loader.__name__} accepted a non-object manifest",
                  file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    for label, spec in (
        ("area NaN", dict(_full_area, lines=float("nan"))),
        ("area negative", dict(_full_area, lines=-50)),
        ("area over-100", dict(_full_area, lines=150)),
        ("area dotdot prefix", dict(_full_area, prefixes=["../demo"])),
    ):
        bad = Path(tmp) / f"floor-{label.replace(' ', '-')}.json"
        bad.write_text(json.dumps({"ui_area_floors": {"features/demo": spec}}),
                       encoding="utf-8")
        try:
            load_area_floors(bad)
            print(f"FAIL self-test: a malformed area manifest ({label}) graded clean",
                  file=sys.stderr)
            failures += 1
        except ValueError:
            pass
    bad = Path(tmp) / "floor-area-unknown-key.json"
    bad.write_text(json.dumps({"ui_area_floors": {"features/demo":
                               dict(_full_area, bogus=0)}}), encoding="utf-8")
    try:
        load_area_floors(bad)
        print("FAIL self-test: an area manifest with an unknown key graded clean",
              file=sys.stderr)
        failures += 1
    except ValueError:
        pass
    return failures


def _self_test_loaders() -> int:
    """load_floors()/load_area_floors() read real manifests, refuse malformed."""
    with _FixtureDir(parent_dir=fixture_root()) as tmp:
        failures = _self_test_load_floors(tmp)
        failures += _self_test_load_area_good(tmp)
        failures += _self_test_load_area_refusals(tmp)
        failures += _self_test_malformed_floors(tmp)
    return failures


def _ui_shell_case(files: dict, argv=None) -> tuple[int, str]:
    """main() through argv and root on a throwaway fixture tree."""
    with _FixtureDir(parent_dir=fixture_root()) as td:
        base = Path(td)
        for rel, content in files.items():
            dst = base / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            dst.write_text(content, encoding="utf-8")
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=[] if argv is None else argv, root=base)
        text = out.getvalue() + err.getvalue()
    return rc, text


def _sum_with_area(total_pct: dict, area_cov: int, area_tot: int) -> str:
    return json.dumps({
        "total": {m: {"total": 100, "covered": int(total_pct[m]),
                      "skipped": 0, "pct": total_pct[m]} for m in METRICS},
        "/r/ui/src/features/demo/a.ts": {
            m: {"covered": area_cov, "total": area_tot,
                "pct": (area_cov / area_tot * 100) if area_tot else 0}
            for m in METRICS}})


def _self_test_shell() -> int:
    """r184: main()'s shell -- argv and root graded against a tempdir fixture
    carrying BOTH inputs, the r166..r183 pattern. The missing-summary case
    is the redirect kill: a main that ignored root would grade the REAL
    summary (which exists) and return 0 where the fixture demands 2.
    """
    floors_doc = json.dumps({"ui_floors": {"lines": 50, "statements": 50,
                                           "functions": 50, "branches": 50},
                             "ui_area_floors": {"features/demo": {
                                 "lines": 50, "statements": 50,
                                 "functions": 50, "branches": 50}}})
    sum_ok = _sum_with_area({m: 60.0 for m in METRICS}, 60, 100)
    sum_low = _sum_with_area(
        {m: (40.0 if m == "branches" else 60.0) for m in METRICS}, 60, 100)
    cases: list[tuple[str, dict, int, str]] = [
        ("a fixture at its floors must exit 0",
         {"scripts/coverage-floors.json": floors_doc,
          "coverage/ui/coverage-summary.json": sum_ok},
         0, "OK (every metric"),
        ("a shortfall must exit 1 naming the metric",
         {"scripts/coverage-floors.json": floors_doc,
          "coverage/ui/coverage-summary.json": sum_low},
         1, "branches"),
        ("a missing summary must refuse with exit 2",
         {"scripts/coverage-floors.json": floors_doc},
         2, "cannot read the coverage summary"),
        ("floors without a ui_floors map must refuse rc 2",
         {"coverage/ui/coverage-summary.json": sum_ok,
          "scripts/coverage-floors.json": json.dumps({})},
         2, "cannot read the floors manifest"),
        ("a zeroed area with aggregate 60% must exit 1 naming the area",
         {"scripts/coverage-floors.json": floors_doc,
          "coverage/ui/coverage-summary.json":
              _sum_with_area({m: 60.0 for m in METRICS}, 0, 100)},
         1, "features/demo"),
        ("an area absent from the report must refuse rc 2",
         {"scripts/coverage-floors.json": floors_doc,
          "coverage/ui/coverage-summary.json":
              json.dumps({"total": {m: {"total": 100, "covered": 60,
                                        "skipped": 0, "pct": 60.0}
                                    for m in METRICS}})},
         2, "no report files match"),
    ]
    shell = 0
    for label, files, want_rc, needle in cases:
        shell += 1
        rc, text = _ui_shell_case(files)
        if rc != want_rc or needle not in text:
            print(f"  x {label} (rc={rc} text={text[-120:]!r})", file=sys.stderr)
            return 1
    print(f"  shell: {shell} case(s) behave through main()")
    return shell_ladder()


def self_test() -> int:
    """Prove the check fires on a shortfall and stays quiet when the floors are met."""
    floors = {"lines": 85.7, "statements": 83.1, "functions": 80.7, "branches": 76.0}
    above = {"lines": 87.71, "statements": 85.10, "functions": 82.70, "branches": 78.02}
    failures = _self_test_aggregate(floors, above)
    failures += _self_test_areas(floors, above)
    failures += _self_test_suggest(floors, above)
    failures += _self_test_malformed_reports(floors, above)
    failures += _self_test_loaders()
    if failures:
        print(f"self-test: {failures} FAILURE(S)", file=sys.stderr)
        return 1
    print("self-test: OK (70 cases -- real measurement passes, one shortfall fires, an exact"
          " floor passes, an absent metric refuses, a zeroed area fails while the aggregate"
          " holds, a grouped area is weighted by lines, --suggest proposes only raises (a"
          " pair at measured-2 earns nothing, a below-floor metric earns nothing), and"
          " load_floors()/load_area_floors() read real manifests while refusing malformed"
          " ones, and malformed report/floor shapes -- NaN/Infinity/string/bool/>100"
          " pcts and floors, covered above total, bool/float/string counts, inconsistent"
          " pct, alias-duplicated files -- refuse instead of grading ok or crashing)")
    return _self_test_shell()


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


def _ladder_run(root_dir, *argv):
    """main() under a fixture root, capturing both streams and SystemExit."""
    buf = io.StringIO()
    try:
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            rc = main(argv=list(argv), root=str(root_dir))
    except SystemExit as se:
        return se.code, buf.getvalue()
    return rc, buf.getvalue()


def _ladder_build(tmp, files, label="fx"):
    """A fixture root holding the given {relative path: text} files."""
    base = Path(tempfile.mkdtemp(dir=tmp, prefix=label + "_"))
    for rel, text in files.items():
        dst = base / rel
        dst.parent.mkdir(parents=True, exist_ok=True)
        # io.open, not Path.write_text: its `newline` kwarg is 3.10+, and the
        # unversioned python3 here is 3.9.6 (same floor as _FixtureDir above).
        with io.open(dst, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
    return base


def _ladder_case(tmp, label, files, want_rc, needle, argv=()) -> bool:
    """One ladder rung: build the fixture, run main(), grade rc + needle."""
    rc, said = _ladder_run(_ladder_build(tmp, files), *argv)
    needles = (needle,) if isinstance(needle, str) else needle
    if rc != want_rc or not all(n in said for n in needles):
        print(f"  x {label} (rc={rc!r} said={said[-240:]!r})", file=sys.stderr)
        return False
    return True


def _ladder_rung5(tmp, floors_doc, sum_low) -> bool:
    # r241 (review): the original operand was `"lines" not in said`, which
    # could never fail -- main() prints an ok/FAIL table for ALL FOUR
    # metrics before the findings, so "lines" is always present. The rung
    # now grades what its message claims: branches FELL and is marked FAIL,
    # while lines stayed at 60.0 and is marked ok. The falling metric must
    # be the only FAIL row, which is the isolation the case is named for.
    root = _ladder_build(tmp, {"scripts/coverage-floors.json": floors_doc,
                               "coverage/ui/coverage-summary.json": sum_low})
    rc, said = _ladder_run(root)
    fails = [ln for ln in said.splitlines()
             if ln.strip().startswith(("FAIL  ", "ok    "))]
    graded_fails = [ln for ln in fails if ln.strip().startswith("FAIL")]
    if rc != 1 or "branches" not in said or len(graded_fails) != 1 \
            or len(fails) != 4:
        print("  x rung 5: a shortfall must exit 1 with branches the ONLY grading "
              f"metric below its floor (rc={rc!r} fail-rows={graded_fails!r} "
              f"rows={len(fails)} said={said[-240:]!r})", file=sys.stderr)
        return False
    return True


def _ladder_rung7(tmp, floors_doc, sum_ok, sum_low) -> bool:
    """An explicit --summary wins over the fixture root, as promised."""
    elsewhere = _ladder_build(tmp, {"rep.json": sum_low}, label="rep")
    return _ladder_case(
        tmp, "rung 7: an explicit --summary must override the root's default",
        {"scripts/coverage-floors.json": floors_doc,
         "coverage/ui/coverage-summary.json": sum_ok},
        1, "", argv=("--summary", str(elsewhere / "rep.json")))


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
    floors_doc = json.dumps({"ui_floors": {"lines": 50, "statements": 50,
                                           "functions": 50, "branches": 50},
                             "ui_area_floors": {"features/demo": {
                                 "lines": 50, "statements": 50,
                                 "functions": 50, "branches": 50}}})
    sum_ok = _sum_with_area({m: 60.0 for m in METRICS}, 60, 100)
    sum_low = _sum_with_area(
        {m: (40.0 if m == "branches" else 60.0) for m in METRICS}, 60, 100)
    sum_zero_area = _sum_with_area({m: 60.0 for m in METRICS}, 0, 100)
    sum_total_only = json.dumps({"total": {m: {"total": 100, "covered": 60,
                                               "skipped": 0, "pct": 60.0}
                                           for m in METRICS}})
    summary = "coverage/ui/coverage-summary.json"
    floors_file = "scripts/coverage-floors.json"
    # Rungs 1-4, then the special rungs 5-7, then 8-11: order is preserved.
    # Rung 1 is the killing rung (no summary under the fixture root must
    # REFUSE, which a root-ignoring main cannot do); rung 8 is the arm the
    # pre-area checker could not see (zeroed area, aggregate still 60%);
    # rung 9 refuses a declared area the report never mentions.
    head_cases = [
        ("rung 1: a fixture without a summary must refuse rc 2",
         {floors_file: floors_doc}, 2, "cannot read the coverage summary", ()),
        ("rung 2: a summary without a total block must refuse rc 2",
         {floors_file: floors_doc, summary: "{}"},
         2, "not a usable coverage summary", ()),
        ("rung 3: floors without ui_floors must refuse rc 2",
         {floors_file: json.dumps({}), summary: sum_ok},
         2, "cannot read the floors manifest", ()),
        ("rung 4: a fixture at its floors must exit 0",
         {floors_file: floors_doc, summary: sum_ok},
         0, "OK (every metric", ()),
    ]
    tail_cases = [
        ("rung 8: a zeroed area under a green aggregate must exit 1",
         {floors_file: floors_doc, summary: sum_zero_area},
         1, "features/demo", ()),
        ("rung 9: an area absent from the report must refuse rc 2",
         {floors_file: floors_doc, summary: sum_total_only},
         2, "no report files match", ()),
    ]
    shell = 0
    with _FixtureDir(parent_dir=fixture_root()) as tmp:
        for label, files, want_rc, needle, argv in head_cases:
            if not _ladder_case(tmp, label, files, want_rc, needle, argv):
                return 1
            shell += 1
        if not _ladder_rung5(tmp, floors_doc, sum_low):
            return 1
        shell += 1
        # rung 6 -- --self-test dispatch flows through argv; re-entry is guarded.
        if not _ladder_case(tmp, "rung 6: --self-test through argv must pass rc 0 "
                            "and skip the nested ladder",
                            {floors_file: floors_doc, summary: sum_ok},
                            0, ("self-test: OK", "ladder re-entry"),
                            ("--self-test",)):
            return 1
        shell += 1
        if not _ladder_rung7(tmp, floors_doc, sum_ok, sum_low):
            return 1
        shell += 1
        for label, files, want_rc, needle, argv in tail_cases:
            if not _ladder_case(tmp, label, files, want_rc, needle, argv):
                return 1
            shell += 1
        # rung 10 -- --suggest reports the raise the fixture has earned: floors at
        # 50 against a 60% measurement is 58.0, and the AREA (also 60%) proposes
        # too, so the mode is graded on both arms, not just the aggregate. Kept
        # explicit (not a tail_cases row) because it grades the COUNT of raises.
        root = _ladder_build(tmp, {floors_file: floors_doc, summary: sum_ok})
        rc, said = _ladder_run(root, "--suggest")
        if rc != 0 or "ratchet candidates" not in said or "58.0" not in said \
                or said.count("  raise  ") != 8:
            print("  x rung 10: --suggest must list the 8 earned raises (4 aggregate +"
                  " 4 area) rc 0 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 11 -- a floor exactly at measured-2 earns nothing. This is the rung
        # that makes --suggest safe to run after every pair: a correct manifest is
        # silent, so any output is real work rather than rounding noise. Explicit
        # because it also grades the ABSENCE of any "raise" row.
        pair_doc = json.dumps({"ui_floors": {m: 58.0 for m in METRICS},
                               "ui_area_floors": {"features/demo": {
                                   "lines": 58.0, "statements": 58.0,
                                   "functions": 58.0, "branches": 58.0}}})
        root = _ladder_build(tmp, {floors_file: pair_doc, summary: sum_ok})
        rc, said = _ladder_run(root, "--suggest")
        if rc != 0 or "nothing to raise" not in said or "raise  " in said:
            print("  x rung 11: a manifest at measured-2 must earn no raise "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
    print(f"UI-COVERAGE-FLOORS SHELL LADDER OK ({shell} cases through argv and "
          "root, no repository file touched)")
    return 0


def _load_grade_inputs(summary_path, floors_path):
    """Floors, area floors and summary, or None after printing the refusal.

    Floors load first, as before: a manifest refusal is reported even when
    the summary is also unreadable.
    """
    try:
        floors = load_floors(floors_path)
        area_floors = load_area_floors(floors_path)
    except (OSError, ValueError) as e:  # JSONDecodeError is a ValueError
        print(f"FAIL  cannot read the floors manifest {floors_path}: {e}", file=sys.stderr)
        return None
    try:
        summary = json.loads(summary_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        print(f"FAIL  cannot read the coverage summary {summary_path}: {e}", file=sys.stderr)
        print("  Generate one with: cd ui && npm run test:coverage", file=sys.stderr)
        return None
    return floors, area_floors, summary


def _print_coverage_report(got, floors, got_areas, area_floors) -> None:
    """The ok/FAIL table for every metric, then one row per graded area."""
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
    inputs = _load_grade_inputs(summary_path, floors_path)
    if inputs is None:
        return 2
    floors, area_floors, summary = inputs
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
    _print_coverage_report(measured(summary), floors, got_areas, area_floors)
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
