#!/usr/bin/env python3
"""verify-component-docs.py — every workspace component carries a README.

WHY THIS EXISTS
===============
Measured 2026-12-08: 15 of the 43 workspace members had no `README.md`, including
`crates/kasirmu-bridge` at 174 Rust files. A crate is created with two edits (this
root manifest's `[workspace.dependencies]` plus `scripts/dev/new-module.sh`) and neither
creates a README, so the gap regrows unless something fails on it.

WHAT IT ENFORCES
================
  1. every workspace member (expanded from the root `Cargo.toml` `members` globs)
     carries `README.md`;
  2. every non-Rust component in EXTRA_COMPONENTS (`apps/license-server`,
     `apps/unified`) carries one too -- the manifest globs cannot reach them
     because they have no `Cargo.toml`;
  3. an ALLOWLIST entry is only valid while the component still lacks its README.
     The moment the README lands, the entry must go in the same commit, or this
     gate reports it as stale. That is what keeps the allowlist a burndown list
     instead of a permanent exemption list.

`--map` prints the derived component map (tier, package, purpose, internal
dependencies, README status). The map is a CLAIM document whose rows must be
derived, never hand-counted: docs/architecture/codebase-map.md quotes this command.

WHY IT DOES NOT USE tomllib
===========================
`check.sh` runs this with whatever `python3` is on PATH, which on the current macOS
host is 3.9.6 (AGENTS.md section 5 documents the 3.12 requirement for other
checkers). The manifest reads here are line-shaped (section headers, `key = value`,
`description = "..."`), so a small parser keeps the gate runnable on both hosts.

EXIT CODES
    0  clean: every component documented, no stale allowlist entry
    1  findings (each is printed with its remedy)
    2  REFUSED: the root `Cargo.toml` or the workspace could not be read, or an
       unrecognised argument was passed (each flag stands alone; see Usage)

Usage, from the repo root:

    python3 scripts/verify/verify-component-docs.py
    python3 scripts/verify/verify-component-docs.py --map
    python3 scripts/verify/verify-component-docs.py --write   # regenerate the map doc
    python3 scripts/verify/verify-component-docs.py --check   # is the map doc fresh?
    python3 scripts/verify/verify-component-docs.py --strict  # allowlisted gaps count too
    python3 scripts/verify/verify-component-docs.py --self-test
"""
from __future__ import annotations

import os
import re
import sys
import tempfile
from pathlib import Path

#: Where fixtures are written when the host sets a temp variable (the r166 contract
#: shared with the other verify-*.py checkers).
TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root


ROOT = Path(__file__).resolve().parents[2]

#: Components that are not workspace members because they have no Cargo.toml
#: (`apps/unified` is Docker/Caddy glue, `apps/license-server` is Go). They are
#: still components a reader lands in, so they carry the same contract.
EXTRA_COMPONENTS = ("apps/license-server", "apps/unified")

#: Components still owed a README, with the date and the promise that removes them.
#: C2 of docs/plans/_done/done-todo-codebase-docs.md: an entry is stale once the
#: README exists, and a stale entry fails the gate.
ALLOWLIST: dict[str, str] = {}
# Every component carries a README as of 2026-12-08 (P1 complete). Adding an entry
# here is a dated decision: it must name the component AND the phase or plan that
# removes it, because a stale entry fails this very gate (docs/plans/_done/
# done-todo-codebase-docs.md C1/C2).

_SECTION_RE = re.compile(r"^\s*\[([^\]]+)\]\s*$")
_KEY_RE = re.compile(r"^\s*([A-Za-z0-9_.-]+)\s*=")
_DESC_RE = re.compile(r'^\s*description\s*=\s*"([^"]*)"')
_NAME_RE = re.compile(r'^\s*name\s*=\s*"([^"]*)"')
_MEMBER_RE = re.compile(r'^\s*"([^"]+)"\s*,?\s*$')


