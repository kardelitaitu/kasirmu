#!/usr/bin/env python3
"""verify-holder-liveness.py -- census of holder-liveness at auth doors.

WHY
===
A session token outlives the account behind it: a holder trashed or
deactivated after minting keeps a token that still resolves, because
`resolve_session` revalidation is windowed (the first resolve skips,
a busy identity DB fails open) and the core permission gate checks
`is_active` only -- `get_user` never selects `deleted_at`, so a
trashed-but-active holder passes every `require_session_permission`
door. The 2026-12-28/29 holder slices fixed this door by door with
`require_permission_live` (session permission plus a direct
live-roster read: `deleted_at IS NULL AND is_active = 1`), and the
same predicate was hand-copied into avatar, preferences, workspace,
terminal, impersonation and mint doors. This gate is the census that
keeps that work from silently regressing, mirroring
verify-identity-helpers.py and verify-redirect-policy.py: a door that
drops back to session-only, or a new door that copies the SQL instead
of using the seam, fails unless it is recorded in
scripts/holder-liveness-baseline.json with a checkable reason.

WHAT IT GRADES
==============
Production Rust only (crates/, apps/, modules/, platform/,
foundation/); test files and #[cfg(test)] code are exempt. Every fn
is classified by the strongest holder-liveness evidence in its own
body (nested fns are graded as themselves, never double-counted
into their enclosing fn):

  seam: the fn calls a live-holder seam -- `require_permission_live`,
    `account_is_live`, or a renamed/core successor matching the same
    shape (`require_*_live`, `require_live_*`, `*_is_live` over
    account/holder/user, `ensure_*_live`, `live_holder*`). Seam
    DEFINITIONS are credited only when their body still carries both
    halves of the predicate (a `users` SQL literal with
    `deleted_at IS NULL` and `is_active = 1`) or delegates to another
    seam; a seam-named definition that lost a half is a finding that
    can never be baselined. Seam doors are counted, not baselined:
    regressing one to session-only makes it an unbaselined finding.
  bypass: the fn hand-copies the live-roster predicate -- an
    id-bound SQL literal over `users` carrying both
    `deleted_at IS NULL` and `is_active = 1` -- instead of calling
    the seam. Baselined per fn. (An `UPDATE users ... SET
    is_active = ?` with a `deleted_at IS NULL` guard is a write
    guard, and a `COUNT(*)` over live users is a quota census, not
    a holder door: the predicate must be a single-holder read in
    one literal.)
  session-only: the fn authorizes through the session/permission
    vocabulary (`require_session_permission`,
    `require_permission_for_user`, `require_*_permission` wrappers,
    the core `require_permission*` / `authorize_with` /
    `is_active_owner` gates) with no direct live-roster read. These
    doors rely on the windowed session revalidation plus the core
    `is_active` check, so a trashed-but-active holder can still act.
    Baselined as a per-file fn count with the gate vocabulary in the
    detail key: a new session-only door in a baselined file raises
    the count and fails, migrating one to the seam lowers it and
    the stale count fails until the entry is shrunk.

ROOT SEAM
=========
If the liveness predicate lands at the root -- the core
`authorize_with` gate (or `get_user` under it) or the bridge
`require_session_permission` gains the `deleted_at` half, or either
delegates to a live-holder seam -- then every session-permission
door is live-backed and the session-only tier collapses into seam.
The gate detects that shape from the tree instead of hard-coding
today's answer, so the root-seam change must delete the session-only
baseline entries in the same commit (they go stale), which is the
shrink this census exists to force. Bypass entries are unaffected:
hand-copied SQL still has to migrate to the seam fn by fn.

ROLE ROOT
=========
The same census grades the role half of the seam: a trashed role
grants nothing. When the tree carries a role-liveness definition
(`role_is_live` / `get_live_role`), the core `authorize_with` body
must resolve the role through it (or carry a `roles` deleted_at
predicate itself), and the definition must still carry the
`deleted_at IS NULL` half. Either regression is a `role-weak`
finding that can never be baselined, exactly like a seam-weak
holder definition.

BASELINE
========
scripts/holder-liveness-baseline.json records today's bypass fns
and session-only per-file counts, each with a reason. It is
SHRINK-ONLY: when a door migrates to the seam (or the root seam
lands), its entry must be deleted or lowered in the same change --
a stale entry FAILS, so the list cannot silently keep covering a
door that later grows back. Adding an entry, or raising a count, is
a reviewed decision recorded in its reason, not a way to silence
the gate. Entries are keyed by path + tier + fn + detail (never
line numbers, which drift); the session-only detail pins the exact
gate vocabulary, so swapping a door to a different session gate
changes the key and fails instead of hiding inside the count.
`--list` prints the current census as JSON to seed or audit the
baseline.

Exit 0 clean, 1 finding(s), 2 usage / unreadable baseline / empty corpus.

Usage:
  verify-holder-liveness.py [--root DIR] [--baseline PATH] [--list]
  verify-holder-liveness.py --self-test
"""
from __future__ import annotations

