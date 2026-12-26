#!/usr/bin/env python3
"""Detect a COR-7 replay fork regrowing beside the bridge implementation.

WHY THIS EXISTS
===============

The per-attempt idempotency rules (COR-7) once existed twice:

  crates/kasirmu-bridge/src/pos/checkout/replay.rs     the implementation
  apps/mobile-tauri/src/commands/pos/checkout.rs      the tablet fork (deleted)

Nothing checked the two. They drifted, and the drift was not cosmetic: the
bridge REFUSES an attempt id containing `:` (`validated_attempt_id`), because
the key namespace is colon-separated, so a crafted `a:rekey:b` composes a base
key byte-identical to another attempt's re-key LOOKUP key. The fork had no
such rejection, so the replay guard could answer with a sale the basket never
rang up. Fixed in 1596631d2.

The fork itself is now deleted: the tablet POS commands in
`apps/mobile-tauri/src/commands/pos.rs` are thin shims that delegate both
checkout doors to `kasirmu_bridge::pos`, so the colon rejection (and the
re-key epoch the fork also lacked) reach the tablet by construction. That
deletion is exactly what this gate now pins, because it is the state that
keeps the original defect from returning: if a checkout door stops
delegating, or a local attempt-id normalizer regrows in the tablet shell,
the two shells can drift again with nothing comparing them.

WHAT IT CHECKS
==============

  * the bridge still DEFINES `validated_attempt_id` (the colon rejection);
  * the tablet shim still DELEGATES both checkout doors --
    `complete_sale_scoped` and `complete_sale_with_resolved_shortfalls_scoped`,
    the two bridge doors that call the validator -- to `kasirmu_bridge::pos`;
  * the tablet shim defines NO local attempt-id control of its own
    (`normalized_attempt_id` was the fork's; a tablet-local
    `validated_attempt_id` would be the same fork under the bridge's name).

It is deliberately narrow. It does not compare bodies line by line; what it
pins is the CONTROL SET and the delegation that carries it to the tablet,
which is the part that silently disappears.

Exit code 0 = bridge control defined, both doors delegate, no local fork.
Exit code 1 = a control or delegation is missing, or a local fork is present.
Exit code 2 = a REFUSED command line (a named root resolved to no file).

SELF-TEST: `python3 scripts/tests/test-replay-fork.py` (20 cases, touches no files). It lives in
its own file rather than behind a flag because this checker is the gate that would have
caught the fork losing the colon rejection -- the one control here with a security
consequence -- and a checker that cannot fail is worse than none. The self-test proves
both halves of the substring trap the markers below exist to close: that a
bare name check IS fooled by renaming a control or a delegation, and that the
definition/call-site check is not.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

# The markers are the `fn NAME(` definition form and the fully-qualified
# `kasirmu_bridge::pos::NAME(` call form, NOT bare names, deliberately. A bare
# name is a SUBSTRING question, and renaming `complete_sale_scoped` to
# `complete_sale_scoped_renamed` leaves the original inside the new name -- so
# a name-presence check reports the delegation still present and a rename
# survives as a false pass. Keying on the definition/call site cannot be
# fooled that way, and scripts/tests/test-replay-fork.py pins both halves.
BRIDGE_CONTROL = "fn validated_attempt_id("
TABLET_DELEGATIONS = [
    "kasirmu_bridge::pos::complete_sale_scoped(",
    "kasirmu_bridge::pos::complete_sale_with_resolved_shortfalls_scoped(",
]
# A tablet-local definition of either spelling is the fork regrowing: the
# tablet must reach the validator only through the bridge doors above.
TABLET_FORBIDDEN = [
    "fn normalized_attempt_id(",
    "fn validated_attempt_id(",
]

BRIDGE_REL = "crates/kasirmu-bridge/src/pos/checkout/replay.rs"
TABLET_REL = "apps/mobile-tauri/src/commands/pos.rs"


def read(path: Path) -> str:
    return path.read_text(encoding="utf-8", errors="replace")


def main(argv=None, root=None) -> int:
    """r177: argv and root parameterized, the r166..r176 contract. Until this
    change main() parsed sys.argv itself, which is why this checker's own
    self-test drove it by subprocess -- the in-process form re-read the test
    runner's argv and answered the wrong question (measured there 2026-10-24)."""
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--root", default=".", help="repository root")
    ap.add_argument("--quiet", action="store_true", help="only report findings")
    args = ap.parse_args(argv)

    root = Path(root).resolve() if root is not None else Path(args.root).resolve()
    bridge_path = root / BRIDGE_REL
    tablet_path = root / TABLET_REL

    for path in (bridge_path, tablet_path):
        if not path.is_file():
            print(f"REFUSED: {path} does not exist; refusing to report a starved corpus", file=sys.stderr)
            return 2

    bridge = read(bridge_path)
    tablet = read(tablet_path)

    findings = []
    if BRIDGE_CONTROL not in bridge:
        findings.append((BRIDGE_REL, BRIDGE_CONTROL, "bridge control is not defined"))
    for delegation in TABLET_DELEGATIONS:
        if delegation not in tablet:
            findings.append((TABLET_REL, delegation, "tablet checkout door does not delegate to the bridge"))
    for forbidden in TABLET_FORBIDDEN:
        if forbidden in tablet:
            findings.append((TABLET_REL, forbidden, "tablet defines a local attempt-id control (the fork regrowing)"))

    if not args.quiet:
        print(f"scanned {BRIDGE_REL} against {TABLET_REL}")

    if findings:
        print(f"{len(findings)} replay-fork mismatch(es):")
        for rel, marker, why in findings:
            print(f"  {rel}: {marker} -- {why}")
        print("")
        print("The tablet reaches the COR-7 colon rejection only through the bridge")
        print("checkout doors; a missing delegation or a local attempt-id control")
        print("reopens the drift that produced the original security defect.")
        return 1

    if not args.quiet:
        checked = 1 + len(TABLET_DELEGATIONS) + len(TABLET_FORBIDDEN)
        print(f"no replay-fork regression: bridge control defined, both tablet "
              f"checkout doors delegate, no local attempt-id control ({checked} markers checked)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
