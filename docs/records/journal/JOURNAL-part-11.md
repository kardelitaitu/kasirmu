# Engineering Journal - part 11

**Continues [part 10](JOURNAL-part-10.md) from 2026-12-25.** Part 10 was frozen at the AGENTS.md E4 cap (2,000 lines) after taking every lane's appends on 2026-12-25; new entries are appended here instead of there. This part rotates at the cap: `scripts/checks/check-docs-budget.py` enforces 2,000 lines (this file is deliberately not allowlisted) and the pre-commit hook warns from 1,900. The parent index, carrying the line-to-part map for the 2026-10-02 split and the reading recipe for legacy `JOURNAL.md:<line>` citations, is [JOURNAL.md](JOURNAL.md).

---

## 2026-12-25 — Journal rotation: part 10 frozen, part 11 opened

**Problem:** Part 10, opened this morning, reached 1,988 lines by
13:02 — 12 lines from the 2,000-line E4 cap, with every lane appending.
**Solution:** Verified pure-append diff (+1,982/-0), froze part 10 with
the sweep stated explicitly in the commit, opened part 11 (not
budget-allowlisted), fixed JOURNAL.md rows (part 10 row was stale at
8 lines). Indexes via docs-commit.sh; api-client.md excluded.
**Commits:** 4a8f1ce70, pathspec-only, nothing pushed. The 1,900-line
pre-commit warning fired on the freeze commit as designed.

## 2026-12-25 — Team-leader lanes consolidated batch (architecture review follow-through)

**Context:** Architecture review + Phase 0 rulings G1-G8 all approved by
Adikara 2026-12-25. Slices below ran with journal batching trialled:
entries held and appended once here. All pathspec commits, nothing pushed.

**Hassle fixes:** A `4011b2a36` Tauri beforeDev/BuildCommand `../ui` ->
`../../ui` both shells + `scripts/dev/doctor.sh` (10/10 on Mac).
B `99644987a` `scripts/dev/docs-commit.sh`: dry-run default, HEAD docs
materialized in temp, named docs overlaid, records->docs indexes
regenerated, both `--check` proven, exact pathspec commit printed/executed;
self-test 17/17. D `9060b8130`+`85fdb4e5b` retired unused ui api/client SDK
+ client-type-drift gate as a bundle (19 files, 2,602 deletions; server
contract incl. ADR-66 D5 unchanged). E `d025c90ba` sync serde-default
budget verifier (appliers 9, transport 25, total 34; increase/new file fails).

**Coverage floors:** `63ac3db7a` Critical crates floored measured-2
(payment 76.9, qris-core 77.4, crypto 91.7, sales 89.7, tax 91.5,
currency 94.3), platform-sync 66->56.6 denominator honesty (58.62%
canonical), targets 90/85/80/foundation 97. Re-baselined as recorded act
`d43dbc154` after denominator expansion with covered lines rising:
payment 57.9, qris-core 68.3, notification floored 48.9, plugin floored
60.4 post-signing re-measure twice identical (1324/2121=62.42), lua
unfloored recorded. Targets unchanged; no silent lowering.

**Core ceiling policy E + ratchets:** topology->foundation extraction
`64f788535`, parity `315cd72c4`, baseline `b6dfee7d8` (core 43,457->42,784,
non-db ceiling 13,358->12,682 zero headroom). Shell ratchet `102fa8d76`
(bridge/desktop/mobile commands frozen). Gate wiring `9748d5657`
pre-commit Python probes Homebrew, `4ddd24a58` shell-size + serde-default
required in gates/check/CI, `13a054b9e` ci-pipeline matrix. Licence
extraction slice 1 `2d82d39d6`+`0689d5c8c`: kasirmu-license leaf crate
(pure+HTTP licence, CRL, server_origin, service_health, attestation),
wire-identical errors, core shim preserves call sites; non-db ceiling
12,682->11,859 (-823 banked); db overage attributed separately.

**Phase 0 Wave 1 (7/7):** bundle grant `0d462a74e` Staff
SALES_OVERRIDE_PRICE temporary, revoke with bundle command; reprint
`c0c14c6f8` REPRINT/CETAK ULANG stamp, unprovable tenders omitted;
statutory `b15ffb821`+`c0a6b0cc9` stop declaring, legacy keys deserialize;
LAN `be49e7ad3` cleartext hello removed, terminal binding fail-closed,
trusted-shop declared; ADR-75 `af73d25e2` legacy token write loopback-only,
cloud 403; billing `2555e70c0` policy/declarations, webhook dedup verified
(2 residual gaps queued); checkout-intent `ed9d1b5a5` persist before Snap,
no-intent mint fails safe.

**Phase 0 Wave 2:** LAN desktop `0398fad69`; ADR-73 `83ca46db1` split
marker all four doors, payment-mix decomposed; ADR-78 `7c5f91f0f` stock
payload-hash dedupe mutation-proven (red test swept into concurrent
`e4f464788`, misattributed but in history); envelope v + version stamp
`7b10d8a88` (426 floor enforcement queued); unknown quarantine
`f01f9c2df` legacy log-skip killed, never LWW-wins; settings stamps
`164291a87` per-key origin, concurrent writes converge all tills.
Wave 3 queued: ADR-76/77/64, day-bucket+re-derive with ARCH-01, TOP-PIN,
TENANT-UNIQUE, bundle command+revoke, reprint read path.

**G5-G8 wave:** ADR-79 `c53ac806e` rulings recorded, iOS-out claims,
pilot schema frozen interim; G5.1 `c6b01e8f2` envelope v2 key-id AAD-bound,
reader v1+v2, resumable rewrap; G7.2 `b38ca409b` pilot signing gate
fail-closed on v* tags (+ Android keystore decode bugfix); G8.1
`8f43caa1c` plugin signing required, unsigned dev-mode only. Follow-ups:
license fail-closed `a1e5d71a6` (ciphertext-shaped decrypt failure errors,
never sent as Bearer), signing gate pinned `b98447419` (31+11 mutations).
G6.2 `79cdf0a89` same-date downgrade hole closed Red-first, legacy
tolerance preserved. Queued post-freeze: recovery bundle, kasirpkg v3,
PG incremental series, updater drill.

**ARCH-01 slices 0-1:** `64f550ab4` strict cloud payload contract
(complete/refund/void sale, fixture key-set pins, required-nullable
deserializer) + pure re-derive validator legacy range rule (total <=
subtotal+tax; discounted accepted, above-gross refused), 12 tests.
Decisions: producer enrichment, PG-only materialize, refund-before-sale
retryable, no pilot backfill; drain slices post-freeze.

**Shell shutdown:** `3b2e9aec3` both shells call shutdown_file_logging()
on orderly exit and before exit(1); init Err reported on stderr instead
of discarded (tokio-console subscriber preemption now observable).