def _sections(text: str) -> dict[str, list[str]]:
    """Split a manifest into {section: [lines]}; `package` holds the [package] body."""
    out: dict[str, list[str]] = {}
    current = ""
    for line in text.splitlines():
        match = _SECTION_RE.match(line)
        if match:
            current = match.group(1).strip()
            out.setdefault(current, [])
        else:
            out.setdefault(current, []).append(line)
    return out


def read_manifest(path: Path) -> dict:
    """Package name, description, and dependency keys of one manifest.

    Pure except for the read. Dependency keys come from `[dependencies]` and any
    `[target.'...'.dependencies]` section; dev- and build-dependencies are left
    out on purpose -- they say nothing about the tier order a reader is looking for.
    """
    text = path.read_text(encoding="utf-8", errors="replace")
    sections = _sections(text)
    package = sections.get("package", [])
    name = ""
    description = ""
    for line in package:
        if not name and (m := _NAME_RE.match(line)):
            name = m.group(1)
        elif not description and (m := _DESC_RE.match(line)):
            description = m.group(1)
    deps: list[str] = []
    for section, lines in sections.items():
        if section == "dependencies" or section.endswith(".dependencies"):
            for line in lines:
                if m := _KEY_RE.match(line):
                    deps.append(m.group(1))
    return {"name": name, "description": description, "deps": sorted(set(deps))}


def member_dirs(root: Path) -> list[Path]:
    """Expanded workspace member directories, sorted, as paths relative to `root`.

    The patterns are read from the root manifest's `members` list, so a tier added
    there is covered here without a second list to keep in step. `exclude` dirs are
    dropped: they pin their own graph (`tools/fuzz`, `scripts/updater-compat-check`)
    and are not part of the product a reader lands in.
    """
    manifest = root / "Cargo.toml"
    text = manifest.read_text(encoding="utf-8", errors="replace")
    # `members = [...]` and `exclude = [...]` sit in the same section body, so the
    # key line above each quoted entry says which list the entry belongs to.
    members: list[str] = []
    excluded: set[str] = set()
    target: str | None = None
    for line in text.splitlines():
        if _SECTION_RE.match(line):
            target = None
            continue
        if re.match(r"^\s*members\s*=", line):
            target = "members"
            continue
        if re.match(r"^\s*exclude\s*=", line):
            target = "exclude"
            continue
        if line.strip() == "]":
            target = None
            continue
        entry = _MEMBER_RE.match(line)
        if entry and target == "members":
            members.append(entry.group(1))
        elif entry and target == "exclude":
            excluded.add(entry.group(1))

    dirs: list[Path] = []
    for pattern in members:
        for path in sorted(root.glob(pattern)):
            rel = path.relative_to(root).as_posix()
            if rel in excluded or not path.is_dir():
                continue
            dirs.append(Path(rel))
    return dirs


def tier_of(rel: str) -> str:
    """The workspace tier a component directory belongs to, for the map column."""
    if rel.startswith("crates/"):
        return "crates"
    if rel.startswith("platform/"):
        return "platform"
    if rel.startswith("modules/"):
        return "modules"
    if rel.startswith("apps/"):
        return "apps"
    return "foundation" if rel == "foundation" else "other"


def components(root: Path) -> list[dict]:
    """Every component with its manifest facts and README state, sorted by path."""
    rows: list[dict] = []
    names: set[str] = set()
    for rel in member_dirs(root):
        manifest = root / rel / "Cargo.toml"
        facts = read_manifest(manifest) if manifest.is_file() else {"name": rel.as_posix(), "description": "", "deps": []}
        names.add(facts["name"])
        rows.append({
            "path": rel.as_posix(),
            "tier": tier_of(rel.as_posix()),
            "name": facts["name"],
            "description": facts["description"],
            "deps": facts["deps"],
        })
    for rel in EXTRA_COMPONENTS:
        if not (root / rel).is_dir():
            continue
        rows.append({"path": rel, "tier": tier_of(rel), "name": rel,
                     "description": "", "deps": []})
    for row in rows:
        row["readme"] = (root / row["path"] / "README.md").is_file()
        row["deps"] = [d for d in row["deps"] if d in names and d != row["name"]]
    return sorted(rows, key=lambda r: r["path"])


