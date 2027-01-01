# Engineering Journal - part 16

**Continues [part 15](JOURNAL-part-15.md) from 2026-12-31.** Part 15 was frozen at 1889 lines under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-31 — Journal rotation: part 15 frozen, part 16 opened

**Problem:** Part 15 reached 1889 lines, past the 1,850 rotation trigger, with lanes appending uncommitted.
**Solution:** Verified pure-append diff (210 additions, 0 deletions against HEAD) and a clean owner-name sweep, froze part 15 with an explicit sweep of all lanes' finished entries, opened part 16 as the live append surface, updated the journal index. Part 16 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2026-12-31 — Docs audit 19:25 WIB (scheduled)

**Problem:** Range `616fe9ac3..6d7565d5c` (62 files) landed ledger COGS/tax sale journals, journal inspect/reversal doors on both shells, cloud conflict and Square signature fail-closed arms, licence set-region field refusals, local-API expiry-as-instant, a tablet APK file refusal and a Print Bill latch, none of it documented; several live claims still said no tax/COGS split and seven mapping purposes.
**Solution:** Proper area audit 8/8 with one docs commit per changed area (desktop `468b6a03a`, mobile `b7f97ac5c`, core `770a03d41`, bridge/local-api `51f311785`, cloud/licence `c6a9c47f9`, UI `3a6287b7f`, records `a2fdb077d`; CI/scripts audited clean, no commit). Documented the half-configured COGS/inventory refusal, tax split and no-tax-reversal-on-refund asymmetry, journal reversal idempotence, and the tenant-scope limit of journal detail/reversal by id. Rotated the journal to part 16. Other lanes' dirty files untouched. Nothing pushed.
**Test counts:** Archive-graded at `a2fdb077d`: 12/12 green — docs index 1046, records 719 / 83 ADRs, cite-lines graded 461 OK 461, ungraded 4, advisory strong 8 weak 2, register H2 15/25/0 H3 4/20/8, gate-runners 165/165, selftests-wired 136/141. Owner-name sweep zero at HEAD. Plans 13 active / 9 backlog / 77 done.

## 2027-01-01 — Accounting-period IPC doors registered; census pins raised (PR #194)

**Problem:** The accounting-period batch registered three new gated bridge doors — `list_ledger_periods_scoped` (SETTINGS_READ), `close_ledger_period_scoped` and `reopen_ledger_period_scoped` (SETTINGS_EDIT) — on both shells, but the desktop command census pin (ledger 11) and the registration floor (525) still described the pre-period tree, so Nextest and Coverage shard legs went red on the drift pins.
**Solution:** Raised the pins deliberately in the PR #194 repair pass: ledger census 11 -> 14 and REGISTERED_FLOOR 525 -> 528, each naming the three additions beside the number. No shipped UI screen invokes the period doors yet; they are recorded as scoped orphans in the IPC parity allowlist with the period-management UI wiring as the owed follow-up. Raising the pins records what landed; it does not approve it.
