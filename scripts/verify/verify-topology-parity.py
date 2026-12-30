#!/usr/bin/env python3
r"""
scripts/verify/verify-topology-parity.py — Keep the topology semantic contract and
its verdict corpus consistent across the Rust/TypeScript boundary.

WHY
===

The topology semantic contract (`topologySemantics.json`) is consumed by
BOTH sides of the IPC boundary:

  1. Rust — `foundation/src/topology.rs` embeds a VENDORED copy
     (`foundation/src/topologySemantics.json`) via `include_str!` so
     compiling the cloud/desktop server never touches the UI tree
     (`.dockerignore` excludes `ui` entirely).
  2. TypeScript — `ui/src/features/locations/topologyContract.ts` and
     `topologyCard.ts` import the ORIGINAL `ui/src/features/locations/
     topologySemantics.json`.

If a developer edits the contract on one side and forgets the other, the
Rust and TS validation engines silently disagree about the same topology
graph — exactly the class of drift this script exists to catch before it
reaches production. The `foundation` unit test
(`vendored_contract_matches_ui_canonical`) enforces the same invariant at
test time; this script makes it enforceable from CI and `scripts/check.sh`
without compiling anything.

PHASE 2 — THE CORPUS (ADR #45 §2)
=================================

Byte parity proves the two sides read the same file. It does NOT prove they
compute the same answer from it, and that second gap is the one that actually
shipped a bug once (CHANGELOG.md:144 / JOURNAL.md:3953: same JSON, two
hand-written rule sets, different error contract).

So the contract also carries a generated verdict corpus,
`foundation/src/topologySemantics.matrix.json` — every (pairing row ×
source kind × target kind) combination, produced by the Rust evaluator. Both
evaluators assert against it: `topology_matrix_golden_matches_the_rust_evaluator`
in Rust, and `ui/src/__tests__/topologyMatrix.test.ts` in TypeScript.

This script cannot run either evaluator, so it enforces the corpus's SHAPE:
that it exists, tracks the contract's schema version, holds exactly one row
per pairing in contract order, probes every declared kind, and covers each row
with the full kind cross-product. A stale or truncated golden fails here even
in a context where neither test binary is available.

Regenerate the corpus deliberately:

    TOPOLOGY_MATRIX_UPDATE=1 cargo test -p foundation --lib topology_matrix

USAGE
=====

    python3 scripts/verify/verify-topology-parity.py     # exit 1 on any drift

EXIT CODES
==========

  0  — contract copies are byte-identical AND the corpus is consistent with
       the contract — or there is no `ui/` tree at all, which is legal in a
       server-only build context (foundation vendors its own). The second case is
       never silent: it prints `SKIP —` where the `OK —` would have been and
       closes the run with `NOT FULLY VERIFIED`, so a comparison that did not
       happen cannot be read as a comparison that passed.
  1  — drift detected; the output names the files to reconcile. That includes
       `ui/src` EXISTING while the expected contract path does not: a moved
       file (this one went `features/stores/` -> `features/locations/`) is
       exactly the drift this script exists to catch, so it fails instead of
       skipping. Same rule the `foundation` test now enforces.
"""

from __future__ import annotations

import json
import os
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

TMP_ENV = ("TMPDIR", "TMP", "TEMP")


def fixture_root():
    """The temp root fixtures go under (None = system default), created if missing."""
    root = next((os.environ[k] for k in TMP_ENV if os.environ.get(k)), None)
    if root:
        os.makedirs(root, exist_ok=True)
    return root

# Drift reports carry row labels, kind tokens and regeneration commands. On a
# Windows console defaulting to cp1252, a single non-encodable character in
# those strings raises UnicodeEncodeError and the script dies WITHOUT reporting
# the drift it found — a guard that fails closed by failing silently is worse
# than no guard. Force UTF-8 output, and never let an unencodable byte swallow
# a failure message.
for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):
        pass

VENDORED = Path("foundation/src/topologySemantics.json")
UI = Path("ui/src/features/locations/topologySemantics.json")
# The UI TREE, as distinct from the one contract file inside it. Those are two
# different questions: no tree means a server-only checkout (legitimate), a
# tree with no contract file means this path went stale or the file vanished
# while its TypeScript importers stayed alive (drift).
UI_ROOT = Path("ui/src")
MATRIX = Path("foundation/src/topologySemantics.matrix.json")


