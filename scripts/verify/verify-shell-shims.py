#!/usr/bin/env python3
"""Drift gate for generated shell shims.

Grades that every file the manifest generates is committed byte-identical
to a fresh render, carries the @generated header, and that the manifest
itself is well-formed (every command names its bridge path, permission
or explicit null for a deliberately ungated command, and Specta flag).
--self-test plants drift (edited shim, dropped header, malformed
manifest entry) in a temp tree and requires each to go red.

Fail-closed shape rules: a manifest that grades nothing is not a pass.
An empty/missing ``domains`` list, a wrong ``schema_version``, unknown
keys (a typo'd key beside the real one), a permission that is neither a
non-empty string nor explicit null, or a malformed domain/command shape
are all problems -- never a silent green, and never a traceback in place
of a verdict. An argument this script does not implement is refused for
the same reason: an ignored flag prints the ordinary verdict for a check
nobody ran.
"""

from __future__ import annotations

import importlib.util
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

# Schema version 1 is the only manifest shape this gate grades. A newer
# manifest must teach this gate its shape before it can go green here.
SCHEMA_VERSION = 1
TOP_KEYS = frozenset({"schema_version", "description", "domains"})
DOMAIN_KEYS = frozenset(
    {"module", "doc", "reexports", "prelude", "epilogue", "test_modules", "commands"}
)
COMMAND_KEYS = frozenset(
    {
        "command",
        "bridge_path",
        "args",
        "call",
        "returns",
        "doc",
        "permission",
        "specta",
        "overrides",
        "sync",
        "pre_call",
        "attrs",
        "shells",
    }
)


