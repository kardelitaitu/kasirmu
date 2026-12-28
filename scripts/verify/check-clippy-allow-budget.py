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

Fail-closed on a measurement that did not run: a diagnostics stream with no
compiler messages and no fresh (non-cached) kasirmu-core artifact is refused,
not read as zero findings -- an empty, truncated or cache-suppressed replay
used to print OK against a 1904-diagnostic baseline, and --write-baseline
overwrote the baseline with zeroes from it. A non-JSON or non-object line is
likewise a refusal, not a line to skip, and the baseline itself is validated
(schema, package, scope, integer non-negative per-lint counts, total equal to
their sum) so a hand-inflated ceiling cannot pass as a measurement.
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


def _parse_diagnostic_line(number: int, line: str) -> dict:
    try:
        item = json.loads(line)
    except json.JSONDecodeError as exc:
        raise ValueError(
            f"diagnostics line {number} is not JSON ({exc}); the stream is "
            "truncated or corrupt, so its counts would understate the budget"
        ) from exc
    if not isinstance(item, dict):
        raise ValueError(
            f"diagnostics line {number} is not a Cargo JSON object; refusing "
            "to guess what measurement it came from"
        )
    return item


def _is_fresh_core_artifact(item: dict) -> bool:
    manifest = str(item.get("manifest_path") or "").replace("\\", "/")
    package = str(item.get("package_id") or "")
    return item.get("fresh") is False and (
        manifest.endswith("crates/kasirmu-core/Cargo.toml")
        or "kasirmu-core" in package
    )


def _clippy_lint_of(number: int, item: dict) -> str | None:
    message = item.get("message")
    if not isinstance(message, dict):
        raise ValueError(f"diagnostics line {number}: compiler-message has no message object")
    code = message.get("code")
    lint = code.get("code") if isinstance(code, dict) else None
    if not isinstance(lint, str) or not lint.startswith("clippy::"):
        return None
    return lint


def _primary_span_keys(number: int, item: dict, lint: str):
    spans = item["message"].get("spans")
    if not isinstance(spans, list):
        raise ValueError(f"diagnostics line {number}: compiler-message spans is not a list")
    for span in spans:
        if not isinstance(span, dict):
            raise ValueError(f"diagnostics line {number}: span is not an object")
        if not span.get("is_primary"):
            continue
        file_name = str(span.get("file_name") or "").replace("\\", "/")
        if SOURCE_PREFIX not in file_name:
            continue
        # Cargo may print either a relative path or an absolute path.
        file_name = file_name[file_name.index(SOURCE_PREFIX):]
        line_number = span.get("line_start")
        column = span.get("column_start")
        if (
            isinstance(line_number, bool) or not isinstance(line_number, int)
            or isinstance(column, bool) or not isinstance(column, int)
        ):
            raise ValueError(
                f"diagnostics line {number}: span line/column is not an integer"
            )
        yield (lint, file_name, line_number, column)


def parse_diagnostics(lines: list[str]) -> dict:
    """Return deduplicated per-lint counts and unique source locations."""
    seen: set[tuple[str, str, int, int]] = set()
    locations: set[tuple[str, int, int]] = set()
    counts: Counter[str] = Counter()
    compiler_messages = 0
    fresh_core_artifact = False
    for number, line in enumerate(lines, 1):
        if not line.strip():
            continue
        item = _parse_diagnostic_line(number, line)
        if item.get("reason") == "compiler-artifact":
            fresh_core_artifact = fresh_core_artifact or _is_fresh_core_artifact(item)
            continue
        if item.get("reason") != "compiler-message":
            continue
        compiler_messages += 1
        lint = _clippy_lint_of(number, item)
        if lint is None:
            continue
        for key in _primary_span_keys(number, item, lint):
            if key in seen:
                continue
            seen.add(key)
            locations.add(key[1:])
            counts[lint] += 1
    if compiler_messages == 0 and not fresh_core_artifact:
        raise ValueError(
            "diagnostics contain no compiler messages and no fresh kasirmu-core "
            "artifact: the Clippy measurement did not run, or was cache-suppressed, "
            "so a zero count proves nothing"
        )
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
    if not isinstance(document, dict):
        raise ValueError(f"baseline is not a JSON object at {path}")
    if document.get("schema") != 1 or isinstance(document.get("schema"), bool):
        raise ValueError(f"baseline schema is not 1 at {path}")
    if document.get("package") != PACKAGE or document.get("scope") != SOURCE_PREFIX:
        raise ValueError(
            f"baseline at {path} is not for {PACKAGE} under {SOURCE_PREFIX}; "
            "a ceiling measured on another surface cannot judge this one"
        )
    counts = document.get("counts")
    if not isinstance(counts, dict):
        raise ValueError(f"baseline has no counts object at {path}")
    for lint, count in counts.items():
        if not isinstance(lint, str) or not lint.startswith("clippy::"):
            raise ValueError(f"baseline count key {lint!r} is not a clippy lint at {path}")
        if isinstance(count, bool) or not isinstance(count, int) or count < 0:
            raise ValueError(
                f"baseline count for {lint} is not a non-negative integer at {path}"
            )
    total = document.get("total_diagnostics")
    if total is not None and (
        isinstance(total, bool) or not isinstance(total, int)
        or total != sum(counts.values())
    ):
        raise ValueError(
            f"baseline total_diagnostics does not equal the sum of its counts at {path}"
        )
    return document


