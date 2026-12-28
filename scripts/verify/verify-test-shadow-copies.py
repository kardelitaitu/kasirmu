#!/usr/bin/env python3
"""Detect test files that shadow production code with a private copy.

WHY THIS EXISTS
---------------
Five suites were found in one sweep asserting against a reimplementation of the thing they
claimed to test. The worst (KdsAutoAcceptLogic, fixed in 314b7783) guarded double-fire with

    if (inFlight.has(order.status)) return false; // simplified -- real impl checks order.id

where production keys on order id. The author annotated the wrongness in the copy, and the
suite stayed green -- including a test named "rejects when order is in-flight" that fed the
copy a status, so it validated a rule the application does not implement.

HOW IT DECIDES
--------------
A candidate is a top-level function declared in a test file whose NAME also exists as a
top-level function in production, and which the test file does not import. That alone is
only ~50% precise: SettingsNavTree's getNavItems() is a DOM query helper while the
production getNavItems() filters a registry, and colorContrastCompliance's hexToRgb()
returns a tuple where production returns an object. Name collisions are normal.

So the candidate must also be SIMILAR in body. Tokens are compared after stripping
keywords, type annotations and identifiers shorter than two characters, as a Jaccard index.
Measured on labelled cases with the current extractor: real shadows score 1.000
(KdsContrastTextBoundary's contrastText, a byte-for-byte copy) and 0.750
(KdsCourseDoneLogic's itemDone, same rule, different parameter shape); name collisions score
0.333 (colorContrastCompliance's hexToRgb -- returns a tuple where production returns an
object, slices where production bit-shifts) and 0.091 (SettingsNavTree's getNavItems -- a
DOM query helper against a registry filter). The gap runs 0.333 -> 0.750, so THRESHOLD is
0.50.

That number was 0.25 when this file was first written, derived from a broken find_body()
that read hexToRgb's RETURN TYPE brace as its function body and therefore scored it 0.000.
The weak datapoint was flagged in the commit that shipped the sweep; fixing the extractor
moved it to 0.333 and invalidated the threshold. Re-derive after any change to find_body.

WHAT IT DELIBERATELY DOES NOT DO
--------------------------------
It does not grep for confession comments ("same logic as", "reimplement"). That was the
first idea and it is unusable: 7 hits, 5 false positives, because the phrase also appears
in comments explaining that a shadow copy was REMOVED. A gate that fires on its own fix
teaches people to ignore it.

KNOWN BLIND SPOTS
-----------------
  * A copy under a DIFFERENT name is invisible to both passes. KdsSlaEscalationPipeline
    reproduced the exported DEFAULT_SLA_THRESHOLDS as `const DEFAULTS` with an identical
    value; nothing matches on value across names, and doing so would fire on every
    legitimately-renamed fixture. Fixed by hand in 88e945b2.
  * An expression with no production name at all cannot be matched. Three of the copies
    removed in 88e945b2 were inline expressions in a hook and in a component body --
    clampSlaThresholds, isSlaUrgent, headerBg. Naming them was the only available fix, and
    is the reason this gate's remediation hint says "import the real one": sometimes the
    prerequisite is giving production a name.

Exit 0 = clean, 1 = findings, 2 = usage or internal error.
"""

import argparse
import io
import json
import os
import re
import sys

REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
TEST_DIR = os.path.join(REPO, "ui", "src", "__tests__")
PROD_DIRS = [
    os.path.join(REPO, "ui", "src", d)
    for d in ("features", "hooks", "utils", "api", "contexts", "platform", "components")
]

THRESHOLD = 0.50

FN_DEF = re.compile(r"^(?:export\s+)?(?:async\s+)?function\s+(\w+)\s*\(", re.M)
IMPORT_BRACES = re.compile(r"^import\s+(?:type\s+)?\{([^}]*)\}", re.M)

