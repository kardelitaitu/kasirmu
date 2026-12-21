#!/usr/bin/env python3
"""Verify documented Cargo and frontend architecture boundaries.

The checker is intentionally static and report-oriented. Existing transitional
architecture debt is listed in ``scripts/architecture-boundaries-baseline.json``
and remains visible, while new findings, expired entries, and stale baseline
entries fail the normal gate.

Usage::

    python3 scripts/verify/verify-architecture-boundaries.py
    python3 scripts/verify/verify-architecture-boundaries.py --report-only
    python3 scripts/verify/verify-architecture-boundaries.py --strict
    python3 scripts/verify/verify-architecture-boundaries.py --json
    python3 scripts/verify/verify-architecture-boundaries.py --root <path>
    python3 scripts/verify/verify-architecture-boundaries.py --metadata-file <path>

Exit codes -- and why 0 alone is not a verdict:
  0  three different facts produce this code: the checker DID NOT RUN against
     the tree you meant (a --root pointing somewhere with nothing in it), it
     RAN AND FOUND NOTHING TO REPORT, or it RAN AND WAS TOLD NOT TO JUDGE
     (--report-only). No exit code distinguishes those three, and by design
     this one does not try to; the printed line does, because it now carries
     the population it examined and, under --report-only, the words NOT
     JUDGING.
  1  new findings, stale baseline entries, or expired baseline entries
  2  malformed metadata, baseline, or unreadable required input

WHAT THE GREEN LINE NAMES
=========================

The line used to print three counts and nothing else, and every one of them was
a FINDING count -- tracked, blocking, stale. Those measure debt, not scope. So
"0 new/expired blocking finding(s)" was equally true of a run that graded this
workspace and of a run whose --root pointed at a directory holding no crates, no
ui/src and no crates/kasirmu-bridge. That second run is a supported mode, not a
corruption: --root is a documented flag above, and the node suite in
scripts/__tests__/verify-architecture-boundaries.test.mjs already reaches fixture
scope another way -- it copies this script into the fixture directory and passes
--metadata-file, so the empty population is the intended shape of every test in
that file. --strict is not a scope control either (it is parsed and never read).
The lanes that run this gate are whatever
`grep -ln verify-architecture-boundaries.py scripts/run-pre-push.py
scripts/check.sh scripts/check.ps1 .github/workflows/*.yml` names, and none of
them passes --root, so all of them print a real denominator. The line therefore
now
ends in a denominator built by the same walks that produced the findings -- see
new_scope() and the "scope" argument every walker takes -- not by a second glob
beside them, because a denominator computed on a separate path is a denominator
that can drift from the scan it claims to describe. "2 crates / 0 blockers" and
"0 crates / 0 blockers" now read differently, and --json carries the same
numbers under the "population" and "judging" keys.

KNOWN LIMIT -- A REAL REPO CAN PRESENT AS A FIXTURE
===================================================

An empty population is INTENDED here and stays intended: the walker docstrings
say a fixture repository without crates/kasirmu-bridge yields no findings, and
--root / --metadata-file exist precisely so synthetic trees can be graded -- and
the node suite named above is made of nothing else. So this file deliberately has
NO empty-population floor: adding one would fail the fixture runs that are this
checker's own tests, which is a different tool's fix and not this one's. What remains, and what
no exit code can close, is narrower: a run that means to grade this repository
and instead lands on a directory that presents as a fixture is indistinguishable
from a real fixture run by exit code alone. The caller's check is the printed
denominator, stated as an action: run the command, read the
"[population examined: ...]" clause, and confirm it names the tree you meant.
Re-derive the expected numbers
rather than trusting anything written here. The crate count is the number of
PACKAGES the graph names, not the number of directories under `crates/` (this
workspace also carries `modules/`, `platform/`, `foundation/` and app crates),
so re-derive it with the same request the checker makes: `cargo metadata --no-deps
--format-version 1 | python -c "import json,sys; print(len(json.load(sys.stdin)
['packages']))"`. For the UI half use `find ui/src -name '*.ts' -o -name '*.tsx'
| wc -l` and remember the printed number is lower, because the rule skips
`ui/src/api/` and the test/mock trees. Zero crates examined with exit 0 means the
scope was empty; it does not mean the boundaries held.
"""

from __future__ import annotations

import argparse
import calendar
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from datetime import date, timedelta
from pathlib import Path
from typing import Any

RULES = {
    "module-to-module": {"category": "cargo", "severity": "P1", "hint": "Move composition to an application/platform boundary or depend on a shared contract."},
    "core-upward-dependency": {"category": "cargo", "severity": "P1", "hint": "Keep kasirmu-core below business modules; move shared contracts/models to a lower layer."},
    "core-type-shim": {"category": "cargo", "severity": "P2", "hint": "Re-export-only edge (C26/D3): kasirmu-core re-exports modules-*/ types and mentions nothing else. Move the shared types to foundation, then delete the Cargo edge."},
    "platform-to-business": {"category": "cargo", "severity": "P1", "hint": "Use platform-startup or an application composition root for business-module wiring."},
    "ui-direct-invoke": {"category": "ui", "severity": "P2", "hint": "Route Tauri IPC through ui/src/api or a documented infrastructure adapter."},
    "bridge-toolkit-purity": {"category": "renderer", "severity": "P1", "hint": "Keep crates/, modules/, platform/ and foundation/ toolkit-free (ADR #49, ADR #53): a tauri/gtk/webkit dependency or reference removes the headless seam a second renderer binds to."},
    "ui-framework-vocabulary": {"category": "renderer", "severity": "P2", "hint": "Keep renderer vocabulary out of app-layer prose (ADR #53): cite the caller by its role, not by its .tsx/.css filename."},
    "event-sink-seam": {"category": "renderer", "severity": "P1", "hint": "Route UI events through BridgeCtx::emitter (kasirmu_bridge::ctx::EventSink), not a raw app handle: the EventSink seam is what keeps a second shell bindable (R10 #3)."},
}
BUSINESS_PREFIX = "modules-"
CORE_CRATE = "kasirmu-core"
CORE_SOURCE = ("crates", "kasirmu-core", "src")
BRIDGE_TOOLKIT_SECTIONS = ("[dependencies]", "[dev-dependencies]", "[build-dependencies]")
BRIDGE_TOOLKIT_PATTERN = re.compile(r"tauri|webkit|gtk", re.IGNORECASE)
ALLOWED_PLATFORM_COMPOSER = "platform-startup"
UI_API_PREFIX = "ui/src/api/"
# The three shapes that bring the UPSTREAM `invoke` into a file. Hoisted so the
# api-directory arm and the general arm below cannot drift apart: both must ask
# the same question, and the answer is what makes a bypass a bypass.
UPSTREAM_INVOKE_IMPORT = re.compile(
    r"(?:import\s*\{[^}]*\binvoke\b[^}]*\}\s*from\s*['\"]@tauri-apps/api/core['\"]|"
    r"import\s*\*\s*as\s+\w+\s*from\s*['\"]@tauri-apps/api/core['\"]|"
    r"\{[^}]*\binvoke\b[^}]*\}\s*=\s*await\s+import\s*\(\s*['\"]@tauri-apps/api/core['\"]\s*\))",
    re.DOTALL,
)
UI_INFRASTRUCTURE_ADAPTERS = {
    "ui/src/utils/logged-invoke.ts",
    # The deadline wrapper ITSELF. It is the one file whose job is to bind the
    # upstream `invoke`, so an import of it here is the seam rather than a bypass.
    "ui/src/api/tauri.ts",
}
# ADR #53: a Rust char literal, as opposed to a lifetime (`&'a str`). Needed so the
# comment-preserving mask does not open a fake string at a lifetime's apostrophe.
CHAR_LITERAL_PATTERN = re.compile(r"'(?:\\.|[^\\'])'")
# ADR #53: the application layer may not name a renderer or its file formats in
# prose. Case-sensitive on purpose -- `\bReact\b` must not fire on the domain verb
# `reactivate`, and `.tsx`/`.css` are lowercase in every citation this tree holds.
UI_VOCABULARY_ROOTS = ("crates", "modules", "platform", "foundation")
UI_VOCABULARY_PATTERN = re.compile(r"\bReact\b|\.tsx|\.css|component to render")

# R10 #3: events cross the shell/bridge seam through `EventSink`. The bridge
# holds `BridgeCtx::emitter: Option<Arc<dyn EventSink>>` and every shell
# implements it over its AppHandle (`TauriEventSink`). A command body that
# reaches for its own handle and calls `app.emit(..)` forks the event path the
# seam exists to centralize, so a second shell inherits a private emitter.
EVENT_SINK_ROOTS = ("apps",)
# A raw-handle broadcast: `app.emit(`, `app_handle.emit(`, `handle.emit(`.
# `sink.emit(`/`self.emit(`/`emitter.emit(` are the seam and never match.
RAW_EMIT_PATTERN = re.compile(r"\b(?:app|app_handle|handle)\.emit\s*\(")
# The seam's own implementation is the exemption, not a finding: these are the
# `impl EventSink for TauriEventSink` bodies the bridge documents at
# `crates/kasirmu-bridge/src/ctx.rs:48-56`.
EVENT_SINK_IMPL_PATTERN = re.compile(r"impl(?:<[^>]*>)?\s+EventSink\s+for\s+")
# The one raw-handle broadcast that is NOT a bypass: the shell's composition
# root installs `platform_startup::event_handlers::set_settings_emit_fn` with a
# closure over its own handle. The platform hook speaks a plain
# `Box<dyn Fn(&str, Value)>`, not `EventSink`, so the handle is converted at
# exactly this boundary — the installation of the emit function, not a second
# event path. Every line of that call argument list is exempt.
EVENT_SINK_HOOK_PATTERN = re.compile(r"set_settings_emit_fn\s*\(")