import argparse
import json
import re
import subprocess
import sys
from pathlib import Path

BASES = ("crates", "apps", "modules", "platform", "foundation")
BASELINE_REL = "scripts/holder-liveness-baseline.json"

# Seam vocabulary, shape-based so a renamed or core successor seam is
# credited without editing this gate: require_permission_live today,
# require_live_holder / holder_is_live / ensure_holder_live tomorrow.
SEAM_CALL_RE = re.compile(
    r"\b(require_\w*_live|require_live_\w+|ensure_\w*_live"
    r"|(?:account|holder|user)_is_live|live_holder\w*)\s*\(")
SEAM_DEF_RE = re.compile(
    r"^(?:require_\w*_live|require_live_\w+|ensure_\w*_live"
    r"|(?:account|holder|user)_is_live|live_holder\w*"
    r"|revalidate_account)$")
# Session/permission vocabulary: the bridge and shell gates, the
# per-module require_*_permission wrappers that delegate to them, and
# the core gates under both. require_audit_tier is deliberately not
# here: it is a subscription-tier check, not a permission gate.
SESSION_CALL_RE = re.compile(
    r"\b(require_session_permission|require_permission_for_user\w*"
    r"|require_permission_for_session\w*|require_user_permission_scoped"
    r"|require_session_resource_permission|require_\w+_permission"
    r"|authorize_with|is_active_owner)\s*\(")
CORE_GATE_RE = re.compile(
    r"\.require_permission(?:_scoped|_for_resource)?\s*\(")
# Gate definitions whose own body is the session-only evidence even
# when they call no session vocabulary (the core gate body).
GATE_DEF_NAMES = {"authorize_with", "is_active_owner"}
FN_RE = re.compile(r"\bfn\s+([a-z_][a-z0-9_]*)\s*(?:<[^>{]*>)?\s*\(")
CFG_TEST_MOD_RE = re.compile(
    r"#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*"
    r"(?:pub(?:\([^)]*\))?\s+)?mod\s+[a-z_]+\s*\{")
RAW_STRING_RE = re.compile(r"b?r(#+)\"|b?r\"")
CHAR_RE = re.compile(r"'(?:\\(?:u\{[0-9a-fA-F_]+\}|x[0-9a-fA-F]{2}|.)|[^'\\])'")
STRING_RE = re.compile(r'"(?:\\.|[^"\\])*"', re.S)
RAW_LITERAL_RE = re.compile(r'b?r(#+)"(.*?)"\1|b?r"(.*?)"', re.S)
# Id-bound single-holder read: a COUNT over live users (staff quota,
# owner census) uses the same predicate legitimately and is not a
# holder door, so the literal must bind `id = ?` as well as carrying
# both halves.
LIVE_SQL_RE = re.compile(
    r"FROM\s+users\b[^;]*\bid\s*=\s*\?[^;]*deleted_at\s+IS\s+NULL"
    r"[^;]*is_active\s*=\s*1"
    r"|FROM\s+users\b[^;]*\bid\s*=\s*\?[^;]*is_active\s*=\s*1"
    r"[^;]*deleted_at\s+IS\s+NULL"
    r"|FROM\s+users\b[^;]*deleted_at\s+IS\s+NULL[^;]*\bid\s*=\s*\?"
    r"[^;]*is_active\s*=\s*1"
    r"|FROM\s+users\b[^;]*is_active\s*=\s*1[^;]*\bid\s*=\s*\?"
    r"[^;]*deleted_at\s+IS\s+NULL",
    re.I | re.S)
DELETED_SQL_RE = re.compile(
    r"FROM\s+users\b[^;]*deleted_at\s+IS\s+NULL", re.I | re.S)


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


