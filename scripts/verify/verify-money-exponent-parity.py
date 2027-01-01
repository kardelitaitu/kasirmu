#!/usr/bin/env python3
"""Money minor-unit exponent parity: the Rust map, the TypeScript map, and the seeds.

`foundation::money::Currency::minor_unit_exponent` is the authority for how many
decimal places a currency has, and its own doc comment names the two copies that
must stay in sync with it -- `ui/src/types/domain.ts`'s `MINOR_UNIT_EXPONENT`
(plus its `?? 2` default) and the SQL seeds in the migrations and `kasirmu-cli`'s
`init-db`. Until this checker existed, "must stay in sync" was a sentence with no
gate behind it: `verify-no-hardcoded-money-format.py` polices *formatting* call
sites, not the exponent value, so a currency added on one side and forgotten on
the other would render 100x or 1000x wrong with every gate green.

What is graded, all of it falsifiable:

  1. The Rust map and the TypeScript map agree for every currency either side
     names, judged by each side's own DEFAULT as well -- a currency present in
     Rust and absent from TypeScript is graded at Rust's exponent against
     TypeScript's default of 2, which is the value the UI would actually use.
  2. Every currency the SQL seeds insert carries the exponent the Rust map says
     it has. Two seed files are read (the SQLite migration and the PG replica it
     generates) plus the CLI's `INSERT OR IGNORE INTO currencies` block.
  3. The maps are not EMPTY. A parser that stopped matching would otherwise
     report perfect agreement between nothing and nothing -- the vacuity failure
     this repository records in several checkers.

Exit 0 = every side agrees; 1 = at least one finding; 2 = a file or a required
parse is missing (refused, never silently clean).

    python3 scripts/verify/verify-money-exponent-parity.py
    python3 scripts/verify/verify-money-exponent-parity.py --self-test
"""

from __future__ import annotations

import argparse
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]

RUST_MAP = "foundation/src/money.rs"
TS_MAP = "ui/src/types/domain.ts"
SQL_SEEDS = (
    "crates/kasirmu-core/migrations/20260813_init.sql",
    "crates/kasirmu-core/migrations/20260813_init.pg.sql",
)
CLI_SEED = "crates/kasirmu-cli/src/commands/db.rs"

# A parser that matched fewer than this is refused rather than trusted: 7
# zero-exponent currencies plus 5 three-exponent ones are live today, and the
# seeds carry 39.
MIN_RUST = 8
MIN_SQL_ROWS = 20


def parse_rust(text: str) -> tuple[dict[str, int], int]:
    """The exponent map from `Currency::minor_unit_exponent`, and its default."""
    m = re.search(r"fn minor_unit_exponent\(&self\)[^{]*\{(.*?)\n    \}", text, re.S)
    if not m:
        raise ValueError("minor_unit_exponent body not found")
    body = m.group(1)
    out: dict[str, int] = {}
    default = None
    # ONE code is a valid arm (`b"KWD" => 3`), so the group is one-or-more codes
    # joined by `|`, not `(code.)+code` -- the first version required a pipe and
    # silently skipped every single-code arm, which the self-test caught.
    for arm in re.finditer(r'(b"[A-Z]{3}"(?:\s*\|\s*b"[A-Z]{3}")*)\s*=>\s*(\d+)', body):
        exp = int(arm.group(2))
        for code in re.findall(r"b\"([A-Z]{3})\"", arm.group(1)):
            # A code named by two arms is graded by the FIRST arm at runtime
            # (the later arm is unreachable), so a disagreeing duplicate must
            # be refused like disagreeing seed rows in parse_sql: taking the
            # last arm here would grade a value the Rust map never returns,
            # and a UI/seed updated to that value would pass while the Rust
            # side still renders at the first arm's exponent.
            if code in out and out[code] != exp:
                raise ValueError(
                    f"rust map arms disagree for {code}: {out[code]} vs {exp} "
                    "(the first arm is the one that runs)"
                )
            out.setdefault(code, exp)
    tail = re.search(r"(?m)^\s*_\s*=>\s*(\d+)", body)
    if tail:
        default = int(tail.group(1))
    if default is None:
        raise ValueError("the map has no `_ =>` default arm")
    return out, default


