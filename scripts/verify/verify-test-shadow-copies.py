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


def find_body(text, start):
    """Return (body_text, ok) for the function body whose search began at `start`.

    `start` points at the '(' of the parameter list. Skips the balanced parameter list,
    then locates the body brace. A TypeScript return type can itself be an object literal
    -- `function hexToRgb(h: string): { r: number; g: number } {` -- and treating that
    first brace as the body yields an empty token set, which silently scores a real shadow
    as a collision. So after taking a candidate brace block, if the next non-space
    character is another '{', the block was a return type and we keep looking.
    """
    def match_delim(i, opener, closer):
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

    close = match_delim(start, "(", ")")
    if close < 0:
        return "", False
    i = close + 1
    # Skip a generic return-type annotation like `: Array<{ a: number }>`
    while i < len(text) and text[i] in " \t\n\r":
        i += 1
    if i < len(text) and text[i] == ":":
        j = i + 1
        angle = 0
        while j < len(text):
            c = text[j]
            if c == "<":
                angle += 1
            elif c == ">":
                angle -= 1
            elif c == "{" and angle == 0:
                break
            elif c == ";" and angle == 0:
                return "", False
            j += 1
        i = j
    while i < len(text):
        if text[i] == "{":
            end = match_delim(i, "{", "}")
            if end < 0:
                return "", False
            k = end + 1
            while k < len(text) and text[k] in " \t\n\r":
                k += 1
            if k < len(text) and text[k] == "{":
                # This block was a return type; the body follows.
                i = k
                continue
            return text[i:end + 1], True
        elif text[i] in ";=" or i >= len(text):
            return "", False
        i += 1
    return "", False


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


TEST_SUFFIXES = (".test.ts", ".test.tsx", ".spec.ts", ".spec.tsx")


def is_test_file(fn):
    """A test file is never production, wherever it sits. Both passes must
    agree on this: the function pass learned it when colocated suites beside
    their subject were collected as production (14 test-vs-test findings),
    and the const pass then repeated the same omission -- 57 findings in the
    2026-12-28 quiet-tree baseline, every one a generic stub const (`bundle`,
    `l10n`, `api`) shadowing another colocated test file, none a copy of
    production code. One predicate, both collectors."""
    return fn.endswith(TEST_SUFFIXES)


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
                if is_test_file(fn):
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
                # Same exclusion as collect_prod, via the shared predicate:
                # a colocated test file's stub consts are not production
                # constants a sibling test can shadow.
                if is_test_file(fn):
                    continue
                path = os.path.join(root, fn)
                for name, entries in consts_in(read(path)).items():
                    for val, kind, _ln in entries:
                        prod.setdefault(name, []).append((path, re.sub(r"\s+", "", val)))
    return prod