STOP = {
    "const", "let", "var", "return", "function", "if", "else", "try", "catch", "throw",
    "new", "typeof", "instanceof", "as", "number", "string", "boolean", "true", "false",
    "null", "undefined", "void", "export", "async", "interface", "type", "for", "of",
    "in", "while", "switch", "case", "break", "continue", "default", "extends", "implements",
    "public", "private", "readonly", "await", "yield", "this",
}


def read(path):
    try:
        return io.open(path, encoding="utf-8", errors="replace").read()
    except OSError:
        return ""


def _match_delim(text, i, opener, closer):
    """Index of the closer balancing the opener at i, or -1 if unbalanced."""
    depth, j = 0, i
    while j < len(text):
        c = text[j]
        if c == opener:
            depth += 1
        elif c == closer:
            depth -= 1
            if depth == 0:
                return j
        j += 1
    return -1


def _skip_space(text, i):
    while i < len(text) and text[i] in " \t\n\r":
        i += 1
    return i


def _scan_return_type(text, i):
    """Index of the '{' ending the return-type annotation at i, or -1.

    i points at the ':' after the parameter list. A generic annotation like
    `: Array<{ a: number }>` carries braces of its own, so only a '{' at
    angle depth zero ends it; a ';' at depth zero means a declaration with
    no body, and running off the end is likewise no body.
    """
    angle = 0
    j = i + 1
    while j < len(text):
        c = text[j]
        if c == "<":
            angle += 1
        elif c == ">":
            angle -= 1
        elif c == "{" and angle == 0:
            return j
        elif c == ";" and angle == 0:
            return -1
        j += 1
    return -1


def _after_params(text, close):
    """Index where the body search starts, after params and any return type.

    -1 when the return-type annotation proves there is no body.
    """
    i = _skip_space(text, close + 1)
    if i < len(text) and text[i] == ":":
        return _scan_return_type(text, i)
    return i


def _body_block(text, i):
    """(body_text, ok) for the first brace block at or after i.

    If the next non-space character after a block is another '{', that block
    was an object-literal return type and the body follows it. A ';' or '='
    before any '{' means there is no body to take.
    """
    while i < len(text):
        if text[i] == "{":
            end = _match_delim(text, i, "{", "}")
            if end < 0:
                return "", False
            k = _skip_space(text, end + 1)
            if k < len(text) and text[k] == "{":
                i = k
                continue
            return text[i:end + 1], True
        elif text[i] in ";=":
            return "", False
        i += 1
    return "", False


def find_body(text, start):
    """Return (body_text, ok) for the function body whose search began at `start`.

    `start` points at the '(' of the parameter list. Skips the balanced parameter list,
    then locates the body brace. A TypeScript return type can itself be an object literal
    -- `function hexToRgb(h: string): { r: number; g: number } {` -- and treating that
    first brace as the body yields an empty token set, which silently scores a real shadow
    as a collision. So after taking a candidate brace block, if the next non-space
    character is another '{', the block was a return type and we keep looking.
    """
    close = _match_delim(text, start, "(", ")")
    if close < 0:
        return "", False
    i = _after_params(text, close)
    if i < 0:
        return "", False
    return _body_block(text, i)


def tokens(body):
    return {t for t in re.findall(r"[A-Za-z_$][\w$]*", body)
            if t not in STOP and len(t) > 1}


def jaccard(a, b):
    if not a or not b:
        return 0.0
    return len(a & b) / len(a | b)


def imported_names(text):
    names = set()
    for m in IMPORT_BRACES.finditer(text):
        for part in m.group(1).split(","):
            part = part.strip()
            if not part:
                continue
            part = re.sub(r"^type\s+", "", part)
            names.add(part.split(" as ")[-1].strip())
    return names


