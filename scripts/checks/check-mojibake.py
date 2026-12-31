#!/usr/bin/env python3
"""check-mojibake.py -- fail on double-encoded UTF-8 anywhere in the working set.

WHY THIS EXISTS
===============
Measured 2026-12-10, before repair: crates/kasirmu-hal/src/transport/bt_android.rs
held 6 em dashes and 2 arrows rendered as the CP1252 reading of their own UTF-8 bytes
(the byte trio E2 80 94 read as three Latin-1-looking characters), and
platform/core/src/settings/tests.rs held 34 em dashes + 2 arrows + 421 box-drawing runs
across 28 comment lines. The repair (67400333c) added a per-crate Rust detector to each
of those two crates (crates/kasirmu-hal/src/mojibake_tests.rs,
platform/core/src/mojibake_tests.rs, each wired from its lib.rs) and named the remaining
surface in the same record: scripts/, ui/, docs/ and website/ have no equivalent guard --
"a repo-wide --self-test script is the right shape but needs a scripts/check.sh +
dev-ci.yml runner". This file is that arm, so the rest of the tree is graded too. The tool
that wrote those bytes through a non-UTF-8 pipe was never identified, so nothing else
stops the next file arriving the same way.

THE RULE, DERIVED NOT TABULATED
===============================
A run of two or more characters, each of which is what CP1252 renders for a byte >= 0x80,
whose CP1252 bytes spell VALID UTF-8, is double-encoded text by construction. All three
shapes above fall out of that rule; the first Rust detector used a two-row table and the
file it was written for held three shapes, which is why this one derives. A SINGLE
mangled character is NOT a finding -- a lone a-circumflex is ordinary Portuguese -- and
the same floor is what both per-crate detectors use.

WHAT IT ALSO CHECKS
===================
  * OPAQUE files: named binary-ish files that are not UTF-8 text, each with a reason. An
    entry whose file now decodes as UTF-8 fails as STALE-OPAQUE, so the list cannot
    outlive its reason.
  * A file that is neither UTF-8 nor OPAQUE is a finding (NOT-UTF-8): the gate cannot
    grade what it cannot decode, and "cannot grade" must not read as clean.
  * The one-line marker "mojibake-ok: <reason>" suppresses that line's runs -- for a
    fixture or a record that must quote the defect literally. It counts only inside a
    comment (#, //, /*, <!-- or *), so prose that NAMES the marker is not read as a
    stale marker. A marker with no reason (NO-REASON), or on a line with nothing to
    suppress (STALE-MARKER), is itself a finding, and the summary prints every
    suppression so it cannot grow unseen.
  * --strict counts suppressions as findings.

WHY THE FILE LIST IS THE WORKING SET
====================================
git ls-files --cached --others --exclude-standard -- tracked files plus new ones,
.gitignore-aware, so node_modules/ and target/ cannot flood the scan and a new file is
graded before it is committed. A tree with no .git (the fixture ladder) is walked instead.

THE FLOOR (the GI-7 lesson)
===========================
A gate that read nothing reports clean, so a scan over fewer than --min-files
(default 1000) files REFUSES with exit 2 instead of passing. Measured 2026-12-10 on this
tree: 5656 files listed, 5475 decoded as text, 1 opaque (ui/logo-kasirmu-illustrator.ai),
0 findings.

THIS FILE IS ASCII-ONLY ON PURPOSE
==================================
It detects mangled bytes, so it must not contain any: every fixture character the
self-test needs is built with chr()/bytes() from its codepoint, and the source itself is
7-bit clean. A gate that flagged itself would be the joke it cannot afford.

EXIT CODES
    0  clean (suppressions, if any, are printed and counted)
    1  findings: mojibake, a stale/empty marker, a non-UTF-8 file, or --strict suppressions
    2  REFUSED: the file list could not be read, or it was smaller than the floor

Usage, from the repo root:

    python3 scripts/checks/check-mojibake.py
    python3 scripts/checks/check-mojibake.py --file ui/src/App.tsx
    python3 scripts/checks/check-mojibake.py --strict
    python3 scripts/checks/check-mojibake.py --self-test
"""
from __future__ import annotations

import argparse
import contextlib
import io
import re
import subprocess
import sys
import tempfile
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]

