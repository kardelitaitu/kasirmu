#!/usr/bin/env python3
"""verify-boolean-reads.py -- exact-boolean census gate (Boolean B, slices 1-2).

WHY
===
The same bug shape landed repeatedly: a stored boolean outside {0,1}
(2 or -1, no schema CHECK) projected as active via `!= 0` (or rusqlite's
bool conversion, which is `i != 0`), while eligibility gates reading
`= 1` treated the row as inactive. Per-mapper exact refusals
(`exact_bool` in kasirmu-core, modules-tax) are defense in depth; this
gate is the mechanical stop so the next mapper cannot reintroduce the
family, and the column census is the input to the CHECK migration
(owner-approved Boolean B: census gate + `CHECK (col IN (0,1))`,
existing corrupt rows repaired fail-closed to 0 with a logged list).

WHAT IT GRADES
==============
1. Schema census. The migration registry order is parsed from
   crates/kasirmu-core/src/migrations.rs, every SQLite migration is
   applied to an in-memory database, and the FINAL schema is censused:
   every boolean-shaped column (is_*/has_*/allow_*/*_enabled/active/
   enabled/pinned/dead_lettered/track_*/priority/...) must be recorded
   in scripts/boolean-reads-baseline.json with a classification:
     - "check"             CHECK (col IN (0,1)) present in final DDL
     - "pending-check"     boolean, CHECK owed by the migration slice
     - "exempt-ordering"   priority-as-ordering integer, not a boolean
   A new boolean column with no entry fails; a stale entry (column gone)
   fails; a "check" entry whose DDL lost the CHECK fails; a
   "pending-check" entry whose DDL gained the CHECK fails (flip it in
   the same change -- the list only shrinks toward "check"). TEXT or
   nullable boolean-shaped columns fail unbaselinably: a blanket
   IN (0,1) check would break their NULL/TEXT semantics, so they need
   a ruling, not a baseline row. The PG twin
   (20260813_init.pg.sql, generated) must declare the same boolean
   columns with the same CHECK presence; a missing twin, or one that
   parses to no boolean columns, refuses rather than skipping parity
   (deleting the twin used to pass clean -- the parity check was
   guarded on the twin being non-empty).
2. Read sites. Production Rust (test code exempt) is scanned for the
   projection shapes that turn 2/-1 into true:
     - `!= 0` on a boolean field/column/variable or a row.get i64/i32
     - rusqlite `get::<_, bool>` / `get::<_, Option<bool>>`
     - a `pg_bool` / BoolOrInt helper body projecting with `!= 0`
   Each site must be recorded in the baseline (path + kind + detail,
   count when a file repeats a key; never line numbers). A new site
   fails; a stale entry fails, so fixing a site must delete its entry
   in the same change (shrink-only). The sanctioned door is an exact
   helper that refuses outside {0,1} (`exact_bool`, or a `pg_bool`
   whose body matches 0|1 and errors otherwise): call sites of exact
   helpers are not findings, and neither are fail-closed `= 1` /
   `== 1` reads (censused in --list, not gated: they already agree
   with the eligibility gates) nor non-boolean `!= 0` (counts, masks,
   modulo, quantities -- also censused in --list for audit).

Exit 0 clean, 1 finding(s), 2 usage / unreadable or malformed baseline /
empty corpus / unreadable migration registry or PG twin. --list prints
its JSON either way and exits 2 when the census itself refused.

Usage:
  verify-boolean-reads.py [--root DIR] [--baseline PATH] [--list]
  verify-boolean-reads.py --self-test
"""
from __future__ import annotations

import argparse
import json
import re
import sqlite3
import subprocess
import sys
import tempfile
from pathlib import Path

BASES = ("crates", "apps", "modules", "platform", "foundation")
BASELINE_REL = "scripts/boolean-reads-baseline.json"
MIGRATIONS_RS = "crates/kasirmu-core/src/migrations.rs"
MIGRATIONS_DIR = "crates/kasirmu-core/migrations"
PG_INIT = "crates/kasirmu-core/migrations/20260813_init.pg.sql"

