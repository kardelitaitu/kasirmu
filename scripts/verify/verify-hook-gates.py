#!/usr/bin/env python3
"""scripts/verify/verify-hook-gates.py -- hook gate list parity.

WHY
===
Three hand-written surfaces list the gates the git hooks run, and they
must agree with the `hooks` metadata in `scripts/gates.json` (rendered
to `scripts/hook-gates.generated.json` by
`scripts/dev/generate-hook-gates.py`):

  1. `.githooks/pre-commit` -- the `# -- Section --` headers in order,
     plus the checks folded into a section under a
     `# <label> (folded ...)` / `# <label> (same fold ...)` comment
     (records index, docs index, journal rotation warning);
  2. `scripts/run-pre-push.py` -- Tier 0 `static_gates` labels and the
     Tier 1 task labels, parsed from the AST (anchored on the
     `static_gates` assignment, the `("Tier 1: <area>", <label>, ...)`
     tuples in `main()`, and the label construction in
     `plan_fmt_tasks()`), never by grepping label text, so a comment or
     a self-test fixture mentioning a label cannot satisfy the check;
  3. the skip notice in `.githooks/pre-push` -- the Tier 0 / Tier 1
     name lists printed when nothing was checked. This copy had already
     drifted when the metadata landed (`secret debug` ran in Tier 0 but
     was not named), which is the failure this checker exists to make
     impossible to ship silently: an unverified push must not understate
     what it skipped.

Drift is reported in both directions -- a hook surface naming a gate the
manifest does not declare, and the manifest declaring a gate no surface
names -- with order graded as well as membership, because the lists are
read as sequences. Adding a Tier 0 gate is a `gates.json` `hooks` edit
plus regeneration; until the hook surfaces catch up, this checker names
the gap instead of passing over it.

USAGE
=====
    python3.12 scripts/verify/verify-hook-gates.py              # exit 1 on drift
    python3.12 scripts/verify/verify-hook-gates.py --report-only
    python3.12 scripts/verify/verify-hook-gates.py --self-test
    python3.12 scripts/verify/verify-hook-gates.py --root PATH  # fixture tree

EXIT CODES
==========
  * 0  parity (or --report-only, which prints drift but never fails)
  * 1  drift between the manifest/generated lists and a hook surface
  * 2  a surface is missing or unparseable (fail closed: a checker that
       cannot read a list must never certify it)
"""

from __future__ import annotations

import argparse
import ast
import importlib.util
import json
import re
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
GENERATOR_PATH = ROOT / "scripts" / "dev" / "generate-hook-gates.py"


class SurfaceError(Exception):
    """A hook surface is missing/unparseable: caller exits 2, never 0."""


def _load_generator():
    spec = importlib.util.spec_from_file_location("generate_hook_gates", GENERATOR_PATH)
    if spec is None or spec.loader is None:
        raise SurfaceError(f"cannot load generator at {GENERATOR_PATH}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


# ── Surface parsers ─────────────────────────────────────────────────────────

SECTION_RE = re.compile(r"^# ── (.+?) ─+\s*$", re.M)
FOLDED_RE = re.compile(r"^# (.+?) \((?:folded|same fold)\b", re.M)


def parse_pre_commit(text: str) -> tuple[list[str], list[str]]:
    """(section headers, folded labels) in hook order."""
    sections = SECTION_RE.findall(text)
    if not sections:
        raise SurfaceError(
            ".githooks/pre-commit: no '# -- Section --' headers found -- "
            "refusing to certify an unparseable hook"
        )
    return sections, FOLDED_RE.findall(text)


def _const_str(node: ast.AST) -> str | None:
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        return node.value
    return None


def _resolve_label(node: ast.AST, constants: dict[str, str]) -> str | None:
    """A string constant, or a Name bound to a module-level string constant."""
    value = _const_str(node)
    if value is not None:
        return value
    if isinstance(node, ast.Name):
        return constants.get(node.id)
    return None


def _module_surface(
    tree: ast.Module,
) -> tuple[dict[str, str], dict[str, ast.FunctionDef]]:
    """Module-level string constants and function definitions, by name."""
    constants: dict[str, str] = {}
    functions: dict[str, ast.FunctionDef] = {}
    for node in tree.body:
        if isinstance(node, ast.Assign) and len(node.targets) == 1:
            name = node.targets[0]
            value = _const_str(node.value)
            if isinstance(name, ast.Name) and value is not None:
                constants[name.id] = value
        elif isinstance(node, ast.FunctionDef):
            functions[node.name] = node
    return constants, functions


def _is_static_gates_assign(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.Assign)
        and len(node.targets) == 1
        and isinstance(node.targets[0], ast.Name)
        and node.targets[0].id == "static_gates"
    )