def parse_ts(text: str) -> tuple[dict[str, int], int]:
    """The `MINOR_UNIT_EXPONENT` object and the `?? N` fallback beside it."""
    m = re.search(r"MINOR_UNIT_EXPONENT:[^=]*=\s*\{(.*?)\n\s*\};", text, re.S)
    if not m:
        raise ValueError("MINOR_UNIT_EXPONENT object not found")
    # Grade every entry the object actually carries, and refuse the rest of
    # its text rather than skip it. A quoted key (`"USD": 0`) is the same
    # entry at runtime but the old bare-key pattern never matched it, so the
    # currency graded at the `?? 2` default and a wrong exponent passed; an
    # expression value (`USD: 2 - 2`) graded at its first number. Entries are
    # therefore matched with optional quotes, comments are stripped, and any
    # residue (spread, computed key, expression, lowercase dead key) refuses:
    # an entry this parser cannot grade is not an entry that agrees.
    body = re.sub(r"/\*.*?\*/|//[^\n]*", "", m.group(1), flags=re.S)
    entry_re = re.compile(r'(?:"([A-Z]{3})"|' + "'([A-Z]{3})'" + r'|([A-Z]{3}))\s*:\s*(\d+)')
    out = {}
    for match in entry_re.finditer(body):
        code = match.group(1) or match.group(2) or match.group(3)
        out[code] = int(match.group(4))
    residue = entry_re.sub("", body).replace(",", "").strip()
    if residue:
        raise ValueError(
            "MINOR_UNIT_EXPONENT carries text this parser cannot grade: %r "
            "(an ungraded entry must not read as agreement)" % residue[:80]
        )
    fallback = re.search(r"MINOR_UNIT_EXPONENT\[[^\]]+\]\s*\?\?\s*(\d+)", text)
    if not fallback:
        raise ValueError("the `?? N` origin fallback was not found")
    return out, int(fallback.group(1))


# The name may carry SQL's doubled-quote escape (`'Cote d''Ivoire'`): with a
# plain `[^']*` the whole row failed to match and its exponent was never
# graded, so a wrong seed for such a currency passed unseen.
ROW_RE = re.compile(r"\('([A-Z]{3})',\s*'\d{3}',\s*'(?:[^']|'')*',\s*(\d+),")


def parse_sql(text: str) -> dict[str, int]:
    """`('<CODE>', '<numeric>', '<name>', <exponent>, ...)` rows, first wins."""
    out: dict[str, int] = {}
    for code, exp in ROW_RE.findall(text):
        out.setdefault(code, int(exp))
    for code, exp in ROW_RE.findall(text):
        if out[code] != int(exp):
            raise ValueError(f"seed rows disagree for {code}: {out[code]} vs {exp}")
    return out


def compare(
    rust: dict[str, int],
    rust_default: int,
    ts: dict[str, int],
    ts_default: int,
    sql: dict[str, int],
) -> list[str]:
    """Every disagreement between the three copies, as human-readable lines."""
    findings: list[str] = []
    if rust_default != ts_default:
        findings.append(
            "default differs: rust falls back to %d, the UI to %d -- every currency "
            "missing from one side is rendered at the other's default" % (rust_default, ts_default)
        )
    for code in sorted(set(rust) | set(ts)):
        r = rust.get(code, rust_default)
        t = ts.get(code, ts_default)
        if r != t:
            findings.append(
                "%s: rust says exponent %d, ui/src/types/domain.ts implies %d" % (code, r, t)
            )
    for code in sorted(sql):
        r = rust.get(code, rust_default)
        if sql[code] != r:
            findings.append(
                "%s: the SQL seed says exponent %d, the rust map says %d" % (code, sql[code], r)
            )
    return findings


def _read(rel: str) -> str:
    path = ROOT / rel
    if not path.is_file():
        raise SystemExit(f"money-exponent-parity: missing file {rel} (refused, not clean)")
    return path.read_text(encoding="utf-8")


def load() -> tuple[dict[str, int], int, dict[str, int], int, dict[str, int]]:
    rust, rust_default = parse_rust(_read(RUST_MAP))
    ts, ts_default = parse_ts(_read(TS_MAP))
    sql: dict[str, int] = {}
    for rel in (*SQL_SEEDS, CLI_SEED):
        for code, exp in parse_sql(_read(rel)).items():
            if code in sql and sql[code] != exp:
                raise SystemExit(
                    f"money-exponent-parity: {code} is seeded with both {sql[code]} and {exp}"
                )
            sql.setdefault(code, exp)
    if len(rust) < MIN_RUST:
        raise SystemExit(
            "money-exponent-parity: the rust map parsed %d currency(ies), below the %d a live "
            "map has -- a parser that stopped matching must not read as agreement" % (len(rust), MIN_RUST)
        )
    if len(sql) < MIN_SQL_ROWS:
        raise SystemExit(
            "money-exponent-parity: the seeds parsed %d row(s), below the %d a live seed has -- "
            "refused rather than silently clean" % (len(sql), MIN_SQL_ROWS)
        )
    if not ts:
        raise SystemExit("money-exponent-parity: the TypeScript map parsed empty -- refused")
    return rust, rust_default, ts, ts_default, sql


