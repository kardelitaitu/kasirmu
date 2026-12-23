#!/usr/bin/env python3
"""Ratchet the suppressed Clippy pedantic findings in kasirmu-core.

The library enables `clippy::pedantic` in src/lib.rs and suppresses selected
lints there and in modules. A normal Cargo run can be fresh or cache-suppressed,
so this checker deliberately runs Clippy with `--force-warn clippy::pedantic`
in a fresh isolated target directory. Only primary diagnostics under
`crates/kasirmu-core/src/` are counted: that is the library and its unit tests,
not the separate integration-test, benchmark and example crates.

The baseline is a per-lint ceiling. A decrease passes; an increase, including a
new lint, fails. `--diagnostics-file` replays saved Cargo JSON for reproducible
baseline creation and tests. Exit codes: 0 pass, 1 budget increase, 2 measurement
or input error.
"""

from __future__ import annotations

import argparse
from collections import Counter
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

REPO = Path(__file__).resolve().parents[2]
PACKAGE = "kasirmu-core"
SOURCE_PREFIX = "crates/kasirmu-core/src/"
DEFAULT_BASELINE = REPO / "scripts/verify/clippy-allow-budget-baseline.json"


def parse_diagnostics(lines: list[str]) -> dict:
    """Return deduplicated per-lint counts and unique source locations."""
    seen: set[tuple[str, str, int, int]] = set()
    locations: set[tuple[str, int, int]] = set()
    counts: Counter[str] = Counter()
    for line in lines:
        try:
            item = json.loads(line)
        except json.JSONDecodeError:
            continue
        if item.get("reason") != "compiler-message":
            continue
        message = item.get("message") or {}
        code = message.get("code") or {}
        lint = code.get("code") or ""
        if not lint.startswith("clippy::"):
            continue
        for span in message.get("spans") or []:
            if not span.get("is_primary"):
                continue
            file_name = str(span.get("file_name") or "").replace("\\", "/")
            if SOURCE_PREFIX not in file_name:
                continue
            # Cargo may print either a relative path or an absolute path.
            file_name = file_name[file_name.index(SOURCE_PREFIX):]
            line_number = int(span.get("line_start") or 0)
            column = int(span.get("column_start") or 0)
            key = (lint, file_name, line_number, column)
            if key in seen:
                continue
            seen.add(key)
            locations.add((file_name, line_number, column))
            counts[lint] += 1
    return {
        "counts": dict(sorted(counts.items())),
        "total_diagnostics": len(seen),
        "unique_locations": len(locations),
    }


def measure(root: Path) -> list[str]:
    """Run Clippy without sharing artifacts with another development lane."""
    target_root = root / "target"
    target_root.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="clippy-allow-budget-", dir=target_root) as tmp:
        env = os.environ.copy()
        env["CARGO_TARGET_DIR"] = tmp
        # Do not let sccache return an artifact without its diagnostics.
        env["CARGO_BUILD_RUSTC_WRAPPER"] = ""
        env["RUSTC_WRAPPER"] = ""
        command = [
            "cargo", "clippy",
            "--manifest-path", str(root / "Cargo.toml"),
            "-p", PACKAGE,
            "--all-targets",
            "--message-format=json",
            "--", "--force-warn", "clippy::pedantic",
        ]
        result = subprocess.run(command, env=env, capture_output=True, text=True)
        if result.returncode != 0:
            raise RuntimeError(
                f"cargo clippy exited {result.returncode}:\n{result.stderr[-4000:]}"
            )
        return result.stdout.splitlines()


def increases(current: dict, baseline: dict) -> list[str]:
    """Describe every lint whose current count exceeds its ceiling."""
    before = baseline.get("counts") or {}
    after = current.get("counts") or {}
    findings = []
    for lint in sorted(set(before) | set(after)):
        old = int(before.get(lint, 0))
        new = int(after.get(lint, 0))
        if new > old:
            findings.append(f"{lint}: {new} > {old} (+{new - old})")
    return findings