def _check(condition, detail="") -> None:
    if not condition:
        raise AssertionError(detail)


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
    _check(parsed["counts"] == {"clippy::missing_errors_doc": 1}, parsed)
    _check(parsed["total_diagnostics"] == 1, parsed)
    _check(parsed["unique_locations"] == 1, parsed)

    baseline = {"counts": {"a": 2, "b": 1}}
    _check(increases({"counts": {"a": 2, "b": 1}}, baseline) == [])
    _check(increases({"counts": {"a": 1, "b": 1}}, baseline) == [])
    _check(increases({"counts": {"a": 3, "b": 1}}, baseline) == ["a: 3 > 2 (+1)"])
    _check(increases({"counts": {"a": 2, "b": 1, "c": 1}}, baseline) == ["c: 1 > 0 (+1)"])

    # Negative cases: a measurement that did not run must refuse, not read as
    # zero findings. Each of these used to pass (or crash) before the guard.
    def refused(name, lines):
        try:
            parse_diagnostics(lines)
        except ValueError:
            return
        raise AssertionError(f"{name}: parse_diagnostics accepted a stream it must refuse")

    refused("empty stream", [])
    refused("blank-only stream", ["", "  "])
    refused("garbage line", ["not json at all"])
    refused("non-object line", [json.dumps(["compiler-message"])])
    refused("artifact-only cached stream", [json.dumps({
        "reason": "compiler-artifact", "fresh": True,
        "manifest_path": "/repo/crates/kasirmu-core/Cargo.toml",
        "package_id": "path+file:///repo/crates/kasirmu-core#0.0.44",
    })])
    refused("truncated after a valid message", fixture + ['{"reason": "compiler-mess'])
    refused("message without spans list", [json.dumps({
        "reason": "compiler-message",
        "message": {"code": {"code": "clippy::doc_markdown"}, "spans": {}},
    })])
    refused("span with string line", [message(
        "clippy::doc_markdown", SOURCE_PREFIX + "example.rs", "10")])

    # The clean-crate control: no compiler messages, but a fresh core artifact
    # proves the compile really ran, so zero findings is a measurement.
    clean = parse_diagnostics([json.dumps({
        "reason": "compiler-artifact", "fresh": False,
        "manifest_path": "/repo/crates/kasirmu-core/Cargo.toml",
        "package_id": "path+file:///repo/crates/kasirmu-core#0.0.44",
    })])
    _check(clean["counts"] == {} and clean["total_diagnostics"] == 0, clean)

    # Baseline validation: an inflated or foreign ceiling must refuse.
    def baseline_refused(name, document):
        with tempfile.TemporaryDirectory(prefix="clippy-allow-budget-selftest-") as tmp:
            path = Path(tmp) / "baseline.json"
            path.write_text(
                document if isinstance(document, str) else json.dumps(document),
                encoding="utf-8",
            )
            try:
                load_baseline(path)
            except ValueError:
                return
        raise AssertionError(f"{name}: load_baseline accepted a baseline it must refuse")

    good = baseline_document(parsed)
    with tempfile.TemporaryDirectory(prefix="clippy-allow-budget-selftest-") as tmp:
        path = Path(tmp) / "baseline.json"
        path.write_text(json.dumps(good), encoding="utf-8")
        _check(load_baseline(path) == good)
        # main() over an empty diagnostics file refuses rc 2, and
        # --write-baseline from it leaves the existing baseline untouched.
        empty = Path(tmp) / "empty.jsonl"
        empty.write_text("", encoding="utf-8")
        _check(main(["--diagnostics-file", str(empty),
                     "--baseline-file", str(path)]) == 2)
        _check(main(["--diagnostics-file", str(empty), "--write-baseline",
                     "--baseline-file", str(path)]) == 2)
        _check(json.loads(path.read_text(encoding="utf-8")) == good)
    baseline_refused("string count", {**good, "counts": {"clippy::doc_markdown": "99999"},
                                      "total_diagnostics": 99999})
    baseline_refused("bool count", {**good, "counts": {"clippy::doc_markdown": True},
                                    "total_diagnostics": 1})
    baseline_refused("negative count", {**good, "counts": {"clippy::doc_markdown": -1},
                                        "total_diagnostics": -1})
    baseline_refused("foreign package", {**good, "package": "kasirmu-crypto"})
    baseline_refused("total mismatch", {**good, "total_diagnostics": 99999})
    baseline_refused("non-object baseline", json.dumps(["counts"]))

    print("SELF-TEST OK (dedupe, scope, clean control, increase and new-lint cases, "
          "8 refused measurement streams, fresh-artifact clean control, "
          "6 refused baselines, empty-replay and write-baseline refusals)")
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
