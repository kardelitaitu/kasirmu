#!/usr/bin/env python3
"""Ratchet `#[serde(default...)]` in platform-sync payload types.

WHY THIS EXISTS
---------------
On 2026-12-25 a run of silent-success bugs in platform/sync shared one
shape: a producer-always-sent field carried `#[serde(default)]`, so a
pull payload missing that key deserialised to a plausible zero/empty
value, was applied, and was receipted -- the lost data could never
re-deliver (sale without line_items deducting no stock, refund without
total_minor passing the money cap, payment without amount_minor
inserting a zero tender). Each arm was fixed by removing the default so
a missing key refuses as permanent Validation. This budget makes sure
the count only ever shrinks: a new default in sync payload code must be
a deliberate, reviewed act (re-baseline), never an accident.

WHAT IT COUNTS
--------------
Occurrences of a `serde` attribute containing the `default` token --
`#[serde(default)]`, `#[serde(default = "fn")]`, and combined forms
like `#[serde(default, rename = "x")]` each count once, including
attributes whose other arguments nest parentheses
(`#[serde(bound(deserialize = "..."), default)]`) and defaults applied
conditionally through `#[cfg_attr(..., serde(default))]` -- in non-test
Rust under `platform/sync/src/`, per file. Comments and string literals
are stripped before counting, so prose explaining why a field has NO
default does not inflate the budget. Excluded as test code:
`*_tests.rs`, `*_proptests.rs`, `test_helpers.rs`, any `tests/`
directory, and -- best-effort, by balanced-brace removal of the item
following the attribute -- `#[cfg(test)]` items/modules inline in
production files. That removal is textual, not a Rust parse: a
`#[cfg(test)]` on an expression inside a function body is handled only
as far as the next `;` or balanced block, which is documented here
rather than pretended exact. It is exact for the shapes this crate
uses (test modules, test-only impls/fns/uses/fields).

THE RATCHET
-----------
The baseline JSON beside this script holds per-file ceilings measured
from committed HEAD (git archive), never from a dirty working tree --
another lane's uncommitted sync edits must not move the budget. A file
count above its ceiling, or a file with defaults that is not in the
baseline at all, fails. A decrease passes and prints a note to
re-baseline with `--update` (explicit; nothing rewrites the baseline
implicitly). `--update` against a dirty tree is the operator's
responsibility to avoid: measure from a clean checkout/archive.

Exit codes follow the house law: 0 = within budget (or self-test /
update done), 1 = budget increase, 2 = the scope would not open
(missing baseline, missing source tree, bad baseline JSON).

Wired as the required `sync-serde-default-budget` gate in
scripts/gates.json, scripts/check.sh, and dev-ci.yml `static-gates`
(with `--self-test` beside it in each). Run manually:
    python3.12 scripts/verify/verify-sync-serde-default-budget.py
    python3.12 scripts/verify/verify-sync-serde-default-budget.py --self-test
"""

from __future__ import annotations

import argparse
import json
import re
import sys
import tempfile
from pathlib import Path

if sys.version_info < (3, 12):
    print(
        f"FAIL: Python >= 3.12 required, running {sys.version.split()[0]}; "
        "use python3.12 explicitly (macOS system python3 is 3.9)",
        file=sys.stderr,
    )
    raise SystemExit(2)

_PARENTS = Path(__file__).resolve().parents
REPO = _PARENTS[2] if len(_PARENTS) > 2 else _PARENTS[-1]
SCOPE = "platform/sync/src"
DEFAULT_BASELINE = (
    Path(__file__).resolve().parent / "verify-sync-serde-default-budget-baseline.json"
)

TEST_FILE_SUFFIXES = ("_tests.rs", "_proptests.rs")
TEST_FILE_NAMES = {"test_helpers.rs"}