def _res(rel: Path, root) -> Path:
    """r203: a module-level relative path resolved against the contract root.

    An ABSOLUTE path (as the self-test's fixture rebinds use) passes through
    untouched; a relative one is joined to `root` -- or, with no root handed,
    to the working directory exactly as before the contract existed.
    """
    if rel.is_absolute():
        return rel
    resolved_root = ROOT if root is None else Path(root).resolve()
    return resolved_root / rel


def check_contract_copies(root=None) -> tuple[int, bool]:
    """Phase 1: the two contract copies must be byte-identical.

    Returns `(exit_code, skipped)`. `skipped` is True in exactly one case —
    no `ui/` tree at all — where nothing was compared and 0 is still honest.
    """
    VENDORED = _res(globals()["VENDORED"], root)
    UI = _res(globals()["UI"], root)
    UI_ROOT = _res(globals()["UI_ROOT"], root)
    if not VENDORED.exists():
        print(f"verify-topology-parity: missing vendored contract {VENDORED}")
        return 1, False
    if not UI.exists():
        if UI_ROOT.exists():
            print(
                f"verify-topology-parity: DRIFT — {UI_ROOT} is present but the "
                f"expected UI canonical contract {UI} is NOT. Phase 1 therefore "
                "compared NOTHING and the two sides are UNVERIFIED — this is a "
                "failure, not a server-only skip. A moved file reads exactly "
                "like a deleted one here: the contract once lived at "
                "ui/src/features/stores/topologySemantics.json and now lives "
                "under locations/. If it moved again, repoint UI here AND the "
                "twin path in foundation/src/topology_tests.rs::"
                "vendored_contract_matches_ui_canonical; the TS importers "
                "(ui/src/features/locations/topologyContract.ts) need the same "
                "edit. If it was deleted, they are broken too."
            )
            return 1, False
        print(
            f"verify-topology-parity: SKIP — no UI tree in this checkout "
            f"(neither {UI_ROOT} nor {UI}), so phase 1 was NOT RUN and the "
            "vendored copy is UNCONFIRMED against the TypeScript side. Exit 0 "
            "is honest only in a server-only build (.dockerignore excludes "
            "ui/); in a full checkout this line IS the failure."
        )
        return 0, True

    vendored = VENDORED.read_bytes()
    ui = UI.read_bytes()
    if vendored == ui:
        print(
            f"verify-topology-parity: OK — {VENDORED} and {UI} are "
            f"byte-identical ({len(vendored)} bytes)."
        )
        return 0, False

    # Locate the first differing line for an actionable message.
    vendored_lines = vendored.splitlines()
    ui_lines = ui.splitlines()
    first_diff = next(
        (
            i + 1
            for i, (a, b) in enumerate(zip(vendored_lines, ui_lines))
            if a != b
        ),
        min(len(vendored_lines), len(ui_lines)) + 1,
    )
    print(
        f"verify-topology-parity: DRIFT — {VENDORED} and {UI} differ "
        f"(first divergence around line {first_diff}).\n"
        "  Copy the edited copy across so the Rust include_str! and the TS "
        "import describe the same contract:\n"
        "    cp ui/src/features/locations/topologySemantics.json "
        "foundation/src/topologySemantics.json\n"
        "  (or the reverse, depending on which side owns the change)."
    )
    return 1, False


def expected_kinds(contract: dict) -> list[str]:
    """The node kinds a corpus must probe, derived from the contract ALONE.

    Split out of check_corpus so a self-test can drive it with a dict and never touch
    the matrix. The subtlety it encodes: the bare "workspace" kind is NOT probed on its
    own -- the corpus probes one kind per endpoint workspace type, named
    "workspace:<key>" -- so a flat filter alone would demand a kind the corpus is
    never meant to contain, and skipping the expansion would demand nothing for the
    endpoint types that DO need probing. Both halves are load-bearing and neither is
    obvious from the call site, which is why it gets its own cases.
    """
    out = [k for k in contract.get("nodeKinds") or [] if k != "workspace"]
    out += [f"workspace:{key}" for key in contract.get("endpointWorkspaceTypeKeys") or []]
    return out


