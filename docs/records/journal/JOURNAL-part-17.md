# Engineering Journal - part 17

**Continues [part 16](JOURNAL-part-16.md) from 2027-01-02.** Part 16 was frozen at 1950 lines under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2027-01-02 — Journal rotation: part 16 frozen, part 17 opened

**Problem:** Part 16 reached 1950 lines, past the 1,850 rotation trigger and 50 lines from the cap, with lanes appending uncommitted.
**Solution:** Verified pure-append diff (1933 additions, 0 deletions against HEAD) and a clean owner-name sweep, froze part 16 with an explicit sweep of all lanes' finished entries, opened part 17 as the live append surface, updated the journal index. Part 17 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2027-01-02 — Docs audit 19:25 WIB (scheduled)

**Problem:** Range `365ef2022..554844909` (87 files, 48 commits) landed mobile discovery stamp canonicalisation and inactive-row refusal, eight module behavior changes (kitchen resolve scope, loyalty type-variant tombstone, sales duplicate stored lines, staff duplicate assignments, settings updater rows, inventory garbled stamps, crm padded twin, tax rounding-mode corrupt `is_active`), licence emailed-link folded terminal registration, and a sync serde-default budget counting widening, none of it documented; one cite-line had drifted.
**Solution:** Proper area audit 8/8 with one docs commit per changed area (mobile `52232e620`, modules `2104b4264`, licence `073249809`, scripts `1c1f565fa`, architecture cite `92e28c166`; desktop, bridge, and UI audited with no doc commit — UI found two refactor drifts for the UI lane). Rotated the journal to part 17. Other lanes' dirty files untouched. Nothing pushed.
**Test counts:** Archive-graded at pinned `554844909`: 11/12 gates green, cite-lines 492 graded with 1 drift (fixed symbol-derived in `92e28c166`), ungraded 6, advisory strong 9 weak 2, docs index 1047, records 720 / 83 ADRs, register H2 15/25/0 H3 4/20/8, gate-runners 165/165, selftests-wired 136/141, ci-docs-drift 0. Owner-name sweep zero at HEAD. Plans 13 active / 9 backlog / 77 done.