SERDE_TOKEN_RE = re.compile(r"(?<![A-Za-z0-9_])serde\s*\(")
ATTRIBUTE_START_RE = re.compile(r"#!?\s*\[")
DEFAULT_TOKEN_RE = re.compile(r"(?<![A-Za-z0-9_])default(?![A-Za-z0-9_])")
CFG_TEST_RE = re.compile(
    r"#\s*\[\s*cfg\s*\(\s*(?:all\s*\(\s*)?test(?![A-Za-z0-9_])"
)


def _blank_range(out: list[str], start: int, end: int) -> None:
    """Blank out[start:end] with spaces, preserving newlines/length."""
    for j in range(start, min(end, len(out))):
        if out[j] != "\n":
            out[j] = " "


def _block_comment_end(source: str, i: int) -> int:
    """Index just past the nested /* */ comment starting at i."""
    n = len(source)
    depth, j = 1, i + 2
    while j < n and depth:
        if source[j : j + 2] == "/*":
            depth += 1
            j += 2
        elif source[j : j + 2] == "*/":
            depth -= 1
            j += 2
        else:
            j += 1
    return j


def _quoted_string_end(source: str, i: int) -> int:
    """Index just past a "..." body; i is just past the opening quote."""
    n = len(source)
    while i < n:
        if source[i] == "\\":
            i += 2
        elif source[i] == '"':
            return i + 1
        else:
            i += 1
    return i


def _raw_string_end(source: str, i: int) -> int | None:
    """End of the r#"..."# raw string at i, or None if none starts there."""
    match = re.match(r'r(#*)"', source[i:])
    if not match:
        return None
    closer = '"' + "#" * len(match.group(1))
    end = source.find(closer, i)
    return len(source) if end == -1 else end + len(closer)


def _char_literal_end(source: str, i: int) -> int | None:
    """End of the unambiguous 'x' / '\\n' char literal at i, or None."""
    match = re.match(r"'(\\.|[^'\\])'", source[i:])
    return i + len(match.group(0)) if match else None


def strip_comments_and_strings(source: str) -> str:
    """Blank comments and string/char literal contents, preserving length.

    Newlines are kept so positions stay meaningful. Handles `//` line
    comments, nested `/* */` block comments, `"..."` with escapes,
    raw strings `r#"..."#` (any hash count), and byte strings `b"..."`.
    Char literals are only blanked in the unambiguous `'x'` / `'\\n'`
    shapes so lifetimes (`&'a str`) survive untouched.
    """
    out = list(source)
    i, n = 0, len(source)
    while i < n:
        two = source[i : i + 2]
        if two == "//":
            end = source.find("\n", i)
            end = n if end == -1 else end
            _blank_range(out, i, end)
            i = end
        elif two == "/*":
            end = _block_comment_end(source, i)
            _blank_range(out, i, end)
            i = end
        elif source[i] == '"' or two == 'b"':
            end = _quoted_string_end(source, i + (2 if two == 'b"' else 1))
            _blank_range(out, i, end)
            i = end
        elif source[i] == "r" and (end := _raw_string_end(source, i)) is not None:
            _blank_range(out, i, end)
            i = end
        elif source[i] == "'" and (end := _char_literal_end(source, i)) is not None:
            _blank_range(out, i, end)
            i = end
        else:
            i += 1
    return "".join(out)


def _skip_attributes(source: str, i: int) -> int:
    """Skip any further #[...] attributes on the same item, from i."""
    n = len(source)
    while True:
        j = i
        while j < n and source[j] in " \t\r\n":
            j += 1
        if source[j : j + 2] != "#[":
            return i
        depth, j = 0, j + 1
        while j < n:
            if source[j] == "[":
                depth += 1
            elif source[j] == "]":
                depth -= 1
                if depth == 0:
                    j += 1
                    break
            j += 1
        i = j


def _balanced_brace_end(source: str, j: int) -> int:
    """Index just past the balanced {...} block opening at j."""
    n = len(source)
    depth, k = 1, j + 1
    while k < n and depth:
        if source[k] == "{":
            depth += 1
        elif source[k] == "}":
            depth -= 1
        k += 1
    return k


