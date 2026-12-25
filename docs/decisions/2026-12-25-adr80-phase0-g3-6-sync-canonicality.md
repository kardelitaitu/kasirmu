---
num: 80
area: sync
title: "ADR-80: Phase 0 G3.6 — platform-sync is canonical; core sync_client and LAN are frozen"
status: ACCEPTED (2026-12-25) - owner declaration; no code moves under this record
---

# ADR-80: Phase 0 G3.6 — platform-sync is canonical; core sync_client and LAN are frozen

**Status:** ACCEPTED (2026-12-25) - owner declaration (Phase 0 gate G3.6); this record
declares where sync work belongs, it does not move any code
**Date:** 2026-12-25
**Owner:** the owner (declaration); sync lane owns enforcement in review
**Related:** ADR-79 (Phase 0 gate rulings G5-G8), `platform/sync` (`platform-sync`),
`crates/kasirmu-core/src/sync_client.rs`, `crates/kasirmu-lan`,
`docs/architecture/codebase-map.md`
**Tags:** phase-0, sync, canonicality, freeze, compatibility, mobile, lan

---

## 1. Context

Three surfaces can each plausibly claim to be "the sync engine": `platform/sync`
(`platform-sync`: offline queue, HTTP transport, push/pull replication, conflict
resolution), `kasirmu_core::sync_client` (the older core-resident client that
`platform-sync` still calls into), and `crates/kasirmu-lan` (the headless LAN event
forwarder to KDS tablet peers over TCP). Without a declaration, every sync slice re-litigates
where it belongs, and fixes land in whichever surface the author opened first — the
divergence class the Phase 0 gates exist to close before beta installs accumulate state.

## 2. The declaration

**D1 — `platform-sync` is the canonical sync engine.** New sync behaviour — queueing,
transport, replication, conflict resolution, appliers — is built in `platform/sync` and
nowhere else. A sync fix that lands outside it needs a stated reason in its commit, not
just a passing test.

**D2 — Core `sync_client` is frozen.** `crates/kasirmu-core/src/sync_client.rs` receives no
new features and no new callers. Bug fixes and compatibility maintenance only, each naming
this ADR. Its existing surface stays available to its current callers (including
`platform-sync` itself) until a later, separately ruled extraction retires it; frozen means
"does not grow", not "deleted by stealth".

**D3 — LAN is bounded and frozen.** `crates/kasirmu-lan` keeps its current bounded role —
headless LAN event forwarding to KDS tablet peers — and does not grow into a second
replication path. No new event families, no store-and-forward semantics, no sync
responsibilities migrate into it. Defects in its current role are fixed; scope is not
negotiated slice by slice.

**D4 — Mobile canonicalisation is Phase 2.** The mobile shell does not depend on
`platform-sync` today (see its row in `docs/architecture/codebase-map.md`), and bringing it
onto the canonical engine is Phase 2 work, not a beta prerequisite. Until then, mobile sync
behaviour is maintained as-is under D2/D3's freeze rules, and no new mobile-only sync
surface is created that Phase 2 would have to unbuild.

**D5 — Six-month compatibility window.** Any breaking change to a sync wire or stored
format keeps the previous form readable for at least six months from the change landing,
so a fleet that updates unevenly keeps replicating. A change that cannot honour the window
is not a slice-level decision; it returns to the owner as its own ruling.

## 3. Consequences

- Review has a citable rule: "new sync code outside `platform/sync`" and "growth in
  `sync_client` or `kasirmu-lan`" are findings against this ADR, not taste.
- The eventual `sync_client` extraction is deferred, not cancelled; D2 keeps its surface
  stable so that extraction stays a move, not a redesign.
- Phase 2 inherits a named task (mobile onto `platform-sync`) instead of discovering the
  gap during a mobile sync incident.
- This declaration is reviewed at the six-month mark (2027-06-25) or when Phase 2 starts,
  whichever comes first; the freezes in D2/D3 do not lapse silently before that review.

## 4. What this ADR does NOT decide

- The internal design of `platform-sync` (queue shape, conflict policy, transport) — other
  records own those (e.g. ADR-69/ADR-79 for the cloud drain, ADR-78 for stock-delta
  dedupe).
- When `sync_client` is extracted or deleted, or what replaces its current callers.
- Any LAN protocol change; D3 freezes scope, it does not version the wire.