def baseline_document(result: dict) -> dict:
    return {
        "schema": 1,
        "package": PACKAGE,
        "scope": SOURCE_PREFIX,
        "dedupe": "lint,file,line,column",
        "counts": result["counts"],
        "total_diagnostics": result["total_diagnostics"],
        "unique_locations": result["unique_locations"],
    }


def load_baseline(path: Path) -> dict | None:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as exc:
        raise ValueError(f"invalid baseline JSON at {path}: {exc}") from exc
    if not isinstance(document.get("counts"), dict):
        raise ValueError(f"baseline has no counts object at {path}")
    return document


def self_test() -> int:
    def message(lint: str, file_name: str, line: int, primary: bool = True) -> str:
        return json.dumps({
            "reason": "compiler-message",
            "message": {
                "code": {"code": lint},
                "spans": [{
                    "file_name": file_name,
                    "line_start": line,
                    "column_start": 4,
                    "is_primary": primary,
                }],
            },
        })

    fixture = [
        message("clippy::missing_errors_doc", SOURCE_PREFIX + "example.rs", 10),
        # The lib and lib-test targets can report the same source location.
        message("clippy::missing_errors_doc", SOURCE_PREFIX + "example.rs", 10),
        message("clippy::missing_errors_doc", SOURCE_PREFIX + "example.rs", 10, False),
        message("clippy::doc_markdown", "crates/kasirmu-crypto/src/lib.rs", 10),
        json.dumps({"reason": "compiler-artifact"}),
    ]
    parsed = parse_diagnostics(fixture)
    assert parsed["counts"] == {"clippy::missing_errors_doc": 1}, parsed
    assert parsed["total_diagnostics"] == 1, parsed
    assert parsed["unique_locations"] == 1, parsed

    baseline = {"counts": {"a": 2, "b": 1}}
    assert increases({"counts": {"a": 2, "b": 1}}, baseline) == []
    assert increases({"counts": {"a": 1, "b": 1}}, baseline) == []
    assert increases({"counts": {"a": 3, "b": 1}}, baseline) == ["a: 3 > 2 (+1)"]
    assert increases({"counts": {"a": 2, "b": 1, "c": 1}}, baseline) == ["c: 1 > 0 (+1)"]
    print("SELF-TEST OK (dedupe, scope, clean control, increase and new-lint cases)")
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--write-baseline", action="store_true")
    parser.add_argument("--baseline-file", type=Path, default=DEFAULT_BASELINE)
    parser.add_argument("--diagnostics-file", type=Path)
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()

    try:
        if args.diagnostics_file:
            lines = args.diagnostics_file.read_text(encoding="utf-8").splitlines()
        else:
            lines = measure(REPO)
        result = parse_diagnostics(lines)
        if args.write_baseline:
            args.baseline_file.write_text(
                json.dumps(baseline_document(result), indent=2) + "\n", encoding="utf-8"
            )
            print(f"wrote {args.baseline_file}")
            return 0
        baseline = load_baseline(args.baseline_file)
        if baseline is None:
            print(f"FAIL: baseline missing at {args.baseline_file}; run --write-baseline", file=sys.stderr)
            return 2
        findings = increases(result, baseline)
        print(
            f"measured {result['total_diagnostics']} diagnostics across "
            f"{result['unique_locations']} locations; baseline "
            f"{baseline.get('total_diagnostics', 'unknown')}"
        )
        for lint, count in result["counts"].items():
            print(f"  {count:4} {lint}")
        if findings:
            print("FAIL: Clippy allow budget increased:", file=sys.stderr)
            for finding in findings:
                print(f"  {finding}", file=sys.stderr)
            return 1
        print(f"OK: no lint exceeds {args.baseline_file}")
        return 0
    except (OSError, RuntimeError, ValueError) as exc:
        print(f"ERROR: {exc}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
