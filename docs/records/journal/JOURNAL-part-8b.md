# Engineering Journal - part 8b

**Frozen part-8 lines 1861-2066** of the 2,066-line part 8 (split 2026-12-25). Content is byte-identical and in original order; resolve a legacy `JOURNAL-part-8.md:<line>` citation in this range as line - 1861 + 8 here. The parent index is [JOURNAL.md](JOURNAL.md).

---


## 2026-12-10 — The Postgres cutover left six RLS-protected tables unreachable

**Problem:** `scripts/rls-cutover.sql` created the `oz_app` role and granted it DML on the tables
named in its step 2 (22 tables), step 2b (6 — `sale_lines`, `inventory`, `stock_movements`,
`stock_summary`, `categories`, `roles`) and step 2e (2 — `processed_webhooks`, `payments`).
The generator's curated `RLS_TABLES` (`scripts/generate-pg-migration.py`) names **29** protected
tenant tables. The grants covered **23** of them, so six had no `oz_app` grant at all:
`sale_idempotency`, `locations`, `edc_terminals`, `receipt_number_counters`,
`entity_index_cursors` and `entity_index_tombstones`. This is precisely the drift the register
already predicted in prose — `audit-open-findings.md:191` flags *"scripts/rls-cutover.sql role
grants may lag the curated RLS_TABLES list"* — and nothing checked it, because no test anywhere
compares the cutover's GRANT set against the generator's table list.

**Why it is not a documented deferral.** `scripts/rls-cutover-force-remaining.sql` is the separate
completion script that FORCEs those same seven tables. Its own header states the run order is
`rls-cutover.sql` FIRST — *"it creates the roles and the grants"* — and it contains no GRANT
statement of any kind. So the two questions are independent: FORCE is an owner-bypass decision that
stays in the completion script, GRANT is a reachability decision the cutover owns. Step 2b's comment
had coupled them, arguing `sale_lines`' *"FORCE (and main-list grant move) is deferred … same
deferral bucket as locations / media_assets / user_location_access"*, which is how the six ended up
grant-less: the reasoning error was the coupling, not any individual table.

**Why it mattered on the money path.** `build_router_with_plan_cache`
(`apps/cloud-server/src/main.rs:937`) merges the whole `kasirmu_api::router`, which mounts
`POST /api/v1/sales` (`crates/kasirmu-api/src/lib.rs:378`). On the PG branch that route calls
`claim_sale_idempotency` (`crates/kasirmu-api/src/routes/sales.rs:311`) and the helper inserts
`INSERT INTO sale_idempotency (tenant_id, key, sale_id) VALUES ($1, $2, $3)`
(`crates/kasirmu-api/src/pg/sales.rs:317`) before any sale row is written. The insert is correctly
GUC-scoped (`set_config` at `pg/sales.rs:311` precedes it), so tenant isolation held — but with no
GRANT, a retried idempotent write answered `permission denied for table sale_idempotency` instead
of returning the original receipt. The same shape blocked per-location stock writes (`locations`)
and EDC terminal reads (`edc_terminals`). After the cutover, none of those words reach a reader in
the ordinary logs: the request fails, the sale is not written, and no error line names the cause.

**Solution:** RED first, per the procedure. New test
`rls_cutover_grants_cover_every_protected_table` (`apps/cloud-server/src/db_tests.rs:109`) — a
NON-PG `include_str!` test, so it runs without a cluster: it parses `RLS_TABLES` out of the
generator, parses every `FOREACH t IN ARRAY ARRAY[...]` block whose EXECUTE format string carries
`TO oz_app` out of both cutover scripts, and requires every protected name to be granted. Red,
verbatim: *"RLS_TABLES names 29 protected tables, but the documented cutover sequence
(rls-cutover.sql, then rls-cutover-force-remaining.sql) grants oz_app DML on only 23 of them —
MISSING: ["edc_terminals", "entity_index_cursors", "entity_index_tombstones",
"receipt_number_counters", "sale_idempotency", "locations"]"*. The GREEN fix is a new step **2f** in
`scripts/rls-cutover.sql` (after step 2e, before step 3) granting
`GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO oz_app` on the six missing tables, with a comment
recording the measured 29/23 gap, the grant/FORCE decoupling, and the `sale_idempotency` money
path with its file:line citations. Step 2b's coupling comment was corrected in the same commit.

