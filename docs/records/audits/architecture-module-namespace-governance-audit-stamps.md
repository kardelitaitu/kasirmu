# Audit stamps relocated from `docs/architecture/module-namespace-governance.md`

Relocated 2026-12-25 (audit F13 stamp discipline): the claim file
carries a one-line pointer; the full stamp evidence lives here verbatim.

---

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (0 major, 2 minor) · Repaired: (1) the §3 ownership table was one row stale — sales also owns payments (assigned by P5.4, as the firewall page records), so the map is 14 modules and 31 tables, not 30; verify-namespace-governance.py --check-ownership prints 31 and is green; (2) the §4 loyalty site cited modules/loyalty/src/repository.rs:59, which is now an own-namespace loyalty_accounts query — the tracked cross-vertical edge is at :85 (marker at :82, read(GIFTCARDS) at :83), which the --strict run names as the ONE frozen edge. All three rules re-verified as stated: Rule 1 — the checker scans 55 module source files and reports 1 frozen edge, 0 new blocking findings, 0 stale baseline entries; Rule 2 — 14 classified handler types across 3/3 roots, 17 EventHandler impls, and the two source-reading traps it documents (lifetime <'a> masking, tests.rs exclusion) are still the reasons; Rule 3 — 0 undeclared edges, and the capability half reports 14 manifests declaring exactly 36 derived capabilities. · VERIFIED UNCHANGED: the soft->strict timeline, the T3 grant-marker window semantics, the retired reporting->sales edge and its successor doc, and every references path. · NOT re-measured: runtime boot behaviour, and whether the gate passes in CI beyond the local --strict run. · Prior stamp preserved below as plain text. -->

> last audited 11-10-26 by docs-auditor