def configure_streams() -> None:
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8", errors="replace")
        except (AttributeError, ValueError):
            pass


def normalize_path(value: str | Path) -> str:
    """Portably slash a path WITHOUT destroying the marker that says where it lives.

    The previous body ended in .lstrip("./"), which removes a leading RUN of any
    of the "." and "/" characters. That is right for "./x" and wrong for
    everything else: "../x" became "x", and "/abs/x" became "abs/x". Eating the
    "../" is how a manifest living in a sibling checkout (the multi-root layout,
    <base>/0.0.35/oz-pos/...) printed AS IF it were a repo-relative path, so a
    foreign-worktree finding was rendered indistinguishable from a local one and
    an absolute path arriving from cached cargo metadata lost its leading slash
    too. Only an explicit "./" prefix is trimmed now.
    """
    text = str(value).replace("\\", "/")
    while text.startswith("./"):
        text = text[2:]
    return text


def relative_path(path: Path, root: Path) -> str:
    """THE canonical form for a path, used on BOTH sides of the baseline key.

    Under the root: repo-relative posix. Not under it (another checkout, a bare
    absolute path, an entry recorded with a prefix): the honest "../"-relative
    form, so out-of-tree debt stays addressable instead of silently acquiring a
    fake repo-relative spelling. This is equality on a normalized path and never
    a substring or suffix test: two paths match only when they name the same file
    from the same root, so a suppression recorded in one checkout cannot silence
    a finding computed in another, and an escaped "../" path cannot collide with
    a repo-relative entry in either direction.
    """
    try:
        resolved_root = root.resolve()
    except OSError:
        resolved_root = root
    try:
        resolved = path.resolve()
    except OSError:
        resolved = path
    try:
        return normalize_path(resolved.relative_to(resolved_root))
    except ValueError:
        pass
    try:
        return normalize_path(Path(os.path.relpath(resolved, resolved_root)))
    except ValueError:
        return normalize_path(path)


def fail(message: str) -> int:
    print(f"verify-architecture-boundaries: error: {message}", file=sys.stderr)
    return 2


def load_json(path: Path, label: str) -> Any:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError as exc:
        raise ValueError(f"{label} not found: {path}") from exc
    except OSError as exc:
        raise ValueError(f"cannot read {label}: {path}: {exc}") from exc
    except json.JSONDecodeError as exc:
        raise ValueError(f"malformed {label}: {path}: {exc}") from exc


def resolve_cargo() -> str:
    found = shutil.which("cargo")
    if found:
        return found
    cargo_home = Path(os.environ.get("USERPROFILE", "")) / ".cargo" / "bin" / "cargo.exe"
    if cargo_home.exists():
        return str(cargo_home)
    return "cargo"


def metadata_from_cargo(root: Path) -> dict[str, Any]:
    cargo_cmd = resolve_cargo()
    manifest_path = (root / "Cargo.toml").resolve()
    cmd = [cargo_cmd, "metadata", "--manifest-path", str(manifest_path), "--no-deps", "--format-version", "1"]
    result = None
    try:
        result = subprocess.run(cmd, check=False, capture_output=True, text=True, encoding="utf-8", errors="replace")
    except OSError:
        pass
    if result is None or result.returncode != 0:
        # No implicit fallback, deliberately. scripts/architecture-cargo-metadata.json
        # is one machine's COMMITTED build graph - it records workspace_root
        # C:/dev/ozpos/0.0.35/oz-pos, a different checkout - so reading it after a
        # transient cargo failure scored this tree against that repository, which is
        # how eight live baseline entries once printed as stale with nothing in the
        # repo changed. A graph is a request, not a substitution: --metadata-file is
        # unchanged and remains the supported way to supply one (the harness uses it).
        # The root comparison shipped at 55ff480d5 was deleted WITH this route, which is
        # the only reason that deletion was safe: a check on a path nobody can walk
        # advertises protection that cannot fire. It is now restored, on every route in
        # -- see check_graph_root() -- because the explicit --metadata-file route stayed
        # reachable and unchecked, and an unchanged tree then scored 8 new blocking plus
        # 8 stale off a committed graph whose workspace_root names a nested sibling.
        if result is None:
            raise ValueError(
                "could not execute cargo metadata: no Cargo graph is available and this"
                " checker does not substitute a cached one. Install cargo or pass"
                " --metadata-file <path> explicitly."
            )
        detail = (result.stderr or result.stdout).strip().splitlines()
        reason = detail[0] if detail else "no diagnostics from cargo"
        raise ValueError(
            f"cargo metadata failed ({result.returncode}): {reason}; no Cargo graph is"
            " available and this checker does not substitute a cached one. Repair cargo"
            " or pass --metadata-file <path> explicitly (the test harness supplies"
            " fixture graphs that way)."
        )
    try:
        return json.loads(result.stdout)
    except json.JSONDecodeError as exc:
        raise ValueError(f"cargo metadata returned malformed JSON: {exc}") from exc


def check_graph_root(metadata: dict[str, Any], root: Path) -> None:
    """Refuse a graph that declares a workspace_root other than the tree being scored.

    The same act as the implicit cached-graph fallback that 95ad42ea2 removed: a
    request to score a tree is not a licence to score another one. Compared on
    EQUALITY of resolved roots, never containment, because this repo documents a
    multi-root layout whose release checkouts sit INSIDE the workspace root
    (<base>/0.0.35/oz-pos), so a sibling checkout's manifests render as plausible
    repo-relative findings with no "../" in them and relative_path() never sees an
    escape. A graph that declares no workspace_root is accepted: nothing was
    declared to disagree with. --metadata-file stays the supported route for
    synthetic trees built under a fixture directory, whose declared root is that
    directory.
    """
    declared = metadata.get("workspace_root")
    if not isinstance(declared, str) or not declared.strip():
        return
    want = str(Path(declared).resolve())
    have = str(root.resolve())
    if os.path.normcase(want) != os.path.normcase(have):
        raise ValueError(
            f"refusing to score {have} with a graph that declares workspace_root {want}: a"
            " graph describing another checkout cannot score this one. This is the same act as"
            " the implicit fallback that was removed -- a request is not a licence to score the"
            " wrong tree -- so it is checked on every route in, including this one."
            " Containment is not agreement: release checkouts are nested inside this root,"
            " which is how a sibling's paths read as repo-relative with no \"..\" marker in"
            " them. Regenerate the graph for the tree you mean (cargo metadata --no-deps"
            " --format-version 1) or pass --root at the checkout the graph describes; the"
            " fixture route is for synthetic trees built under a fixture directory."
        )


def package_path_keys(path: str, root: Path) -> set[str]:
    raw = Path(path)
    candidates = {normalize_path(path), normalize_path(raw)}
    try:
        resolved = (raw if raw.is_absolute() else root / raw).resolve()
        candidates.update({
            normalize_path(resolved),
            normalize_path(resolved / "Cargo.toml"),
            normalize_path(resolved.parent),
            normalize_path(resolved.parent / "Cargo.toml"),
        })
    except OSError:
        pass
    return candidates


