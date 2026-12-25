# Audit stamps relocated from `docs/decisions/2026-10-02-adr64-tender-vocabulary-and-offline-tender-state.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 64
area: payments
title: "ADR-64: The Tender Vocabulary and the Offline Tender State — one classification per payment, and no electronic tender settles on trust"
status: Proposed (2026-10-02) — MOSTLY LANDED. D1's `method` vocabulary, D2's union unification, D3's two-phase `PaymentResult` and D4's `gateway_status` vocabulary have SHIPPED (migrations `20261017_payments_method_check.sql` and `20261018_gateway_status_adr64_vocabulary.sql`; the UI side landed in `4de069c47`, the payment types in `e2a323dfa`). STILL TO BUILD: D1's `method_kind`/`method_mode` classification columns do NOT exist anywhere (0 hits tree-wide), and D4's RULES 1–4 (who may write `settled`, what sets `settled_at`/`settled_by`) are not enforced by anything. Read this record as: the vocabulary and the presentation types shipped; the classification axis and the state machine did not. Amended 2026-10-07 and re-measured 2026-10-11 — see §2.2.
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 4 minor) · Re-audit of a record whose STATUS had gone stale in the favourable direction: it read "mostly TO BUILD … D1's method_kind/method_mode columns do not exist", but four of six decisions have SHIPPED — the twelve-value method CHECK (20261017_payments_method_check.sql), the nine-value gateway_status CHECK (20261018), the canonical UI union (ui/src/api/types/payment.ts:8, replacing the two duplicates this record tabulates), and the two-phase PaymentResult with PaymentPhase (kasirmu-payment/src/types.ts:54/:110, plus the Deferred fallback fix at registry.rs:147). Repaired: the front-matter and body status lines; the §1.1 table's two TypeScript rows; §1.2's "still hardcoded, still six values" (now false — the array is gone, replaced by useLocalPaymentRails); §1.3 scoped to its date; D1/D2/D4 gained dated status notes; and a new §2.2 tabulates all ten decision parts with per-row evidence. Kept deliberately unchanged: every measurement in §1 that was true on 2026-10-02, and the argument of every decision. Also verified and left alone — the two claims this record is built on still hold: §1.3's boolean PaymentResult (success: bool is still at types.rs:108) and §1.1's unconstrained columns (20260813_init.sql:367 and :371 still show them). STILL UNBUILT and recorded as such: method_kind/method_mode (zero tree-wide hits), D4's four state rules (no production path writes gateway_status; payments.settled_at has one narrow writer, method='credit'), and TenderState (defined at types.rs:69, referenced outside its own test by nothing). NOT re-measured: whether the migrations run clean from a zero state, the backfill assertion, and the second-market proof. -->

> last audited 11-10-26 by docs-auditor