def check(root: Path, allowlist: dict[str, str] | None = None) -> list[str]:
    """Findings, one per missing README or stale allowlist entry. Pure over a root.

    `allowlist` is a parameter (not read from module state) so the self-test can grade
    a synthetic waiver set without grading this repository's.
    """
    waivers = ALLOWLIST if allowlist is None else allowlist
    findings: list[str] = []
    rows = components(root)
    present = {row["path"] for row in rows}

    for row in rows:
        if row["readme"]:
            if row["path"] in waivers:
                findings.append(
                    f"stale allowlist entry: {row['path']} now has a README.md - remove "
                    f"its entry from ALLOWLIST in scripts/verify/verify-component-docs.py (C2)"
                )
            continue
        if row["path"] in waivers:
            continue
        findings.append(
            f"missing README.md: {row['path']} (package `{row['name']}`) - add one from "
            f"the template in docs/plans/_done/done-todo-codebase-docs.md section 2"
        )

    for entry in sorted(waivers):
        if entry not in present:
            findings.append(
                f"allowlist entry names no component: {entry} - it moved or was removed; "
                f"update ALLOWLIST in scripts/verify/verify-component-docs.py"
            )
    return findings


def map_lines(root: Path) -> list[str]:
    """The derived map, as markdown rows grouped by tier."""
    rows = components(root)
    out: list[str] = []
    for tier in ("foundation", "platform", "modules", "crates", "apps"):
        tier_rows = [r for r in rows if r["tier"] == tier]
        if not tier_rows:
            continue
        out.append(f"### {tier}/ - {len(tier_rows)} component(s)")
        out.append("")
        out.append("| Component | Package | Purpose (manifest `description`) | Depends on | README |")
        out.append("|---|---|---|---|---|")
        for row in tier_rows:
            deps = ", ".join(f"`{d}`" for d in row["deps"]) or "-"
            purpose = row["description"].replace("|", "/") or "(no manifest description)"
            out.append(f"| `{row['path']}` | `{row['name']}` | {purpose} | {deps} | "
                       f"{'yes' if row['readme'] else '**missing**'} |")
        out.append("")
    out.append(f"_{len(rows)} component(s), derived by this generator._")
    return out


MAP_PATH = Path("docs/architecture/codebase-map.md")

MAP_HEADER = """\
# Codebase map — what each component is, and what it depends on

<!-- GENERATED by `python3 scripts/verify/verify-component-docs.py --write`. Do not edit the
     tables by hand: a component row exists because a manifest exists. Prose changes
     belong in this script's MAP_HEADER, then regenerate. -->

**Class:** GENERATED — never hand-edited. `docs/README.md`'s four-class contract puts
this file in the GENERATED class beside `records/README.md`: every row exists because a
manifest exists, and the prose above lives in `MAP_HEADER` in the generator. Freshness is
checked, not assumed: `python3 scripts/verify/verify-component-docs.py --check` exits 1 when the
file on disk differs from the generator's output, and both `scripts/check.sh` and
`dev-ci.yml#static-gates` run it. Budget: under 400 lines.

## The five tiers

`Cargo.toml` splits the workspace into five tiers. The split is by **kind**, not by a
strict layering rule — the dependency edges below show the real order:

| Tier | What belongs there |
|---|---|
| `foundation/` | The types everything else shares: `Money`, `Currency`, `Sku`, `Cart`, contracts, errors, identity normalisation/classification, the sync timestamp seam, topology validation + workspace types (moved from kasirmu-core 2026-12-25). No I/O. |
| `platform/` | The application machinery: migrations and pool (`core`), module lifecycle (`kernel`), startup wiring (`startup`), offline sync (`sync`), the single-instance guard. |
| `modules/` | The business verticals. Each is a self-contained shell that registers with the kernel. |
| `crates/` | Everything else that is a library: hardware, security, payments, Lua, reporting, the API surface, the command bridge. This tier spans the whole range — `kasirmu-crypto` is a leaf, `kasirmu-bridge` sits near the shells. |
| `apps/` | Deployable processes: the two Tauri shells, the Axum cloud server, the Go license server, and the container glue. |

**Direction of dependency, measured from the manifests:** `apps/` depends on `platform/`,
`modules/` and `crates/`; `platform/` and `modules/` depend on `foundation/`; a `crates/`
member depends on `foundation/` and `crates/` members but never on an app. A crate that
needs an app is in the wrong tier.

## Where to start reading

1. [`ARCHITECTURE.md`](../../ARCHITECTURE.md) — the system overview and the reasoning.
2. This map — the component list with its dependency edges.
3. The component's own `README.md` — purpose, public surface, invariants, how to test.
4. [`../guides/developer/EXTENDING.md`](../guides/developer/EXTENDING.md) — the scripting
   and integration surfaces.

## The components

"Depends on" lists `[dependencies]` edges to other workspace members only, so it shows
the shape of the workspace rather than its third-party surface.

"""