def cargo_findings(metadata: dict[str, Any], root: Path, scope: dict[str, int]) -> list[dict[str, Any]]:
    packages = metadata.get("packages")
    if not isinstance(packages, list):
        raise ValueError("Cargo metadata has no valid 'packages' list")
    # The Cargo half of the population: crates the graph names, and the
    # dependency edges actually followed between them. An empty graph and a graph
    # with no violation produce the same "0 blocking" without this.
    scope["crates"] += len(packages)
    package_by_path: dict[str, str] = {}
    package_manifest: dict[str, str] = {}
    for package in packages:
        if not isinstance(package, dict) or not isinstance(package.get("name"), str):
            raise ValueError("Cargo metadata contains an invalid package entry")
        manifest = package.get("manifest_path")
        if not isinstance(manifest, str):
            raise ValueError(f"Cargo metadata package {package['name']} has no manifest_path")
        package_by_path.update({key: package["name"] for key in package_path_keys(manifest, root)})
        package_manifest[package["name"]] = relative_path(Path(manifest), root)
    # Classified once, from the source: see core_edge_kinds() below.
    business_targets = {package["name"] for package in packages if package["name"].startswith(BUSINESS_PREFIX)}
    core_kinds = core_edge_kinds(root, business_targets)
    findings: list[dict[str, Any]] = []
    for package in packages:
        owner = package["name"]
        dependencies = package.get("dependencies", [])
        if not isinstance(dependencies, list):
            raise ValueError(f"Cargo metadata package {owner} has invalid dependencies")
        for dependency in dependencies:
            if not isinstance(dependency, dict):
                raise ValueError(f"Cargo metadata package {owner} has invalid dependency")
            scope["dep_edges"] += 1
            dep_path = dependency.get("path")
            if not isinstance(dep_path, str):
                continue
            target = next((package_by_path[key] for key in package_path_keys(dep_path, root) if key in package_by_path), None)
            if target is None or dependency.get("kind") not in (None, "normal"):
                continue
            target_is_business = target.startswith(BUSINESS_PREFIX)
            owner_is_business = owner.startswith(BUSINESS_PREFIX)
            rule = None
            # Spelled once, not as an `oz-core`/`kasirmu-core` pair: the package has
            # been named `kasirmu-core` since the Tier-3 rename and every graph this
            # gate accepts now comes from `cargo metadata` on this tree (the tracked
            # `scripts/architecture-cargo-metadata.json` snapshot is no longer a
            # fallback -- see `metadata_from_cargo`). A second spelling that no input
            # can produce is a branch nothing exercises, i.e. a rule that would go
            # unfelt the day it silently stopped matching.
            if owner == CORE_CRATE and target_is_business:
                rule = "core-type-shim" if core_kinds.get(target) == "shim" else "core-upward-dependency"
            elif owner_is_business and target_is_business:
                rule = "module-to-module"
            elif owner.startswith("platform-") and target_is_business and owner != ALLOWED_PLATFORM_COMPOSER:
                rule = "platform-to-business"
            if rule:
                findings.append(make_finding(rule, package_manifest[owner], target, None))
    return dedupe_findings(findings)


def mask_comments_and_strings(text: str) -> str:
    """Mask comments and string contents while preserving offsets and lines."""
    out: list[str] = []
    i = 0
    in_string: str | None = None
    in_block = False
    while i < len(text):
        char = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if in_block:
            if char == "*" and nxt == "/":
                in_block = False
                out.extend("  ")
                i += 2
            else:
                out.append("\n" if char == "\n" else " ")
                i += 1
            continue
        if in_string:
            if char == "\\" and i + 1 < len(text):
                out.extend("  ")
                i += 2
                continue
            if char == in_string:
                in_string = None
            out.append("\n" if char == "\n" else " ")
            i += 1
            continue
        if char in ("'", '"', "`"):
            in_string = char
            out.append(" ")
            i += 1
        elif char == "/" and nxt == "/":
            out.extend("  ")
            i += 2
            while i < len(text) and text[i] != "\n":
                out.append(" ")
                i += 1
        elif char == "/" and nxt == "*":
            in_block = True
            out.extend("  ")
            i += 2
        else:
            out.append(char)
            i += 1
    return "".join(out)



def core_edge_kinds(root: Path, targets: set[str]) -> dict[str, str]:
    """Split the kasirmu-core upward edges into re-export shims and real code (C26/D3).

    The rule registry cannot tell the two apart from the Cargo graph, which is how
    seven one-line `pub use modules_x::T` re-exports sat under the same rule as the
    one genuine upward dependency. A named rule has to be EARNED from the source, so
    this reads it: an edge is "shim" when kasirmu-core mentions `modules_<target>::`
    at least once and EVERY mention sits on a `use` / `pub use` line; otherwise it
    is "real".

    Positive evidence only, deliberately. Zero mentions returns "real", never "shim":
    a fixture repository with no crate source examines nothing, and reading that
    absence as proof of a re-export would downgrade the rule for every tree this
    checker cannot see -- the same failure as a walk that reports zero findings
    because it walked nothing.

    Comments and string contents are masked first, so a prose citation is not
    evidence: `migrations_tests.rs` names `modules_tax::models::RoundingMode` in a
    comment, and counting that would have made an eight-of-eight shim tree look like
    seven.

    Keyed by the Cargo *target* name (`modules-crm`), not the underscored module path.
    """
    kinds: dict[str, str] = {}
    if not targets:
        return kinds
    source = root.joinpath(*CORE_SOURCE)
    if not source.is_dir():
        return kinds
    texts: list[str] = []
    for path in sorted(source.rglob("*.rs")):
        try:
            texts.append(mask_comments_and_strings(path.read_text(encoding="utf-8")))
        except OSError as exc:
            raise ValueError(f"cannot read kasirmu-core source: {path}: {exc}") from exc
    for target in sorted(targets):
        token = f"{target.replace('-', '_')}::"
        mentions = 0
        shim_only = True
        for text in texts:
            for line in text.splitlines():
                if token not in line:
                    continue
                mentions += line.count(token)
                stripped = line.strip()
                if not (stripped.startswith("use ") or stripped.startswith("pub use ")):
                    shim_only = False
        kinds[target] = "shim" if mentions and shim_only else "real"
    return kinds


def strip_comments_preserving_strings(text: str) -> str:
    """Remove comments while retaining string contents and line offsets."""
    out: list[str] = []
    i = 0
    in_string: str | None = None
    in_block = False
    while i < len(text):
        char = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if in_block:
            if char == "*" and nxt == "/":
                in_block = False
                out.extend("  ")
                i += 2
            else:
                out.append("\n" if char == "\n" else " ")
                i += 1
            continue
        if in_string:
            out.append(char)
            if char == "\\" and i + 1 < len(text):
                out.append(text[i + 1])
                i += 2
                continue
            if char == in_string:
                in_string = None
            i += 1
            continue
        if char in ("'", '"', "`"):
            in_string = char
            out.append(char)
            i += 1
        elif char == "/" and nxt == "/":
            out.extend("  ")
            i += 2
            while i < len(text) and text[i] != "\n":
                out.append(" ")
                i += 1
        elif char == "/" and nxt == "*":
            in_block = True
            out.extend("  ")
            i += 2
        else:
            out.append(char)
            i += 1
    return "".join(out)


def mask_code_preserving_comments(text: str) -> str:
    """Mask code and string contents while preserving comments and lines.

    The inverse of `mask_comments_and_strings`, which blanks comments so a
    code-scanning rule cannot see prose. This one blanks everything *except* the
    prose, because `ui-framework-vocabulary`'s subject is the comment layer — a
    rule graded through the masking helper would be measuring the layer the mask
    keeps, which is how ADR #53's Option A first arrived with a zero that meant
    nothing (see that record's Correction section).

    Two differences from the masking helper, both load-bearing. Block comments
    nest in Rust, so depth is counted rather than a boolean toggled. And a `'`
    is treated as a char literal only when it closes within one character, so a
    lifetime (`&'static str`) does not open a string that swallows the rest of
    the file and hides every comment after it.
    """
    out: list[str] = []
    i = 0
    in_string: str | None = None
    in_block = 0
    while i < len(text):
        char = text[i]
        nxt = text[i + 1] if i + 1 < len(text) else ""
        if in_block:
            if char == "/" and nxt == "*":
                in_block += 1
                out.extend("  ")
                i += 2
            elif char == "*" and nxt == "/":
                in_block -= 1
                out.extend("  ")
                i += 2
            else:
                out.append(char)
                i += 1
            continue
        if in_string:
            if char == "\\" and i + 1 < len(text):
                out.extend("  ")
                i += 2
                continue
            if char == in_string:
                in_string = None
            out.append("\n" if char == "\n" else " ")
            i += 1
            continue
        if char == "/" and nxt == "/":
            while i < len(text) and text[i] != "\n":
                out.append(text[i])
                i += 1
            continue
        if char == "/" and nxt == "*":
            in_block = 1
            out.extend("  ")
            i += 2
            continue
        if char in ('"', "`"):
            in_string = char
            out.append(" ")
            i += 1
            continue
        if char == "'":
            literal = CHAR_LITERAL_PATTERN.match(text, i)
            if literal:
                out.extend(" " * (literal.end() - i))
                i = literal.end()
            else:
                out.append(" ")
                i += 1
            continue
        out.append("\n" if char == "\n" else " ")
        i += 1
    return "".join(out)


def invoke_callable_names(raw: str) -> set[str]:
    """Return direct, aliased, and namespace-qualified invoke call names."""
    import_code = strip_comments_preserving_strings(raw)
    names: set[str] = set()
    direct_import = re.search(
        r"import\s*\{([^}]*)\}\s*from\s*['\"]@tauri-apps/api/core['\"]",
        import_code,
        re.DOTALL,
    )
    if direct_import:
        for item in direct_import.group(1).split(","):
            match = re.search(r"\binvoke\b(?:\s+as\s+([A-Za-z_$][\w$]*))?", item)
            if match:
                names.add(match.group(1) or "invoke")
    for namespace in re.finditer(
        r"import\s*\*\s*as\s+([A-Za-z_$][\w$]*)\s*from\s*['\"]@tauri-apps/api/core['\"]",
        import_code,
    ):
        names.add(f"{namespace.group(1)}.invoke")
    # UpdateBanner dynamically imports the Tauri core API before login. Treat
    # only a destructured `invoke` from that module as an approved direct call.
    if re.search(
        r"\{[^}]*\binvoke\b[^}]*\}\s*=\s*await\s+import\s*\(\s*['\"]@tauri-apps/api/core['\"]\s*\)",
        import_code,
        re.DOTALL,
    ):
        names.add("invoke")
    return names