def scan(threshold=THRESHOLD, root=None):
    # r219: root is the r166 contract seam. When given, EVERY evidence source
    # hangs under it -- the production walk, the __tests__ walk, and the paths
    # printed in findings -- so a fixture's verdict names fixture files. When
    # None, the module globals stand, which is what the self-test patches.
    base = REPO if root is None else os.path.abspath(root)
    prod_dirs = (PROD_DIRS if root is None
                 else [os.path.join(base, "ui", "src", d) for d in
                       ("features", "hooks", "utils", "api", "contexts",
                        "platform", "components")])
    test_dir = TEST_DIR if root is None else os.path.join(base, "ui", "src", "__tests__")
    prod = collect_prod(prod_dirs)
    findings = []
    all_candidates = []
    examined = 0
    candidates = 0
    if not os.path.isdir(test_dir):
        return None
    for fn in sorted(os.listdir(test_dir)):
        if not fn.endswith((".ts", ".tsx")):
            continue
        path = os.path.join(test_dir, fn)
        text = read(path)
        imported = imported_names(text)
        for m in FN_DEF.finditer(text):
            name = m.group(1)
            examined += 1
            if name not in prod or name in imported:
                continue
            candidates += 1
            body, ok = find_body(text, m.end() - 1)
            if not ok:
                continue
            mine = tokens(body)
            # Seed from the first production match rather than from 0.0: a genuine
            # zero-similarity collision left best_path as "" and crashed the relpath
            # below. The self-test's collision case is what surfaced it.
            best = -1.0
            best_path = prod[name][0][0]
            for ppath, ptoks in prod[name]:
                s = jaccard(mine, ptoks)
                if s > best:
                    best, best_path = s, ppath
            row = {
                "test": os.path.relpath(path, base).replace("\\", "/"),
                "line": text[:m.start()].count("\n") + 1,
                "function": name,
                "similarity": round(best, 3),
                "production": os.path.relpath(best_path, base).replace("\\", "/"),
            }
            all_candidates.append(row)
            if best >= threshold:
                findings.append(row)

    # ── const pass ───────────────────────────────────────────────────
    # No threshold here on purpose. A copied constant is either the same value or it is a
    # different thing that happens to share a name, and value equality decides that exactly.
    # The function pass needs similarity because bodies vary; `STORAGE_KEY_PREFIX` does not.
    prod_consts = collect_prod_consts(prod_dirs)
    # r219: the const pass iterates test_dir too -- the first draft left this
    # loop on the TEST_DIR global, and rung 4 caught it live: the fixture's
    # const copy read 0 shadows while the REAL checkout's tests were silently
    # the ones being scanned. Both passes move with the root or neither does.
    for fn in sorted(os.listdir(test_dir)):
        if not fn.endswith((".ts", ".tsx")):
            continue
        path = os.path.join(test_dir, fn)
        text = read(path)
        imported = imported_names(text)
        for name, entries in consts_in(text).items():
            if name not in prod_consts or name in imported:
                continue
            examined += 1
            for val, kind, ln in entries:
                norm = re.sub(r"\s+", "", val)
                for ppath, pval in prod_consts[name]:
                    if pval != norm:
                        continue
                    row = {
                        "test": os.path.relpath(path, base).replace("\\", "/"),
                        "line": ln,
                        "function": f"{name} ({kind} const)",
                        "similarity": 1.0,
                        "production": os.path.relpath(ppath, base).replace("\\", "/"),
                    }
                    findings.append(row)
                    break

    return findings, examined, candidates, len(prod), all_candidates


