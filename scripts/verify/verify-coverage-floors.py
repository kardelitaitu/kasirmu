"""Fail when a crate's measured line coverage drops below its recorded floor.

Why this exists.  `scripts/dev/coverage.sh` produces a report and enforces nothing:
it prints a percentage and exits 0 whatever the number is.  So the repo has had
coverage *instrumentation* for a long time and no coverage *gate*, and the
distinction matters -- a report nobody reads cannot fire.  `todo-codebase-
reliability.md` P1-2 records the same gap, and its own text supplies the rule
this script obeys: "an unrecorded threshold is not a threshold".

What the floor IS, and is not.  A ratchet, not a target.  Each floor sits two
percentage points below the value measured on 2026-09-27, so the gate freezes
the level reached and fires on a regression, without demanding work nobody
agreed to fund.  A gate set to an aspirational number goes red on day one, and
a gate that is red on day one is a gate people learn to ignore.

Why PER-CRATE rather than one workspace figure.  P1-2 says it outright: "a
global average hides the crates that matter".  Measured at the same time:
foundation 99.4%, kasirmu-core 83.8%, modules-inventory 78.4%,
platform-sync 68.7% (workspace 73.9%).  A single 70% floor would pass with
platform-sync -- the crate this checklist calls the highest-risk surface --
falling a full point, because foundation's 99.4% would carry it.

What this does NOT do.  It does not run coverage; `cargo llvm-cov` does, and it
aborts on ANY failing test, so coverage is coupled to suite greenness by
construction (measured 2026-09-27: an unrelated in-flight test failure in
kasirmu-bridge aborted a workspace run).  This script only grades a JSON report
produced by a prior run, which keeps the gate cheap, offline and testable.

What it DOES enforce beyond the floors.  Every package declared by the Cargo
workspace must carry either a floor in `floors` or an explicit reasoned entry in
`_exemptions`; a package with neither fails the gate instead of silently escaping
it.  The workspace member list is derived from the root Cargo.toml globs and each
member's [package].name, never hand-listed, so adding a crate cannot slip past
the gate.

The report itself is validated before it is graded, because it is an input,
not a trusted measurement: exactly one `data` object with a non-empty
`files` list, every entry carrying a filename and integer `summary.lines`
counts with `0 <= covered <= count`, and no file listed twice. Anything
else -- NaN or infinite counts, covered above count, a duplicated covered
file, a second `data` object -- refuses with exit 1 rather than grading
"ok" or crashing; a `0/0` file stays legitimate and a crate of only `0/0`
files reads as unmeasured. The shell-shim manifest is held to the same
standard: a missing/empty `domains` list or a non-plain module name fails
the gate instead of silently excluding nothing.

How the report it grades must be produced.  The full protocol lives in
scripts/coverage-floors.json under _measurement_protocol, beside the floors it
protects; the short form: sequential runs only (a concurrent llvm-cov run in
the shared llvm-cov-target can contaminate the object set silently), clean
profraw first, --all-features, default dev profile pinned (never --release --
measured 2026-12-25, release read the same covered lines at 80.09% against
64.16% in dev, because the denominator is spanned lines inside coverage
regions and shrinks under inlining), and never `cargo llvm-cov report`
regeneration as evidence.  When a number matters, run twice and require
identical denominators; a mismatch is contamination, not a coverage change.

Run:
    python scripts/verify/verify-coverage-floors.py                    # uses coverage-probe.json
    python scripts/verify/verify-coverage-floors.py --json path.json   # grade a specific report
    python scripts/verify/verify-coverage-floors.py --self-test        # prove both directions
Exit 0 = every workspace package has a floor or an exemption, and every named crate
is at or above its floor; 1 = a crate below, missing, a package unaccounted for, or
the report unreadable or malformed.
"""
from __future__ import annotations

import argparse
from types import SimpleNamespace
import io
import json
import math
import os
import re
import shutil
import sys
import tempfile
from contextlib import redirect_stderr, redirect_stdout
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

#: Where fixture trees are written when the host sets a temp variable (a confined
#: host denies its default temp); unset leaves tempfile's own default in force.
#: NEVER point these at a directory inside the checkout. The root handed to main()
#: decides where the default report and floors are read from, so a temp root under
#: the repo would put fixtures in a subdirectory of this repository -- a tree whose
#: absence of a real non-repo refusal reads as a pass -- and every rung that grades
#: resolution would silently grade nothing.
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root this file's fixtures go under (None = system default), created."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root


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


FLOORS_PATH = ROOT / "scripts" / "coverage-floors.json"
DEFAULT_REPORT = ROOT / "coverage-probe.json"

# The report is keyed on repository-relative path prefixes. Kept beside the
# floors so a crate that moves is one edit, not two.
CRATE_PREFIXES = {
    "foundation": "foundation/",
    "kasirmu-core": "crates/kasirmu-core/",
    "modules-inventory": "modules/inventory/",
    "platform-sync": "platform/sync/",
    # Critical-tier floors added 2026-12-25 (see _measured_2026_12_25 in
    # scripts/coverage-floors.json for method and the CI-grader caveat).
    "kasirmu-payment": "crates/kasirmu-payment/",
    "qris-core": "crates/qris-core/",
    "kasirmu-crypto": "crates/kasirmu-crypto/",
    "modules-sales": "modules/sales/",
    "modules-tax": "modules/tax/",
    "modules-currency": "modules/currency/",
    # Checkpoint re-baseline floors added 2026-12-25 (see
    # _rebaseline_2026_12_25_checkpoint in scripts/coverage-floors.json).
    "kasirmu-notification": "crates/kasirmu-notification/",
    "kasirmu-plugin": "crates/kasirmu-plugin/",
    # Bridge floor added 2026-12-25 (see _measured_bridge_2026_12_25 in
    # scripts/coverage-floors.json); excluded from the workspace command
    # since 2026-09-27 until its suite was green and measured twice.
    "kasirmu-bridge": "crates/kasirmu-bridge/",
    # Lua floor added 2026-12-26 (see _ratchet_2026_12_26 in
    # scripts/coverage-floors.json); previously unfloored.
    "kasirmu-lua": "crates/kasirmu-lua/",
    # Api/security floors added 2026-12-26 (see _ratchet_stale_2026_12_26 in
    # scripts/coverage-floors.json); previously unfloored as unmeasurable.
    "kasirmu-api": "crates/kasirmu-api/",
    "kasirmu-security": "crates/kasirmu-security/",
    # Export/cli floors added 2026-12-26 (see _ratchet_export_cli_2026_12_26
    # in scripts/coverage-floors.json); previously unfloored.
    "kasirmu-export": "crates/kasirmu-export/",
    "kasirmu-cli": "crates/kasirmu-cli/",
    # Local-api/kernel floors added 2026-12-26 (see
    # _ratchet_local_api_kernel_2026_12_26 in scripts/coverage-floors.json);
    # previously held unfloored pending headroom.
    "kasirmu-local-api": "crates/kasirmu-local-api/",
    "platform-kernel": "platform/kernel/",
    "platform-core": "platform/core/",
    "platform-startup": "platform/startup/",
    "platform-instance-guard": "platform/instance-guard/",
    "kasirmu-lan": "crates/kasirmu-lan/",
    "kasirmu-hal": "crates/kasirmu-hal/",
    "kasirmu-reporting": "crates/kasirmu-reporting/",
    "kasirmu-cloud": "apps/cloud-server/",
    # Modules floors added 2026-12-26 (see _ratchet_modules_2026_12_26 in
    # scripts/coverage-floors.json); previously unfloored.
    "modules-crm": "modules/crm/",
    "modules-loyalty": "modules/loyalty/",
    "modules-reporting": "modules/reporting/",
    "modules-staff": "modules/staff/",
    "modules-terminal": "modules/terminal/",
    "modules-settings": "modules/settings/",
    # Created 2026-12-28 (4f171c115) by extracting the topology DB layer out of
    # kasirmu-bridge; floored at the modules/support tier on creation, ratcheted
    # to measured-2 at the next canonical pair.
    "modules-topology": "modules/topology/",
    # Kitchen floor added 2026-12-30 at promotion from kasirmu-bridge
    # (see _measured_kitchen_2026_12_30 in scripts/coverage-floors.json:
    # 312/373 = 83.65% per-crate, floor 81.6; the canonical workspace
    # report grades it 373/373 through the bridge KDS suites). The floor
    # landed without this prefix, so the aggregator refused it as
    # never measured; the mapping is the missing half of that slice.
    "modules-kitchen": "modules/kitchen/",
    # Purchasing/giftcards floors added 2026-12-31 at promotion from
    # kasirmu-bridge (see _measured_purchasing_giftcards_2026_12_31 in
    # scripts/coverage-floors.json: purchasing 219/222 = 98.65% per-crate,
    # floor 96.6; giftcards 91/91 = 100%, floor 98.0; the canonical
    # workspace report grades both through the bridge door suites too).
    "modules-purchasing": "modules/purchasing/",
    "modules-giftcards": "modules/giftcards/",
    # License floor added 2026-12-26 (see _ratchet_license_2026_12_26 in
    # scripts/coverage-floors.json); previously unfloored.
    "kasirmu-license": "crates/kasirmu-license/",
    # Media floor added 2026-12-26 (see _ratchet_crypto_media_2026_12_26
    # in scripts/coverage-floors.json); previously unfloored.
    "kasirmu-media": "crates/kasirmu-media/",
    # Logging floor added 2026-12-26 (see _ratchet_logging_2026_12_26
    # in scripts/coverage-floors.json); previously unfloored.
    "kasirmu-logging": "crates/kasirmu-logging/",
    # Tauri shell floors added 2026-12-26 (see _ratchet_shells_2026_12_26 in
    # scripts/coverage-floors.json); previously excluded from the coverage
    # run. Generated command shims and *.generated.rs are excluded from the
    # denominator here -- they are drift-graded by verify-shell-shims.py.
    "kasirmu-app": "apps/desktop-tauri/",
    "kasirmu-mobile": "apps/mobile-tauri/",
}


