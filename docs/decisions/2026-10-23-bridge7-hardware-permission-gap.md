---
title: BRIDGE-7 — the hardware commands take a session but name no permission
date: 2026-10-23
status: CLOSED — ruled Option B on 2026-11-10
owners: [BK, Dika]
---

# BRIDGE-7: device commands are open to any authenticated operator

## The finding

> **Status note:** this section records the state as found on 2026-10-23. It is closed — see
> [Closure — 2026-11-10](#closure--2026-11-10) and the
> [superseding closure — 2026-12-28](#superseding-closure--2026-12-28) at the end of this document.

Eleven `_scoped` functions in `crates/kasirmu-bridge/src/hardware.rs` call
`ctx.resolve_scope(session_token)?` and then read the store, the receipt config or the HAL, with **no
permission check of any kind**. `resolve_scope` proves a session is valid; it says nothing about what
that session may do. `scripts/verify-scoped-authorization.sh` grades exactly this property, and all
eleven carry an `// ungated-ok:` marker rather than a gate.

They are otherwise indistinguishable from the rest of the bridge: every other `_scoped` command in this
crate names a permission key (`permissions::SALES_PROCESS`, `permissions::CUSTOMERS_VIEW`, ...). These
eleven did not. *(Corrected 2026-12-08: this sentence read "281 call sites in this crate name a
permission key" — a count that measured 271 production call sites on re-audit and that was never the
point of the sentence. See the audit stamp.)*

## Why this is not a false positive, and why it is also not obviously wrong

The commands print receipts, open the cash drawer, print sales and settlement slips, and show device
status. A receiving clerk must be able to print a receipt for the sale they just rang up without also
holding `settings:edit`. That is a real argument for *some* of the eleven being ungated, and it is the
reason this has sat as a marker rather than a defect ticket.

**But one command in the set carries data none of the others do.**

`print_kasbon_settlement_slip_scoped` takes `PrintKasbonSettlementArgs`, which includes `customer_name`,
`customer_phone` and three money fields — `previous_balance`, `amount_paid`, `remaining_balance` — and
prints them onto paper. Any authenticated operator on that terminal can reprint another customer's
receivable balance by supplying the arguments. That is a disclosure of customer financial data, and it
is the one member of the group where "the operator is at the till" is not a sufficient answer.

## What is already recorded, and what it does NOT settle

<!-- dead-ref: ok: prose paragraph, not a symbol; first-occurrence rule resolves the name to :201. -->
`apps/desktop-tauri/src/commands/registration_gate_tests.rs:214` records that the ten AR/AP commands
that landed in `be153f8cf` and `160734e90` arrived already gated at the bridge layer, and that
`print_kasbon_settlement_slip_scoped` is the tenth — "gated by `resolve_scope` rather than by a
permission key — the same shape as the other print commands". It then says, of raising the
registration floor:

> Raising the floor records what landed; it does not approve it.

So the precedent is *recorded*, not *ruled*. This document asks for the ruling.

## Options, with their real costs

### A. Permission-key all eleven

Gate each command on the permission its effect implies — `SALES_VIEW`/`CUSTOMERS_VIEW` for the
receipt and settlement prints, `SETTINGS_READ` for device status. Precedent exists (`sales:void`,
`customers:delete`, `receivables:writeoff` are all narrow keys).

*Cost:* every tenant whose cashier role does not already hold those keys stops being able to print.
That is a **behaviour change on a revenue path** for existing installations, and it needs a role
migration, not just a key. It is also the only option that closes the disclosure.

### B. Gate only the Kasbon settlement slip

Add `SALES_VIEW` (or a new `customers:receivables_read`) to `print_kasbon_settlement_slip_scoped` and
leave the ten device commands as they are.

*Cost:* closes the disclosure with the smallest blast radius. A cashier without the key can still ring
up and print a receipt but cannot reprint someone else's receivable — which is likely the intended
product behaviour, but it is a product decision. Note the command landed 2026-10-23, so almost
certainly no tenant depends on it yet: **this is the cheapest moment to decide it.**

### C. Leave as-is, and say so

Keep the markers, and record that device access is open by design on a single-operator till.

*Cost:* the Kasbon disclosure stays. If that is acceptable, the marker on that one function should say
so explicitly rather than sharing the boilerplate, so the next reader does not have to rediscover which
of the eleven is different.

## Recommendation

**B**, now, while the command is days old and has no dependants — and then A as a separate, scheduled
change with a role migration, because ten commands with no permission is a larger product question
than this document should decide.

## What this document does not do

It does not change any code. The eleven markers stay, and `verify-scoped-authorization.sh --strict`
stays green at 379 scanned / 0 unreasoned. Nothing here weakens the gate: the marker's purpose is to
make "ungated" a stated fact rather than an oversight, and that purpose is working.

## How to close it

Adopt A, B or C above; implement it; then convert the corresponding `// ungated-ok:` markers to a
`ctx.require_session_permission(...)` call (A, B) or reword them to cite this record (C). The
`_scoped`-authorization gate re-runs on every matrix pass and will keep the count honest either way.

---

## Closure — 2026-11-10

**Option B adopted and shipped.**
- `print_kasbon_settlement_slip_scoped` is gated on `permissions::RECEIVABLES_VIEW` via
  `ctx.require_session_permission(&session, permissions::RECEIVABLES_VIEW)`.
- Unit test `print_kasbon_settlement_slip_requires_receivables_view` added to
  `crates/kasirmu-bridge/src/hardware_tests.rs`, proving unauthorized sessions receive
  `BridgeError::PermissionDenied`.
- The remaining ten device commands are confirmed session-authenticated and carry no cross-customer
  PII, with comments updated to cite this ruling.
- Status: **CLOSED**.


## Superseding closure — 2026-12-28

The Option B closure above left the remaining device commands session-authenticated only. That
state no longer holds: on 2026-12-28 the hardware, EDC and scale doors were gated on named
permissions in the bridge (`23a7ef0e9`), with tablet terminal-register strict-identity and
auth-before-subscription parity in `655f47b21`. Sales-receipt printing now requires
`sales:process` (drawer pulse still advisory on `payments:cash`), receipt print
`sales:process|reports:view`, EDC slip `payments:settle`, scanners
`sales:process|inventory:view`, displays `sales:process`, discover
`sales:process|settings:read`, `edc_settle` narrowed to `payments:settle` alone, EDC status
`sales:process|settings:read`, scale read `sales:process|inventory:view`, and scale list
`settings:read|sales:process`. The gate census pins moved in the same batch and
`ADVISORY_GATE_DOORS` was emptied in both shells; `crates/kasirmu-bridge/src/hardware.rs` no
longer carries any `// ungated-ok:` marker. The 2026-11-10 ruling and audit stamp below are
retained as history; this section is the current state.

> last audited 28-12-26 by docs-auditor
<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR — the ruling, its
     implementation and its proof all hold; ONE stale count corrected. This document is a model of
     how to close a finding: the option adopted is named, the gate is a real call, the test is a real
     test, and the ten commands left ungated are stated rather than quietly dropped.
     VERIFIED AGAINST THE TREE, claim by claim:
       · "Eleven `_scoped` functions ... call `ctx.resolve_scope(session_token)?`" — EXACT. The
         eleven call sites in `crates/kasirmu-bridge/src/hardware.rs` are at lines 674, 701, 748,
         855, 1041, 1082, 1193, 1214, 1234, 1265 and 1290 (line 747 is a comment mentioning the
         function, not a call).
       · the closure's gate — `ctx.require_session_permission(&session,
         permissions::RECEIVABLES_VIEW)` at `crates/kasirmu-bridge/src/hardware.rs:853`, preceded by
         a comment naming this document and the three money fields.
       · the closure's test — `print_kasbon_settlement_slip_requires_receivables_view` at
         `crates/kasirmu-bridge/src/hardware_tests.rs:553`, whose body seeds a session under a role
         holding no permissions and asserts `BridgeError::PermissionDenied`. It is a real denial
         test, not a smoke test.
       · "the remaining ten ... carry no cross-customer PII" — consistent with the tree: the module
         now carries exactly TEN `// ungated-ok:` markers, down from eleven.
       · "`verify-scoped-authorization.sh --strict` stays green at 379 scanned / 0 unreasoned" —
         re-run this pass, output `scanned: 379   explained: 35   UNREASONED: 0`. The 379 is still
         exact; the "explained" figure the document does not quote is 35.
       · `apps/desktop-tauri/src/commands/registration_gate_tests.rs:214` — EXACT: that is the line
         beginning "The tenth, `print_kasbon_settlement_slip_scoped`, is gated by `resolve_scope`".
       · `PrintKasbonSettlementArgs` at `crates/kasirmu-bridge/src/hardware.rs:799` carries
         `customer_name`, `customer_phone` (`Option<String>`) and the three `MoneyDto` fields
         `previous_balance`, `amount_paid`, `remaining_balance`, exactly as §"But one command"
         describes.
     REPAIRED: the finding section claimed "281 call sites in this crate name a permission key".
     Measured 2026-12-08, `require_session_permission(` appears 271 times in
     `crates/kasirmu-bridge/src/` outside `*_tests.rs` and outside its own definition. Either the
     number was never right or it has drifted down as commands were consolidated; either way it is
     not what the sentence needs, so the sentence now makes the structural claim (every OTHER
     `_scoped` command names a key) and the count is recorded here instead. A count of something the
     argument does not depend on is drift waiting to happen.
     ADDED: a status note at the top of §"The finding" pointing at the closure. The finding section
     is written in the present tense ("all eleven carry an `// ungated-ok:` marker"), which was true
     when written and is now false in the tree; a reader who stops at the first section would take a
     closed defect for an open one. The closure section is authoritative and the note says so.
     NOT MEASURED: whether `RECEIVABLES_VIEW` is the right key for this command (that is the
     product ruling, not a documentation claim), and the runtime behaviour of the test — it was read,
     not executed. -->
