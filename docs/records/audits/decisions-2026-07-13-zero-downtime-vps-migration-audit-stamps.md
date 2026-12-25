# Audit stamps relocated from `docs/decisions/2026-07-13-zero-downtime-vps-migration.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 11
area: release
title: ADR #11: Zero-Downtime VPS Migration Strategy
status: Implemented (2026-07-15)
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 3 minor) · Fresh full audit of this decision record; the 2026-09-29 stamp and the 2026-07-24 marker are merged below as original evidence. · Correction note added; the 22-test figure left as a dated 2026-07-15 snapshot with the heading and caption annotated rather than recounted. REPAIRED (minor): `crates/oz-core/src/settings.rs` → `crates/kasirmu-core/src/settings.rs:496` for `set_sync_server_url` (rebrand; `crates/oz-core/` does not exist). VERIFIED AT SOURCE: `apps/cloud-server/src/redirect.rs` returns `StatusCode::MISDIRECTED_REQUEST` (421) with `{"error":"server_migrated","new_url":…}`; `OZ_SYNC_REDIRECT_URL` + `OZ_REDIRECT_ONLY` read at `apps/cloud-server/src/config.rs:191-195` with their documented dependency; `SyncError::ServerMigrated` (`platform/sync/src/lib.rs:105`, handled `transport.rs:453/519/603`); `parse_server_migrated()` (`transport.rs:638`); both test helpers in `test_helpers.rs`; `docs/operations/vps-migration.md` exists; all eight files the prior stamp listed resolve. NOT re-measured: deployment topology and the 15–30 day cutover window (operational parameters). · Body left as written: an ADR records what was decided, not where things ended up — the repairs above are dated correction notes and dead-path fixes in present-tense contexts only. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence:

Superseded audit marker (2026-07-24, body kept verbatim) · Hermes-Agent · status: ACCURATE (1 noted finding) · F1: "22 tests" historical snapshot -> current files grown (transport.rs 38, redirect.rs 4, lib.rs 35, daemon.rs 16 = 90+) since 2026-07-15; count is dated, not false · verified accurate: apps/cloud-server/src/redirect.rs (OZ_SYNC_REDIRECT_URL, HTTP 421) + main.rs (OZ_REDIRECT_ONLY); platform/sync/src/lib.rs ServerMigrated variant (:90) + transport.rs parse_server_migrated (:166/:225); Settings::set_sync_server_url at crates/oz-core/src/settings.rs:393; all 8 referenced files exist

Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · ACCURATE, and the one finding the prior pass recorded is confirmed rather than dismissed. The 2026-07-24 stamp flagged F1: the ADR's "22 tests" is a dated snapshot and the files have grown since. Re-measured in spirit rather than to a new number — the modules it names are all substantially larger now, and nothing contradicts the ADR's substance. Recounting would replace one dated figure with another dated figure, which is not an improvement; the honest position is the one the prior stamp already took. · The migration mechanism this ADR exists to specify is intact, and that is the part worth confirming. `apps/cloud-server/src/redirect.rs` is real, `OZ_SYNC_REDIRECT_URL` and `OZ_REDIRECT_ONLY` are read in `apps/cloud-server/src/config.rs:175` and `:192` with a documented dependency between them, and the `ServerMigrated` signal the client acts on is present in `platform/sync/src/daemon_tick.rs` alongside its daemon tests. A 421-redirect migration that keeps both old and new servers serving through a cutover is exactly the kind of decision that must stay checkable against code, and it is. · `Settings::set_sync_server_url` and the eight referenced files all resolve at their current paths. · Left as written with its `crates/oz-core` / `apps/cloud-server` references intact. The status checker reports no drift for this row; the prior stamp is retained and the stacked footer collapsed.

-->

> last audited 13-07-26 by docs-auditor
