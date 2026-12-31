#!/usr/bin/env python3
"""Verify the kasirmu-core production line count stays at or below its baseline.

Phase 3 P3.4 (docs/records/superseded/phase3-implementation-tickets.md section 5).
The plan Core Size Ratchet (section 11.1) needs a measured ceiling: extraction
can otherwise be undone by new logic landing back in core with nothing to notice.

The measure is deliberately narrow and mechanical: the number of NON-BLANK lines
in production Rust source under crates/kasirmu-core/src, excluding
  - whole test files (a *_tests.rs basename, tests.rs, or anything under a tests/
    directory),
  - inline #[cfg(test)] mod <name> { ... } blocks inside an otherwise production
    file, and
  - cfg(test)-only module files (owner ruling 2026-12-28): a file reached only
    through #[cfg(test)] module declarations -- testing.rs, test_helpers.rs,
    *_proptests.rs, sync_test_pins.rs -- plus its submodules and any file whose
    own inner attribute is #![cfg(test)]. A file also declared for production,
    or declared under cfg(any(test, ...)) where it can compile without test,
    still counts, as does an undeclared file: the exclusion must never become
    a hiding place for production logic.

Comments and string bodies are masked before anything is counted, so a comment
line is not a line of code and a brace inside a log message does not close a block.
Blank lines are not counted; a line that is only whitespace after masking is blank.

The baseline (scripts/core-size-baseline.json) records the ceiling. The checker
FAILS when the measured count RISES above it and prints the delta; it does not
fail when the count falls, but it does REPORT the headroom so lowering the ceiling
stays a deliberate, visible edit -- exactly how a retired namespace edge leaves
scripts/namespace-governance-baseline.json.

SECOND BUDGET, PER FILE (bug-hunt SC-3, 2026-12-10). AGENTS.md §6.2 also bounds
one FILE: "Production `.rs` files under 1,000 lines (preferably < 600)". The
whole-crate ratchet cannot grade that rule -- a file can be enormous while the
crate total is flat, and the SC-3 harvest proved it: the row named two files
measured with `wc -l` (raw lines, comments and blanks included), while the two
files that actually break the rule were never named. The two budgets share the
classifier above (mask, strip, count) because a per-file count that let
comments count would fail a documented file for its own documentation.

The per-file limit and its exceptions live in scripts/file-size-baseline.json.
The checker FAILS when a production file exceeds its limit and lists every
offender with its count and delta. An exception entry must name its reason in
the baseline; a reason is a sentence a reader can check, which is the only thing
that keeps the escape hatch from becoming the gate.
"""

from __future__ import annotations

import argparse
import json
import os
import re
import sys
from pathlib import Path
from typing import NamedTuple

BASELINE_NAME = "core-size-baseline.json"
SOURCE_DIR = Path("crates/kasirmu-core/src")

#: AGENTS.md §6.2, the per-file bound: "under 1,000 lines (preferably < 600)".
PER_FILE_LIMIT = 1000
#: The per-file budget's own baseline, so the escape hatch is a reviewed file
#: rather than an argument in a commit message.
PER_FILE_BASELINE_NAME = "file-size-baseline.json"
#: Directories that are never production source: never compiled, or generated.
PER_FILE_SKIP_DIRS = frozenset({"target", "node_modules", ".git"})
#: Largest line budget a baseline may record. A ceiling is a deliberate,
#: reviewed raise, so this does not stop one -- it only refuses values no
#: line count in this repository could ever approach, which arrive by
#: type confusion (a float exponent, a pasted timestamp), not by review.
MAX_BUDGET_LINES = 100_000_000


def _is_line_budget(value) -> bool:
    """A recorded ceiling/limit is a genuine non-negative int, or refused.

    Never int()-coerced: int("999999") and int(999999.9) read a malformed
    baseline as a real raise and the gate passed an over-ceiling tree,
    int(True) read as 1, and int(None)/int([...])/int(NaN) died as a
    traceback instead of the named FAIL refusal. type() is int, not
    isinstance: bool is an int subclass, so isinstance would keep the
    true->1 hole. A malformed db_ceiling was worse than coercion -- it
    read as "not yet split" and silently disabled both split budgets.
    """
    return type(value) is int and 0 <= value <= MAX_BUDGET_LINES


def configure_streams() -> None:
    for stream in (sys.stdout, sys.stderr):
        try:
            stream.reconfigure(encoding="utf-8")  # type: ignore[attr-defined]
        except (AttributeError, ValueError):
            pass


def fail(message: str) -> int:
    print(f"verify-core-size: FAIL: {message}", file=sys.stderr)
    return 1


def load_json(path: Path, label: str):
    try:
        with path.open(encoding="utf-8") as handle:
            return json.load(handle)
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as exc:
        raise SystemExit(f"verify-core-size: {label} is not valid JSON: {exc}") from exc


#: One pass over the constructs whose contents must not be read as code.
#: Alternation order matters: comments before strings (a quote inside a
#: comment opens nothing), raw strings before plain strings (the r# prefix
#: is part of the token), char literals last (a lifetime apostrophe that
#: does not close after one character matches nothing and is blanked below).
_MASK_TOKEN_RE = re.compile(
    r"//[^\n]*"
    r"|/\*.*?(?:\*/|\Z)"
    r'|r(#+)".*?"\1'
    r'|r"(?:\\.|[^"\\])*"'
    r'|"(?:\\.|[^"\\])*(?:"|\Z)'
    r"|`(?:\\.|[^`\\])*(?:`|\Z)"
    r"|'(?:\\.|[^'\\])'",
    re.DOTALL,
)
_NON_NEWLINE_RE = re.compile(r"[^\n]")


def mask_comments_and_strings(text: str) -> str:
    """Blank comment and string contents, preserving offsets and newlines.

    The same helper scripts/verify/verify-namespace-governance.py carries, and for the
    same reason: a brace inside a doc comment or a log message must not be read
    as the brace that closes a #[cfg(test)] module.

    Regex-tokenised rather than char-by-char: the cfg(test) reachability scan
    masks every file that declares a module, and the old per-character loop
    made that scan alone cost several seconds per gate run. The token rules
    are the old loop's, including blanking a lifetime apostrophe that opens
    no char literal.
    """
    def blank(match: re.Match) -> str:
        token = match.group(0)
        if "\n" not in token:
            return " " * len(token)
        return _NON_NEWLINE_RE.sub(" ", token)

    return _MASK_TOKEN_RE.sub(blank, text).replace("'", " ")


def is_test_file(path: Path, source_dir: Path) -> bool:
    """A whole file that is test scaffolding rather than production source."""
    name = path.name
    if name.endswith("_tests.rs") or name == "tests.rs":
        return True
    rel = path.relative_to(source_dir)
    return any(part == "tests" for part in rel.parts[:-1])


class _ModuleDecl(NamedTuple):
    """One `mod` declaration: span, name, shape, and test-only verdict."""

    start: int
    end: int
    name: str
    inline: bool
    test_only: bool
    path_attr: str | None
    enclosing: tuple[str, ...]


def _attribute_spans(masked: str) -> list[tuple[int, int, bool, str]]:
    """(start, end, inner, body) for every attribute in masked source.

    Strings and comments are already blank, so a bracket inside either cannot
    unbalance the scan. The body is the masked text between the brackets; a
    #[path = "..."] value is recovered from the raw source at the same
    offsets, which the masker preserves.
    """
    spans: list[tuple[int, int, bool, str]] = []
    i = 0
    while True:
        i = masked.find("#", i)
        if i == -1:
            return spans
        j = i + 1
        inner = j < len(masked) and masked[j] == "!"
        if inner:
            j += 1
        if j >= len(masked) or masked[j] != "[":
            i += 1
            continue
        depth = 0
        k = j
        while k < len(masked):
            if masked[k] == "[":
                depth += 1
            elif masked[k] == "]":
                depth -= 1
                if depth == 0:
                    break
            k += 1
        if depth != 0:
            return spans
        spans.append((i, k + 1, inner, masked[j + 1:k]))
        i = k + 1


def _split_top_level(text: str) -> list[str]:
    """Split on commas that are not nested in parentheses or brackets."""
    parts: list[str] = []
    depth = 0
    start = 0
    for i, char in enumerate(text):
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif char == "," and depth == 0:
            parts.append(text[start:i])
            start = i + 1
    parts.append(text[start:])
    return parts


def _cfg_implies_test(predicate: str) -> bool:
    """True when a cfg predicate can only hold while compiling tests.

    `test` itself, `all(test, ...)` (every arm must hold), and
    `any(all(test, ...), test)` (every arm implies test). `any(test, ...)`
    does NOT qualify: the module can compile in production under the other
    arm, so it stays production. Anything unrecognised fails safe to False.
    """
    predicate = predicate.strip()
    if predicate == "test":
        return True
    for fn, combine in (("all", any), ("any", all)):
        if predicate.startswith(fn + "(") and predicate.endswith(")"):
            arms = _split_top_level(predicate[len(fn) + 1:-1])
            return bool(arms) and combine(_cfg_implies_test(arm) for arm in arms)
    return False


def _attr_implies_test(body: str) -> bool:
    """True for a cfg(...) attribute body whose predicate implies test."""
    body = body.strip()
    return (
        body.startswith("cfg(")
        and body.endswith(")")
        and _cfg_implies_test(body[len("cfg("):-1])
    )


