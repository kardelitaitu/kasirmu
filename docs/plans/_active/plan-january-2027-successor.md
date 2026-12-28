# Plan: January 2027 successor — freeze closed, PP 33/2026 first, Wave 3, ARCH-01

<!-- Status: ACTIVE (declared 2026-12-26 by maintainer ruling)
     · Owner: team-leader lane (sequencing); each programme names its implementing lane
     · Window: 2027-01-04 → 2027-02-12, with the PP 33/2026 effective date 2027-01-16
       as the only hard external deadline inside it. -->
<!-- Created: 2026-12-26 · Recorded against: branch 0.0.43 -->
<!-- Governing records: docs/plans/_active/plan-freeze-window-0.0.42.md (superseded by
     this plan), docs/plans/_backlog/plan-wave3-post-freeze-scheduling.md,
     docs/plans/_backlog/plan-arch01-cloud-drain.md, ADR-79 (ARCH-01 decisions). -->

**Acceptance command (window exit, 2027-02-12):** every programme exit criterion below
met or explicitly carried as a named exception, and `bash scripts/check.sh` green at a
quiet tree. A programme is not done because its week ended; it is done when its own
acceptance evidence exists.

---

## 1. The freeze is over

The 0.0.42 freeze window (2026-12-15 → 2026-12-31,
`docs/plans/_active/plan-freeze-window-0.0.42.md`) is **declared superseded effective
2026-12-26**, by maintainer ruling, ahead of its nominal close. Grounds, stated plainly:

- It was superseded in fact on 2026-12-25, when v0.0.43 merged to `main` via PR #147
  and the tree continued past the version the declaration names.
- Work since then — specta IPC migration, generated shell shims, mobile fat-file
  deletion, bridge coverage slices — is refactor and test-hardening work that exceeds
  the freeze's permitted scope (critical fixes, test hardening, release automation).
  Continuing to schedule it under a freeze label would make the label false. The honest
  act is to close the freeze and govern January with this plan instead.

**Interim disposition.** Between the v0.0.43 merge (2026-12-25) and this declaration,
the 0.0.42 declaration's invariants (schema, money, DB writes, IPC parity, contract
ladder) and its P0–P3 triage are deemed to have continued in force over the merged
tree, correction-forward. Nothing in this declaration retroactively licenses a change
that broke an invariant; any such change found later is a defect to fix, not a
precedent.

**What carries forward unchanged.** The invariants themselves, the coverage-floor
ratchet discipline (floor = measured − 2, canonical measurement decides, no floor or
ceiling weakened to pass), the shell/core ceiling policy (raises only with paired
extraction or named attribution), and the shared-checkout commit rules. Closing the
freeze ends the scope restriction, not the engineering discipline the freeze was
protecting.

**What does not carry forward.** The freeze's permitted-work list. From 2026-12-26,
feature, refactor, and migration work is schedulable under this plan's sequencing
rules — subject to each programme's own entry criteria below, which are not waived by
the freeze closing.

The freeze plan file stays in `_active/` with a superseded header pointing here until
its close criteria are recorded or formally dropped; it is not silently deleted, and
its unmet criteria (notably a single continuous quiet-tree `bash scripts/check.sh`)
are carried into §5 below rather than absorbed without mention.

---

## 2. January sequencing, in one paragraph

Three programmes want the same lanes in January: PP 33/2026 compliance, Wave 3, and
ARCH-01 cloud drain. They are sequenced, not run as three parallel starts. **PP
33/2026 goes first** because it alone has a hard external date: the regulation takes
effect 2027-01-16, and items that must exist by then cannot slip. **Wave 3** starts
2027-01-04 only for its no-schema slices and only if its entry criteria are met; its
schema slices slide behind PP 33 week 1 rather than competing with it. **ARCH-01**
drain slices 3–4 start after PP 33 week 1, because the drain touches tenant data
paths that the PP 33 purge and consent work is simultaneously defining — building the
drain before the purge semantics are settled would bake in a second migration.

---

## 3. Programme 1 — PP 33/2026 (starts 2027-01-04, hard date 2027-01-16)

Audit position at scheduling: engineering controls are strong; exposure is paper and
process (consent capture, data-processing terms, rights mechanism, sub-processor
disclosure, tenant deletion completeness, records of processing). The plan below is
the January schedule agreed 2026-12-25; it is recorded here so it lives in-repo, not
only in lane notes.

| Week | Work | Exit evidence |
|---|---|---|
| Jan 4–8 | Per-tenant cloud purge design + build start (long pole, 1–3 weeks); consent capture + evidence on all signup paths; hosting region / transfer basis confirmed; quick wins — metrics endpoint authentication, diagnostics redaction, sub-processor disclosure | Purge design recorded; consent evidence stored per signup; region fact documented from provider, not assumed |
| Jan 11–15 | Merchant DPA + controller/processor split (with counsel); ROPA, DPIA, DPO-need assessment; privacy/terms rewrite (en/id) matching actual code behaviour | DPA text counsel-reviewed; ROPA exists; published texts diff-checked against code paths they describe |
| Before Jan 16 | Breach playbook (3×24h notification templates, register, tabletop exercise); data-subject rights intake + runbook; retention jobs; marketing opt-in/unsubscribe | Tabletop run recorded; rights intake reachable from product and website; retention jobs scheduled and observed once |

Items 1–7 of the audit list are closable before the effective date if work starts
2027-01-04; the tenant purge build is the long pole and is the one item permitted to
run past Jan 16, provided its design and interim manual procedure exist by then.
Anything not closed by Jan 16 is named as an exception with an owner and a date —
not silently reclassified as done.