#: The one-line suppression marker. It counts only inside a COMMENT (after #, //,
#: /*, <!-- or *), so prose that names the marker -- a docstring, a help string, a
#: record explaining it -- is not read as a stale marker. It must carry a reason.
MARKER = "mojibake-ok:"
MARKER_RE = re.compile(r"(?:<!--|//|/\*|#|\*)\s*" + MARKER)

#: A verdict over fewer files than this is refused (GI-7: a gate that read nothing
#: reports clean). Measured 2026-12-10: the tree lists 5656 files, 5475 of them text.
DEFAULT_MIN_FILES = 1000

#: Bytes inspected for a NUL, the cheap binary tell.
BINARY_SNIFF = 8192

NL = chr(10)
NUL = bytes(1)

#: CP1252 byte for every character CP1252 can produce. Built by DECODING all 256 bytes
#: rather than by charmap-encoding, because some bytes (0x81, 0x8D, 0x8F, 0x90, 0x9D)
#: decode to C1 controls that CP1252 refuses to encode back -- and 0x9D is part of the
#: em dash mangling, so the encode direction would lose a byte the rule needs.
CP1252_BYTE: dict = {}
for _byte in range(256):
    try:
        CP1252_BYTE[bytes([_byte]).decode("cp1252")] = _byte
    except UnicodeDecodeError:  # pragma: no cover - the codec defines all 256
        pass

#: The high half: the characters a mangled byte becomes.
HIGH = {ch: b for ch, b in CP1252_BYTE.items() if b >= 0x80}

#: Files that are legitimately not UTF-8 text, so the gate is blind to them. An entry
#: whose file starts decoding as UTF-8 fails as STALE-OPAQUE. The set below
#: is the whole allowance: fourteen deliberate binary fuzz seeds plus the
#: Illustrator source document.
OPAQUE = {
    "tools/fuzz/corpus/cart_deser/invalid-utf8-sku": (
        "fuzz corpus seed: deliberate invalid-UTF-8 input in a cart SKU for the "
        "cart deserializer (cart_deser oracle)"
    ),
    "tools/fuzz/corpus/cart_deser/valid-invalid-utf8-unknown-field": (
        "fuzz corpus seed: deliberate invalid-UTF-8 input in an unknown cart "
        "field for the cart deserializer (cart_deser oracle)"
    ),
    "tools/fuzz/corpus/kasirpkg_import/unknown-arm-invalid-utf8": (
        "fuzz corpus seed: deliberate invalid-UTF-8 input in an unknown "
        "kasirpkg arm for the import oracle (kasirpkg_import)"
    ),
    "tools/fuzz/corpus/kasirpkg_parse/zip-magic-junk": (
        "fuzz corpus seed: deliberate binary junk for the kasirpkg parser"
    ),
    "tools/fuzz/corpus/lua_sandbox/load-invalid-utf8-comment": (
        "fuzz corpus seed: deliberate invalid-UTF-8 input in a Lua comment for "
        "the lua sandbox loader (lua_sandbox load oracle)"
    ),
    "tools/fuzz/corpus/money_parse/short-15": (
        "fuzz corpus seed: deliberate binary input for the money parser"
    ),
    "tools/fuzz/corpus/percentage_parse/money-exact-max": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/percentage_parse/money-max": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/percentage_parse/money-neg-199": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/percentage_parse/money-neg100-33pct": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/percentage_parse/money-neg-one": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/percentage_parse/pct-255": (
        "fuzz corpus seed: deliberate binary input for the percentage parser"
    ),
    "tools/fuzz/corpus/sku_parse/invalid-utf8": (
        "fuzz corpus seed: deliberate invalid-UTF-8 boundary input for the "
        "SKU parser (sku_parse oracle)"
    ),
    "tools/fuzz/corpus/sync_conflict/stock-float-drift": (
        "fuzz corpus seed: deliberate binary input for the sync conflict parser"
    ),
    "ui/logo-kasirmu-illustrator.ai": (
        "Adobe Illustrator document (PostScript-ish bytes, not source text); "
        "opaque since 2026-12-10"
    ),
}


def cp(*codepoints):
    """The characters CP1252 would show for these byte values, in order."""
    return "".join(chr(point) for point in codepoints)