def _matching_brace(masked: str, open_pos: int) -> int:
    """Offset just past the brace matching masked[open_pos], or end of text."""
    depth = 0
    for i in range(open_pos, len(masked)):
        if masked[i] == "{":
            depth += 1
        elif masked[i] == "}":
            depth -= 1
            if depth == 0:
                return i + 1
    return len(masked)


#: A module declaration after its attributes, visibility included. Anchored
#: at the attribute group's end, so the visibility alternative costs nothing.
_MOD_AFTER_ATTRS_RE = re.compile(
    r"(?:pub\s*(?:\([^)]*\))?\s+)?"
    r"(?:unsafe\s+)?"
    r"(mod)\s+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)\s*(;|\{)"
)
#: A bare module declaration anywhere in a file. The scan pattern stays
#: minimal -- no visibility alternative -- because it runs over every file
#: that declares a module; a test-only declaration's span starts at its
#: attributes, so visibility only matters in the anchored pattern above.
_MOD_RE = re.compile(r"\b(mod)\s+(?:r#)?([A-Za-z_][A-Za-z0-9_]*)\s*(;|\{)")


def _record_module_decl(raw: str, masked: str, found: list, seen_mod_pos: set,
                        start: int, match: re.Match,
                        group: list[tuple[int, int, str]]) -> None:
    """Append one declaration; dedupe keyed on the `mod` keyword.

    The anchored pattern's match starts at the visibility, the bare scan's
    at `mod`, and both must dedupe to one declaration or a pub(crate) test
    module gains a phantom production declaration from the bare scan.
    """
    inline = match.group(3) == "{"
    end = _matching_brace(masked, match.end() - 1) if inline else match.end()
    test_only = any(_attr_implies_test(body) for _s, _e, body in group)
    path_attr = None
    for attr_start, attr_end, body in group:
        if body.strip().startswith("path"):
            value = re.search(r'"([^"]*)"', raw[attr_start:attr_end])
            if value is not None:
                path_attr = value.group(1)
    found.append((start, end, match.group(2), inline, test_only, path_attr))
    seen_mod_pos.add(match.start(1))


def _attribute_group(masked: str, by_start: dict, start: int, end: int,
                     body: str) -> tuple[list[tuple[int, int, str]], int]:
    """The stacked attributes starting at one span, and where they end."""
    group = [(start, end, body)]
    pos = end
    while True:
        nxt = pos
        while nxt < len(masked) and masked[nxt] in " \t\r\n":
            nxt += 1
        following = by_start.get(nxt)
        if following is None or following[1]:
            return group, nxt
        group.append((nxt, following[0], following[2]))
        pos = following[0]


def _with_enclosing_modules(found: list) -> list[_ModuleDecl]:
    """Declarations with their enclosing inline modules resolved.

    A declaration inside an inline module that is itself test-only is
    test-only too, whatever its own attributes say.
    """
    inline_spans = [decl for decl in found if decl[3]]
    declarations: list[_ModuleDecl] = []
    for start, end, name, inline, test_only, path_attr in found:
        enclosing = sorted(
            (span for span in inline_spans if span[0] < start < span[1]),
            key=lambda span: span[1] - span[0],
            reverse=True,
        )
        declarations.append(_ModuleDecl(
            start=start,
            end=end,
            name=name,
            inline=inline,
            test_only=test_only or any(span[4] for span in enclosing),
            path_attr=path_attr,
            enclosing=tuple(span[2] for span in enclosing),
        ))
    return declarations


def _module_declarations(raw: str, masked: str) -> list[_ModuleDecl]:
    """Every module declaration in one file, with its test-only verdict.

    A declaration is test-only when one of its cfg attributes implies test
    (stacked cfg attributes must all hold, so one implying test is enough)
    or when it sits inside an inline module that is itself test-only.
    Visibility (`pub(crate) mod testing;`) and attribute order
    (`#[path = "..."] #[cfg(test)] mod x;`) are both recognised -- the two
    shapes the old line-based stripper missed.
    """
    attrs = _attribute_spans(masked)
    by_start = {start: (end, inner, body) for start, end, inner, body in attrs}
    found: list[tuple[int, int, str, bool, bool, str | None]] = []
    seen_mod_pos: set[int] = set()
    for start, end, inner, body in attrs:
        if inner:
            continue
        group, pos = _attribute_group(masked, by_start, start, end, body)
        match = _MOD_AFTER_ATTRS_RE.match(masked, pos)
        if match is not None and match.start(1) not in seen_mod_pos:
            _record_module_decl(raw, masked, found, seen_mod_pos,
                                start, match, group)
    for match in _MOD_RE.finditer(masked):
        if match.start(1) not in seen_mod_pos:
            _record_module_decl(raw, masked, found, seen_mod_pos,
                                match.start(), match, [])
    return _with_enclosing_modules(found)

def _has_inner_cfg_test(masked: str) -> bool:
    """True when the file gates itself with an inner #![cfg(test)]."""
    return any(
        inner and _attr_implies_test(body)
        for _start, _end, inner, body in _attribute_spans(masked)
    )


def strip_test_modules(masked: str) -> str:
    """Remove #[cfg(test)] module declarations from masked source.

    Both shapes go: an inline module (``#[cfg(test)] mod tests { ... }``,
    whole brace-balanced block) and an external declaration
    (``#[cfg(test)] #[path = "..."] pub(crate) mod testing;``), attributes
    included, because the module they name is test scaffolding either way.
    Spans are blanked in place, preserving newlines and any production code
    sharing the line. A #[cfg(test)] attribute on anything that is not a
    module -- a helper function, say -- is left alone and still counts: the
    ruling covers files and modules, not items.
    """
    chars = list(masked)
    for decl in _module_declarations(masked, masked):
        if not decl.test_only:
            continue
        for i in range(decl.start, decl.end):
            if chars[i] != "\n":
                chars[i] = " "
    return "".join(chars)


def _decl_target(source: Path, decl: _ModuleDecl) -> Path:
    """The file an external module declaration resolves to (Rust's rules)."""
    if decl.path_attr is not None:
        base = source.parent.joinpath(*decl.enclosing)
        target = base / decl.path_attr
    else:
        if source.name in ("lib.rs", "main.rs", "mod.rs"):
            base = source.parent
        else:
            base = source.parent / source.stem
        base = base.joinpath(*decl.enclosing)
        candidates = [base / f"{decl.name}.rs", base / decl.name / "mod.rs"]
        target = next((c for c in candidates if c.is_file()), candidates[0])
    target = Path(os.path.normpath(target))
    if target.is_dir():
        target = target / "mod.rs"
    return target.resolve()


def _is_test_context(path: Path, root: Path) -> bool:
    """A file whose plain declarations are test scaffolding by location."""
    rel = path.relative_to(root)
    return (
        path.name.endswith("_tests.rs")
        or path.name == "tests.rs"
        or "tests" in rel.parts[:-1]
        or "benches" in rel.parts[:-1]
    )


def _scan_module_declarations(root: Path):
    """(files, external declarations per file, inner-#![cfg(test)] files)."""
    files: list[Path] = []
    declarations: dict[Path, list[_ModuleDecl]] = {}
    inner_test: set[Path] = set()
    for path in sorted(root.rglob("*.rs")):
        if any(part in PER_FILE_SKIP_DIRS for part in path.relative_to(root).parts):
            continue
        resolved = path.resolve()
        files.append(resolved)
        raw = path.read_text(encoding="utf-8", errors="replace")
        # Only a file that can declare a module, or gate itself with an
        # inner attribute, needs masking and parsing; the rest are leaves.
        if "#!" not in raw and not (
            ("mod " in raw or "mod\t" in raw or "mod\n" in raw)
            and _MOD_RE.search(raw) is not None
        ):
            declarations[resolved] = []
            continue
        masked = mask_comments_and_strings(raw)
        declarations[resolved] = [
            decl for decl in _module_declarations(raw, masked) if not decl.inline
        ]
        if _has_inner_cfg_test(masked):
            inner_test.add(resolved)
    return files, declarations, inner_test


def _module_edges(declarations: dict, file_set: set) -> list[tuple[Path, Path, bool]]:
    """(source, target, test_only) for every declaration naming a real file."""
    edges: list[tuple[Path, Path, bool]] = []
    for source, decls in declarations.items():
        for decl in decls:
            target = _decl_target(source, decl)
            if target in file_set:
                edges.append((source, target, decl.test_only))
    return edges


def _production_reachable(root: Path, files: list, edges: list,
                          inner_test: set) -> set[Path]:
    """Files with a production route: undeclared, or declared for production
    from a production file. Propagation runs to a fixed point."""
    declared = {target for _source, target, _test in edges}
    production = {
        path for path in files
        if path not in declared
        and path not in inner_test
        and not _is_test_context(path, root)
    }
    changed = True
    while changed:
        changed = False
        for source, target, test_only in edges:
            if (
                not test_only
                and source in production
                and target not in production
                and target not in inner_test
            ):
                production.add(target)
                changed = True
    return production


