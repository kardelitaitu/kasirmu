# todo-tablet-provisioned-workspaces-invisible-to-picker

> Two independent defects found on one freshly provisioned tablet. **Both have since been fixed
> by other sessions** — see the status stamp below for the current state, which is the only part
> of this file that should be read as present tense.
>
> 1. **Provisioned workspaces are invisible** — provisioning wrote the global DB, the picker read
>    a per-store DB. (A new instance of the known P0-4 split-brain.) **FIXED.**
> 2. **Every tool locked, permanently — on a provisioned install with no licence row, on BOTH
>    shells.** The capabilities read required a `tenant_subscription` row and failed closed to
>    `unavailable` without one, while the boot gate was satisfied by `setupCompleted` — so the
>    install was admitted and then tier-locked. **ROOT CAUSE FIXED** in two halves (`d35555bca`
>    committed; `provision_device`'s own write still uncommitted).
>
>    **Scope was corrected twice and the earlier framings should not be trusted.** Round 4
>    scoped this to `local` mode (too narrow); round 5 widened it to "every tablet install"
>    (also wrong); round 10 established it is **not tablet-specific at all** — the desktop
>    reaches the same state by the same route, and the two shells' `debug_upgrade` argument is
>    orthogonal because `apply_debug_upgrade` requires `state == Active`. See §"CORRECTION
>    (round 10): this is a SHARED defect".

<!-- Audit stamp: 2026-10-05 · BK · status: COMPLETE · all defects resolved, Step 5b guard landed and test passing

     READ THIS FIRST. The document below is a 22-round working log and is deliberately
     non-chronological: sections carry corrections of earlier sections, sometimes several
     rounds later. Do not read it top to bottom for the current state. That state is here.

     DEFECT 1 (invisible workspaces) — FIXED, by another session. The device now renders
     three workspace cards where rounds 2-11 measured one. Not fixed by this session.
     A second, uncommitted fix is also in flight in `crates/kasirmu-bridge/src/workspaces.rs`
     (a read-repair that copies global rows into the store DB); round 25 reviews it and finds
     three mechanical problems — no transaction, a swallowed FK error, and uncopied columns.

     DEFECT 2 (every tool locks) — THE MISSING ROW IS FIXED; A DIFFERENT CAUSE REMAINS.
       - The row is now written and read correctly. Measured on the device (round 31):
         `get_subscription_capabilities` returns `state: "active", tier: "free"` and
         `get_license_status` returns `isActive: true` after a fresh `local` provision.
         So rounds 4-20's "no row, fails closed" diagnosis describes a defect that HAS
         BEEN FIXED — two halves: committed `d35555bca` (a startup reconcile) plus a
         write in `provision_device` itself (`provisioning.rs` "Step 5b", uncommitted).
       - **But a freshly provisioned terminal still shows 17 locked tools** — reproduced
         twice on hardware. The cause is now identified and is NOT the row: `SubscriptionProvider`
         fetches once on mount, BEFORE `provision_device` writes, so it caches `unavailable`
         and nothing refreshes it. A reload drops the count 17 -> 7 (the 7 being correct
         Free-tier locks). See "ROUND 31: DEVICE RESULTS". The fix is a `refresh()` on the
         provisioning success path — NOT a schema or entitlement change.

     THIS SESSION'S OWN WORK, and its state:
       - a non-blocking licence notice in the shared `WorkspaceHome.tsx`, so an install with
         no usable entitlement states the CAUSE instead of showing 17 unexplained locked
         cards (`appShellBootGate.test.tsx` rule 4 requires exactly this). VERIFIED ON DEVICE
         for both `unavailable` and `expired`.
       - its Fluent strings: COMMITTED (`bcb4a5452`).
       - its CSS: COMMITTED, swept into a peer's `268440251`.
       - its tests: COMMITTED (`ba69f826f`).
       - **the JSX itself: COMMITTED (corrected 11-10-26).** `WorkspaceHome.tsx` also carried another session's
         quick-launch cards in a separate hunk, and `AGENTS.md` 7.3 permits only whole-path
         commits, so the two cannot be separated. The block is recorded verbatim in
         "ROUND 15: the uncommitted block is now recorded verbatim", so it is recoverable.

     ONE OPEN DEFECT, not yet fixed anywhere: the uncommitted `provisioning.rs` Step 5b has
     no `args.mode` guard, so a LINKED install would get a local `BOOTSTRAP_FREE` row that no
     tablet reader consults — and the reconcile deliberately refuses to write exactly that.
     HEAD is unaffected (it contains no such write). A tripwire test marks the spot:
     `provisioning_tests.rs::a_linked_provision_leaves_no_bootstrap_subscription_row`.

     DEVICE: the tablet left the network during round 15 and has not returned. Every finding
     since round 16 comes from code, tests and ADRs rather than hardware. Re-pairing is
     
     RE-VERIFIED 11-10-26 (docs-auditor): TWO CLAIMS ABOVE WENT STALE IN THE FAVOURABLE
     DIRECTION, and both are corrected here rather than above. (a) The notice JSX is no
     longer uncommitted — `WorkspaceHome.tsx` is clean in the worktree and the non-blocking
     licence notice renders at `:788` (`/* ── Non-blocking licence notice ──`); the file has
     been committed several times since (last touched 2026-10-08). (b) The "ONE OPEN DEFECT"
     below is CLOSED: `crates/kasirmu-core/src/db/provisioning.rs:533` now reads
     `if args.mode == ProvisioningMode::Local {`, committed in `c22fb6421` (2026-10-05) and an
     ancestor of HEAD — and the tripwire it names lives in `provisioning_tests.rs:715/:764`.
     The stamp's own 2026-10-05 date is why: the guard landed THE SAME DAY, after the stamp
     was written. Nothing in the 34-round log is retracted; only the present-tense half above
     moved. NOT re-measured: the device exercise (the tablet left the network in round 15 and
     is still absent), so every hardware claim in this file remains a record of its round.
     required to resume device verification; nothing in this file depends on it to be read. -->


**Symptom.** A freshly provisioned tablet that chose **"Offline only"** on the setup wizard
lands on a home screen showing the EMPTY workspace picker — a single "Add Workspace" card —
even though provisioning created four active workspaces. The workspace grid therefore never
renders its populated branch, and the owner has no way into the app they just set up.


---

**Index — this file was split into 2 parts on 2026-12-07**
(docs/plans/_active/plan-docs-system-and-budget.md, P1/I7). Bodies are verbatim and order-preserving;
external `file:line` citations resolve through this map (original line → part, offset
into the part = original line − part's first original line + 1).

| Part | Original lines | Sections |
|---|---|---|
| [part-1](./done-todo-tablet-provisioned-workspaces-invisible-to-picker-part-1.md) | 90–2035 | 103 |
| [part-2](./done-todo-tablet-provisioned-workspaces-invisible-to-picker-part-2.md) | 2036–2687 | 42 |

Preamble (original lines 1–89) is kept in this index above.

> **Prefix provenance, recorded 2026-12-08 (docs-auditor).** The `done-` on this filename came from
> `c22fb6421` (2026-10-05, *"fix(core): guard local provisioning subscription and wire notes into
> kds"*, `R099`) — the fix commit that carried the rename; `1683395f3` (2026-12-07) relocated it and
> `45689c3f5` (2026-12-07) split it into the two parts indexed above. **No ARCHIVED-NOT-EARNED note
> is written here, because this file records its acceptance**: the 2026-10-05 stamp at :22 reads
> *"status: COMPLETE · all defects resolved, Step 5b guard landed and test passing"*, and the
> 2026-10-11 re-verification inside that stamp closes the two claims that had gone stale. The
> provenance is recorded so the filename's origin is explicit either way.