def collect_prod(dirs=None):
    """name -> list of (path, body_tokens).

    r219: dirs is the seam -- the r166 contract root resolves its own ui/src
    subdirs and passes them here; None keeps the module globals, which is what
    the monkey-patching self-test sets."""
    prod = {}
    for d in (PROD_DIRS if dirs is None else dirs):
        if not os.path.isdir(d):
            continue
        for root, _dirs, files in os.walk(d):
            if "__tests__" in root:
                continue
            for fn in files:
                if not fn.endswith((".ts", ".tsx")):
                    continue
                # A TEST file is never production, wherever it sits. Skipping the
                # `__tests__` DIRECTORY alone missed the three suites that live
                # beside their subject (`features/sales/payment/CardTenderPanel.test.tsx`,
                # `useEdcTenderPhase.test.ts`, `usePosShifts.availability.test.tsx`):
                # their directory is named after the feature, so they were collected
                # as production and every sibling test declaring the same generic
                # helper name (`Wrapper`, the LocalizationProvider wrapper) was
                # reported as a shadow of CardTenderPanel.test.tsx — 14 findings,
                # all test-vs-test, none of them a copy of production code. Same
                # suffix test scripts/verify/verify-feature-registry.py:201 already uses.
                if fn.endswith((".test.ts", ".test.tsx", ".spec.ts", ".spec.tsx")):
                    continue
                path = os.path.join(root, fn)
                text = read(path)
                for m in FN_DEF.finditer(text):
                    body, ok = find_body(text, m.end() - 1)
                    if not ok:
                        continue
                    prod.setdefault(m.group(1), []).append((path, tokens(body)))
    return prod


CONST_DEF = re.compile(r"^(?:export\s+)?const\s+(\w+)\s*(?::[^=]+)?=\s*", re.M)


def literal_source(text, i):
    """The source text of the value starting at index i, plus its kind."""
    if i >= len(text):
        return "", "none"
    c = text[i]
    if c in "{[":
        closer = "}" if c == "{" else "]"
        depth, j = 0, i
        while j < len(text):
            if text[j] == c:
                depth += 1
            elif text[j] == closer:
                depth -= 1
                if depth == 0:
                    break
            j += 1
        return text[i:j + 1], "structure"
    m = re.match(r"[^;\n]+", text[i:])
    return (m.group(0).strip() if m else ""), "scalar"


def consts_in(text):
    """name -> list of (value_source, kind, line). Function-valued consts are skipped:
    those are the function detector's business, matched on body similarity."""
    out = {}
    for m in CONST_DEF.finditer(text):
        val, kind = literal_source(text, m.end())
        if not val:
            continue
        if re.match(r"(?:async\s+)?(?:\([^)]*\)|\w+)\s*=>", val):
            continue
        out.setdefault(m.group(1), []).append(
            (val, kind, text[:m.start()].count("\n") + 1))
    return out


def collect_prod_consts(dirs=None):
    """name -> list of (path, normalised value source). Same seam as collect_prod."""
    prod = {}
    for d in (PROD_DIRS if dirs is None else dirs):
        if not os.path.isdir(d):
            continue
        for root, _dirs, files in os.walk(d):
            if "__tests__" in root:
                continue
            for fn in files:
                if not fn.endswith((".ts", ".tsx")):
                    continue
                # Same test-file exclusion as collect_prod: a colocated suite
                # (features/terminals/TerminalManagementScreen.branches.test.tsx)
                # is not production, so its generic fixture consts (bundle,
                # l10n, BOUND/UNBOUND) must not make every sibling suite that
                # declares the same names a shadow copy -- that read as 54
                # findings, all test-vs-test.
                if fn.endswith((".test.ts", ".test.tsx", ".spec.ts", ".spec.tsx")):
                    continue
                path = os.path.join(root, fn)
                for name, entries in consts_in(read(path)).items():
                    for val, kind, _ln in entries:
                        prod.setdefault(name, []).append((path, re.sub(r"\s+", "", val)))
    return prod


def _scan_dirs(root):
    """(base, prod_dirs, test_dir) for a scan.

    r219: root is the r166 contract seam. When given, EVERY evidence source
    hangs under it -- the production walk, the __tests__ walk, and the paths
    printed in findings -- so a fixture's verdict names fixture files. When
    None, the module globals stand, which is what the self-test patches.
    """
    if root is None:
        return REPO, PROD_DIRS, TEST_DIR
    base = os.path.abspath(root)
    prod_dirs = [os.path.join(base, "ui", "src", d)
                 for d in ("features", "hooks", "utils", "api", "contexts",
                           "platform", "components")]
    return base, prod_dirs, os.path.join(base, "ui", "src", "__tests__")