def _test_only_reachable(root: Path, edges: list, production: set,
                         inner_test: set) -> set[Path]:
    """Files every route to which is test-gated, propagated to a fixed point."""
    test_only_files = set(inner_test)
    changed = True
    while changed:
        changed = False
        for source, target, test_only in edges:
            if target in production or target in test_only_files:
                continue
            if (
                test_only
                or source in test_only_files
                or (source not in production and _is_test_context(source, root))
            ):
                test_only_files.add(target)
                changed = True
    return test_only_files


def cfg_test_only_files(root: Path) -> set[Path]:
    """Resolved paths of every cfg(test)-only module file under root.

    Reachability decides, not the basename. A file is production-reachable
    when some production file declares it without a test-implying cfg, or
    when nothing declares it at all (crate roots, build scripts, orphans --
    an undeclared file must keep counting, or deleting a declaration would
    hide production logic from the ratchet). A file is cfg(test)-only when
    every route to it is test-gated: declared under a test-implying cfg,
    declared from inside a cfg(test)-only file or a *_tests.rs/tests/ file,
    or gating itself with #![cfg(test)]. Submodules of a cfg(test)-only
    file inherit the verdict through the same propagation, and a file with
    even one production route is never excluded.
    """
    root = Path(root).resolve()
    files, declarations, inner_test = _scan_module_declarations(root)
    edges = _module_edges(declarations, set(files))
    production = _production_reachable(root, files, edges, inner_test)
    test_only_files = _test_only_reachable(root, edges, production, inner_test)
    return test_only_files - production

def count_lines(path: Path, source_dir: Path) -> int:
    raw = path.read_text(encoding="utf-8", errors="replace")
    masked = mask_comments_and_strings(raw)
    stripped = strip_test_modules(masked)
    return sum(1 for line in stripped.split("\n") if line.strip())


def production_sources(root: Path, excluded: set[Path] | None = None) -> list[Path]:
    source_dir = root / SOURCE_DIR
    if not source_dir.is_dir():
        return []
    if excluded is None:
        excluded = cfg_test_only_files(root)
    return sorted(
        path for path in source_dir.rglob("*.rs")
        if not is_test_file(path, source_dir) and path.resolve() not in excluded
    )


def repo_production_sources(root: Path, excluded: set[Path] | None = None) -> list[Path]:
    """Every production `.rs` in the checkout, by the same test-file rule.

    Deliberately NOT `SOURCE_DIR`-scoped: §6.2's bound is per file and applies
    to every crate and app, and the SC-3 harvest's two misses lived outside
    kasirmu-core. `benches/` is skipped because a criterion bench is
    measurement scaffolding, not production code, and `tests/` because the
    rule's own exception covers it. cfg(test)-only module files are skipped
    by the same reachability rule as the whole-crate ratchet.
    """
    if excluded is None:
        excluded = cfg_test_only_files(root)
    out: list[Path] = []
    for path in sorted(root.rglob("*.rs")):
        rel = path.relative_to(root)
        parts = rel.parts
        if any(part in PER_FILE_SKIP_DIRS for part in parts):
            continue
        if "benches" in parts[:-1] or "tests" in parts[:-1]:
            continue
        if path.name.endswith("_tests.rs") or path.name == "tests.rs":
            continue
        if path.resolve() in excluded:
            continue
        out.append(path)
    return out

def per_file_measure(root: Path, limit: int, exceptions: dict,
                     excluded: set[Path] | None = None) -> tuple[list[tuple[str, int, int]], int]:
    """(rows, over_limit) for the per-file budget. rows: (rel path, count, allowed).

    `allowed` is the exception's own limit when one is recorded and the plain
    limit otherwise, so an exception RAISES a file's ceiling deliberately
    instead of deleting the row.
    """
    rows: list[tuple[str, int, int]] = []
    over = 0
    for path in repo_production_sources(root, excluded):
        rel = str(path.relative_to(root)).replace("\\", "/")
        allowed = limit
        entry = exceptions.get(rel)
        if isinstance(entry, dict) and type(entry.get("limit")) is int:
            allowed = entry["limit"]
        count = count_lines(path, path.parent)
        rows.append((rel, count, allowed))
        if count > allowed:
            over += 1
    return rows, over


#: The crate's database layer, measured separately from everything else.
#:
#: WHY TWO BUDGETS (ADR-67). `db/` is one `impl Store<'_>` surface -- inherent methods on
#: the crate's own database handle. It cannot move out of the crate without moving the
#: crate, so it can never be an extraction target. Measured 2026-10-24: 27,481 of the
#: crate's 40,616 production lines (67.7%) live here.
#:
#: Phase 3 P3.4 introduced this ratchet to stop "new logic landing back in core" after the
#: feature modules moved out to `modules/`. That rule is about the OTHER 32.3% -- logic
#: that could live in a module. Grading one combined number conflates "the product has a
#: lot of SQL" with "modularity regressed", and the combined number was raised four times
#: in five days (+1,548 lines) because every raise was individually correct.
DB_PREFIX = "crates/kasirmu-core/src/db/"


def measure(root: Path, excluded: set[Path] | None = None):
    """(total, file_count, per_file, db_total, non_db_total).

    `total` is what the original single-budget gate graded and is still reported, so the
    transition changes nothing a reader already relies on. `db_total` and `non_db_total`
    partition it exactly: they always sum to `total`.
    """
    source_dir = root / SOURCE_DIR
    per_file: list[tuple[str, int]] = []
    total = 0
    db_total = 0
    for path in production_sources(root, excluded):
        count = count_lines(path, source_dir)
        rel = str(path.relative_to(root)).replace("\\", "/")
        per_file.append((rel, count))
        total += count
        if rel.startswith(DB_PREFIX):
            db_total += count
    return total, len(per_file), per_file, db_total, total - db_total


def _rel(path: Path, root: Path) -> str:
    """Path relative to the repo when possible, else the absolute path.

    A baseline passed with `--baseline-file` may live outside the checkout (a scratch
    file, a worktree copy). `Path.relative_to` RAISES in that case, and it raises INSIDE
    the failure message -- so the gate crashed with a ValueError instead of reporting the
    violation it had just detected. Measured 2026-10-24 by pointing --baseline-file at a
    temp file: the db-budget finding was computed, then lost to this.
    """
    try:
        return str(path.relative_to(root))
    except ValueError:
        return str(path)



class _Counts(NamedTuple):
    """The whole-crate measure: total, split by the ADR-67 db budget."""

    total: int
    file_count: int
    per_file: list
    db_total: int
    non_db_total: int


class _PerFile(NamedTuple):
    """The per-file budget measure: rows, offenders, limit, longest file."""

    rows: list
    over: int
    limit: int
    worst: int


def _parse_args(argv):
    """The command line, exactly as main() has always accepted it."""
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, help="Repository root (defaults to the script parent).")
    parser.add_argument("--baseline-file", type=Path, help="Baseline JSON path.")
    parser.add_argument("--json", action="store_true", help="Emit stable JSON.")
    parser.add_argument("--emit-baseline", action="store_true", help="Rewrite the baseline from the current count.")
    parser.add_argument("--self-test", action="store_true", help="Run the built-in classifier tests and exit.")
    parser.add_argument("--files", action="store_true", help="List per-file counts (report-only).")
    parser.add_argument("--per-file", action="store_true", help="Grade the AGENTS.md §6.2 per-file budget only (the whole-crate ratchet still runs otherwise).")
    parser.add_argument("--per-file-baseline-file", type=Path, help="Per-file baseline JSON path.")
    parser.add_argument("--emit-per-file-baseline", action="store_true", help="Rewrite the per-file baseline from the current tree (no exceptions).")
    args = parser.parse_args(argv)
    return args


def _resolve_paths(args, root) -> tuple[Path, Path, Path]:
    """(root, baseline, per-file baseline) for one run.

    A root kwarg redirects the measured tree AND the baselines, so
    --emit-baseline under a fixture writes the fixture's baseline.
    """
    if root is not None:
        root = Path(root).resolve()
    else:
        root = (args.root or Path(__file__).resolve().parents[2]).resolve()
    baseline_path = args.baseline_file or (root / "scripts" / BASELINE_NAME)
    per_file_baseline_path = args.per_file_baseline_file or (root / "scripts" / PER_FILE_BASELINE_NAME)
    return root, baseline_path, per_file_baseline_path