SELF_TEST_CASES = (
    (
        "three copies that agree",
        ({"IDR": 0, "USD": 2, "KWD": 3}, 2, {"IDR": 0, "KWD": 3}, 2, {"USD": 2, "IDR": 0}),
        [],
    ),
    (
        "the UI gives IDR two decimals",
        ({"IDR": 0, "USD": 2}, 2, {"IDR": 2}, 2, {}),
        ["IDR: rust says exponent 0, ui/src/types/domain.ts implies 2"],
    ),
    (
        "a currency names the zero exponent on one side only",
        ({"IDR": 0, "USD": 2}, 2, {"USD": 2}, 2, {}),
        ["IDR: rust says exponent 0, ui/src/types/domain.ts implies 2"],
    ),
    (
        "a seed row disagrees with the map",
        ({"IDR": 0}, 2, {"IDR": 0}, 2, {"IDR": 2}),
        ["IDR: the SQL seed says exponent 2, the rust map says 0"],
    ),
    (
        "the two files pick different defaults",
        ({"USD": 2}, 2, {"USD": 2}, 3, {}),
        None,  # any finding will do; the default line is asserted by name below
    ),
)


def self_test() -> int:
    bad = []
    for name, args, expected in SELF_TEST_CASES:
        got = compare(*args)
        if expected is None:
            if not any("default differs" in line for line in got):
                bad.append("  %s: expected a default-differs finding, got %r" % (name, got))
        elif got != expected:
            bad.append("  %s: expected %r, compare returned %r" % (name, expected, got))
    # The parsers, driven by fixture text rather than the live tree, so a source
    # file that moves cannot turn the self-test green by finding nothing.
    rust_fixture = """
    pub fn minor_unit_exponent(&self) -> u32 {
        match &self.0 {
            b"IDR" | b"JPY" => 0,
            b"KWD" => 3,
            _ => 2,
        }
    }
    """
    try:
        got = parse_rust(rust_fixture)
        if got != ({"IDR": 0, "JPY": 0, "KWD": 3}, 2):
            bad.append("  rust parser: expected the fixture map, got %r" % (got,))
    except ValueError as exc:
        bad.append("  rust parser: refused a valid fixture (%s)" % exc)
    try:
        parse_rust("fn other() {}")
        bad.append("  rust parser: a body-less fixture must be refused, not parsed empty")
    except ValueError:
        pass
    # A code in two arms: the first arm runs and the second is unreachable, so
    # a disagreeing duplicate graded at the last arm would pass a UI/seed
    # updated to a value the Rust map never returns. Refused, like disagreeing
    # seed rows below; an agreeing duplicate still parses at the first value.
    dup_fixture = """
    pub fn minor_unit_exponent(&self) -> u32 {
        match &self.0 {
            b"IDR" => 0,
            b"IDR" => 2,
            _ => 2,
        }
    }
    """
    try:
        parse_rust(dup_fixture)
        bad.append("  rust parser: disagreeing duplicate arms for one code must be refused")
    except ValueError:
        pass
    try:
        got = parse_rust(dup_fixture.replace('b"IDR" => 2', 'b"IDR" => 0'))
        if got != ({"IDR": 0}, 2):
            bad.append("  rust parser: agreeing duplicate arms parse at the first value, got %r" % (got,))
    except ValueError as exc:
        bad.append("  rust parser: refused agreeing duplicate arms (%s)" % exc)
    ts_fixture = """
    export const MINOR_UNIT_EXPONENT: Record<string, number> = {
      IDR: 0, KWD: 3,
    };
    export const minorUnitExponent = (currency: string): number =>
      MINOR_UNIT_EXPONENT[currency] ?? 2;
    """
    try:
        got = parse_ts(ts_fixture)
        if got != ({"IDR": 0, "KWD": 3}, 2):
            bad.append("  ts parser: expected the fixture map, got %r" % (got,))
    except ValueError as exc:
        bad.append("  ts parser: refused a valid fixture (%s)" % exc)
    try:
        got = parse_sql("    ('IDR', '360', 'Indonesian Rupiah', 0, 'Rp'),\n")
        if got != {"IDR": 0}:
            bad.append("  sql parser: expected {IDR: 0}, got %r" % (got,))
    except ValueError as exc:
        bad.append("  sql parser: refused a valid fixture (%s)" % exc)
    try:
        parse_sql("    ('IDR', '360', 'Rupiah', 0, 'Rp'),\n    ('IDR', '360', 'Rupiah', 2, 'Rp'),\n")
        bad.append("  sql parser: two disagreeing rows for one code must be refused")
    except ValueError:
        pass
    # Entries the old parsers silently skipped or misread. A quoted TS key
    # is a live entry: graded, so a quoted USD at 0 against the rust default
    # of 2 is drift, not absence. An expression value and a spread carry
    # exponents this parser cannot grade and must refuse, not grade at the
    # first number or skip. A seed name with SQL's doubled-quote escape is
    # a live row and must be graded like any other.
    try:
        got = parse_ts(ts_fixture.replace("IDR: 0, KWD: 3,", 'IDR: 0, "USD": 0,'))
        if got != ({"IDR": 0, "USD": 0}, 2):
            bad.append("  ts parser: a quoted key must be graded, got %r" % (got,))
        elif not compare({"IDR": 0}, 2, got[0], got[1], {}):
            bad.append("  ts parser: quoted USD at 0 must drift from the rust default")
    except ValueError as exc:
        bad.append("  ts parser: refused a quoted key (%s)" % exc)
    for label, fixture in (
        ("an expression value", ts_fixture.replace("KWD: 3,", "USD: 2 - 2,")),
        ("a spread entry", ts_fixture.replace("KWD: 3,", "...EXTRA,")),
    ):
        try:
            parse_ts(fixture)
            bad.append("  ts parser: %s must be refused, not graded or skipped" % label)
        except ValueError:
            pass
    try:
        got = parse_sql("    ('XOF', '952', 'Cote d''Ivoire', 0, 'F'),\n")
        if got != {"XOF": 0}:
            bad.append("  sql parser: a doubled-quote name row must be graded, got %r" % (got,))
    except ValueError as exc:
        bad.append("  sql parser: refused a doubled-quote name row (%s)" % exc)
    # The loader and main() over a fixture TREE. The compare/parser cases above
    # never call load(), so its refusals -- the non-empty claim in the module
    # docstring (point 3), the cross-file seed agreement, the missing-file
    # refusal -- and main()'s drift exit code were unpinned: gutting all five
    # (vacuity guards to `if False`, seed disagreement to first-wins, drift
    # return 1 to 0) left this self-test green, measured 2026-12-29. Each case
    # below starts from one clean tree and breaks exactly one thing, so the
    # refusal it names is the only one that can fire.
    import contextlib
    import io
    import os
    import tempfile

    rust_codes = {"IDR": 0, "JPY": 0, "KRW": 0, "VND": 0, "CLP": 0,
                  "KWD": 3, "BHD": 3, "OMR": 3}  # exactly MIN_RUST entries
    seed_codes = dict(rust_codes, **{c: 2 for c in (
        "USD", "EUR", "GBP", "AUD", "SGD", "MYR",
        "THB", "PHP", "CNY", "HKD", "NZD", "CAD")})  # 20 rows = MIN_SQL_ROWS

    def rust_text(codes):
        arms = "".join('            b"%s" => %d,\n' % kv for kv in sorted(codes.items()))
        return ("    pub fn minor_unit_exponent(&self) -> u32 {\n"
                "        match &self.0 {\n" + arms +
                "            _ => 2,\n        }\n    }\n")

    def ts_text(codes):
        entries = "".join("  %s: %d,\n" % kv for kv in sorted(codes.items()))
        return ("export const MINOR_UNIT_EXPONENT: Record<string, number> = {\n"
                + entries + "};\n"
                "export const minorUnitExponent = (currency: string): number =>\n"
                "  MINOR_UNIT_EXPONENT[currency] ?? 2;\n")

    def sql_text(codes):
        return "".join("    ('%s', '000', 'Fixture', %d, 'F'),\n" % kv
                       for kv in sorted(codes.items()))

    def clean_tree(root):
        files = {RUST_MAP: rust_text(rust_codes), TS_MAP: ts_text(rust_codes),
                 SQL_SEEDS[0]: sql_text(seed_codes), SQL_SEEDS[1]: sql_text(seed_codes),
                 CLI_SEED: sql_text({"IDR": 0})}
        for rel, content in files.items():
            path = root / rel
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(content, encoding="utf-8")
        return files

    def run_main(root):
        """main([]) against the fixture tree: (rc, output); SystemExit is a refusal."""
        global ROOT
        saved, ROOT = ROOT, root
        out = io.StringIO()
        try:
            with contextlib.redirect_stdout(out):
                return main([]), out.getvalue()
        except SystemExit as exc:
            return "refused", str(exc)
        finally:
            ROOT = saved

    # Fixtures go under TMPDIR/TMP/TEMP when set (the repo fixture_root
    # convention), else the system default.
    fixture_dir = next((os.environ[k] for k in ("TMPDIR", "TMP", "TEMP")
                        if os.environ.get(k)), None)
    tree_cases = 0
    with tempfile.TemporaryDirectory(dir=fixture_dir) as td:
        root = pathlib.Path(td)

        def tree_case(name, mutate, want_rc, want_text):
            nonlocal tree_cases
            tree_cases += 1
            clean_tree(root)
            if mutate:
                mutate(root)
            rc, text = run_main(root)
            if rc != want_rc or want_text not in text:
                bad.append("  %s: expected rc %r naming %r, got rc %r, %r"
                           % (name, want_rc, want_text, rc, text[-160:]))

        def rewrite(rel, content):
            return lambda r: (r / rel).write_text(content, encoding="utf-8")

        tree_case("a clean fixture tree passes", None, 0,
                  "OK: the rust map, the UI map and every SQL seed agree")
        drifted = dict(rust_codes, IDR=2)
        tree_case("a drifted UI exponent exits 1, not 0",
                  rewrite(TS_MAP, ts_text(drifted)), 1,
                  "DRIFT IDR: rust says exponent 0")
        tree_case("a rust map below MIN_RUST is refused, not agreement",
                  rewrite(RUST_MAP, rust_text({"IDR": 0, "KWD": 3})), "refused",
                  "the rust map parsed 2 currency(ies)")
        tree_case("seeds below MIN_SQL_ROWS are refused, not clean",
                  lambda r: [rewrite(rel, sql_text({"IDR": 0}))(r)
                             for rel in (*SQL_SEEDS, CLI_SEED)], "refused",
                  "the seeds parsed 1 row(s)")
        tree_case("an empty TypeScript map is refused",
                  rewrite(TS_MAP, ts_text({})), "refused",
                  "the TypeScript map parsed empty")
        tree_case("seed files disagreeing with each other are refused",
                  rewrite(SQL_SEEDS[1], sql_text(dict(seed_codes, IDR=2))),
                  "refused", "IDR is seeded with both 0 and 2")
        tree_case("a missing seed file is refused, not skipped",
                  lambda r: (r / CLI_SEED).unlink(), "refused",
                  "missing file " + CLI_SEED)
    # Parser refusals the fixture cases above do not reach.
    for name, fn, fixture in (
        ("ts parser: no MINOR_UNIT_EXPONENT object must be refused",
         parse_ts, "export const other = {};\n"),
        ("ts parser: no `?? N` fallback must be refused",
         parse_ts, ts_text({"IDR": 0}).split("export const minorUnitExponent")[0]),
        ("rust parser: no `_ =>` default arm must be refused",
         parse_rust, rust_text({"IDR": 0}).replace("            _ => 2,\n", "")),
    ):
        try:
            fn(fixture)
            bad.append("  " + name)
        except ValueError:
            pass
    if bad:
        sys.stderr.write("SELF-TEST WRONG:\n\n" + "\n".join(bad) + "\n")
        return 2
    print("SELF-TEST OK (%d compare case(s) + 14 parser case(s) + %d fixture-tree "
          "case(s), live tree untouched)" % (len(SELF_TEST_CASES), tree_cases))
    return 0


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)
    if args.self_test:
        return self_test()
    rust, rust_default, ts, ts_default, sql = load()
    findings = compare(rust, rust_default, ts, ts_default, sql)
    print(
        "verify-money-exponent-parity: %d rust entr(ies) + default %d, %d ui entr(ies) + default %d, "
        "%d seeded currency(ies)" % (len(rust), rust_default, len(ts), ts_default, len(sql))
    )
    if findings:
        for line in findings:
            print("  DRIFT %s" % line)
        print(
            "DRIFT: %d disagreement(s). A currency whose exponent disagrees is rendered at the wrong "
            "scale -- 100x for a two-decimal currency read as zero-decimal, 10x for a three-decimal "
            "one read as two." % len(findings)
        )
        return 1
    print("OK: the rust map, the UI map and every SQL seed agree")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