def _cfg_item_end(source: str, i: int) -> int:
    """End of the item starting at i: its `;` at bracket depth zero, or
    its balanced {...} block, whichever shape the item takes."""
    n = len(source)
    depth = {"(": 0, "[": 0}
    closing = {")": "(", "]": "["}
    j = i
    while j < n:
        c = source[j]
        if c in depth:
            depth[c] += 1
        elif c in closing:
            depth[closing[c]] -= 1
        elif c == ";" and not any(depth.values()):
            return j + 1
        elif c == "{" and not any(depth.values()):
            return _balanced_brace_end(source, j)
        j += 1
    return n


def remove_cfg_test_items(source: str) -> str:
    """Best-effort removal of items gated by `#[cfg(test)]`.

    For each cfg(test) attribute, blank from the attribute through the
    end of the following item: up to and including the first `;` at
    bracket depth zero (mod/use/field declarations), or through the
    balanced `{...}` block (mod/fn/impl bodies), whichever shape the
    item takes. Other attributes between cfg(test) and the item are
    skipped over. `#[cfg(not(test))]` never matches CFG_TEST_RE.
    """
    chars = list(source)
    for match in CFG_TEST_RE.finditer(source):
        start = match.start()
        if chars[start] == " ":  # already blanked by an enclosing item
            continue
        # Find the end of the cfg attribute itself.
        i = source.find("]", match.end())
        if i == -1:
            continue
        end = _cfg_item_end(source, _skip_attributes(source, i + 1))
        _blank_range(chars, start, end)
    return "".join(chars)


def _balanced(source: str, start: int, opener: str, closer: str) -> tuple[str, int]:
    """Return (body, end) for the bracket pair opening at ``start``.

    ``start`` indexes the opener; ``end`` is just past the matching
    closer, or the end of the source when the pair never closes (the
    body is still graded -- an unbalanced attribute is not a pass).
    Strings and comments are already stripped by the caller, so a
    bracket inside a literal cannot unbalance the scan.
    """
    depth = 0
    for i in range(start, len(source)):
        if source[i] == opener:
            depth += 1
        elif source[i] == closer:
            depth -= 1
            if depth == 0:
                return source[start + 1 : i], i + 1
    return source[start + 1 :], len(source)


def count_defaults(source: str) -> int:
    """Count serde attributes containing the `default` token in one file.

    Attributes are scanned with balanced brackets and each ``serde(...)``
    argument list with balanced parentheses, so a nested argument such
    as ``bound(deserialize = "...")`` cannot truncate the scan before
    a ``default`` beside it, and a default nested inside ``cfg_attr``
    is counted like a direct one. Only attribute bodies are graded: a
    plain ``serde(...)`` call in code is not a payload default.
    """
    cleaned = remove_cfg_test_items(strip_comments_and_strings(source))
    count = 0
    pos = 0
    while True:
        start = ATTRIBUTE_START_RE.search(cleaned, pos)
        if start is None:
            return count
        body, pos = _balanced(cleaned, start.end() - 1, "[", "]")
        for match in SERDE_TOKEN_RE.finditer(body):
            args, _ = _balanced(body, match.end() - 1, "(", ")")
            if DEFAULT_TOKEN_RE.search(args):
                count += 1


def is_test_file(rel: Path) -> bool:
    if "tests" in rel.parts:
        return True
    if rel.name in TEST_FILE_NAMES:
        return True
    return rel.name.endswith(TEST_FILE_SUFFIXES)


def measure(root: Path) -> dict[str, int]:
    """Per-file default counts (only files with count > 0), scope-relative."""
    scope_dir = root / SCOPE
    if not scope_dir.is_dir():
        raise FileNotFoundError(f"scope not found: {scope_dir}")
    counts: dict[str, int] = {}
    for path in sorted(scope_dir.rglob("*.rs")):
        rel = path.relative_to(scope_dir)
        if is_test_file(rel):
            continue
        count = count_defaults(path.read_text(encoding="utf-8"))
        if count:
            counts[f"{SCOPE}/{rel.as_posix()}"] = count
    return counts


