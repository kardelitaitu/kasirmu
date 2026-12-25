# Audit stamps relocated from `docs/decisions/2026-07-20-voice-controlled-checkout-research.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor) · Repaired: all four References were dead at the paths written — `docs/security/lua-sandbox-audit.md` → `docs/records/audits/security/lua-sandbox-audit.md`, `docs/plugin-guide.md` → `docs/guides/developer/plugin-guide.md`, `crates/oz-hal/examples/custom_barcode_scanner.rs` → `crates/kasirmu-hal/...`, `docs/a11y.md` → `docs/records/superseded/a11y.md` (all four targets verified present). Added a dated path note recording two further facts: the architecture sketch's `scripts/examples/voice_checkout.lua` was never created, and no `voice` permission exists in the plugin manifest or the RBAC registry (`platform/core/src/permission_registry.rs` has no `voice` key) — consistent with deferral, and with this survey having no downstream effect recorded in the tree. NOT re-measured: the ASR option comparison and accuracy figures. -->

<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim:
> Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file: 97 lines, no audit stamp, no footer, no marker. A research document on voice-controlled checkout, and the smallest of the four 2026-07-20 research files. Its falsifiable surface is external (speech-to-text options, accuracy claims, hardware), not repository claims, so the honest audit scope is narrow -- and unlike the other three research documents in this batch, this one appears to have had NO downstream effect recorded anywhere. The AI/forecasting research led to a documented prototype, the cloud-warehouse research led to a documented deferral, and the CRDT survey led to the strategy in ADR #21. Nothing in the repository traces back to this document. That is a legitimate outcome for an evaluation that was read and set aside, but it is worth stating, because a research document sitting in `docs/decisions/` reads as intent to a future maintainer with no way to tell it was simply declined. · NOT re-measured: the speech-recognition option comparison and its accuracy figures, which age faster than any content in this directory and should be re-dated rather than re-verified. · Body left entirely as written. No repository paths inside it resolve, so there was nothing to repair; stamp and footer added.
-->

> last audited 20-07-26 by docs-auditor