def _per_file_budget(root: Path, per_file_baseline_path: Path, excluded: set) -> _PerFile | int:
    # ── the per-file budget (AGENTS.md §6.2) ─────────────────────────────────
    # Its own baseline, loaded FIRST so --emit-per-file-baseline can write it
    # without needing the whole-crate baseline to exist.
    per_file_baseline = load_json(per_file_baseline_path, "per-file baseline")
    if per_file_baseline is None:
        # A missing per-file baseline is NOT a silent pass: with no baseline the
        # limit is still read from the constant, so the check stays live and the
        # report says what to create.
        per_file_baseline = {}
    if not isinstance(per_file_baseline, dict):
        return fail(
            f"per-file baseline at {_rel(per_file_baseline_path, root)} must be a "
            f"JSON object (got {type(per_file_baseline).__name__}); refusing to grade "
            "against a malformed baseline."
        )
    per_file_limit = per_file_baseline.get("limit", PER_FILE_LIMIT)
    if not _is_line_budget(per_file_limit):
        return fail(
            f"per-file baseline limit must be a non-negative integer line budget "
            f"(got {per_file_limit!r}) in {_rel(per_file_baseline_path, root)}; "
            "refusing to coerce it."
        )
    per_file_exceptions = per_file_baseline.get("files", {})
    if not isinstance(per_file_exceptions, dict):
        return fail(
            f"per-file baseline 'files' must be a JSON object of exceptions "
            f"(got {type(per_file_exceptions).__name__}) in "
            f"{_rel(per_file_baseline_path, root)}; refusing to grade against a "
            "malformed baseline."
        )
    for rel, entry in per_file_exceptions.items():
        if not isinstance(entry, dict):
            return fail(
                f"per-file exception for {rel!r} must be a JSON object with a "
                f"limit and reason (got {entry!r}) in "
                f"{_rel(per_file_baseline_path, root)}."
            )
        if "limit" in entry and not _is_line_budget(entry["limit"]):
            return fail(
                f"per-file exception limit for {rel!r} must be a non-negative "
                f"integer line budget (got {entry['limit']!r}) in "
                f"{_rel(per_file_baseline_path, root)}; refusing to coerce it."
            )
    rows, over = per_file_measure(root, per_file_limit, per_file_exceptions, excluded)
    worst = max((count for _rel, count, _allowed in rows), default=0)
    return _PerFile(rows=rows, over=over, limit=per_file_limit, worst=worst)


def _emit_per_file_baseline(per_file_baseline_path: Path, per_file: _PerFile) -> int:
    document = {
        "schema_version": 1,
        "description": (
            "Per-file production line budget (AGENTS.md §6.2: production .rs files under 1,000 lines, "
            "preferably < 600). scripts/verify/verify-core-size.py fails when a production file exceeds its limit, "
            "or the limit recorded for it under 'files'. An exception must name its reason."
        ),
        "measure": "non-blank lines per production .rs file, masked and test-stripped, cfg(test)-only module files excluded (same classifier as the whole-crate ratchet)",
        "limit": PER_FILE_LIMIT,
        "files": {},
    }
    per_file_baseline_path.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    print(f"verify-core-size: wrote per-file baseline (limit {PER_FILE_LIMIT}, no exceptions, {len(per_file.rows)} production files)")
    return 0


def _per_file_only_report(root: Path, per_file_baseline_path: Path, per_file: _PerFile) -> int:
    for rel, count, allowed in sorted(per_file.rows, key=lambda row: -row[1]):
        mark = "OVER" if count > allowed else "    "
        print(f"{mark} {count:6d} / {allowed:5d}  {rel}")
    print(f"{per_file.worst:6d} longest; {per_file.over} file(s) over limit (limit {per_file.limit})")
    if per_file.over:
        return fail(
            f"{per_file.over} production .rs file(s) exceed the {per_file.limit}-line AGENTS.md §6.2 budget: "
            + ", ".join(f"{rel} ({count})" for rel, count, allowed in per_file.rows if count > allowed)
            + ". Split the file, or record a reviewed exception with its reason in "
            f"{_rel(per_file_baseline_path, root)}."
        )
    return 0


def _emit_baseline(baseline_path: Path, counts: _Counts) -> int:
    document = {
        "schema_version": 1,
        "description": (
            "Ceiling for the kasirmu-core production line count (Phase 3 P3.4, plan section 11.1). "
            "scripts/verify/verify-core-size.py fails when the measured count rises above ceiling. "
            "Lowering it is a deliberate edit, exactly as a retired namespace edge leaves "
            "scripts/namespace-governance-baseline.json."
        ),
        "measure": "non-blank lines in crates/kasirmu-core/src production .rs files, minus #[cfg(test)] module declarations, inline blocks, and cfg(test)-only module files",
        "ceiling": counts.total,
        # ADR-67: `db/` is the crate's own Store layer and can never be extracted, so it
        # gets its own budget. The two ceilings are INDEPENDENT and their sum is NOT
        # `ceiling`: `ceiling` stays the whole-crate ratchet (so every historical raise
        # keeps its meaning), while `db_ceiling` + `non_db_ceiling` partition TODAY's tree.
        "db_ceiling": counts.db_total,
        "non_db_ceiling": counts.non_db_total,
        "measured_files": counts.file_count,
    }
    baseline_path.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8")
    print(f"verify-core-size: wrote baseline (ceiling {counts.total} = db {counts.db_total} + non-db {counts.non_db_total}, {counts.file_count} files)")
    return 0


class _Deltas(NamedTuple):
    """The measure against each ceiling; db fields None when unsplit."""

    ceiling: int
    delta: int
    split: bool
    db_ceiling: int | None
    db_delta: int | None
    non_db_ceiling: int | None
    non_db_delta: int | None


def _deltas(baseline: dict, counts: _Counts) -> _Deltas:
    """Ceilings and deltas from the baseline.

    ADR-67 second budget. `db_ceiling` is OPTIONAL on purpose: a baseline
    written before the split has no such key, and the gate must keep
    grading such a tree exactly as it did yesterday rather than refusing
    it. Absent means "not yet split".
    """
    ceiling = baseline.get("ceiling", 0)
    db_ceiling = baseline.get("db_ceiling")
    split = isinstance(db_ceiling, int)
    return _Deltas(
        ceiling=ceiling,
        delta=counts.total - ceiling,
        split=split,
        db_ceiling=db_ceiling,
        db_delta=counts.db_total - db_ceiling if split else None,
        non_db_ceiling=int(baseline.get("non_db_ceiling", 0)) if split else None,
        non_db_delta=(counts.non_db_total
                      - int(baseline.get("non_db_ceiling", 0))) if split else None,
    )


def _print_json_report(baseline: dict, counts: _Counts, per_file: _PerFile,
                       deltas: _Deltas) -> None:
    """The stable JSON report."""
    payload = {
        "measured": counts.total,
        "ceiling": deltas.ceiling,
        "delta": deltas.delta,
        "measured_files": counts.file_count,
        "baseline_files": baseline.get("measured_files"),
        # The SPLIT is reported even when no db ceiling is recorded, so a reader
        # can always see how much of the number is immovable.
        "db": counts.db_total,
        "non_db": counts.non_db_total,
        "db_ceiling": deltas.db_ceiling,
        "db_delta": deltas.db_delta,
        "non_db_delta": deltas.non_db_delta,
        "ok": deltas.delta <= 0 and (deltas.db_delta is None or deltas.db_delta <= 0)
              and (deltas.non_db_delta is None or deltas.non_db_delta <= 0),
        # The per-file budget: `longest` is the biggest production file and
        # `over` the count of offenders, so a reader sees the §6.2 health of
        # the tree without re-deriving it from the whole-crate numbers.
        "per_file": {
            "limit": per_file.limit,
            "longest": per_file.worst,
            "over": per_file.over,
            "offenders": [
                {"file": rel, "count": count, "limit": allowed}
                for rel, count, allowed in per_file.rows if count > allowed
            ],
        },
    }
    print(json.dumps(payload, indent=2))


def _print_human_report(counts: _Counts, per_file: _PerFile,
                        deltas: _Deltas) -> None:
    """The human report: ceiling line, split line, per-file line."""
    if deltas.delta > 0:
        print(f"verify-core-size: measured {counts.total} vs ceiling {deltas.ceiling} (+{deltas.delta} lines)", file=sys.stderr)
    else:
        print(f"verify-core-size: measured {counts.total} vs ceiling {deltas.ceiling} ({deltas.delta} lines, headroom {-deltas.delta})")
    # Always print the split: 67.7% of this number cannot ever move, and a reader
    # who does not know that will read every raise as drift.
    line = f"  split: db {counts.db_total}"
    if deltas.split:
        line += f" (ceiling {deltas.db_ceiling}, {deltas.db_delta:+d})"
    line += f" + non-db {counts.non_db_total}"
    if deltas.split:
        line += f" (ceiling {deltas.non_db_ceiling}, {deltas.non_db_delta:+d})"
    print(line)
    # The per-file half, on the same run: the longest production file and the
    # number of offenders, so a green whole-crate line cannot be read as
    # "§6.2 is clean".
    if per_file.over:
        print(
            f"  per-file: {per_file.over} file(s) over the {per_file.limit}-line §6.2 limit — "
            + ", ".join(f"{rel} ({count})" for rel, count, allowed in per_file.rows if count > allowed),
            file=sys.stderr,
        )
    else:
        print(f"  per-file: longest {per_file.worst} lines, 0 over the {per_file.limit}-line §6.2 limit")


def _print_report(json_flag: bool, baseline: dict, counts: _Counts,
                  per_file: _PerFile) -> _Deltas:
    """Print the measure against its ceilings; return the deltas to grade."""
    deltas = _deltas(baseline, counts)
    if json_flag:
        _print_json_report(baseline, counts, per_file, deltas)
    else:
        _print_human_report(counts, per_file, deltas)
    return deltas


