# Audit stamps relocated from `docs/decisions/2026-10-02-adr65-compliance-chain.md`

Relocated 2026-12-25 (todo-docs-agent-retrieval Phase 2): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

---
num: 65
area: compliance
title: "ADR-65: The Compliance Chain — where fiscal integrity attaches, and the three seams a second market will exercise"
status: Proposed (2026-10-02) — the anchor point is decided; no chain, no certification module and no second locale is built
---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 2 minor) · Re-audit of a Proposed record that carries two of its own amendment blocks. Its ANCHOR claims were verified rather than inherited and every one is EXACT at HEAD: audit_log at 20260813_init.sql:38-47 with no hash column; audit_review_checkpoints at :49-57 with the reviewed_through_created_at + reviewed_through_id ordering pair; the immutable-delete trigger parity tests at migrations_tests.rs:930/:939/:954; the PG port test pg_audit_log_delete_port_matches_sqlite at apps/cloud-server/tests/pg_trigger_ports.rs:175; and shared-ui/locales/ holding exactly 54 .ftl files in two variants (27 default + 27 id) — the "one language" claim in §1.4 is precise. Repaired two minor drifts, both present-tense: §3 row 3 called ADR-64's tender set "the seven-value set" (that was the 20261017 intermediate; D4's gateway_status is nine and D1's method CHECK is twelve), and the 2026-10-07 amendment's "nothing writes settled_at/settled_by" was too broad — payments.settled_at has one narrow writer for retail credit (bridge settings.rs:650, mobile settings.rs:627) that touches no gateway_status, so the exact claim is "no production path writes gateway_status" (only the sync replay appliers.rs:784). Both repaired in place with the delta recorded, and D2/§3 rows 3-4 given dated status notes. Every decision (D1-D3) and every §3 acceptance row is unchanged in substance; four of four seams remain unproven, which is what D2 predicts. NOT re-measured: whether a second market exists, and any certification or hashing behaviour (none is built). -->

> last audited 02-10-26 by docs-auditor