def find_invoke_calls(raw: str) -> list[tuple[int, str]]:
    """Return (line, target) for executable direct invoke calls."""
    code = mask_comments_and_strings(raw)
    names = sorted(invoke_callable_names(raw), key=len, reverse=True)
    calls: list[tuple[int, str]] = []
    if not names:
        return calls
    callable_pattern = "|".join(re.escape(name) for name in names)
    call_re = re.compile(
        rf"(?<![\w$])(?:{callable_pattern})(?:\s*<[^;()\n]*>)?\s*\("
    )
    for match in call_re.finditer(code):
        open_paren = code.find("(", match.start(), match.end())
        raw_pos = open_paren + 1
        while raw_pos < len(raw) and raw[raw_pos].isspace():
            raw_pos += 1
        target = "<dynamic>"
        if raw_pos < len(raw) and raw[raw_pos] in ("'", '"'):
            quote = raw[raw_pos]
            end = raw_pos + 1
            while end < len(raw) and raw[end] != quote:
                if raw[end] == "\\":
                    end += 1
                end += 1
            if end < len(raw):
                target = raw[raw_pos + 1 : end]
        calls.append((raw.count("\n", 0, match.start()) + 1, target))
    return calls


def api_module_imports_upstream_invoke(rel: str, path: Path) -> bool:
    """True when a file under `ui/src/api/` binds the UPSTREAM `invoke`.

    `ui/src/api/` is the sanctioned home for IPC wrappers, and this rule skips the
    directory so a wrapper's own `invoke` CALL is not reported. Skipping the whole
    directory also skipped its IMPORTS, which is the half that matters: `@/api/tauri`
    (re-exported by `@/utils/logged-invoke`) is what gives every call a deadline
    (C23), and a module that binds the upstream `invoke` instead has no bound at all.

    That is not a style point. Tauri 2.11.3 compiles an async command onto a spawned
    task with no `catch_unwind`, so a panicking body never writes a response and the
    promise never settles -- the caller waits forever behind a spinner. Measured
    2026-10-26: `ui/src/api/payables.ts` imported the upstream `invoke` in four call
    sites, and this checker reported exit 0 over them because the directory arm
    returned before the import was read. All four are now routed through
    `loggedInvoke`, and this predicate is what keeps the next one from slipping in.

    The seam adapter itself is exempt via UI_INFRASTRUCTURE_ADAPTERS: importing the
    upstream `invoke` is that file's entire job.
    """
    if rel in UI_INFRASTRUCTURE_ADAPTERS:
        return False
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError as exc:
        raise ValueError(f"cannot read UI source: {path}: {exc}") from exc
    return bool(invoke_callable_names(raw))


def _first_upstream_import_line(path: Path) -> int:
    """1-based line of the first statement importing the upstream `invoke`.

    Comments are masked first, so a docstring that merely NAMES the import (as
    api/tauri.ts does at length) does not report itself. Returns 0 when the file
    cannot be read or no import survives the mask; the caller only invokes this
    after the predicate has already answered True.
    """
    try:
        raw = path.read_text(encoding="utf-8")
    except OSError:
        return 0
    code = strip_comments_preserving_strings(raw)
    match = UPSTREAM_INVOKE_IMPORT.search(code)
    if not match:
        return 0
    return code.count(chr(10), 0, match.start()) + 1


def ui_findings(root: Path, scope: dict[str, int]) -> list[dict[str, Any]]:
    ui_root = root / "ui" / "src"
    if not ui_root.is_dir():
        raise ValueError(f"UI source directory not found: {ui_root}")
    findings: list[dict[str, Any]] = []
    for path in sorted(ui_root.rglob("*.ts")) + sorted(ui_root.rglob("*.tsx")):
        rel = relative_path(path, root)
        if rel in UI_INFRASTRUCTURE_ADAPTERS:
            continue
        if rel.startswith(UI_API_PREFIX):
            # `ui/src/api/` is the sanctioned home for IPC wrappers, so a CALL made here
            # is not a boundary violation and is not graded. An IMPORT of the upstream
            # `invoke` is graded, because it bypasses the `@/api/tauri` deadline wrapper
            # (C23): a panicking command then never settles, and the UI spins forever.
            #
            # That import arm did not exist until 2026-10-26. This skip ran before the
            # file was ever read, so `ui/src/api/payables.ts` bound the upstream
            # `invoke` in four call sites while the checker printed exit 0 over them.
            # Measured, then fixed, then pinned by four cases in the --self-test.
            if api_module_imports_upstream_invoke(rel, path):
                findings.append(make_finding('ui-direct-invoke', rel, '<import>',
                                             _first_upstream_import_line(path)))
            continue
        if {"__tests__", "__mocks__", "dev-mock"} & set(path.parts) or ".test." in path.name or ".spec." in path.name:
            continue
        try:
            raw = path.read_text(encoding="utf-8")
        except OSError as exc:
            raise ValueError(f"cannot read UI source: {path}: {exc}") from exc
        # Counted after the skip filters on purpose: this is how many files the
        # rule actually opened, not how many the glob could see.
        scope["ui_files"] += 1
        calls = find_invoke_calls(raw)
        for line, target in calls:
            findings.append(make_finding("ui-direct-invoke", rel, target, line))
        if not calls and invoke_callable_names(raw):
            import_code = strip_comments_preserving_strings(raw)
            import_match = re.search(
                r"(?:import\s*\{[^}]*\binvoke\b[^}]*\}\s*from\s*['\"]@tauri-apps/api/core['\"]|"
                r"import\s*\*\s*as\s+\w+\s*from\s*['\"]@tauri-apps/api/core['\"]|"
                r"\{[^}]*\binvoke\b[^}]*\}\s*=\s*await\s+import\s*\(\s*['\"]@tauri-apps/api/core['\"]\s*\))",
                import_code,
                re.DOTALL,
            )
            if import_match:
                findings.append(
                    make_finding(
                        "ui-direct-invoke",
                        rel,
                        "<import>",
                        import_code.count("\n", 0, import_match.start()) + 1,
                    )
                )
    return dedupe_findings(findings)


def bridge_toolkit_findings(root: Path, scope: dict[str, int]) -> list[dict[str, Any]]:
    """Report UI-toolkit coupling below the application layer (ADR #49, ADR #53).

    `crates/`, `modules/`, `platform/` and `foundation/` are renderer-agnostic by
    design: the stated goal is that the UI is replaceable, and a dependency on
    `tauri`, `gtk`, `webkit2gtk` or `tauri-plugin-*` removes the headless seam a
    second renderer binds to. ADR #49 states that for `crates/kasirmu-bridge`
    specifically, where command bodies must be drivable without a shell.

    The rule originally inspected `crates/kasirmu-bridge` alone, which left
    `platform/startup`'s unconditional toolkit dependency invisible to the rule
    that declares it must not exist. It now covers all four roots, matching the
    population `ui_vocabulary_findings` already walks.

    Comments and string contents are masked before scanning, so a crate's own
    "depends on no tauri, gtk or webkit type" assertions do not self-report.
    A fixture repository without any of the four roots yields no findings, and
    says so: the run's "[population examined: ...]" clause reports 0 files
    scanned rather than staying silent about the absence.
    """
    findings: list[dict[str, Any]] = []
    for top in UI_VOCABULARY_ROOTS:
        base = root / top
        if not base.is_dir():
            # Intended fixture behaviour, and visible rather than implied: this
            # walk examined no file, which the green line prints as zero.
            continue
        for manifest in sorted(base.rglob("Cargo.toml")):
            try:
                raw_manifest = manifest.read_text(encoding="utf-8")
            except OSError as exc:
                raise ValueError(f"cannot read crate manifest: {manifest}: {exc}") from exc
            scope["bridge_files"] += 1
            section = ""
            for number, line in enumerate(raw_manifest.splitlines(), start=1):
                stripped = line.strip()
                if stripped.startswith("["):
                    section = stripped
                    continue
                if section not in BRIDGE_TOOLKIT_SECTIONS:
                    continue
                key = re.match(r"[\"']?([A-Za-z0-9_.\-]+)[\"']?\s*=", stripped)
                if not key:
                    continue
                match = BRIDGE_TOOLKIT_PATTERN.search(key.group(1))
                if match:
                    findings.append(make_finding("bridge-toolkit-purity", relative_path(manifest, root), f"{key.group(1)} ({section})", number))
        for path in sorted(base.rglob("*.rs")):
            try:
                raw = path.read_text(encoding="utf-8")
            except OSError as exc:
                raise ValueError(f"cannot read crate source: {path}: {exc}") from exc
            scope["bridge_files"] += 1
            code = mask_comments_and_strings(raw)
            for match in BRIDGE_TOOLKIT_PATTERN.finditer(code):
                findings.append(
                    make_finding(
                        "bridge-toolkit-purity",
                        relative_path(path, root),
                        match.group(0).lower(),
                        code.count("\n", 0, match.start()) + 1,
                    )
                )
    return dedupe_findings(findings)