def _ident_boundary(src: str, i: int) -> bool:
    return i == 0 or not (src[i - 1].isalnum() or src[i - 1] == "_")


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
    if not m or not _ident_boundary(src, i):
        return None
    close = '"' + (m.group(1) or "")
    j = src.find(close, m.end())
    return len(src) if j < 0 else j + len(close)


def _string_end(src: str, i: int) -> int | None:
    n = len(src)
    byte_string = (src[i] == "b" and i + 1 < n and src[i + 1] == '"'
                   and _ident_boundary(src, i))
    if src[i] != '"' and not byte_string:
        return None
    j = i + 1 if src[i] == '"' else i + 2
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


def strip_views(src: str) -> tuple[str, str]:
    """Two offset-preserving views of one source file.

    `clean` blanks comments and string/char/raw-string literals, for
    fn extraction and call scanning (a `require_permission_live(` in
    a comment or fixture string is not a door). `sql` blanks only
    comments, keeping literals, for the live-roster SQL scan (the
    predicate lives inside a string, and a commented-out copy of it
    must not count as a bypass)."""
    clean, sql = list(src), list(src)
    i, n = 0, len(src)
    while i < n:
        two = src[i:i + 2]
        if two in ("//", "/*"):
            j = (_line_comment_end(src, i) if two == "//"
                 else _block_comment_end(src, i))
            _blank(clean, i, j)
            _blank(sql, i, j)
            i = j
            continue
        j = (_raw_string_end(src, i) or _string_end(src, i)
             or _char_end(src, i))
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


def _sig_end(clean: str, start: int) -> int | None:
    """Index of the closing paren of a signature whose opening paren
    is at `start` (FN_RE ends on it), or None if unbalanced."""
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


def _body_brace(clean: str, sig_close: int) -> int | None:
    """Opening brace of a fn body after its signature, or None for a
    declaration (`;`) or no brace within the scan window."""
    j = sig_close + 1
    while j < len(clean) and j < sig_close + 800:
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


def _own_body(view: str, r: dict, raw: list[dict]) -> str:
    """One fn's body with nested fn spans blanked, so a door is graded
    on its own statements, not a nested helper's."""
    body = list(view[r["brace"] + 1:r["end"]])
    for o in raw:
        if o is r or not (r["brace"] < o["start"]
                          and o["end"] <= r["end"]):
            continue
        for k in range(o["start"] - r["brace"] - 1,
                       o["end"] - r["brace"]):
            if 0 <= k < len(body) and body[k] != "\n":
                body[k] = " "
    return "".join(body)


def extract_fns(src: str) -> list[dict]:
    clean, sql = strip_views(src)
    test_spans = [(m.start(), matching_brace(clean, m.end() - 1))
                  for m in CFG_TEST_MOD_RE.finditer(clean)]
    raw = []
    for m in FN_RE.finditer(clean):
        i = _sig_end(clean, m.end() - 1)
        brace = _body_brace(clean, i) if i is not None else None
        if brace is None:
            continue
        raw.append({
            "name": m.group(1), "sig": clean[m.start():i + 1],
            "brace": brace,
            "end": matching_brace(clean, brace), "start": m.start(),
            "line": clean.count("\n", 0, m.start()) + 1,
            "in_test": _is_cfg_test_fn(clean, m.start()) or any(
                a <= m.start() <= b for a, b in test_spans),
        })
    for r in raw:
        r["body"] = _own_body(clean, r, raw)
        r["sql_body"] = _own_body(sql, r, raw)
    return raw


def sql_literals(body: str) -> list[str]:
    lits = [m.group(0) for m in STRING_RE.finditer(body)]
    for m in RAW_LITERAL_RE.finditer(body):
        lits.append(m.group(2) if m.group(2) is not None else m.group(3))
    return lits


def has_live_sql(fn: dict) -> bool:
    return any(LIVE_SQL_RE.search(lit) for lit in sql_literals(fn["sql_body"]))


def has_deleted_sql(fn: dict) -> bool:
    return any(DELETED_SQL_RE.search(lit)
               for lit in sql_literals(fn["sql_body"]))


def seam_calls(fn: dict) -> set[str]:
    return {c for c in SEAM_CALL_RE.findall(fn["body"]) if c != fn["name"]}