def self_test():
    """Prove the detector can fail. A static gate with no liveness case is indistinguishable
    from a gate that passes, and this session has been bitten by that often enough that the
    check ships with its own proof."""
    import tempfile
    ok = True

    def run(tmp):
        global TEST_DIR, PROD_DIRS
        old_t, old_p = TEST_DIR, PROD_DIRS
        TEST_DIR = os.path.join(tmp, "__tests__")
        PROD_DIRS = [os.path.join(tmp, "prod")]
        try:
            return scan()
        finally:
            TEST_DIR, PROD_DIRS = old_t, old_p

    with tempfile.TemporaryDirectory() as tmp:
        os.makedirs(os.path.join(tmp, "__tests__"))
        os.makedirs(os.path.join(tmp, "prod"))
        prod_src = (
            "export function computeTax(amount: number, rate: number): number {\n"
            "  const net = amount / (1 + rate);\n"
            "  return Math.round((amount - net) * 100) / 100;\n}\n"
        )
        with open(os.path.join(tmp, "prod", "tax.ts"), "w", encoding="utf-8") as f:
            f.write(prod_src)

        # 1. A faithful shadow must be reported.
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "function computeTax(amount: number, rate: number): number {\n"
                "  const net = amount / (1 + rate);\n"
                "  return Math.round((amount - net) * 100) / 100;\n}\n"
                "describe('x', () => { it('y', () => { expect(computeTax(1, 2)).toBe(3); }); });\n"
            )
        res = run(tmp)
        found = res[0]
        if len(found) == 1 and found[0]["function"] == "computeTax":
            print("  ok    faithful shadow is reported")
        else:
            print(f"  FAIL  faithful shadow not reported: {found}")
            ok = False

        # 2. Importing the real function must clear it.
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "import { computeTax } from '../prod/tax';\n"
                "describe('x', () => { it('y', () => { expect(computeTax(1, 2)).toBe(3); }); });\n"
            )
        res = run(tmp)
        if res[0] == []:
            print("  ok    importing the real function clears the finding")
        else:
            print(f"  FAIL  still reported after import: {res[0]}")
            ok = False

        # 3. A same-named function with a different body must NOT be reported.
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "function computeTax(input: string): string {\n"
                "  return input.trim().toLowerCase().replace(/\\s+/g, '-');\n}\n"
                "describe('x', () => { it('y', () => { expect(computeTax('A')).toBe('a'); }); });\n"
            )
        res = run(tmp)
        if res[0] == []:
            print("  ok    name collision with a different body is not reported")
        else:
            print(f"  FAIL  collision reported: {res[0]}")
            ok = False

        # 4. A copied const must be reported, and importing it must clear it. Value
        #    equality is the whole test here, so both directions need proving.
        with open(os.path.join(tmp, "prod", "tax.ts"), "a", encoding="utf-8") as f:
            f.write("\nexport const TAX_KEY = 'tax-v1-';\n")
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "const TAX_KEY = 'tax-v1-';\n"
                "describe('x', () => { it('y', () => { expect(TAX_KEY).toBe('tax-v1-'); }); });\n"
            )
        res = run(tmp)
        if any("TAX_KEY" in r["function"] for r in res[0]):
            print("  ok    value-identical const copy is reported")
        else:
            print(f"  FAIL  const copy not reported: {res[0]}")
            ok = False
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "import { TAX_KEY } from '../prod/tax';\n"
                "describe('x', () => { it('y', () => { expect(TAX_KEY).toBe('tax-v1-'); }); });\n"
            )
        res = run(tmp)
        if not any("TAX_KEY" in r["function"] for r in res[0]):
            print("  ok    importing the real const clears it")
        else:
            print(f"  FAIL  const still reported after import: {res[0]}")
            ok = False

        # 5. Same name, different value: a collision, not a copy. This is the case that
        #    makes value equality the right rule -- STORAGE_KEY alone appears in four
        #    production modules with four different values.
        with open(os.path.join(tmp, "__tests__", "Shadow.test.ts"), "w", encoding="utf-8") as f:
            f.write(
                "import { describe, it, expect } from 'vitest';\n"
                "const TAX_KEY = 'something-else-';\n"
                "describe('x', () => { it('y', () => { expect(TAX_KEY).toBeTruthy(); }); });\n"
            )
        res = run(tmp)
        if not any("TAX_KEY" in r["function"] for r in res[0]):
            print("  ok    same-named const with a different value is not reported")
        else:
            print(f"  FAIL  differing const reported: {res[0]}")
            ok = False

        # 6. Liveness of the population itself: an empty production tree must be loud.
        empty = os.path.join(tmp, "empty")
        os.makedirs(os.path.join(empty, "__tests__"), exist_ok=True)
        os.makedirs(os.path.join(empty, "prod"), exist_ok=True)
        res = run(empty)
        if res[1] == 0:
            print("  ok    empty corpus reports examined=0 (visible, not silently clean)")
        else:
            print(f"  FAIL  empty corpus reported examined={res[1]}")
            ok = False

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
        # rung 6: a colocated test file in a production directory is not
        # production for the CONST pass either -- its stub const matching a
        # __tests__ const is test-vs-test, not a shadow. (The function pass
        # already excluded these; the const pass reported 57 such findings
        # in the 2026-12-28 baseline.) The benign function keeps the
        # examined population non-empty.
        root = build(tmp,
                     test_body=("const bundle = { locales: ['en'] };\n"
                                "function helperThing(x: number): number {"
                                " return x + 1; }\n"))
        with open(os.path.join(root, "ui", "src", "utils",
                               "quickActions.test.tsx"),
                  "w", encoding="utf-8", newline="\n") as f:
            f.write("const bundle = { locales: ['en'] };\n")
        rc, said = run(root)
        if rc != 0 or "verify-test-shadow-copies: OK" not in said:
            print("  x rung 6: a colocated test const must not be graded as "
                  "production (rc=%r said=%r)" % (rc, said[-200:]),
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