def _test_files(test_dir):
    """(path, text, imported_names) for every suite directly in test_dir, sorted.

    Both passes consume this one list, so both move with the root or neither
    does: the const pass once iterated the TEST_DIR global while the function
    pass used the seam, and rung 4 of the shell ladder caught the fixture's
    const copy reading clean while the real checkout's tests were silently
    the ones being scanned.
    """
    files = []
    for fn in sorted(os.listdir(test_dir)):
        if not fn.endswith((".ts", ".tsx")):
            continue
        path = os.path.join(test_dir, fn)
        text = read(path)
        files.append((path, text, imported_names(text)))
    return files


def _finding_row(base, path, line, name, similarity, prod_path):
    return {
        "test": os.path.relpath(path, base).replace("\\", "/"),
        "line": line,
        "function": name,
        "similarity": similarity,
        "production": os.path.relpath(prod_path, base).replace("\\", "/"),
    }


def _best_match(mine, prod_entries):
    """(best similarity, its production path) over every same-named body.

    Seeded from the first production match rather than from 0.0: a genuine
    zero-similarity collision left best_path as "" and crashed the relpath.
    The self-test's collision case is what surfaced it.
    """
    best = -1.0
    best_path = prod_entries[0][0]
    for ppath, ptoks in prod_entries:
        s = jaccard(mine, ptoks)
        if s > best:
            best, best_path = s, ppath
    return best, best_path


def _function_candidates(path, text, imported, prod, base):
    """(scored, examined, candidates) for one test file.

    scored holds (best similarity, finding row) per candidate. examined
    counts every top-level test function; candidates counts those whose name
    exists in production and is not imported, including ones whose body then
    fails to extract.
    """
    scored = []
    examined = 0
    candidates = 0
    for m in FN_DEF.finditer(text):
        examined += 1
        name = m.group(1)
        if name not in prod or name in imported:
            continue
        candidates += 1
        body, ok = find_body(text, m.end() - 1)
        if not ok:
            continue
        best, best_path = _best_match(tokens(body), prod[name])
        row = _finding_row(base, path, text[:m.start()].count("\n") + 1,
                           name, round(best, 3), best_path)
        scored.append((best, row))
    return scored, examined, candidates


def _function_pass(files, prod, base, threshold):
    """(findings, all_candidates, examined, candidates) for the function pass."""
    findings = []
    all_candidates = []
    examined = 0
    candidates = 0
    for path, text, imported in files:
        scored, ex, cand = _function_candidates(path, text, imported, prod, base)
        examined += ex
        candidates += cand
        for best, row in scored:
            all_candidates.append(row)
            if best >= threshold:
                findings.append(row)
    return findings, all_candidates, examined, candidates


def _const_match(val, prod_entries):
    """First production path whose const value equals val, else None."""
    norm = re.sub(r"\s+", "", val)
    for ppath, pval in prod_entries:
        if pval == norm:
            return ppath
    return None


def _const_findings(path, text, imported, prod_consts, base):
    """(finding rows, examined) for the const pass over one test file."""
    rows = []
    examined = 0
    for name, entries in consts_in(text).items():
        if name not in prod_consts or name in imported:
            continue
        examined += 1
        for val, kind, ln in entries:
            ppath = _const_match(val, prod_consts[name])
            if ppath is None:
                continue
            rows.append(_finding_row(base, path, ln,
                                     f"{name} ({kind} const)", 1.0, ppath))
    return rows, examined


def _const_pass(files, prod_consts, base):
    """(findings, examined) for the const pass.

    No threshold here on purpose. A copied constant is either the same value
    or it is a different thing that happens to share a name, and value
    equality decides that exactly. The function pass needs similarity
    because bodies vary; `STORAGE_KEY_PREFIX` does not.
    """
    findings = []
    examined = 0
    for path, text, imported in files:
        rows, ex = _const_findings(path, text, imported, prod_consts, base)
        findings.extend(rows)
        examined += ex
    return findings, examined