#: The three shapes the repair measured, rebuilt from their codepoints so this file
#: stays 7-bit clean; each is the CP1252 reading of a real character's UTF-8 bytes.
EM_DASH_MOJIBAKE = cp(0xE2, 0x20AC, 0x201D)
ARROW_MOJIBAKE = cp(0xE2, 0x2020, 0x2019)
BOX_MOJIBAKE = cp(0xE2, 0x201D, 0x20AC)


def find_spans(line):
    """Yield (start, end) for every run of 2+ characters CP1252 could have produced."""
    start = None
    for index, char in enumerate(line):
        if char in HIGH:
            if start is None:
                start = index
        else:
            if start is not None and index - start >= 2:
                yield start, index
            start = None
    if start is not None and len(line) - start >= 2:
        yield start, len(line)


def decode_run(segment):
    """The text a mangled run really is, or None when the bytes are not valid UTF-8."""
    try:
        return bytes(HIGH[char] for char in segment).decode("utf-8")
    except (UnicodeDecodeError, KeyError):
        return None


def scan_text(text):
    """Findings and suppressions for one decoded file body."""
    findings, suppressed = [], []
    for lineno, line in enumerate(text.splitlines(), 1):
        decodable = []
        for start, end in find_spans(line):
            segment = line[start:end]
            decoded = decode_run(segment)
            if decoded is not None:
                decodable.append((start + 1, segment, decoded))
        match = MARKER_RE.search(line)
        if match is not None:
            reason = line[match.end():].strip()
            if not reason:
                findings.append(("NO-REASON", lineno, 0,
                                 "mojibake-ok: marker carries no reason"))
            elif decodable:
                for col, segment, decoded in decodable:
                    suppressed.append((lineno, col, segment, decoded))
            else:
                findings.append(("STALE-MARKER", lineno, 0,
                                 "mojibake-ok: marker suppresses nothing on this line"))
        else:
            for col, segment, decoded in decodable:
                findings.append(("MOJIBAKE", lineno, col,
                                 repr(segment) + " -> " + repr(decoded)))
    return findings, suppressed


def scan_file(path, rel, opaque):
    """(findings, suppressions, status) for one file; status names why it was skipped."""
    if rel in opaque:
        try:
            path.read_bytes().decode("utf-8")
        except UnicodeDecodeError:
            return [], [], "opaque"
        return ([("STALE-OPAQUE", 0, 0,
                  rel + " now decodes as UTF-8; drop its OPAQUE entry")], [], "opaque")
    raw = path.read_bytes()
    if NUL in raw[:BINARY_SNIFF]:
        return [], [], "binary"
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as exc:
        line = raw.count(NL.encode(), 0, exc.start) + 1
        return ([("NOT-UTF-8", line, 0,
                  "byte " + str(exc.start) + " is not UTF-8; add an OPAQUE entry with "
                  "a reason if that is deliberate")], [], "text")
    findings, suppressed = scan_text(text)
    return findings, suppressed, "text"


def collect_files(root):
    """The working set under root, or None when git could not list it."""
    if (root / ".git").exists():
        proc = subprocess.run(
            ["git", "-C", str(root), "ls-files", "--cached", "--others",
             "--exclude-standard", "-z"],
            capture_output=True, check=False)
        if proc.returncode != 0:
            return None
        names = [n for n in proc.stdout.decode("utf-8", "surrogateescape").split(chr(0)) if n]
        return sorted({root / n for n in names}, key=lambda p: p.as_posix())
    return sorted((p for p in root.rglob("*") if p.is_file() and ".git" not in p.parts),
                  key=lambda p: p.as_posix())


def relpath(path, root):
    try:
        return path.resolve().relative_to(root.resolve()).as_posix()
    except ValueError:
        return path.as_posix()


def report(findings, suppressed, scanned, opaque_count, binary_count, strict):
    for label, lineno, col, detail in findings:
        if lineno:
            print(f"{label}: line {lineno}, column {col}: {detail}")
        else:
            print(f"{label}: {detail}")
    for rel, lineno, col, segment, decoded in suppressed:
        print(f"SUPPRESSED {rel}:{lineno}:{col}: {segment!r} -> {decoded!r} "
              f"(reviewer-visible)")
    print(f"check-mojibake: {scanned} text file(s) scanned, {opaque_count} opaque, "
          f"{binary_count} binary skipped, {len(findings)} finding(s), "
          f"{len(suppressed)} suppression(s)")
    if findings:
        print(f"FAIL: {len(findings)} finding(s) -- replace each run with the decoded "
              f"characters it names (those bytes are valid UTF-8, encoded twice)")
        return 1
    if strict and suppressed:
        print(f"FAIL: --strict and {len(suppressed)} suppression(s)")
        return 1
    print("OK: no double-encoded UTF-8")
    return 0