**Lane rule:** PP 33 work pre-empts Wave 3 schema slices and ARCH-01 slices 3–4 for
shared lanes (sync/cloud, license-server, website) until the Jan 16 items close.

---

## 4. Programme 2 — Wave 3 (2027-01-04 → 2027-02-12)

Governed by `docs/plans/_backlog/plan-wave3-post-freeze-scheduling.md`; this plan
changes only its start conditions, not its slice order or content.

- **Entry criteria are not waived by the freeze closing.** Before slice 1: freeze
  close criteria recorded or named as exceptions (§6), a quiet-tree
  `bash scripts/check.sh` baseline, and per-migration ask-first approval for each
  schema slice. The ADR-76/ADR-77 ruling criterion is **met**: both were accepted
  by maintainer ruling on 2026-12-25 (ADR-76 Option A with truncate rounding;
  ADR-77 Option A, group by currency) and their status lines now say so. That
  acceptance schedules their Wave 3 slices; it does not waive ADR-76's migration
  approval or claim either implementation has landed.
- **No-schema slices may start Jan 4** (reprint D3 read path, ADR-77 drawer grouping)
  in parallel with PP 33 week 1, since they touch receipts/reports lanes PP 33 does
  not need.
- **Schema slices stay serial and slide behind PP 33 week 1:** tenant-unique,
  ADR-76 loyalty currency, ADR-64 tender vocabulary — one per week, in the Wave 3
  plan's order. If PP 33 week 1 overruns, Wave 3 schema weeks slide; PP 33 does not.
  They also slide behind ARCH-01 drain slices 3–4 for any shared cloud/PG lane
  (§5): the drain writes tenant sales data under the purge semantics, so it is
  sequenced before further cloud schema change, not interleaved with it.
- Wave exit remains 2027-02-12 per the Wave 3 plan's acceptance command; sliding
  schema weeks consume Wave 3's own tail, not PP 33's or ARCH-01's.

---

## 5. Programme 3 — ARCH-01 cloud drain (after PP 33 week 1)

Governed by `docs/plans/_backlog/plan-arch01-cloud-drain.md` and ADR-79 (enrich
producer, PG-only materialization, refund/void-before-sale retryable, no pilot
backfill). Slices 0–2 and producer enrichment already landed unwired; slices 3–4
(wiring the drain into the push transaction, day-bucket store-local) start **after
PP 33 week 1**, for the reason in §2: purge and consent semantics first, then the
drain that writes tenant sales data under them.

**Cloud-lane order, stated once so the three programmes cannot each read
themselves first:** (1) PP 33/2026 items that must exist by 2027-01-16;
(2) ARCH-01 drain slices 3–4, starting after PP 33 week 1 on lanes the Jan 16
items do not need — if a lane is contended, PP 33 wins until those items close;
(3) Wave 3 schema slices on shared cloud/PG lanes, serial in Wave 3 order.
Wave 3 no-schema slices (reprint D3, ADR-77 grouping, TOP-PIN) run in parallel
only where their surfaces are disjoint from the lane above them; a shared
surface means the higher item goes first and the lower slides, never that both
start.

Acceptance remains the ARCH-01 plan's command: a queued `complete_sale` pushed to
`/api/sync/push` appears in the cloud daily-revenue aggregate, a retried push does
not double it, a malformed item rejects only itself, and a foreign tenant cannot
land a sale under another tenant's id. ARCH-01 stays OPEN in the findings register
until that passes.

---

## 6. Carried criteria and open items

- **Quiet-tree full matrix:** a single continuous `bash scripts/check.sh` green at a
  quiet tree was owed at freeze close and is carried here as the January baseline
  criterion (Wave 3 entry, §4). It is recorded when run, with step count and duration;
  banded runs do not substitute.
- **Freeze plan disposition:** once its close criteria are recorded or dropped by
  name, `plan-freeze-window-0.0.42.md` moves to `_done/` with the `done-` prefix
  earned by that recording, or is archived as superseded with a dated header. It does
  not stay in `_active/` past January.
- **Provisioning on the release critical path** (maintainer-held, not lane work):
  signing secrets before the next `v*` tag; license-server deploy environment
  (`PADDLE_ENABLED=false` until Paddle price ids are real, canonical Midtrans tier
  amounts) before the next deploy. January programmes assume no signed release is
  blocked on lane work; if provisioning slips, release dates slip, programme dates do
  not silently absorb it.
- **Coverage:** canonical workspace baseline is measured (2026-12-26, Phase 0:
  snapshot `847b991d3`, identical denominators `141414` lines: run1 82.93%
  (117281), run2 82.89% (117213), regions 81.60% / 81.55%; 38 floors and the 43-package workspace-membership guard green;
  UI pair `67f5709eb`, 90.96% lines, 34 area floors green; recorded in
  `scripts/coverage-floors.json` `_measured_workspace_2026_12_26` and archived as
  `docs/plans/_done/done-plan-coverage-completeness.md`). Bridge floor ratchets
  continue per measurement. No January programme may lower a floor or raise a ceiling
  without the recorded-act discipline in §1.

---

## 7. What this plan does not decide

Pricing, tier packaging, and support-claim wording are maintainer decisions recorded
elsewhere; this plan schedules engineering programmes only. PP 33/2026 legal
interpretation (controller/processor split, DPO need, transfer basis) is counsel's
call — the plan schedules obtaining it, it does not pre-answer it. Wave 3 slice
content and ARCH-01 design are governed by their own plans and ADRs; where this plan
and those files disagree on sequencing, this plan governs January and the disagreement
is fixed in the other file, not left standing.
