# Billing Policy — kasir.mu subscriptions

**Status:** Approved by the owner, 2026-12-25 (Phase 0, G4). This file is the
record of the billing declarations; it is policy, not a description of
automation. Where a rule below says "manual", an operator performs it —
do not assume code enforces it until a change says so.

**Not duplicated here:** the price book and the proposed commercial model
live in [`docs/plans/_active/todo-pricing-model.md`](../../docs/plans/_active/todo-pricing-model.md)
and the authoritative tier definitions in
[`docs/guides/user/subscription-tiers.md`](../../docs/guides/user/subscription-tiers.md).
Deploy-time environment values and their checklist live in
[`DEPLOY.md`](./DEPLOY.md) §7.1 (step 8) and §11.7, with the go-live
sequence in
[`docs/operations/go-live-checklist.md`](../../docs/operations/go-live-checklist.md).
This file links to those instead of restating amounts or env values, so
there is exactly one place each can drift.

## 1. Billing unit and plan identifiers

- **Beta: per-account.** One subscription covers the account; there is no
  per-location charge during the beta/pilot.
- **Post-pilot: per-location.** After the pilot, the location becomes the
  billable unit (the model sketched in `todo-pricing-model.md`). The switch
  is a deliberate, announced migration — not a silent reinterpretation of
  existing subscriptions (see grandfathering, §2).
- **Internal plan identifiers are stable:** `free`, `plus`, `pro`,
  `premium`, `enterprise`. Display names may change; these ids are frozen
  across licence, quota, webhook, and billing logic, and a rename of an id
  is a breaking migration, not a copy edit.

## 2. Minimal subscription policy

- **No proration.** Plan changes take effect from the next billing period.
  An upgrade is paid as a full new period at the new plan's price — no
  prorated charge and no credit for the unused remainder of the old period —
  and the licence expiry extends by the purchased period.
- **Grandfathering: 12 months.** When prices change, existing paid
  customers keep their current price for 12 months from the change before
  the new price applies to them.
- **Refunds: manual, 14 days.** A refund may be granted manually within
  14 days of payment. Granting one downgrades the licence accordingly;
  a refund never leaves the paid tier in place.
- **Dunning: grace to expiry, with reminders.** A failed renewal does not
  cut a licence before its paid expiry: the subscription runs to expiry
  (grace), renewal reminders are sent during that window, and only an
  unpaid expiry ends the paid tier.

## 3. Market scope and payment providers

- **Indonesia-only beta.** The beta sells to the Indonesian market only,
  through Midtrans (IDR).
- **Paddle is deliberately disabled** until there is a global cohort to
  serve. This is a decision, not an unfinished integration: do not
  "fix" it by pasting placeholder or product (`pro_…`) ids into
  `PADDLE_PRICE_TIERS` — checkout fails safe on those by design, and
  the server runs with `PADDLE_ENABLED=false` (declared disabled mode:
  boot succeeds without Paddle secret/tiers, webhook answers 503,
  Midtrans unaffected; see `DEPLOY.md` §7.1). Enabling Paddle is its
  own go-live, with real
  `pri_…` price ids, when the global cohort exists.
- **Deploy env checklist:** before any license-server deploy, verify the
  deployed `MIDTRANS_PRICE_TIERS` (and, at Paddle enablement,
  `PADDLE_PRICE_TIERS`) against the canonical maps in
  [`DEPLOY.md`](./DEPLOY.md) §7.1 step 8 and the pre-flight in §11.7 —
  that checklist is the pointer; the values are not restated here.