def compare(current: dict[str, int], baseline_counts: dict[str, int]) -> tuple[list[str], list[str]]:
    """Return (increases, decreases) as human-readable lines."""
    increases, decreases = [], []
    for name in sorted(set(current) | set(baseline_counts)):
        # No coercion: load_baseline has already refused a count that is
        # not a non-negative integer, and measure() only produces ints,
        # so a malformed ceiling can never be silently read as a wider
        # (or narrower) allowance here.
        old = baseline_counts.get(name, 0)
        new = current.get(name, 0)
        if new > old:
            suffix = " (new file)" if name not in baseline_counts else ""
            increases.append(f"{name}: {new} > {old} (+{new - old}){suffix}")
        elif new < old:
            decreases.append(f"{name}: {new} < {old} ({new - old})")
    return increases, decreases


def baseline_document(counts: dict[str, int]) -> dict:
    return {
        "schema": 1,
        "scope": SCOPE,
        "counts": dict(sorted(counts.items())),
        "total": sum(counts.values()),
        "_note": (
            "Per-file ceilings for serde `default` (direct `#[serde(...)]` incl. nested-parenthesis arguments, and `#[cfg_attr(..., serde(default))]`) in non-test "
            "platform/sync/src Rust (comments/strings stripped, "
            "*_tests.rs/*_proptests.rs/test_helpers.rs/tests/ excluded, "
            "#[cfg(test)] items removed best-effort). Measured from "
            "committed HEAD via git archive, never a dirty tree. "
            "Decrease passes; increase or a new file fails. Re-baseline "
            "only deliberately: verify-sync-serde-default-budget.py --update"
        ),
    }


def load_baseline(path: Path) -> dict[str, int] | None:
    try:
        document = json.loads(path.read_text(encoding="utf-8"))
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as exc:
        raise ValueError(f"invalid baseline JSON at {path}: {exc}") from exc
    if not isinstance(document, dict) or not isinstance(
            document.get("counts"), dict):
        raise ValueError(f"baseline has no counts object at {path}")
    counts: dict[str, int] = {}
    for name, count in document["counts"].items():
        # type(...) is int, not isinstance: bool is an int subclass, and
        # int() coercion read true/1.0/1.9/"1" as a ceiling of 1 and
        # "999" as a ceiling of 999. Zero stays a legitimate ceiling.
        if type(count) is not int or count < 0:
            raise ValueError(
                f"baseline count for {name!r} must be a non-negative "
                f"integer (got {count!r}) at {path}")
        counts[str(name)] = count
    return counts