def _static_gate_labels(
    node: ast.Assign, constants: dict[str, str]
) -> list[str]:
    """Tier 0 labels from the `static_gates = [(label, cmd), ...]` assignment."""
    if not isinstance(node.value, ast.List) or not node.value.elts:
        raise SurfaceError(
            "scripts/run-pre-push.py: static_gates is not a non-empty list"
        )
    labels: list[str] = []
    for elt in node.value.elts:
        if not isinstance(elt, ast.Tuple) or not elt.elts:
            raise SurfaceError(
                "scripts/run-pre-push.py: static_gates entry is not a "
                f"(label, cmd) tuple at line {elt.lineno}"
            )
        label = _resolve_label(elt.elts[0], constants)
        if label is None:
            raise SurfaceError(
                "scripts/run-pre-push.py: static_gates label at line "
                f"{elt.lineno} is not a string constant"
            )
        labels.append(label)
    return labels


def _tier1_row(
    node: ast.Tuple, constants: dict[str, str]
) -> tuple[int, int, str, str] | None:
    """(line, column, area, label) for a Tier 1 tuple, else None."""
    if len(node.elts) < 2:
        return None
    tier = _const_str(node.elts[0])
    if tier is None or not tier.startswith("Tier 1: "):
        return None
    label = _resolve_label(node.elts[1], constants)
    if label is None:
        raise SurfaceError(
            "scripts/run-pre-push.py: Tier 1 label at line "
            f"{node.lineno} is not a resolvable string constant"
        )
    return (node.lineno, node.col_offset, tier[8:], label)


def _main_tiers(
    main_fn: ast.FunctionDef, constants: dict[str, str]
) -> tuple[list[str], list[tuple[str, str]]]:
    """Tier 0 labels and ordered Tier 1 (area, label) rows from main()."""
    tier0: list[str] | None = None
    tier1: list[tuple[int, int, str, str]] = []
    for walked in ast.walk(main_fn):
        if isinstance(walked, ast.Assign) and _is_static_gates_assign(walked):
            tier0 = _static_gate_labels(walked, constants)
        elif isinstance(walked, ast.Tuple):
            row = _tier1_row(walked, constants)
            if row is not None:
                tier1.append(row)
    if tier0 is None:
        raise SurfaceError(
            "scripts/run-pre-push.py: no static_gates assignment in main() -- "
            "shape moved, refusing to guess the Tier 0 list"
        )
    if not tier1:
        raise SurfaceError(
            "scripts/run-pre-push.py: no Tier 1 task tuples in main() -- shape moved"
        )
    tier1_rows = [(area, label) for _l, _c, area, label in sorted(tier1)]
    return tier0, tier1_rows


def _is_label_assign(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.Assign)
        and len(node.targets) == 1
        and isinstance(node.targets[0], ast.Name)
        and node.targets[0].id == "label"
    )


def _is_label_augassign(node: ast.AST) -> bool:
    return (
        isinstance(node, ast.AugAssign)
        and isinstance(node.target, ast.Name)
        and node.target.id == "label"
    )


def _advisory_label(node: ast.AST, constants: dict[str, str]) -> str | None:
    """The constant label of a Tier 1 tuple, else None.

    The enforcing tuple's label is the local `label` variable
    (unresolvable here by design); only the advisory tuple resolves
    to a constant.
    """
    if not isinstance(node, ast.Tuple) or len(node.elts) < 2:
        return None
    tier = _const_str(node.elts[0])
    if tier is None or not tier.startswith("Tier 1: "):
        return None
    return _resolve_label(node.elts[1], constants)