def render_map(root: Path) -> str:
    """The whole map document: fixed header plus the derived tables."""
    return MAP_HEADER + "\n".join(map_lines(root)) + "\n"


def check_map_fresh(root: Path) -> list[str]:
    """Findings when the committed map differs from what the generator renders now.

    The map is a GENERATED document (docs/README.md's four-class contract), so the
    only honest check is a byte comparison against a fresh render — not a review of
    the file's content. A missing file is the same defect, not a separate one.
    """
    target = root / MAP_PATH
    if not target.is_file():
        return [f"missing generated map: {MAP_PATH.as_posix()} - run "
                f"`python3 scripts/verify/verify-component-docs.py --write`"]
    if target.read_text(encoding="utf-8") != render_map(root):
        return [f"stale generated map: {MAP_PATH.as_posix()} differs from the generator "
                f"- run `python3 scripts/verify/verify-component-docs.py --write` and commit the "
                f"result (never edit it by hand)"]
    return []


def _fixture_workspace(text_members: str, files: dict[str, str]) -> Path:
    tmp = Path(tempfile.mkdtemp())
    (tmp / "Cargo.toml").write_text(
        "[workspace]\nmembers = [\n" + text_members + "]\n", encoding="utf-8"
    )
    for rel, body in files.items():
        path = tmp / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(body, encoding="utf-8")
    return tmp


_MANIFEST = '[package]\nname = "%s"\ndescription = "%s"\n\n[dependencies]\nother = { workspace = true }\n'


def _self_test_allowlist_cases(failures: list[str]) -> None:
    workspace, manifest = _fixture_workspace, _MANIFEST
    clean = workspace('    "crates/*",\n',
                      {"crates/a/Cargo.toml": manifest % ("a", "first"),
                       "crates/a/README.md": "# a\n"})
    if check(clean, {}):
        failures.append(f"a documented member was reported: {check(clean, {})}")

    gap = workspace('    "crates/*",\n', {"crates/a/Cargo.toml": manifest % ("a", "first")})
    if not any("missing README.md: crates/a" in f for f in check(gap, {})):
        failures.append("a member without a README was not flagged")

    # An allowlisted gap is tolerated -- that is the burndown mechanism.
    waiver = {"crates/a": "test"}
    if check(gap, waiver):
        failures.append(f"an allowlisted gap was still reported: {check(gap, waiver)}")
    # ...and the same entry is STALE the moment the README exists.
    stale = workspace('    "crates/*",\n',
                      {"crates/a/Cargo.toml": manifest % ("a", "first"),
                       "crates/a/README.md": "# a\n"})
    if not any("stale allowlist entry: crates/a" in f for f in check(stale, waiver)):
        failures.append("a stale allowlist entry was not flagged (C2 is blind)")
    absent = workspace('    "crates/*",\n',
                       {"crates/b/Cargo.toml": manifest % ("b", "second")})
    if not any("allowlist entry names no component: crates/a" in f for f in check(absent, waiver)):
        failures.append("an allowlist entry naming no component was not flagged")