def load_floors(path: Path) -> dict[str, float]:
    """Read the recorded floors, refusing a manifest with none.

    Every floor must be a JSON number in [0, 100]; anything else refuses
    (ValueError, which main() turns into the documented exit 1) rather
    than coercing. float() coercion read true as a 1.0% floor and "0" as
    0.0, a negative floor passed any measurement, and json.loads accepts
    the NaN literal -- `pct < nan` is False, so a NaN floor graded 0%
    coverage "ok". null/list/dict values and a non-object document died
    as bare TypeError/AttributeError tracebacks. 0 and 100 stay
    legitimate floors (a ratchet may start at nothing / demand all).
    """
    doc = json.loads(path.read_text(encoding="utf-8"))
    floors = doc.get("floors") if isinstance(doc, dict) else None
    if not isinstance(floors, dict) or not floors:
        raise ValueError(f"{path} declares no floors")
    out: dict[str, float] = {}
    for name, value in floors.items():
        # type(...) in (int, float), not isinstance: bool is an int
        # subclass, so isinstance(True, int) would keep the true->1.0 hole.
        if (type(value) not in (int, float)
                or not math.isfinite(value)
                or not 0.0 <= value <= 100.0):
            raise ValueError(
                f"{path} floor for {name!r} must be a number in "
                f"[0, 100] (got {value!r})")
        out[name] = float(value)
    return out


def load_exemptions(path: Path) -> dict[str, str]:
    """Read the explicit no-floor exemptions; each needs a package and a reason."""
    doc = json.loads(path.read_text(encoding="utf-8"))
    ex = doc.get("_exemptions") if isinstance(doc, dict) else None
    if not isinstance(ex, dict):
        raise ValueError(f"{path} declares no _exemptions table")
    out: dict[str, str] = {}
    for name, reason in ex.items():
        if not isinstance(name, str) or not name.strip():
            raise ValueError(f"{path} has an exemption without a package name")
        if not isinstance(reason, str) or not reason.strip():
            raise ValueError(f"{path} exemption {name!r} has no reason")
        out[name] = reason
    return out


def _toml_section(text: str, name: str) -> str | None:
    """The body of a TOML table header `[name]`, or None when absent."""
    m = re.search(r"(?ms)^\[" + re.escape(name) + r"\]\s*$(.*?)(?=^\[|\Z)", text)
    return m.group(1) if m else None


def _workspace_members(root: Path, manifest: Path) -> tuple[list[str], set[Path]]:
    text = manifest.read_text(encoding="utf-8")
    ws = _toml_section(text, "workspace")
    if ws is None:
        raise ValueError(f"{manifest} declares no [workspace] table")
    members_match = re.search(r"(?ms)^members\s*=\s*\[(.*?)\]", ws)
    if members_match is None:
        raise ValueError(f"{manifest} declares no [workspace].members")
    members = re.findall(r'"([^"]+)"', members_match.group(1))
    if not members:
        raise ValueError(f"{manifest} declares an empty [workspace].members list")
    excludes: set[Path] = set()
    exclude_match = re.search(r"(?ms)^exclude\s*=\s*\[(.*?)\]", ws)
    if exclude_match is not None:
        for pattern in re.findall(r'"([^"]+)"', exclude_match.group(1)):
            for excluded in root.glob(pattern):
                excludes.add(excluded.resolve())
    return members, excludes


def _member_package_name(path: Path) -> str:
    cargo = path / "Cargo.toml"
    if not cargo.is_file():
        raise ValueError(f"workspace member {path} has no Cargo.toml")
    pkg = _toml_section(cargo.read_text(encoding="utf-8"), "package")
    name_m = re.search(r'(?m)^name\s*=\s*"([^"]+)"', pkg or "")
    if name_m is None:
        raise ValueError(f"workspace member {cargo} declares no [package].name")
    return name_m.group(1)


def workspace_packages(root: Path) -> dict[str, str]:
    """Map every Cargo workspace package name to its repo-relative directory.

    Derived from the root Cargo.toml `[workspace].members` globs and each
    member's `[package].name` -- never hand-listed, so a newly added crate is
    graded the moment its directory exists. `exclude` globs are honoured.
    """
    manifest = root / "Cargo.toml"
    members, excludes = _workspace_members(root, manifest)
    packages: dict[str, str] = {}
    for pattern in members:
        matches = sorted(root.glob(pattern))
        if not matches:
            raise ValueError(f"{manifest} member pattern {pattern!r} matches nothing")
        for path in matches:
            if not path.is_dir() or path.resolve() in excludes:
                continue
            rel = path.resolve().relative_to(root.resolve()).as_posix()
            packages[_member_package_name(path)] = rel
    if not packages:
        raise ValueError(f"{manifest} declares no workspace packages")
    return packages


def workspace_coverage_failures(root: Path, floors: dict[str, float],
                                exemptions: dict[str, str]) -> list[str]:
    """Failures for workspace packages lacking a floor or an exemption."""
    packages = workspace_packages(root)
    messages: list[str] = []
    for name in sorted(packages):
        if name in floors and name in exemptions:
            messages.append(
                f"FAIL  {name}: both floored and listed in _exemptions -- keep one")
        elif name not in floors and name not in exemptions:
            messages.append(
                f"FAIL  {name}: workspace package has no floor and no _exemptions entry "
                f"(add a floor to floors, or an explicit reason to _exemptions)")
    for name in sorted(exemptions):
        if name not in packages:
            messages.append(
                f"FAIL  {name}: _exemptions names a package that is not in the workspace")
    for name in sorted(floors):
        if name not in packages:
            messages.append(
                f"FAIL  {name}: floors names a package that is not in the workspace")
    return messages


def shell_shim_excludes(root: Path, prefix: str) -> tuple[str, ...]:
    """Generated command files under a Tauri shell prefix, derived, never listed.

    The two shells carry one file per manifest domain in
    scripts/shell-shims/manifest.json, rendered verbatim by gen-shell-shims.py
    and byte-diffed by verify-shell-shims.py. They are graded for drift, not for
    coverage, so they stay out of the shell floor's denominator. A non-shell
    prefix returns () without touching disk. A shell prefix whose manifest is
    missing or unreadable raises -- the exclusion must not silently slip.
    """
    p = prefix.rstrip("/")
    parts = p.split("/")
    if len(parts) != 2 or parts[0] != "apps" or not parts[1].endswith("-tauri"):
        return ()
    manifest_path = root / "scripts" / "shell-shims" / "manifest.json"
    doc = json.loads(manifest_path.read_text(encoding="utf-8"))
    domains = doc.get("domains") if isinstance(doc, dict) else None
    if not isinstance(domains, list) or not domains:
        raise ValueError(f"{manifest_path} declares no domains list")
    excludes = []
    for domain in domains:
        module = domain.get("module") if isinstance(domain, dict) else None
        if not isinstance(module, str) or not re.fullmatch(r"[A-Za-z0-9_]+", module):
            raise ValueError(
                f"{manifest_path} domain {domain!r} has no plain module name")
        excludes.append(f"{p}/src/commands/{module}.rs")
    return tuple(excludes)


def _is_generated_excluded(path: str, exclude: tuple[str, ...]) -> bool:
    """True when a report file is generated shim output, not graded code."""
    if path.endswith(".generated.rs"):
        return True
    return any(path == e or path.endswith("/" + e) for e in exclude)