def _fmt_rows(
    fmt_fn: ast.FunctionDef, constants: dict[str, str]
) -> list[tuple[str, str]]:
    """The two Rust fmt rows plan_fmt_tasks() contributes, in hook order."""
    prefix = suffix = None
    advisory_label = None
    for fmt_node in ast.walk(fmt_fn):
        if isinstance(fmt_node, ast.Assign) and _is_label_assign(fmt_node):
            prefix = _const_str(fmt_node.value)
        elif isinstance(fmt_node, ast.AugAssign) and _is_label_augassign(fmt_node):
            value = _const_str(fmt_node.value)
            if value is not None:
                suffix = value  # the closing ")" after the chunk f-string
        else:
            resolved = _advisory_label(fmt_node, constants)
            if resolved is not None:
                advisory_label = resolved
    if prefix is None or suffix is None or advisory_label is None:
        raise SurfaceError(
            "scripts/run-pre-push.py: plan_fmt_tasks() label construction "
            "not recognised (prefix/suffix/advisory) -- shape moved"
        )
    return [("Rust", prefix + suffix), ("Rust", advisory_label)]


def parse_run_pre_push(text: str) -> tuple[list[str], list[tuple[str, str]]]:
    """(Tier 0 labels, [(Tier 1 area, label)]) from the AST.

    Anchors, all fail-closed if the shape moves:
      * module-level string constants (ADVISORY_FMT_LABEL) resolve Name
        labels;
      * `static_gates = [(label, cmd), ...]` inside main() is Tier 0;
      * `("Tier 1: <area>", label, ...)` tuples inside main() are the
        routed Tier 1 tasks, in source order (self_test() tuples are
        outside main() and never counted);
      * plan_fmt_tasks() builds the diff-scoped rustfmt label as
        `label = "rustfmt --check (diff"` + an optional chunk suffix +
        `label += ")"`; the canonical label is prefix + suffix, the
        chunk number being runtime decoration. Its advisory tuple
        contributes the workspace-format label. Both splice after the
        main() Rust tasks, which is where the hook runs them.
    """
    try:
        tree = ast.parse(text)
    except SyntaxError as e:
        raise SurfaceError(f"scripts/run-pre-push.py does not parse: {e}")
    constants, functions = _module_surface(tree)
    main_fn = functions.get("main")
    if main_fn is None:
        raise SurfaceError("scripts/run-pre-push.py: no main() -- shape moved")
    tier0, tier1_rows = _main_tiers(main_fn, constants)
    fmt_fn = functions.get("plan_fmt_tasks")
    if fmt_fn is None:
        raise SurfaceError("scripts/run-pre-push.py: no plan_fmt_tasks() -- shape moved")
    fmt_rows = _fmt_rows(fmt_fn, constants)
    # Splice after the last main() Rust task: cargo check is created in
    # main(), the fmt tasks are planned immediately after it.
    last_rust = max(
        (i for i, (area, _l) in enumerate(tier1_rows) if area == "Rust"),
        default=len(tier1_rows) - 1,
    )
    tier1_rows[last_rust + 1:last_rust + 1] = fmt_rows
    return tier0, tier1_rows


ECHO_RE = re.compile(r'^\s*echo "(pre-push:.*)"\s*$')
NOTICE_GROUP_RE = re.compile(
    r"^pre-push:\s+- Tier ([01]): (\S+)\s+-- (?:every static gate: )?(.*)$"
)
NOTICE_CONT_RE = re.compile(r"^pre-push:\s{10,}(\S.*)$")


def _echoed_notice_lines(text: str) -> list[str]:
    """The `echo "pre-push: ..."` lines inside skip_notice()."""
    lines = text.splitlines()
    start = next(
        (i for i, line in enumerate(lines) if line.startswith("skip_notice()")),
        None,
    )
    if start is None:
        raise SurfaceError(".githooks/pre-push: no skip_notice() -- shape moved")
    echoed: list[str] = []
    for line in lines[start + 1:]:
        if line == "}":
            break
        match = ECHO_RE.match(line)
        if match:
            echoed.append(match.group(1))
    if not echoed:
        raise SurfaceError(".githooks/pre-push: skip_notice() echoes nothing")
    return echoed