def _self_test_graph_cases(failures: list[str]) -> None:
    workspace, manifest = _fixture_workspace, _MANIFEST
    # Tiers come from the path, so a new tier directory needs no name table.
    tiers = {r["path"]: r["tier"] for r in components(
        workspace('    "crates/*",\n    "platform/*",\n',
                  {"crates/a/Cargo.toml": manifest % ("a", "first"),
                   "platform/b/Cargo.toml": manifest % ("b", "second")})
    )}
    if tiers != {"crates/a": "crates", "platform/b": "platform"}:
        failures.append(f"tier_of() misclassified a member: {tiers}")

    # Internal dependency edges: a workspace package is an edge, a foreign crate is not.
    rows = components(workspace('    "crates/*",\n',
                                {"crates/a/Cargo.toml": manifest % ("a", "first"),
                                 "crates/b/Cargo.toml": manifest % ("b", "second")}))
    edge = next(r for r in rows if r["name"] == "a")["deps"]
    if edge != []:
        # `other` is not a member, so the edge must be dropped, proving the filter.
        failures.append(f"a non-member dependency was kept as an internal edge: {edge}")
    linked = workspace('    "crates/*",\n',
                       {"crates/a/Cargo.toml": '[package]\nname = "a"\n\n'
                        '[dependencies]\nb = { workspace = true }\n',
                        "crates/b/Cargo.toml": manifest % ("b", "second")})
    edge = next(r for r in components(linked) if r["name"] == "a")["deps"]
    if edge != ["b"]:
        failures.append(f"a member-to-member edge was dropped: {edge}")