def check_corpus(contract: dict, root=None) -> int:
    """Phase 2: the generated verdict corpus must match the contract's shape."""
    MATRIX = _res(globals()["MATRIX"], root)
    if not MATRIX.exists():
        print(
            f"verify-topology-parity: missing corpus {MATRIX}\n"
            "  Regenerate it:\n"
            "    TOPOLOGY_MATRIX_UPDATE=1 cargo test -p foundation --lib topology_matrix"
        )
        return 1

    try:
        matrix = json.loads(MATRIX.read_text(encoding="utf-8"))
    except json.JSONDecodeError as exc:
        print(f"verify-topology-parity: {MATRIX} is not valid JSON — {exc}")
        return 1

    problems: list[str] = []

    if matrix.get("contractSchemaVersion") != contract.get("schemaVersion"):
        problems.append(
            f"corpus records schemaVersion "
            f"{matrix.get('contractSchemaVersion')!r} but the contract declares "
            f"{contract.get('schemaVersion')!r} — the corpus is stale"
        )

    pairings = contract.get("semanticPairings") or []
    want = [
        f"{r.get('source')}|{r.get('target')}|{r.get('relationshipType')}"
        for r in pairings
    ]
    got = [
        f"{r.get('source')}|{r.get('target')}|{r.get('relationshipType')}"
        for r in matrix.get("rows") or []
    ]
    if want != got:
        missing = [row for row in want if row not in got]
        extra = [row for row in got if row not in want]
        problems.append(
            "corpus rows do not mirror the contract pairings in order\n"
            f"    missing: {missing or '—'}\n"
            f"    unexpected: {extra or '—'}"
        )

    kinds = matrix.get("kinds") or []
    expected = expected_kinds(contract)
    unprobed = [kind for kind in expected if kind not in kinds]
    if unprobed:
        problems.append(f"corpus does not probe declared kinds: {unprobed}")

    size = len(kinds) ** 2
    for row in matrix.get("rows") or []:
        verdicts = row.get("verdicts") or {}
        label = f"{row.get('source')}->{row.get('target')}"
        if len(verdicts) != size:
            problems.append(
                f"corpus row {label} holds {len(verdicts)} verdicts, expected "
                f"{size} (every {kinds.__len__()}×{kinds.__len__()} kind pair)"
            )
            continue
        non_bool = [key for key, value in verdicts.items() if not isinstance(value, bool)]
        if non_bool:
            problems.append(f"corpus row {label} has non-boolean verdicts: {non_bool[:4]}")
        # A row with no admitted pair anywhere in the corpus is either an
        # unauthorable contract member or a broken evaluator — historically the
        # family-match rule failing made the Location row go all-false while
        # every test still passed. Force the question instead of shrugging.
        if not any(verdicts.values()):
            problems.append(
                f"corpus row {label} admits NO kind pair in the corpus. If the "
                "row is genuinely unauthorable today, add its kinds to "
                "corpus_kinds() in foundation/src/topology_tests.rs and "
                "regenerate; otherwise the endpoint evaluator is broken."
            )

    if problems:
        print(f"verify-topology-parity: CORPUS DRIFT — {MATRIX}")
        for problem in problems:
            print(f"  - {problem}")
        print(
            "  Regenerate deliberately and review the matrix diff:\n"
            "    TOPOLOGY_MATRIX_UPDATE=1 cargo test -p foundation --lib topology_matrix"
        )
        return 1

    print(
        f"verify-topology-parity: OK — corpus covers {len(got)} pairings × "
        f"{len(kinds)} kinds ({len(got) * size} verdicts) at schemaVersion "
        f"{contract.get('schemaVersion')}."
    )
    return 0