def _grade(root: Path, baseline_path: Path, per_file_baseline_path: Path,
           per_file: _PerFile, deltas: _Deltas) -> int:
    """The verdict: each budget graded on every run, in ceiling order."""
    if deltas.delta > 0:
        return fail(
            f"kasirmu-core grew by {deltas.delta} production line(s) above the {deltas.ceiling}-line ceiling. "
            "Extract the new logic into its module, or lower the ceiling deliberately by editing "
            f"{_rel(baseline_path, root)} in a commit that says why."
        )
    # ADR-67: the db budget is graded separately, with its own message. "Extract it into
    # its module" is advice that cannot apply to one `impl Store` surface, so a rise here
    # is SQL debt rather than a modularity regression and the gate should say so.
    if deltas.db_delta is not None and deltas.db_delta > 0:
        return fail(
            f"kasirmu-core db/ grew by {deltas.db_delta} production line(s) above its {deltas.db_ceiling}-line "
            "budget. That layer is one `impl Store` surface and cannot be extracted into a "
            "module (ADR-67), so a rise here is SQL debt: raise db_ceiling in "
            f"{_rel(baseline_path, root)} in a commit that says why."
        )
    # The MODULARITY budget, and this is the one Phase 3 P3.4 actually describes: everything
    # outside db/ is logic that COULD live in a module, so a rise here is the failure the
    # ratchet was built to catch. Perturbing non_db_ceiling by 1 was measured to pass this
    # gate before this branch existed -- the split reported the breach and then graded only
    # the db half, which would have made the whole split decorative.
    if deltas.non_db_delta is not None and deltas.non_db_delta > 0:
        return fail(
            f"kasirmu-core (outside db/) grew by {deltas.non_db_delta} production line(s) above its "
            f"{deltas.non_db_ceiling}-line budget. This is the population Phase 3 P3.4 polices: logic "
            "that could live in a module landing back in core. Extract it into its module, or "
            f"raise non_db_ceiling in {_rel(baseline_path, root)} in a commit that says why."
        )
    # The per-file budget is graded on every run, not only under --per-file, because
    # the SC-3 harvest's miss was invisible to a walk-down caller: the two files that
    # broke §6.2 were never in the list anyone was looking at. A check that only runs
    # when asked is the TG-1 shape -- green because nothing called it.
    if per_file.over:
        return fail(
            f"{per_file.over} production .rs file(s) exceed the {per_file.limit}-line AGENTS.md §6.2 budget: "
            + ", ".join(f"{rel} ({count})" for rel, count, allowed in per_file.rows if count > allowed)
            + ". Split the file, or record a reviewed exception with its reason in "
            f"{_rel(per_file_baseline_path, root)}."
        )
    return 0

def main(argv=None, root=None) -> int:
    """r181: argv and root parameterized, the r166..r180 contract. root
    redirects the measured tree AND the baseline (both read and written),
    so --emit-baseline under a fixture writes the fixture's baseline."""
    configure_streams()
    args = _parse_args(argv)
    if args.self_test:
        return self_test()
    root, baseline_path, per_file_baseline_path = _resolve_paths(args, root)
    excluded = cfg_test_only_files(root)
    counts = _Counts(*measure(root, excluded))
    # The per-file baseline is loaded FIRST so --emit-per-file-baseline can
    # write it without needing the whole-crate baseline to exist.
    per_file = _per_file_budget(root, per_file_baseline_path, excluded)
    if isinstance(per_file, int):
        return per_file
    if args.emit_per_file_baseline:
        return _emit_per_file_baseline(per_file_baseline_path, per_file)
    if args.per_file:
        return _per_file_only_report(root, per_file_baseline_path, per_file)
    if args.emit_baseline:
        return _emit_baseline(baseline_path, counts)
    if args.files:
        for name, count in counts.per_file:
            print(f"{count:6d}  {name}")
        print(f"{counts.total:6d}  TOTAL ({counts.file_count} files)")
        return 0
    baseline = load_json(baseline_path, "baseline")
    if baseline is None:
        return fail(f"baseline missing at {baseline_path}; run --emit-baseline")
    if not isinstance(baseline, dict):
        return fail(
            f"baseline at {_rel(baseline_path, root)} must be a JSON object "
            f"(got {type(baseline).__name__}); refusing to grade against a "
            "malformed baseline."
        )
    for field in ("ceiling", "db_ceiling", "non_db_ceiling"):
        if field in baseline and not _is_line_budget(baseline[field]):
            return fail(
                f"baseline {field} must be a non-negative integer line budget "
                f"(got {baseline[field]!r}) in {_rel(baseline_path, root)}; "
                "refusing to coerce it."
            )
    deltas = _print_report(args.json, baseline, counts, per_file)
    return _grade(root, baseline_path, per_file_baseline_path, per_file, deltas)


def _self_test_per_file(check) -> None:
    import tempfile
    # ── the per-file budget (SC-3) ───────────────────────────────────────────
    # The classifier is shared, so the cases that matter here are the ones the
    # whole-crate arm never grades: which files the per-file walk even SEES, and
    # that an exception raises a ceiling instead of deleting the row.
    pf_root = Path(tempfile.mkdtemp())
    try:
        (pf_root / "crates" / "x" / "src").mkdir(parents=True)
        (pf_root / "crates" / "x" / "src" / "big.rs").write_text(
            "".join(f"pub fn f{i}() {{}}\n" for i in range(1001)), encoding="utf-8")
        (pf_root / "crates" / "x" / "src" / "big_tests.rs").write_text(
            "".join(f"pub fn f{i}() {{}}\n" for i in range(2000)), encoding="utf-8")
        (pf_root / "crates" / "x" / "benches").mkdir()
        (pf_root / "crates" / "x" / "benches" / "bench.rs").write_text(
            "".join(f"pub fn f{i}() {{}}\n" for i in range(2000)), encoding="utf-8")
        rows, over = per_file_measure(pf_root, 1000, {})
        seen = {rel for rel, _count, _allowed in rows}
        check("a production file is seen", "crates/x/src/big.rs" in seen, True)
        check("a *_tests.rs file is not seen", "crates/x/src/big_tests.rs" not in seen, True)
        check("a bench file is not seen", "crates/x/benches/bench.rs" not in seen, True)
        check("a 1001-line file is over", over, 1)
        rows_exc, over_exc = per_file_measure(
            pf_root, 1000, {"crates/x/src/big.rs": {"limit": 1200, "reason": "reviewed"}})
        check("an exception raises that file's ceiling", over_exc, 0)
        check("the exception keeps the row", any(rel == "crates/x/src/big.rs" for rel, _c, _a in rows_exc), True)
        check("the raised ceiling is the recorded one",
              [a for rel, _c, a in rows_exc if rel == "crates/x/src/big.rs"], [1200])
    finally:
        import shutil
        shutil.rmtree(pf_root, ignore_errors=True)