def _notice_groups(echoed: list[str]) -> list[tuple[int, str, str]]:
    """[(tier, area, body)] with continuation lines folded into their group."""
    groups: list[tuple[int, str, str]] = []
    for line in echoed:
        group = NOTICE_GROUP_RE.match(line)
        if group:
            groups.append((int(group.group(1)), group.group(2), group.group(3)))
            continue
        cont = NOTICE_CONT_RE.match(line)
        if cont and groups:
            tier, area, body = groups[-1]
            groups[-1] = (tier, area, body + " " + cont.group(1))
    if not groups:
        raise SurfaceError(
            ".githooks/pre-push: skip_notice() names no Tier 0/Tier 1 lists"
        )
    return groups


def _split_notice_names(body: str, expected: list[str]) -> list[str]:
    """Names in one notice group, matched greedily against the vocabulary."""
    fragments = [f.strip() for f in body.split(", ")] if body.strip() else []
    names: list[str] = []
    i = 0
    while i < len(fragments):
        for k in range(len(fragments) - i, 0, -1):
            candidate = ", ".join(fragments[i:i + k])
            if candidate in expected:
                names.append(candidate)
                i += k
                break
        else:
            names.append(fragments[i])
            i += 1
    return names


def parse_skip_notice(
    text: str, vocabulary: dict[tuple[int, str], list[str]]
) -> list[tuple[int, str, list[str]]]:
    """[(tier, area, [names])] from skip_notice() in .githooks/pre-push.

    Names are matched greedily against the expected vocabulary for the
    group because a legitimate name can contain ", " itself
    (`cargo fmt --all --check (workspace, advisory)`); a fragment that
    matches no expected name is returned as-is so the comparison names
    it as drift instead of silently absorbing it.
    """
    parsed: list[tuple[int, str, list[str]]] = []
    for tier, area, body in _notice_groups(_echoed_notice_lines(text)):
        expected = vocabulary.get((tier, area), [])
        parsed.append((tier, area, _split_notice_names(body, expected)))
    return parsed


# ── Comparison ──────────────────────────────────────────────────────────────

def compare_list(surface: str, expected: list[str], actual: list[str]) -> list[str]:
    """Drift lines for one ordered list, both directions plus order."""
    drift: list[str] = []
    for name in expected:
        if name not in actual:
            drift.append(f"{surface}: manifest declares {name!r} but the hook does not name it")
    for name in actual:
        if name not in expected:
            drift.append(f"{surface}: hook names {name!r} but the manifest does not declare it")
    if not drift and expected != actual:
        drift.append(
            f"{surface}: same names, different order\n"
            f"    manifest: {expected}\n"
            f"    hook:     {actual}"
        )
    return drift


