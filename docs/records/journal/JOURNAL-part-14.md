# Engineering Journal - part 14

**Continues [part 13](JOURNAL-part-13.md) from 2026-12-28.** Part 13 was frozen at 1884 lines (1861 at rotation, plus the three origin/main entries appended by the 2026-12-28 merge reconciliation) under the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-26/28; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-28 — Journal rotation: part 13 frozen, part 14 opened

**Problem:** Part 13 reached 1861 lines, past the 1,850 rotation trigger and within 150 of the 2,000-line cap, with lanes appending uncommitted.
**Solution:** Verified pure-append diff (1850 additions, 0 deletions against HEAD) and a clean owner-name sweep, froze part 13 with an explicit sweep of all lanes' finished entries, opened part 14 as the live append surface, updated the journal index. Part 14 is not budget-allowlisted.
**Commits:** rotation commit named in close-out report.

## 2026-12-28 — Doc stewardship sweep (scheduled, 14:46 WIB)

**Problem:** Scoreboard archive-graded 12/12 at `e517ac56d` (branch 0.0.44; 6 landings since the 14:16 sweep): QRIS miliar/-an abbreviated-amount refusal, non-absolute media/updater cache and app-data dir refusals (desktop plugins/database, mobile database), and persisted login-lockout monotonicity under stale snapshots. Journal part 13 crossed the rotation trigger at 1861 lines.
**Solution:** No doc drift to repair — cite-lines 451/451 graded OK with no repoints owed, and no live doc claim contradicts the QRIS, lockout, or directory-refusal landings (ADR lockout-sharing claims still hold; monotonic persistence strengthens them). Rotated the journal: part 13 frozen, part 14 opened as the live append surface, index rows updated. Other lanes' dirty files untouched. Nothing pushed.
**Test counts:** Archive-graded at `e517ac56d`: 12/12 green — docs index 1,039, records 717 / 80 ADRs, adr-status 0, cite-lines 451/451 (advisory strong 3 weak 2, no-anchor 64, ok 62), audit-stamps OK, ci-docs-drift 0, agents-mirrors OK, docs-budget OK, gate-runners 160/160, plan-citations OK, register-hygiene OK (H2 16/25, H3 4/20/8), selftests-wired OK (129 of 135). Owner-name sweep: zero in tracked and working-tree repo .md. Plans _active 12 / _backlog 9 / _done 76, no done-status plan in _active. No pricing, sync, or release-asset changes and no coverage-floor changes since the last sweep; specta generated bindings desktop 496 / tablet 428 distinct invokes at HEAD, unchanged.

## 2026-12-28 — Merge reconciliation: origin/main into 0.0.44 (next PR)

**Problem:** Local 0.0.44 at `1aa2baef1` stood 75 ahead / 175 behind `origin/main` (`1c8da989f`, the #171 merge), with 49 conflicted files on reconciliation — mostly comment-citation repoints both sides had made against divergent trees, plus both-sides extractions (bridge import helpers, terminal screen components), gate-count pins, size ceilings and the journal itself.
**Solution:** Reconciled in a clean External worktree, shared checkout untouched. Both-sides resolutions throughout: main's extractions kept with the local terminal override/reset mutual-exclusion latch ported into the extracted structure; duplicate empty-node-id tests both kept; gate pins keep the measured local counts; size ceilings keep the stricter values (core 39866/30649/9217, bridge 24767) with no raise to force green; gate budget 162 for the three legitimate net-new gates (stats-badge, identity-helpers, redirect-policy); journal part 13 keeps both sides' entries (1884 lines) and part 14 remains the live append surface. Conflicted citations were re-derived against the merged tree rather than taken from either side.
**Commits:** the merge commit carrying this entry.
**Test counts:** recorded in the PR body and CI verdict for this stack.
**Remaining risks:** Merged-tree size measurements may exceed the stricter ceilings; any overage is for extraction or an attributed raise, not a silent weakening. CI on the PR is the verdict of record.