def _self_test_measure_and_shell(check) -> None:
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        base = root / SOURCE_DIR
        base.mkdir(parents=True)
        (base / "prod.rs").write_text("pub fn a() {}\npub fn b() {}\n", encoding="utf-8")
        (base / "prod_tests.rs").write_text("fn t() {\n    panic!();\n}\n", encoding="utf-8")
        total, files, _, db_total, non_db = measure(root)
        check("temp tree counts only production", total, 2)
        check("temp tree file count", files, 1)
        # ADR-67 SPLIT: a file under db/ lands in the db bucket, everything else does not,
        # and the two always partition the total. The partition is the property that keeps
        # the split honest -- if the buckets ever failed to sum to `total`, one of them
        # would be graded against a number it does not describe.
        dbdir = base / "db"
        dbdir.mkdir()
        (dbdir / "thing.rs").write_text(
            "pub fn c() {}\npub fn d() {}\npub fn e() {}\n", encoding="utf-8"
        )
        total2, _, _, db2, non2 = measure(root)
        check("a db/ file counts in the db bucket", db2, 3)
        check("and not in the non-db bucket", non2, 2)
        check("the two buckets partition the total", db2 + non2, total2)

    # THE EXIT CODE ITSELF, and the reporter behind it. Every case above grades a RULE;
    # none of them ran fail(), so blanking fail() to "return None" left this self-test
    # green (found by scripts/sabotage-selftests.py, 2026-10-23). It is not cosmetic:
    # main() ends "return fail(...)" for a violation and an uncaught "raise SystemExit(None)"
    # exits 0, so a finding would have printed FAIL and exited success. Capture the
    # function's answer and its stream.
    import io
    from contextlib import redirect_stderr

    sink = io.StringIO()
    with redirect_stderr(sink):
        answer = fail("planted violation")
    check("fail() reports to stderr", "planted violation" in sink.getvalue(), True)
    check("fail() answers exit 1", answer, 1)

    # r181: main()'s shell -- argv and root graded against a tempdir fixture
    # carrying the measured tree AND the baseline, the r166..r180 pattern.
    # --emit-baseline must write the FIXTURE's baseline; --root is left None
    # in every case on purpose (the explicit argv rule), so the root
    # PARAMETER is the redirect under test.
    def _shell(files, argv=None, check=None):
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            for rel, content in files.items():
                dst = base / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(content, encoding="utf-8")
            out, err = io.StringIO(), io.StringIO()
            with redirect_stderr(err), redirect_stdout(out):
                rc = main(argv=[] if argv is None else argv, root=base)
            # the caller's post-condition checks must run INSIDE this context:
            # after the with-block the tempdir is already deleted (the r180
            # lesson, learned twice now).
            extra = check(base) if check is not None else None
            return rc, out.getvalue() + err.getvalue(), extra
    from contextlib import redirect_stdout
    PROD = "crates/kasirmu-core/src/prod.rs"
    BUD = {"schema_version": 1, "ceiling": 3, "db_ceiling": 0,
           "non_db_ceiling": 3, "measured_files": 1}
    rc, text, _b = _shell({PROD: "pub fn a() {}\npub fn b() {}\npub fn c() {}\n",
                           "scripts/core-size-baseline.json": json.dumps(BUD)})
    check("a tree at its ceiling exits 0", rc, 0)
    check("the ceiling report mentions headroom", "headroom 0" in text, True)
    rc, text, _b = _shell({PROD: "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
                           "scripts/core-size-baseline.json": json.dumps(BUD)})
    check("one line over the ceiling exits 1", rc, 1)
    check("the over-ceiling report names the delta", "+1 lines" in text, True)
    # whole-crate ceiling raised to 4 so ONLY the db arm can fire -- with
    # BUD (ceiling 3) the generic over-ceiling branch returns first.
    BUD_DB = {**BUD, "ceiling": 4}
    rc, text, _b = _shell({"crates/kasirmu-core/src/db/store.rs": "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
                           "scripts/core-size-baseline.json": json.dumps(BUD_DB)})
    check("a db/ rise is SQL debt, exit 1", rc, 1)
    check("the db report says it cannot be extracted", "cannot be extracted" in text, True)
    rc, text, _b = _shell({PROD: "pub fn a() {}\n"})
    check("a missing baseline fails with advice", rc, 1)
    check("the missing-baseline report names the fix", "run --emit-baseline" in text, True)
    def _emit_wrote_fixture(base):
        dst = base / "scripts" / "core-size-baseline.json"
        if not dst.is_file():
            return None
        return json.loads(dst.read_text(encoding="utf-8"))["ceiling"]
    rc, text, ceiling = _shell({PROD: "pub fn a() {}\npub fn b() {}\n",
                                "scripts/core-size-baseline.json": "{}"},
                               argv=["--emit-baseline"],
                               check=_emit_wrote_fixture)
    check("--emit-baseline exits 0", rc, 0)
    check("--emit-baseline writes the FIXTURE's baseline", ceiling, 2)

    # Malformed budgets must refuse by name, never coerce. int() read a
    # string/float ceiling ("999999" / 999999.9) as a real raise and the
    # gate passed an over-ceiling tree; a string/float db_ceiling read as
    # "not yet split", silently disabling BOTH split budgets; true read
    # as 1; and null/list/NaN/non-object shapes died as tracebacks
    # instead of the named FAIL refusal. The per-file limit and exception
    # limits shared the shape. A crash is captured as its own verdict so
    # every case reports instead of aborting the self-test.
    def _malformed(files, argv=None):
        try:
            rc, text, _extra = _shell(files, argv=argv)
            return rc, text
        except Exception as exc:  # a traceback is a failed refusal
            return "crash", f"{type(exc).__name__}: {exc}"

    def _refused(name, files, argv=None):
        rc, text = _malformed(files, argv=argv)
        check(f"{name} is refused with exit 1", rc, 1)
        check(f"{name} refusal is named, not coerced or a traceback",
              "must be" in text and "Traceback" not in text, True)

    TREE4 = "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n"
    CORE = "scripts/core-size-baseline.json"
    for label, budget in (
        ("string ceiling", {**BUD, "ceiling": "999999", "non_db_ceiling": "999999"}),
        ("float ceiling", {**BUD, "ceiling": 999999.9, "non_db_ceiling": 999999.9}),
        ("boolean ceiling", {**BUD, "ceiling": True}),
        ("negative ceiling", {**BUD, "ceiling": -5}),
        ("null ceiling", {**BUD, "ceiling": None}),
        ("list ceiling", {**BUD, "ceiling": [3]}),
        ("string db_ceiling disabling the split",
         {**BUD, "ceiling": 4, "db_ceiling": "0", "non_db_ceiling": 0}),
        ("float db_ceiling disabling the split",
         {**BUD, "ceiling": 4, "db_ceiling": 0.0, "non_db_ceiling": 0}),
        ("null db_ceiling disabling the split",
         {**BUD, "ceiling": 4, "db_ceiling": None, "non_db_ceiling": 0}),
        ("string non_db_ceiling", {**BUD, "ceiling": 4, "non_db_ceiling": "999999"}),
        ("absurd integer ceiling", {**BUD, "ceiling": 10 ** 30}),
    ):
        _refused(label, {PROD: TREE4, CORE: json.dumps(budget)})
    _refused("NaN ceiling literal",
             {PROD: TREE4, CORE: '{"ceiling": NaN, "db_ceiling": 0, "non_db_ceiling": 3}'})
    _refused("core baseline document not an object", {PROD: TREE4, CORE: "[1]"})
    # 0 stays a legitimate budget: an empty tree at a 0 ceiling passes.
    rc, text, _b = _shell({PROD: "", CORE: json.dumps(
        {"ceiling": 0, "db_ceiling": 0, "non_db_ceiling": 0})})
    check("a zero ceiling over an empty tree exits 0", rc, 0)

    PF = "scripts/file-size-baseline.json"
    BIG = "".join(f"pub fn f{i}() {{}}\n" for i in range(1001))
    BIGF = "crates/x/src/big.rs"
    for label, pf in (
        ("string per-file limit", {"limit": "999999", "files": {}}),
        ("float per-file limit", {"limit": 999999.9, "files": {}}),
        ("boolean per-file limit", {"limit": True, "files": {}}),
        ("negative per-file limit", {"limit": -5, "files": {}}),
        ("null per-file limit", {"limit": None, "files": {}}),
        ("per-file files not an object", {"limit": 1000, "files": [BIGF]}),
        ("string exception limit",
         {"limit": 1000, "files": {BIGF: {"limit": "1200", "reason": "reviewed"}}}),
        ("boolean exception limit",
         {"limit": 1000, "files": {BIGF: {"limit": True, "reason": "reviewed"}}}),
        ("negative exception limit",
         {"limit": 1000, "files": {BIGF: {"limit": -5, "reason": "reviewed"}}}),
        ("exception entry not an object", {"limit": 1000, "files": {BIGF: "1200"}}),
    ):
        _refused(label, {BIGF: BIG, PF: json.dumps(pf)}, argv=["--per-file"])
    _refused("per-file baseline document not an object",
             {BIGF: BIG, PF: "[1]"}, argv=["--per-file"])



def _self_test_cfg_modules(check) -> None:
    import tempfile
    # cfg(test)-ONLY MODULES (owner ruling 2026-12-28). A module file reached
    # only through a #[cfg(test)] declaration is test scaffolding whatever its
    # basename -- `testing.rs`, `test_helpers.rs`, `*_proptests.rs` and
    # `sync_test_pins.rs` all counted as production before this rule, while
    # their *_tests.rs siblings did not. The declaration itself is not
    # production either, visibility included: `pub(crate) mod testing;` used
    # to count both of its lines because the stripper only recognised a bare
    # `mod`. The guards matter as much as the exclusion: a file ALSO declared
    # for production, a cfg(any(test, ...)) module (compilable without test),
    # an undeclared file, and a cfg(test) helper FUNCTION all still count --
    # the ruling covers files/modules, and none of those may become a hiding
    # place for production logic.
    def _stripped_count(source: str) -> int:
        return sum(
            1 for line in strip_test_modules(mask_comments_and_strings(source)).split("\n")
            if line.strip()
        )

    check("cfg(test) declaration with visibility is not production",
          _stripped_count("#[cfg(test)]\npub(crate) mod testing;\npub fn a() {}\n"), 1)
    check("cfg(test) inline module with visibility is stripped",
          _stripped_count("pub fn a() {}\n#[cfg(test)]\npub(crate) mod tests {\n    fn t() {}\n}\n"), 1)
    check("cfg(all(test, ...)) declaration is not production",
          _stripped_count('#[cfg(all(test, feature = "x"))]\nmod harness;\npub fn a() {}\n'), 1)
    check("cfg(any(test, ...)) declaration still counts",
          _stripped_count('#[cfg(any(test, feature = "x"))]\nmod harness;\npub fn a() {}\n'), 3)
    check("a cfg(test) helper function still counts",
          _stripped_count("#[cfg(test)]\nfn helper() {}\n"), 2)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        base = root / SOURCE_DIR
        (base / "nested").mkdir(parents=True)
        (base / "lib.rs").write_text(
            "pub fn prod() {}\n"
            "#[cfg(test)]\n"
            "pub(crate) mod testing;\n"
            "#[cfg(test)]\n"
            '#[path = "harness.rs"]\n'
            "mod harness;\n"
            '#[cfg(all(test, feature = "x"))]\n'
            "mod gated;\n"
            "#[cfg(test)]\n"
            "mod nested;\n"
            "pub mod shared;\n"
            "#[cfg(test)]\n"
            '#[path = "shared.rs"]\n'
            "mod shared_again;\n"
            "pub mod inner;\n"
            '#[cfg(any(test, feature = "x"))]\n'
            "mod maybe;\n",
            encoding="utf-8",
        )
        filler = "".join(f"pub fn f{i}() {{}}\n" for i in range(10))
        for name in ("testing.rs", "harness.rs", "gated.rs"):
            (base / name).write_text(filler, encoding="utf-8")
        (base / "nested" / "mod.rs").write_text("mod helper;\n" + filler, encoding="utf-8")
        (base / "nested" / "helper.rs").write_text(filler, encoding="utf-8")
        (base / "shared.rs").write_text("pub fn s() {}\npub fn t() {}\n", encoding="utf-8")
        (base / "inner.rs").write_text("#![cfg(test)]\n" + filler, encoding="utf-8")
        (base / "maybe.rs").write_text(
            "".join(f"pub fn m{i}() {{}}\n" for i in range(4)), encoding="utf-8")
        (base / "orphan.rs").write_text("pub fn o() {}\n", encoding="utf-8")
        total, files, per_file, _db, _non_db = measure(root)
        # lib.rs 5 (prod fn, shared/inner declarations, the any(test, ...)
        # attribute + declaration) + shared.rs 2 + maybe.rs 4 + orphan.rs 1.
        check("cfg(test)-only module files are not production", total, 12)
        check("cfg(test)-only module files leave the file count", files, 4)
        counted = {rel for rel, _count in per_file}
        check("a file also declared for production still counts",
              any(rel.endswith("/shared.rs") for rel in counted), True)
        check("a cfg(any(test, ...)) module file still counts",
              any(rel.endswith("/maybe.rs") for rel in counted), True)
        check("an undeclared file still counts",
              any(rel.endswith("/orphan.rs") for rel in counted), True)
        rows, _over = per_file_measure(root, 1000, {})
        seen = {rel for rel, _count, _allowed in rows}
        check("per-file budget skips cfg(test)-only files",
              any(rel.endswith(("/testing.rs", "/harness.rs", "/gated.rs",
                                 "/nested/mod.rs", "/nested/helper.rs", "/inner.rs"))
                  for rel in seen), False)
        check("per-file budget still sees the shared file",
              any(rel.endswith("/shared.rs") for rel in seen), True)