def _report_files(report: dict) -> list[tuple[str, int, int]]:
    """Validated (filename, covered, count) rows from an llvm-cov report.

    The report is an input, not a trusted measurement: json.loads accepts
    the NaN/Infinity literals, and `pct < floor` is False for NaN, so a
    hand-edited "covered": NaN graded a crate "ok" at nan%. Covered above
    count, a covered-with-zero-count file, and a negative covered/count
    pair each fabricated a passing percentage the same way, bool read as
    1/1, and a duplicated covered file diluted an uncovered one. Every
    other malformed shape (non-object report/data/files, missing
    summary/lines, string counts, non-string filename) died as a bare
    traceback. All of it refuses here as ValueError, which main() turns
    into the documented exit 1. type(...) is int, not isinstance: bool
    is an int subclass. A 0/0 file stays legitimate (llvm-cov emits
    them); it contributes nothing and a crate of only 0/0 files still
    reads as unmeasured in crate_line_pct.
    """
    data = report.get("data") if isinstance(report, dict) else None
    if not isinstance(data, list) or len(data) != 1 or not isinstance(data[0], dict):
        raise ValueError("coverage report must carry exactly one data object")
    files = data[0].get("files")
    if not isinstance(files, list) or not files:
        raise ValueError("coverage report contains no measured files")
    out: list[tuple[str, int, int]] = []
    seen: set[str] = set()
    for entry in files:
        if not isinstance(entry, dict):
            raise ValueError(f"coverage report file entry is not an object: {entry!r}")
        name = entry.get("filename")
        summary = entry.get("summary")
        lines = summary.get("lines") if isinstance(summary, dict) else None
        if not isinstance(name, str) or not name.strip() or not isinstance(lines, dict):
            raise ValueError(
                f"coverage report file entry lacks filename/summary.lines: {entry!r}")
        covered, count = lines.get("covered"), lines.get("count")
        if type(covered) is not int or type(count) is not int \
                or not 0 <= covered <= count:
            raise ValueError(
                f"coverage report lines for {name!r} must be integers with "
                f"0 <= covered <= count (got covered={covered!r}, count={count!r})")
        norm = name.replace("\\", "/")
        if norm in seen:
            raise ValueError(f"coverage report lists {name!r} more than once")
        seen.add(norm)
        out.append((norm, covered, count))
    return out


def crate_line_pct(report: dict, prefix: str,
                   exclude: tuple[str, ...] = ()) -> tuple[float, int, int] | None:
    """Line coverage for one crate prefix, or None when nothing matched.

    Returns (percent, covered, total). None is deliberately distinct from 0.0:
    a crate whose files vanished from the report is a different failure from a
    crate that is merely uncovered, and conflating them would report an empty
    measurement as a catastrophic one.

    Summing covered/total across files rather than averaging per-file
    percentages is what makes a large uncovered file count proportionally. A
    mean-of-percentages would weight a 5-line file the same as a 5000-line one.

    `exclude` names generated files (exact repo-relative paths); *.generated.rs
    is always excluded. A excluded-everything match reads as None (refused).
    """
    covered = 0
    total = 0
    matched = 0
    for p, file_covered, file_count in _report_files(report):
        if p.startswith(prefix) or f"/{prefix}" in p:
            if _is_generated_excluded(p, exclude):
                continue
            matched += 1
            covered += file_covered
            total += file_count
    if matched == 0 or total == 0:
        return None
    return (100.0 * covered / total, covered, total)


def grade(report: dict, floors: dict[str, float],
          excludes: dict[str, tuple[str, ...]] | None = None) -> tuple[int, list[str]]:
    """Grade a report against the floors. Returns (exit_code, messages)."""
    excludes = excludes or {}
    messages: list[str] = []
    failed = False

    for crate in sorted(floors):
        prefix = CRATE_PREFIXES.get(crate)
        if prefix is None:
            messages.append(
                f"FAIL  {crate}: a floor is recorded but CRATE_PREFIXES has no "
                "path for it, so it was never measured"
            )
            failed = True
            continue

        measured = crate_line_pct(report, prefix, excludes.get(crate, ()))
        if measured is None:
            messages.append(
                f"FAIL  {crate}: no files under {prefix!r} in the report -- "
                "either the crate moved or the report is from a partial run"
            )
            failed = True
            continue

        pct, covered, total = measured
        floor = floors[crate]
        if pct + 1e-9 < floor:
            shortfall = floor - pct
            messages.append(
                f"FAIL  {crate}: {pct:.1f}% < floor {floor:.1f}% "
                f"({covered}/{total} lines, short by {shortfall:.1f} points)"
            )
            failed = True
        else:
            messages.append(f"ok    {crate}: {pct:.1f}% >= {floor:.1f}%")

    # A workspace figure is reported, never gated -- it is context for the
    # reader, and gating it would reintroduce the masking P1-2 warns about.
    rows = _report_files(report)
    all_cov = sum(r[1] for r in rows)
    all_tot = sum(r[2] for r in rows)
    if all_tot:
        messages.append(
            f"      workspace total: {100.0 * all_cov / all_tot:.1f}% "
            f"({all_cov}/{all_tot} lines) -- informational, not gated"
        )

    return (1 if failed else 0), messages


# ── Self-test: both directions, on synthetic reports ─────────────────

def _report(entries: dict[str, tuple[int, int]]) -> dict:
    """Build a minimal llvm-cov-shaped report from {path: (covered, count)}."""
    return {
        "data": [
            {
                "files": [
                    {
                        "filename": path,
                        "summary": {"lines": {"count": count, "covered": cov}},
                    }
                    for path, (cov, count) in entries.items()
                ]
            }
        ]
    }


def suggestions(report: dict, floors: dict[str, float],
                excludes: dict[str, tuple[str, ...]] | None = None) -> list[tuple[str, float, float, float]]:
    """Floor raises the measurement supports: measured - 2.0, floored to 0.1.

    Floors are a RATCHET two points below what the suite has already proven,
    never a target (see the manifest's own _measurement_protocol), so this mode
    never proposes a LOWERING and never proposes a value that is not at least a
    tenth of a point above the current floor: a crate that has slipped is the
    GRADER's business, not this one's.

    Returns (crate, floor, proposed, measured) rows, one per crate that earned
    a raise, sorted by crate name.
    """
    excludes = excludes or {}
    out: list[tuple[str, float, float, float]] = []
    for crate in sorted(floors):
        prefix = CRATE_PREFIXES.get(crate)
        if prefix is None:
            continue
        measured = crate_line_pct(report, prefix, excludes.get(crate, ()))
        if measured is None:
            continue
        pct = measured[0]
        proposed = math.floor((pct - 2.0) * 10 + 1e-9) / 10
        if proposed > floors[crate]:
            out.append((crate, floors[crate], proposed, pct))
    return out


def suggestions_pair(report_a: dict, report_b: dict, floors: dict[str, float],
                   excludes: dict[str, tuple[str, ...]] | None = None
                   ) -> list[tuple[str, float, float, float, float]]:
    """The same proposal, taken from the LOWER of two confirming runs.

    A confirming pair is two full runs of the same tree; a crate can read half a
    point apart between them (one flipped branch in a shared helper is enough).
    The ratchet takes the minimum, so a floor never rises on a measurement only
    one run produced. Returns (crate, floor, proposed, measured_a, measured_b).
    """
    excludes = excludes or {}
    out: list[tuple[str, float, float, float, float]] = []
    for crate in sorted(floors):
        prefix = CRATE_PREFIXES.get(crate)
        if prefix is None:
            continue
        a = crate_line_pct(report_a, prefix, excludes.get(crate, ()))
        b = crate_line_pct(report_b, prefix, excludes.get(crate, ()))
        if a is None or b is None:
            continue
        pct = min(a[0], b[0])
        proposed = math.floor((pct - 2.0) * 10 + 1e-9) / 10
        if proposed > floors[crate]:
            out.append((crate, floors[crate], proposed, a[0], b[0]))
    return out


def _self_test_suggest_cases(expect) -> None:
    """--suggest in both directions: a crate two points clear earns a raise, a
    crate at or below its floor earns nothing, and the one-decimal rounding never
    lands ON the current floor (which would be a no-op row)."""
    report = _report({
        "crates/kasirmu-core/src/a.rs": (100, 100),
        "crates/kasirmu-bridge/src/b.rs": (91, 100),
    })
    floors = {"kasirmu-core": 90.4, "kasirmu-bridge": 97.9}
    rows = suggestions(report, floors)
    expect("suggest: a 100% crate raises its floor to measured-2 (98.0)",
           rows == [("kasirmu-core", 90.4, 98.0, 100.0)])
    expect("suggest: a crate below its floor earns NOTHING (no lowering)",
           all(r[0] != "kasirmu-bridge" for r in rows))
    tiny = _report({"crates/kasirmu-core/src/a.rs": (924, 1000)})
    expect("suggest: 92.4% against a 90.4 floor proposes exactly the floor -> silence",
           suggestions(tiny, {"kasirmu-core": 90.4}) == [])

    # A confirming PAIR takes the lower run: a crate that reads 100% in one and
    # 91% in the other earns nothing here, because the minimum cannot support it.
    b_report = _report({"crates/kasirmu-core/src/a.rs": (910, 1000)})
    pair = suggestions_pair(report, b_report, {"kasirmu-core": 90.4})
    expect("suggest-pair: the LOWER run decides (100 vs 91 proposes nothing)",
           pair == [])
    pair2 = suggestions_pair(report, _report({"crates/kasirmu-core/src/a.rs": (1000, 1000)}),
                             {"kasirmu-core": 90.4})
    expect("suggest-pair: agreeing runs still propose measured-2",
           pair2 == [("kasirmu-core", 90.4, 98.0, 100.0, 100.0)])


