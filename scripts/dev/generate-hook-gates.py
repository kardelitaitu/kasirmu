#!/usr/bin/env python3
"""scripts/dev/generate-hook-gates.py -- generate the hook gate lists.

WHY
===
The git hooks hand-list their gates in three places that must agree:
`.githooks/pre-commit` (nine `# -- Section --` headers, with the
records/docs index checks and the journal rotation warning folded into
the PG-drift section), `scripts/run-pre-push.py` (Tier 0 `static_gates`
plus the path-routed Tier 1 tasks), and the skip notice inside
`.githooks/pre-push`, which re-lists both tiers for the
nothing-was-checked path. The third copy had already drifted when this
generator landed: `secret debug` ran in Tier 0 but the skip notice did
not name it, so an unverified push understated what it had skipped.
`scripts/gates.json` -- already the single source of truth for gate id,
label, status, runners and CI job -- carried no hook metadata at all,
so nothing could generate or grade those lists.

WHAT THIS OWNS
==============
`scripts/hook-gates.generated.json`, rendered deterministically from the
per-gate `hooks` metadata in `scripts/gates.json`:

  * `pre_commit.sections` -- the section headers in hook order, each
    with the gate(s) that run under it (folded checks carry their
    `folded_label`, the comment the hook folds them under);
  * `pre_push.tier0` / `pre_push.tier1` -- ordered task labels exactly
    as `scripts/run-pre-push.py` spells them, with `skip_label` where
    the skip notice spells a task differently (`dedupe-ftl` for the
    `dedupe-ftl --dry-run` task);
  * `skip_notice.lines` -- the Tier 0 / Tier 1 lines of the
    `.githooks/pre-push` skip notice, ready to paste into `skip_notice()`.

Adding a hook gate is a `gates.json` edit (a `hooks` entry on the gate,
plus a roster row if the gate has none) and a re-run of this script.
`scripts/verify/verify-hook-gates.py` grades the three hand-written
surfaces against the manifest; it is red until the skip notice names
every Tier 0 gate, which is the drift this file exists to expose.

USAGE
=====
    python3.12 scripts/dev/generate-hook-gates.py           # rewrite the generated file
    python3.12 scripts/dev/generate-hook-gates.py --check   # drift guard, writes nothing
    python3.12 scripts/dev/generate-hook-gates.py --self-test

--check renders twice in-process and fails if the two renders differ
(the determinism self-proof), then compares against the committed file:
exit 0 when fresh, exit 1 with the first differing lines on drift,
exit 2 on a malformed manifest (fail closed -- a generator that cannot
parse its source must never report the lists as fresh).

`--gates PATH` / `--out PATH` point the generator at a throwaway pair so
the self-test drives the live code instead of a copy of it. Unset, both
resolve inside this repo.
"""

from __future__ import annotations

import argparse
import json
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_GATES = ROOT / "scripts" / "gates.json"
DEFAULT_OUT = ROOT / "scripts" / "hook-gates.generated.json"

VALID_STATUS = ("required", "required-on-push", "advisory", "retired")
SURFACES = ("pre-commit", "pre-push")
PRE_COMMIT_KEYS = {"surface", "section", "order", "folded_label", "mode"}
PRE_PUSH_KEYS = {"surface", "tier", "area", "order", "label", "skip_label", "advisory"}
MODES = ("blocking", "warning")

# Skip-notice layout, matching the hand-written block it replaces:
# `pre-push:     - Tier 0: static  -- every static gate: ...` with
# continuation lines indented to the list, wrapped greedily. The width
# reproduces the existing breaks; the only intended difference from the
# current hook text is the gates the hand copy had dropped.
NOTICE_PREFIX = "pre-push:     - "
NOTICE_CONTINUATION = "pre-push:" + " " * 25
NOTICE_WIDTH = 94


class ManifestError(Exception):
    """Malformed manifest: caller exits 2, never 0."""


def _is_order(value: object) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and value > 0


def _require_nonempty_str(gate_id: str, what: str, value: object) -> str:
    if not isinstance(value, str) or not value.strip():
        raise ManifestError(f"gate '{gate_id}' {what}")
    return value


def _validate_pre_commit_hook(gate_id: str, hook: dict) -> None:
    _require_nonempty_str(
        gate_id, "pre-commit hook lacks a section header string", hook.get("section")
    )
    folded = hook.get("folded_label")
    if folded is not None:
        _require_nonempty_str(
            gate_id,
            "pre-commit folded_label must be a non-empty string",
            folded,
        )
    mode = hook.get("mode", "blocking")
    if mode not in MODES:
        raise ManifestError(
            f"gate '{gate_id}' pre-commit mode {mode!r} is not one of {MODES}"
        )