**Commits:** `083814bc5` — `fix(pg): grant oz_app DML on the six protected tables the cutover
missed` (2 files, +196/-6).

**Test counts:** `cargo test -p kasirmu-cloud --bin kasirmu-cloud` (whole bin) → **415 passed /
0 failed / 40 ignored** in 8.23s; `rls_cutover` filter → 2 passed / 0 failed / 2 ignored; `db::` →
33/0/8; `rls` → 12/0/6 (includes `db_rls_tests`' pin that the generator still names 29);
`cargo test -p kasirmu-api` → 374 passed / 0 failed / 14 ignored, idempotency filter 10 passed (the
SQLite half of the same contract untouched). `rustfmt --edition 2024 --check` clean on
`db_tests.rs`. `cargo test -p kasirmu-cloud --tests` → every `pg_*` suite ignored (no cluster);
the two tests that execute the cutover verbatim (`apps/cloud-server/src/sync_store_tests.rs:1600`
and `apps/cloud-server/src/webhooks_tests.rs:964`) are pg-gated and therefore not exercised here —
the added SQL is idempotent and structurally identical to the blocks they already run.
`cargo clippy -p kasirmu-cloud --all-targets` → one pre-existing `clippy::err_expect` warning at
`apps/cloud-server/src/sync_store_tests.rs:2804`, in a file this commit does not touch; noted for
the owner, not fixed.

**Remaining risks / follow-ups:** the FORCE decision for the six tables is still deferred to
`scripts/rls-cutover-force-remaining.sql` (unchanged, and deliberately so — a deferred FORCE is a
documented owner-bypass state, while a missing GRANT was an accident). The new test is static and
non-PG, so it proves the SQL files' content, not that a live role can read the tables; the pg-gated
cutover roundtrip suites are the only thing that can prove that, and they need a cluster. Clippy's
one pre-existing warning is not mine. Bug-hunt sweep area 2 of 10 is now harvested; areas 3-10
remain.

**Re-derive, verbatim:**

    cargo test -p kasirmu-cloud --bin kasirmu-cloud rls_cutover_grants_cover_every_protected_table
    grep -n "GRANT SELECT, INSERT, UPDATE, DELETE ON %I TO oz_app" scripts/rls-cutover.sql

## 2026-12-10 — The updater's pre-update safety backup is never reachable, and wiring it naively would destroy post-update data

**Problem:** `queue_pre_update_restore_candidate` (`crates/kasirmu-bridge/src/data.rs`) is the bridge
half of C8/S6: it validates the just-made backup and writes the **same**
`<db>.restore-request.json` the boot consumer already reads. It has **no caller anywhere** — grep
over `apps`, `ui` and `crates` (`--include=*.rs --include=*.ts --include=*.tsx`) returns only its own
definition, its two bridge tests, and one shell test. The updater never queues:
`handleInstall` (`ui/src/app/UpdateBanner.tsx:153`) calls the ungated `create_backup()` at :172 and
stops, then persists
`updater.previous_version` / `updater.last_backup_path` into **localStorage** while the tablet twin
writes the same two settings into the store. So the pre-update backup is exactly what defect review
14.1 item 4 already named — a file no restore path offers and a setting no code consults. The code
comment on the function asserted otherwise (`// wired by the updater lane; the boot consumer is the
reader`), and a plan doc still asserts the same:
`docs/plans/_active/manager-codebase-review-checklist.md:103` says "S6 IS IMPLEMENTED (2026-09-26)",
true of the bridge half and false of the wiring half. Both are now corrected/documented; the plan doc
belongs to another lane and was deliberately left alone.

**Why it is not simply wired.** The boot consumer runs from the setup closure before `AppState::new`
opens anything — `consume_pending_restore` at desktop
`apps/desktop-tauri/src/lib.rs:179` and tablet `apps/mobile-tauri/src/lib.rs:238` — and
`apps/mobile-tauri/src/lib.rs:238` — and promotes the backup with no knowledge of whether the update
it preceded succeeded. `Outcome::Restored { candidate, snapshot }`
(`apps/desktop-tauri/src/recovery.rs`) is a full database swap, so an unconditional queue would
restore the PRE-update backup on the first successful boot and discard every write made since. The
tablet's window is unbounded: `prepare_and_launch_update`
(`apps/mobile-tauri/src/commands/updater.rs:463-526`) returns to its caller and the APK is launched
by hand later, so a queued request would sit on disk across arbitrary post-update use — and
`apps/mobile-tauri/src/lib.rs:32` notes the boot module's body is compiled out unless `cfg(test)`, so
the tablet consumer is test-only today and the naive wiring could not be validated on device at all.
Completing it needs a success discriminator (record that the new build booted, and only then consume
the request) — a design decision for the owner, not a one-line call site. That is why this round
DOCUMENTED the hazard and corrected the false comment instead of adding the call.

**Why it mattered.** The one thing the missing wiring does not do is lose data: the ordinary boot
simply never restores, and `list_restore_candidates`
(`crates/kasirmu-bridge/src/data/restore.rs:124`) still enumerates the backup generations beside the
db — verdict per generation, `Corrupt` included — so an operator can hand-restore through the gated
`restore_prepare`. Hence P2 in reachability, not P1. The actual damage was the comment: the single
place a future reader would trust to learn that this path is inert asserted it was wired.

**Solution:** correct the claim and record the hazard where the next reader will look. The stale
attribute comment became `#[allow(dead_code)] // no caller yet; the hazard that blocks wiring is
recorded under UPDR-01` and data.rs gained a `# Why nothing calls it yet (UPDR-01)` doc section
naming the zero caller count, the UpdateBanner stop, the localStorage/store divergence, the
boot-consumer hazard with both shell lines, the unbounded tablet window and the required success
discriminator.

**Commits:** `67348e96a` — `docs(bridge): correct the stale wiring claim on
queue_pre_update_restore_candidate and record the hazard that keeps it unwired` (1 file, +36/-3).

**Test counts:** `cargo test -p kasirmu-bridge --lib` → **1587 passed / 0 failed / 1 ignored**
(915.61s; a full bridge run takes over 15 minutes and belongs in a background job);
`cargo check -p kasirmu-bridge` → exit 0; `rustfmt --edition 2024 --check
crates/kasirmu-bridge/src/data.rs` → 0 diffs (the two pre-existing rustfmt diffs are in
`data_tests.rs`, another lane's dirty file, never staged). One concurrent lane's new test in that
dirty file was run alone and passes (`import_data_reimport_keeps_a_live_accounts_active_flag`, 1
passed); its production arm is the `is_active` rule at `crates/kasirmu-bridge/src/data.rs:769`.

**Remaining risks / follow-ups:** the wiring itself is owner-design work (the success discriminator
above). The plan doc at `docs/plans/_active/manager-codebase-review-checklist.md:103` still claims S6
is implemented and was left untouched because it is another lane's file. The related gate question —
that the UNGATED `create_backup` is registered on desktop at
`apps/desktop-tauri/src/lib.rs:1458-1461` and allowlisted at `scripts/verify-scoped-coverage.sh:379`, while the tablet registers no updater plugin at all — stays
open as the BR-S1 register row, which ADR #49 forbids repairing inside an extraction.

**Re-derive, verbatim:**

    grep -rn 'queue_pre_update_restore_candidate' --include=*.rs --include=*.ts --include=*.tsx apps ui crates
    git show --stat 67348e96a

## 2026-12-10 — Repair: the tablet updater no longer installs on top of a failed pre-update backup (UPD-01)

**Problem:** `prepare_and_launch_update` (`apps/mobile-tauri/src/commands/updater.rs:463`) — the
tablet's own updater, gated `SETTINGS_EDIT` — takes its pre-update `VACUUM INTO` snapshot at
`:497` and, when that write failed, emitted a `tracing::warn!` at `:501`, set
`backup_path_opt = None` and still answered `ready: true` (`:520-525`). The APK then installed
with no recovery point, and because the two settings writes (`SETTING_PREVIOUS_VERSION` at `:26`,
`SETTING_LAST_BACKUP_PATH` at `:29`) never ran either, nothing could later name the missing backup.
The desktop shell refuses in exactly this situation — `handleInstall`
(`ui/src/app/UpdateBanner.tsx:153`) keeps its pre-update backup call inside a try whose catch
records a banner error and leaves the banner up — so the tablet was the fail-open twin of a rule the other
shell already enforces.

**Why it mattered:** the pre-update backup is the only rollback a tablet has. UPDR-01 (the entry
above) records that nothing ever queues it for restore, so its entire value is that an operator
can hand-restore through the gated `restore_prepare`; an update installed over a failed backup
destroys that value silently, on the shell where the recovery window is unbounded because the APK
is launched by hand after the command returns.

**Solution (RED first):** the decision was extracted into `require_pre_update_backup`
(`apps/mobile-tauri/src/commands/updater.rs:452`), stubbed with today's fail-open body
(`Ok(())`), and `a_failed_pre_update_backup_refuses_the_update`
(`apps/mobile-tauri/src/commands/updater_tests.rs:127`) was written against it — RED, verbatim:
`panicked at … an update whose pre-update safety backup could not be written must be refused: ()`
(8 passed / 1 failed). Green: the body matches on `backup_error` and returns
`AppError::Internal(…)`, called at the `VACUUM INTO` site (`:503`) so the refusal happens before
`backup_path_opt` is derived and before either settings row is written (9 passed / 0 failed).
`executeInstall` (`ui/src/features/settings/screens/UpdateSettingsCard.tsx:207`) already renders
this command's error as a localized message and installs nothing — it wraps `prepareAndLaunchUpdate`
at `ui/src/features/settings/screens/UpdateSettingsCard.tsx:220` — so the operator reads one
sentence instead of losing the rollback.

**Commits:** `8a5f5c822` — `fix(mobile): refuse an update whose pre-update safety backup could not
be written` (4 files, +66/-11 — the guard and its call site, the Red test, the vocabulary
exemption, and the regenerated ledger).

**Test counts:** `cargo test -p kasirmu-mobile --lib` → **724 passed / 0 failed**, exit 0, 156.32s;
`cargo test -p kasirmu-mobile --lib drift_pin` → 9 passed / 0 failed;
`rustfmt --edition 2024 --check` clean on all four paths.

**Remaining risks / follow-ups:** the three drift pins that turned red on the full run were
repair-driven, and one of them was NOT mine: `branding::set_brand_logo_path_scoped` had been paid
off by round-2's BR-S2 commit `2111993e7` without its ledger row ever being regenerated, so the
full suite had been red on that pin since then and only a full run (not a filter) sees it. The
regeneration removed that row and nothing else (`KASIRMU_REGENERATE_GATE_LEDGER=1 cargo test -p
kasirmu-mobile --lib drift_pin_generated_ledger_is_the_sweeps_own_output -- --nocapture` → 91 debt
rows / 437 registered). The new guard went in as a vocabulary EXEMPTION rather than a
`GUARD_MARKERS` entry (`apps/mobile-tauri/src/commands/registration_gate_tests.rs`), because it
is a fail-closed preflight and not a per-user permission check — the command's real gate is
`require_permission_for_session(.., SETTINGS_EDIT)` at `apps/mobile-tauri/src/commands/updater.rs:470`.
UPDR-01's wiring stays open as owner-design work.

**Re-derive, verbatim:**

    git show --stat 8a5f5c822
    grep -n 'require_pre_update_backup' apps/mobile-tauri/src/commands/updater.rs
    grep -n 'branding::set_brand_logo_path_scoped' apps/mobile-tauri/src/commands/registration_gate_debt.generated.rs