def _self_test_masker_and_strip(check) -> None:
    # The masker blanks a string body, so a brace inside a string vanishes.
    check("comment is not code", mask_comments_and_strings("// }").strip(), "")
    check("block comment is not code", mask_comments_and_strings("/* } */").strip(), "")
    check("string brace is not code", mask_comments_and_strings('let s = "}";').count("}"), 0)
    check("raw string brace is not code", mask_comments_and_strings('let s = r#"}"#;').count("}"), 0)
    check("lifetime is not a char literal", mask_comments_and_strings("fn f<'a>(x: &'a str) -> &'a str { x }").count("{"), 1)
    # Offsets are preserved exactly, raw strings and escaped newlines
    # included: the cfg(test) scan recovers #[path = "..."] values from the
    # raw source at masked offsets, so a masker that shrinks a raw string
    # would read the wrong slice. The old char loop did shrink them.
    for source in ('let s = r#"}"#;\nlet t = 1;\n', 'let s = "a\\\n b";\nlet t = 1;\n'):
        check("masking preserves offsets", len(mask_comments_and_strings(source)), len(source))

    sample = (
        "pub fn prod() -> u8 {\n"
        "    1\n"
        "}\n\n"
        "#[cfg(test)]\n"
        "mod tests {\n"
        "    #[test]\n"
        "    fn t() {\n"
        "        assert_eq!(prod(), 1);\n"
        "    }\n"
        "}\n"
    )
    masked = mask_comments_and_strings(sample)
    stripped = strip_test_modules(masked)
    check("inline test module is stripped", sum(1 for line in stripped.split("\n") if line.strip()), 3)
    check("production lines survive", "pub fn prod" in stripped, True)

    tricky = '#[cfg(test)]\nmod tests {\n    fn t() {\n        let s = "}";\n    }\n}\n'
    tricky_masked = strip_test_modules(mask_comments_and_strings(tricky))
    check("string brace does not close a test module early", sum(1 for line in tricky_masked.split("\n") if line.strip()), 0)

    ext = "\n".join(["pub fn a() {}", "#[cfg(test)]", '#[path = "x_tests.rs"]', "mod tests;", ""])
    ext_stripped = strip_test_modules(mask_comments_and_strings(ext))
    check("external test declaration is not production", sum(1 for line in ext_stripped.split("\n") if line.strip()), 1)
    ext_plus = ext + "pub fn b() {}\n"
    ext_plus_stripped = strip_test_modules(mask_comments_and_strings(ext_plus))
    check("code after an external declaration still counts", sum(1 for line in ext_plus_stripped.split("\n") if line.strip()), 2)
    src = Path("/repo/crates/kasirmu-core/src")
    check("test file by basename", is_test_file(src / "foo_tests.rs", src), True)
    check("tests.rs is a test file", is_test_file(src / "tests.rs", src), True)
    check("file under tests/ is a test file", is_test_file(src / "sync" / "tests" / "case.rs", src), True)
    check("ordinary source file", is_test_file(src / "sale.rs", src), False)


def self_test() -> int:
    cases = 0
    failures = 0

    def check(name: str, got, want) -> None:
        nonlocal cases, failures
        cases += 1
        if got != want:
            failures += 1
            print(f"  x {name}: got {got!r}, want {want!r}", file=sys.stderr)

    _self_test_masker_and_strip(check)
    _self_test_cfg_modules(check)
    _self_test_measure_and_shell(check)
    _self_test_per_file(check)
    if failures:
        print(f"verify-core-size --self-test: {failures}/{cases} FAILED", file=sys.stderr)
        return 1
    print(f"verify-core-size --self-test: {cases}/{cases} passed")
    # r276: the ladder must be CALLED, not merely defined. r263 measured the
    # failure this guards against -- a ladder that existed, satisfied a reader
    # grepping for it, and never ran. The rule cases above are unchanged; this
    # line is where they become rungs.
    return shell_ladder()


#: Re-entry guard: a rung that drives a nested --self-test must not start a
#: second ladder recursively.
_LADDER_RUNNING = False


def shell_ladder() -> int:
    """The rung ladder: every rung drives main() over a synthetic root.

    WHY A LADDER AND NOT MORE RULE CASES. The cases in self_test() grade
    helpers -- mask_comments_and_strings, strip_test_modules, is_test_file,
    measure, fail. Not one of them grades the thing this gate is FOR: that
    main(), handed a root, grades THAT root and answers with a verdict about
    it. A checker whose main() ignores its root passes every rule case above
    and then grades the developer's own checkout in production -- the exact
    defect rounds r265..r275 found in five sibling checkers.

    RUNG 1 IS THE KILLING RUNG, and it must kill on a VERDICT rather than on a
    refusal (the r274 lesson). The fixture sits one line OVER its ceiling, so a
    correct main() exits 1 naming the fixture's own delta. A root-blind main()
    reads this checkout instead, which sits exactly at its own ceiling, and
    exits 0 -- so the rung fails because the ANSWER is wrong, not because the
    mutant could not start. Rung 1 asserts the absence of refusal text as well
    as the presence of the verdict, so a future edit cannot quietly convert the
    kill back into a scope refusal.

    Rung 2 is the positive floor: a fixture AT its ceiling must exit 0, so an
    arm that always answers 1 dies here instead of passing rung 1 by accident.
    """
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _ladder_body()
    finally:
        _LADDER_RUNNING = False