def _validate_pre_push_hook(gate_id: str, hook: dict) -> None:
    tier = hook.get("tier")
    if tier not in (0, 1) or isinstance(tier, bool):
        raise ManifestError(
            f"gate '{gate_id}' pre-push tier must be 0 or 1, got {tier!r}"
        )
    area = _require_nonempty_str(
        gate_id, "pre-push hook lacks an area string", hook.get("area")
    )
    if tier == 0 and area != "static":
        raise ManifestError(
            f"gate '{gate_id}' pre-push tier 0 area must be 'static', "
            f"got {area!r} (Tier 0 is the always-run static list)"
        )
    label = _require_nonempty_str(
        gate_id, "pre-push hook lacks the exact task label", hook.get("label")
    )
    skip = hook.get("skip_label")
    if skip is not None:
        _require_nonempty_str(
            gate_id,
            "pre-push skip_label must be a non-empty string",
            skip,
        )
        if skip == label:
            raise ManifestError(
                f"gate '{gate_id}' pre-push skip_label duplicates label "
                f"{label!r} -- omit it when the spellings agree"
            )
    if not isinstance(hook.get("advisory", False), bool):
        raise ManifestError(f"gate '{gate_id}' pre-push advisory must be a boolean")


def _validate_hook(gate_id: str, hook: object) -> dict:
    if not isinstance(hook, dict):
        raise ManifestError(f"gate '{gate_id}' hooks entry is not an object: {hook!r}")
    surface = hook.get("surface")
    if surface not in SURFACES:
        raise ManifestError(
            f"gate '{gate_id}' hook has unknown surface {surface!r} "
            f"(expected one of {SURFACES})"
        )
    allowed = PRE_COMMIT_KEYS if surface == "pre-commit" else PRE_PUSH_KEYS
    unknown = set(hook) - allowed
    if unknown:
        raise ManifestError(
            f"gate '{gate_id}' {surface} hook has unknown key(s) "
            f"{sorted(unknown)} (allowed: {sorted(allowed)})"
        )
    if not _is_order(hook.get("order")):
        raise ManifestError(
            f"gate '{gate_id}' {surface} hook order must be a positive "
            f"integer, got {hook.get('order')!r}"
        )
    if surface == "pre-commit":
        _validate_pre_commit_hook(gate_id, hook)
    else:
        _validate_pre_push_hook(gate_id, hook)
    return hook


def _read_manifest(path: Path) -> list:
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
    return gates


def _validate_gate_head(gate: object, seen: set[str]) -> tuple[str, str, object]:
    """Validate id/label/status; return (id, status, hooks-or-None)."""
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
    hooks = gate.get("hooks")
    if hooks is not None:
        if status == "retired":
            raise ManifestError(
                f"gate '{gid}' is retired but carries hooks metadata -- "
                "retired asserts nothing runs"
            )
        if not isinstance(hooks, list) or not hooks:
            raise ManifestError(f"gate '{gid}' hooks must be a non-empty list")
    return gid, status, hooks


class _HookRegistry:
    """Collision state across gates: order, section and label claims.

    (surface, tier-or-None, order) must be unique: order is the only
    thing that sequences a list, so a tie would make the render depend
    on manifest position instead of declared intent.
    """

    def __init__(self) -> None:
        self.orders: dict[tuple, str] = {}
        self.sections: dict[str, str] = {}
        self.labels: dict[tuple, str] = {}
        self.count = 0

    def register(self, gid: str, hook: dict) -> None:
        _validate_hook(gid, hook)
        self.count += 1
        self._claim_order(gid, hook)
        if hook["surface"] == "pre-commit":
            self._claim_section(gid, hook)
        else:
            self._claim_label(gid, hook)

    def _claim_order(self, gid: str, hook: dict) -> None:
        tier = hook.get("tier") if hook["surface"] == "pre-push" else None
        key = (hook["surface"], tier, hook["order"])
        if key in self.orders:
            raise ManifestError(
                f"hook order collision: gates '{self.orders[key]}' and '{gid}' "
                f"both claim {hook['surface']}"
                + (f" tier {tier}" if tier is not None else "")
                + f" order {hook['order']}"
            )
        self.orders[key] = gid

    def _claim_section(self, gid: str, hook: dict) -> None:
        if "folded_label" in hook:
            return
        section = hook["section"]
        if section in self.sections:
            raise ManifestError(
                f"pre-commit section {section!r} is claimed by both "
                f"'{self.sections[section]}' and '{gid}' -- a second gate "
                "under one header must declare folded_label"
            )
        self.sections[section] = gid

    def _claim_label(self, gid: str, hook: dict) -> None:
        label_key = (hook["tier"], hook["label"])
        if label_key in self.labels:
            raise ManifestError(
                f"pre-push tier {hook['tier']} label {hook['label']!r} "
                f"is claimed by both '{self.labels[label_key]}' and '{gid}'"
            )
        self.labels[label_key] = gid


