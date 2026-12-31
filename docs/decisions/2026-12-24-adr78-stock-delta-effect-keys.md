---
num: 78
area: sync
title: "ADR-78: A merged stock delta is deduped by its payload, not by its winner id"
status: ACCEPTED (2026-12-25) — owner ruling; Option A implemented (`7c5f91f0f`), finding PARTIAL
---

# ADR-78: A merged stock delta is deduped by its payload, not by its winner id

**Status:** ACCEPTED (2026-12-25) — owner ruling, Option A. Implemented `7c5f91f0f`: a merged stock payload is receipt-keyed by `stock-merge:<smallest sku>:<sha256 of the canonical merged deltas>` (`merged_stock_effect_key` in `platform/sync/src/queue/appliers_envelope.rs`), pinned by `merged_stock_delta_redelivered_under_fresh_id_dedupes_by_payload`; the winner id stays fresh and flat deltas keep no key. The sections below are the record as proposed; this line and §6 carry the outcome.
**Date:** 2026-12-24
**Recorded against:** branch `0.0.43` (freeze window to 2026-12-31)
**Owner:** sync lane after the ruling; implementation landed `7c5f91f0f`
**Related:** SYNC-DELTA-NO-EFFECT-KEY-01 (`docs/records/findings/audit-open-findings.md`), ADR-74…77, `docs/plans/_active/plan-freeze-window-0.0.42.md` §3.6
**Tags:** sync, crdt, idempotency, ledger

---

## 1. Context

`remote_effect_key` returns `None` for `stock.adjusted`
(`platform/sync/src/queue/appliers.rs:592`), and the arm applies sub-deltas relatively
(`platform/sync/src/queue.rs:431`). A replay under the same item id is caught by the receipt —
but when two terminals merge stock deltas, `resolve_stock_crdt` mints a **fresh** id for the
union of the two sides (`platform/sync/src/conflict.rs:291`). The originating peer therefore
receives its own deltas back under an id it has never seen and applies them again.

The obvious repair — make the merge id deterministic (a hash of both origins + the merged
payload) — was attempted on 2026-12-24 and **reverted**: it breaks the deliberate pin
`crdt_merge_mints_a_fresh_winner_id_each_call`
(`platform/sync/src/conflict_proptests.rs:355-361`), whose message says the match would mean
"the merge became idempotent and callers deduping on the winner id would silently drop a
delta". The fresh id is the contract; the gap is on the **receiving** side, which has no
ledger that can recognise a redelivered merge.

## 2. Options

**A — payload-hash effect key (recommended).** When the applier sees a *merged* stock
payload, derive the effect key from the payload itself: `stock-merge:<sku>:<sha256(canonical
serialization of the merged deltas)>`. The receipt then dedupes a redelivered merge no matter
which id it arrives under, while a genuine re-merge (both sides moved again → a different
union) gets a new key. The winner id stays fresh, so the pin holds untouched.

**B — mutation-id ledger.** A table of applied `(origin, mutation_id)` pairs. Correct and
general, but it is a schema change (deferred under the freeze), grows without bound unless
pruned, and would be the second ledger beside the receipt.

**C — per-origin sequence watermarks.** Requires an additive sequence field on the wire
(peers ignore unknown fields today), and tracks the highest applied sequence per origin.
Defeats redelivery of any *old* delta, not only merges; no schema change, but it is a wire
contract change and needs both shells to emit it.

## 3. Recommendation

**Adopt A now; keep C as the follow-up for stale-delta redelivery beyond merges; B is
post-freeze.** A is receiving-side only, needs no wire or schema change, and can be pinned
with one test: a merged delta delivered twice under different ids must leave the stock net
unchanged on the second apply — a mutation that disables the payload key doubles the second
delta and fails with `left: <2×>, right: <1×>`.

**Rejected:** deterministic winner ids (refuted above), and deduping relative deltas under a
fixed item id (the receipt already does that; the gap is exactly the fresh-id path).

## 4. Consequences

- The receipt table gains merge keys; its existing prune/retention covers them like any other.
- A *semantically identical* later merge (both sides returning to the same net) is deduped —
  which is correct, not a loss: the effect is the same.
- Relative deltas remain non-commutative with discounts applied elsewhere; A does not change
  that, it only makes redelivery safe.

## 5. What this ADR does NOT decide

- Option C (per-origin sequence watermarks) remains the follow-up for stale-delta
  redelivery beyond merges; it is not decided or implemented here.
- Option B (a mutation-id ledger) remains a post-freeze schema option, not adopted.
- Flat, non-envelope deltas deliberately keep no effect key: two distinct identical
  adjustments are two effects, and keying them by payload would suppress the second.

## 6. Status of the underlying finding

`SYNC-DELTA-NO-EFFECT-KEY-01` is **PARTIAL** (2026-12-25, `7c5f91f0f`): a redelivered
merged stock delta dedupes by payload hash under any winner id, with the pin named in
the status line above; the finding stays partial for the flat-delta and stale-redelivery
territory §5 leaves open. This ADR remains the record of why the payload, not the
winner id, names the merged effect. Canonicalised 2026-12-30 (`ed68587bc`): the readable prefix is the smallest sku in the union, not the first in slot order, so a multi-sku union merged with its sides swapped dedupes instead of re-applying; single-sku keys are byte-identical to the original form. Canonicalised further 2026-12-30 (`cae30788a`): numbers in the canonical form are value-canonical — integers verbatim (existing keys byte-identical), integral floats folded to the integer they equal (`10.0`/`1e1` → `10`, `-0.0` → `0`), exactness-checked so a large integer and its nearest float stay distinct. A merge redelivered after a float-typed relay re-serialised it now hits its receipt instead of re-applying; envelope sides likewise dedupe by canonical form, so a respelled duplicate side collapses. One-time caveat: a merge first applied before this change under a float spelling holds a verbatim-spelling receipt and can re-apply once if redelivered after upgrade.
