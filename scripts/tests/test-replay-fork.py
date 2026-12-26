#!/usr/bin/env python3
"""Self-tests for scripts/checks/check-replay-fork.py.

WHY THIS EXISTS
===============

A checker that cannot fail is worse than none, because it is trusted as a gate. The
replay-fork checker is trusted: it is the thing that would have caught the COR-7 fork
losing the colon rejection on the attempt id, which was a real security defect
(1596631d2 fixed it). It shipped without a self-test, and the one time it was probed by
mutation the FIRST attempt MISSED it -- for a reason worth pinning, because it is the
same trap that hit the bridge discount test.

THE TRAP THIS RECORDS. The checker asks whether a marker appears in each file,
which is a substring question. Renaming `complete_sale_scoped` to
`complete_sale_scoped_renamed` leaves the original as a SUBSTRING, so a bare name
check reports the delegation still present and the mutation SURVIVES -- which reads as
"the gate works" when it does not. The mitigation is not a cleverer matcher: the
checker must key on the real definition/call site (`fn NAME(`, fully-qualified
`kasirmu_bridge::pos::NAME(`), and the cases below prove the mutation that fooled a
substring read is caught.

The corpus moved when the tablet fork was deleted: the bridge control is still
defined in `crates/kasirmu-bridge/src/pos/checkout/replay.rs`, and the tablet side
is now the shim file `apps/mobile-tauri/src/commands/pos.rs`, graded on delegating
both checkout doors to the bridge and defining no local attempt-id control.

Exit 0 = all cases pass, no files touched.
"""

from __future__ import annotations

import importlib.util
import subprocess
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
TARGET = REPO / "scripts/checks/check-replay-fork.py"

BRIDGE = "crates/kasirmu-bridge/src/pos/checkout/replay.rs"
TABLET = "apps/mobile-tauri/src/commands/pos.rs"

BRIDGE_MARKER = "fn validated_attempt_id("
DELEGATION_MARKERS = [
    "kasirmu_bridge::pos::complete_sale_scoped(",
    "kasirmu_bridge::pos::complete_sale_with_resolved_shortfalls_scoped(",
]
FORBIDDEN_MARKERS = [
    "fn normalized_attempt_id(",
    "fn validated_attempt_id(",
]


def load_checker():
    spec = importlib.util.spec_from_file_location("replay_fork", TARGET)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def has_marker(text, marker):
    # True only when the definition/call site is present. A bare name check is
    # what the substring trap defeats: renaming leaves the original inside the
    # new name.
    return marker in text


