#!/usr/bin/env python3
"""verify-identity-helpers.py -- one seam for identity trim/blank logic.

WHY
===
Blank/padded identity bugs were fixed door by door, and each crate grew
its own helper with divergent strictness: one trims and treats blank as
absent, the next refuses padding, a third checks `is_empty` only and lets
`" tenant-a "` through as a tenant nobody stamped. The seam for this is
`foundation::identity` (foundation/src/identity.rs): stored/operator
values normalize there, wire/minted identities are refused there, and
charset/length domain rules stay thin wrappers over it. This gate is the
census that keeps the seam singular: a NEW fn definition implementing
trim-blank / padded / control identity logic outside the owner module
fails unless it is recorded in scripts/identity-helpers-baseline.json
with a checkable reason.

WHAT IT GRADES
==============
Fn DEFINITIONS only -- call sites and inline `trim()` at a door are the
adoption slices' work, not this gate's. The scan is shape-based, not a
name list (a name list reports zero the day after it is written, which
is how the duplicates accumulated). A definition is an identity helper
when it is small and helper-shaped (no `self` receiver, no connection /
state / path infrastructure parameters, body at most 1200 chars) and
one of three tiers matches:

  A identity-context: an identity token (id, identity, tenant, store,
    device, terminal, sale, refund, sku, workspace, branch, location,
    org, outlet) in the fn name or parameter names, and a body with a
    trim-family or whitespace/control predicate plus a blank, padded
    (`trim() != value`), or control verdict.
  B generic-pure: no identity token needed -- the body is ONLY
    trim/blank/padded/control logic over a string parameter (every call
    in a small allowlist). This is the renamed-duplicate tier:
    `fn clean(v: Option<String>) -> Option<String>` is the seam
    re-implemented whatever it is called.
  C blank-only: an identity token in the fn NAME and a blank check with
    no trim/control handling -- the weak seam shape (`is_empty` only)
    that lets padded identities through.

Test code is not graded (*_tests.rs, *_proptests.rs, tests/ dirs,
#[cfg(test)] modules and fns, test_* names), and neither is the owner
module or its tests. Nested helper fns are graded once, as themselves;
their bodies are blanked out of the enclosing fn so one helper is one
finding.

BASELINE
========
scripts/identity-helpers-baseline.json lists today's helpers, each with
a reason. It is SHRINK-ONLY: when a helper migrates to the seam, its
entry must be deleted in the same change -- a stale entry (no matching
definition) FAILS, so the list cannot silently keep covering a helper
that later grows back. Adding an entry for a new helper is a reviewed
decision recorded in its reason, not a way to silence the gate.
Entries are keyed by path + fn name + parameter names (never line
numbers, which drift), with an optional count when one file defines
the same key more than once. `--list` prints the current census as
JSON to seed or audit the baseline.

Exit 0 clean, 1 finding(s), 2 usage / unreadable baseline / empty corpus.

Usage:
  verify-identity-helpers.py [--root DIR] [--baseline PATH] [--list]
  verify-identity-helpers.py --self-test
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

OWNER = "foundation/src/identity.rs"
OWNER_TESTS = "foundation/src/identity_tests.rs"
BASES = ("crates", "apps", "modules", "platform", "foundation")
BASELINE_REL = "scripts/identity-helpers-baseline.json"

IDENTITY_TOKENS = {
    "id", "identity", "tenant", "store", "device", "terminal", "sale",
    "refund", "sku", "workspace", "branch", "location", "org",
    "organisation", "organization", "outlet",
}
MAX_BODY_A = 1200
MAX_BODY_B = 600
MAX_BODY_C = 700

TRIM_RE = re.compile(
    r"(?:\.|::)trim(?:_start|_end|_matches|_ascii|_ascii_start|_ascii_end)?"
    r"\s*(?:\(|[,\)])")
# Empty-literal comparisons are matched against the stripped source,
# so strip_comments_and_strings preserves empty string literals (see
# there); every non-empty literal is blanked, which is what keeps a
# `== ""` spelled inside a string or comment from counting.
BLANK_RE = re.compile(
    r"\.is_empty\s*\(\)"
    r"|(?:==|!=)\s*(?:b|r#*)?\"\"#*"
    r"|(?:b|r#*)?\"\"#*\s*(?:==|!=)")
CTRL_RE = re.compile(
    r"is_control|is_ascii_control|is_whitespace|is_ascii_whitespace"
    r"|is_ascii_graphic")
PADDED_RE = re.compile(
    r"trim(?:_ascii)?\(\)\s*!=\s*\w|!=\s*\w+(?:\.\w+)*\.trim"
    r"|starts_with\([^)]*is_whitespace|ends_with\([^)]*is_whitespace")
FN_RE = re.compile(r"\bfn\s+([a-z_][a-z0-9_]*)\s*(?:<[^>{]*>)?\s*\(")
CFG_TEST_MOD_RE = re.compile(
    r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?mod\s+[a-z_]+\s*\{")
INFRA_RE = re.compile(
    r"Connection|BridgeCtx|AppState|State<|Pool|Transaction|&Store\b"
    r"|Store<|Request|Database|&Db\b|Sender|Receiver|Mutex|RwLock"
    r"|PathBuf|&Path\b|SocketAddr|Instant|Duration")
NUMERIC_RETURN_RE = re.compile(
    r"->\s*(?:u8|u16|u32|u64|usize|i8|i16|i32|i64|isize|f32|f64)\s*$")
# Tier B purity: every call in the body must be one of these. Anything
# else (a database call, a parser, a formatter with opinions) means the
# fn does more than the seam's job and tier A/C must catch it by context
# or not at all.
PURE_CALLS = {
    "trim", "trim_start", "trim_end", "trim_matches", "trim_ascii",
    "is_empty", "is_control", "is_ascii_control", "is_whitespace",
    "is_ascii_whitespace", "is_ascii_graphic", "filter", "map",
    "filter_map", "to_string", "to_owned", "to_str", "ok_or",
    "ok_or_else", "chars", "any", "all", "contains", "starts_with",
    "ends_with", "len", "is_some", "is_none", "is_some_and",
    "unwrap_or", "unwrap_or_default", "as_deref", "as_ref", "copied",
    "cloned", "then_some", "then", "format", "matches", "err", "ok",
    "some", "none", "assert",
}
CALL_RE = re.compile(r"([A-Za-z_][A-Za-z0-9_]*)\s*\(")
RAW_STRING_RE = re.compile(r"b?r(#+)\"|b?r\"")
CHAR_RE = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\])'")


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


def _blank_span(out: list, src: str, a: int, b: int) -> None:
    for k in range(a, min(b, len(src))):
        if out[k] != "\n":
            out[k] = " "


def _line_comment_end(src: str, i: int) -> int:
    j = src.find("\n", i)
    return len(src) if j < 0 else j


def _block_comment_end(src: str, i: int) -> int:
    depth, j, n = 1, i + 2, len(src)
    while j < n and depth:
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
    if not m or (i > 0 and (src[i - 1].isalnum() or src[i - 1] == "_")):
        return None
    close = '"' + (m.group(1) or "")
    j = src.find(close, m.end())
    return len(src) if j < 0 else j + len(close)


def _string_end(src: str, i: int) -> int | None:
    n = len(src)
    is_plain = src[i] == '"'
    is_byte = (
        src[i] == "b" and i + 1 < n and src[i + 1] == '"'
        and (i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_"))
    )
    if not (is_plain or is_byte):
        return None
    j = i + 1 if is_plain else i + 2
    while j < n:
        if src[j] == "\\":
            j += 2
            continue
        if src[j] == '"':
            return j + 1
        j += 1
    return j


def _char_end(src: str, i: int) -> int | None:
    if src[i] != "'":
        return None
    m = CHAR_RE.match(src, i)
    return m.end() if m else None


def _literal_end(src: str, i: int) -> int | None:
    """End offset of the comment/literal starting at i, or None."""
    two = src[i:i + 2]
    if two == "//":
        return _line_comment_end(src, i)
    if two == "/*":
        return _block_comment_end(src, i)
    for probe in (_raw_string_end, _string_end, _char_end):
        end = probe(src, i)
        if end is not None:
            return end
    return None


def _is_empty_literal(src: str, i: int, end: int) -> bool:
    """True for an empty string/byte/raw literal at src[i:end]."""
    lit = src[i:end]
    if lit in ('""', 'b""'):
        return True
    m = re.fullmatch(r"r(#*)\"\"#*", lit)
    return bool(m) and lit.count("#") == 2 * len(m.group(1))


def strip_comments_and_strings(src: str) -> str:
    """Blank comments and string/char/raw-string literals, preserving
    offsets and newlines so line numbers stay true. Raw strings matter:
    a JSON fixture holding `fn x() { v.trim() }` must not desync the
    brace matching for the rest of the file. Empty literals are the
    one exception: BLANK_RE grades `== ""` blank checks against this
    stripped source, and blanking the literal made that alternative
    dead -- a helper spelling blank as `t == ""` passed unseen."""
    out = list(src)
    i, n = 0, len(src)
    while i < n:
        end = _literal_end(src, i)
        if end is None:
            i += 1
            continue
        if not _is_empty_literal(src, i, end):
            _blank_span(out, src, i, end)
        i = end
    return "".join(out)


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


def tokens_of(text: str) -> set[str]:
    return set(re.split(r"[^a-z0-9]+", text.lower()))


def param_names(sig: str) -> str:
    """Parameter names from a signature, comma-joined: the baseline key
    component that tells two `new` impls in one file apart."""
    inner = sig[sig.index("(") + 1:sig.rindex(")")]
    names = []
    depth = 0
    parts, start = [], 0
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


def _sig_close_paren(clean: str, start: int) -> int | None:
    i, depth = start, 0
    while i < len(clean):
        if clean[i] == "(":
            depth += 1
        elif clean[i] == ")":
            depth -= 1
            if depth == 0:
                return i
        i += 1
    return None


def _body_brace(clean: str, close_paren: int) -> int | None:
    j = close_paren + 1
    while j < len(clean) and j < close_paren + 1 + 799:
        if clean[j] == "{":
            return j
        if clean[j] == ";":
            return None
        j += 1
    return None


def _cfg_test_decorated(clean: str, start: int) -> bool:
    before = clean[max(0, start - 200):start]
    return bool(re.search(
        r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*"
        r"(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?$", before))


def _extract_one_fn(clean: str, m, test_spans: list) -> dict | None:
    close = _sig_close_paren(clean, m.end() - 1)
    if close is None:
        return None
    brace = _body_brace(clean, close)
    if brace is None:
        return None
    return {
        "name": m.group(1), "sig": clean[m.start():close + 1],
        "ret": clean[close + 1:brace],
        "brace": brace, "end": matching_brace(clean, brace),
        "start": m.start(),
        "line": clean.count("\n", 0, m.start()) + 1,
        "in_test": _cfg_test_decorated(clean, m.start()) or any(
            a <= m.start() <= b for a, b in test_spans),
    }


def _blank_nested_bodies(clean: str, raw: list) -> None:
    for r in raw:
        body = list(clean[r["brace"] + 1:r["end"]])
        for o in raw:
            if o is r:
                continue
            if r["brace"] < o["start"] and o["end"] <= r["end"]:
                for k in range(o["start"] - r["brace"] - 1,
                               o["end"] - r["brace"]):
                    if 0 <= k < len(body) and body[k] != "\n":
                        body[k] = " "
        r["body"] = "".join(body)


def extract_fns(src: str) -> list[dict]:
    clean = strip_comments_and_strings(src)
    test_spans = [
        (m.start(), matching_brace(clean, m.end() - 1))
        for m in CFG_TEST_MOD_RE.finditer(clean)
    ]
    raw = [
        fn for fn in (_extract_one_fn(clean, m, test_spans)
                      for m in FN_RE.finditer(clean))
        if fn is not None
    ]
    _blank_nested_bodies(clean, raw)
    return raw


def classify(fn: dict) -> str | None:
    """Tier letter if this definition is an identity helper, else None."""
    body, sig, name = fn["body"], fn["sig"], fn["name"]
    if re.search(r"\(\s*&?(?:mut\s+)?self\b", sig):
        return None
    if INFRA_RE.search(sig) or NUMERIC_RETURN_RE.search(fn["ret"].strip()):
        return None
    trim = bool(TRIM_RE.search(body))
    blank = bool(BLANK_RE.search(body))
    ctrl = bool(CTRL_RE.search(body))
    padded = bool(PADDED_RE.search(body))
    shape = (trim or ctrl) and (blank or padded or ctrl)
    name_tokens = tokens_of(name)
    if shape and len(body) <= MAX_BODY_A and (
            (name_tokens | tokens_of(sig)) & IDENTITY_TOKENS):
        return "A"
    if shape and len(body) <= MAX_BODY_B and re.search(r"str|String", sig):
        calls = {c.lower() for c in CALL_RE.findall(body)}
        if calls <= PURE_CALLS:
            return "B"
    if blank and not trim and not ctrl and len(body) <= MAX_BODY_C:
        if name_tokens & IDENTITY_TOKENS:
            return "C"
        calls = {c.lower() for c in CALL_RE.findall(body)}
        if calls <= PURE_CALLS and tokens_of(sig) & IDENTITY_TOKENS:
            return "C"
    return None


def is_test_path(rel: str) -> bool:
    return (rel.endswith("_tests.rs") or rel.endswith("_proptests.rs")
            or "/tests/" in rel or rel.startswith("tests/"))


def scan_source(src: str, rel: str) -> list[dict]:
    if rel in (OWNER, OWNER_TESTS) or is_test_path(rel):
        return []
    findings = []
    for fn in extract_fns(src):
        if fn["in_test"] or fn["name"].startswith("test_"):
            continue
        tier = classify(fn)
        if tier:
            findings.append({
                "path": rel, "fn": fn["name"],
                "params": param_names(fn["sig"]),
                "line": fn["line"], "tier": tier,
            })
    return findings


def scan_tree(root: Path) -> tuple[list[dict], int]:
    findings, swept = [], 0
    for base in BASES:
        if not (root / base).is_dir():
            continue
        for path in sorted((root / base).rglob("*.rs")):
            if "target" in path.parts:
                continue
            swept += 1
            rel = path.relative_to(root).as_posix()
            findings += scan_source(
                path.read_text(encoding="utf-8", errors="replace"), rel)
    return findings, swept


def key_of(entry: dict) -> tuple[str, str, str]:
    return (entry["path"], entry["fn"], entry.get("params", ""))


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
        if len(str(e.get("reason", "")).strip()) < 20:
            return None, (f"baseline entry {e['path']} {e['fn']} needs a "
                          "checkable reason (20+ chars)")
        if e["path"] in (OWNER, OWNER_TESTS):
            return None, (f"baseline entry {e['path']} {e['fn']} names the "
                          "owner module, which needs no entry")
        # Count must be a positive integer when present (absent = 1).
        # grade() used to int()-coerce it: true, 1.0, 1.9 and "1" all
        # read as 1 and passed, "999"/0/-1 entered grading (negative
        # slicing under-reported excess helpers), and null/list died
        # as a bare TypeError instead of this exit-2 refusal.
        # type(...) is int, not isinstance: bool is an int subclass.
        if "count" in e and (type(e["count"]) is not int
                             or e["count"] < 1):
            return None, (f"baseline entry {e['path']} {e['fn']} count "
                          f"must be a positive integer (got "
                          f"{e['count']!r})")
        if key_of(e) in seen:
            return None, f"duplicate baseline entry {key_of(e)}"
        seen.add(key_of(e))
    if [key_of(e) for e in entries] != sorted(key_of(e) for e in entries):
        return None, "baseline entries must be sorted by path, fn, params"
    return entries, None


def grade(findings: list[dict], entries: list[dict]) -> list[str]:
    problems = []
    found: dict[tuple, list[dict]] = {}
    for f in findings:
        found.setdefault(key_of(f), []).append(f)
    baselined = {key_of(e): e for e in entries}
    for key, hits in sorted(found.items()):
        entry = baselined.get(key)
        # load_baseline has already refused a non-positive-integer
        # count; no coercion here, so a malformed value can never be
        # silently read as a wider (or narrower) allowance.
        want = entry.get("count", 1) if entry else 0
        if len(hits) > want:
            for h in hits[want:]:
                problems.append(
                    f"{h['path']}:{h['line']}: fn {h['fn']}({h['params']}) "
                    f"implements identity trim/blank logic (tier {h['tier']}) "
                    f"outside {OWNER} -- use foundation::identity, or record "
                    "it in the baseline with a reviewed reason")
        elif len(hits) < want:
            problems.append(
                f"stale baseline entry {key[0]} fn {key[1]}({key[2]}): "
                f"baseline count {want}, found {len(hits)} -- delete or "
                "correct the entry (shrink-only)")
    for key in sorted(baselined):
        if key not in found:
            problems.append(
                f"stale baseline entry {key[0]} fn {key[1]}({key[2]}): no "
                "such definition -- delete the entry (shrink-only)")
    return problems


def self_test() -> int:
    import tempfile

    cases: list[tuple[str, bool]] = []

    def check(name: str, ok: bool) -> None:
        cases.append((name, ok))
        if not ok:
            print(f"  FAIL  {name}")

    def scan(src: str, rel: str = "crates/x/src/lib.rs") -> list[dict]:
        return scan_source(src, rel)

    # Tier A: identity-context duplicates, both families.
    check("normalize duplicate caught",
          len(scan("fn trimmed_tenant_id(v: Option<String>) -> Option<String>"
                   " { v.map(|s| s.trim().to_string())"
                   ".filter(|s| !s.is_empty()) }")) == 1)
    check("refuse duplicate caught",
          len(scan("fn check_identity(id: &str) -> Result<(), E> {"
                   " if id.trim().is_empty() || id.trim() != id {"
                   " return Err(E); } Ok(()) }")) == 1)
    check("control-only refuse caught",
          len(scan("fn valid_terminal_id(id: &str) -> bool {"
                   " !id.is_empty() && !id.chars().any(|c| c.is_control()) }"
                   )) == 1)
    # Tier B: renamed generic helper, no identity token anywhere.
    check("renamed generic helper caught",
          len(scan("fn clean(v: Option<String>) -> Option<String> {"
                   " v.map(|s| s.trim().to_string())"
                   ".filter(|s| !s.is_empty()) }")) == 1)
    # Tier C: blank-only weak seam.
    check("blank-only identity helper caught",
          len(scan("fn resolve_boot_device_id(device_id: Option<String>)"
                   " -> Option<String> {"
                   " device_id.filter(|d| !d.is_empty()) }")) == 1)
    check("blank-only non-identity fn not graded",
          len(scan("fn first_present(v: Option<String>) -> Option<String> {"
                   " v.filter(|d| !d.is_empty()) }")) == 0)
    # Blank spelled as an empty-literal comparison is graded like
    # is_empty() in every tier. Regression: strip blanked the empty
    # literal with every other string, so BLANK_RE's == "" alternative
    # could never match and a `t == ""` helper passed unseen.
    check("empty-literal blank duplicate caught",
          len(scan("fn trimmed_tenant_id(v: &str) -> Option<&str> {"
                   " let t = v.trim(); if t == \"\" { None }"
                   " else { Some(t) } }")) == 1)
    check("reversed empty-literal blank caught",
          len(scan("fn check_tenant_id(v: &str) -> bool {"
                   " \"\" != v.trim() }")) == 1)
    check("renamed generic empty-literal helper caught",
          len(scan("fn clean(v: Option<String>) -> Option<String> {"
                   " v.map(|s| s.trim().to_string())"
                   ".filter(|s| s != \"\") }")) == 1)
    check("blank-only empty-literal helper caught",
          len(scan("fn blank_tenant_id(v: &str) -> bool {"
                   " v == \"\" }")) == 1)
    check("byte empty-literal blank caught",
          len(scan("fn blank_tenant_id(v: &[u8]) -> bool {"
                   " v == b\"\" }")) == 1)
    check("raw empty-literal blank caught",
          len(scan('fn blank_tenant_id(v: &str) -> bool {'
                   ' v == r#""# }')) == 1)
    check("empty literal as value not graded",
          len(scan("fn tenant_id_label(v: &str) -> &str {"
                   " if v == \"x\" { \"\" } else { v } }")) == 0)
    check("empty-literal comparison inside string ignored",
          len(scan("fn describe_tenant_id(v: &str) -> &str {"
                   " let _s = \"t == \\\"\\\"\"; v }")) == 0)
    # Owner and tests are exempt.
    check("owner module exempt",
          len(scan("fn trimmed_identity(v: &str) -> Option<&str> {"
                   " let t = v.trim(); (!t.is_empty()).then_some(t) }",
                   OWNER)) == 0)
    check("test file exempt",
          len(scan("fn trimmed_tenant_id(v: &str) -> bool {"
                   " !v.trim().is_empty() }",
                   "crates/x/src/lib_tests.rs")) == 0)
    check("cfg(test) module exempt",
          len(scan("#[cfg(test)]\nmod tests {\n"
                   " fn helper_tenant_id(v: &str) -> bool {"
                   " !v.trim().is_empty() }\n}")) == 0)
    # Domain operations are not helpers.
    check("method with self receiver not graded",
          len(scan("impl Db { fn set_store_name(&self, name: &str) {"
                   " let n = name.trim(); if n.is_empty() { return; } } }")
              ) == 0)
    check("connection parameter not graded",
          len(scan("fn get_sync_terminal_id(conn: &Connection) -> String {"
                   " let v = read(conn); let t = v.trim();"
                   " if t.is_empty() { String::new() } else { t.into() } }")
              ) == 0)
    check("large domain fn not graded",
          len(scan("fn update_workspace(id: &str, name: &str) {"
                   " let n = name.trim(); if n.is_empty() { return; }"
                   + " work(id, n);" * 120 + " }")) == 0)
    # Comments, strings and raw strings do not create findings, and a
    # raw string must not desync brace matching for what follows.
    check("comment/string/raw-string fakes ignored",
          len(scan('// fn trimmed_tenant_id(v: &str) { v.trim().is_empty() }\n'
                   'const S: &str = "fn check_identity(id: &str) {}";\n'
                   'const R: &str = r#"{"fn": "trimmed_tenant_id"}"#;\n'
                   "fn real(v: &str) -> usize { v.len() }")) == 0)
    check("helper after raw string still caught",
          len(scan('const R: &str = r#"{"a":1}"#;\n'
                   "fn trimmed_tenant_id(v: &str) -> Option<&str> {"
                   " let t = v.trim(); (!t.is_empty()).then_some(t) }")) == 1)
    # Nested helper graded once, as itself.
    nested = scan(
        "fn delta_belongs_to_store(store_tenant: Option<&str>,"
        " batch_tenant: Option<&str>) -> bool {\n"
        " fn stamped(tenant: Option<&str>) -> Option<&str> {\n"
        "   tenant.map(str::trim).filter(|t| !t.is_empty()) }\n"
        " stamped(store_tenant) == stamped(batch_tenant) }")
    check("nested helper counted once", len(nested) == 1
          and nested[0]["fn"] == "stamped")
    # Baseline grading: baselined passes, unbaselined and stale fail,
    # duplicate keys need a count.
    found = scan("fn trimmed_tenant_id(v: Option<String>)"
                 " -> Option<String> { v.map(|s| s.trim().to_string())"
                 ".filter(|s| !s.is_empty()) }")
    entry = {"path": "crates/x/src/lib.rs", "fn": "trimmed_tenant_id",
             "params": "v", "reason": "pre-seam duplicate, migrating"}
    check("baselined helper passes", grade(found, [entry]) == [])
    check("unbaselined helper fails", len(grade(found, [])) == 1)
    check("stale baseline entry fails", len(grade([], [entry])) == 1)
    check("short reason refused",
          load_baseline(_write_tmp({**entry, "reason": "legacy"}))[0] is None)
    # Malformed count: grade() used to int()-coerce it, so true, 1.0,
    # 1.9 and "1" all read as count 1 and PASSed a baselined helper,
    # "999"/0/-1 were accepted into grading (negative slicing even
    # under-reported the excess), and null/list crashed with a bare
    # TypeError instead of the documented exit-2 refusal. The count,
    # when present, must be a positive integer; absent means 1.
    for bad_count in (True, 1.0, 1.9, "1", "999", 0, -1, None, [1]):
        check(f"malformed count refused: {bad_count!r}",
              load_baseline(_write_tmp({**entry, "count": bad_count}))[0]
              is None)
    check("valid count 1 loads",
          load_baseline(_write_tmp({**entry, "count": 1}))[0] is not None)
    check("count 2 covers duplicate key",
          grade(found + found, [{**entry, "count": 2}]) == [])
    check("count 1 refuses duplicate key",
          len(grade(found + found, [{**entry, "count": 1}])) == 1)
    # Through main(): fixture tree, empty-corpus floor. Fixture output
    # is captured so the self-test report stays one verdict per case.
    import contextlib
    import io

    def run_main(argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
            return main(argv)

    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        check("empty corpus refused with exit 2", run_main(["--root", tmp]) == 2)
        src = root / "crates" / "x" / "src"
        src.mkdir(parents=True)
        (src / "lib.rs").write_text(
            "fn trimmed_tenant_id(v: Option<String>) -> Option<String> {"
            " v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }\n",
            encoding="utf-8")
        (root / "scripts").mkdir()
        (root / BASELINE_REL).write_text(
            json.dumps({"entries": []}), encoding="utf-8")
        check("fixture unbaselined helper exits 1",
              run_main(["--root", tmp]) == 1)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [{
            "path": "crates/x/src/lib.rs", "fn": "trimmed_tenant_id",
            "params": "v",
            "reason": "pre-seam duplicate, migrating to the seam"}]}),
            encoding="utf-8")
        check("fixture baselined helper exits 0",
              run_main(["--root", tmp]) == 0)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [{
            "path": "crates/x/src/lib.rs", "fn": "trimmed_tenant_id",
            "params": "v", "count": True,
            "reason": "pre-seam duplicate, migrating to the seam"}]}),
            encoding="utf-8")
        check("fixture boolean count exits 2, not a coerced pass",
              run_main(["--root", tmp]) == 2)

    failed = [n for n, ok in cases if not ok]
    print(f"verify-identity-helpers self-test: "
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
        description="one seam for identity trim/blank logic")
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
    findings, swept = scan_tree(root)
    if swept == 0:
        print(f"error: swept {root} and found no Rust source under "
              f"{'/'.join(BASES)}, so this run graded nothing. "
              "Pass --root PATH to name the tree you meant.",
              file=sys.stderr)
        return 2
    if args.list:
        census: dict[tuple, dict] = {}
        for f in findings:
            slot = census.setdefault(key_of(f), {
                "path": f["path"], "fn": f["fn"], "params": f["params"],
                "tier": f["tier"], "count": 0})
            slot["count"] += 1
        print(json.dumps(
            [census[k] for k in sorted(census)], indent=2))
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
        print(f"verify-identity-helpers: {len(problems)} problem(s); "
              f"{len(findings)} helper(s) censused, "
              f"{len(entries)} baselined")
        return 1
    print(f"verify-identity-helpers: OK -- {swept} Rust file(s) swept, "
          f"{len(findings)} identity helper(s) outside {OWNER}, "
          f"all {len(entries)} baseline entries current")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
