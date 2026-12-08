## §11ZA — O-M99: — the money doc named two files that no longer held the risk, and the real answer was three (2026-10-23)

Landed in `2e167e28b`, `0cd2247a0`.

**O-M99 · foundation — `Money::default`'s doc listed call sites that had moved, so the one place a reader would look was empty** — resolved in §11ZA.

### 1. The claim, and what is actually true

`foundation/src/money.rs` documents a USD stand-in that no business money should ever be built
from, and names where the fallback is live:

> `#[serde(default)]` fields of type `Money` (e.g. `modules/sales` `SaleLine::tax_amount`,
> `Sale::subtotal`)

Measured with `git grep -n 'serde(default)'` over every non-test `.rs`, then reading the next
three lines for a `Money` type:

- those fields are in **`foundation/src/sales.rs`**, not `modules/sales` -- that module holds a
  different `SaleLine` and no `tax_amount` at all;
- there are **THREE**, not two: `SaleLine::tax_amount`, `Sale::subtotal`, `Sale::tax_total`.

A stale claim about a STAND-IN CURRENCY is worse than no claim: it sends a reader to a file that
does not hold the risk. Corrected, with the derivation command stated so the next reader can
re-measure rather than trust.

### 2. A line number I wrote wrong in the same edit

The first draft of the correction cited `:45`, `:122` and `:126` for those three fields. Two were
wrong -- the real lines were 45, 123 and 127. Rather than fix the digits, the line numbers were
REMOVED: a field name survives a refactor and a line number does not, and the numbers had
already drifted inside a single edit. That sentence is now in the comment, so the next writer
does not re-add them.

### 3. The risk is smaller than the comment implied, and the reason is worth having

`minor_units` is ZERO, so the stand-in is zero money, and `Money`'s arithmetic refuses to mix
currencies: `checked_add` returns `None` on a mismatch, which is how the refund path rejects a
mixed-currency line (`crates/kasirmu-bridge/src/refunds.rs:146`). A defaulted `tax_amount`
cannot silently corrupt a total -- it can only be compared, and the comparison fails closed.

That was verified rather than assumed: `tax_amount.currency` has **zero** references in the
tree, while `line_total.currency` (the required field) is the one the refund guard reads.

### 4. Pinned, because the doc had drifted once already

`exactly_three_money_fields_use_the_usd_serde_fallback` parses `sales.rs` at COMPILE TIME
(`include_str!`) and asserts the set of fallback fields is exactly those three, plus that the
fallback stays zero money in USD. A move or rename fails the build, not the test.

Verified by breaking it: adding `#[serde(default)]` to `line_total` -- a Money field that must
NOT have it -- reddens the test immediately (at money_tests.rs:1003).

### Verification

```
git grep 'serde(default)' + 3-line read   -> exactly 3 Money fields, all in foundation/src/sales.rs
Money::default() call sites in production -> zero (only its own test at money_tests.rs:778)
tax_amount.currency references            -> zero; line_total.currency is what refunds guard on
cargo doc -p foundation                   -> rc 0, no warnings
cargo test -p foundation                  -> 605 + 23 passed
  fourth field given the attribute        -> pinning test FAILS
```

### Ledger: 165 defined, 165 closed, 0 open.

---

**O-M100 · gates — `check-rbac-citations.py` is wired (`check.sh:736-737`, `dev-ci.yml:1362`) but absent from the standing watch's 20-checker set, so its red was invisible to the campaign cadence; the 2026-12-07 plan-corpus move (`81b39e07b` -> `1683395f3` -> `ded55d5a3`) fed its scan population 31 citation sites it had never seen, and it exited 1 with one substantive misreading** — resolved in §11ZB.

## §11ZB — O-M100: a wired RBAC-citation gate read the permission inventory as a preset, and the corpus move fed it (2026-12-08)

**The instruments, all re-run at HEAD:** the full `scripts/check-*.py` sweep — 29 checkers, 28
green on the first pass. The debt ledger still reads 165 defined / 165 closed / 0 open, and
`check-query-plans.py` still finds no full read of a large table across its 27 probes. **The one
red was a checker the watch does not run.**

`check-rbac-citations.py` is wired — `check.sh:736-737` (gate + self-test) and
`dev-ci.yml:1362` — but it is absent from the standing watch's 20-checker set, so a red here is
invisible to the campaign's cadence. At HEAD it exits 1.

**Cause, and it is a population change rather than new debt.** The gate scans `docs/` only. The
2026-12-07 plan-corpus move (`81b39e07b` -> `1683395f3` -> `ded55d5a3`) relocated the root plan
files into `docs/plans/`, and with them **31 citation sites the gate had never seen**. Rule 1
caught one substantive misreading; Rule 2 caught 30 table-cell citations that
`check-cite-lines.py` cannot grade because they are not backticked.

**The Rule-1 finding was wrong twice over.** `done-todo-restaurant-pos-reliability-part-2.md:711`
cited `rbac_presets.rs:361` — a line that is not a preset but inventory — as the Custom preset's grant of `payments:cash`. Measured against the
source: `PAYMENTS_CASH` is granted at `:119` (Manager), `:177` (Staff) and `:246` (Admin); Owner
holds it by wildcard (`permissions: &["*"]`, `:75`); the inventory occurrence is `:383` — inside
`ALL_ENFORCED` (`:343-441`), which lists KEYS, not role grants. Auditor (`:305-327`) does not
hold it, and **Custom (`:328-334`) does not either** — so the doc's claim was false in fact as
well as in citation, and its Auditor pointer (`:286`) landed inside Admin's span. Corrected in
place; the conclusion survives because the IPC command itself refuses the ungated sidebar row.

**The 30 Rule-2 rows, verified gradable rather than merely wrapped.** After backticking,
`check-cite-lines.py` grades **249 citations: 249 OK, 0 DRIFTED, 0 SYMBOL-GONE** — every
newly-visible citation resolves to the right file and line. The gate now exits 0 and its self-test
and ladder pass.

**The counting lesson this round:** the sweep's first pass misread the gate's exit 1 as an
invocation error (its failing line reads like usage text). A non-zero exit from a wired gate is a
finding until proven otherwise — the same rule §11CG applied to the probe's own blind spot.

### Verification

```
check-rbac-citations.py             -> exit 0 ("853 file(s) read")
check-rbac-citations.py --self-test -> SELF-TEST OK, LADDER OK (7 rungs)
check-cite-lines.py                 -> 249 graded, 249 OK, 0 DRIFTED, 0 SYMBOL-GONE
check-debt-ledger.py                -> 165 defined, 165 closed, 0 open
check-query-plans.py                -> 27 probes, no full read of a large table
28 remaining check-*.py             -> all exit 0
```

### Ledger: 165 defined, 165 closed, 0 open.
