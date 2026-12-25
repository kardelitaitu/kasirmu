# Audit stamps relocated from `docs/decisions/2026-09-02-adr43-cloud-sync-performance-scaleout-roadmap.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 43
area: cloud
title: ADR #43: Cloud Sync Performance & Scale-Out Roadmap
status: Implemented (D1–D4, D7, D9-ready) — remaining items deferred or infra-only (2026-09-02)
---
<!-- Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 257 lines, no audit stamp, no footer, no marker. Front matter reads Implemented for D1–D4, D7 and D9-ready, with the remaining items characterised as deferred or infra-only (2026-09-02) — an unusual and welcome precision, naming which decision numbers landed rather than claiming blanket completion. The sync performance surface it governs is real and heavily exercised: the `MAX_BATCH_BYTES` batching constant, the gzip transport path, the `SyncPriority` enum and the `AnchorExpired` variant verified in ADR-10 (round 16) are the same machinery this roadmap scales, and the `platform/sync/tests/` integration suite it names is present. · IT IS ALSO THE DOCUMENT THAT GAVE THE EDGE RELAY SPEC ITS PREMISE. `docs/specs/_active/0049-edge-relay-network.md`, audited in round 7, opens by depending on ADR #43 for origin optimisations and is the concrete plan for putting cheap VPS relays in front of the origin this roadmap optimises. The dependency is declared from the spec side, not the ADR side, and the spec also cites Spec 0046b for the content-addressed images that make image caching safe. That chain — origin optimisations here, relay deployment there — is the largest performance design in the repository and it is documented in two files under two different owners, with the link running in one direction only. Recorded as a navigation observation. · NOT re-measured: any latency or throughput figure, which are point-in-time measurements of a deployed service and belong to a benchmark run rather than a documentation audit. · Status checker reports no drift for this row. Body left entirely as written; stamp and footer added. -->

> last audited 29-09-26 by docs-auditor