def session_calls(fn: dict) -> set[str]:
    calls = {c for c in SESSION_CALL_RE.findall(fn["body"])
             if c != fn["name"]}
    if CORE_GATE_RE.search(fn["body"]):
        calls.add("core_require_permission")
    return calls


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
            if is_test_path(rel):
                continue
            src = path.read_text(encoding="utf-8", errors="replace")
            # Prefilter: every tier's evidence contains one of these
            # tokens, and most files contain none. Keeps the census
            # inside the pre-commit drift-gate budget.
            if not re.search(
                    r"require_|_is_live|live_holder|revalidate_account"
                    r"|authorize_with|is_active_owner|deleted_at"
                    r"|get_live_role", src):
                continue
            for fn in extract_fns(src):
                if fn["in_test"] or fn["name"].startswith("test_"):
                    continue
                fn["path"] = rel
                fns.append(fn)
    return fns, swept


def root_is_live(fns: list[dict]) -> bool:
    """True when the session/permission gate itself is live-backed.

    The root shapes, any one of which flips every session door to
    seam: the core `authorize_with` body carries the live predicate
    or delegates to a seam; `get_user` under it filters
    `deleted_at` while `authorize_with` checks `is_active`; or the
    bridge `require_session_permission` carries/delegates the live
    read. Detected from the tree so the root-seam landing is graded
    by the same census that grades today's doors."""
    by_name: dict[str, list[dict]] = {}
    for fn in fns:
        by_name.setdefault(fn["name"], []).append(fn)

    def live_evidence(fn: dict) -> bool:
        return has_live_sql(fn) or bool(seam_calls(fn))

    for fn in by_name.get("authorize_with", []):
        if live_evidence(fn):
            return True
        if "is_active" in fn["body"] and any(
                has_deleted_sql(g) for g in by_name.get("get_user", [])):
            return True
    for fn in by_name.get("require_session_permission", []):
        if live_evidence(fn):
            return True
    return False


ROLE_LIVE_SQL_RE = re.compile(
    r"FROM\s+roles\b[^;]*deleted_at\s+IS\s+NULL", re.I | re.S)
ROLE_SEAM_CALL_RE = re.compile(r"\b(?:get_live_role|role_is_live)\s*\(")


def role_root_findings(fns: list[dict]) -> tuple[list[dict], bool]:
    """(findings, role_root_live) for the role half of the seam.

    Graded only when the tree carries a role-liveness definition:
    a tree without one has not landed the role seam at all, which
    the holder census does not grade. Once the definition exists,
    `authorize_with` resolving through the unfiltered `get_role`
    again -- or the definition losing its deleted_at half -- is a
    role-weak finding that cannot be baselined."""
    defs = [fn for fn in fns
            if fn["name"] in ("role_is_live", "get_live_role")]
    if not defs:
        return [], False
    findings: list[dict] = []
    by_name = {fn["name"]: fn for fn in fns}

    def carries_predicate(fn: dict, seen: frozenset = frozenset()) -> bool:
        if any(ROLE_LIVE_SQL_RE.search(lit)
               for lit in sql_literals(fn["sql_body"])):
            return True
        # Delegation to a helper carrying the predicate counts, one
        # hop at a time, cycle-safe.
        for callee in re.findall(r"\b([a-z_][a-z0-9_]*)\s*\(", fn["body"]):
            target = by_name.get(callee)
            if target is not None and callee not in seen \
                    and carries_predicate(target, seen | {callee}):
                return True
        return False

    for fn in defs:
        if not carries_predicate(fn):
            findings.append({
                "path": fn["path"], "tier": "role-weak",
                "fn": fn["name"], "params": param_names(fn["sig"]),
                "detail": "role-seam-def-without-deleted-at",
                "line": fn["line"], "count": 1,
            })
    live = not findings
    for fn in fns:
        if fn["name"] != "authorize_with":
            continue
        if ROLE_SEAM_CALL_RE.search(fn["body"]) or any(
                ROLE_LIVE_SQL_RE.search(lit)
                for lit in sql_literals(fn["sql_body"])):
            continue
        live = False
        findings.append({
            "path": fn["path"], "tier": "role-weak",
            "fn": fn["name"], "params": param_names(fn["sig"]),
            "detail": "authorize-without-live-role",
            "line": fn["line"], "count": 1,
        })
    return findings, live


