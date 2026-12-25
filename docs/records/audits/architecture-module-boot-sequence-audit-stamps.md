# Audit stamps relocated from `docs/architecture/module-boot-sequence.md`

Relocated 2026-12-25 (audit F13 stamp discipline): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 1 minor class, 11 coordinates) · ELEVEN line anchors had drifted and are repaired; the SEQUENCE and every symbol name are unchanged, which is the reassuring half — this is a narrative doc and its substance held while its coordinates aged. Repointed: lifecycle.rs load_all 234->267, resolve_dependencies 487->520, verify_capabilities 245->278, the pre-loop check 247->280, on_load 270->303, KernelContext 280->313, on_context 281->314, start_all 299->332, stop_all 374->407, subscribe_gated 696->729; and contracts.rs on_context 88->102. Every function the diagram names was re-read and EXISTS at the new line (register :69, declare_capabilities :127, capability parse :29, verify_all :164 — those four were already exact). The four registry/path references, the 14-module registration count and the Phase-2 historical-scope banner all still hold. · NOT re-measured: whether the boot path still behaves as described at runtime, and the P3 test names beyond their existence. · Prior two stamps preserved below as plain text. -->

> last audited 11-10-26 by docs-auditor
