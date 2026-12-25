#!/usr/bin/env python3
"""scripts/dev/generate-ci-gate-matrix.py -- generate the gate matrix mirror.

WHY
===
`scripts/gates.json` is the single source of truth for gate id, label,
status, local runners and CI job (AUDIT-27 CI-08). The "Pre-Merge
Validation Gates" table in `docs/operations/ci-pipeline.md` mirrored a
hand-picked subset of it by hand: a gate added to the manifest appeared
in the table only if someone remembered the second edit, and a renamed
runner label left the table quoting a step that no longer exists.
`verify-ci-docs-drift.py` grades the Job Matrix narrative and the
manifest against the workflows, but it never compared this table
cell-for-cell against the manifest -- so the mirror could rot in the
one direction nobody was checking.

WHAT THIS OWNS
==============
Only the region between the GENERATED markers in ci-pipeline.md. The
Job Matrix above it is narrative history (why a job exists, what it
superseded) and stays hand-written; this table is the mechanical
mirror -- every gate in gates.json, in manifest order, with its CI
job, status and local runner labels. Per-gate rationale stays in the
manifest's `_note` fields, which is where it already lives; rendering
168 notes into a table would bury the matrix it is meant to be.

USAGE
=====
    python3.12 scripts/dev/generate-ci-gate-matrix.py           # rewrite the region
    python3.12 scripts/dev/generate-ci-gate-matrix.py --check   # drift guard, writes nothing
    python3.12 scripts/dev/generate-ci-gate-matrix.py --self-test

--check renders twice in-process and fails if the two renders differ
(the determinism self-proof that makes its exit code meaningful), then
compares against the committed region: exit 0 when fresh, exit 1 with
the first differing lines on drift, exit 2 on a malformed manifest or
missing/duplicated markers (fail closed -- a generator that cannot
find its region must never report the doc as fresh).

`--gates PATH` / `--doc PATH` point the generator at a throwaway pair
so the self-test (and a clean-HEAD snapshot, when the shared checkout
carries another lane's uncommitted gates.json edit) drives the live
code instead of a copy of it. Unset, both resolve inside this repo.

Adding a gate is still a gates.json edit first; then run this script
(no flag) in the same change. Hand-editing between the markers is
drift and --check will say so.
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_GATES = ROOT / "scripts" / "gates.json"
DEFAULT_DOC = ROOT / "docs" / "operations" / "ci-pipeline.md"

BEGIN = "<!-- BEGIN GENERATED gate matrix: scripts/dev/generate-ci-gate-matrix.py from scripts/gates.json -- do not hand-edit -->"
END = "<!-- END GENERATED gate matrix -->"

VALID_STATUS = ("required", "required-on-push", "advisory", "retired")
STATUS_LABEL = {
    "required": "Required",
    "required-on-push": "Required on push",
    "advisory": "Advisory",
    "retired": "Retired",
}


class ManifestError(Exception):
    """Malformed manifest or doc region: caller exits 2, never 0."""


def load_gates(path: Path) -> list[dict]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        raise ManifestError(f"gate manifest not found: {path}")
    except json.JSONDecodeError as e:
        raise ManifestError(f"gate manifest invalid JSON: {e}")
    if not isinstance(data, dict) or data.get("schema_version") != 1:
        raise ManifestError("gate manifest schema_version is not 1 -- refusing to guess")
    gates = data.get("gates")
    if not isinstance(gates, list) or not gates:
        raise ManifestError("gate manifest has no non-empty 'gates' list")
    seen: set[str] = set()
    for gate in gates:
        if not isinstance(gate, dict):
            raise ManifestError(f"gate entry is not an object: {gate!r}")
        gid, label, status = gate.get("id"), gate.get("label"), gate.get("status")
        if not isinstance(gid, str) or not gid:
            raise ManifestError(f"gate with missing/empty id: {gate!r}")
        if gid in seen:
            raise ManifestError(f"duplicate gate id '{gid}' in gates.json")
        seen.add(gid)
        if not isinstance(label, str) or not label:
            raise ManifestError(f"gate '{gid}' has missing/empty label")
        if status not in VALID_STATUS:
            raise ManifestError(f"gate '{gid}' has unknown status {status!r}")
        runners = gate.get("runners")
        if runners is not None:
            if not isinstance(runners, dict):
                raise ManifestError(f"gate '{gid}' runners is not an object")
            for runner, labels in runners.items():
                if not isinstance(labels, list) or not all(
                    isinstance(x, str) and x for x in labels
                ):
                    raise ManifestError(
                        f"gate '{gid}' runners[{runner!r}] is not a list of labels"
                    )
        ci = gate.get("ci")
        if ci is not None:
            if not isinstance(ci, dict) or not all(
                isinstance(ci.get(k), str) and ci.get(k) for k in ("workflow", "job")
            ):
                raise ManifestError(f"gate '{gid}' ci block lacks workflow/job strings")
        if status == "retired" and ci is not None:
            raise ManifestError(
                f"gate '{gid}' is retired but carries a ci block -- "
                "retired asserts nothing runs (see ci-pipeline.md, Retiring a gate)"
            )
    return gates


def cell(text: str) -> str:
    """Escape a value for a markdown table cell.

    A raw `|` would split the row into extra cells (and the drift
    checker's gate-table parser reads the Job cell positionally, so a
    shifted row is a false claim, not a cosmetic flaw); a raw backtick
    would open a code span that swallows the rest of the row.
    """
    return (
        text.replace("\\", "\\\\")
        .replace("|", "\\|")
        .replace("`", "'")
        .replace("\r", " ")
        .replace("\n", " ")
    )


def render_region(gates: list[dict]) -> str:
    counts = Counter(g["status"] for g in gates)
    with_ci = sum(1 for g in gates if g.get("ci"))
    summary = (
        f"{len(gates)} gates in `scripts/gates.json`: "
        + ", ".join(f"{counts[s]} {s}" for s in VALID_STATUS if counts[s])
        + f". {with_ci} name a CI job; {len(gates) - with_ci} name none "
        "(local-only or retired -- the Status column tells which)."
    )
    lines = [
        BEGIN,
        "",
        summary,
        "",
        "| Gate | Job | Status | Runners |",
        "|------|-----|--------|---------|",
    ]
    for gate in gates:
        ci = gate.get("ci")
        # The Job cell's backticked token is parsed by
        # verify-ci-docs-drift.py as a claimed live job, so a gate with
        # no ci block must render NO backticked token here.
        job = f"`{cell(ci['job'])}` ({cell(ci['workflow'])})" if ci else "—"
        runners = gate.get("runners") or {}
        runner_text = (
            " · ".join(
                f"`{cell(name)}` ({'; '.join(cell(x) for x in labels)})"
                for name, labels in runners.items()
                if labels
            )
            or "—"
        )
        lines.append(
            f"| `{cell(gate['id'])}` — {cell(gate['label'])} "
            f"| {job} | {STATUS_LABEL[gate['status']]} | {runner_text} |"
        )
    lines += ["", END]
    return "\n".join(lines)


def splice(doc_text: str, region: str) -> str:
    """Replace the marked region; refuse if the markers are not exactly one pair."""
    if doc_text.count(BEGIN) != 1 or doc_text.count(END) != 1:
        raise ManifestError(
            "ci-pipeline.md must contain exactly one BEGIN/END generated "
            f"gate-matrix marker pair (found {doc_text.count(BEGIN)} BEGIN, "
            f"{doc_text.count(END)} END) -- refusing to guess where the table lives"
        )
    start = doc_text.index(BEGIN)
    stop = doc_text.index(END) + len(END)
    if stop <= start:
        raise ManifestError("generated gate-matrix END marker precedes BEGIN")
    return doc_text[:start] + region + doc_text[stop:]


def generate(gates_path: Path, doc_path: Path) -> str:
    """The full doc text as it should be, rendered from the manifest."""
    if not doc_path.is_file():
        raise ManifestError(f"doc not found: {doc_path}")
    region = render_region(load_gates(gates_path))
    return splice(doc_path.read_text(encoding="utf-8"), region)


def run_check(gates_path: Path, doc_path: Path) -> int:
    expected = generate(gates_path, doc_path)
    again = generate(gates_path, doc_path)
    if expected != again:
        print("generate-ci-gate-matrix: non-deterministic render -- refusing", file=sys.stderr)
        return 2
    actual = doc_path.read_text(encoding="utf-8")
    if actual == expected:
        gates = load_gates(gates_path)
        print(f"generate-ci-gate-matrix: gate matrix current ({len(gates)} gates)")
        return 0
    print(
        "generate-ci-gate-matrix: DRIFT -- docs/operations/ci-pipeline.md gate "
        "matrix does not match scripts/gates.json.\n"
        "Fix: python3.12 scripts/dev/generate-ci-gate-matrix.py  (then commit the doc)",
        file=sys.stderr,
    )
    exp_lines, act_lines = expected.splitlines(), actual.splitlines()
    shown = 0
    for i in range(max(len(exp_lines), len(act_lines))):
        e = exp_lines[i] if i < len(exp_lines) else "<missing>"
        a = act_lines[i] if i < len(act_lines) else "<missing>"
        if e != a:
            print(f"  line {i + 1}:\n    doc:      {a}\n    expected: {e}", file=sys.stderr)
            shown += 1
            if shown >= 5:
                break
    return 1


def run_write(gates_path: Path, doc_path: Path) -> int:
    new_text = generate(gates_path, doc_path)
    if doc_path.read_text(encoding="utf-8") == new_text:
        print("generate-ci-gate-matrix: already current, nothing written")
        return 0
    doc_path.write_text(new_text, encoding="utf-8")
    print(f"generate-ci-gate-matrix: rewrote gate matrix in {doc_path}")
    return 0


def self_test() -> int:
    failures: list[str] = []

    def check(label: str, got, want) -> None:
        if got != want:
            failures.append(f"{label}: got {got!r}, want {want!r}")

    def fixture(gates: list[dict]) -> tuple[Path, Path]:
        tmp = Path(tempfile.mkdtemp(prefix="gate-matrix-selftest-"))
        gates_path, doc_path = tmp / "gates.json", tmp / "ci-pipeline.md"
        gates_path.write_text(
            json.dumps({"schema_version": 1, "gates": gates}), encoding="utf-8"
        )
        doc_path.write_text(
            f"# Doc\n\n## Pre-Merge Validation Gates\n\n{BEGIN}\nstale\n{END}\n\n## Next\n",
            encoding="utf-8",
        )
        return gates_path, doc_path

    sample = [
        {"id": "alpha", "label": "Alpha gate", "status": "required",
         "runners": {"check.sh": ["alpha step", "alpha self-test"]},
         "ci": {"workflow": "dev-ci.yml", "job": "static-gates"}},
        {"id": "beta", "label": "Beta | pipe `tick`", "status": "advisory",
         "runners": {"check:all": ["beta"]}},
        {"id": "gamma", "label": "Gamma", "status": "retired"},
    ]
    gates_path, doc_path = fixture(sample)

    # Write, then --check is green and a second write is a no-op.
    check("write rc", run_write(gates_path, doc_path), 0)
    check("check green after write", run_check(gates_path, doc_path), 0)
    check("rewrite no-op rc", run_write(gates_path, doc_path), 0)
    text = doc_path.read_text(encoding="utf-8")
    check("all gates rendered", all(f"`{g['id']}`" in text for g in sample), True)
    check("pipe escaped", "Beta \\| pipe 'tick'" in text, True)
    check("summary counts", "3 gates" in text and "1 name a CI job" in text, True)
    beta_row = next(l for l in text.splitlines() if "`beta`" in l)
    # Not split("|"): the escaped \| in the label is a literal pipe in
    # the cell, and a naive split grades the fixture, not the row.
    check("no-ci row claims no job", "| — | Advisory |" in beta_row, True)
    check("narrative outside markers preserved", text.startswith("# Doc\n"), True)
    check("trailing section preserved", text.rstrip().endswith("## Next"), True)

    # Planted drift in the doc: --check must go red, write must repair.
    doc_path.write_text(text.replace("Alpha gate", "Alpha gait"), encoding="utf-8")
    check("planted doc drift red", run_check(gates_path, doc_path), 1)
    check("write repairs drift", run_write(gates_path, doc_path), 0)
    check("check green after repair", run_check(gates_path, doc_path), 0)

    # Planted drift in the manifest: a new gate makes the doc stale.
    grown = sample + [{"id": "delta", "label": "Delta", "status": "required",
                       "ci": {"workflow": "dev-ci.yml", "job": "website"}}]
    gates_path.write_text(
        json.dumps({"schema_version": 1, "gates": grown}), encoding="utf-8"
    )
    check("planted manifest drift red", run_check(gates_path, doc_path), 1)

    # Fail-closed shapes: exit-2 class, never a vacuous green.
    for label, bad in [
        ("duplicate id", sample + [dict(sample[0])]),
        ("unknown status", [{"id": "x", "label": "X", "status": "blocking"}]),
        ("retired with ci", [{"id": "x", "label": "X", "status": "retired",
                              "ci": {"workflow": "dev-ci.yml", "job": "website"}}]),
        ("runners not lists", [{"id": "x", "label": "X", "status": "required",
                                "runners": {"check.sh": "x step"}}]),
        ("empty gates", []),
    ]:
        gp, dp = fixture(bad)
        try:
            generate(gp, dp)
            failures.append(f"{label}: generate did not refuse")
        except ManifestError:
            pass

    # Missing markers refuse rather than appending a table somewhere.
    gp, dp = fixture(sample)
    dp.write_text("# Doc with no markers\n", encoding="utf-8")
    try:
        generate(gp, dp)
        failures.append("missing markers: generate did not refuse")
    except ManifestError:
        pass

    # Determinism: same manifest, byte-identical region.
    check("deterministic render", render_region(sample), render_region(sample))

    if failures:
        for f in failures:
            print(f"self-test FAIL: {f}", file=sys.stderr)
        return 1
    print("generate-ci-gate-matrix self-test: ok (write/check/drift/refusals)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Generate the ci-pipeline.md gate matrix from scripts/gates.json"
    )
    parser.add_argument("--check", action="store_true",
                        help="drift guard: exit 1 if the doc region is stale, write nothing")
    parser.add_argument("--self-test", action="store_true",
                        help="run the planted-drift/refusal self-test")
    parser.add_argument("--gates", type=Path, default=DEFAULT_GATES,
                        help="manifest path (default: scripts/gates.json)")
    parser.add_argument("--doc", type=Path, default=DEFAULT_DOC,
                        help="doc path (default: docs/operations/ci-pipeline.md)")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    try:
        if args.check:
            return run_check(args.gates, args.doc)
        return run_write(args.gates, args.doc)
    except ManifestError as e:
        print(f"generate-ci-gate-matrix: error: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
