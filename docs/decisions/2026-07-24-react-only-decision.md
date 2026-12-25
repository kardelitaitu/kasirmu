---
num: 43
area: ui
title: ADR #43 – React‑only UI decision
status: Accepted (2026-07-24)
---

<!-- Audited — full stamp history: docs/records/audits/decisions-2026-07-24-react-only-decision-audit-stamps.md -->

# ADR #43 – React‑only UI decision

**Status:** Accepted (2026-07-24)

**Date:** 2026‑07‑24

## Context
- The project originally planned a migration from React to SolidJS (see `ARCHITECTURE.md`).
- Approximately 200 UI tests, a full component library, and many integrations already exist for React 18.
- No SolidJS code has been written yet; the migration is only a *planned* footnote.

## Decision
- Stay with **React** as the UI framework for the foreseeable future.
- Remove the SolidJS migration footnote from `ARCHITECTURE.md`.
- Document the decision in this ADR (**#43** — the body originally said "number 30", which is the *other* ADR in this directory, "Domain Module Extraction"; the front matter `num: 43` is correct and this is the React-only decision) and treat it as the authoritative record.

## Consequences
- **Positive:** No disruption to the current development flow; we can continue delivering the beta on schedule.
- **Negative:** The long‑term architectural goal of a framework‑agnostic UI is postponed. Future migration to SolidJS would require a separate effort later.
- **Action items:**
  1. Update `ARCHITECTURE.md` to show `React` only in the frontend table.
  2. Add this ADR to `docs/decisions/`.
  3. Ensure CI and documentation reference the updated architecture.

> last audited 11-10-26 by docs-auditor