def _self_test():
    cases = []
    bridge = (REPO / BRIDGE).read_text(encoding="utf-8", errors="replace")
    tablet = (REPO / TABLET).read_text(encoding="utf-8", errors="replace")

    # The live tree: bridge defines the control, tablet delegates both doors
    # and defines no local attempt-id control.
    cases.append(("the bridge defines its control",
                  has_marker(bridge, BRIDGE_MARKER), True))
    cases.append(("the tablet delegates complete_sale_scoped",
                  has_marker(tablet, DELEGATION_MARKERS[0]), True))
    cases.append(("the tablet delegates the shortfall door",
                  has_marker(tablet, DELEGATION_MARKERS[1]), True))
    cases.append(("the tablet defines no normalized_attempt_id",
                  has_marker(tablet, FORBIDDEN_MARKERS[0]), False))
    cases.append(("the tablet defines no validated_attempt_id",
                  has_marker(tablet, FORBIDDEN_MARKERS[1]), False))

    # THE MUTATION THAT FOOLED A SUBSTRING READ, on the delegation marker.
    renamed = tablet.replace(DELEGATION_MARKERS[0],
                             "kasirmu_bridge::pos::complete_sale_scoped_renamed(")
    cases.append(("a bare name check is fooled by a rename",
                  "complete_sale_scoped" in renamed, True))
    cases.append(("...but the call-site check catches it",
                  has_marker(renamed, DELEGATION_MARKERS[0]), False))
    cases.append(("...while the renamed call is visible",
                  renamed.count("complete_sale_scoped_renamed("), 1))

    # A doc comment mentioning a door must not count as delegating to it.
    cases.append(("a comment mention is not a delegation",
                  has_marker("// kasirmu_bridge::pos::complete_sale_scoped is discussed here",
                             DELEGATION_MARKERS[0]), False))
    cases.append(("an empty file defines nothing",
                  has_marker("", BRIDGE_MARKER), False))

    # Every required marker must be one the two files really use.
    for marker in [BRIDGE_MARKER] + DELEGATION_MARKERS:
        cases.append(("marker %s is real" % marker,
                      has_marker(bridge, marker) or has_marker(tablet, marker), True))

    # The checker module itself must expose the entry point it documents.
    try:
        mod = load_checker()
        cases.append(("the checker exposes main()", hasattr(mod, "main"), True))
    except Exception as exc:
        print("  import failed: %r" % (exc,))
        cases.append(("the checker imports", False, True))

    # THE VERDICT, not just the entry point. Everything above grades
    # has_marker(), a HELPER -- so gutting the checker's own decision would
    # survive: measured 2026-10-24 on the previous corpus, changing the
    # finding branch's "return 1" to "return 0" left this suite green while
    # the gate would have passed a broken tree. A test that only proves a
    # helper works is the shape this project keeps finding.
    #
    # main() takes --root, so both directions are driven against a temp
    # fixture rather than the live tree: the clean direction on a copy, and
    # the FAILING directions on copies with a delegation renamed away and
    # with a local attempt-id control regrown in the tablet shim.
    try:
        import contextlib
        import io
        import shutil
        import tempfile

        def run_main(root_dir):
            cp = subprocess.run(
                [sys.executable, str(REPO / "scripts" / "checks" / "check-replay-fork.py"),
                 "--root", str(root_dir), "--quiet"],
                capture_output=True, text=True, cwd=str(REPO), timeout=120)
            return cp.returncode

        def make_fixture(root_dir):
            for rel in (BRIDGE, TABLET):
                dest = root_dir / rel
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(REPO / rel, dest)

        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td)
            make_fixture(fixture)
            cases.append(("main() approves an unmodified pair", run_main(fixture), 0))

            # FAILING direction 1: rename one delegation away. The marker is
            # the fully-qualified call form, so the fixture must break that
            # call site -- replacing the bare name would also rewrite the
            # shim's own definition and doc comments.
            shim = fixture / TABLET
            text = shim.read_text(encoding="utf-8")
            gone = text.replace(DELEGATION_MARKERS[0],
                                "kasirmu_bridge::pos::complete_sale_scoped_x(", 1)
            if gone == text:
                cases.append(("the fixture could be broken", False, True))
            else:
                shim.write_text(gone, encoding="utf-8", newline="")
                cases.append(("main() FAILS when a door stops delegating",
                              run_main(fixture), 1))

        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td)
            make_fixture(fixture)
            # FAILING direction 2: the fork regrows -- a tablet-local
            # attempt-id normalizer appears beside the delegations.
            shim = fixture / TABLET
            shim.write_text(
                shim.read_text(encoding="utf-8")
                + "\nfn normalized_attempt_id(raw: Option<&str>) -> Option<String> { None }\n",
                encoding="utf-8", newline="")
            cases.append(("main() FAILS when a local control regrows",
                          run_main(fixture), 1))

        # The same directions, IN-PROCESS, now that main(argv, root) exists.
        def run_inproc(root_dir, break_bridge=False):
            if break_bridge:
                bridge_file = root_dir / BRIDGE
                text = bridge_file.read_text(encoding="utf-8")
                bridge_file.write_text(
                    text.replace(BRIDGE_MARKER, "fn validated_attempt_id_x(", 1),
                    encoding="utf-8", newline="")
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                return mod.main(argv=["--quiet"], root=str(root_dir))

        with tempfile.TemporaryDirectory() as td:
            fixture = Path(td)
            make_fixture(fixture)
            cases.append(("in-process main() approves the pair", run_inproc(fixture), 0))
        with tempfile.TemporaryDirectory() as td2:
            fixture2 = Path(td2)
            make_fixture(fixture2)
            cases.append(("in-process main() FAILS without the bridge control",
                          run_inproc(fixture2, break_bridge=True), 1))
        with tempfile.TemporaryDirectory() as td3:
            with contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                # the harness compares bool(got) == want, so the refusal's exit
                # code is asserted as an equality, not passed as the want.
                cases.append(("a named root with no corpus is REFUSED",
                              mod.main(argv=[], root=str(Path(td3) / "absent")) == 2, True))
    except SystemExit as exc:
        cases.append(("main() verdict cases ran", exc.code, 0))
    except Exception as exc:
        print("  main() verdict cases raised: %r" % (exc,))
        cases.append(("main() verdict cases ran", "raised", 0))

    bad = 0
    for name, got, want in cases:
        ok = bool(got) == want
        bad += 0 if ok else 1
        print("  %-52s %s" % (name, "ok" if ok else "FAIL (got %r, want %r)" % (got, want)))
    print("SELF-TEST %s (%d cases, no files touched)"
          % ("FAILED" if bad else "OK", len(cases)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(_self_test())