def self_test() -> int:
    """Prove both findings bite, over synthetic workspaces; read no repository file."""
    failures: list[str] = []
    _self_test_allowlist_cases(failures)
    _self_test_graph_cases(failures)
    if failures:
        print("self-test FAILED:")
        for failure in failures:
            print(f"  - {failure}")
        return 1
    print("  self-test: all cases passed")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard (the r228 pattern): the nested --self-test must not recurse."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """Grade main()'s shell on fixture workspaces, never on this repository."""
    import contextlib
    import io

    def build(tmp: Path) -> Path:
        base = Path(tempfile.mkdtemp(dir=tmp, prefix="fx_"))
        (base / "Cargo.toml").write_text(
            '[workspace]\nmembers = [\n    "crates/*",\n]\n', encoding="utf-8")
        (base / "crates" / "a").mkdir(parents=True)
        (base / "crates" / "a" / "Cargo.toml").write_text(
            '[package]\nname = "a"\n', encoding="utf-8")
        return base

    def run(root: Path, argv=()):
        # allowlist={} -- the fixture must be graded on its own waivers, not on this
        # repository's. Without this every real entry reports "names no component" and
        # the fixture's finding count is the checkout's, which is the root-blind bug.
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=list(argv), root=root, allowlist={})
        return rc, out.getvalue() + err.getvalue()

    # mkdtemp, NOT TemporaryDirectory(ignore_cleanup_errors=...): that kwarg is
    # Python 3.10+, and `check.sh` runs this with whatever `python3` is on PATH
    # (3.9.6 on the current macOS host). Same reason as the tomllib note above.
    shell = 0
    tmp = Path(tempfile.mkdtemp(dir=fixture_root(), prefix="ladder_"))
    try:
        base = build(tmp)

        # rung 1 -- the killing rung: a fixture member with no README must be VERDICTED.
        # A root-blind main() would grade this checkout and print a different count.
        rc, said = run(base)
        if rc != 1 or "verify-component-docs: 1 finding(s)" not in said or "crates/a" not in said:
            print(f"  x rung 1: a fixture member without a README must be rc 1 naming it "
                  f"(rc={rc} said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 2 -- the clean arm: adding the README clears the finding.
        (base / "crates" / "a" / "README.md").write_text("# a\n", encoding="utf-8")
        rc, said = run(base)
        if rc != 0 or "clean" not in said:
            print(f"  x rung 2: a documented member must exit 0 (rc={rc} said={said[-300:]})",
                  file=sys.stderr)
            return 1
        shell += 1

        # rung 3 -- --map must print the fixture's own row, not this repository's.
        rc, said = run(base, ("--map",))
        if rc != 0 or "`crates/a`" not in said or "### crates/" not in said:
            print(f"  x rung 3: --map must print the fixture member (rc={rc} "
                  f"said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 4 -- nested --self-test through argv, with the ladder skipped.
        rc, said = run(base, ("--self-test",))
        if rc != 0 or "self-test: all cases passed" not in said or "LADDER OK" in said:
            print(f"  x rung 4: --self-test through argv must pass with the re-entry "
                  f"guard active (rc={rc} said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 5 -- --strict must NOT be satisfied by a waiver. The fixture member was
        # documented by rung 2, so remove the README first: grading strictly has to
        # report it, which is the arm the plan's acceptance uses.
        (base / "crates" / "a" / "README.md").unlink()
        rc, said = run(base, ("--strict",))
        if rc != 1 or "missing README.md: crates/a" not in said:
            print(f"  x rung 5: --strict must fail on an allowlisted gap (rc={rc} "
                  f"said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 6 -- --write then --check: a freshly generated map must be FRESH. This is
        # the pair a GENERATED document is graded by; a --check that read the file it
        # wrote (or wrote nothing) would pass here for the wrong reason.
        run(base, ("--write",))
        rc, said = run(base, ("--check",))
        if rc != 0 or "is fresh" not in said:
            print(f"  x rung 6: a just-generated map must be fresh (rc={rc} "
                  f"said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        # rung 7 -- a hand edit must be caught. Without this rung --check would be
        # decoration: it passes on any tree where the map was generated once.
        target = base / MAP_PATH
        target.write_text(target.read_text(encoding="utf-8") + "\nhand edit\n",
                          encoding="utf-8")
        rc, said = run(base, ("--check",))
        if rc != 1 or "stale generated map" not in said:
            print(f"  x rung 7: a hand-edited map must be reported stale (rc={rc} "
                  f"said={said[-300:]})", file=sys.stderr)
            return 1
        shell += 1

        if not _ladder_rung_strict_argv(run, base, target):
            return 1
        shell += 1
    finally:
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)

    print(f"LADDER OK ({shell} shell rungs through main(): verdict, clean arm, --map, "
          f"nested --self-test, --strict, --write+--check, stale catch, strict argv)")
    return 0




def _ladder_rung_strict_argv(run, base: Path, target: Path) -> bool:
    """Rung 8: malformed argv shapes refuse rc 2 naming the offender."""
    # rung 8 -- strict argv: each documented flag stands alone and nothing
    # else is accepted. Every flag used to be searched for anywhere in
    # argv, so an unknown flag, a typo (--stric for --strict, silently
    # grading non-strict), a positional, and companions all rode along:
    # --bogus-flag and --stric exited 0 on a clean tree, --check --write
    # checked and silently dropped the write, --self-test --bogus-flag
    # ran the self-test. Each malformed shape must refuse rc 2 naming
    # the offender before grading, mapping, writing or self-testing;
    # rungs 1-7 are the positive controls for every accepted shape.
    map_before = target.read_bytes()
    known = {"--map", "--write", "--check", "--strict", "--self-test"}
    for bad_argv in (("--bogus-flag",), ("--stric",), ("some-positional",),
                     ("--self-test", "--bogus-flag"),
                     ("--check", "--write"), ("--write", "--bogus-flag"),
                     ("--strict", "--strict")):
        rc, said = run(base, bad_argv)
        unknown = [a for a in bad_argv if a not in known]
        offender = unknown[0] if unknown else bad_argv[1]
        if rc != 2 or "unrecognised argument" not in said or offender not in said \
                or "self-test: all cases passed" in said or "finding(s)" in said \
                or "clean -" in said or "is fresh" in said or "wrote " in said:
            print(f"  x rung 8: argv {bad_argv!r} must refuse rc 2 naming "
                  f"{offender!r} without grading (rc={rc} said={said[-300:]})",
                  file=sys.stderr)
            return False
    if target.read_bytes() != map_before:
        print("  x rung 8: a refused --write companion must not rewrite the map",
              file=sys.stderr)
        return False
    return True

def _refuse_bad_argv(argv: list[str]) -> bool:
    """True when argv is not exactly one known flag (or empty): refuse rc 2
    naming the offender before grading, mapping, writing or self-testing."""
    known_flags = ("--map", "--write", "--check", "--strict", "--self-test")
    if not argv or (len(argv) == 1 and argv[0] in known_flags):
        return False
    unknown = [a for a in argv if a not in known_flags]
    offender = unknown[0] if unknown else argv[1]
    print(f"verify-component-docs: REFUSED -- unrecognised argument "
          f"{offender!r}. This gate implements no such argument.",
          file=sys.stderr)
    print("  usage: python3 scripts/verify/verify-component-docs.py "
          "[--map | --write | --check | --strict | --self-test]",
          file=sys.stderr)
    return True


def _report_findings(findings: list[str]) -> int:
    if not findings:
        return 0
    print(f"verify-component-docs: {len(findings)} finding(s):")
    for finding in findings:
        print(f"  - {finding}")
    return 1


def main(argv: list[str] | None = None, root: str | Path | None = None,
         allowlist: dict[str, str] | None = None) -> int:
    """argv, root and allowlist parameterized (the r166 contract), so a fixture is
    graded whole and on its own waivers rather than this checkout's."""
    argv = sys.argv[1:] if argv is None else list(argv)

    # Strict argv, never ignored: each documented flag is a mode and stands
    # alone. Searching argv for each flag anywhere let unknown flags, typos
    # (--stric graded non-strict), positionals and companions ride along
    # silently -- --check --write dropped the write, --self-test with a
    # companion ran the self-test and exited 0. Refuse rc 2 naming the
    # offender (the first unrecognised argument, or the companion/repeat
    # when every argument is a known flag) before doing any work.
    if _refuse_bad_argv(argv):
        return 2
    if argv == ["--self-test"]:
        return self_test()

    base = ROOT if root is None else Path(root).resolve()

    if argv == ["--map"]:
        for line in map_lines(base):
            print(line)
        return 0

    if argv == ["--check"]:
        if _report_findings(check_map_fresh(base)):
            return 1
        print(f"verify-component-docs: {MAP_PATH.as_posix()} is fresh")
        return 0

    # --strict grades the allowlisted gaps too, so a plan whose burndown is stalled
    # cannot pass by having a waiver. scripts/check.sh runs the default form (a new
    # gate starts green); the plan's acceptance runs this one.

    if argv == ["--write"]:
        target = base / MAP_PATH
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(render_map(base), encoding="utf-8")
        print(f"wrote {MAP_PATH.as_posix()} ({len(components(base))} component(s))")
        return 0

    if not (base / "Cargo.toml").is_file():
        print(f"verify-component-docs: REFUSED - no root Cargo.toml under {base}",
              file=sys.stderr)
        return 2

    strict = argv == ["--strict"]
    if _report_findings(check(base, {} if strict else allowlist)):
        return 1
    rows = components(base)
    owed = sum(1 for row in rows if not row["readme"])
    if owed and not strict:
        print(f"verify-component-docs: clean - {len(rows)} component(s), {owed} deferred "
              f"by dated allowlist entry (--strict fails until each README lands)")
    else:
        print(f"verify-component-docs: clean - {len(rows)} component(s), every one documented")
    return 0


if __name__ == "__main__":
    sys.exit(main())