def classify(fns: list[dict]) -> tuple[list[dict], dict]:
    """(findings, stats). Findings are bypass fns, per-file
    session-only aggregates, and seam-weak definitions; seam doors
    and seam definitions are counted in stats only."""
    live_root = root_is_live(fns)
    findings, role_live = role_root_findings(fns)
    stats = {"seam": 0, "seam_def": 0, "bypass": 0, "session_only": 0,
             "root_live": live_root, "role_root_live": role_live}
    session_by_file: dict[str, dict] = {}
    for fn in fns:
        if SEAM_DEF_RE.match(fn["name"]):
            if has_live_sql(fn) or seam_calls(fn):
                stats["seam_def"] += 1
            else:
                findings.append({
                    "path": fn["path"], "tier": "seam-weak",
                    "fn": fn["name"], "params": param_names(fn["sig"]),
                    "detail": "seam-def-without-live-predicate",
                    "line": fn["line"], "count": 1,
                })
            continue
        if seam_calls(fn):
            stats["seam"] += 1
            continue
        if fn["name"] in ("authorize_with", "require_session_permission") \
                and has_live_sql(fn):
            # The root gate carrying the predicate itself is the seam
            # landing at the root, not a bypass copy of it.
            stats["seam_def"] += 1
            continue
        if has_live_sql(fn):
            stats["bypass"] += 1
            findings.append({
                "path": fn["path"], "tier": "bypass", "fn": fn["name"],
                "params": param_names(fn["sig"]),
                "detail": "sql=users+deleted_at+is_active",
                "line": fn["line"], "count": 1,
            })
            continue
        calls = session_calls(fn)
        if calls or fn["name"] in GATE_DEF_NAMES:
            if live_root:
                stats["seam"] += 1
                continue
            stats["session_only"] += 1
            slot = session_by_file.setdefault(fn["path"], {
                "path": fn["path"], "tier": "session-only", "fn": "*",
                "params": "", "count": 0, "gates": set(), "fns": [],
                "line": fn["line"],
            })
            slot["count"] += 1
            slot["gates"] |= calls or {fn["name"]}
            slot["fns"].append(fn["name"])
    for slot in session_by_file.values():
        slot["detail"] = "gates=" + ",".join(sorted(slot.pop("gates")))
        slot["fns"] = sorted(slot["fns"])
        findings.append(slot)
    findings.sort(key=key_of)
    return findings, stats


def scan_tree(root: Path) -> tuple[list[dict], dict, int]:
    fns, swept = collect_fns(root)
    findings, stats = classify(fns)
    return findings, stats, swept


def key_of(entry: dict) -> tuple[str, str, str, str]:
    return (entry["path"], entry["tier"], entry["fn"],
            entry.get("detail", ""))


def _entry_problem(e: object) -> str | None:
    """First shape problem with one baseline entry, or None."""
    if not isinstance(e, dict) or not e.get("path") or not e.get("fn"):
        return f"baseline entry missing path/fn: {e!r}"
    if e.get("tier") not in ("bypass", "session-only"):
        return (f"baseline entry {e['path']} {e['fn']} tier "
                f"{e.get('tier')!r} is not baselinable: only "
                "bypass and session-only carry entries, seam "
                "and seam-weak never do")
    if e["tier"] == "session-only" and e["fn"] != "*":
        return (f"baseline entry {e['path']} session-only fn "
                "must be '*' (the per-file count aggregate)")
    if e["tier"] == "bypass" and e["fn"] == "*":
        return (f"baseline entry {e['path']} bypass fn must "
                "name the fn copying the predicate")
    if len(str(e.get("reason", "")).strip()) < 20:
        return (f"baseline entry {e['path']} {e['fn']} needs a "
                "checkable reason (20+ chars)")
    if "count" in e and (type(e["count"]) is not int
                         or e["count"] < 1):
        return (f"baseline entry {e['path']} {e['fn']} count "
                f"must be a positive integer (got {e['count']!r})")
    return None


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
        problem = _entry_problem(e)
        if problem:
            return None, problem
        if key_of(e) in seen:
            return None, f"duplicate baseline entry {key_of(e)}"
        seen.add(key_of(e))
    if [key_of(e) for e in entries] != sorted(key_of(e) for e in entries):
        return None, "baseline entries must be sorted by path, tier, fn, detail"
    return entries, None