def load_gates(path: Path) -> list[dict]:
    gates = _read_manifest(path)
    seen: set[str] = set()
    registry = _HookRegistry()
    for gate in gates:
        gid, _status, hooks = _validate_gate_head(gate, seen)
        for hook in hooks or []:
            registry.register(gid, hook)
    if registry.count == 0:
        raise ManifestError(
            "gate manifest declares no hooks metadata -- refusing to "
            "generate empty hook lists (an empty render would certify "
            "hooks that run nothing)"
        )
    return gates


def hook_entries(gates: list[dict]) -> list[dict]:
    """Flat hook entries annotated with their gate id, in manifest order."""
    entries = []
    for gate in gates:
        for hook in gate.get("hooks") or []:
            entries.append({"id": gate["id"], **hook})
    return entries


def _wrap_notice(first_prefix: str, names: list[str]) -> list[str]:
    """Greedy-wrap a comma list the way the hand-written notice does."""
    lines: list[str] = []
    current = first_prefix
    for i, name in enumerate(names):
        piece = name + ("," if i < len(names) - 1 else "")
        candidate = current + piece if current.endswith((" ", ": ")) else current + " " + piece
        if len(candidate) > NOTICE_WIDTH and current.strip() not in (
            first_prefix.strip(),
            NOTICE_CONTINUATION.strip(),
        ):
            lines.append(current)
            current = NOTICE_CONTINUATION + piece
        else:
            current = candidate
    lines.append(current)
    return lines


def _render_sections(entries: list[dict]) -> list[dict]:
    pre_commit = sorted(
        (e for e in entries if e["surface"] == "pre-commit"),
        key=lambda e: e["order"],
    )
    sections: list[dict] = []
    for entry in pre_commit:
        if not sections or sections[-1]["section"] != entry["section"]:
            sections.append({"section": entry["section"], "gates": []})
        gate_row = {"id": entry["id"], "order": entry["order"]}
        if "folded_label" in entry:
            gate_row["folded_label"] = entry["folded_label"]
        if entry.get("mode", "blocking") != "blocking":
            gate_row["mode"] = entry["mode"]
        sections[-1]["gates"].append(gate_row)
    return sections


def _tier_rows(entries: list[dict], tier: int) -> list[dict]:
    rows = []
    for entry in sorted(
        (e for e in entries if e["surface"] == "pre-push" and e["tier"] == tier),
        key=lambda e: e["order"],
    ):
        row = {
            "id": entry["id"],
            "order": entry["order"],
            "area": entry["area"],
            "label": entry["label"],
            "skip_label": entry.get("skip_label", entry["label"]),
        }
        if entry.get("advisory"):
            row["advisory"] = True
        rows.append(row)
    return rows


def _notice_lines(tier0: list[dict], tier1: list[dict]) -> list[str]:
    lines = _wrap_notice(
        NOTICE_PREFIX + "Tier 0: static  -- every static gate: ",
        [row["skip_label"] for row in tier0],
    )
    areas: list[str] = []
    for row in tier1:
        if row["area"] not in areas:
            areas.append(row["area"])
    for area in areas:
        lines += _wrap_notice(
            NOTICE_PREFIX + f"Tier 1: {area:<8}-- ",
            [row["skip_label"] for row in tier1 if row["area"] == area],
        )
    return lines


def render(gates: list[dict]) -> dict:
    entries = hook_entries(gates)
    tier0, tier1 = _tier_rows(entries, 0), _tier_rows(entries, 1)
    return {
        "schema_version": 1,
        "generated_by": "scripts/dev/generate-hook-gates.py",
        "source": "scripts/gates.json (per-gate hooks metadata)",
        "_note": (
            "GENERATED -- do not hand-edit. Edit the hooks metadata in "
            "scripts/gates.json and re-run "
            "scripts/dev/generate-hook-gates.py. "
            "scripts/verify/verify-hook-gates.py grades .githooks/pre-commit, "
            "scripts/run-pre-push.py and the .githooks/pre-push skip notice "
            "against this file."
        ),
        "pre_commit": {"sections": _render_sections(entries)},
        "pre_push": {"tier0": tier0, "tier1": tier1},
        "skip_notice": {"lines": _notice_lines(tier0, tier1)},
    }


