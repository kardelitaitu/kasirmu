# Audit stamps relocated from `docs/decisions/2026-07-13-sync-performance-compression-batching.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 10
area: sync
title: ADR #10: Sync Performance Strategy
status: Implemented (all 3 phases complete as of 2026-07-15)
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 4 minor) · Fresh full audit of this decision record; the 2026-09-29 stamp and the 2026-07-24 marker are merged below as original evidence. · Correction note added; body left as the decision. REPAIRED (minor, coordinate drift): the `SyncPriority` path `crates/oz-core/src/offline.rs` → `crates/kasirmu-core/src/offline.rs:12` (rebrand); migration `073_offline_queue_priority.sql` no longer exists as a file — the numbered series was consolidated, and the column survives as `offline_queue.priority INTEGER NOT NULL DEFAULT 1` in `crates/kasirmu-core/migrations/20260813_init.sql`; the addendum's `apps/tablet-client/…` paths → `apps/mobile-tauri/…` and `apps/desktop-client/…` → `apps/desktop-tauri/…`; `oz-cloud-server` labelled as the decision-time name. VERIFIED UNCHANGED AT SOURCE: `MAX_BATCH_BYTES = 64*1024` (`platform/sync/src/lib.rs:151`), `build_batches` (`:162`, consumed `:627`), gzip (`platform/sync/src/transport.rs:336`), `SyncError::AnchorExpired` (`lib.rs:96`, `transport.rs:500`, `daemon_tick.rs:474`), `/metrics` + `/health` (`apps/cloud-server/src/main.rs`), all three phase specs present, `WAKEUP_DEBOUNCE = 1_500ms` (`platform/sync/src/daemon.rs:46`) with `nudge()` at `:797` and the PG twin at `pg_daemon.rs:770`, `sync_wakeup` select arm (`apps/mobile-tauri/src/lib.rs:661`). NOT re-measured: the phase commit counts (12/7/12, "31 total") and the sizing/cost table — dated planning figures. · Body left as written: an ADR records what was decided, not where things ended up — the repairs above are dated correction notes and dead-path fixes in present-tense contexts only. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence:

Superseded audit marker (2026-07-24, body kept verbatim) · Hermes-Agent · status: ACCURATE (0 findings, claims verified) · MAX_BATCH_BYTES=64KB at platform/sync/src/lib.rs:751; gzip compressed (transport.rs:124 .gzip(true)); AnchorExpired variant present; build_batches present; SyncPriority enum (0=Critical,1=Normal,2=Low) in crates/oz-core/src/offline.rs; migration 073_offline_queue_priority.sql exists; /metrics + /health endpoints in apps/cloud-server/src/main.rs; all 3 phase spec files exist

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, with line drift only. The specific numbers this ADR fixes still hold: `MAX_BATCH_BYTES` is `64 * 1024` at `platform/sync/src/lib.rs:151` (the 2026-07-24 stamp cites `:751`, ordinary drift in a file that has grown) and is consumed where the stamp says at `:609` inside `build_batches`. The gzip compression on the transport path and the `AnchorExpired` anchor variant are both present in `platform/sync/src/daemon.rs`. All three phase spec files the stamp confirms still exist, so this is a decision with its implementation record intact rather than an orphan. · The ADR status checker reports no drift for this row, and the front matter "Implemented (all 3 phases complete as of 2026-07-15)" is consistent with the index. · Left as written, including the `crates/oz-core` reference for SyncPriority (now `crates/kasirmu-core/src/offline.rs`) and the numbered migration `073_offline_queue_priority.sql` belonging to the retired sequential series. This is a decision record; its paths are how the decision was written down. · The 2026-07-24 Hermes stamp is retained as original evidence, re-labelled rather than superseded, and the stacked status lines under the old footer are collapsed to a single machine-read line.

-->

> last audited 11-10-26 by docs-auditor