def scan(threshold=THRESHOLD, root=None):
    base, prod_dirs, test_dir = _scan_dirs(root)
    prod = collect_prod(prod_dirs)
    if not os.path.isdir(test_dir):
        return None
    files = _test_files(test_dir)
    findings, all_candidates, examined, candidates = _function_pass(
        files, prod, base, threshold)
    const_findings, const_examined = _const_pass(
        files, collect_prod_consts(prod_dirs), base)
    findings.extend(const_findings)
    examined += const_examined
    return findings, examined, candidates, len(prod), all_candidates


def _check(condition, ok_msg, fail_msg):
    print(f"  ok    {ok_msg}" if condition else f"  FAIL  {fail_msg}")
    return bool(condition)


def _write_fixture(path, content, mode="w"):
    with open(path, mode, encoding="utf-8") as f:
        f.write(content)


def _self_test_run(tmp):
    """scan() against a fixture tree, through the module globals it patches."""
    global TEST_DIR, PROD_DIRS
    old_t, old_p = TEST_DIR, PROD_DIRS
    TEST_DIR = os.path.join(tmp, "__tests__")
    PROD_DIRS = [os.path.join(tmp, "prod")]
    try:
        return scan()
    finally:
        TEST_DIR, PROD_DIRS = old_t, old_p


def _shadow_findings(tmp, shadow_path, content):
    """Write one Shadow.test.ts variant and return the findings it produces."""
    _write_fixture(shadow_path, content)
    return _self_test_run(tmp)[0]


def _function_shadow_checks(tmp, shadow_path):
    # 1. A faithful shadow must be reported.
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "function computeTax(amount: number, rate: number): number {\n"
        "  const net = amount / (1 + rate);\n"
        "  return Math.round((amount - net) * 100) / 100;\n}\n"
        "describe('x', () => { it('y', () => { expect(computeTax(1, 2)).toBe(3); }); });\n"
    ))
    results = [_check(len(found) == 1 and found[0]["function"] == "computeTax",
                      "faithful shadow is reported",
                      f"faithful shadow not reported: {found}")]
    # 2. Importing the real function must clear it.
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "import { computeTax } from '../prod/tax';\n"
        "describe('x', () => { it('y', () => { expect(computeTax(1, 2)).toBe(3); }); });\n"
    ))
    results.append(_check(found == [],
                          "importing the real function clears the finding",
                          f"still reported after import: {found}"))
    # 3. A same-named function with a different body must NOT be reported.
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "function computeTax(input: string): string {\n"
        "  return input.trim().toLowerCase().replace(/\\s+/g, '-');\n}\n"
        "describe('x', () => { it('y', () => { expect(computeTax('A')).toBe('a'); }); });\n"
    ))
    results.append(_check(found == [],
                          "name collision with a different body is not reported",
                          f"collision reported: {found}"))
    return results


def _const_shadow_checks(tmp, shadow_path, prod_path):
    # 4. A copied const must be reported, and importing it must clear it. Value
    #    equality is the whole test here, so both directions need proving.
    _write_fixture(prod_path, "\nexport const TAX_KEY = 'tax-v1-';\n", mode="a")
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "const TAX_KEY = 'tax-v1-';\n"
        "describe('x', () => { it('y', () => { expect(TAX_KEY).toBe('tax-v1-'); }); });\n"
    ))
    results = [_check(any("TAX_KEY" in r["function"] for r in found),
                      "value-identical const copy is reported",
                      f"const copy not reported: {found}")]
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "import { TAX_KEY } from '../prod/tax';\n"
        "describe('x', () => { it('y', () => { expect(TAX_KEY).toBe('tax-v1-'); }); });\n"
    ))
    results.append(_check(not any("TAX_KEY" in r["function"] for r in found),
                          "importing the real const clears it",
                          f"const still reported after import: {found}"))
    # 5. Same name, different value: a collision, not a copy. This is the case that
    #    makes value equality the right rule -- STORAGE_KEY alone appears in four
    #    production modules with four different values.
    found = _shadow_findings(tmp, shadow_path, (
        "import { describe, it, expect } from 'vitest';\n"
        "const TAX_KEY = 'something-else-';\n"
        "describe('x', () => { it('y', () => { expect(TAX_KEY).toBeTruthy(); }); });\n"
    ))
    results.append(_check(not any("TAX_KEY" in r["function"] for r in found),
                          "same-named const with a different value is not reported",
                          f"differing const reported: {found}"))
    return results