def _self_test_grade_cases(expect) -> None:
    floors = {"foundation": 97.0, "platform-sync": 66.0}

    # (1) everything comfortably above its floor -> exit 0.
    healthy = _report(
        {
            "foundation/src/a.rs": (980, 1000),      # 98%
            "platform/sync/src/b.rs": (700, 1000),   # 70%
        }
    )
    code, msgs = grade(healthy, floors)
    expect("a healthy report exits 0", code == 0)
    expect("  ...and says so per crate", any("ok    foundation" in m for m in msgs))
    expect(
        "  ...and reports the workspace total as informational, ungated",
        any("not gated" in m for m in msgs),
    )

    # (2) a crate below its floor -> exit 1, and the message NAMES it.
    regressed = _report(
        {
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (600, 1000),   # 60% < 66
        }
    )
    code, msgs = grade(regressed, floors)
    expect("a crate below its floor exits 1", code == 1)
    expect("  ...and the shortfall names the crate", any("FAIL  platform-sync" in m for m in msgs))
    expect("  ...and states the shortfall", any("short by" in m for m in msgs))
    expect(
        "  ...and the OTHER crate still reports ok, so blame is not global",
        any("ok    foundation" in m for m in msgs),
    )

    # (3) a crate absent from the report -> exit 1, distinguished from 0%.
    partial = _report({"foundation/src/a.rs": (980, 1000)})
    code, msgs = grade(partial, floors)
    expect("a crate missing from the report exits 1", code == 1)
    expect(
        "  ...and says it was not measured, not that it is uncovered",
        any("no files under" in m for m in msgs),
    )

    # (4) the workspace average CANNOT carry a failing crate. This is the
    #     masking P1-2 warns about: foundation at 99% would lift a 60%
    #     platform-sync well past any single workspace floor of ~70%.
    mixed = _report(
        {
            "foundation/src/a.rs": (9900, 10000),    # 99%
            "platform/sync/src/b.rs": (600, 1000),   # 60%
        }
    )
    workspace_pct = 100.0 * (9900 + 600) / (10000 + 1000)
    code, _ = grade(mixed, floors)
    expect(
        f"a {workspace_pct:.0f}% workspace average still fails the 60% crate",
        workspace_pct > 90.0 and code == 1,
    )

    # (5) a floor recorded with no path mapping is a silent hole -> must fail.
    code, msgs = grade(healthy, {"foundation": 97.0, "ghost-crate": 50.0})
    expect("a floor with no CRATE_PREFIXES entry exits 1", code == 1)
    expect(
        "  ...and names the unmapped crate rather than skipping it",
        any("ghost-crate" in m and "never measured" in m for m in msgs),
    )

    # (6) a weight-sensitive check: summing must not become averaging.
    #     One 10-line file at 100% must NOT offset a 1000-line file at 60%.
    skewed = _report(
        {
            "foundation/tiny.rs": (10, 10),
            "platform/sync/big.rs": (600, 1000),
        }
    )
    code, _ = grade(skewed, {"platform-sync": 66.0})
    expect("many small covered lines cannot mask one large uncovered file", code == 1)