def main(argv=None, root=None) -> int:
    """r203: argv and root parameterized, the r166..r202 contract -- the
    vendored copy, the UI canonical, the ui/ tree question and the corpus
    all resolve under the contract root together."""
    args = list(sys.argv[1:] if argv is None else argv)
    if args == ["--self-test"]:
        return self_test()
    if args:
        # Strict argv, never ignored: this gate implements exactly one flag.
        # Grading the tree under an unrecognised argument -- worst case a
        # mistyped --self-tset -- returns the ordinary verdict for a check
        # nobody ran, and on a clean tree that verdict is rc 0. Name the
        # first argument that is not the one flag (a repeated --self-test
        # names the repeat), so a valid flag with an unknown companion
        # points at the companion, not at itself.
        unknown = [a for a in args if a != "--self-test"]
        offender = unknown[0] if unknown else args[1]
        print(f"verify-topology-parity: REFUSED -- unrecognised argument "
              f"{offender!r}. This gate implements no such argument.",
              file=sys.stderr)
        print("  usage: python3 scripts/verify/verify-topology-parity.py "
              "[--self-test]", file=sys.stderr)
        return 2
    base = ROOT if root is None else Path(root).resolve()
    copies, copies_skipped = check_contract_copies(base)
    ui = _res(globals()["UI"], base)
    vendored = _res(globals()["VENDORED"], base)
    source = ui if ui.exists() else vendored
    try:
        contract = json.loads(source.read_text(encoding="utf-8"))
    except (OSError, json.JSONDecodeError) as exc:
        print(f"verify-topology-parity: cannot read contract {source} — {exc}")
        return 1
    corpus = check_corpus(contract, base)
    if copies_skipped:
        # A skipped comparison must be the LAST thing a caller reads. Phase 2
        # prints its own "OK — corpus covers …" line, and two lines above an
        # OK is where a skip goes unnoticed.
        print(
            "verify-topology-parity: NOT FULLY VERIFIED — phase 1 (vendored vs "
            "UI contract) was SKIPPED because this checkout has no ui/ tree; "
            "only the corpus shape was checked."
        )
    return copies or corpus