def render_text(gates: list[dict]) -> str:
    return json.dumps(render(gates), indent=2, ensure_ascii=False) + "\n"


def generate(gates_path: Path) -> str:
    return render_text(load_gates(gates_path))


def run_check(gates_path: Path, out_path: Path) -> int:
    expected = generate(gates_path)
    again = generate(gates_path)
    if expected != again:
        print("generate-hook-gates: non-deterministic render -- refusing", file=sys.stderr)
        return 2
    if not out_path.is_file():
        print(
            f"generate-hook-gates: DRIFT -- {out_path} does not exist.\n"
            "Fix: python3.12 scripts/dev/generate-hook-gates.py  (then commit it)",
            file=sys.stderr,
        )
        return 1
    actual = out_path.read_text(encoding="utf-8")
    if actual == expected:
        rendered = render(load_gates(gates_path))
        print(
            "generate-hook-gates: hook gate lists current "
            f"({len(rendered['pre_commit']['sections'])} pre-commit sections, "
            f"{len(rendered['pre_push']['tier0'])} tier 0, "
            f"{len(rendered['pre_push']['tier1'])} tier 1)"
        )
        return 0
    print(
        "generate-hook-gates: DRIFT -- scripts/hook-gates.generated.json "
        "does not match the hooks metadata in scripts/gates.json.\n"
        "Fix: python3.12 scripts/dev/generate-hook-gates.py  (then commit it)",
        file=sys.stderr,
    )
    exp_lines, act_lines = expected.splitlines(), actual.splitlines()
    shown = 0
    for i in range(max(len(exp_lines), len(act_lines))):
        e = exp_lines[i] if i < len(exp_lines) else "<missing>"
        a = act_lines[i] if i < len(act_lines) else "<missing>"
        if e != a:
            print(f"  line {i + 1}:\n    file:     {a}\n    expected: {e}", file=sys.stderr)
            shown += 1
            if shown >= 5:
                break
    return 1


def run_write(gates_path: Path, out_path: Path) -> int:
    new_text = generate(gates_path)
    if out_path.is_file() and out_path.read_text(encoding="utf-8") == new_text:
        print("generate-hook-gates: already current, nothing written")
        return 0
    out_path.write_text(new_text, encoding="utf-8")
    print(f"generate-hook-gates: rewrote {out_path}")
    return 0