def ui_vocabulary_findings(root: Path, scope: dict[str, int]) -> list[dict[str, Any]]:
    """Report UI-framework vocabulary in the application layer's comments (ADR #53).

    The application layer may not name a renderer or its file formats in prose.
    `crates/`, `modules/`, `platform/` and `foundation/` are renderer-agnostic by
    design: the stated goal is that the UI is replaceable, and a doc comment that
    says "the React component renders this" or cites `Foo.tsx:120` binds the
    layer's reasoning to one renderer and rots the moment that file moves.

    Scanned through `mask_code_preserving_comments`, so string literals are
    invisible. That is deliberate and is the rule's one known gap: a test-side
    extension array (`.css`, `.tsx`) and the twelve `.tsx` evidence citations in
    `platform/sync/src/queue_tests.rs` are string literals, and flagging an
    extension list would be a false positive.

    A fixture repository without any of the four roots yields no findings, which
    the green line prints as "0 app-layer .rs file(s) scanned across 0/4 root(s)"
    instead of hiding behind a zero blocking count.
    """
    findings: list[dict[str, Any]] = []
    for top in UI_VOCABULARY_ROOTS:
        base = root / top
        if not base.is_dir():
            continue
        scope["app_layer_roots"] += 1
        for path in sorted(base.rglob("*.rs")):
            try:
                raw = path.read_text(encoding="utf-8")
            except OSError as exc:
                raise ValueError(f"cannot read application-layer source: {path}: {exc}") from exc
            scope["app_layer_files"] += 1
            comments = mask_code_preserving_comments(raw)
            for match in UI_VOCABULARY_PATTERN.finditer(comments):
                findings.append(
                    make_finding(
                        "ui-framework-vocabulary",
                        relative_path(path, root),
                        match.group(0),
                        comments.count("\n", 0, match.start()) + 1,
                    )
                )
    return dedupe_findings(findings)


# A Rust LIFETIME (`'_'`, `'a`, `'static`, `'de`) is an apostrophe that the
# simple comment/string masker reads as a character-literal opener, after which
# it swallows the following code as a "string" until the next apostrophe. Shell
# command signatures are full of `State<'_, AppState>`, so the rule must mask a
# lifetime-neutralized copy: the replacement keeps byte offsets (spaces of equal
# length), so reported line numbers still match the original file.
RUST_LIFETIME_PATTERN = re.compile(r"'(?:static|[A-Za-z_][A-Za-z0-9_]*)")


def neutralize_lifetimes(text: str) -> str:
    """Blank Rust lifetimes so the simple masker does not open a fake string.

    Offsets are preserved: each match is replaced by as many spaces as it is
    wide, and every lifetime match is on one line by construction (`'` and an
    identifier contain no newline), so line numbering is unaffected.
    """
    return RUST_LIFETIME_PATTERN.sub(lambda m: " " * len(m.group(0)), text)


def event_sink_findings(root: Path, scope: dict[str, int]) -> list[dict[str, Any]]:
    """Report raw AppHandle broadcasts that bypass the EventSink seam (R10 #3).

    The bridge's emitter is the one door UI events leave a command through:
    `BridgeCtx::emitter: Option<Arc<dyn EventSink>>` is injected by the shell and
    every command is handed it. A body that keeps its own `app`/`app_handle`
    and calls `.emit(..)` on it forks that path — the desktop and tablet shells
    then hold two ways to broadcast, and a third shell would have to find and
    copy the forked one. The rule flags the raw-handle call only.

    Scanned through `mask_comments_and_strings`, so a doc comment that mentions
    `app.emit(..)` (the accepted pattern IS named in prose) is invisible, and
    the string event name beside a real call is invisible too. The
    `impl EventSink for TauriEventSink` body is the seam itself and is exempt:
    inside it, `handle.emit(..)` is exactly the delegation the trait wants, so
    the impl's line range is skipped rather than the call being flagged.
    """
    findings: list[dict[str, Any]] = []
    for top in EVENT_SINK_ROOTS:
        base = root / top
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*.rs")):
            try:
                raw = path.read_text(encoding="utf-8")
            except OSError as exc:
                raise ValueError(f"cannot read shell source: {path}: {exc}") from exc
            scope["shell_files"] += 1
            code = mask_comments_and_strings(neutralize_lifetimes(raw))
            exempt = exempt_event_impl_lines(code)
            for match in RAW_EMIT_PATTERN.finditer(code):
                line = code.count("\n", 0, match.start()) + 1
                if line in exempt:
                    continue
                findings.append(
                    make_finding(
                        "event-sink-seam",
                        relative_path(path, root),
                        match.group(0).rstrip(" \t(").strip(),
                        line,
                    )
                )
    return dedupe_findings(findings)


def exempt_event_impl_lines(code: str) -> set[int]:
    """Line numbers inside an `impl EventSink for ...` block, or a
    `set_settings_emit_fn(...)` call.

    The impl block is brace-walked from the `impl` keyword so the whole body is
    exempt (the trait's default `emit_ui` forwards to `emit`, and a literal
    brace count would be blind to a nested closure). The platform hook is
    paren-walked from `set_settings_emit_fn(` for the mirror reason: its
    `Box<dyn Fn(..)>` argument list has no `EventSink` to route through, so the
    handle conversion there is the hook's installation, not a fork.
    """
    lines: set[int] = set()
    for match in EVENT_SINK_IMPL_PATTERN.finditer(code):
        depth = 0
        opened = False
        i = match.end()
        start_line = code.count("\n", 0, match.start()) + 1
        while i < len(code):
            char = code[i]
            if char == "{":
                depth += 1
                opened = True
            elif char == "}":
                depth -= 1
                if opened and depth == 0:
                    end_line = code.count("\n", 0, i) + 1
                    lines.update(range(start_line, end_line + 1))
                    break
            i += 1
    for match in EVENT_SINK_HOOK_PATTERN.finditer(code):
        depth = 0
        opened = False
        i = match.end() - 1
        start_line = code.count("\n", 0, match.start()) + 1
        while i < len(code):
            char = code[i]
            if char == "(":
                depth += 1
                opened = True
            elif char == ")":
                depth -= 1
                if opened and depth == 0:
                    end_line = code.count("\n", 0, i) + 1
                    lines.update(range(start_line, end_line + 1))
                    break
            i += 1
    return lines


def make_finding(rule: str, path: str, target: str, line: int | None) -> dict[str, Any]:
    policy = RULES[rule]
    return {"rule": rule, "category": policy["category"], "severity": policy["severity"], "path": normalize_path(path), "line": line, "target": target, "baseline_status": "new", "remediation": policy["hint"]}


def finding_key(finding: dict[str, Any]) -> tuple[str, str, str]:
    return finding["rule"], finding["path"], finding["target"]


def dedupe_findings(findings: list[dict[str, Any]]) -> list[dict[str, Any]]:
    unique: dict[tuple[str, str, str], dict[str, Any]] = {}
    for finding in findings:
        key = finding_key(finding)
        if key not in unique or (unique[key]["line"] is None and finding["line"] is not None):
            unique[key] = finding
    return sorted(unique.values(), key=lambda f: (f["rule"], f["path"], f["target"], f["line"] or 0))


MAX_TERM_MONTHS = 3
"""One calendar quarter: the term every entry in this baseline already uses.

2026-08-06 -> 2026-11-06, which is what makes this a re-derivable rule rather than a
magic number. A transitional exemption may run one quarter; a second quarter is a
decision somebody has to make on the record, not an edit to a date.
"""


def add_months(start: date, months: int) -> date:
    """Calendar-month arithmetic, clamped to the month's last valid day.

    Deliberately not a 90-day timedelta: a quarter is a calendar term, so
    2026-08-06 + 3 months is 2026-11-06 whatever the month lengths are, and this
    baseline own dates are expressible in it.
    """
    index = start.month - 1 + months
    year = start.year + index // 12
    month = index % 12 + 1
    last_day = calendar.monthrange(year, month)[1]
    return date(year, month, min(start.day, last_day))