def _generated_drift(root: Path, expected: dict) -> list[str]:
    """Drift between the generated file on disk and the manifest rendering."""
    generated_path = root / "scripts" / "hook-gates.generated.json"
    if not generated_path.is_file():
        return [
            "generated: scripts/hook-gates.generated.json is missing -- "
            "run scripts/dev/generate-hook-gates.py"
        ]
    try:
        actual_generated = json.loads(generated_path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as e:
        raise SurfaceError(f"scripts/hook-gates.generated.json invalid JSON: {e}")
    if actual_generated == expected:
        return []
    return [
        "generated: scripts/hook-gates.generated.json does not match "
        "the hooks metadata in scripts/gates.json -- run "
        "scripts/dev/generate-hook-gates.py"
    ]


def _read_surface(root: Path, rel: str) -> str:
    path = root / rel
    if not path.is_file():
        raise SurfaceError(f"{rel} not found under {root}")
    return path.read_text(encoding="utf-8")


def _pre_commit_drift(root: Path, expected: dict) -> list[str]:
    sections, folded = parse_pre_commit(_read_surface(root, ".githooks/pre-commit"))
    drift = compare_list(
        "pre-commit sections",
        [s["section"] for s in expected["pre_commit"]["sections"]],
        sections,
    )
    drift += compare_list(
        "pre-commit folded checks",
        [
            gate["folded_label"]
            for section in expected["pre_commit"]["sections"]
            for gate in section["gates"]
            if "folded_label" in gate
        ],
        folded,
    )
    return drift


def _pre_push_drift(root: Path, expected: dict) -> list[str]:
    tier0_actual, tier1_actual = parse_run_pre_push(
        _read_surface(root, "scripts/run-pre-push.py")
    )
    drift = compare_list(
        "pre-push tier 0 (run-pre-push.py)",
        [row["label"] for row in expected["pre_push"]["tier0"]],
        tier0_actual,
    )
    drift += compare_list(
        "pre-push tier 1 (run-pre-push.py)",
        [f"{row['area']}: {row['label']}" for row in expected["pre_push"]["tier1"]],
        [f"{area}: {label}" for area, label in tier1_actual],
    )
    return drift


def _notice_vocabulary(
    expected: dict,
) -> tuple[dict[tuple[int, str], list[str]], list[tuple[int, str]]]:
    """Skip-label vocabulary per (tier, area), and the groups in hook order."""
    vocabulary: dict[tuple[int, str], list[str]] = {
        (0, "static"): [row["skip_label"] for row in expected["pre_push"]["tier0"]]
    }
    expected_groups: list[tuple[int, str]] = [(0, "static")]
    for row in expected["pre_push"]["tier1"]:
        key = (1, row["area"])
        if key not in vocabulary:
            vocabulary[key] = []
            expected_groups.append(key)
        vocabulary[key].append(row["skip_label"])
    return vocabulary, expected_groups


def _skip_notice_drift(root: Path, expected: dict) -> list[str]:
    vocabulary, expected_groups = _notice_vocabulary(expected)
    notice = parse_skip_notice(_read_surface(root, ".githooks/pre-push"), vocabulary)
    drift = compare_list(
        "pre-push skip-notice groups",
        [f"Tier {tier}: {area}" for tier, area in expected_groups],
        [f"Tier {tier}: {area}" for tier, area, _names in notice],
    )
    for tier, area, names in notice:
        drift += compare_list(
            f"pre-push skip notice Tier {tier} {area}",
            vocabulary.get((tier, area), []),
            names,
        )
    return drift


def check(root: Path) -> list[str]:
    """All drift between the manifest and the hook surfaces under root."""
    generator = _load_generator()
    gates_path = root / "scripts" / "gates.json"
    try:
        gates = generator.load_gates(gates_path)
    except generator.ManifestError as e:
        raise SurfaceError(str(e))
    expected = generator.render(gates)
    drift = _generated_drift(root, expected)
    drift += _pre_commit_drift(root, expected)
    drift += _pre_push_drift(root, expected)
    drift += _skip_notice_drift(root, expected)
    return drift


# ── Self-test ───────────────────────────────────────────────────────────────

def _fixture_tree() -> Path:
    """A minimal tree whose three surfaces agree with its manifest."""
    generator = _load_generator()
    root = Path(tempfile.mkdtemp(prefix="hook-gates-verify-selftest-"))
    (root / "scripts").mkdir()
    (root / ".githooks").mkdir()
    gates = [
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
         ]},
        {"id": "gamma", "label": "Gamma gate", "status": "required",
         "hooks": [
             {"surface": "pre-commit", "section": "Gamma section", "order": 3},
             {"surface": "pre-push", "tier": 1, "area": "Rust", "order": 1,
              "label": "cargo check --workspace"},
         ]},
        {"id": "fmt", "label": "Fmt gate", "status": "required",
         "hooks": [
             {"surface": "pre-push", "tier": 1, "area": "Rust", "order": 2,
              "label": "rustfmt --check (diff)"},
             {"surface": "pre-push", "tier": 1, "area": "Rust", "order": 3,
              "label": "cargo fmt --all --check (workspace, advisory)",
              "advisory": True},
         ]},
        {"id": "delta", "label": "Delta gate", "status": "required",
         "hooks": [
             {"surface": "pre-push", "tier": 1, "area": "UI", "order": 4,
              "label": "ui typecheck"},
         ]},
    ]
    (root / "scripts" / "gates.json").write_text(
        json.dumps({"schema_version": 1, "gates": gates}), encoding="utf-8"
    )
    rendered = generator.render(gates)
    (root / "scripts" / "hook-gates.generated.json").write_text(
        generator.render_text(gates), encoding="utf-8"
    )
    (root / ".githooks" / "pre-commit").write_text(
        "#!/bin/bash\n"
        "# ── Alpha section ───────────────────────────────────────\n"
        "# Generated beta index (folded into the section above):\n"
        "true\n"
        "# ── Gamma section ───────────────────────────────────────\n"
        "true\n",
        encoding="utf-8",
    )
    (root / "scripts" / "run-pre-push.py").write_text(
        'ADVISORY_FMT_LABEL = "cargo fmt --all --check (workspace, advisory)"\n'
        "\n"
        "def plan_fmt_tasks(changed_rs, rustfmt, cargo, repo_root, chunk=25):\n"
        "    enforcing = []\n"
        "    for start in range(0, len(changed_rs), chunk):\n"
        '        label = "rustfmt --check (diff"\n'
        "        if len(changed_rs) > chunk:\n"
        '            label += f" {start // chunk + 1}"\n'
        '        label += ")"\n'
        '        enforcing.append(("Tier 1: Rust", label, [], repo_root))\n'
        '    advisory = [("Tier 1: Rust", ADVISORY_FMT_LABEL, [], repo_root)]\n'
        "    return enforcing, advisory\n"
        "\n"
        "def main():\n"
        "    static_gates = [\n"
        '        ("verify-alpha", ["py", "a.py"]),\n'
        '        ("beta --dry-run", ["py", "b.py", "--dry-run"]),\n'
        "    ]\n"
        "    tasks = []\n"
        "    rust_check = [\n"
        '        ("Tier 1: Rust", "cargo check --workspace", ["cargo"], "."),\n'
        "    ]\n"
        "    ui_tasks = [\n"
        '        ("Tier 1: UI", "ui typecheck", ["npm"], "ui"),\n'
        "    ]\n"
        "    return tasks\n",
        encoding="utf-8",
    )
    notice = "\n".join(
        f'        echo "{line}"' for line in rendered["skip_notice"]["lines"]
    )
    (root / ".githooks" / "pre-push").write_text(
        "#!/bin/bash\n"
        "skip_notice() {\n"
        "    {\n"
        f"{notice}\n"
        "    } >&2\n"
        "    exit 0\n"
        "}\n",
        encoding="utf-8",
    )
    return root