BOOL_COL_RE = re.compile(
    r"(^is_|^has_|^can_|^allow_|^track_|^requires_|_enabled$|_active$"
    r"|_default$|_primary$|_inclusive$|_exclusive$|^active$|^enabled$"
    r"|^pinned$|^restorable$|^dead_lettered$|^priority$|^visible$"
    r"|^hidden$|^verified$|^featured$|^mandatory$|^read_only$"
    r"|^readonly$|^locked$|^revoked$|^consent|^opt_|^subscribed$"
    r"|^tombstone)")
BOOL_TOKEN_RE = re.compile(
    r"\b(is_[a-z_]+|has_[a-z_]+|was_enabled|active|enabled|is_enabled"
    r"|is_default|is_primary|track_serial|is_inclusive|pinned"
    r"|restorable|dead_lettered|allow_negative_stock|priority)\b")
NEQ0_RE = re.compile(r"!=\s*0\b")
BOOL_GET_RE = re.compile(r"get::<_,\s*(Option<)?bool>|get::<bool>")
ROW_GET_INT_RE = re.compile(r"\b(?:row|r)\.get::<_,\s*i(?:64|32)>")
FIELD_RE = re.compile(r"^\s*([a-z_][a-z0-9_]*)\s*:")
CFG_TEST_RE = re.compile(r"#\[cfg\(test\)\]")
CHECK01_RE = re.compile(r"CHECK\s*\(\s*\"?(\w+)\"?\s+IN\s*\(\s*0\s*,\s*1\s*\)\s*\)", re.I)


def repo_root() -> Path:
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