def self_test() -> int:
    # Explicit checks, not assert statements: `python -O` strips
    # asserts, which would let this self-test pass vacuously.
    def check(condition, message):
        if not condition:
            raise AssertionError(message)

    with tempfile.TemporaryDirectory(prefix="sync-serde-budget-") as tmp:
        root = Path(tmp)
        src = root / SCOPE
        (src / "queue").mkdir(parents=True)
        (src / "tests").mkdir()
        (src / "a.rs").write_text(
            "struct A {\n"
            "    #[serde(default)]\n"
            "    x: u64,\n"
            '    #[serde(default = "default_x")]\n'
            "    y: u64,\n"
            "    // prose: deliberately without #[serde(default)] here\n"
            "    z: u64,\n"
            "}\n"
            'const S: &str = "#[serde(default)] in a string";\n'
            "#[cfg(test)]\n"
            "mod tests {\n"
            "    struct T { #[serde(default)] q: u64 }\n"
            "}\n"
            "#[cfg(not(test))]\n"
            "struct B { #[serde(default)] w: u64 }\n",
            encoding="utf-8",
        )
        (src / "queue" / "b.rs").write_text(
            'struct C { #[serde(default, rename = "c")] c: u64 }\n'
            "struct D { #[serde(rename = \"d\")] d: u64 }\n",
            encoding="utf-8",
        )
        (src / "a_tests.rs").write_text(
            "struct T { #[serde(default)] q: u64 }\n", encoding="utf-8"
        )
        (src / "tests" / "integration.rs").write_text(
            "struct T { #[serde(default)] q: u64 }\n", encoding="utf-8"
        )

        counts = measure(root)
        expected = {f"{SCOPE}/a.rs": 3, f"{SCOPE}/queue/b.rs": 1}
        check(counts == expected, f"measure: {counts} != {expected}")

        # Clean control and decrease pass; increase and new file fail.
        check(compare(counts, counts) == ([], []),
              "clean compare must pass")
        decreased = {f"{SCOPE}/a.rs": 2, f"{SCOPE}/queue/b.rs": 1}
        inc, dec = compare(decreased, counts)
        check(inc == [] and len(dec) == 1,
              f"decrease compare: {(inc, dec)}")
        gone = {f"{SCOPE}/a.rs": 3}
        inc, dec = compare(gone, counts)
        check(inc == [] and len(dec) == 1,
              f"decrease compare: {(inc, dec)}")
        increased = {f"{SCOPE}/a.rs": 4, f"{SCOPE}/queue/b.rs": 1}
        inc, _ = compare(increased, counts)
        check(len(inc) == 1 and "+1" in inc[0],
              f"increase compare: {inc}")
        new_file = dict(counts, **{f"{SCOPE}/new.rs": 1})
        inc, _ = compare(new_file, counts)
        check(len(inc) == 1 and "new file" in inc[0],
              f"new-file compare: {inc}")

        # A default_something identifier is not the default token.
        check(count_defaults('#[serde(default_value = "x")] struct E;') == 0,
              "default_value is not the default token")
        check(count_defaults("#[serde(default)] struct E;") == 1,
              "serde(default) must count once")

        # A nested parenthesised argument must not hide the default:
        # the old regex stopped its args at the first ")", so an attribute
        # carrying bound(...) alongside default -- in either order --
        # matched nothing at all and escaped the budget entirely. The
        # same held for a default applied conditionally through
        # cfg_attr, which is still a default whenever the feature is on.
        check(count_defaults(
            '#[serde(bound(deserialize = "T: Clone"), default)] '
            "struct E;") == 1,
            "bound(...) before default must not hide the default")
        check(count_defaults(
            '#[serde(default, bound(deserialize = "T: Clone"))] '
            "struct E;") == 1,
            "bound(...) after default must not hide the default")
        check(count_defaults(
            '#[serde(bound(deserialize = "T: Clone"))] struct E;') == 0,
            "bound(...) without default counts nothing")
        check(count_defaults(
            '#[cfg_attr(feature = "x", serde(default))] struct E;') == 1,
            "cfg_attr serde(default) must count once")
        check(count_defaults(
            '#[cfg_attr(feature = "x", serde(rename = "y"))] '
            "struct E;") == 0,
            "cfg_attr without default counts nothing")
        # Attribute context only: a plain serde(...) call is not a
        # payload default and must not inflate the budget.
        check(count_defaults("fn f() { serde(default); }") == 0,
              "plain serde(default) call is not an attribute default")

        # Malformed baseline counts must refuse (exit 2), never coerce.
        # load_baseline used to int()-coerce every count: true, 1.0, 1.9
        # and "1" all read as a ceiling of 1, "999" silently widened a
        # ceiling to 999, and null/list/dict died as a bare TypeError
        # (traceback, exit 1) instead of the documented bad-baseline
        # refusal. A non-object baseline crashed the same way on .get.
        # Counts are non-negative integers; 0 is a real ceiling (any
        # default in that file fails), so it must keep loading.
        def baseline_refused(name, document):
            path = root / "baseline-fixture.json"
            path.write_text(json.dumps(document), encoding="utf-8")
            try:
                load_baseline(path)
            except ValueError:
                return
            raise AssertionError(
                f"{name}: load_baseline accepted a baseline it must refuse")

        for bad_count in (True, 1.0, 1.9, "1", "999", -1, None, [1],
                          {"n": 1}):
            baseline_refused(
                f"count {bad_count!r}",
                {"counts": {f"{SCOPE}/a.rs": bad_count}})
        baseline_refused("non-object baseline", ["counts"])
        fixture_baseline = root / "baseline-fixture.json"
        fixture_baseline.write_text(
            json.dumps({"counts": {f"{SCOPE}/a.rs": 0,
                                   f"{SCOPE}/queue/b.rs": 3}}),
            encoding="utf-8")
        check(load_baseline(fixture_baseline) == {
            f"{SCOPE}/a.rs": 0, f"{SCOPE}/queue/b.rs": 3},
            "zero ceiling must load as a real ceiling")
        # Through main(): a string count that int() would coerce into an
        # exact-fit ceiling must exit 2, not pass the fixture tree.
        fixture_baseline.write_text(
            json.dumps({"counts": {f"{SCOPE}/a.rs": "3",
                                   f"{SCOPE}/queue/b.rs": 1}}),
            encoding="utf-8")
        check(main(["--root", str(root),
                    "--baseline-file", str(fixture_baseline)]) == 2,
              "string-count baseline through main() must exit 2")

    print(
        "SELF-TEST OK (counting, comment/string stripping, cfg(test) "
        "exclusion, test-file exclusion, clean/decrease pass, "
        "increase/new-file fail, nested-bound/cfg_attr defaults counted, "
        "10 refused malformed baselines, "
        "zero ceiling loads, string-count main() refusal)"
    )
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument(
        "--update",
        action="store_true",
        help="rewrite the baseline from the measured tree (deliberate act; "
        "measure from committed HEAD / a clean archive, not a dirty tree)",
    )
    parser.add_argument("--root", type=Path, default=REPO,
                        help="repo root to measure (default: this repo)")
    parser.add_argument("--baseline-file", type=Path, default=DEFAULT_BASELINE)
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    try:
        current = measure(args.root)
    except (FileNotFoundError, UnicodeDecodeError) as exc:
        print(f"FAIL: cannot measure scope: {exc}", file=sys.stderr)
        return 2

    if args.update:
        try:
            old = load_baseline(args.baseline_file) or {}
        except ValueError as exc:
            print(f"FAIL: {exc}", file=sys.stderr)
            return 2
        increases, decreases = compare(current, old)
        for line in increases:
            print(f"  budget raised: {line}")
        for line in decreases:
            print(f"  budget lowered: {line}")
        args.baseline_file.write_text(
            json.dumps(baseline_document(current), indent=2) + "\n",
            encoding="utf-8",
        )
        print(
            f"wrote {args.baseline_file} "
            f"({len(current)} files, total {sum(current.values())})"
        )
        return 0

    try:
        baseline = load_baseline(args.baseline_file)
    except ValueError as exc:
        print(f"FAIL: {exc}", file=sys.stderr)
        return 2
    if baseline is None:
        print(
            f"FAIL: baseline missing at {args.baseline_file}; "
            "run with --update from a clean HEAD archive",
            file=sys.stderr,
        )
        return 2

    increases, decreases = compare(current, baseline)
    if increases:
        print("FAIL: #[serde(default...)] budget increased in platform/sync:")
        for line in increases:
            print(f"  {line}")
        print(
            "A missing producer-always-sent key must refuse, not default "
            "to a plausible value. Remove the default, or re-baseline "
            "deliberately with --update and justify it in review."
        )
        return 1
    total = sum(current.values())
    print(
        f"OK: #[serde(default...)] within budget in {SCOPE} "
        f"({len(current)} files, total {total})"
    )
    if decreases:
        print("Budget decreased -- re-baseline with --update to lock it in:")
        for line in decreases:
            print(f"  {line}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
