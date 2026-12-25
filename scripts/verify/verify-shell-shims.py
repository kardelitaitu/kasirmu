#!/usr/bin/env python3
"""Drift gate for generated shell shims.

Grades that every file the manifest generates is committed byte-identical
to a fresh render, carries the @generated header, and that the manifest
itself is well-formed (every command names its bridge path, permission
or explicit null for a deliberately ungated command, and Specta flag).
--self-test plants drift (edited shim, dropped header, malformed
manifest entry) in a temp tree and requires each to go red.
"""

from __future__ import annotations

import importlib.util
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


def _load_generator(root: Path):
    path = root / "scripts" / "dev" / "gen-shell-shims.py"
    spec = importlib.util.spec_from_file_location("gen_shell_shims", path)
    if spec is None or spec.loader is None:
        raise SystemExit(f"verify-shell-shims: cannot load generator at {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def check(root: Path) -> list[str]:
    gen = _load_generator(root)
    manifest_path = root / "scripts" / "shell-shims" / "manifest.json"
    try:
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        return [f"manifest unreadable: {exc}"]
    problems: list[str] = []
    seen: set[str] = set()
    for domain in manifest.get("domains", []):
        for cmd in domain.get("commands", []):
            name = cmd.get("command", "<unnamed>")
            if name in seen:
                problems.append(f"duplicate command in manifest: {name}")
            seen.add(name)
            for field in ("bridge_path", "args", "call", "returns", "doc"):
                if field not in cmd:
                    problems.append(f"{name}: manifest missing {field}")
            if "permission" not in cmd:
                problems.append(f"{name}: manifest missing permission (null if ungated)")
            if not isinstance(cmd.get("specta"), bool):
                problems.append(f"{name}: manifest specta flag must be a boolean")
    # Render against this root, not the generator's own ROOT, so the
    # self-test fixture grades fixture files.
    for domain in manifest.get("domains", []):
        for shell in ("desktop", "mobile"):
            rel = Path("apps") / f"{shell}-tauri" / "src" / "commands" / f"{domain['module']}.rs"
            path = root / rel
            if not path.is_file():
                problems.append(f"generated shim missing: {rel}")
                continue
            actual = path.read_text(encoding="utf-8")
            if not actual.startswith(gen.HEADER):
                problems.append(f"{rel}: missing @generated header")
            if actual != gen.render_domain(domain, shell):
                problems.append(
                    f"{rel}: drift from manifest; run scripts/dev/gen-shell-shims.py"
                )
    return problems


def self_test() -> int:
    import shutil
    import tempfile

    failures = 0

    def rung(label: str, condition: bool) -> None:
        nonlocal failures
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
        manifest = json.loads((root / "scripts/shell-shims/manifest.json").read_text())
        for domain in manifest["domains"]:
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

        manifest["domains"][0]["commands"][0].pop("permission")
        (root / "scripts/shell-shims/manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
        rung("missing permission caught", any("permission" in p for p in check(root)))

    if failures:
        return 1
    print("verify-shell-shims self-test: OK (4 cases)")
    return 0


def main(argv: list[str] | None = None) -> int:
    if argv and "--self-test" in argv:
        return self_test()
    problems = check(ROOT)
    for problem in problems:
        print(f"verify-shell-shims: FAIL: {problem}", file=sys.stderr)
    if problems:
        return 1
    print("verify-shell-shims: OK (generated shims match manifest)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