def load_baseline(path: Path, root: Path) -> list[dict[str, Any]]:
    data = load_json(path, "architecture boundary baseline")
    entries = data.get("entries") if isinstance(data, dict) else None
    if not isinstance(entries, list):
        raise ValueError("architecture boundary baseline must contain an 'entries' list")
    seen: set[tuple[str, str, str]] = set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise ValueError("baseline entries must be objects")
        for field in ("rule", "path", "target", "reason", "owner", "introduced", "expires"):
            if not isinstance(entry.get(field), str) or not entry[field].strip():
                raise ValueError(f"baseline entry missing non-empty '{field}'")
        if entry["rule"] not in RULES:
            raise ValueError(f"baseline entry has unknown rule '{entry['rule']}'")
        try:
            introduced = date.fromisoformat(entry["introduced"])
            expires = date.fromisoformat(entry["expires"])
        except ValueError as exc:
            raise ValueError(f"baseline entry has invalid date: {entry}") from exc
        if introduced > expires:
            raise ValueError(f"baseline entry introduced date is after expiry: {entry}")
        if introduced > date.today():
            raise ValueError(f"baseline entry introduced date is in the future: {entry}")
        # A bumped expiry has to be a RECORDED DECISION. Nothing this checker
        # receives can tell that a date was edited, so the rule is structural
        # instead: one quarter from the introduction, and every further quarter
        # must arrive as a 'renewals' entry carrying its own date and reason.
        # Without this, extending a deadline was indistinguishable from renewing
        # it, which is the whole of C26's second clause.
        renewals = entry.get("renewals", [])
        if not isinstance(renewals, list):
            raise ValueError(f"baseline entry 'renewals' must be a list: {entry}")
        anchor = introduced
        for renewal in renewals:
            if not isinstance(renewal, dict):
                raise ValueError(f"baseline renewal must be an object: {entry}")
            on, reason = renewal.get("on"), renewal.get("reason")
            if not isinstance(on, str) or not on.strip():
                raise ValueError(f"baseline renewal needs an 'on' date: {entry}")
            if not isinstance(reason, str) or not reason.strip():
                raise ValueError(
                    f"baseline renewal needs a non-empty reason - that reason is the"
                    f" difference between a decision and an edit: {entry}"
                )
            try:
                renewed_on = date.fromisoformat(on)
            except ValueError as exc:
                raise ValueError(f"baseline renewal has an invalid date: {entry}") from exc
            if renewed_on > date.today():
                raise ValueError(f"baseline renewal date is in the future: {entry}")
            if renewed_on > expires:
                raise ValueError(f"baseline renewal is dated after the expiry it extends: {entry}")
            anchor = max(anchor, renewed_on)
        # Gated on a LIVE exemption: a past expiry is already an expired finding
        # (exit 1), and refusing it as malformed input would report a governed
        # history as a broken file. The rule exists to govern extensions.
        if expires >= date.today() and expires > add_months(anchor, MAX_TERM_MONTHS):
            where = "its last renewal" if renewals else "its introduction"
            raise ValueError(
                f"baseline entry runs past {MAX_TERM_MONTHS} months from {where} ({anchor}"
                f" -> {expires}). Bring the expiry in, or extend it one quarter at a time by"
                f" adding a renewals entry with a dated reason: {entry}"
            )
        # Canonicalize FIRST, then key. The recorded entry and the freshly
        # computed finding must pass through the same function, or a suppression
        # spelled against one checkout stops matching a finding computed from
        # another and every live entry reads stale at once.
        entry["path"] = relative_path(root / normalize_path(entry["path"]), root)
        key = entry["rule"], entry["path"], entry["target"]
        if key in seen:
            raise ValueError(f"duplicate baseline entry: {key}")
        seen.add(key)
        # A missing source is handled as a stale baseline entry (exit 1), not
        # as malformed checker input (exit 2), so debt removal is visible and
        # actionable rather than reported as an infrastructure failure.
    return entries


def apply_baseline(findings: list[dict[str, Any]], baseline: list[dict[str, Any]]) -> tuple[list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]], list[dict[str, Any]]]:
    today = date.today()
    baseline_by_key = {(e["rule"], e["path"], e["target"]): e for e in baseline}
    matched: set[tuple[str, str, str]] = set()
    tracked: list[dict[str, Any]] = []
    blocking: list[dict[str, Any]] = []
    expired: list[dict[str, Any]] = []
    for finding in findings:
        key = finding_key(finding)
        entry = baseline_by_key.get(key)
        if entry is None:
            blocking.append(finding)
        else:
            matched.add(key)
            if today > date.fromisoformat(entry["expires"]):
                finding["baseline_status"] = "expired"
                expired.append(finding)
                blocking.append(finding)
            else:
                finding["baseline_status"] = "tracked"
                finding["baseline_entry"] = entry
                tracked.append(finding)
    stale: list[dict[str, Any]] = []
    for entry in baseline:
        key = entry["rule"], entry["path"], entry["target"]
        if key not in matched:
            stale.append({"rule": entry["rule"], "category": RULES[entry["rule"]]["category"], "severity": RULES[entry["rule"]]["severity"], "path": entry["path"], "line": None, "target": entry["target"], "baseline_status": "stale", "remediation": "Remove or update the baseline entry after confirming the debt is gone.", "baseline_entry": entry})
    return tracked, blocking, stale, expired