def self_test():
    """The predicate cases; the fixture ladder through main() follows."""
    failures = []
    cases = 0

    def eq(got, want, msg):
        nonlocal cases
        cases += 1
        if got != want:
            failures.append(msg + ": got " + repr(got) + ", want " + repr(want))

    def ok(cond, msg):
        if not cond:
            failures.append(msg)

    eq(decode_run(EM_DASH_MOJIBAKE), chr(0x2014), "the em dash shape decodes to an em dash")
    eq(decode_run(ARROW_MOJIBAKE), chr(0x2192), "the arrow shape decodes to an arrow")
    eq(decode_run(BOX_MOJIBAKE), chr(0x2500), "the box-drawing shape decodes to a rule")
    ok(decode_run(cp(0xE7, 0xE3)) is None, "c-cedilla + a-tilde is not valid UTF-8 bytes")
    findings, _ = scan_text(cp(0xE2) + " alone" + NL)
    eq(len(findings), 0, "a lone mangled character is not a finding")
    findings, _ = scan_text("cora" + cp(0xE7, 0xE3) + "o, caf" + cp(0xE9) + NL)
    eq(len(findings), 0, "ordinary Portuguese is clean")
    findings, suppressed = scan_text(EM_DASH_MOJIBAKE + "  # " + MARKER + " fixture" + NL)
    eq((len(findings), len(suppressed)), (0, 1), "a marker with a reason suppresses its line")
    findings, _ = scan_text(EM_DASH_MOJIBAKE + "  # " + MARKER + NL)
    eq([f[0] for f in findings], ["NO-REASON"], "a marker with no reason fails")
    findings, _ = scan_text("nothing here  # " + MARKER + " because" + NL)
    eq([f[0] for f in findings], ["STALE-MARKER"], "a marker suppressing nothing fails")
    findings, _ = scan_text('The marker "mojibake-ok: <reason>" is documented here.' + NL)
    eq([f[0] for f in findings], [], "prose that names the marker is not a marker")

    with tempfile.TemporaryDirectory() as tmp:
        failures.extend(shell_ladder(Path(tmp)))

    if failures:
        for failure in failures:
            print("FAIL " + failure)
        print("self-test: " + str(len(failures)) + " failure(s)")
        return 2
    print("self-test: OK -- " + str(cases) + " predicate case(s) and the fixture "
          "ladder through main()")
    return 0