def _empty_corpus_check(tmp):
    # 6. Liveness of the population itself: an empty production tree must be loud.
    empty = os.path.join(tmp, "empty")
    os.makedirs(os.path.join(empty, "__tests__"), exist_ok=True)
    os.makedirs(os.path.join(empty, "prod"), exist_ok=True)
    res = _self_test_run(empty)
    return _check(res[1] == 0,
                  "empty corpus reports examined=0 (visible, not silently clean)",
                  f"empty corpus reported examined={res[1]}")


def self_test():
    """Prove the detector can fail. A static gate with no liveness case is indistinguishable
    from a gate that passes, and this session has been bitten by that often enough that the
    check ships with its own proof."""
    import tempfile
    with tempfile.TemporaryDirectory() as tmp:
        os.makedirs(os.path.join(tmp, "__tests__"))
        os.makedirs(os.path.join(tmp, "prod"))
        prod_path = os.path.join(tmp, "prod", "tax.ts")
        shadow_path = os.path.join(tmp, "__tests__", "Shadow.test.ts")
        _write_fixture(prod_path, (
            "export function computeTax(amount: number, rate: number): number {\n"
            "  const net = amount / (1 + rate);\n"
            "  return Math.round((amount - net) * 100) / 100;\n}\n"
        ))
        results = _function_shadow_checks(tmp, shadow_path)
        results += _const_shadow_checks(tmp, shadow_path, prod_path)
        results.append(_empty_corpus_check(tmp))
    ok = all(results)
    print("  SELF-TEST:", "PASS" if ok else "FAIL")
    if not ok:
        return 1
    return shell_ladder()


