#!/usr/bin/env python3
"""Verify the shell/bridge production line counts stay at or below their baselines.

Slice 2 of the core-ceiling policy (policy E, approved 2026-12-25): the core
ratchet (scripts/verify/verify-core-size.py) grades kasirmu-core, but nothing
graded the layers logic is supposed to move INTO or OUT OF around it -- the
bridge crate and the two Tauri shells' command trees. Without a ceiling here,
"extract it from core" can quietly mean "grow the shell instead", and shell
logic that belongs in the bridge (shared by both shells) or in core/a module
accumulates where only one platform can reach it.

Three budgets, one per tree:

  - bridge            crates/kasirmu-bridge/src
  - desktop_commands  apps/desktop-tauri/src/commands
  - mobile_commands   apps/mobile-tauri/src/commands

THE RULE the ceilings encode (also recorded in the baseline description):
a shell ceiling (desktop_commands / mobile_commands) may be raised only
paired with a bridge extraction -- the raise commit moves shared logic into
the bridge, so one shell's growth is bought with the shared layer taking
weight, not with a second copy. A bridge ceiling raise must name why the new
logic is not in core or a module instead. Lowering a ceiling is a deliberate
edit, exactly as in scripts/core-size-baseline.json.

The measure is the SAME classifier as verify-core-size.py, imported from the
sibling file rather than duplicated, so the two ratchets can never drift
apart on what a "line" is: non-blank lines in production .rs files, comments
and string bodies masked, whole test files (*_tests.rs, tests.rs, anything
under a tests/ directory) excluded, #[cfg(test)] module declarations and
inline blocks stripped, and cfg(test)-only module files (testing.rs,
sync_test_pins.rs -- reached only through a test-gated declaration) excluded
by the same reachability rule. A missing scope directory or a missing/invalid
ceiling FAILS: a ratchet that silently measures zero is worse than no ratchet.
Generated shims without their manifest FAIL too: excluding generated lines
while charging nothing for the manifest that generates them would hide growth.

NOT YET WIRED: this checker is deliberately not invoked from
scripts/gates.json or scripts/check.sh yet. Wiring it (and its --self-test)
into the gate runners is a coordinated gate-add done separately, so until
then verify-selftests-wired.py / gate completeness will report it as
unwired -- that is the known, recorded state, not an oversight.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import sys
from pathlib import Path

BASELINE_NAME = "shell-size-baseline.json"

#: Budget name -> production source tree, relative to the repo root.
#: Ordered: bridge first (the shared layer), then the two shells.
SCOPES = {
    "bridge": Path("crates/kasirmu-bridge/src"),
    "desktop_commands": Path("apps/desktop-tauri/src/commands"),
    "mobile_commands": Path("apps/mobile-tauri/src/commands"),
}

#: The raise rule per budget, printed on failure so the person hitting the
#: ceiling reads the rule at the moment it matters, not after raising it.
RAISE_RULES = {
    "bridge": (
        "a bridge ceiling raise must name why the new logic is not in "
        "kasirmu-core or a module instead"
    ),
    "desktop_commands": (
        "a shell ceiling may be raised only paired with a bridge extraction "
        "(move the shared logic into crates/kasirmu-bridge)"
    ),
    "mobile_commands": (
        "a shell ceiling may be raised only paired with a bridge extraction "
        "(move the shared logic into crates/kasirmu-bridge)"
    ),
}


def _load_classifier():
    """Import the classifier from the sibling verify-core-size.py.

    The hyphenated filename is not importable by name, so load it by path.
    Resolved from THIS file's location, never from --root: a fixture root in
    the self-test redirects the measured tree and the baseline, but the
    classifier is the repo's one definition of a production line.
    """
    sibling = Path(__file__).resolve().parent / "verify-core-size.py"
    spec = importlib.util.spec_from_file_location("verify_core_size", sibling)
    if spec is None or spec.loader is None:
        raise SystemExit(f"verify-shell-size: cannot load classifier from {sibling}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


_classifier = _load_classifier()
count_lines = _classifier.count_lines
is_test_file = _classifier.is_test_file
cfg_test_only_files = _classifier.cfg_test_only_files
# Same reuse for what counts as a recorded budget: a genuine non-bool int
# in range, never coerced. isinstance(True, int) is True, so the old
# isinstance check read a boolean ceiling as 1/0, and negative or absurd
# integer ceilings were graded as written -- a 10**30 ceiling passed any
# tree. One predicate for both ratchets, so they cannot drift apart.
_is_line_budget = _classifier._is_line_budget


def configure_streams() -> None:
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8")  # type: ignore[attr-defined]
        except (AttributeError, ValueError):
            pass


def fail(message: str) -> int:
    print(f"verify-shell-size: FAIL: {message}", file=sys.stderr)
    return 1


def load_json(path: Path, label: str):
    try:
        with path.open(encoding="utf-8") as handle:
            return json.load(handle)
    except FileNotFoundError:
        return None
    except UnicodeDecodeError as exc:
        raise SystemExit(f"verify-shell-size: {label} is not valid UTF-8: {exc}") from exc
    except json.JSONDecodeError as exc:
        raise SystemExit(f"verify-shell-size: {label} is not valid JSON: {exc}") from exc
    except OSError as exc:
        raise SystemExit(f"verify-shell-size: {label} is unreadable: {exc}") from exc


def measure_scope(root: Path, scope_dir: Path, excluded: set[Path] | None = None):
    """(total, file_count, per_file) for one tree, or None if it is missing."""
    source_dir = root / scope_dir
    if not source_dir.is_dir():
        return None
    per_file: list[tuple[str, int]] = []
    total = 0
    generated_seen = False
    if excluded is None:
        excluded = cfg_test_only_files(root)
    for path in sorted(source_dir.rglob("*.rs")):
        if is_test_file(path, source_dir) or path.resolve() in excluded:
            continue
        # Generated shell shims are excluded: their source of truth is
        # scripts/shell-shims/manifest.json, counted below instead, so
        # generating a shim cannot hide hand-written shell growth and
        # the manifest itself is not free.
        if "commands" in source_dir.parts and path.read_text(
            encoding="utf-8", errors="ignore"
        ).startswith("// @generated by scripts/dev/gen-shell-shims.py"):
            generated_seen = True
            continue
        count = count_lines(path, source_dir)
        per_file.append((str(path.relative_to(root)).replace("\\", "/"), count))
        total += count
    if "commands" in source_dir.parts:
        manifest = root / "scripts" / "shell-shims" / "manifest.json"
        if generated_seen and not manifest.is_file():
            raise SystemExit(
                "verify-shell-size: generated shell shims present in "
                f"{scope_dir} but scripts/shell-shims/manifest.json is "
                "missing or not a file; refusing to exclude generated "
                "lines without counting the manifest that generates them."
            )
        if manifest.is_file():
            try:
                manifest_text = manifest.read_text(encoding="utf-8")
            except (OSError, UnicodeDecodeError) as exc:
                raise SystemExit(
                    "verify-shell-size: scripts/shell-shims/manifest.json "
                    f"is unreadable: {exc}"
                ) from exc
            counted = sum(
                1 for line in manifest_text.splitlines() if line.strip()
            )
            per_file.append(("scripts/shell-shims/manifest.json (counted)", counted))
            total += counted
    return total, len(per_file), per_file


def measure(root: Path) -> dict:
    # One repo-wide reachability scan for all three scopes: a cfg(test)
    # declaration naming a file inside a scope can live outside it.
    excluded = cfg_test_only_files(root)
    return {
        name: measure_scope(root, scope_dir, excluded)
        for name, scope_dir in SCOPES.items()
    }


def _rel(path: Path, root: Path) -> str:
    try:
        return str(path.relative_to(root))
    except ValueError:
        return str(path)


def baseline_document(measured: dict, description: str | None = None) -> dict:
    document = {
        "schema_version": 1,
        "description": description or (
            "Ceilings for the shell/bridge production line counts (core-ceiling "
            "policy E, Slice 2, approved 2026-12-25). "
            "scripts/verify/verify-shell-size.py fails when a measured count "
            "rises above its ceiling. RULE: a shell ceiling (desktop_commands / "
            "mobile_commands) may be raised only paired with a bridge "
            "extraction; a bridge ceiling raise must name why the new logic is "
            "not in kasirmu-core or a module instead. Lowering a ceiling is a "
            "deliberate edit. NOT YET WIRED into scripts/gates.json or "
            "scripts/check.sh: wiring is a coordinated gate-add done separately."
        ),
        "measure": (
            "non-blank lines in production .rs files per tree, comments/strings "
            "masked, test files, #[cfg(test)] module declarations/blocks, and "
            "cfg(test)-only module files excluded "
            "(same classifier as scripts/verify/verify-core-size.py)"
        ),
    }
    for name, scope_dir in SCOPES.items():
        total, file_count, _per_file = measured[name]
        document[name] = {
            "source": str(scope_dir).replace("\\", "/"),
            "ceiling": total,
            "measured_files": file_count,
        }
    return document


def main(argv=None, root=None) -> int:
    """argv/root parameterized like verify-core-size.py: root redirects the
    measured trees AND the baseline, so fixtures grade fixture trees."""
    configure_streams()
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, help="Repository root (defaults to the script parent).")
    parser.add_argument("--baseline-file", type=Path, help="Baseline JSON path.")
    parser.add_argument("--json", action="store_true", help="Emit stable JSON.")
    parser.add_argument("--emit-baseline", action="store_true",
                        help="Rewrite the baseline from the current counts (keeps an existing description).")
    parser.add_argument("--self-test", action="store_true", help="Run the built-in fixture tests and exit.")
    parser.add_argument("--files", action="store_true", help="List per-file counts (report-only).")
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    root = Path(root).resolve() if root is not None else (
        args.root or Path(__file__).resolve().parents[2])
    baseline_path = args.baseline_file or (root / "scripts" / BASELINE_NAME)
    measured = measure(root)

    missing = [name for name, result in measured.items() if result is None]
    if missing:
        return fail(
            "scope director"
            + ("y" if len(missing) == 1 else "ies")
            + " missing: "
            + ", ".join(f"{name} ({SCOPES[name]})" for name in missing)
            + "; a ratchet that measures a missing tree as zero is not a pass. "
            "Fix the tree or update SCOPES in scripts/verify/verify-shell-size.py."
        )

    if args.emit_baseline:
        # Preserve an existing description: it carries the raise rule and any
        # raise history, which a re-measure must not silently erase (the
        # core baseline records exactly that accident).
        existing = load_json(baseline_path, "baseline") or {}
        description = existing.get("description") if isinstance(existing, dict) else None
        document = baseline_document(measured, description)
        baseline_path.parent.mkdir(parents=True, exist_ok=True)
        baseline_path.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
        summary = ", ".join(
            f"{name} {measured[name][0]} ({measured[name][1]} files)" for name in SCOPES)
        print(f"verify-shell-size: wrote baseline ({summary})")
        return 0

    if args.files:
        for name in SCOPES:
            total, file_count, per_file = measured[name]
            for rel, count in per_file:
                print(f"{count:6d}  {rel}")
            print(f"{total:6d}  TOTAL {name} ({file_count} files)")
        return 0

    baseline = load_json(baseline_path, "baseline")
    if baseline is None and not baseline_path.exists():
        return fail(f"baseline missing at {baseline_path}; run --emit-baseline")
    if not isinstance(baseline, dict):
        return fail(
            f"baseline at {_rel(baseline_path, root)} must be a JSON object "
            f"(got {type(baseline).__name__}); refusing to grade against a "
            "malformed baseline."
        )

    rows = {}
    for name in SCOPES:
        entry = baseline.get(name)
        if entry is not None and not isinstance(entry, dict):
            return fail(
                f"baseline entry for {name!r} must be a JSON object with a "
                f"ceiling (got {entry!r}) at {_rel(baseline_path, root)}; "
                "refusing to grade against a malformed baseline."
            )
        ceiling = entry.get("ceiling") if isinstance(entry, dict) else None
        if ceiling is None and not (isinstance(entry, dict) and "ceiling" in entry):
            return fail(
                f"baseline has no integer ceiling for {name!r} at "
                f"{_rel(baseline_path, root)}; refusing to grade against a "
                "missing ceiling (run --emit-baseline to rewrite it)."
            )
        if not _is_line_budget(ceiling):
            return fail(
                f"baseline ceiling for {name!r} must be a non-negative "
                f"integer line budget (got {ceiling!r}) at "
                f"{_rel(baseline_path, root)}; refusing to coerce it."
            )
        total, file_count, _per_file = measured[name]
        rows[name] = {
            "measured": total,
            "ceiling": ceiling,
            "delta": total - ceiling,
            "measured_files": file_count,
            "baseline_files": entry.get("measured_files"),
            "source": str(SCOPES[name]).replace("\\", "/"),
            "ok": total <= ceiling,
        }

    over = [name for name, row in rows.items() if not row["ok"]]
    if args.json:
        print(json.dumps({"scopes": rows, "ok": not over}, indent=2))
    else:
        for name, row in rows.items():
            delta = row["delta"]
            headroom = f"+{delta} over" if delta > 0 else f"{delta} lines, headroom {-delta}"
            stream = sys.stderr if delta > 0 else sys.stdout
            print(
                f"verify-shell-size: {name} measured {row['measured']} vs "
                f"ceiling {row['ceiling']} ({headroom}) "
                f"[{row['measured_files']} files, {row['source']}]",
                file=stream,
            )
        if not over:
            print("verify-shell-size: OK (all shell/bridge budgets at or below ceiling)")

    if over:
        details = "; ".join(
            f"{name} grew by {rows[name]['delta']} production line(s) above its "
            f"{rows[name]['ceiling']}-line ceiling -- {RAISE_RULES[name]}"
            for name in over
        )
        return fail(
            details
            + f". Or lower the count; any ceiling edit goes in "
            f"{_rel(baseline_path, root)} in a commit that says why."
        )
    return 0


def self_test() -> int:
    """Synthetic-fixture ladder: pass at ceiling, fail above, tests excluded."""
    import contextlib
    import io
    import tempfile

    cases = 0
    failures = 0

    def rung(label, actual, expected):
        nonlocal cases, failures
        cases += 1
        if actual != expected:
            failures += 1
            print(f"verify-shell-size self-test: {label}: got {actual!r}, want {expected!r}",
                  file=sys.stderr)

    def run(root: Path):
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = main(argv=[], root=root)
        return rc, out.getvalue() + err.getvalue()

    # Fixture trees. Counts by construction (non-blank, masked, test-stripped):
    #   bridge lib.rs: 4 code lines; the comment, blank line, the inline
    #     #[cfg(test)] block, and the #[cfg(test)] pub(crate) mod testing;
    #     declaration do not count. big_tests.rs, tests/extra.rs, and the
    #     cfg(test)-only testing.rs are whole test files and must not count.
    #   desktop mod.rs: 2 code lines (a string body with braces is masked);
    #     its cfg(test)-only test_pins.rs must not count either.
    #   mobile mod.rs: 1 code line; the #[cfg(test)] #[path] pub(crate) mod
    #     testing; declaration and its *_tests.rs target must not count.
    bridge_src = (
        "// a comment is not a line of code\n"
        "pub fn a() {}\n"
        "\n"
        "pub fn b() {\n"
        "    a();\n"
        "}\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    #[test]\n"
        "    fn t() { assert!(true); }\n"
        "}\n"
        "#[cfg(test)]\n"
        "pub(crate) mod testing;\n"
    )  # 4 production lines: fn a, fn b {, a();, }
    desktop_src = (
        'pub fn c() { let s = "}}}"; }\n'
        "pub fn d() {}\n"
        "#[cfg(test)]\n"
        '#[path = "test_pins.rs"]\n'
        "mod test_pins;\n"
    )  # 2 lines
    mobile_src = (
        "pub fn e() {}\n"
        "#[cfg(test)]\n"
        '#[path = "testing_tests.rs"]\n'
        "pub(crate) mod testing;\n"
    )  # 1 line
    test_src = "\n".join(f"fn helper_{i}() {{}}" for i in range(50)) + "\n"

    def build(root: Path, ceilings: dict | None) -> None:
        files = {
            "crates/kasirmu-bridge/src/lib.rs": bridge_src,
            "crates/kasirmu-bridge/src/big_tests.rs": test_src,
            "crates/kasirmu-bridge/src/testing.rs": test_src,
            "crates/kasirmu-bridge/src/tests/extra.rs": test_src,
            "apps/desktop-tauri/src/commands/mod.rs": desktop_src,
            "apps/desktop-tauri/src/commands/test_pins.rs": test_src,
            "apps/mobile-tauri/src/commands/mod.rs": mobile_src,
            "apps/mobile-tauri/src/commands/mod_tests.rs": test_src,
            "apps/mobile-tauri/src/commands/testing_tests.rs": test_src,
        }
        for rel, text in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
        if ceilings is not None:
            baseline = root / "scripts" / BASELINE_NAME
            baseline.parent.mkdir(parents=True, exist_ok=True)
            baseline.write_text(json.dumps({
                name: {"ceiling": ceilings[name]} for name in SCOPES
            }), encoding="utf-8")

    exact = {"bridge": 4, "desktop_commands": 2, "mobile_commands": 1}

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        build(root, exact)
        rc, text = run(root)
        rung("pass at ceiling exits 0", rc, 0)
        rung("pass at ceiling reports OK", "verify-shell-size: OK" in text, True)
        # Test files excluded: 100+ test lines sit in the trees above and the
        # measured counts still equal the production-only ceilings.
        rung("test files excluded from bridge count",
             "bridge measured 4 vs ceiling 4" in text, True)
        rung("test files excluded from mobile count",
             "mobile_commands measured 1 vs ceiling 1" in text, True)
        rung("cfg(test)-only pins excluded from desktop count",
             "desktop_commands measured 2 vs ceiling 2" in text, True)

        # One production line over in a shell: fail, naming the shell rule.
        desktop = root / "apps/desktop-tauri/src/commands/mod.rs"
        desktop.write_text(desktop_src + "pub fn extra() {}\n", encoding="utf-8")
        rc, text = run(root)
        rung("fail above shell ceiling exits 1", rc, 1)
        rung("shell failure names the extraction rule",
             "paired with a bridge extraction" in text, True)
        desktop.write_text(desktop_src, encoding="utf-8")

        # One production line over in the bridge: fail, naming the bridge rule.
        bridge = root / "crates/kasirmu-bridge/src/lib.rs"
        bridge.write_text(bridge_src + "pub fn extra() {}\n", encoding="utf-8")
        rc, text = run(root)
        rung("fail above bridge ceiling exits 1", rc, 1)
        rung("bridge failure names the core/module rule",
             "not in kasirmu-core or a module" in text, True)
        bridge.write_text(bridge_src, encoding="utf-8")

        # Below ceiling passes and reports headroom.
        build(root, {"bridge": 10, "desktop_commands": 2, "mobile_commands": 1})
        rc, text = run(root)
        rung("below ceiling exits 0", rc, 0)
        rung("below ceiling reports headroom", "headroom 6" in text, True)

        # A ceiling missing from the baseline is not a silent pass.
        (root / "scripts" / BASELINE_NAME).write_text(json.dumps({
            "bridge": {"ceiling": 4}, "desktop_commands": {"ceiling": 2},
        }), encoding="utf-8")
        rc, text = run(root)
        rung("missing ceiling exits 1", rc, 1)
        rung("missing ceiling is named", "mobile_commands" in text, True)

        # Malformed ceilings must refuse by name, never coerce or pass.
        # isinstance(True, int) read a boolean ceiling as 1 (passing a
        # 1-line tree); a negative ceiling was graded as written and
        # misreported as growth above a "-5-line ceiling"; an absurd
        # integer ceiling passed any tree. String/float/null/list shapes
        # already refused, but unpinned. A crash is captured as its own
        # verdict so every case reports instead of aborting the self-test.
        def run_malformed():
            try:
                return run(root)
            except SystemExit as exc:
                return "exit", str(exc)
            except Exception as exc:  # a traceback is a failed refusal
                return "crash", f"{type(exc).__name__}: {exc}"

        def refused(label, write_baseline, needle="must be"):
            write_baseline()
            rc, text = run_malformed()
            rung(f"{label} is refused", rc in (1, "exit"), True)
            rung(f"{label} refusal is named, not coerced or a traceback",
                 needle in text and "Traceback" not in text
                 and "verify-shell-size: OK" not in text, True)

        baseline_file = root / "scripts" / BASELINE_NAME

        def write_doc(document):
            return lambda: baseline_file.write_text(
                json.dumps(document), encoding="utf-8")

        def write_raw(raw):
            return lambda: baseline_file.write_text(raw, encoding="utf-8")

        def with_ceiling(name, ceiling):
            document = {scope: {"ceiling": exact[scope]} for scope in SCOPES}
            document[name] = {"ceiling": ceiling}
            return document

        for label, document in (
            ("string ceiling", with_ceiling("bridge", "999999")),
            ("float ceiling", with_ceiling("bridge", 999999.9)),
            ("integral float ceiling", with_ceiling("bridge", 4.0)),
            # mobile measures 1: True read as ceiling 1 passed outright.
            ("boolean true ceiling", with_ceiling("mobile_commands", True)),
            ("boolean false ceiling", with_ceiling("mobile_commands", False)),
            ("negative ceiling", with_ceiling("bridge", -5)),
            ("absurd integer ceiling", with_ceiling("bridge", 10 ** 30)),
            ("ceiling above the budget cap",
             with_ceiling("bridge", _classifier.MAX_BUDGET_LINES + 1)),
            ("null ceiling", with_ceiling("bridge", None)),
            ("list ceiling", with_ceiling("bridge", [4])),
            ("entry not an object", {**{scope: {"ceiling": exact[scope]}
                                         for scope in SCOPES},
                                      "bridge": 4}),
            ("baseline document not an object", [1]),
        ):
            refused(label, write_doc(document))
        refused("NaN ceiling literal", write_raw(
            '{"bridge": {"ceiling": NaN}, "desktop_commands": {"ceiling": 2},'
            ' "mobile_commands": {"ceiling": 1}}'))
        refused("Infinity ceiling literal", write_raw(
            '{"bridge": {"ceiling": Infinity},'
            ' "desktop_commands": {"ceiling": 2},'
            ' "mobile_commands": {"ceiling": 1}}'))
        refused("null baseline document", write_raw("null"))
        refused("invalid JSON baseline", write_raw("{oops"),
                needle="is not valid JSON")
        refused("invalid UTF-8 baseline",
                lambda: baseline_file.write_bytes(b"{\xff}"),
                needle="is not valid UTF-8")

        def baseline_as_directory():
            baseline_file.unlink()
            baseline_file.mkdir()

        refused("baseline path is a directory", baseline_as_directory,
                needle="is unreadable")
        baseline_file.rmdir()

        # 0 stays a legitimate budget: empty trees at 0 ceilings pass,
        # so the range check refuses malformed values, not small ones.
        build(root, {"bridge": 0, "desktop_commands": 0,
                     "mobile_commands": 0})
        # Empty every source build() wrote, so the measured counts are
        # the 0 the ceilings record. Test files go too: emptying lib.rs
        # removes its #[cfg(test)] declaration, and a cfg(test)-only file
        # whose declaration vanished would count as production.
        for scope_dir in SCOPES.values():
            for source in (root / scope_dir).rglob("*.rs"):
                source.write_text("", encoding="utf-8")
        rc, text = run(root)
        rung("zero ceilings over empty trees exit 0", rc, 0)
        rung("zero ceilings report OK", "verify-shell-size: OK" in text, True)

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        build(root, None)  # trees but no baseline file at all
        rc, text = run(root)
        rung("missing baseline exits 1", rc, 1)
        rung("missing baseline is named", "baseline missing" in text, True)

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        build(root, exact)
        # Remove a whole scope tree: must fail, not measure zero and pass.
        import shutil
        shutil.rmtree(root / "apps/mobile-tauri/src/commands")
        rc, text = run(root)
        rung("missing scope tree exits 1", rc, 1)
        rung("missing scope tree is named", "mobile_commands" in text, True)

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        # Generated shims + their manifest: shim lines are excluded, the
        # manifest's non-blank lines are charged to EACH shell instead, so
        # generating a shim cannot hide hand-written growth and the
        # manifest itself is not free. No rung exercised this branch
        # before: a broken manifest count would have passed silently.
        build(root, {"bridge": 4, "desktop_commands": 5,
                     "mobile_commands": 4})
        shim = root / "apps/desktop-tauri/src/commands/generated_shim.rs"
        shim.write_text(
            "// @generated by scripts/dev/gen-shell-shims.py\n" + test_src,
            encoding="utf-8")
        manifest = root / "scripts/shell-shims/manifest.json"
        manifest.parent.mkdir(parents=True, exist_ok=True)
        # 3 non-blank lines; the blank lines must not be charged.
        manifest.write_text('{\n\n  "domains": []\n}\n', encoding="utf-8")
        rc, text = run(root)
        rung("generated shim excluded, manifest charged to desktop",
             "desktop_commands measured 5 vs ceiling 5" in text, True)
        rung("manifest charged to mobile too",
             "mobile_commands measured 4 vs ceiling 4" in text, True)
        rung("generated shim fixture passes at ceiling", rc, 0)

        # One more non-blank manifest line puts both shells over: the
        # manifest is a real budget input, not a free file.
        manifest.write_text('{\n  "domains": [],\n  "extra": 1\n}\n',
                            encoding="utf-8")
        rc, text = run(root)
        rung("manifest growth over ceiling exits 1", rc, 1)
        rung("manifest growth names both shells",
             "desktop_commands grew" in text
             and "mobile_commands grew" in text, True)
        manifest.write_text('{\n\n  "domains": []\n}\n', encoding="utf-8")

        # A generated shim with NO manifest must refuse, not silently
        # exclude the shim and charge nothing: that undercount is the
        # growth-hiding shape this branch exists to prevent, and a
        # missing baseline/scope already refuses for the same reason.
        def run_refusal():
            try:
                return run(root)
            except SystemExit as exc:
                return "exit", str(exc)
            except Exception as exc:  # a traceback is a failed refusal
                return "crash", f"{type(exc).__name__}: {exc}"

        manifest.unlink()
        rc, text = run_refusal()
        rung("generated shim without manifest is refused",
             rc in (1, "exit"), True)
        rung("missing manifest refusal is named",
             "manifest" in text and "verify-shell-size: OK" not in text,
             True)

        # An unreadable manifest refuses by name, not a traceback.
        manifest.write_bytes(b"{\xff}")
        rc, text = run_refusal()
        rung("invalid UTF-8 manifest is refused", rc in (1, "exit"), True)
        rung("invalid UTF-8 manifest refusal is named",
             "manifest" in text and "Traceback" not in text, True)

    if failures:
        print(f"verify-shell-size self-test: {failures}/{cases} rung(s) FAILED",
              file=sys.stderr)
        return 1
    print(f"verify-shell-size self-test: {cases}/{cases} rungs passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
