#!/usr/bin/env python3
"""verify-time-verdicts.py -- census of hand-rolled time verdicts.

WHY
===
Expiry/window/freshness verdicts diverged per door in the one place
a reader cannot see from the call site: the boundary instant. A
picker ticket was valid AT its expiry second (`expiry_ts < now_ts`
refuses), a memo/session/licence already expired AT theirs
(`now >= expires_at`), the promotions SQL window was
start-inclusive/end-exclusive, and the LAN enrolment window treated
a future stamp as expired. Each choice is defensible; spelling it
as a bare `<`/`<=`/`>=` inside a compound condition is not, because
copying a verdict between doors silently moves the boundary one
tick and no review can tell a deliberate inclusive expiry from an
accidental one. foundation::time_verdict is the seam (the boundary
is a named argument), and this gate is the census that keeps it
singular, mirroring verify-holder-liveness.py and
verify-boolean-reads.py.

WHAT IT GRADES
==============
Production Rust only (crates/, apps/, modules/, platform/,
foundation/); test files and #[cfg(test)] code are exempt. Every fn
is classified by the time-verdict evidence in its own body (nested
fns graded as themselves, never double-counted into the enclosing
fn):

  seam: the fn calls the seam vocabulary (`deadline_verdict`,
    `window_verdict`, `freshness_verdict`, `age_secs`, or a
    `time_verdict::` path). Counted, not baselined. A seam call does
    NOT excuse a second hand-rolled verdict in the same fn: each
    hand-rolled comparison is its own finding, so migrating one of
    two verdicts shrinks the entry instead of hiding the other.
  hand-rolled: the fn carries an ordering comparison (`<`, `<=`,
    `>`, `>=`) with a verdict-vocabulary operand -- an identifier
    naming an expiry/deadline/window edge (`*expir*`, `*deadline*`,
    `valid_until`, `starts_at`, `ends_at`, `due_at`, `grace_until`,
    `locked_until`, `*_cutoff`, a `*TTL*` allowance, ...) -- or the
    SQL spelling of one (a verdict column compared to a bind
    parameter or a SQL clock inside a string literal: the
    SQLite/PG-twin shape), or the fn is itself verdict-named.
    The settings origin stamp is in the vocabulary too:
    `origin_created_at` compared in Rust or SQL (directly, or as
    the row-value LWW pair) is a time verdict on stored text, and
    only the canonical-shape-guarded funnel comparison is
    recognised as judged — the literal must carry the
    `origin_created_at NOT GLOB` stored-poison guard AND the fn
    must call `is_canonical_origin_stamp` on the incoming stamp,
    so removing either half of the hardening re-flags the funnel.
    (`is_expired`, `is_stale`, ...) and compares at all. Baselined
    per fn with the exact comparison count and the sorted
    vocabulary+operator detail pinned, so a new comparison, a
    swapped operator, or a renamed edge changes the key and fails
    instead of hiding inside the entry.
  seam-weak: foundation/src/time_verdict.rs is missing, or its
    verdict definitions lost a boundary arm (`Boundary::Exclusive`
    / `Boundary::Inclusive` / the freshness future arm). The seam
    file is exempt from the hand-rolled scan -- it IS the
    comparison -- but a weakened seam can never be baselined.

Known limits, stated plainly: a verdict spelled through a renamed
local (`let ts = row.expires_at; now >= ts` in a fn not named for
the verdict) is not seen, and neither is a comparison routed
through `.cmp()` / `matches!(now.partial_cmp(..))`. The vocabulary
is the contract; widening it is a reviewed edit to this file plus
the baseline entries the wider net catches, in the same change.

BASELINE
========
scripts/time-verdicts-baseline.json records today's hand-rolled
fns, each with a checkable reason. It is SHRINK-ONLY: when a door
migrates to foundation::time_verdict, its entry must be deleted or
its count lowered in the same change -- a stale entry FAILS, so the
list cannot silently keep covering a verdict that grows back.
Adding an entry, or raising a count, is a reviewed decision
recorded in its reason, not a way to silence the gate. Entries are
keyed by path + fn + params + detail (never line numbers, which
drift). `--list` prints the current census as JSON to seed or
audit the baseline.

Exit 0 clean, 1 finding(s), 2 usage / unreadable baseline / empty
corpus.

Usage:
  verify-time-verdicts.py [--root DIR] [--baseline PATH] [--list]
  verify-time-verdicts.py --self-test
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

BASES = ("crates", "apps", "modules", "platform", "foundation")
BASELINE_REL = "scripts/time-verdicts-baseline.json"
SEAM_REL = "foundation/src/time_verdict.rs"

# Verdict vocabulary: identifier shapes that name a time boundary.
# Case-sensitive on purpose for the TTL allowance (a const), the
# rest are lowercase field/local spellings.
VOCAB_RE = re.compile(
    r"^(?:\w*expir\w*|\w*deadline\w*|valid_until|valid_from|not_before"
    r"|starts_at|ends_at|start_at|end_at|due_at|grace_until"
    r"|locked_until|cooldown_until|retry_at|next_attempt_at"
    r"|scheduled_at|effective_at|stale_at|fresh_until|trial_ends\w*"
    r"|origin_created_at|\w+_cutoff|cutoff_at|\w*TTL\w*)$")
# A fn named as the verdict itself: any ordering comparison inside
# is the hand-rolled verdict, whatever the operands are called
# (the session is_expired compares `now >= ts`).
VERDICT_FN_RE = re.compile(
    r"^(?:is_expired|has_expired|is_stale|is_fresh|is_within_\w*"
    r"|within_\w*_window|is_live_at|expired_at)$")
SEAM_CALL_RE = re.compile(
    r"\b(?:deadline_verdict|window_verdict|freshness_verdict|age_secs)"
    r"\s*\(|\btime_verdict::")
# One ordering comparison between operand chains. An operand is an
# identifier chain with an optional call, or a numeric literal.
OPERAND = (r"(?:[A-Za-z_][\w]*(?:\s*(?:\.|::)\s*[A-Za-z_][\w]*)*"
           r"(?:\s*\([^()]*\))?|-?\d[\w.]*)")
CMP_RE = re.compile(
    rf"(?P<l>{OPERAND})\s*(?P<op><=|>=|<|>)\s*(?P<r>{OPERAND})")
IDENT_RE = re.compile(r"[A-Za-z_][\w]*")
# SQL spelling: a verdict column compared to a bind parameter or a
# SQL clock, inside one string literal.
SQL_CMP_RE = re.compile(
    r"\b(?P<col>[a-z_]*expir[a-z_]*|[a-z_]*deadline[a-z_]*|valid_until"
    r"|valid_from|not_before|starts_at|ends_at|start_at|end_at|due_at"
    r"|grace_until|locked_until|scheduled_at|effective_at"
    r"|origin_created_at)\b"
    r"\s*(?P<op><=|>=|<|>)\s*"
    r"(?:\?\d*|\$\d+|strftime\s*\(|datetime\s*\(|CURRENT_TIMESTAMP"
    r"|now\s*\(|(?:[a-z_]+\.)?origin_created_at\b)",
    re.I)
# Row-value origin-stamp LWW: `(excluded.origin_created_at, ...) >
# (settings.origin_created_at, ...)` -- the pair comparison the
# direct shape above cannot see. Recognised as judged only with
# both halves of the funnel hardening present (see hand_rolled).
SQL_ORIGIN_ROWVALUE_RE = re.compile(
    r"\(\s*(?:[a-z_]+\.)?origin_created_at\b[^)]*\)"
    r"\s*(?P<op><=|>=|<|>)\s*"
    r"\(\s*(?:[a-z_]+\.)?origin_created_at\b",
    re.I)
FN_RE = re.compile(r"\bfn\s+([a-z_][a-z0-9_]*)\s*(?:<[^>{]*>)?\s*\(")
CFG_TEST_MOD_RE = re.compile(
    r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?mod\s+[a-z_]+\s*\{")
RAW_STRING_RE = re.compile(r"b?r(#+)\"|b?r\"")
CHAR_RE = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\])'")
STRING_RE = re.compile(r'"(?:\\.|[^"\\])*"', re.S)
RAW_LITERAL_RE = re.compile(r'b?r(#+)"(.*?)"\1|b?r"(.*?)"', re.S)
# Prefilter: a file can only carry evidence if a verdict token sits
# near an ordering operator, a verdict-named fn is defined, or the
# seam is called. Keeps the census inside the pre-commit drift
# budget (most files mention expiry only as a field name).
PREFILTER_RE = re.compile(
    r"(?:expir|deadline|valid_until|valid_from|not_before|starts_at"
    r"|ends_at|due_at|grace_until|locked_until|_cutoff|TTL"
    r"|origin_created_at)"
    r"[^;{}]{0,80}?(?:<=|>=|<|>)"
    r"|(?:<=|>=|<|>)[^;{}]{0,80}?"
    r"(?:expir|deadline|valid_until|valid_from|not_before|starts_at"
    r"|ends_at|due_at|grace_until|locked_until|_cutoff|TTL"
    r"|origin_created_at)"
    r"|fn\s+(?:is_expired|has_expired|is_stale|is_fresh"
    r"|is_within_\w*|within_\w*_window|is_live_at|expired_at)\b"
    r"|time_verdict|deadline_verdict|window_verdict"
    r"|freshness_verdict")


def _repo_root() -> Path:
    here = Path(__file__).resolve().parent
    try:
        proc = subprocess.run(
            ["git", "rev-parse", "--show-toplevel"], cwd=here,
            capture_output=True, text=True, timeout=30)
    except (OSError, subprocess.SubprocessError):
        return here.parents[1]
    if proc.returncode != 0 or not (proc.stdout or "").strip():
        return here.parents[1]
    return Path(proc.stdout.strip()).resolve()


def _blank(out: list[str], a: int, b: int) -> None:
    for k in range(a, min(b, len(out))):
        if out[k] != "\n":
            out[k] = " "


def _at_word_boundary(src: str, i: int) -> bool:
    return i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")


def _line_comment_end(src: str, i: int) -> int:
    j = src.find("\n", i)
    return len(src) if j < 0 else j


def _block_comment_end(src: str, i: int) -> int:
    depth, j = 1, i + 2
    while j < len(src) and depth:
        if src[j:j + 2] == "/*":
            depth += 1
            j += 2
        elif src[j:j + 2] == "*/":
            depth -= 1
            j += 2
        else:
            j += 1
    return j


def _raw_string_end(src: str, i: int) -> int | None:
    m = RAW_STRING_RE.match(src, i)
    if not m or not _at_word_boundary(src, i):
        return None
    close = '"' + (m.group(1) or "")
    j = src.find(close, m.end())
    return len(src) if j < 0 else j + len(close)


def _quoted_end(src: str, j: int) -> int:
    while j < len(src):
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1
        j += 1
    return j


def _string_end(src: str, i: int) -> int | None:
    if src[i] == '"':
        return _quoted_end(src, i + 1)
    if (src[i] == "b" and i + 1 < len(src) and src[i + 1] == '"'
            and _at_word_boundary(src, i)):
        return _quoted_end(src, i + 2)
    return None


def _char_end(src: str, i: int) -> int | None:
    if src[i] != "'":
        return None
    m = CHAR_RE.match(src, i)
    return m.end() if m else None


def _literal_end(src: str, i: int) -> int | None:
    for probe in (_raw_string_end, _string_end, _char_end):
        j = probe(src, i)
        if j is not None:
            return j
    return None


def strip_views(src: str) -> tuple[str, str]:
    """Two offset-preserving views of one source file.

    `clean` blanks comments and string/char/raw-string literals, for
    fn extraction and comparison scanning (an `expires_at > ?` in a
    comment is not a verdict). `sql` blanks only comments, keeping
    literals, for the SQL-verdict scan (the comparison lives inside
    a string, and a commented-out copy must not count)."""
    clean, sql = list(src), list(src)
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two == "//":
            j = _line_comment_end(src, i)
            _blank(clean, i, j)
            _blank(sql, i, j)
            i = j
            continue
        if two == "/*":
            j = _block_comment_end(src, i)
            _blank(clean, i, j)
            _blank(sql, i, j)
            i = j
            continue
        j = _literal_end(src, i)
        if j is not None:
            _blank(clean, i, j)
            i = j
            continue
        i += 1
    return "".join(clean), "".join(sql)


def matching_brace(src: str, open_idx: int) -> int:
    depth = 0
    for i in range(open_idx, len(src)):
        if src[i] == "{":
            depth += 1
        elif src[i] == "}":
            depth -= 1
            if depth == 0:
                return i
    return len(src)


def param_names(sig: str) -> str:
    """Parameter names from a signature, comma-joined: the baseline
    key component that tells two same-named fns in one file apart."""
    inner = sig[sig.index("(") + 1:sig.rindex(")")]
    names, depth, parts, start = [], 0, [], 0
    for i, ch in enumerate(inner):
        if ch in "(<[":
            depth += 1
        elif ch in ")>]":
            depth -= 1
        elif ch == "," and depth == 0:
            parts.append(inner[start:i])
            start = i + 1
    parts.append(inner[start:])
    for part in parts:
        part = part.strip()
        if not part:
            continue
        m = re.match(r"(?:mut\s+)?([a-z_][a-z0-9_]*)\s*:", part)
        if m:
            names.append(m.group(1))
        elif part in ("self", "&self", "&mut self", "mut self"):
            names.append("self")
    return ",".join(names)


def _test_spans(clean: str) -> list[tuple[int, int]]:
    return [(m.start(), matching_brace(clean, m.end() - 1))
            for m in CFG_TEST_MOD_RE.finditer(clean)]


def _matching_paren(clean: str, i: int) -> int | None:
    depth = 0
    while i < len(clean):
        if clean[i] == "(":
            depth += 1
        elif clean[i] == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def _body_brace(clean: str, i: int) -> int | None:
    j = i + 1
    while j < len(clean) and j < i + 800:
        if clean[j] == "{":
            return j
        if clean[j] == ";":
            return None
        j += 1
    return None


def _is_cfg_test_fn(clean: str, start: int) -> bool:
    before = clean[max(0, start - 200):start]
    return bool(re.search(
        r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*"
        r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?$",
        before))


def _fn_record(clean: str, m: re.Match,
               test_spans: list[tuple[int, int]]) -> dict | None:
    i = _matching_paren(clean, m.end() - 1)
    if i is None:
        return None
    brace = _body_brace(clean, i)
    if brace is None:
        return None
    return {
        "name": m.group(1), "sig": clean[m.start():i + 1],
        "brace": brace, "end": matching_brace(clean, brace),
        "start": m.start(),
        "line": clean.count("\n", 0, m.start()) + 1,
        "in_test": _is_cfg_test_fn(clean, m.start()) or any(
            a <= m.start() <= b for a, b in test_spans),
    }


def _blank_span(body: list[str], a: int, b: int) -> None:
    for k in range(max(a, 0), min(b, len(body))):
        if body[k] != "\n":
            body[k] = " "


def _blank_nested(body: list[str], fn: dict, raw: list[dict]) -> None:
    for other in raw:
        if other is fn:
            continue
        if fn["brace"] < other["start"] and other["end"] <= fn["end"]:
            _blank_span(body, other["start"] - fn["brace"] - 1,
                        other["end"] - fn["brace"])


def _attach_bodies(raw: list[dict], clean: str, sql: str) -> None:
    for fn in raw:
        for view, key in ((clean, "body"), (sql, "sql_body")):
            body = list(view[fn["brace"] + 1:fn["end"]])
            _blank_nested(body, fn, raw)
            fn[key] = "".join(body)


def extract_fns(src: str) -> list[dict]:
    clean, sql = strip_views(src)
    test_spans = _test_spans(clean)
    raw = []
    for m in FN_RE.finditer(clean):
        record = _fn_record(clean, m, test_spans)
        if record is not None:
            raw.append(record)
    _attach_bodies(raw, clean, sql)
    return raw


def sql_literals(body: str) -> list[str]:
    lits = [m.group(0) for m in STRING_RE.finditer(body)]
    for m in RAW_LITERAL_RE.finditer(body):
        lits.append(m.group(2) if m.group(2) is not None else m.group(3))
    return lits


def hand_rolled(fn: dict) -> list[str]:
    """The fn's hand-rolled verdict comparisons as detail tokens
    (`vocab+op`, `sql:col+op`, `fn-name+op`), one per comparison."""
    tokens = []
    verdict_named = bool(VERDICT_FN_RE.match(fn["name"]))
    for c in CMP_RE.finditer(fn["body"]):
        vocab = None
        for side in ("l", "r"):
            for ident in IDENT_RE.findall(c.group(side)):
                if VOCAB_RE.match(ident):
                    vocab = ident
                    break
            if vocab:
                break
        if vocab:
            # A TTL/allowance compared to a numeric literal is
            # config validation (`ttl_seconds > 0`), not a verdict
            # on an instant; the verdict shape compares it to an
            # age/elapsed value.
            other = c.group("r") if vocab in c.group("l") else c.group("l")
            if "TTL" in vocab and re.fullmatch(r"-?\d[\w.]*", other.strip()):
                continue
            tokens.append(f"{vocab}{c.group('op')}")
        elif verdict_named:
            tokens.append(f"fn-name{c.group('op')}")
    for lit in sql_literals(fn["sql_body"]):
        for c in SQL_CMP_RE.finditer(lit):
            tokens.append(f"sql:{c.group('col').lower()}{c.group('op')}")
        # The origin-stamp row-value comparison is judged only when
        # the funnel hardening is whole: incoming stamp validated
        # in Rust (`is_canonical_origin_stamp` in the fn body) and
        # stored poison treated as unstamped in the same literal
        # (the NOT GLOB shape guard). Either half missing and the
        # comparison is a hand-rolled verdict on stored text.
        guarded = ("is_canonical_origin_stamp" in fn["body"]
                   and "ORIGIN_CREATED_AT NOT GLOB" in lit.upper())
        if not guarded:
            for c in SQL_ORIGIN_ROWVALUE_RE.finditer(lit):
                tokens.append(f"sql:origin_created_at{c.group('op')}")
    return tokens


def is_test_path(rel: str) -> bool:
    return (rel.endswith("_tests.rs") or rel.endswith("_proptests.rs")
            or "/tests/" in rel or rel.startswith("tests/"))


def collect_fns(root: Path) -> tuple[list[dict], int]:
    fns, swept = [], 0
    for base in BASES:
        if not (root / base).is_dir():
            continue
        for path in sorted((root / base).rglob("*.rs")):
            if "target" in path.parts:
                continue
            swept += 1
            rel = path.relative_to(root).as_posix()
            if is_test_path(rel) or rel == SEAM_REL:
                continue
            src = path.read_text(encoding="utf-8", errors="replace")
            if not PREFILTER_RE.search(src):
                continue
            for fn in extract_fns(src):
                if fn["in_test"] or fn["name"].startswith("test_"):
                    continue
                fn["path"] = rel
                fns.append(fn)
    return fns, swept


def seam_weak_findings(root: Path) -> list[dict]:
    """The seam definitions must keep both boundary arms and the
    freshness future arm; a weakened seam is unbaselinable."""
    seam = root / SEAM_REL
    if not seam.is_file():
        # A fixture tree without the seam has not landed it; the
        # real tree is graded by the census counts instead. Only a
        # tree that calls the seam but lost the file is weak.
        return []
    clean, _ = strip_views(seam.read_text(encoding="utf-8",
                                          errors="replace"))
    # Definitions only: blank the sibling-test mount and anything
    # after it so test code cannot satisfy the shape.
    cut = clean.find("mod tests")
    if cut >= 0:
        clean = clean[:cut]
    required = {
        "fn deadline_verdict": "deadline-verdict-def",
        "fn window_verdict": "window-verdict-def",
        "fn freshness_verdict": "freshness-verdict-def",
        "Boundary::Exclusive": "exclusive-boundary-arm",
        "Boundary::Inclusive": "inclusive-boundary-arm",
        "FromFuture": "freshness-future-arm",
    }
    findings = []
    for needle, detail in required.items():
        if needle not in clean:
            findings.append({
                "path": SEAM_REL, "tier": "seam-weak",
                "fn": "time_verdict", "params": "",
                "detail": f"seam-missing-{detail}", "line": 1,
                "count": 1,
            })
    return findings


def classify(fns: list[dict], root: Path) -> tuple[list[dict], dict]:
    """(findings, stats). Findings are hand-rolled fns and any
    seam-weak definitions; seam doors are counted in stats only."""
    findings = seam_weak_findings(root)
    stats = {"seam": 0, "hand_rolled": 0, "comparisons": 0,
             "seam_weak": len(findings)}
    for fn in fns:
        if SEAM_CALL_RE.search(fn["body"]):
            stats["seam"] += 1
        tokens = hand_rolled(fn)
        if tokens:
            stats["hand_rolled"] += 1
            stats["comparisons"] += len(tokens)
            findings.append({
                "path": fn["path"], "tier": "hand-rolled",
                "fn": fn["name"], "params": param_names(fn["sig"]),
                "detail": ",".join(sorted(set(tokens))),
                "line": fn["line"], "count": len(tokens),
            })
    findings.sort(key=key_of)
    return findings, stats


def scan_tree(root: Path) -> tuple[list[dict], dict, int]:
    fns, swept = collect_fns(root)
    findings, stats = classify(fns, root)
    return findings, stats, swept


def key_of(entry: dict) -> tuple[str, str, str, str]:
    return (entry["path"], entry["fn"], entry.get("params", ""),
            entry.get("detail", ""))


def load_baseline(path: Path) -> tuple[list[dict] | None, str | None]:
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, UnicodeDecodeError, json.JSONDecodeError) as exc:
        return None, f"baseline {path} unreadable: {exc}"
    entries = data.get("entries") if isinstance(data, dict) else None
    if not isinstance(entries, list):
        return None, f"baseline {path} has no entries list"
    seen = set()
    for e in entries:
        if not isinstance(e, dict) or not e.get("path") or not e.get("fn"):
            return None, f"baseline entry missing path/fn: {e!r}"
        if e.get("tier") != "hand-rolled":
            return None, (f"baseline entry {e['path']} {e['fn']} tier "
                          f"{e.get('tier')!r} is not baselinable: only "
                          "hand-rolled carries entries, seam and "
                          "seam-weak never do")
        if not isinstance(e.get("params"), str) \
                or not isinstance(e.get("detail"), str) \
                or not e["detail"]:
            return None, (f"baseline entry {e['path']} {e['fn']} needs "
                          "string params and a non-empty detail key")
        if len(str(e.get("reason", "")).strip()) < 20:
            return None, (f"baseline entry {e['path']} {e['fn']} needs a "
                          "checkable reason (20+ chars)")
        if type(e.get("count")) is not int or e["count"] < 1:
            return None, (f"baseline entry {e['path']} {e['fn']} count "
                          f"must be a positive integer (got "
                          f"{e.get('count')!r})")
        if key_of(e) in seen:
            return None, f"duplicate baseline entry {key_of(e)}"
        seen.add(key_of(e))
    if [key_of(e) for e in entries] != sorted(key_of(e) for e in entries):
        return None, "baseline entries must be sorted by path, fn, params, detail"
    return entries, None


def grade(findings: list[dict], entries: list[dict]) -> list[str]:
    problems = []
    found = {key_of(f): f for f in findings}
    baselined = {key_of(e): e for e in entries}
    for key, hit in sorted(found.items()):
        if hit["tier"] == "seam-weak":
            problems.append(
                f"{hit['path']}: the time-verdict seam lost a "
                f"definition or boundary arm ({hit['detail']}) -- "
                "restore it; this tier cannot be baselined")
            continue
        entry = baselined.get(key)
        want = entry["count"] if entry else 0
        if hit["count"] > want:
            problems.append(
                f"{hit['path']}:{hit['line']}: fn {hit['fn']} "
                f"hand-rolls {hit['count']} time verdict "
                f"comparison(s) ({hit['detail']}), baseline allows "
                f"{want} -- use foundation::time_verdict with the "
                "boundary named, or record it in the baseline with "
                "a reviewed reason")
        elif hit["count"] < want:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]}: baseline "
                f"count {want}, found {hit['count']} -- lower or "
                "delete the entry (shrink-only)")
    for key in sorted(baselined):
        if key not in found:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]} ({key[3]}): "
                "no such finding -- delete the entry (shrink-only)")
    return problems


def self_test() -> int:
    import tempfile

    cases: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        cases.append((name, ok))
        if not ok:
            print(f"  FAIL  {name}")

    def scan(src: str, rel: str = "crates/x/src/lib.rs"):
        fns = []
        for fn in extract_fns(src):
            if fn["in_test"] or fn["name"].startswith("test_"):
                continue
            fn["path"] = rel
            fns.append(fn)
        return classify(fns, Path("/nonexistent-fixture-root"))

    # Seam doors are credited, not findings.
    found, stats = scan(
        "fn door(now: i64, expiry_ts: i64) -> bool {"
        " foundation::time_verdict::deadline_verdict(now, expiry_ts,"
        " foundation::time_verdict::Boundary::Inclusive).is_expired() }")
    check("seam door credited", found == [] and stats["seam"] == 1)
    # Hand-rolled verdicts, both boundary spellings.
    found, _ = scan(
        "fn door(now: i64, expiry_ts: i64) -> bool { expiry_ts < now }")
    check("inclusive hand-rolled caught",
          len(found) == 1 and found[0]["detail"] == "expiry_ts<"
          and found[0]["count"] == 1)
    found, _ = scan(
        "fn door(now: i64, expires_at: i64) -> bool { now >= expires_at }")
    check("exclusive hand-rolled caught",
          len(found) == 1 and found[0]["detail"] == "expires_at>=")
    # A seam call does not excuse a second hand-rolled verdict.
    found, stats = scan(
        "fn door(now: i64, expires_at: i64, ends_at: i64) -> bool {"
        " let a = deadline_verdict(now, expires_at, Boundary::Exclusive);"
        " a.is_live() && now < ends_at }")
    check("seam plus hand-rolled still finding",
          stats["seam"] == 1 and len(found) == 1
          and found[0]["detail"] == "ends_at<")
    # Verdict-named fn comparing renamed operands.
    found, _ = scan(
        "fn is_expired(&self, now: i64) -> bool { now >= self.ts }")
    check("verdict-named fn caught",
          len(found) == 1 and found[0]["detail"] == "fn-name>=")
    # SQL spelling, SQLite and PG bind shapes.
    found, _ = scan(
        'fn sweep(db: &Db, now: &str) { let q = "SELECT id FROM memos'
        ' WHERE expires_at IS NOT NULL AND expires_at <= ?1"; run(q); }')
    check("sql verdict caught",
          len(found) == 1 and found[0]["detail"] == "sql:expires_at<=")
    found, _ = scan(
        'fn live(db: &Db) { let q = "SELECT id FROM promotions WHERE'
        " (ends_at IS NULL OR ends_at > strftime('%Y', 'now'))"
        ' AND (starts_at IS NULL OR starts_at <= $1)"; run(q); }')
    check("sql window counted twice",
          len(found) == 1 and found[0]["count"] == 2)
    # Origin-stamp SQL: direct and row-value shapes caught; the
    # canonical-shape-guarded funnel comparison recognised only
    # with BOTH hardening halves present.
    found, _ = scan(
        'fn lww(db: &Db) { let q = "UPDATE settings SET value = ?1'
        ' WHERE origin_created_at > ?2"; run(q); }')
    check("sql origin stamp caught",
          len(found) == 1 and found[0]["detail"] == "sql:origin_created_at>")
    rowvalue = (
        'fn lww(db: &Db, created_at: &str) { let q = "INSERT INTO settings'
        ' ON CONFLICT(key) DO UPDATE SET value = excluded.value'
        ' WHERE (excluded.origin_created_at, excluded.origin_terminal_id)'
        ' > (settings.origin_created_at, settings.origin_terminal_id)";'
        ' run(q); }')
    found, _ = scan(rowvalue)
    check("sql origin row-value caught",
          len(found) == 1 and found[0]["detail"] == "sql:origin_created_at>")
    guarded_sql = rowvalue.replace(
        "WHERE (excluded", "WHERE settings.origin_created_at NOT GLOB '[0-9]*'"
        " OR (excluded")
    found, _ = scan(guarded_sql)
    check("glob guard alone still caught", len(found) == 1)
    found, _ = scan(guarded_sql.replace(
        "let q =", "if !is_canonical_origin_stamp(created_at) { return; }"
        " let q ="))
    check("canonical-guarded funnel recognised", found == [])
    found, _ = scan(rowvalue.replace(
        "let q =", "if !is_canonical_origin_stamp(created_at) { return; }"
        " let q ="))
    check("incoming check alone still caught", len(found) == 1)
    # Comments and config validation are not verdicts.
    found, _ = scan(
        "// now >= expires_at\n"
        "fn cfg(ttl_seconds: i64) -> bool { ttl_seconds > 0 }")
    check("comment and ttl config ignored", found == [])
    found, _ = scan(
        "fn door(age: i64) -> bool { age >= PENDING_TTL_SECS }")
    check("ttl allowance verdict caught",
          len(found) == 1 and found[0]["detail"] == "PENDING_TTL_SECS>=")
    # Baseline grading: exact pass, raise fails, shrink stale,
    # operator swap changes the key and fails both ways.
    found, _ = scan(
        "fn door(now: i64, expires_at: i64) -> bool { now >= expires_at }")
    entry = {"path": "crates/x/src/lib.rs", "tier": "hand-rolled",
             "fn": "door", "params": "now,expires_at",
             "detail": "expires_at>=", "count": 1,
             "reason": "pre-seam door, migrating to time_verdict"}
    check("baselined verdict passes", grade(found, [entry]) == [])
    check("count raise fails",
          len(grade(found, [{**entry, "count": 0}])) == 1)
    check("count shrink is stale until lowered",
          len(grade(found, [{**entry, "count": 2}])) == 1)
    check("stale entry fails", len(grade([], [entry])) == 1)
    swapped, _ = scan(
        "fn door(now: i64, expires_at: i64) -> bool { now > expires_at }")
    check("operator swap fails",
          len(grade(swapped, [entry])) == 2)
    # Migrating to the seam leaves a stale entry.
    migrated, _ = scan(
        "fn door(now: i64, expires_at: i64) -> bool {"
        " deadline_verdict(now, expires_at, Boundary::Exclusive)"
        ".is_expired() }")
    check("migration leaves stale entry",
          len(grade(migrated, [entry])) == 1)
    # Tests exempt; nested helpers graded once.
    found, _ = scan(
        "#[cfg(test)]\nmod tests { fn door(now: i64, expires_at: i64)"
        " -> bool { now >= expires_at } }")
    check("cfg(test) module exempt", found == [])
    found, _ = scan(
        "fn outer(now: i64, expires_at: i64) -> bool {"
        " fn inner(now: i64, expires_at: i64) -> bool {"
        " now >= expires_at } inner(now, expires_at) }")
    check("nested fn counted once",
          len(found) == 1 and found[0]["count"] == 1)
    # Baseline shape refusals (no coercion).
    check("short reason refused",
          load_baseline(_write_tmp({**entry, "reason": "legacy"}))[0]
          is None)
    for bad_count in (True, 1.0, "1", 0, -1, None, [1]):
        check(f"malformed count refused: {bad_count!r}",
              load_baseline(_write_tmp({**entry, "count": bad_count}))[0]
              is None)
    check("seam tier cannot be baselined",
          load_baseline(_write_tmp({**entry, "tier": "seam"}))[0]
          is None)
    check("missing detail refused",
          load_baseline(_write_tmp({**entry, "detail": ""}))[0]
          is None)
    # Through main(): fixture tree, empty-corpus floor, seam-weak.
    import contextlib
    import io

    def run_main(argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            return main(argv)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        check("empty corpus refused with exit 2",
              run_main(["--root", tmp]) == 2)
        src_dir = root / "crates" / "x" / "src"
        src_dir.mkdir(parents=True)
        (src_dir / "lib.rs").write_text(
            "fn door(now: i64, expires_at: i64) -> bool {"
            " now >= expires_at }\n", encoding="utf-8")
        (root / "scripts").mkdir()
        (root / BASELINE_REL).write_text(
            json.dumps({"entries": []}), encoding="utf-8")
        check("fixture unbaselined verdict exits 1",
              run_main(["--root", tmp]) == 1)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [entry]}),
                                         encoding="utf-8")
        check("fixture baselined verdict exits 0",
              run_main(["--root", tmp]) == 0)
        # A seam file that lost its inclusive arm is seam-weak.
        seam_dir = root / "foundation" / "src"
        seam_dir.mkdir(parents=True)
        (seam_dir / "time_verdict.rs").write_text(
            "pub fn deadline_verdict() { Boundary::Exclusive }\n"
            "pub fn window_verdict() {}\n"
            "pub fn freshness_verdict() { FromFuture }\n",
            encoding="utf-8")
        check("weakened seam exits 1",
              run_main(["--root", tmp]) == 1)

    failed = [n for n, ok in cases if not ok]
    print(f"verify-time-verdicts self-test: "
          f"{len(cases) - len(failed)}/{len(cases)} passed")
    return 1 if failed else 0


def _write_tmp(entry: dict) -> Path:
    import tempfile
    fd, name = tempfile.mkstemp(suffix=".json")
    with open(fd, "w", encoding="utf-8") as fh:
        json.dump({"entries": [entry]}, fh)
    return Path(name)


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(
        description="census of hand-rolled time verdicts")
    ap.add_argument("--self-test", action="store_true",
                    help="prove the rule can still fail")
    ap.add_argument("--root", default=None, metavar="PATH",
                    help="sweep PATH instead of the repository root")
    ap.add_argument("--baseline", default=None, metavar="PATH",
                    help="baseline JSON (default <root>/" + BASELINE_REL + ")")
    ap.add_argument("--list", action="store_true",
                    help="print the current census as JSON and exit 0")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    root = Path(args.root).resolve() if args.root else _repo_root()
    findings, stats, swept = scan_tree(root)
    if swept == 0:
        print(f"error: swept {root} and found no Rust source under "
              f"{'/'.join(BASES)}, so this run graded nothing. "
              "Pass --root PATH to name the tree you meant.",
              file=sys.stderr)
        return 2
    if args.list:
        print(json.dumps({"stats": stats, "findings": findings},
                         indent=2, sort_keys=True))
        return 0
    baseline = Path(args.baseline) if args.baseline else root / BASELINE_REL
    entries, error = load_baseline(baseline)
    if error:
        print(f"error: {error}", file=sys.stderr)
        return 2
    problems = grade(findings, entries)
    for p in problems:
        print(p)
    if problems:
        print(f"verify-time-verdicts: {len(problems)} problem(s); "
              f"seam {stats['seam']} door(s), hand-rolled "
              f"{stats['hand_rolled']} fn(s) / "
              f"{stats['comparisons']} comparison(s), seam-weak "
              f"{stats['seam_weak']}")
        return 1
    print(f"verify-time-verdicts: OK -- {swept} Rust file(s) swept, "
          f"seam {stats['seam']} door(s), hand-rolled "
          f"{stats['hand_rolled']} fn(s) / {stats['comparisons']} "
          f"comparison(s), all {len(entries)} baseline entries current")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