def shell_ladder(root):
    """Drive main() over a fixture tree, one rung per behaviour it claims."""
    failures = []
    tree = root / "mojibake-ladder"
    tree.mkdir(parents=True, exist_ok=True)

    def writer(name, text):
        (tree / name).write_text(text, encoding="utf-8")

    def run(*argv):
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            code = main(["--root", str(tree), *argv])
        return code, buf.getvalue()

    def rung(name, code, out, want_code, needle):
        if code != want_code or needle not in out:
            failures.append("ladder " + name + ": exit " + str(code) + " (want "
                            + str(want_code) + "), output " + repr(out.strip())
                            + " lacks " + repr(needle))

    writer("clean.txt", "cora" + cp(0xE7, 0xE3) + "o" + NL)
    code, out = run("--min-files", "1")
    rung("clean tree", code, out, 0, "OK: no double-encoded UTF-8")

    writer("mangled.txt", "before " + EM_DASH_MOJIBAKE + " after" + NL)
    code, out = run("--min-files", "1")
    rung("one run is one finding", code, out, 1, "mangled.txt")
    rung("one run is one finding", code, out, 1, "MOJIBAKE")

    writer("mangled.txt", "before " + EM_DASH_MOJIBAKE + " after  # " + MARKER
           + " ladder" + NL)
    code, out = run("--min-files", "1")
    rung("marker suppresses", code, out, 0, "1 suppression(s)")

    code, out = run("--min-files", "1", "--strict")
    rung("--strict counts a suppression", code, out, 1, "--strict")

    writer("mangled.txt", "nothing here  # " + MARKER + " stale" + NL)
    code, out = run("--min-files", "1")
    rung("stale marker", code, out, 1, "STALE-MARKER")

    (tree / "mangled.txt").unlink()
    (tree / "clean.txt").unlink()
    code, out = run("--min-files", "1")
    rung("empty corpus refuses", code, out, 2, "floor of 1")

    writer("clean.txt", "ok" + NL)
    code, out = run()
    rung("the default floor refuses a small tree", code, out, 2, "floor of 1000")

    (tree / "latin1.txt").write_bytes(("caf" + cp(0xE9) + NL).encode("latin-1"))
    (tree / "blob.bin").write_bytes(bytes([0, 1, 2]))
    code, out = run("--min-files", "1")
    rung("non-UTF-8 is a finding, binary is skipped", code, out, 1, "NOT-UTF-8")

    # rel is relative to the graded root, which here IS the fixture tree.
    OPAQUE["blob.bin"] = "ladder fixture"
    try:
        code, out = run("--min-files", "1")
        rung("an opaque entry that decodes as UTF-8 is stale", code, out, 1, "STALE-OPAQUE")
    finally:
        del OPAQUE["blob.bin"]
    return failures


def main(argv=None, root=None, min_files=None):
    parser = argparse.ArgumentParser(description="Fail on double-encoded UTF-8.")
    parser.add_argument("--root", help="tree to grade (default: this script's repo)")
    parser.add_argument("--file", help="grade one file instead of the whole tree")
    parser.add_argument("--min-files", type=int, default=None,
                        help="refuse a verdict under this many files "
                             "(default " + str(DEFAULT_MIN_FILES) + ")")
    parser.add_argument("--strict", action="store_true",
                        help="count mojibake-ok: suppressions as findings")
    parser.add_argument("--self-test", action="store_true",
                        help="assert the rule's cases and drive the fixture ladder")
    args = parser.parse_args(argv)

    if args.self_test:
        return self_test()

    base = Path(root or args.root).resolve() if (root or args.root) else REPO_ROOT
    floor = min_files if min_files is not None else (
        args.min_files if args.min_files is not None else DEFAULT_MIN_FILES)

    if args.file:
        target = Path(args.file)
        target = target if target.is_absolute() else base / target
        if not target.is_file():
            print("REFUSED: " + str(target) + " is not a readable file")
            return 2
        files, floor = [target], 0
    else:
        files = collect_files(base)
        if files is None:
            print("REFUSED: git could not list the working set under " + str(base))
            return 2

    if len(files) < floor:
        print("REFUSED: read " + str(len(files)) + " file(s), under the floor of "
              + str(floor) + "; a scan this small cannot be a verdict (GI-7)")
        return 2

    outcome = scan_files(base, files)
    if outcome is None:
        return 2
    findings, suppressed, scanned, opaque_count, binary_count = outcome
    return report(findings, suppressed, scanned, opaque_count, binary_count, args.strict)


def scan_files(base, files):
    """Scan every file, aggregating findings and the census counts.

    Returns (findings, suppressed, scanned, opaque, binary), or None
    when a file cannot be read: an unreadable file is a refusal
    (printed here, exit 2 in main), never a silent skip that would
    let the scan claim a verdict over a tree it did not read.
    """
    findings, suppressed = [], []
    scanned = opaque_count = binary_count = 0
    for path in files:
        rel = relpath(path, base)
        try:
            file_findings, file_suppressed, status = scan_file(path, rel, OPAQUE)
        except OSError as exc:
            print("REFUSED: " + rel + ": " + str(exc))
            return None
        if status == "binary":
            binary_count += 1
            continue
        if status == "opaque":
            opaque_count += 1
        else:
            scanned += 1
        for kind, lineno, col, detail in file_findings:
            findings.append((kind + " " + rel, lineno, col, detail))
        for lineno, col, segment, decoded in file_suppressed:
            suppressed.append((rel, lineno, col, segment, decoded))
    return findings, suppressed, scanned, opaque_count, binary_count


if __name__ == "__main__":
    sys.exit(main())