def _self_test_report_cases(expect) -> None:
    # Malformed report shapes must refuse (ValueError), never grade "ok"
    # or crash: NaN/Infinity covered passed any floor (`pct < floor` is
    # False for NaN), covered>count / covered-with-zero-count / a negative
    # pair fabricated passing percentages, bool read as 1/1, a duplicated
    # covered file diluted an uncovered one, and the rest trace-backed.
    # Raw entries: _report() is keyed by path, so it cannot express the
    # duplicate-file shape at all.
    def raw(entries):
        return {"data": [{"files": [
            {"filename": p, "summary": {"lines": {"count": c, "covered": v}}}
            for p, v, c in entries]}]}

    floors = {"foundation": 97.0}
    bad_reports = (
        ("NaN covered", raw([("foundation/a.rs", float("nan"), 1000)])),
        ("Infinity covered", raw([("foundation/a.rs", float("inf"), 1000)])),
        ("covered above count", raw([("foundation/a.rs", 100000, 1000)])),
        ("covered with zero count", raw(
            [("foundation/a.rs", 1000, 0), ("foundation/b.rs", 0, 1000)])),
        ("negative pair", raw(
            [("foundation/a.rs", 0, 100), ("foundation/b.rs", -900, -1000)])),
        ("bool counts", raw([("foundation/a.rs", True, True)])),
        ("float counts", raw([("foundation/a.rs", 980.5, 1000.0)])),
        ("string covered", raw([("foundation/a.rs", "980", 1000)])),
        ("duplicate file", raw(
            [("foundation/a.rs", 0, 1000)] + [("foundation/b.rs", 100, 100)] * 400)),
        ("missing summary", {"data": [{"files": [{"filename": "foundation/a.rs"}]}]}),
        ("files not a list", {"data": [{"files": {"foundation/a.rs": {}}}]}),
        ("report not an object", [1]),
        ("data empty", {"data": []}),
        ("second data object ignored", {"data": [
            {"files": [{"filename": "foundation/a.rs",
                        "summary": {"lines": {"count": 100, "covered": 100}}}]},
            {"files": []}]}),
        ("filename not a string", raw([(123, 980, 1000)])),
    )
    for label, report in bad_reports:
        try:
            grade(report, floors)
            expect(f"report case {label!r} is refused, not graded", False)
        except ValueError:
            expect(f"report case {label!r} is refused, not graded", True)
    # 0/0 stays legitimate beside real files, and alone reads unmeasured.
    code, _ = grade(raw([("foundation/a.rs", 980, 1000),
                         ("foundation/empty.rs", 0, 0)]), floors)
    expect("a 0/0 file beside measured files still grades", code == 0)
    code, msgs = grade(raw([("foundation/empty.rs", 0, 0)]), floors)
    expect("a crate of only 0/0 files fails as unmeasured, not 100%",
           code == 1 and any("no files under" in m for m in msgs))

    tmp = tempfile.mkdtemp(dir=fixture_root())
    try:
        base = Path(tmp)
        not_obj = base / "not-obj.json"
        not_obj.write_text("[1]", encoding="utf-8")
        try:
            load_exemptions(not_obj)
            expect("exemptions in a non-object manifest are refused", False)
        except ValueError:
            expect("exemptions in a non-object manifest are refused, "
                   "not an AttributeError", True)
        (base / "scripts" / "shell-shims").mkdir(parents=True)
        shim = base / "scripts" / "shell-shims" / "manifest.json"
        for label, text in (
            ("domains not a list", json.dumps({"domains": "alpha"})),
            ("domains empty", json.dumps({"domains": []})),
            ("module not a string", json.dumps({"domains": [{"module": 123}]})),
            ("module missing", json.dumps({"domains": [{"nope": 1}]})),
            ("document not an object", "[1]"),
        ):
            shim.write_text(text, encoding="utf-8")
            try:
                shell_shim_excludes(base, "apps/desktop-tauri/")
                expect(f"shim manifest case {label!r} is refused", False)
            except ValueError:
                expect(f"shim manifest case {label!r} is refused, "
                       "not silently excluded-nothing", True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def _self_test_manifest_cases(expect) -> None:
    # (7) load_floors() -- the one function that touches disk. Every case above hands
    #     grade() a dict literal, so this had no case at all and the sabotage sweep found
    #     it SURVIVED on 2026-11-06: a body replaced by `return {}` would have gated every
    #     crate against nothing. It takes a path, so the fixture is a temp file.
    # The fixtures go under fixture_root() (rule TMP_ENV at the top of this file),
    # the same root the ladder's fixtures use: one rule for both.
    tmp = tempfile.mkdtemp(dir=fixture_root())
    try:
        manifest = Path(tmp) / "floors.json"
        manifest.write_text(
            json.dumps({"floors": {"foundation": 97.0, "platform-sync": 66}}), encoding="utf-8")
        expect("load_floors() reads a manifest and coerces every floor to float",
               load_floors(manifest) == {"foundation": 97.0, "platform-sync": 66.0})
        empty = Path(tmp) / "no-floors.json"
        empty.write_text(json.dumps({"floors": {}}), encoding="utf-8")
        try:
            load_floors(empty)
            expect("a manifest declaring no floors is refused", False)
        except ValueError:
            expect("a manifest declaring no floors is refused, not read as 'nothing to gate'", True)
        # Malformed floors must refuse, never coerce (see load_floors):
        # true/"0"/negative silently widened the gate, a NaN literal
        # passed 0% coverage, and null/list/dict/non-object shapes died
        # as tracebacks instead of the documented refusal. Raw text,
        # because NaN/Infinity arrive as hand-edited literals.
        bad_floors = (
            ("true", '{"floors": {"foundation": true}}'),
            ("string zero", '{"floors": {"foundation": "0"}}'),
            ("string number", '{"floors": {"foundation": "97"}}'),
            ("negative", '{"floors": {"foundation": -5}}'),
            ("NaN literal", '{"floors": {"foundation": NaN}}'),
            ("Infinity literal", '{"floors": {"foundation": Infinity}}'),
            ("over 100", '{"floors": {"foundation": 101}}'),
            ("null", '{"floors": {"foundation": null}}'),
            ("list value", '{"floors": {"foundation": [97]}}'),
            ("dict value", '{"floors": {"foundation": {"v": 97}}}'),
            ("floors not an object", '{"floors": [97]}'),
            ("document not an object", '[{"floors": {"foundation": 97}}]'),
        )
        for label, text in bad_floors:
            bad = Path(tmp) / "bad-floors.json"
            bad.write_text(text, encoding="utf-8")
            try:
                load_floors(bad)
                expect(f"floor case {label!r} is refused, not coerced", False)
            except ValueError:
                expect(f"floor case {label!r} is refused, not coerced", True)
        bounds = Path(tmp) / "bounds-floors.json"
        bounds.write_text(
            json.dumps({"floors": {"foundation": 0, "platform-sync": 100}}),
            encoding="utf-8")
        expect("0 and 100 stay legitimate floors",
               load_floors(bounds) == {"foundation": 0.0, "platform-sync": 100.0})
        # Through main(): a NaN floor exits 1 with the documented
        # refusal, never grades a report against an unfailable floor.
        nan_root = Path(tmp) / "nan-root"
        (nan_root / "scripts").mkdir(parents=True)
        (nan_root / "scripts" / "coverage-floors.json").write_text(
            '{"floors": {"foundation": NaN}}', encoding="utf-8")
        with redirect_stderr(io.StringIO()):
            nan_rc = main([], root=nan_root)
        expect("main() refuses a NaN floor with exit 1", nan_rc == 1)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)

    # (7b) every Cargo workspace package must have a floor or an explicit
    #      _exemptions entry; membership is derived from Cargo.toml members
    #      globs, so a newly added crate cannot slip past the gate.
    tmp = tempfile.mkdtemp(dir=fixture_root())
    try:
        base = Path(tmp)
        (base / "Cargo.toml").write_text(
            '[workspace]\nmembers = ["crates/*"]\n', encoding="utf-8")
        for d, n in (("crates/worked", "worked"), ("crates/newbie", "newbie")):
            (base / d).mkdir(parents=True, exist_ok=True)
            (base / d / "Cargo.toml").write_text(
                f'[package]\nname = "{n}"\n', encoding="utf-8")
        expect(
            "workspace_packages() derives package names from members globs",
            workspace_packages(base) == {
                "worked": "crates/worked", "newbie": "crates/newbie"},
        )
        ws_failures = workspace_coverage_failures(base, {"worked": 80.0}, {})
        expect(
            "an unfloored, unexempted workspace package is refused by name",
            any("newbie" in m and "no floor and no _exemptions entry" in m
                for m in ws_failures),
        )
        expect(
            "  ...and a floored package is not reported",
            not any("worked" in m for m in ws_failures),
        )
        expect(
            "  ...and an explicit _exemptions entry clears it",
            workspace_coverage_failures(
                base, {"worked": 80.0}, {"newbie": "lifecycle stub"}) == [],
        )
        overlap = workspace_coverage_failures(
            base, {"worked": 80.0}, {"worked": "duplicate"})
        expect(
            "  ...but a package both floored and exempt is refused",
            any("worked" in m and "both floored" in m for m in overlap),
        )
        stray = workspace_coverage_failures(
            base, {"worked": 80.0, "ghost": 50.0},
            {"newbie": "stub", "absurd": "x"},
        )
        expect(
            "  ...and floors/_exemptions naming non-members are refused",
            any("ghost" in m and "not in the workspace" in m for m in stray)
            and any("absurd" in m and "not in the workspace" in m for m in stray),
        )
        try:
            load_exemptions(base / "no-manifest.json")
            expect("a manifest with no _exemptions table is refused", False)
        except (OSError, ValueError):
            expect("a manifest with no _exemptions table is refused", True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def _self_test_shim_cases(expect) -> None:
    # (8) generated shell shims are excluded by DERIVATION from the shim
    #     manifest (never a hand-list), and *.generated.rs always; a shell
    #     whose only files are generated must read as unmeasured, not 0%.
    tmp = tempfile.mkdtemp(dir=fixture_root())
    try:
        base = Path(tmp)
        (base / "scripts" / "shell-shims").mkdir(parents=True, exist_ok=True)
        (base / "scripts" / "shell-shims" / "manifest.json").write_text(
            json.dumps({"domains": [{"module": "alpha"}, {"module": "beta"}]}),
            encoding="utf-8",
        )
        expect(
            "shell_shim_excludes() derives both generated paths for a shell prefix",
            shell_shim_excludes(base, "apps/desktop-tauri/") == (
                "apps/desktop-tauri/src/commands/alpha.rs",
                "apps/desktop-tauri/src/commands/beta.rs",
            ),
        )
        expect(
            "  ...and touches no manifest for a non-shell prefix",
            shell_shim_excludes(base / "absent", "crates/kasirmu-core/") == (),
        )
        shim_report = _report(
            {
                "apps/desktop-tauri/src/commands/alpha.rs": (0, 100),
                "apps/desktop-tauri/src/commands/reg.generated.rs": (0, 50),
                "apps/desktop-tauri/src/main.rs": (90, 100),
            }
        )
        measured = crate_line_pct(
            shim_report, "apps/desktop-tauri/",
            shell_shim_excludes(base, "apps/desktop-tauri/"),
        )
        expect(
            "a generated shim and *.generated.rs cannot enter the shell denominator",
            measured == (90.0, 90, 100),
        )
        expect(
            "  ...and a shell whose only files are generated reads as unmeasured",
            crate_line_pct(
                shim_report, "apps/desktop-tauri/src/commands/",
                ("apps/desktop-tauri/src/commands/alpha.rs",),
            ) is None,
        )
        try:
            shell_shim_excludes(base / "no-manifest", "apps/mobile-tauri/")
            expect("a shell prefix with no manifest is refused", False)
        except (OSError, ValueError):
            expect("a shell prefix with no manifest is refused, not silently ignored", True)
    finally:
        shutil.rmtree(tmp, ignore_errors=True)


def _shell_case(run, argv, want_rc, needles, label) -> bool:
    rc, text = run(*argv)
    if rc != want_rc or any(n not in text for n in needles):
        print(f"  x {label} (rc={rc!r} text={text[-90:]!r})", file=sys.stderr)
        return False
    return True


def _self_test_shell_cases() -> int | None:
    """main() through argv+root; case count, or None on first refusal."""
    floors_doc = json.dumps({
        "floors": {"foundation": 97.0, "platform-sync": 66.0},
        "_exemptions": {},
    })
    healthy = _report({"foundation/src/a.rs": (980, 1000), "platform/sync/src/b.rs": (700, 1000)})
    regressed = _report({"foundation/src/a.rs": (980, 1000), "platform/sync/src/b.rs": (600, 1000)})

    def write_workspace(b, pkgs):
        b.mkdir(parents=True, exist_ok=True)
        members = ", ".join(f'"{d}"' for d in pkgs)
        (b / "Cargo.toml").write_text(
            f"[workspace]\nmembers = [{members}]\n", encoding="utf-8")
        for d, n in pkgs.items():
            (b / d).mkdir(parents=True, exist_ok=True)
            (b / d / "Cargo.toml").write_text(
                f'[package]\nname = "{n}"\n', encoding="utf-8")

    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)

        def run(*extra):
            out, err = io.StringIO(), io.StringIO()
            try:
                with redirect_stdout(out), redirect_stderr(err):
                    rc = main(argv=list(extra), root=base)
            except SystemExit as se:
                return se.code, out.getvalue() + err.getvalue()
            return rc, out.getvalue() + err.getvalue()

        (base / "scripts").mkdir(parents=True, exist_ok=True)
        (base / "scripts" / "coverage-floors.json").write_text(floors_doc, encoding="utf-8")
        (base / "coverage-probe.json").write_text(json.dumps(healthy), encoding="utf-8")
        write_workspace(base, {"foundation": "foundation", "platform/sync": "platform-sync"})
        (base / "probe-bad.json").write_text(json.dumps(regressed), encoding="utf-8")
        (base / "probe-empty.json").write_text(json.dumps({"data": []}), encoding="utf-8")
        (base / "shallow.json").write_text(json.dumps({"floors": {}}), encoding="utf-8")
        cases = [
            # (S1) the DEFAULT paths resolve under the root: no argv paths at all
            ((), 0, ["coverage floors: OK."],
             "default report+floors under the root must grade OK"),
            # (S2) RELATIVE argv paths follow the root too, and a regression fails
            (("--json", "probe-bad.json", "--floors", "scripts/coverage-floors.json"),
             1, ["FAIL  platform-sync", "coverage floors: FAIL"],
             "a relative regression report must fail naming the crate"),
            # (S3) a missing report is a named refusal, not a crash
            (("--json", "absent.json"), 1, ["cannot read the coverage report"],
             "a missing report must be refused with the regen command"),
            # (S4) an empty report reads as a broken run, not 0% everywhere
            (("--json", "probe-empty.json"), 1, ["contains no measured files"],
             "an empty report must fail as a broken run"),
            # (S5) a missing floors manifest refuses with the manifest path
            (("--floors", "no-floors.json"), 1, ["cannot read the floors manifest"],
             "a missing floors manifest must be refused"),
            # (S6) a manifest declaring no floors is the same refusal
            (("--floors", "shallow.json"), 1, ["cannot read the floors manifest"],
             "a floor-less manifest must be refused"),
        ]
        for argv, want_rc, needles, label in cases:
            if not _shell_case(run, argv, want_rc, needles, label):
                return None
        return len(cases)


