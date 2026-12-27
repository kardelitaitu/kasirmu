# Engineering Journal - part 13

**Continues [part 12](JOURNAL-part-12.md) from 2026-12-26.** Part 12 was frozen at 1957 lines under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-25/26; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-26 — Journal rotation: part 12 frozen, part 13 opened

**Problem:** Part 12 reached 1957 lines, within 150 of the 2,000-line cap, with lanes appending uncommitted.
**Solution:** Verified pure-append diff and a clean name sweep, froze part 12 with an explicit sweep of all lanes' finished entries, opened part 13 as the live append surface, updated the journal index. Part 13 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2026-12-27 — PR #160 shard-2 RLS red was a stale test fixture, not the CI schema

**Problem:** Nextest shard 2 failed deterministically with `IncompletePolicySet { present: 31, actual: 31, expected: 32 }`. The generator list, the runtime `EXPECTED_RLS_TABLES`, and the generated PG policy array all agree at 32, which pointed at CI base-DB state — wrongly. The failing assertion was the in-process negative control inside `pg_integration_rls_posture_matches_the_live_server` (`db_tests.rs:1911`): its probe facts hardcoded the old 31-table protected set, so after `image_refs` joined the set (32) every non-bypass probe read as an incomplete policy set. The commit that added `image_refs` to the runtime set and cutover scripts updated the metrics fixture to derive its count but missed this probe, the cutover proof's 24-name FORCE list (step 3 now FORCEs 25), and a 31-table prose count in the same file.
**Solution:** Derive the probe total from `EXPECTED_RLS_TABLES.len()` so the fixture can never drift from the pinned set again; name all 25 step-3 tables (including `image_refs`) in both the FORCE count and the rollback count; correct the prose count to 32. No posture-check weakening, no schema or workflow change — the fresh-cluster cutover acceptance already proves the generated schema enforces 32/32.
**Commits:** this commit (test-only, `apps/cloud-server/src/db_tests.rs` plus this entry).
**Test counts:** Red first, exact CI signature reproduced locally (`left: IncompletePolicySet { present: 31, actual: 31, expected: 32 }`, `right: BypassedByOwnerRole { total: 31 }`). Green in a throwaway `postgres:17-alpine` container shaped like CI: the 6 RLS/cutover tests pass, including `cutover acceptance: enforced 32/32 protected tables, 32 granted, as oz_app`; full `db::` module 49/49 pass with `pg-tests` enabled. `rustfmt --edition 2024 --check` clean on the changed file.
**Remaining risks:** Other hardcoded protected-set counts may exist outside `db_tests.rs` (the `main_tests.rs` 29-table fixtures are verdict-shape fixtures, not counts of the live set, and were left alone). The literal 25-name lists in the cutover proof can drift again on the next protected-set addition; deriving them from the script parse, as the grants test does, is the follow-up if it recurs.