def self_test() -> int:
    """Liveness for expected_kinds(), the derivation phase 2's quiet leg rests on.

    This gate runs in dev-ci (static-gates) and check.sh and had no test of any kind.
    Phase 2 compares a GENERATED corpus against the contract; if the derived
    "kinds that must be probed" list went wrong the gate would either demand a kind
    the corpus is never meant to contain (noisy, at least visible) or demand nothing
    for the endpoint workspace types that DO need probing (quiet -- the corpus would
    look complete while proving nothing about the workspace types).

    Pure: dicts in, list out. The matrix, the contract and the vendored copy are never
    read, so this cannot damage the thing it polices.

    Proven by mutation: dropping the `k != "workspace"` filter turns case 1 red.
    """
    bad: list[str] = []

    def want(name: str, got, expect) -> None:
        if got != expect:
            bad.append(f"{name}: expected {expect!r}, got {got!r}")

    # The load-bearing case: bare "workspace" is dropped, then re-added per endpoint
    # key. Get either half wrong and this is the one that moves.
    want("workspace is expanded, not filtered away",
         expected_kinds({
             "nodeKinds": ["store", "workspace", "product"],
             "endpointWorkspaceTypeKeys": ["retail", "wholesale"],
         }),
         ["store", "product", "workspace:retail", "workspace:wholesale"])

    # No endpoint keys means no workspace:<key> forms -- and, importantly, no bare
    # "workspace" either.
    want("no endpoint keys yields no workspace kinds",
         expected_kinds({"nodeKinds": ["store", "workspace"]}),
         ["store"])

    # A contract with no nodeKinds at all must not invent any.
    want("empty contract yields nothing",
         expected_kinds({}), [])

    # Absent keys are not an error: the corpus may predate the field.
    want("missing keys are tolerated",
         expected_kinds({"nodeKinds": ["store"]}), ["store"])
    want("null lists are tolerated",
         expected_kinds({"nodeKinds": None, "endpointWorkspaceTypeKeys": None}), [])

    # PHASE 1, the parity leg itself -- the half that "byte parity proves the two sides
    # read the same file" rests on, and which no case above touched: blanking
    # check_contract_copies() left this self-test 5/5 green (measured 2026-10-23). Its
    # three branches are the three verdicts a checkout can earn, and the middle one is
    # the subtle one: a ui/ tree with no contract file is DRIFT, not the server-only
    # skip, because a moved file reads exactly like a deleted one.
    #
    # The branch reads only module-level paths, so it is driven by pointing those at a
    # temp dir. No real tree is opened, and no real file is written.
    import contextlib
    import io
    import tempfile

    # Rebinding module globals inside a function needs the declaration, or Python
    # treats every name as local and the first read raises UnboundLocalError.
    global VENDORED, UI, UI_ROOT
    real = (VENDORED, UI, UI_ROOT)
    # The branches print their verdicts; a green run that dumps four paragraphs of
    # repair advice trains the reader to skip the output. Swallow it and grade the
    # RETURN VALUE, which is what main() actually acts on.
    quiet = io.StringIO()
    try:
        with contextlib.redirect_stdout(quiet), contextlib.redirect_stderr(quiet):
            with tempfile.TemporaryDirectory() as td:
                root = Path(td)
                vend = root / "vendored.json"
                ui = root / "ui" / "contract.json"
                ui_root = root / "ui"

                # Grade the PAIR, not an unpacked tuple: a gutted function answers
                # None, and "code, skipped = None" dies of TypeError instead of naming
                # the broken case -- a self-test has to be its own diagnostic.
                def verdict() -> tuple:
                    answer = check_contract_copies()
                    return answer if isinstance(answer, tuple) else ("<not a pair>", answer)

                # (a) no vendored copy: fail, and NOT a skip.
                VENDORED, UI, UI_ROOT = vend, ui, ui_root
                want("a missing vendored contract fails", verdict()[0], 1)
                want("a missing vendored contract does not skip", verdict()[1], False)

                # (b) vendored present, no ui/ tree at all: an honest skip.
                vend.write_text("{}", encoding="utf-8")
                want("a server-only checkout skips", verdict()[0], 0)
                want("the skip is declared", verdict()[1], True)

                # (c) ui/src present but the contract is gone: DRIFT, not a skip.
                ui_root.mkdir(parents=True, exist_ok=True)
                want("a ui tree with no contract is drift", verdict()[0], 1)
                want("drift is not a skip", verdict()[1], False)

                # (d) byte parity: identical copies pass, one differing byte fails.
                ui.write_text('{"a": 1}', encoding="utf-8")
                vend.write_text('{"a": 1}', encoding="utf-8")
                want("identical copies pass", verdict(), (0, False))
                vend.write_text('{"a": 2}', encoding="utf-8")
                want("one differing byte fails", verdict(), (1, False))
    finally:
        VENDORED, UI, UI_ROOT = real

    # PHASE 2's own rules. expected_kinds() was graded above, but check_corpus() -- which
    # is what ACTUALLY fails a stale corpus -- was never called, so blanking it stayed
    # green (measured 2026-10-24, the same shape as phase 1). Five independent rules live
    # in it and each one is a different way the corpus can lie, so each gets a case.
    #
    # Driven the same way as phase 1: point MATRIX at a fixture and grade the exit code.
    # The fixture is derived from a tiny contract, so the 2x2 verdict grid is 4 entries.
    import json

    global MATRIX
    real_matrix = MATRIX
    contract_min = {
        "schemaVersion": 2,
        "semanticPairings": [{"source": "store", "target": "product",
                              "relationshipType": "sells"}],
        "nodeKinds": ["store", "product"],
    }
    kinds_min = expected_kinds(contract_min)          # ["store", "product"]
    grid = {f"{s}->{t}": True for s in kinds_min for t in kinds_min}
    row_ok = {"source": "store", "target": "product", "relationshipType": "sells",
              "verdicts": dict(grid)}

    def corpus_verdict(matrix_text: str | None) -> tuple:
        """Write a fixture corpus and return check_corpus()'s answer.

        The module binding is set through globals(): a plain "MATRIX = path" here would
        create a LOCAL, leave the global untouched, and silently grade the real
        repository corpus instead of the fixture -- a green self-test answering a question
        it was never asked. This is the same trap as the UnboundLocalError above, in the
        other direction, and it is what made the first draft of these cases fail.
        """
        global MATRIX
        with tempfile.TemporaryDirectory() as td:
            path = Path(td) / "matrix.json"
            if matrix_text is not None:
                path.write_text(matrix_text, encoding="utf-8")
            MATRIX = path
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                return check_corpus(contract_min)

    def as_text(obj) -> str:
        return json.dumps(obj, indent=2)

    try:
        good = {"contractSchemaVersion": 2, "kinds": kinds_min, "rows": [row_ok]}
        want("a well-formed corpus passes", corpus_verdict(as_text(good)), 0)

        # (1) NO corpus at all: fail, and say how to regenerate.
        want("a missing corpus fails", corpus_verdict(None), 1)

        # (2) unparseable JSON is a failure, not a traceback.
        want("invalid JSON fails", corpus_verdict("{not json"), 1)

        # (3) stale schemaVersion -- the corpus was generated against an older contract.
        stale = dict(good, contractSchemaVersion=1)
        want("a stale schemaVersion fails", corpus_verdict(as_text(stale)), 1)

        # (4) rows that do not mirror the contract pairings, in order.
        mismatched = dict(good, rows=[dict(row_ok, target="wrong-kind-here")])
        want("rows that do not mirror the contract fail", corpus_verdict(as_text(mismatched)), 1)

        # (5) a declared kind the corpus never probes: the corpus looks complete but
        # proves nothing about that kind. This is the quiet direction.
        short_kinds = dict(good, kinds=["store"])
        want("an unprobed kind fails", corpus_verdict(as_text(short_kinds)), 1)

        # (6) a row holding the wrong number of verdicts: skipped before the value check.
        half = dict(good, rows=[dict(row_ok, verdicts={"store->store": True})])
        want("a row with too few verdicts fails", corpus_verdict(as_text(half)), 1)

        # (7) non-boolean verdicts: a string "true" is not a verdict.
        strfy = dict(good, rows=[dict(row_ok, verdicts={k: "yes" for k in grid})])
        want("non-boolean verdicts fail", corpus_verdict(as_text(strfy)), 1)

        # (8) the all-false row. Historically the family-match rule failed and the
        # Location row went all-false while every test still passed; a full grid of
        # False is complete AND meaningless, so it must be refused rather than counted.
        dead = dict(good, rows=[dict(row_ok, verdicts={k: False for k in grid})])
        want("a row that admits no kind pair fails", corpus_verdict(as_text(dead)), 1)

        # And the grade must move: a corpus with the SAME rules broken in a way the
        # cases above do not cover (extra unexpected row) also fails, so rule 4 is
        # pinned from both directions rather than only "missing".
        extra = dict(good, rows=[row_ok, dict(row_ok, source="ghost")])
        want("an unexpected extra row fails", corpus_verdict(as_text(extra)), 1)
    finally:
        MATRIX = real_matrix

    if bad:
        print("SELF-TEST WRONG: " + "; ".join(bad), file=sys.stderr)
        return 2
    print("SELF-TEST OK (23 pure cases)")
    return shell_ladder()