def _expect_drift(
    failures: list[str], label: str, root: Path, want_drift: bool, needle: str = ""
) -> None:
    try:
        drift = check(root)
    except SurfaceError as e:
        failures.append(f"{label}: unexpected SurfaceError: {e}")
        return
    if want_drift and not drift:
        failures.append(f"{label}: planted drift was not caught")
    elif want_drift and needle and not any(needle in d for d in drift):
        failures.append(f"{label}: drift does not name {needle!r}: {drift}")
    elif not want_drift and drift:
        failures.append(f"{label}: expected parity, got drift: {drift}")


def _mutate_fixture(root: Path, rel: str, old: str, new: str) -> None:
    path = root / rel
    text = path.read_text(encoding="utf-8")
    if old not in text:
        raise AssertionError(f"fixture mutation anchor missing: {old!r} in {rel}")
    path.write_text(text.replace(old, new, 1), encoding="utf-8")


def _mutation_cases() -> list[tuple[str, str, str, str, str]]:
    """(label, file, old, new, needle) planted drifts, each must go red."""
    return [
        ("renamed tier 0 label in run-pre-push.py",
         "scripts/run-pre-push.py", '"verify-alpha"', '"verify-alpah"',
         "verify-alpah"),
        ("extra tier 0 gate in run-pre-push.py (unmerged-branch shape)",
         "scripts/run-pre-push.py",
         '        ("beta --dry-run", ["py", "b.py", "--dry-run"]),',
         '        ("beta --dry-run", ["py", "b.py", "--dry-run"]),\n'
         '        ("path:line citations", ["py", "c.py"]),',
         "path:line citations"),
        ("tier 0 reorder in run-pre-push.py",
         "scripts/run-pre-push.py",
         '        ("verify-alpha", ["py", "a.py"]),\n'
         '        ("beta --dry-run", ["py", "b.py", "--dry-run"]),',
         '        ("beta --dry-run", ["py", "b.py", "--dry-run"]),\n'
         '        ("verify-alpha", ["py", "a.py"]),',
         "different order"),
        ("gate dropped from skip notice",
         ".githooks/pre-push", "verify-alpha, beta", "verify-alpha",
         "'beta'"),
        ("gate renamed in skip notice",
         ".githooks/pre-push", "ui typecheck", "ui type-check",
         "ui type-check"),
        ("section header renamed in pre-commit",
         ".githooks/pre-commit", "Gamma section", "Gamma sectoin",
         "Gamma sectoin"),
        ("folded check comment dropped",
         ".githooks/pre-commit",
         "# Generated beta index (folded into the section above):",
         "# beta index:",
         "Generated beta index"),
        ("generated file stale",
         "scripts/hook-gates.generated.json", "verify-alpha", "verify-alpah",
         "does not match"),
        ("tier 1 label renamed in run-pre-push.py",
         "scripts/run-pre-push.py", '"ui typecheck"', '"ui type-check"',
         "ui type-check"),
    ]