def self_test(*, _ladder_owner=None) -> int:
    """Prove the gate fires on a shortfall and stays quiet when satisfied.

    A gate proven only in the pass direction is decoration. Each case below
    plants the failure it must catch.

    The ladder tail is OWNED by the first caller only. Rung 5 runs this whole
    function inside the outer ladder; if it owned the tail too, the nested
    ladder would be silent for the wrong reason and a DROPPED top-level call
    would be indistinguishable from a guarded nested one -- the r263 shape,
    one level down. _ladder_owner separates the two; nothing else does.

    _ladder_owner=None (the default) means "I do not know who my caller is", and
    then the GUARD decides: if a ladder is already running this call is the nested
    one and hands its tail back, and if not it owns the ladder. A literal default
    of False was measured 2026-11-09 to make the top-level --self-test skip its own
    ladder entirely, while rung 5 stayed green because the guard was never asked.
    main() states True explicitly, because main() is never inside a ladder.
    """
    if _ladder_owner is None:
        _ladder_owner = not _LADDER_RUNNING
    failures: list[str] = []

    def expect(label: str, cond: bool) -> None:
        print(f"  {'ok  ' if cond else 'FAIL'}  {label}")
        if not cond:
            failures.append(label)

    _self_test_grade_cases(expect)
    _self_test_report_cases(expect)
    _self_test_suggest_cases(expect)
    _self_test_manifest_cases(expect)
    _self_test_shim_cases(expect)
    shell = 0
    if _ladder_owner:
        shell_cases = _self_test_shell_cases()
        if shell_cases is None:
            return 1
        shell = shell_cases

    # r197: the shell -- main() graded through argv and a contract root, the
    # r166..r196 pattern (runs BEFORE the summary, so its refusals are
    # counted like any other case). The fixtures are RELATIVE names plus
    # root: a root-dropping main resolves them against the repo and
    # refuses on a report that does not exist there, which is the kill.
    # OWNER only: rung 5 runs this whole function inside the outer ladder.
    print()
    if failures:
        print(f"self-test: FAIL ({len(failures)})")
        return 1
    print("self-test: all cases passed -- fires on a shortfall, quiet when met, "
          "and a workspace average cannot carry a failing crate")
    print(f"self-test: main() shell graded ({shell} cases through argv and root)")
    # NO global reset here. Measured 2026-11-09: clearing _LADDER_RUNNING on the
    # owner path let rung 5's nested --self-test clear the flag OUTER had set and
    # the run died with RecursionError. A convention that needs the CALLEE to know
    # its caller is the defect; main() names the owner explicitly instead, and
    # only shell_ladder() writes the flag.
    # r197: the rung list is in shell_ladder() below and is returned as the LAST
    # thing this function does, so --self-test RUNS it (the r263 shape: a ladder
    # that is only DEFINED is a ladder nothing runs). Only the OWNER runs it: the
    # nested --self-test in rung 5 hands the tail back, because the guard below
    # (not a second switch) is what must silence it. The guard is never reset in
    # self_test() -- doing that let rung 5 re-enter forever (measured 2026-11-09:
    # RecursionError, not a verdict).
    return shell_ladder() if _ladder_owner else 0


def drive_self_test() -> int:
    """self_test() AS THE OUTERMOST CALLER: the whole case list AND the ladder.

    scripts/prove-ladder-kills.py loads a mutant as a fresh module and calls its
    shell_ladder(); this is the entry for a caller that wants the cases too. It
    cannot route 'owner' back into self_test(): that is the recursion the guard
    exists to stop (measured 2026-11-09), so the owner path IS self_test(), and
    this function only states the name a caller may look for.
    """
    return self_test()