def blank_cfg_test(src: str) -> str:
    """Blank #[cfg(test)] mod/fn bodies, preserving offsets/newlines."""
    out = list(src)
    for m in CFG_TEST_RE.finditer(src):
        brace = src.find("{", m.end())
        semi = src.find(";", m.end())
        if brace < 0 or (0 <= semi < brace):
            continue
        depth, j = 0, brace
        while j < len(src):
            if src[j] == "{":
                depth += 1
            elif src[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        for k in range(m.start(), min(j + 1, len(src))):
            if out[k] != "\n":
                out[k] = " "
    return "".join(out)


def strip_line_comment(line: str) -> str:
    stripped = line.lstrip()
    if stripped.startswith("//"):
        return ""
    return line


def _rust_corpus(root: Path):
    """Production Rust files under the scanned bases (tests exempt)."""
    files = []
    for base in BASES:
        base_dir = root / base
        if not base_dir.is_dir():
            continue
        for f in sorted(base_dir.rglob("*.rs")):
            name = f.name
            if name.endswith(("_tests.rs", "_proptests.rs")):
                continue
            if "tests" in f.parts or "benches" in f.parts:
                continue
            files.append(f)
    return files


def _is_bool_context(line: str, window: str, field_name) -> bool:
    """Whether a `!= 0` line projects a boolean (vs a count/mask/...)."""
    lhs = re.sub(r"\b\w+\s*\(", "(", line.split("!=")[0])
    bool_ctx = (
        (field_name and BOOL_TOKEN_RE.fullmatch(field_name))
        or ROW_GET_INT_RE.search(line)
        or BOOL_TOKEN_RE.search(lhs)
        or "pg_bool" in window
        or "BoolOrInt" in window
    )
    # PRAGMA table_info notnull is computed by SQLite as 0/1.
    if field_name == "not_null":
        bool_ctx = False
    return bool(bool_ctx)


def _neq0_detail(line: str, window: str, field_name) -> str:
    """Baseline detail key for one boolean `!= 0` projection site."""
    if "pg_bool" in window and not field_name:
        return "pg_bool"
    if "BoolOrInt" in window and not field_name:
        return "bool_or_int"
    if field_name:
        return field_name
    tok = BOOL_TOKEN_RE.search(line)
    return tok.group(1) if tok else "neq0"


def _record_neq0(rel, lines, i, line, findings, census):
    """Grade one `!= 0` line: finding if boolean, census count if not."""
    window = "\n".join(strip_line_comment(x)
                       for x in lines[max(0, i - 6):i + 1])
    field = FIELD_RE.match(line)
    field_name = field.group(1) if field else None
    if not _is_bool_context(line, window, field_name):
        census["neq0_nonboolean"] += 1
        return
    findings.append({"path": rel, "kind": "neq0",
                     "detail": _neq0_detail(line, window, field_name),
                     "line": i + 1})


def _scan_rust_line(rel, lines, i, raw, findings, census):
    """Grade one production Rust line for boolean-projection shapes."""
    line = strip_line_comment(raw)
    if not line.strip():
        return
    census["exact_bool_calls"] += line.count("exact_bool(")
    if re.search(r"\b(is_active|active|enabled|is_enabled|is_default"
                 r"|is_primary|track_serial|is_inclusive|pinned)"
                 r"\s*=\s*1\b", line):
        census["eq1_sql"] += 1
    if BOOL_GET_RE.search(line):
        m = re.search(r'get::<_,\s*(?:Option<)?bool>\(\s*"?(\w+)"?', line)
        detail = m.group(1) if m else "bool"
        findings.append({"path": rel, "kind": "bool-get",
                         "detail": detail, "line": i + 1})
        return
    if NEQ0_RE.search(line):
        _record_neq0(rel, lines, i, line, findings, census)


def _scan_rust_file(root: Path, f: Path, findings, census):
    rel = f.relative_to(root).as_posix()
    lines = blank_cfg_test(f.read_text(errors="ignore")).splitlines()
    for i, raw in enumerate(lines):
        _scan_rust_line(rel, lines, i, raw, findings, census)


def scan_reads(root: Path):
    """Return (findings, census) -- findings keyed for the baseline."""
    findings = []          # dicts: path, kind, detail, line
    census = {"eq1_sql": 0, "eq1_rust": 0, "neq0_nonboolean": 0,
              "exact_bool_calls": 0}
    files = _rust_corpus(root)
    if not files:
        return None, census
    for f in files:
        _scan_rust_file(root, f, findings, census)
    return findings, census


def _apply_migrations(root: Path):
    """Apply the registry's SQLite migrations to an in-memory database.

    Returns (connection, None) or (None, error message)."""
    try:
        reg = (root / MIGRATIONS_RS).read_text(errors="ignore")
    except OSError as e:
        return None, f"migration registry {MIGRATIONS_RS} unreadable: {e}"
    files = [f for f in re.findall(
        r'include_str!\("\.\./migrations/([^"]+\.sql)"\)', reg)
        if not f.endswith(".pg.sql")]
    if not files:
        return None, "no migrations parsed from registry"
    con = sqlite3.connect(":memory:")
    for name in files:
        try:
            sql = (root / MIGRATIONS_DIR / name).read_text(errors="ignore")
        except OSError as e:
            return None, f"migration {name} unreadable: {e}"
        try:
            con.executescript(sql)
        except sqlite3.Error as e:
            return None, f"migration {name} failed to apply: {e}"
    return con, None


def _sqlite_bool_columns(con):
    """Boolean-shaped columns of the final SQLite schema, keyed by
    (table, column) with type/nullability/CHECK presence."""
    cols = {}
    tables = [r[0] for r in con.execute(
        "select name from sqlite_master where type='table'"
        " and name not like 'sqlite_%'")]
    for table in tables:
        ddl = con.execute(
            "select sql from sqlite_master where type='table' and name=?",
            (table,)).fetchone()[0] or ""
        checked = {m.group(1) for m in CHECK01_RE.finditer(ddl)}
        for _cid, name, typ, notnull, dflt, _pk in con.execute(
                f'PRAGMA table_info("{table}")'):
            if not BOOL_COL_RE.search(name):
                continue
            cols[(table, name)] = {
                "table": table, "column": name, "type": typ,
                "not_null": bool(notnull), "default": dflt,
                "check": name in checked,
            }
    return cols


def _balanced_body(sql: str, start: int) -> int:
    """Index just past the `)` balancing the `(` before `start`."""
    depth, j = 1, start
    while j < len(sql) and depth:
        if sql[j] == "(":
            depth += 1
        elif sql[j] == ")":
            depth -= 1
        j += 1
    return j


def _split_top_level_commas(body: str):
    """Split a CREATE TABLE body on top-level commas: generated rebuild
    tables put many columns on one line, line-based parsing misses them."""
    parts, depth, cur = [], 0, ""
    for ch in body:
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        if ch == "," and depth == 0:
            parts.append(cur)
            cur = ""
        else:
            cur += ch
    if cur:
        parts.append(cur)
    return parts


def _pg_table_columns(table: str, body: str, pg: dict):
    """Record one PG CREATE TABLE body's boolean columns into `pg`."""
    checked = {c.group(1) for c in CHECK01_RE.finditer(body)}
    for part in _split_top_level_commas(body):
        cm = re.match(
            r"\s*\"?(\w+)\"?\s+(BIGINT|INTEGER|BOOLEAN|TEXT)\b",
            part)
        if cm and BOOL_COL_RE.search(cm.group(1)):
            pg[(table, cm.group(1))] = {
                "type": cm.group(2),
                "check": cm.group(1) in checked,
            }


def _pg_bool_columns(root: Path):
    """Boolean-shaped columns of the PG twin DDL, same keying as SQLite."""
    pg = {}
    pg_path = root / PG_INIT
    if not pg_path.is_file():
        return pg
    pg_sql = pg_path.read_text(errors="ignore")
    for m in re.finditer(
            r"CREATE TABLE IF NOT EXISTS\s+\"?(\w+)\"?\s*\(", pg_sql):
        j = _balanced_body(pg_sql, m.end())
        body = re.sub(r"--[^\n]*", "", pg_sql[m.end():j])
        _pg_table_columns(m.group(1), body, pg)
    return pg


def census_columns(root: Path):
    """Apply SQLite migrations; return {(table,col): info} + PG twin map."""
    con, err = _apply_migrations(root)
    if err:
        return None, None, err
    cols = _sqlite_bool_columns(con)
    # PG twin: same columns, same CHECK presence. Missing or empty is a
    # refusal, never a skipped parity check: an absent twin is exactly
    # the tree shape where SQLite/PG drift would go unseen.
    if not (root / PG_INIT).is_file():
        return cols, {}, (f"PG twin {PG_INIT} missing -- parity unproven,"
                          " refusing to report clean")
    pg = _pg_bool_columns(root)
    if cols and not pg:
        return cols, pg, (f"PG twin {PG_INIT} parsed no boolean columns"
                          " -- parity unproven, refusing to report clean")
    return cols, pg, None


def key_of(entry):
    return (entry["path"], entry["kind"], entry["detail"])


def validate_baseline(baseline) -> str | None:
    """Schema-check the parsed baseline; return a refusal reason or None.

    Valid JSON of the wrong shape used to reach grade() and die with an
    AttributeError/KeyError traceback -- a crash, not the documented
    exit-2 refusal, and indistinguishable in CI from a gate bug. A
    missing 'columns'/'reads' key is malformed too, not an empty
    registry: defaulting it would read a typo'd key as "nothing
    baselined". Duplicate keys are refused because grade() keys entries
    into a dict, where a duplicate would silently shadow its twin.
    """
    if not isinstance(baseline, dict):
        return f"baseline is a {type(baseline).__name__}, not an object"
    for section, required in (("columns", ("table", "column", "class")),
                              ("reads", ("path", "kind", "detail"))):
        entries = baseline.get(section)
        if not isinstance(entries, list):
            return f"baseline '{section}' is missing or not a list"
        seen = set()
        for i, entry in enumerate(entries):
            if not isinstance(entry, dict):
                return f"baseline {section}[{i}] is not an object"
            for field in required:
                if not isinstance(entry.get(field), str) \
                        or not entry[field].strip():
                    return (f"baseline {section}[{i}] has no usable"
                            f" '{field}'")
            key = tuple(entry[field] for field in required[:2]) \
                if section == "columns" else key_of(entry)
            if key in seen:
                return f"baseline {section}[{i}] duplicates {key}"
            seen.add(key)
            if section == "reads" and "count" in entry \
                    and (type(entry["count"]) is not int
                         or entry["count"] < 1):
                return (f"baseline reads[{i}] 'count' is not a positive"
                        " integer")
    return None



def _check_column_class(label, cls, info, problems):
    """Baseline class vs final-DDL CHECK presence for one column."""
    if cls == "check" and not info["check"]:
        problems.append(
            f"column {label}: baseline says CHECK present, final DDL"
            " has none -- the CHECK was dropped or never landed")
    elif cls == "pending-check" and info["check"]:
        problems.append(
            f"column {label}: CHECK landed but baseline still says"
            " pending-check -- flip it to check in the same change")
    elif cls not in ("check", "pending-check", "exempt-ordering"):
        problems.append(f"column {label}: unknown class {cls!r}")


def _check_pg_parity(label, key, cls, info, pg, problems):
    """PG twin must declare the column with the same CHECK presence."""
    # census_columns refuses a missing/empty twin, so pg is non-empty
    # here whenever cols is; a missing column is always a finding.
    pg_info = pg.get(key)
    if pg_info is None:
        problems.append(f"column {label}: missing from PG twin DDL")
    elif pg_info and cls != "exempt-ordering" \
            and pg_info["check"] != info["check"]:
        problems.append(
            f"column {label}: PG twin CHECK presence"
            f" ({pg_info['check']}) != SQLite ({info['check']})")


def _grade_column(key, info, pg, base_cols, problems):
    """Grade one censused boolean column against its baseline entry."""
    label = f"{key[0]}.{key[1]}"
    if "TEXT" in info["type"].upper() or "CHAR" in info["type"].upper():
        problems.append(
            f"column {label}: TEXT boolean-shaped column -- blanket"
            " IN (0,1) would break TEXT semantics; needs a ruling")
        return
    if not info["not_null"]:
        problems.append(
            f"column {label}: nullable boolean-shaped column --"
            " IN (0,1) admits NULL; needs a ruling on NULL semantics")
        return
    entry = base_cols.get(key)
    if entry is None:
        problems.append(
            f"column {label}: boolean column not in baseline --"
            " classify it (check / pending-check / exempt-ordering)")
        return
    cls = entry.get("class")
    _check_column_class(label, cls, info, problems)
    _check_pg_parity(label, key, cls, info, pg, problems)


def _grade_columns(cols, pg, baseline, problems):
    """Column census vs baseline, both directions (new and stale)."""
    base_cols = {}
    for entry in baseline.get("columns", []):
        base_cols[(entry["table"], entry["column"])] = entry
    for key, info in sorted(cols.items()):
        _grade_column(key, info, pg, base_cols, problems)
    for key in sorted(base_cols):
        if key not in cols:
            problems.append(
                f"column {key[0]}.{key[1]}: stale baseline entry --"
                " column no longer exists; delete the entry")


def _grade_reads(findings, baseline, problems):
    """Read sites vs baseline, both directions (shrink-only)."""
    found = {}
    for f in findings:
        found.setdefault(key_of(f), []).append(f)
    base_reads = {}
    for entry in baseline.get("reads", []):
        base_reads[key_of(entry)] = entry
    for key, sites in sorted(found.items()):
        entry = base_reads.get(key)
        if entry is None:
            lines = ", ".join(str(s["line"]) for s in sites)
            problems.append(
                f"read {key[0]} [{key[1]}:{key[2]}] line(s) {lines}:"
                " boolean projection outside the exact helper -- use"
                " exact_bool / an exact pg_bool, or record a reviewed"
                " baseline entry with a reason")
        elif int(entry.get("count", 1)) != len(sites):
            problems.append(
                f"read {key[0]} [{key[1]}:{key[2]}]: baseline count"
                f" {entry.get('count', 1)} != {len(sites)} site(s) --"
                " update the count in the same change (shrink-only)")
    for key in sorted(base_reads):
        if key not in found:
            problems.append(
                f"read {key[0]} [{key[1]}:{key[2]}]: stale baseline"
                " entry -- site fixed or moved; delete the entry")


def grade(root: Path, baseline: dict):
    problems = []
    findings, census = scan_reads(root)
    if findings is None:
        return ["REFUSED: empty Rust corpus -- gate scanned nothing"], census
    cols, pg, err = census_columns(root)
    if err:
        return [f"REFUSED: {err}"], census
    if not cols:
        return ["REFUSED: schema census found no boolean columns"], census

    _grade_columns(cols, pg, baseline, problems)
    _grade_reads(findings, baseline, problems)
    census["columns"] = len(cols)
    census["columns_check"] = sum(1 for c in cols.values() if c["check"])
    census["read_sites"] = len(findings)
    return problems, census


def list_census(root: Path):
    findings, census = scan_reads(root)
    cols, pg, err = census_columns(root)
    if findings is None and err is None:
        err = "empty Rust corpus -- gate scanned nothing"
    out = {"census": census, "error": err, "columns": [], "reads": []}
    if cols:
        for key in sorted(cols):
            info = dict(cols[key])
            info["pg"] = pg.get(key) if pg else None
            out["columns"].append(info)
    if findings:
        grouped = {}
        for f in findings:
            grouped.setdefault(key_of(f), []).append(f["line"])
        for key in sorted(grouped):
            out["reads"].append({
                "path": key[0], "kind": key[1], "detail": key[2],
                "count": len(grouped[key]), "lines": grouped[key]})
    return out


def self_test() -> int:
    """Mutation proof: planted != 0 / bool-get / new column must fail,
    exact helper and = 1 must pass, stale entries must fail."""
    failures = []

    def check(name, cond):
        print(f"  {'ok' if cond else 'FAIL'}: {name}")
        if not cond:
            failures.append(name)

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        (root / "crates/x/src").mkdir(parents=True)
        (root / "crates/kasirmu-core/src").mkdir(parents=True)
        (root / "crates/kasirmu-core/migrations").mkdir(parents=True)
        (root / "scripts").mkdir()
        (root / MIGRATIONS_RS).write_text(
            'include_str!("../migrations/0001_init.sql")\n'
            'include_str!("../migrations/0001_init.pg.sql")\n')
        (root / MIGRATIONS_DIR / "0001_init.sql").write_text(
            "CREATE TABLE t (id TEXT PRIMARY KEY,"
            " is_active INTEGER NOT NULL DEFAULT 1"
            " CHECK (is_active IN (0, 1)),"
            " priority INTEGER NOT NULL DEFAULT 0);\n")
        (root / PG_INIT).write_text(
            "CREATE TABLE IF NOT EXISTS t (\n"
            "    id TEXT PRIMARY KEY,\n"
            "    is_active BIGINT NOT NULL DEFAULT 1"
            " CHECK (is_active IN (0, 1)),\n"
            "    priority BIGINT NOT NULL DEFAULT 0\n);\n")
        baseline = {
            "columns": [
                {"table": "t", "column": "is_active", "class": "check",
                 "reason": "fixture"},
                {"table": "t", "column": "priority",
                 "class": "exempt-ordering", "reason": "fixture"},
            ],
            "reads": [],
        }
        good = root / "crates/x/src/lib.rs"
        good.write_text(
            "fn f(row: &Row) -> bool {\n"
            "    let a = exact_bool(\"is_active\", row.get(\"is_active\")?)?;\n"
            "    let n = count != 0;\n"
            "    a && n\n}\n"
            "const Q: &str = \"SELECT * FROM t WHERE is_active = 1\";\n")
        problems, _ = grade(root, baseline)
        check("exact helper + =1 + count !=0 passes", not problems)

        good.write_text(
            "fn f(row: &Row) -> bool { row.get::<_, i64>(\"is_active\")? != 0 }\n")
        problems, _ = grade(root, baseline)
        check("planted != 0 projection fails", len(problems) == 1)

        good.write_text(
            "fn f(row: &Row) -> bool { row.get::<_, bool>(\"is_active\")? }\n")
        problems, _ = grade(root, baseline)
        check("planted rusqlite bool-get fails", len(problems) == 1)

        stale = dict(baseline)
        stale["reads"] = [{"path": "crates/x/src/lib.rs", "kind": "bool-get",
                           "detail": "is_active", "count": 1,
                           "reason": "fixture"}]
        good.write_text("fn f() {}\n")
        problems, _ = grade(root, stale)
        check("stale baseline entry fails", len(problems) == 1)

        (root / MIGRATIONS_DIR / "0001_init.sql").write_text(
            "CREATE TABLE t (id TEXT PRIMARY KEY,"
            " is_active INTEGER NOT NULL DEFAULT 1"
            " CHECK (is_active IN (0, 1)),"
            " is_enabled INTEGER NOT NULL DEFAULT 1,"
            " priority INTEGER NOT NULL DEFAULT 0);\n")
        problems, _ = grade(root, baseline)
        check("new unclassified boolean column fails",
              any("is_enabled" in p for p in problems))

        (root / MIGRATIONS_DIR / "0001_init.sql").write_text(
            "CREATE TABLE t (id TEXT PRIMARY KEY,"
            " is_active INTEGER NOT NULL DEFAULT 1,"
            " priority INTEGER NOT NULL DEFAULT 0);\n")
        problems, _ = grade(root, baseline)
        check("dropped CHECK fails",
              any("CHECK" in p for p in problems))

    # main() over a fixture TREE. The grade() cases above never call
    # main(), so its shell was unpinned: deleting the PG twin passed
    # clean (parity guarded on a non-empty twin), a wrong-shaped
    # baseline and a missing migration registry died with tracebacks
    # instead of the documented exit-2 refusal, and a REFUSED grade
    # exited 1. Each case below rebuilds one clean tree and breaks
    # exactly one thing, so the refusal it names is the only one that
    # can fire.
    import contextlib
    import io

    def build_tree(root: Path) -> None:
        (root / "crates/x/src").mkdir(parents=True, exist_ok=True)
        (root / "crates/kasirmu-core/src").mkdir(parents=True,
                                                 exist_ok=True)
        (root / "crates/kasirmu-core/migrations").mkdir(parents=True,
                                                        exist_ok=True)
        (root / "scripts").mkdir(exist_ok=True)
        (root / MIGRATIONS_RS).write_text(
            'include_str!("../migrations/0001_init.sql")\n')
        (root / MIGRATIONS_DIR / "0001_init.sql").write_text(
            "CREATE TABLE t (id TEXT PRIMARY KEY,"
            " is_active INTEGER NOT NULL DEFAULT 1"
            " CHECK (is_active IN (0, 1)),"
            " priority INTEGER NOT NULL DEFAULT 0);\n")
        (root / PG_INIT).write_text(
            "CREATE TABLE IF NOT EXISTS t (\n"
            "    id TEXT PRIMARY KEY,\n"
            "    is_active BIGINT NOT NULL DEFAULT 1"
            " CHECK (is_active IN (0, 1)),\n"
            "    priority BIGINT NOT NULL DEFAULT 0\n);\n")
        (root / "crates/x/src/lib.rs").write_text("fn f() {}\n")
        (root / BASELINE_REL).write_text(json.dumps(baseline))

    def run_main(root: Path, extra=()):
        out, err = io.StringIO(), io.StringIO()
        try:
            with contextlib.redirect_stdout(out), \
                    contextlib.redirect_stderr(err):
                rc = main(["--root", str(root), *extra])
        except SystemExit as e:
            rc = e.code if isinstance(e.code, int) else 1
        return rc, out.getvalue() + err.getvalue()

    with tempfile.TemporaryDirectory() as td:
        root = Path(td)

        def tree_case(name, mutate, want_rc, want_text, extra=()):
            build_tree(root)
            if mutate:
                mutate(root)
            rc, text = run_main(root, extra)
            check(name, rc == want_rc and want_text in text)

        tree_case("main: clean fixture tree passes", None, 0,
                  "verify-boolean-reads: clean")
        tree_case(
            "main: planted bool-get exits 1",
            lambda r: (r / "crates/x/src/lib.rs").write_text(
                'fn f(row: &Row) -> bool'
                ' { row.get::<_, bool>("is_active")? }\n'),
            1, "bool-get:is_active")
        tree_case("main: deleted PG twin refuses, not clean",
                  lambda r: (r / PG_INIT).unlink(),
                  2, "PG twin")
        tree_case("main: empty PG twin refuses, not clean",
                  lambda r: (r / PG_INIT).write_text("-- nothing\n"),
                  2, "parsed no boolean columns")
        tree_case("main: missing baseline refuses",
                  lambda r: (r / BASELINE_REL).unlink(),
                  2, "unreadable baseline")
        tree_case("main: non-JSON baseline refuses",
                  lambda r: (r / BASELINE_REL).write_text("{nope"),
                  2, "unreadable baseline")
        tree_case("main: list-shaped baseline refuses, no traceback",
                  lambda r: (r / BASELINE_REL).write_text("[]"),
                  2, "malformed baseline")
        tree_case(
            "main: baseline without 'reads' refuses, not empty registry",
            lambda r: (r / BASELINE_REL).write_text(json.dumps(
                {"columns": baseline["columns"]})),
            2, "'reads' is missing")
        tree_case(
            "main: column entry missing keys refuses, no traceback",
            lambda r: (r / BASELINE_REL).write_text(json.dumps(
                {"columns": [{}], "reads": []})),
            2, "malformed baseline")
        tree_case(
            "main: duplicate column entry refuses, no silent shadow",
            lambda r: (r / BASELINE_REL).write_text(json.dumps(
                {"columns": baseline["columns"] * 2, "reads": []})),
            2, "duplicates")
        tree_case(
            "main: read entry with non-integer count refuses",
            lambda r: (r / BASELINE_REL).write_text(json.dumps(
                {"columns": baseline["columns"],
                 "reads": [{"path": "crates/x/src/lib.rs",
                            "kind": "bool-get", "detail": "is_active",
                            "count": "1"}]})),
            2, "'count' is not a positive integer")
        tree_case("main: deleted migration registry refuses",
                  lambda r: (r / MIGRATIONS_RS).unlink(),
                  2, "migration registry")
        tree_case("main: deleted migration SQL refuses",
                  lambda r: (r / MIGRATIONS_DIR
                             / "0001_init.sql").unlink(),
                  2, "migration 0001_init.sql unreadable")
        tree_case("main: unknown flag refuses",
                  None, 2, "unrecognized arguments",
                  extra=("--bogus",))
        tree_case("main: --list on clean tree exits 0",
                  None, 0, '"is_active"', extra=("--list",))
        tree_case("main: --list with deleted PG twin exits 2",
                  lambda r: (r / PG_INIT).unlink(),
                  2, "PG twin", extra=("--list",))

    # Empty corpus: no Rust at all, baseline supplied from outside the
    # root so the refusal under test is the corpus, not the baseline.
    with tempfile.TemporaryDirectory() as td:
        root = Path(td)
        external = root / "baseline.json"
        external.write_text(json.dumps({"columns": [], "reads": []}))
        rc, text = run_main(root, ("--baseline", str(external)))
        check("main: empty corpus refuses exit 2, not finding exit 1",
              rc == 2 and "empty Rust corpus" in text)

    if failures:
        print(f"verify-boolean-reads self-test: {len(failures)} FAIL")
        return 1
    print("verify-boolean-reads self-test: all mutations killed")
    return 0


def main(argv=None) -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--root", type=Path, default=None)
    ap.add_argument("--baseline", type=Path, default=None)
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    root = (args.root or repo_root()).resolve()
    if args.list:
        listing = list_census(root)
        print(json.dumps(listing, indent=1, sort_keys=True))
        return 2 if listing["error"] else 0
    baseline_path = args.baseline or (root / BASELINE_REL)
    try:
        baseline = json.loads(baseline_path.read_text())
    except (OSError, json.JSONDecodeError) as e:
        print(f"verify-boolean-reads: REFUSED: unreadable baseline"
              f" {baseline_path}: {e}")
        return 2
    malformed = validate_baseline(baseline)
    if malformed:
        print(f"verify-boolean-reads: REFUSED: malformed baseline"
              f" {baseline_path}: {malformed}")
        return 2
    problems, census = grade(root, baseline)
    if problems:
        print(f"verify-boolean-reads: {len(problems)} finding(s)")
        for p in problems:
            print(f"  - {p}")
        # A REFUSED problem means the gate could not read what it
        # polices (empty corpus, unreadable registry/twin) -- the
        # documented exit 2, not a finding's exit 1.
        return 2 if all(p.startswith("REFUSED:") for p in problems) else 1
    print("verify-boolean-reads: clean"
          f" ({census.get('columns', 0)} boolean columns,"
          f" {census.get('columns_check', 0)} with CHECK,"
          f" {census.get('read_sites', 0)} baselined read sites,"
          f" {census.get('exact_bool_calls', 0)} exact_bool calls)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