_LADDER_RUNNING = False


def shell_ladder() -> int:
    """Re-entry guard: a nested self-test must not run a second ladder."""
    global _LADDER_RUNNING
    if _LADDER_RUNNING:
        return 0
    _LADDER_RUNNING = True
    try:
        return _shell_ladder_body()
    finally:
        _LADDER_RUNNING = False


def _shell_ladder_body() -> int:
    """Grade main()'s shell through argv and a contract root."""
    import contextlib as _ctx
    import io as _io
    import tempfile as _tempfile

    def build_tree(td_path: Path, vendored_text, ui_text, matrix_text, ui_exists=True, ui_root=True):
        vpath = td_path / "foundation" / "src"
        vpath.mkdir(parents=True, exist_ok=True)
        (vpath / "topologySemantics.json").write_text(vendored_text, encoding="utf-8")
        if ui_root:
            upath = td_path / "ui" / "src" / "features" / "locations"
            upath.mkdir(parents=True, exist_ok=True)
            if ui_exists:
                (upath / "topologySemantics.json").write_text(ui_text, encoding="utf-8")
        if matrix_text is not None:
            (vpath / "topologySemantics.matrix.json").write_text(matrix_text, encoding="utf-8")

    def run_ladder(root_path: Path, argv=None):
        out, err = _io.StringIO(), _io.StringIO()
        try:
            with _ctx.redirect_stdout(out), _ctx.redirect_stderr(err):
                rc = main(argv=[] if argv is None else argv, root=root_path)
        except SystemExit as se:
            return se.code, out.getvalue() + err.getvalue()
        return rc, out.getvalue() + err.getvalue()

    contract_min = {
        "schemaVersion": 2,
        "semanticPairings": [{"source": "store", "target": "product",
                              "relationshipType": "sells"}],
        "nodeKinds": ["store", "product"],
    }
    ctext = json.dumps(contract_min)
    kinds_min = ["store", "product"]
    grid = {f"{a}->{b}": True for a in kinds_min for b in kinds_min}
    good_matrix = json.dumps({
        "contractSchemaVersion": 2, "kinds": kinds_min,
        "rows": [{"source": "store", "target": "product",
                  "relationshipType": "sells", "verdicts": dict(grid)}],
    })

    rungs = 0

    # rung 1 -- the KILLING rung: differing contract copies must fail rc 1 with DRIFT
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext.replace("2", "3"), good_matrix)
        rc, text = run_ladder(t_base)
        if rc != 1 or "DRIFT" not in text:
            print(f"  x rung 1: differing contract copies must fail rc 1 (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 2 -- parity-clean tree passes both phases with rc 0
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, good_matrix)
        rc, text = run_ladder(t_base)
        if rc != 0 or "byte-identical" not in text or "corpus covers 1 pairings" not in text:
            print(f"  x rung 2: parity-clean tree must pass both phases (rc={rc} text={text[-100:]!r})", file=sys.stderr)
            return 1

    # rung 3 -- ui tree with missing contract must fail rc 1
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, good_matrix, ui_exists=False)
        rc, text = run_ladder(t_base)
        if rc != 1 or "compared NOTHING" not in text:
            print(f"  x rung 3: a ui tree with no contract must fail rc 1 (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 4 -- server-only checkout skips declaredly with rc 0 and NOT FULLY VERIFIED
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, good_matrix, ui_root=False)
        rc, text = run_ladder(t_base)
        if rc != 0 or "NOT FULLY VERIFIED" not in text:
            print(f"  x rung 4: a server-only checkout must skip declaredly (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 5 -- missing corpus must fail rc 1
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, None)
        rc, text = run_ladder(t_base)
        if rc != 1 or "missing corpus" not in text:
            print(f"  x rung 5: a missing corpus must fail rc 1 (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 6 -- stale corpus schemaVersion must fail rc 1
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        stale = json.loads(good_matrix)
        stale["contractSchemaVersion"] = 1
        build_tree(t_base, ctext, ctext, json.dumps(stale))
        rc, text = run_ladder(t_base)
        if rc != 1 or "the corpus is stale" not in text:
            print(f"  x rung 6: a stale corpus schemaVersion must fail rc 1 (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 7 -- nested --self-test passes rc 0 through argv under re-entry guard
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, good_matrix)
        rc, text = run_ladder(t_base, argv=["--self-test"])
        if rc != 0 or "SELF-TEST OK" not in text:
            print(f"  x rung 7: nested --self-test must exit 0 (rc={rc} text={text[-90:]!r})", file=sys.stderr)
            return 1

    # rung 8 -- strict argv: an unrecognised argument must REFUSE rc 2 naming
    # it, before grading. The fixture tree is parity-clean, so grading under
    # a mistyped --self-tset would exit 0 -- the exact silent green this
    # rung exists to kill. The --self-test-plus-unknown case pins the other
    # direction: the valid flag must not let an unknown companion ride along.
    rungs += 1
    with _tempfile.TemporaryDirectory(dir=fixture_root(), ignore_cleanup_errors=True) as td:
        t_base = Path(td).resolve()
        build_tree(t_base, ctext, ctext, good_matrix)
        for bad_argv in (["--bogus-flag"], ["--self-tset"],
                         ["some-positional"], ["--self-test", "--bogus-flag"],
                         ["--self-test", "--self-test"]):
            rc, text = run_ladder(t_base, argv=bad_argv)
            offender = [a for a in bad_argv if a != "--self-test"]
            offender = offender[0] if offender else bad_argv[1]
            if (rc != 2 or "unrecognised argument" not in text
                    or offender not in text
                    or "byte-identical" in text or "corpus covers" in text):
                print(f"  x rung 8: unrecognised argv {bad_argv!r} must refuse rc 2 naming it, before grading (rc={rc} text={text[-120:]!r})", file=sys.stderr)
                return 1

    print(f"LADDER OK ({rungs} rungs: contract-drift-kill, parity-clean, missing-ui-contract, server-only-skip, missing-corpus, stale-corpus, nested-selftest, strict-argv)")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))