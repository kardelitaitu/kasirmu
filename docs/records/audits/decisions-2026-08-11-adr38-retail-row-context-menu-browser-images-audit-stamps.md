# Audit stamps relocated from `docs/decisions/2026-08-11-adr38-retail-row-context-menu-browser-images.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: PASS (0 findings) · First re-audit since 2026-09-29; the prior stamp is merged below. CLEAN — this is the most completely implemented of the four ADRs audited in this batch, and every anchor resolves at the exact coordinate the ADR names, including two line numbers: `tauri-plugin-opener = "2"` is at `Cargo.toml:138` and consumed via `{ workspace = true }` at `apps/desktop-tauri/Cargo.toml:72`, exactly as the prior stamp recorded. D1–D4 artifacts all present: `ui/src/features/retail/RetailProductContextMenu.tsx`, its test `ui/src/__tests__/RetailProductContextMenu.test.tsx`, the required API wrapper `ui/src/api/browser.ts` (exporting `openProductImagesScoped`, :3/:60), the command `apps/desktop-tauri/src/commands/browser.rs` (`open_product_images_scoped`, 25 hits), and all three capability files with `opener:allow-open-url`. · NO REPAIR NEEDED. The pre-rebrand `apps/desktop-client/` / `apps/tablet-client/` paths the prior stamp fixed are confirmed correct at HEAD (neither old app dir exists; both `-tauri` dirs do). · RECORDED, not drift: the Context section's "No product images exist" premise is HISTORICAL — `crates/kasirmu-core/migrations/20260901_product_images.sql` exists, which is the exact seam D2 predicted; the prior stamp already noted this and correctly left the Context as the record of what was known. · NOT re-measured: the commit hashes, the exact FTL key names, and the runtime behaviour of the opener call (needs a running app). -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:
Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · Clean pass — D1–D4 all shipped and every named artifact exists. The context-menu component is real (`ui/src/features/retail/RetailProductContextMenu.tsx`, with `ui/src/__tests__/RetailProductContextMenu.test.tsx` covering it), the API wrapper the project rule requires is `ui/src/api/browser.ts`, the Tauri command `open_product_images_scoped` is in `apps/desktop-tauri/src/commands/browser.rs`, and the D3 plugin wiring is exactly as described — `tauri-plugin-opener = "2"` in the root `Cargo.toml:138`, consumed via `{ workspace = true }` at `apps/desktop-tauri/Cargo.toml:72`. The command module's own doc comment describes the https-only, percent-encoded contract the ADR mandates, so the security claim in D3 is enforced in the code rather than only asserted. · REPAIRED: the three capability-file and two `lib.rs` paths, which named `apps/desktop-client/` and `apps/tablet-client/` — both renamed, to `apps/desktop-tauri/` and `apps/mobile-tauri/`. The ADR also writes `apps/*/capabilities/*.json` generically in one place, which still reads correctly and was left alone. · The "No product images exist" premise in Context is now HISTORICAL rather than current: `product_images` shipped via `crates/kasirmu-core/migrations/20260901_product_images.sql`, which is the exact seam D2 predicted ("stored product images plug in at the same seam"). I have not edited the Context section, because for a decision record the Context is the record of what was known when the decision was made, and D2 explicitly scopes the work as the web-search fallback — a reader checking whether the feature is done should read Implementation Status, which is correct. Noted here so nobody reads the Context as a present-tense claim. · NOT re-measured: the commit hashes and the exact FTL key names.
-->
---
num: 38
area: products
title: ADR #38: Retail POS Row Context Menu — View Product Images in Browser
status: Implemented (2026-08-12)
---

> last audited 11-08-26 by docs-auditor