def _refusal_cases(failures: list[str]) -> None:
    """Fail-closed shapes: exit-2 class, never a vacuous green."""
    root = _fixture_tree()
    (root / ".githooks" / "pre-commit").write_text("#!/bin/bash\ntrue\n", encoding="utf-8")
    try:
        check(root)
        failures.append("headerless pre-commit: check did not refuse")
    except SurfaceError:
        pass

    root = _fixture_tree()
    _mutate_fixture(root, "scripts/run-pre-push.py", "static_gates = [", "gates = [")
    try:
        check(root)
        failures.append("missing static_gates: check did not refuse")
    except SurfaceError:
        pass


def self_test() -> int:
    failures: list[str] = []

    # Corrected fixture passes.
    _expect_drift(failures, "clean fixture", _fixture_tree(), False)

    # Each planted mutation must go red naming the drift; a fresh clean
    # tree (the restore) is green again.
    cases = _mutation_cases()
    for label, rel, old, new, needle in cases:
        root = _fixture_tree()
        _mutate_fixture(root, rel, old, new)
        _expect_drift(failures, label, root, True, needle)
        _expect_drift(failures, label + " (restored)", _fixture_tree(), False)

    _refusal_cases(failures)

    if failures:
        for f in failures:
            print(f"self-test FAIL: {f}", file=sys.stderr)
        return 1
    print(
        "verify-hook-gates self-test: ok "
        f"(clean fixture green, {len(cases)} planted drifts red, refusals)"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Grade the hook gate lists against scripts/gates.json"
    )
    parser.add_argument("--self-test", action="store_true",
                        help="run the planted-drift/refusal self-test")
    parser.add_argument("--report-only", action="store_true",
                        help="print drift but exit 0 (for wiring before the surfaces catch up)")
    parser.add_argument("--root", type=Path, default=ROOT,
                        help="tree to grade (default: this repo)")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    try:
        drift = check(args.root)
    except SurfaceError as e:
        print(f"verify-hook-gates: error: {e}", file=sys.stderr)
        return 2
    if drift:
        print(
            f"verify-hook-gates: {len(drift)} drift item(s) between "
            "scripts/gates.json hooks metadata and the hook surfaces:",
            file=sys.stderr,
        )
        for item in drift:
            print(f"  - {item}", file=sys.stderr)
        print(
            "Fix: edit the hooks metadata in scripts/gates.json and re-run "
            "scripts/dev/generate-hook-gates.py, or bring the named hook "
            "surface in line with the generated lists.",
            file=sys.stderr,
        )
        return 0 if args.report_only else 1
    print(
        "verify-hook-gates: hook gate lists in parity "
        "(pre-commit sections/folded, pre-push tier 0/tier 1, skip notice)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