def self_test() -> int:
    failures: list[str] = []

    def check(label: str, got, want) -> None:
        if got != want:
            failures.append(f"{label}: got {got!r}, want {want!r}")

    def fixture(gates: object) -> tuple[Path, Path]:
        tmp = Path(tempfile.mkdtemp(prefix="hook-gates-selftest-"))
        gates_path, out_path = tmp / "gates.json", tmp / "hook-gates.generated.json"
        gates_path.write_text(
            json.dumps({"schema_version": 1, "gates": gates}), encoding="utf-8"
        )
        return gates_path, out_path

    sample: list[dict] = [
        {"id": "alpha", "label": "Alpha gate", "status": "required",
         "hooks": [
             {"surface": "pre-commit", "section": "Alpha section", "order": 1},
             {"surface": "pre-push", "tier": 0, "area": "static", "order": 1,
              "label": "verify-alpha"},
         ]},
        {"id": "beta", "label": "Beta gate", "status": "required",
         "hooks": [
             {"surface": "pre-commit", "section": "Alpha section", "order": 2,
              "folded_label": "Generated beta index"},
             {"surface": "pre-push", "tier": 0, "area": "static", "order": 2,
              "label": "beta --dry-run", "skip_label": "beta"},
             {"surface": "pre-push", "tier": 1, "area": "Rust", "order": 1,
              "label": "cargo fmt --all --check (workspace, advisory)",
              "advisory": True},
         ]},
        {"id": "gamma", "label": "Gamma", "status": "retired"},
    ]
    gates_path, out_path = fixture(sample)

    # Write, then --check is green and a second write is a no-op.
    check("missing output is drift", run_check(gates_path, out_path), 1)
    check("write rc", run_write(gates_path, out_path), 0)
    check("check green after write", run_check(gates_path, out_path), 0)
    check("rewrite no-op rc", run_write(gates_path, out_path), 0)
    rendered = json.loads(out_path.read_text(encoding="utf-8"))
    check(
        "sections in order with folded gate",
        rendered["pre_commit"]["sections"],
        [{"section": "Alpha section",
          "gates": [{"id": "alpha", "order": 1},
                    {"id": "beta", "order": 2,
                     "folded_label": "Generated beta index"}]}],
    )
    check(
        "tier0 labels keep run/skip spellings apart",
        [(r["label"], r["skip_label"]) for r in rendered["pre_push"]["tier0"]],
        [("verify-alpha", "verify-alpha"), ("beta --dry-run", "beta")],
    )
    check(
        "skip notice names skip spellings",
        any("verify-alpha, beta" in line for line in rendered["skip_notice"]["lines"]),
        True,
    )
    check(
        "advisory flag rendered",
        rendered["pre_push"]["tier1"][0].get("advisory"),
        True,
    )

    # Planted drift in the generated file: --check red, write repairs.
    text = out_path.read_text(encoding="utf-8")
    out_path.write_text(text.replace("verify-alpha", "verify-alpah"), encoding="utf-8")
    check("planted output drift red", run_check(gates_path, out_path), 1)
    check("write repairs drift", run_write(gates_path, out_path), 0)
    check("check green after repair", run_check(gates_path, out_path), 0)

    # Planted drift in the manifest: a new Tier 0 gate stales the file --
    # this is the adding-a-gate path (gates.json edit + regenerate).
    grown = sample + [
        {"id": "delta", "label": "Delta", "status": "required",
         "hooks": [{"surface": "pre-push", "tier": 0, "area": "static",
                    "order": 3, "label": "verify-delta"}]},
    ]
    gates_path.write_text(
        json.dumps({"schema_version": 1, "gates": grown}), encoding="utf-8"
    )
    check("planted manifest drift red", run_check(gates_path, out_path), 1)
    check("regenerate after growth", run_write(gates_path, out_path), 0)
    check("check green after growth", run_check(gates_path, out_path), 0)

    # Reorder is drift too: swapping two orders must stale the file.
    swapped = json.loads(json.dumps(grown))
    swapped[0]["hooks"][1]["order"], swapped[1]["hooks"][1]["order"] = 2, 1
    gates_path.write_text(
        json.dumps({"schema_version": 1, "gates": swapped}), encoding="utf-8"
    )
    check("planted reorder red", run_check(gates_path, out_path), 1)

    # Fail-closed shapes: exit-2 class, never a vacuous green.
    def mutated(fn) -> list[dict]:
        clone = json.loads(json.dumps(sample))
        fn(clone)
        return clone

    for label, bad in [
        ("duplicate id", sample + [dict(sample[0])]),
        ("unknown status", [{"id": "x", "label": "X", "status": "blocking"}]),
        ("no hooks anywhere", [{"id": "x", "label": "X", "status": "required"}]),
        ("retired with hooks", mutated(
            lambda c: c[2].update(hooks=[{"surface": "pre-commit",
                                          "section": "S", "order": 9}]))),
        ("unknown surface", mutated(
            lambda c: c[0]["hooks"][0].update(surface="pre-merge"))),
        ("unknown hook key", mutated(
            lambda c: c[0]["hooks"][0].update(colour="blue"))),
        ("order collision", mutated(
            lambda c: c[1]["hooks"][1].update(order=1))),
        ("section claimed twice", mutated(
            lambda c: c[1]["hooks"][0].pop("folded_label"))),
        ("tier 0 non-static area", mutated(
            lambda c: c[0]["hooks"][1].update(area="Rust"))),
        ("skip_label duplicates label", mutated(
            lambda c: c[0]["hooks"][1].update(skip_label="verify-alpha"))),
        ("label claimed twice", mutated(
            lambda c: c[1]["hooks"][1].update(label="verify-alpha"))),
        ("empty gates", []),
    ]:
        gp, _op = fixture(bad)
        try:
            generate(gp)
            failures.append(f"{label}: generate did not refuse")
        except ManifestError:
            pass

    # Determinism: same manifest, byte-identical render.
    check("deterministic render", render_text(sample), render_text(sample))

    if failures:
        for f in failures:
            print(f"self-test FAIL: {f}", file=sys.stderr)
        return 1
    print("generate-hook-gates self-test: ok (write/check/drift/refusals)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Generate scripts/hook-gates.generated.json from scripts/gates.json"
    )
    parser.add_argument("--check", action="store_true",
                        help="drift guard: exit 1 if the generated file is stale, write nothing")
    parser.add_argument("--self-test", action="store_true",
                        help="run the planted-drift/refusal self-test")
    parser.add_argument("--gates", type=Path, default=DEFAULT_GATES,
                        help="manifest path (default: scripts/gates.json)")
    parser.add_argument("--out", type=Path, default=DEFAULT_OUT,
                        help="output path (default: scripts/hook-gates.generated.json)")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    try:
        if args.check:
            return run_check(args.gates, args.out)
        return run_write(args.gates, args.out)
    except ManifestError as e:
        print(f"generate-hook-gates: error: {e}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