def _load_generator(root: Path):
    path = root / "scripts" / "dev" / "gen-shell-shims.py"
    spec = importlib.util.spec_from_file_location("gen_shell_shims", path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"verify-shell-shims: cannot load generator at {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _unknown_keys(obj: dict, allowed: frozenset, where: str, problems: list[str]) -> None:
    for key in sorted(set(obj) - allowed):
        problems.append(f"{where}: unknown manifest key {key!r}")


def _check_command(cmd, module: str, seen: set, problems: list[str]) -> None:
    if not isinstance(cmd, dict):
        problems.append(f"{module}: manifest command must be an object, got {cmd!r}")
        return
    name = cmd.get("command")
    _unknown_keys(cmd, COMMAND_KEYS, f"command {name!r}", problems)
    if not isinstance(name, str) or not name:
        problems.append(
            f"{module}: manifest command name must be a non-empty string, got {name!r}"
        )
        name = "<unnamed>"
    if name in seen:
        problems.append(f"duplicate command in manifest: {name}")
    seen.add(name)
    for field in ("bridge_path", "args", "call", "returns", "doc"):
        if field not in cmd:
            problems.append(f"{name}: manifest missing {field}")
    if "permission" not in cmd:
        problems.append(f"{name}: manifest missing permission (null if ungated)")
    elif cmd["permission"] is not None and not (
        isinstance(cmd["permission"], str) and cmd["permission"]
    ):
        problems.append(
            f"{name}: manifest permission must be a non-empty string or null, "
            f"got {cmd['permission']!r}"
        )
    if not isinstance(cmd.get("specta"), bool):
        problems.append(f"{name}: manifest specta flag must be a boolean")


def _check_domain(domain, seen: set, seen_modules: set, problems: list[str]):
    """Validate one manifest domain; return it when it is renderable."""
    if not isinstance(domain, dict):
        problems.append(f"manifest domain must be an object, got {domain!r}")
        return None
    module = domain.get("module")
    _unknown_keys(domain, DOMAIN_KEYS, f"domain {module!r}", problems)
    if not isinstance(module, str) or not module:
        problems.append(f"manifest domain module must be a non-empty string, got {module!r}")
        return None
    if module in seen_modules:
        problems.append(f"duplicate domain module in manifest: {module}")
    seen_modules.add(module)
    commands = domain.get("commands")
    if not isinstance(commands, list) or not commands:
        problems.append(f"{module}: manifest commands must be a non-empty list")
        return None
    for cmd in commands:
        _check_command(cmd, module, seen, problems)
    return domain


def _check_rendered(gen, root: Path, domain: dict, shell: str, problems: list[str]) -> None:
    rel = Path("apps") / f"{shell}-tauri" / "src" / "commands" / f"{domain['module']}.rs"
    path = root / rel
    if not path.is_file():
        problems.append(f"generated shim missing: {rel}")
        return
    try:
        actual = path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        problems.append(f"{rel}: generated shim unreadable: {exc}")
        return
    if not actual.startswith(gen.HEADER):
        problems.append(f"{rel}: missing @generated header")
    try:
        rendered = gen.render_domain(domain, shell)
    except Exception as exc:  # a malformed entry is a verdict, not a crash
        problems.append(f"{rel}: manifest entry does not render: {exc!r}")
        return
    if actual != rendered:
        problems.append(
            f"{rel}: drift from manifest; run scripts/dev/gen-shell-shims.py"
        )


def check(root: Path) -> list[str]:
    gen = _load_generator(root)
    manifest_path = root / "scripts" / "shell-shims" / "manifest.json"
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return [f"manifest unreadable: {exc}"]
    if not isinstance(manifest, dict):
        return [f"manifest must be a JSON object, got {type(manifest).__name__}"]
    problems: list[str] = []
    _unknown_keys(manifest, TOP_KEYS, "manifest", problems)
    version = manifest.get("schema_version")
    if version != SCHEMA_VERSION or isinstance(version, bool):
        problems.append(
            f"manifest schema_version must be {SCHEMA_VERSION}, got {version!r}"
        )
    domains = manifest.get("domains")
    if not isinstance(domains, list) or not domains:
        problems.append("manifest domains must be a non-empty list")
        return problems
    seen: set[str] = set()
    seen_modules: set[str] = set()
    renderable = [
        d for d in (_check_domain(d, seen, seen_modules, problems) for d in domains)
        if d is not None
    ]
    # Render against this root, not the generator's own ROOT, so the
    # self-test fixture grades fixture files.
    for domain in renderable:
        for shell in ("desktop", "mobile"):
            _check_rendered(gen, root, domain, shell, problems)
    return problems


def self_test() -> int:
    import copy
    import shutil
    import tempfile

    failures = 0
    cases = 0

    def rung(label: str, condition: bool) -> None:
        nonlocal failures, cases
        cases += 1
        if not condition:
            failures += 1
            print(f"verify-shell-shims self-test: {label} FAILED", file=sys.stderr)

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        for rel in (
            "scripts/dev/gen-shell-shims.py",
            "scripts/shell-shims/manifest.json",
        ):
            dest = root / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / rel, dest)
        gen = _load_generator(root)
        manifest_path = root / "scripts/shell-shims/manifest.json"
        pristine = json.loads(manifest_path.read_text(encoding="utf-8"))

        def write_manifest(obj) -> None:
            manifest_path.write_text(
                obj if isinstance(obj, str) else json.dumps(obj), encoding="utf-8"
            )

        def mutated(label: str, mutate, needle: str) -> None:
            manifest = copy.deepcopy(pristine)
            mutate(manifest)
            write_manifest(manifest)
            rung(label, any(needle in p for p in check(root)))
            write_manifest(pristine)

        for domain in pristine["domains"]:
            for shell in ("desktop", "mobile"):
                path = root / "apps" / f"{shell}-tauri" / "src" / "commands" / f"{domain['module']}.rs"
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(gen.render_domain(domain, shell), encoding="utf-8")
        rung("clean tree passes", check(root) == [])

        target = root / "apps/desktop-tauri/src/commands/receivables.rs"
        original = target.read_text(encoding="utf-8")
        target.write_text(original.replace("status: Option<String>", "status: String"), encoding="utf-8")
        rung("planted signature drift caught", any("drift" in p for p in check(root)))
        target.write_text(original.split("\n", 1)[1], encoding="utf-8")
        rung("dropped header caught", any("header" in p for p in check(root)))
        target.write_text(original, encoding="utf-8")

        mutated(
            "missing permission caught",
            lambda m: m["domains"][0]["commands"][0].pop("permission"),
            "permission",
        )
        # A manifest that grades nothing must not pass.
        write_manifest({})
        rung("empty manifest refused", any("domains" in p for p in check(root)))
        write_manifest({"schema_version": 1, "domains": []})
        rung("empty domains refused", any("domains" in p for p in check(root)))
        # Malformed shapes are verdicts, not tracebacks or greens.
        write_manifest([])
        rung("non-object manifest refused", any("object" in p for p in check(root)))
        write_manifest({"schema_version": 1, "domains": None})
        rung("null domains refused", any("domains" in p for p in check(root)))
        mutated(
            "domain without module refused",
            lambda m: m["domains"][0].pop("module"),
            "module",
        )
        write_manifest("{not json")
        rung("unparseable manifest refused", any("unreadable" in p for p in check(root)))
        write_manifest(pristine)
        # Permission is the recorded gate: only a name or explicit null.
        for bad in (123, False, ""):
            mutated(
                f"permission {bad!r} refused",
                lambda m, bad=bad: m["domains"][0]["commands"][0].update(permission=bad),
                "permission must be",
            )
        mutated(
            "unknown top-level key refused",
            lambda m: m.update(bogus_key=1),
            "unknown manifest key",
        )
        mutated(
            "unknown command key refused",
            lambda m: m["domains"][0]["commands"][0].update(permisson="X"),
            "unknown manifest key",
        )
        mutated(
            "wrong schema_version refused",
            lambda m: m.update(schema_version=99),
            "schema_version",
        )
        mutated(
            "empty command name refused",
            lambda m: m["domains"][0]["commands"][0].update(command=""),
            "command name",
        )
        mutated(
            "duplicate command refused",
            lambda m: m["domains"][0]["commands"].append(
                copy.deepcopy(m["domains"][0]["commands"][0])
            ),
            "duplicate command",
        )
        mutated(
            "non-boolean specta refused",
            lambda m: m["domains"][0]["commands"][0].update(specta="yes"),
            "specta",
        )
        rung("restored manifest passes again", check(root) == [])

    # Strict argv: an unimplemented argument is refused, never ignored.
    rung("unknown flag refused", main(["--bogus-flag"]) == 2)
    rung("positional argument refused", main(["some-positional"]) == 2)
    rung("extra argument beside --self-test refused", main(["--self-test", "--bogus"]) == 2)

    if failures:
        return 1
    print(f"verify-shell-shims self-test: OK ({cases} cases)")
    return 0


def main(argv: list[str] | None = None) -> int:
    argv = list(argv or [])
    if argv == ["--self-test"]:
        return self_test()
    if argv:
        print(
            f"verify-shell-shims: REFUSED -- unrecognised argument {argv[0]}. "
            "This gate implements no such argument; grading the manifest is "
            "not the surface that was asked for, and exiting 0 over it is a "
            "green for a check nobody ran."
        )
        print("  usage : python3 scripts/verify/verify-shell-shims.py [--self-test]")
        return 2
    problems = check(ROOT)
    for problem in problems:
        print(f"verify-shell-shims: FAIL: {problem}", file=sys.stderr)
    if problems:
        return 1
    print("verify-shell-shims: OK (generated shims match manifest)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