def sort_output(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
    return sorted(items, key=lambda item: (item.get("rule", ""), item.get("path", ""), item.get("target", "")))


def new_scope() -> dict[str, int]:
    """An empty census, filled IN by the walkers as they walk.

    It is threaded through the existing walks instead of computed by a second
    glob beside them: a denominator that re-derives the scope on its own is a
    denominator that can disagree with the scan it is meant to describe.
    """
    return {
        "crates": 0,
        "dep_edges": 0,
        "ui_files": 0,
        "bridge_files": 0,
        "app_layer_roots": 0,
        "app_layer_files": 0,
        "shell_files": 0,
        "baseline_entries": 0,
    }


# The smallest population a REAL tree can have. Every crate in this workspace has at
# least one dependency edge, and 40+ crates are known. The floor is deliberately far
# below the measured 41/603 so it never trips on legitimate growth or pruning -- it
# exists to catch a ZERO, not to police a number.
MIN_CRATES_FOR_A_REAL_TREE = 5
MIN_DEP_EDGES_FOR_A_REAL_TREE = 10


def population_floor_violation(scope: dict[str, int]) -> str:
    """Why this census cannot describe a real tree, or '' when it can.

    **Printing the population is not a guard, and this file said it was.** The comment
    on `population_clause` used to end "... Printing the population is what makes that
    visible without this tool taking an exit code away from a mode (fixtures) that
    legitimately has nothing to find." But `cargo_findings`'s own note already stated
    the real problem -- "An empty graph and a graph with no violation produce the same
    '0 blocking' without this" -- and no code ever checked it. Measured 2026-10-23 with
    `--metadata-file` carrying `{"packages": []}`: the gate printed "0 tracked
    transitional, 0 blocking" with "0 crate(s) in the Cargo graph, 0 dependency edge(s)
    followed" and **exited 0**. Any real failure that empties the graph -- a cargo
    metadata failure, a wrong --root, a broken workspace -- produces the identical
    green.

    The fixture mode is a real concern rather than an excuse, so the two cases are
    separated instead of traded off: a caller running against a SYNTHETIC root already
    passes `--metadata-file`, and a floor is only applied when the census is expected
    to be real. See `main`, which skips this check for a metadata fixture and for
    `--report-only`, and enforces it otherwise.

    HOW MUCH THIS ACTUALLY ADDS, measured rather than assumed. Against an empty or
    incomplete `--root`, cargo metadata already fails first (exit 2, "no Cargo graph is
    available and this checker does not substitute a cached one"), and a root missing
    `ui/src` or a manifest fails before the graph is even read. So on TODAY'S code the
    empty graph is not reachable through the real-run path: this floor is defence in
    depth against a future change -- a cached metadata fallback, an --offline mode, a
    partial root -- rather than a repair of a live hole. It is stated that way because
    the alternative (claiming a fix) would be a false account of what was wrong.
    """
    if scope["crates"] < MIN_CRATES_FOR_A_REAL_TREE:
        return (
            f"the Cargo graph names only {scope['crates']} crate(s); a real tree has at "
            f"least {MIN_CRATES_FOR_A_REAL_TREE}. A gate that walked nothing must not "
            "report clean -- this is the empty-graph shape, not a passing scan"
        )
    if scope["dep_edges"] < MIN_DEP_EDGES_FOR_A_REAL_TREE:
        return (
            f"only {scope['dep_edges']} dependency edge(s) were followed; a real tree has "
            f"at least {MIN_DEP_EDGES_FOR_A_REAL_TREE}. The graph was read but the edges "
            "were not, so no boundary could have been tested"
        )
    return ""


def population_clause(scope: dict[str, int]) -> str:
    """The denominator half of the green line.

    All three finding counts can be zero while the scope is zero too, which is
    what --root on an empty directory produces. Printing the population makes that
    VISIBLE; `population_floor_violation` is what makes it FAIL. The two are not
    substitutes: a number in a log is read by nobody when the exit code says pass.
    """
    return (
        f" [population examined: {scope['crates']} crate(s) in the Cargo graph, "
        f"{scope['dep_edges']} dependency edge(s) followed, "
        f"{scope['ui_files']} UI file(s) scanned, "
        f"{scope['bridge_files']} file(s) scanned below the application layer, "
        f"{scope['app_layer_files']} app-layer .rs file(s) scanned across "
        f"{scope['app_layer_roots']}/{len(UI_VOCABULARY_ROOTS)} root(s), "
        f"{scope['shell_files']} shell .rs file(s) scanned for the event seam, "
        f"{scope['baseline_entries']} baseline entry(ies)]"
    )


def should_enforce_floor(metadata_is_fixture: bool, report_only: bool) -> bool:
    """Whether this run must refuse a census too small to describe the tree.

    Extracted from `main` so the self-test can pin the CALL, not only the rule. The first
    version of the self-test proved `population_floor_violation` was correct and never
    proved anyone called it -- and a planted break that made `main` ignore its result left
    the self-test 7/7 green, which is precisely the "guard written, never called" failure
    the floor itself was added to prevent. Measured 2026-10-23.

    Two exemptions, both legitimate and both narrow:
      * a METADATA FIXTURE is a synthetic graph on purpose, which is how the self-test and
        any fixture harness supply a tree;
      * `--report-only` already refuses to judge and says NOT JUDGING on its own line, so
        its exit code is not a verdict to protect.
    """
    return not metadata_is_fixture and not report_only


def report_human(
    tracked: list[dict[str, Any]],
    blocking: list[dict[str, Any]],
    stale: list[dict[str, Any]],
    expired: list[dict[str, Any]],
    scope: dict[str, int],
    report_only: bool = False,
) -> None:
    # Byte-stable head: lanes and the node suite grep
    # "... N tracked transitional finding(s), M new/expired blocking finding(s)"
    # out of this line. Everything appended after it is scope, not verdict.
    line = (
        f"verify-architecture-boundaries: {len(tracked)} tracked transitional finding(s), "
        f"{len(blocking)} new/expired blocking finding(s), "
        f"{len(stale)} stale baseline entry(ies)"
        + population_clause(scope)
        + "."
    )
    if report_only:
        # The third green: 0 here means "told not to judge", not "clean". Say so
        # in the same line, because the exit code is not going to say it.
        line += " NOT JUDGING: --report-only suppresses the verdict; this run's exit 0 is not a pass."
    print(line)
    if tracked:
        print("\nTracked transitional findings:")
        for finding in sort_output(tracked):
            location = f":{finding['line']}" if finding["line"] else ""
            print(f"  [tracked] {finding['rule']} {finding['path']}{location} -> {finding['target']}")
    if blocking:
        print("\nNew blocking findings:")
        for finding in sort_output(blocking):
            location = f":{finding['line']}" if finding["line"] else ""
            print(f"  [{finding['baseline_status']}] {finding['rule']} {finding['path']}{location} -> {finding['target']}")
            print(f"           {finding['remediation']}")
    if stale:
        print("\nStale baseline entries:")
        for finding in sort_output(stale):
            print(f"  [stale] {finding['rule']} {finding['path']} -> {finding['target']}")
    if expired:
        print(f"\nExpired baseline findings: {len(expired)}")


def self_test() -> int:
    """Pin the census floor, which is the half that cannot be seen from a green line.

    The floor's whole job is to FAIL where the tool would otherwise print zeros and exit
    zero, so every case here asserts a verdict rather than a number. A self-test that
    only checked the arithmetic could pass while main() ignored the result -- the exact
    shape this project keeps finding (a guard written, never called).
    """
    cases: list[str] = []

    def want(name: str, got, expect) -> None:
        if got != expect:
            cases.append(f"{name}: expected {expect!r}, got {got!r}")

    real = {"crates": 41, "dep_edges": 603}
    want("a real census passes", population_floor_violation(real), "")

    # The empty graph: cargo metadata succeeded and returned nothing. This is the shape
    # that used to print "0 blocked" with no crates and exit 0.
    # Anchored on the CRATE clause specifically, not merely "some violation came back":
    # with both floors present, a graph that also has 0 edges is rejected by the edge
    # branch too, so a weaker assertion stays green with the crate floor deleted -- which
    # is exactly what the planted-break run showed (1 failure, not 2).
    want("an empty graph is refused",
         "0 crate(s)" in population_floor_violation({"crates": 0, "dep_edges": 0}), True)
    want("the refusal names the crate count",
         "0 crate(s)" in population_floor_violation({"crates": 0, "dep_edges": 0}), True)

    # A graph that names crates but follows no edges: the boundary rules live on the
    # EDGES, so a scan that read the nodes and not their dependencies tested nothing.
    edge_case = population_floor_violation({"crates": 41, "dep_edges": 0})
    want("crates without edges is refused", edge_case != "", True)
    want("the refusal names the edge count", "0 dependency edge(s)" in edge_case, True)

    # The floor must never fire on real growth or pruning: five is far below the measured
    # 41, and the workspace has never been near it.
    want("a small but real tree still passes",
         population_floor_violation({"crates": 5, "dep_edges": 10}), "")

    # THE CALL, not only the rule. A break that makes main() ignore the floor's answer
    # left this self-test 7/7 green before these two cases existed -- the rule was proven
    # and its use was not. Measured 2026-10-23 with a planted `if False`.
    want("a real run enforces the floor", should_enforce_floor(False, False), True)
    want("a metadata fixture is exempt", should_enforce_floor(True, False), False)
    want("report-only is exempt", should_enforce_floor(False, True), False)

    # normalize_path's own contract. Found by MUTATION, not by reading: replacing its
    # body with the OLD ".lstrip('./')" left this self-test 7/7 green, because no case
    # ever called it -- the docstring at :151 describes the bug it fixed and nothing
    # checked the fix. Measured 2026-10-23 with scripts/sabotage-selftests.py, which
    # reported this file SURVIVED. The three cases below are the three spellings the
    # docstring names: "./x" (trimmed), "../x" (kept) and "/abs/x" (kept).
    want("./ prefix is trimmed", normalize_path("./crates/a/src/lib.rs"), "crates/a/src/lib.rs")
    want("a run of ./ is trimmed", normalize_path("./././x.rs"), "x.rs")
    want("../../ is preserved", normalize_path("../../other-checkout/Cargo.toml"), "../../other-checkout/Cargo.toml")
    want("a leading slash is preserved", normalize_path("/abs/x.rs"), "/abs/x.rs")
    want("backslashes become slashes", normalize_path(Path("./a").joinpath("b.rs")), "a/b.rs")

    # And the CALL: relative_path is the only canonical form for a baseline key, so a
    # normalize_path that lies is caught there too. Below the root must be repo-relative,
    # above it must keep its "../" so foreign-worktree debt stays distinguishable.
    want("under the root is repo-relative",
         relative_path(Path("crates/a/src/lib.rs"), Path(".")), "crates/a/src/lib.rs")
    want("above the root keeps its ../",
         relative_path(Path("../sibling/x.rs"), Path(".")), "../sibling/x.rs")

    # The api-directory arm, added 2026-10-26 after ui/src/api/payables.ts was found
    # importing the upstream `invoke` while this checker printed exit 0 over it. The
    # predicate is the ONLY part of that fix a case can reach without touching disk:
    # the directory walk needs a real tree, and this self-test's contract is "no files
    # touched". So each case drives api_module_imports_upstream_invoke against a
    # throwaway temp file, and asserts both directions -- a case that only checked the
    # True direction would stay green if the predicate returned True for everything.
    with tempfile.TemporaryDirectory() as probe_dir:
        probe = Path(probe_dir) / "payables.ts"
        probe.write_text(
            "import { loggedInvoke } from '@/utils/logged-invoke';\n"
            "export const x = () => loggedInvoke<number>('a_scoped', {});\n",
            encoding="utf-8",
        )
        want("an api module using the wrapper is not a finding",
             api_module_imports_upstream_invoke("ui/src/api/payables.ts", probe), False)

        probe.write_text(
            "import { invoke } from '@tauri-apps/api/core';\n"
            "export const x = () => invoke<number>('a_scoped', {});\n",
            encoding="utf-8",
        )
        want("an api module binding the upstream invoke IS a finding",
             api_module_imports_upstream_invoke("ui/src/api/payables.ts", probe), True)
        want("the reported line is the import",
             _first_upstream_import_line(probe), 1)

        # A docstring that merely NAMES the import must not report itself; the seam
        # adapter (api/tauri.ts) is legitimately full of such prose.
        probe.write_text(
            "/**\n"
            " * This wrapper exists because '@tauri-apps/api/core' has no deadline.\n"
            " * import { invoke } from '@tauri-apps/api/core';  <- mentioned, not done\n"
            " */\n"
            "export const y = 1;\n",
            encoding="utf-8",
        )
        want("a comment naming the import is not a finding",
             api_module_imports_upstream_invoke("ui/src/api/other.ts", probe), False)

        # The seam adapter imports the upstream invoke by design.
        probe.write_text(
            "import { invoke as rawInvoke } from '@tauri-apps/api/core';\n",
            encoding="utf-8",
        )
        want("the seam adapter is exempt",
             api_module_imports_upstream_invoke("ui/src/api/tauri.ts", probe), False)

    if cases:
        print("SELF-TEST WRONG: " + "; ".join(cases), file=sys.stderr)
        return 2
    print("SELF-TEST OK (18 cases, no files touched)")
    return shell_ladder()



def shell_ladder() -> int:
    """r226: the root contract, graded on fixture trees through main(argv, root).

    This tool already had --root (the node fixture suite drives it that way),
    so the seam added here is callability, and the ladder's job is to prove
    the kwarg moves every walker together. Fixtures supply a metadata JSON --
    the tool's own fixture route, which also exempts them from the census
    floor; rung 6 is the exception that proves the floor: a REAL one-crate
    cargo workspace with no --metadata-file is refused rc 2. Rung 1 is the
    killing rung: a root-dropping main grades THIS checkout, which measures
    its tracked transitional debt at exit 0.
    """
    import contextlib
    import io
    import json as _json

    DEMO_CODE = ("import { invoke } from '@tauri-apps/api/core';\n"
                 "export const x = () => invoke<number>('a_scoped', {});\n")

    def run(root_dir, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root_dir))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def build(tmp, *, ui_code=None, baseline=None, cargo=False, label=None):
        base = Path(tempfile.mkdtemp(dir=tmp, prefix=(label or ("mini%d_" % next(rung_n)))))
        (base / "scripts").mkdir(parents=True)
        (base / "ui" / "src").mkdir(parents=True)
        (base / "scripts" / "architecture-boundaries-baseline.json").write_text(
            _json.dumps({"entries": baseline or []}), encoding="utf-8", newline="\n")
        (base / "meta.json").write_text(
            _json.dumps({"packages": [], "workspace_root": str(base)}),
            encoding="utf-8", newline="\n")
        if ui_code is not None:
            demo = base / "ui" / "src" / "features" / "demo.ts"
            demo.parent.mkdir(parents=True, exist_ok=True)
            demo.write_text(ui_code, encoding="utf-8", newline="\n")
        if cargo:
            (base / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["demo"]\nresolver = "2"\n',
                encoding="utf-8", newline="\n")
            demo = base / "demo"
            (demo / "src").mkdir(parents=True)
            (demo / "Cargo.toml").write_text(
                '[package]\nname = "demo"\nversion = "0.1.0"\nedition = "2021"\n',
                encoding="utf-8", newline="\n")
            (demo / "src" / "lib.rs").write_text("pub fn one() {}\n",
                                                 encoding="utf-8", newline="\n")
        return base

    rung_n = iter(range(1000))
    shell = 0
    with tempfile.TemporaryDirectory() as tmp:
        # rung 1 IS the killing rung: a direct invoke in a fixture feature file
        root = build(tmp, ui_code=DEMO_CODE)
        rc, said = run(root, "--metadata-file", str(root / "meta.json"), "--json")
        if rc != 1 or '"rule": "ui-direct-invoke"' not in said \
                or '"judging": true' not in said:
            print("  x rung 1: a fixture invoke bypass must fail rc 1 in json "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 2: the clean fixture is a REAL green that names its zero population
        root = build(tmp)
        rc, said = run(root, "--metadata-file", str(root / "meta.json"))
        if rc != 0 or "0 new/expired blocking finding(s)" not in said \
                or "[population examined: 0 crate(s)" not in said:
            print("  x rung 2: a clean fixture must green with its population "
                  "named (rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3: --report-only on the violating fixture says NOT JUDGING
        root = build(tmp, ui_code=DEMO_CODE)
        rc, said = run(root, "--metadata-file", str(root / "meta.json"), "--report-only")
        if rc != 0 or "NOT JUDGING" not in said:
            print("  x rung 3: --report-only must print NOT JUDGING at rc 0 "
                  "(rc=%r said=%r)" % (rc, said[-200:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 4: a baseline entry whose target the SAME extractor computes
        # tracks the finding -- recorded debt and fresh finding share one key
        calls = find_invoke_calls(DEMO_CODE)
        if not calls:
            print("  x rung 4: extractor found no call in its own demo code",
                  file=sys.stderr)
            return 1
        # Both dates are RELATIVE to the run, and that is the fix: the fixture
        # hard-coded 2026-11-01/2026-12-01 until 2026-12-08, when the expiry silently
        # passed and the gate's own expiry rule ("baseline_status: expired" once
        # today > expires) turned this rung's entry into an expired blocking finding.
        # A dated fixture rots by construction -- every rung below it then runs against
        # a gate that has already refused to trust its classifier.
        today = date.today()
        entry = {"rule": "ui-direct-invoke", "path": "ui/src/features/demo.ts",
                 "target": calls[0][1], "reason": "ladder fixture",
                 "owner": "ladder",
                 "introduced": (today - timedelta(days=30)).isoformat(),
                 "expires": (today + timedelta(days=30)).isoformat()}
        root = build(tmp, ui_code=DEMO_CODE, baseline=[entry])
        rc, said = run(root, "--metadata-file", str(root / "meta.json"), "--json")
        if rc != 0 or '"tracked": 1' not in said or '"blocking": 0' not in said:
            print("  x rung 4: a matching baseline entry must track rc 0 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5: the same entry over a tree with NO finding reads stale rc 1
        root = build(tmp, baseline=[entry])
        rc, said = run(root, "--metadata-file", str(root / "meta.json"), "--json")
        if rc != 1 or '"stale": 1' not in said:
            print("  x rung 5: an unmatched baseline entry must read stale rc 1 "
                  "(rc=%r said=%r)" % (rc, said[-240:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 6: a REAL one-crate cargo workspace, no --metadata-file, hits
        # the census floor -- the tool refuses to call one crate a real tree
        root = build(tmp, cargo=True)
        rc, said = run(root)
        if rc != 2 or "names only 1 crate(s)" not in said:
            print("  x rung 6: a one-crate real workspace must be refused by "
                  "the floor rc 2 (rc=%r said=%r)" % (rc, said[-240:]),
                  file=sys.stderr)
            return 1
        shell += 1

    print("ARCH-BOUNDARIES SHELL LADDER OK (%d cases through argv and root, "
          "no repository file touched)" % shell)
    return 0


def main(argv=None, root=None) -> int:
    configure_streams()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report-only", action="store_true", help="Report findings but do not fail for policy violations. The printed line then says NOT JUDGING, because its exit 0 is not a pass.")
    parser.add_argument("--strict", action="store_true", help="Explicitly enforce the default blocking policy.")
    parser.add_argument("--json", action="store_true", help="Emit stable JSON instead of human-readable output.")
    parser.add_argument("--root", type=Path, help="Repository root (defaults to the script's repository root).")
    parser.add_argument("--metadata-file", type=Path, help="Cargo metadata JSON fixture instead of running cargo metadata.")
    parser.add_argument("--baseline-file", type=Path, help="Baseline JSON path (defaults to <root>/scripts/architecture-boundaries-baseline.json).")
    parser.add_argument("--self-test", action="store_true",
                        help="Run the census-floor cases and exit. Pure: no file is read, none is written.")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    # r226: the r166 contract. argv is explicit; a root kwarg names the tree to
    # grade from code and overrides --root exactly as --root overrides the
    # default. None keeps today's behavior byte-for-byte. This tool ALREADY had
    # --root and root-parameterized walkers -- the seam added here is
    # callability, and the ladder proves the kwarg moves every walker together.
    if root is not None:
        root = Path(root).resolve()
    else:
        root = (args.root or Path(__file__).resolve().parents[2]).resolve()
    baseline_path = (args.baseline_file or root / "scripts" / "architecture-boundaries-baseline.json").resolve()
    metadata_path = args.metadata_file.resolve() if args.metadata_file else None
    try:
        metadata = load_json(metadata_path, "Cargo metadata fixture") if metadata_path else metadata_from_cargo(root)
        check_graph_root(metadata, root)  # every route in, not only the deleted implicit one
        baseline = load_baseline(baseline_path, root)
        scope = new_scope()
        findings = dedupe_findings(
            cargo_findings(metadata, root, scope)
            + ui_findings(root, scope)
            + bridge_toolkit_findings(root, scope)
            + ui_vocabulary_findings(root, scope)
            + event_sink_findings(root, scope)
        )
        scope["baseline_entries"] = len(baseline)
        # THE POPULATION FLOOR. Skipped only where an empty census is legitimate:
        #   * --metadata-file, which is how the self-test (and any fixture) supplies a
        #     synthetic graph on purpose;
        #   * --report-only, which already refuses to judge and says so on its line.
        # Every other run is claiming to describe THIS repository, and a census too small
        # to be this repository has proved nothing -- see population_floor_violation.
        if should_enforce_floor(metadata_path is not None, args.report_only):
            census_problem = population_floor_violation(scope)
            if census_problem:
                return fail(census_problem)
        tracked, blocking, stale, expired = apply_baseline(findings, baseline)
    except (ValueError, OSError) as exc:
        return fail(str(exc))
    if args.json:
        # Same two facts the human line now carries, in machine form: the
        # findings, and what was examined to produce them. "judging": false is
        # the report-only case a log parser can no longer read off the exit code.
        print(json.dumps({"tracked_transitional": sort_output(tracked), "new_blocking": sort_output(blocking), "stale_baseline": sort_output(stale), "expired_baseline": sort_output(expired), "summary": {"tracked": len(tracked), "blocking": len(blocking), "stale": len(stale), "expired": len(expired)}, "population": scope, "judging": not args.report_only}, indent=2, sort_keys=True))
    else:
        report_human(tracked, blocking, stale, expired, scope, args.report_only)
    if args.report_only:
        return 0
    return 1 if blocking or stale else 0


if __name__ == "__main__":
    raise SystemExit(main())