def _ladder_body() -> int:
    import io
    import tempfile
    from contextlib import redirect_stderr, redirect_stdout

    cases = 0
    failures = 0

    def rung(name: str, got, want) -> None:
        nonlocal cases, failures
        cases += 1
        if got != want:
            failures += 1
            print(f"  x {name}: got {got!r}, want {want!r}", file=sys.stderr)

    PROD = "crates/kasirmu-core/src/prod.rs"
    DBF = "crates/kasirmu-core/src/db/store.rs"

    def budget(ceiling, db_ceiling=0, non_db_ceiling=None):
        return json.dumps({
            "schema_version": 1,
            "ceiling": ceiling,
            "db_ceiling": db_ceiling,
            "non_db_ceiling": ceiling if non_db_ceiling is None else non_db_ceiling,
            "measured_files": 1,
        })

    def run(files, argv=None):
        """Drive main() over a tempdir fixture; return (rc, combined output).

        THE BASELINE IS PASSED AS AN ABSOLUTE --baseline-file, and that is the
        whole mechanism of rung 1. Measured 2026-11-11: with the baseline left
        at its default (root / scripts / BASELINE_NAME), a root-blind main()
        resolves root to the MUTANT's own parent directory -- a temp dir with no
        scripts/ in it -- and main() then CRASHES on write_text instead of
        returning a verdict. A rung that kills on a crash has not shown that it
        detects the defect (the r274 rule). An absolute baseline path is read
        the same way by a correct main and by a root-blind one, so the mutant
        still reaches the grading code and answers about the WRONG TREE.

        The root PARAMETER is the redirect under test, so --root is never passed
        in argv. Everything the caller asserts on is returned as text, because
        the tempdir is gone once this returns (the r180 lesson).
        """
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            for rel, content in files.items():
                dst = base / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(content, encoding="utf-8")
            baseline = base / "scripts" / BASELINE_NAME
            if not baseline.is_file():
                baseline.parent.mkdir(parents=True, exist_ok=True)
                baseline.write_text(budget(0), encoding="utf-8")
            call = ["--baseline-file", str(baseline)] + ([] if argv is None else argv)
            out, err = io.StringIO(), io.StringIO()
            with redirect_stderr(err), redirect_stdout(out):
                rc = main(argv=call, root=base)
            return rc, out.getvalue() + err.getvalue()

    # RUNG 1 -- the KILLING rung, and it must kill on a VERDICT (the r274 rule).
    # The fixture sits one line OVER its ceiling, so a correct main() exits 1
    # naming the fixture's own delta. A root-blind main() grades THIS checkout
    # instead, which sits exactly at its own ceiling, and exits 0 -- so the rung
    # fails because the ANSWER is wrong, not because the mutant could not start.
    # The refusal assertions below keep a future edit from quietly converting
    # the kill back into a crash or a scope refusal.
    rc, text = run({PROD: "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
                    "scripts/core-size-baseline.json": budget(3)})
    rung("rung 1: an over-ceiling fixture exits 1", rc, 1)
    rung("rung 1: the verdict names the fixture's delta", "+1 lines" in text, True)
    rung("rung 1: the kill is a verdict, not a refusal",
         any(m in text for m in ("baseline missing", "cannot read", "No such file",
                                 "Traceback")), False)

    # RUNG 2 -- the positive floor. At the ceiling, exit 0. An arm that always
    # answers 1 dies here instead of passing rung 1 by accident.
    rc, text = run({PROD: "pub fn a() {}\npub fn b() {}\npub fn c() {}\n",
                    "scripts/core-size-baseline.json": budget(3)})
    rung("rung 2: a fixture at its ceiling exits 0", rc, 0)
    rung("rung 2: the report says headroom 0", "headroom 0" in text, True)

    # RUNG 3 -- the fixture's own ceiling is honoured. Same tree, two different
    # ceilings: 2 passes, 1 fails. A main() reading a constant baseline would
    # answer the same way both times.
    tree = {PROD: "pub fn a() {}\npub fn b() {}\n"}
    rc_pass, _ = run({**tree, "scripts/core-size-baseline.json": budget(2)})
    rc_fail, _ = run({**tree, "scripts/core-size-baseline.json": budget(1)})
    rung("rung 3: the fixture's own ceiling is honoured (at)", rc_pass, 0)
    rung("rung 3: the fixture's own ceiling is honoured (over)", rc_fail, 1)

    # RUNG 4 -- the db/ budget fires its OWN message. The whole-crate ceiling is
    # raised so only the db arm can fire; ADR-67 says a db rise is SQL debt and
    # must not be reported as a modularity regression.
    rc, text = run({DBF: "pub fn a() {}\npub fn b() {}\npub fn c() {}\npub fn d() {}\n",
                    "scripts/core-size-baseline.json": budget(4, db_ceiling=3, non_db_ceiling=0)})
    rung("rung 4: a db/ rise exits 1", rc, 1)
    rung("rung 4: the db report says it cannot be extracted",
         "cannot be extracted" in text, True)

    # RUNG 5 -- the MODULARITY budget, the population Phase 3 P3.4 polices.
    # Perturbing non_db_ceiling by 1 was measured to pass this gate before the
    # branch existed, which would have made the whole split decorative.
    rc, text = run({PROD: "pub fn a() {}\npub fn b() {}\npub fn c() {}\n",
                    "scripts/core-size-baseline.json": budget(3, db_ceiling=0, non_db_ceiling=2)})
    rung("rung 5: a non-db rise exits 1", rc, 1)
    rung("rung 5: the report names the modularity population",
         "could live in a module" in text, True)

    # RUNG 6 -- a missing baseline fails with the fix, not a traceback.
    with tempfile.TemporaryDirectory() as td:
        base = Path(td)
        dst = base / PROD
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_text("pub fn a() {}\n", encoding="utf-8")
        missing = base / "scripts" / BASELINE_NAME
        out, err = io.StringIO(), io.StringIO()
        with redirect_stderr(err), redirect_stdout(out):
            rc = main(argv=["--baseline-file", str(missing)], root=base)
        text = out.getvalue() + err.getvalue()
    rung("rung 6: a missing baseline exits 1", rc, 1)
    rung("rung 6: the report names the fix", "run --emit-baseline" in text, True)

    # RUNG 7 -- --emit-baseline writes the FIXTURE's baseline, not this
    # checkout's. The post-condition runs inside the fixture's lifetime.
    with tempfile.TemporaryDirectory() as td:
        base = Path(td)
        dst = base / PROD
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_text("pub fn a() {}\npub fn b() {}\n", encoding="utf-8")
        scripts = base / "scripts"
        scripts.mkdir(parents=True, exist_ok=True)
        written_path = scripts / BASELINE_NAME
        written_path.write_text("{}", encoding="utf-8")
        out, err = io.StringIO(), io.StringIO()
        with redirect_stderr(err), redirect_stdout(out):
            rc = main(argv=["--emit-baseline", "--baseline-file", str(written_path)], root=base)
        written = json.loads(written_path.read_text(encoding="utf-8"))
    rung("rung 7: --emit-baseline exits 0", rc, 0)
    rung("rung 7: --emit-baseline writes the FIXTURE's ceiling", written.get("ceiling"), 2)

    # RUNGS 8-11 -- the PER-FILE budget (SC-3). The whole-crate rungs grade a
    # number a per-file defect cannot move, so without these rungs the §6.2 arm
    # could be deleted and the ladder would stay green. Rung 8 is the killing
    # rung: a fixture with ONE over-limit file must exit 1 naming that file, on
    # a VERDICT rather than a crash or a scope refusal.

    def pf_run(files, per_file_baseline, argv=()):
        """Drive main() over a tempdir with an explicit per-file baseline."""
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            for rel, content in files.items():
                dst = base / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                dst.write_text(content, encoding="utf-8")
            pf_path = base / "scripts" / PER_FILE_BASELINE_NAME
            pf_path.parent.mkdir(parents=True, exist_ok=True)
            pf_path.write_text(json.dumps(per_file_baseline), encoding="utf-8")
            call = ["--per-file", "--per-file-baseline-file", str(pf_path), *argv]
            out, err = io.StringIO(), io.StringIO()
            with redirect_stderr(err), redirect_stdout(out):
                rc = main(argv=call, root=base)
            return rc, out.getvalue() + err.getvalue(), pf_path

    LIMIT = {"schema_version": 1, "limit": 1000, "files": {}}
    big = "".join(f"pub fn f{i}() {{}}\n" for i in range(1001))
    small = "".join(f"pub fn f{i}() {{}}\n" for i in range(10))
    rc, text, _ = pf_run({"crates/x/src/big.rs": big}, LIMIT)
    rung("rung 8: a 1001-line file exits 1", rc, 1)
    rung("rung 8: the verdict names the file", "crates/x/src/big.rs" in text, True)
    rung("rung 8: the verdict names the delta/over state", "1001" in text, True)
    rung("rung 8: the kill is a verdict, not a refusal",
         any(m in text for m in ("baseline missing", "cannot read", "No such file", "Traceback")), False)
    rc, text, _ = pf_run({"crates/x/src/small.rs": small}, LIMIT)
    rung("rung 9: a compliant tree exits 0", rc, 0)
    rung("rung 9: the report says 0 over", "0 file(s) over limit" in text, True)
    rc, text, _ = pf_run({"crates/x/src/big.rs": big},
                         {"schema_version": 1, "limit": 1000,
                          "files": {"crates/x/src/big.rs": {"limit": 1200, "reason": "reviewed"}}})
    rung("rung 10: a reviewed exception is honoured", rc, 0)
    rc, text, _ = pf_run({"crates/x/src/big.rs": big}, {})
    rung("rung 11: a missing per-file baseline is not a silent pass", rc, 1)
    # --emit-per-file-baseline writes the FIXTURE's file, with no exceptions.
    with tempfile.TemporaryDirectory() as td:
        base = Path(td)
        dst = base / "crates/x/src/small.rs"
        dst.parent.mkdir(parents=True, exist_ok=True)
        dst.write_text(small, encoding="utf-8")
        scripts = base / "scripts"
        scripts.mkdir(parents=True, exist_ok=True)
        written = scripts / PER_FILE_BASELINE_NAME
        written.write_text("{}", encoding="utf-8")
        out, err = io.StringIO(), io.StringIO()
        with redirect_stderr(err), redirect_stdout(out):
            rc = main(argv=["--per-file", "--emit-per-file-baseline",
                            "--per-file-baseline-file", str(written)], root=base)
        emitted = json.loads(written.read_text(encoding="utf-8"))
    rung("rung 12: --emit-per-file-baseline exits 0", rc, 0)
    rung("rung 12: it writes the constant limit", emitted.get("limit"), PER_FILE_LIMIT)
    rung("rung 12: it writes no exceptions", emitted.get("files"), {})

    if failures:
        print(f"verify-core-size ladder: {failures}/{cases} rung(s) FAILED", file=sys.stderr)
        return 1
    print(f"verify-core-size ladder: {cases}/{cases} rungs passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