def grade(findings: list[dict], entries: list[dict]) -> list[str]:
    problems = []
    found = {key_of(f): f for f in findings}
    baselined = {key_of(e): e for e in entries}
    for key, hit in sorted(found.items()):
        if hit["tier"] == "role-weak":
            problems.append(
                f"{hit['path']}:{hit['line']}: fn {hit['fn']} breaks "
                "the role half of the liveness seam (a trashed role "
                "must grant nothing): authorize_with must resolve "
                "through get_live_role / role_is_live and that "
                "definition must keep its roles deleted_at IS NULL "
                "half -- this tier cannot be baselined")
            continue
        if hit["tier"] == "seam-weak":
            problems.append(
                f"{hit['path']}:{hit['line']}: fn {hit['fn']} is named "
                "as a live-holder seam but its body carries neither "
                "the users deleted_at+is_active predicate nor a seam "
                "delegation -- restore both halves; this tier cannot "
                "be baselined")
            continue
        entry = baselined.get(key)
        want = entry.get("count", 1) if entry else 0
        if hit["count"] > want:
            if hit["tier"] == "bypass":
                problems.append(
                    f"{hit['path']}:{hit['line']}: fn {hit['fn']} "
                    "hand-copies the live-roster predicate "
                    "(users deleted_at IS NULL + is_active = 1) "
                    "instead of calling the live-holder seam -- use "
                    "require_permission_live / account_is_live, or "
                    "record it in the baseline with a reviewed reason")
            else:
                problems.append(
                    f"{hit['path']}: {hit['count']} session-only "
                    f"holder door(s) ({hit['detail']}), baseline "
                    f"allows {want} -- a new door must use "
                    "require_permission_live, or the count raise is "
                    "a reviewed baseline decision with a reason")
        elif hit["count"] < want:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]} {key[2]}: "
                f"baseline count {want}, found {hit['count']} -- "
                "lower or delete the entry (shrink-only)")
    for key in sorted(baselined):
        if key not in found:
            problems.append(
                f"stale baseline entry {key[0]} {key[1]} {key[2]} "
                f"({key[3]}): no such finding -- delete the entry "
                "(shrink-only)")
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
        return classify(fns)

    live_sql = ('"SELECT EXISTS(SELECT 1 FROM users WHERE id = ?1 '
                'AND deleted_at IS NULL AND is_active = 1)"')
    # Seam doors and definitions are credited, not findings.
    found, stats = scan(
        "async fn refund_door(ctx: &Ctx, s: &Session) {"
        " ctx.require_permission_live(s, P).await.unwrap(); }")
    check("seam door credited", found == [] and stats["seam"] == 1)
    found, stats = scan(
        "async fn require_permission_live(&self, s: &Session) {"
        f" let live: bool = db.query_row({live_sql}, [], |r| r.get(0));"
        " }")
    check("seam definition credited",
          found == [] and stats["seam_def"] == 1)
    found, stats = scan(
        "fn holder_is_live(db: &Db, id: &str) -> bool {"
        f" db.query_row({live_sql}, [], |r| r.get(0)) }}"
        "fn door(db: &Db, id: &str) { if holder_is_live(db, id) {} }")
    check("renamed core seam credited",
          found == [] and stats["seam"] == 1 and stats["seam_def"] == 1)
    # A seam definition that lost a half can never be baselined.
    found, _ = scan(
        "async fn require_permission_live(&self, s: &Session) {"
        " self.require_session_permission(s, P).await.unwrap(); }")
    check("seam-weak definition caught",
          len(found) == 1 and found[0]["tier"] == "seam-weak")
    check("seam-weak always fails grading",
          len(grade(found, [])) == 1)
    # Bypass: hand-copied predicate, either column order, raw string.
    found, stats = scan(
        "fn own_prefs(db: &Db, id: &str) {"
        f" let n: i64 = db.query_row({live_sql}, [], |r| r.get(0)); }}")
    check("bypass SQL caught",
          len(found) == 1 and found[0]["tier"] == "bypass")
    found, _ = scan(
        'fn door(db: &Db) { let q = r#"SELECT 1 FROM users WHERE'
        ' id = ?1 AND is_active=1 AND deleted_at IS NULL"#; run(q); }')
    check("bypass raw-string SQL caught", len(found) == 1)
    # Write guards and comments are not bypasses.
    found, _ = scan(
        'fn update_user(db: &Db) { db.execute("UPDATE users SET'
        ' is_active = ?1 WHERE id = ?2 AND deleted_at IS NULL", []);'
        ' let n = db.query_row("SELECT COUNT(*) FROM users WHERE'
        ' is_active = 1", [], |r| r.get(0)); }')
    check("write guard is not a bypass", found == [])
    found, _ = scan(
        f"// let q = {live_sql};\n"
        "fn door(ctx: &Ctx, s: &Session) {"
        " ctx.require_permission_live(s, P); }")
    check("commented SQL ignored, seam still credited", found == [])
    found, _ = scan(
        'fn count_staff_users(db: &Db) { let n = db.query_row('
        '"SELECT COUNT(*) FROM users WHERE is_active = 1 AND'
        ' deleted_at IS NULL AND role_id != ?1", [], |r| r.get(0)); }')
    check("live-user count is not a bypass", found == [])
    # Session-only: aggregate count, vocabulary detail.
    src = ("fn a(ctx: &Ctx, s: &Session) {"
           " ctx.require_session_permission(s, P); }"
           "fn b(ctx: &Ctx, s: &Session) {"
           " ctx.require_session_permission(s, Q); }")
    found, stats = scan(src)
    check("session-only aggregate counted",
          len(found) == 1 and found[0]["tier"] == "session-only"
          and found[0]["count"] == 2
          and found[0]["detail"] == "gates=require_session_permission")
    entry = {"path": "crates/x/src/lib.rs", "tier": "session-only",
             "fn": "*", "detail": "gates=require_session_permission",
             "count": 2, "reason": "pre-seam doors, migrating by slice"}
    check("baselined session count passes", grade(found, [entry]) == [])
    check("count raise fails",
          len(grade(found, [{**entry, "count": 1}])) == 1)
    check("count shrink is stale until lowered",
          len(grade(found, [{**entry, "count": 3}])) == 1)
    check("stale session entry fails", len(grade([], [entry])) == 1)
    # Wrapper and core vocabulary are session-only too.
    found, _ = scan(
        "fn door(ctx: &Ctx, s: &Session) {"
        " require_inventory_permission(ctx, s, P); }"
        "fn other(store: &Store, id: &str) {"
        " store.require_permission(id, P); }")
    check("wrapper and core gates are session-only",
          len(found) == 1 and found[0]["count"] == 2)
    # Root seam flip: authorize_with gains the predicate, or get_user
    # gains deleted_at under an is_active-checking authorize_with.
    door = ("fn a(ctx: &Ctx, s: &Session) {"
            " ctx.require_session_permission(s, P); }")
    found, stats = scan(
        door + "fn authorize_with(&self, id: &str) {"
        f" let live: bool = db.query_row({live_sql}, [], |r| r.get(0));"
        " }")
    check("root live SQL flips session doors to seam",
          found == [] and stats["root_live"] and stats["seam"] == 1)
    found, stats = scan(
        door + "fn authorize_with(&self, id: &str) {"
        " let user = self.get_user(id); if !user.is_active {} }"
        "fn get_user(&self, id: &str) { let q = \"SELECT id FROM"
        " users WHERE id = ?1 AND deleted_at IS NULL\"; run(q); }")
    check("get_user deleted_at flips session doors to seam",
          found == [] and stats["root_live"])
    found, stats = scan(
        door + "fn authorize_with(&self, id: &str) {"
        " let user = self.get_user(id); if !user.is_active {} }"
        "fn get_user(&self, id: &str) { let q = \"SELECT id FROM"
        " users WHERE id = ?1\"; run(q); }")
    check("is_active-only root stays session-only",
          not stats["root_live"] and len(found) == 1)
    # Bypass migrating to the seam leaves a stale entry.
    bypass_entry = {"path": "crates/x/src/lib.rs", "tier": "bypass",
                    "fn": "own_prefs", "params": "db,id",
                    "detail": "sql=users+deleted_at+is_active",
                    "reason": "hand-copied predicate, migrating to seam"}
    found, _ = scan(
        "fn own_prefs(ctx: &Ctx, s: &Session) {"
        " ctx.require_permission_live(s, P); }")
    check("bypass migration leaves stale entry",
          len(grade(found, [bypass_entry])) == 1)
    # Tests are exempt; nested helpers graded once.
    found, _ = scan(
        "#[cfg(test)]\nmod tests { fn a(ctx: &Ctx, s: &Session) {"
        " ctx.require_session_permission(s, P); } }")
    check("cfg(test) module exempt", found == [])
    found, stats = scan(
        "fn outer(ctx: &Ctx, s: &Session) {"
        " fn inner(ctx: &Ctx, s: &Session) {"
        " ctx.require_session_permission(s, P); } inner(ctx, s); }")
    check("nested fn counted once",
          len(found) == 1 and found[0]["count"] == 1)
    # Role root: definition present but authorize_with resolves
    # through the unfiltered read again -> role-weak, unbaselinable.
    role_def = (
        "fn get_live_role(&self, id: &str) { let q = \"SELECT id FROM"
        " roles WHERE id = ?1 AND deleted_at IS NULL\"; run(q); }")
    found, stats = scan(
        role_def + "fn authorize_with(&self, id: &str) {"
        " self.user_is_live(id); let r = self.get_role(id); }")
    check("authorize through get_role is role-weak",
          any(f["tier"] == "role-weak" for f in found)
          and not stats["role_root_live"]
          and len(grade(found, [])) >= 1)
    found, stats = scan(
        role_def + "fn authorize_with(&self, id: &str) {"
        " self.user_is_live(id); let r = self.get_live_role(id); }")
    check("authorize through get_live_role is role-live",
          not any(f["tier"] == "role-weak" for f in found)
          and stats["role_root_live"])
    # Definition losing its deleted_at half is role-weak too.
    found, stats = scan(
        "fn get_live_role(&self, id: &str) { let q = \"SELECT id FROM"
        " roles WHERE id = ?1\"; run(q); }"
        "fn authorize_with(&self, id: &str) {"
        " self.user_is_live(id); let r = self.get_live_role(id); }")
    check("role seam def without deleted_at is role-weak",
          any(f["tier"] == "role-weak" for f in found)
          and not stats["role_root_live"])
    # Baseline shape refusals.
    check("short reason refused",
          load_baseline(_write_tmp({**entry, "reason": "legacy"}))[0]
          is None)
    for bad_count in (True, 1.0, "2", 0, -1, None, [2]):
        check(f"malformed count refused: {bad_count!r}",
              load_baseline(_write_tmp({**entry, "count": bad_count}))[0]
              is None)
    check("seam tier cannot be baselined",
          load_baseline(_write_tmp({**entry, "tier": "seam"}))[0]
          is None)
    check("session entry must aggregate",
          load_baseline(_write_tmp({**entry, "fn": "a"}))[0] is None)
    # Through main(): fixture tree, empty-corpus floor.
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
            "fn a(ctx: &Ctx, s: &Session) {"
            " ctx.require_session_permission(s, P); }\n",
            encoding="utf-8")
        (root / "scripts").mkdir()
        (root / BASELINE_REL).write_text(
            json.dumps({"entries": []}), encoding="utf-8")
        check("fixture unbaselined door exits 1",
              run_main(["--root", tmp]) == 1)
        (root / BASELINE_REL).write_text(json.dumps({"entries": [{
            "path": "crates/x/src/lib.rs", "tier": "session-only",
            "fn": "*", "detail": "gates=require_session_permission",
            "count": 1,
            "reason": "pre-seam door, migrating to the live seam"}]}),
            encoding="utf-8")
        check("fixture baselined door exits 0",
              run_main(["--root", tmp]) == 0)

    failed = [n for n, ok in cases if not ok]
    print(f"verify-holder-liveness self-test: "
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
        description="census of holder-liveness at auth doors")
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
        print(f"verify-holder-liveness: {len(problems)} problem(s); "
              f"seam {stats['seam']} door(s) + {stats['seam_def']} "
              f"definition(s), bypass {stats['bypass']}, session-only "
              f"{stats['session_only']}, root_live={stats['root_live']}, "
              f"role_root_live={stats['role_root_live']}")
        return 1
    print(f"verify-holder-liveness: OK -- {swept} Rust file(s) swept, "
          f"seam {stats['seam']} door(s) + {stats['seam_def']} "
          f"definition(s), bypass {stats['bypass']}, session-only "
          f"{stats['session_only']} in "
          f"{sum(1 for f in findings if f['tier'] == 'session-only')} "
          f"file(s), root_live={stats['root_live']}, "
              f"role_root_live={stats['role_root_live']}, all "
          f"{len(entries)} baseline entries current")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