def shell_ladder() -> int:
    """r219: the root contract, graded through main(argv, root) on fixture trees.

    The prod body is the self-test's own computeTax, whose similarity is already
    measured (1.000 as a byte copy) -- the ladder does not re-derive the
    threshold, it grades the PLUMBING: that a shadow in the fixture fails, that
    importing the real one exempts, that --json reports rc 1 with a parseable
    payload (this file's json branch RETURNS its verdict, unlike
    check-state-closure-after-await's, which falls through to --strict; pinned
    here so the two are never silently "aligned"), that the const pass reports
    without the similarity threshold, and that a missing __tests__ dir refuses.
    Rung 1 is the killing rung: a root-dropping main scans THIS checkout, which
    is clean, and returns 0 where the fixture returns 1.
    """
    import contextlib
    import io
    import tempfile

    PROD_BODY = (
        "export function computeTax(amount: number, rate: number): number {\n"
        "  const net = amount / (1 + rate);\n"
        "  return Math.round((amount - net) * 100) / 100;\n"
        "}\n"
    )
    SHADOW_BODY = (
        "function computeTax(amount: number, rate: number): number {\n"
        "  const net = amount / (1 + rate);\n"
        "  return Math.round((amount - net) * 100) / 100;\n"
        "}\n"
    )

    def run(root, *argv):
        buf = io.StringIO()
        try:
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(buf):
                rc = main(argv=list(argv), root=str(root))
        except SystemExit as se:
            return se.code, buf.getvalue()
        return rc, buf.getvalue()

    def build(tmp, *, test_body, prod_extra="", with_tests=True, prefix=None):
        # os.path, not pathlib: tempfile.mkdtemp returns a str and this file's
        # evidence layer is os-based throughout
        base = tempfile.mkdtemp(dir=tmp, prefix=(prefix or ("mini%d_" % next(rung_n))))
        os.makedirs(os.path.join(base, "ui", "src", "utils"), exist_ok=True)
        with open(os.path.join(base, "ui", "src", "utils", "tax.ts"), "w",
                  encoding="utf-8", newline="\n") as f:
            f.write(PROD_BODY + prod_extra)
        if with_tests:
            os.makedirs(os.path.join(base, "ui", "src", "__tests__"), exist_ok=True)
            with open(os.path.join(base, "ui", "src", "__tests__", "kds.test.tsx"),
                      "w", encoding="utf-8", newline="\n") as f:
                f.write(test_body)
        return base

    rung_n = iter(range(1000))

    shell = 0
    with tempfile.TemporaryDirectory() as tmp:
        # rung 1 IS the killing rung: a byte-copy shadow of a production function
        root = build(tmp, test_body=SHADOW_BODY)
        rc, said = run(root)
        if rc != 1 or "1 shadow copy" not in said \
                or "shadows ui/src/utils/tax.ts" not in said \
                or "kds.test.tsx" not in said:
            print("  x rung 1: a byte-copy shadow must fail rc 1, named "
                  "fixture-relative (rc=%r said=%r)" % (rc, said[-200:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 2: importing the real one exempts the same-named local -- the
        # exemption the docstring calls "~50% precise" alone
        root = build(tmp, test_body='import { computeTax } from "../utils/tax";\n'
                                     + SHADOW_BODY)
        rc, said = run(root)
        if rc != 0 or "verify-test-shadow-copies: OK" not in said:
            print("  x rung 2: an imported name must be exempt, rc 0 (rc=%r "
                  "said=%r)" % (rc, said[-200:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 3: --json RETURNS its verdict (1 with findings) and the payload
        # names fixture-relative paths on both sides
        root = build(tmp, test_body=SHADOW_BODY)
        rc, said = run(root, "--json")
        payload = None
        try:
            payload = json.loads(said)
        except ValueError:
            pass
        if rc != 1 or not payload or not payload.get("findings") \
                or payload["findings"][0]["function"] != "computeTax" \
                or payload["findings"][0]["similarity"] < THRESHOLD \
                or payload["findings"][0]["production"] != "ui/src/utils/tax.ts" \
                or payload["findings"][0]["test"] != "ui/src/__tests__/kds.test.tsx":
            print("  x rung 3: --json must exit 1 with a parseable, "
                  "fixture-relative payload (rc=%r said=%r)" % (rc, said[-160:]),
                  file=sys.stderr)
            return 1
        shell += 1
        # rung 4: the const pass needs no similarity -- exact value equality
        # decides -- and a benign non-colliding function keeps the population
        # non-empty, since examined==0 would refuse before the const prints
        root = build(tmp,
                     test_body=("const DEFAULT_TAX_RATE = 0.11;\n"
                                "function helperThing(x: number): number {"
                                " return x + 1; }\n"),
                     prod_extra="export const DEFAULT_TAX_RATE = 0.11;\n")
        rc, said = run(root)
        if rc != 1 or "DEFAULT_TAX_RATE (scalar const)" not in said:
            print("  x rung 4: a same-value const copy must fail rc 1 named "
                  "(rc=%r said=%r)" % (rc, said[-200:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 5: a tree without ui/src/__tests__ is the "nothing examined"
        # refusal, rc 2 -- the seam must move the directory lookup, not just
        # the walk
        root = build(tmp, test_body=SHADOW_BODY, with_tests=False)
        rc, said = run(root)
        if rc != 2 or "no test directory found" not in said:
            print("  x rung 5: a missing fixture __tests__ dir must refuse rc 2 "
                  "(rc=%r said=%r)" % (rc, said[-200:]), file=sys.stderr)
            return 1
        shell += 1
        # rung 6: a colocated suite beside its subject is not production for
        # the CONST pass either -- its generic fixture consts must not make a
        # sibling suite declaring the same name/value a shadow copy (the
        # branches.test.tsx bundle/l10n false-positive class, 54 findings).
        root = build(tmp,
                     test_body=("const bundle = makeBundle();\n"
                                "function helperThing(x: number): number {"
                                " return x + 1; }\n"))
        colocated = os.path.join(root, "ui", "src", "features", "terminals")
        os.makedirs(colocated, exist_ok=True)
        with open(os.path.join(colocated, "Widget.branches.test.tsx"), "w",
                  encoding="utf-8", newline="\n") as f:
            f.write("const bundle = makeBundle();\n")
        rc, said = run(root)
        if rc != 0 or "verify-test-shadow-copies: OK" not in said:
            print("  x rung 6: a colocated test file's consts are not "
                  "production, rc 0 (rc=%r said=%r)" % (rc, said[-200:]),
                  file=sys.stderr)
            return 1
        shell += 1

    print("TEST-SHADOW SHELL LADDER OK (%d cases through argv and root, "
          "no repository file touched)" % shell)
    return 0


def main(argv=None, root=None):
    # r219: the r166 contract. argv is explicit; root names the tree to grade
    # from code -- scan() moves every evidence source under it when given.
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--self-test", action="store_true", help="prove the detector can fail")
    ap.add_argument("--json", action="store_true", help="machine-readable findings")
    ap.add_argument("--calibrate", action="store_true",
                    help="print every candidate's similarity, not just those over threshold")
    args = ap.parse_args(argv)

    if args.self_test:
        return self_test()

    res = scan(0.0, root=root) if args.calibrate else scan(root=root)
    if res is None:
        print("verify-test-shadow-copies: no test directory found -- nothing examined",
              file=sys.stderr)
        return 2
    findings, examined, candidates, prod_names, all_candidates = res

    if examined == 0 or prod_names == 0:
        print(f"verify-test-shadow-copies: EMPTY POPULATION (functions examined={examined}, "
              f"production names={prod_names}); a clean result here means the check looked "
              f"at nothing, not that it passed.", file=sys.stderr)
        return 2

    if args.calibrate:
        print(f"every name collision ranked by body similarity "
              f"({len(all_candidates)} candidates, threshold {THRESHOLD}):")
        for row in sorted(all_candidates, key=lambda r: -r["similarity"]):
            mark = "SHADOW " if row["similarity"] >= THRESHOLD else "collision"
            print(f"  {row['similarity']:6.3f}  {mark}  {row['test'].split('/')[-1]}"
                  f":{row['line']}  {row['function']}()  vs "
                  f"{row['production'].split('/')[-1]}")
        print("\nLabel these by reading both bodies, then set THRESHOLD inside the gap.")
        print("A threshold derived from an unlabelled or mis-extracted score is how this")
        print("file shipped with 0.25 for a while -- see the module docstring.")
        return 0

    if args.json:
        print(json.dumps({"findings": findings, "examined": examined,
                          "candidates": candidates, "threshold": THRESHOLD}, indent=2))
        return 1 if findings else 0

    print(f"verify-test-shadow-copies: threshold={THRESHOLD}  "
          f"production function names={prod_names}  "
          f"test-level functions examined={examined}  "
          f"name collisions={candidates}  shadows={len(findings)}")
    for f in findings:
        is_const = f["function"].endswith("const)")
        print(f"  {f['test']}:{f['line']}  {f['function']}"
              f"{'' if is_const else '()'}  similarity={f['similarity']}"
              f"  shadows {f['production']}")
        what = "constant" if is_const else "function"
        print(f"      -> import the real {what} instead of redeclaring it; if the name "
              f"collides by accident, rename the test helper.")
    if findings:
        plural = "copy" if len(findings) == 1 else "copies"
        print(f"\nverify-test-shadow-copies: {len(findings)} shadow {plural} "
              f"-> tests may be validating code that never runs")
        return 1
    print("verify-test-shadow-copies: OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