#: Re-entry guard (the r228 pattern): rung 5 drives a nested --self-test through
#: main(), whose self-test arm ends in shell_ladder(). Without the guard that
#: nested run starts a SECOND ladder recursively.
_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test (rung 5) must not run a second ladder.

    The guard lives HERE and not in self_test(), measured 2026-11-09: rung 5 runs
    self_test() inside the OUTER ladder, so the flag set by the outer call is
    still set when the nested one arrives -- the nested ladder returns 0 and
    prints nothing, which is what rung 5 wants. (The first draft put the flag in
    self_test() instead and a reset inside self_test() handed the nested call a
    CLEARED flag; the run died with RecursionError rather than a verdict.)

    SHELL_LADDER() IS NOT A STANDALONE TEST ENTRY. Called by itself -- which is
    what scripts/prove-ladder-kills.py does to a mutant -- it has no owner above
    it, so rung 5's nested --self-test is guarded and rung 5 hands its tail back.
    self_test(_ladder_owner=True) is the standalone entry: main() uses it, and a
    ladder reached that way re-enters itself silently, which is the rung 5 case.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        # SILENT, and load-bearing: anything printed here lands in the nested
        # run's captured streams.
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _ladder_rungs_1_3(ctx) -> bool:
    base, build, run_main = ctx.base, ctx.build, ctx.grade
    floors_doc, ws_standard = ctx.floors_doc, ctx.ws_standard
    default_report, BAD_REPORT = ctx.DEFAULT_REPORT, ctx.BAD_REPORT
    # rung 1 -- the KILLING rung, and it must die on a VERDICT.
    #
    # The first draft of this rung passed a HEALTHY fixture report and asked
    # for "coverage floors: OK." while forbidding the words "cannot read".
    # A root-blind mutant then read THIS checkout, found no coverage-probe.json
    # there, and failed on the SCOPE REFUSAL -- which is not the defect being
    # graded. Measured 2026-11-09 on the mutant: rc=1 said='... --json
    # --output-path C:...' i.e. the "generate one with" refusal. Per this arc's
    # rule a mutation that dies on a scope refusal proves nothing about rung 1.
    #
    # So the fixture carries a REGRESSED report at the default path and the
    # rung asks for the FAIL VERDICT naming the fixture's own crate. Both
    # readings now reach the grading code -- the correct one reads the
    # fixture, a root-blind one reads this checkout -- and only the correct
    # root produces the named verdict. A refusal is explicitly NOT a pass.
    one = ctx.one = build(base / "one", {
        **floors_doc, **ws_standard(),
        default_report: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (600, 1000)})),
    })
    rc, said = run_main(one)
    if (rc != 1
            or "FAIL  platform-sync" not in said
            or "coverage floors: FAIL" not in said
            or "cannot read" in said):
        print(f"  x rung 1: the FIXTURE's own regressed default report must be "
              "VERDICTED rc 1 naming platform-sync -- a root-blind main reads "
              f"this checkout instead and refuses (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False

    # rung 2 -- the POSITIVE floor: the same default paths holding a HEALTHY
    # report must grade OK. Rung 1 now kills on a regression, so an arm that
    # simply always answers rc 1 passes rung 1 and dies here.
    two = build(base / "two", {
        **floors_doc, **ws_standard(),
        default_report: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (700, 1000)})),
    })
    rc, said = run_main(two)
    if (rc != 0
            or "coverage floors: OK." not in said
            or "ok    platform-sync" not in said
            or "FAIL" in said):
        print(f"  x rung 2: a healthy report at the default path under the "
              f"fixture root must grade OK (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False

    # rung 3 -- RELATIVE argv paths follow the root.
    three = build(base / "three", {
        **floors_doc, **ws_standard(),
        BAD_REPORT: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (600, 1000)})),
    })
    rc, said = run_main(three, ("--json", BAD_REPORT,
                             "--floors", "scripts/coverage-floors.json"))
    if (rc != 1
            or "FAIL  platform-sync" not in said
            or "cannot read" in said):
        print(f"  x rung 3: a relative --json/--floors must resolve under the "
              f"fixture root and verdict the crate (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False
    return True


def _ladder_rungs_4_6(ctx) -> bool:
    base, build, run_main = ctx.base, ctx.build, ctx.grade
    floors_doc, ws_standard = ctx.floors_doc, ctx.ws_standard
    workspace_files = ctx.workspace_files
    one = ctx.one
    default_report = ctx.DEFAULT_REPORT
    ABS_REPORT, GONE = ctx.ABS_REPORT, ctx.GONE
    # rung 4 -- an ABSOLUTE report outside the root still wins.
    four = build(base / "four", {
        **floors_doc, **ws_standard(),
        ABS_REPORT: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (600, 1000)})),
    })
    rc, said = run_main(four, ("--json", str(four / ABS_REPORT)))
    if rc != 1 or "FAIL  platform-sync" not in said:
        print(f"  x rung 4: an absolute --json must be honoured over the root "
              f"(rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False

    # rung 4b -- a report absent from the root is a named refusal that repeats
    # the ROOT-derived path, so the refusal itself proves which tree was read.
    rc, said = run_main(one, ("--json", GONE))
    if (rc != 1
            or "cannot read the coverage report" not in said
            or GONE.replace("/", os.sep) not in said.replace("/", os.sep)
            or str(one) not in said):
        print(f"  x rung 4b: a missing report must be refused naming a path "
              f"under the FIXTURE root (rc={rc!r} said={said[-400:]!r})",
              file=sys.stderr)
        return False

    # rung 5 -- --self-test through argv, run INSIDE this ladder. MEASURED
    # 2026-11-09, and it is the one place this file's convention is easy to
    # misread: the nested call is inside a running ladder, so the guard takes
    # the hand-back in shell_ladder() BEFORE self_test() decides ownership --
    # the owner flag is never consulted, and requiring the nested "LADDER OK"
    # line here failed a correct run. What this rung can demand is rc 0, every
    # inline case passing and no traceback, plus the nested ladder returning
    # WITHOUT its own success line -- which is what "guard took the hand-back"
    # looks like from outside. A second, UNGUARDED ladder would print one.
    rc, said = run_main(one, ("--self-test",))
    if (rc != 0
            or "self-test: all cases passed" not in said
            or "FAIL  " in said
            or "Traceback" in said
            or "LADDER OK" in said):
        print(f"  x rung 5: --self-test through argv must exit 0, pass every "
              "inline case and let the guard take the nested ladder's hand-back "
              f"(rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False

    # rung 6 -- a floored shell crate grades with its generated shims
    # excluded through main(): a manifest-derived shim and a
    # *.generated.rs file cannot depress the 90/100 handwritten lines.
    six = build(base / "six", {
        **workspace_files({"apps/desktop-tauri": "kasirmu-app"}),
        "scripts/coverage-floors.json": json.dumps({
            "floors": {"kasirmu-app": 80.0}, "_exemptions": {}}),
        "scripts/shell-shims/manifest.json": json.dumps({"domains": [{"module": "alpha"}]}),
        default_report: json.dumps(_report({
            "apps/desktop-tauri/src/commands/alpha.rs": (0, 100),
            "apps/desktop-tauri/src/commands/reg.generated.rs": (0, 50),
            "apps/desktop-tauri/src/main.rs": (90, 100),
        })),
    })
    rc, said = run_main(six)
    if rc != 0 or "ok    kasirmu-app: 90.0% >= 80.0%" not in said:
        print(f"  x rung 6: a floored shell must grade over its handwritten "
              f"lines with generated shims excluded (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False
    return True


def _ladder_rungs_7_9(ctx) -> bool:
    base, build, run_main = ctx.base, ctx.build, ctx.grade
    floors_doc = ctx.floors_doc
    workspace_files = ctx.workspace_files
    default_report = ctx.DEFAULT_REPORT
    # rung 7 -- a floored shell whose shim manifest is missing is a named
    # refusal, never a silent pass or a crash.
    seven = build(base / "seven", {
        **workspace_files({"apps/mobile-tauri": "kasirmu-mobile"}),
        "scripts/coverage-floors.json": json.dumps({
            "floors": {"kasirmu-mobile": 80.0}, "_exemptions": {}}),
        default_report: json.dumps(_report({
            "apps/mobile-tauri/src/main.rs": (90, 100),
        })),
    })
    rc, said = run_main(seven)
    if rc != 1 or "cannot read the shell shim manifest" not in said:
        print(f"  x rung 7: a shell floor with no shim manifest must be "
              f"refused by name (rc={rc!r} said={said[-400:]!r})",
              file=sys.stderr)
        return False

    # rung 8 -- phase 1: a workspace member with neither a floor nor an
    # exemption fails through main(), naming the package.
    eight = build(base / "eight", {
        **floors_doc,
        **workspace_files({
            "foundation": "foundation",
            "platform/sync": "platform-sync",
            "crates/newbie": "newbie",
        }),
        default_report: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (700, 1000),
        })),
    })
    rc, said = run_main(eight)
    if (rc != 1
            or "FAIL  newbie: workspace package has no floor and no "
               "_exemptions entry" not in said
            or "coverage floors: FAIL" not in said):
        print(f"  x rung 8: a workspace member with no floor and no exemption "
              f"must fail naming the package (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False

    # rung 9 -- the same workspace passes once the member carries a
    # reasoned exemption, so the gate is not simply refusing every workspace.
    nine = build(base / "nine", {
        **workspace_files({
            "foundation": "foundation",
            "platform/sync": "platform-sync",
            "crates/newbie": "newbie",
        }),
        "scripts/coverage-floors.json": json.dumps({
            "floors": {"foundation": 97.0, "platform-sync": 66.0},
            "_exemptions": {"newbie": "lifecycle stub"},
        }),
        default_report: json.dumps(_report({
            "foundation/src/a.rs": (980, 1000),
            "platform/sync/src/b.rs": (700, 1000),
        })),
    })
    rc, said = run_main(nine)
    if rc != 0 or "coverage floors: OK." not in said:
        print(f"  x rung 9: the same workspace with a reasoned exemption must "
              f"grade OK (rc={rc!r} said={said[-400:]!r})", file=sys.stderr)
        return False
    return True


def _shell_ladder_body() -> int:
    """Grade main()'s ROOT seam on throwaway trees that live OUTSIDE this repo.

    main() resolves its two inputs -- the floors manifest and the coverage report
    -- through one line in main(), the root seam. That line is what is graded: every
    rung hands main() a fixture root and reads the verdict off BOTH captured
    streams, and no rung reaches into grade() or load_floors() directly.

    THIS FUNCTION DOES NOT SHELL OUT. A previous checker in this arc guarded its
    ladder with `git -C <root> ls-files`; that is what makes a temp root INSIDE
    the checkout answer 0 entries at exit 0 where a real non-repo answers 128.
    This one reads files through main() only, so there is no such exit code to
    mistake for a result -- measured 2026-11-09, not assumed.

    WHAT IS GRADED.
      * rung 1  the KILLING rung, and it grades a VERDICT. The fixture's DEFAULT
                paths (relative to the root) hold a REGRESSED report, and the rung
                requires the FAIL verdict NAMING platform-sync. A main() that
                resolves against ROOT instead reads this checkout, which has no
                report at all, and refuses -- and a refusal FAILS this rung.
                (This rung first asked for the healthy OK line. A root-blind
                mutant then died on the refusal, which grades nothing: r274.)
      * rung 2  the POSITIVE floor: the same default paths holding a HEALTHY report
                must grade OK, so an arm that simply always answers rc 1 passes
                rung 1 and dies here.
      * rung 3  RELATIVE argv paths follow the root too.
      * rung 4  an ABSOLUTE --json outside the root still wins over the root, so
                the seam is a default rather than a cage.
      * rung 5  --self-test through argv: it must exit 0 either way (the nested
                ladder runs and the guard holds, or the guard is already held from
                outside and the nested tail hands back), print no traceback, and
                report no failing case. Its rung count is therefore "as high as
                it got": under the standalone owner this is a GUARDED ladder and
                prints no LADDER OK, so the success line here has to be the
                rung-5 case's own line. That is written down because
                prove-ladder-kills.py reports rc=0 NOT-PROVEN for exactly this.
                MEASURED 2026-11-09, both ways: run by itself (what a mutant
                sees) the ladder is UNGUARDED at entry, rung 5's nested ladder is
                guarded and silent, and rung 5 passes scoring the guard's effect;
                reaching it the way main() does, the guard answers rung 5 first and
                the rung passes on the tail hand-back.

    WHAT IT DOES NOT PROVE. Nothing here shells out to git, so a temp root inside
    the checkout cannot turn a fixture's default paths into this repository's
    ones only by accident -- but the fixtures still go under fixture_root(), per
    this file's rule, because a fixture under the repo would be indistinguishable
    from part of it to anyone reading a failure. scripts/prove-ladder-kills.py
    runs the root-blind mutant; this note is not the proof.
    """

    FLOORS_DOC = json.dumps({
        "floors": {"foundation": 97.0, "platform-sync": 66.0},
        "_exemptions": {},
    })
    # Fixture-relative names nothing in this repository has, so a verdict that
    # NAMES one cannot have come from a scan of the real tree.
    default_report = "coverage-probe.json"
    BAD_REPORT = "zz-fixprobe/regressed.json"
    ABS_REPORT = "zz-fixprobe/absolute.json"
    GONE = "zz-fixprobe/absent.json"

    def build(base, files):
        """A fixture at `base`: {relative PATH -> CONTENT}, parents created."""
        base = Path(base)
        base.mkdir(parents=True, exist_ok=True)
        for rel, content in files.items():
            dst = base / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            io.open(dst, "w", encoding="utf-8", newline="\n").write(content)
        return base

    def grade(base, argv=()):
        """(rc, everything main() printed to either stream)."""
        out, err = io.StringIO(), io.StringIO()
        with redirect_stdout(out), redirect_stderr(err):
            try:
                rc = main(argv=list(argv), root=base)
            except SystemExit as se:
                rc = se.code
        return rc, out.getvalue() + err.getvalue()

    with _FixtureDir(parent_dir=fixture_root()) as td:
        base = Path(td).resolve()
        floors_doc = {"scripts/coverage-floors.json": FLOORS_DOC}

        def workspace_files(pkgs):
            """Fixture files for a workspace of directory -> package name."""
            members = ", ".join(f'"{d}"' for d in pkgs)
            files = {"Cargo.toml": f"[workspace]\nmembers = [{members}]\n"}
            for d, n in pkgs.items():
                files[d + "/Cargo.toml"] = f'[package]\nname = "{n}"\n'
            return files

        def ws_standard():
            return workspace_files({
                "foundation": "foundation",
                "platform/sync": "platform-sync",
            })

        ctx = SimpleNamespace(
            base=base, build=build, grade=grade, floors_doc=floors_doc,
            ws_standard=ws_standard, workspace_files=workspace_files,
            DEFAULT_REPORT=default_report,
            BAD_REPORT=BAD_REPORT, ABS_REPORT=ABS_REPORT, GONE=GONE,
        )
        shell = 0
        for rung_group, rung_count in (
            (_ladder_rungs_1_3, 3),
            (_ladder_rungs_4_6, 4),  # rungs 4, 4b, 5, 6
            (_ladder_rungs_7_9, 3),
        ):
            if not rung_group(ctx):
                return 1
            shell += rung_count

    print("LADDER OK (%d shell rungs through main(): fixture default paths, "
          "fixture regression, relative argv, absolute argv, missing report, "
          "generated-shim exclusion, missing shim manifest, nested --self-test, "
          "unfloored member, exempted member)"
          % shell)
    return 0


def _against_base(p, base: Path):
    """A CLI path resolved against the contract root; absolute paths win."""
    if p is None:
        return None
    q = Path(p)
    return q if q.is_absolute() else base / q


def _parse_main_args(argv, root):
    """(namespace with resolved --json/--floors, contract root)."""
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--json", type=Path, default=None,
                    help="llvm-cov JSON report to grade (default: <root>/coverage-probe.json)")
    ap.add_argument("--floors", type=Path, default=None,
                    help="floors manifest (default: <root>/scripts/coverage-floors.json)")
    ap.add_argument("--suggest", action="store_true",
                    help="print the floor raises the report supports, then exit 0")
    ap.add_argument("--also", type=Path, default=None,
                    help="second confirming report; --suggest then takes the LOWER run")
    ap.add_argument("--self-test", action="store_true",
                    help="prove the gate fires in both directions, then exit")
    ns = ap.parse_args(argv)
    base = ROOT if root is None else Path(root).resolve()
    ns.json = _against_base(ns.json, base) or base / "coverage-probe.json"
    ns.floors = _against_base(ns.floors, base) or base / "scripts" / "coverage-floors.json"
    ns.also = _against_base(ns.also, base)
    return ns, base


def _load_floors_and_exemptions(floors_path: Path):
    """(floors, exemptions), or None after printing why the manifest refused."""
    try:
        floors = load_floors(floors_path)
    except (OSError, ValueError) as e:
        print(f"FAIL  cannot read the floors manifest {floors_path}: {e}", file=sys.stderr)
        return None
    try:
        exemptions = load_exemptions(floors_path)
    except (OSError, ValueError) as e:
        print(f"FAIL  cannot read _exemptions from the floors manifest {floors_path}: {e}",
              file=sys.stderr)
        return None
    return floors, exemptions

def _suggest(ns, floors: dict) -> int:
    """--suggest: print the floor raises the report supports (RAISES only)."""
    try:
        report = json.loads(ns.json.read_text())
    except (OSError, ValueError) as e:
        print(f"FAIL  cannot read the report {ns.json}: {e}", file=sys.stderr)
        return 1
    if ns.also is not None:
        try:
            report_b = json.loads(ns.also.read_text())
        except (OSError, ValueError) as e:
            print(f"FAIL  cannot read the second report {ns.also}: {e}", file=sys.stderr)
            return 1
        try:
            _report_files(report)
            _report_files(report_b)
        except ValueError as e:
            print(f"FAIL  a --suggest report is not a well-formed coverage "
                  f"report: {e}", file=sys.stderr)
            return 1
        pair_rows = suggestions_pair(report, report_b, floors, {})
        if not pair_rows:
            print("coverage floors --suggest: nothing to raise "
                  "(the LOWER of the two runs is within 2.0 points of every floor).")
            return 0
        print("ratchet candidates from the PAIR (lower run - 2.0, floored to 0.1; "
              "RAISES only):")
        for crate, floor, proposed, ma, mb in pair_rows:
            print(f"  raise  {crate:28s} {floor:5.1f} -> {proposed:5.1f}"
                  f"   (measured {ma:.1f}% / {mb:.1f}%)")
        return 0
    try:
        _report_files(report)
    except ValueError as e:
        print(f"FAIL  {ns.json} is not a well-formed coverage report: {e}",
              file=sys.stderr)
        return 1
    rows = suggestions(report, floors, {})
    if not rows:
        print("coverage floors --suggest: nothing to raise "
              "(every crate is within 2.0 points of its floor).")
        return 0
    print("ratchet candidates (measured - 2.0, floored to 0.1; RAISES only):")
    for crate, floor, proposed, measured in rows:
        print(f"  raise  {crate:28s} {floor:5.1f} -> {proposed:5.1f}"
              f"   (measured {measured:.1f}%)")
    return 0


def _workspace_gate_ok(base: Path, floors: dict, exemptions: dict) -> bool:
    """Every workspace package floored or exempt; prints the refusal otherwise."""
    try:
        ws_failures = workspace_coverage_failures(base, floors, exemptions)
    except (OSError, ValueError) as e:
        print(
            f"FAIL  cannot read the workspace manifest {base / 'Cargo.toml'} "
            f"to check floor/exemption coverage: {e}",
            file=sys.stderr,
        )
        return False
    if not ws_failures:
        return True
    for m in ws_failures:
        print(m)
    print()
    print(
        "coverage floors: FAIL. Every workspace package needs a floor in "
        "scripts/coverage-floors.json or a reasoned entry in its _exemptions table."
    )
    return False


def _shell_excludes(base: Path, floors: dict):
    """Generated-shim exclusions per floored crate, or None after printing."""
    try:
        return {
            crate: shell_shim_excludes(base, prefix)
            for crate, prefix in CRATE_PREFIXES.items()
            if crate in floors
        }
    except (OSError, ValueError) as e:
        print(
            f"FAIL  cannot read the shell shim manifest for generated-file "
            f"exclusion under {base / 'scripts' / 'shell-shims' / 'manifest.json'}: {e}",
            file=sys.stderr,
        )
        return None


def _load_report(json_path: Path):
    """The llvm-cov report dict, or None after printing why it refused."""
    try:
        report = json.loads(json_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as e:
        print(
            f"FAIL  cannot read the coverage report {json_path}: {e}\n"
            f"Generate one with:\n"
            f"  cargo llvm-cov nextest --workspace --all-features \\\n"
            f"    --json --output-path {json_path}\n"
            f"  All workspace members including the two Tauri shells are\n"
            f"  covered; generated shell shims and *.generated.rs stay out of\n"
            f"  the shell floor (see scripts/coverage-floors.json).",
            file=sys.stderr,
        )
        return None
    try:
        _report_files(report)
    except ValueError as e:
        print(
            f"FAIL  {json_path} contains no measured files or is malformed "
            f"({e}) -- an empty or hand-edited report is a broken run, "
            "not a coverage result",
            file=sys.stderr,
        )
        return None
    return report


def _print_verdict(code: int, messages: list) -> int:
    for m in messages:
        print(m)
    print()
    if code:
        print(
            "coverage floors: FAIL. If the loss is intended, lower the floor in "
            "scripts/coverage-floors.json and update _measured in the same commit "
            "-- the manifest documents why that must be deliberate."
        )
    else:
        print("coverage floors: OK.")
    return code


def main(argv=None, root=None) -> int:
    """r197: argv and root parameterized, the r166..r196 contract -- the
    default report and floors paths resolve under the contract root, and a
    RELATIVE --json/--floors argument follows it too.

    _ladder_owner=True is the owner statement the ladder guard describes: this
    call is ABOVE the ladder, so the tail of self_test() may run it. The nested
    --self-test in rung 5 arrives through shell_ladder(..), which passes
    owner=False, so the guard is not the only thing standing between the run and
    a second ladder. Root changes where the inputs are read from, nothing else;
    the grading math is untouched."""
    ns, base = _parse_main_args(argv, root)
    if ns.self_test:
        return self_test(_ladder_owner=True)
    loaded = _load_floors_and_exemptions(ns.floors)
    if loaded is None:
        return 1
    floors, exemptions = loaded
    if ns.suggest:
        return _suggest(ns, floors)
    if not _workspace_gate_ok(base, floors, exemptions):
        return 1
    excludes = _shell_excludes(base, floors)
    if excludes is None:
        return 1
    report = _load_report(ns.json)
    if report is None:
        return 1
    code, messages = grade(report, floors, excludes)
    return _print_verdict(code, messages)


if __name__ == "__main__":
    sys.exit(main())
